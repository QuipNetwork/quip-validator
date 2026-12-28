// SPDX-License-Identifier: AGPL-3.0-only
// See LICENSE in the repository root for the full license text.

// Substrate and Polkadot dependencies
use alloc::vec::Vec;
use codec::{Decode, DecodeWithMemTracking, Encode, MaxEncodedLen};
use frame_support::{
    derive_impl,
    dispatch::{DispatchClass, DispatchInfo, PostDispatchInfo},
    parameter_types,
    traits::{ConstBool, ConstU128, ConstU32, ConstU64, ConstU8, InstanceFilter},
    weights::{
        constants::{RocksDbWeight, WEIGHT_REF_TIME_PER_SECOND},
        ConstantMultiplier, Weight,
    },
};
use frame_system::limits::{BlockLength, BlockWeights};
use pallet_transaction_payment::{
    FungibleAdapter, Multiplier, OnChargeTransaction, TargetedFeeAdjustment, TxCreditHold,
};
use sp_runtime::{
    traits::{BlakeTwo256, ConvertInto, One, OpaqueKeys},
    transaction_validity::TransactionValidityError,
    FixedPointNumber, FixedU128, Perbill, Perquintill,
};
use sp_version::RuntimeVersion;

use pallet_xqvm::WeightInfo as _;

// Local module imports
use super::{
    AccountId, Address, Babe, Balance, Balances, Block, BlockNumber, BoxedSessionKeys,
    EthExtraImpl, Hash, Nonce, OriginCaller, PalletInfo, Runtime, RuntimeCall, RuntimeEvent,
    RuntimeFreezeReason, RuntimeHoldReason, RuntimeOrigin, RuntimeTask, Session, SessionKeys,
    Signature, System, Timestamp, EXISTENTIAL_DEPOSIT, MICRO_UNIT, MILLI_UNIT, SLOT_DURATION, UNIT,
    VERSION,
};
use crate::weights::{BlockExecutionWeight, ExtrinsicBaseWeight};

const NORMAL_DISPATCH_RATIO: Perbill = Perbill::from_percent(75);
/// Block length limits per dispatch class (QUI-2548); see `RuntimeBlockLength`.
pub const NORMAL_BLOCK_LENGTH: u32 = 3 * 1024 * 1024 + 512 * 1024;
pub const OPERATIONAL_BLOCK_LENGTH: u32 = 3 * 1024 * 1024 + 768 * 1024;
pub const MANDATORY_BLOCK_LENGTH: u32 = 5 * 1024 * 1024;
pub(crate) const AVERAGE_ON_INITIALIZE_RATIO: Perbill = Perbill::from_percent(10);

parameter_types! {
    pub const BlockHashCount: BlockNumber = 2400;
    pub const Version: RuntimeVersion = VERSION;

    /// We allow for 2 seconds of compute with a 6 second average block time.
    pub RuntimeBlockWeights: BlockWeights = {
        let max_block = Weight::from_parts(2u64 * WEIGHT_REF_TIME_PER_SECOND, u64::MAX);
        let normal_max = NORMAL_DISPATCH_RATIO * max_block;

        BlockWeights::builder()
            .base_block(BlockExecutionWeight::get())
            .for_class(DispatchClass::all(), |weights| {
                weights.base_extrinsic = ExtrinsicBaseWeight::get();
            })
            .for_class(DispatchClass::Normal, |weights| {
                weights.max_total = Some(normal_max);
            })
            .for_class(DispatchClass::Operational, |weights| {
                weights.max_total = Some(max_block);
                weights.reserved = Some(max_block - normal_max);
            })
            .avg_block_initialization(AVERAGE_ON_INITIALIZE_RATIO)
            .build_or_panic()
    };
    /// Block length per dispatch class (QUI-2548, owner decision of
    /// 2026-11-25, `dec_20261125_205850_2d4af7ff`): Normal 3.5 MiB,
    /// Operational 3.75 MiB, Mandatory 5 MiB. `CheckWeight` admits an
    /// extrinsic only while the block's total charged length stays within its
    /// class's limit. Since QUI-2790 E3 an extrinsic is charged its encoded
    /// length or what its decode counts, whichever is larger, so the limit
    /// bounds a block's decoded calls as well as its bytes, and no signed
    /// extrinsic -- Normal, or an Operational one such as `set_code` or a
    /// council `propose` that is included even when its dispatch fails --
    /// carries a payload in the 8 MiB allocator order
    /// (over 4 MiB), which an importer could not hold next to the VM budget
    /// (see [`VM_BLOCK_RESIDENCY`]). Operational keeps 0.25 MiB above Normal in
    /// reserve; Mandatory (inherents only) keeps the previous 5 MiB. A runtime
    /// upgrade fits with 2.3 MB to spare: it is a 2/3 Foundation motion, and
    /// the extrinsic carrying the code is a member's Operational
    /// `Foundation::propose` of `dispatch_as_root(set_code)` (1,589,929 B with
    /// the 1,588,212-B Wasm when measured).
    ///
    /// Length limits with hybrid signatures (Hacken WP2 F-2026-20527): the Normal class
    /// allows 3,670,016 bytes (`NORMAL_BLOCK_LENGTH`). A signed hybrid transfer is 1,722 bytes
    /// (the signing fixture; its charged length is its encoded length), so about 2,131 fit one
    /// block: block length, not weight, is the binding resource. 1,660 bytes of each
    /// transaction are the H4 envelope (929-byte public key + 731-byte signature), a residual
    /// of the H4 scheme. Length is priced by `TransactionByteFee`; both numbers are pinned by
    /// tests (`length_limits_with_hybrid_signatures_are_pinned`).
    pub RuntimeBlockLength: BlockLength = BlockLength::builder()
        .max_length(MANDATORY_BLOCK_LENGTH)
        .modify_max_length_for_class(frame_support::dispatch::DispatchClass::Normal, |len| {
            *len = NORMAL_BLOCK_LENGTH;
        })
        .modify_max_length_for_class(
            frame_support::dispatch::DispatchClass::Operational,
            |len| {
                *len = OPERATIONAL_BLOCK_LENGTH;
            },
        )
        .build();
    pub const SS58Prefix: u8 = 42;
}

/// Stable error shared by all runtime-upgrade entry points.
pub const RUNTIME_IDENTITY_MISMATCH: &str = "Runtime spec_name does not match this network";

/// Emergency upgrades may bypass version ordering, but not network identity.
pub struct NetworkIdentityGuard;
impl frame_system::SetCode<Runtime> for NetworkIdentityGuard {
    fn set_code(code: Vec<u8>) -> frame_support::dispatch::DispatchResult {
        let version = sp_io::misc::runtime_version(&code)
            .and_then(|v| sp_version::RuntimeVersion::decode(&mut &v[..]).ok());
        // Match FRAME's exemption for the SDK kitchensink benchmark candidate.
        #[cfg(all(feature = "runtime-benchmarks", not(test)))]
        core::hint::black_box(version);
        #[cfg(not(all(feature = "runtime-benchmarks", not(test))))]
        if version.is_some_and(|version| version.spec_name != crate::VERSION.spec_name) {
            return Err(sp_runtime::DispatchError::Other(RUNTIME_IDENTITY_MISMATCH));
        }
        // Preserve the unchecked path's existing behavior when extraction fails.
        <() as frame_system::SetCode<Runtime>>::set_code(code)
    }
}

/// The default types are being injected by [`derive_impl`](`frame_support::derive_impl`) from
/// [`SoloChainDefaultConfig`](`struct@frame_system::config_preludes::SolochainDefaultConfig`),
/// but overridden as needed.
#[derive_impl(frame_system::config_preludes::SolochainDefaultConfig)]
impl frame_system::Config for Runtime {
    /// The block type for the runtime.
    type Block = Block;
    // Only the session-key cutoff. Runtime 121's XQVM admission pause
    // (`e40cfba`) is lifted: program storage is open on every path and
    // pallet-xqvm's own admission checks decide (see `xqvm_admission`).
    type BaseCallFilter = session_keys::SessionKeyCallFilter;
    /// Block & extrinsics weights: base values and limits.
    type BlockWeights = RuntimeBlockWeights;
    /// The maximum length of a block (in bytes).
    type BlockLength = RuntimeBlockLength;
    /// The identifier used to distinguish between accounts.
    type AccountId = AccountId;
    /// The type for storing how many extrinsics an account has signed.
    type Nonce = Nonce;
    /// The type for hashing blocks and tries.
    type Hash = Hash;
    /// Maximum number of block number to block hash mappings to keep (oldest pruned first).
    type BlockHashCount = BlockHashCount;
    /// The weight of database operations that the runtime can invoke.
    type DbWeight = RocksDbWeight;
    /// Version of the runtime.
    type Version = Version;
    /// The data to be stored in an account.
    type AccountData = pallet_balances::AccountData<Balance>;
    /// This is used as an identifier of the chain. 42 is the generic substrate prefix.
    type SS58Prefix = SS58Prefix;
    type MaxConsumers = frame_support::traits::ConstU32<16>;
    type OnSetCode = NetworkIdentityGuard;
    type PostInherents = election::RestartZeroWeightSnapshot;
    /// The transaction extensions' weights and `decode_extrinsic`, which `CheckWeight` books for
    /// every extrinsic since stable2612 (#14359): the runtime's own table, regenerated by the
    /// bench-bot (a placeholder equal to the SDK's `()` until then).
    type ExtensionsWeightInfo = crate::weights::frame_system_extensions::WeightInfo<Runtime>;
}

parameter_types! {
    // BABE epochs are defined in slots. One epoch is one staking session (ShouldEndSession = Babe),
    // so six sessions give a 24h mainnet era or a 6h testnet era.
    pub const EpochDuration: u64 = crate::network_params::EPOCH_DURATION_SLOTS;
    pub const ExpectedBlockTime: u64 = SLOT_DURATION;
}

impl pallet_babe::Config for Runtime {
    type EpochDuration = EpochDuration;
    type ExpectedBlockTime = ExpectedBlockTime;
    type EpochChangeTrigger = pallet_babe::ExternalTrigger;
    // Aeon QUIP-22 and Hacken WP2 F-2026-20545: BABE refuses blocks from validators that
    // session disabled.
    type DisabledValidators = Session;
    type WeightInfo = slashing::EquivocationWeights;
    type MaxAuthorities = ConstU32<64>;
    type MaxNominators = election::MaxBackersPerWinnerFinal;
    type KeyOwnerProof = key_owner_proof::BoundedMembershipProof;
    type EquivocationReportSystem = pallet_babe::EquivocationReportSystem<
        Self,
        slashing::ReportOffences,
        slashing::ActiveBabeKeyOwner,
        slashing::ReportLongevity,
    >;
}

impl pallet_grandpa::Config for Runtime {
    type RuntimeEvent = RuntimeEvent;

    type WeightInfo = slashing::EquivocationWeights;
    type MaxAuthorities = ConstU32<64>;
    type MaxNominators = election::MaxBackersPerWinnerFinal;
    type MaxSetIdSessionEntries = validator_onboarding::SetIdSessionEntries;

    type KeyOwnerProof = key_owner_proof::BoundedMembershipProof;
    type EquivocationReportSystem = pallet_grandpa::EquivocationReportSystem<
        Self,
        slashing::ReportOffences,
        // The GRANDPA current-session key-reassignment analogue remains accepted.
        slashing::GrandpaKeyOwner,
        slashing::ReportLongevity,
    >;
}

/// Staking queues validators; historical roots start with the first rotation.
impl pallet_session::Config for Runtime {
    type RuntimeEvent = RuntimeEvent;
    type ValidatorId = <Self as frame_system::Config>::AccountId;
    type ValidatorIdOf = ConvertInto;
    type ShouldEndSession = Babe;
    type NextSessionRotation = Babe;
    type SessionManager = election::ElectionScheduler;
    type SessionHandler = <SessionKeys as OpaqueKeys>::KeyTypeIdProviders;
    type Keys = BoxedSessionKeys;
    type DisablingStrategy = pallet_session::disabling::UpToLimitWithReEnablingDisablingStrategy;
    /// The runtime's measured table (Hacken WP2 F-2026-20514, `weights::pallet_session`)
    /// plus the QUIP-31 key-change filter allowance (`session_keys::filter_weight`,
    /// QUI-2353).
    type WeightInfo = session_keys::SessionWeights;
    type Currency = Balances;
    type KeyDeposit = ();
}

impl pallet_timestamp::Config for Runtime {
    /// A timestamp: milliseconds since the unix epoch.
    type Moment = u64;
    type OnTimestampSet = (launch_time::TimestampFloor, Babe);
    type MinimumPeriod = ConstU64<{ SLOT_DURATION / 2 }>;
    type WeightInfo = ();
}

impl pallet_balances::Config for Runtime {
    type MaxLocks = ConstU32<50>;
    // This limits only legacy named-reserve entries. Multisig and proxy use
    // the aggregate plain reserve and do not consult this bound; 64 is a
    // forward-looking cap for any future named-reserve users.
    type MaxReserves = ConstU32<64>;
    type ReserveIdentifier = [u8; 8];
    /// The type for recording an account's balance.
    type Balance = Balance;
    /// The ubiquitous event type.
    type RuntimeEvent = RuntimeEvent;
    type DustRemoval = ();
    type ExistentialDeposit = ConstU128<EXISTENTIAL_DEPOSIT>;
    type AccountStore = System;
    type WeightInfo = pallet_balances::weights::SubstrateWeight<Runtime>;
    type RuntimeHoldReason = RuntimeHoldReason;
    type RuntimeFreezeReason = RuntimeFreezeReason;
    type DoneSlashHandler = ();
}

parameter_types! {
    /// Chain-wide price for one storage item.
    pub const StorageDepositPerItem: Balance = 200 * MILLI_UNIT;
    /// Chain-wide price for one byte of storage.
    pub const StorageDepositPerByte: Balance = 10 * MICRO_UNIT;
}

// A delegated EIP-7702 account is kept from being reaped (so its nonce, and with it every
// authorization it signed, can't be replayed) only by revive's deposit for its account entry,
// held on it for good. A zero deposit setting would remove that hold: see `KeepSignedAccounts`.
const _: () = assert!(
    StorageDepositPerItem::get() > 0 && StorageDepositPerByte::get() > 0,
    "a zero storage deposit lets a delegated EIP-7702 account be reaped and its authorizations \
     replayed: see KeepSignedAccounts"
);

// Keep the former Revive names as compatibility aliases for downstream runtime
// assertions. Revive consumes the shared chain storage price directly below.
pub type ReviveDepositPerItem = StorageDepositPerItem;
pub type ReviveDepositPerByte = StorageDepositPerByte;

parameter_types! {
    // One minimum multisig state uses a 32-byte call-hash key plus 57 value
    // bytes: Timepoint (8), Balance (16), depositor AccountId (32), and the
    // approvals Vec compact-length prefix (1). At the chain storage price,
    // this is 1 item + 89 bytes.
    pub const MultisigDepositBase: Balance =
        StorageDepositPerItem::get() + 89 * StorageDepositPerByte::get();
    // Each threshold approval adds one encoded 32-byte AccountId.
    pub const MultisigDepositFactor: Balance = 32 * StorageDepositPerByte::get();
    /// Weight grows with the sorted signatory set. One hundred supports
    /// institutional custody while remaining bounded; benchmark results may
    /// justify tightening this before mainnet.
    pub const MaxSignatories: u32 = 100;
}

impl pallet_multisig::Config for Runtime {
    type RuntimeEvent = RuntimeEvent;
    type RuntimeCall = RuntimeCall;
    type Currency = Balances;
    type DepositBase = MultisigDepositBase;
    type DepositFactor = MultisigDepositFactor;
    type MaxSignatories = MaxSignatories;
    type WeightInfo = pallet_multisig::weights::SubstrateWeight<Runtime>;
    type BlockNumberProvider = System;
}

impl pallet_utility::Config for Runtime {
    type RuntimeEvent = RuntimeEvent;
    type RuntimeCall = RuntimeCall;
    type PalletsOrigin = OriginCaller;
    type WeightInfo = pallet_utility::weights::SubstrateWeight<Runtime>;
}

/// Custody proxy permissions deliberately have only a full-access option and
/// an asset-movement option. The latter admits the three signed balance
/// transfer calls and rejects every administrative, contract, and nested call.
#[derive(
    Copy,
    Clone,
    Eq,
    PartialEq,
    Ord,
    PartialOrd,
    Encode,
    Decode,
    DecodeWithMemTracking,
    Debug,
    MaxEncodedLen,
    scale_info::TypeInfo,
)]
pub enum ProxyType {
    Any,
    TransferOnly,
}

impl Default for ProxyType {
    fn default() -> Self {
        Self::Any
    }
}

impl InstanceFilter<RuntimeCall> for ProxyType {
    fn filter(&self, call: &RuntimeCall) -> bool {
        match self {
            Self::Any => true,
            Self::TransferOnly => matches!(
                call,
                RuntimeCall::Balances(pallet_balances::Call::transfer_allow_death { .. })
                    | RuntimeCall::Balances(pallet_balances::Call::transfer_keep_alive { .. })
                    | RuntimeCall::Balances(pallet_balances::Call::transfer_all { .. })
            ),
        }
    }

    fn is_superset(&self, other: &Self) -> bool {
        self == &Self::Any || self == other
    }
}

parameter_types! {
    // Proxies is keyed by AccountId (32 bytes) and stores a Balance (16 bytes)
    // before its vector entries: 1 item + 48 bytes at the chain storage price.
    pub const ProxyDepositBase: Balance =
        StorageDepositPerItem::get() + 48 * StorageDepositPerByte::get();
    // Each ProxyDefinition encodes AccountId (32), ProxyType (1), and delay (4).
    pub const ProxyDepositFactor: Balance = 37 * StorageDepositPerByte::get();
    // Announcements has the same AccountId key and Balance base footprint.
    pub const AnnouncementDepositBase: Balance =
        StorageDepositPerItem::get() + 48 * StorageDepositPerByte::get();
    // Each announcement encodes real AccountId (32), call hash (32), and block (4).
    pub const AnnouncementDepositFactor: Balance = 68 * StorageDepositPerByte::get();
}

impl pallet_proxy::Config for Runtime {
    type RuntimeEvent = RuntimeEvent;
    type RuntimeCall = RuntimeCall;
    type Currency = Balances;
    type ProxyType = ProxyType;
    type ProxyDepositBase = ProxyDepositBase;
    type ProxyDepositFactor = ProxyDepositFactor;
    type MaxProxies = ConstU32<32>;
    type WeightInfo = pallet_proxy::weights::SubstrateWeight<Runtime>;
    type MaxPending = ConstU32<32>;
    type CallHasher = BlakeTwo256;
    type AnnouncementDepositBase = AnnouncementDepositBase;
    type AnnouncementDepositFactor = AnnouncementDepositFactor;
    type BlockNumberProvider = System;
}

// `create_pure` intentionally stays available: a key-holding custodian can
// spawn an otherwise inaccessible vault account controlled only through the
// recorded proxy relationship, which is the standard pure-proxy custody flow.

