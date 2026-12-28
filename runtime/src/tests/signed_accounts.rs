//! QUI-2810. Exercise the real nonce and payment extensions on both signing paths.
use super::*;
use frame_support::{dispatch::GetDispatchInfo, traits::Get};
use pallet_revive::evm::{Account, Bytes, Transaction1559Unsigned, TransactionUnsigned};
use sp_runtime::transaction_validity::TransactionSource;

fn deposit(who: &AccountId, amount: Balance) {
    use frame_support::traits::fungible::Mutate;
    assert_ok!(Balances::mint_into(who, amount));
}

fn sweep(dest: &AccountId) -> RuntimeCall {
    pallet_balances::Call::<Runtime>::transfer_all {
        dest: dest.clone().into(),
        keep_alive: false,
    }
    .into()
}

fn eth(signer: &Account, nonce: u64, gas: u64, call: RuntimeCall) -> UncheckedExtrinsic {
    let fee = Revive::evm_base_fee();
    let tx = Transaction1559Unsigned {
        chain_id: <Runtime as pallet_revive::Config>::ChainId::get().into(),
        nonce: nonce.into(),
        gas: gas.into(),
        gas_price: fee,
        max_fee_per_gas: fee,
        to: Some(pallet_revive::RUNTIME_PALLETS_ADDR),
        input: Bytes(call.encode()),
        ..Default::default()
    };
    let payload = signer
        .sign_transaction(TransactionUnsigned::Transaction1559Unsigned(tx))
        .signed_payload();
    generic::UncheckedExtrinsic::new_bare(
        pallet_revive::Call::<Runtime>::eth_transact { payload }.into(),
    )
    .into()
}

fn assert_drained(who: &AccountId, nonce: Nonce) {
    let account = frame_system::Account::<Runtime>::get(who);
    println!(
        "retained System::Account key {} B, value {} B, free {}, nonce {}, providers {}",
        frame_system::Account::<Runtime>::hashed_key_for(who).len(),
        account.encoded_size(),
        account.data.free,
        account.nonce,
        account.providers
    );
    assert_eq!(account.data.free, 0);
    assert_eq!(account.nonce, nonce);
    assert_eq!(account.providers, 1);
}

#[test]
fn native_sweep_keeps_the_nonce_and_charges_the_quoted_fee() {
    for era in [generic::Era::Immortal, generic::Era::mortal(64, 100)] {
        revive_ext().execute_with(|| {
            System::set_block_number(100);
            frame_system::BlockHash::<Runtime>::insert(100u32, Hash::repeat_byte(0x64));
            let sender = HybridPair::from_string("//Alice", None).unwrap();
            let who = account_id_from_public(&sender.public());
            let dest = AccountId::new([2; 32]);
            let call = sweep(&dest);
            let extra = native_tx_extension(era, 0, 0);
            let payload = SignedPayload::new(call.clone(), extra.clone()).unwrap();
            let sig = payload.using_encoded(|bytes| HybridTxSignature::sign(&sender, bytes));
            let xt: UncheckedExtrinsic =
                generic::UncheckedExtrinsic::new_signed(call, Address::Id(who.clone()), sig, extra)
                    .into();
            deposit(&who, 10 * UNIT);
            let len = Executive::charged_len(&xt) as u32;
            let fee = TransactionPayment::query_info(xt.clone(), len).partial_fee;
            assert!(fee > 0);
            assert_eq!(Executive::apply_extrinsic(xt.clone()), Ok(Ok(())));
            assert_drained(&who, 1);
            assert_eq!(Balances::free_balance(&dest), 10 * UNIT - fee);

            // Still inside the mortal era, so only the nonce prevents replay.
            System::set_block_number(120);
            deposit(&who, 20 * UNIT);
            assert_eq!(
                Executive::apply_extrinsic(xt),
                Err(InvalidTransaction::Stale.into())
            );
            assert_eq!(Balances::free_balance(&who), 20 * UNIT);
            // Balances and the pin. A later transaction must not pin again.
            assert_eq!(System::providers(&who), 2);
            let remark = frame_system::Call::<Runtime>::remark { remark: vec![1] }.into();
            let later = signed_test_extrinsic(&sender, who.clone().into(), remark, 1);
            assert_eq!(Executive::apply_extrinsic(later), Ok(Ok(())));
            assert_eq!(System::account_nonce(&who), 2);
            assert_eq!(System::providers(&who), 2);
            let next = signed_test_extrinsic(&sender, who.clone().into(), sweep(&dest), 2);
            assert_eq!(Executive::apply_extrinsic(next), Ok(Ok(())));
            assert_drained(&who, 3);
        });
    }
}

#[test]
fn ethereum_sweep_preserves_the_nonce_and_refunds_only_depositable_surplus() {
    // The original sweep used 10M gas. A tighter limit leaves less than the ED.
    for (gas, refundable) in [(10_000_000u64, true), (2_000_000, false)] {
        revive_ext().execute_with(|| {
            let signer = Account::from_secret_key([1; 32]);
            let who = signer.substrate_account();
            let dest = AccountId::new([2; 32]);
            let xt = eth(&signer, 0, gas, sweep(&dest));
            deposit(&who, 10 * UNIT);
            let budget = Revive::evm_base_fee().as_u128() * Balance::from(gas)
                / Balance::from(configs::ReviveNativeToEthRatio::get());
            assert_eq!(Executive::apply_extrinsic(xt.clone()), Ok(Ok(())));
            let fee = System::events()
                .into_iter()
                .find_map(|record| match record.event {
                    RuntimeEvent::TransactionPayment(
                        pallet_transaction_payment::Event::TransactionFeePaid {
                            who: payer,
                            actual_fee,
                            tip: 0,
                        },
                    ) if payer == who => Some(actual_fee),
                    _ => None,
                })
                .expect("fee event");
            let surplus = budget.checked_sub(fee).unwrap();
            println!(
                "gas={gas}, budget={budget}, fee={fee}, surplus={surplus}, free={}, providers={}",
                Balances::free_balance(&who),
                System::providers(&who)
            );
            assert!(surplus > 0);
            assert_eq!(surplus >= EXISTENTIAL_DEPOSIT, refundable);
            assert_eq!(Balances::free_balance(&dest), 10 * UNIT - budget);
            assert_eq!(
                Balances::free_balance(&who),
                if refundable { surplus } else { 0 }
            );
            assert_eq!(System::providers(&who), if refundable { 2 } else { 1 });
            assert_eq!(System::account_nonce(&who), 1);
            deposit(&who, 20 * UNIT);
            assert_eq!(
                Executive::apply_extrinsic(xt),
                Err(InvalidTransaction::Stale.into())
            );
        });
    }
}

#[test]
fn an_old_ethereum_grant_cannot_restore_a_revoked_proxy() {
    revive_ext().execute_with(|| {
        let signer = Account::from_secret_key([1; 32]);
        let who = signer.substrate_account();
        let delegate = Address::Id(AccountId::new([2; 32]));
        let add = pallet_proxy::Call::<Runtime>::add_proxy {
            delegate: delegate.clone(),
            proxy_type: Default::default(),
            delay: 0,
        };
        let remove = pallet_proxy::Call::<Runtime>::remove_proxy {
            delegate,
            proxy_type: Default::default(),
            delay: 0,
        };
        let grant = eth(&signer, 0, 10_000_000, add.into());
        deposit(&who, 10 * UNIT);
        for xt in [
            grant.clone(),
            eth(&signer, 1, 10_000_000, remove.into()),
            eth(&signer, 2, 2_000_000, sweep(&AccountId::new([7; 32]))),
        ] {
            assert_eq!(Executive::apply_extrinsic(xt), Ok(Ok(())));
        }
        assert_drained(&who, 3);
        deposit(&who, 20 * UNIT);
        assert_eq!(
            Executive::apply_extrinsic(grant),
            Err(InvalidTransaction::Stale.into())
        );
        assert!(pallet_proxy::Proxies::<Runtime>::get(&who).0.is_empty());
    });
}

#[test]
fn validation_and_rejected_payment_do_not_pin_the_account() {
    revive_ext().execute_with(|| {
        let sender = HybridPair::from_string("//Alice", None).unwrap();
        let who = account_id_from_public(&sender.public());
        let dest = AccountId::new([2; 32]);
        let xt = signed_test_extrinsic(&sender, who.clone().into(), sweep(&dest), 0);
        deposit(&who, EXISTENTIAL_DEPOSIT);
        assert_eq!(
            Executive::apply_extrinsic(xt.clone()),
            Err(InvalidTransaction::Payment.into())
        );
        deposit(&who, UNIT);
        assert_ok!(Executive::validate_transaction(
            TransactionSource::External,
            xt,
            System::block_hash(0)
        ));
        assert_eq!(System::account_nonce(&who), 0);
        assert_eq!(System::providers(&who), 1);
        // A transfer dispatched on behalf of an account consumes no signature.
        assert_ok!(Balances::transfer_all(
            RuntimeOrigin::signed(who.clone()),
            dest.into(),
            false
        ));
        assert!(!System::account_exists(&who));
    });
}

fn alice() -> (HybridPair, AccountId) {
    let pair = HybridPair::from_string("//Alice", None).unwrap();
    let who = account_id_from_public(&pair.public());
    (pair, who)
}

fn pay(dest: &AccountId) -> RuntimeCall {
    pallet_balances::Call::<Runtime>::transfer_keep_alive {
        dest: dest.clone().into(),
        value: UNIT,
    }
    .into()
}

