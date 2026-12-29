//! GregoAI W1-002, kept as a regression (QUI-2790).
//!
//! GregoAI's construction, unchanged: four signed transactions
//! `Utility::batch([set_heap_pages(0), batch([remark; n]) x m])` with n = 8,
//! 16, 32 and 64. Each decodes 74,896 calls, about 16 MiB of 224-byte
//! `RuntimeCall`s in the Wasm runtime, and each lands in a different
//! allocator size class.
//!
//! At 01b1cfa, before QUI-2790, the author applied each of the four in
//! 38.5–39.6 MiB, and a peer's import of the block trapped at 128.02 MiB
//! (`Allocator ran out of space`). Seven trapped a doubled heap.
//!
//! Now the runtime's `MAX_CALL_SIZE` (4 MiB) refuses each transaction at
//! decode, at every gate:
//! - the node's native decode;
//! - the pool's `validate_transaction`;
//! - the block builder's `apply_extrinsic`;
//! - a peer's `Core_execute_block` of a hand-built block, since the builder
//!   can't build one.
//!
//! Every runtime refusal is a decode panic, a Wasm `unreachable`. None is an
//! allocator trap.
//!
//! GregoAI's controls are kept: three transactions, and four of one shape.
//! Both are refused the same way now. A positive control shows the refusals
//! come from the limits, not from the construction: the same shape at an
//! eighth of the calls (about 2 MiB decoded) passes the pool in all four size
//! classes. The builder then includes one of them, and its charged length
//! (E3: the larger of the encoded and the decoded size) leaves no room in the
//! Normal block length for a second. That block imports.
//!
//! Heap measurement only, no timing.
//!
//! The native harness is slow in debug. Run in release with `<package>` set
//! to `quip-protocol-runtime` or `quip-testnet-runtime` for the corresponding copy.
//! `cargo test --release --locked -p <package> --test w1002_batch_poc -- --test-threads 1`

use codec::{Decode, Encode};
use frame_support::dispatch::{DispatchClass, GetDispatchInfo};
use quip_protocol_runtime::{
    native_tx_extension, Address, Block, Header, Nonce, Runtime, RuntimeCall, RuntimeGenesisConfig,
    SignedPayload, UncheckedExtrinsic, MAX_CALL_SIZE, SLOT_DURATION, UNIT, WASM_BINARY,
};
use quip_transaction_crypto::{account_id_from_public, HybridPair, HybridTxSignature};
use sc_executor::{HeapAllocStrategy, WasmExecutor, DEFAULT_HEAP_ALLOC_PAGES};
use sc_executor_common::runtime_blob::RuntimeBlob;
use sp_consensus_babe::{
    digests::{PreDigest, SecondaryPlainPreDigest},
    Slot, BABE_ENGINE_ID,
};
use sp_core::{
    traits::{CallContext, CodeExecutor, RuntimeCode, WrappedRuntimeCode},
    Pair as _, H256,
};
use sp_io::{SubstrateHostFunctions, TestExternalities};
use sp_runtime::{
    generic,
    traits::Header as _,
    transaction_validity::{
        InvalidTransaction, TransactionSource, TransactionValidity, TransactionValidityError,
    },
    ApplyExtrinsicResult, BuildStorage, Digest, DigestItem, Storage,
};

type Executor = WasmExecutor<SubstrateHostFunctions>;

/// The calls one transaction decodes: 16 MiB of 224-byte calls, less two
/// (GregoAI's figure).
const CALLS: usize = 74_896;

/// One decoded input is about 16 MiB, well above the observed early refusals.
const MAX_HEAP_PEAK: u32 = 16 * 1024 * 1024;

fn mib(bytes: u32) -> f64 {
    f64::from(bytes) / f64::from(1u32 << 20)
}

/// GregoAI's shape: `batch([set_heap_pages(0), batch([remark; n]) x m])`,
/// filling `calls`.
fn nested_batch_of(n: usize, calls: usize) -> RuntimeCall {
    let remark: RuntimeCall = frame_system::Call::<Runtime>::remark { remark: vec![] }.into();
    let inner: RuntimeCall = pallet_utility::Call::<Runtime>::batch {
        calls: vec![remark.into(); n],
    }
    .into();
    let mut outer: Vec<RuntimeCall> =
        vec![frame_system::Call::<Runtime>::set_heap_pages { pages: 0 }.into()];
    outer.extend(vec![inner; (calls - 1) / (n + 1)]);
    pallet_utility::Call::<Runtime>::batch {
        calls: outer.into_iter().map(Into::into).collect(),
    }
    .into()
}