parameter_types! {
    /// F1 (owner decision 1c, 2026-12-03): congestion pricing. The weight part
    /// of every fee is multiplied by `NextFeeMultiplier`, which
    /// `TargetedFeeAdjustment` moves each block toward keeping the Normal
    /// class at `FeeTargetBlockFullness`: a full Normal block raises it by a
    /// factor of 1 + 2.0002e-4 (about x17.8 a day of full blocks; the floor to
    /// the cap in about 33 hours), an empty one lowers it by 1 - 1.9998e-4.
    /// Recovery from the cap is slower the closer the load stays to the
    /// target (mythos): about 32.6 hours of idle blocks, about 3.4 days at 30%
    /// Normal fullness, about 13.6 days at 45%.
    ///
    /// - It reads the Normal class only: filling the Operational class
    ///   (QUI-2579) pays the multiplier but does not raise it, and a block full
    ///   of Mandatory and Operational weight leaves it unchanged or lower.
    /// - Only the weight part scales. The base fee and the length fee
    ///   (`TransactionByteFee`) do not: length-bound spam stays a byte-fee
    ///   matter.
    /// - Revive's gas price follows it (`evm_base_fee` is 1 gwei at the floor,
    ///   50 gwei at the cap). `eth_gasPrice` returns the base fee with no
    ///   margin, and a transaction priced below the base fee is
    ///   `InvalidTransaction::Payment`: rejected, not queued. So a wallet that
    ///   quotes exactly `eth_gasPrice` fails under congestion when its
    ///   transaction misses the next block and the multiplier has risen (by
    ///   at most 0.02% a block); any margin of 0.02% a block or more covers it.
    /// - Ref time is always the limiting dimension (the block's proof limit is
    ///   `u64::MAX`), so the mempool's proof floors never move the multiplier.
    /// - The fee figures quoted in this runtime and the mempool's storage price
    ///   ("UNIT/MB", the commit fee) are at the floor, a multiplier of 1.
    ///
    /// Target 50% of the Normal class (mythos): honest load below about eight
    /// `submit_solution`s a block never raises fees; above it, honest load
    /// pays congestion pricing too.
    pub const FeeTargetBlockFullness: Perquintill = Perquintill::from_percent(50);
    /// How fast the multiplier moves: 4/10,000 (owner).
    pub FeeAdjustmentVariable: Multiplier = Multiplier::saturating_from_rational(4, 10_000);
    /// The floor is today's multiplier, 1: fees never fall below today's, and
    /// genesis (`NextFeeMultiplier` defaults to 1) is unchanged.
    pub FeeMinimumMultiplier: Multiplier = Multiplier::one();
    /// The cap, 50x (owner): bounds the eth gas price and the fee arithmetic.
    /// At 50 a `set_code` council close (about 8.6 QUIP) still fits the
    /// 10 QUIP float (bot `0cc95c2`: `query_info` on a signed close whose
    /// weight bound is `dispatch_as_root(set_code)`'s; 0.17 at 1).
    ///
    /// CAVEAT (owner decision pending): at 50 a quantum-pow proof's fee does
    /// NOT stay under the 1 QUIP block reward at the reference topology. A
    /// proof of 20 solutions (`QuantumMaxSolutions`) over the Advantage2
    /// counts the solver-core fixtures use (4,577 nodes, 41,515 edges; about
    /// 13 KB) weighs 125.8 ms by `submit_proof`'s formula and pays about
    /// 6.3 QUIP at 50, 0.13 at 1 (bot `0cc95c2`, `compute_fee`). Over an
    /// empty topology (n = e = 0) it pays about 0.30 QUIP at 50. The fee
    /// logic is unchanged.
    ///
    /// The crossover (mythos): the reference proof's fee is about 0.0019 QUIP
    /// of length plus 0.1264 QUIP of weight times the multiplier, so it
    /// passes the 1 QUIP reward at about 7.9x. Full Normal blocks raise the
    /// multiplier by about 0.02% a block, so it gets there after about
    /// 10,300 blocks (about 17 h at 6 s); 75%-full blocks take about 34 h.
    /// A proof that loses (`InvalidNonce`, once another proof has won the
    /// round) is rejected in dispatch, not in validation, so it still pays
    /// the full fee.
    /// Owner decision 2026-12-04: accepted proofs will be refunded
    /// (QUI-2609, before mainnet).
    pub FeeMaximumMultiplier: Multiplier = Multiplier::saturating_from_integer(50);
    /// The length fee (W3-005): a tenth of a `MICRO_UNIT` per encoded byte of
    /// an extrinsic, signature included (the owner's rate). Before it was one
    /// planck per byte (`IdentityFee`), so a block filled with bytes cost
    /// almost nothing beyond weight: one remark the size of a 3.5 MiB Normal
    /// block cost about 0.041 QUIP, now about 0.41 QUIP (0.37 of it length).
    /// Measured on real signed extrinsics (release runtime, 2026-11-26, before
    /// the stable2612 port, so without the decode weight below), at the floor
    /// fee multiplier (F1: the call-weight parts scale with it, up to 50x):
    /// - every signed extrinsic carries about 1,700 B of hybrid H4 signature
    ///   and extensions, so it pays at least about 0.00017 QUIP for length: a
    ///   transfer is about 0.0012 QUIP (was 0.00098);
    /// - a runtime upgrade is a 2/3 Foundation motion (`FoundationOrigin` is a
    ///   collective origin; a member's own signed `dispatch_as_root` is
    ///   `BadOrigin`), in two steps (owner decision 2026-12-26):
    ///   `dispatch_as_root(authorize_upgrade(hash))`, whose `propose` is about
    ///   0.0018 QUIP, `close` and each vote about 0.0012, then the code itself
    ///   as an unsigned `apply_authorized_upgrade`, which pays no fee. The
    ///   one-step `dispatch_as_root(set_code)` no longer carries a real
    ///   runtime: since stable2612 the nested proposal keeps a copy of its
    ///   encoding that the charged length counts, so its code is charged
    ///   twice and the route carries at most 1,965,762 B of code (census (o));
    ///   the spec-bumped runtime is about 2.4 MB;
    /// - a quantum-pow proof of 20 solutions (`QuantumMaxSolutions`) over the
    ///   Advantage2 counts (4,577 nodes, 41,515 edges, about 13 KB) is about
    ///   0.13 QUIP, 12.8% of the default 1 QUIP block reward; over an empty
    ///   topology about 0.0085 (bot `0cc95c2`, `compute_fee` on
    ///   `submit_proof`'s weight; miner proofs pay the normal fee);
    /// - a maximum-size `propose_job` (~642 KB) is about 0.072 QUIP, 7.2% of
    ///   `QuantumMinReward`;
    /// - a one-solution `submit_solution` (5,000 spins, ~6.7 KB) pays about
    ///   0.00067 QUIP for length, about a third of the smallest TopN-32 share
    ///   at `QuantumMinReward` (1/528, ~0.0019 QUIP; an equal TopN-32 share is
    ///   0.031). Its weight dominates: about 0.29 QUIP is withdrawn up front,
    ///   and after the VM-cap refund a successful submit pays about 0.088
    ///   (Advantage2-sized order, no program) and a `reveal_solution` about
    ///   0.090, whatever the length;
    /// - an `eth_transact` at the payload cap adds about 0.125 QUIP to its gas.
    ///
    /// Since QUI-2790 E3 the length fee is charged on an extrinsic's charged
    /// length, its encoded length or what its decode counts, whichever is
    /// larger: calls that expand on decode pay for their decoded size. Since
    /// stable2612 a call nested in another also counts the copy of its
    /// encoding it keeps. A `utility::batch` of 5,176 transfers (the largest
    /// the builder includes at bench-bot `7be4441`, census (n); weight-bound)
    /// counts 1,428,576 B against 188,042 B encoded, so its length fee rises
    /// about 7.6 times; a plain transfer is unchanged.
    ///
    /// Since stable2612 (#14359) every extrinsic's base weight also includes
    /// the runtime's `decode_extrinsic` of its charged length, whose fee is
    /// part of the base fee: not scaled by the multiplier. At bench-bot
    /// `7be4441` (277,014 ps/B) that is about 0.277 µQUIP a byte, so a byte
    /// costs about 0.377 µQUIP in all at every multiplier (0.1 before the
    /// port); lowering this rate cannot bring it back to 0.1. Owner decision
    /// 2026-12-27: keep this rate at 0.1 µQUIP/B. Measured totals: a signed
    /// transfer 0.00148 QUIP at 1x and 0.0254 at 50x, a 100 KiB remark 0.041
    /// and a `batch([remark 100 KiB])` 0.079 at 1x (port-pin-b owner fee
    /// checkpoint, from the runtime's own `compute_fee_details`).
    ///
    /// Hacken WP2 F-2026-20527 asked for the same rate.
    pub const TransactionByteFee: Balance = MICRO_UNIT / 10;
}

type BalanceFees = FungibleAdapter<Balances, ()>;

/// Never reap an account that has signed a transaction (QUI-2810, GregoAI 010).
///
/// Reaping an account deletes its nonce. If the address were funded again, its
/// nonce would restart at 0 and anyone could replay its old signed transactions
/// in order. Ethereum transactions are immortal, so for them the nonce is the
/// only same-chain replay guard.
///
/// This wrapper delegates every method to `FungibleAdapter<Balances, ()>`. After
/// a successful `withdraw_fee` it adds one provider reference to the signer if
/// the signer's nonce is now 1. `CheckNonce` runs before
/// `ChargeTransactionPayment` in `TxExtension`, for native and `eth_transact`
/// transactions alike, so nonce 1 means this is the account's first signed
/// transaction. The reference is never removed, so a signed account keeps its
/// `System::Account` entry forever (80-byte key, 80-byte value), even at zero
/// balance. Dust below the existential deposit is still burned. Accounts that
/// never sign (keyless deployers, pure proxies) are unaffected. With the pin as
/// a second provider, an account that holds consumer references (session keys,
/// proxies, held deposits) can now sweep its free balance to 0; the record and
/// the references stay.
///
/// EVM payments to a swept signed account: the account still exists with no
/// free balance, so Balances would refuse a deposit below the existential
/// deposit. The SDK fork's pallet-revive `transfer` (QUI-2810 M1/N1) tops such
/// a recipient up exactly as it tops up one that does not exist: when free
/// balance plus the payment stays below the existential deposit, the payer also
/// pays the deposit.
///
/// Behaviour change: after an Ethereum `transfer_all`, the unused-gas refund now
/// stays on the kept account. Before, the sweep reaped the account and the
/// SDK skipped the refund. A refund below the existential deposit cannot be
/// credited to an empty account, so the SDK adds it to the fee, which is burned.
///
/// Limits:
/// - `CheckNonce` wraps from `u32::MAX` back to 0, so the trigger would fire
///   again after about 4.3 billion transactions from one account. That would
///   add a second, harmless reference; nonce reuse at the wrap is a separate
///   issue.
/// - The trigger assumes a fresh genesis, where every account starts at nonce
///   0. If this runtime reached a live chain through `set_code`, accounts that
///   have already signed (nonce 1 or more) would never be pinned and stay
///   replayable after a sweep. QUI-2810 ships only with the testnet reset and
///   the mainnet launch.
/// - Two SDK paths advance a nonce without a signature. pallet-revive's dry-run
///   API does so in a state that is never committed. pallet-revive also bumps
///   the caller's nonce on a substrate-origin instantiate. A keyed account
///   normally reaches that only through a call it signed, or through a proxy it
///   set up by signing, so it is already pinned. The exception is governance:
///   Root or a council motion running `utility::dispatch_as(Signed(member),
///   <revive deploy>)` for a Foundation member that has never signed (directly,
///   or through a proxy added by a motion) moves its nonce from 0 to 1 with no
///   pin. That member's first signature then runs at nonce 1, is never pinned,
///   and its transactions stay replayable after a sweep (claude_reviewer's
///   control C2, `audit-evidence/2026-12-20-qui-2810/claude_reviewer/r8-fc3892c`).
///   Rule: governance must not `dispatch_as` a keyed account that has never
///   signed; deploy through `ReviveRootDeployer` instead. If it happens anyway,
///   the state cannot be repaired (the nonce never returns to 1): that account
///   must never be reaped (keep its free balance at or above the existential
///   deposit, or keep a deposit reserved, for example its revive mapping), or
///   its key must be retired for a fresh one, which is pinned at its first
///   signature.
/// - A third path advances a nonce without the pin: an EIP-7702 authorization.
///   pallet-revive's `process_authorizations` raises the authority's nonce, and a
///   relayer can submit a never-used account's nonce-0 authorization. The full
///   case list (decision A″, 2026-12-27) of how an account's nonce leaves 0:
///   1. its own first signed transaction: pinned here
///      (`an_account_delegates_itself_in_its_first_transaction_and_revokes`);
///   2. a delegation (a non-zero address, to code or not): revive keeps the
///      account `DelegatedEOA` for good, with the deposit for its account
///      entry held on it (charged to the payer, about 0.20 QUIP at these
///      settings: `DepositPerItem` + `DepositPerByte` x the entry's 125
///      bytes), and the hold is a consumer reference, so the account is never
///      reaped and its nonce never returns to 0
///      (`a_delegated_account_keeps_its_nonce_so_its_authorization_cannot_be_replayed`,
///      `a_relayed_delegation_to_a_non_contract_address_is_held`);
///   3. the governance `dispatch_as` exception above.
///   A revocation (address 0) at nonce 0 records nothing in revive (no entry,
///   no deposit) yet moves the nonce, so the runtime refuses it
///   (`authorization_list_refused`, `a_relayed_revocation_at_nonce_0_is_refused`);
///   a revocation at nonce >= 1 meets an account already in case 1 or 2.
///   Case 2 rests on revive never releasing that deposit and on
///   `StorageDepositPerItem` / `StorageDepositPerByte` staying non-zero
///   (asserted at compile time below); the tests above fail if either
///   changes, and then a nonce-0 rule for every authorization, or an SDK pin
///   of the authority, comes back (docs/eip7702.md).
/// - Weight: the `charge_transaction_payment` benchmark's caller has nonce 0,
///   so it never reaches the pin. The unmeasured cost is one nonce read, on a
///   key `CheckNonce` has already touched, and on the first transaction one
///   `inc_providers` write to the same key.
pub struct KeepSignedAccounts;

impl TxCreditHold<Runtime> for KeepSignedAccounts {
    type Credit = <BalanceFees as TxCreditHold<Runtime>>::Credit;
}

impl OnChargeTransaction<Runtime> for KeepSignedAccounts {
    type Balance = Balance;
    type LiquidityInfo = <BalanceFees as OnChargeTransaction<Runtime>>::LiquidityInfo;

    fn withdraw_fee(
        who: &AccountId,
        call: &RuntimeCall,
        info: &DispatchInfo,
        fee_with_tip: Balance,
        tip: Balance,
    ) -> Result<Self::LiquidityInfo, TransactionValidityError> {
        let liquidity = <BalanceFees as OnChargeTransaction<Runtime>>::withdraw_fee(
            who,
            call,
            info,
            fee_with_tip,
            tip,
        )?;
        // The first signature advances nonce 0 to 1. Pin before dispatch, even
        // if the call itself fails, since that still consumes the nonce.
        // This assumes a fresh genesis (see the type's doc): every account starts at nonce 0.
        if System::account_nonce(who) == 1 {
            System::inc_providers(who);
        }
        Ok(liquidity)
    }

    fn can_withdraw_fee(
        who: &AccountId,
        call: &RuntimeCall,
        info: &DispatchInfo,
        fee_with_tip: Balance,
        tip: Balance,
    ) -> Result<(), TransactionValidityError> {
        <BalanceFees as OnChargeTransaction<Runtime>>::can_withdraw_fee(
            who,
            call,
            info,
            fee_with_tip,
            tip,
        )
    }

    fn correct_and_deposit_fee(
        who: &AccountId,
        info: &DispatchInfo,
        post_info: &PostDispatchInfo,
        corrected_fee_with_tip: Balance,
        tip: Balance,
        liquidity: Self::LiquidityInfo,
    ) -> Result<(), TransactionValidityError> {
        <BalanceFees as OnChargeTransaction<Runtime>>::correct_and_deposit_fee(
            who,
            info,
            post_info,
            corrected_fee_with_tip,
            tip,
            liquidity,
        )
    }

    #[cfg(feature = "runtime-benchmarks")]
    fn endow_account(who: &AccountId, amount: Balance) {
        <BalanceFees as OnChargeTransaction<Runtime>>::endow_account(who, amount);
    }

    #[cfg(feature = "runtime-benchmarks")]
    fn minimum_balance() -> Balance {
        <BalanceFees as OnChargeTransaction<Runtime>>::minimum_balance()
    }
}

impl pallet_transaction_payment::Config for Runtime {
    type RuntimeEvent = RuntimeEvent;
    type OnChargeTransaction = KeepSignedAccounts;
    type OperationalFeeMultiplier = ConstU8<5>;
    type WeightToFee = pallet_revive::evm::fees::BlockRatioFee<1, 1, Runtime, Balance>;
    type LengthToFee = ConstantMultiplier<Balance, TransactionByteFee>;
    type FeeMultiplierUpdate = TargetedFeeAdjustment<
        Self,
        FeeTargetBlockFullness,
        FeeAdjustmentVariable,
        FeeMinimumMultiplier,
        FeeMaximumMultiplier,
    >;
    type WeightInfo = pallet_transaction_payment::weights::SubstrateWeight<Runtime>;
}

parameter_types! {
    pub const ReviveDepositPerChildTrieItem: Balance = 2 * MILLI_UNIT;
    pub ReviveCodeHashLockupDepositPercent: Perbill = Perbill::from_percent(30);
    pub const ReviveMaxEthExtrinsicWeight: FixedU128 = FixedU128::from_rational(9, 10);
    /// QUI-2790 F52 (owner decision: 64 KiB): the most the call carried by an
    /// Ethereum transaction to `RUNTIME_PALLETS_ADDR` may allocate while it is
    /// decoded, in codec's counted bytes, inclusive. It applies only to such
    /// transactions: contract calls and native extrinsics are unaffected. That
    /// decode happens in the transaction's check, after the executive charged
    /// its length, so nothing else counts it; 64 KiB is about 290 simple calls
    /// in a batch. A larger pallet call can be sent as a native extrinsic,
    /// whose decoded size the charged length covers (E1). Over the limit the
    /// transaction is `Invalid(Call)`.
    pub const ReviveMaxRuntimePalletsCallSize: u32 = 64 * 1024;
    /// One native 12-decimal plank equals 10^6 Ethereum 18-decimal units.
    pub const ReviveNativeToEthRatio: u32 = 1_000_000;
}

impl pallet_evm_chain_id::Config for Runtime {}

parameter_types! {
    /// The account that owns pallet-revive code and deposits deployed through
    /// Root (QUI-2549), e.g. a council motion via `dispatch_as_root`.
    ///
    /// It is the low 20 bytes of `keccak256("quip/revive-root-deployer")`,
    /// padded with `0xEE`. The `0xEE` padding makes it an "eth-derived"
    /// account, which pallet-revive treats as mapped
    /// (`AccountId32Mapper::is_mapped`): a keyless account could not sign
    /// `map_account`, and revive refuses an unmapped deployer
    /// (`AccountUnmapped`).
    ///
    /// Keyless: this chain's account ids are `Blake2b-256(domain || hybrid
    /// public key)`, so reaching this id from a key is a 256-bit preimage
    /// (matching the `0xEE` suffix alone is about 2^96 work); reaching it as
    /// an Ethereum address, or through `map_account`, is a 160-bit preimage.
    /// Controlling it would grant spending its balance and `remove_code` of
    /// code it owns, not deploy rights: those come from Root.
    ///
    /// **Governance must fund it before a Root deploy**; unfunded, the deploy
    /// fails on its storage deposit.
    pub ReviveRootDeployer: AccountId = {
        let hash = sp_io::hashing::keccak_256(b"quip/revive-root-deployer");
        let mut bytes = [0xEE_u8; 32];
        bytes[..20].copy_from_slice(&hash[12..]);
        AccountId::new(bytes)
    };
}