// Every assertion before the replay holds with or without the pin, so with the
// fix reverted these tests fail at the replay itself.
#[test]
fn an_old_threshold_1_multisig_call_cannot_be_replayed() {
    revive_ext().execute_with(|| {
        let (sender, who) = alice();
        let other = AccountId::new([3; 32]);
        let carol = AccountId::new([4; 32]);
        let mut signatories = vec![who.clone(), other.clone()];
        signatories.sort();
        let multi = pallet_multisig::Pallet::<Runtime>::multi_account_id(&signatories, 1);
        let call = pallet_multisig::Call::<Runtime>::as_multi_threshold_1 {
            other_signatories: vec![other],
            call: Box::new(pay(&carol).into()),
        };
        let xt = signed_test_extrinsic(&sender, who.clone().into(), call.into(), 0);
        deposit(&who, 10 * UNIT);
        deposit(&multi, 5 * UNIT);
        assert_eq!(Executive::apply_extrinsic(xt.clone()), Ok(Ok(())));
        // The inner transfer ran from the multisig account.
        assert_eq!(Balances::free_balance(&carol), UNIT);
        assert_eq!(Balances::free_balance(&multi), 4 * UNIT);

        let dest = AccountId::new([2; 32]);
        let sweep_xt = signed_test_extrinsic(&sender, who.clone().into(), sweep(&dest), 1);
        assert_eq!(Executive::apply_extrinsic(sweep_xt), Ok(Ok(())));
        assert_eq!(Balances::free_balance(&who), 0);
        deposit(&who, 20 * UNIT);
        assert_eq!(
            Executive::apply_extrinsic(xt),
            Err(InvalidTransaction::Stale.into())
        );
        assert_eq!(Balances::free_balance(&carol), UNIT);
        assert_eq!(Balances::free_balance(&multi), 4 * UNIT);
        assert_eq!(System::account_nonce(&who), 2);
        assert_eq!(System::providers(&who), 2);
    });
}

#[test]
fn an_old_multisig_opening_cannot_be_replayed() {
    revive_ext().execute_with(|| {
        let (sender, who) = alice();
        let mut others = vec![AccountId::new([3; 32]), AccountId::new([5; 32])];
        others.sort();
        let mut signatories = others.clone();
        signatories.push(who.clone());
        signatories.sort();
        let multi = pallet_multisig::Pallet::<Runtime>::multi_account_id(&signatories, 2);
        let inner = pay(&AccountId::new([4; 32]));
        let call_hash = sp_io::hashing::blake2_256(&inner.encode());
        let max_weight = inner.get_dispatch_info().call_weight;
        let open = pallet_multisig::Call::<Runtime>::as_multi {
            threshold: 2,
            other_signatories: others.clone(),
            maybe_timepoint: None,
            call: Box::new(inner.into()),
            max_weight,
        };
        let open_xt = signed_test_extrinsic(&sender, who.clone().into(), open.into(), 0);
        deposit(&who, 10 * UNIT);
        assert_eq!(Executive::apply_extrinsic(open_xt.clone()), Ok(Ok(())));
        let op = pallet_multisig::Multisigs::<Runtime>::get(&multi, call_hash).expect("opened");
        assert_eq!(op.depositor, who);
        assert!(Balances::reserved_balance(&who) > 0);

        let cancel = pallet_multisig::Call::<Runtime>::cancel_as_multi {
            threshold: 2,
            other_signatories: others,
            timepoint: op.when,
            call_hash,
        };
        let cancel_xt = signed_test_extrinsic(&sender, who.clone().into(), cancel.into(), 1);
        assert_eq!(Executive::apply_extrinsic(cancel_xt), Ok(Ok(())));
        assert!(pallet_multisig::Multisigs::<Runtime>::get(&multi, call_hash).is_none());
        assert_eq!(Balances::reserved_balance(&who), 0);

        let dest = AccountId::new([2; 32]);
        let sweep_xt = signed_test_extrinsic(&sender, who.clone().into(), sweep(&dest), 2);
        assert_eq!(Executive::apply_extrinsic(sweep_xt), Ok(Ok(())));
        assert_eq!(Balances::free_balance(&who), 0);
        deposit(&who, 20 * UNIT);
        assert_eq!(
            Executive::apply_extrinsic(open_xt),
            Err(InvalidTransaction::Stale.into())
        );
        assert!(pallet_multisig::Multisigs::<Runtime>::get(&multi, call_hash).is_none());
        assert_eq!(Balances::reserved_balance(&who), 0);
        assert_eq!(System::account_nonce(&who), 3);
        assert_eq!(System::providers(&who), 2);
    });
}

// No call in this runtime is declared Pays::No up front, so every signed
// transaction withdraws a fee before dispatch. A collective member's first vote
// is refunded as Pays::No after dispatch: no net fee, but the nonce is used.
#[test]
fn a_first_signature_refunded_as_pays_no_still_pins() {
    revive_ext().execute_with(|| {
        let proposer = AccountId::new([6; 32]);
        let pair = HybridPair::from_string("//Bob", None).unwrap();
        let voter = account_id_from_public(&pair.public());
        pallet_collective::Members::<Runtime, pallet_collective::Instance1>::put(vec![
            proposer.clone(),
            voter.clone(),
        ]);
        let motion: RuntimeCall = frame_system::Call::<Runtime>::remark { remark: vec![1] }.into();
        let len = motion.encoded_size() as u32;
        let hash = Foundation::proposal_hash(&motion, 2);
        assert_ok!(Foundation::propose(
            RuntimeOrigin::signed(proposer),
            2,
            Box::new(motion.into()),
            len
        ));
        let vote = pallet_collective::Call::<Runtime, pallet_collective::Instance1>::vote {
            proposal: hash,
            index: 0,
            approve: true,
        };
        let xt = signed_test_extrinsic(&pair, voter.clone().into(), vote.into(), 0);
        deposit(&voter, 10 * UNIT);
        assert_eq!(Executive::apply_extrinsic(xt), Ok(Ok(())));
        assert!(System::events().iter().any(|record| matches!(
            &record.event,
            RuntimeEvent::Foundation(pallet_collective::Event::Voted { account, voted: true, .. })
                if *account == voter
        )));
        assert_eq!(Balances::free_balance(&voter), 10 * UNIT);
        assert_eq!(System::account_nonce(&voter), 1);
        assert_eq!(System::providers(&voter), 2);

        let sweep_xt = signed_test_extrinsic(
            &pair,
            voter.clone().into(),
            sweep(&AccountId::new([2; 32])),
            1,
        );
        assert_eq!(Executive::apply_extrinsic(sweep_xt), Ok(Ok(())));
        assert_drained(&voter, 2);
    });
}

// QUI-2810 M1/N1. A swept signed account still exists with no free balance. pallet-revive
// (SDK fork, `transfer`) tops it up exactly when free + payment stays below the ED, as it tops up
// an account that does not exist, so an EVM payment below the ED lands as it did before the pin:
// the payer also pays the ED. A payment of the ED or more carries no top-up.
fn eth_value(
    signer: &Account,
    nonce: u64,
    to: sp_core::H160,
    native: Balance,
) -> UncheckedExtrinsic {
    let fee = Revive::evm_base_fee();
    let ratio = configs::ReviveNativeToEthRatio::get();
    let tx = Transaction1559Unsigned {
        chain_id: <Runtime as pallet_revive::Config>::ChainId::get().into(),
        nonce: nonce.into(),
        gas: 10_000_000u64.into(),
        gas_price: fee,
        max_fee_per_gas: fee,
        to: Some(to),
        value: sp_core::U256::from(native) * sp_core::U256::from(ratio),
        ..Default::default()
    };
    let payload = signer
        .sign_transaction(TransactionUnsigned::Transaction1559Unsigned(tx))
        .signed_payload();
    generic::UncheckedExtrinsic::new_bare(
        pallet_revive::Call::<Runtime>::eth_transact { payload }.into(),
    )
    .into()
}

/// An Ethereum payer, and an Ethereum payee that signed once and swept itself to 0. The 2M-gas
/// sweep leaves a refund below the ED, so nothing comes back to the payee.
fn swept_eth_payee() -> (Account, AccountId, Account, AccountId) {
    let payee = Account::from_secret_key([1; 32]);
    let payee_id = payee.substrate_account();
    let payer = Account::from_secret_key([9; 32]);
    let payer_id = payer.substrate_account();
    deposit(&payer_id, 10 * UNIT);
    deposit(&payee_id, 10 * UNIT);
    let swept = eth(&payee, 0, 2_000_000, sweep(&AccountId::new([2; 32])));
    assert_eq!(Executive::apply_extrinsic(swept), Ok(Ok(())));
    assert_drained(&payee_id, 1);
    (payer, payer_id, payee, payee_id)
}

/// The payment landed (no revert); the payee holds `top_up + value` and stays pinned; the payer
/// paid the fee, the value, the top-up and `also_paid` (another account's ED the transaction
/// charged it), plus the gas-to-plank rounding revive burns (under 1,000 planks in these runs;
/// bounded here by a millionth of a QUIP).
fn assert_paid(
    payer: &AccountId,
    payer_before: Balance,
    payee: &AccountId,
    value: Balance,
    top_up: Balance,
    also_paid: Balance,
    nonce: Nonce,
) {
    let mut fee = None;
    for record in System::events() {
        match record.event {
            RuntimeEvent::Revive(pallet_revive::Event::EthExtrinsicRevert { dispatch_error }) => {
                panic!("payment reverted: {dispatch_error:?}")
            }
            RuntimeEvent::TransactionPayment(
                pallet_transaction_payment::Event::TransactionFeePaid {
                    who, actual_fee, ..
                },
            ) if who == *payer => fee = Some(actual_fee),
            _ => {}
        }
    }
    let fee = fee.expect("payer's fee event");
    let spent = payer_before - Balances::free_balance(payer);
    let rounding = spent
        .checked_sub(fee + value + top_up + also_paid)
        .expect("payer paid less than due");
    println!(
        "value={value} top_up={top_up} also_paid={also_paid} fee={fee} spent={spent} \
         rounding={rounding}"
    );
    assert!(rounding < MICRO_UNIT, "rounding {rounding}");
    assert_eq!(Balances::free_balance(payee), top_up + value);
    assert_eq!(System::account_nonce(payee), nonce);
    assert_eq!(System::providers(payee), 2);
}

#[test]
fn an_evm_payment_to_a_swept_signed_account_is_topped_up_below_the_ed() {
    // Below the ED: topped up, as for an account that does not exist. Exactly the ED: no top-up.
    for (value, top_up) in [
        (EXISTENTIAL_DEPOSIT - 1, EXISTENTIAL_DEPOSIT),
        (EXISTENTIAL_DEPOSIT, 0),
    ] {
        revive_ext().execute_with(|| {
            let (payer, payer_id, payee, payee_id) = swept_eth_payee();
            let before = Balances::free_balance(&payer_id);
            let pay = eth_value(&payer, 0, payee.address(), value);
            assert_eq!(Executive::apply_extrinsic(pay), Ok(Ok(())));
            assert_paid(&payer_id, before, &payee_id, value, top_up, 0, 1);
        });
    }
}

