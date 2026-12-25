//! Public weight composition. Generated measurements live in `benchmark_weights`.
//!
//! Reference measurements include ordinary/dust settlement and first/replacement
//! submissions. The proof envelope below is
//! maintained independently because the pinned SDK takes a maximum across
//! storage prefixes instead of adding their simultaneous proof contributions.

use crate::benchmark_weights::{self, WeightInfo as BenchmarkWeightInfo};
use codec::MaxEncodedLen;
use core::marker::PhantomData;
use frame_support::{
    traits::{Get, StorageInfoTrait},
    weights::{constants::RocksDbWeight, RuntimeDbWeight, Weight},
};

/// Independent proof allowance for 32 payloads and their submission indexes.
pub const SOLUTION_PRUNING_PROOF_FLOOR: u64 = 4 * 1024 * 1024;

/// The solved finalisation benchmark clears the answer indexes with all
/// solvers ranked. Also budget a full payload-key scan and up to 32 loser
/// deletions, plus the queue push and one row registry removal. Closed
/// pruning uses the same allowance for its defensive index clear.
pub fn solution_pruning_weight<T: crate::Config>() -> Weight {
    solution_pruning_weight_with(T::DbWeight::get())
}

fn solution_pruning_weight_with(db: RuntimeDbWeight) -> Weight {
    let cap = u64::from(crate::types::MAX_SOLVERS_PER_OPEN_ORDER);
    Weight::from_parts(100_000_000, SOLUTION_PRUNING_PROOF_FLOOR)
        .saturating_add(db.reads_writes(cap + 2, cap + 3))
}

// One counter and one queue entry including trie overhead, checked below.
const ANSWER_SWEEP_BASE_PROOF: u64 = 10_100;

/// Read the counters and at most one future head. Each due order costs
/// one queue read and removal plus a bounded prefix clear and its end probe.
/// The counter is written once if the pass made progress.
pub fn answer_sweep_weight<T: crate::Config>(swept: u32) -> Weight {
    let cap = u64::from(crate::types::MAX_SOLVERS_PER_OPEN_ORDER);
    let count = u64::from(swept);
    Weight::from_parts(0, ANSWER_SWEEP_BASE_PROOF)
        .saturating_add(
            Weight::from_parts(100_000_000, SOLUTION_PRUNING_PROOF_FLOOR).saturating_mul(count),
        )
        .saturating_add(T::DbWeight::get().reads_writes(
            2 + (cap + 2) * count,
            u64::from(swept > 0) + (cap + 1) * count,
        ))
}

/// Scale the full benchmark once per component. The product of a u64 and a
/// u32 fits in u128, so rounding up precedes saturation even at u64::MAX.
pub(crate) fn scaled_sweep(full: Weight, swept: u32) -> Weight {
    let cap = u128::from(crate::types::MAX_ANSWER_SWEEPS_PER_BLOCK);
    let scale = |value: u64| {
        let share = (u128::from(value) * u128::from(swept)).div_ceil(cap);
        u64::try_from(share).unwrap_or(u64::MAX)
    };
    Weight::from_parts(scale(full.ref_time()), scale(full.proof_size()))
}

/// Unmeasured registration reserve/refund allowance pending reference weights.
pub fn solver_deposit_weight<T: crate::Config>() -> Weight {
    Weight::from_parts(100_000_000, 16_000).saturating_add(T::DbWeight::get().reads_writes(4, 3))
}

/// Bound auxiliary order records in addition to the submission indexes.
pub const CLOSED_ORDER_PRUNING_PROOF_FLOOR: u64 = 2 * 1024 * 1024;
pub fn schedule_order_pruning_weight<T: crate::Config>() -> Weight {
    Weight::from_parts(50_000_000, 10_000).saturating_add(T::DbWeight::get().reads_writes(2, 2))
}

/// Lazy finalisation in `claim_reward`/`reclaim_order` (W3-006, design §B4 v2
/// item 3): one measured `finalise_order` at maximum size (`CallbackWithPoll`,
/// all winners) plus removing the order's `OrdersExpiringAt` key.
pub fn lazy_finalisation_weight<T: crate::Config>() -> Weight {
    <<T as crate::Config>::WeightInfo as WeightInfo>::finalise_expired_orders(1)
        .saturating_add(T::DbWeight::get().writes(1))
        // W3-001: finalisation may queue the order's leftover commitments.
        .saturating_add(commitment_cleanup_push_weight::<T>())
}

/// Queueing a finalised order's leftover commitments for cleanup (W3-001
/// rework): the prefix probe and the counter read, then the queue entry and
/// the counter written.
pub fn commitment_cleanup_push_weight<T: crate::Config>() -> Weight {
    T::DbWeight::get().reads_writes(2, 2)
}

