use super::mock::*;
use crate::types::{
    Formulation, JobMode, MinerType, OrderStatus, ResultDelivery, RewardResolution,
};
use crate::{
    Event as QuantumComputeMempoolEvent, JobOrders, JobSpecs, NextExpiryBucket, NextOrderId,
    OpenOrders, OrderFrontRunner, OrderSolutions, OrdersExpiringAt, Solvers,
};
use frame_support::{assert_noop, assert_ok, traits::Hooks, BoundedVec};
use sp_runtime::traits::Hash;

fn bounded<T, S>(items: Vec<T>) -> BoundedVec<T, S>
where
    S: frame_support::traits::Get<u32>,
{
    items.try_into().ok().unwrap()
}

fn sample_spec() -> (
    BoundedVec<u8, frame_support::traits::ConstU32<128>>,
    Formulation,
    Option<<Test as frame_system::Config>::Hash>,
    Option<<Test as frame_system::Config>::Hash>,
) {
    (bounded(b"max-cut".to_vec()), Formulation::Ising, None, None)
}

fn sample_params() -> crate::IsingParamsOf<Test> {
    crate::types::IsingParams {
        nodes: bounded(vec![0, 1]),
        edges: bounded(vec![(0, 1)]),
        h_values: bounded(vec![0, 0]),
        j_values: bounded(vec![-1_000]),
        max_energy_milli: None,
        min_diversity_milli: None,
        min_solutions: None,
    }
}

fn sample_solution() -> crate::SolutionsOf<Test> {
    bounded(vec![bounded(vec![1, 1])])
}

fn alternate_solution() -> crate::SolutionsOf<Test> {
    bounded(vec![bounded(vec![1, -1])])
}

fn weighted_params() -> crate::IsingParamsOf<Test> {
    crate::types::IsingParams {
        nodes: bounded(vec![0, 1]),
        edges: bounded(vec![(0, 1)]),
        h_values: bounded(vec![-500, 0]),
        j_values: bounded(vec![-1_000]),
        max_energy_milli: None,
        min_diversity_milli: None,
        min_solutions: None,
    }
}

/// A ferromagnetic chain of `n` nodes: every spin is coupled, so no spin is
/// isolated and each flip class of a row is its own answer (W1-012).
fn chain_params(n: u32) -> crate::IsingParamsOf<Test> {
    crate::types::IsingParams {
        nodes: bounded((0..n).collect()),
        edges: bounded((0..n - 1).map(|i| (i, i + 1)).collect()),
        h_values: bounded(vec![0; n as usize]),
        j_values: bounded(vec![-1_000; (n - 1) as usize]),
        max_energy_milli: None,
        min_diversity_milli: None,
        min_solutions: None,
    }
}

/// A one-row submission on `chain_params(n)`: spin 0 is +1 and spin `i >= 1`
/// is -1 when bit `i - 1` of `k` is set, so each `k < 2^(n-1)` is a distinct
/// answer. `k = 0` is the unique ground state; every other `k` is worse.
fn chain_row(n: u32, k: u32) -> crate::SolutionsOf<Test> {
    bounded(vec![bounded(
        (0..n)
            .map(|i| {
                if i >= 1 && (k >> (i - 1)) & 1 == 1 {
                    -1
                } else {
                    1
                }
            })
            .collect(),
    )])
}

/// The broken bonds of `chain_row(n, k)`: on `chain_params(n)` (no field,
/// every coupling -1000) its energy is `-1000 * (n - 1 - 2 * broken)`.
fn broken_bonds(n: u32, k: u32) -> u32 {
    let flipped = |i: u32| i >= 1 && (k >> (i - 1)) & 1 == 1;
    (1..n).filter(|&i| flipped(i) != flipped(i - 1)).count() as u32
}

/// Every `k < 2^(n-1)` of `chain_row(n, _)`, best (lowest energy) first;
/// equal energies in increasing `k`.
fn rows_by_energy(n: u32) -> Vec<u32> {
    let mut rows: Vec<u32> = (0..1u32 << (n - 1)).collect();
    rows.sort_by_key(|&k| (broken_bonds(n, k), k));
    rows
}

fn register_spec() -> <Test as frame_system::Config>::Hash {
    let (name, formulation, validation_program, transform_program) = sample_spec();
    assert_ok!(QuantumComputeMempool::register_job_spec(
        RuntimeOrigin::root(),
        1,
        name.clone(),
        formulation,
        validation_program,
        transform_program
    ));
    <Test as frame_system::Config>::Hashing::hash_of(&(
        name,
        formulation,
        validation_program,
        transform_program,
    ))
}

#[test]
fn default_ising_spec_id_is_pinned() {
    new_test_ext().execute_with(|| {
        let spec_id = QuantumComputeMempool::default_ising_spec_id();
        assert_eq!(
            format!("{spec_id:?}"),
            "0x8f46f3a31321d1d093314fc769c42cbe7a83d71a0b69e6571a0f68e2a04067f0",
        );
    });
}

#[test]
fn register_solver_works() {
    new_test_ext().execute_with(|| {
        assert_ok!(QuantumComputeMempool::register_solver(
            RuntimeOrigin::signed(2),
            MinerType::Cpu
        ));

        let solver = Solvers::<Test>::get(2).unwrap();
        assert_eq!(solver.solver_type, MinerType::Cpu);
    });
}

#[test]
fn register_job_spec_invokes_vm_validate_programs() {
    new_test_ext().execute_with(|| {
        let (name, formulation, validation_program, transform_program) = sample_spec();

        assert_ok!(QuantumComputeMempool::register_job_spec(
            RuntimeOrigin::root(),
            1,
            name,
            formulation,
            validation_program,
            transform_program,
        ));

        assert_eq!(mock_vm_state().validate_programs_calls, 1);
    });
}

#[test]
fn signed_register_job_spec_is_rejected() {
    new_test_ext().execute_with(|| {
        let (name, formulation, validation_program, transform_program) = sample_spec();

        assert_noop!(
            QuantumComputeMempool::register_job_spec(
                RuntimeOrigin::signed(1),
                1,
                name,
                formulation,
                validation_program,
                transform_program,
            ),
            sp_runtime::DispatchError::BadOrigin
        );
    });
}

#[test]
fn register_job_spec_propagates_vm_validation_error() {
    new_test_ext().execute_with(|| {
        set_vm_fail_validate_programs(true);
        let (name, formulation, validation_program, transform_program) = sample_spec();

        assert_noop!(
            QuantumComputeMempool::register_job_spec(
                RuntimeOrigin::root(),
                1,
                name,
                formulation,
                validation_program,
                transform_program,
            ),
            sp_runtime::DispatchError::Other("vm-validate-programs")
        );
    });
}

#[test]
fn genesis_seeds_default_ising_spec() {
    new_test_ext_with_default_ising_spec(true).execute_with(|| {
        let spec_id = QuantumComputeMempool::default_ising_spec_id();
        let spec = JobSpecs::<Test>::get(spec_id).unwrap();
        assert_eq!(spec.builder, 1);
        assert_eq!(spec.name, QuantumComputeMempool::default_ising_spec_name());
        assert_eq!(spec.formulation, Formulation::Ising);
        assert_eq!(spec.validation_program, None);
        assert_eq!(spec.transform_program, None);
    });
}

#[test]
fn propose_job_works_with_genesis_default_ising_spec() {
    new_test_ext_with_default_ising_spec(true).execute_with(|| {
        let spec_id = QuantumComputeMempool::default_ising_spec_id();

        assert_ok!(QuantumComputeMempool::propose_job(
            RuntimeOrigin::signed(1),
            spec_id,
            sample_params(),
            100,
            JobMode::Open,
            RewardResolution::SingleBest,
            10,
            5,
            ResultDelivery::OnChainOnly,
        ));

        let order = JobOrders::<Test>::get(0).unwrap();
        assert_eq!(order.spec_id, spec_id);
        assert_eq!(order.proposer, 1);
    });
}

#[test]
fn positive_diversity_requires_an_explicit_minimum_of_at_least_two_when_set() {
    // (name, min_solutions, accepted)
    let cases: [(&str, Option<u32>, bool); 4] = [
        ("unset minimum", None, true),
        ("explicit zero", Some(0), false),
        ("explicit one", Some(1), false),
        ("exactly two", Some(2), true),
    ];
    for (name, min_solutions, accepted) in cases {
        new_test_ext().execute_with(|| {
            assert_ok!(QuantumComputeMempool::register_solver(
                RuntimeOrigin::signed(2),
                MinerType::Cpu
            ));
            let spec_id = register_spec();
            let mut params = sample_params();
            params.min_diversity_milli = Some(500);
            params.min_solutions = min_solutions;

            let result = QuantumComputeMempool::propose_job(
                RuntimeOrigin::signed(1),
                spec_id,
                params,
                100,
                JobMode::Open,
                RewardResolution::SingleBest,
                10,
                5,
                ResultDelivery::OnChainOnly,
            );
            if !accepted {
                assert_noop!(result, crate::Error::<Test>::InvalidDiversityConfig);
                assert_eq!(NextOrderId::<Test>::get(), 0, "{name}");
                return;
            }
            assert_ok!(result);
            assert_eq!(
                JobOrders::<Test>::get(0)
                    .expect("order was stored")
                    .ising_params
                    .min_solutions,
                min_solutions,
                "{name}"
            );
            assert_ok!(QuantumComputeMempool::submit_solution(
                RuntimeOrigin::signed(2),
                0,
                bounded(vec![bounded(vec![1, 1]), bounded(vec![1, -1])]),
            ));
        });
    }
}

#[test]
fn proposed_jobs_are_discoverable_through_open_order_index() {
    new_test_ext().execute_with(|| {
        let spec_id = register_spec();

        assert_ok!(QuantumComputeMempool::propose_job(
            RuntimeOrigin::signed(1),
            spec_id,
            sample_params(),
            100,
            JobMode::Open,
            RewardResolution::SingleBest,
            10,
            5,
            ResultDelivery::OnChainOnly,
        ));

        assert!(OpenOrders::<Test>::contains_key(0));
        assert_eq!(QuantumComputeMempool::open_order_ids(None, 10).ids, vec![0]);
        assert_eq!(
            QuantumComputeMempool::open_order_ids(Some(0), 10).ids,
            Vec::<u64>::new()
        );
        assert_eq!(QuantumComputeMempool::job_order(0).unwrap().proposer, 1);
    });
}

#[test]
fn open_order_ids_filter_lazily_expired_orders() {
    new_test_ext().execute_with(|| {
        let spec_id = register_spec();

        assert_ok!(QuantumComputeMempool::propose_job(
            RuntimeOrigin::signed(1),
            spec_id,
            sample_params(),
            100,
            JobMode::Open,
            RewardResolution::SingleBest,
            1,
            1,
            ResultDelivery::OnChainOnly,
        ));
        assert!(OpenOrders::<Test>::contains_key(0));

        System::set_block_number(2);

        assert!(OpenOrders::<Test>::contains_key(0));
        assert_eq!(
            QuantumComputeMempool::open_order_ids(None, 10).ids,
            Vec::<u64>::new()
        );
    });
}

#[test]
fn root_register_job_spec_emits_event_with_provided_builder() {
    new_test_ext().execute_with(|| {
        System::set_block_number(1);
        let (name, formulation, validation_program, transform_program) = sample_spec();
        let spec_id = <Test as frame_system::Config>::Hashing::hash_of(&(
            name.clone(),
            formulation,
            validation_program,
            transform_program,
        ));

        assert_ok!(QuantumComputeMempool::register_job_spec(
            RuntimeOrigin::root(),
            42,
            name,
            formulation,
            validation_program,
            transform_program,
        ));

        let found = System::events().into_iter().any(|record| {
            matches!(
                record.event,
                RuntimeEvent::QuantumComputeMempool(
                    QuantumComputeMempoolEvent::JobSpecRegistered { spec_id: emitted_id, builder },
                ) if emitted_id == spec_id && builder == 42,
            )
        });
        assert!(found, "root register_job_spec must emit JobSpecRegistered");
    });
}

#[test]
fn propose_job_stores_order_and_reserves_reward() {
    new_test_ext().execute_with(|| {
        let spec_id = register_spec();

        assert_ok!(QuantumComputeMempool::propose_job(
            RuntimeOrigin::signed(1),
            spec_id,
            sample_params(),
            100,
            JobMode::Open,
            RewardResolution::SingleBest,
            10,
            5,
            ResultDelivery::OnChainOnly,
        ));

        let order = JobOrders::<Test>::get(0).unwrap();
        assert_eq!(order.reward, 100);
        // W1-006: the reward sits in the order's own escrow account, not in a
        // reserve on the proposer.
        assert_eq!(escrow_balance(0), 100);
        assert_eq!(pallet_balances::Pallet::<Test>::reserved_balance(1), 0);
    });
}

#[test]
fn submit_solution_tracks_front_runner_and_first_solution() {
    new_test_ext().execute_with(|| {
        assert_ok!(QuantumComputeMempool::register_solver(
            RuntimeOrigin::signed(2),
            MinerType::Cpu
        ));
        let spec_id = register_spec();
        assert_ok!(QuantumComputeMempool::propose_job(
            RuntimeOrigin::signed(1),
            spec_id,
            sample_params(),
            100,
            JobMode::Open,
            RewardResolution::SingleBest,
            10,
            5,
            ResultDelivery::OnChainOnly,
        ));

        assert_ok!(QuantumComputeMempool::submit_solution(
            RuntimeOrigin::signed(2),
            0,
            sample_solution(),
        ));

        let order = JobOrders::<Test>::get(0).unwrap();
        assert_eq!(order.first_solution_at, Some(1));
        let leader = OrderFrontRunner::<Test>::get(0).unwrap();
        assert_eq!(leader.solver, 2);
        assert_eq!(leader.energy_milli, -1_000);
    });
}

#[test]
fn submit_solution_uses_vm_transformed_solutions_for_scoring() {
    new_test_ext().execute_with(|| {
        assert_ok!(QuantumComputeMempool::register_solver(
            RuntimeOrigin::signed(2),
            MinerType::Cpu
        ));
        let spec_id = register_spec();
        assert_ok!(QuantumComputeMempool::propose_job(
            RuntimeOrigin::signed(1),
            spec_id,
            sample_params(),
            100,
            JobMode::Open,
            RewardResolution::SingleBest,
            10,
            5,
            ResultDelivery::OnChainOnly,
        ));
        set_vm_transformed_solutions(vec![vec![1, 1]]);

        assert_ok!(QuantumComputeMempool::submit_solution(
            RuntimeOrigin::signed(2),
            0,
            alternate_solution(),
        ));

        let leader = OrderFrontRunner::<Test>::get(0).unwrap();
        assert_eq!(leader.energy_milli, -1_000);
        assert_eq!(mock_vm_state().transform_solutions_calls, 1);
    });
}

#[test]
fn submit_solution_propagates_vm_transform_error() {
    new_test_ext().execute_with(|| {
        assert_ok!(QuantumComputeMempool::register_solver(
            RuntimeOrigin::signed(2),
            MinerType::Cpu
        ));
        let spec_id = register_spec();
        assert_ok!(QuantumComputeMempool::propose_job(
            RuntimeOrigin::signed(1),
            spec_id,
            sample_params(),
            100,
            JobMode::Open,
            RewardResolution::SingleBest,
            10,
            5,
            ResultDelivery::OnChainOnly,
        ));
        set_vm_fail_transform_solutions(true);

        assert_noop!(
            QuantumComputeMempool::submit_solution(RuntimeOrigin::signed(2), 0, sample_solution())
                .map_err(|error| error.error),
            sp_runtime::DispatchError::Other("vm-transform-solutions")
        );
    });
}

#[test]
fn submit_solution_rejects_ineligible_bid_solver() {
    new_test_ext().execute_with(|| {
        assert_ok!(QuantumComputeMempool::register_solver(
            RuntimeOrigin::signed(2),
            MinerType::Cpu
        ));
        let spec_id = register_spec();
        assert_ok!(QuantumComputeMempool::propose_job(
            RuntimeOrigin::signed(1),
            spec_id,
            sample_params(),
            100,
            JobMode::Bid {
                miners: Some(bounded(vec![3])),
                miner_types: None,
            },
            RewardResolution::SingleBest,
            10,
            5,
            ResultDelivery::OnChainOnly,
        ));

        assert_noop!(
            QuantumComputeMempool::submit_solution(RuntimeOrigin::signed(2), 0, sample_solution())
                .map_err(|error| error.error),
            crate::Error::<Test>::NotEligibleSolver
        );
    });
}

#[test]
fn submit_solution_rejects_invalid_spin_values() {
    new_test_ext().execute_with(|| {
        assert_ok!(QuantumComputeMempool::register_solver(
            RuntimeOrigin::signed(2),
            MinerType::Cpu
        ));
        let spec_id = register_spec();
        assert_ok!(QuantumComputeMempool::propose_job(
            RuntimeOrigin::signed(1),
            spec_id,
            sample_params(),
            100,
            JobMode::Open,
            RewardResolution::SingleBest,
            10,
            5,
            ResultDelivery::OnChainOnly,
        ));

        let bad_solution = bounded(vec![bounded(vec![1, 0])]);
        assert_noop!(
            QuantumComputeMempool::submit_solution(RuntimeOrigin::signed(2), 0, bad_solution)
                .map_err(|error| error.error),
            crate::Error::<Test>::InvalidSpinValues
        );
    });
}

#[test]
fn claim_reward_rejects_unsigned_and_missing_order() {
    new_test_ext().execute_with(|| {
        assert_noop!(
            QuantumComputeMempool::claim_reward(RuntimeOrigin::none(), 0),
            sp_runtime::DispatchError::BadOrigin
        );
        assert_noop!(
            QuantumComputeMempool::claim_reward(RuntimeOrigin::signed(4), 0),
            crate::Error::<Test>::OrderNotFound
        );
    });
}

#[test]
fn claim_reward_rejects_unsolved_expired_order() {
    new_test_ext().execute_with(|| {
        let spec_id = register_spec();
        assert_ok!(QuantumComputeMempool::propose_job(
            RuntimeOrigin::signed(1),
            spec_id,
            sample_params(),
            100,
            JobMode::Open,
            RewardResolution::SingleBest,
            1,
            1,
            ResultDelivery::OnChainOnly,
        ));
        run_to_block(2);
        // W3-006: an unsolved order is refunded and closed at expiry, so there
        // is nothing left to claim.
        assert_noop!(
            QuantumComputeMempool::claim_reward(RuntimeOrigin::signed(4), 0),
            crate::Error::<Test>::AlreadyClaimed
        );
        assert_eq!(
            JobOrders::<Test>::get(0).unwrap().status,
            crate::types::OrderStatus::Closed
        );
        assert!(!OpenOrders::<Test>::contains_key(0));
        assert_eq!(escrow_balance(0), 0);
    });
}

#[test]
fn claim_reward_later_transfer_failure_rolls_back_entire_settlement() {
    use frame_support::traits::{LockableCurrency, WithdrawReasons};

    new_test_ext().execute_with(|| {
        for solver in [2, 3] {
            assert_ok!(QuantumComputeMempool::register_solver(
                RuntimeOrigin::signed(solver),
                MinerType::Cpu
            ));
        }
        let spec_id = register_spec();
        let endpoint = bounded(b"https://solver.example/poll".to_vec());
        assert_ok!(QuantumComputeMempool::propose_job(
            RuntimeOrigin::signed(1),
            spec_id,
            sample_params(),
            101,
            JobMode::Bid {
                miners: Some(bounded(vec![2, 3])),
                miner_types: None
            },
            RewardResolution::TopNEqual { n: 2 },
            2,
            1,
            ResultDelivery::CallbackWithPoll { endpoint },
        ));
        assert_ok!(QuantumComputeMempool::submit_solution(
            RuntimeOrigin::signed(2),
            0,
            sample_solution()
        ));
        assert_ok!(QuantumComputeMempool::submit_solution(
            RuntimeOrigin::signed(3),
            0,
            alternate_solution()
        ));
        // The escrow (101) never carries a lock in production; one is placed
        // here only to make a later payout fail. The first payout (51) leaves
        // 50, which still covers the 50 lock; the second (50) then fails.
        Balances::set_lock(
            *b"settle!!",
            &QuantumComputeMempool::escrow_account(0),
            50,
            WithdrawReasons::TRANSFER,
        );
        run_to_block(2);
        let result_before = crate::OrderResults::<Test>::get(0).expect("hook published result");
        let index_before = crate::ProposerOrders::<Test>::get(1);
        let events_before = System::events();
        assert_noop!(
            QuantumComputeMempool::claim_reward(RuntimeOrigin::signed(4), 0),
            sp_runtime::TokenError::Frozen
        );
        // assert_noop also checks the entire storage root, including the
        // first transfer and any events emitted by the failed settlement.
        // Hook expiry and its prepublished result remain committed.
        assert_eq!(Balances::free_balance(1), 999_899);
        assert_eq!(escrow_balance(0), 101);
        assert_eq!(
            Balances::free_balance(2),
            1_000_000 - <Balances as frame_support::traits::Currency<AccountId>>::minimum_balance()
        );
        assert_eq!(
            Balances::free_balance(3),
            1_000_000 - <Balances as frame_support::traits::Currency<AccountId>>::minimum_balance()
        );
        assert_eq!(Balances::free_balance(4), 1_000_000);
        for solver in [2, 3] {
            assert_eq!(Solvers::<Test>::get(solver).unwrap().rewards_earned, 0);
        }
        assert_eq!(JobSpecs::<Test>::get(spec_id).unwrap().successful_orders, 0);
        assert_eq!(
            JobOrders::<Test>::get(0).unwrap().status,
            crate::types::OrderStatus::Expired
        );
        assert!(!OpenOrders::<Test>::contains_key(0));
        assert_eq!(crate::OrderResults::<Test>::get(0), Some(result_before));
        assert_eq!(System::events(), events_before);
        assert!(crate::ProposerOrders::<Test>::contains_key(1));
        assert_eq!(crate::ProposerOrders::<Test>::get(1), index_before);

        Balances::remove_lock(*b"settle!!", &QuantumComputeMempool::escrow_account(0));
        assert_ok!(QuantumComputeMempool::claim_reward(
            RuntimeOrigin::signed(4),
            0
        ));
        assert_eq!(
            Balances::free_balance(2),
            1_000_051 - <Balances as frame_support::traits::Currency<AccountId>>::minimum_balance()
        );
        assert_eq!(
            Balances::free_balance(3),
            1_000_050 - <Balances as frame_support::traits::Currency<AccountId>>::minimum_balance()
        );
        assert_eq!(Solvers::<Test>::get(2).unwrap().rewards_earned, 51);
        assert_eq!(Solvers::<Test>::get(3).unwrap().rewards_earned, 50);
        assert_eq!(JobSpecs::<Test>::get(spec_id).unwrap().successful_orders, 1);
        assert_eq!(
            crate::OrderResults::<Test>::get(0).unwrap().winners.len(),
            2
        );
    });
}

#[test]
fn claim_reward_rejects_before_expiry() {
    new_test_ext().execute_with(|| {
        assert_ok!(QuantumComputeMempool::register_solver(
            RuntimeOrigin::signed(2),
            MinerType::Cpu
        ));
        let spec_id = register_spec();
        assert_ok!(QuantumComputeMempool::propose_job(
            RuntimeOrigin::signed(1),
            spec_id,
            sample_params(),
            100,
            JobMode::Open,
            RewardResolution::SingleBest,
            10,
            5,
            ResultDelivery::OnChainOnly,
        ));
        assert_ok!(QuantumComputeMempool::submit_solution(
            RuntimeOrigin::signed(2),
            0,
            sample_solution(),
        ));

        assert_noop!(
            QuantumComputeMempool::claim_reward(RuntimeOrigin::signed(4), 0),
            crate::Error::<Test>::OrderNotExpired
        );
    });
}

#[test]
fn claim_reward_single_best_transfers_and_closes_order() {
    new_test_ext().execute_with(|| {
        assert_ok!(QuantumComputeMempool::register_solver(
            RuntimeOrigin::signed(2),
            MinerType::Cpu
        ));
        let spec_id = register_spec();
        assert_ok!(QuantumComputeMempool::propose_job(
            RuntimeOrigin::signed(1),
            spec_id,
            sample_params(),
            100,
            JobMode::Open,
            RewardResolution::SingleBest,
            2,
            1,
            ResultDelivery::OnChainOnly,
        ));
        assert_ok!(QuantumComputeMempool::submit_solution(
            RuntimeOrigin::signed(2),
            0,
            sample_solution(),
        ));

        run_to_block(2);
        assert!(!Solvers::<Test>::contains_key(4));
        assert_ok!(QuantumComputeMempool::claim_reward(
            RuntimeOrigin::signed(4),
            0
        ));
        // Direct pallet calls do not charge transaction fees; the caller gets no reward.
        assert_eq!(Balances::free_balance(4), 1_000_000);
        assert!(!Solvers::<Test>::contains_key(4));

        let order = JobOrders::<Test>::get(0).unwrap();
        assert_eq!(order.status, crate::types::OrderStatus::Closed);
        assert_eq!(Balances::reserved_balance(1), 0);
        assert_eq!(Balances::free_balance(1), 999_900);
        assert_eq!(
            Balances::free_balance(2),
            1_000_100 - <Balances as frame_support::traits::Currency<AccountId>>::minimum_balance()
        );
        assert_eq!(Solvers::<Test>::get(2).unwrap().rewards_earned, 100);
        assert_eq!(JobSpecs::<Test>::get(spec_id).unwrap().successful_orders, 1);
        assert!(!OpenOrders::<Test>::contains_key(0));
        assert!(!crate::OrderResults::<Test>::contains_key(0));
        assert_noop!(
            QuantumComputeMempool::claim_reward(RuntimeOrigin::signed(4), 0),
            crate::Error::<Test>::AlreadyClaimed
        );
    });
}

#[test]
fn claim_reward_invokes_vm_validate_result() {
    new_test_ext().execute_with(|| {
        assert_ok!(QuantumComputeMempool::register_solver(
            RuntimeOrigin::signed(2),
            MinerType::Cpu
        ));
        let spec_id = register_spec();
        assert_ok!(QuantumComputeMempool::propose_job(
            RuntimeOrigin::signed(1),
            spec_id,
            sample_params(),
            100,
            JobMode::Open,
            RewardResolution::SingleBest,
            2,
            1,
            ResultDelivery::OnChainOnly,
        ));
        assert_ok!(QuantumComputeMempool::submit_solution(
            RuntimeOrigin::signed(2),
            0,
            sample_solution(),
        ));

        run_to_block(2);
        assert!(!Solvers::<Test>::contains_key(4));
        assert_ok!(QuantumComputeMempool::claim_reward(
            RuntimeOrigin::signed(4),
            0
        ));
        // Direct pallet calls do not charge transaction fees; the caller gets no reward.
        assert_eq!(Balances::free_balance(4), 1_000_000);
        assert!(!Solvers::<Test>::contains_key(4));

        let state = mock_vm_state();
        assert_eq!(state.validate_result_calls, 1);
        assert_eq!(state.last_result_winner_count, Some(1));
    });
}

#[test]
fn claim_reward_propagates_vm_result_validation_error() {
    new_test_ext().execute_with(|| {
        assert_ok!(QuantumComputeMempool::register_solver(
            RuntimeOrigin::signed(2),
            MinerType::Cpu
        ));
        let spec_id = register_spec();
        assert_ok!(QuantumComputeMempool::propose_job(
            RuntimeOrigin::signed(1),
            spec_id,
            sample_params(),
            100,
            JobMode::Open,
            RewardResolution::SingleBest,
            2,
            1,
            ResultDelivery::OnChainOnly,
        ));
        assert_ok!(QuantumComputeMempool::submit_solution(
            RuntimeOrigin::signed(2),
            0,
            sample_solution(),
        ));
        set_vm_fail_validate_result(true);

        run_to_block(2);
        assert_noop!(
            QuantumComputeMempool::claim_reward(RuntimeOrigin::signed(4), 0),
            sp_runtime::DispatchError::Other("vm-validate-result")
        );

        let order = JobOrders::<Test>::get(0).unwrap();
        assert_eq!(order.status, crate::types::OrderStatus::Expired);
        assert_eq!(escrow_balance(0), 100);
    });
}

#[test]
fn reclaim_order_returns_reserved_reward_when_no_solutions() {
    new_test_ext().execute_with(|| {
        let spec_id = register_spec();
        assert_ok!(QuantumComputeMempool::propose_job(
            RuntimeOrigin::signed(1),
            spec_id,
            sample_params(),
            100,
            JobMode::Open,
            RewardResolution::SingleBest,
            1,
            1,
            ResultDelivery::OnChainOnly,
        ));

        run_to_block(2);
        // W3-006: the refund happens at expiry; `reclaim_order` finds the
        // order already closed.
        assert_noop!(
            QuantumComputeMempool::reclaim_order(RuntimeOrigin::signed(1), 0),
            crate::Error::<Test>::AlreadyClaimed
        );

        let order = JobOrders::<Test>::get(0).unwrap();
        assert_eq!(order.status, crate::types::OrderStatus::Closed);
        assert!(!OpenOrders::<Test>::contains_key(0));
        assert_eq!(
            QuantumComputeMempool::open_order_ids(None, 10).ids,
            Vec::<u64>::new()
        );
        assert_eq!(Balances::reserved_balance(1), 0);
        assert_eq!(Balances::free_balance(1), 1_000_000);
    });
}

#[test]
fn claim_reward_top_n_equal_splits_remainder_to_best() {
    new_test_ext().execute_with(|| {
        assert_ok!(QuantumComputeMempool::register_solver(
            RuntimeOrigin::signed(2),
            MinerType::Cpu
        ));
        assert_ok!(QuantumComputeMempool::register_solver(
            RuntimeOrigin::signed(3),
            MinerType::Gpu
        ));
        let spec_id = register_spec();
        assert_ok!(QuantumComputeMempool::propose_job(
            RuntimeOrigin::signed(1),
            spec_id,
            sample_params(),
            101,
            JobMode::Open,
            RewardResolution::TopNEqual { n: 2 },
            2,
            1,
            ResultDelivery::OnChainOnly,
        ));

        assert_ok!(QuantumComputeMempool::submit_solution(
            RuntimeOrigin::signed(2),
            0,
            sample_solution(),
        ));
        assert_ok!(QuantumComputeMempool::submit_solution(
            RuntimeOrigin::signed(3),
            0,
            alternate_solution(),
        ));

        run_to_block(2);
        assert!(!Solvers::<Test>::contains_key(4));
        assert_ok!(QuantumComputeMempool::claim_reward(
            RuntimeOrigin::signed(4),
            0
        ));
        // Direct pallet calls do not charge transaction fees; the caller gets no reward.
        assert_eq!(Balances::free_balance(4), 1_000_000);
        assert!(!Solvers::<Test>::contains_key(4));

        assert_eq!(Balances::reserved_balance(1), 0);
        assert_eq!(
            Balances::free_balance(2),
            1_000_051 - <Balances as frame_support::traits::Currency<AccountId>>::minimum_balance()
        );
        assert_eq!(
            Balances::free_balance(3),
            1_000_050 - <Balances as frame_support::traits::Currency<AccountId>>::minimum_balance()
        );
    });
}

#[test]
fn claim_reward_top_n_weighted_splits_by_rank() {
    new_test_ext().execute_with(|| {
        assert_ok!(QuantumComputeMempool::register_solver(
            RuntimeOrigin::signed(2),
            MinerType::Cpu
        ));
        assert_ok!(QuantumComputeMempool::register_solver(
            RuntimeOrigin::signed(3),
            MinerType::Gpu
        ));
        let spec_id = register_spec();
        assert_ok!(QuantumComputeMempool::propose_job(
            RuntimeOrigin::signed(1),
            spec_id,
            weighted_params(),
            100,
            JobMode::Open,
            RewardResolution::TopNWeighted { n: 2 },
            2,
            1,
            ResultDelivery::OnChainOnly,
        ));

        assert_ok!(QuantumComputeMempool::submit_solution(
            RuntimeOrigin::signed(2),
            0,
            sample_solution(),
        ));
        assert_ok!(QuantumComputeMempool::submit_solution(
            RuntimeOrigin::signed(3),
            0,
            alternate_solution(),
        ));

        run_to_block(2);
        assert!(!Solvers::<Test>::contains_key(4));
        assert_ok!(QuantumComputeMempool::claim_reward(
            RuntimeOrigin::signed(4),
            0
        ));
        // Direct pallet calls do not charge transaction fees; the caller gets no reward.
        assert_eq!(Balances::free_balance(4), 1_000_000);
        assert!(!Solvers::<Test>::contains_key(4));

        assert_eq!(Balances::reserved_balance(1), 0);
        assert_eq!(
            Balances::free_balance(2),
            1_000_067 - <Balances as frame_support::traits::Currency<AccountId>>::minimum_balance()
        );
        assert_eq!(
            Balances::free_balance(3),
            1_000_033 - <Balances as frame_support::traits::Currency<AccountId>>::minimum_balance()
        );
    });
}

/// One row of the expiry delivery matrix.
struct DeliveryCase {
    name: &'static str,
    mode: crate::JobModeOf<Test>,
    resolution: RewardResolution,
    reward: u128,
    delivery: ResultDelivery,
    endpoint: &'static [u8],
    solvers: &'static [(AccountId, MinerType, bool)],
    /// Expected `(solver, energy_milli, amount)` per winner.
    winners: &'static [(AccountId, i64, u128)],
    /// `Some(true)` requires a `ResultReady` event, `None` does not check.
    event_emitted: Option<bool>,
    /// `Some(true)` requires a stored poll result, `Some(false)` forbids it.
    result_stored: Option<bool>,
}

#[test]
fn expiry_delivers_results_according_to_the_delivery_mode() {
    let callback = b"https://solver.example/callback";
    let poll = b"https://solver.example/poll";
    let cases = [
        DeliveryCase {
            name: "callback emits one winner",
            mode: JobMode::Open,
            resolution: RewardResolution::SingleBest,
            reward: 100,
            delivery: ResultDelivery::Callback {
                endpoint: bounded(callback.to_vec()),
            },
            endpoint: callback,
            solvers: &[(2, MinerType::Cpu, false)],
            winners: &[(2, -1_000, 100)],
            event_emitted: Some(true),
            result_stored: None,
        },
        DeliveryCase {
            name: "callback emits all winners",
            mode: JobMode::Open,
            resolution: RewardResolution::TopNEqual { n: 2 },
            reward: 101,
            delivery: ResultDelivery::Callback {
                endpoint: bounded(callback.to_vec()),
            },
            endpoint: callback,
            solvers: &[(2, MinerType::Cpu, false), (3, MinerType::Gpu, true)],
            winners: &[(2, -1_000, 51), (3, 1_000, 50)],
            event_emitted: Some(true),
            result_stored: None,
        },
        DeliveryCase {
            name: "callback with poll persists the result",
            mode: JobMode::Bid {
                miners: Some(bounded(vec![2])),
                miner_types: None,
            },
            resolution: RewardResolution::SingleBest,
            reward: 100,
            delivery: ResultDelivery::CallbackWithPoll {
                endpoint: bounded(poll.to_vec()),
            },
            endpoint: poll,
            solvers: &[(2, MinerType::Cpu, false)],
            winners: &[(2, -1_000, 100)],
            event_emitted: None,
            result_stored: Some(true),
        },
        DeliveryCase {
            name: "callback only does not persist the result",
            mode: JobMode::Open,
            resolution: RewardResolution::SingleBest,
            reward: 100,
            delivery: ResultDelivery::Callback {
                endpoint: bounded(callback.to_vec()),
            },
            endpoint: callback,
            solvers: &[(2, MinerType::Cpu, false)],
            winners: &[(2, -1_000, 100)],
            event_emitted: None,
            result_stored: Some(false),
        },
    ];

    for case in cases {
        let name = case.name;
        new_test_ext().execute_with(|| {
            for (account, miner_type, _) in case.solvers {
                assert_ok!(QuantumComputeMempool::register_solver(
                    RuntimeOrigin::signed(*account),
                    *miner_type
                ));
            }
            let spec_id = register_spec();
            assert_ok!(QuantumComputeMempool::propose_job(
                RuntimeOrigin::signed(1),
                spec_id,
                sample_params(),
                case.reward,
                case.mode,
                case.resolution,
                2,
                1,
                case.delivery,
            ));
            for (account, _, alternate) in case.solvers {
                let solution = if *alternate {
                    alternate_solution()
                } else {
                    sample_solution()
                };
                assert_ok!(QuantumComputeMempool::submit_solution(
                    RuntimeOrigin::signed(*account),
                    0,
                    solution,
                ));
            }

            run_to_block(2);

            let endpoint =
                bounded::<u8, frame_support::traits::ConstU32<256>>(case.endpoint.to_vec());
            if case.event_emitted == Some(true) {
                let found = System::events().into_iter().any(|record| {
                    matches!(
                        record.event,
                        RuntimeEvent::QuantumComputeMempool(
                            QuantumComputeMempoolEvent::ResultReady {
                                order_id: 0,
                                winners: ref summaries,
                                endpoint: ref emitted,
                            }
                        ) if emitted == &endpoint
                            && summaries
                                .iter()
                                .map(|w| (w.solver, w.energy_milli, w.amount))
                                .collect::<Vec<_>>()
                                == case.winners
                    )
                });
                assert!(found, "{name}: ResultReady event with the expected winners");
            }
            match case.result_stored {
                Some(true) => {
                    let result = QuantumComputeMempool::result_for_order(0).unwrap();
                    assert_eq!(result.endpoint, endpoint, "{name}");
                    assert_eq!(result.resolution, case.resolution, "{name}");
                    assert_eq!(result.settled_at, 2, "{name}");
                    assert_eq!(
                        result
                            .winners
                            .iter()
                            .map(|w| (w.solver, w.energy_milli, w.amount))
                            .collect::<Vec<_>>(),
                        case.winners,
                        "{name}"
                    );
                }
                Some(false) => assert!(
                    QuantumComputeMempool::result_for_order(0).is_none(),
                    "{name}: no stored result"
                ),
                None => {}
            }

            // A later claim neither pays a stranger nor re-emits or rewrites the result.
            let result_before = crate::OrderResults::<Test>::get(0);
            System::reset_events();
            assert!(!Solvers::<Test>::contains_key(4), "{name}");
            assert_ok!(QuantumComputeMempool::claim_reward(
                RuntimeOrigin::signed(4),
                0
            ));
            assert_eq!(Balances::free_balance(4), 1_000_000, "{name}");
            assert!(!Solvers::<Test>::contains_key(4), "{name}");
            assert_eq!(crate::OrderResults::<Test>::get(0), result_before, "{name}");
            assert!(
                !System::events().iter().any(|record| matches!(
                    record.event,
                    RuntimeEvent::QuantumComputeMempool(
                        QuantumComputeMempoolEvent::ResultReady { .. }
                    )
                )),
                "{name}: claim must not emit ResultReady"
            );
        });
    }
}