/// The case the fork's N1 condition exists for (mythos R2): the payee holds a proxy deposit, so its
/// total balance stays above 0 after it sweeps its free balance to 0. A top-up keyed on total
/// balance would skip it and the payment would revert.
#[test]
fn an_evm_payment_to_a_swept_payee_holding_a_deposit_is_topped_up() {
    revive_ext().execute_with(|| {
        let payee = Account::from_secret_key([1; 32]);
        let payee_id = payee.substrate_account();
        let payer = Account::from_secret_key([9; 32]);
        let payer_id = payer.substrate_account();
        deposit(&payer_id, 10 * UNIT);
        deposit(&payee_id, 10 * UNIT);
        let add = pallet_proxy::Call::<Runtime>::add_proxy {
            delegate: Address::Id(AccountId::new([3; 32])),
            proxy_type: Default::default(),
            delay: 0,
        };
        assert_eq!(
            Executive::apply_extrinsic(eth(&payee, 0, 10_000_000, add.into())),
            Ok(Ok(()))
        );
        let held = Balances::reserved_balance(&payee_id);
        assert!(held > 0);
        let swept = eth(&payee, 1, 2_000_000, sweep(&AccountId::new([2; 32])));
        assert_eq!(Executive::apply_extrinsic(swept), Ok(Ok(())));
        assert_eq!(Balances::free_balance(&payee_id), 0);
        assert_eq!(Balances::reserved_balance(&payee_id), held);
        assert_eq!(System::providers(&payee_id), 1);

        let value = EXISTENTIAL_DEPOSIT - 1;
        let before = Balances::free_balance(&payer_id);
        let pay = eth_value(&payer, 0, payee.address(), value);
        assert_eq!(Executive::apply_extrinsic(pay), Ok(Ok(())));
        assert_paid(
            &payer_id,
            before,
            &payee_id,
            value,
            EXISTENTIAL_DEPOSIT,
            0,
            2,
        );
        assert_eq!(Balances::reserved_balance(&payee_id), held);
    });
}

/// `CALL(gas, payee, CALLVALUE)`, reverting unless the call succeeded.
#[cfg(not(feature = "runtime-benchmarks"))]
fn forwarder(payee: sp_core::H160) -> Vec<u8> {
    let mut runtime = vec![0x60, 0x00, 0x60, 0x00, 0x60, 0x00, 0x60, 0x00, 0x34, 0x73];
    runtime.extend_from_slice(payee.as_bytes());
    runtime.extend_from_slice(&[0x5a, 0xf1, 0x60, 0x28, 0x57, 0x60, 0x00, 0x60, 0x00, 0xfd]);
    runtime.extend_from_slice(&[0x5b, 0x00]);
    assert_eq!(runtime[0x28], 0x5b, "JUMPI target");
    evm_initcode(&runtime)
}

// Root deploys through the funded ReviveRootDeployer; benchmark builds refuse Root deploys.
#[cfg(not(feature = "runtime-benchmarks"))]
#[test]
fn a_contract_payment_to_a_swept_signed_account_is_topped_up() {
    revive_ext().execute_with(|| {
        let (payer, payer_id, payee, payee_id) = swept_eth_payee();
        let council: RuntimeOrigin =
            pallet_collective::RawOrigin::<AccountId, pallet_collective::Instance1>::Members(4, 6)
                .into();
        funded(&configs::ReviveRootDeployer::get());
        let deploy = instantiate_call(forwarder(payee.address()), 7);
        assert_ok!(ValidatorAdmission::dispatch_as_root(
            council,
            Box::new(deploy.into())
        ));
        let contract = System::events()
            .into_iter()
            .find_map(|record| match record.event {
                RuntimeEvent::Revive(pallet_revive::Event::Instantiated { contract, .. }) => {
                    Some(contract)
                }
                _ => None,
            })
            .expect("forwarder deployed");
        let value = EXISTENTIAL_DEPOSIT - 1;
        let before = Balances::free_balance(&payer_id);
        let pay = eth_value(&payer, 0, contract, value);
        assert_eq!(Executive::apply_extrinsic(pay), Ok(Ok(())));
        // stable2612 (#14151): the forwarder was instantiated without value, so it holds a
        // provider but no ED; the value it receives first makes the origin pay its ED, which
        // stays on the contract. The payee's top-up is the second ED.
        let contract_id =
            <<Runtime as pallet_revive::Config>::AddressMapper as pallet_revive::AddressMapper<
                Runtime,
            >>::to_account_id(&contract);
        assert_eq!(Balances::free_balance(&contract_id), EXISTENTIAL_DEPOSIT);
        assert_paid(
            &payer_id,
            before,
            &payee_id,
            value,
            EXISTENTIAL_DEPOSIT,
            EXISTENTIAL_DEPOSIT,
            1,
        );
    });
}

// EIP-7702 at relaunch (owner decision 2026-12-27): one authorization, this chain's id, nonce >= 1.
// The end-to-end shapes, through the real extensions and revive's authorization processing.

/// Root deploys claude_reviewer's probe contract `SSTORE(0, 0x2a); LOG0(0, 0); STOP` and returns
/// its address: the delegation target of the tests below.
#[cfg(not(feature = "runtime-benchmarks"))]
fn deploy_probe_target() -> sp_core::H160 {
    let council: RuntimeOrigin =
        pallet_collective::RawOrigin::<AccountId, pallet_collective::Instance1>::Members(4, 6)
            .into();
    funded(&configs::ReviveRootDeployer::get());
    let runtime = vec![
        0x60, 0x2a, 0x60, 0x00, 0x55, 0x60, 0x00, 0x60, 0x00, 0xa0, 0x00,
    ];
    assert_ok!(ValidatorAdmission::dispatch_as_root(
        council,
        Box::new(instantiate_call(evm_initcode(&runtime), 9).into())
    ));
    System::events()
        .into_iter()
        .find_map(|record| match record.event {
            RuntimeEvent::Revive(pallet_revive::Event::Instantiated { contract, .. }) => {
                Some(contract)
            }
            _ => None,
        })
        .expect("target deployed")
}

#[cfg(not(feature = "runtime-benchmarks"))]
/// An authorization by the key `secret` for `chain_id`, delegating to `address` at `nonce`.
fn signed_authorization(
    secret: [u8; 32],
    chain_id: u64,
    address: sp_core::H160,
    nonce: u64,
) -> pallet_revive::evm::AuthorizationListEntry {
    use sp_core::{Pair as _, U256};
    let mut auth = pallet_revive::evm::AuthorizationListEntry {
        chain_id: chain_id.into(),
        address,
        nonce: nonce.into(),
        ..Default::default()
    };
    let mut message = vec![0x05];
    message.extend_from_slice(&auth.rlp_encode_unsigned());
    let pair = sp_core::ecdsa::Pair::from_seed(&secret);
    let signature = pair.sign_prehashed(&sp_io::hashing::keccak_256(&message));
    let sig: &[u8] = signature.as_ref();
    auth.r = U256::from_big_endian(&sig[..32]);
    auth.s = U256::from_big_endian(&sig[32..64]);
    auth.y_parity = U256::from(sig[64]);
    auth
}

#[cfg(not(feature = "runtime-benchmarks"))]
/// The signed payload of a type-4 transaction from `sender` at `nonce` to `to`, carrying
/// `authorization_list`.
fn type4_payload(
    sender: &Account,
    nonce: u64,
    to: sp_core::H160,
    authorization_list: Vec<pallet_revive::evm::AuthorizationListEntry>,
) -> Vec<u8> {
    let tx = pallet_revive::evm::Transaction7702Unsigned {
        chain_id: <Runtime as pallet_revive::Config>::ChainId::get().into(),
        nonce: nonce.into(),
        gas: 10_000_000_000u64.into(),
        max_fee_per_gas: Revive::evm_base_fee(),
        to,
        authorization_list,
        ..Default::default()
    };
    sender
        .sign_transaction(TransactionUnsigned::Transaction7702Unsigned(tx))
        .signed_payload()
}

#[cfg(not(feature = "runtime-benchmarks"))]
fn bare_eth(payload: Vec<u8>) -> UncheckedExtrinsic {
    // Each type-4 transaction here reserves a large weight (gas 10^10); start every one in an
    // empty block so several fit in one test.
    frame_system::BlockWeight::<Runtime>::kill();
    generic::UncheckedExtrinsic::new_bare(
        pallet_revive::Call::<Runtime>::eth_transact { payload }.into(),
    )
    .into()
}

#[cfg(not(feature = "runtime-benchmarks"))]
/// Applies `payload` through revive's own conversion (`ReviveEthExtra`), that is, without this
/// runtime's authorization walk: the in-test negative control for the walk's rules.
fn apply_without_the_walk(payload: Vec<u8>) -> sp_runtime::ApplyExtrinsicResult {
    use sp_runtime::traits::Applyable;
    let len = bare_eth(payload.clone()).encoded_size();
    let checked =
        <ReviveEthExtra as pallet_revive::evm::runtime::EthExtra>::try_into_checked_extrinsic(
            &payload, len,
        )?;
    let info = checked.get_dispatch_info();
    checked
        .apply::<Runtime>(&info, len)
        .map(|result| result.map(|_| ()).map_err(|e| e.error))
}

#[cfg(not(feature = "runtime-benchmarks"))]
fn delegation_of(address: sp_core::H160) -> Option<sp_core::H160> {
    pallet_revive::AccountInfo::<Runtime>::get_delegation_target(&address)
}

