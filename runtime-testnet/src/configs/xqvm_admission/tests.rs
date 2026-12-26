//! XQVM program admission on every dispatch path the runtime-121 pause
//! (e40cfba) covered: plain signed, the utility wrappers, proxy and
//! announced proxy, multisig, Revive's Ethereum and fallback dispatch, and
//! block application. Each path now reaches pallet-xqvm. A structurally
//! valid program is stored; an over-limit or malformed one is refused with
//! the pallet's own error, never `CallFiltered`; and the audit programs that
//! motivated the pause (QUIP-02, QUIP-17, W1-003, W1-014) are stored and
//! fault at `execute` within the caller's step budget.
use crate::{
    AccountId, Address, Balances, Runtime, RuntimeCall, RuntimeEvent, RuntimeOrigin, System, UNIT,
};
use codec::Encode;
use frame_support::{
    assert_noop, assert_ok,
    traits::{Contains, Currency},
    weights::Weight,
};
use sp_runtime::{
    traits::{Dispatchable, Hash as _},
    BuildStorage, DispatchError,
};

/// Opcode bytes for the hand-assembled programs (the same values as
/// pallet-xqvm's tests).
const TARGET: u8 = 0x00;
const JUMP1: u8 = 0x01;
const JUMPI1: u8 = 0x02;
const NEXT: u8 = 0x07;
const RANGE: u8 = 0x08;
const LOAD: u8 = 0x0A;
const STOW: u8 = 0x0B;
const POP: u8 = 0x10;
const PUSH1: u8 = 0x11;
const NOP: u8 = 0xF0;
const HALT: u8 = 0xFF;

fn ext() -> sp_io::TestExternalities {
    let mut ext = sp_io::TestExternalities::new(
        crate::RuntimeGenesisConfig::default()
            .build_storage()
            .unwrap(),
    );
    ext.execute_with(|| System::set_block_number(1));
    ext
}

fn fund(who: &AccountId) {
    let _ = <Balances as Currency<AccountId>>::make_free_balance_be(who, 100 * UNIT);
}

fn alice() -> quip_transaction_crypto::HybridPair {
    use sp_core::Pair as _;
    quip_transaction_crypto::HybridPair::from_string("//Alice", None).unwrap()
}

fn who() -> AccountId {
    use sp_core::Pair as _;
    quip_transaction_crypto::account_id_from_public(&alice().public())
}

fn other() -> AccountId {
    AccountId::new([2; 32])
}

fn container(code: Vec<u8>) -> Vec<u8> {
    xqvm::Program::new(code).encode()
}

fn store(bytecode: Vec<u8>) -> RuntimeCall {
    RuntimeCall::Xqvm(pallet_xqvm::Call::store_program {
        bytecode: bytecode.try_into().expect("fits MaxProgramSize"),
    })
}

fn hash_of(bytecode: &[u8]) -> <Runtime as frame_system::Config>::Hash {
    <Runtime as frame_system::Config>::Hashing::hash(bytecode)
}

fn filtered() -> DispatchError {
    frame_system::Error::<Runtime>::CallFiltered.into()
}

/// Every path the pause covered.
#[derive(Clone, Copy, Debug)]
enum Path {
    Signed,
    BatchAll,
    Batch,
    ForceBatch,
    AsDerivative,
    IfElse,
    Proxy,
    ProxyAnnounced,
    MultisigThresholdOne,
    MultisigThresholdTwo,
    ReviveEthereum,
    ReviveFallback,
    BlockApplication,
}

const PATHS: [Path; 13] = [
    Path::Signed,
    Path::BatchAll,
    Path::Batch,
    Path::ForceBatch,
    Path::AsDerivative,
    Path::IfElse,
    Path::Proxy,
    Path::ProxyAnnounced,
    Path::MultisigThresholdOne,
    Path::MultisigThresholdTwo,
    Path::ReviveEthereum,
    Path::ReviveFallback,
    Path::BlockApplication,
];

fn signed(who: &AccountId, call: RuntimeCall) -> Result<(), DispatchError> {
    call.dispatch(RuntimeOrigin::signed(who.clone()))
        .map(|_| ())
        .map_err(|e| e.error)
}