fn nested_batch(n: usize) -> RuntimeCall {
    nested_batch_of(n, CALLS)
}

/// That `trap` is a refusal at decode: the runtime panics on input it can't
/// decode, which traps as a Wasm `unreachable`. It must not be the
/// allocator's trap.
fn assert_decode_refusal(trap: &str, what: &str) {
    assert!(
        trap.contains("wasm `unreachable` instruction executed"),
        "{what}: refused, but not at decode (no Wasm `unreachable`): {trap}"
    );
    assert!(
        !trap.contains("Allocator ran out of space")
            && !trap.contains("Requested allocation size is too large"),
        "{what}: refused by the allocator, not at decode: {trap}"
    );
}

fn first_line(e: &str) -> &str {
    e.lines().next().unwrap_or("")
}

struct Env {
    executor: Executor,
    /// The import heap of SDK v0.4.0 (Quip's `main`): twice the default.
    doubled: Executor,
    genesis: Storage,
    genesis_hash: H256,
    sender: HybridPair,
    /// Four more funded signers, one per control transaction, so each signs
    /// at nonce 0 and the builder's verdict on it is about room, not order.
    others: Vec<HybridPair>,
}

impl Env {
    fn new() -> Self {
        let sender = HybridPair::from_seed_slice(&[0xA7; 32]).expect("seed");
        let others: Vec<HybridPair> = (0xB0u8..0xB4)
            .map(|s| HybridPair::from_seed_slice(&[s; 32]).expect("seed"))
            .collect();
        let genesis = RuntimeGenesisConfig {
            balances: pallet_balances::GenesisConfig {
                balances: core::iter::once(&sender)
                    .chain(others.iter())
                    .map(|p| (account_id_from_public(&p.public()), 1_000 * UNIT))
                    .collect(),
                ..Default::default()
            },
            ..Default::default()
        }
        .build_storage()
        .expect("genesis");
        let genesis_hash = TestExternalities::new(genesis.clone())
            .execute_with(|| frame_system::BlockHash::<Runtime>::get(0));
        let doubled = Executor::builder()
            .with_onchain_heap_alloc_strategy(HeapAllocStrategy::Static {
                extra_pages: 2 * DEFAULT_HEAP_ALLOC_PAGES,
            })
            .build();
        Self {
            executor: Executor::builder().build(),
            doubled,
            genesis,
            genesis_hash,
            sender,
            others,
        }
    }

    fn state(&self) -> TestExternalities {
        TestExternalities::new(self.genesis.clone())
    }

    /// One runtime call with the node's executor and default heap.
    fn try_call(
        &self,
        state: &mut TestExternalities,
        method: &str,
        data: &[u8],
    ) -> Result<Vec<u8>, String> {
        let wasm = WASM_BINARY.expect("wasm");
        let fetcher = WrappedRuntimeCode(wasm.into());
        let code = RuntimeCode {
            code_fetcher: &fetcher,
            heap_pages: None,
            hash: sp_io::hashing::blake2_256(wasm).to_vec(),
        };
        let (result, native) = self.executor.call(
            &mut state.ext(),
            &code,
            method,
            data,
            CallContext::Onchain { import: false },
        );
        assert!(!native);
        result.map_err(|e| e.to_string())
    }

    fn call(&self, state: &mut TestExternalities, method: &str, data: &[u8]) -> Vec<u8> {
        self.try_call(state, method, data)
            .unwrap_or_else(|e| panic!("{method}: {e}"))
    }

    /// The same call in a fresh instance, returning the heap high-water mark.
    fn measured(
        &self,
        executor: &Executor,
        state: &mut TestExternalities,
        method: &str,
        data: &[u8],
    ) -> (Result<Vec<u8>, String>, u32) {
        let blob = RuntimeBlob::uncompress_if_needed(WASM_BINARY.expect("wasm")).expect("blob");
        let (result, stats) = executor.uncached_call_with_allocation_stats(
            blob,
            &mut state.ext(),
            false,
            method,
            data,
        );
        let peak = stats
            .expect("missing Wasm allocation statistics")
            .address_space_used;
        assert!(
            peak <= MAX_HEAP_PEAK,
            "{method}: heap peak {peak} bytes exceeds {MAX_HEAP_PEAK} bytes"
        );
        (result.map_err(|e| e.to_string()), peak)
    }