/// A relayer's delegation of a never-used account (authorization nonce 0) is admitted: claude_reviewer's
/// probe from the port-pin-b R8, an outsider signing an authorization for Foundation code and a
/// second outsider submitting it, now applies. The account carries the delegation, its own slot 0
/// is 0x2a, and its nonce has moved 0 -> 1 without the `KeepSignedAccounts` pin. What keeps it
/// is revive's account-entry deposit, held on it and charged to the relayer (the consumer
/// reference below), not the pin (decision A′, 2026-12-27; see
/// `a_delegated_account_keeps_its_nonce_so_its_authorization_cannot_be_replayed`).
#[cfg(not(feature = "runtime-benchmarks"))]
#[test]
fn a_relayed_delegation_of_a_never_used_account_is_admitted() {
    revive_ext().execute_with(|| {
        let target = deploy_probe_target();
        let secret = [0x77u8; 32];
        let authority = Account::from_secret_key(secret);
        let payer = Account::from_secret_key([9; 32]);
        funded(&payer.substrate_account());
        let foundation = pallet_collective::Members::<Runtime, pallet_collective::Instance1>::get();
        assert!(!foundation.contains(&authority.substrate_account()));
        assert!(!foundation.contains(&payer.substrate_account()));
        let chain_id: u64 = <Runtime as pallet_revive::Config>::ChainId::get();
        let auth = signed_authorization(secret, chain_id, target, 0);
        let payload = type4_payload(&payer, 0, authority.address(), vec![auth]);

        assert_eq!(Executive::apply_extrinsic(bare_eth(payload)), Ok(Ok(())));
        assert_eq!(delegation_of(authority.address()), Some(target));
        let mut slot = vec![0u8; 32];
        slot[31] = 0x2a;
        assert_eq!(
            Revive::get_storage(authority.address(), [0; 32]),
            Ok(Some(slot))
        );
        let account = frame_system::Account::<Runtime>::get(authority.substrate_account());
        assert_eq!(account.nonce, 1, "the authorization moved the nonce 0 -> 1");
        assert_eq!(account.providers, 1, "without the signer pin");
        assert_eq!(account.consumers, 1, "the deposit hold keeps the account");
    });
}

/// (A) leaves an account's own first delegation open (architect a): a fresh account's own type-4
/// transaction (transaction nonce 0) carries its own authorization at nonce 1, because
/// `CheckNonce` has used the transaction's nonce by the time revive reads the authority's. It is
/// admitted, the delegation is set, the call through it runs the target's code against the
/// account's own storage, and the account is pinned by `KeepSignedAccounts`: a sweep leaves it in
/// place with its nonce. A revocation (address 0) at the next nonce clears the delegation.
#[cfg(not(feature = "runtime-benchmarks"))]
#[test]
fn an_account_delegates_itself_in_its_first_transaction_and_revokes() {
    revive_ext().execute_with(|| {
        let target = deploy_probe_target();
        let secret = [0x78u8; 32];
        let authority = Account::from_secret_key(secret);
        let id = authority.substrate_account();
        funded(&id);
        let chain_id: u64 = <Runtime as pallet_revive::Config>::ChainId::get();
        let providers = frame_system::Account::<Runtime>::get(&id).providers;
        assert_eq!(System::account_nonce(&id), 0);

        let auth = signed_authorization(secret, chain_id, target, 1);
        let first = type4_payload(&authority, 0, authority.address(), vec![auth]);
        assert_eq!(Executive::apply_extrinsic(bare_eth(first)), Ok(Ok(())));
        assert_eq!(delegation_of(authority.address()), Some(target));
        let mut slot = vec![0u8; 32];
        slot[31] = 0x2a;
        assert_eq!(
            Revive::get_storage(authority.address(), [0; 32]),
            Ok(Some(slot))
        );
        let account = frame_system::Account::<Runtime>::get(&id);
        assert_eq!(
            account.nonce, 2,
            "the transaction's nonce, then the authorization's"
        );
        assert_eq!(
            account.providers,
            providers + 1,
            "pinned by its first signature"
        );

        // A sweep cannot reap it: the pin keeps the account and its nonce.
        let elsewhere = Account::from_secret_key([0x79; 32]).substrate_account();
        let _ = sp_runtime::traits::Dispatchable::dispatch(
            sweep(&elsewhere),
            RuntimeOrigin::signed(id.clone()),
        );
        assert!(System::account_exists(&id));
        assert_eq!(System::account_nonce(&id), 2);

        // Revocation: address 0 at the account's next nonce, in its own transaction.
        funded(&id);
        let revoke = signed_authorization(secret, chain_id, sp_core::H160::zero(), 3);
        let second = type4_payload(&authority, 2, elsewhere_address(), vec![revoke]);
        assert_eq!(Executive::apply_extrinsic(bare_eth(second)), Ok(Ok(())));
        assert_eq!(delegation_of(authority.address()), None, "cleared");
        assert_eq!(System::account_nonce(&id), 4);
    });
}

#[cfg(not(feature = "runtime-benchmarks"))]
fn elsewhere_address() -> sp_core::H160 {
    sp_core::H160::repeat_byte(0x11)
}

/// With properly signed authorizations, the block refuses two of them, chain id 0 and a foreign
/// chain id with `Invalid(Call)` when it applies the transaction; revive alone would apply each
/// (the NC, through its own conversion): two delegations, the chain-0 one (replayable from any
/// chain), and the foreign one skipped silently.
#[cfg(not(feature = "runtime-benchmarks"))]
#[test]
fn authorization_rules_hold_when_the_block_applies_the_transaction() {
    revive_ext().execute_with(|| {
        let target = deploy_probe_target();
        let chain_id: u64 = <Runtime as pallet_revive::Config>::ChainId::get();
        let cases: [(&str, [u8; 32], Vec<(u64, u64)>); 3] = [
            (
                "two authorizations",
                [0x81; 32],
                vec![(chain_id, 1), (chain_id, 2)],
            ),
            ("chain id 0", [0x82; 32], vec![(0, 1)]),
            ("a foreign chain id", [0x83; 32], vec![(chain_id + 1, 1)]),
        ];
        for (what, secret, auths) in cases {
            let sender = Account::from_secret_key(secret);
            funded(&sender.substrate_account());
            let list = auths
                .iter()
                .map(|(chain, nonce)| signed_authorization(secret, *chain, target, *nonce))
                .collect();
            let payload = type4_payload(&sender, 0, elsewhere_address(), list);
            assert_eq!(
                Executive::apply_extrinsic(bare_eth(payload.clone())),
                Err(InvalidTransaction::Call.into()),
                "{what}"
            );
            assert_eq!(
                delegation_of(sender.address()),
                None,
                "{what}: nothing delegated"
            );
            assert_eq!(apply_without_the_walk(payload), Ok(Ok(())), "NC {what}");
        }
    });
}

/// The invariant that replaces a nonce-0 rule (decision A′, 2026-12-27),
/// on the real path: a relayer delegates a never-used account (authorization nonce 0), so its
/// nonce moves 0 -> 1 without the `KeepSignedAccounts` pin, and the delegation is revoked
/// (relayed, at nonce 1). The account still cannot be reaped: revive keeps it `DelegatedEOA`
/// after a revocation, with the deposit for its account entry held on it (`StorageDepositReserve`,
/// charged to the payer), and a hold is a consumer reference. A sweep leaves the existential
/// deposit and the nonce, so the original nonce-0 authorization no longer matches and a third
/// party's replay of it delegates nothing.
///
/// **This test is the guard.** It fails if
/// - revive ever releases a `DelegatedEOA`'s account-entry deposit (on a revocation or
///   otherwise), or
/// - `StorageDepositPerItem` / `StorageDepositPerByte` (revive's `DepositPerItem` /
///   `DepositPerByte`) become zero (also a compile-time assertion in `configs`).
///
/// If it ever fails, reinstate the nonce-0 rule in `authorization_list_refused`, or pin the
/// authority in `process_authorizations` (an SDK hook): see `docs/eip7702.md`.
#[cfg(not(feature = "runtime-benchmarks"))]
#[test]
fn a_delegated_account_keeps_its_nonce_so_its_authorization_cannot_be_replayed() {
    revive_ext().execute_with(|| {
        let target = deploy_probe_target();
        let secret = [0x90u8; 32];
        let authority = Account::from_secret_key(secret);
        let id = authority.substrate_account();
        let relayer = Account::from_secret_key([0x91; 32]);
        let third = Account::from_secret_key([0x92; 32]);
        funded(&relayer.substrate_account());
        funded(&third.substrate_account());
        let chain_id: u64 = <Runtime as pallet_revive::Config>::ChainId::get();
        let original = signed_authorization(secret, chain_id, target, 0);

        let delegate = type4_payload(&relayer, 0, elsewhere_address(), vec![original.clone()]);
        assert_eq!(Executive::apply_extrinsic(bare_eth(delegate)), Ok(Ok(())));
        assert_eq!(delegation_of(authority.address()), Some(target));
        let account = frame_system::Account::<Runtime>::get(&id);
        assert_eq!(
            (account.nonce, account.providers),
            (1, 1),
            "unpinned at nonce 1"
        );

        let revocation = signed_authorization(secret, chain_id, sp_core::H160::zero(), 1);
        let revoke = type4_payload(&relayer, 1, elsewhere_address(), vec![revocation]);
        assert_eq!(Executive::apply_extrinsic(bare_eth(revoke)), Ok(Ok(())));
        assert_eq!(delegation_of(authority.address()), None, "revoked");
        let held = pallet_balances::Holds::<Runtime>::get(&id);
        let deposit = held
            .iter()
            .find(|h| {
                h.id == RuntimeHoldReason::Revive(pallet_revive::HoldReason::StorageDepositReserve)
            })
            .map(|h| h.amount)
            .unwrap_or_default();
        println!(
            "after the revocation: {:?}; account-entry deposit held {deposit} planck",
            frame_system::Account::<Runtime>::get(&id)
        );
        assert!(
            deposit > 0,
            "the account entry's deposit stays held after the revocation"
        );

        let sink = Account::from_secret_key([0x93; 32]).substrate_account();
        assert_ok!(sp_runtime::traits::Dispatchable::dispatch(
            sweep(&sink),
            RuntimeOrigin::signed(id.clone())
        ));
        assert!(
            System::account_exists(&id),
            "the hold keeps the account: not reaped"
        );
        assert_eq!(System::account_nonce(&id), 2, "its nonce stays");

        let replay = type4_payload(&third, 0, elsewhere_address(), vec![original]);
        assert_eq!(
            Executive::apply_extrinsic(bare_eth(replay)),
            Ok(Ok(())),
            "applies; revive skips the stale tuple"
        );
        assert_eq!(
            delegation_of(authority.address()),
            None,
            "the nonce-0 authorization no longer matches the account's nonce"
        );
    });
}

