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
            call: Box::new(pay(&carol)),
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
        let call_hash = sp_core::hashing::blake2_256(&inner.encode());
        let max_weight = inner.get_dispatch_info().call_weight;
        let open = pallet_multisig::Call::<Runtime>::as_multi {
            threshold: 2,
            other_signatories: others.clone(),
            maybe_timepoint: None,
            call: Box::new(inner),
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
    use sp_runtime::traits::Hash as _;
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
        let hash = BlakeTwo256::hash_of(&motion);
        assert_ok!(Foundation::propose(
            RuntimeOrigin::signed(proposer),
            2,
            Box::new(motion),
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