/// What one more commitment adds to a cleanup pass (W3-001 rework):
/// `cleanup_commitments(1) - cleanup_commitments(0)`.
pub fn commitment_cleanup_per_entry<T: crate::Config>() -> Weight {
    let pass = <<T as crate::Config>::WeightInfo as WeightInfo>::cleanup_commitments;
    pass(1).saturating_sub(pass(0))
}

/// `commit_answer`'s declared weight (W3-001 rework): the call, plus the
/// deletion of the entry it may leave behind. The committer prepays its own
/// cleanup: an entry never revealed is deleted later in `on_idle`, and a
/// commitment costs nothing else.
pub fn commit_answer_call_weight<T: crate::Config>() -> Weight {
    <<T as crate::Config>::WeightInfo as WeightInfo>::commit_answer()
        .saturating_add(commitment_cleanup_per_entry::<T>())
}

/// `claim_reward` covers settlement, closed-order scheduling and possible
/// lazy finalisation, including loser removal and the answer queue push.
pub fn claim_reward_call_weight<T: crate::Config>() -> Weight {
    <<T as crate::Config>::WeightInfo as WeightInfo>::claim_reward()
        .saturating_add(solution_pruning_weight::<T>())
        .saturating_add(schedule_order_pruning_weight::<T>())
        .saturating_add(lazy_finalisation_weight::<T>())
}

/// `reclaim_order`'s declared weight: as `claim_reward`'s, plus the inline
/// auto-close of an unsolved order.
pub fn reclaim_order_call_weight<T: crate::Config>() -> Weight {
    <<T as crate::Config>::WeightInfo as WeightInfo>::reclaim_order()
        .saturating_add(solution_pruning_weight::<T>())
        .saturating_add(schedule_order_pruning_weight::<T>())
        .saturating_add(lazy_finalisation_weight::<T>())
        .saturating_add(<<T as crate::Config>::WeightInfo as WeightInfo>::auto_close_unsolved(1))
}

/// Conservative unmeasured cleanup bound, including empty-bucket traversal.
pub fn closed_order_pruning_weight<T: crate::Config>(orders: u32, buckets: u64) -> Weight {
    closed_order_pruning_weight_with(T::DbWeight::get(), orders, buckets)
}

/// `closed_order_pruning_weight` for an explicit database weight.
fn closed_order_pruning_weight_with(db: RuntimeDbWeight, orders: u32, buckets: u64) -> Weight {
    let orders = u64::from(orders);
    Weight::from_parts(50_000_000, 5_000 + 5_000 * buckets)
        .saturating_add(
            Weight::from_parts(100_000_000, CLOSED_ORDER_PRUNING_PROOF_FLOOR)
                .saturating_mul(orders),
        )
        .saturating_add(db.reads_writes(2 + buckets + 35 * orders, 1 + 40 * orders))
        .saturating_add(solution_pruning_weight_with(db).saturating_mul(orders))
}

/// `on_initialize`'s weight: `finalised` solved and `finalised_unsolved`
/// unsolved orders finalised over `buckets_visited` expiry-bucket visits,
/// then `pruned` solved and `pruned_unsolved` unsolved orders pruned over
/// `prune_buckets` prune-bucket visits and `swept` retained answers removed.
/// This is the one composition that
/// `on_initialize` charges; the runtimes' cleanup tests price its worst case
/// through it rather than a copy (E1c). See `on_initialize_weight_with`.
pub fn on_initialize_weight<T: crate::Config>(
    finalised: u32,
    finalised_unsolved: u32,
    buckets_visited: u64,
    pruned: u32,
    pruned_unsolved: u32,
    prune_buckets: u64,
    swept: u32,
) -> Weight {
    on_initialize_weight_with::<T, <T as crate::Config>::WeightInfo>(
        finalised,
        finalised_unsolved,
        buckets_visited,
        pruned,
        pruned_unsolved,
        prune_buckets,
        swept,
    )
}