/// Who may upload or instantiate pallet-revive code (QUI-2549, owner decision
/// `dec_20261125_185005_b31add86`): Root, owning deposits as
/// [`ReviveRootDeployer`], or a Foundation member's own signed extrinsic, owning
/// them itself. Every deploy path reaches this check -- `upload_code`,
/// `instantiate`, `instantiate_with_code`, `eth_instantiate_with_code` (the
/// `eth_transact` create path, whose origin becomes the signer),
/// `eth_substrate_call` and `dispatch_as_fallback_account` (both dispatch their
/// inner call signed), and the dry-run APIs. Deploy rights are inherited by
/// anything that can dispatch as a member: a member's `Any`-type proxy, or a
/// multisig account made a member.
///
/// **EVM code is open to anyone through CreateX** (owner decision 2026-12-27:
/// CreateX at relaunch; `crate::createx`). CreateX sits at its canonical
/// address from genesis and `CREATE`s or `CREATE2`s whatever init code its
/// caller passes. A nested EVM `CREATE` takes no origin check, so anyone
/// deploys any EVM code through CreateX, or through anything deployed with
/// it (`createx_deploys_for_anyone_where_it_predicts`). This origin still
/// gates PVM code (`upload_code`) and top-level instantiation. PVM code can't
/// be instantiated from EVM: an EVM `CREATE` always builds EVM code, and an
/// existing PVM hash is reachable only from PVM code's own `instantiate`.
///
/// The memory budget covers EVM contracts through `REVIVE_SIGMA`, an
/// empirical allowance: the worst of the adversarial EVM shapes the census
/// measures (rows `ra`–`rh`: recursion to `CALL_STACK_DEPTH`, calldata, memory
/// growth to `EVM_MEMORY_BYTES` per frame, `CREATE` chains), plus 25 %. It
/// isn't a proven bound on every contract: opening EVM deployment rests on
/// that measurement, not on reviewing each deployment, and a shape found
/// above it is a re-measure and re-pin. The earlier rule that a contract which
/// `CREATE`s caller-supplied code must never be deployed is retired with
/// CreateX.
///
/// EIP-7702 (enabled at relaunch, one authorization per transaction,
/// `crate::MAX_EIP7702_AUTHORIZATIONS`) is a way to run any deployed code at
/// one's own address without `InstantiateOrigin`: an ECDSA account delegates
/// its address to the code, and calls to the account then run that code
/// against the account's own storage, with no constructor run. This origin
/// still gates which code exists, not who holds an instance of it. The
/// account's storage is keyed by its address alone and survives revocation and
/// re-delegation, so code runs against whatever any earlier target, with any
/// layout, wrote there. Each Foundation deployment is therefore reviewed as if
/// anyone holds an instance of it in any storage state that deployed code can
/// write, and in first use with no constructor run. A guard the constructor
/// writes to storage (an owner slot, an `initialized` flag) protects nothing
/// in a delegated instance, and a value read from storage can be anything
/// deployed code wrote there. What still guards a delegated instance is what
/// storage cannot change: code constants, and immutables, which are the
/// target's and the same in every instance (they cannot record that one
/// instance was initialized). A check `address(this) == <immutable SELF>`
/// refuses every delegated instance (and `DELEGATECALL`); use it in Foundation
/// code that must not run delegated. CreateX has no such check, and its
/// `_SELF` is always the canonical address: an account delegated to CreateX
/// predicts CreateX's addresses rather than its own, and refunds CreateX's
/// balance out of its own. Code meant
/// as a smart account must authenticate its initializer (the caller is the
/// account itself, or a signature by it): the relayer of a delegation chooses
/// the outer call and could otherwise initialize it first.
///
/// **The memory budget assumes this origin.** `REVIVE_SIGMA` is pinned from EVM contract shapes (census
/// rows `ra`–`rh`). PVM code reaches the chain only through `upload_code` and instantiate behind this
/// origin, and PVM frames have their own memory shape, which no census row measures. Widening this
/// origin beyond Root and the Foundation needs PVM census rows and a re-pin of `REVIVE_SIGMA` first.
///
/// Benchmark builds keep `EnsureSigned`: pallet-revive's benchmarks dispatch as
/// `RawOrigin::Signed(whitelisted_caller())`. `runtime-benchmarks` is enabled
/// only by benchmark-stage (non-shipping) jobs: `benchmark-weights`, the
/// quantum-pow sweeps and `check-benchmark-preflight.sh`. The shipped Wasm
/// and the release image build without it, a normal-build test pins the
/// restriction, and the runtime refuses to compile with both
/// `runtime-benchmarks` and `on-chain-release-build`.
#[cfg(not(feature = "runtime-benchmarks"))]
pub type ReviveDeployOrigin = frame_support::traits::EitherOf<
    frame_system::EnsureRootWithSuccess<AccountId, ReviveRootDeployer>,
    frame_system::EnsureSignedBy<crate::FoundationMembership, AccountId>,
>;
/// Benchmark builds only: see the non-benchmark definition.
#[cfg(feature = "runtime-benchmarks")]
pub type ReviveDeployOrigin = frame_system::EnsureSigned<AccountId>;

impl pallet_revive::Config for Runtime {
    type Time = Timestamp;
    type Balance = Balance;
    type Currency = Balances;
    type OnBurn = ();
    type RuntimeEvent = RuntimeEvent;
    type RuntimeCall = RuntimeCall;
    type RuntimeOrigin = RuntimeOrigin;
    type RuntimeHoldReason = RuntimeHoldReason;
    type WeightInfo = pallet_revive::weights::SubstrateWeight<Runtime>;
    type Precompiles = ();
    type FindAuthor = pallet_session::FindAccountFromAuthorIndex<Runtime, Babe>;
    type DepositPerByte = StorageDepositPerByte;
    type DepositPerItem = StorageDepositPerItem;
    type DepositPerChildTrieItem = ReviveDepositPerChildTrieItem;
    type CodeHashLockupDepositPercent = ReviveCodeHashLockupDepositPercent;
    /// The native backend (stable2612): a contract account is kept alive by
    /// the pallet's provider and consumer references, not an existential
    /// deposit (ED). Creating one mints and charges no ED, and a contract
    /// instantiated without value holds no balance; storage deposits go on
    /// hold whether or not it has a free balance. The first value sent to a
    /// zero-balance contract makes the transaction's origin pay its ED, which
    /// stays on the contract (#14151). Destroying a contract does nothing in
    /// the backend.
    type Deposit = ();
    /// Explicit mapping is the default; account hooks do not use `AutoMapper`.
    /// Accepted 2609 behavior: `batch_map_accounts` is not gated by `AutoMap`.
    /// Any signed non-contract caller can map eligible existing third-party
    /// accounts without a deposit. It is fee-free when at least 90% of entries
    /// are useful (new mappings or released mapping deposits). A batch caller
    /// may release an existing mapping's deposit to its owner without unmapping.
    /// With `OnKilledAccount = ()`, mappings survive account reaping. An account's
    /// owner can reverse the mapping with `unmap_account`; a later batch can
    /// map it again. We deliberately keep this permissionless batch path.
    type AutoMap = ConstBool<false>;
    type AddressMapper = pallet_revive::AccountId32Mapper<Runtime>;
    type AllowEVMBytecode = ConstBool<true>;
    // QUI-2549: deployment is restricted to Root and Foundation members; see
    // `ReviveDeployOrigin` for every path it covers and the one it cannot
    // (a contract instantiating another contract).
    type UploadOrigin = ReviveDeployOrigin;
    type InstantiateOrigin = ReviveDeployOrigin;
    // The runtime heap, 256 MiB (`RUNTIME_HEAP_BYTES`). Revive's integrity test gives contracts half
    // of it and requires `MEMORY_REQUIRED` + `BLOCK_BUILDER_BYTES` (62.1 MiB) to fit that half.
    type RuntimeMemory = ConstU32<{ RUNTIME_HEAP_BYTES as u32 }>;
    // What an importer holds: twice the heap (#11557), 512 MiB. Revive bounds a block's events by
    // (PVFMemory - RuntimeMemory) / 2 = 128 MiB in its integrity test.
    type PVFMemory = ConstU32<{ 2 * RUNTIME_HEAP_BYTES as u32 }>;
    type ChainId = pallet_evm_chain_id::ChainId<Runtime>;
    type NativeToEthRatio = ReviveNativeToEthRatio;
    type FeeInfo =
        pallet_revive::evm::fees::Info<Address, Signature, EthExtraImpl, { crate::MAX_CALL_SIZE }>;
    type MaxEthExtrinsicWeight = ReviveMaxEthExtrinsicWeight;
    type MaxRuntimePalletsCallSize = ReviveMaxRuntimePalletsCallSize;
    type DebugEnabled = ConstBool<false>;
    type GasScale = ConstU32<1_000>;
    /// Logs emitted outside any Ethereum transaction are not buffered for the block's synthetic
    /// transaction: they stay Substrate events, and the block bloom omits them. This is
    /// asset-hub-westend's value. A non-zero value is a separate change: it needs census rows for
    /// the buffer and a check that the eth-rpc serving this chain reads receipt data V2.
    type MaxOutsideFrameLogs = ConstU32<0>;
}

parameter_types! {
    pub const ControllerAnnualEmission: Balance =
        pallet_emission_controller::CONTROLLER_ANNUAL_EMISSION_QUIP.saturating_mul(UNIT);
    pub const EmissionPotId: frame_support::PalletId = frame_support::PalletId(*b"qp/emiss");
}
impl pallet_emission_controller::Config for Runtime {
    type RuntimeEvent = RuntimeEvent;
    type Currency = Balances;
    type Clock = Timestamp;
    type Unit = ConstU128<UNIT>;
    type AnnualEmission = ControllerAnnualEmission;
    type PotId = EmissionPotId;
    type MaxSubnets = ConstU32<32>;
    type WeightInfo = pallet_emission_controller::weights::SubstrateWeight<Runtime>;
}

impl pallet_faucet_ops::Config for Runtime {
    type MintOrigin = frame_support::traits::EitherOfDiverse<
        pallet_faucet_ops::EnsureFaucetAuthority<Runtime>,
        validator_onboarding::FoundationOrigin,
    >;
    type AuthorityOrigin = validator_onboarding::FoundationOrigin;
    type Emissions = crate::EmissionController;
    type RuntimeEvent = RuntimeEvent;
    type Currency = Balances;
    type WeightInfo = pallet_faucet_ops::weights::SubstrateWeight<Runtime>;
}

