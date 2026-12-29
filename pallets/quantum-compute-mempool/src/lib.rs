#![cfg_attr(not(feature = "std"), no_std)]

//! Registered transforms execute on chain before scoring and are part of
//! consensus. Default specs without programs are inert. Validation programs
//! are checked at registration only (they must exist and decode): winner
//! summaries contain no spins, so reward validation executes nothing. Extending that payload and metering its
//! validation requires a separate owner decision.
//!
//! Store the transform program first from a team-controlled account and
//! verify its ownership before registering the spec. Ownership belongs to
//! the first storer; another account can front-run the team's store.
//! The owner can remove the program, stalling every submission to the spec
//! until someone re-stores the same bytes. Recovery is permissionless.
//! Submitters receive `VmProgramNotFound`, pay base plus lookup weight,
//! and leave submission storage and events unchanged; no VM steps execute.
//! QUI-2158 tracks reference-count refusal in pallet-xqvm or copying bytes
//! into mempool storage at registration. It must be closed or explicitly
//! accepted before mainnet launch.
//!
//! ## Reading answers
//!
//! Read each ranked solver's rows from `OrderSolutions` starting in the
//! block that emits `OrderExpired`. Winners remain readable for 100 blocks
//! even if the order is settled immediately or nobody claims it. The sweep
//! starts at finalisation + 100 and processes up to eight orders per block.
//! Fees limit arrivals, but the queue has no fixed length cap. A backlog
//! can only extend this window. Other solvers' rows go at finalisation.
//!
//! ## Commit-reveal, for solvers (W3-001)
//!
//! A plain `submit_solution` is front-runnable by design: anyone who sees it
//! in the transaction pool can submit the same answer first. Protection is
//! opt-in. The lifecycle of a commitment:
//!
//! 1. **Commit.** `commit_answer` records a hash (see
//!    [`Pallet::answer_commitment`]). It costs only its transaction fee, which
//!    prepays the entry's later deletion; nothing is reserved, refunded or
//!    burned. Any number of solvers may commit to an order: there is no cap.
//! 2. **Reveal.** `reveal_solution` in a later block submits the answer ranked
//!    at the commitment's block. Every distinct valid row is reserved,
//!    even if diversity selection leaves it out of the stored payload.
//!    Rows already held at an earlier or equal time by another solver are
//!    dropped before scoring the submission for ranking, count and diversity.
//!    Taking a later owner's ranking row evicts that solver. Taking any
//!    other row transfers only its reservation. Replaced, displaced and
//!    evicted submissions leave their reservations in the order's history.
//!    At 2,048 rows, new rows displace the oldest historical rows first
//!    (effective block, then canonical hash). A forgotten row can be copied
//!    again. History eviction always protects each solver's ranking row
//!    and every row it currently owns. Finalisation clears the registry.
//! 3. **Expiry.** A commitment never revealed outlives its order: a reveal
//!    is refused once the order has expired, and the order is queued for
//!    cleanup (`CommitmentCleanupQueue`) when it is finalised, which can be
//!    later.
//! 4. **Cleanup in spare block time.** `on_idle` deletes queued orders'
//!    leftover commitments, best-effort: with half of a block's spare weight
//!    and at most `MaxCommitmentCleanupPerBlock` (4,096) entries per block.
//!    At the reference-machine weights (bot `0cc95c2`) a full Normal class
//!    admits at most about 2,209 commits, its maximum over a commit's call
//!    weight: one signer gets near it by putting many commits in one
//!    extrinsic, through `utility` (2,191 measured). An ordinary block drains
//!    about 1,960, so sustained commit spam grows the backlog even there,
//!    about 249 entries a block, about 57 UNIT/MB at the floor fee
//!    multiplier. Solved orders make it worse: at the cap of eight a block the
//!    drain is 949, about 1,081 a block. Filling the Operational class stops
//!    the cleanup (QUI-2579): the backlog then grows by the whole inflow at
//!    about 8.5 UNIT/MB. Sustained spam in the Normal class raises the weight
//!    part of every fee (F1, up to 50x); Operational fill does not. The
//!    backlog drains once the spam stops. The attacker's costs and the
//!    exceptions are listed on `cleanup_commitments`.
//!
//! - **Timing.** Reveal at least one block after committing, and before the
//!   order closes: an order closes `block_wait` blocks after its first
//!   accepted solution, or at its deadline if that comes first. Both are at
//!   least `MinBlockWait` (4 in the runtimes), so a commitment made when an
//!   order opens has at least `MinBlockWait - 1` (3) blocks to reveal in;
//!   one made when its first solution lands has `block_wait - 1`, unless the
//!   deadline is nearer (see below). Reveal promptly and with a tip; if a
//!   reveal misses a block, resubmit it with a higher tip.
//! - **The window is short near the close.** A commitment made k blocks
//!   before the order closes has only k - 1 blocks left to reveal in, and
//!   none in the last block. Commit early.
//! - **Re-committing restarts the clock.** A second `commit_answer` replaces
//!   the commitment in place and moves its block to now: the reveal is then
//!   ranked from the new block, behind anything effective earlier.
//! - **The payee is part of the commitment.** The reveal must carry the
//!   payee committed to; changing it means committing again, which restarts
//!   the clock.
//! - **The 32-solver cap displaces the worst.** At
//!   `MAX_SOLVERS_PER_OPEN_ORDER` solvers a new solver's submission or reveal
//!   that ranks strictly better than the worst by `(energy, effective_at,
//!   seq)` takes that solver's slot (`SolutionDisplaced`); a tie goes to the
//!   incumbent. A reveal that ranks below all 32 incumbents is refused
//!   (`OrderSolverCapReached`) and its commitment stays unrevealed.
//! - **Deregistering abandons your commitments.** A reveal needs a
//!   registered solver, so after `deregister_solver` your outstanding
//!   commitments stay until their orders are finalised and are then queued
//!   and deleted in spare block time, best-effort, unless you register
//!   again and reveal first.
//! - **Taking a non-ranking row leaves the original payload intact.**
//!   A buyer can receive the same row from two winners. The original solver
//!   can then own fewer rows than `min_solutions`. If the taker's submission
//!   is replaced without that row, its reservation becomes historical and
//!   can age out. Others can then copy it while the original payload still
//!   shows it. This cannot happen to the original solver's ranking row.
//! - **Near-copies are not evicted.** Eviction is by canonical answer. An
//!   answer at the same energy with a different canonical form -- a
//!   degenerate spin, a spin coupled only through a self-loop, another
//!   ground state -- is a different answer: it stays, ranked behind the
//!   revealer, and under TopN it can dilute the payout.
//! - **A reveal exposes its rows.** Anyone can then submit them, or a
//!   near-copy, on another order with the same problem. Commit on every
//!   concurrent order you intend to answer before revealing on any.
//! - **Flip twins.** A row and its global flip are one answer, scored and
//!   stored as the lower-energy twin whichever one you submit or commit to
//!   (with h = 0 the twins tie and the row is kept as submitted). So a
//!   commitment to either twin of an answer holds the answer at its better
//!   energy. The flip is taken on the rows as scored, after the spec's
//!   transform program if it has one: a transform need not satisfy
//!   T(-s) = -T(s), so two submitted rows that are flips of each other are
//!   twins only when their transformed rows are.
//!
//! ## Sybil resistance: what extra accounts buy an attacker
//!
//! Nothing, for:
//! - **storage spam:** every commitment pays its own fee, whoever sends it;
//! - **locking solvers out:** commitments have no cap, and at the 32-solver
//!   cap a better answer displaces the worst;
//! - **front-running a reveal:** the hash hides the answer;
//! - **crowding out good answers:** worse answers are displaced by better ones.
//!
//! Solver registration only locks the minimum balance (refundable), and none
//! of the above relies on it.
//!
//! **The exception: multi-winner payouts.** Once revealed, an answer is
//! public. Another account can submit a near-copy, for example the same
//! answer with an energy-neutral spin flipped. That counts as a different
//! answer, so it isn't rejected as a duplicate. It ranks behind the original
//! but takes a share of a TopN payout (only the original and its copies
//! ranked, N ≥ copies + 1):
//!
//! | Copies of the top answer | Original's share, `TopNEqual` | Original's share, `TopNWeighted` |
//! |---|---|---|
//! | 0 | 100% | 100% |
//! | 3 | 25% | 40% |
//! | 31 | 3% | 6% |
//!
//! Other legitimate winners change the split: the copies then take shares
//! that would otherwise go to the original and to honest solvers.
//! One solver can also split genuinely distinct rows across accounts.
//! Exact row matching cannot distinguish this from independent discoveries.
//!
//! **Choosing a payout:**
//! - `SingleBest` cannot be diluted;
//! - Bid mode limits an order to listed miners;
//! - on an open order, a smaller N limits the damage.
//!
//! A fix is tracked in QUI-2583 (solution TBD).

extern crate alloc;

pub use pallet::*;

pub mod benchmark_weights;
mod delivery;
mod lifecycle;
pub mod rewards;
mod selection;
pub mod types;
pub mod weights;
pub mod xqvm;

#[cfg(feature = "runtime-benchmarks")]
mod benchmarking;
#[cfg(test)]
mod mock;
#[cfg(test)]
mod tests;

pub use weights::*;

use alloc::vec::Vec;
use core::marker::PhantomData;
#[cfg(test)]
std::thread_local! {
    static OPEN_ORDER_DECODES: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
}
use frame_support::traits::{Currency, Get};

type AccountIdOf<T> = <T as frame_system::Config>::AccountId;
type BlockNumberOf<T> = frame_system::pallet_prelude::BlockNumberFor<T>;
type BalanceOf<T> =
    <<T as Config>::Currency as Currency<<T as frame_system::Config>::AccountId>>::Balance;

type NodesOf<T> = frame_support::pallet_prelude::BoundedVec<u32, <T as Config>::MaxNodes>;
type EdgesOf<T> = frame_support::pallet_prelude::BoundedVec<(u32, u32), <T as Config>::MaxEdges>;
type FieldsOf<T> = frame_support::pallet_prelude::BoundedVec<i32, <T as Config>::MaxNodes>;
type CouplingsOf<T> = frame_support::pallet_prelude::BoundedVec<i32, <T as Config>::MaxEdges>;
type MinerAccountsOf<T> =
    frame_support::pallet_prelude::BoundedVec<AccountIdOf<T>, <T as Config>::MaxBidMiners>;
type MinerTypesOf =
    frame_support::pallet_prelude::BoundedVec<types::MinerType, frame_support::traits::ConstU32<8>>;
type SolutionsOf<T> = frame_support::pallet_prelude::BoundedVec<
    frame_support::pallet_prelude::BoundedVec<i8, <T as Config>::MaxNodes>,
    <T as Config>::MaxSolutions,
>;
type ProposerOrdersOf<T> =
    frame_support::pallet_prelude::BoundedVec<u64, <T as Config>::MaxOrdersPerProposer>;
type TopSolversOf<T> = frame_support::pallet_prelude::BoundedVec<
    types::RankedSolver<AccountIdOf<T>, BlockNumberOf<T>>,
    frame_support::traits::ConstU32<{ types::MAX_REWARD_WINNERS }>,
>;
type IsingParamsOf<T> = types::IsingParams<NodesOf<T>, EdgesOf<T>, FieldsOf<T>, CouplingsOf<T>>;
type JobModeOf<T> = types::JobMode<MinerAccountsOf<T>, MinerTypesOf>;
type JobSpecOf<T> =
    types::JobSpec<AccountIdOf<T>, BlockNumberOf<T>, <T as frame_system::Config>::Hash>;
type JobOrderOf<T> = types::JobOrder<
    AccountIdOf<T>,
    BalanceOf<T>,
    BlockNumberOf<T>,
    <T as frame_system::Config>::Hash,
    IsingParamsOf<T>,
    JobModeOf<T>,
>;
type JobSolutionOf<T> = types::JobSolution<AccountIdOf<T>, BlockNumberOf<T>, SolutionsOf<T>>;
type SolverInfoOf<T> = types::SolverInfo<AccountIdOf<T>, BalanceOf<T>, BlockNumberOf<T>>;
type FrontRunnerOf<T> = types::FrontRunner<AccountIdOf<T>, BlockNumberOf<T>>;
type AnswerOwnerOf<T> = types::AnswerOwner<AccountIdOf<T>, BlockNumberOf<T>>;
type RowOwnersOf<T> = frame_support::BoundedBTreeMap<
    sp_core::H256,
    (AccountIdOf<T>, BlockNumberOf<T>, bool),
    frame_support::traits::ConstU32<{ types::MAX_ORDER_ROWS }>,
>;
type AnswerCommitmentOf<T> = types::AnswerCommitment<BlockNumberOf<T>>;
type WinnerSummariesOf<T> = frame_support::pallet_prelude::BoundedVec<
    types::WinnerSummary<AccountIdOf<T>, BalanceOf<T>>,
    frame_support::traits::ConstU32<{ types::MAX_REWARD_WINNERS }>,
>;
type StoredResultOf<T> = types::StoredResult<AccountIdOf<T>, BalanceOf<T>, BlockNumberOf<T>>;

/// Canonical SDK-facing plain Ising job spec name.
///
/// The full canonical spec tuple is:
///
/// - `name = b"plain-ising-v1"`
/// - `formulation = Formulation::Ising`
/// - `validation_program = None`
/// - `transform_program = None`
///
/// `DefaultIsingSpecId` is the runtime hash of the SCALE-encoded tuple
/// `(name, formulation, validation_program, transform_program)`. If any
/// tuple field changes, update the pinned hash test and SDK docs together.
pub const DEFAULT_ISING_SPEC_NAME: &[u8] = b"plain-ising-v1";

// Compile-time check that `DEFAULT_ISING_SPEC_NAME` fits the bound used by
// `JobSpec::name`. Surfaces a build failure rather than a runtime panic if a
// future rename pushes the name past the cap.
const _: () = assert!(
    DEFAULT_ISING_SPEC_NAME.len() <= 128,
    "DEFAULT_ISING_SPEC_NAME must fit BoundedVec<u8, ConstU32<128>>",
);

/// Pallet-constant provider for the canonical plain Ising `spec_id`.
///
/// This is intentionally generic over the runtime because the concrete hash
/// type and hasher come from `frame_system::Config`.
pub struct CanonicalDefaultIsingSpecId<T>(PhantomData<T>);

impl<T: Config> Get<<T as frame_system::Config>::Hash> for CanonicalDefaultIsingSpecId<T> {
    fn get() -> <T as frame_system::Config>::Hash {
        Pallet::<T>::default_ising_spec_id()
    }
}

sp_api::decl_runtime_apis! {
    #[api_version(2)]
    pub trait QuantumComputeMempoolApi<
        AccountId,
        Balance,
        BlockNumber,
        Hash,
        Nodes,
        Edges,
        Fields,
        Couplings,
        MinerAccounts,
        MinerTypes,
    >
    where
        AccountId: codec::Codec,
        Balance: codec::Codec,
        BlockNumber: codec::Codec,
        Hash: codec::Codec,
        Nodes: codec::Codec,
        Edges: codec::Codec,
        Fields: codec::Codec,
        Couplings: codec::Codec,
        MinerAccounts: codec::Codec,
        MinerTypes: codec::Codec,
    {
        /// One page of open order ids: at most `limit` keys of `OpenOrders`
        /// (capped at `types::MAX_OPEN_ORDER_PAGE`) are read, in storage
        /// order, strictly after `start_after`'s key. See
        /// `types::OpenOrderPage` for the cursor contract.
        ///
        /// The pallet maintains `OpenOrders` as the recovery index. This API
        /// additionally filters lazily expired orders against the current
        /// block without mutating state.
        ///
        /// Version 2 (Aeon QUIP-15, residual R7): version 1 returned
        /// `Vec<u64>` in numeric order and enumerated and sorted every key.
        fn open_order_ids(start_after: Option<u64>, limit: u32) -> crate::types::OpenOrderPage;

        /// Full order payload for a known order id.
        fn job_order(order_id: u64) -> Option<
            crate::types::JobOrder<
                AccountId,
                Balance,
                BlockNumber,
                Hash,
                crate::types::IsingParams<Nodes, Edges, Fields, Couplings>,
                crate::types::JobMode<MinerAccounts, MinerTypes>,
            >
        >;

        /// Stored poll result for a settled order, if retained.
        fn order_result(order_id: u64) -> Option<
            crate::types::StoredResult<AccountId, Balance, BlockNumber>
        >;

        /// Current ranked solver list for Top-N settlement modes. Empty for
        /// unknown orders and for SingleBest orders.
        fn order_top_solvers(order_id: u64) -> Vec<crate::types::RankedSolver<AccountId, BlockNumber>>;
    }
}