#[test]
fn purge_result_rejects_before_ttl() {
    new_test_ext().execute_with(|| {
        assert_ok!(QuantumComputeMempool::register_solver(
            RuntimeOrigin::signed(2),
            MinerType::Cpu
        ));
        let spec_id = register_spec();
        let endpoint = bounded::<u8, frame_support::traits::ConstU32<256>>(
            b"https://solver.example/poll".to_vec(),
        );
        assert_ok!(QuantumComputeMempool::propose_job(
            RuntimeOrigin::signed(1),
            spec_id,
            sample_params(),
            100,
            JobMode::Bid {
                miners: Some(bounded(vec![2])),
                miner_types: None,
            },
            RewardResolution::SingleBest,
            2,
            1,
            ResultDelivery::CallbackWithPoll { endpoint },
        ));
        assert_ok!(QuantumComputeMempool::submit_solution(
            RuntimeOrigin::signed(2),
            0,
            sample_solution(),
        ));

        run_to_block(2);
        assert_ok!(QuantumComputeMempool::claim_reward(
            RuntimeOrigin::signed(2),
            0
        ));

        assert_noop!(
            QuantumComputeMempool::purge_result(RuntimeOrigin::signed(3), 0),
            crate::Error::<Test>::ResultTtlNotElapsed
        );
    });
}

#[test]
fn purge_result_is_permissionless_after_ttl() {
    new_test_ext().execute_with(|| {
        assert_ok!(QuantumComputeMempool::register_solver(
            RuntimeOrigin::signed(2),
            MinerType::Cpu
        ));
        let spec_id = register_spec();
        let endpoint = bounded::<u8, frame_support::traits::ConstU32<256>>(
            b"https://solver.example/poll".to_vec(),
        );
        assert_ok!(QuantumComputeMempool::propose_job(
            RuntimeOrigin::signed(1),
            spec_id,
            sample_params(),
            100,
            JobMode::Bid {
                miners: Some(bounded(vec![2])),
                miner_types: None,
            },
            RewardResolution::SingleBest,
            2,
            1,
            ResultDelivery::CallbackWithPoll { endpoint },
        ));
        assert_ok!(QuantumComputeMempool::submit_solution_with_payee(
            RuntimeOrigin::signed(2),
            0,
            sample_solution(),
            payee(20033, 2),
        ));

        run_to_block(2);
        assert_ok!(QuantumComputeMempool::claim_reward(
            RuntimeOrigin::signed(2),
            0
        ));

        run_to_block(12);
        assert_ok!(QuantumComputeMempool::purge_result(
            RuntimeOrigin::signed(4),
            0
        ));

        assert!(QuantumComputeMempool::result_for_order(0).is_none());
        assert_eq!(crate::OrderPayees::<Test>::get(0, 2), Some(payee(20033, 2)));
    });
}

#[test]
fn propose_job_dispatch_info_uses_call_dimensions() {
    use crate::weights::WeightInfo;
    use frame_support::dispatch::GetDispatchInfo;

    new_test_ext().execute_with(|| {
        let mode = JobMode::Bid {
            miners: Some(bounded(vec![2, 3])),
            miner_types: Some(bounded(vec![
                MinerType::Cpu,
                MinerType::Gpu,
                MinerType::QpuDwave,
            ])),
        };
        let call = crate::Call::<Test>::propose_job {
            spec_id: QuantumComputeMempool::default_ising_spec_id(),
            ising_params: sample_params(),
            reward: MinReward::get(),
            mode,
            resolution: RewardResolution::SingleBest,
            deadline_blocks: 2,
            block_wait: 1,
            delivery: ResultDelivery::OnChainOnly,
        };

        assert_eq!(
            call.get_dispatch_info().call_weight,
            <() as WeightInfo>::propose_job(2, 1, 2, 3),
        );
    });
}

#[test]
fn submit_solution_dispatch_info_charges_configured_maxima() {
    use crate::weights::WeightInfo;
    use frame_support::dispatch::GetDispatchInfo;

    new_test_ext().execute_with(|| {
        let call = crate::Call::<Test>::submit_solution {
            order_id: 0,
            solutions: sample_solution(),
        };

        assert_eq!(
            call.get_dispatch_info().call_weight,
            <() as WeightInfo>::submit_solution(
                MaxNodes::get(),
                MaxEdges::get(),
                MaxSolutions::get(),
            )
            .saturating_add(QuantumComputeMempool::transform_weight(
                MaxTransformSteps::get(),
                true
            )),
        );
    });
}

#[test]
fn submit_solution_enforces_the_energy_ceiling() {
    // sample_solution() scores -1_000; alternate_solution() scores +1_000.
    // (name, max_energy_milli, submitted, kept or the error)
    let both: crate::SolutionsOf<Test> = bounded(vec![
        alternate_solution()[0].clone(),
        sample_solution()[0].clone(),
    ]);
    let cases: [(
        &str,
        i64,
        crate::SolutionsOf<Test>,
        Option<crate::SolutionsOf<Test>>,
    ); 3] = [
        ("above the ceiling", 0, alternate_solution(), None),
        (
            "at the ceiling",
            -1_000,
            sample_solution(),
            Some(sample_solution()),
        ),
        (
            "mixed keeps only the vector within it",
            0,
            both,
            Some(sample_solution()),
        ),
    ];
    for (name, ceiling, submitted, kept) in cases {
        new_test_ext().execute_with(|| {
            assert_ok!(QuantumComputeMempool::register_solver(
                RuntimeOrigin::signed(2),
                MinerType::Cpu
            ));
            let spec_id = register_spec();
            let mut params = sample_params();
            params.max_energy_milli = Some(ceiling);
            assert_ok!(QuantumComputeMempool::propose_job(
                RuntimeOrigin::signed(1),
                spec_id,
                params,
                100,
                JobMode::Open,
                RewardResolution::SingleBest,
                5,
                2,
                ResultDelivery::OnChainOnly,
            ));

            let result =
                QuantumComputeMempool::submit_solution(RuntimeOrigin::signed(2), 0, submitted);
            match kept {
                None => {
                    assert_noop!(
                        result.map_err(|error| error.error),
                        crate::Error::<Test>::InsufficientEnergy
                    );
                }
                Some(expected) => {
                    assert_ok!(result);
                    assert_eq!(
                        OrderSolutions::<Test>::get(0, 2).unwrap().solutions,
                        expected,
                        "{name}"
                    );
                }
            }
        });
    }
}

/// Free balance of order `order_id`'s reward escrow account (W1-006).
fn escrow_balance(order_id: u64) -> u128 {
    Balances::free_balance(QuantumComputeMempool::escrow_account(order_id))
}

fn propose_single_best(proposer: AccountId, deadline_blocks: u64, block_wait: u64) -> u64 {
    let spec_id = match JobSpecs::<Test>::iter_keys().next() {
        Some(spec_id) => spec_id,
        None => register_spec(),
    };
    let order_id = NextOrderId::<Test>::get();
    assert_ok!(QuantumComputeMempool::propose_job(
        RuntimeOrigin::signed(proposer),
        spec_id,
        sample_params(),
        100,
        JobMode::Open,
        RewardResolution::SingleBest,
        deadline_blocks,
        block_wait,
        ResultDelivery::OnChainOnly,
    ));
    order_id
}

fn bucket_ids(block: u64) -> Vec<u64> {
    let mut ids: Vec<u64> = OrdersExpiringAt::<Test>::iter_key_prefix(block).collect();
    ids.sort_unstable();
    ids
}

#[test]
fn propose_job_schedules_expiry_at_hard_deadline() {
    new_test_ext().execute_with(|| {
        let order_id = propose_single_best(1, 5, 2);
        assert_eq!(bucket_ids(6), vec![order_id]);
    });
}

/// W3-006: `deadline_blocks` is at least 1, so an order is never due in the
/// block it was proposed in; the minimum lands in the next block's bucket.
#[test]
fn propose_job_rejects_a_zero_deadline_and_schedules_the_minimum_next_block() {
    new_test_ext().execute_with(|| {
        // A zero block wait: below the runtimes' `MinBlockWait`, a lifecycle
        // edge the mock still exercises.
        MinBlockWait::set(0);
        let spec_id = register_spec();
        assert_noop!(
            QuantumComputeMempool::propose_job(
                RuntimeOrigin::signed(1),
                spec_id,
                sample_params(),
                100,
                JobMode::Open,
                RewardResolution::SingleBest,
                0,
                0,
                ResultDelivery::OnChainOnly,
            ),
            crate::Error::<Test>::DeadlineTooShort
        );
        let order_id = propose_single_best(1, 1, 0);
        assert_eq!(bucket_ids(1), Vec::<u64>::new());
        assert_eq!(bucket_ids(2), vec![order_id]);
    });
}

#[test]
fn first_solution_moves_expiry_to_block_wait() {
    new_test_ext().execute_with(|| {
        assert_ok!(QuantumComputeMempool::register_solver(
            RuntimeOrigin::signed(2),
            MinerType::Cpu
        ));
        let order_id = propose_single_best(1, 5, 1);
        System::set_block_number(2);
        assert_ok!(QuantumComputeMempool::submit_solution(
            RuntimeOrigin::signed(2),
            order_id,
            sample_solution(),
        ));
        assert_eq!(bucket_ids(6), Vec::<u64>::new());
        assert_eq!(bucket_ids(3), vec![order_id]);
    });
}

#[test]
fn first_solution_with_zero_block_wait_schedules_next_block() {
    new_test_ext().execute_with(|| {
        // A zero block wait: below the runtimes' `MinBlockWait`, a lifecycle
        // edge the mock still exercises.
        MinBlockWait::set(0);
        assert_ok!(QuantumComputeMempool::register_solver(
            RuntimeOrigin::signed(2),
            MinerType::Cpu
        ));
        let order_id = propose_single_best(1, 5, 0);
        System::set_block_number(2);
        assert_ok!(QuantumComputeMempool::submit_solution(
            RuntimeOrigin::signed(2),
            order_id,
            sample_solution(),
        ));
        assert_eq!(bucket_ids(6), Vec::<u64>::new());
        assert_eq!(bucket_ids(2), Vec::<u64>::new());
        assert_eq!(bucket_ids(3), vec![order_id]);
    });
}

#[test]
fn first_solution_keeps_hard_deadline_when_block_wait_is_not_sooner() {
    new_test_ext().execute_with(|| {
        assert_ok!(QuantumComputeMempool::register_solver(
            RuntimeOrigin::signed(2),
            MinerType::Cpu
        ));
        let order_id = propose_single_best(1, 2, 5);
        assert_ok!(QuantumComputeMempool::submit_solution(
            RuntimeOrigin::signed(2),
            order_id,
            sample_solution(),
        ));
        assert_eq!(bucket_ids(3), vec![order_id]);
        assert_eq!(OrdersExpiringAt::<Test>::iter().count(), 1);
    });
}

#[test]
fn second_solution_does_not_reschedule() {
    new_test_ext().execute_with(|| {
        assert_ok!(QuantumComputeMempool::register_solver(
            RuntimeOrigin::signed(2),
            MinerType::Cpu
        ));
        assert_ok!(QuantumComputeMempool::register_solver(
            RuntimeOrigin::signed(3),
            MinerType::Gpu
        ));
        let order_id = propose_single_best(1, 5, 2);
        assert_ok!(QuantumComputeMempool::submit_solution(
            RuntimeOrigin::signed(2),
            order_id,
            sample_solution(),
        ));
        System::set_block_number(2);
        assert_ok!(QuantumComputeMempool::submit_solution(
            RuntimeOrigin::signed(3),
            order_id,
            alternate_solution(),
        ));
        assert_eq!(bucket_ids(3), vec![order_id]);
        assert_eq!(OrdersExpiringAt::<Test>::iter().count(), 1);
    });
}

#[test]
fn on_initialize_charges_proof_weight_when_no_order_expires() {
    new_test_ext().execute_with(|| {
        let weight = QuantumComputeMempool::on_initialize(1);
        assert!(weight.proof_size() > 0);
    });
}

/// E1f: the hook charges every expiry bucket its finalise pass visits, even
/// an empty one -- in `weights::on_initialize_weight`, two reads and 5,000 B
/// of proof a visit -- not only the orders it finalises.
#[test]
fn on_initialize_charges_each_empty_expiry_bucket_it_visits() {
    use crate::weights::on_initialize_weight;
    use frame_support::weights::Weight;
    new_test_ext().execute_with(|| {
        System::set_block_number(3);
        assert_eq!(NextExpiryBucket::<Test>::get(), 0);
        assert_eq!(crate::NextPruneBucket::<Test>::get(), None);
        let charged = QuantumComputeMempool::on_initialize(3);
        // Buckets 0 to 3, all empty: four visits, nothing finalised, and
        // no prune pass (no prune bucket is scheduled).
        let visited = NextExpiryBucket::<Test>::get();
        assert_eq!(visited, 4);
        assert_eq!(
            charged,
            on_initialize_weight::<Test>(0, 0, visited, 0, 0, 0, 0)
        );
        let db = <Test as frame_system::Config>::DbWeight::get();
        assert_eq!(
            charged.saturating_sub(on_initialize_weight::<Test>(0, 0, 0, 0, 0, 0, 0)),
            db.reads(2 * visited)
                .saturating_add(Weight::from_parts(0, 5_000 * visited))
        );
    });
}

#[test]
fn on_initialize_expires_order_at_hard_deadline_without_a_touching_extrinsic() {
    new_test_ext().execute_with(|| {
        let order_id = propose_single_best(1, 2, 5);

        run_to_block(2);
        assert_eq!(
            JobOrders::<Test>::get(order_id).unwrap().status,
            OrderStatus::Opened
        );
        assert!(OpenOrders::<Test>::contains_key(order_id));

        run_to_block(3);
        // W3-006: unsolved, so finalisation also closes it.
        assert_eq!(
            JobOrders::<Test>::get(order_id).unwrap().status,
            OrderStatus::Closed
        );
        assert!(!OpenOrders::<Test>::contains_key(order_id));
        assert_eq!(bucket_ids(3), Vec::<u64>::new());
        assert_eq!(NextExpiryBucket::<Test>::get(), 4);
        let expired = System::events().into_iter().any(|record| {
            matches!(
                record.event,
                RuntimeEvent::QuantumComputeMempool(QuantumComputeMempoolEvent::OrderExpired {
                    order_id: emitted
                }) if emitted == order_id
            )
        });
        assert!(expired);
    });
}

#[test]
fn on_initialize_expires_order_after_block_wait() {
    new_test_ext().execute_with(|| {
        assert_ok!(QuantumComputeMempool::register_solver(
            RuntimeOrigin::signed(2),
            MinerType::Cpu
        ));
        let order_id = propose_single_best(1, 10, 1);
        assert_ok!(QuantumComputeMempool::submit_solution(
            RuntimeOrigin::signed(2),
            order_id,
            sample_solution(),
        ));

        run_to_block(2);
        assert_eq!(
            JobOrders::<Test>::get(order_id).unwrap().status,
            OrderStatus::Expired
        );
    });
}

/// Nine orders expiring in one block with a cap of eight.
fn propose_nine_orders_expiring_at_block_2() -> Vec<u64> {
    let mut ids = Vec::new();
    // MaxOrdersPerProposer is 8 in the mock, so split across two proposers.
    for _ in 0..8 {
        ids.push(propose_single_best(1, 1, 1));
    }
    ids.push(propose_single_best(2, 1, 1));
    ids
}

fn status_count(ids: &[u64], status: OrderStatus) -> usize {
    ids.iter()
        .filter(|id| JobOrders::<Test>::get(**id).unwrap().status == status)
        .count()
}

#[test]
fn on_initialize_finalises_at_most_the_per_block_cap_and_carries_overflow() {
    new_test_ext().execute_with(|| {
        let ids = propose_nine_orders_expiring_at_block_2();
        assert_eq!(bucket_ids(2).len(), 9);

        run_to_block(2);
        assert_eq!(status_count(&ids, OrderStatus::Closed), 8);
        assert_eq!(status_count(&ids, OrderStatus::Opened), 1);
        assert_eq!(bucket_ids(2).len(), 1);
        assert_eq!(crate::OldestExpiryBucket::<Test>::get(), 2);
        assert_eq!(NextExpiryBucket::<Test>::get(), 3);

        run_to_block(3);
        assert_eq!(status_count(&ids, OrderStatus::Closed), 9);
        assert_eq!(bucket_ids(2), Vec::<u64>::new());
        assert_eq!(NextExpiryBucket::<Test>::get(), 4);
    });
}

#[test]
fn on_initialize_visits_at_most_eight_buckets_per_block_and_resumes() {
    new_test_ext().execute_with(|| {
        let order_id = propose_single_best(1, 20, 20);
        assert_eq!(bucket_ids(21), vec![order_id]);
        assert_eq!(NextExpiryBucket::<Test>::get(), 0);
        System::set_block_number(21);

        QuantumComputeMempool::on_initialize(21);
        assert_eq!(NextExpiryBucket::<Test>::get(), 8);
        assert_eq!(
            JobOrders::<Test>::get(order_id).unwrap().status,
            OrderStatus::Opened
        );

        QuantumComputeMempool::on_initialize(21);
        assert_eq!(NextExpiryBucket::<Test>::get(), 16);
        assert_eq!(
            JobOrders::<Test>::get(order_id).unwrap().status,
            OrderStatus::Opened
        );

        QuantumComputeMempool::on_initialize(21);
        assert_eq!(NextExpiryBucket::<Test>::get(), 22);
        assert_eq!(
            JobOrders::<Test>::get(order_id).unwrap().status,
            OrderStatus::Closed
        );
    });
}

/// W3-006 (design §B4 v2 item 3): a due order the backlogged queue has not
/// reached is finalised by `reclaim_order` itself -- auto-closed, refunded,
/// `Ok` -- and the queue does not touch it again.
#[test]
fn reclaim_order_finalises_a_due_order_lazily_under_backlog() {
    new_test_ext().execute_with(|| {
        let ids = propose_nine_orders_expiring_at_block_2();
        run_to_block(2);
        let lagging = *ids
            .iter()
            .find(|id| JobOrders::<Test>::get(**id).unwrap().status == OrderStatus::Opened)
            .unwrap();
        let order = JobOrders::<Test>::get(lagging).unwrap();
        let bucket = QuantumComputeMempool::bucket_of(&order);
        assert!(
            OrdersExpiringAt::<Test>::contains_key(bucket, lagging),
            "queued"
        );

        System::reset_events();
        assert_ok!(QuantumComputeMempool::reclaim_order(
            RuntimeOrigin::signed(order.proposer),
            lagging
        ));
        assert_eq!(
            JobOrders::<Test>::get(lagging).unwrap().status,
            OrderStatus::Closed
        );
        assert_eq!(escrow_balance(lagging), 0);
        assert!(!OrdersExpiringAt::<Test>::contains_key(bucket, lagging));
        let reclaimed = || {
            System::events()
                .into_iter()
                .filter(|record| {
                    matches!(
                        record.event,
                        RuntimeEvent::QuantumComputeMempool(
                            QuantumComputeMempoolEvent::RewardReclaimed { order_id, .. }
                        ) if order_id == lagging
                    )
                })
                .count()
        };
        assert_eq!(reclaimed(), 1);

        run_to_block(3);
        assert_eq!(reclaimed(), 1, "the queue does not finalise it again");
        assert_eq!(status_count(&ids, OrderStatus::Closed), 9);
    });
}

#[test]
fn submit_solution_is_rejected_at_expiry_even_when_finalisation_lags() {
    new_test_ext().execute_with(|| {
        assert_ok!(QuantumComputeMempool::register_solver(
            RuntimeOrigin::signed(3),
            MinerType::Cpu
        ));
        let ids = propose_nine_orders_expiring_at_block_2();
        run_to_block(2);
        let lagging = *ids
            .iter()
            .find(|id| JobOrders::<Test>::get(**id).unwrap().status == OrderStatus::Opened)
            .unwrap();

        assert_noop!(
            QuantumComputeMempool::submit_solution(
                RuntimeOrigin::signed(3),
                lagging,
                sample_solution()
            )
            .map_err(|error| error.error),
            crate::Error::<Test>::OrderNotOpen
        );
    });
}

#[test]
fn claim_reward_pays_without_emitting_result_ready() {
    new_test_ext().execute_with(|| {
        assert_ok!(QuantumComputeMempool::register_solver(
            RuntimeOrigin::signed(2),
            MinerType::Cpu
        ));
        let spec_id = register_spec();
        let endpoint = bounded::<u8, frame_support::traits::ConstU32<256>>(
            b"https://solver.example/callback".to_vec(),
        );
        assert_ok!(QuantumComputeMempool::propose_job(
            RuntimeOrigin::signed(1),
            spec_id,
            sample_params(),
            100,
            JobMode::Open,
            RewardResolution::SingleBest,
            2,
            1,
            ResultDelivery::Callback { endpoint },
        ));
        assert_ok!(QuantumComputeMempool::submit_solution(
            RuntimeOrigin::signed(2),
            0,
            sample_solution(),
        ));
        run_to_block(2);
        System::reset_events();

        assert_ok!(QuantumComputeMempool::claim_reward(
            RuntimeOrigin::signed(2),
            0
        ));

        let events: Vec<_> = System::events()
            .into_iter()
            .map(|record| record.event)
            .collect();
        assert!(!events.iter().any(|event| matches!(
            event,
            RuntimeEvent::QuantumComputeMempool(QuantumComputeMempoolEvent::ResultReady { .. })
        )));
        assert!(events.iter().any(|event| matches!(
            event,
            RuntimeEvent::QuantumComputeMempool(QuantumComputeMempoolEvent::RewardClaimed {
                order_id: 0,
                solver: 2,
                amount: 100,
            })
        )));
        assert!(events.iter().any(|event| matches!(
            event,
            RuntimeEvent::QuantumComputeMempool(QuantumComputeMempoolEvent::OrderClosed {
                order_id: 0,
                successful: true,
            })
        )));
        assert_eq!(
            Balances::free_balance(2),
            1_000_100 - <Balances as frame_support::traits::Currency<AccountId>>::minimum_balance()
        );
    });
}

#[test]
fn expiry_without_solutions_emits_no_result_ready() {
    new_test_ext().execute_with(|| {
        let spec_id = register_spec();
        let endpoint = bounded::<u8, frame_support::traits::ConstU32<256>>(
            b"https://solver.example/poll".to_vec(),
        );
        assert_ok!(QuantumComputeMempool::propose_job(
            RuntimeOrigin::signed(1),
            spec_id,
            sample_params(),
            100,
            JobMode::Bid {
                miners: Some(bounded(vec![2])),
                miner_types: None,
            },
            RewardResolution::SingleBest,
            1,
            1,
            ResultDelivery::CallbackWithPoll { endpoint },
        ));

        run_to_block(2);

        assert_eq!(
            JobOrders::<Test>::get(0).unwrap().status,
            OrderStatus::Closed
        );
        assert!(QuantumComputeMempool::result_for_order(0).is_none());
        assert!(!System::events().into_iter().any(|record| matches!(
            record.event,
            RuntimeEvent::QuantumComputeMempool(QuantumComputeMempoolEvent::ResultReady { .. })
        )));
    });
}

#[test]
fn settlement_wrapper_maximizes_complete_weights_and_floors_both_providers() {
    use crate::{benchmark_weights, weights};
    use frame_support::weights::constants::RocksDbWeight;
    use weights::WeightInfo;

    let generated = <() as benchmark_weights::WeightInfo>::claim_reward();
    let generic =
        <benchmark_weights::SubstrateWeight<Test> as benchmark_weights::WeightInfo>::claim_reward();
    let test_db: frame_support::weights::RuntimeDbWeight =
        <Test as frame_system::Config>::DbWeight::get();
    // Both generated implementations must have the same measured base once
    // the modeled DB accesses are removed. Reference regeneration may replace
    // that base without changing this accounting contract.
    //
    // The accesses are the benchmark's `r:`/`w:` totals, pinned so that a
    // regeneration that changes them is reviewed against the code path. At
    // the d102f1a reference run they are 70/71: 69/69 before, plus the
    // pruning schedule a settled order now writes -- `NextPruneBucket`
    // (r:1 w:1) and `OrdersPrunableAt` (w:1). The call also adds
    // `schedule_order_pruning_weight` on top, so those are counted twice.
    const CLAIM_REWARD_READS_WRITES: (u64, u64) = (70, 71);
    let (reads, writes) = CLAIM_REWARD_READS_WRITES;
    assert_eq!(
        generated.ref_time() - RocksDbWeight::get().reads_writes(reads, writes).ref_time(),
        generic.ref_time() - test_db.reads_writes(reads, writes).ref_time(),
    );
    assert_eq!(
        <() as WeightInfo>::claim_reward().ref_time(),
        generated
            .max(<() as benchmark_weights::WeightInfo>::claim_reward_dust())
            .ref_time()
    );
    assert!(<() as WeightInfo>::claim_reward().proof_size() >= weights::CLAIM_REWARD_PROOF_FLOOR);
    let composed = <weights::SubstrateWeight<Test> as WeightInfo>::claim_reward();
    assert_eq!(composed, generic
        .max(<benchmark_weights::SubstrateWeight<Test> as benchmark_weights::WeightInfo>::claim_reward_dust())
        .max(frame_support::weights::Weight::from_parts(0, weights::CLAIM_REWARD_PROOF_FLOOR)));
    assert!(composed.proof_size() >= weights::CLAIM_REWARD_PROOF_FLOOR);
    assert!(weights::claim_reward_proof_envelope::<Test>() <= weights::CLAIM_REWARD_PROOF_FLOOR);
}

#[test]
fn only_strict_improvements_replace_payloads_for_every_payout_mode() {
    for resolution in [
        RewardResolution::SingleBest,
        RewardResolution::TopNEqual { n: 2 },
        RewardResolution::TopNWeighted { n: 2 },
    ] {
        new_test_ext().execute_with(|| {
            let spec = register_spec();
            for solver in [2, 3] {
                assert_ok!(QuantumComputeMempool::register_solver(
                    RuntimeOrigin::signed(solver),
                    MinerType::Cpu
                ));
            }
            assert_ok!(QuantumComputeMempool::propose_job(
                RuntimeOrigin::signed(1),
                spec,
                weighted_params(),
                100,
                JobMode::Open,
                resolution,
                10,
                5,
                ResultDelivery::OnChainOnly
            ));
            // Initial +500, then strictly better -1500. A third vector has +1500.
            assert_ok!(QuantumComputeMempool::submit_solution(
                RuntimeOrigin::signed(2),
                0,
                alternate_solution()
            ));
            for spins in [vec![1, -1], vec![-1, 1]] {
                assert_noop!(
                    QuantumComputeMempool::submit_solution(
                        RuntimeOrigin::signed(2),
                        0,
                        bounded(vec![bounded(spins)])
                    )
                    .map_err(|error| error.error),
                    crate::Error::<Test>::SolutionNotImproved
                );
            }
            assert_ok!(QuantumComputeMempool::submit_solution(
                RuntimeOrigin::signed(2),
                0,
                sample_solution()
            ));
            let accepted = OrderSolutions::<Test>::get(0, 2).unwrap();
            assert_eq!(accepted.best_energy_milli, -1500);
            assert_eq!(accepted.solutions, sample_solution());
            assert_eq!(JobOrders::<Test>::get(0).unwrap().solution_count, 1);
            assert_eq!(Solvers::<Test>::get(2).unwrap().solutions_submitted, 2);
            assert_noop!(
                QuantumComputeMempool::submit_solution(
                    RuntimeOrigin::signed(2),
                    0,
                    alternate_solution()
                )
                .map_err(|error| error.error),
                crate::Error::<Test>::SolutionNotImproved
            );
            // Both the current and previous answer remain protected.
            for copy in [sample_solution(), alternate_solution()] {
                assert_noop!(
                    QuantumComputeMempool::submit_solution(RuntimeOrigin::signed(3), 0, copy)
                        .map_err(|error| error.error),
                    crate::Error::<Test>::DuplicateAnswer
                );
            }
            match resolution {
                RewardResolution::SingleBest => {
                    assert_eq!(OrderFrontRunner::<Test>::get(0).unwrap().solver, 2)
                }
                _ => assert_eq!(
                    crate::OrderTopSolvers::<Test>::get(0)
                        .iter()
                        .map(|s| s.solver)
                        .collect::<Vec<_>>(),
                    vec![2]
                ),
            }
        });
    }
}

#[test]
fn stored_subset_always_contains_its_ranked_energy_vector() {
    // [1, -1] and [-1, 1] are global flips (energies 500 and 1500 under
    // weighted_params), so they are one answer (W1-004) and only the
    // lower-energy [1, -1] is kept: three rows give two distinct answers.
    for count in [None, Some(0), Some(1), Some(2)] {
        new_test_ext().execute_with(|| {
            let spec = register_spec();
            assert_ok!(QuantumComputeMempool::register_solver(
                RuntimeOrigin::signed(2),
                MinerType::Cpu
            ));
            let mut params = weighted_params();
            params.min_solutions = count;
            assert_ok!(QuantumComputeMempool::propose_job(
                RuntimeOrigin::signed(1),
                spec,
                params,
                100,
                JobMode::Open,
                RewardResolution::SingleBest,
                10,
                5,
                ResultDelivery::OnChainOnly
            ));
            let inputs = bounded(vec![
                bounded(vec![1, -1]),
                bounded(vec![1, 1]),
                bounded(vec![-1, 1]),
            ]);
            assert_ok!(QuantumComputeMempool::submit_solution(
                RuntimeOrigin::signed(2),
                0,
                inputs
            ));
            let stored = OrderSolutions::<Test>::get(0, 2).unwrap();
            assert_eq!(stored.solutions[0].as_slice(), &[1, 1]);
            assert_eq!(stored.solutions.len(), count.unwrap_or(2).max(1) as usize);
            let order = JobOrders::<Test>::get(0).unwrap();
            let p = order.ising_params;
            let minimum = stored
                .solutions
                .iter()
                .map(|v| {
                    quantum_validation::energy_of_solution(
                        v.as_slice(),
                        p.h_values.as_slice(),
                        p.edges.as_slice(),
                        p.j_values.as_slice(),
                        p.nodes.as_slice(),
                    )
                    .unwrap()
                })
                .min()
                .unwrap();
            assert_eq!(minimum, stored.best_energy_milli);
            assert_eq!(
                minimum,
                OrderFrontRunner::<Test>::get(0).unwrap().energy_milli
            );
            // The flip class keeps its lowest-energy member, [1, -1].
            if stored.solutions.len() > 1 {
                assert_eq!(stored.solutions[1].as_slice(), &[1, -1]);
            }
        });
    }
}

#[test]
fn copies_and_flips_do_not_count_as_distinct_answers() {
    // W1-004. Requiring three answers from rows that hold only two distinct
    // ones fails, and one answer submitted four times (with flips) is one.
    for (rows, count) in [
        (vec![vec![1, -1], vec![1, 1], vec![-1, 1]], 3),
        (vec![vec![1, 1], vec![-1, -1], vec![1, 1], vec![-1, -1]], 2),
    ] {
        new_test_ext().execute_with(|| {
            let spec = register_spec();
            assert_ok!(QuantumComputeMempool::register_solver(
                RuntimeOrigin::signed(2),
                MinerType::Cpu
            ));
            let mut params = weighted_params();
            params.min_solutions = Some(count);
            assert_ok!(QuantumComputeMempool::propose_job(
                RuntimeOrigin::signed(1),
                spec,
                params,
                100,
                JobMode::Open,
                RewardResolution::SingleBest,
                10,
                5,
                ResultDelivery::OnChainOnly
            ));
            let rows = bounded(rows.into_iter().map(bounded).collect());
            assert_noop!(
                QuantumComputeMempool::submit_solution(RuntimeOrigin::signed(2), 0, rows)
                    .map_err(|error| error.error),
                crate::Error::<Test>::InsufficientSolutions
            );
        });
    }
}

#[test]
fn isolated_spin_variants_count_as_one_answer() {
    // W1-004 with isolated spins (claude's R8 repro; owner decision
    // 2026-11-22): on a chain 0-1-2 plus nodes 3 and 4 with no field and no
    // coupling, the four (s3, s4) variants of one chain assignment are ONE
    // answer. They used to count as four, meeting a four-solution gate alone.
    for (count, accepted) in [(4, false), (1, true)] {
        new_test_ext().execute_with(|| {
            let spec = register_spec();
            assert_ok!(QuantumComputeMempool::register_solver(
                RuntimeOrigin::signed(2),
                MinerType::Cpu
            ));
            let params = crate::types::IsingParams {
                nodes: bounded(vec![0, 1, 2, 3, 4]),
                edges: bounded(vec![(0, 1), (1, 2)]),
                h_values: bounded(vec![0; 5]),
                j_values: bounded(vec![-1_000, -1_000]),
                max_energy_milli: None,
                min_diversity_milli: None,
                min_solutions: Some(count),
            };
            assert_ok!(QuantumComputeMempool::propose_job(
                RuntimeOrigin::signed(1),
                spec,
                params,
                100,
                JobMode::Open,
                RewardResolution::SingleBest,
                10,
                5,
                ResultDelivery::OnChainOnly
            ));
            let rows = bounded(
                [
                    [1i8, 1, 1, 1, 1],
                    [1, 1, 1, 1, -1],
                    [1, 1, 1, -1, 1],
                    [1, 1, 1, -1, -1],
                ]
                .iter()
                .map(|row| bounded(row.to_vec()))
                .collect(),
            );
            if accepted {
                assert_ok!(QuantumComputeMempool::submit_solution(
                    RuntimeOrigin::signed(2),
                    0,
                    rows
                ));
            } else {
                assert_noop!(
                    QuantumComputeMempool::submit_solution(RuntimeOrigin::signed(2), 0, rows)
                        .map_err(|error| error.error),
                    crate::Error::<Test>::InsufficientSolutions
                );
            }
        });
    }
}

#[test]
fn best_anchoring_does_not_waive_diversity_or_count_requirements() {
    // [1, -1] and [1, 1] are distinct answers at symmetric distance 1 of 2
    // (diversity 500); the best, [1, 1], is not first. [-1, -1] and [1, 1] are
    // global flips, so they are one answer and fail any count above 1 (W1-004).
    for (rows, count, diversity, expected) in [
        (
            vec![vec![1, -1], vec![1, 1]],
            Some(2),
            Some(501),
            crate::Error::<Test>::InsufficientDiversity,
        ),
        (
            vec![vec![-1, -1], vec![1, 1]],
            Some(2),
            None,
            crate::Error::<Test>::InsufficientSolutions,
        ),
        (
            vec![vec![1, -1], vec![1, 1]],
            Some(3),
            None,
            crate::Error::<Test>::InsufficientSolutions,
        ),
    ] {
        new_test_ext().execute_with(|| {
            let spec = register_spec();
            assert_ok!(QuantumComputeMempool::register_solver(
                RuntimeOrigin::signed(2),
                MinerType::Cpu
            ));
            let mut params = weighted_params();
            params.min_solutions = count;
            params.min_diversity_milli = diversity;
            assert_ok!(QuantumComputeMempool::propose_job(
                RuntimeOrigin::signed(1),
                spec,
                params,
                100,
                JobMode::Open,
                RewardResolution::SingleBest,
                10,
                5,
                ResultDelivery::OnChainOnly
            ));
            assert_noop!(
                QuantumComputeMempool::submit_solution(
                    RuntimeOrigin::signed(2),
                    0,
                    bounded(rows.into_iter().map(bounded).collect())
                )
                .map_err(|error| error.error),
                expected
            );
        });
    }
}

#[test]
fn outstanding_index_frees_slots_only_after_successful_closure() {
    new_test_ext().execute_with(|| {
        assert!(crate::ProposerOrders::<Test>::get(1).is_empty());
        // Solved orders: they stay `Expired` until settled (W3-006 closes
        // only unsolved orders at expiry).
        assert_ok!(QuantumComputeMempool::register_solver(
            RuntimeOrigin::signed(2),
            MinerType::Cpu
        ));
        for _ in 0..MaxOrdersPerProposer::get() {
            let id = propose_single_best(1, 1, 1);
            assert_ok!(QuantumComputeMempool::submit_solution(
                RuntimeOrigin::signed(2),
                id,
                sample_solution()
            ));
        }
        let spec = JobSpecs::<Test>::iter_keys().next().unwrap();
        assert_noop!(
            QuantumComputeMempool::propose_job(
                RuntimeOrigin::signed(1),
                spec,
                sample_params(),
                100,
                JobMode::Open,
                RewardResolution::SingleBest,
                1,
                1,
                ResultDelivery::OnChainOnly
            ),
            crate::Error::<Test>::OrderLimitReached
        );
        run_to_block(3);
        assert_eq!(
            crate::ProposerOrders::<Test>::get(1).len(),
            MaxOrdersPerProposer::get() as usize
        );
        assert_noop!(
            QuantumComputeMempool::reclaim_order(RuntimeOrigin::signed(4), 0),
            crate::Error::<Test>::NotProposer
        );
        assert_ok!(QuantumComputeMempool::claim_reward(
            RuntimeOrigin::signed(4),
            0
        ));
        assert!(!crate::ProposerOrders::<Test>::get(1).contains(&0));
        assert!(JobOrders::<Test>::contains_key(0));
        let new_id = propose_single_best(1, 1, 1);
        assert!(crate::ProposerOrders::<Test>::get(1).contains(&new_id));
    });
}

#[test]
fn proposer_can_complete_more_than_a_lifetime_cap() {
    new_test_ext().execute_with(|| {
        assert_ok!(QuantumComputeMempool::register_solver(
            RuntimeOrigin::signed(2),
            MinerType::Cpu
        ));
        for i in 0..40 {
            let id = propose_single_best(1, 1, 1);
            if i % 2 == 0 {
                assert_ok!(QuantumComputeMempool::submit_solution(
                    RuntimeOrigin::signed(2),
                    id,
                    sample_solution()
                ));
            }
            run_to_block(System::block_number() + 1);
            if i % 2 == 0 {
                assert_ok!(QuantumComputeMempool::claim_reward(
                    RuntimeOrigin::signed(4),
                    id
                ));
            }
            // W3-006: an unsolved order was closed at expiry, without a call.
            assert!(crate::ProposerOrders::<Test>::get(1).is_empty());
            assert!(!crate::ProposerOrders::<Test>::contains_key(1));
            assert_eq!(
                JobOrders::<Test>::get(id).unwrap().status,
                OrderStatus::Closed
            );
        }
        assert_eq!(NextOrderId::<Test>::get(), 40);
        assert_eq!(
            JobOrders::<Test>::iter().count(),
            OrderRetentionBlocks::get() as usize
        );
    });
}