parameter_types! {
    pub const MaxProgramSize: u32 = 65_536;
    /// Maximum basic blocks in a stored program, counted as the verifier's
    /// CFG builder counts them: the entry, every `TARGET`, and the position
    /// after every jump, `RANGE`, `ITER` and `NEXT`.
    ///
    /// This bounds the verifier's memory, which the byte limit does not.
    /// Measured natively, decode plus xqvm's full checker on a pure `TARGET` sled peaks
    /// at ~3 KiB per block: 14 MiB at 4,096 blocks and 200 MiB at the
    /// 65,520 blocks a `MaxProgramSize` program can hold. The reference
    /// machine's benchmark run exhausted the 128 MiB runtime heap at about
    /// 28,000 blocks, so the Wasm allocator costs roughly 2.4x the native
    /// figure. A failed allocation traps the runtime; it is not a dispatch
    /// error anyone can report or pay for.
    ///
    /// 2,048 blocks is ~7 MiB native, ~17 MiB in Wasm by that 2.4x estimate.
    /// `store_program` no longer builds that graph: it runs the structural gate
    /// (`pallet_xqvm::structural_gate`, decode plus the loop-nesting and
    /// jump-span passes). Measured on chain, a `store_program` of a
    /// `MaxProgramSize` program at 2,048 blocks peaks at 1.36 MiB of importer
    /// heap (1.340 MiB for the nested and flat shapes, 1.355 MiB for the jump
    /// chain; census `l_store_program_verify_peak`), inside the budget's 4 MiB
    /// non-VM term. Under the full checker it was 3.76 MiB for all three. (The
    /// old "one-eighth of the heap" matched the VM's old 16 MiB cap;
    /// `MaxVmMemory` is now 1 MiB.) It is also far past any real program -- the 196 xquad conformance vectors
    /// at the pinned revision have at most 8 basic blocks (median 1) -- so
    /// the ceiling binds abuse, not use. The bound is priced separately: `store_program` pre-charges
    /// its per-block component -- the structural gate's jump-span searches, one
    /// per jump, and jumps are bounded by blocks -- at this many blocks and
    /// reports the weight at the actual count. The reference measurement
    /// finds no per-block cost beyond the per-byte one, so nothing is refunded
    /// today.
    pub const MaxProgramBlocks: u32 = 2_048;
    /// Maximum static loop nesting in a stored program.
    ///
    /// This retains the structured-nesting admission policy. The pinned
    /// verifier checks exact heights without separate loop-body walks.
    /// QUI-2353 must calibrate register-heavy cyclic joins at the byte/block
    /// caps on the reference machine before restoring program admission.
    pub const MaxLoopDepth: u32 = 32;
    pub const MaxCallDataLen: u32 = 256;
    pub const MaxOutputSlots: u32 = 256;
    /// Weight charged per executed XQVM step, measured rather than assumed.
    ///
    /// Taken as the slope of the `execute_step` benchmark -- the marginal cost
    /// of one more step on the reference machine -- multiplied by a safety
    /// factor. Deriving it from the generated weights means regeneration keeps
    /// it honest; the previous hand-set 1 ns was roughly 13x below the
    /// measured cost of the *cheapest* opcode in the ISA.
    ///
    /// The safety factor covers the spread between one-step opcodes. A step
    /// is calibrated upstream as one `NOP` dispatch, while the benchmark
    /// exercises `NEXT`, which is dearer and still charges a single step; the
    /// slope therefore already sits above the unit cost, and the factor of 2
    /// leaves headroom for register and vector opcodes the benchmark does not
    /// reach.
    ///
    /// Since xqvm 0.4.0 it also covers opcodes whose cost scales with their
    /// operands, which a flat per-step price could not be made sound for
    /// before (QUI-1056). Those opcodes now charge additional steps for the
    /// work they are about to do -- `ENERGY` one per model term, the
    /// constraint expansions one per coefficient written, the grid scans one
    /// per cell -- so `WeightPerStep * steps` tracks work rather than
    /// instruction count. The unit counts are normative and specified in the
    /// toolchain's `spec/xqvm/METERING.md`; the pallet prices them, it does
    /// not restate them.
    pub XqvmWeightPerStep: Weight = {
        const STEP_WEIGHT_SAFETY_FACTOR: u64 = 2;
        let slope = pallet_xqvm::SubstrateWeight::<Runtime>::execute_step(1)
            .saturating_sub(pallet_xqvm::SubstrateWeight::<Runtime>::execute_step(0));
        slope.saturating_mul(STEP_WEIGHT_SAFETY_FACTOR)
    };

    /// Maximum bytes a single `execute` run may allocate inside the VM
    /// (W1-002). This is a **stateless per-run cap**: there is no block-scoped
    /// counter. The block-level bound follows from the cap plus the Wasm
    /// allocator's behaviour, argued below and measured by the census; it is not
    /// a running total.
    ///
    /// Why a per-run cap bounds the whole block. Importers run every extrinsic
    /// in one heap (`Core_execute_block`; 256 MiB, `RUNTIME_HEAP_BYTES`), and the freeing-bump
    /// allocator reuses a freed chunk only within its own power-of-two size
    /// order (`sc-allocator` `freeing_bump.rs`: `Order::from_size` +
    /// per-order free lists). VM runs are sequential and each frees all of its
    /// own allocations on drop, so the heap a block's runs cause in a given
    /// order is the *maximum* over runs of that order's live bytes, not the sum.
    /// Whole-block VM growth is therefore expected to stay within
    /// `Σ_orders (k · MaxVmMemory)`, independent of the number of runs, where
    /// `k` covers power-of-two rounding and the `EQUALITY`/`ATLEASTW` input-vec
    /// clones. The Σ term is not proved; it is measured, against xqvm 0.6.0.
    /// The adversarial mixed-family order sweep reaches 17.32·L at the shipped
    /// 1 MiB (census `c`; 17.54·L' at 256 KiB). It includes a linear model
    /// whose coefficient `BTreeMap` is written in its worst insertion order
    /// (`linear_anchored`: keys 0..5, then n-1 down to 5, leaving 5-entry
    /// leaves; claude_reviewer's repin R8), the same charge in more 256-B
    /// chunks than ascending order. The other holders that keep
    /// small buffers alive -- the 252 free registers and up to 256 `OUTPUT`
    /// clones in every order they fit, including size-2 models whose two
    /// `BTreeMap` leaves take two 256-B chunks for 96 B of charge -- and the
    /// value and loop stacks at their limits raise it to 19.30·L (census `j`'s
    /// L' sweep 18.39 / 18.33 / 19.30 at 256 KiB / 512 KiB / 1 MiB). Two
    /// uncharged copies raise it further: `EQUALITY` and `ATLEASTW` clone their
    /// index and coefficient vecs before any charge or type check (QUI-2546).
    /// With those clones in every order, a successful `ATLEASTW` with slack
    /// variables (whose success path makes further uncharged temporaries), and
    /// single runs that fill one order with several holder families at once
    /// (samples, OUTPUT clones, `MaxLoopDepth` ITER frames, a vec and its two
    /// clones), census `k` measures **20.99·L** at the shipped cap. Programs
    /// the full checker accepts reach the clones too, so this is not a cost of
    /// the structural gate. The pin is **24·L** ([`VM_SIGMA_ORDERS_PER_L`]),
    /// with stated headroom; its docs give the measurement, the analytic
    /// ceiling and the assumptions behind both.
    ///
    /// Two xqvm 0.6.0 changes brought it down from 28.64·L under 0.5.0:
    /// - the jump-span phase (W1-011) rejects at `store_program` a jump that
    ///   crosses a loop-body boundary, so a back-edge can no longer re-enter a
    ///   `RANGE`/`ITER` without its `NEXT`. The uncharged `LoopFrame` pile-up,
    ///   up to `LOOP_LIMIT` frames each holding a slice copy, is gone: a
    ///   program stored under that verifier holds at most `MaxLoopDepth` (32)
    ///   frames (the precondition below says which chains this covers);
    /// - `ENERGY` computes without cloning the sample (W1-013), so a sample no
    ///   longer doubles in its order (census `c` dropped by about 2·L).
    ///
    /// The pin is derived for a cap that is a POWER OF TWO, and the budget test
    /// still requires one: at any other cap the charged sample itself -- just
    /// over half a next_pow2(L) chunk, still <= L -- lands in the order above
    /// L's. Without the ENERGY clone that excess is now small (census `k`:
    /// 21.57·L at an emulated 768 KiB against 20.99 at 1 MiB; 30.24·L
    /// under 0.5.0), but the guard stays until Σ is re-derived for a specific
    /// non-power-of-two cap.
    ///
    /// `LVAL` is not a `k ≈ 2` term. It charges steps only, and it can clone a
    /// model into up to 255 registers per `ITER` frame. It is harmless today only
    /// because no on-chain path can put a model into a `VecXqmx`: `VECX` creates
    /// one empty, `VECPUSH` pushes integers only, `execute` calldata is integers
    /// only, and transform calldata is one `VecInt`. That invariant is the
    /// reason, and the calldata tripwire test below fails CI if a future ABI lets
    /// calldata carry a model.
    ///
    /// "Frees on drop" is the VM's own allocations. One term outlives the run
    /// but not the extrinsic: the compute-mempool accumulates a `transformed:
    /// Vec<Vec<i8>>` across the per-solution VMs of a single `submit_solution`,
    /// so it is retained for the extrinsic and freed when the extrinsic ends. Its
    /// payload is `QuantumMaxSolutions` (20) × `QuantumMaxNodes` (5000) bytes;
    /// its heap footprint under the allocator's chunk rule is 164,520 B
    /// (≈ 0.16 MiB) -- inside the fixed-run term below and small beside the VM
    /// caps. The `execute` path retains nothing comparable: a `ProgramExecuted`
    /// event's outputs reach state through `Events::append`, a host storage
    /// append, so they never reside in the Wasm heap this bound governs.
    ///
    /// Sizing (V-A step-0, measured through `sc_executor::WasmExecutor` with the
    /// node's default heap; harness `runtime/tests/vm_heap_census.rs`). The
    /// importer heap a block can be made to hold is:
    ///
    /// ```text
    ///   Σ_orders(k·L)   order sweep + holders + vec clones     20.99·L measured (k), 24·L pinned
    /// + fixed_run       worst case, L-independent (below)       0.45 MiB
    /// + block_residency valid block through finalize (census d)  62.97 MiB
    /// + non_vm_baseline maximal submit_proof decode             3.27 MiB
    /// ```
    ///
    /// `fixed_run` is the measured worst case of every per-run allocation the
    /// VM memory meter does not charge (census test `i_worst_case_fixed_run`):
    /// a `MaxProgramSize` (64 KiB) program, loaded and decoded, that the
    /// structural gate admits; the value stack pushed to its 8,192-entry
    /// limit; all 256 registers and output slots; `MaxLoopDepth` (32) nested
    /// loops; and a `TARGET`/`JUMP` chain filling the blocks `MaxProgramBlocks`
    /// allows, so decode's jump table and its scan temporaries are at their
    /// largest. The value stack is bounded by xqvm's `STACK_LIMIT` (8,192 `i64`
    /// entries), not by the memory meter, so it is accounted for here. The
    /// loop stack is bounded by `MaxLoopDepth` for a program stored under xqvm
    /// 0.6.0's jump-span phase (W1-011; see the precondition below); under
    /// 0.5.0 a back-edge could pile up `LOOP_LIMIT`
    /// (8,192) uncharged frames (933,504 B with `ITER` slice copies), which
    /// census `i` now asserts the verifier rejects.
    ///
    /// Importer heap net of an empty block, the larger of the two census
    /// programs: 0.453 MiB (474,784 B with the jump chain; 471,944 B without);
    /// the HALT-only baseline 0.025 MiB. Census `i` also runs two programs the
    /// structural gate admits and the full checker refused: every holder at its
    /// maximum and then the 8,193rd push (`VmStackOverflow`), 474,784 B, the
    /// same as the completed run, so a fault does not raise the high-water
    /// mark; and the stack filled from a 3-byte loop body, 149,464 B.
    ///
    /// At `L = 1 MiB`, on the measured terms: 20.99 + 0.45 + 62.97 + 3.27 ≈
    /// 87.7 MiB (31.5 % free). The budget test sums the PINNED terms, and that
    /// sum is the gate: 24 × 1 + 1 (fixed-run allowance) + 64 + 4 + 86
    /// (revive-Σ, `REVIVE_SIGMA`) = **179 MiB**; with the 25 % floor (64 MiB)
    /// of the 256 MiB heap, **243 MiB ≤ 256 MiB**, a margin of 13 MiB. (Before
    /// revive's term and the R2 heap: 93 MiB, 125 ≤ 128.) For census `k`'s combined
    /// block, the summed measured terms (84.4) exceed its real high-water
    /// (75.0), because Σ vs empty and census d both contain the block-level
    /// share; this is a property of that block, not a bound.
    ///
    /// **What the pinned sum bounds.** QUI-2548 is closed by `BlockLength`
    /// (Normal 3.5 MiB, Operational 3.75 MiB): no admitted extrinsic carries a
    /// payload past the 4 MiB allocator order, and census d measures the
    /// Operational class (a signed `set_code`, included though it fails at
    /// dispatch) up to its limit. An unsigned `eth_transact`, whose decode and
    /// signer recovery hold further copies of its payload, is capped at
    /// [`crate::MAX_ETH_TRANSACT_PAYLOAD`] before the runtime decodes it (pool
    /// validation, block building and import; A10b, A10c), and census d
    /// measures it up to the cap, under the remark family's 61.97 MiB. The other extrinsic classes are small or already
    /// in a measured family: Mandatory is the timestamp inherent only;
    /// unsigned election pages are bounded by `MinerMaxLength` (128 KiB);
    /// equivocation reports carry key-ownership proofs bounded by type
    /// ([`key_owner_proof`], GregoAI 006): a proof over
    /// [`key_owner_proof::MAX_PROOF_NODES`] nodes, or with a node over
    /// [`key_owner_proof::MAX_PROOF_NODE_BYTES`], fails at decode, so a
    /// report carries at most 383 × 1,511 B of nodes (about 584 KB signed);
    /// one over [`key_owner_proof::MAX_PROOF_BYTES`] (205,716 B) in total is
    /// rejected by the proof systems' total-bytes guard before `Historical`
    /// builds a trie from its nodes. A signed GRANDPA report is a free-length
    /// signed Normal call, so it is in the remark family: census d measures a
    /// block of six decode-max reports (all that `BlockLength` admits) at
    /// 33.52 MiB of importer heap, and one of 17 reports just within the
    /// total, which reach `Historical`, at 29.31 MiB, under the family's
    /// 61.97 MiB. A BABE report is not covered by that bound: its two headers
    /// each carry an unbounded `Vec<DigestItem>`, which expands on decode up
    /// to the 16 MiB call-decode limit (QUI-2790); signed Normal calls with a
    /// free-length argument (`set_keys`'s proof) are the remark family, by
    /// encoded length. So the pinned sum is an upper bound on the importer
    /// heap for those classes -- VM runs (Σ and the fixed run), the largest
    /// non-VM dispatch, and the residency of every block the builder admits,
    /// Normal, Operational and `eth_transact` -- under the structural-gate
    /// precondition below, **except** for arguments that expand on decode
    /// (BABE report headers' digests, nested calls such as `utility::batch`'s,
    /// signed election pages, whose compact solution decodes a
    /// `Vec<(Compact<u32>, Compact<u16>)>` with no voter bound): for those it
    /// is not an upper bound until QUI-2790. Revive's contract execution has
    /// its own term, [`REVIVE_SIGMA`] (CreateX unit; before it, execution was
    /// closed by origin, QUI-2549, see [`VM_BLOCK_RESIDENCY`]).
    ///
    /// 16 MiB (the
    /// original value) put the budget past 128 MiB: five `execute` calls built
    /// a block only its author could import.
    ///
    /// Before the R2 heap and revive's term (128 MiB heap, a 93 MiB budget at 1 MiB):
    ///
    /// | cap   | Σ measured | Σ pin | pinned sum | free   | 25 % floor | worst real block    |
    /// |-------|------------|-------|------------|--------|------------|---------------------|
    /// | 1 MiB | 20.99·L    | 24    | 93 MiB     | 27.3 % | passes     | 75.012 MiB, 41.4 %  |
    /// | 2 MiB | 19.31·L *  | 24    | 117 MiB    | 8.6 %  | fails      | 76.936 MiB, 39.9 % †|
    /// | 4 MiB | -          | 24    | 165 MiB    | -      | fails      | -                   |
    ///
    /// (Under xqvm 0.6.0. The 2 MiB row was MEASURED on a throwaway build with
    /// both caps at 2 MiB, census `k` and `j` at that cap, not extrapolated,
    /// and census `k` re-measured there with the `linear_anchored` run:
    /// Σ 19.3093·L, the budget test passing with Σ 20, and the combined block
    /// importing at 76.936 MiB high-water. * That was before the
    /// `EQUALITY`/`ATLEASTW` clone holders, which 2 MiB was not re-measured
    /// with. At the Σ pin of 24 and the block-residency term of 64 MiB its
    /// pinned sum fails the floor (117 + 32 = 149 MiB > 128). † Its real block
    /// carried a remark below the 2 MiB payload cliff (see
    /// [`VM_BLOCK_RESIDENCY`]), so it understates. It is kept as evidence for any later raise; a different
    /// cap needs Σ re-measured there before it is pinned.)
    ///
    /// PRECONDITION (claude_reviewer's repin R8; !132 release blocker 5). The
    /// terms here -- the fixed run, Σ and the "at most `MaxLoopDepth` frames"
    /// claims -- hold only on a chain whose every `Programs` entry passes the
    /// structural gate (`pallet_xqvm::structural_gate`: xqvm 0.6.0's
    /// loop-nesting and jump-span phases). A fresh genesis satisfies it. The
    /// gate runs only at `store_program`; `execute` and the mempool transform
    /// decode and run what is stored without re-checking (pallet-xqvm's test
    /// `execute_does_not_re_verify_a_stored_program` pins this for `execute`),
    /// and the mempool's spec registration (`insert_job_spec` →
    /// `validate_programs`) checks only that each program exists and decodes.
    /// A program stored before 0.6.0 can still pile up loop frames under this
    /// runtime: 933,504 B of fixed run and about 26.7·L of Σ (measured at 1 MiB
    /// with the 0.5.0 pile-up runs under this runtime; 28.64·L under 0.5.0),
    /// past both pins. If such a chain is ever upgraded in place, run the
    /// structural gate over the stored programs and remove every one it refuses
    /// first.
    ///
    /// Why 1 MiB (owner decisions of 2026-11-22). Under xqvm 0.5.0 the cap went
    /// 2 MiB → 1.5 MiB when `ITER` pile-ups raised Σ from 20·L to 29·L, then
    /// 1.5 MiB → 1 MiB when 1.5 MiB, not a power of two, reached the next
    /// allocator order (29.52·L, 30.24·L with every holder class). xqvm 0.6.0
    /// (W1-011, W1-013) removes both effects for programs that pass its
    /// structural gate (the precondition above), and at the Σ pin of 20 that
    /// then applied, 2 MiB would have passed the floor again; at today's pin
    /// of 24 it does not (table above). The owner kept 1 MiB in favour of margin
    /// (decision of 2026-11-22, dec_20261122_225113_7840c1d4). The summed
    /// upper bound is the gate; a real block is only a second check. At 1 MiB
    /// that check reads (census `k` at bench-bot `7be4441`, each block the
    /// largest an author can build of its shape): the mixed sweep plus the
    /// holder runs alone, 19.98 MiB net; the 2 MiB + 1 KiB remark on census d's
    /// plateau followed by the 97 VM runs that still fit after it (taken from
    /// the end of the list), 54.603 MiB high-water (57.3 % free), or by the 36
    /// that fit from the start, 53.252 MiB; all 119 runs then the largest
    /// remark that fits (1,138,671 B), 31.734 MiB; all 119 runs then the
    /// largest signed `set_code` that fits (2,382,066 B, now bound by weight),
    /// 45.734 MiB (64.3 % free). Since the stable2612 decode weight the remark
    /// plus all 119 runs no longer fits one block (it measured 53.932 MiB at
    /// `eaf4378`, before the bench-bot weights). Census `g` measures the
    /// sweep without the holders separately.
    ///
    /// Headroom for legitimate work, as measured rather than assumed. No
    /// legitimate on-chain `execute` workload exists today: the live testnet's
    /// `Programs` map is empty (and on main, e40cfba filters `store_program`).
    /// Two runs were executed and measured (census test
    /// `e_largest_legitimate_run`):
    /// - a synthetic model-building run, the seeded `linear` program building
    ///   a 4,096-variable model: 0.198 MiB of author heap;
    /// - the maximal mempool transform (20 × 5,000 spins through an identity
    ///   program on the real transform path), the largest run the runtime
    ///   performs: about 160 KB charged per VM, the `INPUT` copy (5,000 × 16 B)
    ///   plus the `OUTPUT` copy; its 40 KB calldata `Vec<i64>` sits outside the
    ///   charge.
    ///
    /// So 1 MiB is about 6.5× the maximal identity transform. Separately, an
    /// observation about the corpus rather than a heap measurement: the 196
    /// xquad conformance vectors at the pinned revision assemble to at most
    /// 16,403 B of bytecode (one stack-overflow stress vector; every other is
    /// at most 1,047 B, median 30 B). Bytecode size does not bound allocation
    /// (`PUSH n; BSMX` spends the full cap from a few bytes). As a heap
    /// measurement, run natively on every vector: each one that succeeds under
    /// the chain's budget charges at most 2,016 B of VM memory. Two
    /// `xqmx-grid` vectors (`allocator_size_at_the_maximum`,
    /// `model_growth_onto_the_maximum`) are designed SUCCESSES at their own
    /// 64 GiB budget; on chain the meter refuses them with
    /// `VmMemoryLimitExceeded` before allocating, which the on-chain replay
    /// accepts. Re-measure when a real model-building transform is proposed.
    ///
    /// It is not derived from `MaxStepLimit`, and must not be: the step budget
    /// bounds allocation only incidentally (a sample costs one step and eight
    /// bytes per element), so it alone would permit an allocation well past the
    /// heap. The pinned budget test below restates each measured term; its Σ term
    /// is pinned at 24·L, above census `k`'s 20.99·L at the shipped cap with
    /// every holder class (see [`VM_SIGMA_ORDERS_PER_L`] for the headroom).
    pub const MaxVmMemory: u64 = 1_048_576;

    /// Maximum bytes a single compute-mempool transform run may allocate inside
    /// the VM. A distinct constant from [`MaxVmMemory`] so the `execute` and
    /// transform caps can diverge, but set to the same 1 MiB today (the
    /// budget uses the larger of the two, so both must move together): the mempool
    /// builds a fresh `Vm` with the full cap per solution
    /// (`quantum-compute-mempool/src/xqvm.rs`), one instance at a time, so the
    /// same `Σ_orders(k·L)` argument bounds the per-run VM memory. A transform
    /// transports at most `QuantumMaxNodes` (5000) i64 spins, ~40 KiB, well
    /// under the cap. What the per-run cap does *not* cover is the per-extrinsic
    /// retained output: `submit_solution` keeps a `transformed: Vec<Vec<i8>>`
    /// live across all of a batch's per-solution VMs, bounded by
    /// `QuantumMaxSolutions` (20) × `QuantumMaxNodes` (5000) bytes of payload,
    /// 164,520 B of heap by the allocator's chunk rule, and freed when the
    /// extrinsic ends. See [`MaxVmMemory`]; the pinned budget
    /// test accounts for it inside the fixed-run term.
    pub const MaxTransformVmMemory: u64 = 1_048_576;

    /// Derived from block weight budget so a single execute call always
    /// fits in one block.  Uses 50 % of the normal dispatch budget to
    /// leave room for other extrinsics in the same block.
    ///
    /// Falls automatically as the per-step price rises: with the price
    /// measured rather than assumed, this is roughly an order of magnitude
    /// below the ~750M steps the hand-set constant used to permit. That is the
    /// point -- the old limit allowed a single extrinsic to run for over ten
    /// seconds against a two-second block budget.
    pub MaxStepLimit: u64 = {
        let normal = RuntimeBlockWeights::get()
            .get(frame_support::dispatch::DispatchClass::Normal)
            .max_total
            .unwrap_or(RuntimeBlockWeights::get().max_block);
        // Reserve half for other extrinsics.
        let budget = normal.ref_time() / 2;
        // Subtract the worst-case decode overhead, then divide by per-step cost.
        let base = pallet_xqvm::SubstrateWeight::<Runtime>::execute(MaxProgramSize::get(), MaxOutputSlots::get())
            .ref_time();
        let per_step = XqvmWeightPerStep::get().ref_time().max(1);
        budget.saturating_sub(base) / per_step
    };
}

/// Configure the XQVM pallet for on-chain bytecode execution.
impl pallet_xqvm::Config for Runtime {
    type RuntimeEvent = RuntimeEvent;
    type Currency = Balances;
    type RuntimeHoldReason = RuntimeHoldReason;
    // A stored program is priced at the chain storage price like Revive's
    // code blobs: one item for the program plus its bytes. At `MaxProgramSize`
    // the per-byte part is 0.655 UNIT, so a full 64 KiB program locks up
    // roughly 0.855 UNIT in total, returned when the program is removed.
    type DepositBase = StorageDepositPerItem;
    type DepositPerByte = StorageDepositPerByte;
    type MaxProgramSize = MaxProgramSize;
    type MaxProgramBlocks = MaxProgramBlocks;
    type MaxLoopDepth = MaxLoopDepth;
    type MaxCallDataLen = MaxCallDataLen;
    type MaxOutputSlots = MaxOutputSlots;
    type MaxStepLimit = MaxStepLimit;
    type MaxVmMemory = MaxVmMemory;
    type WeightPerStep = XqvmWeightPerStep;
    type WeightInfo = pallet_xqvm::SubstrateWeight<Runtime>;
}

