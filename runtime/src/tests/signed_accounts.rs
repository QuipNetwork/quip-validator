//! QUI-2810. Exercise the real nonce and payment extensions on both signing paths.
use super::*;
use frame_support::traits::Get;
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