#[test]
fn missing_reserve_cannot_close_or_release_a_slot() {
    // Solved orders only: the unsolved case fails inside finalisation instead
    // (W3-006): `unsolved_refund_failure_leaves_the_order_expired_for_reclaim`.
    new_test_ext().execute_with(|| {
        assert_ok!(QuantumComputeMempool::register_solver(
            RuntimeOrigin::signed(2),
            MinerType::Cpu
        ));
        let id = propose_single_best(1, 1, 1);
        assert_ok!(QuantumComputeMempool::submit_solution(
            RuntimeOrigin::signed(2),
            id,
            sample_solution()
        ));
        run_to_block(2);
        // An escrow that no longer holds the full reward (here, slashed by
        // 1) must fail closed: nothing is paid and the order stays open.
        let escrow = QuantumComputeMempool::escrow_account(id);
        let _ = <Balances as frame_support::traits::Currency<AccountId>>::slash(&escrow, 1);
        assert_noop!(
            QuantumComputeMempool::claim_reward(RuntimeOrigin::signed(4), id),
            crate::Error::<Test>::RewardReserveMissing
        );
        assert_eq!(escrow_balance(id), 99);
        assert!(crate::ProposerOrders::<Test>::get(1).contains(&id));
        assert_eq!(
            JobOrders::<Test>::get(id).unwrap().status,
            OrderStatus::Expired
        );
        assert_ok!(
            <Balances as frame_support::traits::Currency<AccountId>>::transfer(
                &4,
                &escrow,
                1,
                frame_support::traits::ExistenceRequirement::AllowDeath
            )
        );
        assert_ok!(QuantumComputeMempool::claim_reward(
            RuntimeOrigin::signed(4),
            id
        ));
        assert!(crate::ProposerOrders::<Test>::get(1).is_empty());
        assert!(!crate::ProposerOrders::<Test>::contains_key(1));
    });
}

fn payee(chain_id: u64, byte: u8) -> crate::types::WinnerPayee {
    crate::types::WinnerPayee::V1 {
        chain_id,
        address: sp_core::H160::repeat_byte(byte),
    }
}

fn propose_required_payee(resolution: RewardResolution) {
    let spec = register_spec();
    assert_ok!(QuantumComputeMempool::propose_job_with_payee_requirement(
        RuntimeOrigin::signed(1),
        spec,
        weighted_params(),
        100,
        JobMode::Open,
        resolution,
        10,
        5,
        ResultDelivery::OnChainOnly,
        20033,
    ));
    assert_eq!(crate::OrderPayeeRequirements::<Test>::get(0), Some(20033));
    assert_eq!(escrow_balance(0), 100);
}

#[test]
fn required_payees_bind_each_signed_winner_and_survive_native_closure() {
    for resolution in [
        RewardResolution::SingleBest,
        RewardResolution::TopNEqual { n: 2 },
        RewardResolution::TopNWeighted { n: 2 },
    ] {
        new_test_ext().execute_with(|| {
            propose_required_payee(resolution);
            for solver in [2, 3] {
                assert_ok!(QuantumComputeMempool::register_solver(
                    RuntimeOrigin::signed(solver),
                    MinerType::Cpu
                ));
                assert_noop!(
                    QuantumComputeMempool::submit_solution(
                        RuntimeOrigin::signed(solver),
                        0,
                        sample_solution()
                    )
                    .map_err(|error| error.error),
                    crate::Error::<Test>::PayeeRequired
                );
                assert_ok!(QuantumComputeMempool::submit_solution_with_payee(
                    RuntimeOrigin::signed(solver),
                    0,
                    // One answer per solver (W1-012).
                    if solver == 2 {
                        sample_solution()
                    } else {
                        alternate_solution()
                    },
                    payee(20033, solver as u8)
                ));
                // Even an existing destination does not authorize a legacy submission.
                assert_noop!(
                    QuantumComputeMempool::submit_solution(
                        RuntimeOrigin::signed(solver),
                        0,
                        alternate_solution()
                    )
                    .map_err(|error| error.error),
                    crate::Error::<Test>::PayeeRequired
                );
            }
            assert!(crate::OrderPayees::<Test>::get(0, 1).is_none());
            let before = Balances::free_balance(2) + Balances::free_balance(3);
            run_to_block(6);
            assert_ok!(QuantumComputeMempool::claim_reward(
                RuntimeOrigin::signed(4),
                0
            ));
            assert_eq!(
                Balances::free_balance(2) + Balances::free_balance(3),
                before + 100
            );
            assert_eq!(Balances::reserved_balance(1), 0);
            assert_eq!(
                JobOrders::<Test>::get(0).unwrap().status,
                OrderStatus::Closed
            );
            assert!(crate::ProposerOrders::<Test>::get(1).is_empty());
            assert!(!crate::ProposerOrders::<Test>::contains_key(1));
            for solver in [2, 3] {
                assert_eq!(
                    crate::OrderPayees::<Test>::get(0, solver),
                    Some(payee(20033, solver as u8))
                );
                assert_noop!(
                    QuantumComputeMempool::submit_solution_with_payee(
                        RuntimeOrigin::signed(solver),
                        0,
                        sample_solution(),
                        payee(20033, 9)
                    )
                    .map_err(|error| error.error),
                    crate::Error::<Test>::OrderNotOpen
                );
            }
            assert_eq!(crate::OrderPayeeRequirements::<Test>::get(0), Some(20033));
        });
    }
}

#[test]
fn invalid_or_non_improving_payee_submission_is_atomic_and_expiry_freezes_metadata() {
    new_test_ext().execute_with(|| {
        propose_required_payee(RewardResolution::SingleBest);
        assert_ok!(QuantumComputeMempool::register_solver(
            RuntimeOrigin::signed(2),
            MinerType::Cpu
        ));
        assert_noop!(
            QuantumComputeMempool::submit_solution_with_payee(
                RuntimeOrigin::root(),
                0,
                sample_solution(),
                payee(20033, 2)
            )
            .map_err(|error| error.error),
            sp_runtime::DispatchError::BadOrigin
        );
        for (destination, error) in [
            (payee(0, 2), crate::Error::<Test>::InvalidPayee),
            (payee(20033, 0), crate::Error::<Test>::InvalidPayee),
            (payee(1, 2), crate::Error::<Test>::PayeeChainMismatch),
        ] {
            assert_noop!(
                QuantumComputeMempool::submit_solution_with_payee(
                    RuntimeOrigin::signed(2),
                    0,
                    sample_solution(),
                    destination
                )
                .map_err(|error| error.error),
                error
            );
        }
        assert_ok!(QuantumComputeMempool::submit_solution_with_payee(
            RuntimeOrigin::signed(2),
            0,
            alternate_solution(),
            payee(20033, 2)
        ));
        assert_noop!(
            QuantumComputeMempool::submit_solution_with_payee(
                RuntimeOrigin::signed(2),
                0,
                alternate_solution(),
                payee(20033, 9)
            )
            .map_err(|error| error.error),
            crate::Error::<Test>::SolutionNotImproved
        );
        assert_noop!(
            QuantumComputeMempool::submit_solution_with_payee(
                RuntimeOrigin::signed(2),
                0,
                sample_solution(),
                payee(1, 9)
            )
            .map_err(|error| error.error),
            crate::Error::<Test>::PayeeChainMismatch
        );
        assert_noop!(
            QuantumComputeMempool::submit_solution_with_payee(
                RuntimeOrigin::signed(2),
                0,
                bounded(vec![bounded(vec![0, 1])]),
                payee(20033, 9)
            )
            .map_err(|error| error.error),
            crate::Error::<Test>::InvalidSpinValues
        );
        assert_eq!(crate::OrderPayees::<Test>::get(0, 2), Some(payee(20033, 2)));
        assert_ok!(QuantumComputeMempool::submit_solution_with_payee(
            RuntimeOrigin::signed(2),
            0,
            bounded(vec![bounded(vec![-1, -1])]),
            payee(20033, 3)
        ));
        assert_eq!(crate::OrderPayees::<Test>::get(0, 2), Some(payee(20033, 3)));
        // [-1, -1] (-500) is scored as its better flip twin [1, 1] (B5f).
        assert_eq!(
            OrderSolutions::<Test>::get(0, 2).unwrap().best_energy_milli,
            -1500
        );
        // Leave the hook behind: expiry is enforced from timing, not stored status.
        System::set_block_number(6);
        assert_eq!(
            JobOrders::<Test>::get(0).unwrap().status,
            OrderStatus::Opened
        );
        assert_noop!(
            QuantumComputeMempool::submit_solution_with_payee(
                RuntimeOrigin::signed(2),
                0,
                sample_solution(),
                payee(20033, 4)
            )
            .map_err(|error| error.error),
            crate::Error::<Test>::OrderNotOpen
        );
        assert_eq!(crate::OrderPayees::<Test>::get(0, 2), Some(payee(20033, 3)));
    });
}

#[test]
fn optional_payee_is_replaced_or_cleared_only_with_an_accepted_payload() {
    new_test_ext().execute_with(|| {
        let id = propose_single_best(1, 10, 5);
        assert!(crate::OrderPayeeRequirements::<Test>::get(id).is_none());
        assert_ok!(QuantumComputeMempool::register_solver(
            RuntimeOrigin::signed(2),
            MinerType::Cpu
        ));
        assert_ok!(QuantumComputeMempool::submit_solution_with_payee(
            RuntimeOrigin::signed(2),
            id,
            alternate_solution(),
            payee(u64::MAX, 2)
        ));
        assert_noop!(
            QuantumComputeMempool::submit_solution(
                RuntimeOrigin::signed(2),
                id,
                alternate_solution()
            )
            .map_err(|error| error.error),
            crate::Error::<Test>::SolutionNotImproved
        );
        assert_eq!(
            crate::OrderPayees::<Test>::get(id, 2),
            Some(payee(u64::MAX, 2))
        );
        assert_ok!(QuantumComputeMempool::submit_solution(
            RuntimeOrigin::signed(2),
            id,
            sample_solution()
        ));
        assert!(crate::OrderPayees::<Test>::get(id, 2).is_none());
    });
}

#[test]
fn required_payee_proposal_reuses_native_checks_and_has_no_partial_writes() {
    new_test_ext().execute_with(|| {
        let spec = register_spec();
        for (chain, reward, expected) in [
            (0, 100, crate::Error::<Test>::InvalidPayeeChain),
            (1, 0, crate::Error::<Test>::RewardTooLow),
        ] {
            assert_noop!(
                QuantumComputeMempool::propose_job_with_payee_requirement(
                    RuntimeOrigin::signed(1),
                    spec,
                    sample_params(),
                    reward,
                    JobMode::Open,
                    RewardResolution::SingleBest,
                    10,
                    5,
                    ResultDelivery::OnChainOnly,
                    chain
                ),
                expected
            );
        }
        assert_eq!(NextOrderId::<Test>::get(), 0);
        assert_eq!(crate::OrderPayeeRequirements::<Test>::iter().count(), 0);
        assert_eq!(crate::OrderPayees::<Test>::iter().count(), 0);
        assert_eq!(Balances::reserved_balance(1), 0);
    });
}

#[test]
fn genesis_writes_the_storage_version() {
    new_test_ext().execute_with(|| {
        // Individual pallet genesis builders omit the runtime on_genesis hook.
        <QuantumComputeMempool as frame_support::traits::OnGenesis>::on_genesis();
        assert_eq!(
            frame_support::traits::StorageVersion::get::<QuantumComputeMempool>(),
            frame_support::traits::StorageVersion::new(6)
        );
    });
}

#[test]
fn payee_calls_append_indices_and_keep_legacy_submission_bytes() {
    use codec::Encode;
    let old = crate::Call::<Test>::submit_solution {
        order_id: 42,
        solutions: sample_solution(),
    }
    .encode();
    let mut expected = vec![4];
    expected.extend(42u64.encode());
    expected.extend(sample_solution().encode());
    assert_eq!(old, expected);
    let new = crate::Call::<Test>::submit_solution_with_payee {
        order_id: 42,
        solutions: sample_solution(),
        payee: payee(20033, 2),
    }
    .encode();
    assert_eq!(new[0], 9);
    assert_eq!(&new[1..old.len()], &old[1..]);
    assert_eq!(payee(20033, 2).encode().len(), 29);
    assert_eq!(payee(20033, 2).encode()[0], 0);
}

#[test]
fn closure_preserves_other_slots_and_deletes_only_the_last_index_key() {
    for solved in [false, true] {
        new_test_ext().execute_with(|| {
            assert_ok!(QuantumComputeMempool::register_solver(
                RuntimeOrigin::signed(2),
                MinerType::Cpu
            ));
            let first = propose_single_best(1, 1, 1);
            // W3-006: unsolved orders close at expiry, so stagger them to
            // observe each closure.
            let second = propose_single_best(1, if solved { 1 } else { 2 }, 1);
            if solved {
                for id in [first, second] {
                    assert_ok!(QuantumComputeMempool::submit_solution(
                        RuntimeOrigin::signed(2),
                        id,
                        sample_solution()
                    ));
                }
            }
            if !solved {
                run_to_block(2);
                assert_eq!(crate::ProposerOrders::<Test>::get(1).as_slice(), &[second]);
                run_to_block(3);
                assert!(!crate::ProposerOrders::<Test>::contains_key(1));
                assert!(crate::ProposerOrders::<Test>::get(1).is_empty());
                return;
            }
            run_to_block(2);
            let index_before = crate::ProposerOrders::<Test>::get(1);
            assert_noop!(
                QuantumComputeMempool::reclaim_order(RuntimeOrigin::signed(4), first),
                crate::Error::<Test>::NotProposer
            );
            assert!(crate::ProposerOrders::<Test>::contains_key(1));
            assert_eq!(crate::ProposerOrders::<Test>::get(1), index_before);
            for id in [first, second] {
                assert_ok!(QuantumComputeMempool::claim_reward(
                    RuntimeOrigin::signed(4),
                    id
                ));
                if id == first {
                    assert!(crate::ProposerOrders::<Test>::contains_key(1));
                    assert_eq!(crate::ProposerOrders::<Test>::get(1).as_slice(), &[second]);
                } else {
                    assert!(!crate::ProposerOrders::<Test>::contains_key(1));
                    assert!(crate::ProposerOrders::<Test>::get(1).is_empty());
                }
            }
        });
    }
}

#[test]
fn accepted_payee_events_report_only_metadata_transitions() {
    new_test_ext().execute_with(|| {
        let spec = register_spec();
        let params = crate::types::IsingParams {
            nodes: bounded(vec![0, 1, 2, 3]),
            edges: bounded(vec![(0, 1)]),
            h_values: bounded(vec![1_000, 2_000, 4_000, 8_000]),
            j_values: bounded(vec![0]),
            max_energy_milli: None,
            min_diversity_milli: None,
            min_solutions: None,
        };
        assert_ok!(QuantumComputeMempool::propose_job(
            RuntimeOrigin::signed(1),
            spec,
            params,
            100,
            JobMode::Open,
            RewardResolution::SingleBest,
            10,
            5,
            ResultDelivery::OnChainOnly
        ));
        assert_ok!(QuantumComputeMempool::register_solver(
            RuntimeOrigin::signed(2),
            MinerType::Cpu
        ));
        let mut previous = None;
        for (step, destination) in [
            None,
            None,
            Some(payee(20033, 2)),
            Some(payee(20033, 2)),
            Some(payee(20033, 3)),
            None,
        ]
        .into_iter()
        .enumerate()
        {
            // Binary-weighted local fields give a strictly decreasing energy
            // each step: -1000 - 2000 * step, every row already the lower of
            // its flip twins (B5f), so it is stored as submitted.
            let solutions = bounded(vec![bounded(
                (0..4)
                    .map(|bit| if (8 + step) & (1 << bit) == 0 { 1 } else { -1 })
                    .collect(),
            )]);
            let start = System::events().len();
            if let Some(payee) = destination {
                assert_ok!(QuantumComputeMempool::submit_solution_with_payee(
                    RuntimeOrigin::signed(2),
                    0,
                    solutions,
                    payee
                ));
            } else {
                assert_ok!(QuantumComputeMempool::submit_solution(
                    RuntimeOrigin::signed(2),
                    0,
                    solutions
                ));
            }
            let events = System::events();
            let emitted: Vec<_> = events[start..]
                .iter()
                .filter_map(|record| match record.event {
                    RuntimeEvent::QuantumComputeMempool(
                        QuantumComputeMempoolEvent::SolutionPayeeSet {
                            order_id,
                            solver,
                            payee,
                        },
                    ) => Some((order_id, solver, payee)),
                    _ => None,
                })
                .collect();
            if previous == destination {
                assert!(emitted.is_empty());
            } else {
                assert_eq!(emitted, vec![(0, 2, destination)]);
            }
            assert_eq!(crate::OrderPayees::<Test>::get(0, 2), destination);
            assert_eq!(
                crate::OrderPayees::<Test>::contains_key(0, 2),
                destination.is_some()
            );
            let accepted = OrderSolutions::<Test>::get(0, 2).unwrap();
            assert_noop!(
                QuantumComputeMempool::submit_solution_with_payee(
                    RuntimeOrigin::signed(2),
                    0,
                    accepted.solutions,
                    payee(20033, 9)
                )
                .map_err(|error| error.error),
                crate::Error::<Test>::SolutionNotImproved
            );
            previous = destination;
        }
    });
}

#[test]
fn submission_wrapper_covers_every_full_measured_case_without_double_charging_db() {
    use crate::{benchmark_weights::WeightInfo as Measured, weights::WeightInfo as Public};
    use frame_support::weights::Weight;
    fn check<W: Measured, P: Public>() {
        for (n, e, s) in [(2, 1, 1), (5_000, 50_000, 20)] {
            let expected = W::submit_solution(n, e, s)
                .max(W::submit_solution_with_payee(n, e, s))
                .max(W::submit_solution_replacement(n, e, s))
                .max(W::submit_solution_clear_payee(n, e, s))
                .max(W::submit_solution_displacement(n, e, s))
                .max(Weight::from_parts(
                    0,
                    crate::weights::SUBMIT_SOLUTION_PROOF_FLOOR,
                ));
            assert_eq!(P::submit_solution(n, e, s), expected);
            assert_eq!(P::submit_solution_with_payee(n, e, s), expected);
        }
    }
    check::<(), ()>();
    check::<crate::benchmark_weights::SubstrateWeight<Test>, crate::weights::SubstrateWeight<Test>>(
    );
}

/// Reconcile the eviction correction with the generated maximum-run trace.
#[test]
fn reveal_solution_covers_recorded_database_cost_at_maximum() {
    use crate::weights::REVEAL_WRITES_FIT_SHORTFALL;
    use crate::{benchmark_weights::WeightInfo as Measured, weights::WeightInfo as Public};
    use frame_support::weights::constants::RocksDbWeight;

    // Skip the trait declaration and read only this method's storage comments.
    let (_, provider) = include_str!("benchmark_weights.rs")
        .split_once("impl<")
        .unwrap();
    let (provider, _) = provider.split_once("\n}").unwrap();
    let (before, method) = provider.split_once("fn reveal_solution(").unwrap();
    let recorded: u64 = before
        .trim_end()
        .lines()
        .rev()
        .map(str::trim)
        .take_while(|line| line.starts_with("///"))
        .filter(|line| line.starts_with("/// Storage:"))
        .map(|line| {
            let (_, writes) = line.rsplit_once(" w:").unwrap();
            writes.strip_suffix(')').unwrap().parse::<u64>().unwrap()
        })
        .sum();
    let (n, e, s) = (5_000, 50_000, 20);
    let body = method.split_once('}').unwrap().0;
    assert_eq!(body.matches(".writes(").count(), 2);
    assert!(body.contains(".writes(4_u64)"));
    assert!(body.contains(".writes((3_u64).saturating_mul(s.into()))"));
    let fitted = 4 + 3 * u64::from(s);
    assert_eq!((recorded, fitted), (70, 64));
    assert_eq!(REVEAL_WRITES_FIT_SHORTFALL, recorded - fitted);

    let required = <() as Measured>::reveal_solution(n, e, s)
        .saturating_add(RocksDbWeight::get().writes(recorded - fitted));
    for charged in [
        <() as Public>::reveal_solution(n, e, s),
        crate::weights::SubstrateWeight::<Test>::reveal_solution(n, e, s),
    ] {
        assert!(
            charged.ref_time() >= required.ref_time(),
            "charged {charged:?} below the recorded database cost {required:?}"
        );
    }
}

/// B8b: the public submission and reveal weights cover the cap-displacement
/// case and keep their proof floors. For a grid of dimensions including the
/// mock's maxima: both submission calls' weight is at least
/// `submit_solution_displacement`, the reveal weight at least both
/// `reveal_solution` (eviction) and `reveal_solution_displacement`, and the
/// proof parts stay at or above `SUBMIT_SOLUTION_PROOF_FLOOR`, the reveal
/// proof envelope and `REVEAL_SOLUTION_PROOF_FLOOR` -- so taking the max
/// dropped no floor. On the generic weights and on `()`.
#[test]
fn public_weights_cover_displacement_and_keep_their_proof_floors() {
    use crate::weights::{
        reveal_solution_proof_envelope, REVEAL_SOLUTION_PROOF_FLOOR, SUBMIT_SOLUTION_PROOF_FLOOR,
    };
    use crate::{benchmark_weights::WeightInfo as Measured, weights::WeightInfo as Public};
    fn check<W: Measured, P: Public>() {
        let max = (
            <Test as crate::Config>::MaxNodes::get(),
            <Test as crate::Config>::MaxEdges::get(),
            <Test as crate::Config>::MaxSolutions::get(),
        );
        for (n, e, s) in [(2, 1, 1), max, (5_000, 50_000, 20)] {
            for public in [
                P::submit_solution(n, e, s),
                P::submit_solution_with_payee(n, e, s),
            ] {
                assert!(public.all_gte(W::submit_solution_displacement(n, e, s)));
                assert!(public.proof_size() >= SUBMIT_SOLUTION_PROOF_FLOOR);
            }
            let reveal = P::reveal_solution(n, e, s);
            assert!(reveal.all_gte(W::reveal_solution(n, e, s)));
            assert!(reveal.all_gte(W::reveal_solution_displacement(n, e, s)));
            assert!(reveal.proof_size() >= reveal_solution_proof_envelope::<Test>());
            assert!(reveal.proof_size() >= REVEAL_SOLUTION_PROOF_FLOOR);
        }
    }
    check::<(), ()>();
    check::<crate::benchmark_weights::SubstrateWeight<Test>, crate::weights::SubstrateWeight<Test>>(
    );
}

#[path = "vm_tests.rs"]
mod vm_tests;

#[test]
fn vv_poc_open_order_ids_limit_one_decodes_one_order() {
    new_test_ext().execute_with(|| {
        let spec_id = register_spec();
        assert_ok!(QuantumComputeMempool::propose_job(
            RuntimeOrigin::signed(1),
            spec_id,
            sample_params(),
            100,
            JobMode::Open,
            RewardResolution::SingleBest,
            10,
            5,
            ResultDelivery::OnChainOnly,
        ));
        let template = JobOrders::<Test>::get(0).unwrap();
        for id in 1..=10_000 {
            JobOrders::<Test>::insert(id, template.clone());
            OpenOrders::<Test>::insert(id, ());
        }

        crate::OPEN_ORDER_DECODES.with(|count| count.set(0));
        let ids = QuantumComputeMempool::open_order_ids(None, 1).ids;
        let decodes = crate::OPEN_ORDER_DECODES.with(|count| count.get());
        if decodes > 1 {
            eprintln!("VV-BUG-REPRODUCED: limit=1 decoded {decodes} full orders");
        }
        // API version 2 pages in storage order: the first key of the index.
        let first = OpenOrders::<Test>::iter_keys().next().unwrap();
        assert_eq!(ids, vec![first]);
        assert_eq!(decodes, 1, "limit=1 should decode only the returned order");
    });
}

#[test]
fn a6f_open_order_caps_solvers_and_prunes() {
    new_test_ext().execute_with(|| {
        let cap: AccountId = 32; // keep in sync with types::MAX_SOLVERS_PER_OPEN_ORDER
        let first_solver: AccountId = 10;
        // Fund and register cap + 1 distinct solvers (the mock only endows
        // accounts 1..=4, so top up the rest to cover the deposit + fees).
        for who in first_solver..=first_solver + cap {
            let _ = <Balances as frame_support::traits::Currency<AccountId>>::make_free_balance_be(
                &who, 1_000_000,
            );
            assert_ok!(QuantumComputeMempool::register_solver(
                RuntimeOrigin::signed(who),
                MinerType::Cpu
            ));
        }
        let spec_id = register_spec();
        // Seven chained spins hold 64 answers, one per solver (W1-012).
        assert_ok!(QuantumComputeMempool::propose_job(
            RuntimeOrigin::signed(1),
            spec_id,
            chain_params(7),
            100,
            JobMode::Open,
            RewardResolution::TopNEqual { n: 3 },
            2,
            1,
            ResultDelivery::OnChainOnly,
        ));
        // The first `cap` distinct solvers are admitted, with the best
        // `cap` answers, so any further answer is no better than the worst
        // of them (W3-001 cap displacement admits only a strictly better
        // one).
        let rows = rows_by_energy(7);
        for who in first_solver..first_solver + cap {
            assert_ok!(QuantumComputeMempool::submit_solution(
                RuntimeOrigin::signed(who),
                0,
                chain_row(7, rows[(who - first_solver) as usize])
            ));
        }
        assert_eq!(
            OrderSolutions::<Test>::iter_prefix(0).count() as AccountId,
            cap,
            "every distinct solver up to the cap should be stored"
        );
        // The (cap + 1)-th distinct solver is rejected once the cap exists.
        // On pinned source there is no cap, so this submission succeeds and the
        // assertion below fails.
        let worse = *rows
            .iter()
            .find(|&&k| broken_bonds(7, k) > broken_bonds(7, rows[cap as usize - 1]))
            .unwrap();
        let over = QuantumComputeMempool::submit_solution(
            RuntimeOrigin::signed(first_solver + cap),
            0,
            chain_row(7, worse),
        );
        assert!(
            over.is_err(),
            "the (cap + 1)-th distinct solver must be rejected by the per-order cap"
        );
        // Only the three ranked submissions survive settlement.
        run_to_block(2);
        assert_ok!(QuantumComputeMempool::claim_reward(
            RuntimeOrigin::signed(9),
            0
        ));
        let ranked = crate::OrderTopSolvers::<Test>::get(0);
        assert_eq!(ranked.len(), 3);
        assert_eq!(OrderSolutions::<Test>::iter_key_prefix(0).count(), 3);
        for winner in ranked {
            assert!(OrderSolutions::<Test>::contains_key(0, winner.solver));
        }
    });
}

#[test]
fn full_solver_cap_allows_improvements_without_new_payload_slots() {
    use frame_support::traits::Currency;
    new_test_ext().execute_with(|| {
        let id = NextOrderId::<Test>::get();
        assert_ok!(QuantumComputeMempool::propose_job(
            RuntimeOrigin::signed(1),
            register_spec(),
            chain_params(7),
            100,
            JobMode::Open,
            RewardResolution::SingleBest,
            2,
            1,
            ResultDelivery::OnChainOnly,
        ));
        // 32 distinct non-ground answers (W1-012), then solver 10 improves to
        // the ground state.
        for who in 10..42 {
            let _ = Balances::make_free_balance_be(&who, 1_000_000);
            assert_ok!(QuantumComputeMempool::register_solver(
                RuntimeOrigin::signed(who),
                MinerType::Cpu
            ));
            assert_ok!(QuantumComputeMempool::submit_solution(
                RuntimeOrigin::signed(who),
                id,
                chain_row(7, (who - 9) as u32)
            ));
        }
        assert_eq!(JobOrders::<Test>::get(id).unwrap().solution_count, 32);
        assert_ok!(QuantumComputeMempool::submit_solution(
            RuntimeOrigin::signed(10),
            id,
            chain_row(7, 0)
        ));
        assert_eq!(JobOrders::<Test>::get(id).unwrap().solution_count, 32);
        assert_eq!(OrderSolutions::<Test>::iter_key_prefix(id).count(), 32);
        run_to_block(2);
        assert_eq!(
            OrderSolutions::<Test>::iter_key_prefix(id).collect::<Vec<_>>(),
            vec![10]
        );
        assert_eq!(crate::OrderFrontRunner::<Test>::get(id).unwrap().solver, 10);
        assert_ok!(QuantumComputeMempool::claim_reward(
            RuntimeOrigin::signed(4),
            id
        ));
        assert_eq!(
            JobOrders::<Test>::get(id).unwrap().status,
            OrderStatus::Closed
        );
    });
}

#[test]
fn a6f_solver_registration_reserves_deposit() {
    new_test_ext().execute_with(|| {
        let who: AccountId = 2;
        let ed = <Balances as frame_support::traits::Currency<AccountId>>::minimum_balance();
        assert!(ed > 0);
        let before = Balances::reserved_balance(who);
        assert_ok!(QuantumComputeMempool::register_solver(
            RuntimeOrigin::signed(who),
            MinerType::Cpu
        ));
        assert_eq!(
            Balances::reserved_balance(who),
            before + ed,
            "register_solver did not reserve the registration deposit"
        );
        assert!(Solvers::<Test>::contains_key(who));
    });
}

#[test]
fn solver_deposit_failure_and_duplicates_are_atomic_and_refund_is_once() {
    new_test_ext().execute_with(|| {
        let initial = Balances::free_balance(2);
        assert_noop!(
            QuantumComputeMempool::register_solver(RuntimeOrigin::signed(99), MinerType::Cpu),
            pallet_balances::Error::<Test>::InsufficientBalance
        );
        assert!(!Solvers::<Test>::contains_key(99));
        assert_ok!(QuantumComputeMempool::register_solver(
            RuntimeOrigin::signed(2),
            MinerType::Cpu
        ));
        let reserved = Balances::reserved_balance(2);
        assert_eq!(
            reserved,
            <Balances as frame_support::traits::Currency<AccountId>>::minimum_balance()
        );
        assert_noop!(
            QuantumComputeMempool::register_solver(RuntimeOrigin::signed(2), MinerType::Cpu),
            crate::Error::<Test>::SolverAlreadyRegistered
        );
        assert_eq!(Balances::reserved_balance(2), reserved);
        assert_ok!(QuantumComputeMempool::deregister_solver(
            RuntimeOrigin::signed(2)
        ));
        assert_eq!(Balances::free_balance(2), initial);
        assert_eq!(Balances::reserved_balance(2), 0);
        assert_noop!(
            QuantumComputeMempool::deregister_solver(RuntimeOrigin::signed(2)),
            crate::Error::<Test>::SolverNotRegistered
        );
    });
}

// QUIP-26 handover, with a thread-local ED override and an above-ED leader
// control. Deregistration keeps the reaped-winner case valid after QUIP-29.
#[test]
fn poc_reaped_sub_ed_winner_locks_order_reward() {
    new_test_ext().execute_with(|| {
        ExistentialDeposit::set(50);
        for solver in [2, 3] {
            assert_ok!(QuantumComputeMempool::register_solver(
                RuntimeOrigin::signed(solver),
                MinerType::Cpu
            ));
        }
        let spec_id = register_spec();
        assert_ok!(QuantumComputeMempool::propose_job(
            RuntimeOrigin::signed(1),
            spec_id,
            sample_params(),
            101,
            JobMode::Bid {
                miners: Some(bounded(vec![2, 3])),
                miner_types: None
            },
            RewardResolution::TopNWeighted { n: 2 },
            2,
            1,
            ResultDelivery::OnChainOnly
        ));
        assert_ok!(QuantumComputeMempool::submit_solution(
            RuntimeOrigin::signed(2),
            0,
            sample_solution()
        ));
        assert_ok!(QuantumComputeMempool::submit_solution(
            RuntimeOrigin::signed(3),
            0,
            alternate_solution()
        ));
        assert_ok!(QuantumComputeMempool::deregister_solver(
            RuntimeOrigin::signed(3)
        ));
        let bal3 = Balances::free_balance(3);
        assert_ok!(Balances::transfer_allow_death(
            RuntimeOrigin::signed(3),
            4,
            bal3
        ));
        assert_eq!(Balances::free_balance(3), 0);
        run_to_block(2);
        let leader_before = Balances::free_balance(2);
        let proposer_before = Balances::free_balance(1);
        let issuance = Balances::total_issuance();
        assert_ok!(QuantumComputeMempool::claim_reward(
            RuntimeOrigin::signed(4),
            0
        ));
        assert_eq!(
            JobOrders::<Test>::get(0).unwrap().status,
            OrderStatus::Closed
        );
        assert_eq!(Balances::reserved_balance(1), 0);
        assert_eq!(Balances::free_balance(2), leader_before + 68);
        assert_eq!(Balances::free_balance(3), 0);
        assert_eq!(Balances::free_balance(1), proposer_before + 33);
        assert_eq!(Balances::total_issuance(), issuance);
        assert_eq!(Solvers::<Test>::get(2).unwrap().rewards_earned, 68);
        assert!(!System::events().iter().any(|record| matches!(
            record.event,
            RuntimeEvent::QuantumComputeMempool(QuantumComputeMempoolEvent::RewardClaimed {
                solver: 3,
                ..
            })
        )));
    });
}

#[test]
fn overflowing_expiry_head_and_later_bucket_both_progress_within_budget() {
    new_test_ext().execute_with(|| {
        let mut head = Vec::new();
        for proposer in [1, 2, 3] {
            for _ in 0..8 {
                head.push(propose_single_best(proposer, 1, 1));
            }
        }
        let later = propose_single_best(4, 2, 1);
        run_to_block(2);
        assert_eq!(status_count(&head, OrderStatus::Closed), 8);
        let before = status_count(&head, OrderStatus::Closed);
        run_to_block(3);
        assert_eq!(
            JobOrders::<Test>::get(later).unwrap().status,
            OrderStatus::Closed,
            "later due bucket must receive work before the head drains"
        );
        let after = status_count(&head, OrderStatus::Closed);
        assert!(after >= before + 4 && after < head.len());
        assert!(after - before < crate::types::MAX_FINALISED_ORDERS_PER_BLOCK as usize);
        let mut previous = after;
        for now in 4..=10 {
            run_to_block(now);
            let current = status_count(&head, OrderStatus::Closed);
            assert!(current - previous <= crate::types::MAX_FINALISED_ORDERS_PER_BLOCK as usize);
            assert!(
                current > previous || current == head.len(),
                "head must not starve"
            );
            previous = current;
        }
        assert_eq!(previous, head.len());
        assert!(bucket_ids(2).is_empty() && bucket_ids(3).is_empty());
    });
}

#[test]
fn small_expiry_buckets_keep_fifo_order_with_the_same_total_budget() {
    new_test_ext().execute_with(|| {
        let early: Vec<_> = (0..3).map(|_| propose_single_best(1, 1, 1)).collect();
        let later: Vec<_> = (0..6).map(|_| propose_single_best(2, 2, 1)).collect();
        // A skipped hook models catching up to two due buckets at once.
        System::set_block_number(3);
        QuantumComputeMempool::on_initialize(3);
        assert_eq!(status_count(&early, OrderStatus::Closed), 3);
        assert_eq!(status_count(&later, OrderStatus::Closed), 5);
        run_to_block(4);
        assert_eq!(status_count(&later, OrderStatus::Closed), 6);
    });
}

// QUIP-30 handover's six closed records now disappear after the retention
// window, while the seventh unpaid record and its escrow remain claimable.
#[test]
fn closed_orders_are_retained_then_pruned_without_touching_unpaid_orders() {
    new_test_ext().execute_with(|| {
        // Six unsolved orders close at expiry (W3-006); the seventh is solved
        // and stays unpaid until claimed.
        for _ in 0..7 {
            propose_single_best(1, 1, 1);
        }
        assert_ok!(QuantumComputeMempool::register_solver(
            RuntimeOrigin::signed(2),
            MinerType::Cpu
        ));
        assert_ok!(QuantumComputeMempool::submit_solution(
            RuntimeOrigin::signed(2),
            6,
            sample_solution()
        ));
        run_to_block(21);
        assert_eq!(JobOrders::<Test>::iter_keys().count(), 7);
        // Only the unclosed seventh order still holds its reward.
        assert_eq!(escrow_balance(6), 100);
        assert!((0..6).all(|id| escrow_balance(id) == 0));
        run_to_block(22);
        assert_eq!(JobOrders::<Test>::iter_keys().collect::<Vec<_>>(), vec![6]);
        assert_eq!(escrow_balance(6), 100);
        assert_eq!(NextOrderId::<Test>::get(), 7);
        assert!(!crate::NextPruneBucket::<Test>::exists());
        assert_noop!(
            QuantumComputeMempool::reclaim_order(RuntimeOrigin::signed(1), 0),
            crate::Error::<Test>::OrderNotFound
        );
        assert_ok!(QuantumComputeMempool::claim_reward(
            RuntimeOrigin::signed(4),
            6
        ));
        assert_eq!(Balances::reserved_balance(1), 0);
        assert_eq!(propose_single_best(1, 1, 1), 7);
    });
}

#[test]
fn retention_sweep_limits_work_and_resumes_the_bucket() {
    new_test_ext().execute_with(|| {
        // Solved orders, so all nine close in the same block and share one
        // pruning bucket (unsolved ones would close at expiry, W3-006).
        assert_ok!(QuantumComputeMempool::register_solver(
            RuntimeOrigin::signed(2),
            MinerType::Cpu
        ));
        for _ in 0..8 {
            propose_single_best(1, 1, 1);
        }
        propose_single_best(4, 1, 1);
        for id in 0..9 {
            assert_ok!(QuantumComputeMempool::submit_solution(
                RuntimeOrigin::signed(2),
                id,
                sample_solution()
            ));
        }
        run_to_block(3);
        for id in 0..9 {
            assert_ok!(QuantumComputeMempool::claim_reward(
                RuntimeOrigin::signed(4),
                id
            ));
        }
        run_to_block(22);
        assert_eq!(JobOrders::<Test>::iter_keys().count(), 9);
        run_to_block(23);
        assert_eq!(JobOrders::<Test>::iter_keys().count(), 1);
        assert_eq!(crate::NextPruneBucket::<Test>::get(), Some(23));
        run_to_block(24);
        assert_eq!(JobOrders::<Test>::iter_keys().count(), 0);
        assert!(!crate::NextPruneBucket::<Test>::exists());
    });
}

#[test]
fn closed_order_pruning_respects_poll_ttl_and_the_separate_answer_window() {
    new_test_ext().execute_with(|| {
        propose_required_payee(RewardResolution::TopNEqual { n: 2 });
        JobOrders::<Test>::mutate(0, |order| {
            order.as_mut().unwrap().delivery = ResultDelivery::CallbackWithPoll {
                endpoint: bounded(b"https://example.invalid/result".to_vec()),
            };
        });
        for solver in [2, 3] {
            assert_ok!(QuantumComputeMempool::register_solver(
                RuntimeOrigin::signed(solver),
                MinerType::Cpu
            ));
            assert_ok!(QuantumComputeMempool::submit_solution_with_payee(
                RuntimeOrigin::signed(solver),
                0,
                // One answer per solver (W1-012).
                if solver == 2 {
                    sample_solution()
                } else {
                    alternate_solution()
                },
                payee(20033, solver as u8)
            ));
        }
        run_to_block(6);
        assert_ok!(QuantumComputeMempool::claim_reward(
            RuntimeOrigin::signed(4),
            0
        ));
        assert_eq!(crate::OrderPayees::<Test>::iter_prefix(0).count(), 2);
        assert!(crate::OrderPayeeRequirements::<Test>::contains_key(0));
        assert!(!OrderFrontRunner::<Test>::contains_key(0));
        // Exercise defensive cleanup of sparse stale data as well.
        OrderFrontRunner::<Test>::insert(
            0,
            crate::types::FrontRunner {
                solver: 2,
                energy_milli: -1_000,
                effective_at: 0,
                seq: 0,
            },
        );
        assert!(crate::OrderTopSolvers::<Test>::contains_key(0));
        run_to_block(15);
        assert!(crate::OrderResults::<Test>::contains_key(0));
        assert!(JobOrders::<Test>::contains_key(0));
        run_to_block(25);
        assert!(JobOrders::<Test>::contains_key(0));
        run_to_block(26);
        assert!(!JobOrders::<Test>::contains_key(0));
        assert_eq!(crate::OrderPayees::<Test>::iter_prefix(0).count(), 0);
        assert!(!crate::OrderPayeeRequirements::<Test>::contains_key(0));
        assert!(!OrderFrontRunner::<Test>::contains_key(0));
        assert!(!crate::OrderTopSolvers::<Test>::contains_key(0));
        assert!(!crate::OrderResults::<Test>::contains_key(0));
        assert_eq!(OrderSolutions::<Test>::iter_prefix(0).count(), 2);
        assert!(!OpenOrders::<Test>::contains_key(0));
        run_to_block(6 + u64::from(crate::types::ANSWER_RETENTION_BLOCKS));
        assert_eq!(OrderSolutions::<Test>::iter_prefix(0).count(), 0);
    });
}