fn event<T>(find: impl Fn(&RuntimeEvent) -> Option<T>) -> Option<T> {
    System::events()
        .iter()
        .find_map(|record| find(&record.event))
}

/// Dispatch `call` along `path` and return the inner call's own result:
/// every wrapper that swallows an inner error reports it in an event, and
/// that event is what is read, never only the outer `Ok`.
fn via(path: Path, call: RuntimeCall) -> Result<(), DispatchError> {
    let who = who();
    fund(&who);
    fund(&other());
    System::reset_events();
    match path {
        Path::Signed => signed(&who, call),
        Path::BatchAll => signed(
            &who,
            RuntimeCall::Utility(pallet_utility::Call::batch_all {
                calls: vec![call.into()],
            }),
        ),
        Path::Batch => {
            signed(
                &who,
                RuntimeCall::Utility(pallet_utility::Call::batch {
                    calls: vec![call.into()],
                }),
            )?;
            match event(|e| match e {
                RuntimeEvent::Utility(pallet_utility::Event::BatchInterrupted {
                    error, ..
                }) => Some(*error),
                _ => None,
            }) {
                Some(error) => Err(error),
                None => Ok(()),
            }
        }
        Path::ForceBatch => {
            signed(
                &who,
                RuntimeCall::Utility(pallet_utility::Call::force_batch {
                    calls: vec![call.into()],
                }),
            )?;
            match event(|e| match e {
                RuntimeEvent::Utility(pallet_utility::Event::ItemFailed { error }) => Some(*error),
                _ => None,
            }) {
                Some(error) => Err(error),
                None => Ok(()),
            }
        }
        Path::AsDerivative => {
            fund(&pallet_utility::derivative_account_id(who.clone(), 0));
            signed(
                &who,
                RuntimeCall::Utility(pallet_utility::Call::as_derivative {
                    index: 0,
                    call: Box::new(call.into()),
                }),
            )
        }
        Path::IfElse => {
            // The fallback is a remark, so a refused main is visible as the
            // `IfElseFallbackCalled` event while the outer call succeeds.
            signed(
                &who,
                RuntimeCall::Utility(pallet_utility::Call::if_else {
                    main: Box::new(call.into()),
                    fallback: Box::new(
                        RuntimeCall::System(frame_system::Call::remark { remark: vec![] }).into(),
                    ),
                }),
            )?;
            match event(|e| match e {
                RuntimeEvent::Utility(pallet_utility::Event::IfElseFallbackCalled {
                    main_error,
                }) => Some(*main_error),
                _ => None,
            }) {
                Some(error) => Err(error),
                None => Ok(()),
            }
        }
        Path::Proxy | Path::ProxyAnnounced => {
            assert_ok!(crate::Proxy::add_proxy(
                RuntimeOrigin::signed(who.clone()),
                Address::Id(other()),
                super::super::ProxyType::Any,
                0,
            ));
            let outer = if matches!(path, Path::ProxyAnnounced) {
                assert_ok!(crate::Proxy::announce(
                    RuntimeOrigin::signed(other()),
                    Address::Id(who.clone()),
                    sp_io::hashing::blake2_256(&call.encode()).into(),
                ));
                RuntimeCall::Proxy(pallet_proxy::Call::proxy_announced {
                    delegate: Address::Id(other()),
                    real: Address::Id(who.clone()),
                    force_proxy_type: None,
                    call: Box::new(call.into()),
                })
            } else {
                RuntimeCall::Proxy(pallet_proxy::Call::proxy {
                    real: Address::Id(who.clone()),
                    force_proxy_type: None,
                    call: Box::new(call.into()),
                })
            };
            System::reset_events();
            signed(&other(), outer)?;
            event(|e| match e {
                RuntimeEvent::Proxy(pallet_proxy::Event::ProxyExecuted { result }) => Some(*result),
                _ => None,
            })
            .expect("the proxy executed")
        }
        Path::MultisigThresholdOne => {
            let mut signatories = vec![who.clone(), other()];
            signatories.sort();
            fund(&pallet_multisig::Pallet::<Runtime>::multi_account_id(
                &signatories,
                1,
            ));
            signed(
                &who,
                RuntimeCall::Multisig(pallet_multisig::Call::as_multi_threshold_1 {
                    other_signatories: vec![other()],
                    call: Box::new(call.into()),
                }),
            )
        }
        Path::MultisigThresholdTwo => {
            let mut signatories = vec![who.clone(), other()];
            signatories.sort();
            fund(&pallet_multisig::Pallet::<Runtime>::multi_account_id(
                &signatories,
                2,
            ));
            let timepoint = crate::Multisig::timepoint();
            assert_ok!(crate::Multisig::as_multi(
                RuntimeOrigin::signed(who.clone()),
                2,
                vec![other()],
                None,
                Box::new(call.clone().into()),
                Weight::MAX,
            ));
            System::reset_events();
            assert_ok!(crate::Multisig::as_multi(
                RuntimeOrigin::signed(other()),
                2,
                vec![who],
                Some(timepoint),
                Box::new(call.into()),
                Weight::MAX,
            ));
            event(|e| match e {
                RuntimeEvent::Multisig(pallet_multisig::Event::MultisigExecuted {
                    result, ..
                }) => Some(*result),
                _ => None,
            })
            .expect("the multisig executed")
        }
        Path::ReviveEthereum => {
            assert_ok!(crate::Revive::eth_substrate_call(
                pallet_revive::Origin::<Runtime>::EthTransaction(who).into(),
                Box::new(call.into()),
                vec![],
            ));
            match event(|e| match e {
                RuntimeEvent::Revive(pallet_revive::Event::EthExtrinsicRevert {
                    dispatch_error,
                }) => Some(*dispatch_error),
                _ => None,
            }) {
                Some(error) => Err(error),
                None => Ok(()),
            }
        }
        Path::ReviveFallback => {
            use pallet_revive::AddressMapper as _;
            fund(
                &<Runtime as pallet_revive::Config>::AddressMapper::to_fallback_account_id(
                    &<Runtime as pallet_revive::Config>::AddressMapper::to_address(&who),
                ),
            );
            crate::Revive::dispatch_as_fallback_account(
                RuntimeOrigin::signed(who),
                Box::new(call.into()),
            )
            .map(|_| ())
            .map_err(|e| e.error)
        }
        Path::BlockApplication => {
            let nonce = frame_system::Pallet::<Runtime>::account_nonce(&who);
            let extra = crate::native_tx_extension(sp_runtime::generic::Era::Immortal, nonce, 0);
            let payload = crate::SignedPayload::new(call.clone(), extra.clone()).unwrap();
            let signature = payload.using_encoded(|encoded| {
                quip_transaction_crypto::HybridTxSignature::sign(&alice(), encoded)
            });
            let xt: crate::UncheckedExtrinsic =
                sp_runtime::generic::UncheckedExtrinsic::new_signed(
                    call,
                    Address::Id(who),
                    signature,
                    extra,
                )
                .into();
            // runtime/apis.rs serves this Executive method as
            // BlockBuilder_apply_extrinsic.
            crate::Executive::apply_extrinsic(xt).expect("the extrinsic is valid")
        }
    }
}