/// Decision A″ (2026-12-27): a relayed revocation (address 0) at nonce 0 is refused with
/// `Invalid(Call)`. On a never-used account it revokes nothing, and revive records nothing for it
/// (no `DelegatedEOA` entry, no deposit) while it still moves the nonce 0 -> 1 without the
/// `KeepSignedAccounts` pin. The NC, through revive's own conversion, plays the replay that opens:
/// the clear applies (nonce 1, no consumer); the account's own transfer at nonce 1 runs 1 -> 2 and
/// is not pinned; a sweep reaps the account (nonce 0); once it is funded again, a third party
/// replays the clear (0 -> 1) and then the account's old nonce-1 transfer, which pays out again.
#[cfg(not(feature = "runtime-benchmarks"))]
#[test]
fn a_relayed_revocation_at_nonce_0_is_refused() {
    revive_ext().execute_with(|| {
        let secret = [0xa0u8; 32];
        let authority = Account::from_secret_key(secret);
        let id = authority.substrate_account();
        let relayer = Account::from_secret_key([0xa1; 32]);
        let third = Account::from_secret_key([0xa2; 32]);
        funded(&relayer.substrate_account());
        funded(&third.substrate_account());
        let chain_id: u64 = <Runtime as pallet_revive::Config>::ChainId::get();
        let clear = signed_authorization(secret, chain_id, sp_core::H160::zero(), 0);

        let relayed = type4_payload(&relayer, 0, elsewhere_address(), vec![clear.clone()]);
        assert_eq!(
            Executive::apply_extrinsic(bare_eth(relayed.clone())),
            Err(InvalidTransaction::Call.into()),
            "the relayed nonce-0 revocation is refused before dispatch"
        );
        assert_eq!(System::account_nonce(&id), 0, "nothing moved");

        // NC: without the walk, revive applies it and records nothing but the nonce.
        assert_eq!(apply_without_the_walk(relayed), Ok(Ok(())));
        let account = frame_system::Account::<Runtime>::get(&id);
        assert_eq!(
            (account.nonce, account.providers, account.consumers),
            (1, 1, 0),
            "nonce 1, no pin, no hold"
        );
        assert_eq!(delegation_of(authority.address()), None);

        // The account's own transfer at nonce 1 (1 -> 2) is not pinned.
        deposit(&id, 1_000 * UNIT);
        let payee = Account::from_secret_key([0xa3; 32]).substrate_account();
        let payee_address = Account::from_secret_key([0xa3; 32]).address();
        let old_transfer = eth_value(&authority, 1, payee_address, 10 * UNIT);
        let paid_before = Balances::free_balance(&payee);
        frame_system::BlockWeight::<Runtime>::kill();
        assert_eq!(Executive::apply_extrinsic(old_transfer.clone()), Ok(Ok(())));
        // The first payment also tops the new payee up to the existential deposit.
        assert!(Balances::free_balance(&payee) - paid_before >= 10 * UNIT);
        let account = frame_system::Account::<Runtime>::get(&id);
        assert_eq!(
            (account.nonce, account.providers),
            (2, 1),
            "still unpinned at nonce 2"
        );

        // A sweep reaps it: the nonce is back to 0.
        let sink = Account::from_secret_key([0xa4; 32]).substrate_account();
        assert_ok!(sp_runtime::traits::Dispatchable::dispatch(
            sweep(&sink),
            RuntimeOrigin::signed(id.clone())
        ));
        assert!(!System::account_exists(&id), "reaped");
        assert_eq!(System::account_nonce(&id), 0);

        // Funded again, the replay: the clear (0 -> 1), then the old nonce-1 transfer.
        deposit(&id, 1_000 * UNIT);
        let replayed = type4_payload(&third, 0, elsewhere_address(), vec![clear]);
        assert_eq!(apply_without_the_walk(replayed), Ok(Ok(())));
        assert_eq!(System::account_nonce(&id), 1);
        let paid_before = Balances::free_balance(&payee);
        frame_system::BlockWeight::<Runtime>::kill();
        assert_eq!(Executive::apply_extrinsic(old_transfer), Ok(Ok(())));
        assert_eq!(
            Balances::free_balance(&payee) - paid_before,
            10 * UNIT,
            "without the rule, the account's old transfer pays out a second time"
        );
    });
}

/// A′ rests on this arm (architect, 2026-12-27): a relayed nonce-0 delegation to an address with
/// no code still creates the `DelegatedEOA` entry and holds its account-entry deposit, so the
/// account is never reaped. revive keeps the entry deposit charged whatever the target is; only
/// the code lockup depends on the target having code.
#[cfg(not(feature = "runtime-benchmarks"))]
#[test]
fn a_relayed_delegation_to_a_non_contract_address_is_held() {
    revive_ext().execute_with(|| {
        let secret = [0xb0u8; 32];
        let authority = Account::from_secret_key(secret);
        let id = authority.substrate_account();
        let relayer = Account::from_secret_key([0xb1; 32]);
        funded(&relayer.substrate_account());
        let chain_id: u64 = <Runtime as pallet_revive::Config>::ChainId::get();
        let no_code = sp_core::H160::repeat_byte(0x55);
        assert!(Revive::code(&no_code).is_empty(), "the target has no code");
        let auth = signed_authorization(secret, chain_id, no_code, 0);
        let payload = type4_payload(&relayer, 0, elsewhere_address(), vec![auth]);

        assert_eq!(Executive::apply_extrinsic(bare_eth(payload)), Ok(Ok(())));
        assert_eq!(delegation_of(authority.address()), Some(no_code));
        let held: Balance = pallet_balances::Holds::<Runtime>::get(&id)
            .iter()
            .filter(|h| {
                h.id == RuntimeHoldReason::Revive(pallet_revive::HoldReason::StorageDepositReserve)
            })
            .map(|h| h.amount)
            .sum();
        let account = frame_system::Account::<Runtime>::get(&id);
        println!("delegated to a non-contract address: {account:?}; deposit held {held} planck");
        assert!(held > 0, "the account-entry deposit is held");
        assert_eq!((account.nonce, account.consumers), (1, 1));

        let sink = Account::from_secret_key([0xb2; 32]).substrate_account();
        assert_ok!(sp_runtime::traits::Dispatchable::dispatch(
            sweep(&sink),
            RuntimeOrigin::signed(id.clone())
        ));
        assert!(
            System::account_exists(&id),
            "the hold keeps the account: not reaped"
        );
        assert_eq!(System::account_nonce(&id), 1);
    });
}

/// The transactions the envelope rule is tested on, each a plain call from `sender` at nonce 0
/// to an address with no code: legacy; EIP-2930 with an access list; EIP-1559 with an empty one
/// and with one; EIP-7702 (which also delegates a fresh authority) with one. Also a legacy and an
/// EIP-1559 create (`to` empty), for the `to` field's encoding.
#[cfg(not(feature = "runtime-benchmarks"))]
fn payload_of_each_type(sender: &Account) -> Vec<(&'static str, Vec<u8>)> {
    let chain_id: u64 = <Runtime as pallet_revive::Config>::ChainId::get();
    let to = sp_core::H160::repeat_byte(0x66);
    let fee = Revive::evm_base_fee();
    let gas = sp_core::U256::from(10_000_000_000u64);
    // Two entries: one with storage keys, one without (an empty key list, for the
    // string-in-a-list-position copy).
    let access_list = vec![
        pallet_revive::evm::AccessListEntry {
            address: sp_core::H160::repeat_byte(0x68),
            storage_keys: vec![
                sp_core::H256::repeat_byte(0x01),
                sp_core::H256::repeat_byte(0x02),
            ],
        },
        pallet_revive::evm::AccessListEntry {
            address: sp_core::H160::repeat_byte(0x69),
            storage_keys: Vec::new(),
        },
    ];
    let legacy = pallet_revive::evm::TransactionLegacyUnsigned {
        chain_id: Some(chain_id.into()),
        gas,
        gas_price: fee,
        to: Some(to),
        ..Default::default()
    };
    let eip2930 = pallet_revive::evm::Transaction2930Unsigned {
        chain_id: chain_id.into(),
        gas,
        gas_price: fee,
        to: Some(to),
        access_list: access_list.clone(),
        ..Default::default()
    };
    let eip1559 = |access_list| Transaction1559Unsigned {
        chain_id: chain_id.into(),
        gas,
        gas_price: fee,
        max_fee_per_gas: fee,
        to: Some(to),
        access_list,
        ..Default::default()
    };
    let authority = [0xc0u8; 32];
    let eip7702 = pallet_revive::evm::Transaction7702Unsigned {
        chain_id: chain_id.into(),
        gas,
        max_fee_per_gas: fee,
        to,
        access_list: access_list.clone(),
        authorization_list: vec![signed_authorization(
            authority,
            chain_id,
            sp_core::H160::repeat_byte(0x67),
            0,
        )],
        ..Default::default()
    };
    let legacy_create = pallet_revive::evm::TransactionLegacyUnsigned {
        to: None,
        ..legacy.clone()
    };
    let eip1559_create = Transaction1559Unsigned {
        to: None,
        ..eip1559(Vec::new())
    };
    let sign = |tx| sender.sign_transaction(tx).signed_payload();
    vec![
        (
            "legacy",
            sign(TransactionUnsigned::TransactionLegacyUnsigned(legacy)),
        ),
        (
            "EIP-2930",
            sign(TransactionUnsigned::Transaction2930Unsigned(eip2930)),
        ),
        (
            "EIP-1559, empty access list",
            sign(TransactionUnsigned::Transaction1559Unsigned(eip1559(
                Vec::new(),
            ))),
        ),
        (
            "EIP-1559",
            sign(TransactionUnsigned::Transaction1559Unsigned(eip1559(
                access_list,
            ))),
        ),
        (
            "EIP-7702",
            sign(TransactionUnsigned::Transaction7702Unsigned(eip7702)),
        ),
        (
            "legacy create",
            sign(TransactionUnsigned::TransactionLegacyUnsigned(
                legacy_create,
            )),
        ),
        (
            "EIP-1559 create",
            sign(TransactionUnsigned::Transaction1559Unsigned(eip1559_create)),
        ),
    ]
}