#[test]
fn retention_sweep_bounds_empty_buckets_and_fails_closed_on_unpaid_queue_entry() {
    new_test_ext().execute_with(|| {
        // Solved and unclaimed, so unpaid (an unsolved order is refunded and
        // queued at expiry, W3-006).
        assert_ok!(QuantumComputeMempool::register_solver(
            RuntimeOrigin::signed(2),
            MinerType::Cpu
        ));
        let id = propose_single_best(1, 1, 1);
        assert_ok!(QuantumComputeMempool::submit_solution(
            RuntimeOrigin::signed(2),
            id,
            sample_solution()
        ));
        run_to_block(2);
        crate::OrdersPrunableAt::<Test>::insert(12, id, ());
        crate::NextPruneBucket::<Test>::put(0);
        System::set_block_number(12);
        let charged = QuantumComputeMempool::on_initialize(12);
        assert!(charged.all_gte(crate::weights::closed_order_pruning_weight::<Test>(0, 8)));
        assert!(charged.all_gte(
            <<Test as crate::Config>::WeightInfo as crate::weights::WeightInfo>::prune_closed_orders(0)
        ));
        assert_eq!(crate::NextPruneBucket::<Test>::get(), Some(8));
        assert_eq!(
            JobOrders::<Test>::get(id).unwrap().status,
            OrderStatus::Expired
        );
        run_to_block(13);
        assert!(!crate::NextPruneBucket::<Test>::exists());
        assert_eq!(
            JobOrders::<Test>::get(id).unwrap().status,
            OrderStatus::Expired
        );
        assert_eq!(escrow_balance(id), 100);
        assert_ok!(QuantumComputeMempool::claim_reward(
            RuntimeOrigin::signed(4),
            id
        ));
    });
}

/// The composed pruning providers cover the hand floor at every bounded
/// cleanup shape (A12). The measured `prune_closed_orders(k)` varies orders
/// only, with one bucket visit, so it does not cover the bucket dimension by
/// itself (at 0 orders its proof size is under one bucket's): the providers
/// floor it at the maximum bucket visits. The generated functions alone are
/// deliberately not asserted here.
#[test]
fn pruning_weight_providers_cover_every_bounded_cleanup_shape() {
    use crate::{types, weights};
    for orders in 0..=types::MAX_PRUNED_ORDERS_PER_BLOCK {
        for buckets in 0..=u64::from(types::MAX_PRUNED_ORDERS_PER_BLOCK) {
            let floor = weights::closed_order_pruning_weight::<Test>(orders, buckets);
            for bound in [
                <weights::SubstrateWeight<Test> as weights::WeightInfo>::prune_closed_orders(
                    orders,
                ),
                <() as weights::WeightInfo>::prune_closed_orders(orders),
            ] {
                assert!(
                    bound.all_gte(floor),
                    "cleanup bound below existing floor: {orders} orders, {buckets} buckets"
                );
            }
        }
    }
}

/// The retention sweep's charge (A12, P1). `on_initialize` charges the
/// provider for the orders pruned plus one read and 5,000 B of proof per
/// bucket visited, floored componentwise by the hand bound at the shape
/// actually visited. Driven at no orders in one bucket, no orders across the
/// eight-bucket bound, and the most orders across the most buckets. (U1: the
/// orders here close unsolved at expiry, so they are priced by the measured
/// `prune_unsolved_orders`, and the hand bound, which prices solved orders,
/// covers the bucket visits alone.)
#[test]
fn the_retention_sweep_charges_the_provider_and_the_floor_at_the_visited_shape() {
    use crate::weights::{closed_order_pruning_weight, WeightInfo};
    use frame_support::weights::Weight;
    type Provider = <Test as crate::Config>::WeightInfo;
    let max = crate::types::MAX_PRUNED_ORDERS_PER_BLOCK;
    let check = |now: u64, orders: u32, buckets: u64| {
        let charged = QuantumComputeMempool::on_initialize(now);
        let expected = Provider::prune_unsolved_orders(orders)
            .saturating_add(<Test as frame_system::Config>::DbWeight::get().reads(buckets))
            .saturating_add(Weight::from_parts(0, 5_000 * buckets))
            .max(closed_order_pruning_weight::<Test>(0, buckets));
        assert!(
            charged.all_gte(expected),
            "{orders} orders, {buckets} buckets: charged {charged:?} < {expected:?}"
        );
    };
    // No orders, one empty bucket at the cursor.
    new_test_ext().execute_with(|| {
        crate::NextPruneBucket::<Test>::put(12);
        System::set_block_number(12);
        check(12, 0, 1);
        assert!(!crate::NextPruneBucket::<Test>::exists());
    });
    // No orders, eight empty buckets: the visit bound stops the sweep.
    new_test_ext().execute_with(|| {
        let id = propose_single_best(1, 1, 1);
        run_to_block(2);
        crate::OrdersPrunableAt::<Test>::insert(12, id, ());
        crate::NextPruneBucket::<Test>::put(0);
        System::set_block_number(12);
        check(12, 0, u64::from(max));
        assert_eq!(crate::NextPruneBucket::<Test>::get(), Some(u64::from(max)));
    });
    // The most orders across the most buckets: one closed order per bucket.
    // Unsolved orders close themselves at expiry (W3-006), so one proposed
    // per block closes, and schedules its pruning, one block apart.
    new_test_ext().execute_with(|| {
        for id in 0..u64::from(max) {
            run_to_block(1 + id);
            propose_single_best(1, 1, 1);
        }
        run_to_block(1 + u64::from(max));
        assert!((0..u64::from(max))
            .all(|id| JobOrders::<Test>::get(id).unwrap().status == OrderStatus::Closed));
        let first = 2 + <Test as crate::Config>::OrderRetentionBlocks::get();
        let last = first + u64::from(max) - 1;
        assert_eq!(crate::NextPruneBucket::<Test>::get(), Some(first));
        System::set_block_number(last);
        check(last, max, u64::from(max));
        assert_eq!(JobOrders::<Test>::iter_keys().count(), 0);
    });
}

/// P1: the prune walk's bucket visits are charged even when the measured
/// `prune_closed_orders` wins the max, as it does whenever an order is
/// pruned. One closed order two empty buckets behind the cursor: three
/// visits, one order. The old composition charged
/// `prune_closed_orders(1).max(floor)` and dropped the visits' reads. (U1:
/// the order is unsolved, so it is priced by `prune_unsolved_orders`.)
#[test]
fn on_initialize_charges_the_prune_buckets_it_visits_on_the_measured_side() {
    use crate::weights::{closed_order_pruning_weight, on_initialize_weight, WeightInfo};
    use frame_support::weights::Weight;
    type Provider = <Test as crate::Config>::WeightInfo;
    let db = <Test as frame_system::Config>::DbWeight::get();
    // The prune term as P1 and U1 compose it for unsolved orders, computed
    // here independently.
    let measured = |unsolved: u32| {
        Provider::prune_closed_orders(0)
            .max(Provider::prune_unsolved_orders(0))
            .saturating_add(
                Provider::prune_unsolved_orders(unsolved)
                    .saturating_sub(Provider::prune_unsolved_orders(0)),
            )
    };
    let prune = |unsolved: u32, visits: u64| {
        measured(unsolved)
            .saturating_add(db.reads(visits))
            .saturating_add(Weight::from_parts(0, 5_000 * visits))
            .max(closed_order_pruning_weight::<Test>(0, visits))
    };
    new_test_ext().execute_with(|| {
        let id = propose_single_best(1, 1, 1);
        run_to_block(2);
        assert_eq!(
            JobOrders::<Test>::get(id).unwrap().status,
            OrderStatus::Closed
        );
        let bucket = 2 + <Test as crate::Config>::OrderRetentionBlocks::get();
        assert!(crate::OrdersPrunableAt::<Test>::contains_key(bucket, id));
        run_to_block(bucket - 1);
        // The cursor lags by two empty buckets.
        crate::NextPruneBucket::<Test>::put(bucket - 2);
        let expiry = NextExpiryBucket::<Test>::get();
        System::set_block_number(bucket);
        let charged = QuantumComputeMempool::on_initialize(bucket);
        assert!(JobOrders::<Test>::get(id).is_none(), "the order is pruned");
        // One expiry-bucket visit, nothing finalised.
        assert_eq!(NextExpiryBucket::<Test>::get(), expiry + 1);
        let finalise =
            on_initialize_weight::<Test>(0, 0, 1, 0, 0, 0, 0).saturating_sub(prune(0, 0));
        assert_eq!(charged, finalise.saturating_add(prune(1, 3)));
        // The measured term wins the max on ref time, so a `.max`-only
        // composition would drop the three visits' reads.
        assert!(measured(1).ref_time() > closed_order_pruning_weight::<Test>(0, 3).ref_time());
        assert_eq!(
            charged.ref_time() - finalise.ref_time() - measured(1).ref_time(),
            db.reads(3).ref_time()
        );
    });
}

// --- W1-006: per-order reward escrow ---

mod w1_006 {
    use super::*;
    use frame_support::traits::{
        Currency, ExistenceRequirement, LockableCurrency, WithdrawReasons,
    };

    fn spend(from: AccountId, to: AccountId, amount: u128) {
        assert_ok!(<Balances as Currency<AccountId>>::transfer(
            &from,
            &to,
            amount,
            ExistenceRequirement::KeepAlive
        ));
    }

    fn solve_and_expire(order_id: u64, solver: AccountId) {
        assert_ok!(QuantumComputeMempool::register_solver(
            RuntimeOrigin::signed(solver),
            MinerType::Cpu
        ));
        assert_ok!(QuantumComputeMempool::submit_solution(
            RuntimeOrigin::signed(solver),
            order_id,
            sample_solution()
        ));
        run_to_block(System::block_number() + 20);
        assert_eq!(
            JobOrders::<Test>::get(order_id).unwrap().status,
            OrderStatus::Expired
        );
    }

    fn escrow_exists(order_id: u64) -> bool {
        System::account_exists(&QuantumComputeMempool::escrow_account(order_id))
    }

    #[test]
    fn reward_must_be_spendable_from_the_proposer() {
        new_test_ext().execute_with(|| {
            let spec = register_spec();
            let propose = |who: AccountId| {
                QuantumComputeMempool::propose_job(
                    RuntimeOrigin::signed(who),
                    spec,
                    sample_params(),
                    100,
                    JobMode::Open,
                    RewardResolution::SingleBest,
                    10,
                    5,
                    ResultDelivery::OnChainOnly,
                )
            };
            // Frozen: a vesting-style lock that the reward would breach.
            Balances::set_lock(*b"vesting ", &1, 999_950, WithdrawReasons::all());
            assert_noop!(propose(1), crate::Error::<Test>::RewardNotSpendable);
            // Unavailable: not enough funds at all.
            let _ = <Balances as Currency<AccountId>>::make_free_balance_be(&7, 50);
            assert_noop!(propose(7), crate::Error::<Test>::RewardNotSpendable);
            // Not expendable: paying it would reap the proposer.
            let _ = <Balances as Currency<AccountId>>::make_free_balance_be(&8, 100);
            assert_noop!(propose(8), crate::Error::<Test>::RewardNotSpendable);
        });
    }

    #[test]
    fn pre_existing_freeze_then_spending_after_posting_still_pays_the_solver() {
        // Under the old reserve escrow the reserve backed this freeze, so the
        // proposer could spend after posting and the claim then failed with
        // TokenError::Frozen. The escrow account holds the reward instead.
        new_test_ext().execute_with(|| {
            Balances::set_lock(*b"vesting ", &1, 999_800, WithdrawReasons::all());
            let id = propose_single_best(1, 1, 1);
            spend(1, 4, 100);
            let before = Balances::free_balance(2);
            solve_and_expire(id, 2);
            let after_registration = Balances::free_balance(2);
            assert_ok!(QuantumComputeMempool::claim_reward(
                RuntimeOrigin::signed(4),
                id
            ));
            assert_eq!(Balances::free_balance(2), after_registration + 100);
            assert!(Balances::free_balance(2) > before);
            assert_eq!(escrow_balance(id), 0);
            assert!(!escrow_exists(id));
        });
    }

    #[test]
    fn freeze_created_after_posting_then_spending_still_pays_the_solver() {
        new_test_ext().execute_with(|| {
            let id = propose_single_best(1, 1, 1);
            // A freeze arrives after posting (as a vested transfer would add
            // one) and the proposer spends down to it.
            Balances::set_lock(*b"vesting ", &1, 999_850, WithdrawReasons::all());
            spend(1, 4, 50);
            solve_and_expire(id, 2);
            let before = Balances::free_balance(2);
            assert_ok!(QuantumComputeMempool::claim_reward(
                RuntimeOrigin::signed(4),
                id
            ));
            assert_eq!(Balances::free_balance(2), before + 100);
            assert!(!escrow_exists(id));
        });
    }

    #[test]
    fn reclaim_returns_the_whole_reward_and_reaps_the_escrow() {
        new_test_ext().execute_with(|| {
            let id = propose_single_best(1, 1, 1);
            let after_posting = Balances::free_balance(1);
            assert_eq!(escrow_balance(id), 100);
            // W3-006: refunded by finalisation at expiry, with no call.
            run_to_block(2);
            assert_eq!(Balances::free_balance(1), after_posting + 100);
            assert_eq!(escrow_balance(id), 0);
            assert!(!escrow_exists(id));
        });
    }

    #[test]
    fn escrow_holds_exactly_the_reward_until_close_and_nothing_after() {
        new_test_ext().execute_with(|| {
            // Solved, so they stay `Expired` until claimed (W3-006).
            assert_ok!(QuantumComputeMempool::register_solver(
                RuntimeOrigin::signed(2),
                MinerType::Cpu
            ));
            let ids: Vec<u64> = (0..3).map(|_| propose_single_best(1, 1, 1)).collect();
            for &id in &ids {
                assert_ok!(QuantumComputeMempool::submit_solution(
                    RuntimeOrigin::signed(2),
                    id,
                    sample_solution()
                ));
            }
            let check = || {
                for &id in &ids {
                    let order = JobOrders::<Test>::get(id).unwrap();
                    let expected = if order.status == OrderStatus::Closed {
                        0
                    } else {
                        order.reward
                    };
                    assert_eq!(escrow_balance(id), expected, "order {id}");
                }
            };
            check(); // all Open
            run_to_block(2);
            assert!(ids
                .iter()
                .all(|&id| JobOrders::<Test>::get(id).unwrap().status == OrderStatus::Expired));
            check(); // all Expired, unclaimed
            assert_ok!(QuantumComputeMempool::claim_reward(
                RuntimeOrigin::signed(4),
                ids[1]
            ));
            check(); // one Closed
                     // Distinct accounts per order.
            let accounts: alloc::collections::BTreeSet<_> = ids
                .iter()
                .map(|&id| QuantumComputeMempool::escrow_account(id))
                .collect();
            assert_eq!(accounts.len(), ids.len());
        });
    }

    #[test]
    fn a_skipped_sub_ed_share_returns_to_the_proposer_without_dust_loss() {
        new_test_ext().execute_with(|| {
            // ED 40: a 2-winner weighted split of 100 pays 67 and 33, so the
            // 33 share is below ED and skipped. It must reach the proposer,
            // and the escrow must end at exactly 0 with no dust burned.
            ExistentialDeposit::set(40);
            let spec = register_spec();
            assert_ok!(QuantumComputeMempool::propose_job(
                RuntimeOrigin::signed(1),
                spec,
                sample_params(),
                100,
                JobMode::Open,
                RewardResolution::TopNWeighted { n: 2 },
                1,
                1,
                ResultDelivery::OnChainOnly,
            ));
            for (solver, rows) in [(2, sample_solution()), (3, alternate_solution())] {
                assert_ok!(QuantumComputeMempool::register_solver(
                    RuntimeOrigin::signed(solver),
                    MinerType::Cpu
                ));
                assert_ok!(QuantumComputeMempool::submit_solution(
                    RuntimeOrigin::signed(solver),
                    0,
                    rows
                ));
            }
            run_to_block(2);
            let proposer_before = Balances::free_balance(1);
            let solvers_before = Balances::free_balance(2) + Balances::free_balance(3);
            let issuance = Balances::total_issuance();
            assert_ok!(QuantumComputeMempool::claim_reward(
                RuntimeOrigin::signed(4),
                0
            ));
            assert_eq!(Balances::free_balance(1), proposer_before + 33);
            assert_eq!(
                Balances::free_balance(2) + Balances::free_balance(3),
                solvers_before + 67
            );
            assert_eq!(Balances::total_issuance(), issuance, "no dust was burned");
            assert_eq!(escrow_balance(0), 0);
            assert!(!escrow_exists(0));
        });
    }

    #[test]
    fn with_every_share_below_ed_the_whole_reward_returns_and_the_escrow_is_reaped() {
        new_test_ext().execute_with(|| {
            // ED 60: a 2-winner equal split of 100 is 50 and 50, both below
            // ED, so no winner is paid (`paid` is empty). The whole reward goes
            // back to the proposer in one transfer that must be AllowDeath:
            // KeepAlive would refuse to empty the escrow.
            ExistentialDeposit::set(60);
            let spec = register_spec();
            assert_ok!(QuantumComputeMempool::propose_job(
                RuntimeOrigin::signed(1),
                spec,
                sample_params(),
                100,
                JobMode::Open,
                RewardResolution::TopNEqual { n: 2 },
                1,
                1,
                ResultDelivery::OnChainOnly,
            ));
            for (solver, rows) in [(2, sample_solution()), (3, alternate_solution())] {
                assert_ok!(QuantumComputeMempool::register_solver(
                    RuntimeOrigin::signed(solver),
                    MinerType::Cpu
                ));
                assert_ok!(QuantumComputeMempool::submit_solution(
                    RuntimeOrigin::signed(solver),
                    0,
                    rows
                ));
            }
            run_to_block(2);
            let proposer_before = Balances::free_balance(1);
            let solvers_before = Balances::free_balance(2) + Balances::free_balance(3);
            let issuance = Balances::total_issuance();
            assert_ok!(QuantumComputeMempool::claim_reward(
                RuntimeOrigin::signed(4),
                0
            ));
            assert_eq!(Balances::free_balance(1), proposer_before + 100);
            assert_eq!(
                Balances::free_balance(2) + Balances::free_balance(3),
                solvers_before,
                "no winner share is paid"
            );
            assert_eq!(Balances::total_issuance(), issuance, "nothing was burned");
            assert_eq!(escrow_balance(0), 0);
            assert!(!escrow_exists(0), "the escrow is reaped");
        });
    }

    #[test]
    #[should_panic(expected = "MinReward must be at least the existential deposit")]
    fn integrity_test_requires_min_reward_at_least_ed() {
        new_test_ext().execute_with(|| {
            // The mock's MinReward is 10; an ED above it must fail the check.
            ExistentialDeposit::set(11);
            <QuantumComputeMempool as Hooks<u64>>::integrity_test();
        });
    }

    fn dust_lost_events() -> usize {
        System::events()
            .iter()
            .filter(|record| {
                matches!(
                    record.event,
                    RuntimeEvent::Balances(pallet_balances::Event::DustLost { .. })
                )
            })
            .count()
    }

    fn reward_claimed(solver: AccountId) -> Option<u128> {
        System::events()
            .iter()
            .find_map(|record| match &record.event {
                RuntimeEvent::QuantumComputeMempool(crate::Event::RewardClaimed {
                    solver: who,
                    amount,
                    ..
                }) if *who == solver => Some(*amount),
                _ => None,
            })
    }

    /// Reap the proposer's own account (it holds no reserve since W1-006).
    fn reap_proposer() {
        let _ = <Balances as Currency<AccountId>>::make_free_balance_be(&1, 0);
        assert!(!System::account_exists(&1));
    }

    #[test]
    fn a_sub_ed_remainder_the_reaped_proposer_cannot_take_goes_to_rank_zero() {
        new_test_ext().execute_with(|| {
            // ED 40: a 2-winner weighted split of 100 pays 67 and 33; the 33
            // share is skipped. The proposer reaped itself, so it cannot take a
            // 33 remainder: rank 0 gets it, and nothing is burned.
            ExistentialDeposit::set(40);
            let spec = register_spec();
            assert_ok!(QuantumComputeMempool::propose_job(
                RuntimeOrigin::signed(1),
                spec,
                sample_params(),
                100,
                JobMode::Open,
                RewardResolution::TopNWeighted { n: 2 },
                1,
                1,
                ResultDelivery::OnChainOnly,
            ));
            for (solver, rows) in [(2, sample_solution()), (3, alternate_solution())] {
                assert_ok!(QuantumComputeMempool::register_solver(
                    RuntimeOrigin::signed(solver),
                    MinerType::Cpu
                ));
                assert_ok!(QuantumComputeMempool::submit_solution(
                    RuntimeOrigin::signed(solver),
                    0,
                    rows
                ));
            }
            run_to_block(2);
            reap_proposer();
            let (before_2, before_3) = (Balances::free_balance(2), Balances::free_balance(3));
            let issuance = Balances::total_issuance();
            assert_ok!(QuantumComputeMempool::claim_reward(
                RuntimeOrigin::signed(4),
                0
            ));
            assert_eq!(
                Balances::free_balance(2),
                before_2 + 100,
                "rank 0 takes 67 + 33"
            );
            assert_eq!(
                Balances::free_balance(3),
                before_3,
                "the sub-ED share is skipped"
            );
            assert_eq!(Balances::total_balance(&1), 0, "the proposer stays reaped");
            assert_eq!(Balances::total_issuance(), issuance, "no dust was burned");
            assert_eq!(dust_lost_events(), 0);
            assert_eq!(reward_claimed(2), Some(100));
            assert_eq!(Solvers::<Test>::get(2).unwrap().rewards_earned, 100);
            assert_eq!(reward_claimed(3), None);
            assert_eq!(escrow_balance(0), 0);
            assert!(!escrow_exists(0));
        });
    }

    #[test]
    fn several_skipped_shares_and_a_reaped_proposer_all_go_to_rank_zero() {
        new_test_ext().execute_with(|| {
            // ED 10: a 3-winner weighted split of 19 pays 10, 6 and 3. Both
            // the 6 and the 3 are skipped; their 9 is below ED and the proposer
            // is reaped, so rank 0 takes the whole 19.
            ExistentialDeposit::set(10);
            let spec = register_spec();
            assert_ok!(QuantumComputeMempool::propose_job(
                RuntimeOrigin::signed(1),
                spec,
                chain_params(3),
                19,
                JobMode::Open,
                RewardResolution::TopNWeighted { n: 3 },
                1,
                1,
                ResultDelivery::OnChainOnly,
            ));
            // Energies on the 3-chain: k = 0 is -2000, k = 2 is 0, k = 1 is 2000.
            for (solver, k) in [(2, 0), (3, 2), (4, 1)] {
                assert_ok!(QuantumComputeMempool::register_solver(
                    RuntimeOrigin::signed(solver),
                    MinerType::Cpu
                ));
                assert_ok!(QuantumComputeMempool::submit_solution(
                    RuntimeOrigin::signed(solver),
                    0,
                    chain_row(3, k)
                ));
            }
            run_to_block(2);
            assert_eq!(
                crate::OrderTopSolvers::<Test>::get(0)
                    .iter()
                    .map(|entry| entry.solver)
                    .collect::<Vec<_>>(),
                vec![2, 3, 4]
            );
            reap_proposer();
            let before: Vec<u128> = [2, 3, 4].map(Balances::free_balance).to_vec();
            let issuance = Balances::total_issuance();
            assert_ok!(QuantumComputeMempool::claim_reward(
                RuntimeOrigin::signed(4),
                0
            ));
            let after: Vec<u128> = [2, 3, 4].map(Balances::free_balance).to_vec();
            assert_eq!(after, vec![before[0] + 19, before[1], before[2]]);
            assert_eq!(Balances::total_issuance(), issuance, "no dust was burned");
            assert_eq!(dust_lost_events(), 0);
            assert_eq!(reward_claimed(2), Some(19));
            assert_eq!(escrow_balance(0), 0);
            assert!(!escrow_exists(0));
        });
    }
}

/// W1-012: one place per distinct answer, enforced through the OrderAnswers
/// index (one entry per solver: its current canonical answer).
mod w1_012 {
    use super::*;
    use crate::OrderAnswers;
    use codec::Encode;
    use frame_support::traits::Currency;
    use sp_runtime::DispatchResult;

    fn solver(who: AccountId) {
        let _ = Balances::make_free_balance_be(&who, 1_000_000);
        assert_ok!(QuantumComputeMempool::register_solver(
            RuntimeOrigin::signed(who),
            MinerType::Cpu
        ));
    }

    fn propose(params: crate::IsingParamsOf<Test>, resolution: RewardResolution) -> u64 {
        let id = NextOrderId::<Test>::get();
        let spec = match JobSpecs::<Test>::iter_keys().next() {
            Some(spec) => spec,
            None => register_spec(),
        };
        assert_ok!(QuantumComputeMempool::propose_job(
            RuntimeOrigin::signed(1),
            spec,
            params,
            100,
            JobMode::Open,
            resolution,
            2,
            1,
            ResultDelivery::OnChainOnly,
        ));
        id
    }

    fn submit(who: AccountId, id: u64, rows: crate::SolutionsOf<Test>) -> DispatchResult {
        QuantumComputeMempool::submit_solution(RuntimeOrigin::signed(who), id, rows)
            .map(|_| ())
            .map_err(|error| error.error)
    }

    fn row(spins: &[i8]) -> crate::SolutionsOf<Test> {
        bounded(vec![bounded(spins.to_vec())])
    }

    /// The index holds exactly each stored solver's answer, mapped to it.
    fn assert_index_consistent(id: u64) {
        let mut stored = 0;
        for (who, entry) in OrderSolutions::<Test>::iter_prefix(id) {
            assert_eq!(
                OrderAnswers::<Test>::get(id, entry.answer).map(|owner| owner.solver),
                Some(who)
            );
            stored += 1;
        }
        assert_eq!(OrderAnswers::<Test>::iter_prefix(id).count(), stored);
    }

    /// No raw key remains under twox128(pallet) ++ twox128(OrderAnswers) ++
    /// blake2_128_concat(order), with the prefix built from literals.
    fn assert_no_answer_keys(id: u64) {
        use sp_io::hashing::{blake2_128, twox_128};
        let mut prefix = Vec::new();
        prefix.extend(twox_128(b"QuantumComputeMempool"));
        prefix.extend(twox_128(b"OrderAnswers"));
        prefix.extend(blake2_128(&id.encode()));
        prefix.extend(id.encode());
        let next = sp_io::storage::next_key(&prefix);
        assert!(
            !next.is_some_and(|key| key.starts_with(&prefix)),
            "answer index entries remain for order {id}"
        );
    }

    #[test]
    fn answer_index_key_layout_is_pinned() {
        use sp_io::hashing::{blake2_128, twox_128};
        new_test_ext().execute_with(|| {
            let (id, answer) = (7_u64, sp_core::H256::repeat_byte(0xAB));
            let mut expected = Vec::new();
            expected.extend(twox_128(b"QuantumComputeMempool"));
            expected.extend(twox_128(b"OrderAnswers"));
            expected.extend(blake2_128(&id.encode()));
            expected.extend(id.encode());
            expected.extend(blake2_128(&answer.encode()));
            expected.extend(answer.encode());
            assert_eq!(OrderAnswers::<Test>::hashed_key_for(id, answer), expected);
        });
    }

    #[test]
    fn duplicate_answers_are_rejected_across_solvers_ranked_or_not() {
        new_test_ext().execute_with(|| {
            let id = propose(chain_params(4), RewardResolution::SingleBest);
            for who in [2, 3, 4] {
                solver(who);
            }
            // Solver 2 holds a worse answer and is not ranked once solver 3
            // takes the front-runner slot.
            assert_ok!(submit(2, id, chain_row(4, 3)));
            assert_ok!(submit(3, id, chain_row(4, 0)));
            assert_eq!(OrderFrontRunner::<Test>::get(id).unwrap().solver, 3);
            for taken in [3, 0] {
                assert_noop!(
                    submit(4, id, chain_row(4, taken)),
                    crate::Error::<Test>::DuplicateAnswer
                );
            }
            // A distinct answer is accepted.
            assert_ok!(submit(4, id, chain_row(4, 5)));
            assert_eq!(JobOrders::<Test>::get(id).unwrap().solution_count, 3);
            assert_index_consistent(id);
        });
    }

    #[test]
    fn canonical_equivalents_are_one_answer() {
        new_test_ext().execute_with(|| {
            // Nodes 0-1-2 chained; node 3 has no field and no coupling.
            let mut params = chain_params(4);
            params.edges = bounded(vec![(0, 1), (1, 2)]);
            params.j_values = bounded(vec![-1_000, -1_000]);
            let id = propose(params, RewardResolution::TopNEqual { n: 3 });
            for who in [2, 3] {
                solver(who);
            }
            assert_ok!(submit(2, id, row(&[1, -1, 1, 1])));
            for equivalent in [
                [-1, 1, -1, -1], // global flip
                [1, -1, 1, -1],  // isolated spin differs
                [-1, 1, -1, 1],  // both
            ] {
                assert_noop!(
                    submit(3, id, row(&equivalent)),
                    crate::Error::<Test>::DuplicateAnswer
                );
            }
            assert_ok!(submit(3, id, row(&[1, 1, -1, 1])));
            assert_index_consistent(id);
        });
    }

    /// The answer a submission is indexed under is the canonical form of its
    /// BEST row, wherever that row sits in the submission. Every other W1-012
    /// test submits one row, where row 0 is the best row; here the best row
    /// is the middle one, and flipped, so keying the first row or the last
    /// row both fail.
    #[test]
    fn the_answer_key_is_the_best_row_wherever_it_is_submitted() {
        new_test_ext().execute_with(|| {
            let id = propose(chain_params(4), RewardResolution::TopNEqual { n: 3 });
            for who in [2, 3, 4] {
                solver(who);
            }
            let worse: &[i8] = &[1, -1, -1, 1]; // two domain walls
            let ground_flipped: &[i8] = &[-1, -1, -1, -1];
            let one_wall: &[i8] = &[1, 1, -1, -1]; // one domain wall
            assert_ok!(submit(
                2,
                id,
                bounded(vec![
                    bounded(worse.to_vec()),
                    bounded(ground_flipped.to_vec()),
                    bounded(one_wall.to_vec())
                ])
            ));
            // Solver 2's answer is the ground state, in canonical form ...
            assert_noop!(
                submit(3, id, row(&[1, 1, 1, 1])),
                crate::Error::<Test>::DuplicateAnswer
            );
            // Only the ground state is ranked, but all three rows are reserved.
            for (who, other) in [(3, worse), (4, one_wall)] {
                assert_noop!(
                    submit(who, id, row(other)),
                    crate::Error::<Test>::DuplicateAnswer
                );
            }
            assert_eq!(OrderAnswers::<Test>::iter_prefix(id).count(), 1);
            assert_index_consistent(id);
        });
    }

    #[test]
    fn same_solver_same_answer_meets_the_improvement_rule() {
        new_test_ext().execute_with(|| {
            let id = propose(chain_params(4), RewardResolution::SingleBest);
            solver(2);
            assert_ok!(submit(2, id, chain_row(4, 3)));
            // The flip of its own row is its own answer: not a duplicate.
            assert_noop!(
                submit(2, id, row(&[-1, 1, -1, -1])),
                crate::Error::<Test>::SolutionNotImproved
            );
        });
    }

    #[test]
    fn improvement_keeps_the_previous_answer_reserved() {
        new_test_ext().execute_with(|| {
            let id = propose(chain_params(4), RewardResolution::TopNEqual { n: 3 });
            for who in [2, 3] {
                solver(who);
            }
            let old = chain_row(4, 3);
            assert_ok!(submit(2, id, old.clone()));
            assert_noop!(
                submit(3, id, old.clone()),
                crate::Error::<Test>::DuplicateAnswer
            );
            assert_ok!(submit(2, id, chain_row(4, 0)));
            assert_eq!(OrderAnswers::<Test>::iter_prefix(id).count(), 1);
            assert_noop!(submit(3, id, old), crate::Error::<Test>::DuplicateAnswer);
            assert_index_consistent(id);
        });
    }

    #[test]
    fn equal_energy_distinct_answer_does_not_displace_the_incumbent() {
        new_test_ext().execute_with(|| {
            // On a 3-chain, k = 2 ([1, 1, -1]) and k = 3 ([1, -1, -1]) each have
            // one domain wall: equal energy, different answers.
            let id = propose(chain_params(3), RewardResolution::SingleBest);
            for who in [2, 3] {
                solver(who);
            }
            assert_ok!(submit(2, id, chain_row(3, 2)));
            assert_ok!(submit(3, id, chain_row(3, 3)));
            assert_eq!(
                OrderSolutions::<Test>::get(id, 2)
                    .unwrap()
                    .best_energy_milli,
                OrderSolutions::<Test>::get(id, 3)
                    .unwrap()
                    .best_energy_milli
            );
            assert_eq!(OrderFrontRunner::<Test>::get(id).unwrap().solver, 2);
        });
    }

    #[test]
    fn expiry_and_retention_pruning_clear_the_answer_index() {
        // The answers are COMMITTED before each clear: `clear_prefix`'s limit
        // applies to backend keys only and removes overlay keys regardless, so
        // without the commits a limit of 1 would pass this test.
        let mut ext = new_test_ext();
        let id = ext.execute_with(|| {
            let id = propose(chain_params(4), RewardResolution::TopNEqual { n: 2 });
            for who in [2, 3] {
                solver(who);
            }
            assert_ok!(submit(2, id, chain_row(4, 1)));
            assert_ok!(submit(3, id, chain_row(4, 2)));
            assert_eq!(OrderAnswers::<Test>::iter_prefix(id).count(), 2);
            id
        });
        ext.commit_all().expect("commit");
        ext.execute_with(|| {
            // Finalisation clears the answer index and keeps ranked payloads.
            run_to_block(2);
            assert_eq!(
                JobOrders::<Test>::get(id).unwrap().status,
                OrderStatus::Expired
            );
            assert_no_answer_keys(id);
            assert_ok!(QuantumComputeMempool::claim_reward(
                RuntimeOrigin::signed(4),
                id
            ));
            assert_no_answer_keys(id);
            // Retention pruning of the closed order also clears the index
            // (defensively: plant stray entries first).
            OrderAnswers::<Test>::insert(
                id,
                sp_core::H256::repeat_byte(1),
                crate::types::AnswerOwner {
                    solver: 2,
                    best_energy_milli: 0,
                    effective_at: 0,
                    seq: 0,
                },
            );
            OrderAnswers::<Test>::insert(
                id,
                sp_core::H256::repeat_byte(2),
                crate::types::AnswerOwner {
                    solver: 3,
                    best_energy_milli: 0,
                    effective_at: 0,
                    seq: 0,
                },
            );
        });
        ext.commit_all().expect("commit");
        ext.execute_with(|| {
            run_to_block(System::block_number() + 21);
            assert!(!JobOrders::<Test>::contains_key(id));
            assert_no_answer_keys(id);
        });
    }

    #[test]
    fn answer_index_matches_solutions_after_a_random_sequence() {
        new_test_ext().execute_with(|| {
            let id = propose(chain_params(5), RewardResolution::TopNWeighted { n: 4 });
            let solvers: Vec<AccountId> = (10..18).collect();
            for &who in &solvers {
                solver(who);
            }
            let mut state = 0x2545_f491_4f6c_dd1d_u64;
            let (mut accepted, mut duplicates) = (0, 0);
            for _ in 0..400 {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                let who = solvers[(state % solvers.len() as u64) as usize];
                let k = ((state >> 8) % 16) as u32;
                let flip = (state >> 16) & 1 == 1;
                let mut rows = chain_row(5, k);
                if flip {
                    for spin in rows[0].iter_mut() {
                        *spin = -*spin;
                    }
                }
                match submit(who, id, rows) {
                    Ok(()) => accepted += 1,
                    Err(error) if error == crate::Error::<Test>::DuplicateAnswer.into() => {
                        duplicates += 1
                    }
                    Err(error) => {
                        assert_eq!(error, crate::Error::<Test>::SolutionNotImproved.into())
                    }
                }
                assert_index_consistent(id);
            }
            // The sequence exercises both accept and duplicate paths.
            assert!(accepted >= solvers.len() && duplicates > 0);
            // Each stored answer hashes the canonical form of its best row.
            for (_, entry) in OrderSolutions::<Test>::iter_prefix(id) {
                let params = JobOrders::<Test>::get(id).unwrap().ising_params;
                let topology = quantum_validation::TopologyIndex::new(
                    params.nodes.as_slice(),
                    params.edges.as_slice(),
                )
                .unwrap();
                let best = entry
                    .solutions
                    .iter()
                    .find(|row| {
                        quantum_validation::energy_of_solution_indexed(
                            row.as_slice(),
                            params.h_values.as_slice(),
                            params.j_values.as_slice(),
                            &topology,
                        )
                        .unwrap()
                            == entry.best_energy_milli
                    })
                    .unwrap();
                let canonical = quantum_validation::canonical_answer_row(
                    best.as_slice(),
                    params.h_values.as_slice(),
                    params.j_values.as_slice(),
                    &topology,
                )
                .unwrap();
                assert_eq!(
                    entry.answer,
                    sp_core::H256(sp_io::hashing::blake2_256(&canonical.encode()))
                );
            }
        });
    }
}

/// W3-006 (design §B4 v2) -- the job-order storage deposit.
mod w3_006_deposit {
    use super::*;
    use crate::OrderDeposit;
    use codec::{Encode, MaxEncodedLen};
    use frame_support::traits::Currency;

    fn set_rates() {
        OrderDepositPerItem::set(10);
        OrderDepositPerByte::set(1);
    }

    fn released(order_id: u64) -> Vec<(AccountId, u128)> {
        System::events()
            .into_iter()
            .filter_map(|record| match record.event {
                RuntimeEvent::QuantumComputeMempool(crate::Event::OrderDepositReleased {
                    order_id: id,
                    proposer,
                    amount,
                }) if id == order_id => Some((proposer, amount)),
                _ => None,
            })
            .collect()
    }