    fn sign(&self, call: RuntimeCall, nonce: Nonce) -> UncheckedExtrinsic {
        self.sign_by(&self.sender, call, nonce)
    }

    fn sign_by(&self, signer: &HybridPair, call: RuntimeCall, nonce: Nonce) -> UncheckedExtrinsic {
        let who = account_id_from_public(&signer.public());
        self.state().execute_with(|| {
            let ext = native_tx_extension(generic::Era::Immortal, nonce, 0);
            let payload = SignedPayload::new(call.clone(), ext.clone()).expect("payload");
            let sig = payload.using_encoded(|b| HybridTxSignature::sign(signer, b));
            generic::UncheckedExtrinsic::new_signed(call, Address::Id(who), sig, ext).into()
        })
    }

    /// The pool's `validate_transaction` on the genesis state.
    fn pool(&self, xt: &UncheckedExtrinsic) -> (Result<TransactionValidity, String>, u32) {
        let data = (TransactionSource::External, xt, self.genesis_hash).encode();
        let (result, peak) = self.measured(
            &self.executor,
            &mut self.state(),
            "TaggedTransactionQueue_validate_transaction",
            &data,
        );
        let validity =
            result.map(|out| TransactionValidity::decode(&mut &out[..]).expect("validity"));
        (validity, peak)
    }

    fn timestamp() -> UncheckedExtrinsic {
        generic::UncheckedExtrinsic::new_bare(
            pallet_timestamp::Call::<Runtime>::set { now: SLOT_DURATION }.into(),
        )
        .into()
    }

    /// Block 1 built like the node's proposer: the timestamp, then one
    /// `apply_extrinsic` per transaction, each in a fresh heap. Only
    /// transactions applied `Ok` are kept in the block, as the builder does.
    /// Returns the block, each transaction's apply result (or trap) with its
    /// heap peak, and the fees paid.
    fn author(
        &self,
        xts: &[UncheckedExtrinsic],
    ) -> (
        Block,
        Vec<(Result<ApplyExtrinsicResult, String>, u32)>,
        u128,
    ) {
        let mut state = self.state();
        let signers: Vec<_> = core::iter::once(&self.sender)
            .chain(self.others.iter())
            .map(|p| account_id_from_public(&p.public()))
            .collect();
        let free = |s: &mut TestExternalities| {
            s.execute_with(|| {
                signers
                    .iter()
                    .map(|who| frame_system::Account::<Runtime>::get(who).data.free)
                    .sum::<u128>()
            })
        };
        let before = free(&mut state);
        let pre = PreDigest::SecondaryPlain(SecondaryPlainPreDigest {
            authority_index: 0,
            slot: Slot::from(1),
        });
        let header = Header::new(
            1,
            H256::zero(),
            H256::zero(),
            self.genesis_hash,
            Digest {
                logs: vec![DigestItem::PreRuntime(BABE_ENGINE_ID, pre.encode())],
            },
        );
        self.call(&mut state, "Core_initialize_block", &header.encode());
        let timestamp = Self::timestamp();
        let out = self.call(
            &mut state,
            "BlockBuilder_apply_extrinsic",
            &timestamp.encode(),
        );
        assert!(matches!(
            ApplyExtrinsicResult::decode(&mut &out[..]).expect("result"),
            Ok(Ok(()))
        ));
        let mut extrinsics = vec![timestamp];
        let mut applied = Vec::new();
        for xt in xts {
            // As `sc-block-builder` does: each apply in a storage transaction,
            // rolled back unless the extrinsic is included. Executive notes an
            // extrinsic before validating it, so a refused one would otherwise
            // leak into the authored roots.
            state.execute_with(sp_io::storage::start_transaction);
            let (out, heap) = self.measured(
                &self.executor,
                &mut state,
                "BlockBuilder_apply_extrinsic",
                &xt.encode(),
            );
            let result =
                out.map(|out| ApplyExtrinsicResult::decode(&mut &out[..]).expect("result"));
            let included = matches!(result, Ok(Ok(_)));
            state.execute_with(|| {
                if included {
                    sp_io::storage::commit_transaction();
                } else {
                    sp_io::storage::rollback_transaction();
                }
            });
            if included {
                extrinsics.push(xt.clone());
            }
            applied.push((result, heap));
        }
        let out = self.call(&mut state, "BlockBuilder_finalize_block", &[]);
        let header = Header::decode(&mut &out[..]).expect("header");
        (
            Block { header, extrinsics },
            applied,
            before - free(&mut state),
        )
    }