/// `on_initialize_weight` for an explicit `WeightInfo` `W`.
///
/// U1 (owner decision 2, 2026-12-03): each order is charged by the path it
/// took. A solved order keeps its measured maximum; an unsolved one (and a
/// stale entry, which does a subset of that work) is charged what
/// `finalise_unsolved_orders`/`prune_unsolved_orders` measure per order.
/// Each pass's fixed cost (the cursors, one bucket) is charged once, at the
/// larger of the two benchmarks' intercepts componentwise, so no mix of paths
/// is charged less than either benchmark measured; then each path adds its
/// per-order slope.
pub fn on_initialize_weight_with<T: crate::Config, W: WeightInfo>(
    finalised: u32,
    finalised_unsolved: u32,
    buckets_visited: u64,
    pruned: u32,
    pruned_unsolved: u32,
    prune_buckets: u64,
    swept: u32,
) -> Weight {
    W::finalise_expired_orders(0)
        .max(W::finalise_unsolved_orders(0))
        .saturating_add(
            answer_sweep_weight::<T>(swept).max(scaled_sweep(W::sweep_answers(), swept)),
        )
        .saturating_add(per_order(W::finalise_expired_orders, finalised))
        // U1: the unsolved path, auto-close and push included.
        .saturating_add(per_order(W::finalise_unsolved_orders, finalised_unsolved))
        // Extra cursor plus the bounded look-ahead key on every visit.
        .saturating_add(T::DbWeight::get().reads_writes(1 + 2 * buckets_visited, 1))
        .saturating_add(Weight::from_parts(
            50_000_000,
            5_000 + 5_000 * buckets_visited,
        ))
        .saturating_add(solution_pruning_weight::<T>().saturating_mul(u64::from(finalised)))
        // W3-001: a finalised order may queue its commitments. (U1: a solved
        // order is never auto-closed, so it no longer pays for one.)
        .saturating_add(commitment_cleanup_push_weight::<T>().saturating_mul(u64::from(finalised)))
        // P1: the benchmark measures one prune-bucket visit, and every further
        // visit reads one more key (an empty bucket, or the read past a
        // bucket's end). The measured term wins the max on ref time whenever
        // an order is pruned, so the visits are added to it, as finalise adds
        // its own: one read and 5,000 B of proof a visit, the first included.
        // U1: unsolved orders join the measured side; the hand floor prices
        // the solved ones.
        .saturating_add(
            W::prune_closed_orders(0)
                .max(W::prune_unsolved_orders(0))
                .saturating_add(per_order(W::prune_closed_orders, pruned))
                .saturating_add(per_order(W::prune_unsolved_orders, pruned_unsolved))
                .saturating_add(T::DbWeight::get().reads(prune_buckets))
                .saturating_add(Weight::from_parts(
                    0,
                    5_000u64.saturating_mul(prune_buckets),
                ))
                .max(closed_order_pruning_weight::<T>(pruned, prune_buckets)),
        )
}

/// A measured `f(k)`'s per-order part, `f(k) - f(0)`: what `k` more orders
/// add to a run whose fixed cost is already charged.
fn per_order(f: fn(u32) -> Weight, k: u32) -> Weight {
    f(k).saturating_sub(f(0))
}

/// The sweep's provider (A12): the measured `prune_closed_orders(k)`, floored
/// componentwise by the hand bound at the maximum bucket visits. The benchmark
/// varies orders only, with one bucket visit, so the bucket dimension is
/// priced by the hand floor; flooring the provider itself keeps any caller
/// that charges the provider alone covered (`on_initialize` also floors it at
/// the shape actually visited).
fn prune_closed_orders_weight(generated: Weight, db: RuntimeDbWeight, orders: u32) -> Weight {
    generated.max(closed_order_pruning_weight_with(
        db,
        orders,
        u64::from(crate::types::MAX_PRUNED_ORDERS_PER_BLOCK),
    ))
}

fn closed_order_pruning_proof_envelope<T: crate::Config>() -> u64 {
    storage_key_envelope::<crate::JobOrders<T>>()
        .saturating_add(
            storage_key_envelope::<crate::OrderPayees<T>>()
                .saturating_mul(u64::from(crate::types::MAX_SOLVERS_PER_OPEN_ORDER)),
        )
        .saturating_add(storage_key_envelope::<crate::OrderPayeeRequirements<T>>())
        .saturating_add(storage_key_envelope::<crate::OrderFrontRunner<T>>())
        .saturating_add(storage_key_envelope::<crate::OrderTopSolvers<T>>())
        .saturating_add(storage_key_envelope::<crate::OrderResults<T>>())
        .saturating_add(storage_key_envelope::<crate::OpenOrders<T>>())
        .saturating_add(storage_key_envelope::<crate::OrdersPrunableAt<T>>())
}

/// Conservative settlement proof floor under the documented SDK trie model.
pub const CLAIM_REWARD_PROOF_FLOOR: u64 = 1024 * 1024;
pub const RECLAIM_ORDER_PROOF_FLOOR: u64 = 1024 * 1024;
pub const PROPOSE_JOB_PROOF_FLOOR: u64 = 1024 * 1024;
/// A submission at the 32-solver cap may displace the worst solver (W3-001
/// cap displacement): its records and a scan of the answer index join the
/// envelope (see `submit_solution_proof_envelope`), which then exceeds 1 MiB:
/// 1.25 MiB.
pub const SUBMIT_SOLUTION_PROOF_FLOOR: u64 = 1024 * 1024 + 256 * 1024;
/// A reveal may take an identity from each of MaxSolutions solvers.
pub const REVEAL_SOLUTION_PROOF_FLOOR: u64 = 4 * 1024 * 1024;

// SDK model: largest u32 map-cardinality bucket (eight radix-16 layers),
// plus two global trie layers, each charged separately to EVERY touched key.
// This is an estimation convention, not an enforced cardinality cap or a
// theorem about every adversarial trie shape. See the repository docs.
const TRIE_OVERHEAD_PER_KEY: u64 = (8 + 2) * 15 * 33;

