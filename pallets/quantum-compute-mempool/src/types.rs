use alloc::vec::Vec;
use codec::{Decode, DecodeWithMemTracking, Encode, MaxEncodedLen};
use frame_support::pallet_prelude::BoundedVec;
use scale_info::TypeInfo;

/// Maximum number of solvers that can share one settled reward.
pub const MAX_REWARD_WINNERS: u32 = 32;

/// Bound distinct solver payloads retained by one open order.
pub const MAX_SOLVERS_PER_OPEN_ORDER: u32 = 32;

/// Distinct current and historical canonical rows per open order.
pub const MAX_ORDER_ROWS: u32 = 2048;

/// Maximum number of orders `on_initialize` finalises in one block. Orders
/// beyond this bound carry over to the following blocks in bucket order.
pub const MAX_FINALISED_ORDERS_PER_BLOCK: u32 = 8;

/// Reserve four finalisations for the oldest due bucket and four for the scan.
/// Once reached, a head with N remaining orders drains in at most ceil(N/4)
/// blocks. Later due buckets receive the other share without waiting for it.
/// Empty-bucket traversal is separately bounded to eight visits per block;
/// sustained arrivals above eight cannot have a finite global completion bound.
pub const EXPIRY_BUCKET_SHARE: u32 = 4;

/// Keep the ranked payloads for this many blocks from actual finalisation.
pub const ANSWER_RETENTION_BLOCKS: u32 = 100;

/// Maximum due orders whose retained answers are removed in one block.
pub const MAX_ANSWER_SWEEPS_PER_BLOCK: u32 = 8;

/// Maximum closed orders and expiry buckets inspected by one retention sweep.
pub const MAX_PRUNED_ORDERS_PER_BLOCK: u32 = 8;

/// The path `finalise_order` took with an order (U1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FinaliseOutcome {
    /// Expired with accepted solutions: payouts, result, solution pruning.
    Solved,
    /// Expired with none: auto-closed and scheduled for pruning.
    Unsolved,
    /// Missing or no longer `Opened`: returned before any write.
    Skipped,
}

/// The orders one `on_initialize` pass handled, by the path they took (U1).
/// Solved orders are charged at their measured maximum; unsolved ones, and
/// stale entries (missing, or not in the state the pass expects), which do a
/// subset of an unsolved order's work and are never free, at the unsolved
/// path's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OrderCounts {
    pub solved: u32,
    pub unsolved: u32,
}

impl OrderCounts {
    pub fn total(&self) -> u32 {
        self.solved.saturating_add(self.unsolved)
    }

    /// Count a finalised order; a skipped one is priced as unsolved.
    pub fn note(&mut self, outcome: FinaliseOutcome) {
        match outcome {
            FinaliseOutcome::Solved => self.solved = self.solved.saturating_add(1),
            FinaliseOutcome::Unsolved | FinaliseOutcome::Skipped => {
                self.unsolved = self.unsolved.saturating_add(1)
            }
        }
    }

    pub fn add(&mut self, other: OrderCounts) {
        self.solved = self.solved.saturating_add(other.solved);
        self.unsolved = self.unsolved.saturating_add(other.unsolved);
    }
}
const _: () =
    assert!(EXPIRY_BUCKET_SHARE > 0 && EXPIRY_BUCKET_SHARE < MAX_FINALISED_ORDERS_PER_BLOCK);

/// Registered problem families. v0 supports Ising only.
#[derive(
    Clone,
    Copy,
    Debug,
    Decode,
    DecodeWithMemTracking,
    Encode,
    Eq,
    MaxEncodedLen,
    PartialEq,
    TypeInfo,
)]
pub enum Formulation {
    /// User-submitted Ising problem.
    Ising,
}

/// Registered solver hardware families.
#[derive(
    Clone,
    Copy,
    Debug,
    Decode,
    DecodeWithMemTracking,
    Encode,
    Eq,
    MaxEncodedLen,
    PartialEq,
    TypeInfo,
)]
pub enum MinerType {
    Cpu,
    Gpu,
    QpuDwave,
    QpuIbm,
    QpuIonq,
    QpuPasqal,
    Asic,
}

/// Reward distribution strategy for a job order.
#[derive(
    Clone,
    Copy,
    Debug,
    Decode,
    DecodeWithMemTracking,
    Encode,
    Eq,
    MaxEncodedLen,
    PartialEq,
    TypeInfo,
)]
pub enum RewardResolution {
    /// Winner-take-all. Cannot be diluted by near-copies from other accounts.
    SingleBest,
    /// Split by rank among the k solvers ranked, at most N: the leader weighs
    /// k, the next k-1, down to 1.
    /// On an open order, near-copies of a revealed answer from other accounts
    /// each take a share; use `SingleBest` or Bid mode if that matters (QUI-2583).
    TopNWeighted { n: u32 },
    /// Split equally among the top N solvers. On an open order, near-copies of
    /// a revealed answer from other accounts each take an equal share; use
    /// `SingleBest` or Bid mode if that matters (QUI-2583).
    TopNEqual { n: u32 },
}