    /// The deposit is reserved at `propose_job`, is still held after the order
    /// closes (it covers the record through the retention window), and is
    /// released exactly once when the order is pruned, with the amount in the
    /// event.
    #[test]
    fn reserved_at_propose_and_released_once_at_prune() {
        new_test_ext().execute_with(|| {
            set_rates();
            let reserved = Balances::reserved_balance(1);
            let id = propose_single_best(1, 1, 1);
            let deposit = OrderDeposit::<Test>::get(id).expect("a deposit");
            let order = JobOrders::<Test>::get(id).unwrap();
            assert_eq!(deposit, QuantumComputeMempool::order_deposit(&order));
            assert!(
                deposit > 10 + order.encoded_size() as u128,
                "the state bound is priced"
            );
            assert_eq!(Balances::reserved_balance(1), reserved + deposit);

            run_to_block(2);
            // Closed (refunded) at expiry, W3-006.
            assert_eq!(
                JobOrders::<Test>::get(id).unwrap().status,
                OrderStatus::Closed
            );
            assert_eq!(
                Balances::reserved_balance(1),
                reserved + deposit,
                "still held after close"
            );
            assert!(released(id).is_empty());

            run_to_block(22);
            assert!(JobOrders::<Test>::get(id).is_none(), "pruned");
            assert!(OrderDeposit::<Test>::get(id).is_none());
            assert_eq!(Balances::reserved_balance(1), reserved);
            assert_eq!(released(id), vec![(1, deposit)]);
            run_to_block(30);
            assert_eq!(released(id).len(), 1, "released once");
        });
    }

    /// B4a2 (kimi R8): the deposit covers the record as it is after it has
    /// grown -- here, `first_solution_at` set by the first accepted solution
    /// -- plus the counted side state at its bound.
    #[test]
    fn deposit_covers_the_order_after_a_solution_sets_first_solution_at() {
        new_test_ext().execute_with(|| {
            set_rates();
            assert_ok!(QuantumComputeMempool::register_solver(
                RuntimeOrigin::signed(2),
                MinerType::Cpu
            ));
            let id = propose_single_best(1, 1, 1);
            let proposed_size = JobOrders::<Test>::get(id).unwrap().encoded_size();
            assert_ok!(QuantumComputeMempool::submit_solution(
                RuntimeOrigin::signed(2),
                id,
                sample_solution()
            ));
            let order = JobOrders::<Test>::get(id).unwrap();
            assert!(order.first_solution_at.is_some());
            assert!(order.encoded_size() > proposed_size, "the record grew");

            let payee = u64::max_encoded_len()
                + AccountId::max_encoded_len()
                + crate::types::WinnerPayee::max_encoded_len();
            let side = crate::TopSolversOf::<Test>::max_encoded_len()
                .max(crate::FrontRunnerOf::<Test>::max_encoded_len())
                + payee * crate::types::MAX_SOLVERS_PER_OPEN_ORDER as usize
                + u64::max_encoded_len()
                // `NextSubmissionSeq`: a u64 key and a u32 value (W3-001).
                + u64::max_encoded_len()
                + u32::max_encoded_len();
            let needed = 10 + (order.encoded_size() + side) as u128;
            let deposit = OrderDeposit::<Test>::get(id).unwrap();
            assert!(deposit >= needed, "deposit {deposit} < needed {needed}");
            assert_eq!(Balances::reserved_balance(1), deposit);
        });
    }

    /// `OrderResults` is priced only for `CallbackWithPoll`: the same order
    /// with a polled callback costs exactly that state's bound more.
    #[test]
    fn callback_with_poll_prices_the_stored_result() {
        new_test_ext().execute_with(|| {
            set_rates();
            let id = propose_single_best(1, 1, 1);
            let mut order = JobOrders::<Test>::get(id).unwrap();
            let endpoint: BoundedVec<u8, _> = bounded(b"https://example.invalid".to_vec());
            order.delivery = ResultDelivery::Callback {
                endpoint: endpoint.clone(),
            };
            let callback = QuantumComputeMempool::order_deposit(&order);
            order.delivery = ResultDelivery::CallbackWithPoll { endpoint };
            let polled = QuantumComputeMempool::order_deposit(&order);
            assert_eq!(
                polled - callback,
                crate::StoredResultOf::<Test>::max_encoded_len() as u128
            );
        });
    }

    /// A proposer funded with exactly reward + deposit + ED can propose; one
    /// unit less cannot reserve the deposit.
    #[test]
    fn exact_funding_covers_reward_deposit_and_ed() {
        new_test_ext().execute_with(|| {
            set_rates();
            ExistentialDeposit::set(10);
            // The deposit of the same order, measured from a funded proposer;
            // account ids have one encoded size, so it is the same for 77/78.
            let deposit = OrderDeposit::<Test>::get(propose_single_best(1, 1, 1)).unwrap();
            let need = 100 + deposit + 10;
            Balances::make_free_balance_be(&77, need);
            propose_single_best(77, 1, 1);
            assert_eq!(Balances::free_balance(77), 10);
            assert_eq!(Balances::reserved_balance(77), deposit);

            Balances::make_free_balance_be(&78, need - 1);
            let spec_id = JobSpecs::<Test>::iter_keys().next().unwrap();
            assert_noop!(
                QuantumComputeMempool::propose_job(
                    RuntimeOrigin::signed(78),
                    spec_id,
                    sample_params(),
                    100,
                    JobMode::Open,
                    RewardResolution::SingleBest,
                    1,
                    1,
                    ResultDelivery::OnChainOnly,
                ),
                crate::Error::<Test>::DepositNotAvailable
            );
        });
    }
}

/// W3-006 (design §B4 v2 item 2) -- unsolved orders close at expiry.
mod w3_006_auto_close {
    use super::*;
    use crate::weights::WeightInfo as _;

    fn mempool_events() -> Vec<crate::Event<Test>> {
        System::events()
            .into_iter()
            .filter_map(|record| match record.event {
                RuntimeEvent::QuantumComputeMempool(event) => Some(event),
                _ => None,
            })
            .collect()
    }

    /// No call needed: finalisation refunds the escrow, closes the order,
    /// releases the slot, queues pruning, and emits `reclaim_order`'s events;
    /// the retention sweep then deletes it.
    #[test]
    fn unsolved_order_is_refunded_closed_and_pruned_with_no_call() {
        new_test_ext().execute_with(|| {
            let id = propose_single_best(1, 1, 1);
            let after_posting = Balances::free_balance(1);
            let escrow = QuantumComputeMempool::escrow_account(id);
            System::reset_events();
            run_to_block(2);

            let order = JobOrders::<Test>::get(id).unwrap();
            assert_eq!(order.status, OrderStatus::Closed);
            assert_eq!(Balances::free_balance(1), after_posting + 100);
            assert_eq!(escrow_balance(id), 0);
            assert!(!OpenOrders::<Test>::contains_key(id));
            assert!(!crate::ProposerOrders::<Test>::contains_key(1));
            let prune_at = 2 + OrderRetentionBlocks::get();
            assert!(crate::OrdersPrunableAt::<Test>::contains_key(prune_at, id));
            let events = mempool_events();
            let tail = &events[events.len() - 4..];
            assert_eq!(
                tail,
                &[
                    crate::Event::OrderExpired { order_id: id },
                    crate::Event::EscrowReleased {
                        order_id: id,
                        escrow,
                        to_proposer: 100
                    },
                    crate::Event::RewardReclaimed {
                        order_id: id,
                        proposer: 1,
                        amount: 100
                    },
                    crate::Event::OrderClosed {
                        order_id: id,
                        successful: false
                    },
                ]
            );
            assert_noop!(
                QuantumComputeMempool::reclaim_order(RuntimeOrigin::signed(1), id),
                crate::Error::<Test>::AlreadyClaimed
            );

            run_to_block(prune_at);
            assert!(JobOrders::<Test>::get(id).is_none(), "pruned with no call");
        });
    }

    /// A solved order is left `Expired` with its reward in escrow, for the
    /// permissionless `claim_reward` (design §B4 v2 item 4).
    #[test]
    fn solved_order_is_not_auto_closed() {
        new_test_ext().execute_with(|| {
            assert_ok!(QuantumComputeMempool::register_solver(
                RuntimeOrigin::signed(2),
                MinerType::Cpu
            ));
            let id = propose_single_best(1, 1, 1);
            assert_ok!(QuantumComputeMempool::submit_solution(
                RuntimeOrigin::signed(2),
                id,
                sample_solution()
            ));
            System::reset_events();
            run_to_block(2);
            assert_eq!(
                JobOrders::<Test>::get(id).unwrap().status,
                OrderStatus::Expired
            );
            assert_eq!(escrow_balance(id), 100);
            assert!(crate::ProposerOrders::<Test>::get(1).contains(&id));
            assert!(!mempool_events()
                .iter()
                .any(|e| matches!(e, crate::Event::RewardReclaimed { .. })));
        });
    }

    /// Transfer first: when the escrow cannot pay the refund (inconsistent
    /// storage), nothing is closed. The order stays `Expired`, holding its slot
    /// and unqueued, and `reclaim_order` remains the manual fallback. The
    /// failure is `defensive!`, which panics in debug builds; the state is
    /// checked in release (the workspace gate runs `--release`).
    #[test]
    #[cfg_attr(
        debug_assertions,
        should_panic(expected = "unsolved order refund failed")
    )]
    fn unsolved_refund_failure_leaves_the_order_expired_for_reclaim() {
        new_test_ext().execute_with(|| {
            let id = propose_single_best(1, 1, 1);
            let escrow = QuantumComputeMempool::escrow_account(id);
            let _ = <Balances as frame_support::traits::Currency<AccountId>>::slash(&escrow, 1);
            System::reset_events();
            run_to_block(2);

            assert_eq!(
                JobOrders::<Test>::get(id).unwrap().status,
                OrderStatus::Expired
            );
            assert_eq!(escrow_balance(id), 99);
            assert!(crate::ProposerOrders::<Test>::get(1).contains(&id));
            assert_eq!(crate::OrdersPrunableAt::<Test>::iter().count(), 0);
            assert!(!mempool_events().iter().any(|e| matches!(
                e,
                crate::Event::EscrowReleased { .. }
                    | crate::Event::RewardReclaimed { .. }
                    | crate::Event::OrderClosed { .. }
            )));
            assert_noop!(
                QuantumComputeMempool::reclaim_order(RuntimeOrigin::signed(1), id),
                crate::Error::<Test>::RewardReserveMissing
            );
            assert_ok!(
                <Balances as frame_support::traits::Currency<AccountId>>::transfer(
                    &4,
                    &escrow,
                    1,
                    frame_support::traits::ExistenceRequirement::AllowDeath
                )
            );
            assert_ok!(QuantumComputeMempool::reclaim_order(
                RuntimeOrigin::signed(1),
                id
            ));
            assert_eq!(
                JobOrders::<Test>::get(id).unwrap().status,
                OrderStatus::Closed
            );
            assert!(!crate::ProposerOrders::<Test>::contains_key(1));
        });
    }

    /// `on_initialize` charges the auto-close (transfer, `ProposerOrders`
    /// mutate, pruning insert) on every finalised order. U1: the orders are
    /// unsolved, and `finalise_unsolved_orders` measures their whole path,
    /// auto-close and commitment push included, so it is the floor; the
    /// solved path's finalisation and solution pruning are not charged.
    #[test]
    fn on_initialize_charges_the_auto_close_per_finalised_order() {
        new_test_ext().execute_with(|| {
            let ids = propose_nine_orders_expiring_at_block_2();
            System::set_block_number(2);
            let charged = QuantumComputeMempool::on_initialize(2);
            assert_eq!(status_count(&ids, OrderStatus::Closed), 8);
            let floor = <<Test as crate::Config>::WeightInfo>::finalise_unsolved_orders(8);
            assert!(charged.all_gte(floor), "charged {charged:?} < {floor:?}");
        });
    }
}

/// W3-006 (design §B4 v2 item 3) -- lazy finalisation via `bucket_of`.
mod w3_006_lazy {
    use super::*;

    fn order(id: u64) -> crate::JobOrderOf<Test> {
        JobOrders::<Test>::get(id).unwrap()
    }

    /// The order's only queue key, wherever it is.
    fn queued_at(id: u64) -> Vec<u64> {
        OrdersExpiringAt::<Test>::iter_keys()
            .filter(|(_, order_id)| *order_id == id)
            .map(|(bucket, _)| bucket)
            .collect()
    }

    fn solver() {
        assert_ok!(QuantumComputeMempool::register_solver(
            RuntimeOrigin::signed(2),
            MinerType::Cpu
        ));
    }

    fn solve(id: u64) {
        assert_ok!(QuantumComputeMempool::submit_solution(
            RuntimeOrigin::signed(2),
            id,
            sample_solution()
        ));
    }

    /// `bucket_of` names the order's queue key in every scheduling case, and
    /// never depends on the current block.
    #[test]
    fn bucket_of_names_the_queue_key_in_every_case() {
        new_test_ext().execute_with(|| {
            // A zero block wait: below the runtimes' `MinBlockWait`, a lifecycle
            // edge the mock still exercises.
            MinBlockWait::set(0);
            solver();
            // (deadline, block_wait, solved at, expected bucket); proposed at 1.
            let cases = [
                // Unsolved: the hard deadline E = 1 + 5.
                (5, 3, None, 6),
                // Solved at 2, closes_at = 4 < hard 6: E = 4.
                (5, 2, Some(2), 4),
                // Solved at 2 with block_wait 0: E = 2, scheduled at 2 + 1.
                (5, 0, Some(2), 3),
                // Solved at 2, closes_at = min(6, 2 + 9) = hard: unmoved, E = 6.
                (5, 9, Some(2), 6),
            ];
            let mut ids = Vec::new();
            for (deadline, wait, _, _) in cases {
                ids.push(propose_single_best(1, deadline, wait));
            }
            System::set_block_number(2);
            for (&id, (_, _, solved_at, _)) in ids.iter().zip(cases) {
                if solved_at.is_some() {
                    solve(id);
                }
            }
            for later in [2, 50] {
                System::set_block_number(later);
                for (&id, (_, _, _, expected)) in ids.iter().zip(cases) {
                    assert_eq!(queued_at(id), vec![expected], "order {id}");
                    assert_eq!(QuantumComputeMempool::bucket_of(&order(id)), expected);
                }
            }
        });
    }

    /// `reclaim_order` on a due unsolved order the queue has not reached (no
    /// hooks run): finalised inline, auto-closed, refunded, `Ok`, key gone.
    #[test]
    fn lazy_reclaim_returns_ok_after_the_inline_auto_close() {
        new_test_ext().execute_with(|| {
            let id = propose_single_best(1, 1, 1);
            let after_posting = Balances::free_balance(1);
            let bucket = QuantumComputeMempool::bucket_of(&order(id));
            System::set_block_number(5);
            assert!(OrdersExpiringAt::<Test>::contains_key(bucket, id));
            assert_eq!(order(id).status, OrderStatus::Opened);

            assert_ok!(QuantumComputeMempool::reclaim_order(
                RuntimeOrigin::signed(1),
                id
            ));
            assert_eq!(order(id).status, OrderStatus::Closed);
            assert_eq!(Balances::free_balance(1), after_posting + 100);
            assert!(queued_at(id).is_empty());
            assert!(!crate::ProposerOrders::<Test>::contains_key(1));
            assert!(crate::OrdersPrunableAt::<Test>::contains_key(
                5 + OrderRetentionBlocks::get(),
                id
            ));
        });
    }

    /// `claim_reward` on a due solved order the queue has not reached:
    /// finalised inline to `Expired` (winner retained), then settled from
    /// there in the same call.
    #[test]
    fn lazy_claim_continues_from_expired() {
        new_test_ext().execute_with(|| {
            solver();
            let id = propose_single_best(1, 3, 1);
            System::set_block_number(2);
            solve(id);
            let bucket = QuantumComputeMempool::bucket_of(&order(id));
            assert_eq!(bucket, 3);
            System::set_block_number(9);
            assert!(OrdersExpiringAt::<Test>::contains_key(bucket, id));
            let before = Balances::free_balance(2);
            System::reset_events();

            assert_ok!(QuantumComputeMempool::claim_reward(
                RuntimeOrigin::signed(4),
                id
            ));
            assert_eq!(order(id).status, OrderStatus::Closed);
            assert_eq!(Balances::free_balance(2), before + 100);
            assert!(queued_at(id).is_empty());
            assert!(crate::OrderSolutions::<Test>::contains_key(id, 2));
            let events: Vec<_> = System::events()
                .into_iter()
                .filter_map(|record| match record.event {
                    RuntimeEvent::QuantumComputeMempool(event) => Some(event),
                    _ => None,
                })
                .collect();
            let expired = events
                .iter()
                .position(|e| matches!(e, QuantumComputeMempoolEvent::OrderExpired { .. }));
            let closed = events
                .iter()
                .position(|e| matches!(e, QuantumComputeMempoolEvent::OrderClosed { .. }));
            assert!(
                expired.unwrap() < closed.unwrap(),
                "finalised, then settled"
            );
        });
    }

    /// Wrong-kind lazy calls fail before finalising anything: the order stays
    /// `Opened` and queued.
    #[test]
    fn lazy_calls_of_the_wrong_kind_change_nothing() {
        new_test_ext().execute_with(|| {
            solver();
            let unsolved = propose_single_best(1, 1, 1);
            let solved = propose_single_best(1, 2, 1);
            System::set_block_number(2);
            solve(solved);
            System::set_block_number(9);
            assert_noop!(
                QuantumComputeMempool::claim_reward(RuntimeOrigin::signed(4), unsolved),
                crate::Error::<Test>::NoSolutionsAccepted
            );
            assert_noop!(
                QuantumComputeMempool::reclaim_order(RuntimeOrigin::signed(1), solved),
                crate::Error::<Test>::NoSolutionsAccepted
            );
            assert_noop!(
                QuantumComputeMempool::reclaim_order(RuntimeOrigin::signed(4), unsolved),
                crate::Error::<Test>::NotProposer
            );
            for id in [unsolved, solved] {
                assert_eq!(order(id).status, OrderStatus::Opened);
                assert_eq!(queued_at(id).len(), 1);
            }
        });
    }
}

/// W3-001 (design §B5 v2 item 8; rework C3) -- the minimum block wait,
/// which is also the minimum deadline.
mod w3_001_min_block_wait {
    use super::*;

    fn propose_with_wait(block_wait: u64) -> frame_support::dispatch::DispatchResult {
        let spec_id = match JobSpecs::<Test>::iter_keys().next() {
            Some(spec_id) => spec_id,
            None => register_spec(),
        };
        QuantumComputeMempool::propose_job(
            RuntimeOrigin::signed(1),
            spec_id,
            sample_params(),
            100,
            JobMode::Open,
            RewardResolution::SingleBest,
            10,
            block_wait,
            ResultDelivery::OnChainOnly,
        )
    }

    fn propose_with_deadline(
        deadline: u64,
        block_wait: u64,
    ) -> frame_support::dispatch::DispatchResult {
        let spec_id = match JobSpecs::<Test>::iter_keys().next() {
            Some(spec_id) => spec_id,
            None => register_spec(),
        };
        QuantumComputeMempool::propose_job(
            RuntimeOrigin::signed(1),
            spec_id,
            sample_params(),
            100,
            JobMode::Open,
            RewardResolution::SingleBest,
            deadline,
            block_wait,
            ResultDelivery::OnChainOnly,
        )
    }

    /// At the runtimes' minimum of 4 (C3), a block wait of 0 to 3 is refused
    /// and 4 is admitted.
    #[test]
    fn block_wait_below_the_minimum_is_refused() {
        new_test_ext().execute_with(|| {
            MinBlockWait::set(4);
            register_spec();
            for short in 0..4 {
                assert_noop!(
                    propose_with_wait(short),
                    crate::Error::<Test>::BlockWaitTooShort
                );
            }
            assert_ok!(propose_with_wait(4));
            assert_eq!(JobOrders::<Test>::get(0).unwrap().timing.block_wait, 4);
        });
    }

    /// C3: a deadline below `MinBlockWait` (4) is refused with
    /// `DeadlineTooShort`, as 0 is (W3-006); 4 is admitted.
    #[test]
    fn deadline_below_the_minimum_block_wait_is_refused() {
        new_test_ext().execute_with(|| {
            MinBlockWait::set(4);
            register_spec();
            for short in 0..4 {
                assert_noop!(
                    propose_with_deadline(short, 4),
                    crate::Error::<Test>::DeadlineTooShort
                );
            }
            assert_ok!(propose_with_deadline(4, 4));
            assert_eq!(JobOrders::<Test>::get(0).unwrap().timing.deadline_blocks, 4);
        });
    }

    /// C3: an order at the shortest deadline and wait (4) lets a commitment
    /// made in its creation block be revealed in each of the following three
    /// blocks; in the fourth the order has expired.
    #[test]
    fn a_creation_block_commitment_can_be_revealed_in_each_of_the_next_three_blocks() {
        for reveal_at in 2..=5u64 {
            new_test_ext().execute_with(|| {
                MinBlockWait::set(4);
                assert_ok!(QuantumComputeMempool::register_solver(
                    RuntimeOrigin::signed(2),
                    MinerType::Cpu
                ));
                assert_ok!(propose_with_deadline(4, 4));
                let salt = [3u8; 32];
                let solutions = sample_solution();
                let hash =
                    QuantumComputeMempool::answer_commitment(0, &2, &solutions, &None, &salt);
                assert_ok!(QuantumComputeMempool::commit_answer(
                    RuntimeOrigin::signed(2),
                    0,
                    hash
                ));
                System::set_block_number(reveal_at);
                let revealed = QuantumComputeMempool::reveal_solution(
                    RuntimeOrigin::signed(2),
                    0,
                    solutions,
                    None,
                    salt,
                )
                .map_err(|e| e.error);
                if reveal_at <= 4 {
                    assert_ok!(revealed);
                } else {
                    assert_eq!(revealed, Err(crate::Error::<Test>::OrderNotOpen.into()));
                }
            });
        }
    }

    #[test]
    #[should_panic(expected = "MinBlockWait must be at least 1")]
    fn integrity_test_requires_a_positive_min_block_wait() {
        new_test_ext().execute_with(|| {
            MinBlockWait::set(0);
            <QuantumComputeMempool as Hooks<u64>>::integrity_test();
        });
    }

    #[test]
    #[should_panic(expected = "MinBlockWait must not exceed MaxDeadlineBlocks")]
    fn integrity_test_requires_min_block_wait_within_the_deadline_bound() {
        new_test_ext().execute_with(|| {
            // The mock's MaxDeadlineBlocks is 100.
            MinBlockWait::set(101);
            <QuantumComputeMempool as Hooks<u64>>::integrity_test();
        });
    }

    #[test]
    #[should_panic(expected = "MinBlockWait must not exceed MaxBlockWait")]
    fn integrity_test_requires_min_block_wait_at_most_max() {
        new_test_ext().execute_with(|| {
            // The mock's MaxBlockWait is 20.
            MinBlockWait::set(21);
            <QuantumComputeMempool as Hooks<u64>>::integrity_test();
        });
    }

    #[test]
    fn integrity_test_accepts_min_block_wait_equal_to_max() {
        new_test_ext().execute_with(|| {
            MinBlockWait::set(20);
            <QuantumComputeMempool as Hooks<u64>>::integrity_test();
        });
    }
}

/// W3-001 B5b (design §B5 v2, N2) -- the ordering key.
mod w3_001_ordering_key {
    use super::*;

    fn propose(resolution: RewardResolution) -> u64 {
        let spec_id = register_spec();
        let order_id = NextOrderId::<Test>::get();
        assert_ok!(QuantumComputeMempool::propose_job(
            RuntimeOrigin::signed(1),
            spec_id,
            chain_params(4),
            100,
            JobMode::Open,
            resolution,
            10,
            5,
            ResultDelivery::OnChainOnly,
        ));
        order_id
    }

    fn submit(who: AccountId, order_id: u64, k: u32) {
        assert_ok!(QuantumComputeMempool::submit_solution(
            RuntimeOrigin::signed(who),
            order_id,
            chain_row(4, k)
        ));
    }

    fn register(who: AccountId) {
        assert_ok!(QuantumComputeMempool::register_solver(
            RuntimeOrigin::signed(who),
            MinerType::Cpu
        ));
    }

    /// The architect's tie-break (R8 note on the B5 cut): A submits at +1000
    /// ("7"), B at -1000 ("5"), then A improves to -1000 with a different
    /// answer. Whoever first reached an energy ranks ahead: B, under every
    /// resolution. (This is today's order too: an improved entry was already
    /// behind every entry at its new energy; the key makes it explicit.)
    #[test]
    fn an_improved_resubmission_ranks_after_an_earlier_equal_energy() {
        for resolution in [
            RewardResolution::SingleBest,
            RewardResolution::TopNEqual { n: 2 },
            RewardResolution::TopNWeighted { n: 2 },
        ] {
            new_test_ext().execute_with(|| {
                register(2);
                register(3);
                let id = propose(resolution);
                let (a, b) = (2, 3);
                submit(a, id, 1);
                submit(b, id, 4);
                submit(a, id, 6);
                let energy = |who| {
                    OrderSolutions::<Test>::get(id, who)
                        .unwrap()
                        .best_energy_milli
                };
                assert_eq!((energy(a), energy(b)), (-1_000, -1_000));
                match resolution {
                    RewardResolution::SingleBest => {
                        assert_eq!(OrderFrontRunner::<Test>::get(id).unwrap().solver, b);
                    }
                    _ => {
                        let order: Vec<_> = crate::OrderTopSolvers::<Test>::get(id)
                            .iter()
                            .map(|entry| entry.solver)
                            .collect();
                        assert_eq!(order, vec![b, a], "{resolution:?}");
                    }
                }
            });
        }
    }

    /// M1 (R8 on B5b): SingleBest compares the whole key. A candidate at the
    /// front runner's energy with an EARLIER `effective_at` but a LATER `seq`
    /// replaces it; a later `effective_at` does not. (Crafted keys: until B5d
    /// a submission's `effective_at` is its arrival block.)
    #[test]
    fn single_best_replaces_on_an_earlier_effective_time_at_equal_energy() {
        new_test_ext().execute_with(|| {
            let id = 7;
            let front = |solver: u128, effective_at: u64, seq: u32| crate::types::FrontRunner {
                solver,
                energy_milli: -1_000,
                effective_at,
                seq,
            };
            OrderFrontRunner::<Test>::insert(id, front(2, 10, 0));
            let answer = sp_core::H256::repeat_byte(9);
            let single = RewardResolution::SingleBest;
            assert_ok!(QuantumComputeMempool::update_ranking(
                id, &single, &3, -1_000, answer, 12, 5
            ));
            assert_eq!(OrderFrontRunner::<Test>::get(id).unwrap(), front(2, 10, 0));
            assert_ok!(QuantumComputeMempool::update_ranking(
                id, &single, &3, -1_000, answer, 3, 5
            ));
            assert_eq!(OrderFrontRunner::<Test>::get(id).unwrap(), front(3, 3, 5));
        });
    }

    /// Each accepted submission takes the order's next `seq` and, uncommitted,
    /// its arrival block as `effective_at`; the solution, the answer index and
    /// the ranking all carry them, and the counter is cleared with the
    /// solutions at finalisation.
    #[test]
    fn submissions_carry_effective_at_and_seq_and_the_counter_is_cleared() {
        new_test_ext().execute_with(|| {
            register(2);
            register(3);
            let id = propose(RewardResolution::TopNEqual { n: 2 });
            submit(2, id, 1);
            run_to_block(2);
            submit(3, id, 4);
            submit(2, id, 6);
            assert_eq!(crate::NextSubmissionSeq::<Test>::get(id), 3);
            for (who, k_seq, at) in [(3u128, 1u32, 2u64), (2, 2, 2)] {
                let solution = OrderSolutions::<Test>::get(id, who).unwrap();
                assert_eq!((solution.seq, solution.effective_at), (k_seq, at), "{who}");
                let owner = crate::OrderAnswers::<Test>::get(id, solution.answer).unwrap();
                assert_eq!(
                    (
                        owner.solver,
                        owner.best_energy_milli,
                        owner.effective_at,
                        owner.seq
                    ),
                    (who, solution.best_energy_milli, at, k_seq)
                );
                let ranked = crate::OrderTopSolvers::<Test>::get(id)
                    .into_iter()
                    .find(|entry| entry.solver == who)
                    .unwrap();
                assert_eq!((ranked.effective_at, ranked.seq), (at, k_seq));
            }
            run_to_block(20);
            assert_eq!(
                JobOrders::<Test>::get(id).unwrap().status,
                OrderStatus::Expired
            );
            assert!(!crate::NextSubmissionSeq::<Test>::contains_key(id));
        });
    }
}

/// W3-001 B5b2 -- storage version 6 for B5b's layout change, and the upgrade
/// guard that leaves a chain with orders untouched.
mod w3_001_storage_version {
    use super::*;
    use frame_support::traits::{GetStorageVersion, StorageVersion};

    #[test]
    fn the_storage_version_is_6() {
        assert_eq!(
            QuantumComputeMempool::in_code_storage_version(),
            StorageVersion::new(6)
        );
    }

    /// Its solutions, rankings and answer index would no longer decode, so a
    /// v5 chain with an order is not moved (a warning is logged).
    #[test]
    fn a_v5_chain_with_an_order_stays_at_5() {
        new_test_ext().execute_with(|| {
            propose_single_best(1, 1, 1);
            StorageVersion::new(5).put::<QuantumComputeMempool>();
            <QuantumComputeMempool as Hooks<u64>>::on_runtime_upgrade();
            assert_eq!(
                QuantumComputeMempool::on_chain_storage_version(),
                StorageVersion::new(5)
            );
        });
    }

    /// Under try-runtime the upgrade fails closed on such a chain.
    #[cfg(feature = "try-runtime")]
    #[test]
    fn pre_upgrade_refuses_a_v5_chain_with_orders() {
        new_test_ext().execute_with(|| {
            StorageVersion::new(5).put::<QuantumComputeMempool>();
            assert!(<QuantumComputeMempool as Hooks<u64>>::pre_upgrade().is_ok());
            propose_single_best(1, 1, 1);
            assert!(<QuantumComputeMempool as Hooks<u64>>::pre_upgrade().is_err());
            StorageVersion::new(6).put::<QuantumComputeMempool>();
            assert!(<QuantumComputeMempool as Hooks<u64>>::pre_upgrade().is_ok());
        });
    }

    #[test]
    fn an_order_free_v5_chain_moves_to_6() {
        new_test_ext().execute_with(|| {
            StorageVersion::new(5).put::<QuantumComputeMempool>();
            <QuantumComputeMempool as Hooks<u64>>::on_runtime_upgrade();
            assert_eq!(
                QuantumComputeMempool::on_chain_storage_version(),
                StorageVersion::new(6)
            );
        });
    }
}

/// W3-001 B5c and the W3-001 rework -- answer commitments (fee-only, no
/// per-order cap), and the cleanup queue that deletes those still
/// outstanding after finalisation in `on_idle`.
mod w3_001_commitments {
    use super::*;
    use crate::AnswerCommitments;
    use frame_support::traits::Currency;
    use sp_core::H256;

    fn rates() {
        OrderDepositPerItem::set(10);
        OrderDepositPerByte::set(1);
    }

    fn register(who: AccountId) {
        assert_ok!(QuantumComputeMempool::register_solver(
            RuntimeOrigin::signed(who),
            MinerType::Cpu
        ));
    }

    fn commit(who: AccountId, id: u64, byte: u8) -> frame_support::dispatch::DispatchResult {
        QuantumComputeMempool::commit_answer(
            RuntimeOrigin::signed(who),
            id,
            H256::repeat_byte(byte),
        )
    }

    fn commitments(id: u64) -> usize {
        AnswerCommitments::<Test>::iter_prefix(id).count()
    }

    fn assert_no_commitments(id: u64) {
        assert_eq!(commitments(id), 0);
    }

    /// A commitment is stored with its block and costs nothing beyond the
    /// call's fee (none in the mock): the committer's free and reserved
    /// balances and total issuance do not move.
    #[test]
    fn a_commitment_costs_only_its_fee() {
        new_test_ext().execute_with(|| {
            rates();
            register(2);
            let id = propose_single_best(1, 10, 5);
            let balances = (Balances::free_balance(2), Balances::reserved_balance(2));
            let issuance = Balances::total_issuance();
            assert_ok!(commit(2, id, 7));
            let entry = AnswerCommitments::<Test>::get(id, 2).unwrap();
            assert_eq!(
                (entry.commitment, entry.commit_block),
                (H256::repeat_byte(7), 1)
            );
            assert_eq!(
                (Balances::free_balance(2), Balances::reserved_balance(2)),
                balances
            );
            assert_eq!(Balances::total_issuance(), issuance);
            assert_eq!(commitments(id), 1);
            System::assert_last_event(
                crate::Event::AnswerCommitted {
                    order_id: id,
                    solver: 2,
                    commitment: H256::repeat_byte(7),
                    commit_block: 1,
                }
                .into(),
            );
        });
    }

    /// A second commitment replaces the first in place: a new hash and
    /// block, still one entry, and still nothing reserved.
    #[test]
    fn recommitting_replaces_in_place() {
        new_test_ext().execute_with(|| {
            rates();
            register(2);
            let id = propose_single_best(1, 10, 5);
            assert_ok!(commit(2, id, 7));
            let reserved = Balances::reserved_balance(2);
            System::set_block_number(3);
            assert_ok!(commit(2, id, 8));
            let entry = AnswerCommitments::<Test>::get(id, 2).unwrap();
            assert_eq!(
                (entry.commitment, entry.commit_block),
                (H256::repeat_byte(8), 3)
            );
            assert_eq!(Balances::reserved_balance(2), reserved);
            assert_eq!(commitments(id), 1);
        });
    }

    /// Each refusal changes nothing. A solver with almost no free balance
    /// can still commit: there is nothing to reserve.
    #[test]
    fn refused_commitments_change_nothing() {
        new_test_ext().execute_with(|| {
            rates();
            register(2);
            register(3);
            let id = propose_single_best(1, 10, 5);
            assert_noop!(commit(4, id, 1), crate::Error::<Test>::SolverNotRegistered);
            assert_noop!(commit(2, 99, 1), crate::Error::<Test>::OrderNotFound);
            Balances::make_free_balance_be(&3, 1);
            assert_ok!(commit(3, id, 1));
            // Not eligible: a bid order that names only solver 2.
            let spec_id = JobSpecs::<Test>::iter_keys().next().unwrap();
            let bid = NextOrderId::<Test>::get();
            assert_ok!(QuantumComputeMempool::propose_job(
                RuntimeOrigin::signed(1),
                spec_id,
                sample_params(),
                100,
                JobMode::Bid {
                    miners: Some(bounded(vec![2])),
                    miner_types: None,
                },
                RewardResolution::SingleBest,
                10,
                5,
                ResultDelivery::OnChainOnly,
            ));
            Balances::make_free_balance_be(&3, 1_000_000);
            assert_noop!(commit(3, bid, 1), crate::Error::<Test>::NotEligibleSolver);
            // Expired: no commitment after the order's deadline.
            System::set_block_number(20);
            assert_noop!(commit(2, bid, 1), crate::Error::<Test>::OrderNotOpen);
        });
    }

    /// There is no per-order cap (W3-001 rework): 200 solvers, far more than
    /// the old cap of 64, all commit to one order and are all accepted.
    #[test]
    fn two_hundred_solvers_commit_to_one_order() {
        new_test_ext().execute_with(|| {
            rates();
            let id = propose_single_best(1, 10, 5);
            for who in 100..300 {
                Balances::make_free_balance_be(&who, 1_000_000);
                register(who);
                assert_ok!(commit(who, id, (who % 251) as u8));
            }
            assert_eq!(commitments(id), 200);
        });
    }

    /// Unrevealed commitments outlive the order's finalisation, on the
    /// queue's path, solved or not: they are queued, and `on_idle` deletes
    /// them later. Nothing is burned or refunded at either step: total
    /// issuance and the committers' balances do not move, and the proposer
    /// gets only its unsolved refund.
    #[test]
    fn outstanding_commitments_are_queued_at_finalisation_then_deleted() {
        for solved in [false, true] {
            let mut ext = new_test_ext();
            let (id, held_before, issuance) = ext.execute_with(|| {
                rates();
                for who in [2, 3, 4] {
                    register(who);
                }
                let id = propose_single_best(1, 2, 2);
                if solved {
                    assert_ok!(QuantumComputeMempool::submit_solution(
                        RuntimeOrigin::signed(2),
                        id,
                        sample_solution()
                    ));
                }
                assert_ok!(commit(3, id, 3));
                assert_ok!(commit(4, id, 4));
                let held = |who| (Balances::free_balance(who), Balances::reserved_balance(who));
                let (h3, h4, free1) = (held(3), held(4), Balances::free_balance(1));
                let issuance = Balances::total_issuance();
                run_to_block(3);
                assert_ne!(
                    JobOrders::<Test>::get(id).unwrap().status,
                    OrderStatus::Opened
                );
                assert_eq!((held(3), held(4)), (h3, h4), "solved {solved}");
                assert_eq!(Balances::total_issuance(), issuance);
                let refund = if solved { 0 } else { 100 };
                assert_eq!(Balances::free_balance(1), free1 + refund);
                assert_eq!(commitments(id), 2);
                assert_eq!(
                    crate::CommitmentCleanupQueue::<Test>::get(0).map(|(id, _)| id),
                    Some(id)
                );
                (id, (h3, h4), issuance)
            });
            ext.commit_all().unwrap();
            ext.execute_with(|| {
                QuantumComputeMempool::on_idle(4, frame_support::weights::Weight::MAX);
                assert_no_commitments(id);
                let held = |who| (Balances::free_balance(who), Balances::reserved_balance(who));
                assert_eq!((held(3), held(4)), held_before);
                assert_eq!(Balances::total_issuance(), issuance);
            });
        }
    }

    /// The lazy settlement (B4c) finalises inline, and queues too.
    #[test]
    fn lazy_settlement_queues_too() {
        new_test_ext().execute_with(|| {
            rates();
            register(3);
            let id = propose_single_best(1, 1, 1);
            assert_ok!(commit(3, id, 3));
            let issuance = Balances::total_issuance();
            System::set_block_number(5);
            assert_ok!(QuantumComputeMempool::reclaim_order(
                RuntimeOrigin::signed(1),
                id
            ));
            assert_eq!(Balances::total_issuance(), issuance);
            assert_eq!(commitments(id), 1);
            assert_eq!(
                crate::CommitmentCleanupQueue::<Test>::get(0).map(|(id, _)| id),
                Some(id)
            );
        });
    }

    use crate::weights::WeightInfo as _;
    use crate::{CommitmentCleanupCounter, CommitmentCleanupQueue};
    use frame_support::weights::{constants::RocksDbWeight, Weight};

    /// One cleanup pass over `n` entries, as `on_idle` charges it.
    fn pass(n: u32) -> Weight {
        <Test as crate::Config>::WeightInfo::cleanup_commitments(n)
    }

    /// What `on_idle` must be given to delete `k` entries of one order: twice
    /// (it takes half of `remaining`) the counter read plus a pass over `k`
    /// and the pass's read past its limit.
    fn budget(k: u32) -> Weight {
        RocksDbWeight::get()
            .reads(2)
            .saturating_add(pass(k))
            .saturating_mul(2)
    }