#[frame_support::pallet]
pub mod pallet {
    use super::*;
    use crate::xqvm::QuantumVm;
    use alloc::vec::Vec;
    use frame_support::{
        dispatch::DispatchResultWithPostInfo,
        pallet_prelude::*,
        traits::{
            ExistenceRequirement::{AllowDeath, KeepAlive},
            ReservableCurrency, StorageVersion,
        },
        weights::WeightMeter,
        PalletId,
    };
    use frame_system::pallet_prelude::*;
    use quantum_validation::{
        better_flip_energy_indexed, calculate_diversity, distinct_solutions, AnswerCanonicalizer,
        TopologyIndex, ValidationError,
    };
    use sp_runtime::traits::{
        AccountIdConversion, Hash as _, One, SaturatedConversion, Saturating, Zero,
    };

    /// v2 dropped all v0.2 mempool data on the network upgrade and reseeded
    /// the canonical default plain Ising spec. v3 adds the expiry index
    /// (`OrdersExpiringAt`, `NextExpiryBucket`) and indexes the open orders
    /// already in storage.
    // v4 adds sparse optional payee metadata; runtime119 launches at fresh genesis.
    // v5 (W1-012): JobSolution and RankedSolver gain `answer: H256`. No
    // migration (owner O-B2): no in-place upgrade reaches a chain with open
    // orders (testnet reset, fresh mainnet). See `on_runtime_upgrade`.
    // The row index and answer queue start empty with the rest of the
    // unshipped v6 layout at fresh genesis.
    const STORAGE_VERSION: StorageVersion = StorageVersion::new(6);

    #[pallet::pallet]
    #[pallet::storage_version(STORAGE_VERSION)]
    pub struct Pallet<T>(_);

    #[pallet::config]
    pub trait Config: frame_system::Config + pallet_balances::Config {
        #[allow(deprecated)]
        type RuntimeEvent: From<Event<Self>> + IsType<<Self as frame_system::Config>::RuntimeEvent>;

        type Currency: ReservableCurrency<Self::AccountId>;

        #[pallet::constant]
        type MaxNodes: Get<u32>;
        #[pallet::constant]
        type MaxEdges: Get<u32>;
        #[pallet::constant]
        type MaxSolutions: Get<u32>;
        #[pallet::constant]
        type MaxBidMiners: Get<u32>;
        #[pallet::constant]
        type MaxOrdersPerProposer: Get<u32>;
        #[pallet::constant]
        type MaxDeadlineBlocks: Get<BlockNumberFor<Self>>;
        #[pallet::constant]
        type MaxBlockWait: Get<BlockNumberFor<Self>>;
        #[pallet::constant]
        type MinReward: Get<BalanceOf<Self>>;

        /// Retention window for pollable settled results.
        ///
        /// v0 keeps `OrderResults` only for a bounded period so settled payloads
        /// do not grow unboundedly in state. After the TTL elapses, any caller
        /// may purge the stored result. Revisit this if the protocol later
        /// needs stronger archival or callback accountability guarantees.
        #[pallet::constant]
        type ResultTtlBlocks: Get<BlockNumberFor<Self>>;

        /// Retention after closure before bounded automatic order cleanup.
        #[pallet::constant]
        type OrderRetentionBlocks: Get<BlockNumberFor<Self>>;

        /// Canonical plain Ising job spec id exposed through metadata for SDKs.
        #[pallet::constant]
        type DefaultIsingSpecId: Get<Self::Hash>;

        type ProgramSource: xqvm::ProgramLookup<Self::Hash>;

        /// Total VM steps shared by every solution in one submission.
        #[pallet::constant]
        type MaxTransformStepsPerSubmission: Get<u64>;
        /// Per-execution memory limit; VMs are dropped between solutions.
        #[pallet::constant]
        type MaxVmMemory: Get<u64>;
        /// Measured VM work price, shared with pallet-xqvm.
        #[pallet::constant]
        type VmWeightPerStep: Get<Weight>;
        /// Worst-case program lookup/decode and VM setup for a batch, including proof.
        type VmProgramLookupWeight: Get<Weight>;
        /// Worst-case cost of checking one registered program: a bounded
        /// lookup and a decode (QUI-2516: no static verification).
        type VmProgramValidationWeight: Get<Weight>;

        type VM: xqvm::QuantumVm<Self::AccountId, BalanceOf<Self>, Self::Hash>;

        /// Root of the per-order reward escrow accounts (W1-006): order `id`'s
        /// reward is held in `EscrowPalletId.into_sub_account_truncating(id)`
        /// from proposal until the order closes.
        #[pallet::constant]
        type EscrowPalletId: Get<PalletId>;

        /// Per-order part of a job order's storage deposit (W3-006): reserved
        /// from the proposer at `propose_job` and released when the order is
        /// pruned. The runtime uses the same rate as stored programs.
        #[pallet::constant]
        type OrderDepositPerItem: Get<BalanceOf<Self>>;

        /// Per-byte part of a job order's storage deposit (W3-006), charged on
        /// the order and on the per-order state kept until it is pruned, at
        /// that state's bounded maximum.
        #[pallet::constant]
        type OrderDepositPerByte: Get<BalanceOf<Self>>;

        /// The shortest `block_wait` and `deadline_blocks` an order may set
        /// (W3-001, design §B5 v2 item 8; rework C3): 4 in the runtimes, so a
        /// commitment made in the block an order closes from still has three
        /// later blocks to reveal in, and an honest reveal that slips behind a
        /// copied answer still lands before the order closes. At least 1.
        #[pallet::constant]
        type MinBlockWait: Get<BlockNumberFor<Self>>;

        /// The most leftover answer commitments `on_idle` deletes in one block
        /// (W3-001 rework): 4,096 in the runtimes, above the at most about
        /// 2,209 commits a full Normal class admits (its maximum over a
        /// commit's call weight; length admits more). It keeps the cleanup
        /// inside its benchmarked range and leaves spare weight for other
        /// pallets' `on_idle`. At least 1.
        #[pallet::constant]
        type MaxCommitmentCleanupPerBlock: Get<u32>;

        type WeightInfo: WeightInfo;
    }

    /// Genesis inputs for seeding team-controlled job specs.
    ///
    /// v1 only seeds the canonical default plain Ising spec. Additional
    /// blessed specs should be registered by root after genesis.
    #[pallet::genesis_config]
    #[derive(frame_support::DefaultNoBound)]
    pub struct GenesisConfig<T: Config> {
        /// Builder account recorded on the canonical default plain Ising spec.
        ///
        /// `None` keeps genesis empty, which is useful for tests that exercise
        /// registration paths directly.
        pub default_ising_spec_builder: Option<T::AccountId>,
    }

    #[pallet::genesis_build]
    impl<T: Config> BuildGenesisConfig for GenesisConfig<T> {
        fn build(&self) {
            if let Some(builder) = &self.default_ising_spec_builder {
                if let Err(err) = Pallet::<T>::insert_default_ising_spec(builder.clone(), false) {
                    // Failing here means the chain spec is broken (e.g. another
                    // preset already inserted the canonical spec, or the wired
                    // VM rejects empty validation/transform programs). Genesis
                    // panics make the node refuse to start — surface enough
                    // context to make the misconfiguration debuggable.
                    panic!(
                        "quantum_compute_mempool genesis: failed to insert default \
                         plain Ising spec: {err:?}",
                    );
                }
            }
        }
    }

    #[pallet::storage]
    pub type JobSpecs<T: Config> = StorageMap<_, Blake2_128Concat, T::Hash, JobSpecOf<T>>;

    #[pallet::storage]
    pub type JobOrders<T: Config> = StorageMap<_, Blake2_128Concat, u64, JobOrderOf<T>>;

    #[pallet::storage]
    pub type NextOrderId<T: Config> = StorageValue<_, u64, ValueQuery>;

    /// Closed orders indexed by the block when their retention window ends.
    #[pallet::storage]
    pub type OrdersPrunableAt<T: Config> =
        StorageDoubleMap<_, Twox64Concat, BlockNumberFor<T>, Twox64Concat, u64, (), OptionQuery>;

    /// Earliest retention bucket to inspect, absent when no cleanup is queued.
    #[pallet::storage]
    pub type NextPruneBucket<T: Config> = StorageValue<_, BlockNumberFor<T>>;

    /// Recovery index for orders that are still considered open by stored
    /// lifecycle state. Expired orders are removed lazily when the pallet next
    /// touches them; runtime APIs filter against the current block so callers
    /// do not have to treat this index as authoritative for time-based expiry.
    #[pallet::storage]
    pub type OpenOrders<T: Config> = StorageMap<_, Blake2_128Concat, u64, (), OptionQuery>;

    /// Open orders bucketed by the block whose `on_initialize` finalises them.
    ///
    /// `propose_job` buckets an order at its hard deadline. The first accepted
    /// solution moves it to the earlier `block_wait` expiry when that is
    /// sooner. `schedule_expiry` never buckets an order at or before the
    /// current block, because that block's hooks have already run.
    #[pallet::storage]
    pub type OrdersExpiringAt<T: Config> =
        StorageDoubleMap<_, Twox64Concat, BlockNumberFor<T>, Twox64Concat, u64, (), OptionQuery>;

    /// Next bucket visited by the fairness scan, independently of the head.
    #[pallet::storage]
    pub type NextExpiryBucket<T: Config> = StorageValue<_, BlockNumberFor<T>, ValueQuery>;

    /// Oldest expiry bucket not yet drained; advanced with bounded work.
    #[pallet::storage]
    pub type OldestExpiryBucket<T: Config> = StorageValue<_, BlockNumberFor<T>, ValueQuery>;

    #[pallet::storage]
    pub type OrderSolutions<T: Config> = StorageDoubleMap<
        _,
        Blake2_128Concat,
        u64,
        Blake2_128Concat,
        T::AccountId,
        JobSolutionOf<T>,
    >;

    /// One ranking entry per accepted solver, keyed by its best canonical row.
    /// OrderRowOwners tracks duplicates across all rows and earlier submissions.
    #[pallet::storage]
    ///
    /// The value is the answer's owner with its energy and ordering key
    /// (W3-001), so a contested answer and a ranking recompute read no
    /// payloads.
    pub type OrderAnswers<T: Config> = StorageDoubleMap<
        _,
        Blake2_128Concat,
        u64,
        Blake2_128Concat,
        sp_core::H256,
        AnswerOwnerOf<T>,
    >;

    /// Immutable destination chain required by a native proposal; no payment activation.
    #[pallet::storage]
    pub type OrderPayeeRequirements<T: Config> = StorageMap<_, Blake2_128Concat, u64, u64>;

    /// Latest accepted signed destination; frozen at effective expiry and retained on closure.
    #[pallet::storage]
    pub type OrderPayees<T: Config> = StorageDoubleMap<
        _,
        Blake2_128Concat,
        u64,
        Blake2_128Concat,
        T::AccountId,
        types::WinnerPayee,
    >;

    #[pallet::storage]
    pub type OrderFrontRunner<T: Config> = StorageMap<_, Blake2_128Concat, u64, FrontRunnerOf<T>>;

    #[pallet::storage]
    pub type OrderTopSolvers<T: Config> =
        StorageMap<_, Blake2_128Concat, u64, TopSolversOf<T>, ValueQuery>;

    #[pallet::storage]
    pub type Solvers<T: Config> = StorageMap<_, Blake2_128Concat, T::AccountId, SolverInfoOf<T>>;

    #[pallet::storage]
    pub type ProposerOrders<T: Config> =
        StorageMap<_, Blake2_128Concat, T::AccountId, ProposerOrdersOf<T>, ValueQuery>;

    #[pallet::storage]
    /// Persisted settlement payloads for `CallbackWithPoll`.
    ///
    /// These are intentionally short-lived and are cleaned up via `purge_result`
    /// after `ResultTtlBlocks` elapses.
    // TODO: Investigate whether stored results should also be cleaned up
    // automatically once the job has been finalized, instead of relying only on
    // TTL-based explicit purging.
    pub type OrderResults<T: Config> = StorageMap<_, Blake2_128Concat, u64, StoredResultOf<T>>;

    /// The storage deposit reserved from each order's proposer (W3-006):
    /// unreserved, exactly this amount, when the order is pruned.
    #[pallet::storage]
    pub type OrderDeposit<T: Config> = StorageMap<_, Blake2_128Concat, u64, BalanceOf<T>>;

    /// Each open order's arrival counter (W3-001 N2): the `seq` of its next
    /// accepted submission. Cleared with the order's solutions.
    #[pallet::storage]
    pub type NextSubmissionSeq<T: Config> = StorageMap<_, Blake2_128Concat, u64, u32, ValueQuery>;

    /// Outstanding answer commitments (W3-001): at most one per (order,
    /// solver), with no cap per order. Those still outstanding when the order
    /// is finalised are queued (`CommitmentCleanupQueue`) and deleted in
    /// `on_idle`.
    #[pallet::storage]
    pub type AnswerCommitments<T: Config> = StorageDoubleMap<
        _,
        Blake2_128Concat,
        u64,
        Blake2_128Concat,
        T::AccountId,
        AnswerCommitmentOf<T>,
    >;

    /// Finalised orders whose leftover answer commitments still need
    /// deleting (W3-001 rework), keyed by `CommitmentCleanupCounter`'s
    /// `insert`, drained from `delete` in `on_idle`: the order and the block
    /// it was queued in, which `on_idle` leaves alone until a later block.
    #[pallet::storage]
    pub type CommitmentCleanupQueue<T: Config> =
        StorageMap<_, Twox64Concat, u64, (u64, BlockNumberFor<T>)>;

    /// The cleanup queue's two wrapping counters (W3-001 rework): the next
    /// key to insert and the next to delete. Equal when the queue is empty.
    #[pallet::storage]
    pub type CommitmentCleanupCounter<T: Config> =
        StorageValue<_, types::CleanupQueueCounter, ValueQuery>;

    /// Canonical row hash to (solver, earliest effective block, current).
    /// Finalisation removes the entire bounded history in one write.
    #[pallet::storage]
    pub type OrderRowOwners<T: Config> =
        StorageMap<_, Blake2_128Concat, u64, RowOwnersOf<T>, ValueQuery>;

    /// Solved orders in finalisation order, storing (order id, first sweep block).
    #[pallet::storage]
    pub type AnswerCleanupQueue<T: Config> =
        StorageMap<_, Twox64Concat, u64, (u64, BlockNumberFor<T>)>;

    /// Next insertion and removal positions for retained winner payloads.
    #[pallet::storage]
    pub type AnswerCleanupCounter<T: Config> =
        StorageValue<_, types::CleanupQueueCounter, ValueQuery>;

    #[pallet::event]
    #[pallet::generate_deposit(pub(super) fn deposit_event)]
    pub enum Event<T: Config> {
        SolverRegistered {
            who: T::AccountId,
            solver_type: types::MinerType,
        },
        SolverDeregistered {
            who: T::AccountId,
        },
        JobSpecRegistered {
            spec_id: T::Hash,
            builder: T::AccountId,
        },
        JobProposed {
            order_id: u64,
            spec_id: T::Hash,
            proposer: T::AccountId,
            reward: BalanceOf<T>,
            deadline_blocks: BlockNumberFor<T>,
            block_wait: BlockNumberFor<T>,
        },
        SolutionAccepted {
            order_id: u64,
            solver: T::AccountId,
            energy_milli: i64,
            diversity_milli: u32,
        },
        FirstSolutionReceived {
            order_id: u64,
            solver: T::AccountId,
            effective_expiry: BlockNumberFor<T>,
        },
        BlockWaitStarted {
            order_id: u64,
            first_solution_at: BlockNumberFor<T>,
            closes_at: BlockNumberFor<T>,
        },
        FrontRunnerChanged {
            order_id: u64,
            solver: T::AccountId,
            energy_milli: i64,
        },
        OrderExpired {
            order_id: u64,
        },
        RewardClaimed {
            order_id: u64,
            solver: T::AccountId,
            amount: BalanceOf<T>,
        },
        RewardReclaimed {
            order_id: u64,
            proposer: T::AccountId,
            amount: BalanceOf<T>,
        },
        OrderClosed {
            order_id: u64,
            successful: bool,
        },
        ResultPurged {
            order_id: u64,
        },
        /// Final delivery payload for off-chain consumers.
        ///
        /// The event always emits a winners list rather than a single-vs-multi
        /// enum. A single winner is encoded as `winners.len() == 1`, which
        /// keeps the external contract stable across all reward-resolution
        /// modes.
        ResultReady {
            order_id: u64,
            endpoint: BoundedVec<u8, ConstU32<256>>,
            winners: WinnerSummariesOf<T>,
        },
        PayeeRequirementSet {
            order_id: u64,
            chain_id: u64,
        },
        SolutionPayeeSet {
            order_id: u64,
            solver: T::AccountId,
            payee: Option<types::WinnerPayee>,
        },
        /// The order's reward moved from the proposer into its escrow account.
        EscrowFunded {
            order_id: u64,
            escrow: T::AccountId,
            amount: BalanceOf<T>,
        },
        /// The order closed and its escrow account was emptied: `to_proposer`
        /// went back to the proposer and the rest to the paid winners.
        EscrowReleased {
            order_id: u64,
            escrow: T::AccountId,
            to_proposer: BalanceOf<T>,
        },
        /// The order was pruned and its storage deposit unreserved (W3-006):
        /// `amount` is what was actually returned to the proposer.
        OrderDepositReleased {
            order_id: u64,
            proposer: T::AccountId,
            amount: BalanceOf<T>,
        },
        /// A solver committed to an answer on an order (W3-001), or replaced
        /// its commitment: `commit_block` is the effective time its reveal
        /// will carry.
        AnswerCommitted {
            order_id: u64,
            solver: T::AccountId,
            commitment: sp_core::H256,
            commit_block: BlockNumberFor<T>,
        },
        /// A revealed answer took `answer` from a solver whose submission of it
        /// was effective later (W3-001): `evicted`'s accepted solution, payee
        /// and ranking entry are removed, and `by` is ranked at its own
        /// energy.
        SolutionEvicted {
            order_id: u64,
            evicted: T::AccountId,
            by: T::AccountId,
            answer: sp_core::H256,
        },
        /// The order held `MAX_SOLVERS_PER_OPEN_ORDER` solvers and a new solver
        /// ranked strictly better than the worst of them (W3-001 cap
        /// displacement, owner decision E2): `displaced`'s accepted solution,
        /// payee and answer-index entry are removed and `by` takes its slot.
        SolutionDisplaced {
            order_id: u64,
            displaced: T::AccountId,
            by: T::AccountId,
        },
    }

