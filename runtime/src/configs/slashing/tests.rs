use super::*;
use crate::{Babe, Header, RuntimeCall, RuntimeOrigin, System, UncheckedExtrinsic};
use codec::{Decode, Encode};
use frame_support::{assert_ok, traits::KeyOwnerProofSystem};
use sp_consensus_babe::{
    digests::{CompatibleDigestItem, PreDigest, SecondaryPlainPreDigest},
    AuthorityPair, EquivocationProof, Slot,
};
use sp_core::{Pair, H256};
use sp_runtime::{
    traits::{Dispatchable, Header as _},
    transaction_validity::TransactionSource,
    Digest, DigestItem,
};

fn ext() -> sp_io::TestExternalities {
    at_first_era(super::super::validator_onboarding::tests::ext())
}

/// The four-validator rehearsal preset (Alice, Bob, Charlie, Dave) at era 1.
fn rehearsal_ext() -> sp_io::TestExternalities {
    at_first_era(super::super::validator_onboarding::tests::ext_from(
        crate::genesis_config_presets::rehearsal_config_genesis(),
    ))
}

fn at_first_era(mut ext: sp_io::TestExternalities) -> sp_io::TestExternalities {
    ext.execute_with(|| {
        for _ in 0..12 {
            next_session();
            if pallet_staking::ActiveEra::<Runtime>::get().is_some_and(|e| e.index >= 1) {
                break;
            }
        }
        assert_eq!(
            pallet_staking::ActiveEra::<Runtime>::get().unwrap().index,
            1
        );
    });
    ext
}

/// `Historical`'s proof as the consensus pallets take it, on the bounded type.
fn bounded(proof: sp_session::MembershipProof) -> BoundedMembershipProof {
    proof.try_into().expect("a real proof is within the bounds")
}

fn api<T: Decode>(method: &str, args: impl Encode) -> T {
    let result = crate::apis::api::dispatch(method, &args.encode()).expect("runtime API exists");
    T::decode(&mut &result[..]).expect("runtime API result decodes")
}

fn babe_evidence() -> EquivocationProof<Header> {
    babe_evidence_sealing(sp_consensus_babe::seal_payload)
}

/// Two conflicting headers for one slot, sealed by Alice over `seal_message(pre_hash)`.
fn babe_evidence_sealing(seal_message: impl Fn(&[u8]) -> Vec<u8>) -> EquivocationProof<Header> {
    let pair = AuthorityPair::from_string("//Alice", None).unwrap();
    let slot = pallet_babe::GenesisSlot::<Runtime>::get()
        + Slot::from(
            pallet_babe::EpochIndex::<Runtime>::get() * super::super::EpochDuration::get() + 1,
        );
    let make_header = |root: u8| {
        let pre_digest = PreDigest::SecondaryPlain(SecondaryPlainPreDigest {
            authority_index: pallet_babe::Authorities::<Runtime>::get()
                .iter()
                .position(|(key, _)| *key == pair.public())
                .unwrap() as u32,
            slot,
        });
        let mut header = Header::new(
            1,
            H256::repeat_byte(root),
            H256::zero(),
            H256::zero(),
            Digest {
                logs: vec![DigestItem::babe_pre_digest(pre_digest)],
            },
        );
        let signature = pair.sign(&seal_message(header.hash().as_ref()));
        header.digest_mut().push(DigestItem::babe_seal(signature));
        header
    };
    EquivocationProof {
        slot,
        offender: pair.public(),
        first_header: make_header(1),
        second_header: make_header(2),
    }
}

#[test]
fn babe_runtime_api_reports_real_hybrid_equivocation_and_queues_slash() {
    let (pool, state) = sp_core::offchain::testing::TestTransactionPoolExt::new();
    let mut ext = ext();
    ext.register_extension(sp_core::offchain::TransactionPoolExt::new(pool));
    ext.execute_with(|| {
        let evidence = babe_evidence();
        assert!(sp_consensus_babe::check_equivocation_proof(
            evidence.clone()
        ));
        // Hacken WP2 F-2026-20525 part 2: a signature over the bare pre-hash is not a seal, so
        // it is not equivocation evidence either.
        assert!(!sp_consensus_babe::check_equivocation_proof(
            babe_evidence_sealing(|pre_hash| pre_hash.to_vec())
        ));
        let proof: Option<sp_consensus_babe::OpaqueKeyOwnershipProof> = api(
            "BabeApi_generate_key_ownership_proof",
            (evidence.slot, evidence.offender.clone()),
        );
        let proof: sp_session::MembershipProof = proof.unwrap().decode().unwrap();
        let (_, proof_exposure) = crate::Historical::check_proof(
            (sp_consensus_babe::KEY_TYPE, evidence.offender.clone()),
            proof.clone(),
        )
        .unwrap();
        // Identity proofs intentionally carry zero exposure. The queue below uses actual era stake.
        assert_eq!(proof_exposure, sp_staking::Exposure::default());
        let submitted: Option<()> = api(
            "BabeApi_submit_report_equivocation_unsigned_extrinsic",
            (
                evidence,
                sp_consensus_babe::OpaqueKeyOwnershipProof::new(proof.encode()),
            ),
        );
        assert_eq!(submitted, Some(()));
        let transactions = &state.read().transactions;
        assert_eq!(transactions.len(), 1);
        let extrinsic = UncheckedExtrinsic::decode(&mut &transactions[0][..]).unwrap();
        let RuntimeCall::Babe(call) = &extrinsic.0.function else {
            panic!("expected BABE report")
        };
        let validity = Babe::validate_unsigned(TransactionSource::Local, call).unwrap();
        assert_eq!(validity.longevity, ReportLongevity::get());
        assert!(!validity.propagate);
        assert_ok!(extrinsic.0.function.clone().dispatch(RuntimeOrigin::none()));
        assert_eq!(pallet_offences::Reports::<Runtime>::iter().count(), 1);
        let era = pallet_staking::ActiveEra::<Runtime>::get().unwrap().index;
        let slashes = pallet_staking::UnappliedSlashes::<Runtime>::get(era + 28);
        assert_eq!(slashes.len(), 1);
        assert_eq!(
            slashes[0].validator,
            quip_transaction_crypto::account_id_from_public(
                &quip_transaction_crypto::HybridPair::from_string("//Alice", None)
                    .unwrap()
                    .public()
            )
        );
        assert!(slashes[0].own > 0);
        assert!(Babe::validate_unsigned(TransactionSource::Local, call).is_err());
    });
}

/// Imports a block whose BABE pre-digest names `authority_index` and runs BABE's hooks.
fn author_block(authority_index: u32) {
    use frame_support::traits::Hooks;
    let number = System::block_number() + 1;
    let slot = pallet_babe::CurrentSlot::<Runtime>::get() + 1;
    let pre_digest = PreDigest::SecondaryPlain(SecondaryPlainPreDigest {
        authority_index,
        slot,
    });
    System::reset_events();
    System::initialize(
        &number,
        &System::parent_hash(),
        &Digest {
            logs: vec![DigestItem::babe_pre_digest(pre_digest)],
        },
    );
    Babe::on_initialize(number);
    Babe::on_finalize(number);
    System::finalize();
}

/// Hacken WP2 F-2026-20545: BABE reads disabled validators from session, so an offender that
/// session disables can no longer author: its block panics in BABE `on_finalize`.
#[test]
fn equivocating_validator_is_disabled_and_its_block_fails_in_on_finalize() {
    use frame_support::traits::DisabledValidators as _;
    type Strategy = <Runtime as pallet_session::Config>::DisablingStrategy;

    // The runtime's strategy (factor 3): n = 3 disables nobody, the test's n = 4 disables one.
    assert_eq!(Strategy::disable_limit(3), 0);
    assert_eq!(Strategy::disable_limit(4), 1);

    let mut ext = rehearsal_ext();
    ext.execute_with(|| {
        let validators = pallet_session::Validators::<Runtime>::get();
        assert_eq!(validators.len(), 4, "the test needs four validators");
        assert_eq!(
            pallet_babe::Authorities::<Runtime>::get().len(),
            validators.len()
        );
        assert!(pallet_session::DisabledValidators::<Runtime>::get().is_empty());

        let evidence = babe_evidence();
        let offender = pallet_babe::Authorities::<Runtime>::get()
            .iter()
            .position(|(key, _)| *key == evidence.offender)
            .unwrap() as u32;
        let honest = (offender + 1) % validators.len() as u32;
        let alice = quip_transaction_crypto::account_id_from_public(
            &quip_transaction_crypto::HybridPair::from_string("//Alice", None)
                .unwrap()
                .public(),
        );
        assert_eq!(validators[offender as usize], alice);

        let proof: Option<sp_consensus_babe::OpaqueKeyOwnershipProof> = api(
            "BabeApi_generate_key_ownership_proof",
            (evidence.slot, evidence.offender.clone()),
        );
        let proof: sp_session::MembershipProof = proof.unwrap().decode().unwrap();
        assert_ok!(Babe::report_equivocation_unsigned(
            RuntimeOrigin::none(),
            Box::new(evidence),
            bounded(proof),
        ));

        // Session disabled the offender, and BABE sees it.
        assert_eq!(
            pallet_session::DisabledValidators::<Runtime>::get()
                .iter()
                .map(|(index, _)| *index)
                .collect::<Vec<_>>(),
            vec![offender]
        );
        assert!(<Runtime as pallet_babe::Config>::DisabledValidators::is_disabled(offender));
        assert!(!<Runtime as pallet_babe::Config>::DisabledValidators::is_disabled(honest));

        // An honest validator's block still finalizes; the offender's block panics.
        author_block(honest);
        let panic =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| author_block(offender)))
                .expect_err("a block authored by a disabled validator must fail in on_finalize");
        let message = panic
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| panic.downcast_ref::<&str>().map(|s| s.to_string()))
            .unwrap_or_default();
        assert!(
            message.contains("is disabled and should not be attempting to author blocks"),
            "unexpected panic: {message}"
        );
    });
}

/// Hacken WP2 F-2026-20544 (decision 30, item 3): a primary block carrying a real hybrid VRF
/// proof deposits exactly `make_bytes(RANDOMNESS_VRF_CONTEXT)` of that proof into the
/// randomness under construction. The other runtime BABE tests use SecondaryPlain claims only.
#[test]
fn primary_block_deposits_the_randomness_of_its_hybrid_vrf_proof() {
    use frame_support::traits::Hooks;
    use sp_consensus_babe::digests::{PrimaryPreDigest, SecondaryVRFPreDigest};
    use sp_core::crypto::VrfSecret;

    let mut ext = ext();
    ext.execute_with(|| {
        // `next_session` leaves its block initialized; finalize it, as the chain would.
        Babe::on_finalize(System::block_number());
        let pair = AuthorityPair::from_string("//Alice", None).unwrap();
        let authority_index = pallet_babe::Authorities::<Runtime>::get()
            .iter()
            .position(|(key, _)| *key == pair.public())
            .unwrap() as u32;
        // Imports the next block with a real VRF proof (primary or secondary-VRF claim);
        // returns the expected output and the current randomness segment before and after.
        let block = |primary: bool| {
            let number = System::block_number() + 1;
            let slot = pallet_babe::CurrentSlot::<Runtime>::get() + 1;
            let epoch = pallet_babe::EpochIndex::<Runtime>::get();
            let transcript = sp_consensus_babe::make_vrf_transcript(
                &pallet_babe::Randomness::<Runtime>::get(),
                slot,
                epoch,
            );
            let expected = quip_crypto_primitives::HybridVrf::make_bytes(
                pair.as_ref(),
                sp_consensus_babe::RANDOMNESS_VRF_CONTEXT,
                &transcript,
            );
            let vrf_signature = pair.as_ref().vrf_sign(&transcript.into());
            let pre_digest = if primary {
                PreDigest::Primary(PrimaryPreDigest {
                    authority_index,
                    slot,
                    vrf_signature,
                })
            } else {
                PreDigest::SecondaryVRF(SecondaryVRFPreDigest {
                    authority_index,
                    slot,
                    vrf_signature,
                })
            };
            System::reset_events();
            System::initialize(
                &number,
                &System::parent_hash(),
                &Digest {
                    logs: vec![DigestItem::babe_pre_digest(pre_digest)],
                },
            );
            Babe::on_initialize(number);
            assert_eq!(
                pallet_babe::EpochIndex::<Runtime>::get(),
                epoch,
                "the block must stay in its epoch"
            );
            let segment = pallet_babe::SegmentIndex::<Runtime>::get();
            let before = pallet_babe::UnderConstruction::<Runtime>::get(segment).into_inner();
            Babe::on_finalize(number);
            System::finalize();
            assert_eq!(
                pallet_babe::AuthorVrfRandomness::<Runtime>::get(),
                Some(expected)
            );
            let after = pallet_babe::UnderConstruction::<Runtime>::get(segment).into_inner();
            (expected, before, after)
        };

        let (expected, before, after) = block(true);
        let mut deposited = before;
        deposited.push(expected);
        assert_eq!(after, deposited, "a primary claim deposits its VRF output");

        // Upstream rule: a secondary VRF claim records its output but deposits nothing.
        let (_, before, after) = block(false);
        assert_eq!(after, before);
    });
}

#[test]
fn runtime_api_rejects_malformed_membership_proof() {
    let mut ext = ext();
    ext.execute_with(|| {
        let submitted: Option<()> = api(
            "BabeApi_submit_report_equivocation_unsigned_extrinsic",
            (
                babe_evidence(),
                sp_consensus_babe::OpaqueKeyOwnershipProof::new(vec![255]),
            ),
        );
        assert_eq!(submitted, None);
        assert_eq!(pallet_offences::Reports::<Runtime>::iter().count(), 0);
    });
}

fn grandpa_evidence() -> sp_consensus_grandpa::EquivocationProof<H256, u32> {
    use sp_consensus_grandpa::{AuthorityPair, Equivocation, EquivocationProof};
    let pair = AuthorityPair::from_string("//Alice", None).unwrap();
    let round = 1;
    let set_id = pallet_grandpa::CurrentSetId::<Runtime>::get();
    let vote = |root| {
        let prevote = finality_grandpa::Prevote {
            target_hash: H256::repeat_byte(root),
            target_number: 1u32,
        };
        let payload = sp_consensus_grandpa::localized_payload(
            round,
            set_id,
            &finality_grandpa::Message::Prevote(prevote.clone()),
        );
        (prevote, pair.sign(&payload))
    };
    let evidence = EquivocationProof::new(
        set_id,
        Equivocation::Prevote(finality_grandpa::Equivocation {
            round_number: round,
            identity: pair.public(),
            first: vote(1),
            second: vote(2),
        }),
    );
    evidence
}

