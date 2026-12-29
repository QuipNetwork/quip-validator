//! V0 fixed staking budget; stake affects distribution, not the era's entitlement.
use crate::{Balance, Runtime, Staking, UNIT};
use pallet_emission_controller::{MILLISECONDS_PER_YEAR, STAKING_ANNUAL_EMISSION_QUIP};

frame_support::parameter_types! {
    pub const StakingAnnualEmission: Balance = STAKING_ANNUAL_EMISSION_QUIP.saturating_mul(UNIT);
}

// Assert the runtime-selected controller amount too, not only the shared policy.
const _: () = {
    let controller = <Runtime as pallet_emission_controller::Config>::AnnualEmission::get();
    assert!(controller == StakingAnnualEmission::get() * 3);
    assert!(
        controller + StakingAnnualEmission::get()
            == pallet_emission_controller::ANNUAL_EMISSION_QUIP * UNIT
    );
};

// Staking needs block-author points before any recorded era budget is claimable.
// Use the same BABE authority-index mapping already used by Revive.
impl pallet_authorship::Config for Runtime {
    type FindAuthor = pallet_session::FindAccountFromAuthorIndex<Runtime, crate::Babe>;
    type EventHandler = Staking;
}

pub struct FixedStakingPayout;

impl FixedStakingPayout {
    /// The staking budget for `millis` of era time, proportional to the year.
    pub fn entitlement(millis: u64) -> Balance {
        StakingAnnualEmission::get()
            .saturating_mul(u128::from(millis))
            .saturating_div(u128::from(MILLISECONDS_PER_YEAR))
    }

    /// One session's nominal length: an epoch of slots.
    pub fn session_millis() -> u64 {
        super::EpochDuration::get().saturating_mul(crate::SLOT_DURATION)
    }

    /// The sessions the ending era spans, counted inclusively.
    ///
    /// `era_payout` runs in `end_era`, inside pallet-session's
    /// `end_session(n)` for the era's last session `n`, before the session
    /// pallet moves `CurrentIndex` past `n`. So the era spans
    /// `n - ErasStartSessionIndex[ActiveEra] + 1` sessions: a one-session
    /// era (`ForceNew`, `ForceAlways`) counts one, not zero. `None` only
    /// outside `end_era`, where staking holds no active era or no start index
    /// for it.
    pub fn sessions_in_ending_era() -> Option<u32> {
        let era = pallet_staking::ActiveEra::<Runtime>::get()?.index;
        let start = pallet_staking::ErasStartSessionIndex::<Runtime>::get(era)?;
        let last = pallet_session::CurrentIndex::<Runtime>::get();
        Some(last.saturating_sub(start).saturating_add(1))
    }

    /// W2a (W3-002 residual, QUI-2360): the era time the budget pays for, at
    /// most twice what the era's sessions nominally span. A first era whose
    /// start is backdated (block 1 at slot 1, 1970, on a preset that sets no
    /// `start_at`) would otherwise be paid for decades it never ran. An era
    /// that runs long because elections failed or eras were held
    /// (`ForceNone`) spans more sessions and keeps its full pay; only wall
    /// clock beyond twice the sessions it ran is not paid.
    pub fn payable_millis(era_duration_millis: u64, sessions: Option<u32>) -> u64 {
        match sessions {
            Some(sessions) => era_duration_millis.min(
                Self::session_millis()
                    .saturating_mul(u64::from(sessions))
                    .saturating_mul(2),
            ),
            None => era_duration_millis,
        }
    }
}