/// The fee `who` paid in this block's events.
#[cfg(not(feature = "runtime-benchmarks"))]
fn fee_paid_by(who: &AccountId) -> Balance {
    System::events()
        .into_iter()
        .find_map(|record| match record.event {
            RuntimeEvent::TransactionPayment(
                pallet_transaction_payment::Event::TransactionFeePaid {
                    who: payer,
                    actual_fee,
                    ..
                },
            ) if payer == *who => Some(actual_fee),
            _ => None,
        })
        .expect("the payer's fee event")
}

/// `payload` (a type byte, if any, then one RLP list) with its list's items `inner` re-framed:
/// `extra` added inside the list after the last field, then `after` after the list.
#[cfg(not(feature = "runtime-benchmarks"))]
fn reframed(payload: &[u8], inner: &[u8], extra: &[u8], after: &[u8]) -> Vec<u8> {
    let mut list = pallet_revive::evm::rlp::RlpStream::new_list(1);
    list.append_raw(&[inner, extra].concat(), 1);
    let kind = if payload[0] <= 0x7f {
        &payload[..1]
    } else {
        &payload[..0]
    };
    [kind, &list.out()[..], after].concat()
}

/// An RLP list over `items`, then `extra` inside it after the last item.
#[cfg(not(feature = "runtime-benchmarks"))]
fn list_of(items: &[&[u8]], extra: &[u8]) -> Vec<u8> {
    let mut list = pallet_revive::evm::rlp::RlpStream::new_list(1);
    list.append_raw(&[&items.concat()[..], extra].concat(), 1);
    list.out().to_vec()
}

/// Every way of changing an exact payload's bytes without changing what revive decodes from it.
#[cfg(not(feature = "runtime-benchmarks"))]
fn tampered(exact: &[u8]) -> Vec<(&'static str, Vec<u8>)> {
    use pallet_revive::evm::rlp::Rlp;
    let list = if exact[0] <= 0x7f { &exact[1..] } else { exact };
    let info = Rlp::new(list).payload_info().expect("an RLP list");
    let inner = &list[info.header_len..];
    let last = Rlp::new(list).iter().last().expect("fields").as_raw().len();
    let (head, tail) = inner.split_at(inner.len() - last);
    let mut copies = vec![
        ("one byte after the list", [exact, &[0x00][..]].concat()),
        ("4 KiB after the list", [exact, &[0x5a; 4096][..]].concat()),
        (
            "a list header that leaves out the last field",
            reframed(exact, head, &[], tail),
        ),
        (
            "an extra item in the list",
            reframed(exact, inner, &[0x80], &[]),
        ),
        (
            "a byte in the list that is not an item",
            reframed(exact, inner, &[0xf8], &[]),
        ),
    ];
    let fields: Vec<&[u8]> = Rlp::new(list).iter().map(|field| field.as_raw()).collect();
    // A create's empty `to` (field 3 of legacy, 4 of EIP-2930, 5 of EIP-1559) as an empty list,
    // which revive's `is_empty` reads the same way.
    let to = match exact[0] {
        pallet_revive::evm::TYPE_EIP2930 => Some(4),
        pallet_revive::evm::TYPE_EIP1559 => Some(5),
        kind if kind > 0x7f => Some(3),
        _ => None,
    };
    if let Some(to) = to.filter(|to| fields[*to] == [0x80]) {
        let mut inner = fields.clone();
        inner[to] = &[0xc0];
        copies.push((
            "`to` as an empty list",
            reframed(exact, &inner.concat(), &[], &[]),
        ));
    }
    // A typed transaction's `y_parity` (the third field from the end) plus 27, which the signer
    // recovery reads as the same recovery id.
    if exact[0] <= 0x7f {
        let y_parity = fields.len() - 3;
        let shifted: &[u8] = match fields[y_parity] {
            [0x80] => &[0x1b],
            [0x01] => &[0x1c],
            other => panic!("a y_parity of {other:?}"),
        };
        let mut inner = fields.clone();
        inner[y_parity] = shifted;
        copies.push((
            "`y_parity` + 27",
            reframed(exact, &inner.concat(), &[], &[]),
        ));
    }
    // The access list: field 7 of an EIP-2930 transaction, field 8 of the other typed ones.
    let index = match exact[0] {
        pallet_revive::evm::TYPE_EIP2930 => 7,
        kind if kind <= 0x7f => 8,
        _ => return copies,
    };
    let with_access_list = |access_list: Vec<u8>| {
        let mut inner = fields.clone();
        inner[index] = &access_list;
        reframed(exact, &inner.concat(), &[], &[])
    };
    let access = Rlp::new(fields[index]);
    let entries: Vec<&[u8]> = access.iter().map(|entry| entry.as_raw()).collect();
    copies.push((
        "an unreadable tail in the access list",
        with_access_list(list_of(&entries, &[0xf8])),
    ));
    // A string where a list belongs: revive's `list_at` reads the empty string as an empty list.
    if fields[index] == [0xc0] {
        copies.push((
            "the empty access list as a string",
            with_access_list(vec![0x80]),
        ));
    }
    if let Some(position) = access
        .iter()
        .position(|entry| entry.at(1).is_ok_and(|keys| keys.as_raw() == [0xc0]))
    {
        let entry = access.at(position).expect("entry");
        let replaced = list_of(&[entry.at(0).expect("address").as_raw(), &[0x80]], &[]);
        let mut items: Vec<&[u8]> = entries.clone();
        items[position] = &replaced;
        copies.push((
            "an empty storage-key list as a string",
            with_access_list(list_of(&items, &[])),
        ));
    }
    if let Some(entry) = access.iter().next() {
        let address = entry.at(0).expect("address").as_raw();
        let keys = entry.at(1).expect("keys");
        let key_items: Vec<&[u8]> = keys.iter().map(|key| key.as_raw()).collect();
        // The first entry replaced by `first`, the others kept.
        let first_replaced = |first: Vec<u8>| {
            let mut items: Vec<&[u8]> = entries.clone();
            items[0] = &first;
            with_access_list(list_of(&items, &[]))
        };
        copies.push((
            "an extra item in an access-list entry",
            first_replaced(list_of(&[address, keys.as_raw()], &[0x80])),
        ));
        copies.push((
            "an unreadable tail in a storage-key list",
            first_replaced(list_of(&[address, &list_of(&key_items, &[0xf8])], &[])),
        ));
    }
    copies
}

/// An `eth_transact` payload must be exactly its transaction's envelope, for every transaction
/// type (found in review of !204, pre-existing).
///
/// Revive's decode:
/// - ignores bytes after the list, and items or junk inside the list after the last field;
/// - reads past a list header that declares too few bytes;
/// - drops an unreadable tail inside the access list, an access-list entry or a storage-key list,
///   and an entry's items after the storage keys (found in review of this change);
/// - reads a create's empty `to` as empty whether it is the empty string or the empty list (found
///   in review of this change);
/// - recovers a typed transaction's signer with a `y_parity` of 27 or 28 as with 0 or 1 (found in
///   review of this change);
/// - recovers the signer from the decoded fields.
///
/// So each tampered copy is the same signed transaction under another extrinsic hash, and a
/// longer copy is a larger length, which the signer pays as length fee. Every tampered copy is
/// refused in validation and when a block applies it; the exact payload is admitted and applies.
///
/// NC: through revive's own conversion (`apply_without_the_walk`, without this runtime's checks),
/// each tampered copy applies and moves the nonce, and its length fee follows its length: a longer
/// copy costs the signer more than the exact payload. The re-framed header that leaves out the
/// last field is as long as the exact payload or a byte shorter, and costs the same or less.
#[cfg(not(feature = "runtime-benchmarks"))]
#[test]
fn an_eth_payload_must_be_exactly_its_envelope() {
    let sender = Account::from_secret_key([0xc1; 32]);
    let who = sender.substrate_account();
    // Signed outside any block: the fee and the chain id come from the runtime's genesis.
    let payloads = revive_ext().execute_with(|| payload_of_each_type(&sender));
    for (kind, exact) in payloads {
        let exact_fee = revive_ext().execute_with(|| {
            funded(&who);
            for (how, copy) in tampered(&exact) {
                assert_eq!(
                    Executive::validate_transaction(
                        TransactionSource::External,
                        bare_eth(copy.clone()),
                        System::block_hash(0),
                    ),
                    Err(InvalidTransaction::Call.into()),
                    "{kind}, {how}: validation"
                );
                assert_eq!(
                    Executive::apply_extrinsic(bare_eth(copy)),
                    Err(InvalidTransaction::Call.into()),
                    "{kind}, {how}: block application"
                );
            }
            assert_eq!(System::account_nonce(&who), 0, "{kind}: nothing applied");
            assert!(
                Executive::validate_transaction(
                    TransactionSource::External,
                    bare_eth(exact.clone()),
                    System::block_hash(0),
                )
                .is_ok(),
                "{kind}: the exact payload is admitted"
            );
            assert_eq!(
                Executive::apply_extrinsic(bare_eth(exact.clone())),
                Ok(Ok(())),
                "{kind}"
            );
            assert_eq!(System::account_nonce(&who), 1, "{kind}");
            fee_paid_by(&who)
        });
        for (how, copy) in tampered(&exact) {
            assert_ne!(
                copy, exact,
                "{kind}, {how}: other bytes, so another extrinsic hash"
            );
            let length = copy.len().cmp(&exact.len());
            revive_ext().execute_with(|| {
                funded(&who);
                assert_eq!(
                    apply_without_the_walk(copy),
                    Ok(Ok(())),
                    "NC {kind}, {how}: revive applies the copy"
                );
                assert_eq!(System::account_nonce(&who), 1, "NC {kind}, {how}");
                let fee = fee_paid_by(&who);
                println!(
                    "NC {kind}, {how}: fee {fee} planck against {exact_fee} for the exact payload"
                );
                // The length fee follows the copy's length: more for a longer copy, the same for one
                // as long, less for a shorter one (a short header can drop a length byte).
                assert_eq!(
                    fee.cmp(&exact_fee),
                    length,
                    "NC {kind}, {how}: the fee follows the length"
                );
            });
        }
    }
}