fn storage_key_envelope<S: StorageInfoTrait>() -> u64 {
    let info = S::storage_info();
    assert_eq!(info.len(), 1, "expected a single settlement storage prefix");
    u64::from(
        info[0]
            .max_size
            .expect("settlement storage must be bounded"),
    )
    .saturating_add(TRIE_OVERHEAD_PER_KEY)
}

/// Derive the complete envelope from this runtime's encoded types and limits.
/// Used by the pallet integrity hook, never by dispatch or weight evaluation.
pub fn claim_reward_proof_envelope<T: crate::Config>() -> u64 {
    let winners = u64::from(crate::types::MAX_REWARD_WINNERS);
    storage_key_envelope::<crate::JobOrders<T>>()
        .saturating_add(storage_key_envelope::<crate::JobSpecs<T>>())
        .saturating_add(storage_key_envelope::<crate::ProposerOrders<T>>())
        .saturating_add(
            storage_key_envelope::<crate::OrderTopSolvers<T>>()
                .max(storage_key_envelope::<crate::OrderFrontRunner<T>>()),
        )
        // Winners, the proposer and the order's escrow account (W1-006).
        .saturating_add(
            storage_key_envelope::<frame_system::Account<T>>()
                .saturating_mul(winners.saturating_add(2)),
        )
        .saturating_add(storage_key_envelope::<crate::Solvers<T>>().saturating_mul(winners))
        // Include write-only keys conservatively, as well as whitelisted issuance.
        .saturating_add(storage_key_envelope::<crate::OpenOrders<T>>())
        .saturating_add(storage_key_envelope::<pallet_balances::TotalIssuance<T>>())
}

/// Refund touches only the order, proposer index, the escrow and proposer
/// accounts (W1-006), open index and issuance.
pub fn reclaim_order_proof_envelope<T: crate::Config>() -> u64 {
    storage_key_envelope::<crate::JobOrders<T>>()
        .saturating_add(storage_key_envelope::<crate::ProposerOrders<T>>())
        .saturating_add(storage_key_envelope::<frame_system::Account<T>>().saturating_mul(2))
        .saturating_add(storage_key_envelope::<crate::OpenOrders<T>>())
        .saturating_add(storage_key_envelope::<pallet_balances::TotalIssuance<T>>())
}

/// Conservative union of proposal keys, including the optional requirement.
pub fn propose_job_proof_envelope<T: crate::Config>() -> u64 {
    storage_key_envelope::<crate::JobOrders<T>>()
        .saturating_add(storage_key_envelope::<crate::JobSpecs<T>>())
        .saturating_add(storage_key_envelope::<crate::ProposerOrders<T>>())
        // The proposer and the order's escrow account (W1-006).
        .saturating_add(storage_key_envelope::<frame_system::Account<T>>().saturating_mul(2))
        .saturating_add(storage_key_envelope::<crate::NextOrderId<T>>())
        .saturating_add(storage_key_envelope::<crate::OpenOrders<T>>())
        .saturating_add(storage_key_envelope::<crate::OrdersExpiringAt<T>>())
        .saturating_add(storage_key_envelope::<crate::OrderPayeeRequirements<T>>())
        .saturating_add(
            frame_system::pallet_prelude::BlockNumberFor::<T>::max_encoded_len() as u64
                + TRIE_OVERHEAD_PER_KEY,
        )
}

/// Both submission APIs touch these bounded keys; count either ranking and
/// both expiry entries, even though a replacement need not reschedule expiry.
pub fn submit_solution_proof_envelope<T: crate::Config>() -> u64 {
    storage_key_envelope::<crate::JobOrders<T>>()
        .saturating_add(storage_key_envelope::<crate::JobSpecs<T>>())
        .saturating_add(storage_key_envelope::<crate::Solvers<T>>())
        .saturating_add(storage_key_envelope::<crate::OrderSolutions<T>>())
        .saturating_add(storage_key_envelope::<crate::OrderRowOwners<T>>())
        // The previous and new identity on replacement.
        .saturating_add(storage_key_envelope::<crate::OrderAnswers<T>>().saturating_mul(2))
        .saturating_add(
            storage_key_envelope::<crate::OrderTopSolvers<T>>()
                .max(storage_key_envelope::<crate::OrderFrontRunner<T>>()),
        )
        .saturating_add(storage_key_envelope::<crate::OrdersExpiringAt<T>>().saturating_mul(2))
        .saturating_add(storage_key_envelope::<crate::OrderPayeeRequirements<T>>())
        .saturating_add(storage_key_envelope::<crate::OrderPayees<T>>())
        // The order's arrival counter, read and written once (W3-001).
        .saturating_add(storage_key_envelope::<crate::NextSubmissionSeq<T>>())
        .saturating_add(
            frame_system::pallet_prelude::BlockNumberFor::<T>::max_encoded_len() as u64
                + TRIE_OVERHEAD_PER_KEY,
        )
        // One removed solver -- displaced at the cap (W3-001 cap
        // displacement), or evicted by a reveal (B5e); exclusive -- its
        // solution and payee (write-only keys at `max_size`, like the rest of
        // this model), and the scan or rebuild's reads of the rest of the
        // answer index (two of its entries are counted above).
        .saturating_add(storage_key_envelope::<crate::OrderSolutions<T>>())
        .saturating_add(storage_key_envelope::<crate::OrderPayees<T>>())
        .saturating_add(
            storage_key_envelope::<crate::OrderAnswers<T>>().saturating_mul(u64::from(
                crate::types::MAX_SOLVERS_PER_OPEN_ORDER.saturating_sub(1),
            )),
        )
}