    /// Run `on_idle` with `remaining` in the next block: an order is never
    /// drained in the block it was queued in.
    fn idle(remaining: Weight) -> Weight {
        let now = System::block_number() + 1;
        System::set_block_number(now);
        QuantumComputeMempool::on_idle(now, remaining)
    }

    fn counter() -> (u64, u64) {
        let c = CommitmentCleanupCounter::<Test>::get();
        (c.insert, c.delete)
    }

    fn queued() -> Vec<(u64, u64)> {
        let mut q: Vec<_> = CommitmentCleanupQueue::<Test>::iter()
            .map(|(key, (order_id, _))| (key, order_id))
            .collect();
        q.sort();
        q
    }

    /// Commit `who` (registered and funded here) to `id`.
    fn committer(who: AccountId, id: u64) {
        Balances::make_free_balance_be(&who, 1_000_000);
        register(who);
        assert_ok!(commit(who, id, (who % 251) as u8));
    }

    /// An order solved by 2, with `n` other committers, run to its expiry:
    /// finalised, never claimed. Returns its id.
    fn expired_solved_order_with(n: u64) -> u64 {
        rates();
        register(2);
        let id = propose_single_best(1, 2, 2);
        assert_ok!(QuantumComputeMempool::submit_solution(
            RuntimeOrigin::signed(2),
            id,
            sample_solution()
        ));
        for who in 100..100 + u128::from(n) {
            committer(who, id);
        }
        run_to_block(3);
        assert_eq!(
            JobOrders::<Test>::get(id).unwrap().status,
            OrderStatus::Expired
        );
        id
    }

    /// A solved order that is never claimed is queued at expiry and emptied
    /// by `on_idle`: the order stays `Expired`, its commitments go, and the
    /// queue's counters advance past it.
    #[test]
    fn a_never_claimed_order_is_queued_at_expiry_and_emptied_on_idle() {
        let mut ext = new_test_ext();
        let id = ext.execute_with(|| {
            let id = expired_solved_order_with(3);
            assert_eq!(queued(), vec![(0, id)]);
            assert_eq!(counter(), (1, 0));
            assert_eq!(commitments(id), 3);
            id
        });
        ext.commit_all().unwrap();
        ext.execute_with(|| {
            let used = idle(Weight::MAX);
            assert!(used.all_lte(budget(3)));
            assert_eq!(commitments(id), 0);
            assert!(queued().is_empty());
            assert_eq!(counter(), (1, 1));
            assert_eq!(
                JobOrders::<Test>::get(id).unwrap().status,
                OrderStatus::Expired
            );
        });
    }

    /// The auto-close path (an unsolved order finalised by the expiry queue)
    /// and both lazy paths (`reclaim_order`, `claim_reward` on a due order)
    /// queue too, and an order with no commitment is not queued.
    #[test]
    fn every_finalisation_path_queues_and_an_order_without_commitments_does_not() {
        new_test_ext().execute_with(|| {
            rates();
            register(2);
            // No commitment: not queued.
            let bare = propose_single_best(1, 2, 2);
            // Auto-close via the expiry queue.
            let auto = propose_single_best(1, 2, 2);
            committer(100, auto);
            run_to_block(3);
            assert_eq!(
                JobOrders::<Test>::get(auto).unwrap().status,
                OrderStatus::Closed
            );
            assert_eq!(
                JobOrders::<Test>::get(bare).unwrap().status,
                OrderStatus::Closed
            );
            assert_eq!(queued(), vec![(0, auto)]);
            // Lazy reclaim of a due unsolved order.
            let lazy = propose_single_best(1, 1, 1);
            committer(101, lazy);
            System::set_block_number(5);
            assert_ok!(QuantumComputeMempool::reclaim_order(
                RuntimeOrigin::signed(1),
                lazy
            ));
            // Lazy claim of a due solved order.
            let claimed = propose_single_best(1, 1, 1);
            assert_ok!(QuantumComputeMempool::submit_solution(
                RuntimeOrigin::signed(2),
                claimed,
                sample_solution()
            ));
            committer(102, claimed);
            System::set_block_number(7);
            assert_ok!(QuantumComputeMempool::claim_reward(
                RuntimeOrigin::signed(9),
                claimed
            ));
            assert_eq!(queued(), vec![(0, auto), (1, lazy), (2, claimed)]);
            assert_eq!(counter(), (3, 0));
        });
    }

    /// With weight for k < n entries `on_idle` deletes exactly k, uses no more
    /// than it was given, keeps the order at the head, and finishes it on a
    /// later block.
    #[test]
    fn a_short_budget_deletes_exactly_what_it_affords_and_resumes() {
        let mut ext = new_test_ext();
        let id = ext.execute_with(|| expired_solved_order_with(5));
        ext.commit_all().unwrap();
        ext.execute_with(|| {
            let used = idle(budget(2));
            assert!(used.all_lte(budget(2)));
            assert_eq!(commitments(id), 3);
            assert_eq!(queued(), vec![(0, id)]);
            assert_eq!(counter(), (1, 0));
        });
        ext.commit_all().unwrap();
        ext.execute_with(|| {
            System::set_block_number(4);
            idle(Weight::MAX);
            assert_eq!(commitments(id), 0);
            assert!(queued().is_empty());
            assert_eq!(counter(), (1, 1));
        });
    }

    /// An order is left alone in the block it was queued in (its keys may
    /// still be in the overlay, where `clear_prefix` does not count them),
    /// and drained in the next.
    #[test]
    fn an_order_is_not_drained_in_the_block_it_was_queued_in() {
        let mut ext = new_test_ext();
        let id = ext.execute_with(|| expired_solved_order_with(2));
        ext.commit_all().unwrap();
        ext.execute_with(|| {
            assert_eq!(System::block_number(), 3);
            QuantumComputeMempool::on_idle(3, Weight::MAX);
            assert_eq!(commitments(id), 2);
            assert_eq!(CommitmentCleanupQueue::<Test>::get(0), Some((id, 3)));
            idle(Weight::MAX);
            assert_eq!(commitments(id), 0);
            assert!(queued().is_empty());
        });
    }

    /// The mempool takes at most half of `remaining`, leaving the rest to
    /// other pallets' `on_idle`, even with a backlog it could spend it all on.
    #[test]
    fn on_idle_uses_at_most_half_of_remaining() {
        let mut ext = new_test_ext();
        let id = ext.execute_with(|| expired_solved_order_with(40));
        ext.commit_all().unwrap();
        ext.execute_with(|| {
            let remaining = budget(10);
            let used = idle(remaining);
            assert!(used.any_gt(Weight::zero()));
            assert!(used.all_lte(Weight::from_parts(
                remaining.ref_time() / 2,
                remaining.proof_size() / 2
            )));
            assert_eq!(commitments(id), 30);
        });
    }

    /// An order with exactly as many entries as the pass's limit: whether
    /// `clear_prefix` then reports more remaining or not, every entry goes,
    /// and the order leaves the queue by the next block at the latest.
    #[test]
    fn an_order_with_exactly_limit_entries_is_gone_by_the_next_block() {
        let mut ext = new_test_ext();
        let id = ext.execute_with(|| expired_solved_order_with(3));
        ext.commit_all().unwrap();
        ext.execute_with(|| {
            MaxCommitmentCleanupPerBlock::set(3);
            idle(Weight::MAX);
            assert_eq!(commitments(id), 0);
        });
        ext.commit_all().unwrap();
        ext.execute_with(|| {
            idle(Weight::MAX);
            assert_eq!(commitments(id), 0);
            assert!(queued().is_empty());
            assert_eq!(counter(), (1, 1));
        });
    }

    /// `MaxCommitmentCleanupPerBlock` bounds a block's deletions whatever the
    /// weight: with a cap of 3, five queued entries across two orders take
    /// two blocks, and the order cut by the cap stays at the head.
    #[test]
    fn the_per_block_cap_bounds_deletions_across_orders() {
        let mut ext = new_test_ext();
        let (first, second) = ext.execute_with(|| {
            rates();
            let first = propose_single_best(1, 2, 2);
            committer(100, first);
            committer(101, first);
            // Expires a block later, so it is queued second.
            let second = propose_single_best(1, 3, 3);
            committer(102, second);
            committer(103, second);
            committer(104, second);
            run_to_block(4);
            assert_eq!(queued(), vec![(0, first), (1, second)]);
            (first, second)
        });
        ext.commit_all().unwrap();
        ext.execute_with(|| {
            MaxCommitmentCleanupPerBlock::set(3);
            idle(Weight::MAX);
            assert_eq!((commitments(first), commitments(second)), (0, 2));
            assert_eq!(queued(), vec![(1, second)]);
            assert_eq!(counter(), (2, 1));
        });
        ext.commit_all().unwrap();
        ext.execute_with(|| {
            System::set_block_number(5);
            idle(Weight::MAX);
            assert_eq!(commitments(second), 0);
            assert!(queued().is_empty());
            assert_eq!(counter(), (2, 2));
        });
    }

    /// Zero weight, or less than the counter read and a one-entry pass, is a
    /// no-op that returns zero.
    #[test]
    fn zero_or_short_weight_is_a_no_op() {
        let mut ext = new_test_ext();
        let id = ext.execute_with(|| expired_solved_order_with(2));
        ext.commit_all().unwrap();
        ext.execute_with(|| {
            let short = budget(1) - Weight::from_parts(1, 0);
            for remaining in [Weight::zero(), short, Weight::from_parts(u64::MAX, 0)] {
                assert_eq!(idle(remaining), Weight::zero());
                assert_eq!(commitments(id), 2);
                assert_eq!(counter(), (1, 0));
            }
        });
    }

    /// `on_idle` never returns more than `remaining`, at every budget from
    /// nothing to more than the whole queue needs.
    #[test]
    fn on_idle_never_returns_more_than_remaining() {
        for k in 0..8u32 {
            for slack in [0u64, 1, 999] {
                let mut ext = new_test_ext();
                ext.execute_with(|| {
                    expired_solved_order_with(3);
                    // A second queued order, so a large budget crosses orders.
                    let id = propose_single_best(1, 2, 2);
                    committer(200, id);
                    run_to_block(4);
                });
                ext.commit_all().unwrap();
                ext.execute_with(|| {
                    let remaining = budget(k).saturating_add(Weight::from_parts(slack, slack));
                    let used = idle(remaining);
                    assert!(used.all_lte(remaining), "k {k} slack {slack}: {used:?}");
                });
            }
        }
    }

    /// Several queued orders drain in FIFO order, one pass each, and the
    /// counters advance by one per emptied order.
    #[test]
    fn queued_orders_drain_in_fifo_order() {
        let mut ext = new_test_ext();
        let ids = ext.execute_with(|| {
            rates();
            let ids: Vec<u64> = (0..3)
                .map(|i| {
                    let id = propose_single_best(1, 2 + i, 2 + i);
                    committer(100 + u128::from(i), id);
                    committer(110 + u128::from(i), id);
                    id
                })
                .collect();
            run_to_block(5);
            assert_eq!(queued(), vec![(0, ids[0]), (1, ids[1]), (2, ids[2])]);
            ids
        });
        ext.commit_all().unwrap();
        ext.execute_with(|| {
            // Enough for the first order's two entries and one of the next.
            let remaining = budget(2).saturating_add(
                RocksDbWeight::get()
                    .reads(1)
                    .saturating_add(pass(1))
                    .saturating_mul(2),
            );
            idle(remaining);
            assert_eq!(commitments(ids[0]), 0);
            assert_eq!(commitments(ids[1]), 1);
            assert_eq!(commitments(ids[2]), 2);
            assert_eq!(queued(), vec![(1, ids[1]), (2, ids[2])]);
            assert_eq!(counter(), (3, 1));
        });
        ext.commit_all().unwrap();
        ext.execute_with(|| {
            System::set_block_number(6);
            idle(Weight::MAX);
            assert!(ids.iter().all(|id| commitments(*id) == 0));
            assert!(queued().is_empty());
            assert_eq!(counter(), (3, 3));
        });
    }

    /// A revealed commitment is already gone when the order is finalised, so
    /// cleanup deletes only the unrevealed ones; an order whose commitments
    /// were all revealed is not queued at all.
    #[test]
    fn cleanup_touches_only_unrevealed_commitments() {
        new_test_ext().execute_with(|| {
            rates();
            register(2);
            let id = propose_single_best(1, 10, 3);
            let salt = [9u8; 32];
            let solutions = sample_solution();
            let hash = QuantumComputeMempool::answer_commitment(id, &2, &solutions, &None, &salt);
            assert_ok!(QuantumComputeMempool::commit_answer(
                RuntimeOrigin::signed(2),
                id,
                hash
            ));
            committer(100, id);
            System::set_block_number(2);
            assert_ok!(QuantumComputeMempool::reveal_solution(
                RuntimeOrigin::signed(2),
                id,
                solutions,
                None,
                salt
            ));
            assert!(AnswerCommitments::<Test>::get(id, 2).is_none());
            run_to_block(6);
            assert_eq!(queued(), vec![(0, id)]);
            assert_eq!(commitments(id), 1);
            assert!(AnswerCommitments::<Test>::get(id, 100).is_some());
        });
    }

    /// The invariant that makes `clear_prefix`'s uncounted overlay keys safe:
    /// no commitment is accepted on an order in the block it is finalised
    /// in, whether the expiry queue or a lazy settlement finalised it.
    #[test]
    fn no_commitment_lands_in_the_finalisation_block() {
        new_test_ext().execute_with(|| {
            rates();
            register(2);
            register(3);
            // The expiry queue finalises at block 3.
            let id = propose_single_best(1, 2, 2);
            run_to_block(3);
            assert_ne!(
                JobOrders::<Test>::get(id).unwrap().status,
                OrderStatus::Opened
            );
            assert_noop!(commit(3, id, 1), crate::Error::<Test>::OrderNotOpen);
            // A lazy settlement finalises at block 6: refused before and
            // after it in that block.
            let lazy = propose_single_best(1, 1, 1);
            assert_ok!(QuantumComputeMempool::submit_solution(
                RuntimeOrigin::signed(2),
                lazy,
                sample_solution()
            ));
            System::set_block_number(6);
            assert_noop!(commit(3, lazy, 1), crate::Error::<Test>::OrderNotOpen);
            assert_ok!(QuantumComputeMempool::claim_reward(
                RuntimeOrigin::signed(9),
                lazy
            ));
            assert_noop!(commit(3, lazy, 1), crate::Error::<Test>::OrderNotOpen);
        });
    }

    /// The committer prepays its entry's deletion: `commit_answer`'s declared
    /// weight is the call plus one cleanup entry, and that entry costs
    /// something.
    #[test]
    fn commit_answer_prepays_one_deletion() {
        use crate::weights::{commit_answer_call_weight, commitment_cleanup_per_entry};
        use frame_support::dispatch::GetDispatchInfo;
        let per_entry = commitment_cleanup_per_entry::<Test>();
        assert!(per_entry.ref_time() > 0 && per_entry.proof_size() > 0);
        let declared = commit_answer_call_weight::<Test>();
        assert_eq!(
            declared,
            <Test as crate::Config>::WeightInfo::commit_answer() + per_entry
        );
        let call = crate::Call::<Test>::commit_answer {
            order_id: 0,
            commitment: H256::zero(),
        };
        assert_eq!(call.get_dispatch_info().call_weight, declared);
    }

    /// `on_idle` returns exactly what it did: the counter read; a head queued
    /// this block costs its read; a pass costs `cleanup_commitments(n)` and
    /// the read past its limit; an empty queue costs the counter read alone.
    #[test]
    fn on_idle_charges_exactly_its_reads_and_passes() {
        let db = RocksDbWeight::get();
        let mut ext = new_test_ext();
        let id = ext.execute_with(|| expired_solved_order_with(3));
        ext.commit_all().unwrap();
        ext.execute_with(|| {
            assert_eq!(
                QuantumComputeMempool::on_idle(3, Weight::MAX),
                db.reads(2),
                "queued this block"
            );
            assert_eq!(
                idle(Weight::MAX),
                db.reads(2).saturating_add(pass(3)),
                "one pass"
            );
            assert_eq!(commitments(id), 0);
            assert_eq!(idle(Weight::MAX), db.reads(1), "empty queue");
        });
    }

    /// A lazy settlement may queue the order: `claim_reward` and
    /// `reclaim_order` declare the push.
    #[test]
    fn lazy_finalisation_declares_the_cleanup_push() {
        use crate::weights::{commitment_cleanup_push_weight, lazy_finalisation_weight};
        let push = commitment_cleanup_push_weight::<Test>();
        assert!(push.ref_time() > 0);
        let floor = <Test as crate::Config>::WeightInfo::finalise_expired_orders(1)
            .saturating_add(RocksDbWeight::get().writes(1))
            .saturating_add(push);
        assert!(lazy_finalisation_weight::<Test>().all_gte(floor));
    }
}

/// W3-001 B5d (design §B5 v2 items 1, 3, 8; N3) -- revealing a commitment.
mod w3_001_reveal {
    use super::*;
    use crate::AnswerCommitments;
    use sp_core::H256;

    const SALT: [u8; 32] = [7; 32];

    fn register(who: AccountId) {
        assert_ok!(QuantumComputeMempool::register_solver(
            RuntimeOrigin::signed(who),
            MinerType::Cpu
        ));
    }

    fn propose(resolution: RewardResolution, block_wait: u64) -> u64 {
        let spec_id = match JobSpecs::<Test>::iter_keys().next() {
            Some(spec_id) => spec_id,
            None => register_spec(),
        };
        let id = NextOrderId::<Test>::get();
        assert_ok!(QuantumComputeMempool::propose_job(
            RuntimeOrigin::signed(1),
            spec_id,
            chain_params(4),
            100,
            JobMode::Open,
            resolution,
            20,
            block_wait,
            ResultDelivery::OnChainOnly,
        ));
        id
    }

    fn commit(who: AccountId, id: u64, k: u32) {
        let commitment =
            QuantumComputeMempool::answer_commitment(id, &who, &chain_row(4, k), &None, &SALT);
        assert_ok!(QuantumComputeMempool::commit_answer(
            RuntimeOrigin::signed(who),
            id,
            commitment
        ));
    }

    fn reveal(
        who: AccountId,
        id: u64,
        k: u32,
    ) -> frame_support::dispatch::DispatchResultWithPostInfo {
        QuantumComputeMempool::reveal_solution(
            RuntimeOrigin::signed(who),
            id,
            chain_row(4, k),
            None,
            SALT,
        )
    }

    /// The reveal consumes the commitment -- deleted --
    /// and the solution carries the commitment's block. No balance moves
    /// for the commitment at either step.
    #[test]
    fn a_reveal_consumes_the_commitment_and_carries_its_block() {
        new_test_ext().execute_with(|| {
            OrderDepositPerItem::set(10);
            OrderDepositPerByte::set(1);
            register(2);
            let id = propose(RewardResolution::SingleBest, 5);
            let reserved = Balances::reserved_balance(2);
            commit(2, id, 4);
            assert_eq!(Balances::reserved_balance(2), reserved);
            run_to_block(3);
            let held = (Balances::free_balance(2), Balances::reserved_balance(2));
            let issuance = Balances::total_issuance();
            assert_ok!(reveal(2, id, 4));
            assert!(AnswerCommitments::<Test>::get(id, 2).is_none());
            assert_eq!(Balances::reserved_balance(2), reserved);
            assert_eq!(
                (Balances::free_balance(2), Balances::reserved_balance(2)),
                held,
                "a reveal moves no balance"
            );
            assert_eq!(Balances::total_issuance(), issuance);
            let solution = OrderSolutions::<Test>::get(id, 2).unwrap();
            assert_eq!((solution.effective_at, solution.seq), (1, 0));
            let owner = crate::OrderAnswers::<Test>::get(id, solution.answer).unwrap();
            assert_eq!((owner.solver, owner.effective_at), (2, 1));
            assert_eq!(OrderFrontRunner::<Test>::get(id).unwrap().effective_at, 1);
        });
    }

    /// No commitment, the same block, and any mismatch -- solutions, payee or
    /// salt -- are refused, changing nothing.
    #[test]
    fn invalid_reveals_are_refused() {
        new_test_ext().execute_with(|| {
            register(2);
            let id = propose(RewardResolution::SingleBest, 5);
            assert_noop!(reveal(2, id, 4), crate::Error::<Test>::CommitmentNotFound);
            commit(2, id, 4);
            assert_noop!(reveal(2, id, 4), crate::Error::<Test>::RevealTooEarly);
            run_to_block(2);
            assert_noop!(reveal(2, id, 6), crate::Error::<Test>::CommitmentMismatch);
            assert_noop!(
                QuantumComputeMempool::reveal_solution(
                    RuntimeOrigin::signed(2),
                    id,
                    chain_row(4, 4),
                    None,
                    [8; 32]
                ),
                crate::Error::<Test>::CommitmentMismatch
            );
            assert_noop!(
                QuantumComputeMempool::reveal_solution(
                    RuntimeOrigin::signed(2),
                    id,
                    chain_row(4, 4),
                    Some(crate::types::WinnerPayee::V1 {
                        chain_id: 20033,
                        address: sp_core::H160::repeat_byte(1),
                    }),
                    SALT
                ),
                crate::Error::<Test>::CommitmentMismatch
            );
            assert_ok!(reveal(2, id, 4));
        });
    }

    /// A stored commitment is not standing eligibility (kimi's reminder): the
    /// reveal re-checks registration exactly as a plain submission does, so a
    /// solver that deregistered after committing cannot reveal, and the
    /// commitment stays.
    #[test]
    fn a_reveal_rechecks_registration() {
        new_test_ext().execute_with(|| {
            register(2);
            let id = propose(RewardResolution::SingleBest, 5);
            commit(2, id, 4);
            assert_ok!(QuantumComputeMempool::deregister_solver(
                RuntimeOrigin::signed(2)
            ));
            run_to_block(2);
            assert_noop!(
                reveal(2, id, 4).map_err(|e| e.error),
                crate::Error::<Test>::SolverNotRegistered
            );
            assert!(AnswerCommitments::<Test>::contains_key(id, 2));
        });
    }

    /// The preimage binds the solver and the order (B5d2). A watcher who
    /// front-runs Y's commit transaction with Y's own hash H, then replays Y's
    /// public preimage, gets `CommitmentMismatch`: the hash recomputed for the
    /// watcher differs from H. Y's own reveal still lands. And H cannot be
    /// replayed on another order.
    #[test]
    fn a_copied_commitment_cannot_be_revealed_by_another_solver() {
        new_test_ext().execute_with(|| {
            register(2);
            register(3);
            let id = propose(RewardResolution::SingleBest, 5);
            let other = propose(RewardResolution::SingleBest, 5);
            // Y (2) commits H; the watcher X (3) copies H, here on both orders.
            commit(2, id, 4);
            let h = crate::AnswerCommitments::<Test>::get(id, 2)
                .unwrap()
                .commitment;
            for order in [id, other] {
                assert_ok!(QuantumComputeMempool::commit_answer(
                    RuntimeOrigin::signed(3),
                    order,
                    h
                ));
            }
            run_to_block(2);
            // X replays Y's preimage: the same solutions, payee and salt.
            for order in [id, other] {
                assert_noop!(
                    reveal(3, order, 4).map_err(|e| e.error),
                    crate::Error::<Test>::CommitmentMismatch
                );
            }
            // Y's preimage does not open Y's own hash on another order either.
            commit(2, other, 6);
            assert_ne!(
                QuantumComputeMempool::answer_commitment(other, &2, &chain_row(4, 4), &None, &SALT),
                h
            );
            assert_ok!(reveal(2, id, 4));
            assert_eq!(OrderSolutions::<Test>::get(id, 2).unwrap().effective_at, 1);
        });
    }

    /// B5d3: a solver that plain-submitted an answer and also committed to it
    /// earlier can reveal it. Admission compares the full rank key, so the
    /// reveal at equal energy and an earlier `effective_at` replaces the
    /// solver's own entry -- not `SolutionNotImproved`, and not
    /// `DuplicateAnswer` against its own index entry -- under every
    /// resolution.
    #[test]
    fn a_reveal_replaces_the_solvers_own_later_plain_submission() {
        for resolution in [
            RewardResolution::SingleBest,
            RewardResolution::TopNEqual { n: 2 },
            RewardResolution::TopNWeighted { n: 2 },
        ] {
            new_test_ext().execute_with(|| {
                OrderDepositPerItem::set(10);
                register(2);
                let id = propose(resolution, 10);
                let reserved = Balances::reserved_balance(2);
                commit(2, id, 4);
                run_to_block(2);
                assert_ok!(QuantumComputeMempool::submit_solution(
                    RuntimeOrigin::signed(2),
                    id,
                    chain_row(4, 4)
                ));
                assert_eq!(OrderSolutions::<Test>::get(id, 2).unwrap().effective_at, 2);
                run_to_block(3);
                assert_ok!(reveal(2, id, 4));
                let solution = OrderSolutions::<Test>::get(id, 2).unwrap();
                assert_eq!(
                    (solution.effective_at, solution.seq),
                    (1, 1),
                    "{resolution:?}"
                );
                let owner = crate::OrderAnswers::<Test>::get(id, solution.answer).unwrap();
                assert_eq!((owner.solver, owner.effective_at, owner.seq), (2, 1, 1));
                assert_eq!(crate::OrderAnswers::<Test>::iter_prefix(id).count(), 1);
                match resolution {
                    RewardResolution::SingleBest => {
                        let front = OrderFrontRunner::<Test>::get(id).unwrap();
                        assert_eq!((front.solver, front.effective_at, front.seq), (2, 1, 1));
                    }
                    _ => {
                        let ranked = crate::OrderTopSolvers::<Test>::get(id);
                        assert_eq!(ranked.len(), 1);
                        assert_eq!(
                            (ranked[0].solver, ranked[0].effective_at, ranked[0].seq),
                            (2, 1, 1)
                        );
                    }
                }
                assert_eq!(JobOrders::<Test>::get(id).unwrap().solution_count, 1);
                assert!(AnswerCommitments::<Test>::get(id, 2).is_none());
                assert_eq!(Balances::reserved_balance(2), reserved);
                // A plain resubmission at equal energy is still refused.
                assert_noop!(
                    QuantumComputeMempool::submit_solution(
                        RuntimeOrigin::signed(2),
                        id,
                        chain_row(4, 4)
                    )
                    .map_err(|e| e.error),
                    crate::Error::<Test>::SolutionNotImproved
                );
            });
        }
    }

    /// B5d3: re-committing resets the commitment's block, so garbage
    /// committed early and replaced by a real commitment later does not lend
    /// the real answer the early time: an equal-energy plain answer that
    /// landed in between still ranks first.
    #[test]
    fn a_recommitment_carries_its_own_later_block() {
        new_test_ext().execute_with(|| {
            register(2);
            register(3);
            let id = propose(RewardResolution::TopNEqual { n: 2 }, 10);
            assert_ok!(QuantumComputeMempool::commit_answer(
                RuntimeOrigin::signed(2),
                id,
                H256::repeat_byte(9)
            ));
            run_to_block(2);
            assert_ok!(QuantumComputeMempool::submit_solution(
                RuntimeOrigin::signed(3),
                id,
                chain_row(4, 6)
            ));
            run_to_block(3);
            commit(2, id, 4);
            assert_eq!(
                AnswerCommitments::<Test>::get(id, 2).unwrap().commit_block,
                3
            );
            run_to_block(4);
            assert_ok!(reveal(2, id, 4));
            assert_eq!(OrderSolutions::<Test>::get(id, 2).unwrap().effective_at, 3);
            let order: Vec<_> = crate::OrderTopSolvers::<Test>::get(id)
                .iter()
                .map(|entry| entry.solver)
                .collect();
            assert_eq!(order, vec![3, 2]);
        });
    }

    /// N3: a reveal whose submission is refused (here a duplicate answer)
    /// rolls back entirely -- the commitment stays.
    #[test]
    fn a_failed_reveal_leaves_the_commitment() {
        new_test_ext().execute_with(|| {
            OrderDepositPerItem::set(10);
            register(2);
            register(3);
            let id = propose(RewardResolution::SingleBest, 5);
            commit(2, id, 4);
            let entry = AnswerCommitments::<Test>::get(id, 2).unwrap();
            let reserved = Balances::reserved_balance(2);
            assert_ok!(QuantumComputeMempool::submit_solution(
                RuntimeOrigin::signed(3),
                id,
                chain_row(4, 4)
            ));
            run_to_block(2);
            assert_noop!(
                reveal(2, id, 4).map_err(|e| e.error),
                crate::Error::<Test>::DuplicateAnswer
            );
            assert_eq!(AnswerCommitments::<Test>::get(id, 2), Some(entry));
            assert_eq!(Balances::reserved_balance(2), reserved);
        });
    }

    /// The point of committing: a reveal ranks at its commitment's block, so
    /// at equal energy it beats an uncommitted answer that landed first --
    /// under every resolution.
    #[test]
    fn a_revealed_answer_outranks_an_earlier_landed_equal_energy_one() {
        for resolution in [
            RewardResolution::SingleBest,
            RewardResolution::TopNEqual { n: 2 },
            RewardResolution::TopNWeighted { n: 2 },
        ] {
            new_test_ext().execute_with(|| {
                register(2);
                register(3);
                let id = propose(resolution, 10);
                commit(2, id, 4);
                run_to_block(2);
                assert_ok!(QuantumComputeMempool::submit_solution(
                    RuntimeOrigin::signed(3),
                    id,
                    chain_row(4, 6)
                ));
                run_to_block(3);
                assert_ok!(reveal(2, id, 4));
                let energy = |who| {
                    OrderSolutions::<Test>::get(id, who)
                        .unwrap()
                        .best_energy_milli
                };
                assert_eq!(energy(2), energy(3));
                match resolution {
                    RewardResolution::SingleBest => {
                        assert_eq!(OrderFrontRunner::<Test>::get(id).unwrap().solver, 2)
                    }
                    _ => {
                        let order: Vec<_> = crate::OrderTopSolvers::<Test>::get(id)
                            .iter()
                            .map(|entry| entry.solver)
                            .collect();
                        assert_eq!(order, vec![2, 3], "{resolution:?}");
                    }
                }
            });
        }
    }

    /// E4: why `MinBlockWait` is at least 2 (the runtimes use 4 since C3). A
    /// first solution at block M starts the
    /// block wait; an honest reveal that slips to M + 1 still lands with a
    /// wait of 2. With a wait of 1 the order is finalised at M + 1, before the
    /// reveal: the commitment is left for cleanup, and the stale reveal is
    /// refused because the order is no longer open. (Taking a copied
    /// answer's key is eviction, B5e.)
    #[test]
    fn a_reveal_one_block_behind_the_first_solution_needs_a_wait_of_two() {
        for (wait, lands) in [(2u64, true), (1, false)] {
            new_test_ext().execute_with(|| {
                register(2);
                register(3);
                let id = propose(RewardResolution::SingleBest, wait);
                commit(2, id, 4);
                run_to_block(5);
                assert_ok!(QuantumComputeMempool::submit_solution(
                    RuntimeOrigin::signed(3),
                    id,
                    chain_row(4, 6)
                ));
                run_to_block(6);
                if lands {
                    assert_ok!(reveal(2, id, 4));
                    assert_eq!(OrderSolutions::<Test>::get(id, 2).unwrap().effective_at, 1);
                } else {
                    assert_eq!(
                        JobOrders::<Test>::get(id).unwrap().status,
                        OrderStatus::Expired
                    );
                    assert!(AnswerCommitments::<Test>::get(id, 2).is_some(), "queued");
                    assert_noop!(
                        reveal(2, id, 4).map_err(|e| e.error),
                        crate::Error::<Test>::OrderNotOpen
                    );
                }
            });
        }
    }
}

/// W3-001 B5e (design §B5 v2 items 5-9, N1, N2) -- eviction by an earlier
/// commitment.
mod w3_001_eviction {
    use super::*;
    use crate::{AnswerCommitments, OrderAnswers, OrderPayees, OrderTopSolvers};
    use frame_support::traits::Currency;

    const SALT: [u8; 32] = [7; 32];
    // On `field_params`: GOOD and FLIP are global flips of each other, so one
    // answer, scored and stored as GOOD whichever is submitted (B5f); BEST,
    // MID and LOW are three other answers.
    const GOOD: [i8; 4] = [1, 1, 1, -1]; // -2000
    const FLIP: [i8; 4] = [-1, -1, -1, 1]; // 0 as given, -2000 as its twin GOOD
    const BEST: [i8; 4] = [1, 1, 1, 1]; // -5000
    const MID: [i8; 4] = [1, 1, -1, -1]; // -1000
    const LOW: [i8; 4] = [1, 1, -1, 1]; // 0, and 0 as its twin

    /// A ferromagnetic 4-chain with a field on every spin, so a global flip
    /// is the same answer at a different energy (E1).
    fn field_params() -> crate::IsingParamsOf<Test> {
        let mut params = chain_params(4);
        params.h_values = bounded(vec![-500; 4]);
        params
    }

    fn row(spins: &[i8]) -> crate::SolutionsOf<Test> {
        bounded(vec![bounded(spins.to_vec())])
    }

    fn register(who: AccountId) {
        if who > 4 {
            Balances::make_free_balance_be(&who, 1_000_000);
        }
        assert_ok!(QuantumComputeMempool::register_solver(
            RuntimeOrigin::signed(who),
            MinerType::Cpu
        ));
    }

    fn propose(params: crate::IsingParamsOf<Test>, resolution: RewardResolution, wait: u64) -> u64 {
        let spec_id = match JobSpecs::<Test>::iter_keys().next() {
            Some(spec_id) => spec_id,
            None => register_spec(),
        };
        let id = NextOrderId::<Test>::get();
        assert_ok!(QuantumComputeMempool::propose_job(
            RuntimeOrigin::signed(1),
            spec_id,
            params,
            100,
            JobMode::Open,
            resolution,
            20,
            wait,
            ResultDelivery::OnChainOnly,
        ));
        id
    }

    fn commit(who: AccountId, id: u64, solutions: &crate::SolutionsOf<Test>) {
        let commitment =
            QuantumComputeMempool::answer_commitment(id, &who, solutions, &None, &SALT);
        assert_ok!(QuantumComputeMempool::commit_answer(
            RuntimeOrigin::signed(who),
            id,
            commitment
        ));
    }

    fn reveal(
        who: AccountId,
        id: u64,
        solutions: &crate::SolutionsOf<Test>,
    ) -> Result<(), sp_runtime::DispatchError> {
        QuantumComputeMempool::reveal_solution(
            RuntimeOrigin::signed(who),
            id,
            solutions.clone(),
            None,
            SALT,
        )
        .map(|_| ())
        .map_err(|e| e.error)
    }

    fn submit(who: AccountId, id: u64, solutions: &crate::SolutionsOf<Test>) {
        assert_ok!(QuantumComputeMempool::submit_solution(
            RuntimeOrigin::signed(who),
            id,
            solutions.clone()
        ));
    }

    fn rows(nodes: u32, ks: &[u32]) -> crate::SolutionsOf<Test> {
        bounded(ks.iter().map(|&k| chain_row(nodes, k)[0].clone()).collect())
    }

    fn two_winners(params: crate::IsingParamsOf<Test>) -> u64 {
        for who in [2, 3, 4] {
            register(who);
        }
        propose(params, RewardResolution::TopNEqual { n: 2 }, 3)
    }

    // QUI-2812. On this chain 16 and 24 tie at -3000, 1 scores -1000.
    #[test]
    fn copying_a_tie_a_reordered_set_or_a_worse_row_cannot_split_the_reward() {
        for copy in [&[24][..], &[24, 16, 1], &[1]] {
            new_test_ext().execute_with(|| {
                let id = two_winners(chain_params(6));
                submit(2, id, &rows(6, &[16, 24, 1]));
                assert_noop!(
                    QuantumComputeMempool::submit_solution(
                        RuntimeOrigin::signed(3),
                        id,
                        rows(6, copy)
                    )
                    .map_err(|e| e.error),
                    crate::Error::<Test>::DuplicateAnswer
                );
                assert!(!OrderSolutions::<Test>::contains_key(id, 3));
                run_to_block(4);
                let before = Balances::free_balance(3);
                assert_ok!(QuantumComputeMempool::claim_reward(
                    RuntimeOrigin::signed(4),
                    id
                ));
                assert_eq!(Balances::free_balance(3), before);
            });
        }
    }

    #[test]
    fn overlapping_rows_are_dropped_before_ranking_but_a_near_copy_is_distinct() {
        new_test_ext().execute_with(|| {
            let id = two_winners(chain_params(6));
            submit(2, id, &rows(6, &[16, 1]));
            submit(3, id, &rows(6, &[16, 24]));
            assert_eq!(
                OrderSolutions::<Test>::get(id, 3).unwrap().solutions,
                rows(6, &[24])
            );
            submit(4, id, &rows(6, &[0, 1]));
            assert_eq!(
                OrderSolutions::<Test>::get(id, 4).unwrap().solutions,
                rows(6, &[0])
            );
            assert_eq!(ranking(id), vec![(4, -5000), (2, -3000)]);
        });
    }

    #[test]
    fn even_unselected_rows_stay_reserved_after_replacement() {
        new_test_ext().execute_with(|| {
            let mut params = chain_params(6);
            params.min_solutions = Some(1);
            let id = two_winners(params);
            submit(2, id, &rows(6, &[16, 1]));
            assert_eq!(
                OrderSolutions::<Test>::get(id, 2).unwrap().solutions.len(),
                1
            );
            assert_noop!(
                QuantumComputeMempool::submit_solution(RuntimeOrigin::signed(3), id, rows(6, &[1]))
                    .map_err(|e| e.error),
                crate::Error::<Test>::DuplicateAnswer
            );
            submit(2, id, &rows(6, &[0]));
            let owners = crate::OrderRowOwners::<Test>::get(id);
            assert_eq!(owners.len(), 3);
            assert_eq!(
                owners.values().filter(|(_, _, current)| *current).count(),
                1
            );
            assert_noop!(
                QuantumComputeMempool::submit_solution(RuntimeOrigin::signed(3), id, rows(6, &[1]))
                    .map_err(|e| e.error),
                crate::Error::<Test>::DuplicateAnswer
            );
        });
    }

    #[test]
    fn a_shared_row_does_not_count_toward_minimum_or_diversity() {
        for minimum in [true, false] {
            new_test_ext().execute_with(|| {
                let mut params = chain_params(6);
                let expected = if minimum {
                    params.min_solutions = Some(2);
                    crate::Error::<Test>::InsufficientSolutions
                } else {
                    params.min_diversity_milli = Some(1);
                    crate::Error::<Test>::InsufficientDiversity
                };
                let id = two_winners(params);
                submit(2, id, &rows(6, &[16, 1]));
                assert_noop!(
                    QuantumComputeMempool::submit_solution(
                        RuntimeOrigin::signed(3),
                        id,
                        rows(6, &[0, 1])
                    )
                    .map_err(|e| e.error),
                    expected
                );
            });
        }
    }