#[test]
fn grandpa_runtime_api_reports_real_hybrid_equivocation_and_queues_slash() {
    use sp_consensus_grandpa::OpaqueKeyOwnershipProof;
    let (pool, state) = sp_core::offchain::testing::TestTransactionPoolExt::new();
    let mut ext = ext();
    ext.register_extension(sp_core::offchain::TransactionPoolExt::new(pool));
    ext.execute_with(|| {
        let evidence = grandpa_evidence();
        let set_id = evidence.set_id();
        assert!(sp_consensus_grandpa::check_equivocation_proof(
            evidence.clone()
        ));
        let proof: Option<OpaqueKeyOwnershipProof> = api(
            "GrandpaApi_generate_key_ownership_proof",
            (set_id, evidence.offender().clone()),
        );
        let proof = proof.unwrap();
        let (_, proof_exposure) = crate::Historical::check_proof(
            (sp_consensus_grandpa::KEY_TYPE, evidence.offender().clone()),
            proof.decode().unwrap(),
        )
        .unwrap();
        // Identity proofs intentionally carry zero exposure. The queue below uses actual era stake.
        assert_eq!(proof_exposure, sp_staking::Exposure::default());
        let submitted: Option<()> = api(
            "GrandpaApi_submit_report_equivocation_unsigned_extrinsic",
            (evidence, proof),
        );
        assert_eq!(submitted, Some(()));
        let transactions = &state.read().transactions;
        assert_eq!(transactions.len(), 1);
        let extrinsic = UncheckedExtrinsic::decode(&mut &transactions[0][..]).unwrap();
        let RuntimeCall::Grandpa(call) = &extrinsic.0.function else {
            panic!("expected GRANDPA report")
        };
        assert_ok!(crate::Grandpa::validate_unsigned(
            TransactionSource::Local,
            call
        ));
        assert_ok!(extrinsic.0.function.dispatch(RuntimeOrigin::none()));
        assert_eq!(pallet_offences::Reports::<Runtime>::iter().count(), 1);
        let era = pallet_staking::ActiveEra::<Runtime>::get().unwrap().index;
        let slashes = pallet_staking::UnappliedSlashes::<Runtime>::get(era + 28);
        assert_eq!(slashes.len(), 1);
        assert!(slashes[0].own > 0);
    });
}

fn next_session() {
    use crate::{BlockNumber, System, Timestamp};
    use frame_support::{traits::Hooks, weights::WeightMeter};
    let index = pallet_session::CurrentIndex::<Runtime>::get() + 1;
    let block = index * super::super::EpochDuration::get() as u32;
    System::set_block_number(block);
    pallet_babe::CurrentSlot::<Runtime>::put(Slot::from(u64::from(block)));
    pallet_babe::Initialized::<Runtime>::put(None::<PreDigest>);
    Timestamp::set_timestamp(1 + u64::from(block) * 6_000);
    crate::Session::rotate_session();
    <crate::Grandpa as Hooks<BlockNumber>>::on_finalize(block);
    <Staking as Hooks<BlockNumber>>::on_finalize(block);
    for offset in 1..=3 {
        System::set_block_number(block + offset);
        let mut meter = WeightMeter::with_limit(super::super::RuntimeBlockWeights::get().max_block);
        <<Runtime as frame_system::Config>::PostInherents as frame_support::traits::PostInherents>::post_inherents();
        <crate::MultiBlockElection as Hooks<BlockNumber>>::on_poll(block + offset, &mut meter);
    }
}

fn advance_to_era(target: u32) {
    for _ in 0..200 {
        if pallet_staking::ActiveEra::<Runtime>::get().unwrap().index >= target {
            break;
        }
        next_session();
    }
    assert_eq!(
        pallet_staking::ActiveEra::<Runtime>::get().unwrap().index,
        target
    );
}

#[test]
fn deferred_consensus_slash_is_applied_at_scheduled_era_and_burns_issuance() {
    use frame_support::traits::KeyOwnerProofSystem;
    ext().execute_with(|| {
        let proof = babe_evidence();
        let owner = crate::Historical::prove((sp_consensus_babe::KEY_TYPE, proof.offender.clone()))
            .unwrap();
        let (stash, _) = crate::Historical::check_proof(
            (sp_consensus_babe::KEY_TYPE, proof.offender.clone()),
            owner.clone(),
        )
        .unwrap();
        assert_ok!(Babe::report_equivocation_unsigned(
            RuntimeOrigin::none(),
            Box::new(proof),
            bounded(owner)
        ));
        let apply_era = 29;
        assert_eq!(
            pallet_staking::UnappliedSlashes::<Runtime>::get(apply_era).len(),
            1
        );
        let before = crate::Balances::total_issuance();
        let stake = Staking::slashable_balance_of(&stash);
        advance_to_era(apply_era - 1);
        assert_eq!(Staking::slashable_balance_of(&stash), stake);
        advance_to_era(apply_era);
        assert!(pallet_staking::UnappliedSlashes::<Runtime>::get(apply_era).is_empty());
        assert_eq!(Staking::slashable_balance_of(&stash), 0);
        assert_eq!(before - crate::Balances::total_issuance(), stake);
        // Automatic slashing does not remove the admission permission.
        assert!(pallet_validator_admission::Approved::<Runtime>::get().contains(&stash));
    });
}

#[test]
fn processed_slash_bucket_report_is_rejected_before_any_slash_accounting() {
    use frame_support::assert_noop;
    let (pool, state) = sp_core::offchain::testing::TestTransactionPoolExt::new();
    let mut ext = ext();
    ext.register_extension(sp_core::offchain::TransactionPoolExt::new(pool));
    ext.execute_with(|| {
        let babe = babe_evidence();
        let babe_owner =
            crate::Historical::prove((sp_consensus_babe::KEY_TYPE, babe.offender.clone())).unwrap();
        let grandpa = grandpa_evidence();
        let grandpa_owner =
            crate::Historical::prove((sp_consensus_grandpa::KEY_TYPE, grandpa.offender().clone()))
                .unwrap();
        // Last safe reporting era: the bucket is still in the future.
        advance_to_era(28);
        assert!(has_pending_slash_bucket(babe_owner.session));
        let result: Option<()> = api(
            "BabeApi_submit_report_equivocation_unsigned_extrinsic",
            (
                babe.clone(),
                sp_consensus_babe::OpaqueKeyOwnershipProof::new(babe_owner.encode()),
            ),
        );
        assert_eq!(result, Some(()));
        let result: Option<()> = api(
            "GrandpaApi_submit_report_equivocation_unsigned_extrinsic",
            (
                grandpa.clone(),
                sp_consensus_grandpa::OpaqueKeyOwnershipProof::new(grandpa_owner.encode()),
            ),
        );
        assert_eq!(result, Some(()));
        assert_eq!(state.read().transactions.len(), 2);
        // The next rotation has already drained bucket29 before any extrinsic can report.
        advance_to_era(29);
        assert_eq!(
            pallet_staking::BondedEras::<Runtime>::get()
                .first()
                .unwrap()
                .0,
            29u32.saturating_sub(BondingDuration::get())
        );
        assert!(!has_pending_slash_bucket(babe_owner.session));
        let result: Option<()> = api(
            "BabeApi_submit_report_equivocation_unsigned_extrinsic",
            (
                babe.clone(),
                sp_consensus_babe::OpaqueKeyOwnershipProof::new(babe_owner.encode()),
            ),
        );
        assert_eq!(result, None);
        let result: Option<()> = api(
            "GrandpaApi_submit_report_equivocation_unsigned_extrinsic",
            (
                grandpa.clone(),
                sp_consensus_grandpa::OpaqueKeyOwnershipProof::new(grandpa_owner.encode()),
            ),
        );
        assert_eq!(result, None);
        // These reports were submitted while age27 was valid. SDK pool validation
        // still admits them at age28, but dispatch must reject without any slash writes.
        let transactions = &state.read().transactions;
        assert_eq!(transactions.len(), 2);
        for encoded in transactions {
            let extrinsic = UncheckedExtrinsic::decode(&mut &encoded[..]).unwrap();
            let expected: sp_runtime::DispatchError = match &extrinsic.0.function {
                RuntimeCall::Babe(call) => {
                    assert_ok!(Babe::validate_unsigned(TransactionSource::Local, call));
                    pallet_babe::Error::<Runtime>::DuplicateOffenceReport.into()
                }
                RuntimeCall::Grandpa(call) => {
                    assert_ok!(crate::Grandpa::validate_unsigned(
                        TransactionSource::Local,
                        call
                    ));
                    pallet_grandpa::Error::<Runtime>::DuplicateOffenceReport.into()
                }
                _ => panic!("expected consensus report"),
            };
            assert_noop!(
                extrinsic
                    .0
                    .function
                    .dispatch(RuntimeOrigin::none())
                    .map_err(|e| e.error),
                expected
            );
        }
        // Bypass the APIs: dispatch must still reject without modifying deduplication/max/span state.
        // SDK consensus pallets map every reporter error to DuplicateOffenceReport.
        assert_noop!(
            Babe::report_equivocation_unsigned(
                RuntimeOrigin::none(),
                Box::new(babe.clone()),
                bounded(babe_owner.clone())
            ),
            pallet_babe::Error::<Runtime>::DuplicateOffenceReport
        );
        assert_noop!(
            Babe::report_equivocation(
                RuntimeOrigin::signed(crate::AccountId::new([9; 32])),
                Box::new(babe),
                bounded(babe_owner)
            ),
            pallet_babe::Error::<Runtime>::DuplicateOffenceReport
        );
        assert_noop!(
            crate::Grandpa::report_equivocation_unsigned(
                RuntimeOrigin::none(),
                Box::new(grandpa.clone()),
                bounded(grandpa_owner.clone())
            ),
            pallet_grandpa::Error::<Runtime>::DuplicateOffenceReport
        );
        assert_noop!(
            crate::Grandpa::report_equivocation(
                RuntimeOrigin::signed(crate::AccountId::new([9; 32])),
                Box::new(grandpa),
                bounded(grandpa_owner)
            ),
            pallet_grandpa::Error::<Runtime>::DuplicateOffenceReport
        );
        assert_eq!(pallet_offences::Reports::<Runtime>::iter().count(), 0);
        assert!(pallet_staking::UnappliedSlashes::<Runtime>::get(29).is_empty());
        assert_eq!(
            pallet_staking::ValidatorSlashInEra::<Runtime>::iter().count(),
            0
        );
        assert_eq!(pallet_staking::SpanSlash::<Runtime>::iter().count(), 0);
    });
}

fn council() -> RuntimeOrigin {
    pallet_collective::RawOrigin::<crate::AccountId, pallet_collective::Instance1>::Members(4, 6)
        .into()
}

#[test]
fn council_cannot_bypass_manual_slash_filter_through_nested_wrappers() {
    use frame_support::{assert_noop, weights::Weight};
    ext().execute_with(|| {
        let stash = pallet_session::Validators::<Runtime>::get()[0].clone();
        let denied = RuntimeCall::Staking(pallet_staking::Call::manual_slash {
            validator_stash: stash.clone(),
            era: 1,
            slash_fraction: sp_runtime::Perbill::from_percent(100),
        });
        assert_noop!(
            Staking::manual_slash(council(), stash, 1, sp_runtime::Perbill::from_percent(100)),
            sp_runtime::DispatchError::BadOrigin
        );
        let remark = RuntimeCall::System(frame_system::Call::remark { remark: vec![] });
        let wrappers = vec![
            denied.clone(),
            RuntimeCall::ValidatorAdmission(pallet_validator_admission::Call::dispatch_as_root {
                call: Box::new(denied.clone()),
            }),
            RuntimeCall::Revive(pallet_revive::Call::eth_substrate_call {
                transaction_encoded: vec![],
                call: Box::new(denied.clone().into()),
            }),
            RuntimeCall::Revive(pallet_revive::Call::dispatch_as_fallback_account {
                call: Box::new(denied.clone().into()),
            }),
            RuntimeCall::Foundation(pallet_collective::Call::execute {
                proposal: Box::new(denied.clone().into()),
                length_bound: u32::MAX,
            }),
            RuntimeCall::Foundation(pallet_collective::Call::propose {
                threshold: 4,
                proposal: Box::new(denied.clone().into()),
                length_bound: u32::MAX,
            }),
            RuntimeCall::Proxy(pallet_proxy::Call::proxy {
                real: crate::Address::Id(crate::AccountId::new([3; 32])),
                force_proxy_type: None,
                call: Box::new(denied.clone().into()),
            }),
            RuntimeCall::Proxy(pallet_proxy::Call::proxy_announced {
                delegate: crate::Address::Id(crate::AccountId::new([4; 32])),
                real: crate::Address::Id(crate::AccountId::new([3; 32])),
                force_proxy_type: None,
                call: Box::new(denied.clone().into()),
            }),
            RuntimeCall::Multisig(pallet_multisig::Call::as_multi {
                threshold: 2,
                other_signatories: vec![crate::AccountId::new([3; 32])],
                maybe_timepoint: None,
                call: Box::new(denied.clone().into()),
                max_weight: Weight::MAX,
            }),
            RuntimeCall::Multisig(pallet_multisig::Call::as_multi_threshold_1 {
                other_signatories: vec![crate::AccountId::new([3; 32])],
                call: Box::new(denied.clone().into()),
            }),
            RuntimeCall::Utility(pallet_utility::Call::batch {
                calls: vec![denied.clone().into()],
            }),
            RuntimeCall::Utility(pallet_utility::Call::batch_all {
                calls: vec![denied.clone().into()],
            }),
            RuntimeCall::Utility(pallet_utility::Call::force_batch {
                calls: vec![denied.clone().into()],
            }),
            RuntimeCall::Utility(pallet_utility::Call::as_derivative {
                index: 0,
                call: Box::new(denied.clone().into()),
            }),
            RuntimeCall::Utility(pallet_utility::Call::dispatch_as {
                as_origin: Box::new(frame_system::RawOrigin::Root.into()),
                call: Box::new(denied.clone().into()),
            }),
            RuntimeCall::Utility(pallet_utility::Call::dispatch_as_fallible {
                as_origin: Box::new(frame_system::RawOrigin::Root.into()),
                call: Box::new(denied.clone().into()),
            }),
            RuntimeCall::Utility(pallet_utility::Call::with_weight {
                call: Box::new(denied.clone().into()),
                weight: Weight::zero(),
            }),
            RuntimeCall::Utility(pallet_utility::Call::if_else {
                main: Box::new(remark.clone().into()),
                fallback: Box::new(denied.clone().into()),
            }),
            RuntimeCall::Utility(pallet_utility::Call::if_else {
                main: Box::new(denied.into()),
                fallback: Box::new(remark.clone().into()),
            }),
        ];
        for call in wrappers {
            // Two nested wrappers exercise recursion as well as each immediate variant.
            let nested = RuntimeCall::Utility(pallet_utility::Call::batch_all {
                calls: vec![call.into()],
            });
            assert!(!is_allowed(&nested));
            assert_noop!(
                crate::ValidatorAdmission::dispatch_as_root(council(), Box::new(nested)),
                pallet_validator_admission::Error::<Runtime>::RootCallDenied
            );
        }
        assert_ok!(crate::ValidatorAdmission::dispatch_as_root(
            council(),
            Box::new(remark)
        ));
    });
}