parameter_types! {
    pub const QuantumMaxNodes: u32 = 5_000;
    pub const QuantumMaxEdges: u32 = 50_000;
    pub const QuantumMaxSolutions: u32 = 20;
    /// VM steps shared by every solution in one submission. Every submission
    /// reserves this up front, so it sets how many fit in a block.
    pub const QuantumMaxTransformSteps: u64 = 5_000_000;
    pub const QuantumMaxBidMiners: u32 = 16;
    pub const QuantumMaxOrdersPerProposer: u32 = 32;
    pub const QuantumMaxDeadlineBlocks: BlockNumber = 1_000;
    pub const QuantumMaxBlockWait: BlockNumber = 100;
    /// W3-001 (rework C3): the shortest block wait and deadline, 4, so a
    /// commitment has three later blocks to reveal in.
    pub const QuantumMinBlockWait: BlockNumber = 4;
    /// W3-001 rework: the most leftover answer commitments `on_idle` deletes
    /// in one block, above the at most about 2,209 commits a full Normal class
    /// admits (its maximum over a commit's call weight; length admits more).
    pub const QuantumMaxCommitmentCleanupPerBlock: u32 = 4_096;
    pub const QuantumMinReward: Balance = UNIT;
    /// Root of the compute-mempool's per-order reward escrow accounts (W1-006).
    pub const QuantumEscrowPalletId: frame_support::PalletId = frame_support::PalletId(*b"qp/escrw");
    pub const QuantumResultTtlBlocks: BlockNumber = 10_000;
    // Audit retention policy is 28 eras, independent of the unbonding period.
    pub const QuantumOrderRetentionBlocks: BlockNumber = 28 * 6 * crate::network_params::EPOCH_DURATION_SLOTS as u32;
    pub const QuantumPowMaxNodes: u32 = 5_000;
    pub const QuantumPowMaxEdges: u32 = 50_000;
    pub const QuantumPowMaxSolutions: u32 = 32;
    pub const QuantumPowMinNodes: u32 = 16;
    /// Decay rate unit. The threshold stays fixed for the first 100 chain
    /// blocks after a qblock, then eases continuously at 4.9375% of the
    /// remaining gap to the easy bound per 100 overdue blocks (subject to
    /// the one-energy-unit floor per epoch). The gate is set separately by
    /// `TARGET_PROOF_BLOCKS` in pallet-quantum-pow; retune both together.
    pub const QuantumPowEpochLength: BlockNumber = 100;
    pub const QuantumPowMinerDeposit: Balance = UNIT;
    pub const QuantumPowBlockReward: Balance = UNIT;
    /// Inclusive bounds for the council-settable qblock reward. The floor keeps
    /// a win worth more than the miner's deposit; the ceiling bounds what one
    /// subnet pot can pay out before the emission budget is re-planned.
    pub const QuantumPowMinBlockReward: Balance = UNIT / 10;
    pub const QuantumPowMaxBlockReward: Balance = 100 * UNIT;
    /// Round-length target for the difficulty controller, in blocks (~10 min at
    /// 6s blocks), and the council's allowed range. The floor sits above the
    /// fast-proof anchor (60 blocks) so the hardening band keeps an interior.
    pub const QuantumPowTargetProofBlocks: u32 = 100;
    pub const QuantumPowMinTargetProofBlocks: u32 = 80;
    pub const QuantumPowMaxTargetProofBlocks: u32 = 400;
    pub const QuantumPowMaxProofsPerBlock: u32 = 8;
    /// Bound on the miners with an accepted proof in one block (W3-009): past
    /// `QuantumPowMaxProofsPerBlock` a better proof still replaces the best,
    /// so the submitter set must not bind before the block does. The runtime
    /// charges the composed `submit_proof` weight; its cheapest accepted case
    /// (`MinNodes` 16 nodes, one edge, one solution) is ~5.39e9 ps on the
    /// 08ac62e reference weights, so a 1.5e12 ps Normal block admits at most
    /// ~278. 400 leaves room for a
    /// regeneration that makes the base cheaper; the set costs only its
    /// decode (~17.8 us native at 300 entries, ~12.8 KB encoded at 400). The
    /// runtime test `the_proof_submitter_bound_covers_a_normal_block_of_the_
    /// cheapest_proofs` is the source of truth for the inequality.
    pub const QuantumPowMaxProofSubmittersPerBlock: u32 = 400;
    /// Upper bound on the cardinality of `allowed_h_values`, `allowed_j_values`,
    /// and `allowed_spin_values` per registered topology. Set well above the
    /// expected real-world maximum (the legacy ternary spec uses 3 for h; the
    /// Advantage2_system1 zero-field spin-glass spec uses 1 for h, 2 for j,
    /// 2 for spin) so future hardware-spec changes don't force a runtime
    /// upgrade.
    pub const QuantumPowMaxAllowedValues: u32 = 32;
    /// Energy-curve calibration: per-mille `c` values that define the
    /// `(max_energy, knee_energy, min_energy)` triple via
    /// `expected_gse` on the default topology and its h/J value
    /// specs. Defaults `(0.700, 0.725, 0.750)` keep the hard edge difficult
    /// without pushing the threshold into the known-impossible range.
    pub const QuantumPowCurveCEasyMilli: u32 = 700;
    pub const QuantumPowCurveCKneeMilli: u32 = 725;
    pub const QuantumPowCurveCHardMilli: u32 = 750;

    pub const MinerRegistryMaxNodeIdBytes: u32 = 64;
    pub const MinerRegistryMaxNodeNameBytes: u32 = 64;
    pub const MinerRegistryMaxPublicHostBytes: u32 = 253;
    pub const MinerRegistryMaxRpcEndpointBytes: u32 = 256;
    pub const MinerRegistryMaxRpcEndpoints: u32 = 8;
    pub const MinerRegistryMaxMinerSpecs: u32 = 16;
    pub const MinerRegistryMaxMinerLabelBytes: u32 = 64;
    pub const MinerRegistryMaxMinerBackendBytes: u32 = 32;
    pub const MinerRegistryMaxMinerDeviceIdBytes: u32 = 128;
    // schema-v2 `system_info` bounds, sized off measured payloads (worst-case
    // 8-GPU survey ~787 B), leaving generous headroom.
    pub const MinerRegistryMaxOsStringBytes: u32 = 64;
    pub const MinerRegistryMaxCpuBrandBytes: u32 = 96;
    pub const MinerRegistryMaxArchBytes: u32 = 16;
    pub const MinerRegistryMaxGpuVendorBytes: u32 = 16;
    pub const MinerRegistryMaxGpuNameBytes: u32 = 96;
    pub const MinerRegistryMaxGpus: u32 = 16;
    // schema-v2 `runtime` block: version strings run ~16 B; image refs with a
    // registry path + digest can reach ~120 B.
    pub const MinerRegistryMaxRuntimeVersionBytes: u32 = 48;
    pub const MinerRegistryMaxDockerImageBytes: u32 = 256;
    pub const MinerRegistryDescriptorDepositBase: Balance = MILLI_UNIT;
    pub const MinerRegistryDescriptorDepositPerByte: Balance = MICRO_UNIT;
    // W1-009 retention (O-D1): 5,040 qblocks = 28 days x 180 qblocks/day (one
    // qblock per 80 blocks x 6 s = 480 s). The coordinator reads only the
    // current candidate qblock; older history is kept for auditing only.
    pub const MinerRegistryParticipationRetention: u64 = 5_040;
    // Per-block `clear_prefix` limit for retention pruning; matches the
    // upper bound of the `prune_participation` benchmark component.
    pub const MinerRegistryMaxParticipationPrunePerBlock: u32 = 1_000;
}

/// Family revisions that `register_topology` admits for proof of work.
///
/// Every canonical family. Listing a contract lets Root register a topology
/// for it; Root still decides which topology is mineable. The benchmarks
/// register their worst-case fixtures from the same list. See
/// `docs/family-activation.md`.
pub struct QuantumPowFamilies;
impl frame_support::traits::Get<&'static [pallet_quantum_pow::Contract]> for QuantumPowFamilies {
    fn get() -> &'static [pallet_quantum_pow::Contract] {
        quantum_validation::families::CONTRACTS
    }
}

/// The source owns bounded, content-addressed bytes admitted by pallet-xqvm's
/// size, basic-block and loop-depth guards. No program storage is duplicated.
pub struct QuantumProgramSource;
impl pallet_quantum_compute_mempool::xqvm::ProgramLookup<Hash> for QuantumProgramSource {
    fn program(hash: &Hash) -> Option<alloc::vec::Vec<u8>> {
        pallet_xqvm::Programs::<Runtime>::get(hash).map(|bytes| bytes.into_inner())
    }
}

parameter_types! {
    // Conservative reuse of the bounded execute base for every possible VM
    // instance, including lookup/decode, setup and proof. The adapter decodes
    // once, so repeated decode/read charges overestimate that part of the batch.
    // A transform VM gets exactly `TRANSFORM_OUTPUT_SLOTS` (1) output slots, so
    // that is what each instance is charged for -- not `MaxOutputSlots`, whose
    // worst case is a user `execute` and stays in the MaxStepLimit derivation.
    pub QuantumProgramLookupWeight: Weight =
        pallet_xqvm::SubstrateWeight::<Runtime>::execute(
            MaxProgramSize::get(),
            pallet_quantum_compute_mempool::xqvm::TRANSFORM_OUTPUT_SLOTS,
        )
        .saturating_mul(u64::from(QuantumMaxSolutions::get()));
    // Registration checks up to two programs; the call charges each bound.
    // Since QUI-2516 a check is a `Programs` lookup and a decode, nothing
    // more (`validate_programs`): no static verification, and no store,
    // hold or event. Priced as pallet-xqvm's `execute` at `MaxProgramSize`
    // with no output slots -- one `Programs` read and a decode of a maximal
    // program in its worst per-byte shape, plus a one-step VM run this check
    // does not make -- a conservative bound. It was `store_program`'s weight,
    // which also priced the verifier and the storage writes.
    pub QuantumProgramValidationWeight: Weight =
        pallet_xqvm::SubstrateWeight::<Runtime>::execute(MaxProgramSize::get(), 0);
}

// QUIP-26: rank-weighted TopN has the smallest tail share. Keep the
// production constants above ED, independently of the defensive payout skip.
const _: () = {
    let winners = pallet_quantum_compute_mempool::types::MAX_REWARD_WINNERS as u128;
    assert!(
        QuantumMinReward::get() / (winners * (winners + 1) / 2) >= EXISTENTIAL_DEPOSIT,
        "minimum compute reward permits a sub-ED winner share"
    );
};

impl pallet_quantum_compute_mempool::Config for Runtime {
    type RuntimeEvent = RuntimeEvent;
    type Currency = Balances;
    type MaxNodes = QuantumMaxNodes;
    type MaxEdges = QuantumMaxEdges;
    type MaxSolutions = QuantumMaxSolutions;
    type MaxBidMiners = QuantumMaxBidMiners;
    type MaxOrdersPerProposer = QuantumMaxOrdersPerProposer;
    type MaxDeadlineBlocks = QuantumMaxDeadlineBlocks;
    type MaxBlockWait = QuantumMaxBlockWait;
    type MinReward = QuantumMinReward;
    type ResultTtlBlocks = QuantumResultTtlBlocks;
    type OrderRetentionBlocks = QuantumOrderRetentionBlocks;
    type DefaultIsingSpecId = pallet_quantum_compute_mempool::CanonicalDefaultIsingSpecId<Runtime>;
    type ProgramSource = QuantumProgramSource;
    type MaxTransformStepsPerSubmission = QuantumMaxTransformSteps;
    type MaxVmMemory = MaxTransformVmMemory;
    type VmWeightPerStep = XqvmWeightPerStep;
    type VmProgramLookupWeight = QuantumProgramLookupWeight;
    type VmProgramValidationWeight = QuantumProgramValidationWeight;
    type VM = pallet_quantum_compute_mempool::xqvm::XqvmAdapter<Runtime>;
    type EscrowPalletId = QuantumEscrowPalletId;
    // W3-006: job orders pay storage at the same rates as stored programs.
    type OrderDepositPerItem = StorageDepositPerItem;
    type OrderDepositPerByte = StorageDepositPerByte;
    type MinBlockWait = QuantumMinBlockWait;
    type MaxCommitmentCleanupPerBlock = QuantumMaxCommitmentCleanupPerBlock;
    type WeightInfo = pallet_quantum_compute_mempool::weights::SubstrateWeight<Runtime>;
}

impl pallet_quantum_pow::Config for Runtime {
    type RuntimeEvent = RuntimeEvent;
    type Currency = Balances;
    type MaxNodes = QuantumPowMaxNodes;
    type MaxEdges = QuantumPowMaxEdges;
    type MaxSolutions = QuantumPowMaxSolutions;
    type MinNodes = QuantumPowMinNodes;
    type EpochLength = QuantumPowEpochLength;
    type MinerDeposit = QuantumPowMinerDeposit;
    type BlockReward = QuantumPowBlockReward;
    type MinBlockReward = QuantumPowMinBlockReward;
    type MaxBlockReward = QuantumPowMaxBlockReward;
    // QBlock reward and round-length changes are council business (2/3
    // motion), not Root.
    type AdminOrigin = validator_onboarding::FoundationOrRoot;
    type TargetProofBlocks = QuantumPowTargetProofBlocks;
    type MinTargetProofBlocks = QuantumPowMinTargetProofBlocks;
    type MaxTargetProofBlocks = QuantumPowMaxTargetProofBlocks;
    type RewardPayment = pallet_emission_controller::SubnetRewards<
        Runtime,
        { pallet_emission_controller::ISING_SUBNET },
    >;
    type MaxProofsPerBlock = QuantumPowMaxProofsPerBlock;
    type MaxProofSubmittersPerBlock = QuantumPowMaxProofSubmittersPerBlock;
    type MaxAllowedValues = QuantumPowMaxAllowedValues;
    type CurveCEasyMilli = QuantumPowCurveCEasyMilli;
    type CurveCKneeMilli = QuantumPowCurveCKneeMilli;
    type CurveCHardMilli = QuantumPowCurveCHardMilli;
    type PowFamilies = QuantumPowFamilies;
    type WeightInfo = pallet_quantum_pow::weights::SubstrateWeight<Runtime>;
}

pub struct RuntimeQBlockIds;

impl pallet_miner_registry::QBlockIdProvider for RuntimeQBlockIds {
    fn latest_qblock_id() -> Option<u64> {
        pallet_quantum_pow::Pallet::<Runtime>::latest_qblock_id()
    }
}

impl pallet_miner_registry::Config for Runtime {
    type RuntimeEvent = RuntimeEvent;
    type Currency = Balances;
    type QBlockIds = RuntimeQBlockIds;
    type MaxNodeIdBytes = MinerRegistryMaxNodeIdBytes;
    type MaxNodeNameBytes = MinerRegistryMaxNodeNameBytes;
    type MaxPublicHostBytes = MinerRegistryMaxPublicHostBytes;
    type MaxRpcEndpointBytes = MinerRegistryMaxRpcEndpointBytes;
    type MaxRpcEndpoints = MinerRegistryMaxRpcEndpoints;
    type MaxMinerSpecs = MinerRegistryMaxMinerSpecs;
    type MaxMinerLabelBytes = MinerRegistryMaxMinerLabelBytes;
    type MaxMinerBackendBytes = MinerRegistryMaxMinerBackendBytes;
    type MaxMinerDeviceIdBytes = MinerRegistryMaxMinerDeviceIdBytes;
    type MaxOsStringBytes = MinerRegistryMaxOsStringBytes;
    type MaxCpuBrandBytes = MinerRegistryMaxCpuBrandBytes;
    type MaxArchBytes = MinerRegistryMaxArchBytes;
    type MaxGpuVendorBytes = MinerRegistryMaxGpuVendorBytes;
    type MaxGpuNameBytes = MinerRegistryMaxGpuNameBytes;
    type MaxGpus = MinerRegistryMaxGpus;
    type MaxRuntimeVersionBytes = MinerRegistryMaxRuntimeVersionBytes;
    type MaxDockerImageBytes = MinerRegistryMaxDockerImageBytes;
    type DescriptorDepositBase = MinerRegistryDescriptorDepositBase;
    type DescriptorDepositPerByte = MinerRegistryDescriptorDepositPerByte;
    type ParticipationRetention = MinerRegistryParticipationRetention;
    type MaxParticipationPrunePerBlock = MinerRegistryMaxParticipationPrunePerBlock;
    type WeightInfo = pallet_miner_registry::weights::SubstrateWeight<Runtime>;
}

/// The importer-heap budget's allowance for the L-independent fixed per-run
/// term (see [`MaxVmMemory`]). Shared by the budget test and the census.
/// 1 MiB: covers the measured worst run (474,784 B) plus the mempool's
/// retained transform (164,520 B). It was 1.25 MiB under xqvm 0.5.0, whose
/// `ITER` loop-frame pile-up measured 933,504 B; 0.6.0 (W1-011) makes that
/// unstorable. Holds only while every stored program passes the structural
/// gate: see the precondition in [`MaxVmMemory`]'s docs. No runtime
/// parameter derives from it.
#[doc(hidden)]
pub const VM_FIXED_RUN_ALLOWANCE: u64 = 1_048_576;

/// The measured worst case of that term: census test `i_worst_case_fixed_run`,
/// the larger of its two programs (the jump chain filling `MaxProgramBlocks`,
/// under xqvm 0.6.0), importer heap net of an empty block. The census
/// asserts it measures no more than this, and the budget test builds on it.
///
/// Census `i` also measures two programs the structural gate admits and the
/// full checker refused: every holder at its maximum then a `VmStackOverflow`
/// (474,784 B, the same), and a stack-filling loop (149,464 B).
///
/// Like the allowance, it holds only while every stored program passes the
/// structural gate (the precondition in [`MaxVmMemory`]'s docs; `execute`
/// does not re-check).
///
/// Raise only with a measured census `i` run; a raise above
/// `VM_FIXED_RUN_ALLOWANCE - vm_transform_retained_heap()` requires
/// re-budgeting.
#[doc(hidden)]
pub const VM_FIXED_RUN_MEASURED: u64 = 474_784;