/// A reveal can check one identity per row, including misses, and
/// remove as many solvers. The submission already counts one removal.
pub fn reveal_solution_proof_envelope<T: crate::Config>() -> u64 {
    let rows = u64::from(T::MaxSolutions::get());
    submit_solution_proof_envelope::<T>()
        .saturating_add(storage_key_envelope::<crate::AnswerCommitments<T>>())
        .saturating_add(storage_key_envelope::<crate::OrderAnswers<T>>().saturating_mul(rows))
        .saturating_add(
            storage_key_envelope::<crate::OrderSolutions<T>>()
                .saturating_add(storage_key_envelope::<crate::OrderPayees<T>>())
                .saturating_mul(rows.saturating_sub(1)),
        )
}

/// Fail runtime integrity validation if the fixed floor or normal call limit
/// no longer covers settlement. Currency/VM changes also require rebenchmarking.
pub fn check_claim_reward_weight<T: crate::Config>() {
    assert!(
        closed_order_pruning_proof_envelope::<T>() <= CLOSED_ORDER_PRUNING_PROOF_FLOOR,
        "closed order pruning proof bound no longer covers configured records"
    );
    assert!(
        storage_key_envelope::<crate::AnswerCleanupCounter<T>>()
            .saturating_add(storage_key_envelope::<crate::AnswerCleanupQueue<T>>())
            <= ANSWER_SWEEP_BASE_PROOF,
        "answer sweep proof floor no longer covers the counter and queue head"
    );
    assert!(
        storage_key_envelope::<crate::OrderSolutions<T>>()
            .saturating_add(storage_key_envelope::<crate::OrderAnswers<T>>())
            .saturating_mul(u64::from(crate::types::MAX_SOLVERS_PER_OPEN_ORDER))
            .saturating_add(storage_key_envelope::<crate::OrderRowOwners<T>>())
            .saturating_add(storage_key_envelope::<crate::AnswerCleanupQueue<T>>())
            .saturating_add(storage_key_envelope::<crate::AnswerCleanupCounter<T>>())
            // The arrival counter is cleared at finalisation.
            .saturating_add(storage_key_envelope::<crate::NextSubmissionSeq<T>>())
            <= SOLUTION_PRUNING_PROOF_FLOOR,
        "solution pruning proof floor no longer covers the payload cap"
    );
    assert_eq!(
        crate::types::MAX_REWARD_WINNERS,
        32,
        "settlement winner limit changed: remeasure DB counts and timing"
    );
    assert!(
        claim_reward_proof_envelope::<T>() <= CLAIM_REWARD_PROOF_FLOOR,
        "settlement proof floor no longer covers configured storage bounds"
    );
    assert!(
        reclaim_order_proof_envelope::<T>() <= RECLAIM_ORDER_PROOF_FLOOR,
        "refund proof floor no longer covers configured storage bounds"
    );
    assert!(
        submit_solution_proof_envelope::<T>() <= SUBMIT_SOLUTION_PROOF_FLOOR,
        "submission proof floor no longer covers storage bounds"
    );
    assert!(
        reveal_solution_proof_envelope::<T>() <= REVEAL_SOLUTION_PROOF_FLOOR,
        "reveal proof floor no longer covers storage bounds"
    );
    assert!(
        propose_job_proof_envelope::<T>() <= PROPOSE_JOB_PROOF_FLOOR,
        "proposal proof floor no longer covers storage bounds"
    );
    let limits = T::BlockWeights::get();
    let normal = limits.get(frame_support::dispatch::DispatchClass::Normal);
    for (weight, floor) in [
        (
            <T as crate::Config>::WeightInfo::propose_job(
                T::MaxNodes::get(),
                T::MaxEdges::get(),
                T::MaxBidMiners::get(),
                crate::MinerTypesOf::bound() as u32,
            ),
            PROPOSE_JOB_PROOF_FLOOR,
        ),
        (
            <T as crate::Config>::WeightInfo::propose_job_with_payee_requirement(
                T::MaxNodes::get(),
                T::MaxEdges::get(),
                T::MaxBidMiners::get(),
                crate::MinerTypesOf::bound() as u32,
            ),
            PROPOSE_JOB_PROOF_FLOOR,
        ),
        (
            <T as crate::Config>::WeightInfo::claim_reward()
                .saturating_add(solution_pruning_weight::<T>())
                .saturating_add(schedule_order_pruning_weight::<T>()),
            CLAIM_REWARD_PROOF_FLOOR,
        ),
        (
            <T as crate::Config>::WeightInfo::reclaim_order()
                .saturating_add(solution_pruning_weight::<T>())
                .saturating_add(schedule_order_pruning_weight::<T>()),
            RECLAIM_ORDER_PROOF_FLOOR,
        ),
        (
            <T as crate::Config>::WeightInfo::submit_solution(
                T::MaxNodes::get(),
                T::MaxEdges::get(),
                T::MaxSolutions::get(),
            )
            .saturating_add(crate::Pallet::<T>::transform_weight(
                T::MaxTransformStepsPerSubmission::get(),
                true,
            )),
            SUBMIT_SOLUTION_PROOF_FLOOR,
        ),
        (
            <T as crate::Config>::WeightInfo::submit_solution_with_payee(
                T::MaxNodes::get(),
                T::MaxEdges::get(),
                T::MaxSolutions::get(),
            )
            .saturating_add(crate::Pallet::<T>::transform_weight(
                T::MaxTransformStepsPerSubmission::get(),
                true,
            )),
            SUBMIT_SOLUTION_PROOF_FLOOR,
        ),
    ] {
        assert!(
            weight.proof_size() >= floor,
            "weight provider bypasses proof floor"
        );
        assert!(
            weight.all_lte(normal.max_extrinsic.unwrap_or(limits.max_block)),
            "call weight exceeds normal max_extrinsic"
        );
        assert!(
            weight.all_lte(normal.max_total.unwrap_or(limits.max_block)),
            "call weight exceeds normal block allowance"
        );
    }
}