/// A structurally valid program: `HALT`.
fn benign() -> Vec<u8> {
    container(vec![HALT])
}

/// `MaxLoopDepth + 1` nested loops (W1-011's structural gate).
fn nested_too_deep() -> Vec<u8> {
    let depth = <Runtime as pallet_xqvm::Config>::MaxLoopDepth::get();
    let mut code = Vec::new();
    for _ in 0..=depth {
        code.extend([PUSH1, 0, PUSH1, 1, RANGE]);
    }
    code.push(TARGET);
    code.extend(vec![NEXT; depth as usize + 1]);
    code.push(HALT);
    container(code)
}

/// `MaxProgramBlocks + 1` empty basic blocks.
fn too_many_blocks() -> Vec<u8> {
    let blocks = <Runtime as pallet_xqvm::Config>::MaxProgramBlocks::get();
    let mut code = vec![TARGET; blocks as usize + 1];
    code.push(HALT);
    container(code)
}

/// W1-011: a back-edge from inside a RANGE body to a TARGET before the loop
/// opener (pallet-xqvm's `store_rejects_a_jump_across_a_loop_boundary`):
/// `TARGET; PUSH1 0; PUSH1 1; RANGE; PUSH1 1; JUMPI1 0; NEXT; HALT`.
fn jump_across_loop_boundary() -> Vec<u8> {
    container(vec![
        TARGET, PUSH1, 0, PUSH1, 1, RANGE, PUSH1, 1, JUMPI1, 0, NEXT, HALT,
    ])
}