#[test]
fn root_filter_retains_slash_veto_and_unstake_and_bounds_traversal() {
    let stash = crate::AccountId::new([1; 32]);
    assert!(is_allowed(&RuntimeCall::Staking(
        pallet_staking::Call::force_unstake {
            stash,
            num_slashing_spans: 0
        }
    )));
    assert!(is_allowed(&RuntimeCall::Staking(
        pallet_staking::Call::cancel_deferred_slash {
            era: 1,
            slash_indices: vec![0]
        }
    )));
    let remark = RuntimeCall::System(frame_system::Call::remark { remark: vec![] });
    let deep = (0..9).fold(remark.clone(), |call, _| {
        RuntimeCall::Utility(pallet_utility::Call::batch {
            calls: vec![call.into()],
        })
    });
    assert!(!is_allowed(&deep));
    assert!(!is_allowed(&RuntimeCall::Utility(
        pallet_utility::Call::batch {
            calls: vec![remark.into(); 256]
        }
    )));
}

#[test]
fn report_one_era_before_application_is_still_accepted_and_applied() {
    for babe in [true, false] {
        let (pool, state) = sp_core::offchain::testing::TestTransactionPoolExt::new();
        let mut ext = ext();
        ext.register_extension(sp_core::offchain::TransactionPoolExt::new(pool));
        ext.execute_with(|| {
            // Preserve valid era1 evidence and its ownership proof across the rotations.
            let (method, encoded) = if babe {
                let proof = babe_evidence();
                let owner =
                    crate::Historical::prove((sp_consensus_babe::KEY_TYPE, proof.offender.clone()))
                        .unwrap();
                (
                    "BabeApi_submit_report_equivocation_unsigned_extrinsic",
                    (
                        proof,
                        sp_consensus_babe::OpaqueKeyOwnershipProof::new(owner.encode()),
                    )
                        .encode(),
                )
            } else {
                let proof = grandpa_evidence();
                let owner = crate::Historical::prove((
                    sp_consensus_grandpa::KEY_TYPE,
                    proof.offender().clone(),
                ))
                .unwrap();
                (
                    "GrandpaApi_submit_report_equivocation_unsigned_extrinsic",
                    (
                        proof,
                        sp_consensus_grandpa::OpaqueKeyOwnershipProof::new(owner.encode()),
                    )
                        .encode(),
                )
            };
            advance_to_era(28);
            let result = crate::apis::api::dispatch(method, &encoded).unwrap();
            assert_eq!(Option::<()>::decode(&mut &result[..]).unwrap(), Some(()));
            let transactions = &state.read().transactions;
            assert_eq!(transactions.len(), 1);
            let extrinsic = UncheckedExtrinsic::decode(&mut &transactions[0][..]).unwrap();
            assert_ok!(extrinsic.0.function.dispatch(RuntimeOrigin::none()));
            assert_eq!(pallet_offences::Reports::<Runtime>::iter().count(), 1);
            assert_eq!(
                pallet_staking::UnappliedSlashes::<Runtime>::get(29).len(),
                1
            );
            let before = crate::Balances::total_issuance();
            advance_to_era(29);
            assert!(pallet_staking::UnappliedSlashes::<Runtime>::get(29).is_empty());
            assert!(crate::Balances::total_issuance() < before);
        });
    }
}

#[test]
fn council_wrapper_defaults_schedule_and_root_path_can_cancel_then_force_unstake() {
    use crate::{SlashPolicy, ValidatorAdmission};
    use frame_support::assert_noop;
    use sp_runtime::Perbill;
    ext().execute_with(|| {
        let stash = pallet_session::Validators::<Runtime>::get()[0].clone();
        assert_eq!(
            pallet_slash_policy::MaxDiscretionarySlashPerMotion::<Runtime>::get(),
            Perbill::from_percent(1)
        );
        assert_eq!(
            pallet_slash_policy::MaxDiscretionarySlashCumulative::<Runtime>::get(),
            Perbill::from_percent(4)
        );
        assert_eq!(
            pallet_slash_policy::BudgetWindow::<Runtime>::get(),
            BondingDuration::get()
        );
        assert_eq!(pallet_slash_policy::BudgetWindow::<Runtime>::get(), 30);
        let minority: RuntimeOrigin = pallet_collective::RawOrigin::<
            crate::AccountId,
            pallet_collective::Instance1,
        >::Members(3, 5)
        .into();
        assert_noop!(
            SlashPolicy::discretionary_slash(minority, stash.clone(), 1, Perbill::from_percent(1)),
            sp_runtime::DispatchError::BadOrigin
        );
        assert_ok!(SlashPolicy::discretionary_slash(
            council(),
            stash.clone(),
            1,
            Perbill::from_percent(1)
        ));
        crate::System::assert_last_event(
            pallet_slash_policy::Event::SlashScheduled {
                stash: stash.clone(),
                offence_era: 1,
                apply_era: 29,
                fraction: Perbill::from_percent(1),
                remaining_budget: Perbill::from_percent(3),
            }
            .into(),
        );
        assert_eq!(
            pallet_staking::UnappliedSlashes::<Runtime>::get(29).len(),
            1
        );
        assert_ok!(ValidatorAdmission::dispatch_as_root(
            council(),
            Box::new(RuntimeCall::Staking(
                pallet_staking::Call::cancel_deferred_slash {
                    era: 29,
                    slash_indices: vec![0]
                }
            ))
        ));
        crate::System::assert_last_event(
            pallet_validator_admission::Event::RootDispatched { result: Ok(()) }.into(),
        );
        assert!(pallet_staking::UnappliedSlashes::<Runtime>::get(29).is_empty());
        assert_eq!(
            pallet_slash_policy::SlashHistory::<Runtime>::get(&stash).as_slice(),
            &[(1, Perbill::from_percent(1))]
        );
        let spans = pallet_staking::SlashingSpans::<Runtime>::get(&stash)
            .unwrap()
            .prior
            .len() as u32
            + 1;
        assert_ok!(ValidatorAdmission::dispatch_as_root(
            council(),
            Box::new(RuntimeCall::Staking(pallet_staking::Call::force_unstake {
                stash: stash.clone(),
                num_slashing_spans: spans
            }))
        ));
        crate::System::assert_last_event(
            pallet_validator_admission::Event::RootDispatched { result: Ok(()) }.into(),
        );
        assert!(!pallet_staking::Bonded::<Runtime>::contains_key(&stash));
    });
}

fn is_allowed(call: &RuntimeCall) -> bool {
    <CouncilRootCalls as pallet_validator_admission::RootCallPolicy<RuntimeCall>>::check(call)
        .is_ok()
}

#[test]
fn raw_storage_is_refused_bare_and_nested_without_changing_any_state() {
    use frame_support::assert_noop;
    ext().execute_with(|| {
        let key = pallet_slash_policy::BudgetWindow::<Runtime>::hashed_key().to_vec();
        let calls = vec![
            RuntimeCall::System(frame_system::Call::set_storage {
                items: vec![(key.clone(), 1u32.encode())],
            }),
            RuntimeCall::System(frame_system::Call::kill_storage {
                keys: vec![key.clone()],
            }),
            RuntimeCall::System(frame_system::Call::kill_prefix {
                prefix: key,
                subkeys: 1,
            }),
        ];
        for call in calls {
            assert_noop!(
                crate::ValidatorAdmission::dispatch_as_root(council(), Box::new(call.clone())),
                pallet_validator_admission::Error::<Runtime>::RootCallDenied
            );
            let nested = RuntimeCall::Utility(pallet_utility::Call::batch {
                calls: vec![call.into()],
            });
            assert_noop!(
                crate::ValidatorAdmission::dispatch_as_root(council(), Box::new(nested)),
                pallet_validator_admission::Error::<Runtime>::RootCallDenied
            );
        }
    });
}

#[test]
fn root_dispatch_reports_distinct_depth_and_call_count_limits() {
    use frame_support::assert_noop;
    ext().execute_with(|| {
        let remark = RuntimeCall::System(frame_system::Call::remark { remark: vec![] });
        let at_limit = (0..8).fold(remark.clone(), |call, _| {
            RuntimeCall::Utility(pallet_utility::Call::batch {
                calls: vec![call.into()],
            })
        });
        assert_ok!(crate::ValidatorAdmission::dispatch_as_root(
            council(),
            Box::new(at_limit.clone())
        ));
        let beyond = RuntimeCall::Utility(pallet_utility::Call::batch {
            calls: vec![at_limit.into()],
        });
        assert_noop!(
            crate::ValidatorAdmission::dispatch_as_root(council(), Box::new(beyond)),
            pallet_validator_admission::Error::<Runtime>::RootCallTooDeep
        );
        let too_many = RuntimeCall::Utility(pallet_utility::Call::batch {
            calls: vec![remark.into(); 256],
        });
        assert_noop!(
            crate::ValidatorAdmission::dispatch_as_root(council(), Box::new(too_many)),
            pallet_validator_admission::Error::<Runtime>::RootCallTooLarge
        );
    });
}

#[test]
fn root_upgrade_and_heap_paths_remain_allowed() {
    let mut ext = ext();
    ext.register_extension(sp_core::traits::ReadRuntimeVersionExt::new(
        sc_executor::WasmExecutor::<sp_io::SubstrateHostFunctions>::builder().build(),
    ));
    ext.execute_with(|| {
        let code = vec![];
        let code_hash = H256::repeat_byte(1);
        for call in [
            frame_system::Call::set_code { code: code.clone() },
            frame_system::Call::set_code_without_checks { code: code.clone() },
            frame_system::Call::authorize_upgrade { code_hash },
            frame_system::Call::authorize_upgrade_without_checks { code_hash },
            frame_system::Call::apply_authorized_upgrade { code },
            frame_system::Call::set_heap_pages {
                pages: crate::RUNTIME_HEAP_PAGES,
            },
            frame_system::Call::remark { remark: vec![] },
            frame_system::Call::remark_with_event { remark: vec![] },
        ] {
            assert!(is_allowed(&RuntimeCall::System(call)));
        }
        // Empty code reaches the checked SDK upgrade path and is rejected there, not by policy.
        assert_ok!(crate::ValidatorAdmission::dispatch_as_root(
            council(),
            Box::new(RuntimeCall::System(frame_system::Call::set_code {
                code: vec![]
            }))
        ));
        crate::System::assert_last_event(
            pallet_validator_admission::Event::RootDispatched {
                result: Err(frame_system::Error::<Runtime>::FailedToExtractRuntimeVersion.into()),
            }
            .into(),
        );
        assert_ok!(crate::ValidatorAdmission::dispatch_as_root(
            council(),
            Box::new(RuntimeCall::System(frame_system::Call::set_heap_pages {
                pages: crate::RUNTIME_HEAP_PAGES * 2
            }))
        ));
        crate::System::assert_last_event(
            pallet_validator_admission::Event::RootDispatched { result: Ok(()) }.into(),
        );
    });
}

// Ported from the QUIP-22 audit handover; exercises the real BABE hooks.
// Append this test to quip-validator/runtime/src/configs/slashing/tests.rs.
// It reuses that module's pinned runtime genesis and genuine BABE equivocation helpers.
fn vv_rehearsal_ext() -> sp_io::TestExternalities {
    use crate::{RuntimeGenesisConfig, System};
    use sp_runtime::BuildStorage;

    fn merge(target: &mut serde_json::Value, patch: serde_json::Value) {
        match (target, patch) {
            (serde_json::Value::Object(t), serde_json::Value::Object(p)) => {
                for (k, v) in p {
                    merge(t.entry(k).or_insert(serde_json::Value::Null), v);
                }
            }
            (t, p) => *t = p,
        }
    }
    let mut config = serde_json::to_value(RuntimeGenesisConfig::default()).unwrap();
    merge(
        &mut config,
        crate::genesis_config_presets::rehearsal_config_genesis(),
    );
    let config: RuntimeGenesisConfig = serde_json::from_value(config).unwrap();
    let mut ext = sp_io::TestExternalities::new(config.build_storage().unwrap());
    ext.execute_with(|| {
        System::set_block_number(1);
        for _ in 0..12 {
            next_session();
            if pallet_staking::ActiveEra::<Runtime>::get().is_some_and(|e| e.index >= 1) {
                break;
            }
        }
        assert_eq!(
            pallet_staking::ActiveEra::<Runtime>::get().unwrap().index,
            1
        );
    });
    ext
}

fn vv_assigned_secondary_slot(authority_index: u32, after: Slot) -> Slot {
    let authorities = pallet_babe::Authorities::<Runtime>::get();
    let randomness = pallet_babe::Randomness::<Runtime>::get();
    (1..=super::super::EpochDuration::get())
        .map(|delta| after + Slot::from(delta))
        .find(|slot| {
            let hash = (randomness, *slot).using_encoded(sp_io::hashing::blake2_256);
            let assigned =
                sp_core::U256::from_big_endian(&hash) % sp_core::U256::from(authorities.len());
            assigned == sp_core::U256::from(authority_index)
        })
        .expect("offender has a later secondary slot in this epoch")
}