    /// The block the builder refuses to make: the author's timestamp-only
    /// block 1 with `xts` appended. Its header doesn't commit to them, but a
    /// peer has to decode the block before it can check that.
    fn hand_built(&self, xts: &[UncheckedExtrinsic]) -> Block {
        let (mut block, _, _) = self.author(&[]);
        block.extrinsics.extend(xts.iter().cloned());
        block
    }

    /// A peer imports the whole block in one runtime call.
    fn import_with(&self, executor: &Executor, block: &Block) -> (Result<Vec<u8>, String>, u32) {
        self.measured(
            executor,
            &mut self.state(),
            "Core_execute_block",
            &block.encode(),
        )
    }
}

/// Each transaction is refused at the node's native decode, the pool and the
/// builder, and the block a builder would have made is refused at a peer's
/// decode, on the default heap and the doubled one.
fn assert_refused_everywhere(env: &Env, xts: &[UncheckedExtrinsic], label: &str) {
    for (i, xt) in xts.iter().enumerate() {
        let bytes = xt.encode();
        let native = UncheckedExtrinsic::decode(&mut &bytes[..]);
        println!(
            "{label} tx {i}: {} B encoded; native decode: {:?}",
            bytes.len(),
            native.as_ref().map(|_| "decoded")
        );
        assert!(native.is_err(), "{label} tx {i}: the node decodes it");

        let (pool, peak) = env.pool(xt);
        let trap = pool.expect_err(&format!("{label} tx {i}: the pool doesn't trap"));
        println!(
            "{label} tx {i}: pool: {:.2} MiB, {}",
            mib(peak),
            first_line(&trap)
        );
        assert_decode_refusal(&trap, &format!("{label} tx {i}: the pool"));
    }

    let (block, applied, fees) = env.author(xts);
    for (i, (result, heap)) in applied.iter().enumerate() {
        let trap = result
            .as_ref()
            .expect_err(&format!("{label} tx {i}: the builder applies it"));
        println!(
            "{label} tx {i}: builder apply: {:.2} MiB, {}",
            mib(*heap),
            first_line(trap)
        );
        assert_decode_refusal(trap, &format!("{label} tx {i}: the builder"));
    }
    assert_eq!(
        block.extrinsics.len(),
        1,
        "{label}: only the timestamp is included"
    );
    assert_eq!(fees, 0, "{label}: no fee is taken");

    let block = env.hand_built(xts);
    let bytes = block.encode();
    assert!(
        Block::decode(&mut &bytes[..]).is_err(),
        "{label}: the node decodes the hand-built block"
    );
    for (heap_name, executor) in [("default", &env.executor), ("doubled", &env.doubled)] {
        let (imported, heap) = env.import_with(executor, &block);
        let trap = imported.expect_err(&format!("{label}: a peer imports the hand-built block"));
        println!(
            "{label}: hand-built block ({} B), peer import on the {heap_name} heap: {:.2} MiB, {}",
            bytes.len(),
            mib(heap),
            first_line(&trap)
        );
        assert_decode_refusal(
            &trap,
            &format!("{label}: the peer's import, {heap_name} heap"),
        );
    }
}

#[test]
#[cfg_attr(debug_assertions, ignore = "slow in debug: run with --release")]
fn nested_batches_are_refused_at_decode_everywhere() {
    let env = Env::new();
    println!(
        "MAX_CALL_SIZE {} B; RuntimeCall {} B natively",
        MAX_CALL_SIZE,
        core::mem::size_of::<RuntimeCall>()
    );

    // GregoAI's block: one allocator size class per transaction.
    let attack: Vec<_> = [8, 16, 32, 64]
        .iter()
        .zip(0..)
        .map(|(&n, nonce)| env.sign(nested_batch(n), nonce))
        .collect();
    assert_refused_everywhere(&env, &attack, "four size classes");

    // GregoAI's controls: three of them, and four of one shape. Refused the same way.
    assert_refused_everywhere(&env, &attack[..3], "three transactions");
    let control: Vec<_> = (0..4)
        .map(|nonce| env.sign(nested_batch(64), nonce))
        .collect();
    assert_refused_everywhere(&env, &control, "four of one shape");
}

