//! Single-page multi-block elections for classic staking.
use super::validator_onboarding::{AdmissionData, OnChainConfig};
use super::*;
use crate::{MultiBlockElection, MultiBlockElectionSigned, MultiBlockElectionVerifier, Staking};
use alloc::{vec, vec::Vec};
use frame_election_provider_support::{
    onchain, BoundedSupportsOf, ElectionProvider, PageIndex, SequentialPhragmen,
};
use frame_support::PalletId;
use pallet_election_provider_multi_block::{self as multi_block, unsigned::miner};
use sp_runtime::{traits::AccountIdConversion, transaction_validity::TransactionPriority, PerU16};

parameter_types! {
    pub const SignedRewardPotId: PalletId = PalletId(*b"qp/sgnrd");
    pub const Pages: u32 = 1;
    /// Zero-based active-session offset within the planned staking era.
    pub const PlanningSession: u32 = 3;
    pub const MinimumElectionSlack: BlockNumber = crate::network_params::MINIMUM_ELECTION_SLACK_BLOCKS;
    // Admission can contain 64 candidates, even though only 50 may win.
    pub const MaxNominators: u32 = 1024;
    pub const VoterSnapshotPerBlock: u32 = 1_100;
    pub const TargetSnapshotPerBlock: u32 = 64;
    pub const MaxWinnersPerPage: u32 = 50;
    pub const MaxBackersPerWinner: u32 = 64;
    pub const MaxBackersPerWinnerFinal: u32 = 64;
    // Signed submissions and their validation phase are disabled together.
    pub const SignedPhase: BlockNumber = 0;
    pub const SignedValidationPhase: BlockNumber = 0;
    pub const UnsignedPhase: BlockNumber = 300;
    pub const OffchainRepeat: BlockNumber = 20;
    pub const MinerTxPriority: TransactionPriority = TransactionPriority::MAX / 2;
    pub const MinerMaxLength: u32 = 128 * 1024;
    pub const ZeroRatio: Perbill = Perbill::zero();
}

// Keep the compile-time snapshot ceiling in sync with genesis. Admission can
// have more candidates than winners; reserving only 50 self-votes is not enough.
const _: () = assert!(
    TargetSnapshotPerBlock::get()
        >= <Runtime as pallet_validator_admission::Config>::MaxAuthorities::get()
);
const _: () = assert!(
    VoterSnapshotPerBlock::get()
        >= TargetSnapshotPerBlock::get().saturating_add(MaxNominators::get())
);

frame_election_provider_support::generate_solution_type!(
    #[compact]
    pub struct NposCompactSolution16::<
        VoterIndex = u32,
        TargetIndex = u16,
        Accuracy = PerU16,
        MaxVoters = VoterSnapshotPerBlock
    >(16)
);

impl multi_block::Config for Runtime {
    type Pages = Pages;
    type SignedPhase = SignedPhase;
    type SignedValidationPhase = SignedValidationPhase;
    type UnsignedPhase = UnsignedPhase;
    type VoterSnapshotPerBlock = VoterSnapshotPerBlock;
    type TargetSnapshotPerBlock = TargetSnapshotPerBlock;
    type DataProvider = AdmissionData;
    type MinerConfig = Self;
    type Fallback = onchain::OnChainExecution<OnChainConfig>;
    type Verifier = MultiBlockElectionVerifier;
    type Signed = MultiBlockElectionSigned;
    type AdminOrigin = validator_onboarding::FoundationOrRoot;
    type ManagerOrigin = validator_onboarding::FoundationOrRoot;
    type AreWeDone = multi_block::ProceedRegardlessOf<Self>;
    type OnRoundRotation = multi_block::CleanRound<Self>;
    type WeightInfo = multi_block::weights::polkadot::MultiBlockWeightInfo<Self>;
}

impl multi_block::verifier::Config for Runtime {
    type MaxWinnersPerPage = MaxWinnersPerPage;
    type MaxBackersPerWinner = MaxBackersPerWinner;
    type MaxBackersPerWinnerFinal = MaxBackersPerWinnerFinal;
    type SolutionDataProvider = MultiBlockElectionSigned;
    type WeightInfo = multi_block::weights::polkadot::MultiBlockVerifierWeightInfo<Self>;
}

impl multi_block::unsigned::Config for Runtime {
    type MinerPages = Pages;
    type OffchainRepeat = OffchainRepeat;
    type OffchainStorage = ConstBool<true>;
    type MinerTxPriority = MinerTxPriority;
    type OffchainSolver = SequentialPhragmen<AccountId, Perbill>;
    type WeightInfo = multi_block::weights::polkadot::MultiBlockUnsignedWeightInfo<Self>;
}

/// The signed phase is disabled (`SignedPhase = 0`, `MaxSubmissions = 0`), so
/// normal submissions cannot reach the reward path. `None` would select SDK
/// minting, so use a dedicated pot with no genesis allocation or configured
/// funding instead. Positive rewards from an empty pot defer to UnpaidRewards.
/// Anyone can transfer into this account; even then payouts transfer existing
/// funds rather than minting. This is a guard, not a funded reward budget;
/// enabling the phase requires reviewing this source.
pub struct NoSignedReward;

impl multi_block::signed::RewardSource<AccountId, Balance> for NoSignedReward {
    fn account() -> Option<AccountId> {
        Some(SignedRewardPotId::get().into_account_truncating())
    }

    fn paid(_amount: Balance) {}
}

impl multi_block::signed::Config for Runtime {
    type Currency = Balances;
    type DepositBase = ConstU128<0>;
    type DepositPerPage = ConstU128<0>;
    type InvulnerableDeposit = ConstU128<0>;
    type RewardBase = ConstU128<0>;
    type MaxSubmissions = ConstU32<0>;
    type BailoutGraceRatio = ZeroRatio;
    type EjectGraceRatio = ZeroRatio;
    // Signed-phase accounting is unreachable while the phase is disabled. `()`
    // burns a slashed deposit; the refund ceiling is zero because no submission
    // can accrue a fee.
    type Slash = ();
    type RewardSource = NoSignedReward;
    type MaxFeeRefund = ConstU128<0>;
    type EstimateCallFee = crate::TransactionPayment;
    type WeightInfo = multi_block::weights::polkadot::MultiBlockSignedWeightInfo<Self>;
}

impl miner::MinerConfig for Runtime {
    type AccountId = AccountId;
    type Hash = Hash;
    type Solution = NposCompactSolution16;
    type Solver = SequentialPhragmen<AccountId, Perbill>;
    type MaxLength = MinerMaxLength;
    type MaxVotesPerVoter = ConstU32<16>;
    type Pages = Pages;
    type VoterSnapshotPerBlock = VoterSnapshotPerBlock;
    type TargetSnapshotPerBlock = TargetSnapshotPerBlock;
    type MaxWinnersPerPage = MaxWinnersPerPage;
    type MaxBackersPerWinner = MaxBackersPerWinner;
    type MaxBackersPerWinnerFinal = MaxBackersPerWinnerFinal;
}

/// Invalidate stale snapshots at the admission mutation, independently of the
/// caller's era-forcing policy. Restart immediately so a late removal does not
/// waste a whole session before collecting the replacement snapshot.
pub struct InvalidateAdmissionRound;
impl pallet_validator_admission::OnAdmissionRemoval for InvalidateAdmissionRound {
    fn on_removal() -> frame_support::dispatch::DispatchResult {
        if MultiBlockElection::status().is_ok() {
            MultiBlockElection::manage(
                frame_system::RawOrigin::Root.into(),
                multi_block::ManagerOperation::ForceRotateRound,
            )
            .map_err(|error| error.error)?;
            if pallet_staking::ForceEra::<Runtime>::get() != pallet_staking::Forcing::ForceNone {
                MultiBlockElection::start().map_err(|_| {
                    sp_runtime::DispatchError::Other("could not restart admission election")
                })?;
            }
        }
        Ok(())
    }

    fn weight() -> Weight {
        use multi_block::WeightInfo as _;
        // Charge the existing SDK cleanup bound plus status/forcing/start work.
        // This is separate from the generated admission storage-update weight.
        <Runtime as multi_block::Config>::WeightInfo::export_terminal()
            .saturating_add(<Runtime as frame_system::Config>::DbWeight::get().reads_writes(4, 1))
            .saturating_add(Weight::from_parts(0, 500))
    }
}

/// Catch stake lost between the target and voter snapshots. Executive calls
/// PostInherents immediately before on_poll, so rotation must happen here, not
/// inside the data provider (the engine advances phase after that call returns).
///
/// A target restarts the round when its weight is zero, or (QUI-2811, mythos J1)
/// when its own active bond is below `MinValidatorBond` -- slashed after the target
/// page, or the minimum raised mid-round. The comparison is `candidates()`'s, in
/// balance units, so the restarted round's target page leaves the stash out and the
/// guard cannot fire on it again. With `candidates()`, this makes every target's
/// own bond at least the minimum at the voter snapshot. `electing_voters` still
/// refuses only zero weight.
pub struct RestartZeroWeightSnapshot;
impl frame_support::traits::PostInherents for RestartZeroWeightSnapshot {
    fn post_inherents() {
        use pallet_validator_admission::OnAdmissionRemoval;
        System::register_extra_weight_unchecked(
            <Runtime as frame_system::Config>::DbWeight::get()
                .reads(1)
                .saturating_add(Weight::from_parts(0, 500)),
            DispatchClass::Mandatory,
        );
        if multi_block::CurrentPhase::<Runtime>::get() != multi_block::Phase::Snapshot(0) {
            return;
        }
        // One target page, bounded by TargetSnapshotPerBlock (64). Charge round,
        // page, issuance, the minimum bond (QUI-2811), and all three staking reads
        // per target, including the second stash-mapping integrity read. The own
        // bond is the same ledger read. This is a conservative bound.
        let target_bound = u64::from(TargetSnapshotPerBlock::get());
        System::register_extra_weight_unchecked(
            Weight::from_parts(100_000_000, 5_000 + 8_000 * target_bound).saturating_add(
                <Runtime as frame_system::Config>::DbWeight::get().reads(4 + 3 * target_bound),
            ),
            DispatchClass::Mandatory,
        );
        let round = multi_block::Round::<Runtime>::get();
        let Some(targets) = multi_block::PagedTargetSnapshot::<Runtime>::get(round, 0) else {
            return;
        };
        let weight_of = Staking::weight_of_fn();
        let min_bond = pallet_staking::MinValidatorBond::<Runtime>::get();
        if targets
            .iter()
            .any(|who| weight_of(who) == 0 || Staking::slashable_balance_of(who) < min_bond)
        {
            System::register_extra_weight_unchecked(
                InvalidateAdmissionRound::weight(),
                DispatchClass::Mandatory,
            );
            // Rotation cleans the old page and moves to a fresh round at
            // Snapshot(1), or Off under ForceNone. A second pass cannot rotate
            // this round again before it has collected its own target page.
            assert!(
                InvalidateAdmissionRound::on_removal().is_ok(),
                "could not restart zero-weight election snapshot"
            );
        }
    }
}

/// Classic staking requires its own data-provider associated type. The actual
/// MBE snapshot and fallback retain the admission-first provider.
pub struct AdmissionMultiBlockElection;
impl ElectionProvider for AdmissionMultiBlockElection {
    type AccountId = AccountId;
    type BlockNumber = BlockNumber;
    type Error = <MultiBlockElection as ElectionProvider>::Error;
    type DataProvider = Staking;
    type Pages = Pages;
    type MaxWinnersPerPage = MaxWinnersPerPage;
    type MaxBackersPerWinner = MaxBackersPerWinner;
    type MaxBackersPerWinnerFinal = MaxBackersPerWinnerFinal;