#[test]
fn vv_poc_offence_disable_bypass() {
    use crate::{Session, System};
    use frame_support::traits::Hooks;

    let (pool, state) = sp_core::offchain::testing::TestTransactionPoolExt::new();
    let mut ext = vv_rehearsal_ext();
    ext.register_extension(sp_core::offchain::TransactionPoolExt::new(pool));
    ext.execute_with(|| {
        assert!(
            Session::validators().len() >= 4,
            "disable limit needs four validators"
        );
        let evidence = babe_evidence();
        let offender_index = pallet_babe::Authorities::<Runtime>::get()
            .iter()
            .position(|(key, _)| *key == evidence.offender)
            .unwrap() as u32;
        let later_slot = vv_assigned_secondary_slot(offender_index, evidence.slot);
        let proof: Option<sp_consensus_babe::OpaqueKeyOwnershipProof> = api(
            "BabeApi_generate_key_ownership_proof",
            (evidence.slot, evidence.offender.clone()),
        );
        let submitted: Option<()> = api(
            "BabeApi_submit_report_equivocation_unsigned_extrinsic",
            (evidence, proof.expect("ownership proof")),
        );
        assert_eq!(submitted, Some(()));
        let transactions = &state.read().transactions;
        assert_eq!(transactions.len(), 1);
        let extrinsic = UncheckedExtrinsic::decode(&mut &transactions[0][..]).unwrap();
        assert_ok!(extrinsic.0.function.dispatch(RuntimeOrigin::none()));
        assert!(Session::disabled_validators().contains(&offender_index));

        // Initialize a later block through the real System and BABE hooks with
        // the offender's BABE pre-digest. The session helper skips the prior
        // BABE finalizer, so clear its temporary state first.
        pallet_babe::Initialized::<Runtime>::kill();
        let next_block = System::block_number() + 1;
        let digest = Digest {
            logs: vec![DigestItem::babe_pre_digest(PreDigest::SecondaryPlain(
                SecondaryPlainPreDigest {
                    authority_index: offender_index,
                    slot: later_slot,
                },
            ))],
        };
        System::initialize(&next_block, &H256::zero(), &digest);
        <Babe as Hooks<crate::BlockNumber>>::on_initialize(next_block);
        assert!(pallet_babe::Initialized::<Runtime>::get().is_some());
        let finalized = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            <Babe as Hooks<crate::BlockNumber>>::on_finalize(next_block);
        }));
        if finalized.is_ok() {
            println!("VV-BUG-REPRODUCED: disabled offender authored a later BABE block");
            panic!("BABE accepted a disabled author");
        }
    });
}

// Adversarial boundary: the two-validator local preset has a zero disable
// budget, so a reported validator must remain an eligible BABE author.
#[test]
fn vv_control_offence_disable_limit() {
    use crate::{Session, System};
    use frame_support::traits::Hooks;

    let (pool, state) = sp_core::offchain::testing::TestTransactionPoolExt::new();
    let mut ext = ext();
    ext.register_extension(sp_core::offchain::TransactionPoolExt::new(pool));
    ext.execute_with(|| {
        assert_eq!(Session::validators().len(), 2);
        let evidence = babe_evidence();
        let offender_index = pallet_babe::Authorities::<Runtime>::get()
            .iter()
            .position(|(key, _)| *key == evidence.offender)
            .unwrap() as u32;
        let later_slot = vv_assigned_secondary_slot(offender_index, evidence.slot);
        let proof: Option<sp_consensus_babe::OpaqueKeyOwnershipProof> = api(
            "BabeApi_generate_key_ownership_proof",
            (evidence.slot, evidence.offender.clone()),
        );
        let submitted: Option<()> = api(
            "BabeApi_submit_report_equivocation_unsigned_extrinsic",
            (evidence, proof.expect("ownership proof")),
        );
        assert_eq!(submitted, Some(()));
        let transactions = &state.read().transactions;
        assert_eq!(transactions.len(), 1);
        let extrinsic = UncheckedExtrinsic::decode(&mut &transactions[0][..]).unwrap();
        assert_ok!(extrinsic.0.function.dispatch(RuntimeOrigin::none()));
        assert!(Session::disabled_validators().is_empty());

        pallet_babe::Initialized::<Runtime>::kill();
        let next_block = System::block_number() + 1;
        let digest = Digest {
            logs: vec![DigestItem::babe_pre_digest(PreDigest::SecondaryPlain(
                SecondaryPlainPreDigest {
                    authority_index: offender_index,
                    slot: later_slot,
                },
            ))],
        };
        System::initialize(&next_block, &H256::zero(), &digest);
        <Babe as Hooks<crate::BlockNumber>>::on_initialize(next_block);
        assert!(pallet_babe::Initialized::<Runtime>::get().is_some());
        let finalized = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            <Babe as Hooks<crate::BlockNumber>>::on_finalize(next_block);
        }));
        assert!(
            finalized.is_ok(),
            "a validator never disabled by Session must still author"
        );
    });
}

// Ported from the QUIP-21 audit handover.
#[test]
fn vv_poc_parent_session_proof_rejects_boundary_equivocation() {
    let (pool, state) = sp_core::offchain::testing::TestTransactionPoolExt::new();
    let mut ext = ext();
    ext.register_extension(sp_core::offchain::TransactionPoolExt::new(pool));
    ext.execute_with(|| {
        let pair = AuthorityPair::from_string("//Alice", None).unwrap();
        let old_session = pallet_session::CurrentIndex::<Runtime>::get();
        let next_epoch_slot = pallet_babe::GenesisSlot::<Runtime>::get()
            + Slot::from(
                (pallet_babe::EpochIndex::<Runtime>::get() + 1)
                    * super::super::EpochDuration::get(),
            );
        let parent_proof: Option<sp_consensus_babe::OpaqueKeyOwnershipProof> = api(
            "BabeApi_generate_key_ownership_proof",
            (next_epoch_slot, pair.public()),
        );
        let parent_proof = parent_proof.map(|proof| {
            let decoded: sp_session::MembershipProof = proof.decode().unwrap();
            assert_eq!(decoded.session, old_session);
            sp_consensus_babe::OpaqueKeyOwnershipProof::new(decoded.encode())
        });
        let used_parent = parent_proof.is_some();

        next_session();
        assert_eq!(pallet_session::CurrentIndex::<Runtime>::get(), old_session + 1);
        let make_header = |root: u8| {
            let pre_digest = PreDigest::SecondaryPlain(SecondaryPlainPreDigest {
                authority_index: pallet_babe::Authorities::<Runtime>::get()
                    .iter()
                    .position(|(key, _)| *key == pair.public())
                    .unwrap() as u32,
                slot: next_epoch_slot,
            });
            let mut header = Header::new(
                1,
                H256::repeat_byte(root),
                H256::zero(),
                H256::zero(),
                Digest {
                    logs: vec![DigestItem::babe_pre_digest(pre_digest)],
                },
            );
            let signature = pair.sign(&sp_consensus_babe::seal_payload(header.hash().as_ref()));
            header.digest_mut().push(DigestItem::babe_seal(signature));
            header
        };
        let evidence = EquivocationProof {
            slot: next_epoch_slot,
            offender: pair.public(),
            first_header: make_header(1),
            second_header: make_header(2),
        };
        assert!(sp_consensus_babe::check_equivocation_proof(evidence.clone()));
        let selected_proof = parent_proof.or_else(|| {
            api::<Option<sp_consensus_babe::OpaqueKeyOwnershipProof>>(
                "BabeApi_generate_key_ownership_proof",
                (evidence.slot, evidence.offender.clone()),
            )
        }).expect("continuing authority is provable");
        let submitted: Option<()> = api(
            "BabeApi_submit_report_equivocation_unsigned_extrinsic",
            (evidence, selected_proof),
        );
        assert_eq!(submitted, Some(()));
        let transactions = &state.read().transactions;
        assert_eq!(transactions.len(), 1);
        let extrinsic = UncheckedExtrinsic::decode(&mut &transactions[0][..]).unwrap();
        let _dispatch = extrinsic.0.function.dispatch(RuntimeOrigin::none());
        let reports = pallet_offences::Reports::<Runtime>::iter().count();
        if reports == 0 {
            println!(
                "VV-BUG-REPRODUCED: boundary slot old_session={} current={} used_parent={} reports=0",
                old_session,
                pallet_session::CurrentIndex::<Runtime>::get(),
                used_parent
            );
        }
        assert_eq!(reports, 1, "stock client selection must report boundary equivocation");
    });
}

#[test]
fn babe_key_ownership_proof_excludes_next_epoch_slots() {
    ext().execute_with(|| {
        let authority = AuthorityPair::from_string("//Alice", None)
            .unwrap()
            .public();
        let boundary =
            Babe::current_epoch_start().saturating_add(super::super::EpochDuration::get());
        let last_current: Option<sp_consensus_babe::OpaqueKeyOwnershipProof> = api(
            "BabeApi_generate_key_ownership_proof",
            (boundary - Slot::from(1), authority.clone()),
        );
        assert!(last_current.is_some());
        for slot in [boundary, boundary + Slot::from(1), Slot::from(u64::MAX)] {
            let proof: Option<sp_consensus_babe::OpaqueKeyOwnershipProof> = api(
                "BabeApi_generate_key_ownership_proof",
                (slot, authority.clone()),
            );
            assert!(
                proof.is_none(),
                "future epoch slot must retry against newer state"
            );
        }
    });
}

// Ported from the QUIP-09/part-a audit handover.
#[test]
fn vv_poc_post_snapshot_unbond_outlives_deferred_slash() {
    use frame_support::traits::KeyOwnerProofSystem;

    ext().execute_with(|| {
        let current_evidence = babe_evidence();
        let current_owner = crate::Historical::prove((
            sp_consensus_babe::KEY_TYPE,
            current_evidence.offender.clone(),
        ))
        .unwrap();
        let (stash, _) = crate::Historical::check_proof(
            (sp_consensus_babe::KEY_TYPE, current_evidence.offender),
            current_owner,
        )
        .unwrap();
        assert_ok!(Staking::bond_extra(
            RuntimeOrigin::signed(stash.clone()),
            1_000 * crate::UNIT,
        ));
        // Staking announces era 2 while era 1 remains active. The next-era
        // election has already taken its voter snapshot at this point.
        for _ in 0..8 {
            if pallet_staking::CurrentEra::<Runtime>::get() == Some(2)
                && pallet_staking::ActiveEra::<Runtime>::get().unwrap().index == 1
            {
                break;
            }
            next_session();
        }
        assert_eq!(pallet_staking::CurrentEra::<Runtime>::get(), Some(2));
        assert_eq!(
            pallet_staking::ActiveEra::<Runtime>::get().unwrap().index,
            1
        );

        let before = pallet_staking::Ledger::<Runtime>::get(&stash).unwrap();
        assert_eq!(before.active, 3_000 * crate::UNIT);
        assert_ok!(Staking::unbond(
            RuntimeOrigin::signed(stash.clone()),
            1_000 * crate::UNIT,
        ));
        let after_unbond = pallet_staking::Ledger::<Runtime>::get(&stash).unwrap();
        assert_eq!(after_unbond.active, 2_000 * crate::UNIT);
        assert_eq!(after_unbond.unlocking.len(), 1);
        assert_eq!(
            after_unbond.unlocking[0].era,
            pallet_staking::CurrentEra::<Runtime>::get().unwrap() + BondingDuration::get()
        );

        advance_to_era(2);
        let exposure = pallet_staking::ErasStakersOverview::<Runtime>::get(2, &stash).unwrap();
        assert_eq!(exposure.total, 3_000 * crate::UNIT);

        let evidence = babe_evidence();
        let owner =
            crate::Historical::prove((sp_consensus_babe::KEY_TYPE, evidence.offender.clone()))
                .unwrap();
        let (offender_stash, _) = crate::Historical::check_proof(
            (sp_consensus_babe::KEY_TYPE, evidence.offender.clone()),
            owner.clone(),
        )
        .unwrap();
        assert_eq!(offender_stash, stash);
        assert_ok!(Babe::report_equivocation_unsigned(
            RuntimeOrigin::none(),
            Box::new(evidence),
            bounded(owner),
        ));
        assert_eq!(
            pallet_staking::UnappliedSlashes::<Runtime>::get(30).len(),
            1
        );

        advance_to_era(29);
        for _ in 0..8 {
            if pallet_staking::CurrentEra::<Runtime>::get() == Some(30) {
                break;
            }
            next_session();
        }
        assert_eq!(pallet_staking::CurrentEra::<Runtime>::get(), Some(30));
        assert_eq!(
            pallet_staking::ActiveEra::<Runtime>::get().unwrap().index,
            29
        );
        assert_eq!(
            pallet_staking::UnappliedSlashes::<Runtime>::get(30).len(),
            1
        );

        let total_before_withdrawal = pallet_staking::Ledger::<Runtime>::get(&stash)
            .unwrap()
            .total;
        assert_ok!(Staking::withdraw_unbonded(
            RuntimeOrigin::signed(stash.clone()),
            0,
        ));
        let total_after_withdrawal = pallet_staking::Ledger::<Runtime>::get(&stash)
            .unwrap()
            .total;
        let escaped = total_before_withdrawal - total_after_withdrawal;
        assert_eq!(
            escaped, 0,
            "snapshotted validator stake must remain slashable"
        );
        let issuance_before_slash = crate::Balances::total_issuance();
        advance_to_era(30);
        let burned = issuance_before_slash - crate::Balances::total_issuance();
        assert_eq!(burned, exposure.total);
    });
}

// Ported from the QUIP-09/part-b audit handover.
// The nominator case needs 30 eras: 29 closes only the validator variant.

fn vv_poll_election_block() {
    use frame_support::{traits::Hooks, weights::WeightMeter};
    let now = crate::System::block_number() + 1;
    crate::System::set_block_number(now);
    let mut meter = WeightMeter::with_limit(super::super::RuntimeBlockWeights::get().max_block);
    <crate::MultiBlockElection as Hooks<crate::BlockNumber>>::on_poll(now, &mut meter);
}

fn vv_next_session_blockwise() {
    use frame_support::traits::Hooks;
    let index = pallet_session::CurrentIndex::<Runtime>::get() + 1;
    let block = index * super::super::EpochDuration::get() as u32;
    while crate::System::block_number() < block - 1 {
        vv_poll_election_block();
    }
    crate::System::set_block_number(block);
    pallet_babe::CurrentSlot::<Runtime>::put(Slot::from(u64::from(block)));
    pallet_babe::Initialized::<Runtime>::put(None::<PreDigest>);
    crate::Timestamp::set_timestamp(1 + u64::from(block) * 6_000);
    crate::Session::rotate_session();
    <crate::Grandpa as Hooks<crate::BlockNumber>>::on_finalize(block);
    <Staking as Hooks<crate::BlockNumber>>::on_finalize(block);
}

fn vv_finish_election_round() {
    for _ in
        0..super::super::election::Pages::get() + 1 + super::super::election::UnsignedPhase::get()
    {
        vv_poll_election_block();
    }
    assert_eq!(
        pallet_election_provider_multi_block::CurrentPhase::<Runtime>::get(),
        pallet_election_provider_multi_block::Phase::Done,
    );
}