    #[pallet::error]
    pub enum Error<T> {
        SolverAlreadyRegistered,
        SolverNotRegistered,
        JobSpecAlreadyExists,
        JobSpecNotFound,
        OrderNotFound,
        OrderNotOpen,
        NotEligibleSolver,
        InvalidSpinValues,
        SolutionLengthMismatch,
        InsufficientEnergy,
        InsufficientDiversity,
        InsufficientSolutions,
        NoSolutionsSubmitted,
        RewardTooLow,
        TooManySolutions,
        OrderLimitReached,
        InvalidDeliveryMode,
        InvalidTopology,
        InvalidRewardResolution,
        EmptyBidCriteria,
        DeadlineTooLong,
        BlockWaitTooLong,
        OrderNotExpired,
        NotProposer,
        // Retained for stable error indices; settlement is permissionless.
        NotWinner,
        AlreadyClaimed,
        NoSolutionsAccepted,
        ResultNotFound,
        ResultTtlNotElapsed,
        /// A positive diversity floor cannot be paired with an explicit
        /// solution minimum below two. `None` remains valid because it
        /// selects every valid submitted solution.
        InvalidDiversityConfig,
        /// A solver may replace its accepted payload only with a better one: a
        /// lower energy, or an equal energy revealed from an earlier
        /// commitment (W3-001).
        SolutionNotImproved,
        /// The order's escrow account does not hold its reward; the order is
        /// kept and nothing is paid.
        RewardReserveMissing,
        InvalidPayeeChain,
        PayeeRequired,
        InvalidPayee,
        PayeeChainMismatch,
        /// A referenced program is absent from the configured source.
        VmProgramNotFound,
        /// A referenced program cannot be decoded.
        VmBadBytecode,
        /// Retired (QUI-2516): registration no longer re-runs the checker; it
        /// checks only that a referenced program exists and decodes. Kept so
        /// no error index moves.
        VmVerificationFailed,
        /// The transform must return exactly one integer vector.
        VmOutputType,
        /// The transformed vector must preserve the input spin count.
        VmOutputLength,
        /// Every transformed spin must be minus one or plus one.
        VmOutputSpin,
        /// The transform faulted during execution.
        VmExecutionFailed,
        /// The aggregate submission step budget was exhausted.
        VmStepLimitExceeded,
        /// The transform exceeded the per-execution memory bound.
        VmMemoryLimitExceeded,
        /// An open order already holds the maximum number of distinct solvers
        /// (`MAX_SOLVERS_PER_OPEN_ORDER`), and this new solver does not rank
        /// strictly better than the worst of them by the full rank key
        /// `(energy, effective_at, seq)`; a tie goes to the incumbent (W3-001
        /// cap displacement). A reveal refused here leaves its commitment
        /// unrevealed.
        OrderSolverCapReached,
        /// The reward is not spendable from the proposer's balance: it is
        /// unavailable, frozen (for example vesting), or would leave the
        /// proposer below the existential deposit.
        RewardNotSpendable,
        /// Every valid row belongs to another solver at an earlier or equal
        /// effective block. Global flips and changes to isolated spins count
        /// as the same row. Partial overlaps drop only the shared rows.
        /// An earlier commitment can take over a row on reveal.
        DuplicateAnswer,
        /// The proposer cannot reserve the order's storage deposit (W3-006).
        DepositNotAvailable,
        /// `deadline_blocks` is 0 (W3-006) or below `MinBlockWait` (W3-001).
        DeadlineTooShort,
        /// `block_wait` is below `MinBlockWait` (W3-001).
        BlockWaitTooShort,
        /// The solver has no outstanding commitment on this order (W3-001).
        CommitmentNotFound,
        /// A commitment can be revealed only in a later block than it was
        /// made in (W3-001).
        RevealTooEarly,
        /// The revealed solutions, payee and salt do not match the commitment
        /// (W3-001).
        CommitmentMismatch,
    }

    #[pallet::call]
    impl<T: Config> Pallet<T> {
        #[pallet::call_index(0)]
        #[pallet::weight(<T as Config>::WeightInfo::register_solver().saturating_add(weights::solver_deposit_weight::<T>()))]
        pub fn register_solver(
            origin: OriginFor<T>,
            solver_type: types::MinerType,
        ) -> DispatchResult {
            let who = ensure_signed(origin)?;
            ensure!(
                !Solvers::<T>::contains_key(&who),
                Error::<T>::SolverAlreadyRegistered
            );

            // Refundable ED deposit makes each registered identity cost funds.
            T::Currency::reserve(&who, T::Currency::minimum_balance())?;

            Solvers::<T>::insert(
                &who,
                SolverInfoOf::<T> {
                    account: who.clone(),
                    solver_type,
                    registered_at: frame_system::Pallet::<T>::block_number(),
                    solutions_submitted: 0,
                    rewards_earned: BalanceOf::<T>::default(),
                },
            );

            Self::deposit_event(Event::SolverRegistered { who, solver_type });
            Ok(())
        }

        #[pallet::call_index(1)]
        #[pallet::weight(<T as Config>::WeightInfo::deregister_solver().saturating_add(weights::solver_deposit_weight::<T>()))]
        pub fn deregister_solver(origin: OriginFor<T>) -> DispatchResult {
            let who = ensure_signed(origin)?;
            ensure!(
                Solvers::<T>::contains_key(&who),
                Error::<T>::SolverNotRegistered
            );
            Solvers::<T>::remove(&who);
            let _ = T::Currency::unreserve(&who, T::Currency::minimum_balance());
            Self::deposit_event(Event::SolverDeregistered { who });
            Ok(())
        }