    fn elect(page: PageIndex) -> Result<BoundedSupportsOf<Self>, Self::Error> {
        // Session rotations can occur in consecutive blocks after missed BABE
        // slots. Do not consume/reset a round before its two snapshot polls and
        // the first unsigned block have elapsed. Normal rounds finish long
        // before staking asks; this protects forced eras and delayed snapshots.
        System::register_extra_weight_unchecked(
            <Runtime as frame_system::Config>::DbWeight::get().reads(1),
            DispatchClass::Mandatory,
        );
        match multi_block::CurrentPhase::<Runtime>::get() {
            multi_block::Phase::Snapshot(_) => {
                return Err(multi_block::ElectionError::Other("snapshot not ready"))
            }
            multi_block::Phase::Unsigned(left)
                if left >= UnsignedPhase::get().saturating_sub(1) =>
            {
                return Err(multi_block::ElectionError::Other(
                    "unsigned phase just opened",
                ));
            }
            _ => {}
        }
        // Classic staking does not reserve the MBE status/export weight (the
        // async staking consumer does). Charge export/cleanup here; the on-chain
        // fallback separately registers its solver weight.
        use multi_block::WeightInfo as _;
        System::register_extra_weight_unchecked(
            <Runtime as multi_block::Config>::WeightInfo::export_terminal(),
            DispatchClass::Mandatory,
        );
        let supports = MultiBlockElection::elect(page)?;
        // Bounded by 50 winners and 64 approved accounts. Keep a conservative
        // allowance for the set lookup, including its encoded storage proof.
        System::register_extra_weight_unchecked(
            Weight::from_parts(100_000_000, 3_000)
                .saturating_add(<Runtime as frame_system::Config>::DbWeight::get().reads(1)),
            DispatchClass::Mandatory,
        );
        let approved = pallet_validator_admission::Approved::<Runtime>::get();
        if supports.iter().any(|(who, _)| !approved.contains(who)) {
            // Pages=1: export has already rotated/cleaned the stale round. Never
            // trim a solved set: winner counts, backing and exposures must agree.
            System::register_extra_weight_unchecked(
                <Runtime as frame_system::Config>::DbWeight::get().reads_writes(2, 1),
                DispatchClass::Mandatory,
            );
            MultiBlockElection::start()?;
            return Err(multi_block::ElectionError::Other(
                "election winner no longer admitted",
            ));
        }
        Ok(supports)
    }
    fn start() -> Result<(), Self::Error> {
        MultiBlockElection::start()
    }
    fn status() -> Result<Option<Weight>, ()> {
        MultiBlockElection::status()
    }
    fn duration() -> BlockNumber {
        MultiBlockElection::duration()
    }
    /// QUI-2811 (GregoAI 011): staking's `unbond` asks this before letting a stash's bond fall
    /// below `MinValidatorBond`, and holds a snapshotted target at the minimum until the round
    /// ends, so a validator cannot chill and unbond between the target and voter snapshots. The
    /// trait's default is `false` ("no guard"), so without this forward the hold does nothing on
    /// Quip. Staking asks only when the bond would fall below the minimum; `unbond`'s declared
    /// weight carries the check's worst case on every unbond ([`StakingWeights`]).
    ///
    /// Release note: the hold lasts until the round rotates. A round stuck in `Emergency` keeps
    /// every snapshotted target held at `MinValidatorBond` until governance resolves it.
    fn is_snapshot_target(who: &AccountId) -> bool {
        MultiBlockElection::is_snapshot_target(who)
    }
}

/// The worst case of the election-time bond hold's check (QUI-2811): staking reads
/// `MinValidatorBond` before it asks the provider (kimi K1), then
/// [`AdmissionMultiBlockElection::is_snapshot_target`] reads `CurrentPhase`, `Round` and the
/// round's target page, at its bound of `TargetSnapshotPerBlock` accounts. Each of the four keys
/// and the two small values are allowed 64 bytes of proof, the minimum its `MaxEncodedLen`, and
/// the page its `MaxEncodedLen`.
pub fn snapshot_target_check_weight() -> Weight {
    use codec::MaxEncodedLen;
    let page =
        frame_support::BoundedVec::<AccountId, TargetSnapshotPerBlock>::max_encoded_len() as u64;
    let min_bond = Balance::max_encoded_len() as u64;
    <Runtime as frame_system::Config>::DbWeight::get()
        .reads(4)
        .saturating_add(Weight::from_parts(
            0,
            page.saturating_add(min_bond)
                .saturating_add(4 * 64 + 2 * 64),
        ))
}

/// Staking's generated weights, with `unbond` carrying [`snapshot_target_check_weight`]
/// (QUI-2811). The check runs only on a staking runtime whose provider has an election in
/// progress, which the staking benchmarks cannot reach (their provider is the on-chain one), so
/// the generated `unbond` does not price it. The fee then covers the worst case, and upstream
/// staking weights stay as generated. Every other call delegates unchanged.
pub struct StakingWeights<W>(core::marker::PhantomData<W>);
impl<W: pallet_staking::WeightInfo> pallet_staking::WeightInfo for StakingWeights<W> {
    fn get_npos_voters(v: u32, n: u32) -> Weight {
        W::get_npos_voters(v, n)
    }
    fn get_npos_targets(v: u32) -> Weight {
        W::get_npos_targets(v)
    }
    fn bond() -> Weight {
        W::bond()
    }
    fn bond_extra() -> Weight {
        W::bond_extra()
    }
    fn unbond() -> Weight {
        W::unbond().saturating_add(snapshot_target_check_weight())
    }
    fn withdraw_unbonded_update(s: u32) -> Weight {
        W::withdraw_unbonded_update(s)
    }
    fn withdraw_unbonded_kill(s: u32) -> Weight {
        W::withdraw_unbonded_kill(s)
    }
    fn validate() -> Weight {
        W::validate()
    }
    fn kick(k: u32) -> Weight {
        W::kick(k)
    }
    fn nominate(n: u32) -> Weight {
        W::nominate(n)
    }
    fn chill() -> Weight {
        W::chill()
    }
    fn set_payee() -> Weight {
        W::set_payee()
    }
    fn update_payee() -> Weight {
        W::update_payee()
    }
    fn set_controller() -> Weight {
        W::set_controller()
    }
    fn set_validator_count() -> Weight {
        W::set_validator_count()
    }
    fn force_no_eras() -> Weight {
        W::force_no_eras()
    }
    fn force_new_era() -> Weight {
        W::force_new_era()
    }
    fn force_new_era_always() -> Weight {
        W::force_new_era_always()
    }
    fn set_invulnerables(v: u32) -> Weight {
        W::set_invulnerables(v)
    }
    fn deprecate_controller_batch(u: u32) -> Weight {
        W::deprecate_controller_batch(u)
    }
    fn force_unstake(s: u32) -> Weight {
        W::force_unstake(s)
    }
    fn cancel_deferred_slash(s: u32) -> Weight {
        W::cancel_deferred_slash(s)
    }
    fn payout_stakers_alive_staked(n: u32) -> Weight {
        W::payout_stakers_alive_staked(n)
    }
    fn rebond(l: u32) -> Weight {
        W::rebond(l)
    }
    fn reap_stash(s: u32) -> Weight {
        W::reap_stash(s)
    }
    fn new_era(v: u32, n: u32) -> Weight {
        W::new_era(v, n)
    }
    fn set_staking_configs_all_set() -> Weight {
        W::set_staking_configs_all_set()
    }
    fn set_staking_configs_all_remove() -> Weight {
        W::set_staking_configs_all_remove()
    }
    fn chill_other() -> Weight {
        W::chill_other()
    }
    fn force_apply_min_commission() -> Weight {
        W::force_apply_min_commission()
    }
    fn set_min_commission() -> Weight {
        W::set_min_commission()
    }
    fn restore_ledger() -> Weight {
        W::restore_ledger()
    }
    fn migrate_currency() -> Weight {
        W::migrate_currency()
    }
    fn manual_slash() -> Weight {
        W::manual_slash()
    }
}

type HistoricalStaking = pallet_session::historical::NoteHistoricalRoot<Runtime, Staking>;

/// Start rounds once per session rotation, after staking has attempted to plan
/// the next session. This ordering also handles ForceNew without starting and
/// consuming a new snapshot in the same block.
pub struct ElectionScheduler;
impl ElectionScheduler {
    /// Constants only: also evaluated at compile time, including Wasm builds.
    pub const fn integrity_test() {
        // QUI-2811 F4/F5 need it too: the verifier checks a winner's self-vote on its own page
        // only, and the miner's self-votes-last trim works within a page.
        assert!(
            Pages::get() == 1,
            "classic staking, and QUI-2811's per-page self-vote check, support one page only"
        );
        assert!(SignedPhase::get() == 0 && SignedValidationPhase::get() == 0);
        assert!(UnsignedPhase::get() >= 2);
        // Reserve self-votes for every admitted target in addition to the
        // genesis nominator cap. A higher council-set cap truncates safely.
        assert!(
            VoterSnapshotPerBlock::get()
                >= TargetSnapshotPerBlock::get().saturating_add(MaxNominators::get())
        );
        let round_blocks = Pages::get()
            .saturating_add(1)
            .saturating_add(SignedPhase::get())
            .saturating_add(SignedValidationPhase::get())
            .saturating_add(UnsignedPhase::get());
        Self::assert_planning_window(round_blocks);
    }

    const fn assert_planning_window(round_blocks: u32) {
        // rotate_session enters i, then calls new_session(i+1). Staking elects
        // at i+1 = era_start+6: the deadline is active session offset 5, not 6.
        let deadline = validator_onboarding::SessionsPerEra::get().saturating_sub(1);
        assert!(
            PlanningSession::get() < deadline,
            "planning must precede election"
        );
        let window = (deadline.saturating_sub(PlanningSession::get()) as u64)
            .saturating_mul(EpochDuration::get());
        assert!(
            (round_blocks as u64).saturating_add(MinimumElectionSlack::get() as u64) <= window,
            "election phases do not leave the required planning slack"
        );
    }

    fn maybe_start() {
        // Bounded storage work, once per session; start itself reads/writes the
        // MBE phase. Account for the full path even on early returns.
        System::register_extra_weight_unchecked(
            <Runtime as frame_system::Config>::DbWeight::get().reads_writes(7, 1),
            DispatchClass::Mandatory,
        );
        let forcing = pallet_staking::ForceEra::<Runtime>::get();
        if forcing == pallet_staking::Forcing::ForceNone {
            // Pausing eras invalidates an in-flight snapshot/queued solution.
            // Resuming must collect current admission data rather than export
            // a round that could predate a validator's removal by weeks.
            if MultiBlockElection::status().is_ok() {
                use multi_block::WeightInfo as _;
                // Direct calls do not automatically charge dispatch weight.
                System::register_extra_weight_unchecked(
                    <Runtime as multi_block::Config>::WeightInfo::export_terminal(),
                    DispatchClass::Mandatory,
                );
                let _ = MultiBlockElection::manage(
                    frame_system::RawOrigin::Root.into(),
                    multi_block::ManagerOperation::ForceRotateRound,
                );
            }
            return;
        }
        // A failed genesis election may leave CurrentEra absent. Retry from the
        // initial session origin rather than requiring an era to exist first.
        let start = pallet_staking::CurrentEra::<Runtime>::get()
            .and_then(pallet_staking::ErasStartSessionIndex::<Runtime>::get)
            .unwrap_or(0);
        let active_session = pallet_session::CurrentIndex::<Runtime>::get();
        let due = active_session.saturating_sub(start) >= PlanningSession::get()
            || matches!(
                forcing,
                pallet_staking::Forcing::ForceNew | pallet_staking::Forcing::ForceAlways
            );
        // A failed export rotates MBE to Off while staking retains its era.
        // >= (not ==) lets the next attempt recover instead of freezing forever.
        if due && MultiBlockElection::status().is_err() {
            let _ = MultiBlockElection::start();
        }
    }
}