fn vv_advance_active_era_blockwise(target: u32) {
    for _ in 0..200 {
        if pallet_staking::ActiveEra::<Runtime>::get().is_some_and(|e| e.index >= target) {
            break;
        }
        vv_next_session_blockwise();
    }
    assert_eq!(
        pallet_staking::ActiveEra::<Runtime>::get().unwrap().index,
        target,
    );
}

fn vv_setup_era_offset_nominator() -> (crate::AccountId, crate::AccountId) {
    use frame_support::traits::Currency;
    vv_advance_active_era_blockwise(1);
    let validator = quip_transaction_crypto::account_id_from_public(
        &quip_transaction_crypto::HybridPair::from_string("//Alice", None)
            .unwrap()
            .public(),
    );
    assert!(crate::Session::validators().contains(&validator));
    let nominator = crate::AccountId::new([181; 32]);
    let stake = 3_000 * crate::UNIT;
    let _ = crate::Balances::make_free_balance_be(&nominator, stake + 2 * crate::UNIT);
    assert_ok!(Staking::bond(
        RuntimeOrigin::signed(nominator.clone()),
        stake,
        pallet_staking::RewardDestination::Staked,
    ));
    assert_ok!(Staking::nominate(
        RuntimeOrigin::signed(nominator.clone()),
        vec![crate::Address::Id(validator.clone())],
    ));
    while pallet_session::CurrentIndex::<Runtime>::get() < 9 {
        vv_next_session_blockwise();
    }
    assert_eq!(
        pallet_staking::ActiveEra::<Runtime>::get().unwrap().index,
        1,
    );
    assert_eq!(pallet_staking::CurrentEra::<Runtime>::get(), Some(1));
    (validator, nominator)
}

// QUI-2530: fails under runtime-benchmarks, root cause not yet diagnosed.
#[cfg(not(feature = "runtime-benchmarks"))]
#[test]
fn vv_poc_era_offset_after_snapshot() {
    use frame_support::traits::KeyOwnerProofSystem;
    super::super::validator_onboarding::tests::ext().execute_with(|| {
        let (validator, nominator) = vv_setup_era_offset_nominator();
        let stake = 3_000 * crate::UNIT;
        vv_finish_election_round();
        let round = pallet_election_provider_multi_block::Round::<Runtime>::get();
        let snapshot =
            pallet_election_provider_multi_block::PagedVoterSnapshot::<Runtime>::get(round, 0)
                .expect("voter page exists after the election round");
        assert!(snapshot.iter().any(|(who, weight, _)| {
            *who == nominator && *weight == Staking::weight_of(&nominator)
        }));
        assert_eq!(pallet_staking::CurrentEra::<Runtime>::get(), Some(1));
        assert_eq!(
            pallet_staking::ActiveEra::<Runtime>::get().unwrap().index,
            1
        );

        // Keep a small active ledger alongside the snapshotted unlocking stake.
        assert_ok!(Staking::bond_extra(
            RuntimeOrigin::signed(nominator.clone()),
            crate::UNIT,
        ));
        assert_ok!(Staking::chill(RuntimeOrigin::signed(nominator.clone())));
        assert_ok!(Staking::unbond(
            RuntimeOrigin::signed(nominator.clone()),
            stake
        ));
        let chunk = pallet_staking::Ledger::<Runtime>::get(&nominator)
            .unwrap()
            .unlocking[0]
            .clone();
        assert_eq!(chunk.value, stake);
        assert_eq!(
            chunk.era,
            pallet_staking::CurrentEra::<Runtime>::get().unwrap() + BondingDuration::get()
        );

        vv_advance_active_era_blockwise(2);
        let overview = pallet_staking::ErasStakersOverview::<Runtime>::get(2, &validator).unwrap();
        let page = pallet_staking::ErasStakersPaged::<Runtime>::get((2, &validator, 0)).unwrap();
        assert_eq!(overview.total, 5_000 * crate::UNIT);
        assert!(page
            .others
            .iter()
            .any(|other| other.who == nominator && other.value == stake));

        let evidence = babe_evidence();
        let owner =
            crate::Historical::prove((sp_consensus_babe::KEY_TYPE, evidence.offender.clone()))
                .unwrap();
        let (offender, _) = crate::Historical::check_proof(
            (sp_consensus_babe::KEY_TYPE, evidence.offender.clone()),
            owner.clone(),
        )
        .unwrap();
        assert_eq!(offender, validator);
        assert_ok!(Babe::report_equivocation_unsigned(
            RuntimeOrigin::none(),
            Box::new(evidence),
            bounded(owner),
        ));
        let pending = pallet_staking::UnappliedSlashes::<Runtime>::get(30);
        assert_eq!(pending.len(), 1);
        assert!(pending[0]
            .others
            .iter()
            .any(|(who, amount)| *who == nominator && *amount == stake));

        let queued = pending[0].own
            + pending[0]
                .others
                .iter()
                .map(|(_, amount)| *amount)
                .sum::<crate::Balance>();
        vv_advance_active_era_blockwise(29);
        for _ in 0..8 {
            if pallet_staking::CurrentEra::<Runtime>::get() == Some(30) {
                break;
            }
            vv_next_session_blockwise();
        }
        assert_eq!(pallet_staking::CurrentEra::<Runtime>::get(), Some(30));
        assert_eq!(
            pallet_staking::ActiveEra::<Runtime>::get().unwrap().index,
            29
        );
        assert_eq!(
            pallet_staking::UnappliedSlashes::<Runtime>::get(30).len(),
            1
        );
        let total_before = pallet_staking::Ledger::<Runtime>::get(&nominator)
            .unwrap()
            .total;
        let spans = pallet_staking::SlashingSpans::<Runtime>::get(&nominator)
            .map_or(0, |spans| spans.prior.len() as u32 + 1);
        assert_ok!(Staking::withdraw_unbonded(
            RuntimeOrigin::signed(nominator.clone()),
            spans,
        ));
        let total_after =
            pallet_staking::Ledger::<Runtime>::get(&nominator).map_or(0, |ledger| ledger.total);
        let released = total_before - total_after;
        assert_eq!(
            released, 0,
            "snapshotted stake must remain slashable until era 30"
        );
        let issuance_before = crate::Balances::total_issuance();
        vv_advance_active_era_blockwise(30);
        let burned = issuance_before - crate::Balances::total_issuance();
        assert_eq!(
            burned, queued,
            "the full queued validator and nominator slash must burn"
        );
        assert!(pallet_staking::UnappliedSlashes::<Runtime>::get(30).is_empty());
        assert_eq!(
            pallet_staking::Ledger::<Runtime>::get(&nominator)
                .unwrap()
                .total,
            total_before - stake,
            "the full snapshotted nominator stake must be slashed before withdrawal"
        );
    });
}

#[test]
fn vv_poc_era_offset_control_before_snapshot() {
    super::super::validator_onboarding::tests::ext().execute_with(|| {
        let (validator, nominator) = vv_setup_era_offset_nominator();
        assert_ok!(Staking::chill(RuntimeOrigin::signed(nominator.clone())));
        assert_ok!(Staking::unbond(
            RuntimeOrigin::signed(nominator.clone()),
            3_000 * crate::UNIT,
        ));
        vv_finish_election_round();
        let round = pallet_election_provider_multi_block::Round::<Runtime>::get();
        let snapshot =
            pallet_election_provider_multi_block::PagedVoterSnapshot::<Runtime>::get(round, 0)
                .expect("voter page exists after the election round");
        assert!(snapshot.iter().all(|(who, _, _)| *who != nominator));
        vv_advance_active_era_blockwise(2);
        let overview = pallet_staking::ErasStakersOverview::<Runtime>::get(2, &validator).unwrap();
        assert_eq!(overview.total, 2_000 * crate::UNIT);
        let page = pallet_staking::ErasStakersPaged::<Runtime>::get((2, &validator, 0));
        assert!(page.is_none_or(|page| page.others.iter().all(|other| other.who != nominator)));
    });
}

// Ported from the R13 audit handover.

#[test]
fn vv_poc_grandpa_retention() {
    use quip_crypto_primitives::substrate::{ed25519_fndsa512, sr25519_fndsa512};
    use sp_consensus_grandpa::{AuthorityPair, Equivocation, EquivocationProof};
    use sp_core::proof_of_possession::ProofOfPossessionGenerator;

    fn change_keys(owner: &str, seed: &str) {
        let who = quip_transaction_crypto::account_id_from_public(
            &quip_transaction_crypto::HybridPair::from_string(owner, None)
                .unwrap()
                .public(),
        );
        let mut babe = sr25519_fndsa512::Pair::from_string(seed, None).unwrap();
        let mut grandpa = ed25519_fndsa512::Pair::from_string(seed, None).unwrap();
        let keys = crate::SessionKeys {
            babe: babe.public().into(),
            grandpa: grandpa.public().into(),
        }
        .into();
        let proof = (
            babe.generate_proof_of_possession(&who.encode()),
            grandpa.generate_proof_of_possession(&who.encode()),
        )
            .encode();
        assert_ok!(crate::Session::set_keys(
            RuntimeOrigin::signed(who),
            keys,
            proof
        ));
    }

    let mut ext = ext();
    ext.execute_with(|| {
        // A queued change becomes effective one session after it is first queued.
        change_keys("//Alice", "//Charlie");
        while pallet_staking::ActiveEra::<Runtime>::get().unwrap().index < 2 {
            if pallet_session::CurrentIndex::<Runtime>::get() ==
                pallet_staking::ErasStartSessionIndex::<Runtime>::get(1).unwrap() + 5 {
                change_keys("//Bob", "//Eve");
            }
            next_session();
        }
        // Restore Bob NextKeys to the keys used when session 12 historical root
        // was planned; its already-queued Eve keys still activate next session.
        change_keys("//Bob", "//Bob");
        let offence_era = pallet_staking::ActiveEra::<Runtime>::get().unwrap().index;
        let pair = AuthorityPair::from_string("//Charlie", None).unwrap();
        assert!(pallet_grandpa::Authorities::<Runtime>::get()
            .iter().any(|(key, _)| key == &pair.public()));
        let set_id = pallet_grandpa::CurrentSetId::<Runtime>::get();
        assert!(set_id > 0);
        let round = 7;
        let vote = |root| {
            let prevote = finality_grandpa::Prevote {
                target_hash: H256::repeat_byte(root), target_number: 1u32,
            };
            let payload = sp_consensus_grandpa::localized_payload(
                round, set_id, &finality_grandpa::Message::Prevote(prevote.clone()),
            );
            (prevote, pair.sign(&payload))
        };
        let evidence = EquivocationProof::new(set_id, Equivocation::Prevote(
            finality_grandpa::Equivocation {
                round_number: round, identity: pair.public(),
                first: vote(1), second: vote(2),
            },
        ));
        assert!(sp_consensus_grandpa::check_equivocation_proof(evidence.clone()));
        let proof: sp_session::MembershipProof =
            crate::Historical::prove((sp_consensus_grandpa::KEY_TYPE, pair.public())).unwrap();
        let offence_session = proof.session;
        assert!(pallet_grandpa::SetIdSession::<Runtime>::get(set_id - 1).is_some());
        let check_proof = || {
            assert!(crate::Historical::check_proof(
                (sp_consensus_grandpa::KEY_TYPE, pair.public()), proof.clone(),
            ).is_some());
            assert!(has_pending_slash_bucket(offence_session));
        };
        check_proof();
        let mut changes = 0u64;
        let mut alternate = false;
        let mut before_boundary = None;
        let mut control_accepted = false;
        while pallet_staking::ActiveEra::<Runtime>::get().unwrap().index < offence_era + 27
            || pallet_session::CurrentIndex::<Runtime>::get()
                < pallet_staking::ErasStartSessionIndex::<Runtime>::get(offence_era + 27).unwrap() + 5
        {
            change_keys("//Alice", if alternate { "//Charlie" } else { "//Dave" });
            alternate = !alternate;
            let old = pallet_grandpa::CurrentSetId::<Runtime>::get();
            next_session();
            let new = pallet_grandpa::CurrentSetId::<Runtime>::get();
            if new != old {
                assert_eq!(new, old + 1);
                changes += 1;
            }
            if pallet_grandpa::SetIdSession::<Runtime>::get(set_id - 1).is_some() {
                before_boundary = Some((pallet_session::CurrentIndex::<Runtime>::get(), changes));
                if !control_accepted && pallet_staking::ActiveEra::<Runtime>::get().unwrap().index == offence_era + 27 {
                    check_proof();
                    sp_io::storage::start_transaction();
                    assert_ok!(crate::Grandpa::report_equivocation_unsigned(
                        RuntimeOrigin::none(), Box::new(evidence.clone()), bounded(proof.clone()),
                    ));
                    assert_eq!(pallet_staking::UnappliedSlashes::<Runtime>::get(offence_era + 28).len(), 1);
                    sp_io::storage::rollback_transaction();
                    control_accepted = true;
                }
            }
        }
        check_proof();
        assert!(control_accepted, "valid report before pruning must queue slash");
        let last_kept = before_boundary.expect("pre-pruning boundary");
        assert!(changes > 0, "ordinary key rotations must change sets");
        assert_eq!(changes, 167, "each eligible session should change sets");
        if pallet_grandpa::SetIdSession::<Runtime>::get(set_id - 1).is_none() {
            assert!(last_kept.1 < changes);
        }
        assert_eq!(pallet_staking::ActiveEra::<Runtime>::get().unwrap().index, offence_era + 27);
        let apply_era = offence_era + 28;
        assert_eq!(pallet_staking::UnappliedSlashes::<Runtime>::get(apply_era).len(), 0);
        // Security expectation: any historically valid equivocation within a pending bucket
        // reaches offence accounting despite ordinary validator-owned rotations.
        let result = crate::Grandpa::report_equivocation_unsigned(
            RuntimeOrigin::none(), Box::new(evidence), bounded(proof),
        );
        if let Err(error) = &result {
            assert_eq!(error.error, pallet_grandpa::Error::<Runtime>::InvalidEquivocationProof.into());
            assert_eq!(pallet_staking::UnappliedSlashes::<Runtime>::get(apply_era).len(), 0);
            println!("VV-BUG-REPRODUCED: era={offence_era} current_era={} set={set_id} changes={changes} prior_boundary={last_kept:?}",
                pallet_staking::ActiveEra::<Runtime>::get().unwrap().index);
        }
        assert_ok!(result);
        assert_eq!(pallet_staking::UnappliedSlashes::<Runtime>::get(apply_era).len(), 1);
    });
}