    #[test]
    fn a_reveal_can_take_multiple_identities_without_releasing_unrelated_rows() {
        new_test_ext().execute_with(|| {
            let id = two_winners(chain_params(6));
            let original = rows(6, &[0, 16, 24]);
            commit(2, id, &original);
            run_to_block(2);
            submit(3, id, &rows(6, &[16, 1]));
            submit(4, id, &rows(6, &[24, 2]));
            run_to_block(3);
            assert_ok!(reveal(2, id, &original));
            assert_eq!(ranking(id), vec![(2, -5000)]);
            assert_eq!(JobOrders::<Test>::get(id).unwrap().solution_count, 1);
            assert_eq!(OrderAnswers::<Test>::iter_prefix(id).count(), 1);
            for who in [3, 4] {
                assert!(!OrderSolutions::<Test>::contains_key(id, who));
            }
            let owners = crate::OrderRowOwners::<Test>::get(id);
            assert_eq!(owners.len(), 5);
            for (owner, _, current) in owners.values() {
                assert_eq!(*current, *owner == 2);
            }
            // Neither former owner can copy the other's unclaimed row.
            for (who, k) in [(3, 2), (4, 1)] {
                assert_noop!(
                    QuantumComputeMempool::submit_solution(
                        RuntimeOrigin::signed(who),
                        id,
                        rows(6, &[k])
                    )
                    .map_err(|e| e.error),
                    crate::Error::<Test>::DuplicateAnswer
                );
            }
        });
    }

    #[test]
    fn taking_a_non_identity_leaves_the_owner_ranked_and_survives_its_replacement() {
        new_test_ext().execute_with(|| {
            let id = two_winners(chain_params(6));
            let original = rows(6, &[1]);
            commit(2, id, &original);
            run_to_block(2);
            submit(3, id, &rows(6, &[16, 1]));
            run_to_block(3);
            assert_ok!(reveal(2, id, &original));
            assert_eq!(ranking(id), vec![(3, -3000), (2, -1000)]);
            submit(3, id, &rows(6, &[0]));
            assert_noop!(
                QuantumComputeMempool::submit_solution(RuntimeOrigin::signed(4), id, original)
                    .map_err(|e| e.error),
                crate::Error::<Test>::DuplicateAnswer
            );
        });
    }

    #[test]
    fn reusing_a_row_preserves_its_original_priority() {
        new_test_ext().execute_with(|| {
            let id = two_winners(chain_params(6));
            let original = rows(6, &[1]);
            submit(2, id, &original);
            run_to_block(2);
            commit(3, id, &original);
            run_to_block(3);
            submit(2, id, &rows(6, &[0, 1]));
            assert_noop!(
                reveal(3, id, &original),
                crate::Error::<Test>::DuplicateAnswer
            );
            assert!(AnswerCommitments::<Test>::contains_key(id, 3));
        });
    }

    #[test]
    fn taking_a_historical_identity_does_not_evict_the_improved_submission() {
        new_test_ext().execute_with(|| {
            let id = two_winners(chain_params(6));
            let original = rows(6, &[1]);
            commit(2, id, &original);
            run_to_block(2);
            submit(3, id, &original);
            submit(3, id, &rows(6, &[0]));
            run_to_block(3);
            assert_ok!(reveal(2, id, &original));
            assert_eq!(ranking(id), vec![(3, -5000), (2, -1000)]);
        });
    }

    #[test]
    fn a_full_registry_drops_only_the_oldest_history_in_hash_order() {
        use crate::OrderRowOwners;
        use codec::Encode;
        new_test_ext().execute_with(|| {
            let id = two_winners(chain_params(6));
            let hash = |k| sp_core::H256(sp_io::hashing::blake2_256(&chain_row(6, k)[0].encode()));
            // The oldest rows are both live, including an unranked row.
            submit(2, id, &rows(6, &[0, 1]));
            run_to_block(2);
            let mut keys = [hash(2), hash(3), hash(4)];
            keys.sort_unstable();
            OrderRowOwners::<Test>::mutate(id, |owners| {
                for key in keys {
                    owners.try_insert(key, (99, 2, false)).unwrap();
                }
                for i in owners.len()..2048 {
                    owners
                        .try_insert(sp_core::H256::from_low_u64_be(i as u64), (99, 3, false))
                        .unwrap();
                }
            });
            run_to_block(3);
            submit(3, id, &rows(6, &[16, 24]));
            let owners = OrderRowOwners::<Test>::get(id);
            assert_eq!(owners.len(), 2048);
            for k in [0, 1] {
                assert_eq!(owners.get(&hash(k)), Some(&(2, 1, true)));
            }
            assert!(!owners.contains_key(&keys[0]));
            assert!(!owners.contains_key(&keys[1]));
            assert_eq!(owners.get(&keys[2]), Some(&(99, 2, false)));
            // A forgotten historical row can be submitted by another solver.
            let forgotten = (2..=4).find(|&k| hash(k) == keys[0]).unwrap();
            submit(4, id, &rows(6, &[forgotten]));
            let owners = OrderRowOwners::<Test>::get(id);
            assert_eq!(owners.get(&keys[0]), Some(&(4, 3, true)));
            assert!(!owners.contains_key(&keys[2]));
            assert_eq!(owners.get(&hash(1)), Some(&(2, 1, true)));
            run_to_block(4);
            assert!(!OrderRowOwners::<Test>::contains_key(id));
        });
    }

    #[test]
    fn finalisation_clears_all_256_rows_in_backend_storage() {
        let mut ext = new_test_ext();
        let id = ext.execute_with(|| {
            let id = propose(chain_params(9), RewardResolution::SingleBest, 3);
            for i in 0..32_u32 {
                let who = 100 + AccountId::from(i);
                register(who);
                let ks = (8 * i..8 * i + 8).collect::<Vec<_>>();
                submit(who, id, &rows(9, &ks));
            }
            assert_eq!(crate::OrderRowOwners::<Test>::get(id).len(), 256);
            assert_eq!(OrderAnswers::<Test>::iter_prefix(id).count(), 32);
            id
        });
        ext.commit_all().unwrap();
        ext.execute_with(|| {
            run_to_block(4);
            assert_eq!(OrderAnswers::<Test>::iter_prefix(id).count(), 0);
            assert!(!crate::OrderRowOwners::<Test>::contains_key(id));
            assert!(!crate::NextSubmissionSeq::<Test>::contains_key(id));
            assert_ok!(QuantumComputeMempool::claim_reward(
                RuntimeOrigin::signed(4),
                id
            ));
            run_to_block(124);
            assert_eq!(OrderSolutions::<Test>::iter_prefix(id).count(), 0);
        });
    }

    fn ranking(id: u64) -> Vec<(AccountId, i64)> {
        OrderTopSolvers::<Test>::get(id)
            .iter()
            .map(|entry| (entry.solver, entry.energy_milli))
            .collect()
    }

    fn energy(who: AccountId, id: u64) -> i64 {
        OrderSolutions::<Test>::get(id, who)
            .unwrap()
            .best_energy_milli
    }

    const RESOLUTIONS: [RewardResolution; 3] = [
        RewardResolution::SingleBest,
        RewardResolution::TopNEqual { n: 2 },
        RewardResolution::TopNWeighted { n: 2 },
    ];

    /// E1 (and E5): a copier's worse flip of a committed answer lands first
    /// (stored as the better twin, B5f); the honest reveal takes the answer,
    /// the copier's solution, payee and ranking entry go, and the honest
    /// solver holds the slot at the answer's energy -- so a third solver at an
    /// intermediate energy ranks behind it.
    #[test]
    fn an_earlier_commitment_evicts_a_copied_worse_flip_at_its_own_energy() {
        for resolution in RESOLUTIONS {
            new_test_ext().execute_with(|| {
                for who in [2, 3, 4] {
                    register(who);
                }
                let id = propose(field_params(), resolution, 10);
                commit(2, id, &row(&GOOD));
                run_to_block(2);
                assert_ok!(QuantumComputeMempool::submit_solution_with_payee(
                    RuntimeOrigin::signed(3),
                    id,
                    row(&FLIP),
                    payee(20033, 3)
                ));
                assert_eq!(energy(3, id), -2000);
                assert!(OrderPayees::<Test>::contains_key(id, 3));
                run_to_block(3);
                assert_ok!(reveal(2, id, &row(&GOOD)));
                let answer = OrderSolutions::<Test>::get(id, 2).unwrap().answer;
                System::assert_has_event(
                    crate::Event::SolutionEvicted {
                        order_id: id,
                        evicted: 3,
                        by: 2,
                        answer,
                    }
                    .into(),
                );
                assert!(OrderSolutions::<Test>::get(id, 3).is_none());
                assert!(!OrderPayees::<Test>::contains_key(id, 3));
                let owner = OrderAnswers::<Test>::get(id, answer).unwrap();
                assert_eq!(
                    (owner.solver, owner.best_energy_milli, owner.effective_at),
                    (2, -2000, 1)
                );
                assert_eq!(energy(2, id), -2000);
                assert_eq!(JobOrders::<Test>::get(id).unwrap().solution_count, 1);
                // The copier cannot take it back, flipped or not.
                for spins in [FLIP, GOOD] {
                    assert_noop!(
                        QuantumComputeMempool::submit_solution(
                            RuntimeOrigin::signed(3),
                            id,
                            row(&spins)
                        )
                        .map_err(|e| e.error),
                        crate::Error::<Test>::DuplicateAnswer
                    );
                }
                submit(4, id, &row(&MID));
                match resolution {
                    RewardResolution::SingleBest => {
                        let front = OrderFrontRunner::<Test>::get(id).unwrap();
                        assert_eq!((front.solver, front.energy_milli), (2, -2000));
                    }
                    _ => assert_eq!(ranking(id), vec![(2, -2000), (4, -1000)], "{resolution:?}"),
                }
            });
        }
    }

    /// N1: the ranking is rebuilt after an eviction, so a solver truncated
    /// out of the top-n comes back. An evictor takes the evicted answer at the
    /// same energy (flip twins score alike, B5f) and an earlier key, so a slot
    /// frees only when the evictor already held a ranked entry. n = 3:
    /// A = -5000, X = -2000 (FLIP, stored as GOOD), H = -1000 (MID, H having
    /// committed GOOD first), Y = 0 (truncated). H's reveal replaces its own
    /// entry and evicts X: the list is [A, H, Y]. Under SingleBest, with X
    /// the front runner, H takes the front at -2000.
    #[test]
    fn an_eviction_rebuilds_the_ranking_from_the_answer_index() {
        for resolution in [
            RewardResolution::SingleBest,
            RewardResolution::TopNEqual { n: 3 },
            RewardResolution::TopNWeighted { n: 3 },
        ] {
            new_test_ext().execute_with(|| {
                for who in [2, 3, 4, 5] {
                    register(who);
                }
                let id = propose(field_params(), resolution, 10);
                let single = resolution == RewardResolution::SingleBest;
                commit(2, id, &row(&GOOD));
                run_to_block(2);
                if !single {
                    submit(3, id, &row(&BEST));
                }
                submit(4, id, &row(&FLIP));
                submit(2, id, &row(&MID));
                submit(5, id, &row(&LOW));
                if single {
                    assert_eq!(OrderFrontRunner::<Test>::get(id).unwrap().solver, 4);
                } else {
                    assert_eq!(ranking(id), vec![(3, -5000), (4, -2000), (2, -1000)]);
                }
                run_to_block(3);
                assert_ok!(reveal(2, id, &row(&GOOD)));
                assert!(OrderSolutions::<Test>::get(id, 4).is_none());
                if single {
                    let front = OrderFrontRunner::<Test>::get(id).unwrap();
                    assert_eq!((front.solver, front.energy_milli), (2, -2000));
                    System::assert_has_event(
                        crate::Event::FrontRunnerChanged {
                            order_id: id,
                            solver: 2,
                            energy_milli: -2000,
                        }
                        .into(),
                    );
                } else {
                    assert_eq!(
                        ranking(id),
                        vec![(3, -5000), (2, -2000), (5, 0)],
                        "{resolution:?}"
                    );
                }
            });
        }
    }

    /// B5f: a flip twin is scored and stored as the lower-energy twin. A
    /// commitment to the worse twin, revealed after another solver submitted
    /// the better twin, evicts it and holds the answer at the better twin's
    /// energy, with the better twin's row stored -- the order is no longer
    /// ranked at the worse energy.
    #[test]
    fn a_worse_twin_committed_first_is_stored_and_ranked_as_the_better_twin() {
        for resolution in RESOLUTIONS {
            new_test_ext().execute_with(|| {
                register(2);
                register(3);
                let id = propose(field_params(), resolution, 10);
                commit(2, id, &row(&FLIP));
                run_to_block(2);
                submit(3, id, &row(&GOOD));
                assert_eq!(energy(3, id), -2000);
                run_to_block(3);
                assert_ok!(reveal(2, id, &row(&FLIP)));
                assert!(OrderSolutions::<Test>::get(id, 3).is_none());
                let stored = OrderSolutions::<Test>::get(id, 2).unwrap();
                assert_eq!(stored.best_energy_milli, -2000);
                assert_eq!(stored.solutions, row(&GOOD));
                let owner = OrderAnswers::<Test>::get(id, stored.answer).unwrap();
                assert_eq!((owner.solver, owner.best_energy_milli), (2, -2000));
                match resolution {
                    RewardResolution::SingleBest => {
                        let front = OrderFrontRunner::<Test>::get(id).unwrap();
                        assert_eq!((front.solver, front.energy_milli), (2, -2000));
                    }
                    _ => assert_eq!(ranking(id), vec![(2, -2000)], "{resolution:?}"),
                }
            });
        }
    }

    /// B5f, the reverse order: the better twin is committed first and a
    /// copier submits the worse twin. The copy is stored as the better twin,
    /// the reveal evicts it, and the stored row and energy are the better
    /// twin's either way.
    #[test]
    fn a_worse_twin_submitted_second_is_stored_as_the_better_twin() {
        for resolution in RESOLUTIONS {
            new_test_ext().execute_with(|| {
                register(2);
                register(3);
                let id = propose(field_params(), resolution, 10);
                commit(2, id, &row(&GOOD));
                run_to_block(2);
                submit(3, id, &row(&FLIP));
                let copy = OrderSolutions::<Test>::get(id, 3).unwrap();
                assert_eq!(
                    (copy.best_energy_milli, copy.solutions),
                    (-2000, row(&GOOD))
                );
                run_to_block(3);
                assert_ok!(reveal(2, id, &row(&GOOD)));
                assert!(OrderSolutions::<Test>::get(id, 3).is_none());
                let stored = OrderSolutions::<Test>::get(id, 2).unwrap();
                assert_eq!(
                    (stored.best_energy_milli, stored.solutions),
                    (-2000, row(&GOOD))
                );
                match resolution {
                    RewardResolution::SingleBest => {
                        let front = OrderFrontRunner::<Test>::get(id).unwrap();
                        assert_eq!((front.solver, front.energy_milli), (2, -2000));
                    }
                    _ => assert_eq!(ranking(id), vec![(2, -2000)], "{resolution:?}"),
                }
            });
        }
    }

    /// B5f with h = 0: the twins tie, so a row is stored exactly as
    /// submitted, at its own energy, and its twin is still the same answer.
    #[test]
    fn with_no_field_flip_twins_tie_and_the_row_is_kept_as_submitted() {
        new_test_ext().execute_with(|| {
            register(2);
            register(3);
            let id = propose(chain_params(4), RewardResolution::SingleBest, 10);
            let twin: [i8; 4] = [-1, -1, 1, 1];
            submit(2, id, &row(&twin));
            let stored = OrderSolutions::<Test>::get(id, 2).unwrap();
            assert_eq!(
                (stored.best_energy_milli, stored.solutions),
                (-1000, row(&twin))
            );
            assert_noop!(
                QuantumComputeMempool::submit_solution(
                    RuntimeOrigin::signed(3),
                    id,
                    row(&twin.map(|spin| -spin))
                )
                .map_err(|e| e.error),
                crate::Error::<Test>::DuplicateAnswer
            );
        });
    }

    /// E2: the cap is checked after the eviction decision. A full order (32
    /// solvers, the copy in slot 32) refuses a 33rd plain solver but admits
    /// the reveal that evicts the copy; the count stays 32.
    #[test]
    fn a_full_order_admits_a_reveal_that_evicts() {
        new_test_ext().execute_with(|| {
            register(2);
            register(3);
            register(4);
            let id = propose(chain_params(7), RewardResolution::TopNEqual { n: 2 }, 10);
            commit(2, id, &chain_row(7, 40));
            run_to_block(2);
            // The 31 best other answers, then the copy (3 broken bonds): no
            // further answer (4 or more) beats the worst, so the cap refuses
            // it rather than displacing anyone (W3-001 cap displacement).
            let fillers: Vec<u32> = rows_by_energy(7)
                .into_iter()
                .filter(|&k| k != 40)
                .take(31)
                .collect();
            for (i, &k) in fillers.iter().enumerate() {
                let who = 101 + i as AccountId;
                register(who);
                submit(who, id, &chain_row(7, k));
            }
            submit(3, id, &chain_row(7, 40));
            assert_eq!(JobOrders::<Test>::get(id).unwrap().solution_count, 32);
            let worse = *rows_by_energy(7)
                .iter()
                .find(|&&k| broken_bonds(7, k) == 4)
                .unwrap();
            assert_noop!(
                QuantumComputeMempool::submit_solution(
                    RuntimeOrigin::signed(4),
                    id,
                    chain_row(7, worse)
                )
                .map_err(|e| e.error),
                crate::Error::<Test>::OrderSolverCapReached
            );
            run_to_block(3);
            System::reset_events();
            assert_ok!(reveal(2, id, &chain_row(7, 40)));
            // The eviction takes the copy's slot: nobody is displaced.
            assert!(!System::events().iter().any(|r| matches!(
                r.event,
                RuntimeEvent::QuantumComputeMempool(crate::Event::SolutionDisplaced { .. })
            )));
            assert!(OrderSolutions::<Test>::get(id, 3).is_none());
            assert!(OrderSolutions::<Test>::get(id, 2).is_some());
            assert_eq!(JobOrders::<Test>::get(id).unwrap().solution_count, 32);
            assert_eq!(OrderAnswers::<Test>::iter_prefix(id).count(), 32);
        });
    }

    /// E3: `solution_count += is_new_solver - evicted`. A new evictor leaves
    /// the count unchanged; an existing solver evicting with a second answer
    /// lowers it (its own previous answer is replaced, the copier's removed).
    #[test]
    fn the_solution_count_nets_new_solvers_and_evictions() {
        new_test_ext().execute_with(|| {
            for who in [2, 3] {
                register(who);
            }
            let id = propose(field_params(), RewardResolution::TopNEqual { n: 2 }, 10);
            commit(2, id, &row(&GOOD));
            run_to_block(2);
            submit(2, id, &row(&MID));
            submit(3, id, &row(&FLIP));
            assert_eq!(JobOrders::<Test>::get(id).unwrap().solution_count, 2);
            run_to_block(3);
            assert_ok!(reveal(2, id, &row(&GOOD)));
            assert_eq!(JobOrders::<Test>::get(id).unwrap().solution_count, 1);
            assert_eq!(OrderAnswers::<Test>::iter_prefix(id).count(), 1);
            assert_eq!(OrderSolutions::<Test>::iter_prefix(id).count(), 1);
            assert_eq!(ranking(id), vec![(2, -2000)]);
        });
    }

    /// E4, the copy half: a copy at M -- the first solution, which starts the
    /// block wait -- and the honest reveal at M + 1. With a wait of 2 the
    /// reveal lands and evicts the copy; with a wait of 1 the order was
    /// finalised at M + 1, the stale reveal is refused, and the copy keeps the
    /// answer. Why `MinBlockWait` is at least 2 (the runtimes use 4 since C3).
    #[test]
    fn a_copy_one_block_ahead_of_the_reveal_is_evicted_only_with_a_wait_of_two() {
        for (wait, lands) in [(2u64, true), (1, false)] {
            new_test_ext().execute_with(|| {
                register(2);
                register(3);
                let id = propose(chain_params(4), RewardResolution::SingleBest, wait);
                commit(2, id, &chain_row(4, 4));
                run_to_block(5);
                submit(3, id, &chain_row(4, 4));
                run_to_block(6);
                if lands {
                    assert_ok!(reveal(2, id, &chain_row(4, 4)));
                    assert!(OrderSolutions::<Test>::get(id, 3).is_none());
                    assert_eq!(OrderFrontRunner::<Test>::get(id).unwrap().solver, 2);
                } else {
                    assert_eq!(
                        reveal(2, id, &chain_row(4, 4)),
                        Err(crate::Error::<Test>::OrderNotOpen.into())
                    );
                    assert_eq!(OrderFrontRunner::<Test>::get(id).unwrap().solver, 3);
                }
            });
        }
    }

    /// The interim risk B5d left open: a watcher front-runs the reveal
    /// transaction, in the same block, with a plain submission of the same
    /// answer. The reveal still lands and evicts it.
    #[test]
    fn a_same_block_front_run_of_a_reveal_is_evicted() {
        new_test_ext().execute_with(|| {
            register(2);
            register(3);
            let id = propose(chain_params(4), RewardResolution::SingleBest, 10);
            commit(2, id, &chain_row(4, 4));
            run_to_block(3);
            submit(3, id, &chain_row(4, 4));
            assert_ok!(reveal(2, id, &chain_row(4, 4)));
            assert!(OrderSolutions::<Test>::get(id, 3).is_none());
            assert_eq!(OrderFrontRunner::<Test>::get(id).unwrap().solver, 2);
            assert!(AnswerCommitments::<Test>::get(id, 2).is_none());
        });
    }

    /// Eviction needs a strictly earlier effective time: two solvers that
    /// committed to the same answer in the same block -- the first reveal
    /// keeps it, the second is a duplicate and rolls back.
    #[test]
    fn an_equal_effective_time_does_not_evict() {
        new_test_ext().execute_with(|| {
            register(2);
            register(3);
            let id = propose(chain_params(4), RewardResolution::SingleBest, 10);
            commit(2, id, &chain_row(4, 4));
            commit(3, id, &chain_row(4, 4));
            run_to_block(2);
            assert_ok!(reveal(2, id, &chain_row(4, 4)));
            assert_noop!(
                reveal(3, id, &chain_row(4, 4)),
                crate::Error::<Test>::DuplicateAnswer
            );
            assert!(AnswerCommitments::<Test>::contains_key(id, 3));
            assert_eq!(OrderFrontRunner::<Test>::get(id).unwrap().solver, 2);
        });
    }

    /// N2: the rebuild orders ties by arrival. Two equal-energy solvers in
    /// the same block keep their order across an unrelated eviction -- for
    /// either assignment of the two answers, so the index's storage order
    /// cannot stand in for `seq`.
    #[test]
    fn same_block_equal_energy_solvers_keep_their_order_across_an_eviction() {
        for (first, second) in [(4u32, 6u32), (6, 4)] {
            new_test_ext().execute_with(|| {
                for who in [2, 3, 4, 5] {
                    register(who);
                }
                let id = propose(chain_params(4), RewardResolution::TopNEqual { n: 3 }, 10);
                commit(2, id, &chain_row(4, 1));
                run_to_block(2);
                submit(3, id, &chain_row(4, first));
                submit(4, id, &chain_row(4, second));
                assert_eq!(energy(3, id), energy(4, id));
                submit(5, id, &chain_row(4, 1));
                run_to_block(3);
                assert_ok!(reveal(2, id, &chain_row(4, 1)));
                let order: Vec<_> = ranking(id).into_iter().map(|(who, _)| who).collect();
                let position = |who| order.iter().position(|w| *w == who).unwrap();
                assert!(position(3) < position(4), "{order:?}");
                assert!(!order.contains(&5));
            });
        }
    }
}

/// W3-001 cap displacement (owner decision E2): at the 32-solver cap a new
/// solver that ranks strictly better than the worst incumbent by the full
/// rank key takes its slot; a tie goes to the incumbent.
mod w3_001_cap_displacement {
    use super::*;
    use crate::{OrderAnswers, OrderPayees, OrderTopSolvers};
    use frame_support::traits::Currency as _;

    const SALT: [u8; 32] = [9; 32];
    const N: u32 = 7;
    const CAP: usize = crate::types::MAX_SOLVERS_PER_OPEN_ORDER as usize;
    const FIRST: AccountId = 100;

    fn register(who: AccountId) {
        Balances::make_free_balance_be(&who, 1_000_000);
        assert_ok!(QuantumComputeMempool::register_solver(
            RuntimeOrigin::signed(who),
            MinerType::Cpu
        ));
    }

    fn propose(resolution: RewardResolution) -> u64 {
        let spec_id = match JobSpecs::<Test>::iter_keys().next() {
            Some(spec_id) => spec_id,
            None => register_spec(),
        };
        let id = NextOrderId::<Test>::get();
        assert_ok!(QuantumComputeMempool::propose_job(
            RuntimeOrigin::signed(1),
            spec_id,
            chain_params(N),
            3_200,
            JobMode::Open,
            resolution,
            20,
            10,
            ResultDelivery::OnChainOnly,
        ));
        id
    }

    fn submit(who: AccountId, id: u64, k: u32) -> Result<(), sp_runtime::DispatchError> {
        QuantumComputeMempool::submit_solution(RuntimeOrigin::signed(who), id, chain_row(N, k))
            .map(|_| ())
            .map_err(|e| e.error)
    }

    fn payee(who: AccountId) -> crate::types::WinnerPayee {
        crate::types::WinnerPayee::V1 {
            chain_id: 20033,
            address: sp_core::H160::repeat_byte(who as u8),
        }
    }

    /// Fill the order with CAP junk solvers FIRST.. holding the answers with
    /// 3 or more broken bonds, in increasing energy, each with a payee. The
    /// worst incumbent is the last (highest energy, then latest key).
    fn fill(id: u64) -> Vec<(AccountId, u32)> {
        let junk: Vec<u32> = rows_by_energy(N)
            .into_iter()
            .filter(|&k| broken_bonds(N, k) >= 3)
            .take(CAP)
            .collect();
        let mut held = Vec::new();
        for (i, &k) in junk.iter().enumerate() {
            let who = FIRST + i as AccountId;
            register(who);
            assert_ok!(QuantumComputeMempool::submit_solution_with_payee(
                RuntimeOrigin::signed(who),
                id,
                chain_row(N, k),
                payee(who)
            ));
            held.push((who, k));
        }
        assert_eq!(
            JobOrders::<Test>::get(id).unwrap().solution_count as usize,
            CAP
        );
        held
    }

    fn worst(held: &[(AccountId, u32)]) -> (AccountId, u32) {
        *held.last().unwrap()
    }

    fn answer_of(who: AccountId, id: u64) -> Option<sp_core::H256> {
        OrderSolutions::<Test>::get(id, who).map(|s| s.answer)
    }