/// Order lifecycle status.
#[derive(
    Clone,
    Copy,
    Debug,
    Decode,
    DecodeWithMemTracking,
    Encode,
    Eq,
    MaxEncodedLen,
    PartialEq,
    TypeInfo,
)]
pub enum OrderStatus {
    /// Accepting solutions.
    Opened,
    /// No longer accepts solutions.
    Expired,
    /// Fully settled.
    Closed,
}

/// How the proposer expects to consume final results.
#[derive(
    Clone, Debug, Decode, DecodeWithMemTracking, Encode, Eq, MaxEncodedLen, PartialEq, TypeInfo,
)]
pub enum ResultDelivery {
    OnChainOnly,
    Callback {
        endpoint: BoundedVec<u8, frame_support::traits::ConstU32<256>>,
    },
    CallbackWithPoll {
        endpoint: BoundedVec<u8, frame_support::traits::ConstU32<256>>,
    },
}

/// Ising problem parameters and optional acceptance thresholds.
///
/// `max_energy_milli` is an energy ceiling: `submit_solution` drops every
/// vector whose energy is above it. Lower energy is better, so the ceiling
/// is a quality floor expressed on the energy axis, the same rule as
/// `DifficultyConfig::max_energy_milli` in `pallet-quantum-pow`.
/// `min_diversity_milli` and `min_solutions` are floors on the selected set.
#[derive(
    Clone, Debug, Decode, DecodeWithMemTracking, Encode, Eq, MaxEncodedLen, PartialEq, TypeInfo,
)]
pub struct IsingParams<Nodes, Edges, Fields, Couplings> {
    pub nodes: Nodes,
    pub edges: Edges,
    pub h_values: Fields,
    pub j_values: Couplings,
    /// Energy ceiling in milli units. Vectors with energy above it are dropped.
    pub max_energy_milli: Option<i64>,
    pub min_diversity_milli: Option<u32>,
    pub min_solutions: Option<u32>,
}

/// Solver access policy for a job order.
#[derive(
    Clone, Debug, Decode, DecodeWithMemTracking, Encode, Eq, MaxEncodedLen, PartialEq, TypeInfo,
)]
pub enum JobMode<Accounts, MinerTypes> {
    Open,
    Bid {
        miners: Option<Accounts>,
        miner_types: Option<MinerTypes>,
    },
}

/// Registered job specification template.
#[derive(
    Clone, Debug, Decode, DecodeWithMemTracking, Encode, Eq, MaxEncodedLen, PartialEq, TypeInfo,
)]
pub struct JobSpec<AccountId, BlockNumber, Hash> {
    pub builder: AccountId,
    pub name: BoundedVec<u8, frame_support::traits::ConstU32<128>>,
    pub formulation: Formulation,
    pub validation_program: Option<Hash>,
    pub transform_program: Option<Hash>,
    pub registered_at: BlockNumber,
    pub total_orders: u64,
    pub successful_orders: u64,
}

/// Order timing parameters.
#[derive(
    Clone,
    Copy,
    Debug,
    Decode,
    DecodeWithMemTracking,
    Encode,
    Eq,
    MaxEncodedLen,
    PartialEq,
    TypeInfo,
)]
pub struct OrderTiming<BlockNumber> {
    pub deadline_blocks: BlockNumber,
    pub block_wait: BlockNumber,
}

/// Specific job instance to be solved.
#[derive(
    Clone, Debug, Decode, DecodeWithMemTracking, Encode, Eq, MaxEncodedLen, PartialEq, TypeInfo,
)]
pub struct JobOrder<AccountId, Balance, BlockNumber, Hash, Params, Mode> {
    pub spec_id: Hash,
    pub proposer: AccountId,
    pub ising_params: Params,
    pub reward: Balance,
    pub mode: Mode,
    pub resolution: RewardResolution,
    pub timing: OrderTiming<BlockNumber>,
    pub delivery: ResultDelivery,
    pub status: OrderStatus,
    pub created_at: BlockNumber,
    pub first_solution_at: Option<BlockNumber>,
    pub solution_count: u32,
}