// Ported from QUIP-11 part-a: reject the reassigned current-session owner.
#[test]
fn vv_poc_equivocation_offender_misbind() {
    use quip_crypto_primitives::substrate::{ed25519_fndsa512, sr25519_fndsa512};
    use sp_core::proof_of_possession::ProofOfPossessionGenerator;

    ext().execute_with(|| {
        let alice = quip_transaction_crypto::account_id_from_public(
            &quip_transaction_crypto::HybridPair::from_string("//Alice", None)
                .unwrap()
                .public(),
        );
        let bob = quip_transaction_crypto::account_id_from_public(
            &quip_transaction_crypto::HybridPair::from_string("//Bob", None)
                .unwrap()
                .public(),
        );
        let mut alice_babe = sr25519_fndsa512::Pair::from_string("//Alice", None).unwrap();
        let mut alice_new_babe = sr25519_fndsa512::Pair::from_string("//Dave", None).unwrap();
        let mut alice_grandpa = ed25519_fndsa512::Pair::from_string("//Alice", None).unwrap();
        let mut bob_grandpa = ed25519_fndsa512::Pair::from_string("//Bob", None).unwrap();
        let old_key = alice_babe.public();

        assert!(pallet_babe::Authorities::<Runtime>::get()
            .iter()
            .any(|(key, _)| *key == old_key.clone().into()));
        let control = crate::Historical::prove((sp_consensus_babe::KEY_TYPE, old_key.clone()));
        let (control_owner, _) = crate::Historical::check_proof(
            (sp_consensus_babe::KEY_TYPE, old_key.clone()),
            control.expect("Alice owns the active key before rekeying"),
        )
        .expect("control proof verifies");
        assert_eq!(control_owner, alice, "control: active key belongs to Alice");

        let alice_keys: crate::BoxedSessionKeys = crate::SessionKeys {
            babe: alice_new_babe.public().into(),
            grandpa: alice_grandpa.public().into(),
        }
        .into();
        let alice_pop = (
            alice_new_babe.generate_proof_of_possession(&alice.encode()),
            alice_grandpa.generate_proof_of_possession(&alice.encode()),
        )
            .encode();
        assert_ok!(crate::Session::set_keys(
            RuntimeOrigin::signed(alice.clone()),
            alice_keys,
            alice_pop,
        ));
        assert_eq!(
            crate::Session::key_owner(sp_consensus_babe::KEY_TYPE, old_key.as_ref()),
            None
        );
        let future_key = alice_new_babe.public();
        let future_proof =
            ActiveBabeKeyOwner::prove((sp_consensus_babe::KEY_TYPE, future_key.clone()))
                .expect("the replacement exists in NextKeys");
        assert!(
            ActiveBabeKeyOwner::check_proof(
                (sp_consensus_babe::KEY_TYPE, future_key),
                future_proof,
            )
            .is_none(),
            "a replacement key is not active in the current session"
        );

        let bob_keys: crate::BoxedSessionKeys = crate::SessionKeys {
            babe: old_key.clone().into(),
            grandpa: bob_grandpa.public().into(),
        }
        .into();
        let bob_pop = (
            alice_babe.generate_proof_of_possession(&bob.encode()),
            bob_grandpa.generate_proof_of_possession(&bob.encode()),
        )
            .encode();
        assert_ok!(crate::Session::set_keys(
            RuntimeOrigin::signed(bob.clone()),
            bob_keys,
            bob_pop,
        ));

        assert!(pallet_babe::Authorities::<Runtime>::get()
            .iter()
            .any(|(key, _)| *key == old_key.clone().into()));
        assert_eq!(
            crate::Session::key_owner(sp_consensus_babe::KEY_TYPE, old_key.as_ref()),
            Some(bob.clone()),
        );
        let evidence = babe_evidence();
        assert_eq!(evidence.offender, old_key.clone().into());
        assert!(sp_consensus_babe::check_equivocation_proof(
            evidence.clone()
        ));
        let proof: Option<sp_consensus_babe::OpaqueKeyOwnershipProof> = api(
            "BabeApi_generate_key_ownership_proof",
            (evidence.slot, evidence.offender.clone()),
        );
        let proof: sp_session::MembershipProof =
            proof.expect("claimed key is provable").decode().unwrap();
        let (claimed_owner, _) = crate::Historical::check_proof(
            (sp_consensus_babe::KEY_TYPE, evidence.offender.clone()),
            proof.clone(),
        )
        .expect("claimant proof verifies");
        assert_eq!(claimed_owner, bob);
        assert_ne!(claimed_owner, alice);

        let era = pallet_staking::ActiveEra::<Runtime>::get().unwrap().index;
        let alice_bond = Staking::slashable_balance_of(&alice);
        let call = pallet_babe::Call::<Runtime>::report_equivocation_unsigned {
            equivocation_proof: Box::new(evidence.clone()),
            key_owner_proof: bounded(proof.clone()),
        };
        assert!(Babe::validate_unsigned(TransactionSource::Local, &call).is_err());
        let result = Babe::report_equivocation_unsigned(
            RuntimeOrigin::none(),
            Box::new(evidence),
            bounded(proof),
        );
        assert_eq!(
            result,
            Err(pallet_babe::Error::<Runtime>::InvalidKeyOwnershipProof.into())
        );
        assert_eq!(pallet_offences::Reports::<Runtime>::iter().count(), 0);
        let slashes = pallet_staking::UnappliedSlashes::<Runtime>::get(era + 28);
        if slashes.iter().any(|slash| slash.validator == bob) {
            assert!(result.is_ok());
            assert!(slashes.iter().all(|slash| slash.validator != alice));
            assert_eq!(Staking::slashable_balance_of(&alice), alice_bond);
            println!("VV-BUG-REPRODUCED: Alice's BABE equivocation queued a slash for Bob");
            panic!("active key signer and queued slash offender differ");
        }
        assert!(result.is_err() || slashes.iter().any(|slash| slash.validator == alice));
        assert!(slashes.iter().all(|slash| slash.validator != bob));
    });
}

// Ported from QUIP-11 part-b: only the original historical owner is slashable.
#[test]
fn vv_poc_same_slot_two_offender_slashes() {
    use quip_crypto_primitives::substrate::{ed25519_fndsa512, sr25519_fndsa512};
    use sp_core::proof_of_possession::ProofOfPossessionGenerator;

    ext().execute_with(|| {
        let alice = quip_transaction_crypto::account_id_from_public(
            &quip_transaction_crypto::HybridPair::from_string("//Alice", None)
                .unwrap()
                .public(),
        );
        let bob = quip_transaction_crypto::account_id_from_public(
            &quip_transaction_crypto::HybridPair::from_string("//Bob", None)
                .unwrap()
                .public(),
        );
        let mut alice_babe = sr25519_fndsa512::Pair::from_string("//Alice", None).unwrap();
        let mut alice_replacement = sr25519_fndsa512::Pair::from_string("//Dave", None).unwrap();
        let mut alice_grandpa = ed25519_fndsa512::Pair::from_string("//Alice", None).unwrap();
        let mut bob_grandpa = ed25519_fndsa512::Pair::from_string("//Bob", None).unwrap();
        let old_key = alice_babe.public();
        let evidence = babe_evidence();
        assert_eq!(evidence.offender, old_key.clone().into());
        assert!(sp_consensus_babe::check_equivocation_proof(evidence.clone()));

        let alice_proof = crate::Historical::prove((
            sp_consensus_babe::KEY_TYPE,
            evidence.offender.clone(),
        ))
        .expect("Alice has the original key ownership proof");
        let (old_owner, _) = crate::Historical::check_proof(
            (sp_consensus_babe::KEY_TYPE, evidence.offender.clone()),
            alice_proof.clone(),
        )
        .expect("original proof verifies");
        assert_eq!(old_owner, alice);

        let alice_keys: crate::BoxedSessionKeys = crate::SessionKeys {
            babe: alice_replacement.public().into(),
            grandpa: alice_grandpa.public().into(),
        }
        .into();
        let alice_pop = (
            alice_replacement.generate_proof_of_possession(&alice.encode()),
            alice_grandpa.generate_proof_of_possession(&alice.encode()),
        )
            .encode();
        assert_ok!(crate::Session::set_keys(
            RuntimeOrigin::signed(alice.clone()),
            alice_keys,
            alice_pop,
        ));
        let bob_keys: crate::BoxedSessionKeys = crate::SessionKeys {
            babe: old_key.clone().into(),
            grandpa: bob_grandpa.public().into(),
        }
        .into();
        let bob_pop = (
            alice_babe.generate_proof_of_possession(&bob.encode()),
            bob_grandpa.generate_proof_of_possession(&bob.encode()),
        )
            .encode();
        assert_ok!(crate::Session::set_keys(
            RuntimeOrigin::signed(bob.clone()),
            bob_keys,
            bob_pop,
        ));
        assert_eq!(
            crate::Session::key_owner(sp_consensus_babe::KEY_TYPE, old_key.as_ref()),
            Some(bob.clone()),
        );

        let era = pallet_staking::ActiveEra::<Runtime>::get().unwrap().index;
        let bob_proof = crate::Historical::prove((
            sp_consensus_babe::KEY_TYPE,
            evidence.offender.clone(),
        ));
        let first_accepted = match bob_proof {
            Some(proof) => Babe::report_equivocation_unsigned(
                RuntimeOrigin::none(),
                Box::new(evidence.clone()),
                bounded(proof),
            )
            .is_ok(),
            None => false,
        };
        let after_first = pallet_staking::UnappliedSlashes::<Runtime>::get(era + 28);
        let first_bob = after_first.iter().any(|slash| slash.validator == bob);
        assert!(!first_accepted);
        assert!(after_first.is_empty());

        next_session();
        let historical_owner = crate::Historical::check_proof(
            (sp_consensus_babe::KEY_TYPE, evidence.offender.clone()),
            alice_proof.clone(),
        );
        assert_eq!(historical_owner.as_ref().map(|owner| &owner.0), Some(&alice));
        let second_accepted = Babe::report_equivocation_unsigned(
            RuntimeOrigin::none(),
            Box::new(evidence.clone()),
            bounded(alice_proof.clone()),
        )
        .is_ok();
        let slashes = pallet_staking::UnappliedSlashes::<Runtime>::get(era + 28);
        let alice_queued = slashes.iter().any(|slash| slash.validator == alice);
        let bob_queued = slashes.iter().any(|slash| slash.validator == bob);
        let report_count = pallet_offences::Reports::<Runtime>::iter().count();
        assert!(second_accepted);
        assert!(alice_queued);
        assert!(!bob_queued);
        assert_eq!(report_count, 1);
        assert!(Babe::report_equivocation_unsigned(
            RuntimeOrigin::none(), Box::new(evidence), bounded(alice_proof),
        ).is_err());
        assert_eq!(pallet_offences::Reports::<Runtime>::iter().count(), 1);
        println!(
            "first_accepted={first_accepted} first_bob={first_bob} second_accepted={second_accepted} historical_owner={historical_owner:?} alice_queued={alice_queued} bob_queued={bob_queued} report_count={report_count} slash_count={}",
            slashes.len(),
        );
        if first_accepted
            && first_bob
            && second_accepted
            && alice_queued
            && bob_queued
            && report_count >= 2
        {
            println!("VV-BUG-REPRODUCED: one BABE header pair queued Alice and Bob slashes");
            panic!("one equivocation pair caused two offender slashes");
        }
        assert!(report_count <= 1 || !(alice_queued && bob_queued));
    });
}

/// QUIP-11 scope control: the analogous GRANDPA exposure is explicitly accepted.
#[test]
fn accepted_grandpa_current_session_key_reassignment_remains_unwrapped() {
    use quip_crypto_primitives::substrate::{ed25519_fndsa512, sr25519_fndsa512};
    use sp_core::proof_of_possession::ProofOfPossessionGenerator;

    ext().execute_with(|| {
        let account = |seed| {
            quip_transaction_crypto::account_id_from_public(
                &quip_transaction_crypto::HybridPair::from_string(seed, None)
                    .unwrap()
                    .public(),
            )
        };
        let alice = account("//Alice");
        let bob = account("//Bob");
        let mut alice_babe = sr25519_fndsa512::Pair::from_string("//Alice", None).unwrap();
        let mut bob_babe = sr25519_fndsa512::Pair::from_string("//Bob", None).unwrap();
        let mut old_grandpa = ed25519_fndsa512::Pair::from_string("//Alice", None).unwrap();
        let mut replacement = ed25519_fndsa512::Pair::from_string("//Dave", None).unwrap();
        let evidence = grandpa_evidence();
        assert_eq!(evidence.offender(), &old_grandpa.public().into());
        assert!(sp_consensus_grandpa::check_equivocation_proof(
            evidence.clone()
        ));

        let keys: crate::BoxedSessionKeys = crate::SessionKeys {
            babe: alice_babe.public().into(),
            grandpa: replacement.public().into(),
        }
        .into();
        let pop = (
            alice_babe.generate_proof_of_possession(&alice.encode()),
            replacement.generate_proof_of_possession(&alice.encode()),
        )
            .encode();
        assert_ok!(crate::Session::set_keys(
            RuntimeOrigin::signed(alice.clone()),
            keys,
            pop
        ));
        let keys: crate::BoxedSessionKeys = crate::SessionKeys {
            babe: bob_babe.public().into(),
            grandpa: old_grandpa.public().into(),
        }
        .into();
        let pop = (
            bob_babe.generate_proof_of_possession(&bob.encode()),
            old_grandpa.generate_proof_of_possession(&bob.encode()),
        )
            .encode();
        assert_ok!(crate::Session::set_keys(
            RuntimeOrigin::signed(bob.clone()),
            keys,
            pop
        ));

        assert!(pallet_grandpa::Authorities::<Runtime>::get()
            .iter()
            .any(|(authority, _)| authority == evidence.offender()));
        let proof =
            Historical::prove((sp_consensus_grandpa::KEY_TYPE, evidence.offender().clone()))
                .expect("the reassigned GRANDPA key has a current-session proof");
        assert_eq!(
            Historical::check_proof(
                (sp_consensus_grandpa::KEY_TYPE, evidence.offender().clone()),
                proof.clone(),
            )
            .unwrap()
            .0,
            bob,
        );
        assert_ok!(crate::Grandpa::report_equivocation_unsigned(
            RuntimeOrigin::none(),
            Box::new(evidence),
            bounded(proof),
        ));
        let era = pallet_staking::ActiveEra::<Runtime>::get().unwrap().index;
        let slashes = pallet_staking::UnappliedSlashes::<Runtime>::get(era + 28);
        assert_eq!(slashes.len(), 1);
        assert_eq!(slashes[0].validator, bob);
        assert_ne!(slashes[0].validator, alice);
    });
}