/// GregoAI's second test: seven transactions trapped the doubled heap. Now
/// they are refused at decode like the four.
#[test]
#[cfg_attr(debug_assertions, ignore = "slow in debug: run with --release")]
fn seven_nested_batches_are_refused_at_decode_too() {
    let env = Env::new();
    let attack: Vec<_> = [8, 16, 32, 64, 128, 256, 512]
        .iter()
        .zip(0..)
        .map(|(&n, nonce)| env.sign(nested_batch(n), nonce))
        .collect();
    assert_refused_everywhere(&env, &attack, "seven size classes");
}

/// Positive control: the same construction at an eighth of the calls (about
/// 2 MiB decoded, under `MAX_CALL_SIZE`). The pool accepts each of the four
/// size classes. The builder includes the first; its charged length leaves no
/// room in the Normal block length for another, so the other three exhaust
/// the block. The block imports.
#[test]
#[cfg_attr(debug_assertions, ignore = "slow in debug: run with --release")]
fn nested_batches_under_the_limit_pass_one_per_block() {
    let env = Env::new();
    let calls: Vec<RuntimeCall> = [8, 16, 32, 64]
        .iter()
        .map(|&n| nested_batch_of(n, CALLS / 8))
        .collect();
    // The builder's refusal below is about length, not weight: two of these
    // weigh far less than the Normal class may.
    let (normal_weight, normal_len) = env.state().execute_with(|| {
        (
            <Runtime as frame_system::Config>::BlockWeights::get()
                .get(DispatchClass::Normal)
                .max_total
                .expect("a Normal limit"),
            *<Runtime as frame_system::Config>::BlockLength::get()
                .max
                .get(DispatchClass::Normal),
        )
    });
    let heaviest = calls
        .iter()
        .map(|c| c.get_dispatch_info().total_weight().ref_time())
        .max()
        .expect("four");
    println!(
        "control: heaviest call {heaviest} ps against Normal {} ps; Normal length {normal_len} B",
        normal_weight.ref_time()
    );
    assert!(2 * heaviest < normal_weight.ref_time());
    let small: Vec<_> = calls
        .into_iter()
        .zip(env.others.iter())
        .map(|(call, signer)| env.sign_by(signer, call, 0))
        .collect();
    for (i, xt) in small.iter().enumerate() {
        let (pool, peak) = env.pool(xt);
        let validity = pool.expect("the pool doesn't trap");
        println!(
            "control tx {i}: {} B encoded; pool: {:.2} MiB, {:?}",
            xt.encoded_size(),
            mib(peak),
            validity.as_ref().map(|_| "valid")
        );
        assert!(
            validity.is_ok(),
            "control tx {i}: the pool refuses it: {validity:?}"
        );
    }
    let (block, applied, fees) = env.author(&small);
    for (i, (result, heap)) in applied.iter().enumerate() {
        println!(
            "control tx {i}: builder apply: {:.2} MiB, {result:?}",
            mib(*heap)
        );
        let result = result.as_ref().expect("the builder doesn't trap");
        if i == 0 {
            assert!(matches!(result, Ok(Ok(()))), "control tx 0: {result:?}");
        } else {
            assert_eq!(
                result,
                &Err(TransactionValidityError::Invalid(
                    InvalidTransaction::ExhaustsResources
                )),
                "control tx {i}"
            );
        }
    }
    assert_eq!(block.extrinsics.len(), 2, "the timestamp and one control");
    for (heap_name, executor) in [("default", &env.executor), ("doubled", &env.doubled)] {
        let (imported, heap) = env.import_with(executor, &block);
        println!(
            "control block: {} B, fees {:.4} QUIP, peer import on the {heap_name} heap: {:.2} MiB, ok: {}",
            block.encoded_size(),
            fees as f64 / UNIT as f64,
            mib(heap),
            imported.is_ok()
        );
        assert!(
            imported.is_ok(),
            "the control block must import on the {heap_name} heap: {imported:?}"
        );
    }
}
