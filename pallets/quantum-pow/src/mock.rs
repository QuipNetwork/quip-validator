use crate as pallet_quantum_pow;
use frame_support::{
    derive_impl, parameter_types,
    traits::{ConstU128, ConstU32},
};
use sp_runtime::BuildStorage;

type Block = frame_system::mocking::MockBlock<Test>;
type Balance = u128;

#[frame_support::runtime]
mod runtime {
    #[runtime::runtime]
    #[runtime::derive(
        RuntimeCall,
        RuntimeEvent,
        RuntimeError,
        RuntimeOrigin,
        RuntimeFreezeReason,
        RuntimeHoldReason,
        RuntimeSlashReason,
        RuntimeLockId,
        RuntimeTask,
        RuntimeViewFunction
    )]
    pub struct Test;

    #[runtime::pallet_index(0)]
    pub type System = frame_system::Pallet<Test>;

    #[runtime::pallet_index(1)]
    pub type Balances = pallet_balances::Pallet<Test>;

    #[runtime::pallet_index(2)]
    pub type QuantumPow = pallet_quantum_pow::Pallet<Test>;
    #[runtime::pallet_index(3)]
    pub type EmissionController = pallet_emission_controller::Pallet<Test>;
}

#[derive_impl(frame_system::config_preludes::TestDefaultConfig)]
impl frame_system::Config for Test {
    type Block = Block;
    type AccountData = pallet_balances::AccountData<Balance>;
    // TestDefaultConfig sets `DbWeight = ()`, making every read/write cost
    // zero — weight assertions would compare `0 == 0` and pass regardless
    // of storage accounting. Real per-op costs make them meaningful.
    type DbWeight = frame_support::weights::constants::RocksDbWeight;
}

impl pallet_balances::Config for Test {
    type MaxLocks = ConstU32<50>;
    type MaxReserves = ConstU32<8>;
    type ReserveIdentifier = [u8; 8];
    type Balance = Balance;
    type RuntimeEvent = RuntimeEvent;
    type DustRemoval = ();
    type ExistentialDeposit = ConstU128<1>;
    type AccountStore = System;
    type WeightInfo = ();
    type FreezeIdentifier = RuntimeFreezeReason;
    type MaxFreezes = ConstU32<0>;
    type RuntimeHoldReason = RuntimeHoldReason;
    type RuntimeFreezeReason = RuntimeFreezeReason;
    type DoneSlashHandler = ();
}

parameter_types! {
    // Large enough for the 24-node, 76-edge z12 Zephyr fixture the family
    // tests register.
    pub static MaxNodes: u32 = 32;
    pub static MaxEdges: u32 = 128;
    pub const MaxSolutions: u32 = 8;
    pub const MinNodes: u32 = 2;
    pub const EpochLength: u64 = 20;
    pub const MinerDeposit: Balance = 100;
    pub const BlockReward: Balance = 50;
    pub const MinBlockReward: Balance = 1;
    pub const MaxBlockReward: Balance = 1_000;
    pub const TargetProofBlocks: u32 = 100;
    pub const MinTargetProofBlocks: u32 = 80;
    pub const MaxTargetProofBlocks: u32 = 400;
    pub const MaxProofsPerBlock: u32 = 8;
    pub static MaxProofSubmittersPerBlock: u32 = 12;
    pub const MaxAllowedValues: u32 = 32;
    pub const PowFamilies: &'static [pallet_quantum_pow::Contract] =
        quantum_validation::families::CONTRACTS;
}

frame_support::parameter_types! {
    pub const PotId: frame_support::PalletId = frame_support::PalletId(*b"qp/emiss");
}
pub struct Clock;
impl frame_support::traits::UnixTime for Clock {
    fn now() -> core::time::Duration {
        core::time::Duration::from_secs(System::block_number())
    }
}
impl pallet_emission_controller::Config for Test {
    type RuntimeEvent = RuntimeEvent;
    type Currency = Balances;
    type Clock = Clock;
    type Unit = ConstU128<1_000_000_000_000>;
    type AnnualEmission = ConstU128<
        {
            pallet_emission_controller::CONTROLLER_ANNUAL_EMISSION_QUIP
                .saturating_mul(1_000_000_000_000)
        },
    >;
    type PotId = PotId;
    type MaxSubnets = ConstU32<32>;
    type WeightInfo = ();
}
impl pallet_quantum_pow::Config for Test {
    type RewardPayment = pallet_emission_controller::SubnetRewards<Test, 0>;
    type RuntimeEvent = RuntimeEvent;
    type Currency = Balances;
    type MaxNodes = MaxNodes;
    type MaxEdges = MaxEdges;
    type MaxSolutions = MaxSolutions;
    type MinNodes = MinNodes;
    type EpochLength = EpochLength;
    type MinerDeposit = MinerDeposit;
    type BlockReward = BlockReward;
    type MinBlockReward = MinBlockReward;
    type MaxBlockReward = MaxBlockReward;
    type AdminOrigin = frame_system::EnsureRoot<u64>;
    type TargetProofBlocks = TargetProofBlocks;
    type MinTargetProofBlocks = MinTargetProofBlocks;
    type MaxTargetProofBlocks = MaxTargetProofBlocks;
    type MaxProofsPerBlock = MaxProofsPerBlock;
    type MaxProofSubmittersPerBlock = MaxProofSubmittersPerBlock;
    type MaxAllowedValues = MaxAllowedValues;
    type CurveCEasyMilli = ConstU32<700>;
    type CurveCKneeMilli = ConstU32<725>;
    type CurveCHardMilli = ConstU32<750>;
    // Every canonical family is admissible under test; production runtimes
    // list none until a family is promoted.
    type PowFamilies = PowFamilies;
    type WeightInfo = ();
}

pub fn new_test_ext() -> sp_io::TestExternalities {
    let mut storage = frame_system::GenesisConfig::<Test>::default()
        .build_storage()
        .unwrap();

    pallet_balances::GenesisConfig::<Test> {
        // Account 3 is funded so tests can use a miner whose puzzle ground
        // state sits below the energy curve (accounts 1 and 2 happen to map to
        // puzzles easier than the curve's easy cap).
        balances: vec![
            (1, 1_000_000),
            (2, 1_000_000),
            (3, 1_000_000),
            (EmissionController::pot(0), 1_000_000_000),
        ],
        dev_accounts: None,
    }
    .assimilate_storage(&mut storage)
    .unwrap();

    let mut ext: sp_io::TestExternalities = storage.into();
    ext.execute_with(|| {
        System::set_block_number(1);
        // Mirror production: on_initialize at block 1 captures
        // parent_hash() (== block_hash(0)) into LastProofBlockHash so
        // nonce derivation has a stable seed before any proof has won.
        // Without this, tests would see LastProofBlockHash == zero while
        // production sees block_hash(0).
        use frame_support::traits::Hooks;
        QuantumPow::on_initialize(1);
    });
    ext
}