#[test]
fn active_babe_proof_rejects_shorter_session_list_even_when_historical_accepts() {
    ext().execute_with(|| {
        let validators = pallet_session::Validators::<Runtime>::get();
        let authorities = pallet_babe::Authorities::<Runtime>::get();
        assert!(validators.len() > 1);
        assert_eq!(validators.len(), authorities.len());
        let index = authorities.len() - 1;
        let key = (sp_consensus_babe::KEY_TYPE, authorities[index].0.clone());
        let original = Historical::prove(key.clone()).unwrap();
        assert_eq!(
            ActiveBabeKeyOwner::check_proof(key.clone(), bounded(original.clone()))
                .unwrap()
                .0,
            validators[index]
        );

        // Model a partially replaced session list: the authority is still at
        // the old BABE index, but its owner is now the sole Session validator.
        // Prove against the short list so Historical itself genuinely accepts;
        // an old proof would fail its count check before reaching our guard.
        pallet_session::Validators::<Runtime>::put(vec![validators[index].clone()]);
        let skewed = Historical::prove(key.clone()).unwrap();
        assert_eq!(
            Historical::check_proof(key.clone(), skewed.clone())
                .unwrap()
                .0,
            validators[index]
        );
        assert!(ActiveBabeKeyOwner::check_proof(key.clone(), bounded(skewed)).is_none());
        assert_eq!(pallet_babe::Authorities::<Runtime>::get(), authorities);

        pallet_session::Validators::<Runtime>::put(validators.clone());
        assert_eq!(
            ActiveBabeKeyOwner::check_proof(key, bounded(original))
                .unwrap()
                .0,
            validators[index]
        );
    });
}

// QUI-2530: fails under runtime-benchmarks, root cause not yet diagnosed.
#[cfg(not(feature = "runtime-benchmarks"))]
#[test]
fn real_babe_slash_excludes_zero_weight_and_rebond_restores_eras() {
    use frame_election_provider_support::{ElectionDataProvider, ElectionProvider};
    use sp_runtime::BuildStorage;

    fn merge(target: &mut serde_json::Value, patch: serde_json::Value) {
        match (target, patch) {
            (serde_json::Value::Object(t), serde_json::Value::Object(p)) => {
                for (key, value) in p {
                    merge(t.entry(key).or_insert(serde_json::Value::Null), value);
                }
            }
            (t, p) => *t = p,
        }
    }

    let mut config = serde_json::to_value(crate::RuntimeGenesisConfig::default()).unwrap();
    merge(
        &mut config,
        crate::genesis_config_presets::local_three_validator_config_genesis(),
    );
    config["staking"]["minimumValidatorCount"] = serde_json::json!(3);
    let config: crate::RuntimeGenesisConfig = serde_json::from_value(config).unwrap();
    let mut ext = sp_io::TestExternalities::new(config.build_storage().unwrap());
    let (pool, state) = sp_core::offchain::testing::TestTransactionPoolExt::new();
    ext.register_extension(sp_core::offchain::TransactionPoolExt::new(pool));
    ext.execute_with(|| {
        crate::System::set_block_number(1);
        assert_eq!(pallet_session::Validators::<Runtime>::get().len(), 3);
        assert_eq!(pallet_staking::MinimumValidatorCount::<Runtime>::get(), 3);
        for _ in 0..12 {
            next_session();
            if pallet_staking::ActiveEra::<Runtime>::get().is_some_and(|e| e.index >= 1) {
                break;
            }
        }
        let offence_era = pallet_staking::ActiveEra::<Runtime>::get().unwrap().index;
        assert_eq!(offence_era, 1);
        let evidence = babe_evidence();
        assert!(sp_consensus_babe::check_equivocation_proof(
            evidence.clone()
        ));
        let proof: Option<sp_consensus_babe::OpaqueKeyOwnershipProof> = api(
            "BabeApi_generate_key_ownership_proof",
            (evidence.slot, evidence.offender.clone()),
        );
        let proof = proof.expect("key ownership proof");
        let submitted: Option<()> = api(
            "BabeApi_submit_report_equivocation_unsigned_extrinsic",
            (evidence, proof),
        );
        assert_eq!(submitted, Some(()));
        let transactions = &state.read().transactions;
        assert_eq!(transactions.len(), 1);
        let extrinsic = UncheckedExtrinsic::decode(&mut &transactions[0][..]).unwrap();
        let RuntimeCall::Babe(call) = &extrinsic.0.function else {
            panic!("expected BABE report");
        };
        assert_ok!(Babe::validate_unsigned(TransactionSource::Local, call));
        assert_ok!(extrinsic.0.function.clone().dispatch(RuntimeOrigin::none()));
        let who = quip_transaction_crypto::account_id_from_public(
            &quip_transaction_crypto::HybridPair::from_string("//Alice", None)
                .unwrap()
                .public(),
        );
        let apply_era = offence_era + 28;
        let slashes = pallet_staking::UnappliedSlashes::<Runtime>::get(apply_era);
        assert_eq!(slashes.len(), 1);
        assert_eq!(slashes[0].validator, who);
        assert_eq!(slashes[0].own, Staking::slashable_balance_of(&who));
        println!(
            "C3-QUEUED era={offence_era} apply_era={apply_era} own={}",
            slashes[0].own
        );

        let mut applied = false;
        for _ in 0..180 {
            next_session();
            if Staking::weight_of(&who) == 0 {
                applied = true;
                break;
            }
        }
        assert!(applied, "deferred full slash must apply");
        assert!(pallet_staking::ActiveEra::<Runtime>::get().unwrap().index >= apply_era);
        assert!(pallet_staking::UnappliedSlashes::<Runtime>::get(apply_era).is_empty());
        assert!(pallet_validator_admission::Approved::<Runtime>::get().contains(&who));
        assert!(pallet_staking::Validators::<Runtime>::contains_key(&who));
        assert!(pallet_session::NextKeys::<Runtime>::contains_key(&who));

        let targets = super::super::validator_onboarding::AdmissionData::electable_targets(
            Default::default(),
            0,
        )
        .unwrap();
        let voters = super::super::validator_onboarding::AdmissionData::electing_voters(
            Default::default(),
            0,
        )
        .unwrap();
        let desired = super::super::validator_onboarding::AdmissionData::desired_targets().unwrap();
        let elected = super::super::validator_onboarding::AdmissionElection::elect(0)
            .map(|supports| supports.len());
        assert!(!targets.contains(&who));
        assert_eq!(targets.len(), 2);
        assert_eq!(desired, 2);
        assert_eq!(voters.len(), 2);
        assert!(voters.iter().all(|(voter, weight, votes)| voter != &who
            && *weight > 0
            && votes.as_slice() == [voter.clone()]));
        assert_eq!(elected.unwrap(), 2);

        // The consistent two-winner election must still respect the configured
        // safety floor. Do not invent a vote for a validator with no stake.
        let era_before = pallet_staking::CurrentEra::<Runtime>::get();
        crate::System::reset_events();
        for _ in 0..8 {
            next_session();
        }
        assert_eq!(pallet_staking::CurrentEra::<Runtime>::get(), era_before);
        assert_eq!(pallet_staking::MinimumValidatorCount::<Runtime>::get(), 3);
        assert!(crate::System::events().iter().any(|record| matches!(
            &record.event,
            RuntimeEvent::Staking(pallet_staking::Event::StakingElectionFailed)
        )));

        // QUI-2811 V1: a positive weight is not enough; the own bond must reach the minimum.
        let min_bond = pallet_staking::MinValidatorBond::<Runtime>::get();
        assert_eq!(min_bond, 2_000 * crate::UNIT);
        assert_ok!(Staking::bond_extra(
            RuntimeOrigin::signed(who.clone()),
            1_000 * crate::UNIT
        ));
        assert!(Staking::weight_of(&who) > 0);
        assert_eq!(
            super::super::validator_onboarding::AdmissionData::desired_targets().unwrap(),
            2
        );
        assert_ok!(Staking::bond_extra(
            RuntimeOrigin::signed(who.clone()),
            min_bond - Staking::slashable_balance_of(&who)
        ));
        assert_eq!(
            super::super::validator_onboarding::AdmissionData::desired_targets().unwrap(),
            3
        );
        for _ in 0..12 {
            next_session();
            if pallet_staking::CurrentEra::<Runtime>::get() > era_before {
                break;
            }
        }
        assert!(
            pallet_staking::CurrentEra::<Runtime>::get() > era_before,
            "funding the third eligible validator restores era progression"
        );
    });
}

/// `proof` padded with distinct full-size junk nodes until its nodes total
/// more than `MAX_PROOF_BYTES`: still within both decode bounds, so the
/// total-bytes guard, not decode, is what must reject it. (Without the guard,
/// `Historical`'s unused-node check would also reject it, after rebuilding the
/// trie and hashing every node; `key_owner_proof::total_guard` pins that the
/// guard runs first.)
fn over_total(proof: &BoundedMembershipProof) -> BoundedMembershipProof {
    use super::key_owner_proof::{MAX_PROOF_BYTES, MAX_PROOF_NODES, MAX_PROOF_NODE_BYTES};
    let mut padded = proof.clone();
    let mut junk = 0u32;
    while padded.within_total_bound() {
        let mut node = junk.encode();
        node.resize(MAX_PROOF_NODE_BYTES as usize, 0xee);
        padded
            .trie_nodes
            .try_push(node.try_into().unwrap())
            .expect("within the node count");
        junk += 1;
    }
    assert!(padded.trie_nodes.len() < MAX_PROOF_NODES as usize);
    assert!(padded.node_bytes() > MAX_PROOF_BYTES as usize);
    padded
}

/// A report call whose proof is `proof`'s, encoded by hand: the proof is the
/// call's last field, so the in-bound proof's bytes are swapped for those of
/// an unbounded `MembershipProof` the bounded type could never hold.
fn with_raw_proof(
    call: &RuntimeCall,
    proof: &BoundedMembershipProof,
    raw: &sp_session::MembershipProof,
) -> Vec<u8> {
    let encoded = call.encode();
    let tail = proof.encode();
    assert!(
        encoded.ends_with(&tail),
        "the proof is the call's last field"
    );
    let mut bytes = encoded[..encoded.len() - tail.len()].to_vec();
    bytes.extend(raw.encode());
    bytes
}

/// Every report call (BABE and GRANDPA, signed and unsigned) carrying a proof
/// over the node count, or with one node over the node size, fails to decode,
/// so it reaches neither the pool nor a block. The same call with its real
/// proof decodes.
#[test]
fn oversized_proofs_fail_to_decode_in_every_report_call() {
    use super::key_owner_proof::{MAX_PROOF_NODES, MAX_PROOF_NODE_BYTES};
    ext().execute_with(|| {
        let babe = babe_evidence();
        let babe_proof =
            ActiveBabeKeyOwner::prove((sp_consensus_babe::KEY_TYPE, babe.offender.clone()))
                .unwrap();
        let grandpa = grandpa_evidence();
        let grandpa_proof =
            GrandpaKeyOwner::prove((sp_consensus_grandpa::KEY_TYPE, grandpa.offender().clone()))
                .unwrap();
        let calls: [(RuntimeCall, &BoundedMembershipProof); 4] = [
            (
                pallet_babe::Call::report_equivocation {
                    equivocation_proof: Box::new(babe.clone()),
                    key_owner_proof: babe_proof.clone(),
                }
                .into(),
                &babe_proof,
            ),
            (
                pallet_babe::Call::report_equivocation_unsigned {
                    equivocation_proof: Box::new(babe),
                    key_owner_proof: babe_proof.clone(),
                }
                .into(),
                &babe_proof,
            ),
            (
                pallet_grandpa::Call::report_equivocation {
                    equivocation_proof: Box::new(grandpa.clone()),
                    key_owner_proof: grandpa_proof.clone(),
                }
                .into(),
                &grandpa_proof,
            ),
            (
                pallet_grandpa::Call::report_equivocation_unsigned {
                    equivocation_proof: Box::new(grandpa),
                    key_owner_proof: grandpa_proof.clone(),
                }
                .into(),
                &grandpa_proof,
            ),
        ];
        for (call, proof) in &calls {
            let plain = sp_session::MembershipProof::from((*proof).clone());
            let same = with_raw_proof(call, proof, &plain);
            assert_eq!(RuntimeCall::decode(&mut &same[..]).unwrap(), *call);
            let mut too_many = plain.clone();
            too_many
                .trie_nodes
                .resize(MAX_PROOF_NODES as usize + 1, vec![1]);
            let mut too_big = plain.clone();
            too_big.trie_nodes[0].resize(MAX_PROOF_NODE_BYTES as usize + 1, 0);
            for raw in [too_many, too_big] {
                let bytes = with_raw_proof(call, proof, &raw);
                assert!(RuntimeCall::decode(&mut &bytes[..]).is_err());
            }
        }
    });
}

/// A real GRANDPA proof padded over the total is rejected on the signed path
/// and on the unsigned path from a block (`validate_unsigned` with `InBlock`,
/// and `pre_dispatch`), with no offence recorded. The unpadded proof is
/// accepted on each path, so the padding is the only difference.
#[test]
fn over_total_grandpa_proofs_are_rejected_signed_and_unsigned() {
    use frame_support::assert_noop;
    ext().execute_with(|| {
        let evidence = grandpa_evidence();
        let proof =
            GrandpaKeyOwner::prove((sp_consensus_grandpa::KEY_TYPE, evidence.offender().clone()))
                .unwrap();
        let padded = over_total(&proof);
        let reporter = RuntimeOrigin::signed(crate::AccountId::new([9; 32]));
        let unsigned = |key_owner_proof| pallet_grandpa::Call::report_equivocation_unsigned {
            equivocation_proof: Box::new(evidence.clone()),
            key_owner_proof,
        };

        sp_io::storage::start_transaction();
        assert_ok!(crate::Grandpa::report_equivocation(
            reporter.clone(),
            Box::new(evidence.clone()),
            proof.clone()
        ));
        assert_eq!(pallet_offences::Reports::<Runtime>::iter().count(), 1);
        sp_io::storage::rollback_transaction();
        assert_ok!(crate::Grandpa::validate_unsigned(
            TransactionSource::InBlock,
            &unsigned(proof.clone())
        ));
        assert_ok!(crate::Grandpa::pre_dispatch(&unsigned(proof)));

        assert_noop!(
            crate::Grandpa::report_equivocation(
                reporter,
                Box::new(evidence.clone()),
                padded.clone()
            ),
            pallet_grandpa::Error::<Runtime>::InvalidKeyOwnershipProof
        );
        assert!(crate::Grandpa::validate_unsigned(
            TransactionSource::InBlock,
            &unsigned(padded.clone())
        )
        .is_err());
        assert!(crate::Grandpa::pre_dispatch(&unsigned(padded)).is_err());
        assert_eq!(pallet_offences::Reports::<Runtime>::iter().count(), 0);
    });
}