#[test]
fn the_base_call_filter_admits_program_storage() {
    for bytecode in [benign(), vec![0xff]] {
        assert!(<Runtime as frame_system::Config>::BaseCallFilter::contains(
            &store(bytecode)
        ));
    }
}

#[test]
fn a_valid_program_is_stored_on_every_path() {
    for path in PATHS {
        // QUI-2530: the Revive paths fail under runtime-benchmarks.
        if cfg!(feature = "runtime-benchmarks")
            && matches!(path, Path::ReviveEthereum | Path::ReviveFallback)
        {
            continue;
        }
        ext().execute_with(|| {
            let bytecode = benign();
            let hash = hash_of(&bytecode);
            assert_eq!(via(path, store(bytecode)), Ok(()), "{path:?}");
            assert!(
                pallet_xqvm::Programs::<Runtime>::contains_key(hash),
                "{path:?}: stored"
            );
            assert!(
                event(|e| matches!(
                    e,
                    RuntimeEvent::Xqvm(pallet_xqvm::Event::ProgramStored { .. })
                )
                .then_some(()))
                .is_some(),
                "{path:?}: ProgramStored"
            );
        });
    }
}

#[test]
fn a_refused_program_reports_the_pallet_error_on_every_path() {
    let cases: [(&str, fn() -> Vec<u8>, DispatchError); 4] = [
        (
            "not an XQBC container",
            || vec![0xff],
            pallet_xqvm::Error::<Runtime>::InvalidBytecode.into(),
        ),
        (
            "loops nested past MaxLoopDepth",
            nested_too_deep,
            pallet_xqvm::Error::<Runtime>::LoopNestingTooDeep.into(),
        ),
        (
            "blocks past MaxProgramBlocks",
            too_many_blocks,
            pallet_xqvm::Error::<Runtime>::TooManyBlocks.into(),
        ),
        (
            "a jump across a loop boundary (W1-011)",
            jump_across_loop_boundary,
            pallet_xqvm::Error::<Runtime>::VerifierJumpAcrossLoopBoundary.into(),
        ),
    ];
    for path in PATHS {
        if cfg!(feature = "runtime-benchmarks")
            && matches!(path, Path::ReviveEthereum | Path::ReviveFallback)
        {
            continue;
        }
        for (name, program, error) in &cases {
            ext().execute_with(|| {
                let result = via(path, store(program()));
                assert_ne!(result, Err(filtered()), "{path:?} {name}: not the filter");
                assert_eq!(result, Err(*error), "{path:?} {name}");
                assert_eq!(pallet_xqvm::Programs::<Runtime>::iter().count(), 0);
            });
        }
    }
}