/// Whole-block VM growth across allocator orders, as a multiple of the per-run
/// cap L, under xqvm 0.6.0. The mixed-family order sweep alone measured
/// 17.32·L at the shipped 1 MiB (census `c_block_order_sweep_at_emulated_caps`,
/// with the worst-order `linear_anchored` model); with the register, `OUTPUT`
/// and stack holders, 19.30·L.
///
/// **The pin, 24, is empirical with stated headroom, not a tight measured
/// ceiling.**
///
/// Measured (census, `--release`, both runtimes), with every holder class:
/// register and OUTPUT holders, the stacks, the `EQUALITY`/`ATLEASTW` vec
/// clones in every order, `ATLEASTW`'s success path with slacks, and single
/// runs that fill one order with several families at once (`mix_clone`,
/// `models_mix`, `holders_iter`: samples, OUTPUT clones, `MaxLoopDepth` ITER
/// frames, a vec and its two clones). Every run is checked natively to be one
/// a chain at that real cap makes.
/// - **Census `k`, at the shipped 1 MiB cap, defines the pin: 20.99·L** vs
///   the empty block (20.9910). Its real combined block, with the worst remark
///   on census d's plateau, peaks at 75.012 MiB, 41.4 % of the heap free.
/// - The analytic per-order ceiling (claude_reviewer's R8 on A6c..A6f) is
///   **20.54·L at 1 MiB** (20.82 / 20.65·L' at 256 / 512 KiB), an upper
///   bound on the VM's per-order share: it sums, per allocator order, the
///   most chunks one legal run can hold there (the freeing-bump allocator
///   never splits, coalesces or moves chunks between orders, so each order
///   keeps the high-water mark of any run). With the fixed run's share
///   (0.45 MiB, ≈ 0.45·L) that is ≈ 20.99·L. Census `k` brackets the VM's
///   share rather than isolating it: 20.99 vs the empty block also counts
///   block-level allocations, and 19.22 net of the same-count control is a
///   lower bound. The measurement is consistent with the ceiling; how close
///   the two figures are is not evidence that either is tight.
/// - Census `j` is a scale check at emulated caps: 23.59 / 20.53 / 20.99·L'
///   at 256 KiB / 512 KiB / 1 MiB vs the empty block. At a small L' that
///   includes allocations that do not scale with L' -- the fixed run and
///   block-level overhead -- divided by L'. The step of about 0.56 MiB
///   (about 2·L') at 256 KiB, which any added extrinsic causes, a `halt` run
///   included, is a block-level allocation made when the block finalizes (at
///   256 KiB the 85th extrinsic crosses an allocator doubling; the same block
///   trapped at apply does not show it), not VM growth. Net of a same-count
///   `halt` control block,
///   a lower bound on the VM's share, `j` measures 16.99 / 17.16 / 19.26.
/// - **Gates.** STOP if census `k` at the shipped cap exceeds the pin vs the
///   empty block, or if any census `j`/`k` figure net of the same-count
///   control exceeds it (a lower bound, so conclusive). Census `j` vs the
///   empty block over the pin is reported and investigated, not a STOP.
///   **Never raise the pin to fit a measurement.**
/// - The ~3·L between the measured 20.99 and the pin is headroom for holder
///   shapes nobody has tried: each new shape so far raised the measurement.
///
/// The ceiling's assumptions; each is a RE-MEASURE TRIGGER:
/// 1. every xqvm buffer is at most twice its charge, except `BTreeMap` leaves;
/// 2. uncharged temporaries: at most two are live per run in any allocator
///    order above 4 KiB -- the `EQUALITY`/`ATLEAST`/`ATLEASTW` pre-charge
///    clones (QUI-2546). A successful `ATLEAST`/`ATLEASTW` with slack
///    variables holds up to five at once (the two clones, the `usize`
///    indices, the coefficient copy and a reallocation transient), but only
///    after its expansion charge, 24·N² + 8·N bytes for N = n + slacks, has
///    passed. So N ≤ √(L/24) (209 at 1 MiB), every such buffer is at most
///    16·N + 8 bytes, and for L ≤ 1 MiB they land in orders ≤ 4 KiB. The
///    ceiling counts them as three extra chunks in every such order:
///    +0.024·L at 1 MiB, +0.048·L' at 256 KiB. Charging or borrowing these
///    temporaries tightens this; changing the expansion charge re-derives it;
/// 3. a run's holder slots are 256 registers, 256 OUTPUT slots and
///    `MaxLoopDepth` (32) ITER frames, so raising `MaxOutputSlots` or
///    `MaxLoopDepth` requires a re-measure;
/// 4. no on-chain input can carry a model (the `LVAL` exclusion; the calldata
///    tripwire test below);
/// 5. the cap is a power of two (asserted below);
/// 6. the importer's allocator is the freeing-bump one this model describes
///    (power-of-two orders, an 8-byte header, no splitting or coalescing); a
///    polkadot-sdk repin that changes the executor's allocator, or a
///    runtime-side allocator, invalidates the per-order sum and re-runs the
///    census.
///
/// Any new xqvm opcode or allocation path -- any xqvm repin -- re-runs the
/// census.
///
/// The main uncharged source is `EQUALITY`/`ATLEAST`/`ATLEASTW`'s pre-charge
/// clones and success-path temporaries (QUI-2546; reachable by programs the
/// full checker accepts too). Once xqvm charges or borrows them, re-measure
/// and tighten the pin. The pinned budget at 24 is 179 MiB, 243 MiB with
/// `MIN_FREE`; the largest pin the 256 MiB heap allows with `MIN_FREE` is 37
/// (37 + 1 + 64 + 4 + 86 + 64).
///
/// History: 20 until census covered the clones in every order, then 21, then
/// 24 with the mixed-family holders and the headroom above (A6). Under xqvm
/// 0.5.0 the `ITER` loop-frame pile-ups and the `ENERGY` clone made it
/// 28.64·L, pinned at 29; W1-011 and W1-013 remove
/// both. Derived for a power-of-two cap, and for a chain whose every stored
/// program passes the structural gate (the precondition in [`MaxVmMemory`]'s
/// docs: `execute` and the mempool transform do not re-check, so a program
/// stored under 0.5.0 still piles up, about 26.7·L of Σ measured at 1 MiB with
/// the 0.5.0 pile-up runs under this runtime; 28.64·L under 0.5.0).
#[doc(hidden)]
pub const VM_SIGMA_ORDERS_PER_L: u64 = 24;

/// Worst-case block residency in the importer heap: what a VALID block -- one
/// the builder admits, imported through finalize -- makes the importer hold,
/// measured **61.971 MiB** at the QUI-2548 block lengths (census
/// `d_encoded_block_residency_and_largest_extrinsic`, A10; 62.973 MiB under
/// the previous 5 MiB length, A6h), pinned at **64** (at least 1 MiB above).
///
/// Three components, from census d's shapes:
/// - **Decode and apply of a large extrinsic.** The worst block is one remark
///   with a payload just over 2 MiB plus fillers. The call is decoded twice --
///   by `LazyExtrinsic::decode`, then again by `do_apply_extrinsic`'s
///   re-decode -- and each decode grows two buffers in codec's
///   `decode_vec_with_len` (claude_reviewer's allocation trace,
///   `alloc-trace-cliff.log`): one ends at exactly the payload length, the
///   other doubles from 524,480 B. Step 1: a payload over 2 MiB puts the
///   exactly sized buffers in the 4 MiB order. Step 2: the doubling buffer's
///   rung 4 × 524,480 B = 2 MiB + 768 lands in the 8 MiB order; above 4 MiB +
///   1.5 KiB its next rung lands in the 16 MiB order. The opaque body and the
///   re-encoded extrinsic already sit in the 4 MiB order. Measured (A10): a
///   payload of 2 MiB − 1 holds 47.98 MiB; 2 MiB + 1 holds 53.98 (+6.0);
///   2 MiB + 768 holds 61.97 (+8.0), a plateau to about 2 MiB + 1.2 KiB, then
///   falling slowly as fewer fillers fit (55.96 MiB at the largest remark the
///   builder admits). The same block trapped at the last apply (no finalize)
///   holds 58.97 MiB of the 61.97.
/// - **The finalize re-read of `ExtrinsicData`.** `frame_system::finalize`
///   reads every extrinsic's stored bytes back to compute the extrinsics root.
/// - **The extrinsics-root encoding.** `ordered_root` `encode()`s those bytes
///   as one `Vec<Vec<u8>>`, through a buffer that starts from codec's
///   `[T]::size_hint` and grows by doubling; the freed rungs stay in their
///   orders. With the re-read, finalize adds 3.0 MiB to the worst block and up
///   to 23.0 MiB to a block of small fillers (27.3–35.0 MiB valid; 7.7–23.0
///   MiB trapped at the last apply).
///
/// Method: census d measures valid blocks only. A block that traps at apply or
/// at `final_checks` never finalizes and must never be this term's worst
/// case; census d keeps a copy of each shape trapped at the last apply (no
/// finalize) as a control. (Until A6h this term was 45 MiB, from a trapped block whose
/// remark payload sat about 1.7 KB under the 2 MiB cliff.) A cap below 2 MiB
/// on one extrinsic's payload would remove both steps; that is an owner
/// decision, and a runtime upgrade carries the Wasm (1,587,318 B today).
///
/// **Oversized Operational calls are closed by `BlockLength` (QUI-2548, owner
/// decision of 2026-11-25).** A signed Operational call -- `set_code`, or a
/// `Foundation::propose` wrapping any call -- that fails at dispatch is still
/// included and finalizes. Its payload is now bounded by the Operational limit
/// (3.75 MiB of block, header included), in the same 4 MiB allocator order as
/// the Normal class's largest remark, and census d measures the class: a
/// signed `set_code` swept across the 2 MiB cliffs holds exactly what a remark
/// of the same body holds, and the largest admitted (body 3,931,989 B) holds
/// 55.957 MiB. Census k's block of 119 VM runs plus the largest `set_code`
/// that still fits (2,382,066 B at bench-bot `7be4441`, bound by weight;
/// 3,718,826 B, bound by length, before it) imports at 45.734 MiB (64.3 %
/// free). Under
/// the previous 5 MiB length that shape, with a 4,196,352-B `set_code` (the
/// 8 MiB order), was admitted by the builder and its import failed with
/// "Allocator ran out of space".
///
/// **`eth_transact` is capped before the runtime decodes it (A10b, A10c).** An
/// unsigned `eth_transact` holds more than a remark of the same body: the
/// RLP-decoded input, the signer recovery's re-encode, `into_call`'s copy and
/// the stored encoded transaction. Uncapped, a valid block with one 2 MiB +
/// 768 B `eth_transact` and fillers held 65.975 MiB (claude_reviewer's A10 R8),
/// above this term. The runtime now refuses a payload over
/// [`crate::MAX_ETH_TRANSACT_PAYLOAD`] (1,245,184 B) before decoding it, and
/// census d measures the family up to the cap with the same fillers: calls of
/// 256 KiB to the cap hold 36.75–49.25 MiB (1.0–4.0 MiB above a remark of the
/// same body); the largest PVM instantiate (reverted under A9, not deployed)
/// holds 49.50 MiB as a legacy transaction and 49.33 MiB as an EIP-1559 one
/// whose access list fills the rest of the cap.
///
/// **Revive has its own term, [`REVIVE_SIGMA`] (CreateX unit, 2026-12-28).** This term
/// assumes no revive work in the residency-worst block: census `rg` (a revive recursion in that
/// block) measures 66.7 MiB, over this term alone and within this term plus [`REVIVE_SIGMA`],
/// which the census asserts.
///
/// **Before that, pallet-revive contract execution was closed by origin (QUI-2549):** only
/// Root and Foundation members may upload or instantiate code
/// ([`ReviveDeployOrigin`]), and a fresh genesis holds no contracts. The
/// budget had no revive term; the closure rested on measurement: under the
/// previous 5 MiB length, a block carrying a revive contract's recursion and a
/// signed `set_code` of 4 MiB or more was admitted by the builder and its
/// import failed with "Allocator ran out of space" (`eth_transact` is
/// unmeasured). **Opening deployment requires
/// a measured revive term plus limits.**
///
/// **Now deployment is open:** with CreateX at genesis, anyone deploys EVM code
/// ([`ReviveDeployOrigin`] gives the model). The revive term is [`REVIVE_SIGMA`],
/// an empirical allowance: the worst of the adversarial EVM shapes the census
/// measures, plus 25 %. It isn't a proven bound on every EVM contract; a shape
/// that measures above it trips the census STOP, and the fix is a re-measure
/// and re-pin.
#[doc(hidden)]
pub const VM_BLOCK_RESIDENCY: u64 = 64 * 1024 * 1024;

/// Maximal non-VM dispatch, pinned at 4 MiB. The two largest measured: a
/// `submit_proof` decoding the full topology meta plus the packed proof,
/// 3.27 MiB (census `f_non_vm_baseline_submit_proof`), now the larger; and a
/// `store_program` decoding a `MaxProgramSize` program at `MaxProgramBlocks`
/// and running the structural gate over it, 1.36 MiB (census
/// `l_store_program_verify_peak`: 1.340 MiB for the nested and flat shapes,
/// 1.355 MiB for the jump chain). Under the full checker that `store_program`
/// was 3.76 MiB.
#[doc(hidden)]
pub const VM_NON_VM_BASELINE: u64 = 4 * 1024 * 1024;

/// Revive's term in the importer budget, revive-Σ: 86 MiB, pinned as the measured worst + 25 %, the
/// same rule as xqvm's Σ (CreateX unit, 2026-12-28; `audit-evidence/2026-12-27-createx/census/`).
///
/// - **What it bounds:** the heap a block's contract transactions hold.
///   - **Per frame,** revive keeps attacker-sized buffers: EVM memory up to 1 MiB, its input up to
///     `CALLDATA_BYTES` (128 KiB), its code up to 24,576 B plus a jump table, and on CREATE up to
///     49,152 B of initcode. A transaction has up to 26 frames.
///   - **Per transaction,** the receipt accumulator and the eth block builder's IR hold up to the
///     2 MiB receipt limit, in classes of 2 MiB and more.
///   - **Per block,** the freeing-bump allocator reuses a freed block only in its own size class, so
///     transactions at different orders add class by class.
///   - Census `re` measures twelve variants: frame orders, repeats, order, step-wise growth,
///     calldata of each order, padded code, CREATE chains at each order, a receipt-limit
///     transaction, and combinations. At the gas limit the census picks (the smallest that
///     dispatches), a CREATE chain records one contract, not 25: the frames still go to full depth
///     and the deep CREATEs fail and unwind. A review probe at the gas that completes all 25
///     measured the same heap (27.38 against 27.37 MiB at 1 MiB constructor memory) and no layout
///     above 68.05, so the figures stand.
///   - The worst is 68.05 MiB: calldata of each order with padded code, CREATE chains at each order
///     and a receipt-limit transaction, in one block. 68.05 + 25 % = 85.07, so 86.
/// - **Declared against measured:** revive declares `MEMORY_REQUIRED` 52.5 MiB +
///   `BLOCK_BUILDER_BYTES` 9.6 MiB = 62.1 MiB per transaction. One transaction measures 26–29 MiB
///   for the plain shapes (census `ra`, `rb`, `rc`), and up to about 39 MiB with 128 KiB of
///   calldata, padded code and a log in every frame (a review probe). The declared figure is a
///   margin per transaction, not a figure to budget on; the block-level term is the measured one.
/// - **Stops:** census `re` must stay ≤ this / 1.25, each of `ra`–`rd` ≤ this, and `rg` ≤
///   [`VM_BLOCK_RESIDENCY`] + this.
#[doc(hidden)]
pub const REVIVE_SIGMA: u64 = 86 * 1024 * 1024;

/// The runtime heap in bytes: [`crate::RUNTIME_HEAP_PAGES`] 64 KiB pages, 256 MiB.
#[doc(hidden)]
pub const RUNTIME_HEAP_BYTES: u64 = crate::RUNTIME_HEAP_PAGES * 64 * 1024;

/// The importer-heap budget from the pinned terms: Σ_orders(k·L) + the
/// fixed-run allowance + block residency + the non-VM baseline + revive-Σ.
/// The budget test checks it against the heap; census `g` checks a real
/// block against it.
#[doc(hidden)]
pub fn vm_importer_budget() -> u64 {
    VM_SIGMA_ORDERS_PER_L
        .saturating_mul(MaxVmMemory::get().max(MaxTransformVmMemory::get()))
        .saturating_add(VM_FIXED_RUN_ALLOWANCE)
        .saturating_add(VM_BLOCK_RESIDENCY)
        .saturating_add(VM_NON_VM_BASELINE)
        .saturating_add(REVIVE_SIGMA)
}