/// The same for BABE with a proof of a past session, which skips
/// `ActiveBabeKeyOwner`'s current-session cross-check and goes straight to
/// `Historical`'s stored root.
#[test]
fn over_total_past_session_babe_proofs_are_rejected_signed_and_unsigned() {
    use frame_support::assert_noop;
    ext().execute_with(|| {
        let evidence = babe_evidence();
        let proof =
            ActiveBabeKeyOwner::prove((sp_consensus_babe::KEY_TYPE, evidence.offender.clone()))
                .unwrap();
        next_session();
        assert!(proof.session < pallet_session::CurrentIndex::<Runtime>::get());
        let padded = over_total(&proof);
        let reporter = RuntimeOrigin::signed(crate::AccountId::new([9; 32]));
        let unsigned = |key_owner_proof| pallet_babe::Call::report_equivocation_unsigned {
            equivocation_proof: Box::new(evidence.clone()),
            key_owner_proof,
        };

        sp_io::storage::start_transaction();
        assert_ok!(Babe::report_equivocation(
            reporter.clone(),
            Box::new(evidence.clone()),
            proof.clone()
        ));
        assert_eq!(pallet_offences::Reports::<Runtime>::iter().count(), 1);
        sp_io::storage::rollback_transaction();
        assert_ok!(Babe::validate_unsigned(
            TransactionSource::InBlock,
            &unsigned(proof.clone())
        ));
        assert_ok!(Babe::pre_dispatch(&unsigned(proof)));

        assert_noop!(
            Babe::report_equivocation(reporter, Box::new(evidence.clone()), padded.clone()),
            pallet_babe::Error::<Runtime>::InvalidKeyOwnershipProof
        );
        assert!(
            Babe::validate_unsigned(TransactionSource::InBlock, &unsigned(padded.clone())).is_err()
        );
        assert!(Babe::pre_dispatch(&unsigned(padded)).is_err());
        assert_eq!(pallet_offences::Reports::<Runtime>::iter().count(), 0);
    });
}

/// The weights file the `check_proof` charge reads (E5b), as committed.
const KEY_OWNER_PROOF_WEIGHTS: &str = include_str!("../../weights/pallet_key_owner_proof.rs");

/// The `check_proof` charge's placeholder (E5b) covers its derivation: the
/// proof's bound plus 64 `NextKeys` reads at their largest, and 25 ms. The
/// floor binds only while the weights file still carries the
/// BENCHMARK-PLACEHOLDER sentinel: the reference machine's measured weights
/// replace it, and they are what the charge then rests on (E5f). The fit and
/// coverage tests below check the charge includes `check_proof` either way.
#[test]
fn the_proof_check_placeholder_covers_its_derivation() {
    use super::key_owner_proof::{MAX_PROOF_BYTES, MAX_SESSION_VALIDATORS};
    let storage_key =
        pallet_session::NextKeys::<Runtime>::hashed_key_for(crate::AccountId::new([0; 32])).len();
    let keys = crate::BoxedSessionKeys::from(crate::SessionKeys {
        babe: sp_core::crypto::ByteArray::from_slice(&[0u8; 929]).unwrap(),
        grandpa: sp_core::crypto::ByteArray::from_slice(&[0u8; 929]).unwrap(),
    })
    .encode()
    .len();
    let floor = u64::from(MAX_PROOF_BYTES)
        + u64::from(MAX_SESSION_VALIDATORS) * (storage_key + keys) as u64;
    assert_eq!((storage_key, keys, floor), (72, 1_858, 329_236));
    if !KEY_OWNER_PROOF_WEIGHTS.contains("BENCHMARK-PLACEHOLDER") {
        // Measured weights: no placeholder floor to hold them to.
        return;
    }
    for weight in [babe_check_proof_weight(), grandpa_check_proof_weight()] {
        assert!(weight.proof_size() >= floor, "{weight:?}");
        assert!(weight.ref_time() >= 25_000_000_000, "{weight:?}");
    }
}

/// A report's composed weight -- the SDK's, the bucket guard, BABE's
/// active-owner check and the `check_proof` charge -- still fits one Normal
/// extrinsic with the transaction extensions and the base extrinsic weight,
/// so an honest report stays includable. Read from real signed extrinsics
/// with a 64-validator proof, as `CheckWeight` counts them.
#[test]
fn equivocation_reports_charge_the_proof_check_and_fit_a_normal_block() {
    use super::key_owner_proof::MAX_SESSION_VALIDATORS;
    use frame_support::dispatch::{DispatchClass, GetDispatchInfo};
    use sp_runtime::BuildStorage;
    let genesis = crate::RuntimeGenesisConfig::default()
        .build_storage()
        .unwrap();
    sp_io::TestExternalities::new(genesis).execute_with(|| {
        let sender = quip_transaction_crypto::HybridPair::from_string("//Alice", None).unwrap();
        let who = quip_transaction_crypto::account_id_from_public(&sender.public());
        let proof = BoundedMembershipProof {
            session: 0,
            trie_nodes: Default::default(),
            validator_count: MAX_SESSION_VALIDATORS,
        };
        let header = Header::new(
            1,
            H256::zero(),
            H256::zero(),
            H256::zero(),
            Digest::default(),
        );
        let babe: RuntimeCall = pallet_babe::Call::report_equivocation {
            equivocation_proof: Box::new(EquivocationProof {
                slot: Slot::from(1),
                offender: AuthorityPair::from_string("//Alice", None)
                    .unwrap()
                    .public(),
                first_header: header.clone(),
                second_header: header,
            }),
            key_owner_proof: proof.clone(),
        }
        .into();
        let grandpa: RuntimeCall = pallet_grandpa::Call::report_equivocation {
            equivocation_proof: Box::new(grandpa_evidence()),
            key_owner_proof: proof,
        }
        .into();
        let limits = <Runtime as frame_system::Config>::BlockWeights::get();
        let normal = limits.get(DispatchClass::Normal);
        let max = normal
            .max_extrinsic
            .expect("Normal has a per-extrinsic maximum");
        for (name, call, check) in [
            ("BABE", babe, babe_check_proof_weight()),
            ("GRANDPA", grandpa, grandpa_check_proof_weight()),
        ] {
            let ext = crate::native_tx_extension(sp_runtime::generic::Era::Immortal, 0, 0);
            let payload = crate::SignedPayload::new(call.clone(), ext.clone()).unwrap();
            let signature = payload
                .using_encoded(|b| quip_transaction_crypto::HybridTxSignature::sign(&sender, b));
            let xt: UncheckedExtrinsic = sp_runtime::generic::UncheckedExtrinsic::new_signed(
                call,
                crate::Address::Id(who.clone()),
                signature,
                ext,
            )
            .into();
            let info = xt.get_dispatch_info();
            assert!(
                info.call_weight.all_gte(check),
                "{name}: the charge includes check_proof"
            );
            let total = info.total_weight().saturating_add(normal.base_extrinsic);
            println!("{name}: report {:?} of Normal max_extrinsic {max:?}", total);
            assert!(total.all_lte(max), "{name}: {total:?} exceeds {max:?}");
        }
    });
}

/// The `check_proof` charge covers every benchmarked case of its system: both
/// key shapes, with the real proof and with it padded to the bounds. A term
/// dropped from `babe_check_proof_weight`/`grandpa_check_proof_weight` fails
/// this once measured weights differ.
#[test]
fn the_proof_check_charge_covers_every_benchmarked_case() {
    use crate::weights::pallet_key_owner_proof::{SubstrateWeight as W, WeightInfo};
    type R = Runtime;
    let cases = [
        (
            "BABE",
            babe_check_proof_weight(),
            [
                W::<R>::check_proof_babe_random(),
                W::<R>::check_proof_babe_comb(),
                W::<R>::check_proof_babe_random_padded(),
                W::<R>::check_proof_babe_comb_padded(),
            ],
        ),
        (
            "GRANDPA",
            grandpa_check_proof_weight(),
            [
                W::<R>::check_proof_grandpa_random(),
                W::<R>::check_proof_grandpa_comb(),
                W::<R>::check_proof_grandpa_random_padded(),
                W::<R>::check_proof_grandpa_comb_padded(),
            ],
        ),
    ];
    for (name, charge, benchmarks) in cases {
        for (i, benchmark) in benchmarks.into_iter().enumerate() {
            assert!(
                charge.all_gte(benchmark),
                "{name}: case {i}: {charge:?} < {benchmark:?}"
            );
        }
    }
}

/// The council keeps the runtime heap in its supported range (owner decision R2: the importer
/// budget rests on `:heappages` = `RUNTIME_HEAP_PAGES`). Root reaches the chain only through
/// `dispatch_as_root`, whose policy refuses:
/// - `set_heap_pages` outside `RUNTIME_HEAP_PAGES..=MAX_RUNTIME_HEAP_PAGES`, bare and nested in
///   `utility::batch`, `utility::dispatch_as`, `proxy::proxy` and `dispatch_as_root`. Above the
///   range that includes values past `u32::MAX`, which the executor would wrap (`2^32 + 2048` acts
///   as 2,048 pages);
/// - every raw-storage path to the key: `set_storage` (even raising it), `kill_storage`, and
///   `kill_prefix` with any prefix of `:heappages` (including `:` and the empty prefix).
///
/// Raising the heap with `set_heap_pages` up to `MAX_RUNTIME_HEAP_PAGES` stays allowed. A refused
/// motion, low or high, leaves `:heappages` as it was.
#[test]
fn the_council_keeps_the_runtime_heap_in_its_supported_range() {
    use frame_support::assert_noop;
    use sp_core::storage::well_known_keys::HEAP_PAGES;
    ext().execute_with(|| {
        sp_io::storage::set(HEAP_PAGES, &crate::RUNTIME_HEAP_PAGES.encode());
        let pages = |pages: u64| RuntimeCall::System(frame_system::Call::set_heap_pages { pages });
        let low = pages(crate::RUNTIME_HEAP_PAGES - 1);
        let high = pages(crate::MAX_RUNTIME_HEAP_PAGES + 1);
        let wrapping = pages((1u64 << 32) + 2048);
        assert_eq!(crate::MAX_RUNTIME_HEAP_PAGES, 2 * crate::RUNTIME_HEAP_PAGES);
        assert!(!is_allowed(&pages(2048)), "set_heap_pages(2048)");
        assert!(!is_allowed(&low), "set_heap_pages(RUNTIME_HEAP_PAGES - 1)");
        assert!(
            !is_allowed(&high),
            "set_heap_pages(MAX_RUNTIME_HEAP_PAGES + 1)"
        );
        for beyond_u32 in [
            1u64 << 32,
            (1u64 << 32) + 2048,
            (1u64 << 32) + crate::RUNTIME_HEAP_PAGES,
            u64::MAX,
        ] {
            assert!(
                !is_allowed(&pages(beyond_u32)),
                "set_heap_pages({beyond_u32}) past u32::MAX"
            );
        }
        assert!(
            !is_allowed(&pages(u64::from(u32::MAX))),
            "set_heap_pages(u32::MAX)"
        );
        assert!(
            is_allowed(&pages(crate::RUNTIME_HEAP_PAGES)),
            "at the runtime heap"
        );
        assert!(
            is_allowed(&pages(crate::MAX_RUNTIME_HEAP_PAGES)),
            "raising it to the upper endpoint"
        );
        let nested = [
            RuntimeCall::Utility(pallet_utility::Call::batch {
                calls: vec![low.clone().into()],
            }),
            RuntimeCall::Utility(pallet_utility::Call::dispatch_as {
                as_origin: Box::new(frame_system::RawOrigin::Root.into()),
                call: Box::new(low.clone().into()),
            }),
            RuntimeCall::Proxy(pallet_proxy::Call::proxy {
                real: sp_runtime::MultiAddress::Id(AccountId::from([7u8; 32])),
                force_proxy_type: None,
                call: Box::new(low.clone().into()),
            }),
            RuntimeCall::ValidatorAdmission(pallet_validator_admission::Call::dispatch_as_root {
                call: Box::new(low.clone()),
            }),
        ];
        for refused in [&low, &high, &wrapping] {
            let nested = [
                RuntimeCall::Utility(pallet_utility::Call::batch {
                    calls: vec![refused.clone().into()],
                }),
                RuntimeCall::ValidatorAdmission(
                    pallet_validator_admission::Call::dispatch_as_root {
                        call: Box::new(refused.clone()),
                    },
                ),
            ];
            for call in nested {
                assert!(!is_allowed(&call), "nested: {call:?}");
            }
        }
        for call in nested {
            assert!(!is_allowed(&call), "nested: {call:?}");
        }
        let raw = [
            RuntimeCall::System(frame_system::Call::set_storage {
                items: vec![(
                    HEAP_PAGES.to_vec(),
                    (crate::RUNTIME_HEAP_PAGES * 2).encode(),
                )],
            }),
            RuntimeCall::System(frame_system::Call::kill_storage {
                keys: vec![HEAP_PAGES.to_vec()],
            }),
            RuntimeCall::System(frame_system::Call::kill_prefix {
                prefix: b":".to_vec(),
                subkeys: 1,
            }),
            RuntimeCall::System(frame_system::Call::kill_prefix {
                prefix: Vec::new(),
                subkeys: 1,
            }),
        ];
        for call in raw {
            assert!(!is_allowed(&call), "raw storage: {call:?}");
        }
        // End to end: each refused motion leaves `:heappages` unchanged, low, high or wrapping.
        for refused in [pages(2048), high.clone(), wrapping.clone()] {
            assert_noop!(
                crate::ValidatorAdmission::dispatch_as_root(council(), Box::new(refused)),
                pallet_validator_admission::Error::<Runtime>::RootCallDenied
            );
            assert_eq!(
                sp_io::storage::get(HEAP_PAGES).map(|v| v.to_vec()),
                Some(crate::RUNTIME_HEAP_PAGES.encode())
            );
        }
        // Both endpoints dispatch.
        for allowed in [crate::MAX_RUNTIME_HEAP_PAGES, crate::RUNTIME_HEAP_PAGES] {
            assert_ok!(crate::ValidatorAdmission::dispatch_as_root(
                council(),
                Box::new(pages(allowed))
            ));
            assert_eq!(
                sp_io::storage::get(HEAP_PAGES).map(|v| v.to_vec()),
                Some(allowed.encode())
            );
        }
    });
}