impl pallet_staking::EraPayout<Balance> for FixedStakingPayout {
    /// Three storage reads (`ActiveEra`, `ErasStartSessionIndex`,
    /// `CurrentIndex`), the first already read by `end_era`. They are charged
    /// with the rest of the rotation: pallet-session's `on_initialize`
    /// returns `max_block` for the block that rotates the session.
    fn era_payout(
        _total_staked: Balance,
        _total_issuance: Balance,
        era_duration_millis: u64,
    ) -> (Balance, Balance) {
        // This computes an entitlement only. The SDK mints on payout_stakers;
        // Reward = () drops the resulting debt and accounts for that issuance.
        let millis = Self::payable_millis(era_duration_millis, Self::sessions_in_ending_era());
        (Self::entitlement(millis), 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Balances, EmissionController};
    use pallet_staking::EraPayout;

    const DAY_MILLIS: u64 = 24 * 60 * 60 * 1_000;
    type Payout = <Runtime as pallet_staking::Config>::EraPayout;

    #[test]
    fn fixed_budget_is_duration_proportional_and_independent_of_stake() {
        // Outside `end_era` (no active era) the budget is the plain
        // proportion; the W2a cap is tested below.
        sp_io::TestExternalities::default().execute_with(|| {
            assert_eq!(StakingAnnualEmission::get(), 10_000_000 * UNIT);
            assert_eq!(Payout::era_payout(0, 0, 0), (0, 0));
            let day = Payout::era_payout(0, 0, DAY_MILLIS);
            assert_eq!(day.1, 0);
            // Reuse the controller's year, with no Perbill rate approximation.
            assert_eq!(day.0, 10_000_000 * UNIT / 365);
            assert_eq!(
                day,
                Payout::era_payout(100_000_000 * UNIT, 500_000_000 * UNIT, DAY_MILLIS)
            );
            assert_eq!(
                day,
                Payout::era_payout(Balance::MAX, Balance::MAX, DAY_MILLIS)
            );
            let half = Payout::era_payout(1, 1, DAY_MILLIS / 2).0;
            assert!(day.0.abs_diff(2 * half) <= 1);
            assert_eq!(
                Payout::era_payout(0, 0, MILLISECONDS_PER_YEAR),
                (10_000_000 * UNIT, 0)
            );
            // Long eras stay proportional instead of being capped at a Perbill's one year.
            assert_eq!(
                Payout::era_payout(0, 0, 2 * MILLISECONDS_PER_YEAR),
                (20_000_000 * UNIT, 0)
            );
            let extreme = Payout::era_payout(0, 0, u64::MAX);
            assert_eq!(
                extreme.0,
                StakingAnnualEmission::get() * u128::from(u64::MAX)
                    / u128::from(MILLISECONDS_PER_YEAR)
            );
            assert_eq!(extreme.1, 0);
        });
    }

    #[test]
    fn controller_and_daily_staking_budgets_share_one_40m_year() {
        super::super::validator_onboarding::tests::ext().execute_with(|| {
            let before = Balances::total_issuance();
            EmissionController::accrue(1); // Anchor without minting.
            let mut staking = 0;
            for day in 1..=365 {
                staking += FixedStakingPayout::entitlement(DAY_MILLIS);
                EmissionController::accrue(1 + day * DAY_MILLIS / 1_000);
            }
            EmissionController::accrue(1 + pallet_emission_controller::YEAR_SECONDS);
            assert!(staking.abs_diff(10_000_000 * UNIT) <= 365);
            let controller =
                EmissionController::entitlement(pallet_emission_controller::YEAR_SECONDS).unwrap();
            assert_eq!(controller, 30_000_000 * UNIT);
            assert_eq!(
                pallet_emission_controller::ScheduledIssued::<Runtime>::get(),
                controller
            );
            assert_eq!(Balances::total_issuance() - before, controller);
            assert!((controller + staking).abs_diff(40_000_000 * UNIT) <= 365);
            // No staking pot: each existing route gets 50% of the 30M controller budget.
            assert_eq!(
                pallet_emission_controller::Routes::<Runtime>::get().len(),
                2
            );
            for subnet in [
                pallet_emission_controller::ISING_SUBNET,
                pallet_emission_controller::QVRF_SUBNET,
            ] {
                assert_eq!(
                    pallet_emission_controller::SubnetIssued::<Runtime>::get(subnet),
                    15_000_000 * UNIT
                );
            }
        });
    }
    #[cfg(not(feature = "runtime-benchmarks"))]
    #[test]
    fn era_reward_mints_validator_commission_and_nominator_share_on_claim() {
        use crate::{AccountId, Address, BlockNumber, RuntimeOrigin, System, Timestamp};
        use codec::Encode;
        use frame_support::{
            assert_noop, assert_ok,
            traits::{Currency, Hooks},
            weights::WeightMeter,
        };
        use sp_runtime::{traits::BlockNumberProvider, Perbill};

        fn note_author(validator: &AccountId) {
            let index = pallet_session::Validators::<Runtime>::get()
                .iter()
                .position(|who| who == validator)
                .unwrap() as u32;
            let block = System::current_block_number() + 1;
            let pre_digest = sp_consensus_babe::digests::PreDigest::SecondaryPlain(
                sp_consensus_babe::digests::SecondaryPlainPreDigest {
                    authority_index: index,
                    slot: sp_consensus_babe::Slot::from(u64::from(block)),
                },
            );
            System::initialize(
                &block,
                &Default::default(),
                &sp_runtime::generic::Digest {
                    logs: alloc::vec![sp_runtime::generic::DigestItem::PreRuntime(
                        sp_consensus_babe::BABE_ENGINE_ID,
                        pre_digest.encode(),
                    )],
                },
            );
            <crate::Authorship as Hooks<BlockNumber>>::on_initialize(block);
            assert_eq!(crate::Authorship::author(), Some(validator.clone()));
            <crate::Authorship as Hooks<BlockNumber>>::on_finalize(block);
        }

        fn next_session() {
            let index = pallet_session::CurrentIndex::<Runtime>::get() + 1;
            let block = index * super::super::EpochDuration::get() as u32;
            System::set_block_number(block);
            pallet_babe::CurrentSlot::<Runtime>::put(sp_consensus_babe::Slot::from(u64::from(
                block,
            )));
            pallet_babe::Initialized::<Runtime>::put(None::<sp_consensus_babe::digests::PreDigest>);
            Timestamp::set_timestamp(1 + u64::from(block) * 6_000);
            crate::Session::rotate_session();
            <crate::Grandpa as Hooks<BlockNumber>>::on_finalize(block);
            <Staking as Hooks<BlockNumber>>::on_finalize(block);
            // Snapshot and transition blocks between the full-duration sessions.
            for offset in 1..=3 {
                System::set_block_number(block + offset);
                let mut meter =
                    WeightMeter::with_limit(crate::configs::RuntimeBlockWeights::get().max_block);
                <crate::MultiBlockElection as Hooks<BlockNumber>>::on_poll(
                    block + offset,
                    &mut meter,
                );
            }
        }

        super::super::validator_onboarding::tests::ext().execute_with(|| {
            let validator = pallet_session::Validators::<Runtime>::get()[0].clone();
            let nominator = AccountId::new([173; 32]);
            let _ = Balances::make_free_balance_be(&nominator, 1_001 * UNIT);
            assert_ok!(Staking::bond(
                RuntimeOrigin::signed(nominator.clone()),
                1_000 * UNIT,
                pallet_staking::RewardDestination::Stash
            ));
            assert_ok!(Staking::nominate(
                RuntimeOrigin::signed(nominator.clone()),
                alloc::vec![Address::Id(validator.clone())]
            ));
            assert_ok!(Staking::set_payee(
                RuntimeOrigin::signed(validator.clone()),
                pallet_staking::RewardDestination::Stash
            ));
            assert_ok!(Staking::validate(
                RuntimeOrigin::signed(validator.clone()),
                pallet_staking::ValidatorPrefs {
                    commission: Perbill::from_percent(10),
                    blocked: false
                }
            ));
            Timestamp::set_timestamp(1);
            <Staking as Hooks<BlockNumber>>::on_finalize(System::current_block_number());
            for _ in 0..6 {
                next_session();
            }
            let era = pallet_staking::ActiveEra::<Runtime>::get().unwrap().index;
            assert_eq!(era, 1);
            let exposure =
                pallet_staking::ErasStakersOverview::<Runtime>::get(era, &validator).unwrap();
            assert_eq!(exposure.own, 2_000 * UNIT);
            assert_eq!(exposure.total, 3_000 * UNIT);
            assert_eq!(
                pallet_staking::ErasStakersPaged::<Runtime>::get((era, &validator, 0))
                    .unwrap()
                    .others[0]
                    .who,
                nominator
            );
            note_author(&validator);
            let points = pallet_staking::ErasRewardPoints::<Runtime>::get(era);
            assert_eq!(points.total, 20);
            assert_eq!(points.individual.get(&validator), Some(&20));
            // Anchor controller accrual to the same era start for a full-year
            // issuance check through real staking claims below.
            EmissionController::accrue(
                <Timestamp as frame_support::traits::UnixTime>::now().as_secs(),
            );
            let issuance = Balances::total_issuance();
            let validator_before = Balances::free_balance(&validator);
            let nominator_before = Balances::free_balance(&nominator);
            for _ in 0..6 {
                next_session();
            }
            let era_millis = super::super::EpochDuration::get()
                * u64::from(super::super::validator_onboarding::SessionsPerEra::get())
                * crate::SLOT_DURATION;
            let eras_per_year = MILLISECONDS_PER_YEAR / era_millis;
            assert_eq!(MILLISECONDS_PER_YEAR % era_millis, 0);
            assert!(matches!(
                (era_millis, eras_per_year),
                (86_400_000, 365) | (21_600_000, 1_460)
            ));
            let budget = pallet_staking::ErasValidatorReward::<Runtime>::get(era).unwrap();
            // An honest era pays exactly as before W2a: its full duration.
            assert_eq!(budget, FixedStakingPayout::entitlement(era_millis));
            assert_eq!(Balances::total_issuance(), issuance); // Budget calculation does not mint.
            assert_ok!(Staking::payout_stakers(
                RuntimeOrigin::signed(nominator.clone()),
                validator.clone(),
                era
            ));
            let rewarded: Balance = System::events()
                .into_iter()
                .filter_map(|record| match record.event {
                    crate::RuntimeEvent::Staking(pallet_staking::Event::Rewarded {
                        amount,
                        ..
                    }) => Some(amount),
                    _ => None,
                })
                .sum();
            let nominator_paid = Balances::free_balance(&nominator) - nominator_before;
            let validator_paid = Balances::free_balance(&validator) - validator_before;
            let commission = Perbill::from_percent(10) * budget;
            assert_eq!(
                nominator_paid,
                Perbill::from_rational(1u32, 3u32) * (budget - commission)
            );
            assert_eq!(
                validator_paid,
                commission + Perbill::from_rational(2u32, 3u32) * (budget - commission)
            );
            assert!(nominator_paid > 0);
            assert_eq!(rewarded, nominator_paid + validator_paid);
            assert!(rewarded <= budget);
            #[cfg(feature = "try-runtime")]
            assert_ok!(<EmissionController as Hooks<BlockNumber>>::try_state(
                System::current_block_number()
            ));
            assert_eq!(
                Balances::total_issuance() - issuance,
                nominator_paid + validator_paid
            );
            // Exposure fractions use Perbill; thirds can lose one part per billion.
            assert!(
                (nominator_paid + validator_paid).abs_diff(budget) <= budget / 1_000_000_000 + 2
            );
            let after_claim = Balances::total_issuance();
            assert_noop!(
                Staking::payout_stakers(RuntimeOrigin::signed(nominator), validator.clone(), era)
                    .map_err(|error| error.error),
                pallet_staking::Error::<Runtime>::AlreadyClaimed
            );
            assert_eq!(Balances::total_issuance(), after_claim);
            EmissionController::accrue(
                <Timestamp as frame_support::traits::UnixTime>::now().as_secs(),
            );
            // Claim a full accounting year: 365 daily eras or 1460 six-hour eras.
            // Payees use Stash, so rewards do not alter the exposure ratios.
            for _ in 1..eras_per_year {
                let era = pallet_staking::ActiveEra::<Runtime>::get().unwrap().index;
                note_author(&validator);
                for _ in 0..6 {
                    next_session();
                }
                assert_ok!(Staking::payout_stakers(
                    RuntimeOrigin::signed(validator.clone()),
                    validator.clone(),
                    era
                ));
                EmissionController::accrue(
                    <Timestamp as frame_support::traits::UnixTime>::now().as_secs(),
                );
            }
            let controller =
                EmissionController::entitlement(MILLISECONDS_PER_YEAR / 1_000).unwrap();
            let entitled = controller + u128::from(eras_per_year) * budget;
            let minted = Balances::total_issuance() - issuance;
            assert_eq!(
                pallet_emission_controller::ScheduledIssued::<Runtime>::get(),
                controller
            );
            // Includes SDK exposure rounding.
            assert!(minted.abs_diff(entitled) < UNIT);
            assert!(minted.abs_diff(40_000_000 * UNIT) < UNIT);
            #[cfg(feature = "try-runtime")]
            assert_ok!(<EmissionController as Hooks<BlockNumber>>::try_state(
                System::current_block_number()
            ));
        });
    }

    /// W2a: the era payout cap, through real session rotations and `end_era`.
    #[cfg(not(feature = "runtime-benchmarks"))]
    mod payout_cap {
        use super::*;
        use crate::{BlockNumber, System, Timestamp};
        use frame_support::{traits::Hooks, weights::WeightMeter};
        use pallet_staking::Forcing;

        /// About 2026-11-30, in milliseconds: an honest chain's wall clock.
        const NOW_MILLIS: u64 = 1_764_460_800_000;

        /// Rotate to the next session at `base + block * slot` milliseconds,
        /// with the snapshot and transition blocks the era reward test runs.
        fn next_session(base: u64) {
            let index = pallet_session::CurrentIndex::<Runtime>::get() + 1;
            let block = index * crate::configs::EpochDuration::get() as u32;
            System::set_block_number(block);
            set_time(base + u64::from(block) * crate::SLOT_DURATION);
            pallet_babe::Initialized::<Runtime>::put(None::<sp_consensus_babe::digests::PreDigest>);
            crate::Session::rotate_session();
            <crate::Grandpa as Hooks<BlockNumber>>::on_finalize(block);
            <Staking as Hooks<BlockNumber>>::on_finalize(block);
            for offset in 1..=3 {
                System::set_block_number(block + offset);
                let mut meter =
                    WeightMeter::with_limit(crate::configs::RuntimeBlockWeights::get().max_block);
                <crate::MultiBlockElection as Hooks<BlockNumber>>::on_poll(
                    block + offset,
                    &mut meter,
                );
            }
        }

        /// Set the clock, with BABE's slot at the time (BABE asserts they agree).
        fn set_time(millis: u64) {
            pallet_babe::CurrentSlot::<Runtime>::put(sp_consensus_babe::Slot::from(
                millis / crate::SLOT_DURATION,
            ));
            Timestamp::set_timestamp(millis);
        }

        fn active_era() -> pallet_staking::ActiveEraInfo {
            pallet_staking::ActiveEra::<Runtime>::get().expect("an active era")
        }

        /// Start era 0 at `start` milliseconds, as its first block would.
        fn start_first_era(start: u64) {
            set_time(start);
            <Staking as Hooks<BlockNumber>>::on_finalize(System::block_number());
            assert_eq!(active_era().start, Some(start));
        }

        /// Rotate sessions at `base` until the active era moves past `era`.
        fn run_out_era(era: u32, base: u64) {
            while active_era().index == era {
                next_session(base);
            }
        }

        /// The ending era's sessions and wall-clock duration, from the start
        /// indices and start times staking recorded.
        fn sessions_and_duration(era: u32) -> (u32, u64) {
            let start = pallet_staking::ErasStartSessionIndex::<Runtime>::get(era).unwrap();
            let next = pallet_staking::ErasStartSessionIndex::<Runtime>::get(era + 1).unwrap();
            let ended_at = active_era().start.expect("the next era has started");
            (next - start, ended_at)
        }

        fn reward(era: u32) -> Balance {
            pallet_staking::ErasValidatorReward::<Runtime>::get(era).expect("era paid")
        }

        fn cap(sessions: u32) -> Balance {
            FixedStakingPayout::entitlement(
                2 * u64::from(sessions) * FixedStakingPayout::session_millis(),
            )
        }

        /// The W3-002 attack: block 1 at slot 1, 1970, on a preset with no
        /// `start_at`, then honest blocks. Without the cap era 0 is paid for
        /// the 56 years since 1970.
        #[test]
        fn a_backdated_first_era_is_paid_for_at_most_twice_its_sessions() {
            crate::configs::validator_onboarding::tests::ext().execute_with(|| {
                start_first_era(crate::SLOT_DURATION);
                run_out_era(0, NOW_MILLIS);
                let (sessions, ended_at) = sessions_and_duration(0);
                let backdated = ended_at - crate::SLOT_DURATION;
                assert!(backdated > 50 * MILLISECONDS_PER_YEAR);
                assert_eq!(reward(0), cap(sessions));
                assert!(reward(0) < FixedStakingPayout::entitlement(backdated) / 1_000);
            });
        }

        /// An honest era pays its whole duration, exactly as before W2a.
        #[test]
        fn an_honest_era_pays_its_full_duration() {
            crate::configs::validator_onboarding::tests::ext().execute_with(|| {
                start_first_era(NOW_MILLIS);
                run_out_era(0, NOW_MILLIS);
                let (sessions, ended_at) = sessions_and_duration(0);
                let duration = ended_at - NOW_MILLIS;
                assert!(duration <= 2 * u64::from(sessions) * FixedStakingPayout::session_millis());
                assert_eq!(reward(0), FixedStakingPayout::entitlement(duration));
            });
        }

        /// Eras held with `ForceNone` (as failed elections hold them) span
        /// more sessions, and are paid in full for them.
        #[test]
        fn an_era_held_for_extra_sessions_pays_in_full() {
            crate::configs::validator_onboarding::tests::ext().execute_with(|| {
                start_first_era(NOW_MILLIS);
                pallet_staking::ForceEra::<Runtime>::put(Forcing::ForceNone);
                let sessions_per_era = crate::configs::validator_onboarding::SessionsPerEra::get();
                // Past twice the nominal era, so a cap on nominal sessions
                // rather than the sessions run would bind.
                for _ in 0..2 * sessions_per_era + 1 {
                    next_session(NOW_MILLIS);
                }
                assert_eq!(active_era().index, 0, "ForceNone holds the era");
                pallet_staking::ForceEra::<Runtime>::put(Forcing::NotForcing);
                run_out_era(0, NOW_MILLIS);
                let (sessions, ended_at) = sessions_and_duration(0);
                assert!(sessions > 2 * sessions_per_era + 1);
                assert_eq!(
                    reward(0),
                    FixedStakingPayout::entitlement(ended_at - NOW_MILLIS)
                );
            });
        }

        /// A wall-clock stall longer than twice the era's sessions is not paid
        /// beyond the cap.
        #[test]
        fn a_stall_longer_than_twice_the_sessions_is_capped() {
            crate::configs::validator_onboarding::tests::ext().execute_with(|| {
                start_first_era(NOW_MILLIS);
                next_session(NOW_MILLIS);
                // Ten days pass between two blocks.
                run_out_era(0, NOW_MILLIS + 10 * 24 * 60 * 60 * 1_000);
                let (sessions, ended_at) = sessions_and_duration(0);
                let duration = ended_at - NOW_MILLIS;
                assert!(duration > 2 * u64::from(sessions) * FixedStakingPayout::session_millis());
                assert_eq!(reward(0), cap(sessions));
            });
        }

        /// mythos: `era_payout` runs before the session index moves on, so the
        /// count is inclusive. A one-session era (`ForceAlways`) pays exactly
        /// its duration, not zero.
        #[test]
        fn a_one_session_era_pays_exactly_its_duration() {
            crate::configs::validator_onboarding::tests::ext().execute_with(|| {
                start_first_era(NOW_MILLIS);
                run_out_era(0, NOW_MILLIS);
                pallet_staking::ForceEra::<Runtime>::put(Forcing::ForceAlways);
                let mut era = active_era().index;
                // Run eras until one spans a single session.
                let mut found = false;
                for _ in 0..12 {
                    let started = active_era().start.expect("era started");
                    run_out_era(era, NOW_MILLIS);
                    let (sessions, ended_at) = sessions_and_duration(era);
                    let paid = reward(era);
                    assert!(paid > 0);
                    assert_eq!(paid, FixedStakingPayout::entitlement(ended_at - started));
                    if sessions == 1 {
                        found = true;
                        break;
                    }
                    era = active_era().index;
                }
                assert!(found, "ForceAlways produced no one-session era");
            });
        }
    }
}