        #[pallet::call_index(2)]
        #[pallet::weight(<T as Config>::WeightInfo::register_job_spec().saturating_add(
            T::VmProgramValidationWeight::get().saturating_mul(
                u64::from(validation_program.is_some()) + u64::from(transform_program.is_some())
            )
        ))]
        /// Register a team-controlled job spec.
        ///
        /// This is root-only because registered specs are intended to be
        /// blessed protocol/team templates. The builder is explicit because a
        /// sudo-dispatched call reaches this pallet as `Root`, not as the sudo
        /// account's signed origin.
        ///
        /// Store the transform program first from a team-controlled account and
        /// verify its ownership before registering the spec. Ownership belongs to
        /// the first storer; another account can front-run the team's store.
        /// The owner can remove the program, stalling every submission to the spec
        /// until someone re-stores the same bytes. Recovery is permissionless.
        /// Submitters receive `VmProgramNotFound`, pay base plus lookup weight,
        /// and leave submission storage and events unchanged; no VM steps execute.
        /// QUI-2158 tracks reference-count refusal in pallet-xqvm or copying bytes
        /// into mempool storage at registration. It must be closed or explicitly
        /// accepted before mainnet launch.
        pub fn register_job_spec(
            origin: OriginFor<T>,
            builder: T::AccountId,
            name: BoundedVec<u8, ConstU32<128>>,
            formulation: types::Formulation,
            validation_program: Option<T::Hash>,
            transform_program: Option<T::Hash>,
        ) -> DispatchResult {
            ensure_root(origin)?;
            Self::insert_job_spec(
                builder,
                name,
                formulation,
                validation_program,
                transform_program,
                frame_system::Pallet::<T>::block_number(),
                true,
            )?;
            Ok(())
        }

        #[pallet::call_index(3)]
        #[pallet::weight({
            let (bid_miners, bid_types) = Pallet::<T>::bid_dimensions(&mode);
            <T as Config>::WeightInfo::propose_job(
                ising_params.nodes.len() as u32,
                ising_params.edges.len() as u32,
                bid_miners,
                bid_types,
            )
        })]
        pub fn propose_job(
            origin: OriginFor<T>,
            spec_id: T::Hash,
            ising_params: IsingParamsOf<T>,
            reward: BalanceOf<T>,
            mode: JobModeOf<T>,
            resolution: types::RewardResolution,
            deadline_blocks: BlockNumberFor<T>,
            block_wait: BlockNumberFor<T>,
            delivery: types::ResultDelivery,
        ) -> DispatchResult {
            let proposer = ensure_signed(origin)?;
            Self::do_propose_job(
                proposer,
                spec_id,
                ising_params,
                reward,
                mode,
                resolution,
                deadline_blocks,
                block_wait,
                delivery,
            )
            .map(|_| ())
        }

        /// Submit a first solution or a strictly lower-energy replacement.
        /// Equal/worse submissions leave the accepted payload and ranking unchanged.
        #[pallet::call_index(4)]
        #[pallet::weight(
            // The stored topology and VM-transformed output dimensions are not
            // safely available from the encoded call before dispatch. Charge
            // the configured maxima; the benchmark still exposes all three
            // dimensions so a future call format or VM weight contract can
            // pass exact values without changing WeightInfo again.
            // Reserve the aggregate VM cap before admission; refund VM work
            // to consumed steps on success and failure. Scoring stays bounded
            // by these configured maxima until separately rebenchmarked.
            <T as Config>::WeightInfo::submit_solution(
                T::MaxNodes::get(),
                T::MaxEdges::get(),
                T::MaxSolutions::get(),
            ).saturating_add(Pallet::<T>::transform_weight(T::MaxTransformStepsPerSubmission::get(), true))
        )]
        pub fn submit_solution(
            origin: OriginFor<T>,
            order_id: u64,
            solutions: SolutionsOf<T>,
        ) -> DispatchResultWithPostInfo {
            Self::do_submit_solution(ensure_signed(origin)?, order_id, solutions, None)
        }

        /// Settle an expired solved order. Any signed account may call; rewards
        /// go only to the selected solvers, with no bounty for the caller.
        #[pallet::call_index(5)]
        #[pallet::weight(weights::claim_reward_call_weight::<T>())]
        pub fn claim_reward(origin: OriginFor<T>, order_id: u64) -> DispatchResultWithPostInfo {
            let _caller = ensure_signed(origin)?;
            let mut order = JobOrders::<T>::get(order_id).ok_or(Error::<T>::OrderNotFound)?;
            let spec = JobSpecs::<T>::get(order.spec_id).ok_or(Error::<T>::JobSpecNotFound)?;
            // W3-006: settle a due order without waiting for the expiry queue.
            if Self::is_due(&order) {
                ensure!(order.solution_count > 0, Error::<T>::NoSolutionsAccepted);
                Self::finalise_due(order_id, &order);
                // Continue from the finalised (`Expired`) record.
                order = JobOrders::<T>::get(order_id).ok_or(Error::<T>::OrderNotFound)?;
            }
            ensure!(
                order.status != types::OrderStatus::Closed,
                Error::<T>::AlreadyClaimed
            );
            ensure!(
                order.status == types::OrderStatus::Expired,
                Error::<T>::OrderNotExpired
            );
            ensure!(order.solution_count > 0, Error::<T>::NoSolutionsAccepted);

            let payouts = Self::compute_payouts(order_id, &order)?;
            let winners = Self::winner_summaries_from_payouts(&payouts);
            T::VM::validate_result(
                &order.spec_id,
                spec.validation_program.as_ref(),
                spec.transform_program.as_ref(),
                winners.as_slice(),
            )?;

            let escrow = Self::escrow_account(order_id);
            ensure!(
                T::Currency::free_balance(&escrow) >= order.reward,
                Error::<T>::RewardReserveMissing
            );
            // Do not let a reaped recipient with a sub-ED share revert every
            // other winner's payment: sub-ED shares are skipped and return to
            // the proposer with the rest of the remainder (or, when the
            // proposer cannot receive it, go to rank 0; see below).
            let minimum = T::Currency::minimum_balance();
            let mut paid: Vec<(T::AccountId, BalanceOf<T>)> = payouts
                .iter()
                .map(|(winner, payout, _)| (winner.clone(), (*payout).saturated_into()))
                .filter(|(_, payout): &(T::AccountId, BalanceOf<T>)| *payout >= minimum)
                .collect();
            let paid_total = paid
                .iter()
                .fold(BalanceOf::<T>::zero(), |total, (_, payout)| {
                    total.saturating_add(*payout)
                });
            let remainder = order.reward.saturating_sub(paid_total);
            // The remainder goes back first. While a winner share is still due
            // the escrow keeps at least that share (every paid share is >= ED),
            // so KeepAlive holds; with nothing to pay it is a full release.
            // A proposer who reaped their own account cannot receive a sub-ED
            // remainder. Then it is added to rank 0's payout instead, so nothing
            // is burned and no winner's payment is reverted. Rank 0 holds the
            // largest share, so it is paid (and first in `paid`) whenever any
            // winner is; with no winner paid the remainder is the whole reward
            // (>= MinReward >= ED), which the proposer can always receive.
            let mut to_proposer = BalanceOf::<T>::zero();
            if !remainder.is_zero() {
                let proposer_can_receive =
                    remainder >= minimum || !T::Currency::total_balance(&order.proposer).is_zero();
                if proposer_can_receive {
                    let requirement = if paid.is_empty() {
                        AllowDeath
                    } else {
                        KeepAlive
                    };
                    T::Currency::transfer(&escrow, &order.proposer, remainder, requirement)?;
                    to_proposer = remainder;
                } else if let Some((_, rank_zero)) = paid.first_mut() {
                    *rank_zero = rank_zero.saturating_add(remainder);
                }
            }

            for (winner, payout) in &paid {
                let payout = *payout;
                // The last payout leaves the escrow at zero and reaps it.
                T::Currency::transfer(&escrow, winner, payout, AllowDeath)?;
                Solvers::<T>::mutate(winner, |maybe_solver| {
                    if let Some(solver) = maybe_solver {
                        solver.rewards_earned = solver.rewards_earned.saturating_add(payout);
                    }
                });
                Self::deposit_event(Event::RewardClaimed {
                    order_id,
                    solver: winner.clone(),
                    amount: payout,
                });
            }

            Self::deposit_event(Event::EscrowReleased {
                order_id,
                escrow,
                to_proposer,
            });

            order.status = types::OrderStatus::Closed;
            JobOrders::<T>::insert(order_id, &order);
            OpenOrders::<T>::remove(order_id);
            Self::release_proposer_slot(&order.proposer, order_id);
            Self::schedule_order_pruning(order_id);
            JobSpecs::<T>::mutate(order.spec_id, |maybe_spec| {
                if let Some(spec) = maybe_spec {
                    spec.successful_orders = spec.successful_orders.saturating_add(1);
                }
            });

            Self::deposit_event(Event::OrderClosed {
                order_id,
                successful: true,
            });
            Ok(().into())
        }

        #[pallet::call_index(6)]
        #[pallet::weight(weights::reclaim_order_call_weight::<T>())]
        pub fn reclaim_order(origin: OriginFor<T>, order_id: u64) -> DispatchResultWithPostInfo {
            let caller = ensure_signed(origin)?;
            let mut order = JobOrders::<T>::get(order_id).ok_or(Error::<T>::OrderNotFound)?;
            ensure!(order.proposer == caller, Error::<T>::NotProposer);
            // W3-006: finalise a due order here instead of waiting for the
            // expiry queue. Finalisation auto-closes an unsolved order (B4b),
            // refund included: that is the reclaim, so return `Ok` and keep it.
            if Self::is_due(&order) {
                ensure!(order.solution_count == 0, Error::<T>::NoSolutionsAccepted);
                Self::finalise_due(order_id, &order);
                order = JobOrders::<T>::get(order_id).ok_or(Error::<T>::OrderNotFound)?;
                if order.status == types::OrderStatus::Closed {
                    return Ok(().into());
                }
            }
            ensure!(
                order.status != types::OrderStatus::Closed,
                Error::<T>::AlreadyClaimed
            );
            ensure!(
                order.status == types::OrderStatus::Expired,
                Error::<T>::OrderNotExpired
            );
            ensure!(order.solution_count == 0, Error::<T>::NoSolutionsAccepted);

            let escrow = Self::escrow_account(order_id);
            ensure!(
                T::Currency::free_balance(&escrow) >= order.reward,
                Error::<T>::RewardReserveMissing
            );
            // The whole reward (>= MinReward >= ED) goes back and reaps the escrow.
            T::Currency::transfer(&escrow, &caller, order.reward, AllowDeath)?;
            Self::deposit_event(Event::EscrowReleased {
                order_id,
                escrow,
                to_proposer: order.reward,
            });

            order.status = types::OrderStatus::Closed;
            JobOrders::<T>::insert(order_id, &order);
            OpenOrders::<T>::remove(order_id);
            Self::release_proposer_slot(&order.proposer, order_id);
            Self::schedule_order_pruning(order_id);

            Self::deposit_event(Event::RewardReclaimed {
                order_id,
                proposer: caller,
                amount: order.reward,
            });
            Self::deposit_event(Event::OrderClosed {
                order_id,
                successful: false,
            });
            Ok(().into())
        }

        #[pallet::call_index(7)]
        #[pallet::weight(<T as Config>::WeightInfo::purge_result())]
        pub fn purge_result(origin: OriginFor<T>, order_id: u64) -> DispatchResult {
            let _caller = ensure_signed(origin)?;
            // TODO: Revisit whether result cleanup should stay permissionless or
            // be restricted to the proposer and/or another explicit role.
            let stored = OrderResults::<T>::get(order_id).ok_or(Error::<T>::ResultNotFound)?;
            let now = frame_system::Pallet::<T>::block_number();
            let purge_at = stored.settled_at.saturating_add(T::ResultTtlBlocks::get());
            ensure!(now >= purge_at, Error::<T>::ResultTtlNotElapsed);

            OrderResults::<T>::remove(order_id);
            Self::deposit_event(Event::ResultPurged { order_id });
            Ok(())
        }

        /// Native proposal with an immutable destination-metadata requirement.
        /// This neither activates EVM payment nor changes native funding/closure.
        #[pallet::call_index(8)]
        #[pallet::weight({
            let (b, t) = Pallet::<T>::bid_dimensions(&mode);
            <T as Config>::WeightInfo::propose_job_with_payee_requirement(
                ising_params.nodes.len() as u32, ising_params.edges.len() as u32, b, t)
        })]
        pub fn propose_job_with_payee_requirement(
            origin: OriginFor<T>,
            spec_id: T::Hash,
            ising_params: IsingParamsOf<T>,
            reward: BalanceOf<T>,
            mode: JobModeOf<T>,
            resolution: types::RewardResolution,
            deadline_blocks: BlockNumberFor<T>,
            block_wait: BlockNumberFor<T>,
            delivery: types::ResultDelivery,
            required_chain_id: u64,
        ) -> DispatchResult {
            let proposer = ensure_signed(origin)?;
            ensure!(required_chain_id != 0, Error::<T>::InvalidPayeeChain);
            let order_id = Self::do_propose_job(
                proposer,
                spec_id,
                ising_params,
                reward,
                mode,
                resolution,
                deadline_blocks,
                block_wait,
                delivery,
            )?;
            OrderPayeeRequirements::<T>::insert(order_id, required_chain_id);
            Self::deposit_event(Event::PayeeRequirementSet {
                order_id,
                chain_id: required_chain_id,
            });
            Ok(())
        }

        /// Bind destination metadata to this signed, accepted solution.
        #[pallet::call_index(9)]
        #[pallet::weight(<T as Config>::WeightInfo::submit_solution_with_payee(
            T::MaxNodes::get(), T::MaxEdges::get(), T::MaxSolutions::get())
            .saturating_add(Pallet::<T>::transform_weight(T::MaxTransformStepsPerSubmission::get(), true)))]
        pub fn submit_solution_with_payee(
            origin: OriginFor<T>,
            order_id: u64,
            solutions: SolutionsOf<T>,
            payee: types::WinnerPayee,
        ) -> DispatchResultWithPostInfo {
            Self::do_submit_solution(ensure_signed(origin)?, order_id, solutions, Some(payee))
        }

        /// Commit to an answer before revealing it (W3-001, design §B5 v2).
        ///
        /// `commitment` is `blake2_256` of the SCALE encoding of
        /// `(b"quip-answer-commit-v1", order_id, solver,
        /// blake2_256(SCALE(solutions)), payee, salt)`, where `salt` is 32
        /// random bytes: a low-entropy salt on a small order lets a watcher
        /// brute-force the commitment. Allowed to a registered solver eligible
        /// for the order's mode, while the order is open and not expired.
        /// Committing again replaces the commitment (and its block) in place.
        /// A commitment costs only this call's fee, which prepays its later
        /// deletion: nothing is reserved, refunded or burned, and there is no
        /// cap per order. One still outstanding when the order is finalised is
        /// queued and deleted later in spare block time (`on_idle`),
        /// best-effort. Reveal in a later block, before the order closes
        /// (`block_wait` blocks after its first solution, or at its deadline if
        /// that is sooner): a commitment made k blocks before the close has
        /// k - 1 blocks to reveal in, at least `MinBlockWait - 1` if made when
        /// the order opens. Reveal with a tip; resubmit with a higher tip if a
        /// reveal misses a block.
        #[pallet::call_index(10)]
        #[pallet::weight(weights::commit_answer_call_weight::<T>())]
        pub fn commit_answer(
            origin: OriginFor<T>,
            order_id: u64,
            commitment: sp_core::H256,
        ) -> DispatchResult {
            let solver = ensure_signed(origin)?;
            let info = Solvers::<T>::get(&solver).ok_or(Error::<T>::SolverNotRegistered)?;
            let order = JobOrders::<T>::get(order_id).ok_or(Error::<T>::OrderNotFound)?;
            let now = frame_system::Pallet::<T>::block_number();
            ensure!(
                order.status == types::OrderStatus::Opened
                    && !lifecycle::is_expired(
                        now,
                        order.created_at,
                        order.first_solution_at,
                        &order.timing,
                    ),
                Error::<T>::OrderNotOpen
            );
            ensure!(
                Self::solver_is_eligible(&solver, info.solver_type, &order.mode),
                Error::<T>::NotEligibleSolver
            );
            AnswerCommitments::<T>::insert(
                order_id,
                &solver,
                AnswerCommitmentOf::<T> {
                    commitment,
                    commit_block: now,
                },
            );
            Self::deposit_event(Event::AnswerCommitted {
                order_id,
                solver,
                commitment,
                commit_block: now,
            });
            Ok(())
        }

        /// Reveal a committed answer and submit it (W3-001, design §B5 v2).
        ///
        /// `solutions`, `payee` and `salt` must reproduce the solver's
        /// commitment ([`Pallet::answer_commitment`]), made in an earlier
        /// block. The commitment is consumed -- deleted -- and the solutions
        /// are submitted as `submit_solution` would, but ranked at the
        /// commitment's block (`effective_at`). The reveal takes each row
        /// held from a later effective block. A solver loses its submission
        /// only if its ranking row is taken (`SolutionEvicted`).
        /// A refused reveal leaves its commitment intact.
        #[pallet::call_index(11)]
        #[pallet::weight(<T as Config>::WeightInfo::reveal_solution(
            T::MaxNodes::get(), T::MaxEdges::get(), T::MaxSolutions::get())
            .saturating_add(Pallet::<T>::transform_weight(T::MaxTransformStepsPerSubmission::get(), true)))]
        pub fn reveal_solution(
            origin: OriginFor<T>,
            order_id: u64,
            solutions: SolutionsOf<T>,
            payee: Option<types::WinnerPayee>,
            salt: [u8; 32],
        ) -> DispatchResultWithPostInfo {
            let solver = ensure_signed(origin)?;
            let entry = AnswerCommitments::<T>::get(order_id, &solver)
                .ok_or(Error::<T>::CommitmentNotFound)?;
            ensure!(
                entry.commit_block < frame_system::Pallet::<T>::block_number(),
                Error::<T>::RevealTooEarly
            );
            ensure!(
                Self::answer_commitment(order_id, &solver, &solutions, &payee, &salt)
                    == entry.commitment,
                Error::<T>::CommitmentMismatch
            );
            // Consumed: deleted. A refused submission below rolls the
            // deletion back (the dispatch is transactional).
            AnswerCommitments::<T>::remove(order_id, &solver);
            let base = <T as Config>::WeightInfo::reveal_solution(
                T::MaxNodes::get(),
                T::MaxEdges::get(),
                T::MaxSolutions::get(),
            );
            Self::do_submit(
                solver,
                order_id,
                solutions,
                payee,
                Some(entry.commit_block),
                base,
            )
        }
    }

    #[pallet::hooks]
    impl<T: Config> Hooks<BlockNumberFor<T>> for Pallet<T> {
        /// v5 (W1-012) adds `answer` to `JobSolution` and `RankedSolver` with no
        /// migration (owner O-B2); v6 (W3-001) adds `effective_at` and `seq` to
        /// `JobSolution`, `RankedSolver` and `FrontRunner`, makes the
        /// `OrderAnswers` value an `AnswerOwner` and adds `NextSubmissionSeq`,
        /// again with no migration. That is sound only on a chain without
        /// orders: with orders, their stored solutions, rankings, front runners
        /// and answer index would stop decoding. Such a chain is left untouched
        /// and a warning is logged; under `try-runtime`, `pre_upgrade` refuses
        /// it.
        ///
        /// Precondition: the runtime launches from a fresh genesis (122 on the
        /// reconciled line), and the
        /// mempool is never upgraded in place under live orders. No migration
        /// is written because an existing solution's arrival order (`seq`)
        /// cannot be reconstructed, and clearing live orders instead would be
        /// an economic decision, not a storage one.
        ///
        /// Layout change within v6 (W3-001 rework): `AnswerCommitment` lost its
        /// `deposit` field, `CommitmentCount` is gone, and
        /// `CommitmentCleanupQueue` and `CommitmentCleanupCounter` are new. v6
        /// has not shipped, so no chain holds an entry in the older layout;
        /// under the same fresh-genesis precondition there is nothing to
        /// migrate, and the new queue starts empty.
        fn on_runtime_upgrade() -> Weight {
            let on_chain = StorageVersion::get::<Pallet<T>>();
            if on_chain >= STORAGE_VERSION {
                return T::DbWeight::get().reads(1);
            }
            if JobOrders::<T>::iter_keys().next().is_some() {
                log::warn!(
                    target: "runtime::quantum-compute-mempool",
                    "storage version {on_chain:?} < 6 with existing orders: not upgrading; \
                     the JobSolution/RankedSolver/FrontRunner layouts and the OrderAnswers value \
                     changed, and NextSubmissionSeq was added, without a migration (W1-012, \
                     W3-001), and the \
                     OrderAnswers index starts empty, so orders open before the upgrade detect \
                     duplicates only among answers submitted after it (W1-012); and orders \
                     open before the per-order escrow hold their reward as a reserve on the \
                     proposer, which nothing releases: claim_reward and reclaim_order both \
                     find no escrow (RewardReserveMissing) and the reserve stays stranded \
                     (W1-006)"
                );
                return T::DbWeight::get().reads(2);
            }
            STORAGE_VERSION.put::<Pallet<T>>();
            T::DbWeight::get().reads_writes(2, 1)
        }

        /// Fail closed (B5b2): a chain below the current storage version that
        /// holds orders cannot be upgraded without a migration (see
        /// `on_runtime_upgrade`).
        #[cfg(feature = "try-runtime")]
        fn pre_upgrade() -> Result<Vec<u8>, sp_runtime::TryRuntimeError> {
            let on_chain = StorageVersion::get::<Pallet<T>>();
            if on_chain < STORAGE_VERSION && JobOrders::<T>::iter_keys().next().is_some() {
                return Err(
                    "quantum-compute-mempool: storage version below 6 with existing orders; \
                     the W1-012/W3-001 layouts changed without a migration"
                        .into(),
                );
            }
            Ok(Vec::new())
        }

        fn integrity_test() {
            assert!(
                types::MAX_SOLVERS_PER_OPEN_ORDER.saturating_mul(T::MaxSolutions::get())
                    <= types::MAX_ORDER_ROWS,
                "every live submission must fit in the row registry"
            );
            weights::check_claim_reward_weight::<T>();
            assert!(
                T::OrderRetentionBlocks::get() >= T::ResultTtlBlocks::get(),
                "order retention must cover the poll-result TTL"
            );
            assert!(
                !T::OrderRetentionBlocks::get().is_zero(),
                "order retention must be positive"
            );
            // W1-006: propose_job's KeepAlive transfer of `reward >= MinReward`
            // is what creates the order's escrow account, and settlement relies
            // on a full-reward release to the proposer being receivable.
            assert!(
                T::MinReward::get() >= T::Currency::minimum_balance(),
                "MinReward must be at least the existential deposit"
            );
            // W3-001 rework: a zero cap would never drain the cleanup queue.
            assert!(
                T::MaxCommitmentCleanupPerBlock::get() >= 1,
                "MaxCommitmentCleanupPerBlock must be at least 1"
            );
            // W3-001 rework: with a `block_wait` of 0 a first solution could
            // expire an order in the block of earlier commitments, and the
            // cleanup's `clear_prefix` would miss those overlay keys.
            assert!(
                !T::MinBlockWait::get().is_zero(),
                "MinBlockWait must be at least 1"
            );
            // W3-001 C3: an order's deadline must be able to cover it.
            assert!(
                T::MinBlockWait::get() <= T::MaxDeadlineBlocks::get(),
                "MinBlockWait must not exceed MaxDeadlineBlocks"
            );
            // W3-001: an order must be able to take its shortest block wait.
            assert!(
                T::MinBlockWait::get() <= T::MaxBlockWait::get(),
                "MinBlockWait must not exceed MaxBlockWait"
            );
        }

        /// Finalise the orders whose effective expiry is at or before `now`.
        ///
        /// Work is bounded by `MAX_FINALISED_ORDERS_PER_BLOCK`. Overflow
        /// shares capacity with later due buckets while the head progresses.
        /// Delete queued orders' leftover commitments in the block's spare
        /// weight (W3-001 rework).
        fn on_idle(now: BlockNumberFor<T>, remaining: Weight) -> Weight {
            Self::cleanup_commitments(now, remaining)
        }

        fn on_initialize(now: BlockNumberFor<T>) -> Weight {
            let swept = Self::sweep_answers(now);
            let (finalised, buckets_visited) = Self::finalise_expired_orders(now);
            let (pruned, prune_buckets) = Self::prune_closed_orders(now);
            weights::on_initialize_weight::<T>(
                finalised.solved,
                finalised.unsolved,
                buckets_visited,
                pruned.solved,
                pruned.unsolved,
                prune_buckets,
                swept,
            )
        }
    }

    impl<T: Config> Pallet<T> {
        /// Return the bounded canonical default plain Ising spec name.
        ///
        /// This is the `name` component of the canonical tuple documented on
        /// `DEFAULT_ISING_SPEC_NAME`.
        pub fn default_ising_spec_name() -> BoundedVec<u8, ConstU32<128>> {
            BoundedVec::try_from(DEFAULT_ISING_SPEC_NAME.to_vec())
                .expect("default Ising spec name is within bound")
        }

        /// Derive the canonical default plain Ising job spec id.
        ///
        /// The hash input is exactly the SCALE-encoded tuple:
        /// `(b"plain-ising-v1", Formulation::Ising, None, None)`.
        pub fn default_ising_spec_id() -> T::Hash {
            Self::job_spec_id(
                &Self::default_ising_spec_name(),
                types::Formulation::Ising,
                None,
                None,
            )
        }

        /// Read a persisted poll result without exposing raw storage access as
        /// the pallet’s external contract.
        pub fn result_for_order(order_id: u64) -> Option<StoredResultOf<T>> {
            OrderResults::<T>::get(order_id)
        }

        pub fn job_order(order_id: u64) -> Option<JobOrderOf<T>> {
            JobOrders::<T>::get(order_id)
        }

        pub fn order_top_solvers(
            order_id: u64,
        ) -> Vec<types::RankedSolver<T::AccountId, BlockNumberFor<T>>> {
            OrderTopSolvers::<T>::get(order_id).to_vec()
        }

        /// One page of open order ids (Aeon QUIP-15, residual R7). It reads at
        /// most `limit` (capped at `MAX_OPEN_ORDER_PAGE`) keys of `OpenOrders`,
        /// in storage order, starting strictly after `start_after`'s storage
        /// key (which need not exist any more), and decodes each key's order to
        /// drop stale or expired entries. It also stops after the order that
        /// brings the encoded bytes read to `MAX_OPEN_ORDER_PAGE_BYTES`. No full
        /// scan and no sort: the work is bounded by both limits whatever the
        /// index size. See `types::OpenOrderPage`.
        pub fn open_order_ids(start_after: Option<u64>, limit: u32) -> types::OpenOrderPage {
            Self::open_order_ids_within(start_after, limit, types::MAX_OPEN_ORDER_PAGE_BYTES)
        }

        /// [`Self::open_order_ids`] with `byte_budget` in place of
        /// `MAX_OPEN_ORDER_PAGE_BYTES`, so tests can reach the budget with the
        /// mock's small orders. Each order is read once, raw, so its encoded
        /// size is counted exactly, then decoded from those bytes.
        pub(crate) fn open_order_ids_within(
            start_after: Option<u64>,
            limit: u32,
            byte_budget: u32,
        ) -> types::OpenOrderPage {
            let limit = limit.min(types::MAX_OPEN_ORDER_PAGE) as usize;
            if limit == 0 {
                return types::OpenOrderPage {
                    ids: Vec::new(),
                    next: None,
                };
            }

            let keys = match start_after {
                Some(cursor) => {
                    OpenOrders::<T>::iter_keys_from(OpenOrders::<T>::hashed_key_for(cursor))
                }
                None => OpenOrders::<T>::iter_keys(),
            };
            let now = frame_system::Pallet::<T>::block_number();
            let mut ids = Vec::new();
            let mut read = 0usize;
            let mut bytes = 0usize;
            let mut over_budget = false;
            let mut last = None;
            for order_id in keys.take(limit) {
                read += 1;
                last = Some(order_id);
                #[cfg(test)]
                crate::OPEN_ORDER_DECODES.with(|count| count.set(count.get() + 1));
                let raw = sp_io::storage::get(&JobOrders::<T>::hashed_key_for(order_id));
                bytes = bytes.saturating_add(raw.as_ref().map_or(0, |raw| raw.len()));
                let order = raw.and_then(|raw| JobOrderOf::<T>::decode(&mut &raw[..]).ok());
                let live = order.is_some_and(|order| {
                    order.status == types::OrderStatus::Opened
                        && !lifecycle::is_expired(
                            now,
                            order.created_at,
                            order.first_solution_at,
                            &order.timing,
                        )
                });
                if live {
                    ids.push(order_id);
                }
                if bytes >= byte_budget as usize {
                    over_budget = true;
                    break;
                }
            }
            types::OpenOrderPage {
                ids,
                next: if read == limit || over_budget {
                    last
                } else {
                    None
                },
            }
        }

        /// Derive the storage key hash for a job spec tuple.
        ///
        /// All spec registration paths use this helper so genesis
        /// and the root extrinsic agree on `spec_id` derivation.
        fn job_spec_id(
            name: &BoundedVec<u8, ConstU32<128>>,
            formulation: types::Formulation,
            validation_program: Option<T::Hash>,
            transform_program: Option<T::Hash>,
        ) -> T::Hash {
            T::Hashing::hash_of(&(
                name.clone(),
                formulation,
                validation_program,
                transform_program,
            ))
        }

        /// Insert the canonical default plain Ising spec.
        ///
        /// `builder` is stored as attribution on the resulting `JobSpec`.
        /// `emit_event` is `false` for genesis and `true` only when
        /// this helper is reused by an extrinsic path.
        fn insert_default_ising_spec(
            builder: T::AccountId,
            emit_event: bool,
        ) -> Result<T::Hash, DispatchError> {
            Self::insert_job_spec(
                builder,
                Self::default_ising_spec_name(),
                types::Formulation::Ising,
                None,
                None,
                frame_system::Pallet::<T>::block_number(),
                emit_event,
            )
        }

        /// Validate and insert a job spec with consistent duplicate handling.
        ///
        /// This is the single write path for job specs. It computes the
        /// `spec_id`, rejects duplicates, asks the VM to validate referenced
        /// programs, writes `JobSpecs`, and optionally emits
        /// `JobSpecRegistered`.
        fn insert_job_spec(
            builder: T::AccountId,
            name: BoundedVec<u8, ConstU32<128>>,
            formulation: types::Formulation,
            validation_program: Option<T::Hash>,
            transform_program: Option<T::Hash>,
            registered_at: BlockNumberFor<T>,
            emit_event: bool,
        ) -> Result<T::Hash, DispatchError> {
            let spec_id =
                Self::job_spec_id(&name, formulation, validation_program, transform_program);
            ensure!(
                !JobSpecs::<T>::contains_key(&spec_id),
                Error::<T>::JobSpecAlreadyExists
            );
            T::VM::validate_programs(validation_program.as_ref(), transform_program.as_ref())?;

            JobSpecs::<T>::insert(
                spec_id,
                JobSpecOf::<T> {
                    builder: builder.clone(),
                    name,
                    formulation,
                    validation_program,
                    transform_program,
                    registered_at,
                    total_orders: 0,
                    successful_orders: 0,
                },
            );

            if emit_event {
                Self::deposit_event(Event::JobSpecRegistered { spec_id, builder });
            }
            Ok(spec_id)
        }

        /// Delete the index key after its last successful native closure.
        /// Called inside the dispatch storage transaction, after funds settle.
        fn release_proposer_slot(proposer: &T::AccountId, order_id: u64) {
            ProposerOrders::<T>::mutate_exists(proposer, |maybe_ids| {
                if let Some(ids) = maybe_ids {
                    ids.retain(|id| *id != order_id);
                    if ids.is_empty() {
                        *maybe_ids = None;
                    }
                }
            });
        }

        #[allow(clippy::too_many_arguments)]
        fn do_propose_job(
            proposer: T::AccountId,
            spec_id: T::Hash,
            ising_params: IsingParamsOf<T>,
            reward: BalanceOf<T>,
            mode: JobModeOf<T>,
            resolution: types::RewardResolution,
            deadline_blocks: BlockNumberFor<T>,
            block_wait: BlockNumberFor<T>,
            delivery: types::ResultDelivery,
        ) -> Result<u64, DispatchError> {
            ensure!(reward >= T::MinReward::get(), Error::<T>::RewardTooLow);
            // W3-006: an order is due no earlier than the block after it was
            // proposed, so its expiry bucket is derivable from it (`bucket_of`).
            ensure!(!deadline_blocks.is_zero(), Error::<T>::DeadlineTooShort);
            // W3-001 C3: nor sooner than the shortest block wait, so a
            // commitment made in the proposal block has at least
            // `MinBlockWait - 1` later blocks to reveal in.
            ensure!(
                deadline_blocks >= T::MinBlockWait::get(),
                Error::<T>::DeadlineTooShort
            );
            ensure!(
                deadline_blocks <= T::MaxDeadlineBlocks::get(),
                Error::<T>::DeadlineTooLong
            );
            ensure!(
                block_wait >= T::MinBlockWait::get(),
                Error::<T>::BlockWaitTooShort
            );
            ensure!(
                block_wait <= T::MaxBlockWait::get(),
                Error::<T>::BlockWaitTooLong
            );
            ensure!(
                JobSpecs::<T>::contains_key(&spec_id),
                Error::<T>::JobSpecNotFound
            );

            if let Some(min_solutions) = ising_params.min_solutions {
                ensure!(
                    min_solutions <= T::MaxSolutions::get(),
                    Error::<T>::TooManySolutions
                );
            }
            if ising_params.min_diversity_milli.unwrap_or(0) > 0 {
                ensure!(
                    ising_params
                        .min_solutions
                        .is_none_or(|min_solutions| min_solutions >= 2),
                    Error::<T>::InvalidDiversityConfig
                );
            }

            ensure!(
                quantum_validation::validate_topology_consistency(
                    ising_params.nodes.as_slice(),
                    ising_params.edges.as_slice(),
                    ising_params.h_values.as_slice(),
                    ising_params.j_values.as_slice(),
                    None,
                    None,
                )
                .is_empty(),
                Error::<T>::InvalidTopology
            );

            ensure!(
                delivery::validate_delivery_mode(&delivery, &mode),
                Error::<T>::InvalidDeliveryMode
            );
            Self::ensure_valid_mode(&mode)?;
            Self::ensure_valid_resolution(&resolution)?;

            let mut proposer_orders = ProposerOrders::<T>::get(&proposer);
            proposer_orders
                .try_push(NextOrderId::<T>::get())
                .map_err(|_| Error::<T>::OrderLimitReached)?;

            let order_id = NextOrderId::<T>::get();
            // W1-006: move the reward into the order's own escrow account now.
            // The transfer enforces the SDK's spendability rule (total after
            // the transfer must still cover any freeze) and keeps the proposer
            // alive; afterwards nothing the proposer does can shrink or block
            // the reward, because the escrow account has no locks or holds.
            let escrow = Self::escrow_account(order_id);
            T::Currency::transfer(&proposer, &escrow, reward, KeepAlive).map_err(|error| {
                match error {
                    DispatchError::Token(
                        sp_runtime::TokenError::FundsUnavailable
                        | sp_runtime::TokenError::Frozen
                        | sp_runtime::TokenError::NotExpendable,
                    ) => Error::<T>::RewardNotSpendable.into(),
                    other => other,
                }
            })?;
            Self::deposit_event(Event::EscrowFunded {
                order_id,
                escrow,
                amount: reward,
            });
            NextOrderId::<T>::put(order_id.saturating_add(1));

            let created_at = frame_system::Pallet::<T>::block_number();
            let order = JobOrderOf::<T> {
                spec_id,
                proposer: proposer.clone(),
                ising_params,
                reward,
                mode,
                resolution,
                timing: types::OrderTiming {
                    deadline_blocks,
                    block_wait,
                },
                delivery,
                status: types::OrderStatus::Opened,
                created_at,
                first_solution_at: None,
                solution_count: 0,
            };
            // W3-006: the proposer pays for the storage the order keeps until
            // it is pruned. Released, exactly, in `prune_closed_orders`.
            let deposit = Self::order_deposit(&order);
            T::Currency::reserve(&proposer, deposit)
                .map_err(|_| Error::<T>::DepositNotAvailable)?;
            OrderDeposit::<T>::insert(order_id, deposit);
            JobOrders::<T>::insert(order_id, order);
            OpenOrders::<T>::insert(order_id, ());
            Self::schedule_expiry(order_id, created_at.saturating_add(deadline_blocks));
            ProposerOrders::<T>::insert(&proposer, proposer_orders);
            JobSpecs::<T>::mutate(spec_id, |maybe_spec| {
                if let Some(spec) = maybe_spec {
                    spec.total_orders = spec.total_orders.saturating_add(1);
                }
            });

            Self::deposit_event(Event::JobProposed {
                order_id,
                spec_id,
                proposer,
                reward,
                deadline_blocks,
                block_wait,
            });
            Ok(order_id)
        }

        /// A job order's storage deposit (W3-006, design §B4 v2): one item plus
        /// every byte of the order and of the per-order state kept until it is
        /// pruned, each at its bounded maximum -- the ranking
        /// (`OrderTopSolvers`, or `OrderFrontRunner`, whichever is larger), up
        /// to `MAX_SOLVERS_PER_OPEN_ORDER` `OrderPayees` entries (key and
        /// value), `OrderPayeeRequirements`, the `NextSubmissionSeq` counter
        /// (key and value, W3-001), and `OrderResults` for a `CallbackWithPoll`
        /// order.
        pub fn order_deposit(order: &JobOrderOf<T>) -> BalanceOf<T> {
            let ranking =
                TopSolversOf::<T>::max_encoded_len().max(FrontRunnerOf::<T>::max_encoded_len());
            let payee = u64::max_encoded_len()
                .saturating_add(T::AccountId::max_encoded_len())
                .saturating_add(types::WinnerPayee::max_encoded_len());
            let payees = payee.saturating_mul(types::MAX_SOLVERS_PER_OPEN_ORDER as usize);
            let results = if matches!(
                order.delivery,
                types::ResultDelivery::CallbackWithPoll { .. }
            ) {
                StoredResultOf::<T>::max_encoded_len()
            } else {
                0
            };
            // `NextSubmissionSeq`: a `u64` key and a `u32` value (W3-001).
            // The order's answer commitments cost their committers only the
            // fee and are not part of the deposit.
            let seq_counter = u64::max_encoded_len().saturating_add(u32::max_encoded_len());
            let bytes = Self::max_order_size(order)
                .saturating_add(ranking)
                .saturating_add(payees)
                .saturating_add(u64::max_encoded_len())
                .saturating_add(seq_counter)
                .saturating_add(results);
            let bytes: BalanceOf<T> = u32::try_from(bytes).unwrap_or(u32::MAX).into();
            T::OrderDepositPerItem::get()
                .saturating_add(T::OrderDepositPerByte::get().saturating_mul(bytes))
        }

        /// The most bytes `order`'s `JobOrders` record can reach before it is
        /// pruned (W3-006, B4a2). Of its fields only `first_solution_at` grows
        /// after proposal (`None` -> `Some`, on the first accepted solution).
        /// `status` is a fieldless enum, `solution_count`, `created_at` and
        /// `timing` are fixed-width, and the rest are never written after
        /// proposal. The exhaustive pattern below makes a new field a compile
        /// error until it is accounted for here.
        pub fn max_order_size(order: &JobOrderOf<T>) -> usize {
            let types::JobOrder {
                spec_id: _,
                proposer: _,
                ising_params: _,
                reward: _,
                mode: _,
                resolution: _,
                timing: _,
                delivery: _,
                status: _,
                created_at: _,
                first_solution_at,
                solution_count: _,
            } = order;
            order
                .encoded_size()
                .saturating_sub(first_solution_at.encoded_size())
                .saturating_add(Option::<BlockNumberFor<T>>::max_encoded_len())
        }

        /// VM lookup/decode is precharged at its bound; only executed steps
        /// are charged after dispatch, including failed and partial executions.
        pub fn transform_weight(steps: u64, has_program: bool) -> Weight {
            T::VmWeightPerStep::get()
                .saturating_mul(steps)
                .saturating_add(if has_program {
                    T::VmProgramLookupWeight::get()
                } else {
                    Weight::zero()
                })
        }

        fn do_submit_solution(
            solver: T::AccountId,
            order_id: u64,
            solutions: SolutionsOf<T>,
            payee: Option<types::WinnerPayee>,
        ) -> DispatchResultWithPostInfo {
            let base = if payee.is_some() {
                <T as Config>::WeightInfo::submit_solution_with_payee(
                    T::MaxNodes::get(),
                    T::MaxEdges::get(),
                    T::MaxSolutions::get(),
                )
            } else {
                <T as Config>::WeightInfo::submit_solution(
                    T::MaxNodes::get(),
                    T::MaxEdges::get(),
                    T::MaxSolutions::get(),
                )
            };
            Self::do_submit(solver, order_id, solutions, payee, None, base)
        }

        /// Submit `solutions`, charging `base` plus the transform steps run.
        /// `effective_at` is the commitment block of a reveal (W3-001), `None`
        /// for an uncommitted submission.
        fn do_submit(
            solver: T::AccountId,
            order_id: u64,
            solutions: SolutionsOf<T>,
            payee: Option<types::WinnerPayee>,
            effective_at: Option<BlockNumberFor<T>>,
            base: Weight,
        ) -> DispatchResultWithPostInfo {
            use frame_support::dispatch::{DispatchErrorWithPostInfo, Pays, PostDispatchInfo};
            let mut steps = 0;
            let mut has_program = false;
            let result = Self::submit_solution_inner(
                solver,
                order_id,
                solutions,
                payee,
                effective_at,
                &mut steps,
                &mut has_program,
            );
            let post_info = PostDispatchInfo {
                actual_weight: Some(
                    base.saturating_add(Pallet::<T>::transform_weight(steps, has_program)),
                ),
                pays_fee: Pays::Yes,
            };
            result
                .map(|()| post_info)
                .map_err(|error| DispatchErrorWithPostInfo { post_info, error })
        }

        #[allow(clippy::too_many_arguments)]
        fn submit_solution_inner(
            solver: T::AccountId,
            order_id: u64,
            solutions: SolutionsOf<T>,
            payee: Option<types::WinnerPayee>,
            effective_at: Option<BlockNumberFor<T>>,
            vm_steps: &mut u64,
            has_program: &mut bool,
        ) -> DispatchResult {
            let mut solver_info =
                Solvers::<T>::get(&solver).ok_or(Error::<T>::SolverNotRegistered)?;
            ensure!(!solutions.is_empty(), Error::<T>::NoSolutionsSubmitted);

            let mut order = JobOrders::<T>::get(order_id).ok_or(Error::<T>::OrderNotFound)?;
            let spec = JobSpecs::<T>::get(order.spec_id).ok_or(Error::<T>::JobSpecNotFound)?;
            let now = frame_system::Pallet::<T>::block_number();
            ensure!(
                order.status == types::OrderStatus::Opened
                    && !lifecycle::is_expired(
                        now,
                        order.created_at,
                        order.first_solution_at,
                        &order.timing,
                    ),
                Error::<T>::OrderNotOpen
            );

            let required_chain = OrderPayeeRequirements::<T>::get(order_id);
            if let Some(destination) = &payee {
                ensure!(destination.is_valid(), Error::<T>::InvalidPayee);
            }
            if let Some(chain_id) = required_chain {
                let destination = payee.as_ref().ok_or(Error::<T>::PayeeRequired)?;
                ensure!(
                    destination.chain_id() == chain_id,
                    Error::<T>::PayeeChainMismatch
                );
            }

            ensure!(
                Self::solver_is_eligible(&solver, solver_info.solver_type, &order.mode),
                Error::<T>::NotEligibleSolver
            );

            let nodes = order.ising_params.nodes.as_slice();
            let edges = order.ising_params.edges.as_slice();
            let h_values = order.ising_params.h_values.as_slice();
            let j_values = order.ising_params.j_values.as_slice();
            let topology = TopologyIndex::new(nodes, edges).map_err(Self::map_validation_error)?;
            *has_program = spec.transform_program.is_some();
            let outcome = T::VM::transform_solutions(
                &order.spec_id,
                spec.validation_program.as_ref(),
                spec.transform_program.as_ref(),
                &solver,
                solutions
                    .iter()
                    .map(|solution| solution.as_slice().to_vec())
                    .collect(),
            );
            *vm_steps = outcome.steps_used;
            let transformed_solutions = outcome.result?;
            ensure!(
                !transformed_solutions.is_empty(),
                Error::<T>::NoSolutionsSubmitted
            );
            ensure!(
                transformed_solutions.len() <= T::MaxSolutions::get() as usize,
                Error::<T>::TooManySolutions
            );

            let mut valid_solutions: Vec<Vec<i8>> = Vec::new();
            let mut valid_energies: Vec<i64> = Vec::new();

            // A row and its global flip are one answer (O-B3); with h != 0
            // they differ in energy. Each row is scored, filtered and kept as
            // the lower-energy twin (owner decision on flip twins, W3-001), so
            // which twin was submitted -- or committed to -- does not change
            // the stored rows, their energy or the ranking.
            for solution in &transformed_solutions {
                let (energy, flip) =
                    better_flip_energy_indexed(solution.as_slice(), h_values, j_values, &topology)
                        .map_err(Self::map_validation_error)?;
                if let Some(max_energy) = order.ising_params.max_energy_milli {
                    if energy > max_energy {
                        continue;
                    }
                }

                valid_solutions.push(if flip {
                    solution.iter().map(|&spin| spin.saturating_neg()).collect()
                } else {
                    solution.as_slice().to_vec()
                });
                valid_energies.push(energy);
            }

            ensure!(!valid_solutions.is_empty(), Error::<T>::InsufficientEnergy);

            // W1-004: only distinct answers count. Rows with the same canonical
            // form (W1-012) are one answer: identical, global spin flips (owner
            // O-B3, regardless of energy), or differing only in isolated spins
            // -- no field and no non-zero coupling, so no effect on the energy
            // (owner decision 2026-11-22). Each class keeps its lowest-energy
            // member. Everything below -- best answer, solution count,
            // selection and diversity -- works on this distinct set.
            // Isolation is syntactic: a spin with no field whose only couplings
            // are a self-loop or duplicate edges that cancel stays non-isolated
            // (owner, 2026-11-23).
            let canonicalizer = AnswerCanonicalizer::new(h_values, j_values, &topology)
                .map_err(Self::map_validation_error)?;
            let distinct = distinct_solutions(&valid_solutions, &valid_energies, &canonicalizer)
                .map_err(Self::map_validation_error)?;
            // QUI-2812: reserve every distinct row, including those outside
            // the selected subset. Decide all collisions against the same
            // snapshot. A failed minimum, improvement or cap check changes
            // neither reservations nor incumbent rankings.
            let effective_at = effective_at.unwrap_or(now);
            let owners = OrderRowOwners::<T>::get(order_id);
            let mut evicted = alloc::collections::BTreeMap::new();
            let mut hashes = Vec::with_capacity(distinct.len());
            let mut available = Vec::with_capacity(distinct.len());
            for index in distinct {
                let canonical = canonicalizer
                    .canonical(&valid_solutions[index])
                    .map_err(Self::map_validation_error)?;
                let hash = sp_core::H256(sp_io::hashing::blake2_256(&canonical.encode()));
                if let Some((owner, since, _)) = owners.get(&hash) {
                    if owner != &solver {
                        if *since <= effective_at {
                            continue;
                        }
                        // OrderAnswers has exactly one identity per solver.
                        // A non-identity takeover only overwrites the row owner.
                        if OrderAnswers::<T>::contains_key(order_id, hash) {
                            evicted.insert(owner.clone(), hash);
                        }
                    }
                }
                hashes.push(hash);
                available.push(index);
            }
            ensure!(!available.is_empty(), Error::<T>::DuplicateAnswer);
            let valid_energies: Vec<i64> = available.iter().map(|&i| valid_energies[i]).collect();
            let valid_solutions: Vec<Vec<i8>> = available
                .into_iter()
                .map(|i| core::mem::take(&mut valid_solutions[i]))
                .collect();
            let mut best_energy = i64::MAX;
            let mut best_index = 0;
            for (index, &energy) in valid_energies.iter().enumerate() {
                if energy < best_energy {
                    best_energy = energy;
                    best_index = index;
                }
            }

            let previous = OrderSolutions::<T>::get(order_id, &solver);
            // W3-001: the ordering key, a revealed commitment's block or else
            // the arrival block, then the order's arrival counter (N2). A
            // replacement must have a lower key (B5d3), the comparison the
            // ranking uses (B5b3): a plain resubmission arrives after its own
            // previous one, so it still needs a lower energy, while a reveal
            // at equal energy from an earlier commitment replaces.
            let seq = NextSubmissionSeq::<T>::get(order_id);
            ensure!(
                previous.as_ref().is_none_or(|accepted| {
                    (best_energy, effective_at, seq)
                        < (
                            accepted.best_energy_milli,
                            accepted.effective_at,
                            accepted.seq,
                        )
                }),
                Error::<T>::SolutionNotImproved
            );

            let target_count = order
                .ising_params
                .min_solutions
                .unwrap_or(valid_solutions.len() as u32)
                .max(1)
                .min(valid_solutions.len() as u32) as usize;

            ensure!(
                valid_solutions.len() >= target_count.max(1),
                Error::<T>::InsufficientSolutions
            );

            let selected_indices =
                crate::selection::select_from_best(&valid_solutions, best_index, target_count)
                    .map_err(Self::map_validation_error)?;
            let selected_solutions: Vec<Vec<i8>> = selected_indices
                .into_iter()
                .map(|index| valid_solutions[index].clone())
                .collect();

            if let Some(min_solutions) = order.ising_params.min_solutions {
                ensure!(
                    (selected_solutions.len() as u32) >= min_solutions,
                    Error::<T>::InsufficientSolutions
                );
            }

            // Diversity is measured on the raw selected rows, so spins that
            // cannot change the energy (isolated ones, and those with no field
            // whose only couplings are a self-loop or duplicate edges that
            // cancel, which the canonicaliser does not treat as isolated) still
            // count. Both accepted by the owner on
            // 2026-11-23 (dec_20261123_074855_b6618ed7).
            let diversity_milli =
                calculate_diversity(&selected_solutions).map_err(Self::map_validation_error)?;
            if let Some(min_diversity) = order.ising_params.min_diversity_milli {
                ensure!(
                    diversity_milli >= min_diversity,
                    Error::<T>::InsufficientDiversity
                );
            }

            let bounded_solutions: SolutionsOf<T> = selected_solutions
                .iter()
                .map(|solution| {
                    BoundedVec::<i8, T::MaxNodes>::try_from(solution.clone())
                        .expect("validated against MaxNodes")
                })
                .collect::<Vec<_>>()
                .try_into()
                .expect("selected subset cannot exceed MaxSolutions");

            let answer = hashes[best_index];
            // W3-001 cap displacement (owner decision E2), CD1: at the cap a
            // new solver -- no previous submission, no eviction -- that ranks
            // strictly better than the worst incumbent by the full rank key
            // takes that solver's slot; a tie goes to the incumbent. Decided
            // here, after the submission is fully validated and its key is
            // known; nothing is written before this point, and a failure
            // after it rolls the dispatch back. Exclusive with eviction (an
            // owned answer is the eviction path) and never reached by a
            // same-solver replacement. The worst is a scan of the answer
            // index, which holds every accepted solver's key (at most 32).
            let displaced = if previous.is_none()
                && evicted.is_empty()
                && order.solution_count >= types::MAX_SOLVERS_PER_OPEN_ORDER
            {
                let worst = OrderAnswers::<T>::iter_prefix(order_id).max_by_key(|(_, owner)| {
                    (owner.best_energy_milli, owner.effective_at, owner.seq)
                });
                match worst {
                    Some((worst_answer, owner))
                        if (best_energy, effective_at, seq)
                            < (owner.best_energy_milli, owner.effective_at, owner.seq) =>
                    {
                        Some((worst_answer, owner.solver))
                    }
                    _ => return Err(Error::<T>::OrderSolverCapReached.into()),
                }
            } else {
                None
            };

            let owners = Self::reserve_rows(owners, &solver, effective_at, hashes, |owner| {
                evicted.contains_key(owner)
                    || displaced.as_ref().is_some_and(|(_, worst)| owner == worst)
            })?;
            OrderRowOwners::<T>::insert(order_id, owners);
            NextSubmissionSeq::<T>::insert(order_id, seq.saturating_add(1));
            if let Some(previous) = previous.as_ref() {
                OrderAnswers::<T>::remove(order_id, previous.answer);
            } else {
                order.solution_count = order.solution_count.saturating_add(1);
            }
            for (owner, hash) in &evicted {
                Self::remove_solver_submission(order_id, owner, *hash);
                order.solution_count = order.solution_count.saturating_sub(1);
            }
            if let Some((hash, worst)) = &displaced {
                Self::remove_solver_submission(order_id, worst, *hash);
                order.solution_count = order.solution_count.saturating_sub(1);
            }
            OrderAnswers::<T>::insert(
                order_id,
                answer,
                AnswerOwnerOf::<T> {
                    solver: solver.clone(),
                    best_energy_milli: best_energy,
                    effective_at,
                    seq,
                },
            );
            OrderSolutions::<T>::insert(
                order_id,
                &solver,
                JobSolutionOf::<T> {
                    solver: solver.clone(),
                    solver_type: solver_info.solver_type,
                    solutions: bounded_solutions,
                    best_energy_milli: best_energy,
                    diversity_milli,
                    num_valid: selected_solutions.len() as u32,
                    submitted_at: now,
                    answer,
                    effective_at,
                    seq,
                },
            );

            if order.first_solution_at.is_none() {
                order.first_solution_at = Some(now);
                let closes_at = lifecycle::effective_expiry(
                    order.created_at,
                    order.first_solution_at,
                    &order.timing,
                );
                let hard_deadline = order
                    .created_at
                    .saturating_add(order.timing.deadline_blocks);
                if closes_at < hard_deadline {
                    // A first solution only arrives before the hard deadline, so
                    // the order sits in exactly the hard-deadline bucket.
                    OrdersExpiringAt::<T>::remove(hard_deadline, order_id);
                    Self::schedule_expiry(order_id, closes_at);
                }
                Self::deposit_event(Event::FirstSolutionReceived {
                    order_id,
                    solver: solver.clone(),
                    effective_expiry: closes_at,
                });
                Self::deposit_event(Event::BlockWaitStarted {
                    order_id,
                    first_solution_at: now,
                    closes_at,
                });
            }

            if evicted.is_empty() && displaced.is_none() {
                Self::update_ranking(
                    order_id,
                    &order.resolution,
                    &solver,
                    best_energy,
                    answer,
                    effective_at,
                    seq,
                )?;
            } else {
                for (evicted, answer) in evicted {
                    Self::deposit_event(Event::SolutionEvicted {
                        order_id,
                        evicted,
                        by: solver.clone(),
                        answer,
                    });
                }
                if let Some((_, displaced)) = displaced {
                    Self::deposit_event(Event::SolutionDisplaced {
                        order_id,
                        displaced,
                        by: solver.clone(),
                    });
                }
                // Restore any truncated contenders once, after all removals.
                Self::recompute_ranking(order_id, &order.resolution)?;
            }
            if OrderPayees::<T>::get(order_id, &solver) != payee {
                match payee {
                    Some(destination) => OrderPayees::<T>::insert(order_id, &solver, destination),
                    None => OrderPayees::<T>::remove(order_id, &solver),
                }
                Self::deposit_event(Event::SolutionPayeeSet {
                    order_id,
                    solver: solver.clone(),
                    payee,
                });
            }
            solver_info.solutions_submitted = solver_info.solutions_submitted.saturating_add(1);
            Solvers::<T>::insert(&solver, solver_info);
            JobOrders::<T>::insert(order_id, order);

            Self::deposit_event(Event::SolutionAccepted {
                order_id,
                solver,
                energy_milli: best_energy,
                diversity_milli,
            });
            Ok(())
        }

        fn ensure_valid_mode(mode: &JobModeOf<T>) -> Result<(), DispatchError> {
            if let types::JobMode::Bid {
                miners,
                miner_types,
            } = mode
            {
                ensure!(
                    miners.is_some() || miner_types.is_some(),
                    Error::<T>::EmptyBidCriteria
                );
            }
            Ok(())
        }

        fn bid_dimensions(mode: &JobModeOf<T>) -> (u32, u32) {
            match mode {
                types::JobMode::Open => (0, 0),
                types::JobMode::Bid {
                    miners,
                    miner_types,
                } => (
                    miners
                        .as_ref()
                        .map(|accounts| accounts.len() as u32)
                        .unwrap_or(0),
                    miner_types
                        .as_ref()
                        .map(|types| types.len() as u32)
                        .unwrap_or(0),
                ),
            }
        }

        /// The `OrdersExpiringAt` bucket that holds an open order (W3-006, design
        /// §B4 v2 item 3), derived from the order alone -- never from the
        /// current block, which `expiry_bucket` reads. The order was scheduled
        /// at `expiry_bucket(E)` in the block of its last (re)scheduling: its
        /// proposal (`created_at`), or its first solution when that moved it
        /// earlier. That is `max(E, anchor + 1)`, with `anchor` the first
        /// solution's block if there is one and `created_at` otherwise. (When a
        /// first solution does not move it, `E` is the hard deadline, which
        /// already exceeds both anchors.) With `block_wait = 0` this is `E + 1`.
        pub(crate) fn bucket_of(order: &JobOrderOf<T>) -> BlockNumberFor<T> {
            let expiry = lifecycle::effective_expiry(
                order.created_at,
                order.first_solution_at,
                &order.timing,
            );
            let anchor = order.first_solution_at.unwrap_or(order.created_at);
            expiry.max(anchor.saturating_add(One::one()))
        }

        /// An `Opened` order at or past its effective expiry, which the expiry
        /// queue may not have reached yet.
        fn is_due(order: &JobOrderOf<T>) -> bool {
            order.status == types::OrderStatus::Opened
                && lifecycle::is_expired(
                    frame_system::Pallet::<T>::block_number(),
                    order.created_at,
                    order.first_solution_at,
                    &order.timing,
                )
        }

        /// Lazy finalisation (W3-006): take a due order out of its expiry
        /// bucket and finalise it now, exactly as the queue would.
        fn finalise_due(order_id: u64, order: &JobOrderOf<T>) {
            OrdersExpiringAt::<T>::remove(Self::bucket_of(order), order_id);
            let _ = Self::finalise_order(order_id);
        }

        /// Block whose `on_initialize` must finalise an order with `expiry`.
        ///
        /// The current block's hooks have already run, so an expiry at or
        /// before `now` lands in the next block.
        fn expiry_bucket(expiry: BlockNumberFor<T>) -> BlockNumberFor<T> {
            let next_block = frame_system::Pallet::<T>::block_number().saturating_add(One::one());
            expiry.max(next_block)
        }

        fn schedule_expiry(order_id: u64, expiry: BlockNumberFor<T>) {
            OrdersExpiringAt::<T>::insert(Self::expiry_bucket(expiry), order_id, ());
        }

        fn ensure_valid_resolution(
            resolution: &types::RewardResolution,
        ) -> Result<(), DispatchError> {
            match resolution {
                types::RewardResolution::SingleBest => Ok(()),
                types::RewardResolution::TopNWeighted { n }
                | types::RewardResolution::TopNEqual { n } => {
                    ensure!(
                        *n > 0 && *n <= types::MAX_REWARD_WINNERS,
                        Error::<T>::InvalidRewardResolution
                    );
                    Ok(())
                }
            }
        }

        fn solver_is_eligible(
            solver: &T::AccountId,
            solver_type: types::MinerType,
            mode: &JobModeOf<T>,
        ) -> bool {
            match mode {
                types::JobMode::Open => true,
                types::JobMode::Bid {
                    miners,
                    miner_types,
                } => {
                    let account_match = miners
                        .as_ref()
                        .map(|allowed| allowed.iter().any(|candidate| candidate == solver))
                        .unwrap_or(false);
                    let type_match = miner_types
                        .as_ref()
                        .map(|allowed| allowed.iter().any(|candidate| *candidate == solver_type))
                        .unwrap_or(false);
                    account_match || type_match
                }
            }
        }

        /// Drain at most eight orders/bucket visits. The head gets its share
        /// first, then the saved scan serves later due buckets. If the scan is
        /// caught up, unused capacity returns to the head. Only two cursors are
        /// stored; processed keys are removed, so no per-bucket list is needed.
        /// Returns the orders finalised, by the path each took (U1), and the
        /// expiry buckets visited.
        pub(crate) fn finalise_expired_orders(now: BlockNumberFor<T>) -> (types::OrderCounts, u64) {
            let mut finalised = types::OrderCounts::default();
            let mut remaining = types::MAX_FINALISED_ORDERS_PER_BLOCK;
            let mut visits = types::MAX_FINALISED_ORDERS_PER_BLOCK;
            let mut head_share = types::EXPIRY_BUCKET_SHARE;
            let mut head = OldestExpiryBucket::<T>::get();
            let mut scan = NextExpiryBucket::<T>::get();
            let mut overflow = false;
            while head <= now && head_share > 0 && visits > 0 {
                let (taken, drained) = Self::drain_expiry_bucket(head, head_share);
                finalised.add(taken);
                let taken = taken.total();
                remaining -= taken;
                head_share -= taken;
                visits -= 1;
                if !drained {
                    overflow = true;
                    break;
                }
                head = head.saturating_add(One::one());
            }
            if overflow {
                let first_later = head.saturating_add(One::one());
                scan = if scan > now {
                    first_later
                } else {
                    scan.max(first_later)
                };
            } else {
                // With no overflowing head, preserve ordinary FIFO ordering.
                scan = head;
            }
            while scan <= now && remaining > 0 && visits > 0 {
                let (taken, drained) =
                    Self::drain_expiry_bucket(scan, remaining.min(types::EXPIRY_BUCKET_SHARE));
                finalised.add(taken);
                remaining -= taken.total();
                visits -= 1;
                if scan == head && drained {
                    head = head.saturating_add(One::one());
                }
                scan = scan.saturating_add(One::one());
            }
            if overflow && scan > now && remaining > 0 && visits > 0 {
                let (taken, drained) = Self::drain_expiry_bucket(head, remaining);
                finalised.add(taken);
                remaining -= taken.total();
                visits -= 1;
                if drained {
                    head = head.saturating_add(One::one());
                }
            }
            OldestExpiryBucket::<T>::put(head);
            NextExpiryBucket::<T>::put(scan);
            debug_assert_eq!(
                finalised.total(),
                types::MAX_FINALISED_ORDERS_PER_BLOCK - remaining
            );
            (
                finalised,
                u64::from(types::MAX_FINALISED_ORDERS_PER_BLOCK - visits),
            )
        }

        /// Returns the orders taken, by the path each took, and whether the
        /// bucket is drained.
        fn drain_expiry_bucket(
            bucket: BlockNumberFor<T>,
            limit: u32,
        ) -> (types::OrderCounts, bool) {
            // One extra key distinguishes a drained bucket from a full share.
            let mut ids: Vec<u64> = OrdersExpiringAt::<T>::iter_key_prefix(bucket)
                .take(limit.saturating_add(1) as usize)
                .collect();
            let drained = ids.len() <= limit as usize;
            ids.truncate(limit as usize);
            let mut taken = types::OrderCounts::default();
            for order_id in ids {
                OrdersExpiringAt::<T>::remove(bucket, order_id);
                taken.note(Self::finalise_order(order_id));
            }
            (taken, drained)
        }

        /// Mark an open order expired at its effective expiry and announce the
        /// result: `OrderExpired`, then for callback orders with at least one
        /// accepted solution `ResultReady` with each winner's allocation, and
        /// for `CallbackWithPoll` the `OrderResults` payload. Payment stays in
        /// `claim_reward`.
        ///
        /// An order with no accepted solution is closed here (W3-006, design
        /// §B4 v2 item 2), so it is pruned without anyone calling
        /// `reclaim_order`: see `auto_close_unsolved`.
        ///
        /// An order with commitments still outstanding is queued for their
        /// cleanup (W3-001 rework), on every path that finalises: the expiry
        /// queue and the lazy settlement alike. This is the only exit from
        /// `Opened`, so no expired order's commitments are missed;
        /// `on_idle` deletes them later (`cleanup_commitments`).
        ///
        /// Returns the path taken (U1): a missing or no longer `Opened` order
        /// is skipped before any write.
        fn finalise_order(order_id: u64) -> types::FinaliseOutcome {
            let Some(mut order) = JobOrders::<T>::get(order_id) else {
                return types::FinaliseOutcome::Skipped;
            };
            if order.status != types::OrderStatus::Opened {
                return types::FinaliseOutcome::Skipped;
            }

            order.status = types::OrderStatus::Expired;
            JobOrders::<T>::insert(order_id, &order);
            OpenOrders::<T>::remove(order_id);
            Self::deposit_event(Event::OrderExpired { order_id });
            Self::queue_commitment_cleanup(order_id);

            if order.solution_count == 0 {
                Self::auto_close_unsolved(order_id, order);
                return types::FinaliseOutcome::Unsolved;
            }
            let winners = match Self::compute_payouts(order_id, &order) {
                Ok(payouts) => Self::winner_summaries_from_payouts(&payouts),
                Err(err) => {
                    // A solved order must have a ranking.
                    frame_support::defensive!("finalise_order: payouts unavailable", err);
                    Default::default()
                }
            };
            Self::retain_winners(order_id, &winners);
            Self::clear_submission_indexes(order_id);
            if !winners.is_empty() {
                Self::persist_result_if_needed(order_id, &order, winners.clone());
                Self::emit_result_ready(order_id, &order.delivery, winners);
            }
            types::FinaliseOutcome::Solved
        }

        /// The commitment to an answer (W3-001): `blake2_256` of the SCALE
        /// encoding of `(tag, order_id, solver, blake2_256(SCALE(solutions)),
        /// payee, salt)`, where `tag` is the 21 bytes `quip-answer-commit-v1`
        /// encoded as a fixed array (no length prefix).
        pub fn answer_commitment(
            order_id: u64,
            solver: &T::AccountId,
            solutions: &SolutionsOf<T>,
            payee: &Option<types::WinnerPayee>,
            salt: &[u8; 32],
        ) -> sp_core::H256 {
            let solutions_hash = sp_io::hashing::blake2_256(&solutions.encode());
            sp_core::H256(sp_io::hashing::blake2_256(
                &(
                    b"quip-answer-commit-v1",
                    order_id,
                    solver,
                    solutions_hash,
                    payee,
                    salt,
                )
                    .encode(),
            ))
        }

        /// Queue a just-finalised order for the cleanup of its leftover
        /// commitments (W3-001 rework): an O(1) push at the queue's tail. An
        /// order with no commitment left -- none made, or all revealed -- is
        /// not queued: one prefix read here saves the queue entry, the counter
        /// write and a later `on_idle` pass, and most orders have none.
        fn queue_commitment_cleanup(order_id: u64) {
            if AnswerCommitments::<T>::iter_key_prefix(order_id)
                .next()
                .is_none()
            {
                return;
            }
            let now = frame_system::Pallet::<T>::block_number();
            CommitmentCleanupCounter::<T>::mutate(|counter| {
                CommitmentCleanupQueue::<T>::insert(counter.insert, (order_id, now));
                counter.insert = counter.insert.wrapping_add(1);
            });
        }

        /// Delete queued orders' leftover commitments in spare block weight
        /// (W3-001 rework), called from `on_idle`.
        ///
        /// - **Budget.** At most half of `remaining`, so a backlog leaves the
        ///   rest to other pallets' `on_idle` (miner-registry pruning, revive's
        ///   deletion queue), and at most `MaxCommitmentCleanupPerBlock`
        ///   entries.
        /// - **A pass.** Per queued order one `clear_prefix`, charged as
        ///   `cleanup_commitments(n)` (the head read, the call and the pop, plus
        ///   `n` entries) and one more read for the key past the limit or the
        ///   seek past the prefix. The fixed cost and one entry are reserved
        ///   before the limit is sized, so the limit is never 0 (which would
        ///   delete nothing and stall the head). An order not emptied stays at
        ///   the head until a later block: a second `clear_prefix` on the same
        ///   prefix in one block finds nothing new, and the returned cursor is
        ///   only read as "more remain", never fed back. The charge overcounts
        ///   safely: the measured `cleanup_commitments(n)` is the whole call,
        ///   the counter's read and write included, so the separate reads add
        ///   about 50 µs a call, and each further pass counts the counter's
        ///   read and write again, about 150 µs in all.
        /// - **Same-block keys.** `clear_prefix` counts backend keys only (the
        ///   limit and `unique` both); keys written in the current block are
        ///   deleted outside that count. An order queued in this block is left
        ///   for the next (its `pushed_at`), and no commitment can be written to
        ///   an order in the block it is finalised in -- finalisation needs the
        ///   order expired, which refuses commitments, given `block_wait >= 1`
        ///   (`MinBlockWait >= 1`, asserted in `integrity_test`) -- so every key
        ///   a pass meets is in the backend.
        /// - **Liveness: best-effort.** At the reference-machine weights (bot
        ///   `0cc95c2`) a full Normal class admits at most about 2,209 commits:
        ///   its maximum over `commit_answer`'s call weight, which no form can
        ///   beat (the runtime's `commit_inflow_bound`). A commitment is keyed
        ///   (order, solver), so many entries need many open orders or many
        ///   solvers: one solver signing a `utility.batch_all` over open orders
        ///   reaches 2,191, an `as_derivative` over a `batch` of 32 such commits
        ///   2,168 (`commit_inflow_forms`). Drains below are of the half share,
        ///   with the Normal class full; fees at the floor multiplier.
        ///   - **Commit spam alone** grows the backlog, even in an ordinary
        ///     block: it drains about 1,960 against the 2,209, about 249 entries
        ///     a block, at about 57 UNIT/MB (a commit costs about 0.00069 QUIP
        ///     in a batch, for a 108 B entry).
        ///   - **Unsolved orders** cost 14.6 entries of the half-share drain
        ///     each (U1), so they add little: eight a block drain 1,844 against
        ///     about 2,190, about 346 a block.
        ///   - **Solved orders** cost 125.4 entries each. Eight, the per-block
        ///     cap, give the worst block outside session rotations and the
        ///     era's two election-snapshot blocks: it drains 949 against the
        ///     about 2,030 commits their charged calls leave room for (each
        ///     at least a minimal `propose_job` and a winning `submit_solution`
        ///     at its caps, 13.6 ms), about 1,081 entries a block, at about
        ///     12 UNIT/MB in commit fees alone.
        ///     Each order costs a proposal and its escrow and a winning
        ///     solution (about 0.09 QUIP at the floor).
        ///   - **Operational fill** stops the cleanup (QUI-2579): the backlog
        ///     then grows by the whole inflow, about 2,209 entries a block, at
        ///     about 8.5 UNIT/MB (6.4 of it commit fees, 2.1 the 0.5 UNIT a block
        ///     of filler).
        ///   - **The standing set.** A commitment is queued for this cleanup
        ///     only when its order closes, so commitments on open orders first
        ///     sit in state: up to the deadline (at most 1,000 blocks) times the
        ///     inflow, about 2.2 million entries (about 240 MB), priced by the
        ///     same fee a block, and drained after the orders close.
        ///   - **The attacker's sustained cost** at the bound: each block, the
        ///     batch's fee, about 1.5 QUIP at the floor multiplier; K standing
        ///     orders (at most 32 a proposer, any number of proposers), each
        ///     with its 1 QUIP escrow locked for up to 1,000 blocks; and about
        ///     2,209 / K new solver accounts a block, derivative or plain (plain
        ///     keys are free), each reserving the existential deposit. Full
        ///     Normal blocks raise the multiplier about 0.02% a block (F1), so
        ///     the batch's fee climbs to about 75 QUIP a block at the 50x cap,
        ///     reached after about 33 h; Operational fill does not raise it.
        ///     The backlog drains once the spam stops, up to
        ///     `MaxCommitmentCleanupPerBlock` (4,096) a block.
        ///   - **Normal load.** An ordinary block drains about 1,960. That is
        ///     capacity under normal load, never protection against spam.
        ///   - **Exceptions.** A session rotation admits no commits and runs no
        ///     `on_idle`, so it adds no backlog. The era's two election-snapshot
        ///     blocks carry 84.3 ms and 134.2 ms of Mandatory weight outside
        ///     `on_initialize` (measured at bot `9e9633d`): with the worst hook
        ///     they drain 616 and 418 (318 at 1,024 nominators) against about
        ///     2,030 commits, about 1,414 to 1,712 entries of growth in each;
        ///     with an ordinary hook the voter-snapshot block drains 1,429
        ///     (1,329) against 2,209, about 780 (880). `on_idle` starts at
        ///     pallet `n % 32`, so in 4 of every 32 blocks miner-registry runs
        ///     first; a full participation-prune pass, about 126.5 ms, leaves an
        ///     ordinary block draining 1,460 against 2,209, about 749 entries
        ///     of growth (about 19 UNIT/MB in commit fees), and the worst block
        ///     449 against about 2,030, about 1,581. That needs at least 1,000
        ///     participants in a qblock past retention, and about 80,000 to
        ///     recur every block.
        ///
        /// Returns the weight used, never more than `remaining`.
        pub(crate) fn cleanup_commitments(now: BlockNumberFor<T>, remaining: Weight) -> Weight {
            let db = T::DbWeight::get();
            let pass = <T as Config>::WeightInfo::cleanup_commitments;
            let fixed = pass(0).saturating_add(db.reads(1));
            let per_entry = pass(1).saturating_sub(pass(0));
            let one = fixed.saturating_add(per_entry);
            let share = Weight::from_parts(remaining.ref_time() / 2, remaining.proof_size() / 2);
            let mut meter = WeightMeter::with_limit(share);
            // The counter read plus a one-entry pass, or nothing.
            if !meter.can_consume(db.reads(1).saturating_add(one)) {
                return Weight::zero();
            }
            meter.consume(db.reads(1));
            let mut counter = CommitmentCleanupCounter::<T>::get();
            let start = counter.clone();
            let mut cap = T::MaxCommitmentCleanupPerBlock::get();
            while counter.insert != counter.delete && cap > 0 && meter.can_consume(one) {
                let Some((order_id, pushed_at)) = CommitmentCleanupQueue::<T>::get(counter.delete)
                else {
                    // Defensive: a hole in the queue. Skip it.
                    meter.consume(fixed);
                    counter.delete = counter.delete.wrapping_add(1);
                    continue;
                };
                if pushed_at >= now {
                    // Queued in this block: leave it, and the rest, for the next.
                    meter.consume(db.reads(1));
                    break;
                }
                let affordable = meter
                    .remaining()
                    .saturating_sub(fixed)
                    .checked_div_per_component(&per_entry)
                    .unwrap_or(u64::MAX);
                let limit = u32::try_from(affordable).unwrap_or(u32::MAX).min(cap);
                let result = AnswerCommitments::<T>::clear_prefix(order_id, limit, None);
                meter.consume(pass(result.unique).saturating_add(db.reads(1)));
                cap = cap.saturating_sub(result.unique);
                if result.maybe_cursor.is_some() {
                    break;
                }
                CommitmentCleanupQueue::<T>::remove(counter.delete);
                counter.delete = counter.delete.wrapping_add(1);
            }
            if counter != start {
                CommitmentCleanupCounter::<T>::put(counter);
            }
            meter.consumed()
        }

        /// Refund and close an expired order with no accepted solution, as
        /// `reclaim_order` would, with the same events. **Transfer first:**
        /// only once the escrow has paid the proposer is the order `Closed`,
        /// its slot released and its pruning scheduled. If the transfer fails
        /// (storage is inconsistent: the escrow holds the reward from proposal
        /// on), the order stays `Expired` and `reclaim_order` remains the
        /// manual fallback.
        pub(crate) fn auto_close_unsolved(order_id: u64, mut order: JobOrderOf<T>) {
            let escrow = Self::escrow_account(order_id);
            // The whole reward (>= MinReward >= ED) goes back and reaps the escrow.
            if let Err(err) =
                T::Currency::transfer(&escrow, &order.proposer, order.reward, AllowDeath)
            {
                frame_support::defensive!("finalise_order: unsolved order refund failed", err);
                return;
            }
            Self::deposit_event(Event::EscrowReleased {
                order_id,
                escrow,
                to_proposer: order.reward,
            });
            order.status = types::OrderStatus::Closed;
            JobOrders::<T>::insert(order_id, &order);
            Self::release_proposer_slot(&order.proposer, order_id);
            Self::schedule_order_pruning(order_id);
            Self::deposit_event(Event::RewardReclaimed {
                order_id,
                proposer: order.proposer,
                amount: order.reward,
            });
            Self::deposit_event(Event::OrderClosed {
                order_id,
                successful: false,
            });
        }

        fn schedule_order_pruning(order_id: u64) {
            let when = frame_system::Pallet::<T>::block_number()
                .saturating_add(T::OrderRetentionBlocks::get());
            OrdersPrunableAt::<T>::insert(when, order_id, ());
            NextPruneBucket::<T>::mutate(|cursor| {
                *cursor = Some(cursor.map_or(when, |current| current.min(when)));
            });
        }

        /// Retain closed records for at least the configured window. A bounded
        /// backlog can delay deletion further; unpaid expired orders are never
        /// queued. Cleanup also removes all sparse auxiliary per-order state.
        ///
        /// Returns the orders pruned, by path (U1), and the buckets visited. An
        /// order counts as solved when its record says it had a solution
        /// (`solution_count`, the count at finalisation). An
        /// unsolved one, and a stale entry (no record, or not `Closed`), which
        /// does a subset of that work, counts as unsolved.
        pub(crate) fn prune_closed_orders(now: BlockNumberFor<T>) -> (types::OrderCounts, u64) {
            let mut pruned = types::OrderCounts::default();
            let Some(mut bucket) = NextPruneBucket::<T>::get() else {
                return (pruned, 0);
            };
            if bucket > now {
                return (pruned, 0);
            }
            let mut remaining = types::MAX_PRUNED_ORDERS_PER_BLOCK;
            let mut visits = 0u64;
            while bucket <= now
                && remaining > 0
                && visits < u64::from(types::MAX_PRUNED_ORDERS_PER_BLOCK)
            {
                let ids: Vec<_> = OrdersPrunableAt::<T>::iter_key_prefix(bucket)
                    .take(remaining as usize)
                    .collect();
                let taken = ids.len() as u32;
                for order_id in ids {
                    OrdersPrunableAt::<T>::remove(bucket, order_id);
                    // Fail closed if an inconsistent queue entry names an unpaid order.
                    let Some(order) = JobOrders::<T>::get(order_id)
                        .filter(|order| order.status == types::OrderStatus::Closed)
                    else {
                        pruned.note(types::FinaliseOutcome::Skipped);
                        continue;
                    };
                    pruned.note(if order.solution_count == 0 {
                        types::FinaliseOutcome::Unsolved
                    } else {
                        types::FinaliseOutcome::Solved
                    });
                    // W3-006: the deposit covered the record until now.
                    // `take` releases it exactly once.
                    if let Some(deposit) = OrderDeposit::<T>::take(order_id) {
                        let missing = T::Currency::unreserve(&order.proposer, deposit);
                        Self::deposit_event(Event::OrderDepositReleased {
                            order_id,
                            proposer: order.proposer,
                            amount: deposit.saturating_sub(missing),
                        });
                    }
                    JobOrders::<T>::remove(order_id);
                    // The answer queue owns payload deletion even when order
                    // retention is shorter than the answer window.
                    Self::clear_submission_indexes(order_id);
                    let _ = OrderPayees::<T>::clear_prefix(
                        order_id,
                        types::MAX_SOLVERS_PER_OPEN_ORDER,
                        None,
                    );
                    OrderPayeeRequirements::<T>::remove(order_id);
                    OrderFrontRunner::<T>::remove(order_id);
                    OrderTopSolvers::<T>::remove(order_id);
                    OrderResults::<T>::remove(order_id);
                    OpenOrders::<T>::remove(order_id);
                }
                visits += 1;
                let exhausted = taken == remaining;
                remaining -= taken;
                if exhausted {
                    break;
                }
                bucket = bucket.saturating_add(One::one());
            }
            if OrdersPrunableAt::<T>::iter_keys().next().is_none() {
                NextPruneBucket::<T>::kill();
            } else {
                NextPruneBucket::<T>::put(bucket);
            }
            debug_assert_eq!(
                pruned.total(),
                types::MAX_PRUNED_ORDERS_PER_BLOCK - remaining
            );
            (pruned, visits)
        }

        /// Current rows always fit by the integrity check. Mark superseded
        /// rows historical first, then protect all incoming rows before
        /// choosing victims. A repeated row keeps its original priority.
        fn reserve_rows(
            owners: RowOwnersOf<T>,
            solver: &T::AccountId,
            effective_at: BlockNumberFor<T>,
            hashes: Vec<sp_core::H256>,
            removed: impl Fn(&T::AccountId) -> bool,
        ) -> Result<RowOwnersOf<T>, Error<T>> {
            let mut rows = owners.into_inner();
            for (owner, _, current) in rows.values_mut() {
                if *current && (owner == solver || removed(owner)) {
                    *current = false;
                }
            }
            for hash in hashes {
                let since = rows
                    .get(&hash)
                    .map_or(effective_at, |(_, since, _)| effective_at.min(*since));
                rows.insert(hash, (solver.clone(), since, true));
            }
            // At most MaxSolutions over capacity. The total key makes
            // the set removed independent of the partition algorithm.
            let excess = rows.len().saturating_sub(types::MAX_ORDER_ROWS as usize);
            if excess > 0 {
                let mut history: Vec<_> = rows
                    .iter()
                    .filter_map(|(hash, (_, since, current))| {
                        (!*current).then_some((*since, *hash))
                    })
                    .collect();
                ensure!(history.len() >= excess, Error::<T>::TooManySolutions);
                history.select_nth_unstable(excess - 1);
                for (_, hash) in &history[..excess] {
                    rows.remove(hash);
                }
            }
            rows.try_into().map_err(|_| Error::<T>::TooManySolutions)
        }

        fn remove_solver_submission(order_id: u64, solver: &T::AccountId, answer: sp_core::H256) {
            OrderAnswers::<T>::remove(order_id, answer);
            OrderSolutions::<T>::remove(order_id, solver);
            OrderPayees::<T>::remove(order_id, solver);
        }

        /// Enumerate keys only, never the large solution values. Finish the
        /// bounded scan before removing anything under the same prefix.
        fn retain_winners(order_id: u64, winners: &WinnerSummariesOf<T>) {
            let losers: Vec<_> = OrderSolutions::<T>::iter_key_prefix(order_id)
                .take(types::MAX_SOLVERS_PER_OPEN_ORDER as usize)
                .filter(|solver| !winners.iter().any(|winner| &winner.solver == solver))
                .collect();
            for solver in losers {
                OrderSolutions::<T>::remove(order_id, solver);
            }
            if winners.is_empty() {
                return;
            }

            // Only the transition out of Opened queues an order. Actual
            // finalisation can be later than expiry, including on lazy claim.
            let due = frame_system::Pallet::<T>::block_number()
                .saturating_add(types::ANSWER_RETENTION_BLOCKS.into());
            AnswerCleanupCounter::<T>::mutate(|queue| {
                AnswerCleanupQueue::<T>::insert(queue.insert, (order_id, due));
                queue.insert = queue.insert.wrapping_add(1);
            });
        }

        /// All entries have the same delay, so an immature head ends the
        /// pass. No order record, claim or ranking is needed for removal.
        pub(crate) fn sweep_answers(now: BlockNumberFor<T>) -> u32 {
            let mut queue = AnswerCleanupCounter::<T>::get();
            let mut swept = 0;
            while swept < types::MAX_ANSWER_SWEEPS_PER_BLOCK && queue.delete != queue.insert {
                if let Some((id, due)) = AnswerCleanupQueue::<T>::get(queue.delete) {
                    if now < due {
                        break;
                    }
                    // Submission admission bounds this prefix to 32 entries.
                    let _ = OrderSolutions::<T>::clear_prefix(
                        id,
                        types::MAX_SOLVERS_PER_OPEN_ORDER,
                        None,
                    );
                    AnswerCleanupQueue::<T>::remove(queue.delete);
                }
                // A missing entry consumes one slot so the pass remains bounded
                // and subsequent orders can still be swept.
                queue.delete = queue.delete.wrapping_add(1);
                swept += 1;
            }
            if swept > 0 {
                AnswerCleanupCounter::<T>::put(queue);
            }
            swept
        }

        fn clear_submission_indexes(order_id: u64) {
            // The answer index holds at most one entry per solver, so the same
            // bound clears it in the same step (W1-012).
            let _ =
                OrderAnswers::<T>::clear_prefix(order_id, types::MAX_SOLVERS_PER_OPEN_ORDER, None);
            // This map can hold more than 32 rows, but uses one storage key.
            OrderRowOwners::<T>::remove(order_id);
            // W3-001: the arrival counter is only needed while the order is open.
            NextSubmissionSeq::<T>::remove(order_id);
        }

        #[allow(clippy::too_many_arguments)]
        pub(crate) fn update_ranking(
            order_id: u64,
            resolution: &types::RewardResolution,
            solver: &T::AccountId,
            best_energy: i64,
            answer: sp_core::H256,
            effective_at: BlockNumberFor<T>,
            seq: u32,
        ) -> Result<(), DispatchError> {
            match resolution {
                types::RewardResolution::SingleBest => {
                    let candidate = FrontRunnerOf::<T> {
                        solver: solver.clone(),
                        energy_milli: best_energy,
                        effective_at,
                        seq,
                    };
                    // W3-001: lower energy, or equal energy with an earlier
                    // effective time (then arrival). An uncommitted submission
                    // arrives after the front runner, so it still needs a
                    // strictly lower energy.
                    let should_replace = OrderFrontRunner::<T>::get(order_id)
                        .map(|entry| candidate.rank_key() < entry.rank_key())
                        .unwrap_or(true);

                    if should_replace {
                        OrderFrontRunner::<T>::insert(order_id, candidate);
                        Self::deposit_event(Event::FrontRunnerChanged {
                            order_id,
                            solver: solver.clone(),
                            energy_milli: best_energy,
                        });
                    }
                }
                types::RewardResolution::TopNWeighted { n }
                | types::RewardResolution::TopNEqual { n } => {
                    let current = OrderTopSolvers::<T>::get(order_id);
                    let previous_front = current
                        .first()
                        .map(|entry| (entry.solver.clone(), entry.energy_milli));
                    let updated = rewards::update_ranked_solvers(
                        current.as_slice(),
                        types::RankedSolver {
                            solver: solver.clone(),
                            energy_milli: best_energy,
                            answer,
                            effective_at,
                            seq,
                        },
                        *n as usize,
                    );
                    let updated_bounded: TopSolversOf<T> = updated
                        .try_into()
                        .map_err(|_| Error::<T>::InvalidRewardResolution)?;
                    let next_front = updated_bounded
                        .first()
                        .map(|entry| (entry.solver.clone(), entry.energy_milli));
                    OrderTopSolvers::<T>::insert(order_id, updated_bounded);

                    if previous_front != next_front {
                        if let Some((leader, energy)) = next_front {
                            Self::deposit_event(Event::FrontRunnerChanged {
                                order_id,
                                solver: leader,
                                energy_milli: energy,
                            });
                        }
                    }
                }
            }
            Ok(())
        }

        /// Rebuild order `order_id`'s ranking from its answer index (W3-001
        /// N1), after an eviction removed a ranked solver: every accepted
        /// solver has exactly one index entry, with its best energy and
        /// ordering key, so this is the ranking the incremental updates would
        /// have kept without the evicted solver. At most
        /// `MAX_SOLVERS_PER_OPEN_ORDER` entries, ordered by `(energy,
        /// effective_at, seq)` (N2).
        pub(crate) fn recompute_ranking(
            order_id: u64,
            resolution: &types::RewardResolution,
        ) -> Result<(), DispatchError> {
            let mut entries: Vec<types::RankedSolver<T::AccountId, BlockNumberFor<T>>> =
                OrderAnswers::<T>::iter_prefix(order_id)
                    .map(|(answer, owner)| types::RankedSolver {
                        solver: owner.solver,
                        energy_milli: owner.best_energy_milli,
                        answer,
                        effective_at: owner.effective_at,
                        seq: owner.seq,
                    })
                    .collect();
            entries.sort_by_key(|entry| entry.rank_key());
            let next_front = entries
                .first()
                .map(|entry| (entry.solver.clone(), entry.energy_milli));
            let previous_front = match resolution {
                types::RewardResolution::SingleBest => {
                    let previous = OrderFrontRunner::<T>::get(order_id)
                        .map(|front| (front.solver, front.energy_milli));
                    match entries.into_iter().next() {
                        Some(best) => OrderFrontRunner::<T>::insert(
                            order_id,
                            FrontRunnerOf::<T> {
                                solver: best.solver,
                                energy_milli: best.energy_milli,
                                effective_at: best.effective_at,
                                seq: best.seq,
                            },
                        ),
                        None => OrderFrontRunner::<T>::remove(order_id),
                    }
                    previous
                }
                types::RewardResolution::TopNWeighted { n }
                | types::RewardResolution::TopNEqual { n } => {
                    let previous = OrderTopSolvers::<T>::get(order_id)
                        .first()
                        .map(|entry| (entry.solver.clone(), entry.energy_milli));
                    entries.truncate(*n as usize);
                    let ranked: TopSolversOf<T> = entries
                        .try_into()
                        .map_err(|_| Error::<T>::InvalidRewardResolution)?;
                    OrderTopSolvers::<T>::insert(order_id, ranked);
                    previous
                }
            };
            if previous_front != next_front {
                if let Some((leader, energy)) = next_front {
                    Self::deposit_event(Event::FrontRunnerChanged {
                        order_id,
                        solver: leader,
                        energy_milli: energy,
                    });
                }
            }
            Ok(())
        }

        /// The account holding order `order_id`'s reward from proposal until the
        /// order closes (W1-006). One per order, derived from `EscrowPalletId`.
        pub fn escrow_account(order_id: u64) -> T::AccountId {
            T::EscrowPalletId::get().into_sub_account_truncating(order_id)
        }

        fn compute_payouts(
            order_id: u64,
            order: &JobOrderOf<T>,
        ) -> Result<Vec<(T::AccountId, u128, i64)>, DispatchError> {
            let reward_u128: u128 = order.reward.saturated_into();
            let payouts = match order.resolution {
                types::RewardResolution::SingleBest => {
                    let front = OrderFrontRunner::<T>::get(order_id)
                        .ok_or(Error::<T>::NoSolutionsAccepted)?;
                    rewards::single_best_payouts(&front, reward_u128)
                }
                types::RewardResolution::TopNEqual { .. } => {
                    let ranked = OrderTopSolvers::<T>::get(order_id);
                    ensure!(!ranked.is_empty(), Error::<T>::NoSolutionsAccepted);
                    rewards::top_n_equal_payouts(ranked.as_slice(), reward_u128)
                }
                types::RewardResolution::TopNWeighted { .. } => {
                    let ranked = OrderTopSolvers::<T>::get(order_id);
                    ensure!(!ranked.is_empty(), Error::<T>::NoSolutionsAccepted);
                    rewards::top_n_weighted_payouts(ranked.as_slice(), reward_u128)
                }
            };
            Ok(payouts)
        }

        fn emit_result_ready(
            order_id: u64,
            delivery: &types::ResultDelivery,
            winners: WinnerSummariesOf<T>,
        ) {
            match delivery {
                types::ResultDelivery::OnChainOnly => {}
                types::ResultDelivery::Callback { endpoint }
                | types::ResultDelivery::CallbackWithPoll { endpoint } => {
                    Self::deposit_event(Event::ResultReady {
                        order_id,
                        endpoint: endpoint.clone(),
                        winners,
                    });
                }
            }
        }

        fn persist_result_if_needed(
            order_id: u64,
            order: &JobOrderOf<T>,
            winners: WinnerSummariesOf<T>,
        ) {
            match &order.delivery {
                types::ResultDelivery::CallbackWithPoll { endpoint } => {
                    OrderResults::<T>::insert(
                        order_id,
                        StoredResultOf::<T> {
                            endpoint: endpoint.clone(),
                            resolution: order.resolution,
                            settled_at: frame_system::Pallet::<T>::block_number(),
                            winners,
                        },
                    );
                }
                types::ResultDelivery::OnChainOnly | types::ResultDelivery::Callback { .. } => {}
            }
        }

        fn winner_summaries_from_payouts(
            payouts: &[(T::AccountId, u128, i64)],
        ) -> WinnerSummariesOf<T> {
            payouts
                .iter()
                .map(|(solver, amount, energy_milli)| types::WinnerSummary {
                    solver: solver.clone(),
                    energy_milli: *energy_milli,
                    amount: (*amount).saturated_into(),
                })
                .collect::<Vec<_>>()
                .try_into()
                .expect("reward resolution limits payouts to MAX_REWARD_WINNERS")
        }

        fn map_validation_error(error: ValidationError) -> Error<T> {
            match error {
                ValidationError::InvalidSpinValue { .. } => Error::<T>::InvalidSpinValues,
                ValidationError::SolutionLengthMismatch { .. } => {
                    Error::<T>::SolutionLengthMismatch
                }
                ValidationError::EmptyNodes
                | ValidationError::FieldLengthMismatch { .. }
                | ValidationError::EdgeWeightLengthMismatch { .. }
                | ValidationError::DuplicateNode { .. }
                | ValidationError::UnknownNodeInEdge { .. }
                | ValidationError::EmptyFieldValues
                | ValidationError::EmptyAllowedValues
                | ValidationError::InvalidEncodedValue { .. }
                | ValidationError::EncodingTooWide { .. }
                | ValidationError::PackedSolutionLengthMismatch { .. }
                | ValidationError::ArithmeticOverflow => Error::<T>::InvalidTopology,
            }
        }
    }
}