    fn displaced_events() -> Vec<(AccountId, AccountId)> {
        System::events()
            .into_iter()
            .filter_map(|r| match r.event {
                RuntimeEvent::QuantumComputeMempool(crate::Event::SolutionDisplaced {
                    displaced,
                    by,
                    ..
                }) => Some((displaced, by)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn answer_retention_sweeps_only_the_ranked_payloads_from_backend_storage() {
        for (resolution, count) in [
            (RewardResolution::SingleBest, 1),
            (RewardResolution::TopNEqual { n: 1 }, 1),
            (RewardResolution::TopNWeighted { n: 32 }, CAP),
        ] {
            let mut ext = new_test_ext();
            let (id, held) = ext.execute_with(|| {
                let id = propose(resolution);
                (id, fill(id))
            });
            ext.commit_all().unwrap();
            let due = 11 + u64::from(crate::types::ANSWER_RETENTION_BLOCKS);
            ext.execute_with(|| {
                run_to_block(11);
                assert_eq!(crate::AnswerCleanupQueue::<Test>::get(0), Some((id, due)));
                assert_eq!(OrderSolutions::<Test>::iter_key_prefix(id).count(), count);
                for (i, (solver, row)) in held.iter().enumerate() {
                    let stored = OrderSolutions::<Test>::get(id, solver).map(|s| s.solutions);
                    assert_eq!(stored, (i < count).then(|| chain_row(N, *row)));
                }
            });
            ext.commit_all().unwrap();
            ext.execute_with(|| {
                run_to_block(due - 1);
                assert_eq!(OrderSolutions::<Test>::iter_key_prefix(id).count(), count);
                run_to_block(due);
                assert_eq!(OrderSolutions::<Test>::iter_key_prefix(id).count(), 0);
                assert!(!crate::AnswerCleanupQueue::<Test>::contains_key(0));
                let queue = crate::AnswerCleanupCounter::<Test>::get();
                assert_eq!((queue.insert, queue.delete), (1, 1));
            });
        }
    }

    /// The displaced solver's records are gone, every other incumbent's
    /// stay, the count is unchanged, and the index holds exactly one entry
    /// per stored solver.
    fn assert_displaced(id: u64, gone: AccountId, gone_answer: sp_core::H256, by: AccountId) {
        assert!(OrderSolutions::<Test>::get(id, gone).is_none());
        assert!(!OrderPayees::<Test>::contains_key(id, gone));
        assert!(OrderAnswers::<Test>::get(id, gone_answer).is_none());
        let owners = crate::OrderRowOwners::<Test>::get(id);
        assert!(matches!(owners.get(&gone_answer), Some((owner, _, false)) if *owner == gone));
        assert!(OrderSolutions::<Test>::get(id, by).is_some());
        assert_eq!(
            JobOrders::<Test>::get(id).unwrap().solution_count as usize,
            CAP
        );
        assert_eq!(OrderSolutions::<Test>::iter_prefix(id).count(), CAP);
        assert_eq!(OrderAnswers::<Test>::iter_prefix(id).count(), CAP);
        assert!(OrderAnswers::<Test>::iter_prefix(id).all(|(_, owner)| owner.solver != gone));
        assert_eq!(displaced_events(), vec![(gone, by)]);
    }

    /// A strictly better newcomer displaces exactly the worst incumbent, in
    /// every payout mode; the ranking (or front runner) is rebuilt without it.
    #[test]
    fn a_strictly_better_newcomer_displaces_the_worst() {
        for resolution in [
            RewardResolution::SingleBest,
            RewardResolution::TopNEqual { n: 32 },
            RewardResolution::TopNWeighted { n: 32 },
        ] {
            new_test_ext().execute_with(|| {
                let id = propose(resolution);
                run_to_block(2);
                let held = fill(id);
                let (gone, _) = worst(&held);
                let gone_answer = answer_of(gone, id).unwrap();
                register(2);
                System::reset_events();
                assert_ok!(submit(2, id, 0));
                assert_displaced(id, gone, gone_answer, 2);
                match resolution {
                    RewardResolution::SingleBest => {
                        assert_eq!(OrderFrontRunner::<Test>::get(id).unwrap().solver, 2)
                    }
                    _ => {
                        let ranked: Vec<AccountId> = OrderTopSolvers::<Test>::get(id)
                            .iter()
                            .map(|e| e.solver)
                            .collect();
                        assert_eq!(ranked.len(), CAP);
                        assert_eq!(ranked[0], 2);
                        assert!(!ranked.contains(&gone), "{resolution:?}");
                    }
                }
            });
        }
    }

    /// A tie goes to the incumbent: a plain submission at the worst's energy
    /// (a later effective time and seq) is refused, as is a worse one; the
    /// refusal changes nothing.
    #[test]
    fn an_equal_or_worse_newcomer_is_refused() {
        new_test_ext().execute_with(|| {
            let id = propose(RewardResolution::TopNEqual { n: 32 });
            run_to_block(2);
            let held = fill(id);
            let (_, worst_k) = worst(&held);
            let used: Vec<u32> = held.iter().map(|&(_, k)| k).collect();
            let rows = rows_by_energy(N);
            let tie = *rows
                .iter()
                .find(|&&k| broken_bonds(N, k) == broken_bonds(N, worst_k) && !used.contains(&k))
                .expect("an unused answer at the worst energy");
            let worse = *rows
                .iter()
                .find(|&&k| broken_bonds(N, k) > broken_bonds(N, worst_k))
                .expect("a worse answer");
            register(2);
            for k in [tie, worse] {
                assert_noop!(
                    submit(2, id, k),
                    crate::Error::<Test>::OrderSolverCapReached
                );
            }
        });
    }

    /// A reveal at the worst's energy wins on its earlier commitment block;
    /// the same answer as a plain submission ties and is refused.
    #[test]
    fn a_reveal_at_equal_energy_and_an_earlier_block_displaces() {
        new_test_ext().execute_with(|| {
            let id = propose(RewardResolution::TopNEqual { n: 32 });
            let rows = rows_by_energy(N);
            // Known before the fill: the fill's worst energy is that of its
            // last row.
            let junk: Vec<u32> = rows
                .iter()
                .copied()
                .filter(|&k| broken_bonds(N, k) >= 3)
                .take(CAP)
                .collect();
            let worst_bonds = broken_bonds(N, *junk.last().unwrap());
            let tie = *rows
                .iter()
                .find(|&&k| broken_bonds(N, k) == worst_bonds && !junk.contains(&k))
                .unwrap();
            register(2);
            register(3);
            let commitment =
                QuantumComputeMempool::answer_commitment(id, &2, &chain_row(N, tie), &None, &SALT);
            assert_ok!(QuantumComputeMempool::commit_answer(
                RuntimeOrigin::signed(2),
                id,
                commitment
            ));
            run_to_block(2);
            let held = fill(id);
            let (gone, _) = worst(&held);
            let gone_answer = answer_of(gone, id).unwrap();
            assert_noop!(
                submit(3, id, tie),
                crate::Error::<Test>::OrderSolverCapReached
            );
            run_to_block(3);
            System::reset_events();
            assert_ok!(QuantumComputeMempool::reveal_solution(
                RuntimeOrigin::signed(2),
                id,
                chain_row(N, tie),
                None,
                SALT
            ));
            assert_displaced(id, gone, gone_answer, 2);
            assert_eq!(OrderSolutions::<Test>::get(id, 2).unwrap().effective_at, 1);
        });
    }

    /// The displaced solver may come back, but only by beating the new worst.
    #[test]
    fn a_displaced_solver_returns_only_by_beating_the_new_worst() {
        new_test_ext().execute_with(|| {
            let id = propose(RewardResolution::TopNEqual { n: 32 });
            run_to_block(2);
            let held = fill(id);
            let (gone, gone_k) = worst(&held);
            register(2);
            assert_ok!(submit(2, id, 0));
            register(3);
            assert_noop!(submit(3, id, gone_k), crate::Error::<Test>::DuplicateAnswer);
            // Its old answer ties the new worst (same energy, later key).
            assert_noop!(
                submit(gone, id, gone_k),
                crate::Error::<Test>::OrderSolverCapReached
            );
            let better = *rows_by_energy(N)
                .iter()
                .find(|&&k| broken_bonds(N, k) == 1)
                .unwrap();
            let new_worst = held[CAP - 2].0;
            System::reset_events();
            assert_ok!(submit(gone, id, better));
            assert_eq!(displaced_events(), vec![(new_worst, gone)]);
        });
    }

    /// Exclusivity: an incumbent replacing its own answer at the cap never
    /// displaces anyone (it skips the cap), and an eviction at the cap
    /// (`a_full_order_admits_a_reveal_that_evicts`) takes the copier's slot
    /// without a displacement.
    #[test]
    fn a_same_solver_replacement_at_the_cap_displaces_nobody() {
        new_test_ext().execute_with(|| {
            let id = propose(RewardResolution::TopNEqual { n: 32 });
            run_to_block(2);
            let held = fill(id);
            let (incumbent, _) = held[0];
            System::reset_events();
            assert_ok!(submit(incumbent, id, 0));
            assert!(displaced_events().is_empty());
            assert_eq!(OrderSolutions::<Test>::iter_prefix(id).count(), CAP);
            assert!(held
                .iter()
                .all(|&(who, _)| OrderSolutions::<Test>::get(id, who).is_some()));
        });
    }

    /// Displacement is decided after the newcomer is fully validated, and a
    /// failure after the decision rolls the whole dispatch back: with the
    /// ranking rebuild made to fail (a corrupted resolution and an extra
    /// index entry overflow the ranking bound), the worst incumbent keeps
    /// its solution, payee and index entry, and the newcomer is absent.
    #[test]
    fn a_failure_after_the_decision_rolls_the_displacement_back() {
        use sp_runtime::traits::Dispatchable;
        new_test_ext().execute_with(|| {
            let id = propose(RewardResolution::TopNEqual { n: 32 });
            run_to_block(2);
            let held = fill(id);
            let (gone, _) = worst(&held);
            let gone_answer = answer_of(gone, id).unwrap();
            JobOrders::<Test>::mutate(id, |order| {
                order.as_mut().unwrap().resolution = RewardResolution::TopNEqual { n: 40 };
            });
            OrderAnswers::<Test>::insert(
                id,
                sp_core::H256::repeat_byte(0xEE),
                crate::types::AnswerOwner {
                    solver: 999,
                    best_energy_milli: i64::MIN,
                    effective_at: 0,
                    seq: 0,
                },
            );
            register(2);
            let call = RuntimeCall::QuantumComputeMempool(crate::Call::submit_solution {
                order_id: id,
                solutions: chain_row(N, 0),
            });
            let result = call.dispatch(RuntimeOrigin::signed(2));
            assert_eq!(
                result.map_err(|e| e.error),
                Err(crate::Error::<Test>::InvalidRewardResolution.into())
            );
            assert!(OrderSolutions::<Test>::get(id, gone).is_some());
            assert!(OrderPayees::<Test>::contains_key(id, gone));
            assert_eq!(
                OrderAnswers::<Test>::get(id, gone_answer).unwrap().solver,
                gone
            );
            assert!(OrderSolutions::<Test>::get(id, 2).is_none());
            assert_eq!(
                JobOrders::<Test>::get(id).unwrap().solution_count as usize,
                CAP
            );
        });
    }

    /// End to end: 32 junk solvers fill a TopNEqual(32) order; an honest
    /// solver's reveal of a better answer displaces the worst, is ranked
    /// first, and settlement pays the 32 holders -- the honest solver
    /// included, the displaced one never.
    #[test]
    fn an_honest_reveal_after_a_junk_fill_is_paid_and_the_displaced_is_not() {
        new_test_ext().execute_with(|| {
            let id = propose(RewardResolution::TopNEqual { n: 32 });
            register(2);
            let commitment =
                QuantumComputeMempool::answer_commitment(id, &2, &chain_row(N, 0), &None, &SALT);
            assert_ok!(QuantumComputeMempool::commit_answer(
                RuntimeOrigin::signed(2),
                id,
                commitment
            ));
            run_to_block(2);
            let held = fill(id);
            let (gone, _) = worst(&held);
            run_to_block(3);
            assert_ok!(QuantumComputeMempool::reveal_solution(
                RuntimeOrigin::signed(2),
                id,
                chain_row(N, 0),
                None,
                SALT
            ));
            assert_eq!(OrderTopSolvers::<Test>::get(id)[0].solver, 2);
            run_to_block(13);
            System::reset_events();
            assert_ok!(QuantumComputeMempool::claim_reward(
                RuntimeOrigin::signed(9),
                id
            ));
            let paid: Vec<AccountId> = System::events()
                .into_iter()
                .filter_map(|r| match r.event {
                    RuntimeEvent::QuantumComputeMempool(crate::Event::RewardClaimed {
                        solver,
                        ..
                    }) => Some(solver),
                    _ => None,
                })
                .collect();
            assert_eq!(paid.len(), CAP);
            assert!(paid.contains(&2));
            assert!(!paid.contains(&gone));
            assert_eq!(Solvers::<Test>::get(gone).unwrap().rewards_earned, 0);
            assert!(Solvers::<Test>::get(2).unwrap().rewards_earned > 0);
        });
    }
}

/// E1c: `weights::on_initialize_weight` is `on_initialize`'s composition as
/// it stood before it moved into the weights module, at the empty, the
/// worst and some mixed shapes, so the move changed no weight. P1 changed it
/// on purpose: the prune-bucket visits (one read and 5,000 B of proof each)
/// are added to the measured `prune_closed_orders`, inside the max. U1
/// changes it on purpose again: orders are counted by path; a solved order no
/// longer pays for an auto-close it never runs, and unsolved orders are
/// charged their measured per-order slope on both sides.
#[test]
fn on_initialize_weight_pins_the_composition_it_replaced() {
    use crate::weights::{self, WeightInfo};
    use frame_support::weights::Weight;
    type W = <Test as crate::Config>::WeightInfo;
    let db = <Test as frame_system::Config>::DbWeight::get();
    // P1's composition, with every finalised order charged as solved.
    let p1 = |finalised: u32, buckets_visited: u64, pruned: u32, prune_buckets: u64| {
        W::finalise_expired_orders(finalised)
            .saturating_add(db.reads_writes(1 + 2 * buckets_visited, 1))
            .saturating_add(Weight::from_parts(
                50_000_000,
                5_000 + 5_000 * buckets_visited,
            ))
            .saturating_add(
                weights::solution_pruning_weight::<Test>().saturating_mul(u64::from(finalised)),
            )
            .saturating_add(W::auto_close_unsolved(finalised))
            .saturating_add(
                weights::commitment_cleanup_push_weight::<Test>()
                    .saturating_mul(u64::from(finalised)),
            )
            .saturating_add(
                W::prune_closed_orders(pruned)
                    .saturating_add(db.reads(prune_buckets))
                    .saturating_add(Weight::from_parts(0, 5_000 * prune_buckets))
                    .max(weights::closed_order_pruning_weight::<Test>(
                        pruned,
                        prune_buckets,
                    )),
            )
    };
    let slope = |f: fn(u32) -> Weight, k: u32| f(k).saturating_sub(f(0));
    // Include the counter read and the possible immature queue head.
    let sweep_base = db.reads(2).saturating_add(Weight::from_parts(0, 10_100));
    // U1's composition, computed here independently.
    let u1 = |solved: u32, unsolved: u32, b: u64, pruned: u32, pruned_unsolved: u32, pb: u64| {
        W::finalise_expired_orders(0)
            .max(W::finalise_unsolved_orders(0))
            .saturating_add(sweep_base)
            .saturating_add(slope(W::finalise_expired_orders, solved))
            .saturating_add(db.reads_writes(1 + 2 * b, 1))
            .saturating_add(Weight::from_parts(50_000_000, 5_000 + 5_000 * b))
            .saturating_add(
                weights::solution_pruning_weight::<Test>().saturating_mul(u64::from(solved)),
            )
            .saturating_add(
                weights::commitment_cleanup_push_weight::<Test>().saturating_mul(u64::from(solved)),
            )
            .saturating_add(slope(W::finalise_unsolved_orders, unsolved))
            .saturating_add(
                W::prune_closed_orders(0)
                    .max(W::prune_unsolved_orders(0))
                    .saturating_add(slope(W::prune_closed_orders, pruned))
                    .saturating_add(slope(W::prune_unsolved_orders, pruned_unsolved))
                    .saturating_add(db.reads(pb))
                    .saturating_add(Weight::from_parts(0, 5_000 * pb))
                    .max(weights::closed_order_pruning_weight::<Test>(pruned, pb)),
            )
    };
    let worst = (
        crate::types::MAX_FINALISED_ORDERS_PER_BLOCK,
        u64::from(crate::types::MAX_FINALISED_ORDERS_PER_BLOCK),
        crate::types::MAX_PRUNED_ORDERS_PER_BLOCK,
        u64::from(crate::types::MAX_PRUNED_ORDERS_PER_BLOCK),
    );
    assert_eq!(worst, (8, 8, 8, 8));
    for (f, b, p, pb) in [
        (0, 0, 0, 0),
        (0, 1, 0, 1),
        (1, 3, 0, 0),
        (0, 0, 2, 5),
        (3, 8, 8, 1),
        worst,
    ] {
        // All solved: P1's composition less the auto-close it never runs,
        // plus whatever the unsolved benches' intercepts add to the base.
        let base_raise = W::finalise_expired_orders(0)
            .max(W::finalise_unsolved_orders(0))
            .saturating_sub(W::finalise_expired_orders(0));
        let solved = weights::on_initialize_weight::<Test>(f, 0, b, p, 0, pb, 0);
        assert!(
            solved.all_gte(
                p1(f, b, p, pb)
                    .saturating_sub(W::auto_close_unsolved(f))
                    .saturating_add(base_raise)
            ),
            "solved ({f}, {b}, {p}, {pb})"
        );
        for (fs, ps) in [(0, 0), (f / 2, p / 2), (f, p)] {
            let (fu, pu) = (f - fs, p - ps);
            assert_eq!(
                weights::on_initialize_weight::<Test>(fs, fu, b, ps, pu, pb, 0),
                u1(fs, fu, b, ps, pu, pb),
                "({fs}+{fu}, {b}, {ps}+{pu}, {pb})"
            );
        }
    }
    assert!(
        weights::on_initialize_weight::<Test>(8, 0, 8, 8, 0, 8, 0)
            .all_gt(weights::on_initialize_weight::<Test>(0, 0, 0, 0, 0, 0, 0)),
        "the worst case is heavier than the empty one in both dimensions"
    );
}

#[test]
fn public_sweep_weights_match_both_generated_providers() {
    use crate::benchmark_weights::{SubstrateWeight, WeightInfo};
    use crate::weights::{SubstrateWeight as PublicWeight, WeightInfo as PublicWeightInfo};

    assert_eq!(
        <() as PublicWeightInfo>::sweep_answers(),
        <() as WeightInfo>::sweep_answers()
    );
    assert_eq!(
        PublicWeight::<Test>::sweep_answers(),
        SubstrateWeight::<Test>::sweep_answers()
    );
}

#[test]
fn sweep_scaling_rounds_up_before_saturating_both_components() {
    use crate::types::{MAX_ANSWER_SWEEPS_PER_BLOCK, MAX_REWARD_WINNERS};
    use crate::weights::scaled_sweep;
    use frame_support::weights::Weight;

    assert_eq!((MAX_ANSWER_SWEEPS_PER_BLOCK, MAX_REWARD_WINNERS), (8, 32));
    let full = Weight::from_parts(u64::MAX, 17);
    assert_eq!(scaled_sweep(full, 0), Weight::zero());
    assert_eq!(scaled_sweep(full, 1), Weight::from_parts(1 << 61, 3));
    assert_eq!(scaled_sweep(full, 7), Weight::from_parts(7 << 61, 15));
    assert_eq!(scaled_sweep(full, 8), full);
    assert_eq!(scaled_sweep(Weight::MAX, 9), Weight::MAX);
}

/// The expiry benchmarks cover finalisation alone. Sweeping N older
/// orders adds the same single allowance alongside zero or N finalisations.
#[test]
fn simultaneous_finalisation_and_answer_sweeps_charge_each_sweep_once() {
    use crate::weights::{answer_sweep_weight, on_initialize_weight, scaled_sweep, WeightInfo};

    let charge = |finalised, swept| on_initialize_weight::<Test>(finalised, 0, 1, 0, 0, 0, swept);
    for n in 1..=crate::types::MAX_ANSWER_SWEEPS_PER_BLOCK {
        let measured = scaled_sweep(
            <<Test as crate::Config>::WeightInfo as WeightInfo>::sweep_answers(),
            n,
        );
        let extra = answer_sweep_weight::<Test>(n)
            .max(measured)
            .saturating_sub(answer_sweep_weight::<Test>(0));
        for finalised in [0, n] {
            assert_eq!(
                charge(finalised, n),
                charge(finalised, 0).saturating_add(extra),
                "{finalised} finalisations and {n} sweeps",
            );
        }
    }
}

mod hook_weights {
    use super::Test;
    use crate::weights::{on_initialize_weight_with, WeightInfo};
    use frame_support::weights::Weight;
    struct HeavyWeights;
    /// The unsolved benches' intercept, far above the solved ones'.
    const INTERCEPT: Weight = Weight::from_parts(9_000_000_000, 9_000_000);
    impl WeightInfo for HeavyWeights {
        fn propose_job_with_payee_requirement(n: u32, e: u32, b: u32, t: u32) -> Weight {
            <() as WeightInfo>::propose_job_with_payee_requirement(n, e, b, t)
        }
        fn submit_solution_with_payee(n: u32, e: u32, s: u32) -> Weight {
            <() as WeightInfo>::submit_solution_with_payee(n, e, s)
        }
        fn register_solver() -> Weight {
            <() as WeightInfo>::register_solver()
        }
        fn deregister_solver() -> Weight {
            <() as WeightInfo>::deregister_solver()
        }
        fn register_job_spec() -> Weight {
            <() as WeightInfo>::register_job_spec()
        }
        fn propose_job(n: u32, e: u32, b: u32, t: u32) -> Weight {
            <() as WeightInfo>::propose_job(n, e, b, t)
        }
        fn submit_solution(n: u32, e: u32, s: u32) -> Weight {
            <() as WeightInfo>::submit_solution(n, e, s)
        }
        fn claim_reward() -> Weight {
            <() as WeightInfo>::claim_reward()
        }
        fn reclaim_order() -> Weight {
            <() as WeightInfo>::reclaim_order()
        }
        fn purge_result() -> Weight {
            <() as WeightInfo>::purge_result()
        }
        fn finalise_expired_orders(k: u32) -> Weight {
            <() as WeightInfo>::finalise_expired_orders(k)
        }
        fn prune_closed_orders(k: u32) -> Weight {
            <() as WeightInfo>::prune_closed_orders(k)
        }
        fn sweep_answers() -> Weight {
            // 10 ms plus database work and one extra picosecond to exercise rounding.
            Weight::from_parts(43_125_000_001, 17)
        }
        fn auto_close_unsolved(k: u32) -> Weight {
            <() as WeightInfo>::auto_close_unsolved(k)
        }
        fn finalise_unsolved_orders(k: u32) -> Weight {
            let measured = <() as WeightInfo>::finalise_unsolved_orders(k);
            INTERCEPT
                .saturating_add(measured)
                .saturating_sub(<() as WeightInfo>::finalise_unsolved_orders(0))
        }
        fn prune_unsolved_orders(k: u32) -> Weight {
            let measured = <() as WeightInfo>::prune_unsolved_orders(k);
            INTERCEPT
                .saturating_add(measured)
                .saturating_sub(<() as WeightInfo>::prune_unsolved_orders(0))
        }
        fn commit_answer() -> Weight {
            <() as WeightInfo>::commit_answer()
        }
        fn cleanup_commitments(n: u32) -> Weight {
            <() as WeightInfo>::cleanup_commitments(n)
        }
        fn submit_solution_displacement(n: u32, e: u32, s: u32) -> Weight {
            <() as WeightInfo>::submit_solution_displacement(n, e, s)
        }
        fn reveal_solution_displacement(n: u32, e: u32, s: u32) -> Weight {
            <() as WeightInfo>::reveal_solution_displacement(n, e, s)
        }
        fn reveal_solution(n: u32, e: u32, s: u32) -> Weight {
            <() as WeightInfo>::reveal_solution(n, e, s)
        }
    }
    #[test]
    fn sweep_charge_covers_the_floor_and_the_measured_share() {
        use crate::weights::{answer_sweep_weight, SubstrateWeight};
        fn check<W: WeightInfo>() {
            let hook = |n| on_initialize_weight_with::<Test, W>(0, 0, 0, 0, 0, 0, n);
            let other = hook(0).saturating_sub(answer_sweep_weight::<Test>(0));
            let full = W::sweep_answers();
            for n in [0, 1, 7, 8] {
                let share = |x: u64| (x * u64::from(n)).div_ceil(8);
                let measured = Weight::from_parts(share(full.ref_time()), share(full.proof_size()));
                let floor = answer_sweep_weight::<Test>(n);
                let charged = hook(n).saturating_sub(other);
                assert_eq!(charged, floor.max(measured), "swept {n}");
            }
        }
        check::<()>();
        check::<SubstrateWeight<Test>>();
        check::<HeavyWeights>();
        let floor = answer_sweep_weight::<Test>(8);
        let full = HeavyWeights::sweep_answers();
        assert!(full.ref_time() > floor.ref_time());
        assert!(full.proof_size() < floor.proof_size());
    }

    /// U1: the heavier unsolved intercept must be paid even on an empty pass.
    #[test]
    fn an_all_unsolved_block_is_charged_at_least_the_unsolved_benches() {
        type W = HeavyWeights;
        assert!(W::finalise_unsolved_orders(0).all_gt(W::finalise_expired_orders(0)));
        assert!(W::prune_unsolved_orders(0).all_gt(W::prune_closed_orders(0)));
        for k in 0..=8 {
            // Finalise and prune `k` unsolved orders each, one bucket visit each:
            // at least both benches' measurements, both intercepts included.
            let charged = on_initialize_weight_with::<Test, W>(0, k, 1, 0, k, 1, 0);
            let measured =
                W::finalise_unsolved_orders(k).saturating_add(W::prune_unsolved_orders(k));
            assert!(charged.all_gte(measured), "{k}: {charged:?} < {measured:?}");
        }
        // An empty block still pays one base per pass, not two.
        let empty = on_initialize_weight_with::<Test, W>(0, 0, 0, 0, 0, 0, 0);
        assert!(empty.all_lt(INTERCEPT.saturating_mul(2).saturating_add(INTERCEPT)));
    }
}

/// U1: `on_initialize` counts finalised and pruned orders by the path each
/// took and charges each its own term: one solved order and two unsolved
/// ones expiring together, then pruned together.
#[test]
fn on_initialize_charges_solved_and_unsolved_orders_by_path() {
    use crate::weights::on_initialize_weight;
    new_test_ext().execute_with(|| {
        assert_ok!(QuantumComputeMempool::register_solver(
            RuntimeOrigin::signed(2),
            MinerType::Cpu
        ));
        // Block 1: one order solved now, closing at 1 + 2; two never solved,
        // at their hard deadline 1 + 2.
        let solved = propose_single_best(1, 4, 2);
        assert_ok!(QuantumComputeMempool::submit_solution(
            RuntimeOrigin::signed(2),
            solved,
            sample_solution(),
        ));
        let unsolved = [propose_single_best(1, 2, 2), propose_single_best(3, 2, 2)];
        assert_eq!(bucket_ids(3), vec![solved, unsolved[0], unsolved[1]]);
        run_to_block(2);
        let before = NextExpiryBucket::<Test>::get();
        System::set_block_number(3);
        let charged = QuantumComputeMempool::on_initialize(3);
        let visits = NextExpiryBucket::<Test>::get() - before;
        assert_eq!(
            JobOrders::<Test>::get(solved).unwrap().status,
            OrderStatus::Expired
        );
        for id in unsolved {
            assert_eq!(
                JobOrders::<Test>::get(id).unwrap().status,
                OrderStatus::Closed
            );
        }
        assert_eq!(
            charged,
            on_initialize_weight::<Test>(1, 2, visits, 0, 0, 0, 0)
        );
        // The solved order closes when its winner claims; all three are then
        // pruned in one bucket.
        assert_ok!(QuantumComputeMempool::claim_reward(
            RuntimeOrigin::signed(2),
            solved
        ));
        assert_eq!(
            JobOrders::<Test>::get(solved).unwrap().status,
            OrderStatus::Closed
        );
        let bucket = 3 + <Test as crate::Config>::OrderRetentionBlocks::get();
        run_to_block(bucket - 1);
        let expiry_before = NextExpiryBucket::<Test>::get();
        let prune_before = crate::NextPruneBucket::<Test>::get();
        assert_eq!(prune_before, Some(bucket));
        System::set_block_number(bucket);
        let charged = QuantumComputeMempool::on_initialize(bucket);
        for id in [solved, unsolved[0], unsolved[1]] {
            assert!(JobOrders::<Test>::get(id).is_none());
        }
        let visits = NextExpiryBucket::<Test>::get() - expiry_before;
        assert_eq!(
            charged,
            on_initialize_weight::<Test>(0, 0, visits, 1, 2, 1, 0)
        );
        // The paths are priced differently, so a swapped count is caught.
        assert_ne!(
            on_initialize_weight::<Test>(1, 2, 1, 1, 2, 1, 0),
            on_initialize_weight::<Test>(2, 1, 1, 2, 1, 1, 0)
        );
    });
}

/// U1: an expiry entry naming a missing order, or one no longer `Opened`, is
/// skipped before any write and charged as unsolved, never free.
#[test]
fn a_skipped_expiry_entry_is_charged_as_unsolved_and_writes_nothing() {
    use crate::weights::on_initialize_weight;
    new_test_ext().execute_with(|| {
        let closed = propose_single_best(1, 2, 2);
        run_to_block(3);
        let record = JobOrders::<Test>::get(closed).unwrap();
        assert_eq!(record.status, OrderStatus::Closed);
        // Stale entries in bucket 5: a missing order and the closed one.
        OrdersExpiringAt::<Test>::insert(5, 999, ());
        OrdersExpiringAt::<Test>::insert(5, closed, ());
        run_to_block(4);
        let counter = crate::CommitmentCleanupCounter::<Test>::get();
        System::reset_events();
        let before = NextExpiryBucket::<Test>::get();
        System::set_block_number(5);
        let charged = QuantumComputeMempool::on_initialize(5);
        let visits = NextExpiryBucket::<Test>::get() - before;
        assert!(bucket_ids(5).is_empty(), "both entries are consumed");
        assert_eq!(
            charged,
            on_initialize_weight::<Test>(0, 2, visits, 0, 0, 0, 0)
        );
        // Nothing else was written: no record, no event, no queue push.
        assert!(JobOrders::<Test>::get(999).is_none());
        assert_eq!(JobOrders::<Test>::get(closed).unwrap(), record);
        assert!(System::events().is_empty());
        assert_eq!(crate::CommitmentCleanupCounter::<Test>::get(), counter);
    });
}

/// U1 (kimi R9): a prune entry naming a missing order, or one not `Closed`,
/// still costs its reads, so it is charged as unsolved, never free.
#[test]
fn a_stale_prune_entry_is_charged_as_unsolved() {
    use crate::weights::on_initialize_weight;
    new_test_ext().execute_with(|| {
        let open = propose_single_best(1, 50, 2);
        assert_eq!(
            JobOrders::<Test>::get(open).unwrap().status,
            OrderStatus::Opened
        );
        crate::OrdersPrunableAt::<Test>::insert(4, 999, ());
        crate::OrdersPrunableAt::<Test>::insert(4, open, ());
        crate::NextPruneBucket::<Test>::put(4);
        run_to_block(3);
        let before = NextExpiryBucket::<Test>::get();
        System::set_block_number(4);
        let charged = QuantumComputeMempool::on_initialize(4);
        let visits = NextExpiryBucket::<Test>::get() - before;
        assert!(crate::OrdersPrunableAt::<Test>::iter_key_prefix(4)
            .next()
            .is_none());
        assert_eq!(
            JobOrders::<Test>::get(open).unwrap().status,
            OrderStatus::Opened
        );
        assert_eq!(
            charged,
            on_initialize_weight::<Test>(0, 0, visits, 0, 2, 1, 0)
        );
    });
}

/// U1: with no solved order pruned, the hand floor is the floor of the bucket
/// visits alone, and the prune term is the larger of it and the measured side
/// (unsolved slope and visits), so the visits are never priced below it.
#[test]
fn the_prune_floor_prices_bucket_visits_with_no_solved_order() {
    use crate::weights::{closed_order_pruning_weight, on_initialize_weight, WeightInfo};
    use frame_support::weights::Weight;
    type W = <Test as crate::Config>::WeightInfo;
    let db = <Test as frame_system::Config>::DbWeight::get();
    // The finalise part with nothing finalised and no expiry bucket visited.
    let finalise = W::finalise_expired_orders(0)
        .max(W::finalise_unsolved_orders(0))
        .saturating_add(db.reads_writes(1, 1))
        .saturating_add(crate::weights::answer_sweep_weight::<Test>(0))
        .saturating_add(Weight::from_parts(50_000_000, 5_000));
    for pb in 1..=u64::from(crate::types::MAX_PRUNED_ORDERS_PER_BLOCK) {
        for unsolved in [0, 1, 8] {
            let prune =
                on_initialize_weight::<Test>(0, 0, 0, 0, unsolved, pb, 0).saturating_sub(finalise);
            let floor = closed_order_pruning_weight::<Test>(0, pb);
            let measured = W::prune_closed_orders(0)
                .max(W::prune_unsolved_orders(0))
                .saturating_add(
                    W::prune_unsolved_orders(unsolved).saturating_sub(W::prune_unsolved_orders(0)),
                )
                .saturating_add(db.reads(pb))
                .saturating_add(Weight::from_parts(0, 5_000 * pb));
            assert!(prune.all_gte(floor), "({unsolved}, {pb})");
            assert_eq!(prune, measured.max(floor), "({unsolved}, {pb})");
        }
    }
}

mod answer_retention {
    use super::*;
    use crate::types::{ANSWER_RETENTION_BLOCKS, MAX_ANSWER_SWEEPS_PER_BLOCK};

    fn register() {
        assert_ok!(QuantumComputeMempool::register_solver(
            RuntimeOrigin::signed(2),
            MinerType::Cpu
        ));
    }

    fn solved(proposer: AccountId) -> u64 {
        let id = propose_single_best(proposer, 10, 2);
        assert_ok!(QuantumComputeMempool::submit_solution(
            RuntimeOrigin::signed(2),
            id,
            sample_solution()
        ));
        id
    }

    fn readable(id: u64) -> bool {
        OrderSolutions::<Test>::get(id, 2).is_some_and(|s| s.solutions == sample_solution())
    }

    #[test]
    fn missing_queue_entries_use_the_same_budget_and_do_not_block_later_answers() {
        new_test_ext().execute_with(|| {
            register();
            let id = solved(1);
            let cap = u64::from(MAX_ANSWER_SWEEPS_PER_BLOCK);
            crate::AnswerCleanupCounter::<Test>::put(crate::types::CleanupQueueCounter {
                insert: cap + 1,
                delete: 0,
            });
            run_to_block(2);
            assert_eq!(crate::AnswerCleanupCounter::<Test>::get().delete, cap);
            run_to_block(3);
            assert_eq!(
                crate::AnswerCleanupQueue::<Test>::get(cap + 1).unwrap().0,
                id
            );
            run_to_block(3 + u64::from(ANSWER_RETENTION_BLOCKS));
            assert!(!readable(id));
        });
    }

    #[test]
    fn unsolved_orders_do_not_queue_answers() {
        new_test_ext().execute_with(|| {
            let id = propose_single_best(1, 10, 2);
            run_to_block(11);
            assert_eq!(
                JobOrders::<Test>::get(id).unwrap().status,
                OrderStatus::Closed
            );
            assert!(!crate::AnswerCleanupCounter::<Test>::exists());
            assert_eq!(crate::AnswerCleanupQueue::<Test>::iter_keys().count(), 0);
        });
    }

    #[test]
    fn the_window_starts_at_finalisation_and_settlement_does_not_change_it() {
        assert_eq!(ANSWER_RETENTION_BLOCKS, 100);
        for claim_at in [None, Some(3), Some(50)] {
            new_test_ext().execute_with(|| {
                register();
                let id = solved(1);
                run_to_block(3);
                assert_eq!(
                    JobOrders::<Test>::get(id).unwrap().status,
                    OrderStatus::Expired
                );
                assert!(readable(id));
                assert!(!crate::OrderRowOwners::<Test>::contains_key(id));
                assert!(!crate::NextSubmissionSeq::<Test>::contains_key(id));
                assert_eq!(crate::OrderAnswers::<Test>::iter_prefix(id).count(), 0);
                if let Some(at) = claim_at {
                    run_to_block(at);
                    assert_ok!(QuantumComputeMempool::claim_reward(
                        RuntimeOrigin::signed(4),
                        id
                    ));
                    assert!(readable(id));
                }
                let due = 3 + u64::from(ANSWER_RETENTION_BLOCKS);
                run_to_block(due - 1);
                assert!(readable(id));
                // The mock prunes closed orders after only 20 blocks.
                assert_eq!(JobOrders::<Test>::contains_key(id), claim_at.is_none());
                run_to_block(due);
                assert!(!OrderSolutions::<Test>::contains_key(id, 2));
                if claim_at.is_none() {
                    assert_eq!(
                        JobOrders::<Test>::get(id).unwrap().status,
                        OrderStatus::Expired
                    );
                    assert_ok!(QuantumComputeMempool::claim_reward(
                        RuntimeOrigin::signed(4),
                        id
                    ));
                    assert!(!OrderSolutions::<Test>::contains_key(id, 2));
                }
            });
        }
    }

    #[test]
    fn a_late_finalisation_gets_the_full_window() {
        new_test_ext().execute_with(|| {
            register();
            let ids: Vec<_> = (0..9).map(|i| solved(if i < 8 { 1 } else { 4 })).collect();
            run_to_block(3);
            assert!(ids.iter().copied().all(readable));
            let late: Vec<_> = ids
                .iter()
                .copied()
                .filter(|id| JobOrders::<Test>::get(id).unwrap().status == OrderStatus::Opened)
                .collect();
            assert_eq!(late.len(), 1);
            let due = 3 + u64::from(ANSWER_RETENTION_BLOCKS);
            run_to_block(due - 1);
            assert!(ids.iter().copied().all(readable));
            run_to_block(due);
            for &id in &ids {
                assert_eq!(readable(id), id == late[0]);
            }
            run_to_block(due + 1);
            assert!(!readable(late[0]));
        });
    }

    #[test]
    fn lazy_claim_overflow_is_swept_eight_at_a_time_in_finalisation_order() {
        assert_eq!(MAX_ANSWER_SWEEPS_PER_BLOCK, 8);
        let mut ext = new_test_ext();
        let ids = ext.execute_with(|| {
            register();
            let ids: Vec<_> = (0..9).map(|i| solved(if i < 8 { 1 } else { 4 })).collect();
            // Skip the expiry hook. All nine finalise in the same block.
            System::set_block_number(9);
            for &id in ids.iter().rev() {
                assert_ok!(QuantumComputeMempool::claim_reward(
                    RuntimeOrigin::signed(4),
                    id
                ));
                assert!(readable(id));
            }
            ids
        });
        ext.commit_all().unwrap();
        ext.execute_with(|| {
            let due = 9 + u64::from(ANSWER_RETENTION_BLOCKS);
            run_to_block(due - 1);
            assert!(ids.iter().copied().all(readable));
            System::set_block_number(due);
            let charged = QuantumComputeMempool::on_initialize(due);
            assert_eq!(
                charged,
                crate::weights::on_initialize_weight::<Test>(
                    0,
                    0,
                    1, // The ordinary expiry scan visits the current block.
                    0,
                    0,
                    0,
                    MAX_ANSWER_SWEEPS_PER_BLOCK
                )
            );
            assert!(readable(ids[0]));
            assert!(ids[1..].iter().all(|&id| !readable(id)));
            run_to_block(due + 1);
            assert!(!readable(ids[0]));
        });
    }
}

/// Inserts `count` open orders with ids from `first`, copies of order 0 (which the caller
/// proposed), plus `stale` index keys after them that have no order behind them.
fn seed_open_orders(first: u64, count: u64, stale: u64) {
    let template = JobOrders::<Test>::get(0).unwrap();
    for id in first..first + count {
        JobOrders::<Test>::insert(id, template.clone());
        OpenOrders::<Test>::insert(id, ());
    }
    for id in first + count..first + count + stale {
        OpenOrders::<Test>::insert(id, ());
    }
}

fn propose_order_zero() {
    let spec_id = register_spec();
    assert_ok!(QuantumComputeMempool::propose_job(
        RuntimeOrigin::signed(1),
        spec_id,
        sample_params(),
        100,
        JobMode::Open,
        RewardResolution::SingleBest,
        10,
        5,
        ResultDelivery::OnChainOnly,
    ));
}

/// R4 (Aeon QUIP-15, residual R7): a page reads at most `MAX_OPEN_ORDER_PAGE` keys, whatever
/// `limit` asks for.
#[test]
fn open_order_ids_caps_the_page() {
    new_test_ext().execute_with(|| {
        propose_order_zero();
        seed_open_orders(1, 1_500, 0);
        crate::OPEN_ORDER_DECODES.with(|count| count.set(0));
        let page = QuantumComputeMempool::open_order_ids(None, u32::MAX);
        let decodes = crate::OPEN_ORDER_DECODES.with(|count| count.get());
        assert_eq!(page.ids.len(), crate::types::MAX_OPEN_ORDER_PAGE as usize);
        assert_eq!(decodes, crate::types::MAX_OPEN_ORDER_PAGE as usize);
        assert_eq!(page.next, page.ids.last().copied());
        let empty = QuantumComputeMempool::open_order_ids(None, 0);
        assert_eq!(
            empty,
            crate::types::OpenOrderPage {
                ids: vec![],
                next: None
            }
        );
    });
}

/// Pages follow `OpenOrders` storage order, continue from `next` (also past pages of stale keys
/// only), and together return every live order exactly once.
#[test]
fn open_order_ids_pages_cover_every_live_order_in_storage_order() {
    new_test_ext().execute_with(|| {
        propose_order_zero();
        seed_open_orders(1, 40, 25);
        let expected: Vec<u64> = OpenOrders::<Test>::iter_keys()
            .filter(|id| JobOrders::<Test>::contains_key(id))
            .collect();
        assert_eq!(expected.len(), 41);

        let mut seen = Vec::new();
        let mut cursor = None;
        let mut pages = 0;
        let mut empty_but_continued = false;
        loop {
            let page = QuantumComputeMempool::open_order_ids(cursor, 3);
            pages += 1;
            assert!(page.ids.len() <= 3);
            empty_but_continued |= page.ids.is_empty() && page.next.is_some();
            seen.extend(page.ids);
            match page.next {
                Some(next) => cursor = Some(next),
                None => break,
            }
            assert!(pages <= 66 / 3 + 2, "the pages do not terminate");
        }
        assert_eq!(seen, expected, "storage order, every live order once");
        assert!(empty_but_continued, "a page of stale keys still continues");
    });
}

/// `next: None` means exhausted: a page that read fewer keys than its `limit` has no cursor, and a
/// full page has one. 7 keys in pages of 5: one full page, then a short one with `next: None`.
#[test]
fn open_order_ids_a_short_page_ends_the_walk() {
    new_test_ext().execute_with(|| {
        propose_order_zero();
        seed_open_orders(1, 6, 0);
        assert_eq!(OpenOrders::<Test>::iter_keys().count(), 7);
        let first = QuantumComputeMempool::open_order_ids(None, 5);
        assert_eq!(first.ids.len(), 5);
        assert!(first.next.is_some(), "a full page has a cursor");
        let last = QuantumComputeMempool::open_order_ids(first.next, 5);
        assert_eq!(last.ids.len(), 2);
        assert_eq!(last.next, None, "a short page ends the walk");
    });
}

/// The encoded size of order `id`, as the page counts it.
fn encoded_order_len(id: u64) -> u32 {
    use codec::Encode;
    JobOrders::<Test>::get(id)
        .expect("the order exists")
        .encode()
        .len() as u32
}

/// A page stops on its byte budget before `limit`: with a budget of three orders' bytes it reads
/// exactly three keys, and its cursor is the last key read. Walking on in such pages covers every
/// live order once, in storage order, and the last page ends the walk.
#[test]
fn open_order_ids_stops_on_its_byte_budget_and_continues() {
    new_test_ext().execute_with(|| {
        propose_order_zero();
        seed_open_orders(1, 20, 0);
        let order = encoded_order_len(1);
        let budget = 3 * order;
        let keys: Vec<u64> = OpenOrders::<Test>::iter_keys().collect();
        let first = QuantumComputeMempool::open_order_ids_within(None, 1_000, budget);
        assert_eq!(first.ids, keys[..3], "three orders' bytes end the page");
        assert_eq!(first.next, Some(keys[2]), "the cursor is the last key read");

        let mut seen = first.ids.clone();
        let mut cursor = first.next;
        let mut pages = 1;
        while let Some(next) = cursor {
            let page = QuantumComputeMempool::open_order_ids_within(Some(next), 1_000, budget);
            assert!(
                page.ids.len() <= 3,
                "a page reads at most its budget plus one order"
            );
            seen.extend(page.ids);
            cursor = page.next;
            pages += 1;
            assert!(pages <= 21, "the pages do not terminate");
        }
        assert_eq!(seen, keys, "every live order once, in storage order");
    });
}

/// The byte budget bounds what a page reads, however large `limit` is: with 2,000 orders, a page
/// with `limit` 1,000 and a budget of four orders' bytes proves exactly its four keys, their orders
/// and the block number. Without the budget, the same call reads 1,000 orders.
#[test]
fn open_order_ids_the_byte_budget_bounds_the_page_proof() {
    use codec::Encode;
    let mut ext = new_test_ext();
    let budget = ext.execute_with(|| {
        propose_order_zero();
        seed_open_orders(1, 2_000, 0);
        4 * encoded_order_len(1)
    });
    ext.commit_all().unwrap();
    let (page, proof) =
        ext.execute_and_prove(|| QuantumComputeMempool::open_order_ids_within(None, 1_000, budget));
    assert_eq!(page.ids.len(), 4, "four orders' bytes end the page");
    let (_, reference) = ext.execute_and_prove(|| {
        frame_system::Pallet::<Test>::block_number();
        for order_id in OpenOrders::<Test>::iter_keys().take(4) {
            JobOrders::<Test>::get(order_id);
        }
    });
    let (_, unbudgeted) = ext
        .execute_and_prove(|| QuantumComputeMempool::open_order_ids_within(None, 1_000, u32::MAX));
    println!(
        "budgeted page proof {} B (reference {} B); without the budget {} B",
        proof.encoded_size(),
        reference.encoded_size(),
        unbudgeted.encoded_size()
    );
    assert_eq!(
        proof.encoded_size(),
        reference.encoded_size(),
        "the budgeted page reads exactly its four keys and their orders"
    );
    assert!(
        unbudgeted.encoded_size() > 10 * proof.encoded_size(),
        "the control: without the budget the page reads far more"
    );
}

/// The public call stops on `MAX_OPEN_ORDER_PAGE_BYTES` (2 MiB). The mock bounds orders to a few
/// hundred bytes, so each order's stored value is padded to about 700 KiB after its encoding. The
/// page counts the raw value's length, and decoding reads the order and ignores the padding. Three
/// such orders reach 2 MiB, so the page ends after the third with a cursor, though `limit` is 1,000.
#[test]
fn open_order_ids_stops_on_two_mib_of_order_bytes() {
    use codec::Encode;
    new_test_ext().execute_with(|| {
        propose_order_zero();
        seed_open_orders(1, 4, 0);
        let keys: Vec<u64> = OpenOrders::<Test>::iter_keys().collect();
        for &id in &keys {
            let mut raw = JobOrders::<Test>::get(id)
                .expect("the order exists")
                .encode();
            raw.resize(raw.len() + 700 * 1024, 0);
            sp_io::storage::set(&JobOrders::<Test>::hashed_key_for(id), &raw);
            assert!(
                JobOrders::<Test>::get(id).is_some(),
                "the padded order still decodes"
            );
        }
        let page = QuantumComputeMempool::open_order_ids(None, 1_000);
        assert_eq!(
            page.ids,
            keys[..3],
            "2 MiB of order bytes end the page after three orders"
        );
        assert_eq!(page.next, Some(keys[2]), "the cursor is the last key read");
        let rest = QuantumComputeMempool::open_order_ids(page.next, 1_000);
        assert_eq!(rest.ids, keys[3..], "the walk continues past the budget");
        assert_eq!(rest.next, None);
    });
}

/// The public call uses `MAX_OPEN_ORDER_PAGE_BYTES`.
#[test]
fn open_order_ids_uses_the_page_byte_budget() {
    new_test_ext().execute_with(|| {
        propose_order_zero();
        seed_open_orders(1, 30, 5);
        for limit in [1, 7, 1_000] {
            assert_eq!(
                QuantumComputeMempool::open_order_ids(None, limit),
                QuantumComputeMempool::open_order_ids_within(
                    None,
                    limit,
                    crate::types::MAX_OPEN_ORDER_PAGE_BYTES
                ),
            );
        }
        assert_eq!(crate::types::MAX_OPEN_ORDER_PAGE_BYTES, 2 * 1024 * 1024);
    });
}

/// A cursor whose order has gone still continues, from its storage key.
#[test]
fn open_order_ids_continues_from_a_removed_cursor() {
    new_test_ext().execute_with(|| {
        propose_order_zero();
        seed_open_orders(1, 9, 0);
        let first = QuantumComputeMempool::open_order_ids(None, 4);
        let cursor = first.next.unwrap();
        let expected = QuantumComputeMempool::open_order_ids(Some(cursor), 100).ids;
        OpenOrders::<Test>::remove(cursor);
        JobOrders::<Test>::remove(cursor);
        assert_eq!(
            QuantumComputeMempool::open_order_ids(Some(cursor), 100).ids,
            expected
        );
        assert!(!expected.is_empty());
    });
}

/// The read is O(limit): the storage proof for a 10-key page out of 10,000 open orders stays
/// small. Enumerating every key, as API version 1 did, touches all 10,000.
#[test]
fn open_order_ids_reads_are_bounded_by_limit_not_orders() {
    use codec::Encode;
    let mut ext = new_test_ext();
    ext.execute_with(|| {
        propose_order_zero();
        seed_open_orders(1, 10_000, 0);
    });
    ext.commit_all().unwrap();
    let (page, proof) = ext.execute_and_prove(|| QuantumComputeMempool::open_order_ids(None, 10));
    assert_eq!(page.ids.len(), 10);
    let size = proof.encoded_size();
    assert!(
        size < 64 * 1024,
        "page proof is {size} bytes; the read is not O(limit)"
    );
    // The page's reads, not just O(limit): the proof equals that of reading the first 10 keys,
    // their 10 orders and the block number by hand. A hidden read of 3 or more extra keys makes it
    // larger; one or two extra keys can sit in trie nodes the page has already proved, so equal
    // proof sizes don't show the exact count of keys read.
    let (_, reference) = ext.execute_and_prove(|| {
        frame_system::Pallet::<Test>::block_number();
        for order_id in OpenOrders::<Test>::iter_keys().take(10) {
            JobOrders::<Test>::get(order_id);
        }
    });
    assert_eq!(
        size,
        reference.encoded_size(),
        "the page reads more than its 10 keys and their orders"
    );
}