fn with_claim_reward_proof_floor(weight: Weight) -> Weight {
    weight.max(Weight::from_parts(0, CLAIM_REWARD_PROOF_FLOOR))
}

fn with_reclaim_order_proof_floor(weight: Weight) -> Weight {
    weight.max(Weight::from_parts(0, RECLAIM_ORDER_PROOF_FLOOR))
}

fn with_propose_job_proof_floor(weight: Weight) -> Weight {
    weight.max(Weight::from_parts(0, PROPOSE_JOB_PROOF_FLOOR))
}

fn with_submit_solution_proof_floor(weight: Weight) -> Weight {
    weight.max(Weight::from_parts(0, SUBMIT_SOLUTION_PROOF_FLOOR))
}

fn with_reveal_solution_proof_floor(weight: Weight) -> Weight {
    weight.max(Weight::from_parts(0, REVEAL_SOLUTION_PROOF_FLOOR))
}

// Each generated value already includes its provider's DB costs. Take the
// componentwise maximum first, then the maintained simultaneous-proof floor.
fn claim_reward_weight<W: BenchmarkWeightInfo>() -> Weight {
    with_claim_reward_proof_floor(W::claim_reward().max(W::claim_reward_dust()))
}

/// The public submission weight, shared by `submit_solution` and
/// `submit_solution_with_payee`: the max over the measured variants -- a
/// first submission, with a payee, a same-solver replacement, a payee
/// clear, and (B8b) a new solver displacing the worst at the 32-solver cap
/// -- then the submission proof floor.
fn submit_solution_weight<W: BenchmarkWeightInfo>(n: u32, e: u32, s: u32) -> Weight {
    with_submit_solution_proof_floor(
        W::submit_solution(n, e, s)
            .max(W::submit_solution_with_payee(n, e, s))
            .max(W::submit_solution_replacement(n, e, s))
            .max(W::submit_solution_clear_payee(n, e, s))
            .max(W::submit_solution_displacement(n, e, s)),
    )
}

pub(crate) const REVEAL_WRITES_FIT_SHORTFALL: u64 = 6;

/// The floor equals the generated eviction weight plus six writes
/// (`REVEAL_WRITES_FIT_SHORTFALL`).
/// The fit in 2e012d2 includes 43 reads and 4 + 3s writes. At s = 20 the
/// storage trace has 43 reads and 70 writes. Keep the generated execution
/// cost and budget ten fixed writes plus three per possible eviction.
/// Revisit the fitted counts when the reveal benchmark is regenerated.
fn reveal_solution_db_floor(eviction: Weight, db: RuntimeDbWeight, s: u32) -> Weight {
    let fitted_writes = 4 + 3 * u64::from(s);
    eviction
        .saturating_sub(db.reads_writes(43, fitted_writes))
        .saturating_add(db.reads_writes(43, fitted_writes + REVEAL_WRITES_FIT_SHORTFALL))
}