const _: () = ElectionScheduler::integrity_test();

impl pallet_session::SessionManager<AccountId> for ElectionScheduler {
    fn new_session(new_index: sp_staking::SessionIndex) -> Option<Vec<AccountId>> {
        let validators =
            <HistoricalStaking as pallet_session::SessionManager<AccountId>>::new_session(
                new_index,
            );
        Self::maybe_start();
        validators
    }
    fn new_session_genesis(new_index: sp_staking::SessionIndex) -> Option<Vec<AccountId>> {
        <HistoricalStaking as pallet_session::SessionManager<AccountId>>::new_session_genesis(
            new_index,
        )
    }
    fn start_session(start_index: sp_staking::SessionIndex) {
        <HistoricalStaking as pallet_session::SessionManager<AccountId>>::start_session(
            start_index,
        );
    }
    fn end_session(end_index: sp_staking::SessionIndex) {
        <HistoricalStaking as pallet_session::SessionManager<AccountId>>::end_session(end_index);
    }
}

impl<LocalCall> frame_system::offchain::CreateTransactionBase<LocalCall> for Runtime
where
    RuntimeCall: From<LocalCall>,
{
    type RuntimeCall = RuntimeCall;
    type Extrinsic = crate::UncheckedExtrinsic;
}

impl<LocalCall> frame_system::offchain::CreateBare<LocalCall> for Runtime
where
    RuntimeCall: From<LocalCall>,
{
    fn create_bare(call: Self::RuntimeCall) -> Self::Extrinsic {
        sp_runtime::generic::UncheckedExtrinsic::new_bare(call).into()
    }
}

impl<LocalCall> frame_system::offchain::CreateTransaction<LocalCall> for Runtime
where
    RuntimeCall: From<LocalCall>,
{
    type Extension = crate::TxExtension;

    fn create_transaction(call: Self::RuntimeCall, extension: Self::Extension) -> Self::Extrinsic {
        sp_runtime::generic::UncheckedExtrinsic::new_transaction(call, extension).into()
    }
}

/// The extension of an authorized general transaction, such as the multi-block election miner's
/// `submit_unsigned` (stable2612 #13032 moved it from `ValidateUnsigned` to
/// `#[pallet::authorize]`). `AuthorizeCall` runs the call's `authorize` and gives it the
/// `Authorized` origin, so the signed-only extensions (non-zero sender, nonce, payment) skip it;
/// the era is immortal, as for a bare transaction, and the metadata-hash check is off.
impl<LocalCall> frame_system::offchain::CreateAuthorizedTransaction<LocalCall> for Runtime
where
    RuntimeCall: From<LocalCall>,
{
    fn create_extension() -> Self::Extension {
        crate::native_tx_extension(sp_runtime::generic::Era::Immortal, 0, 0)
    }
}