/// The audit programs (pallet-xqvm `audit_programs_are_stored_and_fault_within_budget`
/// and `audit_signed_all_register_cycle_is_stored_and_faults_without_hanging`):
/// stored on every path, and each faults at `execute` with its VM error
/// within `MaxStepLimit`.
#[test]
fn the_audit_programs_are_stored_on_every_path_and_fault_at_execute() {
    let sixteen_pushes = [PUSH1, 1].repeat(16);
    let mut cycle = sixteen_pushes.clone();
    cycle.extend([TARGET, POP, JUMP1, 0, HALT]);
    let mut cycle_in_loop = sixteen_pushes;
    cycle_in_loop.extend([
        PUSH1, 0, PUSH1, 1, RANGE, NOP, TARGET, POP, JUMP1, 0, NEXT, HALT,
    ]);
    let register_meet = vec![JUMPI1, 1, STOW, 0, TARGET, TARGET, TARGET, JUMPI1, 0];
    let dead_block = vec![
        JUMP1, 0, STOW, 5, HALT, TARGET, LOAD, 5, POP, JUMP1, 0, HALT,
    ];
    // QUIP-02 / QUIP-16: every register in a cycle; the first BSMX pops
    // its size from an empty stack.
    const BSMX: u8 = 0x43;
    let mut all_register_cycle = vec![NOP, TARGET];
    for slot in 0..=255u8 {
        all_register_cycle.extend([BSMX, slot]);
    }
    all_register_cycle.extend([JUMP1, 0, HALT]);
    let underflow: DispatchError = pallet_xqvm::Error::<Runtime>::VmStackUnderflow.into();
    let unset: DispatchError = pallet_xqvm::Error::<Runtime>::VmUnsetRegister.into();
    let cases = [
        ("QUIP-02 all-register cycle", all_register_cycle, underflow),
        ("QUIP-17 decreasing depth cycle", cycle, underflow),
        (
            "QUIP-17 decreasing depth cycle in a loop",
            cycle_in_loop,
            underflow,
        ),
        ("W1-003 register meet", register_meet, underflow),
        ("W1-014 dead block write", dead_block, unset),
    ];
    let step_limit = <Runtime as pallet_xqvm::Config>::MaxStepLimit::get();
    for path in PATHS {
        if cfg!(feature = "runtime-benchmarks")
            && matches!(path, Path::ReviveEthereum | Path::ReviveFallback)
        {
            continue;
        }
        for (name, code, fault) in &cases {
            ext().execute_with(|| {
                let bytecode = container(code.clone());
                let hash = hash_of(&bytecode);
                assert_eq!(via(path, store(bytecode)), Ok(()), "{path:?} {name}");
                assert!(pallet_xqvm::Programs::<Runtime>::contains_key(hash));
                let execute = RuntimeCall::Xqvm(pallet_xqvm::Call::execute {
                    program_hash: hash,
                    calldata: Default::default(),
                    output_slots: 0,
                    step_limit,
                });
                assert_eq!(signed(&who(), execute), Err(*fault), "{path:?} {name}");
            });
        }
    }
}

#[test]
fn stored_programs_execute_and_back_job_specs() {
    ext().execute_with(|| {
        let who = who();
        fund(&who);
        let bytecode = benign();
        let hash = hash_of(&bytecode);
        assert_ok!(signed(&who, store(bytecode)));
        let execute = RuntimeCall::Xqvm(pallet_xqvm::Call::execute {
            program_hash: hash,
            calldata: Default::default(),
            output_slots: 0,
            step_limit: 10,
        });
        assert_ok!(signed(&who, execute));
        let call = RuntimeCall::QuantumComputeMempool(
            pallet_quantum_compute_mempool::Call::register_job_spec {
                builder: who,
                name: b"existing".to_vec().try_into().unwrap(),
                formulation: pallet_quantum_compute_mempool::types::Formulation::Ising,
                validation_program: Some(hash),
                transform_program: Some(hash),
            },
        );
        assert_ok!(call.dispatch(RuntimeOrigin::root()));
    });
}

/// `Utility.dispatch_as` / `dispatch_as_fallible` stay Root-only. With
/// admission open they no longer bypass anything for program storage; a
/// signed caller still cannot use them.
#[test]
fn root_reorigination_stays_root_only() {
    ext().execute_with(|| {
        let who = who();
        fund(&who);
        for fallible in [false, true] {
            let code = if fallible {
                vec![PUSH1, 0, HALT]
            } else {
                vec![HALT]
            };
            let call = Box::new(store(container(code)).into());
            let as_origin = Box::new(frame_system::RawOrigin::Signed(who.clone()).into());
            let outer = RuntimeCall::Utility(if fallible {
                pallet_utility::Call::dispatch_as_fallible { as_origin, call }
            } else {
                pallet_utility::Call::dispatch_as { as_origin, call }
            });
            assert_noop!(signed(&who, outer.clone()), DispatchError::BadOrigin);
            assert_ok!(outer.dispatch(RuntimeOrigin::root()));
        }
        assert_eq!(pallet_xqvm::Programs::<Runtime>::iter().count(), 2);
    });
}