/// Eviction and cap displacement are exclusive. Apply the database floor
/// to the eviction path and keep the independent proof floor for both.
fn reveal_solution_weight<W: BenchmarkWeightInfo>(
    n: u32,
    e: u32,
    s: u32,
    db: RuntimeDbWeight,
) -> Weight {
    let eviction = W::reveal_solution(n, e, s);
    with_reveal_solution_proof_floor(
        eviction
            .max(W::reveal_solution_displacement(n, e, s))
            .max(reveal_solution_db_floor(eviction, db, s)),
    )
}

pub trait WeightInfo {
    fn propose_job_with_payee_requirement(n: u32, e: u32, b: u32, t: u32) -> Weight;
    fn submit_solution_with_payee(n: u32, e: u32, s: u32) -> Weight;
    fn register_solver() -> Weight;
    fn deregister_solver() -> Weight;
    fn register_job_spec() -> Weight;
    fn propose_job(n: u32, e: u32, b: u32, t: u32) -> Weight;
    fn submit_solution(n: u32, e: u32, s: u32) -> Weight;
    fn claim_reward() -> Weight;
    fn reclaim_order() -> Weight;
    fn purge_result() -> Weight;
    fn finalise_expired_orders(k: u32) -> Weight;
    fn prune_closed_orders(k: u32) -> Weight;
    /// Reference cost for a full sweep. The hook charges the actual count
    /// using the larger of its share of this cost and `answer_sweep_weight`.
    fn sweep_answers() -> Weight;
    fn auto_close_unsolved(k: u32) -> Weight;
    /// U1: `on_initialize` finalising `k` unsolved orders (or orders it skips).
    fn finalise_unsolved_orders(k: u32) -> Weight;
    /// U1: `on_initialize` pruning `k` closed unsolved orders.
    fn prune_unsolved_orders(k: u32) -> Weight;
    fn commit_answer() -> Weight;
    fn cleanup_commitments(n: u32) -> Weight;
    fn submit_solution_displacement(n: u32, e: u32, s: u32) -> Weight;
    fn reveal_solution_displacement(n: u32, e: u32, s: u32) -> Weight;
    fn reveal_solution(n: u32, e: u32, s: u32) -> Weight;
}

pub struct SubstrateWeight<T>(PhantomData<T>);
impl<T: frame_system::Config> WeightInfo for SubstrateWeight<T> {
    fn propose_job_with_payee_requirement(n: u32, e: u32, b: u32, t: u32) -> Weight {
        with_propose_job_proof_floor(<benchmark_weights::SubstrateWeight<T> as BenchmarkWeightInfo>::propose_job_with_payee_requirement(n, e, b, t))
    }
    fn submit_solution_with_payee(n: u32, e: u32, s: u32) -> Weight {
        submit_solution_weight::<benchmark_weights::SubstrateWeight<T>>(n, e, s)
    }