/// Accepted solver submission for an order.
#[derive(
    Clone, Debug, Decode, DecodeWithMemTracking, Encode, Eq, MaxEncodedLen, PartialEq, TypeInfo,
)]
pub struct JobSolution<AccountId, BlockNumber, Solutions> {
    pub solver: AccountId,
    pub solver_type: MinerType,
    pub solutions: Solutions,
    pub best_energy_milli: i64,
    pub diversity_milli: u32,
    pub num_valid: u32,
    pub submitted_at: BlockNumber,
    /// Canonical answer of the best row (W1-012): `blake2_256` of the row
    /// after flip normalisation and with isolated spins set to `+1`.
    pub answer: sp_core::H256,
    /// Ordering time (W3-001): the block of the commitment this submission
    /// was revealed against, or of its arrival when uncommitted. Ranks ties in
    /// energy.
    pub effective_at: BlockNumber,
    /// The order's arrival counter at acceptance (W3-001 N2): breaks ties in
    /// `(energy, effective_at)` deterministically, by arrival.
    pub seq: u32,
}

/// Registered solver metadata.
#[derive(
    Clone, Debug, Decode, DecodeWithMemTracking, Encode, Eq, MaxEncodedLen, PartialEq, TypeInfo,
)]
pub struct SolverInfo<AccountId, Balance, BlockNumber> {
    pub account: AccountId,
    pub solver_type: MinerType,
    pub registered_at: BlockNumber,
    pub solutions_submitted: u64,
    pub rewards_earned: Balance,
}

/// Simple ranked-solver entry used for Top-N order tracking.
#[derive(
    Clone, Debug, Decode, DecodeWithMemTracking, Encode, Eq, MaxEncodedLen, PartialEq, TypeInfo,
)]
pub struct RankedSolver<AccountId, BlockNumber> {
    pub solver: AccountId,
    pub energy_milli: i64,
    /// The solver's canonical answer (W1-012); see [`JobSolution::answer`].
    pub answer: sp_core::H256,
    /// Ordering time (W3-001): the block of the commitment this submission
    /// was revealed against, or of its arrival when uncommitted. Ranks ties in
    /// energy.
    pub effective_at: BlockNumber,
    /// The order's arrival counter at acceptance (W3-001 N2): breaks ties in
    /// `(energy, effective_at)` deterministically, by arrival.
    pub seq: u32,
}

impl<AccountId, BlockNumber: Copy> RankedSolver<AccountId, BlockNumber> {
    /// Rank order (W3-001): lower energy, then earlier effective time, then
    /// earlier arrival.
    pub fn rank_key(&self) -> (i64, BlockNumber, u32) {
        (self.energy_milli, self.effective_at, self.seq)
    }
}

/// SingleBest frontrunner state.
#[derive(
    Clone, Debug, Decode, DecodeWithMemTracking, Encode, Eq, MaxEncodedLen, PartialEq, TypeInfo,
)]
pub struct FrontRunner<AccountId, BlockNumber> {
    pub solver: AccountId,
    pub energy_milli: i64,
    /// Ordering time (W3-001): the block of the commitment this submission
    /// was revealed against, or of its arrival when uncommitted. Ranks ties in
    /// energy.
    pub effective_at: BlockNumber,
    /// The order's arrival counter at acceptance (W3-001 N2): breaks ties in
    /// `(energy, effective_at)` deterministically, by arrival.
    pub seq: u32,
}

impl<AccountId, BlockNumber: Copy> FrontRunner<AccountId, BlockNumber> {
    /// Rank order (W3-001); see [`RankedSolver::rank_key`].
    pub fn rank_key(&self) -> (i64, BlockNumber, u32) {
        (self.energy_milli, self.effective_at, self.seq)
    }
}

/// An outstanding answer commitment (W3-001): the hash a solver committed
/// to and the block it committed in (the effective time its reveal will
/// carry).
#[derive(
    Clone, Debug, Decode, DecodeWithMemTracking, Encode, Eq, MaxEncodedLen, PartialEq, TypeInfo,
)]
pub struct AnswerCommitment<BlockNumber> {
    pub commitment: sp_core::H256,
    pub commit_block: BlockNumber,
}

/// The commitment cleanup queue's counters (W3-001 rework), in the shape of
/// pallet-revive's `DeletionQueueManager`: `insert` is the next key to queue
/// an order at, `delete` the next to drain. Both wrap; the queue is empty
/// when they are equal. `u64`, unlike revive's `u32`, so `insert` can never
/// wrap round onto a live `delete` (that would take 2^64 pushes).
#[derive(
    Clone,
    Debug,
    Decode,
    DecodeWithMemTracking,
    Default,
    Encode,
    Eq,
    MaxEncodedLen,
    PartialEq,
    TypeInfo,
)]
pub struct CleanupQueueCounter {
    pub insert: u64,
    pub delete: u64,
}