/// A legacy call from `sender` at nonce 0 for `chain_id` (`None`: unprotected), with gas `gas`.
#[cfg(not(feature = "runtime-benchmarks"))]
fn legacy_for(sender: &Account, chain_id: Option<u64>, gas: u64) -> Vec<u8> {
    let tx = pallet_revive::evm::TransactionLegacyUnsigned {
        chain_id: chain_id.map(Into::into),
        gas: gas.into(),
        gas_price: Revive::evm_base_fee(),
        to: Some(sp_core::H160::repeat_byte(0x66)),
        ..Default::default()
    };
    sender
        .sign_transaction(TransactionUnsigned::TransactionLegacyUnsigned(tx))
        .signed_payload()
}

/// A legacy transaction's `v` (field 6), as a number.
#[cfg(not(feature = "runtime-benchmarks"))]
fn legacy_v(payload: &[u8]) -> u64 {
    let v = pallet_revive::evm::rlp::Rlp::new(payload)
        .at(6)
        .expect("v")
        .data()
        .expect("a string")
        .to_vec();
    v.iter().fold(0u64, |acc, b| (acc << 8) | u64::from(*b))
}

/// A legacy transaction must be EIP-155-protected for this chain (owner decision 2026-12-27).
/// - Unprotected transactions, `v` = 27 and `v` = 28, are refused in validation and when a block
///   applies them, and the nonce stays 0.
/// - A legacy transaction for another chain id is refused the same way.
/// - One for this chain id is admitted and applies.
///
/// NC: through revive's own conversion (`apply_without_the_walk`), an unprotected transaction
/// applies and moves the nonce, so the refusal is this runtime's. The foreign chain id is refused
/// by revive too.
#[cfg(not(feature = "runtime-benchmarks"))]
#[test]
fn a_legacy_transaction_must_be_protected_for_this_chain() {
    let sender = Account::from_secret_key([0xc3; 32]);
    let who = sender.substrate_account();
    let chain_id: u64 = revive_ext().execute_with(<Runtime as pallet_revive::Config>::ChainId::get);
    // Unprotected, signed until both recovery ids have appeared: v = 27 and v = 28.
    let unprotected: Vec<(u64, Vec<u8>)> = revive_ext().execute_with(|| {
        let mut found: Vec<(u64, Vec<u8>)> = Vec::new();
        // Each signature's recovery id is 0 or 1 at random; 64 tries find both.
        for gas in 10_000_000_000u64..10_000_000_064 {
            let payload = legacy_for(&sender, None, gas);
            let v = legacy_v(&payload);
            if !found.iter().any(|(seen, _)| *seen == v) {
                found.push((v, payload));
            }
            if found.len() == 2 {
                break;
            }
        }
        found.sort();
        found
    });
    assert_eq!(
        unprotected.iter().map(|(v, _)| *v).collect::<Vec<_>>(),
        vec![27, 28]
    );
    let (foreign, own) = revive_ext().execute_with(|| {
        (
            legacy_for(&sender, Some(chain_id + 1), 10_000_000_000),
            legacy_for(&sender, Some(chain_id), 10_000_000_000),
        )
    });
    let refused = unprotected
        .iter()
        .map(|(v, payload)| (format!("unprotected, v = {v}"), payload.clone()))
        .chain([(format!("for chain id {}", chain_id + 1), foreign.clone())]);
    for (what, payload) in refused {
        revive_ext().execute_with(|| {
            funded(&who);
            assert_eq!(
                Executive::validate_transaction(
                    TransactionSource::External,
                    bare_eth(payload.clone()),
                    System::block_hash(0),
                ),
                Err(InvalidTransaction::Call.into()),
                "{what}: validation"
            );
            assert_eq!(
                Executive::apply_extrinsic(bare_eth(payload)),
                Err(InvalidTransaction::Call.into()),
                "{what}: block application"
            );
            assert_eq!(System::account_nonce(&who), 0, "{what}");
        });
    }
    revive_ext().execute_with(|| {
        funded(&who);
        assert_eq!(
            (legacy_v(&own) - 35) / 2,
            chain_id,
            "v = chain_id * 2 + 35 or 36"
        );
        assert!(
            Executive::validate_transaction(
                TransactionSource::External,
                bare_eth(own.clone()),
                System::block_hash(0),
            )
            .is_ok(),
            "EIP-155 for this chain id is admitted"
        );
        assert_eq!(Executive::apply_extrinsic(bare_eth(own)), Ok(Ok(())));
        assert_eq!(System::account_nonce(&who), 1);
    });
    for (v, payload) in unprotected {
        revive_ext().execute_with(|| {
            funded(&who);
            assert_eq!(
                apply_without_the_walk(payload),
                Ok(Ok(())),
                "NC: revive applies the unprotected transaction, v = {v}"
            );
            assert_eq!(System::account_nonce(&who), 1, "NC v = {v}");
        });
    }
    revive_ext().execute_with(|| {
        funded(&who);
        assert_eq!(
            apply_without_the_walk(foreign),
            Err(InvalidTransaction::Call.into()),
            "revive refuses a foreign EIP-155 chain id itself"
        );
    });
}

/// CreateX's code survives an EIP-7702 delegation to CreateX and its clearing, on the real path.
/// A delegation adds a reference to its target's code (revive's `CodeInfo` refcount) and clearing
/// it removes one; at refcount 1 revive deletes the code and refunds its recorded deposit from the
/// pallet's code-deposit hold. A deployed contract holds one reference for its own instance
/// (revive's `exec.rs`), but revive's genesis stores a contract's code without it, with a recorded
/// deposit it never held; `build_state` gives every genesis contract that reference and deposit 0
/// (`give_genesis_contracts_their_instance_reference`).
///
/// Built through `build_state`, as every genesis is: an account delegates itself to CreateX in its
/// own type-4 transaction and revokes in the next. Afterwards CreateX's code and code info are still
/// stored, the code-deposit hold and CreateX's balance are as they were, and CreateX still deploys.
/// NC: without the rewrite, the clearing reaches the refund and this test fails.
#[cfg(not(feature = "runtime-benchmarks"))]
#[test]
fn createx_keeps_its_code_through_a_delegation_and_its_clearing() {
    use crate::createx::{CREATEX_ADDRESS, CREATEX_CODE_HASH, CREATEX_RUNTIME_CODE};
    let json = serde_json::to_vec(&RuntimeGenesisConfig::default()).unwrap();
    let mut ext = sp_io::TestExternalities::new_empty();
    ext.execute_with(|| {
        crate::genesis_config_presets::build_state(&json).expect("the default config builds");
        System::set_block_number(1);
        // `CodeInfoOf[hash]` exists while the code is stored (revive's `CodeInfo` isn't exported).
        let code_info_stored = || {
            let mut key = frame_support::storage::storage_prefix(b"Revive", b"CodeInfoOf").to_vec();
            key.extend_from_slice(&CREATEX_CODE_HASH);
            frame_support::storage::unhashed::exists(&key)
        };
        let held = || {
            use frame_support::traits::fungible::InspectHold;
            Balances::balance_on_hold(
                &pallet_revive::HoldReason::CodeUploadDepositReserve.into(),
                &Revive::account_id(),
            )
        };
        assert!(code_info_stored());
        let held_before = held();
        let createx_balance = || Revive::evm_balance(&CREATEX_ADDRESS);
        let createx_balance_before = createx_balance();

        let secret = [0x7au8; 32];
        let authority = Account::from_secret_key(secret);
        let id = authority.substrate_account();
        funded(&id);
        let chain_id: u64 = <Runtime as pallet_revive::Config>::ChainId::get();
        let delegate = signed_authorization(secret, chain_id, CREATEX_ADDRESS, 1);
        let first = type4_payload(&authority, 0, elsewhere_address(), vec![delegate]);
        assert_eq!(Executive::apply_extrinsic(bare_eth(first)), Ok(Ok(())));
        assert_eq!(delegation_of(authority.address()), Some(CREATEX_ADDRESS));

        funded(&id);
        let revoke = signed_authorization(secret, chain_id, sp_core::H160::zero(), 3);
        let second = type4_payload(&authority, 2, elsewhere_address(), vec![revoke]);
        let cleared = Executive::apply_extrinsic(bare_eth(second));
        println!("the clearing transaction: {cleared:?}");
        assert_eq!(cleared, Ok(Ok(())));
        assert_eq!(delegation_of(authority.address()), None, "cleared");

        assert!(
            code_info_stored(),
            "CreateX's code info survives the clearing"
        );
        assert_eq!(Revive::code(&CREATEX_ADDRESS), CREATEX_RUNTIME_CODE);
        assert_eq!(held(), held_before, "no code deposit refunded");
        assert_eq!(
            createx_balance(),
            createx_balance_before,
            "nothing paid to CreateX"
        );
        // CreateX still deploys: `deployCreate` lands at `create1(CreateX, 1)` with the code.
        let init = evm_initcode(&[0x00]);
        let mut input = sp_io::hashing::keccak_256(b"deployCreate(bytes)")[..4].to_vec();
        for word in [0x20u64, init.len() as u64] {
            input.extend_from_slice(&[0u8; 24]);
            input.extend_from_slice(&word.to_be_bytes());
        }
        input.extend_from_slice(&init);
        input.resize(4 + 64 + init.len().div_ceil(32) * 32, 0);
        let caller = Account::from_secret_key([0x7b; 32]);
        funded(&caller.substrate_account());
        // An Ethereum key's account is mapped natively.
        let deployed = Revive::bare_call(
            RuntimeOrigin::signed(caller.substrate_account()),
            CREATEX_ADDRESS,
            0u32.into(),
            pallet_revive::TransactionLimits::WeightAndDeposit {
                weight_limit: Weight::from_parts(500_000_000_000, 20 * 1024 * 1024),
                deposit_limit: 1_000 * UNIT,
            },
            input,
            &pallet_revive::ExecConfig::new_substrate_tx(),
        )
        .result
        .expect("CreateX executes");
        assert!(!deployed.did_revert(), "deployCreate: {:?}", deployed.data);
        let created = sp_core::H160::from_slice(&deployed.data[12..]);
        let rlp = [&[0xd6, 0x94][..], CREATEX_ADDRESS.as_bytes(), &[1]].concat();
        assert_eq!(
            created,
            sp_core::H160::from_slice(&sp_io::hashing::keccak_256(&rlp)[12..])
        );
        assert_eq!(Revive::code(&created), vec![0x00]);
    });
}