    fn register_solver() -> Weight {
        <benchmark_weights::SubstrateWeight<T> as BenchmarkWeightInfo>::register_solver()
    }
    fn deregister_solver() -> Weight {
        <benchmark_weights::SubstrateWeight<T> as BenchmarkWeightInfo>::deregister_solver()
    }
    fn register_job_spec() -> Weight {
        <benchmark_weights::SubstrateWeight<T> as BenchmarkWeightInfo>::register_job_spec()
    }
    fn propose_job(n: u32, e: u32, b: u32, t: u32) -> Weight {
        with_propose_job_proof_floor(
            <benchmark_weights::SubstrateWeight<T> as BenchmarkWeightInfo>::propose_job(n, e, b, t),
        )
    }
    fn submit_solution(n: u32, e: u32, s: u32) -> Weight {
        submit_solution_weight::<benchmark_weights::SubstrateWeight<T>>(n, e, s)
    }
    fn claim_reward() -> Weight {
        claim_reward_weight::<benchmark_weights::SubstrateWeight<T>>()
    }
    fn reclaim_order() -> Weight {
        with_reclaim_order_proof_floor(
            <benchmark_weights::SubstrateWeight<T> as BenchmarkWeightInfo>::reclaim_order(),
        )
    }
    fn purge_result() -> Weight {
        <benchmark_weights::SubstrateWeight<T> as BenchmarkWeightInfo>::purge_result()
    }
    fn finalise_expired_orders(k: u32) -> Weight {
        <benchmark_weights::SubstrateWeight<T> as BenchmarkWeightInfo>::finalise_expired_orders(k)
    }
    fn prune_closed_orders(k: u32) -> Weight {
        prune_closed_orders_weight(
            <benchmark_weights::SubstrateWeight<T> as BenchmarkWeightInfo>::prune_closed_orders(k),
            T::DbWeight::get(),
            k,
        )
    }
    fn sweep_answers() -> Weight {
        <benchmark_weights::SubstrateWeight<T> as BenchmarkWeightInfo>::sweep_answers()
    }
    fn auto_close_unsolved(k: u32) -> Weight {
        <benchmark_weights::SubstrateWeight<T> as BenchmarkWeightInfo>::auto_close_unsolved(k)
    }
    fn finalise_unsolved_orders(k: u32) -> Weight {
        <benchmark_weights::SubstrateWeight<T> as BenchmarkWeightInfo>::finalise_unsolved_orders(k)
    }
    fn prune_unsolved_orders(k: u32) -> Weight {
        <benchmark_weights::SubstrateWeight<T> as BenchmarkWeightInfo>::prune_unsolved_orders(k)
    }
    fn commit_answer() -> Weight {
        <benchmark_weights::SubstrateWeight<T> as BenchmarkWeightInfo>::commit_answer()
    }
    fn cleanup_commitments(n: u32) -> Weight {
        <benchmark_weights::SubstrateWeight<T> as BenchmarkWeightInfo>::cleanup_commitments(n)
    }
    fn submit_solution_displacement(n: u32, e: u32, s: u32) -> Weight {
        <benchmark_weights::SubstrateWeight<T> as BenchmarkWeightInfo>::submit_solution_displacement(
            n, e, s,
        )
    }
    fn reveal_solution_displacement(n: u32, e: u32, s: u32) -> Weight {
        <benchmark_weights::SubstrateWeight<T> as BenchmarkWeightInfo>::reveal_solution_displacement(
            n, e, s,
        )
    }
    fn reveal_solution(n: u32, e: u32, s: u32) -> Weight {
        reveal_solution_weight::<benchmark_weights::SubstrateWeight<T>>(n, e, s, T::DbWeight::get())
    }
}
impl WeightInfo for () {
    fn propose_job_with_payee_requirement(n: u32, e: u32, b: u32, t: u32) -> Weight {
        with_propose_job_proof_floor(
            <() as BenchmarkWeightInfo>::propose_job_with_payee_requirement(n, e, b, t),
        )
    }
    fn submit_solution_with_payee(n: u32, e: u32, s: u32) -> Weight {
        submit_solution_weight::<()>(n, e, s)
    }

    fn register_solver() -> Weight {
        <() as BenchmarkWeightInfo>::register_solver()
    }
    fn deregister_solver() -> Weight {
        <() as BenchmarkWeightInfo>::deregister_solver()
    }
    fn register_job_spec() -> Weight {
        <() as BenchmarkWeightInfo>::register_job_spec()
    }
    fn propose_job(n: u32, e: u32, b: u32, t: u32) -> Weight {
        with_propose_job_proof_floor(<() as BenchmarkWeightInfo>::propose_job(n, e, b, t))
    }
    fn submit_solution(n: u32, e: u32, s: u32) -> Weight {
        submit_solution_weight::<()>(n, e, s)
    }
    fn claim_reward() -> Weight {
        claim_reward_weight::<()>()
    }
    fn reclaim_order() -> Weight {
        with_reclaim_order_proof_floor(<() as BenchmarkWeightInfo>::reclaim_order())
    }
    fn purge_result() -> Weight {
        <() as BenchmarkWeightInfo>::purge_result()
    }
    fn finalise_expired_orders(k: u32) -> Weight {
        <() as BenchmarkWeightInfo>::finalise_expired_orders(k)
    }
    fn prune_closed_orders(k: u32) -> Weight {
        prune_closed_orders_weight(
            <() as BenchmarkWeightInfo>::prune_closed_orders(k),
            RocksDbWeight::get(),
            k,
        )
    }
    fn sweep_answers() -> Weight {
        <() as BenchmarkWeightInfo>::sweep_answers()
    }
    fn auto_close_unsolved(k: u32) -> Weight {
        <() as BenchmarkWeightInfo>::auto_close_unsolved(k)
    }
    fn finalise_unsolved_orders(k: u32) -> Weight {
        <() as BenchmarkWeightInfo>::finalise_unsolved_orders(k)
    }
    fn prune_unsolved_orders(k: u32) -> Weight {
        <() as BenchmarkWeightInfo>::prune_unsolved_orders(k)
    }
    fn commit_answer() -> Weight {
        <() as BenchmarkWeightInfo>::commit_answer()
    }
    fn cleanup_commitments(n: u32) -> Weight {
        <() as BenchmarkWeightInfo>::cleanup_commitments(n)
    }
    fn submit_solution_displacement(n: u32, e: u32, s: u32) -> Weight {
        <() as BenchmarkWeightInfo>::submit_solution_displacement(n, e, s)
    }
    fn reveal_solution_displacement(n: u32, e: u32, s: u32) -> Weight {
        <() as BenchmarkWeightInfo>::reveal_solution_displacement(n, e, s)
    }
    fn reveal_solution(n: u32, e: u32, s: u32) -> Weight {
        reveal_solution_weight::<()>(n, e, s, RocksDbWeight::get())
    }
}