/// Heap footprint of the compute mempool's per-extrinsic retained
/// `transformed: Vec<Vec<i8>>` (kimi W1-002 follow-up): it lives across the
/// per-solution VMs of one `submit_solution`, so it is retained for the
/// extrinsic, not a run, and is covered by the fixed-run allowance's slack.
/// Counted with the census `chunk_bytes` rule (freeing-bump chunk =
/// next_pow2(max(len, 8)) + 8): each inner `Vec<i8>` of `QuantumMaxNodes`
/// bytes, plus the outer Vec of `QuantumMaxSolutions` 24-byte headers.
#[doc(hidden)]
pub fn vm_transform_retained_heap() -> u64 {
    let chunk = |len: u64| len.max(8).next_power_of_two().saturating_add(8);
    let solutions = u64::from(QuantumMaxSolutions::get());
    solutions
        .saturating_mul(chunk(u64::from(QuantumMaxNodes::get())))
        .saturating_add(chunk(solutions.saturating_mul(24)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minimum_compute_reward_covers_worst_ranked_tail_share() {
        let winners = pallet_quantum_compute_mempool::types::MAX_REWARD_WINNERS as u128;
        let tail = QuantumMinReward::get() / (winners * (winners + 1) / 2);
        assert_eq!(tail, 1_893_939_393);
        assert!(tail >= EXISTENTIAL_DEPOSIT);
    }

    /// W1-006: the escrow funding transfer creates the order's escrow account,
    /// so the smallest possible reward must reach the existential deposit; and
    /// distinct orders must get distinct escrow accounts.
    #[test]
    fn compute_reward_escrow_accounts_are_creatable_and_distinct() {
        assert!(QuantumMinReward::get() >= EXISTENTIAL_DEPOSIT);
        let escrow = pallet_quantum_compute_mempool::Pallet::<Runtime>::escrow_account;
        assert_ne!(escrow(0), escrow(1));
        assert_ne!(escrow(1), escrow(u64::MAX));
    }

    #[test]
    fn network_clock_and_lifecycle_use_the_approved_durations() {
        use frame_support::traits::Get;

        let (session_hours, era_hours, slack, longevity) =
            match crate::network_params::EPOCH_DURATION_SLOTS {
                2_400 => (4, 24, 1_200, 432_000),
                600 => (1, 6, 300, 108_000),
                other => panic!("unapproved epoch duration: {other}"),
            };
        assert_eq!(crate::SLOT_DURATION, 6_000);
        assert_eq!(EpochDuration::get(), session_hours * crate::HOURS as u64);
        assert_eq!(validator_onboarding::SessionsPerEra::get(), 6);
        assert_eq!(6 * EpochDuration::get(), era_hours * crate::HOURS as u64);
        assert_eq!(election::MinimumElectionSlack::get(), slack);
        assert_eq!(validator_onboarding::BondingDuration::get(), 30);
        assert_eq!(
            <<Runtime as pallet_staking::Config>::SlashDeferDuration as Get<u32>>::get(),
            27
        );
        assert_eq!(
            <<Runtime as pallet_staking::Config>::HistoryDepth as Get<u32>>::get(),
            84
        );
        assert_eq!(validator_onboarding::SetIdSessionEntries::get(), 181);
        assert_eq!(slashing::ReportLongevity::get(), longevity);
    }

    #[test]
    fn runtime_block_weights_use_benchmarked_overhead() {
        let weights = RuntimeBlockWeights::get();

        assert_eq!(weights.base_block, BlockExecutionWeight::get());
        for class in DispatchClass::all() {
            assert_eq!(
                weights.get(*class).base_extrinsic,
                ExtrinsicBaseWeight::get(),
                "unexpected base extrinsic weight for {class:?}",
            );
        }
    }

    /// `CheckWeight` books `decode_extrinsic(len)` for every extrinsic (stable2612 #14359), from
    /// the runtime's own table, which the bench-bot regenerates: the type is pinned, and the base
    /// extrinsic weight grows with length by exactly that table's slope. A revert to the SDK's
    /// `()` fails the type pin now and the slope once the table holds measured numbers.
    #[test]
    fn decode_extrinsic_weight_comes_from_the_runtime_table() {
        use crate::weights::frame_system_extensions::WeightInfo;
        use frame_system::ExtensionsWeightInfo as _;
        assert_eq!(
            core::any::TypeId::of::<<Runtime as frame_system::Config>::ExtensionsWeightInfo>(),
            core::any::TypeId::of::<WeightInfo<Runtime>>()
        );
        let base = |len| {
            frame_system::Pallet::<Runtime>::base_extrinsic_weight(DispatchClass::Normal, len)
        };
        // A generated table has a fixed term, D(0) > 0 (the CLI fits base + slope x l), so
        // compare slopes: base(len) - base(0) = D(len) - D(0).
        let decode = |len: usize| WeightInfo::<Runtime>::decode_extrinsic(len as u32);
        for len in [1usize, 1_024, 100_000, NORMAL_BLOCK_LENGTH as usize] {
            assert_eq!(base(len) - base(0), decode(len) - decode(0), "len {len}");
        }
        assert_eq!(
            base(0) - decode(0),
            RuntimeBlockWeights::get()
                .get(DispatchClass::Normal)
                .base_extrinsic
        );
    }

    /// `decode_extrinsic`'s benchmark decodes the batch `batch_call` builds (codex R8): the hook
    /// returns a `utility::batch` of the calls, so the benchmark measures nested `CachedCall`s
    /// rather than its `kill_storage` fallback.
    #[cfg(feature = "runtime-benchmarks")]
    #[test]
    fn the_decode_benchmark_decodes_a_utility_batch() {
        let remark: RuntimeCall = frame_system::Call::<Runtime>::remark { remark: vec![] }.into();
        let call =
            <Runtime as frame_system_benchmarking::Config>::batch_call(vec![remark.clone(); 3]);
        match call {
            Some(RuntimeCall::Utility(pallet_utility::Call::batch { calls })) => {
                assert_eq!(calls.len(), 3);
                assert!(calls.iter().all(|c| **c == remark));
            }
            other => panic!("batch_call must build a utility::batch, got {other:?}"),
        }
    }

    /// mythos M3: the bench scripts measure `decode_extrinsic` only below the knee where this
    /// runtime's decode limit stops fitting one nested empty remark per 3 B (Wasm: a 240-B
    /// `CachedCall` slot plus the 3-B kept copy, census `NESTED_EMPTY_REMARK_COUNTED`), so the
    /// fit sees the dense, straight curve. Fails if `DECODE_EXTRINSIC_HIGH` in either script
    /// reaches the knee, or if a script stops passing it to the `frame_system_extensions` run. A
    /// smaller `MAX_CALL_SIZE` moves the knee down and this test sees it; a larger Wasm slot
    /// would too, but the slot is hard-coded here (the census's `CACHED_CALL_WASM_BYTES`, which
    /// names this test, is where a slot change shows), so update both together (mythos N2).
    #[test]
    fn decode_extrinsic_is_benchmarked_below_the_knee() {
        const NESTED_EMPTY_REMARK_COUNTED_WASM: usize = 240 + 3;
        // The SDK construction: l / 3 empty remarks, the first padded by l % 3 bytes, counting
        // n slots and copies plus the padding twice (`decode_benchmark_batch`'s formula).
        let counted = |l: usize| (l / 3) * NESTED_EMPTY_REMARK_COUNTED_WASM + 2 * (l % 3);
        let knee = (0..)
            .find(|&l| counted(l) > crate::DECODE_BENCHMARK_BUDGET)
            .expect("the decode limit is finite");
        assert_eq!(knee, 51_732, "the Wasm knee the scripts' comment cites");
        for (name, script) in [
            (
                "run-benchmarks.sh",
                include_str!("../../../scripts/run-benchmarks.sh"),
            ),
            (
                "check-benchmark-preflight.sh",
                include_str!("../../../scripts/check-benchmark-preflight.sh"),
            ),
        ] {
            let high: usize = script
                .lines()
                .find_map(|line| line.strip_prefix("DECODE_EXTRINSIC_HIGH="))
                .unwrap_or_else(|| panic!("{name}: no DECODE_EXTRINSIC_HIGH"))
                .trim()
                .parse()
                .unwrap_or_else(|e| panic!("{name}: DECODE_EXTRINSIC_HIGH: {e}"));
            assert!(
                high < knee,
                "{name}: DECODE_EXTRINSIC_HIGH {high} is not below the knee {knee}"
            );
            // `--high` caps component 0 of every benchmark in an invocation, so it must appear in
            // exactly one command, and that command must be the frame_system_extensions run.
            let code: Vec<&str> = script
                .lines()
                .map(str::trim)
                .filter(|line| !line.starts_with('#'))
                .collect();
            let with_high: Vec<usize> = code
                .iter()
                .enumerate()
                .filter(|(_, line)| line.contains("--high"))
                .map(|(i, _)| i)
                .collect();
            assert_eq!(
                with_high.len(),
                1,
                "{name}: --high in {} commands",
                with_high.len()
            );
            let at = with_high[0];
            assert!(
                code[at].contains("--high \"$DECODE_EXTRINSIC_HIGH\""),
                "{name}: --high does not pass DECODE_EXTRINSIC_HIGH: {}",
                code[at]
            );
            let in_its_run = if name == "run-benchmarks.sh" {
                // Inside the `if [ "$pallet" = "frame_system_extensions" ]` branch, before its
                // `continue`.
                let branch = code
                    .iter()
                    .position(|line| {
                        *line == "if [ \"$pallet\" = \"frame_system_extensions\" ]; then"
                    })
                    .unwrap_or_else(|| panic!("{name}: no frame_system_extensions branch"));
                let end = branch
                    + code[branch..]
                        .iter()
                        .position(|line| *line == "continue")
                        .unwrap_or_else(|| panic!("{name}: the branch has no continue"));
                (branch..end).contains(&at)
            } else {
                code[at]
                    == "run_benchmarks frame_system_extensions --high \"$DECODE_EXTRINSIC_HIGH\""
            };
            assert!(
                in_its_run,
                "{name}: --high is not on the frame_system_extensions run: {}",
                code[at]
            );
        }
    }

    /// The `decode_extrinsic` benchmark's own construction (stable2612
    /// `frame-system-benchmarking/src/extensions.rs:310-341`: `l / 3` empty remarks, as many as
    /// fit `DEFAULT_MAX_CALL_SIZE`, the first padded up to `l`), through this runtime's hook,
    /// decodes as the benchmark decodes it across the benchmark's range `0..=100_000`, and keeps
    /// the SDK batch's encoded length within 3 B. Above the knee the hook drops remarks (the
    /// preflight failure at bfc804d: 33,333 remarks at `l = 100_000` count about twice the
    /// 4 MiB limit).
    #[cfg(feature = "runtime-benchmarks")]
    #[test]
    fn the_decode_benchmark_batch_decodes_across_its_range() {
        use frame_support::{
            decode_depth::decode_all_with_depth_limit, dispatch::CachedCall, MAX_EXTRINSIC_DEPTH,
        };
        use sp_runtime::generic::DEFAULT_MAX_CALL_SIZE;
        let remark = |m: usize| -> RuntimeCall {
            frame_system::Call::<Runtime>::remark { remark: vec![0; m] }.into()
        };
        let sdk_calls = |length: usize| -> Vec<RuntimeCall> {
            let remark_size = remark(0).encoded_size();
            let max_remarks = DEFAULT_MAX_CALL_SIZE.saturating_sub(2 * length)
                / core::mem::size_of::<CachedCall<RuntimeCall>>();
            let remarks = (length / remark_size).min(max_remarks);
            let mut calls = vec![remark(0); remarks];
            if let Some(first) = calls.first_mut() {
                *first = remark(length.saturating_sub(remarks * remark_size));
            }
            calls
        };
        let uncapped = |calls: &[RuntimeCall]| -> usize {
            RuntimeCall::from(pallet_utility::Call::<Runtime>::batch {
                calls: calls.iter().cloned().map(Into::into).collect(),
            })
            .encoded_size()
        };
        let (mut capped, mut kept) = (0, 0);
        let lengths = [0usize, 1, 2, 3, 1_000]
            .into_iter()
            .chain((5_000..=100_000).step_by(5_000));
        for l in lengths {
            let calls = sdk_calls(l);
            let (sdk_remarks, sdk_len) = (calls.len(), uncapped(&calls));
            let call = <Runtime as frame_system_benchmarking::Config>::batch_call(calls)
                .expect("the hook builds a batch");
            let RuntimeCall::Utility(pallet_utility::Call::batch { calls: ref nested }) = call
            else {
                panic!("l {l}: not a utility::batch");
            };
            if nested.len() < sdk_remarks {
                capped += 1;
            } else {
                kept += 1;
            }
            assert!(
                call.encoded_size().abs_diff(sdk_len) <= 3,
                "l {l}: {} B against the SDK's {sdk_len} B",
                call.encoded_size()
            );
            let xt: crate::UncheckedExtrinsic =
                sp_runtime::generic::UncheckedExtrinsic::new_bare(call).into();
            let encoded = xt.encode();
            assert!(
                decode_all_with_depth_limit::<crate::UncheckedExtrinsic>(
                    MAX_EXTRINSIC_DEPTH,
                    &mut &encoded[..]
                )
                .is_ok(),
                "l {l}: the benchmark's decode is refused"
            );
        }
        assert!(capped > 0 && kept > 0, "{capped} capped, {kept} kept");
    }

    #[test]
    fn runtime_block_weight_limits_preserve_sensible_defaults() {
        let weights = RuntimeBlockWeights::get();
        let max_block = Weight::from_parts(2u64 * WEIGHT_REF_TIME_PER_SECOND, u64::MAX);
        let normal_max = NORMAL_DISPATCH_RATIO * max_block;

        assert_eq!(weights.max_block, max_block);
        assert_eq!(
            weights.get(DispatchClass::Normal).max_total,
            Some(normal_max)
        );
        assert_eq!(
            weights.get(DispatchClass::Operational).max_total,
            Some(max_block)
        );
        assert_eq!(
            weights.get(DispatchClass::Operational).reserved,
            Some(max_block - normal_max)
        );
        // Since stable2612 (#14359) `max_extrinsic` bounds an extrinsic's whole pre-dispatch
        // weight, `base_extrinsic` (and its decode weight) included, so the builder no longer
        // subtracts `ExtrinsicBaseWeight` from it.
        let initialization = AVERAGE_ON_INITIALIZE_RATIO * max_block;
        assert_eq!(
            weights.get(DispatchClass::Normal).max_extrinsic,
            Some(normal_max - initialization)
        );
        assert_eq!(
            weights.get(DispatchClass::Operational).max_extrinsic,
            Some(max_block - initialization)
        );
        assert_eq!(
            weights.get(DispatchClass::Normal).base_extrinsic,
            ExtrinsicBaseWeight::get()
        );
        assert_eq!(weights.get(DispatchClass::Mandatory).max_total, None);
    }

    #[test]
    fn every_allowed_family_proof_fits_the_normal_extrinsic_limit() {
        let limit = RuntimeBlockWeights::get()
            .get(DispatchClass::Normal)
            .max_extrinsic
            .expect("normal class has an extrinsic limit");
        let families = <QuantumPowFamilies as frame_support::traits::Get<_>>::get();
        assert!(!families.is_empty(), "the family allowlist is empty");
        for contract in families {
            let weight = pallet_quantum_pow::weights::family_proof_weight::<
                <Runtime as pallet_quantum_pow::Config>::WeightInfo,
            >(contract.family_id.as_bytes(), QuantumPowMaxSolutions::get());
            assert!(
                weight.all_lte(limit),
                "{} charges {weight:?}, over the normal extrinsic limit {limit:?}",
                contract.family_id,
            );
        }
    }

    #[test]
    fn runtime_block_weights_validate() {
        RuntimeBlockWeights::get()
            .validate()
            .expect("runtime block weights must be internally consistent");
    }
}

#[cfg(test)]
mod xqvm_weights {
    use super::*;

    /// The whole-block importer heap, derived from the per-run VM caps
    /// (W1-002), must stay under the executor's heap with margin.
    ///
    /// This pins the full V-A step-0 derivation, not just a per-run share. The
    /// failure it guards is not a rejected extrinsic: an allocation the heap
    /// cannot satisfy traps the whole `Core_execute_block`, which no dispatch
    /// error can report, so the bound has to hold for the *block*, not one run.
    /// Every term below is measured through `sc_executor::WasmExecutor` with the
    /// node's default heap by `runtime/tests/vm_heap_census.rs`; the values are
    /// restated here as the contract the constants must satisfy, and raising a
    /// cap past it fails this test rather than silently permitting an
    /// unimportable block.
    ///
    /// The budget covers the Operational class at its `BlockLength` limit
    /// (QUI-2548, closed by `BlockLength` and measured by census d and k) and
    /// revive's contract execution through `REVIVE_SIGMA` (CreateX unit). See
    /// `VM_BLOCK_RESIDENCY`.
    #[test]
    fn vm_memory_budget_stays_under_the_runtime_heap() {
        // The relaunch heap: `RUNTIME_HEAP_PAGES` (4,096) pages, 256 MiB, which the genesis writes to
        // `:heappages`.
        const HEAP_BYTES: u64 = RUNTIME_HEAP_BYTES;

        // Whole-block VM growth across allocator orders, measured as a ratio of
        // the per-run cap L, under xqvm 0.6.0: the mixed-family order sweep,
        // the register, OUTPUT and stack holders, the EQUALITY/ATLEASTW clone
        // and success-path holders and the mixed-family holders reached
        // 20.99 x L at the shipped 1 MiB (census k, which defines the pin; the
        // sweep alone 17.32), pinned at 24 with stated headroom (see
        // VM_SIGMA_ORDERS_PER_L) -- for power-of-two caps, asserted below.
        // Rounding and the uncharged EQUALITY/ATLEASTW clones (QUI-2546) are
        // folded in; LVAL is excluded by the calldata invariant (see
        // `on_chain_calldata_cannot_carry_a_model`).
        const SIGMA_ORDERS_PER_L: u64 = VM_SIGMA_ORDERS_PER_L;
        // L-independent fixed per-run overhead: every allocation the VM memory
        // meter does not charge, at its worst case -- a maximal program loaded
        // and decoded, the value stack at xqvm's STACK_LIMIT (8,192 i64
        // entries; bounded by that count, not by the meter), the loop stack at
        // MaxLoopDepth frames (since xqvm 0.6.0's jump-span phase, W1-011, no
        // back-edge in a program stored under it can pile up more; a program
        // stored before it is outside this budget, see the precondition in
        // MaxVmMemory's docs), 256 registers and output slots, a jump
        // table filling MaxProgramBlocks. The allowance, the measured worst case and the
        // mempool's retained transform (164,520 B today) are the shared items
        // above; census `i` asserts the measurement against the same constant.
        // The assertion keeps the slack visible: if the measured worst case
        // plus the retained transform outgrew the allowance, it would need its
        // own budget line.
        const FIXED_RUN: u64 = VM_FIXED_RUN_ALLOWANCE;
        const FIXED_RUN_MEASURED: u64 = VM_FIXED_RUN_MEASURED;
        let transform_retained = vm_transform_retained_heap();
        assert!(
            transform_retained.saturating_add(FIXED_RUN_MEASURED) <= FIXED_RUN,
            "mempool retained transform {transform_retained} B + measured fixed run \
             {FIXED_RUN_MEASURED} B (worst case) exceeds the {FIXED_RUN} B fixed-run term; give the \
             retained Vec its own budget line",
        );
        // Worst-case block the importer holds in the same heap: a valid block
        // imported through finalize, its largest extrinsic's payload just over
        // 2 MiB -- measured 62.973 MiB (census
        // `d_encoded_block_residency_and_largest_extrinsic`, A6h).
        const BLOCK_RESIDENCY: u64 = VM_BLOCK_RESIDENCY;
        // Maximal non-VM dispatch: a `submit_proof` decoding the full
        // topology meta plus the packed proof, 3.27 MiB (census
        // `f_non_vm_baseline_submit_proof`); `store_program` running the
        // structural gate over a 64 KiB, 2,048-block program, 1.36 MiB (census
        // `l_store_program_verify_peak`; 3.76 MiB under the full checker).
        const NON_VM_BASELINE: u64 = VM_NON_VM_BASELINE;
        // Revive's contract transactions in the block: revive-Σ, measured worst (census `re`, 68.05 MiB)
        // + 25 %, rounded up. Revive declares 62.1 MiB per transaction; one measures 26-29 MiB for the
        // plain shapes and up to about 39 MiB at the limits (see `REVIVE_SIGMA`). That is a margin
        // per transaction, not a budgeted figure.
        const REVIVE: u64 = REVIVE_SIGMA;
        // Keep at least a quarter of the heap free (owner/architect gate).
        const MIN_FREE: u64 = HEAP_BYTES / 4; // 64 MiB

        let vm_term =
            SIGMA_ORDERS_PER_L.saturating_mul(MaxVmMemory::get().max(MaxTransformVmMemory::get()));
        let budget = vm_term
            .saturating_add(FIXED_RUN)
            .saturating_add(BLOCK_RESIDENCY)
            .saturating_add(NON_VM_BASELINE)
            .saturating_add(REVIVE);
        assert_eq!(
            budget,
            vm_importer_budget(),
            "the shared budget function sums the same terms"
        );
        // The Σ pin is derived for power-of-two caps. At a cap L that is not a
        // power of two, the charged sample itself -- just over half a
        // next_pow2(L) chunk, still <= L -- lands in the order above L's.
        // Under xqvm 0.5.0 its uncharged ENERGY clone doubled it there
        // (30.24·L at an emulated 768 KiB); 0.6.0 (W1-013) removes the clone,
        // and the excess is now small (20.17·L against 19.44 at 1 MiB),
        // but the guard stays until Σ is re-derived for such a cap. The guard itself rests on an
        // assumption about xqvm: every buffer it allocates is no larger than
        // its own charge, or than a charged source it copies, and is aligned
        // to at most 8 bytes. A buffer bigger than what was charged for it
        // would reach the next order at a power-of-two cap too.
        for (name, cap) in [
            ("MaxVmMemory", MaxVmMemory::get()),
            ("MaxTransformVmMemory", MaxTransformVmMemory::get()),
        ] {
            assert!(
                cap.is_power_of_two(),
                "{name} = {cap} B is not a power of two: such a cap reaches the next_pow2(L) \
                 allocator order, which the Σ pin was not derived for. Re-run census k (whose \
                 sweeps cover the next order) and re-derive VM_SIGMA_ORDERS_PER_L before \
                 changing the cap"
            );
        }

        // The pinned sum at the shipped caps, spelled out so a change to any term shows here. The five
        // terms, each declared or measured-worst + 25 % with a census stop:
        // - Σ·L 24 x 1 MiB (measured, census k);
        // - the fixed run 1 MiB (measured, census i);
        // - block residency 64 MiB (measured, census d);
        // - the non-VM baseline 4 MiB (measured, census f and l);
        // - revive-Σ 86 MiB (measured, census re).
        // They sum to 179 MiB; with MIN_FREE, 243 MiB of the 256 MiB heap, a margin of 13 MiB. The
        // heaviest combined block measured (census rh: the calldata revive-Σ, census d's 2 MiB remark,
        // the VM runs and fillers) holds 102.2 MiB, so the additive model is about 1.75x conservative.
        // Row E's pin has about 0.9 MiB of slack: a revive or allocator change that grows it trips
        // the census STOP, and the fix is a re-measure and a re-pin or a trimmed Σ term, not a
        // larger heap.
        const MIB: u64 = 1024 * 1024;
        assert_eq!(
            budget,
            179 * MIB,
            "pinned importer budget at the shipped caps"
        );
        assert_eq!(budget.saturating_add(MIN_FREE), 243 * MIB);
        assert!(
            budget.saturating_add(MIN_FREE) <= HEAP_BYTES,
            "importer budget {budget} bytes + {MIN_FREE} min-free exceeds the \
             {HEAP_BYTES} byte heap (VM term {vm_term}); lower MaxVmMemory/\
             MaxTransformVmMemory or re-measure the terms",
        );
    }

    /// Tripwire for the `LVAL` exclusion above (W1-002 R8 F2): `LVAL` clones a
    /// model without charging VM memory, and is unreachable on chain only
    /// because no on-chain input can carry a model. If either calldata ABI ever
    /// can, this fails -- the `execute` half at compile time, the transform half
    /// at test time -- and `LVAL` has to be charged or re-bounded first.
    #[test]
    fn on_chain_calldata_cannot_carry_a_model() {
        // `execute` calldata is integers only: a richer type does not compile.
        fn execute_calldata(
            call: pallet_xqvm::Call<Runtime>,
        ) -> Option<frame_support::BoundedVec<i64, <Runtime as pallet_xqvm::Config>::MaxCallDataLen>>
        {
            match call {
                pallet_xqvm::Call::execute { calldata, .. } => Some(calldata),
                _ => None,
            }
        }
        let _ = execute_calldata;
        // Transform calldata is exactly one integer vector.
        let calldata = pallet_quantum_compute_mempool::xqvm::transform_calldata(vec![1, -1, 1]);
        assert!(
            matches!(calldata.as_slice(), [xqvm::RegVal::VecInt(spins)] if spins == &vec![1, -1, 1]),
            "transform calldata ABI changed: {calldata:?}"
        );
    }

    /// The transform VM weight and the mempool adapter must agree on the
    /// number of output slots a transform VM gets: the weight charges
    /// `TRANSFORM_OUTPUT_SLOTS`, and the adapter must give the VM exactly that
    /// many. The weight half is checked arithmetically; the adapter half by
    /// running a transform that writes the last slot (accepted) and one that
    /// writes one past it (rejected).
    #[test]
    fn transform_weight_charges_the_adapters_output_slots() {
        use pallet_quantum_compute_mempool::xqvm::{
            QuantumVm, XqvmAdapter, TRANSFORM_OUTPUT_SLOTS,
        };
        use sp_runtime::traits::{BlakeTwo256, Hash, TrailingZeroInput};

        assert_eq!(
            QuantumProgramLookupWeight::get(),
            pallet_xqvm::SubstrateWeight::<Runtime>::execute(
                MaxProgramSize::get(),
                TRANSFORM_OUTPUT_SLOTS
            )
            .saturating_mul(u64::from(QuantumMaxSolutions::get())),
        );

        sp_io::TestExternalities::default().execute_with(|| {
            let solver = <AccountId as codec::Decode>::decode(&mut TrailingZeroInput::zeroes())
                .expect("zero account decodes");
            for (slot, accepted) in [
                (TRANSFORM_OUTPUT_SLOTS - 1, true),
                (TRANSFORM_OUTPUT_SLOTS, false),
            ] {
                // r0 = calldata[0] (the spin VecInt); OUTPUT it to `slot`.
                let mut b = xqvm::InstructionBuilder::new();
                b.emit_push(0).emit(xqvm::Instruction::Input {
                    reg: xqvm::Register(0),
                });
                b.emit_push(i64::from(slot))
                    .emit(xqvm::Instruction::Output {
                        reg: xqvm::Register(0),
                    });
                b.emit_halt();
                let bytes = b.build().expect("builds").encode();
                let hash = BlakeTwo256::hash(&bytes);
                pallet_xqvm::Programs::<Runtime>::insert(
                    hash,
                    frame_support::BoundedVec::<u8, MaxProgramSize>::try_from(bytes).expect("fits"),
                );
                let outcome = XqvmAdapter::<Runtime>::transform_solutions(
                    &BlakeTwo256::hash(b"slot-spec"),
                    None,
                    Some(&hash),
                    &solver,
                    vec![vec![1, -1]],
                );
                assert_eq!(
                    outcome.result.is_ok(),
                    accepted,
                    "output slot {slot}: {:?}",
                    outcome.result
                );
            }
        });
    }

    /// A single `execute` at the maximum step limit must fit inside the budget
    /// the limit was derived from.
    ///
    /// This is the invariant the old hand-set `WeightPerStep` violated: it
    /// admitted ~750M steps priced at 0.75 s that took over ten seconds to run,
    /// against a two-second block. Both constants are now derived from the
    /// generated weights, so this holds by construction -- the test is here to
    /// catch a regeneration or a refactor that quietly breaks the derivation.
    #[test]
    fn max_step_limit_fits_the_reserved_budget() {
        let normal = RuntimeBlockWeights::get()
            .get(DispatchClass::Normal)
            .max_total
            .unwrap_or(RuntimeBlockWeights::get().max_block)
            .ref_time();
        let reserved = normal / 2;

        let worst_case = pallet_xqvm::SubstrateWeight::<Runtime>::execute(
            MaxProgramSize::get(),
            MaxOutputSlots::get(),
        )
        .ref_time()
        .saturating_add(
            XqvmWeightPerStep::get()
                .ref_time()
                .saturating_mul(MaxStepLimit::get()),
        );

        assert!(
            worst_case <= reserved,
            "worst-case execute is {worst_case} ps against {reserved} ps reserved",
        );
    }

    /// The per-step price must stay above the measured marginal cost of a step.
    ///
    /// Derived from the same benchmark rather than a copied number, so it
    /// tracks regeneration instead of going stale.
    #[test]
    fn per_step_price_exceeds_measured_cost() {
        let measured = pallet_xqvm::SubstrateWeight::<Runtime>::execute_step(1)
            .saturating_sub(pallet_xqvm::SubstrateWeight::<Runtime>::execute_step(0))
            .ref_time();

        assert!(
            XqvmWeightPerStep::get().ref_time() > measured,
            "priced {} ps/step is not above the measured {measured} ps/step",
            XqvmWeightPerStep::get().ref_time(),
        );
    }

    /// Every W8 lookup-chain row at the generated weights: its shape, its
    /// link's measured lookup cost -- the bench's slope less the link's other
    /// opcodes at the `execute_step` slope and its program load at
    /// `execute`'s per-byte slope, one byte an instruction (W8q) -- and the
    /// steps the VM charges for that lookup (`chain_lookup_steps`). Shared by
    /// the 1.0x guard and the rule check (R1).
    fn lookup_chain_rows() -> Vec<(pallet_xqvm::lookup_chain::ChainShape, u64, u64)> {
        use pallet_xqvm::{
            lookup_chain::{
                chain_link_instructions, chain_lookup_steps, chain_non_lookup_ops, ChainShape,
                ALL_SHAPES,
            },
            SubstrateWeight, WeightInfo,
        };
        type W = SubstrateWeight<Runtime>;
        let slope = |f: fn(u32) -> Weight| f(1).saturating_sub(f(0)).ref_time();
        let step = slope(W::execute_step);
        // `execute`'s weight per program byte (W8p).
        let per_byte = W::execute(1, 0).saturating_sub(W::execute(0, 0)).ref_time();
        ALL_SHAPES
            .into_iter()
            .map(|shape| {
                // An exhaustive match, so a shape added to `ALL_SHAPES` can't
                // be left out of the guard (claude R8 item 5 on W8n).
                let bench: fn(u32) -> Weight = match shape {
                    ChainShape::ModelLine => W::execute_model_getline_chain,
                    ChainShape::ModelQuad => W::execute_model_getquad_chain,
                    ChainShape::ColumnScan => W::execute_strided_colsum,
                    ChainShape::ColumnScanWide => W::execute_strided_colsum_wide,
                    ChainShape::IntegerSample => W::execute_sample_getline_chain,
                    ChainShape::Vector => W::execute_vecget_chain,
                    ChainShape::VectorWrite => W::execute_vecset_scattered,
                    ChainShape::SampleWrite => W::execute_sample_setline_scattered,
                    ChainShape::SampleAdd => W::execute_sample_addline_scattered,
                    ChainShape::EnergyScattered => W::execute_energy_scattered,
                    ChainShape::EnergySparse => W::execute_energy_sparse,
                };
                let measured = slope(bench);
                // A fit that failed and returned 0 must not pass as cheap
                // (mythos).
                assert!(measured > 0, "{shape:?}: no measured slope");
                let others = chain_non_lookup_ops(shape, MaxVmMemory::get());
                // W8q: `execute(s, o)` charges a link's program load; credit
                // its sound lower bound, one `NOP`-calibrated byte an
                // instruction.
                let credit = chain_link_instructions(shape).saturating_mul(per_byte);
                let lookup = measured
                    .saturating_sub(step.saturating_mul(others))
                    .saturating_sub(credit);
                (shape, lookup, chain_lookup_steps(shape, MaxVmMemory::get()))
            })
            .collect()
    }

    /// W8 (QUI-2543): every one-step opcode whose work is a lookup, walked as
    /// a dependent chain over a structure just under `MaxVmMemory`
    /// (`pallet_xqvm::lookup_chain`), costs per link at most what the steps
    /// it charges are priced at. A link's other opcodes (`PUSH`, `POP`) are
    /// taken out at the measured `execute_step` slope first, and its program
    /// load at `execute`'s per-byte slope, one byte an instruction (W8q:
    /// `execute(s, o)` charges it, and B is calibrated on 1-byte `NOP`s), so
    /// the lookup is held to its own steps (claude R8). Scattered indexed writes and
    /// `ENERGY`'s quadratic terms are held to their charges the
    /// same way: per write, and per quadratic term. `ENERGY`'s per-sample
    /// steps buy no work, so they are neither credited nor priced
    /// (`chain_unworked_steps`, W8j): its link is held to `measured - 2 *
    /// execute_step <= q * MODEL_QUAD_TERM_STEPS * XqvmWeightPerStep`. The slopes come from the generated weights;
    /// if one exceeds the price, raise the opcode's step charge in xqvm or
    /// `XqvmWeightPerStep` -- a decision for the architect.
    #[test]
    fn xqvm_lookup_chains_cost_at_most_their_charged_steps() {
        use pallet_xqvm::lookup_chain::CHAIN_STEP_FLOOR;
        let per_step = XqvmWeightPerStep::get().ref_time();
        for (shape, lookup, steps) in lookup_chain_rows() {
            let priced = per_step.saturating_mul(steps);
            assert!(
                lookup <= priced,
                "{shape:?}: a link's lookup costs {lookup} ps, priced {priced} ps ({steps} steps)"
            );
        }
        // Each benchmark runs its chain's setup and every link inside one
        // `execute` at `MaxStepLimit` (claude R8 item 6 on W8n).
        assert_eq!(
            MaxVmMemory::get(),
            1_048_576,
            "CHAIN_STEP_FLOOR is measured at 1 MiB"
        );
        assert!(
            MaxStepLimit::get() >= CHAIN_STEP_FLOOR,
            "MaxStepLimit {} cannot run the largest chain bench ({CHAIN_STEP_FLOOR} steps)",
            MaxStepLimit::get()
        );
    }

    /// R1 (architect, claude R8 on the final charges): every lookup's charge
    /// follows the x1.25 rule the xqvm charges were set by, not just the
    /// guard's 1.0x -- at least `ceil(1.25 * lookup / XqvmWeightPerStep)`
    /// steps, and a one-line vec or sample read (`IntegerSample`, `Vector`) at
    /// least 2 steps. Lists every row under its floor.
    ///
    /// The cache margin's step above the rule for a model descent
    /// (`ModelLine`, `ModelQuad`) is advisory since the owner's decision of
    /// 2026-12-20: the test prints it for each model row, met or not, with the
    /// lookup's share of its priced steps, and does not fail on it. The
    /// bench-bot weights at 157a8ba put `ModelQuad`'s lookup at 123,140 ps:
    /// x1.25 rule 6 (5.17), charged 6, 0.689x of its priced 178,764 ps
    /// (6 x 29,794); the step above the rule would ask for 7. The hard
    /// soundness bound stays the 1.0x guard,
    /// `xqvm_lookup_chains_cost_at_most_their_charged_steps`, which this does
    /// not relax.
    #[test]
    fn xqvm_lookup_charges_follow_the_rule() {
        use pallet_xqvm::lookup_chain::ChainShape;
        let per_step = XqvmWeightPerStep::get().ref_time();
        let mut under: Vec<String> = Vec::new();
        for (shape, lookup, steps) in lookup_chain_rows() {
            let rule = lookup
                .saturating_mul(5)
                .div_ceil(per_step.saturating_mul(4));
            let floor = match shape {
                ChainShape::IntegerSample | ChainShape::Vector => rule.max(2),
                _ => rule,
            };
            if steps < floor {
                under.push(format!(
                    "{shape:?}: {steps} steps, under {floor} (x1.25 rule {rule})"
                ));
            }
            // Advisory (owner, 2026-12-20): the model descent's step above
            // the rule.
            if matches!(shape, ChainShape::ModelLine | ChainShape::ModelQuad) {
                let margin = rule.saturating_add(1);
                println!(
                    "R1 advisory: {shape:?} lookup {lookup} ps, {steps} steps charged, x1.25 rule \
                     {rule}, rule + 1 = {margin}: {}; {:.3}x of priced ({} ps)",
                    if steps >= margin { "met" } else { "NOT met" },
                    lookup as f64 / per_step.saturating_mul(steps) as f64,
                    per_step.saturating_mul(steps)
                );
            }
        }
        assert!(
            under.is_empty(),
            "lookup charges under the x1.25 rule: {under:#?}"
        );
    }
}

/// F1 (owner decision 1c): congestion pricing through `TargetedFeeAdjustment`.
#[cfg(test)]
mod fee_multiplier {
    use super::*;
    use frame_support::dispatch::{DispatchClass, GetDispatchInfo};
    use sp_runtime::traits::Convert;

    type Update = <Runtime as pallet_transaction_payment::Config>::FeeMultiplierUpdate;

    fn ext() -> sp_io::TestExternalities {
        use sp_runtime::BuildStorage;
        let mut ext = sp_io::TestExternalities::new(
            crate::RuntimeGenesisConfig::default()
                .build_storage()
                .unwrap(),
        );
        ext.execute_with(|| crate::System::set_block_number(1));
        ext
    }

    fn normal_max() -> Weight {
        RuntimeBlockWeights::get()
            .get(DispatchClass::Normal)
            .max_total
            .expect("Normal has a maximum")
    }

    /// The next multiplier after a block whose classes consumed `normal`,
    /// `operational` and `mandatory`.
    fn next(
        previous: Multiplier,
        normal: Weight,
        operational: Weight,
        mandatory: Weight,
    ) -> Multiplier {
        frame_system::BlockWeight::<Runtime>::mutate(|consumed| {
            consumed.set(normal, DispatchClass::Normal);
            consumed.set(operational, DispatchClass::Operational);
            consumed.set(mandatory, DispatchClass::Mandatory);
        });
        Update::convert(previous)
    }

    fn ratio(after: Multiplier, before: Multiplier) -> f64 {
        after.to_float() / before.to_float()
    }

    /// A full Normal block raises the multiplier by 1 + v/2 + (v/2)^2/2 =
    /// 1 + 2.0002e-4, an empty one lowers it by 1 - 1.9998e-4 (v = 4e-4,
    /// target 50%).
    #[test]
    fn full_normal_blocks_raise_the_multiplier_and_empty_ones_lower_it() {
        ext().execute_with(|| {
            let start = Multiplier::saturating_from_integer(2);
            let up = ratio(
                next(start, normal_max(), Weight::zero(), Weight::zero()),
                start,
            );
            assert!((up - (1.0 + 2.0002e-4)).abs() < 1e-9, "full block: x{up}");
            let down = ratio(
                next(start, Weight::zero(), Weight::zero(), Weight::zero()),
                start,
            );
            assert!(
                (down - (1.0 - 1.9998e-4)).abs() < 1e-9,
                "empty block: x{down}"
            );
            // At the target it holds.
            let held = next(start, normal_max() / 2, Weight::zero(), Weight::zero());
            assert!((ratio(held, start) - 1.0).abs() < 1e-9);
        });
    }

    /// Never below 1 (today's fee), never above 50.
    #[test]
    fn the_multiplier_stays_between_one_and_fifty() {
        ext().execute_with(|| {
            let one = Multiplier::one();
            let cap = FeeMaximumMultiplier::get();
            assert_eq!(cap, Multiplier::saturating_from_integer(50));
            assert_eq!(
                next(one, Weight::zero(), Weight::zero(), Weight::zero()),
                one
            );
            assert_eq!(next(cap, normal_max(), Weight::zero(), Weight::zero()), cap);
            // A day and a half of full blocks reaches the cap and stops there.
            let mut m = one;
            for _ in 0..21_600 {
                m = next(m, normal_max(), Weight::zero(), Weight::zero());
            }
            assert_eq!(m, cap);
            for _ in 0..28_800 {
                m = next(m, Weight::zero(), Weight::zero(), Weight::zero());
            }
            assert_eq!(m, one);
        });
    }

    /// mythos: only the Normal class moves it. A block full of Operational and
    /// Mandatory weight leaves the multiplier unchanged or lower.
    #[test]
    fn operational_and_mandatory_weight_do_not_raise_the_multiplier() {
        ext().execute_with(|| {
            let start = Multiplier::saturating_from_integer(2);
            let max_block = RuntimeBlockWeights::get().max_block;
            let after = next(start, Weight::zero(), max_block, max_block);
            assert!(after <= start, "{after:?} > {start:?}");
        });
    }

    /// The weight part of a commit's fee scales with the multiplier; the base
    /// fee and the length fee do not.
    #[test]
    fn only_the_weight_part_of_a_fee_scales() {
        ext().execute_with(|| {
            let call = crate::RuntimeCall::QuantumComputeMempool(
                pallet_quantum_compute_mempool::Call::commit_answer {
                    order_id: 0,
                    commitment: sp_core::H256::zero(),
                },
            );
            let info = call.get_dispatch_info();
            let fee_at = |m: u32| {
                pallet_transaction_payment::NextFeeMultiplier::<Runtime>::put(
                    Multiplier::saturating_from_integer(m),
                );
                crate::TransactionPayment::compute_fee_details(200, &info, 0)
                    .inclusion_fee
                    .expect("a signed call pays an inclusion fee")
            };
            let (floor, capped) = (fee_at(1), fee_at(50));
            assert_eq!(capped.base_fee, floor.base_fee);
            assert_eq!(capped.len_fee, floor.len_fee);
            assert!(floor.adjusted_weight_fee > 0);
            assert_eq!(capped.adjusted_weight_fee, 50 * floor.adjusted_weight_fee);
        });
    }

    /// Revive's gas price follows the multiplier: 1 gwei at the floor, 50 at
    /// the cap.
    #[test]
    fn the_eth_gas_price_follows_the_multiplier() {
        ext().execute_with(|| {
            let gwei = sp_core::U256::from(1_000_000_000u64);
            assert_eq!(crate::Revive::evm_base_fee(), gwei);
            pallet_transaction_payment::NextFeeMultiplier::<Runtime>::put(
                FeeMaximumMultiplier::get(),
            );
            assert_eq!(crate::Revive::evm_base_fee(), gwei * 50);
        });
    }
}

pub mod election;
#[cfg(test)]
mod governance_matrix;
pub mod launch_time;
pub mod staking_rewards;
pub mod validator_onboarding;

pub mod key_owner_proof;
#[cfg(feature = "runtime-benchmarks")]
pub mod key_owner_proof_benchmarking;
pub mod session_keys;
pub mod slashing;
pub mod vesting;

pub mod xqvm_admission;
