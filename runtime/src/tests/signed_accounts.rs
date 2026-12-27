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

/// mythos M1 / claude_reviewer M1 (port-pin-b R8): stable2612 revive would let an eth key
/// outside the Foundation delegate its own account to Foundation-deployed code through an
/// EIP-7702 (type 4) transaction, getting an instance of that code with its own storage without
/// `InstantiateOrigin` (QUI-2549). claude_reviewer's probe, adopted: Root deploys
/// `SSTORE(0, 0x2a); LOG0(0, 0); STOP`, an outsider signs a valid authorization for it, and a
/// second outsider submits the type-4 transaction. `MAX_EIP7702_AUTHORIZATIONS = 0` refuses it
/// with `Invalid(Call)` when the block applies it, so nothing is delegated or stored. With the
/// cap removed (the NC, and the probe at ebd08f1) the same transaction applies `Ok(Ok(()))` at
/// this gas limit and the outsider's account carries the delegation indicator and its own slot 0.
#[cfg(not(feature = "runtime-benchmarks"))]
#[test]
fn an_outsiders_eip7702_delegation_to_foundation_code_is_refused() {
    use pallet_revive::evm::{AuthorizationListEntry, Transaction7702Unsigned};
    use sp_core::{Pair as _, U256};
    revive_ext().execute_with(|| {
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
        let target = System::events()
            .into_iter()
            .find_map(|record| match record.event {
                RuntimeEvent::Revive(pallet_revive::Event::Instantiated { contract, .. }) => {
                    Some(contract)
                }
                _ => None,
            })
            .expect("target deployed");

        let secret = [0x77u8; 32];
        let authority = Account::from_secret_key(secret);
        let payer = Account::from_secret_key([9; 32]);
        deposit(&authority.substrate_account(), 10 * UNIT);
        funded(&payer.substrate_account());
        let foundation = pallet_collective::Members::<Runtime, pallet_collective::Instance1>::get();
        assert!(!foundation.contains(&authority.substrate_account()));
        assert!(!foundation.contains(&payer.substrate_account()));

        let chain_id: U256 = <Runtime as pallet_revive::Config>::ChainId::get().into();
        let mut auth = AuthorizationListEntry {
            chain_id,
            address: target,
            nonce: U256::zero(),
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

        let tx = Transaction7702Unsigned {
            chain_id,
            nonce: 0u64.into(),
            gas: 10_000_000_000u64.into(),
            max_fee_per_gas: Revive::evm_base_fee(),
            to: authority.address(),
            authorization_list: vec![auth],
            ..Default::default()
        };
        let payload = payer
            .sign_transaction(TransactionUnsigned::Transaction7702Unsigned(tx))
            .signed_payload();
        let xt: UncheckedExtrinsic = generic::UncheckedExtrinsic::new_bare(
            pallet_revive::Call::<Runtime>::eth_transact { payload }.into(),
        )
        .into();
        assert_eq!(
            Executive::apply_extrinsic(xt),
            Err(InvalidTransaction::Call.into()),
            "the type-4 transaction is refused before dispatch"
        );
        assert!(
            Revive::code(&authority.address()).is_empty(),
            "no delegation"
        );
        assert!(
            matches!(
                Revive::get_storage(authority.address(), [0; 32]),
                Ok(None) | Err(_)
            ),
            "nothing stored at the outsider's address"
        );
    });
}