/// The owner of a canonical answer on an order (W1-012, extended by W3-001):
/// the solver, and the energy and ordering key of its accepted submission, so
/// a contested answer and a ranking recompute need no payload reads.
#[derive(
    Clone, Debug, Decode, DecodeWithMemTracking, Encode, Eq, MaxEncodedLen, PartialEq, TypeInfo,
)]
pub struct AnswerOwner<AccountId, BlockNumber> {
    pub solver: AccountId,
    pub best_energy_milli: i64,
    /// Ordering time (W3-001): the block of the commitment this submission
    /// was revealed against, or of its arrival when uncommitted. Ranks ties in
    /// energy.
    pub effective_at: BlockNumber,
    /// The order's arrival counter at acceptance (W3-001 N2): breaks ties in
    /// `(energy, effective_at)` deterministically, by arrival.
    pub seq: u32,
}

/// Summary of a settled winner used for off-chain result delivery.
///
/// Delivery always uses a homogeneous winners list. Single-winner settlement is
/// represented as a one-element list instead of a separate enum variant, which
/// keeps callback/event consumers on one shape across `SingleBest`,
/// `TopNEqual`, and `TopNWeighted`.
#[derive(
    Clone, Debug, Decode, DecodeWithMemTracking, Encode, Eq, MaxEncodedLen, PartialEq, TypeInfo,
)]
pub struct WinnerSummary<AccountId, Balance> {
    pub solver: AccountId,
    pub energy_milli: i64,
    pub amount: Balance,
}

/// Persisted settlement payload for poll-based result retrieval.
///
/// This is written only for `CallbackWithPoll`, where off-chain consumers need
/// a canonical on-chain payload to fetch after the settlement event fires.
#[derive(
    Clone, Debug, Decode, DecodeWithMemTracking, Encode, Eq, MaxEncodedLen, PartialEq, TypeInfo,
)]
pub struct StoredResult<AccountId, Balance, BlockNumber> {
    pub endpoint: BoundedVec<u8, frame_support::traits::ConstU32<256>>,
    pub resolution: RewardResolution,
    pub settled_at: BlockNumber,
    pub winners: BoundedVec<
        WinnerSummary<AccountId, Balance>,
        frame_support::traits::ConstU32<MAX_REWARD_WINNERS>,
    >,
}

/// Signed destination metadata only; this does not execute or promise payment.
/// V1 supports syntactically valid nonzero u64 chain IDs and nonzero H160 addresses.
#[derive(
    Clone,
    Copy,
    Debug,
    Decode,
    DecodeWithMemTracking,
    Encode,
    Eq,
    MaxEncodedLen,
    PartialEq,
    TypeInfo,
)]
pub enum WinnerPayee {
    #[codec(index = 0)]
    V1 {
        chain_id: u64,
        address: sp_core::H160,
    },
}

impl WinnerPayee {
    pub fn chain_id(&self) -> u64 {
        match self {
            Self::V1 { chain_id, .. } => *chain_id,
        }
    }
    pub fn is_valid(&self) -> bool {
        match self {
            Self::V1 { chain_id, address } => *chain_id != 0 && !address.is_zero(),
        }
    }
}

/// The most order keys one `open_order_ids` page reads (Aeon QUIP-15, residual R7).
pub const MAX_OPEN_ORDER_PAGE: u32 = 1_000;

/// The most encoded order bytes one `open_order_ids` page reads before it stops: 2 MiB. A page
/// stops after the order that reaches it, so one call reads at most this plus one order. Without it,
/// a page of `MAX_OPEN_ORDER_PAGE` maximum-size orders would read and decode hundreds of MiB in one
/// anonymous `state_call`.
pub const MAX_OPEN_ORDER_PAGE_BYTES: u32 = 2 * 1024 * 1024;

/// One page of open order ids (`QuantumComputeMempoolApi::open_order_ids`, API version 2).
///
/// `ids` are the live open orders among the keys the page read, in `OpenOrders` storage order
/// (`Blake2_128Concat`), not numeric order. A page stops at whichever comes first: `limit` keys
/// (capped at `MAX_OPEN_ORDER_PAGE`), or the order that brings the encoded bytes read to
/// `MAX_OPEN_ORDER_PAGE_BYTES`. `next` is the cursor to pass as `start_after` for the next page: the
/// last key read, when the page stopped on either limit. A page can hold fewer than `limit` ids,
/// even none, and still have a `next`: stale or expired keys are read but not returned, and large
/// orders end a page early. With a positive `limit`, `next: None` means the index is exhausted. With
/// `limit` 0 the page is empty, with `next: None`, and the index isn't read.
///
/// Storage order supports a full scan, not "orders newer than N": a new order lands at a
/// pseudo-random position, possibly behind a cursor already passed. Walk every page at one block
/// hash for a consistent snapshot; across blocks, an order opened during the walk can be missed
/// until the next walk. New orders are found from the pallet's events.
#[derive(Clone, Debug, Decode, Encode, Eq, PartialEq, TypeInfo)]
pub struct OpenOrderPage {
    pub ids: Vec<u64>,
    pub next: Option<u64>,
}