/// What step A's `ValidateUnsigned::pre_dispatch` checked for a miner submission, on the
/// `#[pallet::authorize]` path: the block-inclusion source (`InBlock`), then the pallet's
/// `validate_unsigned_checks` (phase, round, claimed score, page count).
#[cfg(test)]
pub(crate) fn authorize_in_block(
    call: &multi_block::unsigned::Call<Runtime>,
) -> Result<(), sp_runtime::transaction_validity::TransactionValidityError> {
    use frame_support::traits::Authorize;
    call.authorize(sp_runtime::transaction_validity::TransactionSource::InBlock)
        .expect("submit_unsigned is an authorized call")
        .map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MultiBlockElection, MultiBlockElectionUnsigned};
    use frame_election_provider_support::ElectionProvider;
    use frame_support::{
        assert_noop, assert_ok,
        traits::{Hooks, PostInherents},
        weights::WeightMeter,
    };
    use multi_block::verifier::Verifier;
    use pallet_session::Validators;
    use sp_runtime::traits::BlockNumberProvider;

    fn poll() {
        let now = System::current_block_number().saturating_add(1);
        System::set_block_number(now);
        <Runtime as frame_system::Config>::PostInherents::post_inherents();
        let mut meter = WeightMeter::with_limit(RuntimeBlockWeights::get().max_block);
        <MultiBlockElection as Hooks<BlockNumber>>::on_poll(now, &mut meter);
    }

    fn start_and_snapshot() {
        assert_ok!(MultiBlockElection::start());
        // Pages=1 needs a snapshot block and a transition into unsigned.
        poll();
        poll();
        assert!(matches!(
            multi_block::CurrentPhase::<Runtime>::get(),
            multi_block::Phase::Unsigned(_)
        ));
    }

    #[test]
    fn election_administration_requires_council_supermajority() {
        validator_onboarding::tests::ext().execute_with(|| {
            let council = |votes| -> RuntimeOrigin {
                pallet_collective::RawOrigin::<AccountId, pallet_collective::Instance1>::Members(
                    votes, 6,
                )
                .into()
            };
            for origin in [RuntimeOrigin::signed(AccountId::new([99; 32])), council(3)] {
                assert_noop!(
                    MultiBlockElection::admin(
                        origin.clone(),
                        multi_block::AdminOperation::SetMinUntrustedScore(Default::default())
                    ),
                    sp_runtime::DispatchError::BadOrigin
                );
                assert_noop!(
                    MultiBlockElectionSigned::set_invulnerables(origin.clone(), vec![]),
                    sp_runtime::DispatchError::BadOrigin
                );
                assert_noop!(
                    MultiBlockElection::manage(
                        origin,
                        multi_block::ManagerOperation::ForceRotateRound
                    ),
                    sp_runtime::DispatchError::BadOrigin
                );
            }
            assert_ok!(MultiBlockElection::admin(
                council(4),
                multi_block::AdminOperation::SetMinUntrustedScore(Default::default())
            ));
            assert_ok!(MultiBlockElectionSigned::set_invulnerables(
                council(4),
                vec![]
            ));
            assert_ok!(MultiBlockElection::manage(
                council(4),
                multi_block::ManagerOperation::ForceRotateRound
            ));
        });
    }

    #[test]
    fn signed_submissions_cannot_register_even_in_a_forced_signed_phase() {
        validator_onboarding::tests::ext().execute_with(|| {
            multi_block::CurrentPhase::<Runtime>::put(multi_block::Phase::Signed(10));
            let who = Validators::<Runtime>::get()[0].clone();
            assert_noop!(
                MultiBlockElectionSigned::register(RuntimeOrigin::signed(who), Default::default()),
                multi_block::signed::Error::<Runtime>::QueueFull
            );
        });
    }

    #[test]
    fn queued_solution_is_exported_and_round_rotates() {
        validator_onboarding::tests::ext().execute_with(|| {
            start_and_snapshot();
            let solution = miner::OffchainWorkerMiner::<Runtime>::mine_solution(1, true)
                .expect("snapshot can be mined");
            assert_ok!(MultiBlockElectionUnsigned::submit_unsigned(
                frame_system::RawOrigin::Authorized.into(),
                alloc::boxed::Box::new(solution)
            ));
            let queued = MultiBlockElectionVerifier::get_queued_solution_page(0)
                .expect("unsigned solution was verified");
            let round = multi_block::Round::<Runtime>::get();
            assert_eq!(MultiBlockElection::elect(0).unwrap(), queued);
            assert_eq!(multi_block::Round::<Runtime>::get(), round + 1);
            assert!(MultiBlockElection::status().is_err());
        });
    }

    #[test]
    fn offchain_worker_submits_an_authorized_general_runtime_extrinsic() {
        use sp_core::offchain::{
            testing::{TestOffchainExt, TestTransactionPoolExt},
            OffchainDbExt, OffchainWorkerExt, TransactionPoolExt,
        };
        let mut ext = validator_onboarding::tests::ext();
        let (offchain, _) = TestOffchainExt::new();
        let (pool, state) = TestTransactionPoolExt::new();
        ext.register_extension(OffchainDbExt::new(offchain.clone()));
        ext.register_extension(OffchainWorkerExt::new(offchain));
        ext.register_extension(TransactionPoolExt::new(pool));
        ext.execute_with(|| {
            start_and_snapshot();
            <MultiBlockElectionUnsigned as Hooks<BlockNumber>>::offchain_worker(
                System::current_block_number(),
            );
            let transactions = &state.read().transactions;
            assert_eq!(transactions.len(), 1);
            let extrinsic = crate::UncheckedExtrinsic::decode(&mut &transactions[0][..])
                .expect("miner uses the runtime extrinsic encoding");
            // stable2612 #13032: the miner's `submit_unsigned` is an authorized general
            // transaction carrying `create_extension()`, no longer a bare one.
            let sp_runtime::generic::Preamble::General(sp_runtime::traits::ExtensionVariant::V0(
                ref extension,
            )) = extrinsic.0.preamble
            else {
                panic!("expected a general transaction, got {:?}", extrinsic.0.preamble);
            };
            assert_eq!(
                extension.encode(),
                <Runtime as frame_system::offchain::CreateAuthorizedTransaction<RuntimeCall>>::create_extension()
                    .encode()
            );
            let RuntimeCall::MultiBlockElectionUnsigned(call) = extrinsic.0.function else {
                panic!("expected an unsigned election submission");
            };
            assert_ok!(authorize_in_block(&call));
            let multi_block::unsigned::Call::submit_unsigned { paged_solution } = call;
            assert_ok!(MultiBlockElectionUnsigned::submit_unsigned(frame_system::RawOrigin::Authorized.into(), paged_solution));
            assert!(MultiBlockElectionVerifier::get_queued_solution_page(0).is_some());
        });
    }

    /// stable2612 #13032, owner-accepted 2026-12-26: the miner's `submit_unsigned` goes through the
    /// whole pipeline as an authorized general transaction, built as the offchain worker builds it
    /// (`create_authorized_transaction`). The pool sees step A's `ValidateUnsigned` values
    /// (a4b5166 `unsigned/mod.rs` 206-218: tag `("OffchainElection", round)`, priority
    /// `MinerTxPriority + minimal_stake`, longevity `UnsignedPhase`, not propagated), and block
    /// inclusion dispatches it with no fee and no nonce. `TxExtension` holds no Quip-specific
    /// extension; Quip's `SessionKeyCallFilter` (the `BaseCallFilter`) admits the call under the
    /// `Authorized` origin, which the dispatch shows.
    #[test]
    fn the_miner_transaction_validates_and_applies_as_an_authorized_general_transaction() {
        use frame_support::storage::{with_transaction, TransactionOutcome};
        use sp_runtime::{
            traits::SaturatedConversion,
            transaction_validity::{
                InvalidTransaction, TransactionSource, TransactionValidityError,
            },
        };
        validator_onboarding::tests::ext().execute_with(|| {
            start_and_snapshot();
            let solution = miner::OffchainWorkerMiner::<Runtime>::mine_solution(1, true)
                .expect("snapshot can be mined");
            let (round, minimal_stake) = (solution.round, solution.score.minimal_stake);
            let call: RuntimeCall = multi_block::unsigned::Call::<Runtime>::submit_unsigned {
                paged_solution: alloc::boxed::Box::new(solution),
            }
            .into();
            let xt = <Runtime as frame_system::offchain::CreateAuthorizedTransaction<
                RuntimeCall,
            >>::create_authorized_transaction(call);
            let validate = |source| {
                with_transaction(|| {
                    TransactionOutcome::Rollback(Ok::<_, sp_runtime::DispatchError>(
                        crate::Executive::validate_transaction(
                            source,
                            xt.clone(),
                            System::parent_hash(),
                        ),
                    ))
                })
                .unwrap()
            };

            let valid = validate(TransactionSource::Local).expect("the miner's own submission");
            assert_eq!(
                valid.priority,
                MinerTxPriority::get().saturating_add(minimal_stake.saturated_into())
            );
            assert_eq!(valid.provides, vec![("OffchainElection", round).encode()]);
            assert!(valid.requires.is_empty());
            assert_eq!(valid.longevity, u64::from(UnsignedPhase::get()));
            assert!(!valid.propagate);
            assert!(validate(TransactionSource::InBlock).is_ok());
            assert_eq!(
                validate(TransactionSource::External),
                Err(TransactionValidityError::Invalid(InvalidTransaction::Call))
            );

            let zero = AccountId::new([0; 32]);
            let issuance = Balances::total_issuance();
            System::reset_events();
            assert_eq!(crate::Executive::apply_extrinsic(xt), Ok(Ok(())));
            assert!(MultiBlockElectionVerifier::get_queued_solution_page(0).is_some());
            assert_eq!(Balances::total_issuance(), issuance);
            assert!(!System::events()
                .iter()
                .any(|record| matches!(record.event, RuntimeEvent::TransactionPayment(_))));
            assert_eq!(System::account_nonce(&zero), 0);
            assert!(!frame_system::Account::<Runtime>::contains_key(&zero));
        });
    }

    /// The pool path refuses a submission from the network: `authorize` takes `Local` and
    /// `InBlock` only.
    #[test]
    fn an_external_miner_submission_is_refused_by_authorize() {
        use frame_support::traits::Authorize;
        use sp_runtime::transaction_validity::{
            InvalidTransaction, TransactionSource, TransactionValidityError,
        };
        validator_onboarding::tests::ext().execute_with(|| {
            start_and_snapshot();
            let solution = miner::OffchainWorkerMiner::<Runtime>::mine_solution(1, true)
                .expect("snapshot can be mined");
            let call = multi_block::unsigned::Call::<Runtime>::submit_unsigned {
                paged_solution: alloc::boxed::Box::new(solution),
            };
            assert!(call.authorize(TransactionSource::Local).unwrap().is_ok());
            assert!(call.authorize(TransactionSource::InBlock).unwrap().is_ok());
            assert_eq!(
                call.authorize(TransactionSource::External)
                    .unwrap()
                    .map(|_| ()),
                Err(TransactionValidityError::Invalid(InvalidTransaction::Call))
            );
        });
    }

    #[test]
    fn unapproved_intents_cannot_break_multi_block_snapshot() {
        use frame_support::traits::Currency;
        validator_onboarding::tests::ext().execute_with(|| {
            for i in 80..150 {
                let who = AccountId::new([i; 32]);
                let _ = Balances::make_free_balance_be(&who, 3_000 * UNIT);
                assert_ok!(Staking::bond(
                    RuntimeOrigin::signed(who.clone()),
                    2_000 * UNIT,
                    pallet_staking::RewardDestination::Staked
                ));
                assert_ok!(Staking::validate(
                    RuntimeOrigin::signed(who),
                    Default::default()
                ));
            }
            assert!(pallet_staking::Validators::<Runtime>::count() > TargetSnapshotPerBlock::get());
            start_and_snapshot();
            assert_eq!(
                multi_block::PagedTargetSnapshot::<Runtime>::get(
                    multi_block::Round::<Runtime>::get(),
                    0
                )
                .unwrap()
                .len(),
                2
            );
            assert_eq!(MultiBlockElection::elect(0).unwrap().len(), 2);
        });
    }

    #[test]
    fn removal_updates_snapshot_and_unsigned_winner_count() {
        validator_onboarding::tests::ext().execute_with(|| {
            let removed = Validators::<Runtime>::get()[0].clone();
            start_and_snapshot();
            assert!(multi_block::PagedTargetSnapshot::<Runtime>::get(
                multi_block::Round::<Runtime>::get(),
                0
            )
            .unwrap()
            .contains(&removed));
            assert_eq!(MultiBlockElection::elect(0).unwrap().len(), 2);
            let council =
                pallet_collective::RawOrigin::<AccountId, pallet_collective::Instance1>::Members(
                    1, 1,
                )
                .into();
            assert_ok!(crate::ValidatorAdmission::remove(council, removed.clone()));
            assert_eq!(pallet_staking::ValidatorCount::<Runtime>::get(), 2);
            start_and_snapshot();
            assert!(!multi_block::PagedTargetSnapshot::<Runtime>::get(
                multi_block::Round::<Runtime>::get(),
                0
            )
            .unwrap()
            .contains(&removed));
            assert_eq!(
                multi_block::DesiredTargets::<Runtime>::get(multi_block::Round::<Runtime>::get()),
                Some(1)
            );
            let solution = miner::OffchainWorkerMiner::<Runtime>::mine_solution(1, true).unwrap();
            assert_ok!(MultiBlockElectionUnsigned::submit_unsigned(
                frame_system::RawOrigin::Authorized.into(),
                alloc::boxed::Box::new(solution)
            ));
            assert!(MultiBlockElectionVerifier::get_queued_solution_page(0).is_some());
            poll(); // the first unsigned block must elapse before classic staking exports
            let result = AdmissionMultiBlockElection::elect(0).unwrap();
            assert_eq!(result.len(), 1);
            assert!(result.iter().all(|(who, _)| *who != removed));
        });
    }

    #[test]
    fn missing_solution_uses_onchain_fallback() {
        validator_onboarding::tests::ext().execute_with(|| {
            let expected = onchain::OnChainExecution::<OnChainConfig>::elect(0).unwrap();
            start_and_snapshot();
            for _ in 0..UnsignedPhase::get() {
                poll();
            }
            assert!(MultiBlockElectionVerifier::get_queued_solution_page(0).is_none());
            assert_eq!(
                multi_block::CurrentPhase::<Runtime>::get(),
                multi_block::Phase::Done
            );
            assert!(!expected.is_empty());
            assert_eq!(MultiBlockElection::elect(0).unwrap(), expected);
        });
    }
    #[test]
    fn signed_phase_disabled_and_reward_source_non_minting() {
        // Pin disabled submission/validation phases, zero submission capacity,
        // reward and fee-refund amounts, and the initially empty non-minting
        // source. This does not exercise the Slash handler.
        use frame_support::traits::Get;
        assert_eq!(SignedPhase::get(), 0);
        assert_eq!(SignedValidationPhase::get(), 0);
        assert_eq!(
            <<Runtime as multi_block::signed::Config>::MaxSubmissions as Get<u32>>::get(),
            0
        );
        assert_eq!(
            <<Runtime as multi_block::signed::Config>::RewardBase as Get<Balance>>::get(),
            0
        );
        assert_eq!(
            <<Runtime as multi_block::signed::Config>::MaxFeeRefund as Get<Balance>>::get(),
            0
        );
        let pot = <<Runtime as multi_block::signed::Config>::RewardSource as
            multi_block::signed::RewardSource<AccountId, Balance>>::account()
            .expect("None would mint rewards");
        assert_eq!(pot, SignedRewardPotId::get().into_account_truncating());
        validator_onboarding::tests::ext().execute_with(|| {
            assert_eq!(Balances::free_balance(pot), 0);
        });
    }

    #[test]
    fn empty_signed_reward_pot_does_not_mint_an_unpaid_reward() {
        validator_onboarding::tests::ext().execute_with(|| {
            let who = AccountId::new([99; 32]);
            // The SDK entry's fields are private. Decode its SCALE layout to
            // simulate a positive deferred reward without enabling the phase.
            let entry = multi_block::signed::UnpaidReward::<Runtime>::decode(
                &mut (0u32, who.clone(), UNIT).encode().as_slice(),
            )
            .unwrap();
            multi_block::signed::UnpaidRewards::<Runtime>::mutate(|unpaid| {
                unpaid.try_push(entry).unwrap();
            });
            let issuance = Balances::total_issuance();
            assert_noop!(
                MultiBlockElectionSigned::claim_unpaid_reward(RuntimeOrigin::signed(who), 0),
                multi_block::signed::Error::<Runtime>::PotStillDepleted
            );
            assert_eq!(Balances::total_issuance(), issuance);
            assert_eq!(
                multi_block::signed::UnpaidRewards::<Runtime>::get().len(),
                1
            );
        });
    }

    #[test]
    fn scheduler_integrity_test() {
        ElectionScheduler::integrity_test();
        assert_eq!(PlanningSession::get(), 3);
        assert_eq!(validator_onboarding::SessionsPerEra::get() - 1, 5);
        assert_eq!(
            EpochDuration::get(),
            crate::network_params::EPOCH_DURATION_SLOTS
        );
        let round = Pages::get()
            + 1
            + SignedPhase::get()
            + SignedValidationPhase::get()
            + UnsignedPhase::get();
        assert_eq!(round, 302);
        assert!(u64::from(round + MinimumElectionSlack::get()) <= 2 * EpochDuration::get());
    }

    #[test]
    #[should_panic(expected = "election phases do not leave the required planning slack")]
    fn scheduler_integrity_rejects_an_overlong_round() {
        ElectionScheduler::assert_planning_window((2 * EpochDuration::get()) as u32);
    }

    #[cfg(not(feature = "runtime-benchmarks"))]
    mod scheduling {
        use super::*;
        use pallet_staking::{CurrentEra, ForceEra, Forcing};

        fn rotate_at(block: BlockNumber) {
            System::set_block_number(block);
            pallet_babe::CurrentSlot::<Runtime>::put(sp_consensus_babe::Slot::from(u64::from(
                block,
            )));
            pallet_babe::Initialized::<Runtime>::put(None::<sp_consensus_babe::digests::PreDigest>);
            crate::Session::rotate_session();
            <crate::Grandpa as Hooks<BlockNumber>>::on_finalize(block);
        }

        fn next_session() {
            let target =
                (pallet_session::CurrentIndex::<Runtime>::get() + 1) * EpochDuration::get() as u32;
            while System::current_block_number() < target - 1 {
                poll();
            }
            rotate_at(target);
        }

        fn finish_round() {
            for _ in 0..Pages::get() + 1 + UnsignedPhase::get() {
                poll();
            }
            assert_eq!(
                multi_block::CurrentPhase::<Runtime>::get(),
                multi_block::Phase::Done
            );
        }

        fn vv_next_session_with_rewards() {
            let index = pallet_session::CurrentIndex::<Runtime>::get() + 1;
            let block = index * EpochDuration::get() as u32;
            System::set_block_number(block);
            pallet_babe::CurrentSlot::<Runtime>::put(sp_consensus_babe::Slot::from(u64::from(
                block,
            )));
            pallet_babe::Initialized::<Runtime>::put(None::<sp_consensus_babe::digests::PreDigest>);
            crate::Timestamp::set_timestamp(1 + u64::from(block) * 6_000);
            crate::Session::rotate_session();
            <crate::Grandpa as Hooks<BlockNumber>>::on_finalize(block);
            <Staking as Hooks<BlockNumber>>::on_finalize(block);
            for _ in 0..3 {
                poll();
            }
        }

        fn commission_snapshot_rewards_protected(mode: u8) {
            use frame_support::traits::Currency;
            use pallet_staking::{ActiveEra, CurrentEra, ErasStakersPaged, ErasValidatorPrefs};

            validator_onboarding::tests::ext().execute_with(|| {
                let validator = Validators::<Runtime>::get()[0].clone();
                let nominator = AccountId::new([174; 32]);
                let _ = Balances::make_free_balance_be(&nominator, 10_001 * crate::UNIT);
                assert_ok!(Staking::bond(
                    RuntimeOrigin::signed(nominator.clone()),
                    10_000 * crate::UNIT,
                    pallet_staking::RewardDestination::Stash,
                ));
                assert_ok!(Staking::nominate(
                    RuntimeOrigin::signed(nominator.clone()),
                    vec![crate::Address::Id(validator.clone())],
                ));
                assert_ok!(Staking::set_payee(
                    RuntimeOrigin::signed(validator.clone()),
                    pallet_staking::RewardDestination::Stash,
                ));
                assert_ok!(Staking::validate(
                    RuntimeOrigin::signed(validator.clone()),
                    pallet_staking::ValidatorPrefs {
                        commission: Perbill::zero(),
                        blocked: false,
                    },
                ));

                crate::Timestamp::set_timestamp(1);
                <Staking as Hooks<BlockNumber>>::on_finalize(System::current_block_number());

                for _ in 0..9 {
                    vv_next_session_with_rewards();
                }
                assert_eq!(CurrentEra::<Runtime>::get(), Some(1));
                finish_round();
                let round = multi_block::Round::<Runtime>::get();
                let voters = multi_block::PagedVoterSnapshot::<Runtime>::get(round, 0).unwrap();
                assert!(voters
                    .iter()
                    .any(|(who, stake, _)| who == &nominator
                        && *stake == Staking::weight_of(&nominator)));

                // Even a signed chill after the snapshot cannot remove this stake
                // from the already queued era-2 election.
                assert_ok!(Staking::chill(RuntimeOrigin::signed(nominator.clone())));
                let high_prefs = pallet_staking::ValidatorPrefs {
                    commission: Perbill::from_percent(100),
                    blocked: false,
                };
                if mode == 0 {
                    assert_noop!(
                        Staking::validate(RuntimeOrigin::signed(validator.clone()), high_prefs),
                        pallet_staking::Error::<Runtime>::CommissionChangeDuringElection,
                    );
                } else {
                    let exit = if mode == 1 {
                        RuntimeCall::Staking(pallet_staking::Call::chill {})
                    } else {
                        let other = Validators::<Runtime>::get()[1].clone();
                        RuntimeCall::Staking(pallet_staking::Call::nominate {
                            targets: vec![crate::Address::Id(other)],
                        })
                    };
                    assert_noop!(
                        crate::Utility::batch_all(
                            RuntimeOrigin::signed(validator.clone()),
                            vec![
                                exit.into(),
                                RuntimeCall::Staking(pallet_staking::Call::validate {
                                    prefs: high_prefs
                                })
                                .into()
                            ],
                        )
                        .map_err(|error| error.error),
                        pallet_staking::Error::<Runtime>::CommissionChangeDuringElection,
                    );
                }
                assert_eq!(CurrentEra::<Runtime>::get(), Some(1));
                vv_next_session_with_rewards();
                vv_next_session_with_rewards();
                assert_eq!(CurrentEra::<Runtime>::get(), Some(2));
                assert_eq!(
                    ErasValidatorPrefs::<Runtime>::get(2, &validator).commission,
                    Perbill::zero()
                );
                let exposure = ErasStakersPaged::<Runtime>::get((2, &validator, 0)).unwrap();
                assert!(exposure
                    .others
                    .iter()
                    .any(|other| other.who == nominator && other.value == 10_000 * crate::UNIT));

                vv_next_session_with_rewards();
                assert_eq!(ActiveEra::<Runtime>::get().unwrap().index, 2);
                <Staking as pallet_authorship::EventHandler<AccountId, BlockNumber>>::note_author(
                    validator.clone(),
                );
                let nominator_before = Balances::free_balance(&nominator);
                let validator_before = Balances::free_balance(&validator);
                for _ in 0..6 {
                    vv_next_session_with_rewards();
                }
                let budget = pallet_staking::ErasValidatorReward::<Runtime>::get(2).unwrap();
                assert!(budget > 0);
                assert_ok!(Staking::payout_stakers(
                    RuntimeOrigin::signed(nominator.clone()),
                    validator.clone(),
                    2,
                ));
                let nominator_paid = Balances::free_balance(&nominator) - nominator_before;
                let validator_paid = Balances::free_balance(&validator) - validator_before;
                assert!(
                    nominator_paid > 0,
                    "snapshot commission must protect the nominator"
                );
                assert!(validator_paid < budget);
            });
        }

        #[test]
        fn high_commission_before_snapshot_has_no_nominator() {
            use pallet_staking::{CurrentEra, ErasStakersPaged, ErasValidatorPrefs};

            validator_onboarding::tests::ext().execute_with(|| {
                let validator = Validators::<Runtime>::get()[0].clone();
                assert_ok!(Staking::validate(
                    RuntimeOrigin::signed(validator.clone()),
                    pallet_staking::ValidatorPrefs {
                        commission: Perbill::from_percent(100),
                        blocked: false,
                    },
                ));
                for _ in 0..9 {
                    next_session();
                }
                finish_round();
                next_session();
                next_session();
                assert_eq!(CurrentEra::<Runtime>::get(), Some(2));
                assert_eq!(
                    ErasValidatorPrefs::<Runtime>::get(2, &validator).commission,
                    Perbill::from_percent(100)
                );
                let overview =
                    pallet_staking::ErasStakersOverview::<Runtime>::get(2, &validator).unwrap();
                assert_eq!(overview.total, overview.own);
                let others = ErasStakersPaged::<Runtime>::get((2, &validator, 0))
                    .map(|page| page.others)
                    .unwrap_or_default();
                assert!(others.is_empty());
            });
        }

        #[test]
        fn audit_commission_snapshot_rejects_direct_raise_and_preserves_rewards() {
            commission_snapshot_rewards_protected(0);
        }

        #[test]
        fn audit_commission_snapshot_rejects_chill_batch_and_preserves_rewards() {
            commission_snapshot_rewards_protected(1);
        }

        #[test]
        fn audit_commission_snapshot_rejects_nominate_batch_and_preserves_rewards() {
            commission_snapshot_rewards_protected(2);
        }

        #[test]
        fn starts_at_session_three_and_elects_on_entry_to_five() {
            validator_onboarding::tests::ext().execute_with(|| {
                // Genesis and sessions 1/2 do not start an MBE round.
                assert!(MultiBlockElection::status().is_err());
                for _ in 0..2 {
                    next_session();
                    assert!(MultiBlockElection::status().is_err());
                }
                next_session();
                assert_eq!(pallet_session::CurrentIndex::<Runtime>::get(), 3);
                assert_eq!(
                    multi_block::CurrentPhase::<Runtime>::get(),
                    multi_block::Phase::Snapshot(1)
                );
                finish_round();
                let deadline = 5 * EpochDuration::get() as u32;
                assert!(deadline - System::current_block_number() >= MinimumElectionSlack::get());
                next_session();
                assert_eq!(CurrentEra::<Runtime>::get(), Some(0));
                next_session();
                assert_eq!(pallet_session::CurrentIndex::<Runtime>::get(), 5);
                assert_eq!(CurrentEra::<Runtime>::get(), Some(1));
                assert!(MultiBlockElection::status().is_err());
                // Era 1 begins in session 6, so its planning offset 3 is session 9.
                for _ in 0..3 {
                    next_session();
                }
                assert!(MultiBlockElection::status().is_err());
                next_session();
                assert_eq!(pallet_session::CurrentIndex::<Runtime>::get(), 9);
                assert!(MultiBlockElection::status().is_ok());
            });
        }

        #[test]
        fn failed_export_restarts_and_recovers_on_a_later_session() {
            validator_onboarding::tests::ext().execute_with(|| {
                for _ in 0..3 {
                    next_session();
                }
                finish_round();
                // Simulate a missing snapshot page: no solution can be queued,
                // and the on-chain fallback must fail this particular round.
                multi_block::PagedVoterSnapshot::<Runtime>::remove(
                    multi_block::Round::<Runtime>::get(),
                    0,
                );
                next_session();
                next_session();
                assert_eq!(CurrentEra::<Runtime>::get(), Some(0));
                assert_eq!(multi_block::Round::<Runtime>::get(), 1);
                assert_eq!(
                    multi_block::CurrentPhase::<Runtime>::get(),
                    multi_block::Phase::Snapshot(1)
                );
                next_session();
                assert_eq!(CurrentEra::<Runtime>::get(), Some(1));
                assert_eq!(Validators::<Runtime>::get().len(), 2);
            });
        }

        #[test]
        fn missing_initial_era_can_recover() {
            validator_onboarding::tests::ext().execute_with(|| {
                CurrentEra::<Runtime>::kill();
                for _ in 0..3 {
                    next_session();
                }
                assert_eq!(CurrentEra::<Runtime>::get(), None);
                assert!(MultiBlockElection::status().is_ok());
                next_session();
                assert_eq!(CurrentEra::<Runtime>::get(), Some(0));
            });
        }

        #[test]
        fn force_new_mid_era_starts_then_elects() {
            validator_onboarding::tests::ext().execute_with(|| {
                next_session();
                assert_ok!(Staking::force_new_era(RuntimeOrigin::root()));
                next_session();
                assert_eq!(CurrentEra::<Runtime>::get(), Some(0));
                assert!(MultiBlockElection::status().is_ok());
                assert_eq!(ForceEra::<Runtime>::get(), Forcing::ForceNew);
                next_session();
                assert_eq!(CurrentEra::<Runtime>::get(), Some(1));
                assert_eq!(ForceEra::<Runtime>::get(), Forcing::NotForcing);
            });
        }

        #[test]
        fn force_none_defers_planning_and_resuming_recovers() {
            validator_onboarding::tests::ext().execute_with(|| {
                assert_ok!(Staking::force_no_eras(RuntimeOrigin::root()));
                for _ in 0..7 {
                    next_session();
                }
                assert!(MultiBlockElection::status().is_err());
                assert_eq!(CurrentEra::<Runtime>::get(), Some(0));
                ForceEra::<Runtime>::put(Forcing::NotForcing);
                next_session();
                assert!(MultiBlockElection::status().is_ok());
                next_session();
                assert_eq!(CurrentEra::<Runtime>::get(), Some(1));
            });
        }

        #[test]
        fn force_none_discards_completed_round_before_resuming_after_removal() {
            // Both stale queued solutions and fallback snapshots must be cleared.
            for queue_solution in [false, true] {
                validator_onboarding::tests::ext().execute_with(|| {
                    let removed = Validators::<Runtime>::get()[0].clone();
                    for _ in 0..3 {
                        next_session();
                    }
                    poll();
                    poll();
                    if queue_solution {
                        let solution =
                            miner::OffchainWorkerMiner::<Runtime>::mine_solution(1, true).unwrap();
                        assert_ok!(MultiBlockElectionUnsigned::submit_unsigned(
                            frame_system::RawOrigin::Authorized.into(),
                            alloc::boxed::Box::new(solution)
                        ));
                    }
                    finish_round();
                    let old_round = multi_block::Round::<Runtime>::get();
                    assert!(
                        multi_block::PagedTargetSnapshot::<Runtime>::get(old_round, 0)
                            .unwrap()
                            .contains(&removed)
                    );
                    assert_eq!(
                        MultiBlockElectionVerifier::get_queued_solution_page(0).is_some(),
                        queue_solution,
                    );
                    assert_ok!(Staking::force_no_eras(RuntimeOrigin::root()));
                    for _ in 0..3 {
                        next_session();
                    }
                    assert!(MultiBlockElection::status().is_err());
                    assert_eq!(multi_block::Round::<Runtime>::get(), old_round + 1);
                    assert!(
                        multi_block::PagedTargetSnapshot::<Runtime>::get(old_round, 0).is_none()
                    );
                    assert!(
                        multi_block::PagedVoterSnapshot::<Runtime>::get(old_round, 0).is_none()
                    );
                    assert!(MultiBlockElectionVerifier::get_queued_solution_page(0).is_none());
                    let council = pallet_collective::RawOrigin::<
                        AccountId,
                        pallet_collective::Instance1,
                    >::Members(1, 1)
                    .into();
                    assert_ok!(crate::ValidatorAdmission::remove(council, removed.clone()));
                    next_session();
                    assert!(MultiBlockElection::status().is_err());
                    assert_eq!(CurrentEra::<Runtime>::get(), Some(0));
                    ForceEra::<Runtime>::put(Forcing::NotForcing);
                    next_session();
                    assert!(MultiBlockElection::status().is_ok());
                    finish_round();
                    assert!(!multi_block::PagedTargetSnapshot::<Runtime>::get(
                        multi_block::Round::<Runtime>::get(),
                        0,
                    )
                    .unwrap()
                    .contains(&removed));
                    next_session();
                    assert_eq!(CurrentEra::<Runtime>::get(), Some(1));
                    next_session(); // Activate the newly planned validator set.
                    let elected = Validators::<Runtime>::get();
                    assert_eq!(elected.len(), 1);
                    assert!(!elected.contains(&removed));
                });
            }
        }

        fn foundation_ejection(removed: AccountId, force_new: bool) {
            let mut calls = vec![RuntimeCall::ValidatorAdmission(
                pallet_validator_admission::Call::remove { who: removed },
            )];
            if force_new {
                calls.push(RuntimeCall::ValidatorAdmission(
                    pallet_validator_admission::Call::dispatch_as_root {
                        call: alloc::boxed::Box::new(RuntimeCall::Staking(
                            pallet_staking::Call::force_new_era {},
                        )),
                    },
                ));
            }
            let call = RuntimeCall::Utility(pallet_utility::Call::batch_all {
                calls: calls.into_iter().map(Into::into).collect(),
            });
            let member = pallet_collective::Members::<Runtime, pallet_collective::Instance1>::get()
                [0]
            .clone();
            let len = call.encoded_size() as u32;
            assert_ok!(crate::Foundation::propose(
                RuntimeOrigin::signed(member),
                1,
                alloc::boxed::Box::new(call.into()),
                len,
            ));
            System::assert_has_event(pallet_utility::Event::BatchCompleted.into());
        }

        fn queue_solution() {
            let solution = miner::OffchainWorkerMiner::<Runtime>::mine_solution(1, true).unwrap();
            assert_ok!(MultiBlockElectionUnsigned::submit_unsigned(
                frame_system::RawOrigin::Authorized.into(),
                alloc::boxed::Box::new(solution),
            ));
            assert!(MultiBlockElectionVerifier::get_queued_solution_page(0).is_some());
        }

        // before_queue exercises a snapshot invalidated before its mined solution
        // can be submitted; queued and fallback exercise removal just before export.
        fn admission_revocation_case(before_queue: bool, queued: bool, force_new: bool) {
            validator_onboarding::tests::ext().execute_with(|| {
                let removed = Validators::<Runtime>::get()[0].clone();
                // Everything that survives the removal in the current set; the
                // era-1 exposure check below compares against this exactly.
                let expected: alloc::collections::BTreeSet<_> = Validators::<Runtime>::get()
                    .into_iter()
                    .filter(|validator| *validator != removed)
                    .collect();
                for _ in 0..3 {
                    next_session();
                }
                poll();
                poll();
                let old_round = multi_block::Round::<Runtime>::get();
                let stale_solution =
                    miner::OffchainWorkerMiner::<Runtime>::mine_solution(1, true).unwrap();
                if queued {
                    queue_solution();
                }
                if !before_queue {
                    next_session(); // completed round, one session before the deadline
                }
                assert!(
                    multi_block::PagedTargetSnapshot::<Runtime>::get(old_round, 0)
                        .unwrap()
                        .contains(&removed)
                );
                foundation_ejection(removed.clone(), force_new);
                assert!(!pallet_validator_admission::Approved::<Runtime>::get().contains(&removed));
                assert_eq!(multi_block::Round::<Runtime>::get(), old_round + 1);
                assert!(multi_block::PagedTargetSnapshot::<Runtime>::get(old_round, 0).is_none());
                assert!(multi_block::PagedVoterSnapshot::<Runtime>::get(old_round, 0).is_none());
                assert!(MultiBlockElectionVerifier::get_queued_solution_page(0).is_none());
                assert_eq!(
                    multi_block::CurrentPhase::<Runtime>::get(),
                    multi_block::Phase::Snapshot(1)
                );
                assert_eq!(CurrentEra::<Runtime>::get(), Some(0));
                assert_eq!(
                    ForceEra::<Runtime>::get(),
                    if force_new {
                        Forcing::ForceNew
                    } else {
                        Forcing::NotForcing
                    }
                );
                poll();
                poll();
                // Even after unsigned reopens, an old-round submission is invalid.
                let stale_call = multi_block::unsigned::Call::<Runtime>::submit_unsigned {
                    paged_solution: alloc::boxed::Box::new(stale_solution),
                };
                assert!(authorize_in_block(&stale_call).is_err());
                if queued || before_queue {
                    queue_solution();
                }
                finish_round();
                assert!(
                    !multi_block::PagedTargetSnapshot::<Runtime>::get(old_round + 1, 0)
                        .unwrap()
                        .contains(&removed)
                );
                // The restarted 302-block round fits before the next normal
                // session, even on testnet's shorter planning window.
                let next_rotation = (pallet_session::CurrentIndex::<Runtime>::get() + 1)
                    * EpochDuration::get() as u32;
                assert!(System::current_block_number() < next_rotation);
                while CurrentEra::<Runtime>::get() == Some(0)
                    && pallet_session::CurrentIndex::<Runtime>::get() < 5
                {
                    next_session();
                }
                assert_eq!(CurrentEra::<Runtime>::get(), Some(1));
                assert_eq!(ForceEra::<Runtime>::get(), Forcing::NotForcing);
                let exposed: alloc::collections::BTreeSet<_> =
                    pallet_staking::ErasStakersOverview::<Runtime>::iter_prefix(1)
                        .map(|(who, _)| who)
                        .collect();
                assert_eq!(
                    exposed, expected,
                    "era 1 must expose exactly the validators that survived removal"
                );
                assert!(!exposed.contains(&removed));
                next_session(); // activate the new era, not an already planned old session
                let elected = Validators::<Runtime>::get();
                assert_eq!(elected.len(), 1);
                assert!(!elected.contains(&removed));
            });
        }

        #[test]
        fn admission_revocation_before_queuing_restarts_and_elects() {
            for force_new in [false, true] {
                admission_revocation_case(true, false, force_new);
            }
        }

        #[test]
        fn admission_revocation_after_queuing_restarts_and_elects() {
            for force_new in [false, true] {
                admission_revocation_case(false, true, force_new);
            }
        }

        #[test]
        fn admission_revocation_before_fallback_restarts_and_elects() {
            for force_new in [false, true] {
                admission_revocation_case(false, false, force_new);
            }
        }

        #[test]
        fn admission_revocation_export_defense_rejects_whole_result_and_recovers() {
            for queued in [false, true] {
                for force_new in [false, true] {
                    validator_onboarding::tests::ext().execute_with(|| {
                        let removed = Validators::<Runtime>::get()[0].clone();
                        for _ in 0..3 {
                            next_session();
                        }
                        poll();
                        poll();
                        if queued {
                            queue_solution();
                        }
                        next_session();
                        // Bypass the source hook to independently exercise the
                        // application-boundary defense against a stale round.
                        pallet_validator_admission::Approved::<Runtime>::mutate(|approved| {
                            assert!(approved.remove(&removed));
                        });
                        if force_new {
                            assert_ok!(Staking::force_new_era(RuntimeOrigin::root()));
                        }
                        assert!(matches!(
                            AdmissionMultiBlockElection::elect(0),
                            Err(multi_block::ElectionError::Other(
                                "election winner no longer admitted"
                            ))
                        ));
                        assert_eq!(CurrentEra::<Runtime>::get(), Some(0));
                        assert_eq!(
                            multi_block::CurrentPhase::<Runtime>::get(),
                            multi_block::Phase::Snapshot(1)
                        );
                        assert!(MultiBlockElectionVerifier::get_queued_solution_page(0).is_none());
                        finish_round();
                        next_session();
                        assert_eq!(CurrentEra::<Runtime>::get(), Some(1));
                        next_session();
                        let elected = Validators::<Runtime>::get();
                        assert_eq!(elected.len(), 1);
                        assert!(!elected.contains(&removed));
                    });
                }
            }
        }

        #[test]
        fn admission_revocation_at_deadline_defers_unready_round_then_recovers() {
            for force_new in [false, true] {
                validator_onboarding::tests::ext().execute_with(|| {
                    let removed = Validators::<Runtime>::get()[0].clone();
                    for _ in 0..3 {
                        next_session();
                    }
                    poll();
                    poll();
                    queue_solution();
                    let deadline = 5 * EpochDuration::get() as u32;
                    next_session();
                    while System::current_block_number() < deadline - 1 {
                        poll();
                    }
                    let old_round = multi_block::Round::<Runtime>::get();
                    foundation_ejection(removed.clone(), force_new);
                    // The invalidation hook must do this on its own, before the
                    // next session: otherwise only the export defence rescues
                    // planning and a regression in the hook would go unnoticed.
                    assert!(
                        !pallet_validator_admission::Approved::<Runtime>::get().contains(&removed)
                    );
                    assert_eq!(multi_block::Round::<Runtime>::get(), old_round + 1);
                    assert!(
                        multi_block::PagedTargetSnapshot::<Runtime>::get(old_round, 0).is_none()
                    );
                    assert!(
                        multi_block::PagedVoterSnapshot::<Runtime>::get(old_round, 0).is_none()
                    );
                    assert!(MultiBlockElectionVerifier::get_queued_solution_page(0).is_none());
                    assert_eq!(
                        multi_block::CurrentPhase::<Runtime>::get(),
                        multi_block::Phase::Snapshot(1)
                    );
                    next_session(); // no time to take a fresh snapshot yet
                    assert_eq!(CurrentEra::<Runtime>::get(), Some(0));
                    assert_eq!(
                        ForceEra::<Runtime>::get(),
                        if force_new {
                            Forcing::ForceNew
                        } else {
                            Forcing::NotForcing
                        }
                    );
                    assert_eq!(
                        multi_block::CurrentPhase::<Runtime>::get(),
                        multi_block::Phase::Snapshot(1)
                    );
                    assert!(
                        pallet_staking::ErasStakersOverview::<Runtime>::iter_prefix(1)
                            .next()
                            .is_none()
                    );
                    finish_round();
                    next_session(); // fresh fallback succeeds at the next planning attempt
                    assert_eq!(CurrentEra::<Runtime>::get(), Some(1));
                    assert_eq!(ForceEra::<Runtime>::get(), Forcing::NotForcing);
                    next_session();
                    let elected = Validators::<Runtime>::get();
                    assert_eq!(elected.len(), 1);
                    assert!(!elected.contains(&removed));
                });
            }
        }

        #[test]
        fn admission_revocation_while_paused_clears_round_and_resumes_cleanly() {
            validator_onboarding::tests::ext().execute_with(|| {
                let removed = Validators::<Runtime>::get()[0].clone();
                for _ in 0..3 {
                    next_session();
                }
                poll();
                poll();
                queue_solution();
                let old_round = multi_block::Round::<Runtime>::get();
                assert_ok!(Staking::force_no_eras(RuntimeOrigin::root()));
                // Remove before the scheduler has observed ForceNone.
                foundation_ejection(removed.clone(), false);
                assert!(MultiBlockElection::status().is_err());
                assert_eq!(multi_block::Round::<Runtime>::get(), old_round + 1);
                assert!(multi_block::PagedTargetSnapshot::<Runtime>::get(old_round, 0).is_none());
                assert!(MultiBlockElectionVerifier::get_queued_solution_page(0).is_none());
                assert_ok!(Staking::force_new_era(RuntimeOrigin::root()));
                next_session();
                assert_eq!(CurrentEra::<Runtime>::get(), Some(0));
                finish_round();
                next_session();
                assert_eq!(CurrentEra::<Runtime>::get(), Some(1));
                next_session();
                let elected = Validators::<Runtime>::get();
                assert_eq!(elected.len(), 1);
                assert!(!elected.contains(&removed));
            });
        }

        #[test]
        fn unchanged_admission_elects_queued_and_fallback_normally() {
            for queued in [false, true] {
                validator_onboarding::tests::ext().execute_with(|| {
                    let mut initial = Validators::<Runtime>::get();
                    initial.sort();
                    for _ in 0..3 {
                        next_session();
                    }
                    poll();
                    poll();
                    if queued {
                        queue_solution();
                    }
                    finish_round();
                    next_session();
                    next_session();
                    assert_eq!(CurrentEra::<Runtime>::get(), Some(1));
                    next_session();
                    let mut elected = Validators::<Runtime>::get();
                    elected.sort();
                    assert_eq!(elected, initial);
                });
            }
        }

        #[test]
        fn consecutive_rotations_do_not_consume_an_unready_round() {
            validator_onboarding::tests::ext().execute_with(|| {
                assert_ok!(Staking::force_new_era_always(RuntimeOrigin::root()));
                for block in 2..5 {
                    rotate_at(block);
                    assert_eq!(CurrentEra::<Runtime>::get(), Some(0));
                    assert_eq!(multi_block::Round::<Runtime>::get(), 0);
                    let mut meter = WeightMeter::with_limit(RuntimeBlockWeights::get().max_block);
                    <MultiBlockElection as Hooks<BlockNumber>>::on_poll(block, &mut meter);
                }
                // Three blocks after start, the round can be safely consumed.
                rotate_at(5);
                assert_eq!(CurrentEra::<Runtime>::get(), Some(1));
                assert_eq!(multi_block::Round::<Runtime>::get(), 1);
                assert!(MultiBlockElection::status().is_ok()); // ForceAlways plans the next round
            });
        }
    }

    #[test]
    fn executive_restarts_zero_weight_target_before_voter_snapshot() {
        validator_onboarding::tests::ext().execute_with(|| {
            let victim = Validators::<Runtime>::get()[1].clone();
            // As in `zero_weight_guard_only_restarts_a_collected_target_page_once`: with a zero
            // minimum, QUI-2811's hold lets the snapshotted bond go.
            pallet_staking::MinValidatorBond::<Runtime>::put(0);
            assert_ok!(MultiBlockElection::start());
            poll();
            let old_round = multi_block::Round::<Runtime>::get();
            assert_eq!(
                multi_block::CurrentPhase::<Runtime>::get(),
                multi_block::Phase::Snapshot(0)
            );
            assert_eq!(
                multi_block::DesiredTargets::<Runtime>::get(old_round),
                Some(2)
            );
            assert_ok!(Staking::chill(RuntimeOrigin::signed(victim.clone())));
            assert_ok!(Staking::unbond(
                RuntimeOrigin::signed(victim.clone()),
                Balance::MAX
            ));
            assert_eq!(Staking::weight_of(&victim), 0);
            System::set_block_number(System::block_number() + 1);
            // Exercise the real engine order: the guard must run before MBE
            // tries to snapshot voters, then on_poll creates the fresh targets.
            crate::Executive::inherents_applied();
            let round = multi_block::Round::<Runtime>::get();
            assert_eq!(round, old_round + 1);
            assert!(multi_block::PagedTargetSnapshot::<Runtime>::get(old_round, 0).is_none());
            assert!(multi_block::PagedVoterSnapshot::<Runtime>::get(old_round, 0).is_none());
            assert_eq!(multi_block::DesiredTargets::<Runtime>::get(round), Some(1));
            assert!(!multi_block::PagedTargetSnapshot::<Runtime>::get(round, 0)
                .unwrap()
                .contains(&victim));
            RestartZeroWeightSnapshot::post_inherents();
            RestartZeroWeightSnapshot::post_inherents();
            assert_eq!(
                multi_block::Round::<Runtime>::get(),
                round,
                "no restart loop"
            );
            poll();
            let voters = multi_block::PagedVoterSnapshot::<Runtime>::get(round, 0).unwrap();
            assert_eq!(
                voters.len() as u32,
                multi_block::DesiredTargets::<Runtime>::get(round).unwrap()
            );
            assert!(voters
                .iter()
                .all(|(who, weight, _)| who != &victim && *weight > 0));
            let solution = miner::OffchainWorkerMiner::<Runtime>::mine_solution(1, true).unwrap();
            assert_ok!(MultiBlockElectionUnsigned::submit_unsigned(
                frame_system::RawOrigin::Authorized.into(),
                alloc::boxed::Box::new(solution)
            ));
            poll();
            assert_eq!(AdmissionMultiBlockElection::elect(0).unwrap().len(), 1);
        });
    }

    // ---- QUI-2811 (GregoAI 011), through the real provider wrapper and its pinned fork ----

    /// Starts a round and collects its target page (claude_reviewer's probe011 set-up).
    /// Used only by the hold tests, which need the real provider.
    #[cfg(not(feature = "runtime-benchmarks"))]
    fn target_page_collected(victim: &AccountId) -> u32 {
        assert_ok!(MultiBlockElection::start());
        poll();
        let round = multi_block::Round::<Runtime>::get();
        assert!(multi_block::PagedTargetSnapshot::<Runtime>::get(round, 0)
            .unwrap()
            .contains(victim));
        assert!(multi_block::PagedVoterSnapshot::<Runtime>::get(round, 0).is_none());
        round
    }

    /// GregoAI 011, first row: an approved validator chills and unbonds all but the existential
    /// deposit between the two snapshots. The unbond is refused, and the voter page records the
    /// full bond.
    // Benchmark builds give staking the on-chain provider, which has no election to hold for.
    #[cfg(not(feature = "runtime-benchmarks"))]
    #[test]
    fn a_snapshotted_target_cannot_unbond_to_the_existential_deposit() {
        validator_onboarding::tests::ext().execute_with(|| {
            let victim = Validators::<Runtime>::get()[1].clone();
            // Some bond above the minimum, so the minimum itself can be shown to be allowed.
            assert_ok!(Staking::bond_extra(
                RuntimeOrigin::signed(victim.clone()),
                100 * crate::UNIT
            ));
            let full = Staking::weight_of(&victim);
            let round = target_page_collected(&victim);
            assert_ok!(Staking::chill(RuntimeOrigin::signed(victim.clone())));
            let active = pallet_staking::Ledger::<Runtime>::get(&victim)
                .unwrap()
                .active;
            assert_noop!(
                Staking::unbond(
                    RuntimeOrigin::signed(victim.clone()),
                    active - crate::EXISTENTIAL_DEPOSIT
                ),
                pallet_staking::Error::<Runtime>::BondLockedForElection
            );
            // Asked after the refusal, so a missing forward fails at the refusal itself.
            assert!(AdmissionMultiBlockElection::is_snapshot_target(&victim));
            // Down to the minimum is allowed.
            let min = pallet_staking::MinValidatorBond::<Runtime>::get();
            assert!(active > min);
            assert_ok!(Staking::unbond(
                RuntimeOrigin::signed(victim.clone()),
                active - min
            ));
            assert_ok!(Staking::rebond(
                RuntimeOrigin::signed(victim.clone()),
                Balance::MAX
            ));
            poll();
            assert_eq!(multi_block::Round::<Runtime>::get(), round);
            let voters = multi_block::PagedVoterSnapshot::<Runtime>::get(round, 0).unwrap();
            let recorded = voters.iter().find(|v| v.0 == victim).unwrap().1;
            assert_eq!(recorded, full);
            // Once the round rotates the stash is free to leave.
            assert_ok!(MultiBlockElection::elect(0));
            assert!(!AdmissionMultiBlockElection::is_snapshot_target(&victim));
            assert_ok!(Staking::unbond(
                RuntimeOrigin::signed(victim.clone()),
                active - crate::EXISTENTIAL_DEPOSIT
            ));
        });
    }

    /// claude_reviewer: the same in one extrinsic, `batch_all(chill, unbond)`. It is refused as a
    /// whole, and the chill is reverted with it.
    // Benchmark builds give staking the on-chain provider, which has no election to hold for.
    #[cfg(not(feature = "runtime-benchmarks"))]
    #[test]
    fn batch_all_chill_and_unbond_is_refused_and_reverts_the_chill() {
        use sp_runtime::traits::Dispatchable;
        validator_onboarding::tests::ext().execute_with(|| {
            let victim = Validators::<Runtime>::get()[1].clone();
            target_page_collected(&victim);
            let active = pallet_staking::Ledger::<Runtime>::get(&victim)
                .unwrap()
                .active;
            let call = RuntimeCall::Utility(pallet_utility::Call::batch_all {
                calls: vec![
                    RuntimeCall::Staking(pallet_staking::Call::chill {}).into(),
                    RuntimeCall::Staking(pallet_staking::Call::unbond {
                        value: active - crate::EXISTENTIAL_DEPOSIT,
                    })
                    .into(),
                ],
            });
            let result = call.dispatch(RuntimeOrigin::signed(victim.clone()));
            assert_eq!(
                result.map_err(|e| e.error),
                Err(pallet_staking::Error::<Runtime>::BondLockedForElection.into())
            );
            assert!(pallet_staking::Validators::<Runtime>::contains_key(&victim));
            assert_eq!(
                pallet_staking::Ledger::<Runtime>::get(&victim)
                    .unwrap()
                    .active,
                active
            );
        });
    }

    /// GregoAI 011, second row (mythos E1): more than `MaxBackersPerWinner` nominators back the
    /// validator, each with more than its own bond. Truncation used to drop its self-vote, so its
    /// exposure's own stake was zero. Now it keeps its full own stake, through the mined solution
    /// (F3's miner trims, F4's verifier, F5) and through the on-chain fallback (F3 alone).
    fn more_backers_than_the_bound_keep_the_self_vote(mined: bool) {
        use frame_support::traits::fungible::Mutate;
        validator_onboarding::tests::ext().execute_with(|| {
            let victim = Validators::<Runtime>::get()[1].clone();
            let own = Staking::slashable_balance_of(&victim);
            let full = Staking::weight_of(&victim);
            let backers = MaxBackersPerWinner::get() + 1;
            for i in 0..backers {
                let who = AccountId::new([200u8.wrapping_add(i as u8); 32]);
                assert_ok!(<crate::Balances as Mutate<_>>::mint_into(
                    &who,
                    own + 100 * crate::UNIT
                ));
                assert_ok!(Staking::bond(
                    RuntimeOrigin::signed(who.clone()),
                    own + crate::UNIT,
                    pallet_staking::RewardDestination::Stash
                ));
                assert_ok!(Staking::nominate(
                    RuntimeOrigin::signed(who.clone()),
                    vec![victim.clone().into()]
                ));
            }
            start_and_snapshot();
            if mined {
                let solution = miner::OffchainWorkerMiner::<Runtime>::mine_solution(1, true)
                    .expect("the miner keeps the self-vote, so the verifier accepts it");
                assert_ok!(MultiBlockElectionUnsigned::submit_unsigned(
                    frame_system::RawOrigin::Authorized.into(),
                    alloc::boxed::Box::new(solution),
                ));
                poll();
                assert!(<MultiBlockElectionVerifier as Verifier>::queued_score().is_some());
            } else {
                // No solution: past the unsigned phase's first block, `elect` falls back.
                poll();
                assert!(<MultiBlockElectionVerifier as Verifier>::queued_score().is_none());
            }
            let supports = AdmissionMultiBlockElection::elect(0).unwrap();
            let (_, support) = supports
                .iter()
                .find(|(who, _)| *who == victim)
                .expect("the validator wins");
            assert_eq!(support.voters.len() as u32, MaxBackersPerWinner::get());
            let kept: Vec<_> = support
                .voters
                .iter()
                .filter(|(who, _)| *who == victim)
                .map(|(_, stake)| *stake)
                .collect();
            assert_eq!(kept, vec![u128::from(full)], "mined: {mined}");
            // The 64 kept nominators each stake more than the validator.
            assert!(support
                .voters
                .iter()
                .filter(|(who, _)| *who != victim)
                .all(|(_, stake)| *stake > u128::from(full)));
        });
    }

    #[test]
    fn more_backers_than_the_bound_keep_the_self_vote_mined() {
        more_backers_than_the_bound_keep_the_self_vote(true);
    }

    #[test]
    fn more_backers_than_the_bound_keep_the_self_vote_on_chain_fallback() {
        more_backers_than_the_bound_keep_the_self_vote(false);
    }

    /// `unbond`'s declared weight carries the hold's check at its worst (QUI-2811).
    #[test]
    fn unbond_weight_carries_the_snapshot_target_check() {
        use codec::MaxEncodedLen;
        use pallet_staking::WeightInfo as _;
        let generated = pallet_staking::weights::SubstrateWeight::<Runtime>::unbond();
        let declared = <Runtime as pallet_staking::Config>::WeightInfo::unbond();
        let page = frame_support::BoundedVec::<AccountId, TargetSnapshotPerBlock>::max_encoded_len()
            as u64;
        // `MinValidatorBond` in staking, then `CurrentPhase`, `Round` and the target page.
        let reads = <Runtime as frame_system::Config>::DbWeight::get().reads(4);
        let min_bond = Balance::max_encoded_len() as u64;
        assert!(declared.ref_time() >= generated.ref_time() + reads.ref_time());
        assert!(declared.proof_size() >= generated.proof_size() + page + min_bond);
        assert_eq!(
            snapshot_target_check_weight(),
            reads.saturating_add(Weight::from_parts(0, page + min_bond + 6 * 64))
        );
        assert_eq!(
            declared,
            generated.saturating_add(snapshot_target_check_weight())
        );
        // Every other call is the generated weight.
        assert_eq!(
            <Runtime as pallet_staking::Config>::WeightInfo::chill(),
            pallet_staking::weights::SubstrateWeight::<Runtime>::chill()
        );
        assert_eq!(
            <Runtime as pallet_staking::Config>::WeightInfo::rebond(32),
            pallet_staking::weights::SubstrateWeight::<Runtime>::rebond(32)
        );
    }

    // ---- QUI-2811 V3 (mythos J1): a target below the minimum at the voter snapshot ----

    /// Starts a round, collects its target page, and leaves it at `Snapshot(0)`, where the
    /// guard runs before the voter page. Returns the round.
    fn at_the_guard() -> u32 {
        assert_ok!(MultiBlockElection::start());
        poll();
        assert_eq!(
            multi_block::CurrentPhase::<Runtime>::get(),
            multi_block::Phase::Snapshot(0)
        );
        multi_block::Round::<Runtime>::get()
    }

    /// The next block as the executive runs it: the guard, then `on_poll`.
    fn next_block_through_the_executive() {
        System::set_block_number(System::block_number() + 1);
        crate::Executive::inherents_applied();
    }

    fn slash(who: &AccountId, amount: Balance) {
        let mut reward = 0;
        let mut imbalance = pallet_staking::NegativeImbalanceOf::<Runtime>::default();
        let era = pallet_staking::CurrentEra::<Runtime>::get().unwrap_or(0);
        pallet_staking::slashing::do_slash::<Runtime>(
            who,
            amount,
            &mut reward,
            &mut imbalance,
            era,
        );
        drop(imbalance);
    }

    fn targets(round: u32) -> Vec<AccountId> {
        multi_block::PagedTargetSnapshot::<Runtime>::get(round, 0)
            .map(|page| page.into_inner())
            .unwrap_or_default()
    }

    /// Two validators: `victim` exactly at a minimum it sets, the other well above it.
    fn victim_at_the_minimum() -> (AccountId, AccountId, Balance) {
        let victim = Validators::<Runtime>::get()[1].clone();
        let other = Validators::<Runtime>::get()[0].clone();
        assert_ok!(Staking::bond_extra(
            RuntimeOrigin::signed(other.clone()),
            1_000 * crate::UNIT
        ));
        let own = Staking::slashable_balance_of(&victim);
        pallet_staking::MinValidatorBond::<Runtime>::put(own);
        (victim, other, own)
    }

    #[test]
    fn a_target_slashed_below_the_minimum_restarts_the_round_without_it() {
        validator_onboarding::tests::ext().execute_with(|| {
            let (victim, other, own) = victim_at_the_minimum();
            let round = at_the_guard();
            assert!(targets(round).contains(&victim));
            slash(&victim, 1);
            assert_eq!(Staking::slashable_balance_of(&victim), own - 1);
            assert!(Staking::weight_of(&victim) > 0);
            next_block_through_the_executive();
            let next = multi_block::Round::<Runtime>::get();
            assert_eq!(next, round + 1);
            assert!(multi_block::PagedTargetSnapshot::<Runtime>::get(round, 0).is_none());
            assert_eq!(targets(next), vec![other.clone()]);
            // No loop: the restarted round's page leaves the stash out.
            RestartZeroWeightSnapshot::post_inherents();
            RestartZeroWeightSnapshot::post_inherents();
            assert_eq!(multi_block::Round::<Runtime>::get(), next);
            poll();
            let voters = multi_block::PagedVoterSnapshot::<Runtime>::get(next, 0).unwrap();
            assert!(voters.iter().all(|(who, _, _)| who != &victim));
        });
    }

    #[test]
    fn a_target_slashed_to_exactly_the_minimum_does_not_restart() {
        validator_onboarding::tests::ext().execute_with(|| {
            let (victim, _, own) = victim_at_the_minimum();
            pallet_staking::MinValidatorBond::<Runtime>::put(own - 5 * crate::UNIT);
            let round = at_the_guard();
            slash(&victim, 5 * crate::UNIT);
            assert_eq!(
                Staking::slashable_balance_of(&victim),
                pallet_staking::MinValidatorBond::<Runtime>::get()
            );
            next_block_through_the_executive();
            assert_eq!(multi_block::Round::<Runtime>::get(), round);
            let voters = multi_block::PagedVoterSnapshot::<Runtime>::get(round, 0).unwrap();
            assert!(voters.iter().any(|(who, _, _)| who == &victim));
        });
    }

    #[test]
    fn raising_the_minimum_mid_round_restarts_without_the_targets_below_it() {
        validator_onboarding::tests::ext().execute_with(|| {
            let (victim, other, own) = victim_at_the_minimum();
            let round = at_the_guard();
            pallet_staking::MinValidatorBond::<Runtime>::put(own + 1);
            next_block_through_the_executive();
            let next = multi_block::Round::<Runtime>::get();
            assert_eq!(next, round + 1);
            assert_eq!(targets(next), vec![other]);
            assert!(!targets(next).contains(&victim));
            RestartZeroWeightSnapshot::post_inherents();
            assert_eq!(multi_block::Round::<Runtime>::get(), next);
        });
    }

    /// The minimum raised above every target's bond (mythos, for the runbook): the restart
    /// leaves no candidate, and this pins what the chain does then.
    #[test]
    fn raising_the_minimum_above_every_target_leaves_no_candidate() {
        use frame_election_provider_support::ElectionDataProvider;
        validator_onboarding::tests::ext().execute_with(|| {
            let (_, other, _) = victim_at_the_minimum();
            let top = Staking::slashable_balance_of(&other);
            let round = at_the_guard();
            pallet_staking::MinValidatorBond::<Runtime>::put(top + 1);
            next_block_through_the_executive();
            let next = multi_block::Round::<Runtime>::get();
            assert_eq!(next, round + 1, "the guard restarts once");
            assert!(
                validator_onboarding::AdmissionData::electable_targets(Default::default(), 0)
                    .unwrap()
                    .is_empty()
            );
            assert_eq!(
                validator_onboarding::AdmissionData::desired_targets().unwrap(),
                0
            );
            let phase = multi_block::CurrentPhase::<Runtime>::get();
            let page = multi_block::PagedTargetSnapshot::<Runtime>::get(next, 0);
            println!("(V3) no candidates: round {next}, phase {phase:?}, target page {page:?}");
            // An empty target page cannot trip the guard again.
            RestartZeroWeightSnapshot::post_inherents();
            assert_eq!(multi_block::Round::<Runtime>::get(), next);
            for _ in 0..4 {
                poll();
            }
            let elected = AdmissionMultiBlockElection::elect(0);
            println!(
                "(V3) no candidates: after the round, phase {:?}, elect(0) = {elected:?}",
                multi_block::CurrentPhase::<Runtime>::get()
            );
            assert!(elected.map_or(true, |supports| supports.is_empty()));
        });
    }

    #[test]
    fn zero_weight_guard_only_restarts_a_collected_target_page_once() {
        validator_onboarding::tests::ext().execute_with(|| {
            // QUI-2811's hold keeps a snapshotted target at `MinValidatorBond`; with a zero
            // minimum it lets the bond go, which is the zero-weight state (also reached by a
            // full slash) this guard is for.
            pallet_staking::MinValidatorBond::<Runtime>::put(0);
            assert_ok!(MultiBlockElection::start());
            let round = multi_block::Round::<Runtime>::get();
            RestartZeroWeightSnapshot::post_inherents();
            assert_eq!(multi_block::Round::<Runtime>::get(), round);
            // Even a malformed phase with no page is not a reason to restart.
            multi_block::CurrentPhase::<Runtime>::put(multi_block::Phase::Snapshot(0));
            RestartZeroWeightSnapshot::post_inherents();
            assert_eq!(multi_block::Round::<Runtime>::get(), round);
            multi_block::CurrentPhase::<Runtime>::put(multi_block::Phase::Snapshot(1));
            poll();
            let victim = Validators::<Runtime>::get()[1].clone();
            assert_ok!(Staking::chill(RuntimeOrigin::signed(victim.clone())));
            assert_ok!(Staking::unbond(RuntimeOrigin::signed(victim), Balance::MAX));
            RestartZeroWeightSnapshot::post_inherents();
            assert_eq!(multi_block::Round::<Runtime>::get(), round + 1);
            assert_eq!(
                multi_block::CurrentPhase::<Runtime>::get(),
                multi_block::Phase::Snapshot(1)
            );
            RestartZeroWeightSnapshot::post_inherents();
            assert_eq!(multi_block::Round::<Runtime>::get(), round + 1);
        });
    }

    #[test]
    fn accepted_quip04_keyless_winner_survives_election_export() {
        validator_onboarding::tests::ext().execute_with(|| {
            let keyless = Validators::<Runtime>::get()[0].clone();
            start_and_snapshot();
            let solution = miner::OffchainWorkerMiner::<Runtime>::mine_solution(1, true)
                .expect("approved validators are in the snapshot");
            assert_ok!(MultiBlockElectionUnsigned::submit_unsigned(
                frame_system::RawOrigin::Authorized.into(),
                alloc::boxed::Box::new(solution),
            ));
            poll();
            assert_ok!(crate::Session::purge_keys(RuntimeOrigin::signed(
                keyless.clone()
            )));
            assert!(pallet_validator_admission::Approved::<Runtime>::get().contains(&keyless));
            assert!(!pallet_session::NextKeys::<Runtime>::contains_key(&keyless));

            let result = AdmissionMultiBlockElection::elect(0);
            assert!(
                result.unwrap().iter().any(|(who, _)| *who == keyless),
                "QUIP-04 remains an accepted Low; export has no key-presence guard"
            );
        });
    }
}