/// A Root `Revive::set_code` that moves CreateX's address to other code, with a delegation to
/// CreateX still standing. What revive does, documented:
/// - `set_code` adds a reference to the new code and drops CreateX's instance reference from the
///   old one. The delegation's reference remains, so CreateX's original code stays stored.
/// - Clearing the delegation drops the last reference, and revive removes the code. Its deposit
///   is 0 (`give_genesis_contracts_their_instance_reference`), so nothing is refunded and the
///   code-deposit hold and CreateX's balance are unchanged.
///
/// Before the rewrite, the clearing would have refunded the never-held deposit from the hold, or
/// failed when the hold was short.
#[cfg(not(feature = "runtime-benchmarks"))]
#[test]
fn a_root_set_code_away_from_createx_removes_its_code_without_a_refund() {
    use crate::createx::{CREATEX_ADDRESS, CREATEX_CODE_HASH};
    let json = serde_json::to_vec(&RuntimeGenesisConfig::default()).unwrap();
    let mut ext = sp_io::TestExternalities::new_empty();
    ext.execute_with(|| {
        crate::genesis_config_presets::build_state(&json).expect("the default config builds");
        System::set_block_number(1);
        let createx_code = sp_core::H256(CREATEX_CODE_HASH);
        let code_info_stored = |hash: sp_core::H256| {
            frame_support::storage::unhashed::exists(
                &crate::genesis_config_presets::revive_code_key(b"CodeInfoOf", hash),
            )
        };
        let held = || {
            use frame_support::traits::fungible::InspectHold;
            Balances::balance_on_hold(
                &pallet_revive::HoldReason::CodeUploadDepositReserve.into(),
                &Revive::account_id(),
            )
        };
        let other = deploy_probe_target();
        let other_code = pallet_revive::AccountInfo::<Runtime>::load_contract(&other)
            .expect("the probe contract")
            .code_hash;
        let held_before = held();
        let createx_balance_before = Revive::evm_balance(&CREATEX_ADDRESS);

        let secret = [0x7cu8; 32];
        let authority = Account::from_secret_key(secret);
        let id = authority.substrate_account();
        funded(&id);
        let chain_id: u64 = <Runtime as pallet_revive::Config>::ChainId::get();
        let delegate = signed_authorization(secret, chain_id, CREATEX_ADDRESS, 1);
        let first = type4_payload(&authority, 0, elsewhere_address(), vec![delegate]);
        assert_eq!(Executive::apply_extrinsic(bare_eth(first)), Ok(Ok(())));
        assert_eq!(
            crate::genesis_config_presets::genesis_code_info(createx_code)
                .unwrap()
                .refcount,
            2,
            "CreateX's instance and the delegation"
        );

        assert_ok!(Revive::set_code(
            RuntimeOrigin::root(),
            CREATEX_ADDRESS,
            other_code
        ));
        assert_eq!(
            pallet_revive::AccountInfo::<Runtime>::load_contract(&CREATEX_ADDRESS)
                .unwrap()
                .code_hash,
            other_code
        );
        assert_eq!(
            crate::genesis_config_presets::genesis_code_info(createx_code)
                .unwrap()
                .refcount,
            1,
            "the delegation still holds CreateX's original code"
        );

        funded(&id);
        let revoke = signed_authorization(secret, chain_id, sp_core::H160::zero(), 3);
        let second = type4_payload(&authority, 2, elsewhere_address(), vec![revoke]);
        assert_eq!(Executive::apply_extrinsic(bare_eth(second)), Ok(Ok(())));
        assert!(
            !code_info_stored(createx_code),
            "the last reference gone, revive removes the code"
        );
        assert!(!frame_support::storage::unhashed::exists(
            &crate::genesis_config_presets::revive_code_key(b"PristineCode", createx_code)
        ));
        assert_eq!(held(), held_before, "no code deposit refunded");
        assert_eq!(
            Revive::evm_balance(&CREATEX_ADDRESS),
            createx_balance_before
        );
    });
}

/// A byte-identical clone of CreateX, deployed through CreateX's `deployCreate`, is a second
/// instance of CreateX's code: the clone's constructor adds a reference (revive's `exec.rs`) and
/// charges no code deposit, since the code is already stored. With CreateX's genesis instance
/// holding its reference, the count goes 1 → 2. A delegation to CreateX then takes it to 3 and its
/// clearing back to 2. Through all of it CreateX's code stays stored, the code-deposit hold and
/// CreateX's balance don't move, and both CreateX and the clone answer.
///
/// NC: without the genesis rewrite, the clone takes the count only 0 → 1, and this test fails
/// there.
#[cfg(not(feature = "runtime-benchmarks"))]
#[test]
fn a_createx_clone_adds_a_reference_and_both_survive_a_delegation_cycle() {
    use crate::createx::{CREATEX_ADDRESS, CREATEX_CODE_HASH, CREATEX_RUNTIME_CODE};
    let json = serde_json::to_vec(&RuntimeGenesisConfig::default()).unwrap();
    let mut ext = sp_io::TestExternalities::new_empty();
    ext.execute_with(|| {
        crate::genesis_config_presets::build_state(&json).expect("the default config builds");
        System::set_block_number(1);
        let createx_code = sp_core::H256(CREATEX_CODE_HASH);
        let refcount = || {
            crate::genesis_config_presets::genesis_code_info(createx_code)
                .expect("CreateX's code info")
                .refcount
        };
        let held = || {
            use frame_support::traits::fungible::InspectHold;
            Balances::balance_on_hold(
                &pallet_revive::HoldReason::CodeUploadDepositReserve.into(),
                &Revive::account_id(),
            )
        };
        let caller = Account::from_secret_key([0x7d; 32]);
        funded(&caller.substrate_account());
        let call = |to: sp_core::H160, input: Vec<u8>| {
            let result = Revive::bare_call(
                RuntimeOrigin::signed(caller.substrate_account()),
                to,
                0u32.into(),
                pallet_revive::TransactionLimits::WeightAndDeposit {
                    weight_limit: Weight::from_parts(1_000_000_000_000, 40 * 1024 * 1024),
                    deposit_limit: 1_000 * UNIT,
                },
                input,
                &pallet_revive::ExecConfig::new_substrate_tx(),
            )
            .result
            .expect("the call executes");
            assert!(!result.did_revert(), "reverted: {:?}", result.data);
            result.data
        };
        let answers = |to: sp_core::H160| {
            let mut input =
                sp_io::hashing::keccak_256(b"computeCreateAddress(uint256)")[..4].to_vec();
            input.extend_from_slice(&[0u8; 31]);
            input.push(1);
            assert_eq!(call(to, input).len(), 32, "{to:?} answers");
        };
        assert_eq!(refcount(), 1, "CreateX's genesis instance");
        let held_before = held();
        let balance_before = Revive::evm_balance(&CREATEX_ADDRESS);

        // The clone: init code that copies CreateX's runtime after a 15-byte prefix and returns it.
        let len = u16::try_from(CREATEX_RUNTIME_CODE.len())
            .unwrap()
            .to_be_bytes();
        let mut init = vec![
            0x61, len[0], len[1], 0x61, 0x00, 0x0f, 0x60, 0x00, 0x39, // CODECOPY(0, 15, len)
            0x61, len[0], len[1], 0x60, 0x00, 0xf3, // RETURN(0, len)
        ];
        init.extend_from_slice(CREATEX_RUNTIME_CODE);
        let mut input = sp_io::hashing::keccak_256(b"deployCreate(bytes)")[..4].to_vec();
        for word in [0x20u64, init.len() as u64] {
            input.extend_from_slice(&[0u8; 24]);
            input.extend_from_slice(&word.to_be_bytes());
        }
        input.extend_from_slice(&init);
        input.resize(4 + 64 + init.len().div_ceil(32) * 32, 0);
        let clone = sp_core::H160::from_slice(&call(CREATEX_ADDRESS, input)[12..]);
        assert_eq!(
            Revive::code(&clone),
            CREATEX_RUNTIME_CODE,
            "a byte-identical clone"
        );
        assert_eq!(refcount(), 2, "the clone is a second instance");
        assert_eq!(held(), held_before, "no code deposit for stored code");

        let secret = [0x7eu8; 32];
        let authority = Account::from_secret_key(secret);
        let id = authority.substrate_account();
        funded(&id);
        let chain_id: u64 = <Runtime as pallet_revive::Config>::ChainId::get();
        let delegate = signed_authorization(secret, chain_id, CREATEX_ADDRESS, 1);
        let first = type4_payload(&authority, 0, elsewhere_address(), vec![delegate]);
        assert_eq!(Executive::apply_extrinsic(bare_eth(first)), Ok(Ok(())));
        assert_eq!(refcount(), 3, "and the delegation");
        funded(&id);
        let revoke = signed_authorization(secret, chain_id, sp_core::H160::zero(), 3);
        let second = type4_payload(&authority, 2, elsewhere_address(), vec![revoke]);
        assert_eq!(Executive::apply_extrinsic(bare_eth(second)), Ok(Ok(())));
        assert_eq!(refcount(), 2, "the clearing drops only the delegation's");

        assert_eq!(Revive::code(&CREATEX_ADDRESS), CREATEX_RUNTIME_CODE);
        assert_eq!(held(), held_before);
        assert_eq!(Revive::evm_balance(&CREATEX_ADDRESS), balance_before);
        answers(CREATEX_ADDRESS);
        answers(clone);
    });
}
