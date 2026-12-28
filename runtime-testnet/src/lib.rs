#![cfg_attr(not(feature = "std"), no_std)]
#![recursion_limit = "256"]

// QUI-2549: benchmark builds open pallet-revive deployment to any signed
// account (`configs::ReviveDeployOrigin`). A release build must never carry
// that carve-out.
#[cfg(all(feature = "runtime-benchmarks", feature = "on-chain-release-build"))]
compile_error!(
    "`runtime-benchmarks` must not be combined with `on-chain-release-build`: benchmark \
     builds open pallet-revive deployment to any signed account (QUI-2549)"
);

#[cfg(feature = "std")]
include!(concat!(env!("OUT_DIR"), "/wasm_binary.rs"));

pub mod apis;
#[cfg(feature = "runtime-benchmarks")]
mod benchmarks;
pub mod configs;
pub mod createx;
mod network_params;
#[cfg(any(feature = "runtime-benchmarks", test))]
mod session_benchmarking;
pub mod weights;

extern crate alloc;
use alloc::vec::Vec;
use pallet_revive::evm::runtime::EthExtra;
use quip_transaction_crypto::HybridTxSignature;
use sp_runtime::{
    generic, impl_opaque_keys,
    traits::{BlakeTwo256, IdentifyAccount, Verify},
    MultiAddress,
};
use sp_version::RuntimeVersion;

pub use frame_system::Call as SystemCall;
pub use pallet_balances::Call as BalancesCall;
pub use pallet_timestamp::Call as TimestampCall;
#[cfg(any(feature = "std", test))]
pub use sp_runtime::BuildStorage;

pub mod genesis_config_presets;

/// Opaque types. These are used by the CLI to instantiate machinery that don't need to know
/// the specifics of the runtime. They can then be made to be agnostic over specific formats
/// of data like extrinsics, allowing for them to continue syncing the network through upgrades
/// to even the core data structures.
pub mod opaque {
    use super::*;
    use sp_runtime::{
        generic,
        traits::{BlakeTwo256, Hash as HashT},
    };

    pub use sp_runtime::OpaqueExtrinsic as UncheckedExtrinsic;

    /// Opaque block header type.
    pub type Header = generic::Header<BlockNumber, BlakeTwo256>;
    /// Opaque block type.
    pub type Block = generic::Block<Header, UncheckedExtrinsic>;
    /// Opaque block identifier type.
    pub type BlockId = generic::BlockId<Block>;
    /// Opaque block hash type.
    pub type Hash = <BlakeTwo256 as HashT>::Output;
}

impl_opaque_keys! {
    pub struct SessionKeys {
        pub babe: Babe,
        pub grandpa: Grandpa,
    }
}

/// Heap-boxed session keys keep `pallet_session::Call::set_keys` from making
/// the entire `RuntimeCall` enum larger than Utility's 1 KiB batching limit.
/// `Box<T>` and this single-field wrapper are SCALE-transparent, so the
/// existing `Session.set_keys` wire encoding is unchanged.
#[derive(
    Clone,
    PartialEq,
    Eq,
    codec::Encode,
    codec::Decode,
    codec::DecodeWithMemTracking,
    scale_info::TypeInfo,
    serde::Serialize,
    serde::Deserialize,
    Debug,
)]
pub struct BoxedSessionKeys(alloc::boxed::Box<SessionKeys>);

impl From<SessionKeys> for BoxedSessionKeys {
    fn from(keys: SessionKeys) -> Self {
        Self(alloc::boxed::Box::new(keys))
    }
}

impl sp_runtime::traits::OpaqueKeys for BoxedSessionKeys {
    type KeyTypeIdProviders = <SessionKeys as sp_runtime::traits::OpaqueKeys>::KeyTypeIdProviders;

    fn key_ids() -> &'static [sp_core::crypto::KeyTypeId] {
        SessionKeys::key_ids()
    }

    fn get_raw(&self, key_type: sp_core::crypto::KeyTypeId) -> &[u8] {
        self.0.get_raw(key_type)
    }

    fn ownership_proof_is_valid(&self, owner: &[u8], proof: &[u8]) -> bool {
        self.0.ownership_proof_is_valid(owner, proof)
    }
}

#[cfg(test)]
mod boxed_session_keys_tests {
    use super::{BoxedSessionKeys, SessionKeys};
    use codec::Encode;
    use quip_crypto_primitives::substrate::{
        ed25519_fndsa512::Pair as HybridGrandpaPair, sr25519_fndsa512::Pair as HybridBabePair,
    };
    use sp_core::Pair as _;

    #[test]
    fn boxed_session_keys_preserve_scale_wire_encoding() {
        let keys = SessionKeys {
            babe: HybridBabePair::from_string("//Alice", None)
                .expect("Alice BABE seed is valid")
                .public()
                .into(),
            grandpa: HybridGrandpaPair::from_string("//Alice", None)
                .expect("Alice GRANDPA seed is valid")
                .public()
                .into(),
        };
        let original_encoding = keys.encode();
        let boxed_encoding = BoxedSessionKeys::from(keys).encode();

        assert_eq!(boxed_encoding, original_encoding);
    }
}

// To learn more about runtime versioning, see:
// https://docs.substrate.io/main-docs/build/upgrade#runtime-versioning
#[sp_version::runtime_version]
pub const VERSION: RuntimeVersion = RuntimeVersion {
    spec_name: alloc::borrow::Cow::Borrowed("quip-testnet"),
    impl_name: alloc::borrow::Cow::Borrowed("quip"),
    authoring_version: 1,
    // The version of the runtime specification. A full node will not attempt to use its native
    //   runtime in substitute for the on-chain Wasm runtime unless all of `spec_name`,
    //   `spec_version`, and `authoring_version` are the same between Wasm and native.
    // Bumped to 101 (and `transaction_version` to 2) when the signed-extrinsic
    // wire format switched from `MultiSignature` to the hybrid envelope. Without
    // these bumps, peers/clients could treat the new format as the old one.
    // Bumped to 102 for v0.2.0: adds `pallet_faucet_ops` (idx 11) and
    // `pallet_session` (idx 12). New dispatchables, events, and storage entries
    // change the runtime metadata; the signed-extrinsic wire format is
    // unchanged, so `transaction_version` stays at 2.
    // Bumped to 103 for QUI-567: adds the canonical default plain Ising job
    // spec, root-gates `QuantumComputeMempool::register_job_spec`, and changes
    // that call's argument encoding, so `transaction_version` moves to 3.
    // Bumped to 104 for the topology-upgrade path: adds
    // `QuantumPow::set_default_topology` (call_index 5) and makes the
    // difficulty energy curve spec-aware (h/J magnitudes derived from the
    // default topology's allowed-value specs instead of hardcoded ternary-h /
    // binary-J). Existing call encodings are unchanged, so
    // `transaction_version` stays at 3.
    // Bumped to 105 for indexer-free quantum reads: adds monotonic qblock ids,
    // qblock/hardness runtime APIs, and the mempool open-order recovery index.
    // Existing call encodings are unchanged, so `transaction_version` stays at
    // 3.
    // Bumped to 106 for on-chain miner descriptors and qblock participation:
    // adds `MinerRegistry` (idx 13) with descriptor/participation calls,
    // events, and storage. Existing call encodings are unchanged, so
    // `transaction_version` stays at 3.
    // Bumped to 107 for the participants-per-qblock reverse index
    // (`ParticipantsByQBlock`, `ParticipantCountByQBlock`) and the
    // `MinerRegistryApi` runtime API. Call encodings are unchanged, so
    // `transaction_version` stays at 3.
    // Bumped to 108 for per-topology difficulty + the mineable-topology
    // whitelist: `QuantumPow.Difficulty` (global StorageValue) becomes
    // `Difficulties` (StorageMap keyed by topology hash), `MineableTopologies`
    // is added, `set_difficulty` gains a `topology_hash` argument, and
    // `add_mineable_topology`/`remove_mineable_topology` (call_index 6/7) are
    // added. `set_difficulty`'s argument encoding changed, so
    // `transaction_version` moves to 4. Pallet storage version 2 → 3 with a
    // carry-forward migration.
    // Bumped to 109 to restore on-chain `system_info`: `MinerRegistry` adds a
    // schema-v2 descriptor input (`NodeDescriptorInput::V2`) carrying an
    // optional typed hardware survey, plus a v1 → v2 storage migration that
    // drops existing descriptors (miners re-file on restart). The V1 call
    // variant keeps index 0 and encodes identically, so `transaction_version`
    // stays at 4. MinerRegistry pallet storage version 1 → 2.
    // Bumped to 110 to add the optional `runtime` block (node software identity:
    // python / quip_version / protocol_version / in_docker / docker_image) to
    // the MinerRegistry V2 descriptor. Additive trailing field on the V2 input;
    // V1 is unaffected and V2 was not yet deployed, so `transaction_version`
    // stays at 4 and no new migration is needed (the v1 → v2 migration already
    // wipes descriptors; pallet storage version stays 2).
    // Bumped to 111 (110 had already shipped in v0.2.1-rc11 when these
    // landed) for two QuantumPow changes — this is what the chain deployed:
    // - `QBlock` gains a trailing `topology_hash` so a block records which
    //   topology it was mined against. This changes the persisted `QBlocks`
    //   value layout, so QuantumPow pallet storage version goes 3 → 4 with a
    //   v3 → v4 migration that re-encodes existing entries, backfilling
    //   `topology_hash` with the default topology. Read-only runtime API
    //   shape change (`QBlock`/`QBlockWithNonce`). Includes the sudo-only
    //   per-topology curve `c` override (`set_topology_curve`, new call).
    // - `submit_proof` weight becomes dimension-scaled (QIP-03): charged
    //   weight now depends on the registered topology's node/edge counts and
    //   the proof's solution count instead of a flat 60M placeholder.
    // No call encodings changed in 111, so `transaction_version` stayed at 4.
    // Bumped to 112 (111 was already deployed when this landed):
    // `QuantumProof` gains a trailing `device_access_time_us: u64`
    // (miner-reported compute time: QPU access time for QPU wins, wall clock
    // for CPU/GPU), carried through `ProofRecord` and persisted as a trailing
    // field on `QBlock`. QuantumPow pallet storage version goes 4 → 5: the
    // deployed-v4 path appends `device_access_time_us = 0` preserving each
    // block's stored `topology_hash`; the pre-v4 path re-encodes from the
    // 7-field layout backfilling both trailing fields. Read-only runtime API
    // shape change (`QBlock`/`QBlockWithNonce`). `submit_proof`'s argument
    // encoding changed, so `transaction_version` moves to 5.
    // Bumped for pallet-revive (idx 14), its Ethereum runtime APIs, EVM-aware
    // unchecked-extrinsic wrapper, and `EthSetOrigin` transaction extension.
    // The extension set and accepted extrinsic forms change, so
    // `transaction_version` moves to 6. First shipped as 114 in the v0.2.2-rc
    // tags (113 was only an intermediate branch value and never released).
    // Bumped to 115 for the post-tag main build after the benchmark weight
    // regeneration. No call encodings changed, so `transaction_version` stays
    // at 6. 115 has not shipped. Later storage-only changes (pallet-evm-chain-id)
    // stay on 115 until a 115 runtime is live.
    // Bumped to 116 for the H2/H4 chain-wipe relaunch and to publish Metadata
    // V16 from the legacy metadata runtime API (`state_getMetadata`), which
    // previously returned the V14 inherent default. The versioned metadata API
    // keeps serving 14/15/16. The H1/H3 (ML-DSA-44) to H2/H4 (FN-DSA-512)
    // scheme change uses new public-key and signature encodings, so old signed
    // extrinsics are incompatible and `transaction_version` moves to 7.
    // Bumped to 117 to hard-invalidate 116 nodes: the crates.io pqhybridsign
    // rc5 switch and repins carry no interface change, but a spec bump makes
    // any node still on 116 refuse the new runtime outright.
    // Extended 117 with custody pallets starting at index 16, keeping the
    // existing extrinsic format, so transaction version 7 stayed. 117 shipped
    // on aglais in the v0.3.x tags; every consensus change after it bumps.
    // Bumped to 118: quantum-pow difficulty decay is continuous per block
    // instead of stepped per 100-block epoch and eases faster past the
    // target round length, per-win hardening is capped at one epoch of decay
    // and always nets harder at or under target, and the dominant-winner
    // easing rule is gone with its WinnerStreak storage (pallet storage v6).
    // Same calls; a 117 node computes a different threshold from identical
    // state, so the version must move. `transaction_version` stays at 7.
    // 118 also moves pallet-xqvm from the aglais git pin (xquad `3cf0b07`),
    // which 117 shipped, to crates.io xqvm 0.4.0. Stored programs use the
    // XQBC format, and execution results change: checked arithmetic, a VM
    // memory budget, per-step charges for the O(model) opcodes, XQMX/XSMX
    // rejecting k < 2 (the domain stays {0, ..., k-1}), sample-domain checks
    // on SETLINE/ADDLINE, model registers required by the quadratic opcodes
    // and joins, and allocations capped at u32::MAX. `store_program` now
    // verifies bytecode, bounds the CFG and takes a deposit; `execute` is
    // priced by program size and steps and rejects a zero step limit;
    // `Error<T>` has a variant per VM fault; `remove_program`/`evict_program`
    // are new calls. pallet-xqvm declares storage version 1 with no migration,
    // since no programs were stored before the wipe. Its weights were
    // regenerated on the reference machine for 0.4.0.
    // `store_program` and `execute` keep their call indices and arguments, so
    // `transaction_version` stays at 7.
    // 119 includes the fused faucet and fixed-schedule subnet emission controller.
    // QuantumPow decay starts after 100 blocks, and each win hardens
    // by a bounded step toward its achieved energy from the live threshold.
    // 119 carries three QuantumComputeMempool changes. `IsingParams` renames
    // `min_energy_milli` to `max_energy_milli` (same SCALE position and type).
    // `TopNWeighted` splits by rank instead of energy magnitude.
    // `on_initialize` finalises orders from their effective expiry block: new
    // `OrdersExpiringAt` and `NextExpiryBucket` storage, pallet storage v2 -> v3
    // with an index-building migration, and `ResultReady` plus `OrderResults`
    // move from `claim_reward` to expiry. Call encodings are unchanged, so
    // `transaction_version` stays at 7.
    // Bumped to 120 for V0 governance. `pallet-sudo` (index 6) is removed, so
    // Root is reachable only through the council's
    // `ValidatorAdmission::dispatch_as_root`; pallet index 6 is retired and
    // must not be reused. Membership changes, including removal of the
    // council's own members, require 2/3. No call encoding changes, so
    // `transaction_version` stays at 7.
    // 120 also takes xqvm 0.5.x's stricter store-time verifier: a program that
    // reaches GETLINE, VECGET or ROWSUM with no operand remaining is rejected
    // at `store_program` with a verifier fault, where 0.4.0 accepted it.
    // Previously stored programs still execute; there is no re-verification
    // when a program is loaded for execution.
    // v0.5.0's runtime 120 is deployed; the older v0.4.1-tagged 120 blob
    // remains prohibited. Runtime 121 pauses new XQVM program admission on
    // the v0.5.0 baseline without changing storage or transaction encoding.
    // Bumped to 122 / transaction 8 for the reconciled audit line, a
    // relaunch from fresh genesis (owner decision 2026-12-25). The audit line
    // was 120 / 7 and main 121 / 7; 121 shipped, so it is not reused. The
    // transaction version moves too: pqhybridsign 0.2.0 changes the signing
    // framing, so a transaction signed for 121 / 7 is not valid here. 122
    // also lifts 121's XQVM admission pause (after xqvm 0.7.1).
    spec_version: 122,
    impl_version: 1,
    apis: apis::RUNTIME_API_VERSIONS,
    transaction_version: 8,
    system_version: 1,
};

mod block_times {
    /// This determines the average expected block time that we are targeting. Blocks will be
    /// produced at a minimum duration defined by `SLOT_DURATION`. `SLOT_DURATION` is picked up by
    /// `pallet_timestamp` which is in turn picked up by `pallet_babe`.
    ///
    /// Change this to adjust the block time.
    pub const MILLI_SECS_PER_BLOCK: u64 = 6000;

    // NOTE: Currently it is not possible to change the slot duration after the chain has started.
    // Attempting to do so will brick block production.
    pub const SLOT_DURATION: u64 = MILLI_SECS_PER_BLOCK;
}
pub use block_times::*;

// Time is measured by number of blocks.
pub const MINUTES: BlockNumber = 60_000 / (MILLI_SECS_PER_BLOCK as BlockNumber);
pub const HOURS: BlockNumber = MINUTES * 60;
pub const DAYS: BlockNumber = HOURS * 24;

pub const BLOCK_HASH_COUNT: BlockNumber = 2400;

// Unit = the base number of indivisible units for balances
pub const UNIT: Balance = 1_000_000_000_000;
pub const MILLI_UNIT: Balance = 1_000_000_000;
pub const MICRO_UNIT: Balance = 1_000_000;

/// Existential deposit.
pub const EXISTENTIAL_DEPOSIT: Balance = MILLI_UNIT;

/// The BABE epoch configuration at genesis.
pub const BABE_GENESIS_EPOCH_CONFIG: sp_consensus_babe::BabeEpochConfiguration =
    sp_consensus_babe::BabeEpochConfiguration {
        c: (1, 4),
        allowed_slots: sp_consensus_babe::AllowedSlots::PrimaryAndSecondaryPlainSlots,
    };

/// Hybrid transaction signature used for runtime extrinsics.
pub type Signature = HybridTxSignature;

/// Some way of identifying an account on the chain. We intentionally make it equivalent
/// to the public key of our transaction signing scheme.
pub type AccountId = <<Signature as Verify>::Signer as IdentifyAccount>::AccountId;

/// Balance of an account.
pub type Balance = u128;

/// Index of a transaction in the chain.
pub type Nonce = u32;

/// A hash of some data used by the chain.
pub type Hash = sp_core::H256;

/// An index to a block.
pub type BlockNumber = u32;

/// The address format for describing accounts.
pub type Address = MultiAddress<AccountId, ()>;

/// Block header type as expected by this runtime.
pub type Header = generic::Header<BlockNumber, BlakeTwo256>;

/// Block type as expected by this runtime.
pub type Block = generic::Block<Header, UncheckedExtrinsic>;

/// A Block signed with a Justification
pub type SignedBlock = generic::SignedBlock<Block>;

/// BlockId type as expected by this runtime.
pub type BlockId = generic::BlockId<Block>;

/// The `TransactionExtension` to the basic transaction logic.
pub type TxExtension = (
    frame_system::AuthorizeCall<Runtime>,
    frame_system::CheckNonZeroSender<Runtime>,
    frame_system::CheckSpecVersion<Runtime>,
    frame_system::CheckTxVersion<Runtime>,
    frame_system::CheckGenesis<Runtime>,
    frame_system::CheckEra<Runtime>,
    frame_system::CheckNonce<Runtime>,
    frame_system::CheckWeight<Runtime>,
    pallet_transaction_payment::ChargeTransactionPayment<Runtime>,
    frame_metadata_hash_extension::CheckMetadataHash<Runtime>,
    pallet_revive::evm::tx_extension::SetOrigin<Runtime>,
    frame_system::WeightReclaim<Runtime>,
);

fn tx_extension(
    era: generic::Era,
    nonce: Nonce,
    tip: Balance,
    revive_origin: pallet_revive::evm::tx_extension::SetOrigin<Runtime>,
) -> TxExtension {
    (
        frame_system::AuthorizeCall::<Runtime>::new(),
        frame_system::CheckNonZeroSender::<Runtime>::new(),
        frame_system::CheckSpecVersion::<Runtime>::new(),
        frame_system::CheckTxVersion::<Runtime>::new(),
        frame_system::CheckGenesis::<Runtime>::new(),
        frame_system::CheckEra::<Runtime>::from(era),
        frame_system::CheckNonce::<Runtime>::from(nonce),
        frame_system::CheckWeight::<Runtime>::new(),
        pallet_transaction_payment::ChargeTransactionPayment::<Runtime>::from(tip),
        frame_metadata_hash_extension::CheckMetadataHash::<Runtime>::new(false),
        revive_origin,
        frame_system::WeightReclaim::<Runtime>::new(),
    )
}

/// Construct the extension tuple used by Quip's native signed transactions.
/// Keeping this in the runtime prevents node-side transaction builders from
/// drifting when the ordered extension set changes.
pub fn native_tx_extension(era: generic::Era, nonce: Nonce, tip: Balance) -> TxExtension {
    tx_extension(era, nonce, tip, Default::default())
}

/// pallet-revive's dispatch-time limits that bound a legitimate
/// `eth_transact` (QUI-2548 follow-up, A10b). Revive keeps them in a private
/// module (`limits.rs` at the pinned SDK), so they are restated here and
/// pinned to revive's dispatch behaviour by the test
/// `revive_limits_restated_here_match_dispatch`:
/// - `BLOB_BYTES` (`limits.rs:113`): the largest contract blob an instantiate
///   may carry (`BlobTooLarge` above it);
/// - `CALLDATA_BYTES` (`limits.rs:71`): the largest call or constructor data
///   code is run with (`CallDataTooLarge` above it).
pub const REVIVE_BLOB_BYTES: u32 = 1024 * 1024;
pub const REVIVE_CALLDATA_BYTES: u32 = 128 * 1024;
/// Room around an Ethereum transaction's input (A10c): the RLP framing and
/// signature -- the type byte, the list and input headers (at most 5 bytes
/// each), six integer fields (chain id, nonce, the gas prices, gas, value; at
/// most 33 bytes each), `to` (21) and the signature (at most 99), 334 bytes at
/// most -- plus an EIP-2930/EIP-1559 access list, which is part of the signed
/// RLP: 64 KiB in all, so about 65,200 bytes for the list, roughly 1,950
/// storage keys (33 bytes each, plus 21 bytes and a header per address).
/// An EIP-7702 (type 4) transaction's authorization list shares the same room:
/// at [`MAX_EIP7702_AUTHORIZATIONS`] = 1 it is at most about 110 bytes (a list
/// header, a chain id of up to 9 bytes, a 21-byte address, a nonce of up to 9
/// bytes, `y_parity` and 33-byte `r` and `s`), so the access list keeps about
/// 65,100 bytes. Census `q_type4_eth_transact_at_cap` measures the type-4
/// transaction at the cap.
pub const ETH_TRANSACT_RLP_OVERHEAD: u32 = 64 * 1024;
/// The largest `eth_transact` payload this runtime accepts (A10b, A10c):
/// revive's largest instantiate input (a `BLOB_BYTES` blob plus
/// `CALLDATA_BYTES` of constructor data -- revive's own
/// `MAX_TRANSACTION_PAYLOAD_SIZE`) plus [`ETH_TRANSACT_RLP_OVERHEAD`],
/// 1,245,184 bytes.
///
/// Enforced before the runtime decodes the payload -- in pool validation,
/// block building and block import, the Wasm paths (see [`EthExtraImpl`]) --
/// because that decode and the signer recovery hold several further copies of
/// the input: a valid block with one 2 MiB + 768 B `eth_transact` and fillers
/// held 65.975 MiB in the importer, above `VM_BLOCK_RESIDENCY`
/// (claude_reviewer's A10 R8). Below the 2 MiB allocator order those copies
/// stay small. (The off-chain `eth-rpc` sidecar decodes a raw transaction
/// natively for its chain-id check before submitting it,
/// `revive/rpc/src/lib.rs:204` at the pinned SDK: an RPC operator's concern,
/// outside the importer's Wasm budget, and not patched here.)
///
/// No *input* that can succeed at dispatch with code involved is larger: a
/// call into code is limited to `CALLDATA_BYTES` of input, a PVM instantiate
/// to a `BLOB_BYTES` blob plus `CALLDATA_BYTES` of data, and an EVM
/// instantiate to 49,152 bytes of init code (EIP-3860). The cap bounds the
/// whole signed RLP, though -- the input plus the framing and any access
/// list -- so three kinds of transaction above it are refused that dispatch
/// would have accepted, as chain policy:
/// - a value transfer to an account with no code carrying more input than the
///   cap (the input is not read);
/// - an `eth_substrate_call` (`to` = the runtime-pallets address) wrapping a
///   call larger than the cap, which can be submitted natively;
/// - any typed (EIP-2930 or EIP-1559) transaction whose access list pushes its
///   total RLP over the cap: an ordinary call with a large enough list, as
///   well as a maximal instantiate with a list over about 64 KiB (roughly
///   1,950 storage keys). This is a size policy, not a gas one: revive prices
///   neither access-list entries (no EIP-2930 per-entry gas; they cost only the
///   length fee) nor blocks by gas (`evm_block_gas_limit` is `u64::MAX`), and
///   under Ethereum's EIP-2930 prices (2,400 per address, 1,900 per key) such
///   a list is about 3.7M gas, well inside an Ethereum block.
pub const MAX_ETH_TRANSACT_PAYLOAD: u32 =
    REVIVE_BLOB_BYTES + REVIVE_CALLDATA_BYTES + ETH_TRANSACT_RLP_OVERHEAD;
/// The most EIP-7702 authorizations an `eth_transact` may carry: 1 (owner decision
/// 2026-12-27, EIP-7702 enabled at relaunch with one authorization per transaction).
///
/// stable2612 added EIP-7702 to revive: a type-4 transaction lets an ECDSA account delegate its
/// code to any address, so calls to the account run the target's code against the account's
/// own storage. Revive decodes and clones the `authorization_list` in the extrinsic check,
/// outside the SCALE decode limit, so the count is taken from the RLP first
/// ([`authorization_list_refused`]), without allocating. Revive refuses a type-4 transaction
/// with an empty list itself. `docs/eip7702.md` has the full rules and their reasons.
pub const MAX_EIP7702_AUTHORIZATIONS: u32 = 1;

/// Whether a type-4 (EIP-7702) `payload` breaks this runtime's authorization rules. Each
/// authorization is the RLP list `[chain_id, address, nonce, y_parity, r, s]`; the transaction is
/// refused with `InvalidTransaction::Call` when
/// - it carries more than `max` authorizations;
/// - the authorization list, or an authorization, is malformed: not a list, an authorization that
///   is not exactly six items, a `chain_id`, `address` or `nonce` that is not a string, or a
///   list whose items do not take up its whole payload (`Rlp::iter`, and revive's decode with
///   it, would stop silently at an unreadable tail);
/// - an authorization's `chain_id` is not `chain_id` in canonical big-endian (no leading zero
///   byte). That refuses `chain_id` 0, which revive's `process_authorizations` accepts as "any
///   chain", so an authorization signed for another chain can't be replayed here, and a foreign
///   chain id, which revive would skip silently;
/// - an authorization is a revocation (address 0) at nonce 0 (empty or zero bytes). On a
///   never-used account it revokes nothing, and revive records nothing for it (no
///   `DelegatedEOA` entry, no deposit) while it still moves the nonce 0 -> 1 without the signer
///   pin of `KeepSignedAccounts`, so the account could be reaped and its later transactions
///   replayed.
///
/// Otherwise the address and the nonce are not inspected: any target is allowed, a revocation at
/// a nonce >= 1, and a relayer's delegation (address non-zero) of a never-used account at nonce
/// 0. That delegation moves the account's nonce without the pin too, but revive then keeps the
/// account `DelegatedEOA` for good, with its account-entry deposit held on it, so it can never be
/// reaped and its nonce never returns to 0 (see `KeepSignedAccounts` and the test
/// `a_delegated_account_keeps_its_nonce_so_its_authorization_cannot_be_replayed`). A revocation at
/// nonce >= 1 meets an account whose nonce is already >= 1: pinned by its first own signature, or
/// held by an earlier delegation.
///
/// The walk uses only `Rlp` views of the payload: `at` skips the eight fields before the access
/// list by their headers, and the access list as one item; `iter` walks the authorization list's
/// item headers. Nothing is allocated, and the work is linear in the number of entries, which the
/// payload cap bounds. A type-4 payload that is not an RLP list with a list in field 9 is refused
/// as malformed. Other transaction types are not inspected.
fn authorization_list_refused(
    payload: &[u8],
    max: u32,
    chain_id: u64,
) -> Result<(), sp_runtime::transaction_validity::InvalidTransaction> {
    use pallet_revive::evm::rlp::Rlp;
    use sp_runtime::transaction_validity::InvalidTransaction;
    let Some((&pallet_revive::evm::TYPE_EIP7702, body)) = payload.split_first() else {
        return Ok(());
    };
    // Fields of a signed type-4 transaction: chain_id, nonce,
    // max_priority_fee_per_gas, max_fee_per_gas, gas, to, value, input,
    // access_list, authorization_list, y_parity, r, s (revive rlp_codec).
    let list = Rlp::new(body).at(9).map_err(|_| InvalidTransaction::Call)?;
    // A list's items must take up its whole payload. `Rlp::iter` (and revive's decode of the
    // list, which collects over the same iterator) stops silently at the first unreadable item,
    // so a malformed tail would otherwise pass unseen.
    let fully_consumed = |rlp: &Rlp| -> bool {
        let Ok(info) = rlp.payload_info() else {
            return false;
        };
        let mut used: usize = 0;
        for item in rlp.iter() {
            used = used.saturating_add(item.as_raw().len());
        }
        used == info.value_len
    };
    if !list.is_list() || !fully_consumed(&list) {
        return Err(InvalidTransaction::Call);
    }
    // `chain_id` as canonical big-endian bytes: the u64 without its leading zero bytes. A
    // chain id of 0 would make these bytes empty and match revive's "any chain"; refuse every
    // authorization then rather than admit those.
    let chain_be = chain_id.to_be_bytes();
    let chain_bytes = &chain_be[chain_be.iter().take_while(|b| **b == 0).count()..];
    if chain_bytes.is_empty() {
        return Err(InvalidTransaction::Call);
    }
    let mut count: u32 = 0;
    for entry in list.iter() {
        count = count.saturating_add(1);
        if count > max {
            return Err(InvalidTransaction::Call);
        }
        let well_formed =
            entry.is_list() && matches!(entry.item_count(), Ok(6)) && fully_consumed(&entry);
        if !well_formed {
            return Err(InvalidTransaction::Call);
        }
        let string = |index| {
            entry
                .at(index)
                .ok()
                .filter(|item| item.is_data())
                .and_then(|item| item.data().ok())
                .ok_or(InvalidTransaction::Call)
        };
        if string(0)? != chain_bytes {
            return Err(InvalidTransaction::Call);
        }
        // A revocation (address 0) at nonce 0: on a never-used account there is nothing to
        // revoke, and revive records no delegation (no `DelegatedEOA` entry, no deposit held) yet
        // still moves the nonce 0 -> 1, without the `KeepSignedAccounts` pin. Such an account
        // could be reaped and its later transactions replayed, so the tuple is refused.
        let zero = |bytes: &[u8]| bytes.iter().all(|b| *b == 0);
        if zero(string(1)?) && zero(string(2)?) {
            return Err(InvalidTransaction::Call);
        }
    }
    Ok(())
}

/// Whether an `eth_transact` `payload` is not exactly its transaction's envelope. Refused with
/// `InvalidTransaction::Call`, for every transaction type, before revive decodes it. The envelope is:
/// - the type byte of a typed (EIP-2718) transaction, then one RLP list that spans the rest of the
///   payload (for legacy, the list alone);
/// - whose items fill the list and are exactly the signed fields of that type: legacy 9, EIP-2930
///   11, EIP-1559 12, EIP-7702 13;
/// - whose fields are all strings, except the list fields: the access list of a typed transaction
///   (field 7 for EIP-2930, 8 otherwise) and the authorization list of an EIP-7702 one (field 9);
/// - for a typed transaction, whose access list is a list whose items fill it, each entry a list of
///   exactly two items that fill it, the second (the storage keys) a list whose items fill it;
/// - and, for a typed transaction, whose `y_parity` (the third field from the end) is exactly 0 or 1.
///
/// Revive's `TransactionSigned::decode` reads the payload with `rlp::decode`, fields with `val_at`
/// and lists with `list_at`. It ignores bytes after the list. It ignores anything inside the list
/// after the last field, whether further items or bytes that are not an item. It reads past a
/// list header that declares too few bytes, because `val_at` goes through `Rlp`'s offset cache.
/// And `list_at` collects over `Rlp::iter`, which stops silently at the first unreadable item, so
/// an unreadable tail inside the access list, an entry or a storage-key list is dropped. It reads
/// `to` with `Rlp::is_empty`, which is true for the empty list as well as the empty string. It passes
/// a typed `y_parity` to `secp256k1_ecdsa_recover` as the recovery byte, which reads 27 and 28 as 0
/// and 1 (revive filters this for EIP-7702 authorizations only). The signer
/// is recovered from the decoded fields. So anyone holding a pending transaction could change those
/// bytes and submit the same signed transaction (the same signer, nonce and call) as a different
/// extrinsic, with another hash and, for a longer copy, a larger length, which the signer pays as
/// length fee.
///
/// The authorization list of an EIP-7702 transaction is checked the same way by
/// [`authorization_list_refused`]. Every other field must be a string, and `rlp` refuses a
/// non-canonical string header. Revive's own split is followed: a first byte up to `0x7f` is a
/// transaction type and the list starts after it; anything else is a legacy list. An unknown type
/// is refused here, as revive refuses it. So is EIP-4844 (type 3), which revive refuses too, so its
/// blob fields need no check. Only item headers are read, and nothing is allocated. The work is
/// linear in the access list's entries and keys, which the payload cap bounds.
fn eth_payload_not_exact(
    payload: &[u8],
) -> Result<(), sp_runtime::transaction_validity::InvalidTransaction> {
    use pallet_revive::evm::{rlp::Rlp, TYPE_EIP1559, TYPE_EIP2930, TYPE_EIP7702};
    use sp_runtime::transaction_validity::InvalidTransaction;
    // A list whose items fill its declared payload, with exactly `items` items if given.
    // `Rlp::iter` stops at the first unreadable item, so a short sum means a malformed tail.
    let fills = |rlp: &Rlp, items: Option<usize>| -> bool {
        let Ok(info) = rlp.payload_info() else {
            return false;
        };
        if !rlp.is_list() {
            return false;
        }
        let (mut count, mut used) = (0usize, 0usize);
        for item in rlp.iter() {
            count = count.saturating_add(1);
            if items.is_some_and(|items| count > items) {
                return false;
            }
            used = used.saturating_add(item.as_raw().len());
        }
        used == info.value_len && items.is_none_or(|items| count == items)
    };
    // (field count, index of the access list, index of the authorization list).
    let ((fields, access_list, authorization_list), list) = match payload.split_first() {
        Some((&TYPE_EIP2930, rest)) => ((11, Some(7), None), rest),
        Some((&TYPE_EIP1559, rest)) => ((12, Some(8), None), rest),
        Some((&TYPE_EIP7702, rest)) => ((13, Some(8), Some(9)), rest),
        Some((&kind, _)) if kind > 0x7f => ((9, None, None), payload),
        _ => return Err(InvalidTransaction::Call),
    };
    let rlp = Rlp::new(list);
    let info = rlp.payload_info().map_err(|_| InvalidTransaction::Call)?;
    if info.header_len.checked_add(info.value_len) != Some(list.len()) || !fills(&rlp, Some(fields))
    {
        return Err(InvalidTransaction::Call);
    }
    // Every field that is not a list field is a string: revive reads `to` with `is_empty`, so an
    // empty list there would decode like the empty string.
    for (index, field) in rlp.iter().enumerate() {
        let list_field = Some(index) == access_list || Some(index) == authorization_list;
        if !list_field && !field.is_data() {
            return Err(InvalidTransaction::Call);
        }
    }
    // A typed transaction's `y_parity` must be exactly 0 or 1: the recovery reads 27/28 as 0/1, so
    // `0x1b`/`0x1c` would recover the same signer under another hash.
    if access_list.is_some() {
        let y_parity = rlp.at(fields - 3).map_err(|_| InvalidTransaction::Call)?;
        if !matches!(y_parity.as_raw(), [0x80] | [0x01]) {
            return Err(InvalidTransaction::Call);
        }
    }
    if let Some(index) = access_list {
        let access = rlp.at(index).map_err(|_| InvalidTransaction::Call)?;
        if !fills(&access, None) {
            return Err(InvalidTransaction::Call);
        }
        for entry in access.iter() {
            let keys_fill = || entry.at(1).is_ok_and(|keys| fills(&keys, None));
            if !fills(&entry, Some(2)) || !keys_fill() {
                return Err(InvalidTransaction::Call);
            }
        }
    }
    Ok(())
}

/// Whether a legacy `eth_transact` `payload` is not EIP-155-protected for this chain: its `v`
/// (field 6) must be exactly `chain_id * 2 + 35` or `chain_id * 2 + 36`. Refused with
/// `InvalidTransaction::Call` (owner decision 2026-12-27). Typed transactions are not inspected:
/// they carry their chain id in a field, and revive refuses a missing or foreign one.
///
/// - **Unprotected transactions** (`v` = 27 or 28, or any other `v` below 35, with no chain id)
///   are refused. Revive admits them on purpose (`into_call`'s `(None, TYPE_LEGACY)` arm), for
///   keyless "Nick's method" deployments. But then one signed for any EVM chain replays here at a
///   matching nonce: the reason EIP-7702's chain id 0 is refused too.
/// - eth-rpc's own refusal of unprotected transactions is an operator default
///   (`--allow-unprotected-txs` turns it off), so the runtime is the only place this holds as a
///   protocol rule.
/// - Deployments that rely on an unprotected transaction (keyless "Nick's method" ones) can't be
///   made on this chain. CreateX, placed at genesis (`crate::createx`), is the deterministic
///   deployer.
/// - A `v` for another chain id is refused here as well. Revive refuses that too: it derives the
///   chain id from `v`, and `into_call` compares it with its own. This check pins it before
///   revive decodes anything, like the EIP-7702 chain-id rule.
///
/// `v` is compared as canonical big-endian bytes (`rlp` refuses a leading zero). Nothing is
/// allocated. The payload is already known to be an exact envelope ([`eth_payload_not_exact`]).
fn legacy_chain_id_refused(
    payload: &[u8],
    chain_id: u64,
) -> Result<(), sp_runtime::transaction_validity::InvalidTransaction> {
    use pallet_revive::evm::rlp::Rlp;
    use sp_runtime::transaction_validity::InvalidTransaction;
    if payload.first().is_none_or(|kind| *kind <= 0x7f) {
        return Ok(());
    }
    let v = Rlp::new(payload)
        .at(6)
        .ok()
        .filter(|v| v.is_data())
        .and_then(|v| v.data().ok())
        .ok_or(InvalidTransaction::Call)?;
    let protected = [35u128, 36].into_iter().any(|parity| {
        let expected = u128::from(chain_id) * 2 + parity;
        let bytes = expected.to_be_bytes();
        v == &bytes[bytes.iter().take_while(|b| **b == 0).count()..]
    });
    if !protected {
        return Err(InvalidTransaction::Call);
    }
    Ok(())
}

/// `InvalidTransaction::Custom` code for an `eth_transact` payload over
/// [`MAX_ETH_TRANSACT_PAYLOAD`]. Custom rather than `ExhaustsResources`: the
/// payload is invalid in every block, not too large for this one, and block
/// authors treat `ExhaustsResources` as a sign the block is full.
pub const ETH_TRANSACT_PAYLOAD_TOO_LARGE: u8 = 1;

/// Revive's own conversion of an `eth_transact` into a checked extrinsic,
/// unchanged; [`EthExtraImpl`] wraps it with the payload cap.
struct ReviveEthExtra;

impl EthExtra for ReviveEthExtra {
    type Config = Runtime;
    type ExtensionV0 = TxExtension;
    // The 2609 SDK rejects nonzero extension versions during decode. This is
    // deliberately fail-closed: Ethereum clients must use a bare/V0 wrapper,
    // carrying the same signed inner transaction without re-signing it.
    type ExtensionOtherVersions = sp_runtime::traits::InvalidVersion;

    fn get_eth_extension(nonce: u32, tip: Balance) -> Self::ExtensionV0 {
        tx_extension(
            generic::Era::Immortal,
            nonce,
            tip,
            pallet_revive::evm::tx_extension::SetOrigin::<Runtime>::new_from_eth_transaction(),
        )
    }
}

/// Builds the normal transaction extensions used by an Ethereum transaction
/// after Revive has recovered and validated its secp256k1 signer, and refuses
/// a payload over [`MAX_ETH_TRANSACT_PAYLOAD`] before the runtime decodes it.
/// It refuses a payload that is not exactly its transaction's envelope
/// ([`eth_payload_not_exact`]), a legacy transaction that is not EIP-155-protected for this chain
/// ([`legacy_chain_id_refused`]), and an
/// EIP-7702 (type 4) transaction that breaks
/// [`authorization_list_refused`] (more than [`MAX_EIP7702_AUTHORIZATIONS`] authorizations, a
/// malformed one, or another chain's), before revive decodes the transaction.
/// `Checkable::check` calls this for every unsigned `eth_transact`, so the cap
/// holds in pool validation, block building and block import alike.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct EthExtraImpl;

impl EthExtra for EthExtraImpl {
    type Config = Runtime;
    // The same types as `ReviveEthExtra`'s, named directly: the private
    // wrapper cannot appear in this public impl.
    type ExtensionV0 = TxExtension;
    type ExtensionOtherVersions = sp_runtime::traits::InvalidVersion;

    fn get_eth_extension(nonce: u32, tip: Balance) -> Self::ExtensionV0 {
        <ReviveEthExtra as EthExtra>::get_eth_extension(nonce, tip)
    }

    fn try_into_checked_extrinsic(
        payload: &[u8],
        encoded_len: usize,
    ) -> Result<
        generic::CheckedExtrinsic<
            AccountId,
            RuntimeCall,
            Self::ExtensionV0,
            Self::ExtensionOtherVersions,
        >,
        sp_runtime::transaction_validity::InvalidTransaction,
    > {
        if payload.len() > MAX_ETH_TRANSACT_PAYLOAD as usize {
            return Err(
                sp_runtime::transaction_validity::InvalidTransaction::Custom(
                    ETH_TRANSACT_PAYLOAD_TOO_LARGE,
                ),
            );
        }
        eth_payload_not_exact(payload)?;
        // Read once: revive's `ChainId` is a storage value.
        let chain_id =
            <<Runtime as pallet_revive::Config>::ChainId as frame_support::traits::Get<u64>>::get();
        legacy_chain_id_refused(payload, chain_id)?;
        authorization_list_refused(payload, MAX_EIP7702_AUTHORIZATIONS, chain_id)?;
        <ReviveEthExtra as EthExtra>::try_into_checked_extrinsic(payload, encoded_len)
    }
}

/// The most heap a call may count while it is decoded (QUI-2790 D3): codec's
/// `len x size_of::<T>()` for every vector and box inside the call, checked
/// when `UncheckedExtrinsic` decodes it, in the pool and at import. The SDK
/// default is 16 MiB; types that expand on decode (header digests, batches of
/// calls, vectors of vectors) reach several times their count in importer
/// heap, so the runtime sets 4 MiB, a quarter of the default and above every
/// legitimate maximum the census measures. The largest is a runtime upgrade:
/// the one-step Foundation proposal at its code ceiling counts 3,931,996 B,
/// 262,308 B under the limit, and the bare `apply_authorized_upgrade` the
/// builder admits, which carries the most code, 3,931,985 B (census (n),
/// mythos L1). The bare call is the upgrade route (owner decision
/// 2026-12-26): a Foundation motion authorizes the code's hash, then the code
/// goes in bare. Since stable2612 a call nested in another (a proposal, a
/// batch, a proxy) keeps a copy of its encoding that the decode and the
/// charged length count, so a wrapped payload is charged about twice its
/// bytes: the one-step `propose(dispatch_as_root(set_code))` carries at most
/// 1,965,762 B of code, less than a real runtime, and a batched remark at
/// most 1,834,803 B (census (o)). That size was measured in a block whose header carries a BABE
/// secondary-plain pre-digest; frame_system counts the header into the block
/// length, so it is not a usable maximum (F40, F43, F49): a primary slot's
/// pre-digest is 840 B against the census's 13 B, and an epoch-change block
/// deposits BABE's `NextEpochData` for 64 hybrid keys, 60,012 B, in
/// `on_initialize`, before any extrinsic, which leaves 3,872,013 B for the
/// largest bare upgrade in a secondary-slot epoch-change block and about
/// 3,871,186 B in a primary-slot one, 827 B less (F50; GRANDPA's
/// `ScheduledChange` is deposited in `on_finalize` and takes no room). Keep
/// upgrade blobs at or under the Operational length less 128 KiB, 3,801,088 B,
/// about 70 KB under that. A bare upgrade too large for an epoch-change block
/// stays valid in the pool but does not fit those blocks: each one it is tried
/// in costs the author a skip (liveness, not consensus). One constant serves
/// the extrinsic type and revive's fee code, which builds that type.
pub const MAX_CALL_SIZE: usize = 4 * 1024 * 1024;

/// The runtime's heap, in 64 KiB Wasm pages: 4,096 pages, 256 MiB (owner decision R2, 2026-12-27).
/// The relaunch genesis writes it to `:heappages`, which block authoring and import read, whatever
/// the node's flags say; import runs on twice it (#11557). Off-chain calls (RPC dry runs, the pool)
/// don't read the key; the node defaults their heap to this value unless `--default-heap-pages` is
/// given. Every memory bound derives from this: the importer budget's heap
/// ([`configs::RUNTIME_HEAP_BYTES`]), revive's `RuntimeMemory` and `PVFMemory`, and the census
/// harness's heap.
///
/// **This runtime assumes the key is set.** On a chain without `:heappages` (one not built from this
/// runtime's genesis), or after Root lowers it with `System::set_heap_pages`, it runs on the
/// executor's 128 MiB, where its importer budget does not fit. So it must reach a chain only through
/// a genesis built by this runtime, or by an upgrade that also sets `:heappages` to this value, and
/// Root must not lower the key. The council's `CouncilRootCalls` policy keeps `set_heap_pages`
/// within `RUNTIME_HEAP_PAGES..=MAX_RUNTIME_HEAP_PAGES`.
pub const RUNTIME_HEAP_PAGES: u64 = 4096;

/// The most `:heappages` the council may set: twice `RUNTIME_HEAP_PAGES` (512 MiB of heap).
///
/// The key is a `u64`, but the executor narrows it to the `u32` `extra_pages` (`h as _` in
/// `sc-executor`), so a larger value can wrap to fewer pages than `RUNTIME_HEAP_PAGES`. Import
/// doubles `extra_pages` and adds the module's initial pages, and Wasm32 memory stops at 65,536
/// pages. At this bound, import asks for 16,384 pages plus the initial ones.
pub const MAX_RUNTIME_HEAP_PAGES: u64 = 2 * RUNTIME_HEAP_PAGES;
// Import's doubled heap, with room for the module's initial pages, stays inside Wasm32 memory.
const _: () = assert!(2 * MAX_RUNTIME_HEAP_PAGES + 1024 <= 65_536);

// QUI-2790 D3c: a runtime upgrade must always decode. Its call carries the
// code as a `Vec<u8>`, counted at its length, which is under the Operational
// block length, behind call boxes, each counted at `size_of::<RuntimeCall>()`:
// three for the Foundation's proposal through a proxy, and one more for every
// batch or multisig layer around it (F38:
// `as_multi(proxy(propose(dispatch_as_root(set_code))))` needs four). The
// guard allows `MAX_EXTRINSIC_DEPTH` (256) boxes: 57,344 B at Wasm's 224-B
// `RuntimeCall` (98,304 B at the native 384 B), against the 262,144 B between
// the limit and the Operational length. That bounds every route that can be
// included (F46): frame-executive decodes each extrinsic with
// `decode_all_with_depth_limit(MAX_EXTRINSIC_DEPTH)` in both the pool and
// apply, and `UncheckedExtrinsic` decodes its call through the same input
// (`CloneBytes` forwards the depth), so a call nested 257 deep is
// `Invalid(Call)` (claude_reviewer's probe: 256 layers included, 257
// refused). The headroom itself covers about 1,170 boxes. Raising the
// Operational length past it fails the build rather than stranding upgrades.
const _: () = assert!(
    MAX_CALL_SIZE
        >= configs::OPERATIONAL_BLOCK_LENGTH as usize
            + frame_support::MAX_EXTRINSIC_DEPTH as usize * core::mem::size_of::<RuntimeCall>()
);

/// What the decode of `decode_extrinsic`'s benchmark batch may count, below
/// [`MAX_CALL_SIZE`]: a 4 KiB margin for the counting this formula leaves out.
/// The bench scripts keep the benchmark's range below the knee this sets
/// (`DECODE_EXTRINSIC_HIGH`; `decode_extrinsic_is_benchmarked_below_the_knee`).
pub const DECODE_BENCHMARK_BUDGET: usize = MAX_CALL_SIZE - 4 * 1024;

/// The batch for `frame_system_benchmarking::Config::batch_call`, kept within
/// this runtime's decode limit.
///
/// stable2612's `decode_extrinsic` benchmark builds `l / 3` empty remarks, the
/// first padded up to `l` bytes, as many as fit the SDK's
/// `DEFAULT_MAX_CALL_SIZE` (16 MiB). This runtime decodes calls against
/// [`MAX_CALL_SIZE`] (4 MiB). Each nested empty remark counts a
/// `CachedCall` slot plus the 3-B copy of its encoding it keeps (243 B in
/// Wasm, census `NESTED_EMPTY_REMARK_COUNTED`), and the first remark's `m`
/// bytes count twice (its data and its copy, census `remark_excess`). At
/// `l = 100_000` the SDK's 33,333 remarks count about 8.1 MB and the decode is
/// refused. So, if the batch would count more than
/// [`DECODE_BENCHMARK_BUDGET`], drop empty remarks until it fits and move
/// their bytes into the first remark's padding, keeping the encoded length of
/// the batch equal to the SDK's (up to a few bytes where a compact prefix
/// cannot be matched). The unit comes from `size_of`, so it holds natively and
/// in Wasm.
///
/// Above that knee (about `l = 51,700` in Wasm) the benchmark would decode
/// fewer nested calls per byte and its curve would bend; upstream's does not
/// within `0..=100_000` (its 16 MiB knee is near `l = 204,600`). So the bench
/// scripts measure `l` only up to `DECODE_EXTRINSIC_HIGH` (50,000), on the
/// dense, straight part, and this cap is the safety net that keeps the decode
/// within the limit if the benchmark is run over its full range.
///
/// Any other shape of `calls` is batched unchanged.
#[cfg(feature = "runtime-benchmarks")]
pub fn decode_benchmark_batch(calls: Vec<RuntimeCall>) -> RuntimeCall {
    use codec::{Compact, Encode};
    let batch = |calls: Vec<RuntimeCall>| -> RuntimeCall {
        pallet_utility::Call::<Runtime>::batch {
            calls: calls.into_iter().map(Into::into).collect(),
        }
        .into()
    };
    let remark = |m: usize| -> RuntimeCall {
        frame_system::Call::<Runtime>::remark {
            remark: alloc::vec![0; m],
        }
        .into()
    };
    let empty = remark(0);
    let Some(RuntimeCall::System(frame_system::Call::remark { remark: first })) = calls.first()
    else {
        return batch(calls);
    };
    if calls[1..].iter().any(|call| *call != empty) {
        return batch(calls);
    }
    let unit = core::mem::size_of::<frame_support::dispatch::CachedCall<RuntimeCall>>()
        + empty.encoded_size();
    // `n` remarks, the first of `m` bytes: n slots and copies, plus the first's
    // bytes beyond an empty remark's (its data and the longer copy).
    let counted = |n: usize, m: usize| {
        n * unit + 2 * m + Compact(u32::try_from(m).unwrap_or(u32::MAX)).encoded_size() - 1
    };
    let (n0, m0) = (calls.len(), first.len());
    if counted(n0, m0) <= DECODE_BENCHMARK_BUDGET {
        return batch(calls);
    }
    let target = batch(calls).encoded_size();
    let e = empty.encoded_size();
    let moved = |n: usize| m0 + (n0 - n) * e;
    // Each dropped remark saves `unit` and moves its `e` bytes, counted twice,
    // into the padding: counted(n, moved(n)) = n (unit - 2e) + 2 (m0 + e n0)
    // + compact - 1, with the compact at most 5 B.
    let fixed = 2 * (m0 + e * n0) + 4;
    let mut n = (DECODE_BENCHMARK_BUDGET.saturating_sub(fixed) / (unit - 2 * e)).clamp(1, n0);
    while n > 1 && counted(n, moved(n)) > DECODE_BENCHMARK_BUDGET {
        n -= 1;
    }
    let build = |n: usize, m: usize| {
        let mut calls = alloc::vec![empty.clone(); n];
        calls[0] = remark(m);
        batch(calls)
    };
    let mut m = moved(n);
    for _ in 0..4 {
        let len = build(n, m).encoded_size();
        if len == target {
            break;
        }
        m = (m + target).saturating_sub(len);
    }
    build(n, m)
}

/// Unchecked extrinsic type as expected by this runtime.
pub type UncheckedExtrinsic = pallet_revive::evm::runtime::UncheckedExtrinsic<
    Address,
    Signature,
    EthExtraImpl,
    MAX_CALL_SIZE,
>;

/// The payload being signed in transactions.
pub type SignedPayload = generic::SignedPayload<RuntimeCall, TxExtension>;

/// Executive: handles dispatch to the various modules.
///
/// Runtime 120 launches from fresh genesis, so legacy migrations are removed.
/// Future in-place upgrades add migrations normally; storage versions remain.
///
/// QUI-2790 E3: each extrinsic is charged at its encoded length or what its
/// decode allocates, whichever is larger (`DecodedLength`, the SDK fork's
/// opt-in). `CheckWeight` sums that length per block and the length fee is
/// charged on it, so the block length bounds what a block's extrinsics take
/// when decoded, not only their bytes: a per-call decode limit cannot, because
/// the allocator reuses a freed block only for the same size class
/// (claude_reviewer F48). The `()` is the deprecated `OnRuntimeUpgrade`
/// argument, which must be written out to reach the length parameter.
pub type Executive = frame_executive::Executive<
    Runtime,
    Block,
    frame_system::ChainContext<Runtime>,
    Runtime,
    AllPalletsWithSystem,
    (),
    frame_executive::DecodedLength,
>;

/// What decoding `call` allocates, as codec counts it: a call's share of the
/// length the executive charges its extrinsic (`DecodedLength`), for the fee
/// queries that are given a call rather than an extrinsic. The extrinsic's
/// preamble (address, signature, extensions) counts 0 B for Quip (measured,
/// claude_reviewer, E3): a signed expanding extrinsic is charged exactly its
/// call's count, so a call-only quote loses nothing.
pub fn call_decoded_len(call: &RuntimeCall) -> usize {
    use codec::{Decode, Encode};
    let encoded = call.encode();
    let mut input = &encoded[..];
    let mut counted = codec::MemTrackingInput::new(&mut input, usize::MAX);
    match RuntimeCall::decode(&mut counted) {
        Ok(_) => counted.used_mem(),
        Err(_) => 0,
    }
}

#[cfg(test)]
mod mempool_vm_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use codec::Encode;
    use quip_transaction_crypto::{account_id_from_public, HybridPair, HybridTxSignature};
    use sp_core::Pair as _;
    use sp_runtime::{traits::Checkable, transaction_validity::InvalidTransaction, BuildStorage};

    mod signed_accounts;

    fn signed_test_extrinsic(
        sender: &HybridPair,
        address: Address,
        call: RuntimeCall,
        nonce: u32,
    ) -> UncheckedExtrinsic {
        let tx_ext = native_tx_extension(generic::Era::Immortal, nonce, 0);

        let payload = SignedPayload::new(call.clone(), tx_ext.clone()).unwrap();
        let signature = payload.using_encoded(|encoded| HybridTxSignature::sign(sender, encoded));

        generic::UncheckedExtrinsic::new_signed(call, address, signature, tx_ext).into()
    }

    /// The smallest real signed payload is longer than the 64 bytes `quip-signer` refuses as a
    /// payload (Hacken WP2 F-2026-20525, decision 5 part 1). `remark` with no data is a 3-byte
    /// call and gives an 80-byte payload; every call is at least 2 bytes (pallet and call index),
    /// so the minimum is 79 bytes (decision 5) and no payload can be 64 bytes or shorter.
    #[test]
    fn the_smallest_signed_payload_is_above_the_signers_refusal_bound() {
        let mut ext =
            sp_io::TestExternalities::new(RuntimeGenesisConfig::default().build_storage().unwrap());
        ext.execute_with(|| {
            let call: RuntimeCall = SystemCall::remark { remark: vec![] }.into();
            let tx_ext = native_tx_extension(generic::Era::Immortal, 0, 0);
            let payload = SignedPayload::new(call.clone(), tx_ext).unwrap();
            let payload_len = payload.encode().len();
            let call_len = call.encode().len();
            assert_eq!(call_len, 3);
            assert_eq!(payload_len, 80);
            assert!(
                payload_len - call_len + 2 > 64,
                "a 2-byte call would reach the bound"
            );
        });
    }

    /// The length fee is 0.1 µQUIP (10^5 planck) per byte (Hacken WP2 F-2026-20527).
    #[test]
    fn byte_fee_is_a_tenth_of_a_micro_quip() {
        assert_eq!(configs::TransactionByteFee::get(), MICRO_UNIT / 10);
        assert_eq!(configs::TransactionByteFee::get(), 100_000);
        assert_eq!(
            pallet_transaction_payment::Pallet::<Runtime>::length_to_fee(1_000),
            1_000 * 100_000
        );
    }

    /// Block length is the binding resource for hybrid transactions: pin the signed transfer
    /// size, how many fit the Normal length allowance, and the H4 envelope share (Hacken WP2
    /// F-2026-20527; documented at `RuntimeBlockLength`).
    #[test]
    fn length_limits_with_hybrid_signatures_are_pinned() {
        let fixture: serde_json::Value =
            serde_json::from_str(include_str!("../tests/fixtures/hybrid-signing.json")).unwrap();
        let signed_hex = fixture["signedExtrinsicHex"].as_str().unwrap();
        let signed_len = (signed_hex.len() - 2) / 2;
        let normal = *configs::RuntimeBlockLength::get()
            .max
            .get(frame_support::dispatch::DispatchClass::Normal);
        assert_eq!(signed_len, 1_722);
        assert_eq!(normal, configs::NORMAL_BLOCK_LENGTH);
        assert_eq!(normal, 3_670_016);
        assert_eq!(normal as usize / signed_len, 2_131);
        assert_eq!(
            quip_transaction_crypto_core::HYBRID_PUBLIC_LEN
                + quip_transaction_crypto_core::HYBRID_SIGNATURE_LEN,
            1_660
        );
    }

    /// The `sp_maybe_compressed_blob` zstd magic (its private `ZSTD_PREFIX`),
    /// which a shipped runtime Wasm starts with.
    const COMPRESSED_WASM_PREFIX: [u8; 8] = [82, 188, 83, 118, 70, 219, 142, 5];

    /// This runtime's Wasm as it ships: compact and compressed (A11). Tests
    /// that measure it against a block limit need that blob. A plain debug
    /// `cargo test` embeds the uncompressed debug Wasm instead (~8.9 MB, over
    /// every block length), so build the Wasm in release as CI's `cargo-test`
    /// does: `WASM_BUILD_TYPE=release cargo test`.
    #[cfg(not(feature = "runtime-benchmarks"))]
    fn shipped_wasm() -> &'static [u8] {
        ensure_shipped(WASM_BINARY.expect("tests build the Wasm runtime"))
    }

    fn ensure_shipped(wasm: &[u8]) -> &[u8] {
        assert!(
            wasm.starts_with(&COMPRESSED_WASM_PREFIX),
            "WASM_BINARY is not the compressed release Wasm ({} B): run with \
             WASM_BUILD_TYPE=release",
            wasm.len()
        );
        wasm
    }

    /// The guard names its cause on an uncompressed (debug) blob.
    #[test]
    #[should_panic(expected = "run with WASM_BUILD_TYPE=release")]
    fn an_uncompressed_wasm_is_refused_with_its_cause() {
        ensure_shipped(b"\0asm\x01\0\0\0");
    }

    /// W3-003: fee estimation and pool validation of a deeply nested
    /// `dispatch_as_root` must return promptly. Each level reads its inner
    /// call's dispatch info; read twice per level, 60 levels cost 2^60
    /// evaluations of the leaf's weight, and `query_info` and
    /// `validate_transaction` never return. Both run before dispatch, so the
    /// Foundation-origin check and the root-call depth limit do not help.
    #[test]
    fn deeply_nested_dispatch_as_root_is_estimated_and_validated_promptly() {
        use sp_runtime::transaction_validity::TransactionSource;
        use std::{
            sync::mpsc::{self, RecvTimeoutError},
            time::Duration,
        };
        let (sender_tx, receiver) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            let mut ext = sp_io::TestExternalities::new(
                RuntimeGenesisConfig::default().build_storage().unwrap(),
            );
            ext.execute_with(|| {
                System::set_block_number(1);
                let sender = HybridPair::from_string("//Alice", None).unwrap();
                let account_id = account_id_from_public(&sender.public());
                let nested = (0..60).fold(
                    RuntimeCall::System(SystemCall::remark { remark: vec![] }),
                    |call, _| {
                        pallet_validator_admission::Call::<Runtime>::dispatch_as_root {
                            call: Box::new(call),
                        }
                        .into()
                    },
                );
                let xt = signed_test_extrinsic(&sender, account_id.into(), nested, 0);
                let len = xt.encode().len() as u32;
                let _ = TransactionPayment::query_info(xt.clone(), len);
                let _ = Executive::validate_transaction(
                    TransactionSource::External,
                    xt,
                    System::block_hash(0),
                );
            });
            sender_tx.send(()).unwrap();
        });
        match receiver.recv_timeout(Duration::from_secs(10)) {
            Ok(()) => worker.join().expect("the worker finished"),
            Err(RecvTimeoutError::Timeout) => panic!(
                "query_info / validate_transaction of a 60-deep dispatch_as_root did not \
                 return within 10 s"
            ),
            Err(RecvTimeoutError::Disconnected) => match worker.join() {
                Err(payload) => std::panic::resume_unwind(payload),
                Ok(()) => panic!("the worker dropped its sender without finishing"),
            },
        }
    }

    #[test]
    fn hybrid_signed_extrinsic_checks_successfully() {
        let mut ext =
            sp_io::TestExternalities::new(RuntimeGenesisConfig::default().build_storage().unwrap());

        ext.execute_with(|| {
            System::set_block_number(1);

            let sender = HybridPair::from_string("//Alice", None).unwrap();
            let account_id = account_id_from_public(&sender.public());
            let xt = signed_test_extrinsic(
                &sender,
                account_id.clone().into(),
                SystemCall::remark { remark: vec![] }.into(),
                0,
            );

            let lookup = frame_system::ChainContext::<Runtime>::default();
            let checked =
                <UncheckedExtrinsic as Checkable<frame_system::ChainContext<Runtime>>>::check(
                    xt, &lookup,
                );

            assert!(checked.is_ok());
        });
    }

    // QUI-2548 (owner decision of 2026-11-25): `BlockLength` is Normal 3.5 MiB,
    // Operational 3.75 MiB, Mandatory 5 MiB, enforced by `CheckWeight` when a
    // transaction is validated.
    mod block_length {
        use super::*;
        use frame_support::dispatch::{DispatchClass, GetDispatchInfo};
        use sp_runtime::transaction_validity::{TransactionSource, TransactionValidity};

        fn ext_with_funded(who: &AccountId) -> sp_io::TestExternalities {
            let mut ext = sp_io::TestExternalities::new(
                RuntimeGenesisConfig::default().build_storage().unwrap(),
            );
            ext.execute_with(|| {
                System::set_block_number(1);
                let _ =
                    <Balances as frame_support::traits::Currency<AccountId>>::make_free_balance_be(
                        who,
                        1_000_000_000 * UNIT,
                    );
            });
            ext
        }

        fn validate(xt: UncheckedExtrinsic) -> TransactionValidity {
            Executive::validate_transaction(TransactionSource::External, xt, System::block_hash(0))
        }

        /// The largest payload whose extrinsic the executive charges (`DecodedLength`)
        /// at most `len`. For a payload nested in another call that is about half
        /// what its encoding would allow: since stable2612 the nested call keeps a
        /// copy of its encoding, which the decode counts too.
        fn payload_for_charged(make: &dyn Fn(usize) -> UncheckedExtrinsic, len: usize) -> usize {
            let charged = |p: usize| Executive::charged_len(&make(p));
            let (mut lo, mut hi) = (0usize, len);
            assert!(charged(lo) <= len && charged(hi) > len);
            while hi - lo > 1 {
                let mid = lo + (hi - lo) / 2;
                if charged(mid) <= len {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            lo
        }

        #[test]
        fn block_length_limits_are_the_qui_2548_decision() {
            let lengths = configs::RuntimeBlockLength::get();
            assert_eq!(*lengths.max.get(DispatchClass::Normal), 3_670_016);
            assert_eq!(*lengths.max.get(DispatchClass::Operational), 3_932_160);
            assert_eq!(*lengths.max.get(DispatchClass::Mandatory), 5_242_880);
        }

        /// Each class admits an extrinsic whose charged length fills its limit and
        /// refuses one payload byte more with `ExhaustsResources`: a signed
        /// `set_code` and a `Foundation::propose` wrapping a remark (both
        /// Operational, and both included even when they fail at dispatch), and a
        /// plain remark (Normal). `CheckWeight` counts the whole block against the
        /// limit: the empty header and digest that `frame_system::initialize`
        /// books (`BlockSize`), plus every extrinsic at its charged length
        /// (`DecodedLength`). A plain call is charged its encoding, exactly; the
        /// wrapped remark about twice its payload (stable2612: the nested call's
        /// kept copy counts), so a payload byte adds two charged bytes and the
        /// largest admitted may leave one byte of the limit unused.
        #[test]
        fn extrinsics_over_their_class_block_length_are_refused_at_validation() {
            let sender = HybridPair::from_string("//Alice", None).unwrap();
            let who = account_id_from_public(&sender.public());
            let sign =
                |call: RuntimeCall| signed_test_extrinsic(&sender, who.clone().into(), call, 0);
            let remark = |p: usize| -> RuntimeCall {
                SystemCall::remark {
                    remark: vec![0u8; p],
                }
                .into()
            };
            let set_code = |p: usize| sign(SystemCall::set_code { code: vec![0u8; p] }.into());
            let propose = |p: usize| {
                sign(
                    pallet_collective::Call::<Runtime, pallet_collective::Instance1>::propose {
                        threshold: 2,
                        proposal: Box::new(remark(p).into()),
                        // What a submitter would pass; `u32::MAX` would inflate
                        // `propose`'s weight past the Operational limit.
                        length_bound: remark(p).encoded_size() as u32,
                    }
                    .into(),
                )
            };
            let normal = |p: usize| sign(remark(p));
            let cases: [(
                &str,
                &dyn Fn(usize) -> UncheckedExtrinsic,
                DispatchClass,
                u32,
            ); 3] = [
                (
                    "signed set_code",
                    &set_code,
                    DispatchClass::Operational,
                    configs::OPERATIONAL_BLOCK_LENGTH,
                ),
                (
                    "Foundation::propose(remark)",
                    &propose,
                    DispatchClass::Operational,
                    configs::OPERATIONAL_BLOCK_LENGTH,
                ),
                (
                    "remark",
                    &normal,
                    DispatchClass::Normal,
                    configs::NORMAL_BLOCK_LENGTH,
                ),
            ];
            for (label, make, class, cap) in cases {
                ext_with_funded(&who).execute_with(|| {
                    // `validate_transaction` initializes the next block with an
                    // empty digest.
                    let header = <Header as sp_runtime::traits::Header>::new(
                        System::block_number() + 1,
                        Default::default(),
                        Default::default(),
                        System::block_hash(0),
                        Default::default(),
                    );
                    let overhead =
                        header.encoded_size() + sp_runtime::Digest::default().encoded_size();
                    let fits = payload_for_charged(make, cap as usize - overhead);
                    assert!(
                        Executive::charged_len(&make(fits)) + 1 >= cap as usize - overhead,
                        "{label}: the largest admitted fills the limit to within a byte"
                    );
                    assert_eq!(
                        make(fits).0.function.get_dispatch_info().class,
                        class,
                        "{label}"
                    );
                    assert!(
                        validate(make(fits)).is_ok(),
                        "{label}: {} B + the {overhead}-B header fills the {cap}-B limit and is \
                         admitted: {:?}",
                        cap as usize - overhead,
                        validate(make(fits))
                    );
                    assert_eq!(
                        validate(make(fits + 1)),
                        Err(InvalidTransaction::ExhaustsResources.into()),
                        "{label}: one byte more is refused"
                    );
                });
            }
        }

        /// The runtime upgrade path still fits. An upgrade is a 2/3 Foundation
        /// motion (`FoundationOrigin` is a collective origin; a member's own
        /// signed `dispatch_as_root` is `BadOrigin`), so the extrinsic that
        /// carries the code is a member's `Foundation::propose` of
        /// `dispatch_as_root(set_code)` with this runtime's real Wasm: it is
        /// Operational and admitted at validation.
        // The runtime-benchmarks Wasm exceeds the Operational length; this tests the shipped blob.
        #[cfg(not(feature = "runtime-benchmarks"))]
        #[test]
        fn the_foundation_upgrade_proposal_fits_the_operational_block_length() {
            let wasm = shipped_wasm();
            let sender = HybridPair::from_string("//Alice", None).unwrap();
            let who = account_id_from_public(&sender.public());
            ext_with_funded(&who).execute_with(|| {
                let mut members: Vec<AccountId> =
                    (1u8..=5).map(|i| AccountId::new([i; 32])).collect();
                members.push(who.clone());
                members.sort();
                FoundationMembership::reset_members(RuntimeOrigin::root(), members).unwrap();
                let proposal: RuntimeCall =
                    pallet_validator_admission::Call::<Runtime>::dispatch_as_root {
                        call: Box::new(SystemCall::set_code { code: wasm.to_vec() }.into()),
                    }
                    .into();
                let xt = signed_test_extrinsic(
                    &sender,
                    who.clone().into(),
                    pallet_collective::Call::<Runtime, pallet_collective::Instance1>::propose {
                        threshold: 4,
                        length_bound: proposal.encoded_size() as u32,
                        proposal: Box::new(proposal.clone().into()),
                    }
                    .into(),
                    0,
                );
                let len = xt.encode().len();
                let spare = (configs::OPERATIONAL_BLOCK_LENGTH as usize)
                    .checked_sub(len)
                    .unwrap_or_else(|| {
                        panic!(
                            "runtime upgrade extrinsic {len} B is over the Operational limit {} B",
                            configs::OPERATIONAL_BLOCK_LENGTH
                        )
                    });
                println!(
                    "runtime upgrade extrinsic: {len} B (Wasm {} B); Operational limit {} B, {spare} B spare",
                    wasm.len(),
                    configs::OPERATIONAL_BLOCK_LENGTH,
                );
                assert!(wasm.len() > 1024 * 1024, "the real runtime Wasm");
                assert_eq!(xt.0.function.get_dispatch_info().class, DispatchClass::Operational);
                assert!(validate(xt.clone()).is_ok(), "{:?}", validate(xt));
                // The dispatch itself succeeds -- the motion is recorded. Both a
                // member-signed `dispatch_as_root` and this `propose` validate as
                // Operational; only the inner result tells them apart (the
                // former is `BadOrigin`).
                System::reset_events();
                frame_support::assert_ok!(Executive::apply_extrinsic(xt).unwrap());
                let hash = pallet_collective::Pallet::<Runtime, pallet_collective::Instance1>::proposal_hash(
                    &proposal, 4,
                );
                assert!(
                    pallet_collective::Proposals::<Runtime, pallet_collective::Instance1>::get()
                        .contains(&hash)
                );
            });
        }
    }

    /// W3-009 (B6): the submitter-set bound never binds before the block's
    /// weight does -- the bound times the cheapest accepted `submit_proof`
    /// (`MinNodes` nodes, one edge, one solution) covers the Normal class.
    #[test]
    fn the_proof_submitter_bound_covers_a_normal_block_of_the_cheapest_proofs() {
        use pallet_quantum_pow::WeightInfo as _;
        let cheapest = <Runtime as pallet_quantum_pow::Config>::WeightInfo::submit_proof(
            configs::QuantumPowMinNodes::get(),
            1,
            1,
        );
        let normal = configs::RuntimeBlockWeights::get()
            .get(frame_support::dispatch::DispatchClass::Normal)
            .max_total
            .expect("a Normal limit");
        let bound = u64::from(configs::QuantumPowMaxProofSubmittersPerBlock::get());
        assert!(
            bound * cheapest.ref_time() >= normal.ref_time(),
            "{bound} x {} < {}",
            cheapest.ref_time(),
            normal.ref_time()
        );
        assert!(bound >= u64::from(configs::QuantumPowMaxProofsPerBlock::get()));
    }

    // W3-005 (B2, B2d): the length fee is a tenth of a `MICRO_UNIT` per encoded byte.
    mod byte_fee {
        use super::*;
        use frame_support::dispatch::GetDispatchInfo;
        #[cfg(not(feature = "runtime-benchmarks"))]
        use frame_support::traits::Currency as _;
        #[cfg(not(feature = "runtime-benchmarks"))]
        use sp_runtime::traits::{Dispatchable as _, Hash as _};
        #[cfg(not(feature = "runtime-benchmarks"))]
        use sp_runtime::transaction_validity::{
            InvalidTransaction, TransactionSource, TransactionValidity,
        };

        fn ext() -> sp_io::TestExternalities {
            let mut ext = sp_io::TestExternalities::new(
                RuntimeGenesisConfig::default().build_storage().unwrap(),
            );
            ext.execute_with(|| System::set_block_number(1));
            ext
        }

        #[cfg(not(feature = "runtime-benchmarks"))]
        fn validate(xt: UncheckedExtrinsic) -> TransactionValidity {
            Executive::validate_transaction(TransactionSource::External, xt, System::block_hash(0))
        }

        fn len_fee(xt: &UncheckedExtrinsic) -> Balance {
            let len = xt.encode().len() as u32;
            TransactionPayment::compute_fee_details(len, &xt.0.get_dispatch_info(), 0)
                .inclusion_fee
                .expect("signed")
                .len_fee
        }

        /// The rate is pinned once, as the guard against a return to one planck
        /// per byte; everything else follows `TransactionByteFee`, so a rate
        /// change edits only the constant and the pin. Two signed remarks
        /// whose payloads differ by N bytes have encoded lengths that differ by
        /// N, and length fees that differ by exactly N x the rate; each length
        /// fee is its whole length (signature included) x the rate. The same
        /// call charged at two lengths differs in total fee by exactly N x the
        /// rate plus the fee of N more bytes of decode weight: since
        /// stable2612 (#14359) the base weight books the runtime's
        /// `decode_extrinsic(len)` (a remark's weight also grows with its
        /// payload, so two different remarks' totals do not).
        #[test]
        fn the_length_fee_is_a_tenth_of_a_micro_unit_per_byte() {
            assert_eq!(configs::TransactionByteFee::get(), MICRO_UNIT / 10);
            let rate = configs::TransactionByteFee::get();
            let sender = HybridPair::from_string("//Alice", None).unwrap();
            let who = account_id_from_public(&sender.public());
            ext().execute_with(|| {
                const N: usize = 777;
                let remark = |bytes: usize| {
                    signed_test_extrinsic(
                        &sender,
                        who.clone().into(),
                        SystemCall::remark {
                            remark: vec![7; bytes],
                        }
                        .into(),
                        0,
                    )
                };
                let (short, long) = (remark(1_000), remark(1_000 + N));
                let (short_len, long_len) = (short.encode().len(), long.encode().len());
                assert_eq!(long_len - short_len, N);
                assert_eq!(len_fee(&short), short_len as Balance * rate);
                assert_eq!(len_fee(&long), long_len as Balance * rate);
                assert_eq!(len_fee(&long) - len_fee(&short), N as Balance * rate);
                let info = short.0.get_dispatch_info();
                let at = |len: usize| TransactionPayment::compute_fee(len as u32, &info, 0);
                // The decode weight is part of the base weight, so its fee is in the base fee,
                // which the multiplier does not scale (pallet-transaction-payment
                // `compute_fee_raw`): the same delta at 1x and 2x.
                let decode_fee = {
                    use frame_support::weights::WeightToFee as _;
                    use frame_system::ExtensionsWeightInfo as _;
                    let fee = |len: usize| {
                        <Runtime as pallet_transaction_payment::Config>::WeightToFee::weight_to_fee(
                            &<Runtime as frame_system::Config>::ExtensionsWeightInfo::decode_extrinsic(
                                len as u32,
                            ),
                        )
                    };
                    fee(short_len + N) - fee(short_len)
                };
                assert!(decode_fee > 0, "the decode weight grows with length");
                use sp_runtime::FixedPointNumber as _;
                for multiplier in [1u128, 2] {
                    pallet_transaction_payment::NextFeeMultiplier::<Runtime>::put(
                        sp_runtime::FixedU128::saturating_from_integer(multiplier),
                    );
                    assert!(
                        (at(short_len + N) - at(short_len)).abs_diff(N as Balance * rate + decode_fee)
                            <= 1,
                        "at {multiplier}x: {} for {N} more bytes: {} of length fee and {decode_fee} of \
                         decode weight",
                        at(short_len + N) - at(short_len),
                        N as Balance * rate
                    );
                }
            });
        }

        /// Six Foundation members, `who` first, set the way governance sets
        /// them (membership reset, propagated to the collective).
        #[cfg(not(feature = "runtime-benchmarks"))]
        fn seat_foundation(who: &AccountId) {
            let mut members: Vec<AccountId> = (1u8..=5).map(|i| AccountId::new([i; 32])).collect();
            members.push(who.clone());
            members.sort();
            assert_ok!(FoundationMembership::reset_members(
                RuntimeOrigin::root(),
                members
            ));
            assert!(
                pallet_collective::Members::<Runtime, pallet_collective::Instance1>::get()
                    .contains(who)
            );
        }

        #[cfg(not(feature = "runtime-benchmarks"))]
        fn upgrade_motion(inner: RuntimeCall) -> (RuntimeCall, RuntimeCall) {
            let proposal: RuntimeCall =
                pallet_validator_admission::Call::<Runtime>::dispatch_as_root {
                    call: Box::new(inner),
                }
                .into();
            let propose =
                pallet_collective::Call::<Runtime, pallet_collective::Instance1>::propose {
                    threshold: 4,
                    proposal: Box::new(proposal.clone().into()),
                    length_bound: proposal.encoded_size() as u32,
                }
                .into();
            (proposal, propose)
        }

        /// The Foundation's runtime upgrade is a 2/3 motion (`FoundationOrigin`
        /// is a collective origin: a member's own signed `dispatch_as_root` is
        /// `BadOrigin`). The member proposing `dispatch_as_root(set_code)` with
        /// this runtime's real Wasm carries the code and pays for its charged
        /// length, about twice the code since stable2612 (the nested proposal
        /// keeps a copy of its encoding), so about twice the fee it paid before;
        /// upgrades take the two-step route instead (owner decision 2026-12-26). The fee is withdrawn
        /// keeping the account alive (`Preservation::Preserve`), so the
        /// proposer needs fee + ED: with one planck less validation refuses
        /// it (`Payment`); with fee + ED it validates and applies, and the
        /// motion is recorded -- the dispatch itself succeeds.
        // The runtime-benchmarks Wasm exceeds the Operational length; this tests the shipped blob.
        #[cfg(not(feature = "runtime-benchmarks"))]
        #[test]
        fn the_foundation_upgrade_proposal_is_payable_from_a_funded_account() {
            let wasm = shipped_wasm();
            let sender = HybridPair::from_string("//Alice", None).unwrap();
            let who = account_id_from_public(&sender.public());
            let rate = configs::TransactionByteFee::get();
            for short in [true, false] {
                ext().execute_with(|| {
                    seat_foundation(&who);
                    let (proposal, propose) = upgrade_motion(
                        SystemCall::set_code {
                            code: wasm.to_vec(),
                        }
                        .into(),
                    );
                    let xt = signed_test_extrinsic(&sender, who.clone().into(), propose, 0);
                    let len = xt.encode().len() as Balance;
                    // Charged at what its decode counts (`DecodedLength`): since
                    // stable2612 the nested proposal's kept copy counts the code
                    // a second time.
                    let charged = Executive::charged_len(&xt) as Balance;
                    assert!(charged > 2 * wasm.len() as Balance, "charged {charged}");
                    let fee = TransactionPayment::query_info(xt.clone(), charged as u32).partial_fee;
                    assert_eq!(len_fee(&xt), len * rate);
                    assert!(fee > charged * rate, "fee {fee}");
                    let funds = fee + EXISTENTIAL_DEPOSIT - Balance::from(short);
                    Balances::make_free_balance_be(&who, funds);
                    if short {
                        assert_eq!(validate(xt), Err(InvalidTransaction::Payment.into()));
                        return;
                    }
                    assert!(validate(xt.clone()).is_ok(), "{:?}", validate(xt));
                    System::reset_events();
                    assert_ok!(Executive::apply_extrinsic(xt).unwrap());
                    let hash = pallet_collective::Pallet::<Runtime, pallet_collective::Instance1>::proposal_hash(
                    &proposal, 4,
                );
                    assert!(
                        pallet_collective::Proposals::<Runtime, pallet_collective::Instance1>::get(
                        )
                        .contains(&hash)
                    );
                    assert!(System::events().iter().any(|record| matches!(
                        record.event,
                        RuntimeEvent::Foundation(pallet_collective::Event::Proposed {
                            proposal_hash, ..
                        }) if proposal_hash == hash
                    )));
                    assert!(!System::events().iter().any(|record| matches!(
                        record.event,
                        RuntimeEvent::System(frame_system::Event::ExtrinsicFailed { .. })
                    )));
                    let paid = funds - Balances::free_balance(&who);
                    assert!(paid > len * rate && paid <= fee, "paid {paid}");
                    assert!(Balances::free_balance(&who) >= EXISTENTIAL_DEPOSIT);
                });
            }
        }

        /// The cheap upgrade route: a 2/3 motion `dispatch_as_root(
        /// authorize_upgrade(hash))` (small extrinsics) authorizes the code,
        /// and the code itself then goes in as an unsigned
        /// `apply_authorized_upgrade`, which validates and pays no fee.
        // The runtime-benchmarks Wasm exceeds the Operational length; this tests the shipped blob.
        #[cfg(not(feature = "runtime-benchmarks"))]
        #[test]
        fn an_authorized_upgrade_is_applied_unsigned_and_fee_free() {
            let wasm = shipped_wasm();
            let sender = HybridPair::from_string("//Alice", None).unwrap();
            let who = account_id_from_public(&sender.public());
            ext().execute_with(|| {
                seat_foundation(&who);
                let code_hash = <Runtime as frame_system::Config>::Hashing::hash(wasm);
                let (proposal, propose) =
                    upgrade_motion(SystemCall::authorize_upgrade { code_hash }.into());
                assert_ok!(propose.dispatch(RuntimeOrigin::signed(who.clone())));
                let hash = pallet_collective::Pallet::<Runtime, pallet_collective::Instance1>::proposal_hash(
                    &proposal, 4,
                );
                // Four ayes of six (the proposer's own aye is not implied).
                for voter in [who.clone()]
                    .into_iter()
                    .chain((1u8..=3).map(|i| AccountId::new([i; 32])))
                {
                    assert_ok!(Foundation::vote(
                        RuntimeOrigin::signed(voter),
                        hash,
                        0,
                        true
                    ));
                }
                System::reset_events();
                assert_ok!(Foundation::close(
                    RuntimeOrigin::signed(who.clone()),
                    hash,
                    0,
                    proposal.get_dispatch_info().call_weight,
                    proposal.encoded_size() as u32
                ));
                assert!(System::events().iter().any(|record| matches!(
                    record.event,
                    RuntimeEvent::Foundation(pallet_collective::Event::Executed {
                        result: Ok(()),
                        ..
                    })
                )));
                assert!(System::events().iter().any(|record| matches!(
                    record.event,
                    RuntimeEvent::System(frame_system::Event::UpgradeAuthorized {
                        code_hash: authorized, ..
                    }) if authorized == code_hash
                )));
                let bare = |code: Vec<u8>| -> UncheckedExtrinsic {
                    generic::UncheckedExtrinsic::new_bare(
                        SystemCall::apply_authorized_upgrade { code }.into(),
                    )
                    .into()
                };
                // Only the authorized code validates: one byte more is
                // `Invalid(Call)` (System's `ValidateUnsigned` checks the hash).
                let mut altered = wasm.to_vec();
                altered.push(0);
                assert_eq!(
                    validate(bare(altered)),
                    Err(InvalidTransaction::Call.into())
                );
                let apply = bare(wasm.to_vec());
                assert!(validate(apply.clone()).is_ok(), "{:?}", validate(apply));
                // Fee-free because it is unsigned: no bare extrinsic is charged,
                // so this zero holds for any bare extrinsic and is not a check of
                // `Pays::No`. `apply_authorized_upgrade` sets `Pays::No` only after
                // dispatch (on success, or on a version rejection), and this
                // test does not apply it (see below).
                let len = apply.encode().len() as u32;
                assert_eq!(TransactionPayment::query_info(apply, len).partial_fee, 0);
                // Not applied: these test externalities lack
                // `ReadRuntimeVersionExt`. With it, applying this Wasm returns
                // `Ok(Ok(()))` but emits `RejectedInvalidAuthorizedUpgrade {
                // SpecVersionNeedsToIncrease }` -- it carries the running
                // spec_version -- and changes no code. A future apply leg must
                // assert `CodeUpdated` and no `RejectedInvalidAuthorizedUpgrade`,
                // with a spec-bumped blob or `authorize_upgrade_without_checks`.
            });
        }
    }

    // QUI-2790 E3: the executive charges `max(encoded, decoded)`
    // (`DecodedLength`), and the fee queries quote that length. Native sizes
    // differ from Wasm's (a `RuntimeCall` is 384 B here, 224 B in Wasm), so
    // these assert relations, not figures (mythos F53); census m measures in
    // Wasm.
    mod charged_length {
        use super::*;
        use pallet_transaction_payment_rpc_runtime_api::{
            runtime_decl_for_transaction_payment_api::TransactionPaymentApi,
            runtime_decl_for_transaction_payment_call_api::TransactionPaymentCallApi,
        };

        fn batch_of_remarks(n: usize) -> RuntimeCall {
            pallet_utility::Call::<Runtime>::batch {
                calls: vec![frame_system::Call::<Runtime>::remark { remark: vec![] }.into(); n],
            }
            .into()
        }

        #[test]
        fn an_expanding_extrinsic_is_charged_and_quoted_at_its_decoded_size() {
            let sender = HybridPair::from_string("//Alice", None).unwrap();
            let who = account_id_from_public(&sender.public());
            // 2,000 empty remarks: 3 B each encoded, a whole `RuntimeCall` each
            // decoded.
            let call = batch_of_remarks(2_000);
            let mut ext = sp_io::TestExternalities::new(
                RuntimeGenesisConfig::default().build_storage().unwrap(),
            );
            ext.execute_with(|| {
                let xt = signed_test_extrinsic(&sender, who.clone().into(), call.clone(), 0);
                let transfer = signed_test_extrinsic(
                    &sender,
                    who.into(),
                    pallet_balances::Call::<Runtime>::transfer_keep_alive {
                        dest: AccountId::new([7; 32]).into(),
                        value: UNIT,
                    }
                    .into(),
                    0,
                );
                let encoded = xt.encode().len() as u32;
                let charged = Executive::charged_len(&xt) as u32;
                assert!(charged > encoded, "{charged} for {encoded} B encoded");
                assert!(
                    charged >= 2_000 * core::mem::size_of::<RuntimeCall>() as u32,
                    "the batch counts a RuntimeCall per remark"
                );
                // The RPC passes the encoded length; the runtime quotes the
                // charged one, which is what apply charges.
                let quoted =
                    <Runtime as TransactionPaymentApi<Block, Balance>>::query_info(xt.clone(), encoded);
                assert_eq!(
                    quoted.partial_fee,
                    TransactionPayment::query_info(xt.clone(), charged).partial_fee
                );
                assert!(
                    quoted.partial_fee > TransactionPayment::query_info(xt.clone(), encoded).partial_fee
                );
                let details = <Runtime as TransactionPaymentApi<Block, Balance>>::query_fee_details(
                    xt.clone(),
                    encoded,
                );
                assert_eq!(
                    details.inclusion_fee.expect("signed").len_fee,
                    TransactionPayment::length_to_fee(charged)
                );
                // The preamble counts nothing: the charge is the call's count.
                let decoded = call_decoded_len(&call) as u32;
                assert_eq!(charged, decoded.max(encoded));
                // A call quote counts the call's decode the same way.
                assert!(decoded >= 2_000 * core::mem::size_of::<RuntimeCall>() as u32);
                assert_eq!(
                    <Runtime as TransactionPaymentCallApi<Block, Balance, RuntimeCall>>::query_call_info(
                        call.clone(),
                        encoded
                    )
                    .partial_fee,
                    TransactionPayment::query_call_info(call, encoded.max(decoded)).partial_fee
                );
                // A transfer does not expand: it is charged its encoded length.
                assert_eq!(Executive::charged_len(&transfer), transfer.encode().len());
            });
        }

        /// stable2612 (#14309) counts the bytes a nested `CachedCall` keeps; the extrinsic's own
        /// call is a plain `RuntimeCall` here (the `UncheckedExtrinsic<CachedCall<_>>` opt-in is
        /// off), so a call without nested calls is counted once, not with a kept copy. Set-storage
        /// items expand on decode (2 B encoded, a `(Vec<u8>, Vec<u8>)` decoded) without nesting
        /// a call.
        #[test]
        fn a_call_without_nested_calls_is_counted_once() {
            let sender = HybridPair::from_string("//Alice", None).unwrap();
            let who = account_id_from_public(&sender.public());
            let items = 4_000;
            let call: RuntimeCall = frame_system::Call::<Runtime>::set_storage {
                items: vec![(vec![], vec![]); items],
            }
            .into();
            let item = core::mem::size_of::<(Vec<u8>, Vec<u8>)>();
            let mut ext = sp_io::TestExternalities::new(
                RuntimeGenesisConfig::default().build_storage().unwrap(),
            );
            ext.execute_with(|| {
                let xt = signed_test_extrinsic(&sender, who.into(), call.clone(), 0);
                let encoded = xt.encode().len();
                let decoded = call_decoded_len(&call);
                assert!(decoded >= items * item, "{decoded} for {items} items");
                assert!(decoded < 2 * items * item, "counted twice: {decoded}");
                assert!(decoded > encoded);
                assert_eq!(Executive::charged_len(&xt), decoded);
            });
        }
    }

    // A10b (QUI-2548 follow-up): the `eth_transact` payload cap.
    mod eth_transact_cap {
        use super::*;
        #[cfg(not(feature = "runtime-benchmarks"))]
        use frame_support::assert_err_ignore_postinfo;
        use pallet_revive::evm::{
            Account as EthAccount, Bytes, TransactionLegacyUnsigned, TransactionUnsigned,
        };
        use sp_core::{H160, U256};
        use sp_runtime::transaction_validity::{TransactionSource, TransactionValidity};

        const CAP: usize = MAX_ETH_TRANSACT_PAYLOAD as usize;

        fn validate(xt: UncheckedExtrinsic) -> TransactionValidity {
            Executive::validate_transaction(TransactionSource::External, xt, System::block_hash(0))
        }

        fn bare(payload: Vec<u8>) -> UncheckedExtrinsic {
            generic::UncheckedExtrinsic::new_bare(
                pallet_revive::Call::<Runtime>::eth_transact { payload }.into(),
            )
            .into()
        }

        /// The signed RLP payload of a legacy transaction from `eth`.
        fn payload(eth: &EthAccount, to: Option<H160>, input: Vec<u8>, gas: U256) -> Vec<u8> {
            use frame_support::traits::Get as _;
            let tx = TransactionLegacyUnsigned {
                chain_id: Some(U256::from(
                    <Runtime as pallet_revive::Config>::ChainId::get(),
                )),
                gas,
                gas_price: pallet_revive::Pallet::<Runtime>::evm_base_fee(),
                input: Bytes(input),
                nonce: U256::zero(),
                to,
                value: U256::zero(),
                ..Default::default()
            };
            eth.sign_transaction(TransactionUnsigned::TransactionLegacyUnsigned(tx))
                .signed_payload()
        }

        /// A signed call to an account with no code whose payload is exactly
        /// `len` bytes: the input is sized from the measured framing, which can
        /// move by a byte with the signature's leading zeros.
        fn call_of_len(eth: &EthAccount, len: usize, gas: U256) -> Vec<u8> {
            let to = Some(H160::repeat_byte(0x11));
            let mut input = len - 512;
            for _ in 0..8 {
                let p = payload(eth, to, vec![0x5a; input], gas);
                if p.len() == len {
                    return p;
                }
                input = input + len - p.len();
            }
            panic!("no input gives a {len}-B payload");
        }

        fn eth_ext(eth: &EthAccount) -> sp_io::TestExternalities {
            let mut ext = revive_ext();
            ext.execute_with(|| funded(&eth.substrate_account()));
            ext
        }

        /// A gas limit the fee checks accept for a payload at the cap.
        fn gas_for_cap(eth: &EthAccount) -> U256 {
            [
                100_000_000u64,
                1_000_000_000,
                10_000_000_000,
                100_000_000_000,
            ]
            .into_iter()
            .map(U256::from)
            .find(|&gas| validate(bare(call_of_len(eth, CAP, gas))).is_ok())
            .expect("some gas limit admits a payload at the cap")
        }

        #[test]
        fn the_cap_is_revives_largest_instantiate_plus_framing() {
            assert_eq!(REVIVE_BLOB_BYTES + REVIVE_CALLDATA_BYTES, 1_179_648);
            assert_eq!(MAX_ETH_TRANSACT_PAYLOAD, 1_245_184);
        }

        /// `cap - 1` and `cap` are admitted; `cap + 1` is refused with
        /// `Custom(ETH_TRANSACT_PAYLOAD_TOO_LARGE)`, and before any decode: a
        /// payload that is not even RLP gets the same refusal at `cap + 1`, and
        /// a decode failure (`Call`) at `cap`.
        #[test]
        fn eth_transact_payload_cap_is_enforced_at_validation() {
            let eth = EthAccount::default();
            eth_ext(&eth).execute_with(|| {
                let gas = gas_for_cap(&eth);
                for len in [CAP - 1, CAP] {
                    let xt = bare(call_of_len(&eth, len, gas));
                    assert!(validate(xt.clone()).is_ok(), "{len} B: {:?}", validate(xt));
                }
                let too_large = InvalidTransaction::Custom(ETH_TRANSACT_PAYLOAD_TOO_LARGE).into();
                assert_eq!(
                    validate(bare(call_of_len(&eth, CAP + 1, gas))),
                    Err(too_large)
                );
                assert_eq!(validate(bare(vec![0xff; CAP + 1])), Err(too_large));
                assert_eq!(
                    validate(bare(vec![0xff; CAP])),
                    Err(InvalidTransaction::Call.into())
                );
            });
        }

        /// QUI-2790 F52 (owner decision: 64 KiB): an Ethereum transaction to
        /// `RUNTIME_PALLETS_ADDR` whose call counts exactly
        /// `ReviveMaxRuntimePalletsCallSize` while it is decoded is valid; one
        /// byte more is `Invalid(Call)`. A remark counts its bytes. The gas limit
        /// is the first that admits the call at the cap, so both sides differ
        /// only in the call.
        #[test]
        fn runtime_pallets_call_is_capped_at_64_kib() {
            let eth = EthAccount::default();
            eth_ext(&eth).execute_with(|| {
                let cap = configs::ReviveMaxRuntimePalletsCallSize::get() as usize;
                assert_eq!(cap, 65_536);
                let to = Some(pallet_revive::RUNTIME_PALLETS_ADDR);
                let remark = |n: usize| -> Vec<u8> {
                    RuntimeCall::System(frame_system::Call::remark {
                        remark: vec![0u8; n],
                    })
                    .encode()
                };
                let gas = [1_000_000u64, 100_000_000, 10_000_000_000, 1_000_000_000_000]
                    .into_iter()
                    .map(U256::from)
                    .find(|&gas| validate(bare(payload(&eth, to, remark(cap), gas))).is_ok())
                    .expect("some gas limit admits a call at the cap");
                assert_eq!(
                    validate(bare(payload(&eth, to, remark(cap + 1), gas))),
                    Err(InvalidTransaction::Call.into())
                );
            });
        }

        /// The input of the largest instantiate revive accepts at dispatch: a
        /// PVM blob header naming exactly `BLOB_BYTES`, then `CALLDATA_BYTES`
        /// of constructor data.
        fn max_instantiate_input() -> Vec<u8> {
            let blob = REVIVE_BLOB_BYTES as usize;
            let mut input = vec![0u8; blob + REVIVE_CALLDATA_BYTES as usize];
            input[..4].copy_from_slice(b"PVM\0");
            input[5..13].copy_from_slice(&(blob as u64).to_le_bytes());
            input
        }

        /// `addresses` entries of `keys` storage keys each.
        fn access_list(addresses: u8, keys: u8) -> pallet_revive::evm::AccessList {
            (0..addresses)
                .map(|a| pallet_revive::evm::AccessListEntry {
                    address: H160::repeat_byte(a + 1),
                    storage_keys: (0..keys)
                        .map(|k| sp_core::H256::repeat_byte(k + 1))
                        .collect(),
                })
                .collect()
        }

        /// The signed RLP payload of an EIP-1559 transaction from `eth`.
        fn payload_1559(
            eth: &EthAccount,
            to: Option<H160>,
            input: Vec<u8>,
            access_list: pallet_revive::evm::AccessList,
            gas: U256,
        ) -> Vec<u8> {
            use frame_support::traits::Get as _;
            let base_fee = pallet_revive::Pallet::<Runtime>::evm_base_fee();
            let tx = pallet_revive::evm::Transaction1559Unsigned {
                chain_id: U256::from(<Runtime as pallet_revive::Config>::ChainId::get()),
                gas,
                gas_price: base_fee,
                max_fee_per_gas: base_fee,
                max_priority_fee_per_gas: U256::zero(),
                input: Bytes(input),
                nonce: U256::zero(),
                to,
                value: U256::zero(),
                access_list,
                ..Default::default()
            };
            eth.sign_transaction(TransactionUnsigned::Transaction1559Unsigned(tx))
                .signed_payload()
        }

        /// The largest instantiate revive accepts at dispatch -- a PVM blob of
        /// exactly `BLOB_BYTES` (a header naming that length) plus
        /// `CALLDATA_BYTES` of constructor data -- is still admitted.
        #[test]
        fn largest_legitimate_instantiate_is_admitted() {
            let eth = EthAccount::default();
            eth_ext(&eth).execute_with(|| {
                let gas = gas_for_cap(&eth);
                let p = payload(&eth, None, max_instantiate_input(), gas);
                assert!(p.len() <= CAP, "{} B", p.len());
                let xt = bare(p);
                assert!(validate(xt.clone()).is_ok(), "{:?}", validate(xt));
            });
        }

        /// A10c (kimi's R8): the access list is in the signed RLP, so a typed
        /// (EIP-1559) maximal instantiate with a realistic access list -- 20
        /// addresses with 5 storage keys each -- is admitted, and a typed
        /// transaction one byte over the cap is refused like any other.
        #[test]
        fn typed_transactions_with_an_access_list_meet_the_cap() {
            let eth = EthAccount::default();
            eth_ext(&eth).execute_with(|| {
                let gas = gas_for_cap(&eth);
                let p = payload_1559(&eth, None, max_instantiate_input(), access_list(20, 5), gas);
                assert!(p.len() <= CAP, "{} B", p.len());
                let xt = bare(p);
                assert!(validate(xt.clone()).is_ok(), "{:?}", validate(xt));

                // A typed call carrying the same access list, sized to exactly
                // the cap and one byte over it.
                let to = Some(H160::repeat_byte(0x11));
                let of_len = |len: usize| {
                    let mut input = len - 8 * 1024;
                    for _ in 0..8 {
                        let p = payload_1559(&eth, to, vec![0x5a; input], access_list(20, 5), gas);
                        if p.len() == len {
                            return p;
                        }
                        input = input + len - p.len();
                    }
                    panic!("no input gives a {len}-B typed payload");
                };
                let at_cap = bare(of_len(CAP));
                assert!(validate(at_cap.clone()).is_ok(), "{:?}", validate(at_cap));
                assert_eq!(
                    validate(bare(of_len(CAP + 1))),
                    Err(InvalidTransaction::Custom(ETH_TRANSACT_PAYLOAD_TOO_LARGE).into())
                );
            });
        }

        /// This runtime's revive chain id.
        fn chain_id() -> u64 {
            <<Runtime as pallet_revive::Config>::ChainId as frame_support::traits::Get<u64>>::get()
        }

        /// A dummy authorization (unsigned, `r = s = 1`) for `chain_id` at `nonce`. The walk and
        /// pool validation do not recover the authority; revive does that at dispatch.
        fn authorization(chain_id: u64, nonce: u64) -> pallet_revive::evm::AuthorizationListEntry {
            pallet_revive::evm::AuthorizationListEntry {
                chain_id: U256::from(chain_id),
                address: H160::repeat_byte(0x22),
                nonce: U256::from(nonce),
                y_parity: U256::zero(),
                r: U256::one(),
                s: U256::one(),
            }
        }

        /// A dummy revocation (address 0) for `chain_id` at `nonce`.
        fn revocation(chain_id: u64, nonce: u64) -> pallet_revive::evm::AuthorizationListEntry {
            pallet_revive::evm::AuthorizationListEntry {
                address: H160::zero(),
                ..authorization(chain_id, nonce)
            }
        }

        /// A signed EIP-7702 (type 4) call from `eth` to `to` carrying `authorization_list`, at a
        /// gas limit at which a one-authorization transaction is admitted (below 10^10 its fee
        /// checks refuse it with `Payment`).
        fn payload_7702(
            eth: &EthAccount,
            to: H160,
            authorization_list: Vec<pallet_revive::evm::AuthorizationListEntry>,
        ) -> Vec<u8> {
            let chain_id = U256::from(chain_id());
            let tx = pallet_revive::evm::Transaction7702Unsigned {
                authorization_list,
                chain_id,
                gas: U256::from(100_000_000_000u64),
                max_fee_per_gas: pallet_revive::Pallet::<Runtime>::evm_base_fee(),
                max_priority_fee_per_gas: U256::zero(),
                nonce: U256::zero(),
                to,
                ..Default::default()
            };
            eth.sign_transaction(TransactionUnsigned::Transaction7702Unsigned(tx))
                .signed_payload()
        }

        /// `payload` (a type-4 transaction) with its authorization list (field 9) replaced by
        /// `list`, a raw RLP item. The signature no longer matches; the walk does not check it.
        fn with_authorization_list(payload: &[u8], list: &[u8]) -> Vec<u8> {
            use pallet_revive::evm::rlp::{Rlp, RlpStream};
            let body = Rlp::new(&payload[1..]);
            let fields = body.item_count().expect("a list");
            let mut out = RlpStream::new_list(fields);
            for index in 0..fields {
                if index == 9 {
                    out.append_raw(list, 1);
                } else {
                    out.append_raw(body.at(index).expect("field").as_raw(), 1);
                }
            }
            [&[pallet_revive::evm::TYPE_EIP7702][..], &out.out()].concat()
        }

        /// An RLP list of authorization entries, each given as its raw RLP items.
        fn raw_list(entries: &[Vec<Vec<u8>>]) -> Vec<u8> {
            use pallet_revive::evm::rlp::RlpStream;
            let mut list = RlpStream::new_list(entries.len());
            for items in entries {
                let mut entry = RlpStream::new_list(items.len());
                for item in items {
                    entry.append_raw(item, 1);
                }
                list.append_raw(&entry.out(), 1);
            }
            list.out().to_vec()
        }

        /// An RLP list header for `payload` (any bytes, not necessarily items), then the payload:
        /// a list whose items need not take up the whole payload.
        fn list_with_payload(payload: &[u8]) -> Vec<u8> {
            let len = payload.len();
            let mut out = if len < 56 {
                vec![0xc0 + len as u8]
            } else {
                let be = (len as u64).to_be_bytes();
                let be = &be[be.iter().take_while(|b| **b == 0).count()..];
                [&[0xf7 + be.len() as u8][..], be].concat()
            };
            out.extend_from_slice(payload);
            out
        }

        /// The RLP string holding `bytes` as they are (no canonicalisation).
        fn string(bytes: &[u8]) -> Vec<u8> {
            use pallet_revive::evm::rlp::RlpStream;
            let mut s = RlpStream::new();
            s.append(&bytes);
            s.out().to_vec()
        }

        /// An authorization entry's six raw items with `chain_id` and `nonce` given as their
        /// big-endian bytes, unmodified, delegating to `0x22..22`.
        fn raw_entry(chain_id: &[u8], nonce: &[u8]) -> Vec<Vec<u8>> {
            raw_entry_to(chain_id, &[0x22; 20], nonce)
        }

        /// Like `raw_entry`, with the address bytes given too.
        fn raw_entry_to(chain_id: &[u8], address: &[u8], nonce: &[u8]) -> Vec<Vec<u8>> {
            vec![
                string(chain_id),
                string(address),
                string(nonce),
                string(&[]),
                string(&[1]),
                string(&[1]),
            ]
        }

        /// Owner decision 2026-12-27 (EIP-7702 at relaunch, one authorization, chain id pinned;
        /// decision A″): in validation, a type-4 transaction with one authorization for this chain
        /// is admitted at any nonce, like the same call as EIP-1559, and a revocation at nonce 1;
        /// a revocation at nonce 0, two authorizations, chain id 0 and a foreign chain id are
        /// refused with `Invalid(Call)`; an empty list is refused by revive itself.
        #[test]
        fn eip7702_authorization_rules() {
            let eth = EthAccount::default();
            eth_ext(&eth).execute_with(|| {
                assert_eq!(MAX_EIP7702_AUTHORIZATIONS, 1);
                let own = chain_id();
                let to = H160::repeat_byte(0x11);
                assert!(
                    [1_000_000u64, 100_000_000, 10_000_000_000, 1_000_000_000_000]
                        .into_iter()
                        .map(U256::from)
                        .any(|gas| validate(bare(payload_1559(
                            &eth,
                            Some(to),
                            vec![],
                            Vec::new(),
                            gas
                        )))
                        .is_ok()),
                    "some gas limit admits the EIP-1559 call"
                );
                for nonce in [0, 1] {
                    let admitted = payload_7702(&eth, to, vec![authorization(own, nonce)]);
                    assert_eq!(admitted.first(), Some(&pallet_revive::evm::TYPE_EIP7702));
                    assert!(
                        validate(bare(admitted.clone())).is_ok(),
                        "one authorization for this chain at nonce {nonce}: {:?}",
                        validate(bare(admitted))
                    );
                }
                // A valid entry followed by a malformed tail inside the list, through the real
                // checked-extrinsic path (re-signed, so only the tail is wrong).
                {
                    use pallet_revive::evm::rlp::{Rlp, RlpStream};
                    let signed = payload_7702(&eth, to, vec![authorization(own, 1)]);
                    let body = Rlp::new(&signed[1..]);
                    let list = body.at(9).expect("field 9");
                    let first = list.at(0).expect("entry").as_raw().to_vec();
                    let tail = list_with_payload(&[&first[..], &[0xf8][..]].concat());
                    let mut out = RlpStream::new_list(body.item_count().expect("a list"));
                    for index in 0..body.item_count().expect("a list") {
                        if index == 9 {
                            out.append_raw(&tail, 1);
                        } else {
                            out.append_raw(body.at(index).expect("field").as_raw(), 1);
                        }
                    }
                    let tampered = [&[pallet_revive::evm::TYPE_EIP7702][..], &out.out()].concat();
                    assert_eq!(
                        validate(bare(tampered)),
                        Err(InvalidTransaction::Call.into()),
                        "a valid entry, then a malformed tail"
                    );
                }
                let revoke = payload_7702(&eth, to, vec![revocation(own, 1)]);
                assert!(
                    validate(bare(revoke.clone())).is_ok(),
                    "a revocation at nonce 1: {:?}",
                    validate(bare(revoke))
                );
                for (what, list) in [
                    ("a revocation at nonce 0", vec![revocation(own, 0)]),
                    ("two", vec![authorization(own, 1), authorization(own, 2)]),
                    ("chain id 0", vec![authorization(0, 1)]),
                    ("a foreign chain id", vec![authorization(own + 1, 1)]),
                    ("none (revive)", vec![]),
                ] {
                    assert_eq!(
                        validate(bare(payload_7702(&eth, to, list))),
                        Err(InvalidTransaction::Call.into()),
                        "{what}"
                    );
                }
            });
        }

        /// The walk itself, on the RLP: the count against caps 0, 1 and 2; the chain id compared
        /// as canonical big-endian bytes (a zero-padded form of this chain's id is refused); a
        /// delegation's nonce not inspected (revive matches it against the account's); a
        /// revocation at nonce 0 refused at any zero encoding (A″) and admitted at nonce >= 1;
        /// malformed entries refused; other transaction types not inspected; a type-4 payload
        /// without a list in field 9 refused.
        #[test]
        fn the_authorization_walk() {
            let eth = EthAccount::default();
            eth_ext(&eth).execute_with(|| {
                let own = chain_id();
                let to = H160::repeat_byte(0x11);
                let refused = Err(InvalidTransaction::Call);
                let walk = |payload: &[u8], max: u32| authorization_list_refused(payload, max, own);
                let one = payload_7702(&eth, to, vec![authorization(own, 1)]);
                let two =
                    payload_7702(&eth, to, vec![authorization(own, 1), authorization(own, 5)]);
                assert_eq!(walk(&one, 1), Ok(()));
                assert_eq!(walk(&one, 0), refused);
                assert_eq!(walk(&two, 1), refused);
                assert_eq!(walk(&two, 2), Ok(()));
                assert_eq!(
                    walk(&payload_7702(&eth, to, vec![]), 0),
                    Ok(()),
                    "revive refuses it"
                );
                // The list rebuilt from raw items reads the same as the encoder's.
                let be = own.to_be_bytes();
                let own_be = &be[be.iter().take_while(|b| **b == 0).count()..];
                assert_eq!(
                    walk(
                        &with_authorization_list(&one, &raw_list(&[raw_entry(own_be, &[1])])),
                        1
                    ),
                    Ok(())
                );
                let padded_chain = [&[0u8][..], own_be].concat();
                let foreign = (own + 1).to_be_bytes();
                for (what, entry) in [
                    ("chain id 0 (the empty string)", raw_entry(&[], &[1])),
                    ("chain id 0 as one zero byte", raw_entry(&[0], &[1])),
                    ("a zero-padded chain id", raw_entry(&padded_chain, &[1])),
                    (
                        "a foreign chain id",
                        raw_entry(
                            &foreign[foreign.iter().take_while(|b| **b == 0).count()..],
                            &[1],
                        ),
                    ),
                ] {
                    let p = with_authorization_list(&one, &raw_list(&[entry]));
                    assert_eq!(walk(&p, 1), refused, "{what}");
                }
                let mut short = raw_entry(own_be, &[1]);
                short.pop();
                let mut long = raw_entry(own_be, &[1]);
                long.push(string(&[1]));
                let mut list_chain = raw_entry(own_be, &[1]);
                list_chain[0] = raw_list(&[]);
                for (what, entry_list) in [
                    ("five items", raw_list(&[short])),
                    ("seven items", raw_list(&[long])),
                    ("chain id is a list", raw_list(&[list_chain])),
                    ("an entry that is a string", string(&[1, 2, 3])),
                ] {
                    let p = with_authorization_list(&one, &entry_list);
                    assert_eq!(walk(&p, 1), refused, "{what}");
                }
                for nonce in [&[][..], &[0][..], &[0, 1][..]] {
                    let p = with_authorization_list(&one, &raw_list(&[raw_entry(own_be, nonce)]));
                    assert_eq!(
                        walk(&p, 1),
                        Ok(()),
                        "a delegation's nonce {nonce:?} is not inspected"
                    );
                }
                // Decision A″: a revocation (address all zero, at any length) at nonce 0 (all zero,
                // at any length) is refused; at nonce >= 1 it is admitted.
                for (address, nonce) in [
                    (&[0u8; 20][..], &[][..]),
                    (&[0u8; 20][..], &[0][..]),
                    (&[0u8; 20][..], &[0, 0][..]),
                    (&[][..], &[][..]),
                    (&[0u8; 32][..], &[][..]),
                ] {
                    let p = with_authorization_list(
                        &one,
                        &raw_list(&[raw_entry_to(own_be, address, nonce)]),
                    );
                    assert_eq!(
                        walk(&p, 1),
                        refused,
                        "revocation {address:?} at nonce {nonce:?}"
                    );
                }
                for nonce in [&[1][..], &[0, 1][..]] {
                    let p = with_authorization_list(
                        &one,
                        &raw_list(&[raw_entry_to(own_be, &[0; 20], nonce)]),
                    );
                    assert_eq!(
                        walk(&p, 1),
                        Ok(()),
                        "a revocation at nonce {nonce:?} is admitted"
                    );
                }
                // Full consumption: a valid entry followed by an unreadable tail, inside the list's
                // payload, and an entry whose six items leave bytes over. `Rlp::iter` (and revive's
                // decode with it) would stop at the valid prefix.
                let entry = raw_list(&[raw_entry(own_be, &[1])]);
                let entry_raw = &entry[1..]; // the single entry, without the outer list header
                let tail = list_with_payload(&[entry_raw, &[0xf8][..]].concat());
                let p = with_authorization_list(&one, &tail);
                assert_eq!(walk(&p, 1), refused, "a valid entry, then a malformed tail");
                let mut items = Vec::new();
                for item in raw_entry(own_be, &[1]) {
                    items.extend_from_slice(&item);
                }
                items.push(0xf8);
                let long_entry = list_with_payload(&items);
                let p = with_authorization_list(&one, &list_with_payload(&long_entry));
                assert_eq!(
                    walk(&p, 1),
                    refused,
                    "an entry whose items leave a byte over"
                );
                let not_a_list = with_authorization_list(&one, &string(&[1]));
                assert_eq!(walk(&not_a_list, 1), refused, "field 9 is a string");
                let typed = payload_1559(&eth, Some(to), vec![], Vec::new(), U256::from(1u64));
                assert_eq!(walk(&typed, 0), Ok(()));
                let legacy = payload(&eth, Some(to), vec![], U256::from(1u64));
                assert_eq!(walk(&legacy, 0), Ok(()));
                for malformed in [vec![0x04], vec![0x04, 0xc0], vec![0x04, 0xff, 0x00]] {
                    assert_eq!(walk(&malformed, 1), refused, "{malformed:?}");
                }
            });
        }

        /// Pins the restated limits to revive's dispatch: a blob one byte over
        /// `REVIVE_BLOB_BYTES` is `BlobTooLarge` and one at it is not, and call
        /// data one byte over `REVIVE_CALLDATA_BYTES` is `CallDataTooLarge`
        /// and at it is not.
        // runtime-benchmarks deploys via `EnsureSigned`, refusing Root; this tests production.
        #[cfg(not(feature = "runtime-benchmarks"))]
        #[test]
        fn revive_limits_restated_here_match_dispatch() {
            use pallet_revive::Error;
            revive_ext().execute_with(|| {
                let deployer = configs::ReviveRootDeployer::get();
                funded(&deployer);
                let blob = |len: usize| {
                    let mut code = vec![0u8; len];
                    code[..4].copy_from_slice(b"PVM\0");
                    code
                };
                let upload =
                    |len| Revive::upload_code(RuntimeOrigin::root(), blob(len), 1_000_000 * UNIT);
                assert_eq!(
                    upload(REVIVE_BLOB_BYTES as usize + 1),
                    Err(Error::<Runtime>::BlobTooLarge.into())
                );
                assert_ne!(
                    upload(REVIVE_BLOB_BYTES as usize),
                    Err(Error::<Runtime>::BlobTooLarge.into())
                );

                assert_ok!(instantiate_call(evm_initcode(&[0x00]), 9)
                    .dispatch_bypass_filter(RuntimeOrigin::root()));
                let contract = System::events()
                    .iter()
                    .find_map(|record| match &record.event {
                        RuntimeEvent::Revive(pallet_revive::Event::Instantiated {
                            contract,
                            ..
                        }) => Some(*contract),
                        _ => None,
                    })
                    .expect("the contract is instantiated");
                let caller = signer("//Alice");
                funded(&caller);
                assert_ok!(Revive::map_account(RuntimeOrigin::signed(caller.clone())));
                let call = |len: usize| {
                    Revive::call(
                        RuntimeOrigin::signed(caller.clone()),
                        contract,
                        0,
                        Weight::from_parts(10_000_000_000, 10 * 1024 * 1024),
                        1_000 * UNIT,
                        vec![0u8; len],
                    )
                };
                assert_err_ignore_postinfo!(
                    call(REVIVE_CALLDATA_BYTES as usize + 1),
                    Error::<Runtime>::CallDataTooLarge
                );
                assert_ok!(call(REVIVE_CALLDATA_BYTES as usize));
            });
        }
    }

    // QUI-2549: pallet-revive deployment is restricted to Root and Foundation
    // members (`configs::ReviveDeployOrigin`). These run in the normal build,
    // which pins the restriction against the `runtime-benchmarks` carve-out.
    #[cfg(not(feature = "runtime-benchmarks"))]
    use frame_support::dispatch::DispatchResultWithPostInfo;
    use frame_support::{assert_ok, traits::UnfilteredDispatchable, weights::Weight};

    /// claude_reviewer's EVM initcode wrapper (`z_revive_evm3`): copy the
    /// runtime code that follows a 12-byte prefix, and return it.
    fn evm_initcode(runtime: &[u8]) -> Vec<u8> {
        let len = u8::try_from(runtime.len()).expect("short runtime code");
        let mut code = vec![
            0x60, len, 0x60, 0x0C, 0x60, 0x00, 0x39, 0x60, len, 0x60, 0x00, 0xF3,
        ];
        code.extend_from_slice(runtime);
        code
    }

    /// claude_reviewer's recursion contract (`z_revive_evm3`, "mem 1 MiB +
    /// self-recursion"): touch memory at 1 MiB, then call itself with all
    /// remaining gas. The shape whose import the VM budget does not cover.
    #[cfg(not(feature = "runtime-benchmarks"))]
    fn recursion_contract() -> Vec<u8> {
        let mut runtime = vec![0x60_u8, 0x01, 0x62, 0x0F, 0xFF, 0xFF, 0x53];
        runtime.extend_from_slice(&[
            0x60, 0x00, 0x60, 0x00, 0x60, 0x00, 0x60, 0x00, 0x60, 0x00, 0x30, 0x5A, 0xF1,
        ]);
        runtime.push(0x00);
        evm_initcode(&runtime)
    }

    fn revive_ext() -> sp_io::TestExternalities {
        let mut ext =
            sp_io::TestExternalities::new(RuntimeGenesisConfig::default().build_storage().unwrap());
        ext.execute_with(|| System::set_block_number(1));
        ext
    }

    fn funded(who: &AccountId) {
        use frame_support::traits::fungible::Mutate;
        let _ = <Balances as Mutate<AccountId>>::set_balance(who, 1_000_000 * UNIT);
    }

    fn signer(seed: &str) -> AccountId {
        account_id_from_public(&HybridPair::from_string(seed, None).unwrap().public())
    }

    fn instantiate_call(code: Vec<u8>, salt: u8) -> pallet_revive::Call<Runtime> {
        pallet_revive::Call::<Runtime>::instantiate_with_code {
            value: 0,
            weight_limit: Weight::from_parts(10_000_000_000, 10 * 1024 * 1024),
            storage_deposit_limit: 1_000 * UNIT,
            code,
            data: vec![],
            salt: Some([salt; 32]),
        }
    }

    fn instantiated(deployer: &AccountId) -> bool {
        use pallet_revive::AddressMapper;
        let address = <Runtime as pallet_revive::Config>::AddressMapper::to_address(deployer);
        System::events().iter().any(|record| {
            matches!(
                &record.event,
                RuntimeEvent::Revive(pallet_revive::Event::Instantiated { deployer: d, .. })
                    if *d == address
            )
        })
    }

    /// A signed account outside the Foundation cannot deploy through any path:
    /// `upload_code`, `instantiate_with_code` (claude_reviewer's recursion
    /// contract among them), `instantiate` of an existing hash, the Ethereum
    /// create path (`eth_instantiate_with_code`, what `eth_transact` with no
    /// `to` becomes) and `eth_substrate_call` wrapping a deploy. EIP-7702 is
    /// not a deploy path but runs deployed code at the delegating account's
    /// own address without `InstantiateOrigin`; `ReviveDeployOrigin`'s docs
    /// state the review rule that follows from it. A nested EVM `CREATE` from a
    /// deployed contract is open by design: anyone deploys EVM code through
    /// CreateX (`createx_deploys_for_anyone_where_it_predicts`).
    // runtime-benchmarks deploys via `EnsureSigned`, refusing Root; this tests production.
    #[cfg(not(feature = "runtime-benchmarks"))]
    // stable2609 deprecates `ReviveApi::upload_code` in favour of
    // `upload_code_versioned`, which it delegates to.
    #[allow(deprecated)]
    #[test]
    fn revive_deployment_is_refused_to_non_members_on_every_path() {
        use frame_support::{assert_err_ignore_postinfo, assert_noop};
        use sp_runtime::DispatchError::BadOrigin;
        revive_ext().execute_with(|| {
            let outsider = signer("//Alice");
            funded(&outsider);
            assert_ok!(Revive::map_account(RuntimeOrigin::signed(outsider.clone())));
            let signed = || RuntimeOrigin::signed(outsider.clone());

            assert_noop!(
                Revive::upload_code(signed(), evm_initcode(&[0x00]), 1_000 * UNIT),
                BadOrigin
            );
            for (salt, code) in [(1, evm_initcode(&[0x00])), (2, recursion_contract())] {
                let call = instantiate_call(code, salt);
                assert_err_ignore_postinfo!(call.dispatch_bypass_filter(signed()), BadOrigin);
            }
            assert_err_ignore_postinfo!(
                Revive::instantiate(
                    signed(),
                    0,
                    Weight::from_parts(10_000_000_000, 10 * 1024 * 1024),
                    1_000 * UNIT,
                    sp_core::H256::repeat_byte(7),
                    vec![],
                    None,
                ),
                BadOrigin
            );

            // The Ethereum paths: `eth_transact` is converted to these calls
            // with the `EthTransaction` origin, which becomes the signer.
            let eth = || {
                RuntimeOrigin::from(pallet_revive::Origin::<Runtime>::EthTransaction(
                    outsider.clone(),
                ))
            };
            let created = Revive::eth_instantiate_with_code(
                eth(),
                0u32.into(),
                Weight::from_parts(10_000_000_000, 10 * 1024 * 1024),
                u64::MAX.into(),
                recursion_contract(),
                vec![],
                vec![],
                0u32.into(),
                0,
            );
            let wrapped = Revive::eth_substrate_call(
                eth(),
                Box::new(instantiate_call(evm_initcode(&[0x00]), 3).into()),
                vec![],
            );
            let refused = |result: &DispatchResultWithPostInfo| {
                result.as_ref().err().map(|e| e.error) == Some(BadOrigin)
                    || System::events().iter().any(|record| {
                        matches!(
                            &record.event,
                            RuntimeEvent::Revive(pallet_revive::Event::EthExtrinsicRevert {
                                dispatch_error: BadOrigin
                            })
                        )
                    })
            };
            assert!(refused(&created), "eth create: {created:?}");
            assert!(refused(&wrapped), "eth_substrate_call: {wrapped:?}");

            // `dispatch_as_fallback_account` dispatches its inner call as the
            // outsider's (non-member) fallback account.
            let fallback = Revive::dispatch_as_fallback_account(
                signed(),
                Box::new(instantiate_call(evm_initcode(&[0x00]), 4).into()),
            );
            assert_eq!(fallback.map_err(|e| e.error), Err(BadOrigin));

            // The dry-run API reports the same refusal.
            use pallet_revive::runtime_decl_for_revive_api::ReviveApi as _;
            let dry_run = <Runtime>::upload_code(outsider.clone(), evm_initcode(&[0x00]), None);
            assert_eq!(dry_run.map(|_| ()), Err(BadOrigin));
            assert!(!instantiated(&outsider), "no contract was deployed");
        });
    }

    /// EVM deployment is open to anyone through CreateX (owner decision 2026-12-27). An account
    /// outside the Foundation deploys through `deployCreate`, `deployCreate2` and `deployCreate3` in
    /// a genesis built by `build_state`. Each address equals CreateX's own `compute…Address` and an
    /// independent computation here.
    /// - `CREATE` lands at `create1(CreateX, 1)`: CreateX's genesis nonce. That nonce moves to 2.
    /// - `CREATE2` lands at `create2(CreateX, keccak256(salt), keccak256(initCode))`. A salt whose
    ///   first 20 bytes are neither the sender nor zero, with byte 20 = 0, is guarded as its own
    ///   keccak256.
    /// - `CREATE3` deploys CreateX's proxy by `CREATE2` and the child from the proxy at nonce 1
    ///   (`rlp([proxy, 1])`). Revive starts a created contract at nonce 1, so the proxy creates
    ///   exactly where CreateX predicts, and its nonce moves to 2.
    #[cfg(not(feature = "runtime-benchmarks"))]
    #[test]
    fn createx_deploys_for_anyone_where_it_predicts() {
        use crate::createx::CREATEX_ADDRESS;
        use pallet_revive::AddressMapper as _;
        use sp_core::H160;

        let keccak = sp_io::hashing::keccak_256;
        let selector = |signature: &str| keccak(signature.as_bytes())[..4].to_vec();
        let word = |value: u64| {
            let mut word = [0u8; 32];
            word[24..].copy_from_slice(&value.to_be_bytes());
            word
        };
        let padded = |data: &[u8]| {
            let mut out = data.to_vec();
            out.resize(data.len().div_ceil(32) * 32, 0);
            out
        };
        let with_bytes = |head: Vec<u8>, args: &[[u8; 32]], data: &[u8]| {
            let offset = 32 * (args.len() as u64 + 1);
            [
                head,
                args.concat(),
                word(offset).to_vec(),
                word(data.len() as u64).to_vec(),
                padded(data),
            ]
            .concat()
        };
        let create1 = |deployer: H160, nonce: u8| {
            assert!(nonce > 0 && nonce < 0x80);
            let rlp = [&[0xd6, 0x94][..], deployer.as_bytes(), &[nonce]].concat();
            H160::from_slice(&keccak(&rlp)[12..])
        };
        let create2 = |deployer: H160, salt: [u8; 32], init_hash: [u8; 32]| {
            let preimage = [&[0xff][..], deployer.as_bytes(), &salt, &init_hash].concat();
            H160::from_slice(&keccak(&preimage)[12..])
        };

        let init_code = evm_initcode(&[0x00]);
        let mut salt = [0x22u8; 32];
        salt[..20].copy_from_slice(&[0x11; 20]);
        salt[20] = 0x00;
        let guarded = keccak(&salt);
        // CreateX's CREATE3 proxy: `0x67363d3d37363d34f03d5260086018f3`.
        let proxy_init = [
            0x67, 0x36, 0x3d, 0x3d, 0x37, 0x36, 0x3d, 0x34, 0xf0, 0x3d, 0x52, 0x60, 0x08, 0x60,
            0x18, 0xf3,
        ];
        let expected_create = create1(CREATEX_ADDRESS, 1);
        let expected_create2 = create2(CREATEX_ADDRESS, guarded, keccak(&init_code));
        let proxy = create2(CREATEX_ADDRESS, guarded, keccak(&proxy_init));
        let expected_create3 = create1(proxy, 1);

        let json = serde_json::to_vec(&RuntimeGenesisConfig::default()).unwrap();
        let mut ext = sp_io::TestExternalities::new_empty();
        ext.execute_with(|| {
            crate::genesis_config_presets::build_state(&json).expect("the default config builds");
            System::set_block_number(1);
            let outsider = signer("//CreateXOutsider");
            funded(&outsider);
            assert!(!crate::FoundationMembership::members().contains(&outsider));
            // A Substrate account maps its address before it calls revive, as any caller must.
            assert_ok!(Revive::map_account(RuntimeOrigin::signed(outsider.clone())));
            let call_with = |data: Vec<u8>, value: sp_core::U256| {
                let result = Revive::bare_call(
                    RuntimeOrigin::signed(outsider.clone()),
                    CREATEX_ADDRESS,
                    value,
                    pallet_revive::TransactionLimits::WeightAndDeposit {
                        weight_limit: Weight::from_parts(500_000_000_000, 20 * 1024 * 1024),
                        deposit_limit: 1_000 * UNIT,
                    },
                    data,
                    &pallet_revive::ExecConfig::new_substrate_tx(),
                )
                .result
                .expect("CreateX call executes");
                assert!(!result.did_revert(), "CreateX reverted: {:?}", result.data);
                assert_eq!(result.data.len(), 32);
                H160::from_slice(&result.data[12..])
            };
            let call = |data: Vec<u8>| call_with(data, 0u32.into());
            let code_at = |address: H160| Revive::code(&address);

            // CreateX's own predictions match the independent ones.
            let predicted_create =
                call([selector("computeCreateAddress(uint256)"), word(1).to_vec()].concat());
            let predicted_create2 = call(
                [
                    selector("computeCreate2Address(bytes32,bytes32)"),
                    guarded.to_vec(),
                    keccak(&init_code).to_vec(),
                ]
                .concat(),
            );
            let predicted_create3 =
                call([selector("computeCreate3Address(bytes32)"), guarded.to_vec()].concat());
            assert_eq!(predicted_create, expected_create, "computeCreateAddress");
            assert_eq!(predicted_create2, expected_create2, "computeCreate2Address");
            assert_eq!(predicted_create3, expected_create3, "computeCreate3Address");

            // The deployments land there, carry the runtime code, and move the nonces.
            let created = call(with_bytes(selector("deployCreate(bytes)"), &[], &init_code));
            assert_eq!(created, expected_create, "deployCreate");
            assert_eq!(Revive::evm_nonce(&CREATEX_ADDRESS), 2);
            let created2 = call(with_bytes(
                selector("deployCreate2(bytes32,bytes)"),
                &[salt],
                &init_code,
            ));
            assert_eq!(created2, expected_create2, "deployCreate2");
            let created3 = call(with_bytes(
                selector("deployCreate3(bytes32,bytes)"),
                &[salt],
                &init_code,
            ));
            assert_eq!(created3, expected_create3, "deployCreate3");
            for address in [created, created2, created3] {
                assert_eq!(code_at(address), vec![0x00], "runtime code at {address:?}");
            }
            assert_eq!(Revive::evm_nonce(&proxy), 2, "the proxy created at nonce 1");

            // `deployCreate2AndInit` with value: the constructor gets `constructorAmount`, the init
            // call `initCallAmount` (empty data, so the new contract's runtime `STOP` takes it), and
            // CreateX refunds its own balance to `refundAddress`. Revive's `BALANCE` is the
            // reducible balance, so CreateX keeps its ED and refunds the rest.
            let eth = |native: Balance| {
                sp_core::U256::from(native)
                    * sp_core::U256::from(
                        <Runtime as pallet_revive::Config>::NativeToEthRatio::get(),
                    )
            };
            let mut salt_init = [0x33u8; 32];
            salt_init[20] = 0x00;
            let guarded_init = keccak(&salt_init);
            let expected_init = create2(CREATEX_ADDRESS, guarded_init, keccak(&init_code));
            let refund_to = H160::repeat_byte(0x44);
            let address_word = |address: H160| {
                let mut word = [0u8; 32];
                word[12..].copy_from_slice(address.as_bytes());
                word
            };
            let amount = |native: Balance| eth(native).to_big_endian();
            // (bytes32 salt, bytes initCode, bytes data, (uint256,uint256) values, address refund)
            let init_padded = padded(&init_code);
            let input = [
                selector("deployCreate2AndInit(bytes32,bytes,bytes,(uint256,uint256),address)"),
                salt_init.to_vec(),
                word(6 * 32).to_vec(),
                word(6 * 32 + 32 + init_padded.len() as u64).to_vec(),
                amount(UNIT).to_vec(),
                amount(UNIT).to_vec(),
                address_word(refund_to).to_vec(),
                word(init_code.len() as u64).to_vec(),
                init_padded,
                word(0).to_vec(),
            ]
            .concat();
            let initialised = call_with(input, eth(3 * UNIT));
            assert_eq!(initialised, expected_init, "deployCreate2AndInit");
            assert_eq!(code_at(initialised), vec![0x00]);
            // In EVM terms (revive keeps an account's ED under its EVM balance): the new contract
            // holds both amounts, `refundAddress` the refund, and CreateX nothing.
            assert_eq!(
                Revive::evm_balance(&initialised),
                eth(2 * UNIT),
                "constructor + init"
            );
            assert_eq!(Revive::evm_balance(&refund_to), eth(UNIT), "the refund");
            assert_eq!(Revive::evm_balance(&CREATEX_ADDRESS), 0u32.into());
            let createx_account =
                <Runtime as pallet_revive::Config>::AddressMapper::to_account_id(&CREATEX_ADDRESS);
            assert_eq!(
                Balances::free_balance(&createx_account),
                EXISTENTIAL_DEPOSIT,
                "CreateX ends at its ED"
            );
        });
    }

    /// Make `who` the one Foundation member, funded and mapped.
    fn foundation_member(who: &AccountId) {
        funded(who);
        pallet_membership::Members::<Runtime, pallet_membership::Instance1>::put(
            frame_support::BoundedVec::try_from(vec![who.clone()]).unwrap(),
        );
        assert_ok!(Revive::map_account(RuntimeOrigin::signed(who.clone())));
    }

    /// EVM code that never returns: `JUMPDEST PUSH0 JUMP`.
    const LOOPING_EVM: [u8; 3] = [0x5b, 0x5f, 0x56];

    /// W4 (QUI-2541): the `ReviveApi` dry runs every RPC node serves clamp a
    /// caller's weight limit to one block. A Foundation member may deploy, so
    /// the dry run uploads the looping constructor itself: with twice the
    /// block, then `Weight::MAX`, it runs out of gas within the block.
    // stable2609 deprecates `ReviveApi::instantiate` in favour of
    // `instantiate_versioned`; it delegates there, where the clamp lives.
    #[allow(deprecated)]
    #[test]
    fn a_revive_dry_run_is_clamped_to_one_block() {
        use pallet_revive::runtime_decl_for_revive_api::ReviveApi as _;
        revive_ext().execute_with(|| {
            let member = signer("//Bob");
            foundation_member(&member);
            let max_block = configs::RuntimeBlockWeights::get().max_block;
            // Twice the block first: unclamped it overruns the block and fails
            // here, where `Weight::MAX` would not return.
            for limit in [max_block.saturating_mul(2), Weight::MAX] {
                let result = <Runtime>::instantiate(
                    member.clone(),
                    0,
                    Some(limit),
                    None,
                    pallet_revive::pallet_revive_types::runtime_api::CodeV1::Upload(
                        LOOPING_EVM.to_vec(),
                    ),
                    vec![],
                    None,
                );
                assert_eq!(
                    result.result.map(|_| ()),
                    Err(pallet_revive::Error::<Runtime>::OutOfGas.into())
                );
                let consumed = result.weight_consumed;
                assert!(consumed.all_lte(max_block), "{consumed:?} > {max_block:?}");
            }
        });
    }

    /// W4 (QUI-2541): the eth dry run refuses, before dispatching, a pallet
    /// call through `RUNTIME_PALLETS_ADDR` heavier than an Ethereum extrinsic
    /// may be.
    #[test]
    fn an_eth_dry_run_refuses_an_over_weight_pallet_call() {
        use codec::Encode;
        use pallet_revive::AddressMapper as _;
        revive_ext().execute_with(|| {
            let member = signer("//Bob");
            foundation_member(&member);
            assert_ok!(instantiate_call(evm_initcode(&LOOPING_EVM), 1)
                .dispatch_bypass_filter(RuntimeOrigin::signed(member.clone())));
            let contract = System::events()
                .into_iter()
                .find_map(|record| match record.event {
                    RuntimeEvent::Revive(pallet_revive::Event::Instantiated {
                        contract, ..
                    }) => Some(contract),
                    _ => None,
                })
                .expect("the looping contract is deployed");
            let limit = Revive::evm_max_extrinsic_weight().saturating_mul(2);
            let call = RuntimeCall::Revive(pallet_revive::Call::call {
                dest: contract,
                value: 0,
                weight_limit: limit,
                storage_deposit_limit: 1_000 * UNIT,
                data: vec![],
            });
            let tx = pallet_revive::evm::GenericTransaction {
                from: Some(<Runtime as pallet_revive::Config>::AddressMapper::to_address(&member)),
                to: Some(pallet_revive::RUNTIME_PALLETS_ADDR),
                input: call.encode().into(),
                ..Default::default()
            };
            let result = Revive::dry_run_eth_transact(tx, None, true, None);
            match result {
                Err(pallet_revive::EthTransactError::Message(message)) => assert!(
                    message.starts_with("pallet-call weight") && message.contains("exceeds"),
                    "{message}"
                ),
                other => panic!("expected the refusal, got {other:?}"),
            }
        });
    }

    /// A Foundation member deploys from its own signed extrinsic and owns the
    /// contract.
    #[test]
    fn revive_deployment_is_open_to_foundation_members() {
        revive_ext().execute_with(|| {
            let member = signer("//Bob");
            funded(&member);
            pallet_membership::Members::<Runtime, pallet_membership::Instance1>::put(
                frame_support::BoundedVec::try_from(vec![member.clone()]).unwrap(),
            );
            assert_ok!(Revive::map_account(RuntimeOrigin::signed(member.clone())));
            assert_ok!(instantiate_call(evm_initcode(&[0x00]), 1)
                .dispatch_bypass_filter(RuntimeOrigin::signed(member.clone())));
            assert!(instantiated(&member));
        });
    }

    /// Root -- a council motion through `dispatch_as_root` -- deploys as the
    /// keyless `ReviveRootDeployer`: refused cleanly while it is unfunded (the
    /// storage deposit cannot be held), and accepted once governance funds it.
    // runtime-benchmarks deploys via `EnsureSigned`, refusing Root; this tests production.
    #[cfg(not(feature = "runtime-benchmarks"))]
    #[test]
    fn revive_root_deploys_as_the_funded_root_deployer() {
        revive_ext().execute_with(|| {
            let council: RuntimeOrigin = pallet_collective::RawOrigin::<
                AccountId,
                pallet_collective::Instance1,
            >::Members(4, 6)
            .into();
            let deployer = configs::ReviveRootDeployer::get();
            let root_deploy = |salt: u8| {
                assert_ok!(ValidatorAdmission::dispatch_as_root(
                    council.clone(),
                    Box::new(instantiate_call(evm_initcode(&[0x00]), salt).into()),
                ));
                match System::events().last().map(|r| r.event.clone()) {
                    Some(RuntimeEvent::ValidatorAdmission(
                        pallet_validator_admission::Event::RootDispatched { result },
                    )) => result,
                    other => panic!("expected RootDispatched, got {other:?}"),
                }
            };
            assert!(
                root_deploy(1).is_err(),
                "an unfunded Root deployer cannot deploy"
            );
            assert!(!instantiated(&deployer));
            funded(&deployer);
            assert_eq!(System::account_nonce(&deployer), 0);
            assert_eq!(System::providers(&deployer), 1);
            assert_eq!(root_deploy(2), Ok(()));
            assert_eq!(System::providers(&deployer), 1);
            assert!(instantiated(&deployer));
        });
    }

    /// Confirms the runtime's `CanonicalDefaultIsingSpecId` resolves to the
    /// same hash that the pallet's mock test pins. SDKs and downstream docs
    /// embed this hash; a mock-vs-runtime divergence would silently break
    /// every client that hardcodes it.
    #[test]
    fn default_ising_spec_id_matches_pinned_hash() {
        use frame_support::traits::Get as _;
        let id = <Runtime as pallet_quantum_compute_mempool::Config>::DefaultIsingSpecId::get();
        assert_eq!(
            format!("{id:?}"),
            "0x8f46f3a31321d1d093314fc769c42cbe7a83d71a0b69e6571a0f68e2a04067f0",
        );
    }

    #[test]
    fn hybrid_signed_extrinsic_rejects_wrong_account() {
        let mut ext =
            sp_io::TestExternalities::new(RuntimeGenesisConfig::default().build_storage().unwrap());

        ext.execute_with(|| {
            System::set_block_number(1);

            let sender = HybridPair::from_string("//Alice", None).unwrap();
            let wrong = HybridPair::from_string("//Bob", None).unwrap();
            let wrong_account = account_id_from_public(&wrong.public());
            let xt = signed_test_extrinsic(
                &sender,
                wrong_account.into(),
                SystemCall::remark { remark: vec![] }.into(),
                0,
            );

            let lookup = frame_system::ChainContext::<Runtime>::default();
            let checked =
                <UncheckedExtrinsic as Checkable<frame_system::ChainContext<Runtime>>>::check(
                    xt, &lookup,
                );

            assert_eq!(checked.unwrap_err(), InvalidTransaction::BadProof.into());
        });
    }

    #[test]
    fn balances_support_plain_reserve_round_trip() {
        use frame_support::traits::{Currency, ReservableCurrency};

        let mut ext =
            sp_io::TestExternalities::new(RuntimeGenesisConfig::default().build_storage().unwrap());

        ext.execute_with(|| {
            let account =
                account_id_from_public(&HybridPair::from_string("//Alice", None).unwrap().public());
            let reserve = 5 * UNIT;
            <Balances as Currency<AccountId>>::make_free_balance_be(&account, 10 * UNIT);

            assert!(Balances::reserve(&account, reserve).is_ok());
            assert_eq!(Balances::reserved_balance(&account), reserve);
            assert_eq!(Balances::unreserve(&account, reserve), 0);
            assert_eq!(Balances::reserved_balance(&account), 0);
        });
    }

    #[test]
    fn permissionless_reward_settlement_charges_signed_caller() {
        use frame_support::{
            assert_ok,
            traits::{Currency, Hooks},
        };
        use pallet_quantum_compute_mempool::{
            types::{Formulation, JobMode, MinerType, ResultDelivery, RewardResolution},
            JobOrders, Solvers,
        };
        use sp_runtime::traits::Hash as _;

        let mut ext =
            sp_io::TestExternalities::new(RuntimeGenesisConfig::default().build_storage().unwrap());
        ext.execute_with(|| {
            System::set_block_number(1);
            let signer = HybridPair::from_string("//Alice", None).unwrap();
            let caller = account_id_from_public(&signer.public());
            let proposer = AccountId::new([1; 32]);
            let winner = AccountId::new([2; 32]);
            let initial = 100 * UNIT;
            let reward = 2 * UNIT;
            for account in [&caller, &proposer, &winner] {
                <Balances as Currency<AccountId>>::make_free_balance_be(account, initial);
            }
            let name: frame_support::BoundedVec<u8, frame_support::traits::ConstU32<128>> =
                b"settlement-fees".to_vec().try_into().unwrap();
            let spec_id = <Runtime as frame_system::Config>::Hashing::hash_of(&(
                name.clone(), Formulation::Ising, None::<Hash>, None::<Hash>,
            ));
            assert_ok!(QuantumComputeMempool::register_job_spec(
                RuntimeOrigin::root(), proposer.clone(), name, Formulation::Ising, None, None,
            ));
            assert_ok!(QuantumComputeMempool::register_solver(
                RuntimeOrigin::signed(winner.clone()), MinerType::Cpu,
            ));
            assert_ok!(QuantumComputeMempool::propose_job(
                RuntimeOrigin::signed(proposer.clone()),
                spec_id,
                pallet_quantum_compute_mempool::types::IsingParams {
                    nodes: vec![0, 1].try_into().unwrap(),
                    edges: vec![(0, 1)].try_into().unwrap(),
                    h_values: vec![0, 0].try_into().unwrap(),
                    j_values: vec![-1_000].try_into().unwrap(),
                    max_energy_milli: None,
                    min_diversity_milli: None,
                    min_solutions: None,
                },
                // W3-001 C3: deadline and block_wait at MinBlockWait (4);
                // proposed and solved at block 1, it closes at block 5.
                reward, JobMode::Open, RewardResolution::SingleBest, 4, 4,
                ResultDelivery::OnChainOnly,
            ));
            assert_ok!(QuantumComputeMempool::submit_solution(
                RuntimeOrigin::signed(winner.clone()), 0,
                vec![vec![1, 1].try_into().unwrap()].try_into().unwrap(),
            ));
            System::set_block_number(5);
            QuantumComputeMempool::on_initialize(5);
            assert!(!Solvers::<Runtime>::contains_key(&caller));
            let call = pallet_quantum_compute_mempool::Call::claim_reward { order_id: 0 }.into();
            let xt = signed_test_extrinsic(&signer, Address::Id(caller.clone()), call, 0);
            let expected_fee = settled_claim_fee(&xt);
            assert!(expected_fee > 0);
            assert_ok!(Executive::apply_extrinsic(xt).unwrap());
            // W3-006: the order's storage deposit stays reserved until prune.
            let deposit = pallet_quantum_compute_mempool::OrderDeposit::<Runtime>::get(0).unwrap_or(0);
            assert!(deposit > 0);
            assert_eq!(Balances::free_balance(&caller), initial - expected_fee);
            assert_eq!(Balances::free_balance(&winner), initial - EXISTENTIAL_DEPOSIT + reward);
            assert_eq!(Balances::free_balance(&proposer), initial - reward - deposit);
            assert_eq!(Balances::reserved_balance(&proposer), deposit);
            assert!(!Solvers::<Runtime>::contains_key(&caller));
            assert_eq!(Solvers::<Runtime>::get(&winner).unwrap().rewards_earned, reward);
            assert_eq!(JobOrders::<Runtime>::get(0).unwrap().status,
                pallet_quantum_compute_mempool::types::OrderStatus::Closed);
            assert!(System::events().iter().any(|record| matches!(
                &record.event,
                RuntimeEvent::TransactionPayment(pallet_transaction_payment::Event::TransactionFeePaid {
                    who, actual_fee, tip,
                }) if who == &caller && *actual_fee == expected_fee && *tip == 0
            )));
        });
    }

    /// The fee a successful `claim_reward` pays: the pre-dispatch
    /// `query_info` estimate. Since the W3-001 rework the call refunds no
    /// weight (finalisation only queues commitments for cleanup), so the
    /// estimate is exact.
    fn settled_claim_fee(xt: &UncheckedExtrinsic) -> Balance {
        TransactionPayment::query_info(xt.clone(), xt.encode().len() as u32).partial_fee
    }

    fn prepare_two_winner_settlement(
        proposer: &AccountId,
        winners: &[AccountId; 2],
        reward: Balance,
    ) -> Hash {
        use frame_support::assert_ok;
        use pallet_quantum_compute_mempool::types::{
            Formulation, JobMode, MinerType, ResultDelivery, RewardResolution,
        };
        use sp_runtime::traits::Hash as _;

        let name: frame_support::BoundedVec<u8, frame_support::traits::ConstU32<128>> =
            b"settlement-rollback".to_vec().try_into().unwrap();
        let spec_id = <Runtime as frame_system::Config>::Hashing::hash_of(&(
            name.clone(),
            Formulation::Ising,
            None::<Hash>,
            None::<Hash>,
        ));
        assert_ok!(QuantumComputeMempool::register_job_spec(
            RuntimeOrigin::root(),
            proposer.clone(),
            name,
            Formulation::Ising,
            None,
            None,
        ));
        for winner in winners {
            assert_ok!(QuantumComputeMempool::register_solver(
                RuntimeOrigin::signed(winner.clone()),
                MinerType::Cpu,
            ));
        }
        assert_ok!(QuantumComputeMempool::propose_job(
            RuntimeOrigin::signed(proposer.clone()),
            spec_id,
            pallet_quantum_compute_mempool::types::IsingParams {
                nodes: vec![0, 1].try_into().unwrap(),
                edges: vec![(0, 1)].try_into().unwrap(),
                h_values: vec![0, 0].try_into().unwrap(),
                j_values: vec![-1_000].try_into().unwrap(),
                max_energy_milli: None,
                min_diversity_milli: None,
                min_solutions: None,
            },
            reward,
            JobMode::Bid {
                miners: Some(winners.to_vec().try_into().unwrap()),
                miner_types: None
            },
            RewardResolution::TopNEqual { n: 2 },
            // W3-001 C3: deadline and block_wait at MinBlockWait (4);
            // proposed and solved at block 1, it closes at block 5.
            4,
            4,
            ResultDelivery::CallbackWithPoll {
                endpoint: b"https://solver.example/poll".to_vec().try_into().unwrap()
            },
        ));
        for (index, winner) in winners.iter().enumerate() {
            let spins = if index == 0 { vec![1, 1] } else { vec![1, -1] };
            assert_ok!(QuantumComputeMempool::submit_solution(
                RuntimeOrigin::signed(winner.clone()),
                0,
                vec![spins.try_into().unwrap()].try_into().unwrap(),
            ));
        }
        spec_id
    }

    #[test]
    fn signed_settlement_failure_rolls_back_payouts_but_keeps_fee_and_nonce() {
        use frame_support::{
            assert_ok,
            traits::{Currency, Hooks, LockableCurrency, WithdrawReasons},
        };
        use pallet_quantum_compute_mempool::{
            JobOrders, JobSpecs, OpenOrders, OrderResults, Solvers,
        };

        let mut ext =
            sp_io::TestExternalities::new(RuntimeGenesisConfig::default().build_storage().unwrap());
        ext.execute_with(|| {
            System::set_block_number(1);
            let signer = HybridPair::from_string("//Alice", None).unwrap();
            let caller = account_id_from_public(&signer.public());
            let proposer = AccountId::new([1; 32]);
            let winners = [AccountId::new([2; 32]), AccountId::new([3; 32])];
            let initial = 100 * UNIT;
            let reward = 2 * UNIT + 1;
            for account in [&caller, &proposer, &winners[0], &winners[1]] {
                <Balances as Currency<AccountId>>::make_free_balance_be(account, initial);
            }
            let spec_id = prepare_two_winner_settlement(&proposer, &winners, reward);
            // W1-006: settlement pays from the order's escrow account, which
            // never carries a lock in production; one is placed only to force a
            // later payout to fail. The first payout (UNIT+1) leaves UNIT, which
            // covers the UNIT/2 lock; the second (UNIT) then crosses it.
            let escrow = QuantumComputeMempool::escrow_account(0);
            Balances::set_lock(*b"settle!!", &escrow, UNIT / 2, WithdrawReasons::TRANSFER);
            System::set_block_number(5);
            QuantumComputeMempool::on_initialize(5);
            System::reset_events();
            let order_before = JobOrders::<Runtime>::get(0).unwrap().encode();
            let spec_before = JobSpecs::<Runtime>::get(spec_id).unwrap();
            let solvers_before = winners.each_ref().map(|w| Solvers::<Runtime>::get(w).unwrap());
            let open_before = OpenOrders::<Runtime>::get(0);
            let result_before = OrderResults::<Runtime>::get(0);
            assert!(result_before.is_some(), "hook must publish before settlement");
            assert!(open_before.is_none());
            assert_eq!(JobOrders::<Runtime>::get(0).unwrap().status,
                pallet_quantum_compute_mempool::types::OrderStatus::Expired);
            assert!(!Solvers::<Runtime>::contains_key(&caller));
            let call: RuntimeCall = pallet_quantum_compute_mempool::Call::claim_reward { order_id: 0 }.into();
            let xt = signed_test_extrinsic(&signer, Address::Id(caller.clone()), call.clone(), 0);
            let failed_fee = TransactionPayment::query_info(xt.clone(), xt.encode().len() as u32).partial_fee;
            let error: sp_runtime::DispatchError = sp_runtime::TokenError::Frozen.into();
            assert_eq!(Executive::apply_extrinsic(xt).unwrap(), Err(error));

            // W3-006: the order's storage deposit is reserved, not free.
            let deposit = pallet_quantum_compute_mempool::OrderDeposit::<Runtime>::get(0).unwrap_or(0);
            assert_eq!(Balances::free_balance(&proposer), initial - reward - deposit);
            assert_eq!(Balances::free_balance(&escrow), reward);
            for (winner, solver_before) in winners.iter().zip(&solvers_before) {
                assert_eq!(Balances::free_balance(winner), initial - EXISTENTIAL_DEPOSIT);
                assert_eq!(Solvers::<Runtime>::get(winner).unwrap(), *solver_before);
            }
            assert_eq!(JobOrders::<Runtime>::get(0).unwrap().encode(), order_before);
            assert_eq!(JobSpecs::<Runtime>::get(spec_id).unwrap(), spec_before);
            assert_eq!(OpenOrders::<Runtime>::get(0), open_before);
            assert_eq!(OrderResults::<Runtime>::get(0), result_before);
            assert!(failed_fee > 0);
            assert_eq!(Balances::free_balance(&caller), initial - failed_fee);
            assert_eq!(System::account_nonce(&caller), 1);
            let events = System::events();
            assert!(!events.iter().any(|record| matches!(&record.event,
                RuntimeEvent::QuantumComputeMempool(_) |
                RuntimeEvent::Balances(pallet_balances::Event::Transfer { .. } | pallet_balances::Event::Unreserved { .. })
            )));
            assert!(events.iter().any(|record| matches!(&record.event,
                RuntimeEvent::System(frame_system::Event::ExtrinsicFailed { dispatch_error, .. })
                    if dispatch_error == &error
            )));
            assert!(events.iter().any(|record| matches!(&record.event,
                RuntimeEvent::TransactionPayment(pallet_transaction_payment::Event::TransactionFeePaid { who, actual_fee, tip })
                    if who == &caller && *actual_fee == failed_fee && *tip == 0
            )));

            Balances::remove_lock(*b"settle!!", &escrow);
            System::reset_events();
            let retry = signed_test_extrinsic(&signer, Address::Id(caller.clone()), call.clone(), 1);
            let retry_fee = settled_claim_fee(&retry);
            assert_ok!(Executive::apply_extrinsic(retry).unwrap());
            assert_eq!(System::account_nonce(&caller), 2);
            assert_eq!(Balances::free_balance(&caller), initial - failed_fee - retry_fee);
            assert_eq!(Balances::free_balance(&escrow), 0);
            assert!(!System::account_exists(&escrow));
            assert_eq!(Balances::free_balance(&proposer), initial - reward - deposit);
            for (winner, payout) in winners.iter().zip([UNIT + 1, UNIT]) {
                assert_eq!(Balances::free_balance(winner), initial - EXISTENTIAL_DEPOSIT + payout);
                assert_eq!(Solvers::<Runtime>::get(winner).unwrap().rewards_earned, payout);
            }
            assert_eq!(JobSpecs::<Runtime>::get(spec_id).unwrap().successful_orders, 1);
            assert!(!OpenOrders::<Runtime>::contains_key(0));
            assert_eq!(JobOrders::<Runtime>::get(0).unwrap().status,
                pallet_quantum_compute_mempool::types::OrderStatus::Closed);
            assert_eq!(OrderResults::<Runtime>::get(0).unwrap().winners.len(), 2);
            assert_eq!(System::events().iter().filter(|record| matches!(&record.event,
                RuntimeEvent::QuantumComputeMempool(pallet_quantum_compute_mempool::Event::OrderClosed { successful: true, .. })
            )).count(), 1);
            let repeat = signed_test_extrinsic(&signer, Address::Id(caller.clone()), call, 2);
            assert_eq!(Executive::apply_extrinsic(repeat).unwrap(),
                Err(pallet_quantum_compute_mempool::Error::<Runtime>::AlreadyClaimed.into()));
            assert_eq!(JobSpecs::<Runtime>::get(spec_id).unwrap().successful_orders, 1);
            assert_eq!(Balances::free_balance(&winners[0]), initial - EXISTENTIAL_DEPOSIT + UNIT + 1);
            assert_eq!(Balances::free_balance(&winners[1]), initial - EXISTENTIAL_DEPOSIT + UNIT);
        });
    }

    #[test]
    fn settlement_pays_from_escrow_even_after_the_proposer_is_reaped() {
        // W1-006: the reward sits in the order's escrow account, so settlement
        // never touches the proposer's balance. A proposer who empties and
        // reaps their own account after posting cannot block or shrink the
        // payout, and settlement burns nothing.
        use frame_support::{
            assert_ok,
            traits::{Currency, Hooks},
        };
        use pallet_quantum_compute_mempool::{JobSpecs, OrderResults, Solvers};

        let mut ext =
            sp_io::TestExternalities::new(RuntimeGenesisConfig::default().build_storage().unwrap());
        ext.execute_with(|| {
            System::set_block_number(1);
            let proposer = AccountId::new([1; 32]);
            let winners = [AccountId::new([2; 32]), AccountId::new([3; 32])];
            let caller = AccountId::new([4; 32]);
            let reward = 2 * UNIT;
            <Balances as Currency<AccountId>>::make_free_balance_be(&proposer, 100 * UNIT);
            for winner in &winners {
                <Balances as Currency<AccountId>>::make_free_balance_be(
                    winner,
                    2 * EXISTENTIAL_DEPOSIT,
                );
            }
            let spec_id = prepare_two_winner_settlement(&proposer, &winners, reward);
            let escrow = QuantumComputeMempool::escrow_account(0);
            assert_eq!(Balances::free_balance(&escrow), reward);
            // The proposer empties its account after posting and is reaped.
            // W3-006: a reserved order deposit keeps the proposer alive, so the
            // test first takes it (slash) to reach the reaped state.
            let deposit =
                pallet_quantum_compute_mempool::OrderDeposit::<Runtime>::get(0).unwrap_or(0);
            let _ =
                <Balances as frame_support::traits::ReservableCurrency<AccountId>>::slash_reserved(
                    &proposer, deposit,
                );
            <Balances as Currency<AccountId>>::make_free_balance_be(&proposer, 0);
            assert!(!System::account_exists(&proposer));
            System::set_block_number(5);
            QuantumComputeMempool::on_initialize(5);
            System::reset_events();
            let issuance_before = Balances::total_issuance();
            // Direct dispatch isolates settlement from signed-extrinsic fees.
            assert_ok!(QuantumComputeMempool::claim_reward(
                RuntimeOrigin::signed(caller),
                0
            ));
            assert!(!System::account_exists(&proposer));
            assert_eq!(Balances::total_issuance(), issuance_before);
            assert_eq!(Balances::free_balance(&escrow), 0);
            assert!(!System::account_exists(&escrow));
            for winner in &winners {
                assert_eq!(Balances::free_balance(winner), EXISTENTIAL_DEPOSIT + UNIT);
                assert_eq!(Balances::reserved_balance(winner), EXISTENTIAL_DEPOSIT);
                assert_eq!(
                    Solvers::<Runtime>::get(winner).unwrap().rewards_earned,
                    UNIT
                );
            }
            assert_eq!(
                JobSpecs::<Runtime>::get(spec_id).unwrap().successful_orders,
                1
            );
            assert_eq!(OrderResults::<Runtime>::get(0).unwrap().winners.len(), 2);
            assert!(!System::events().iter().any(|record| matches!(
                &record.event,
                RuntimeEvent::Balances(pallet_balances::Event::DustLost { .. })
            )));
        });
    }

    #[test]
    fn settlement_proof_envelope_and_normal_dispatch_limits_are_valid() {
        use frame_support::{dispatch::GetDispatchInfo, traits::Hooks};
        use pallet_quantum_compute_mempool::weights::{
            claim_reward_proof_envelope, CLAIM_REWARD_PROOF_FLOOR,
        };
        <QuantumComputeMempool as Hooks<BlockNumber>>::integrity_test();
        // W3-001. B5b's ordering key (`effective_at` and `seq`, 8 B) is type
        // growth only: +256 B to claim (32 ranking entries x 8) and +296 B to a
        // submission (the ranking, 256; `OrderAnswers`, counted twice, x 16 for
        // account -> `AnswerOwner`, 32; `JobSolution`, 8). B5b3 adds the
        // `NextSubmissionSeq` counter's key to the submission: max_size 28 +
        // `TRIE_OVERHEAD_PER_KEY` (10 x 15 x 33 = 4,950) = 4,978 B. W3-001
        // cap displacement (B8) adds one removed solver and the answer-index
        // scan to the submission:
        //   808,954
        //   + the displaced `OrderSolutions` (100,206 + 4,950)       105,156
        //   + the displaced `OrderPayees` (101 + 4,950)                5,051
        //   + 31 more `OrderAnswers` ((120 + 4,950) x 31)            157,170
        //   + QUI-2812 row registry (2 + 2048 × 69 + 24 + 4950)     146,288
        //   = 1,222,619, under the 1.25 MiB submission floor.
        // The others stay under their 1 MiB floors.
        assert_eq!(claim_reward_proof_envelope::<Runtime>(), 1_008_413);
        assert_eq!(
            pallet_quantum_compute_mempool::weights::reclaim_order_proof_envelope::<Runtime>(),
            671_247
        );
        let submission =
            pallet_quantum_compute_mempool::weights::submit_solution_proof_envelope::<Runtime>();
        assert_eq!(submission, 1_222_619);
        let proposal =
            pallet_quantum_compute_mempool::weights::propose_job_proof_envelope::<Runtime>();
        assert_eq!(proposal, 691_400);
        assert!(submission <= pallet_quantum_compute_mempool::weights::SUBMIT_SOLUTION_PROOF_FLOOR);
        let call: RuntimeCall =
            pallet_quantum_compute_mempool::Call::claim_reward { order_id: 0 }.into();
        let info = call.get_dispatch_info();
        assert!(info.call_weight.proof_size() >= CLAIM_REWARD_PROOF_FLOOR);
        let limits = <Runtime as frame_system::Config>::BlockWeights::get();
        let normal = limits.get(frame_support::dispatch::DispatchClass::Normal);
        assert!(info.call_weight.all_lte(normal.max_extrinsic.unwrap()));
    }

    /// The `on_idle` commitment cleanup's room in a block (W3-001 rework,
    /// L6): `(max_block - init, the non-Normal headroom)`, where `init` is
    /// the average initialisation allowance and the headroom also leaves out
    /// the Normal class's maximum. Ref time only: block proof size is
    /// unbounded on this chain (`max_block`'s proof is `u64::MAX`).
    fn cleanup_room() -> (u64, u64) {
        use frame_support::dispatch::DispatchClass;
        let limits = <Runtime as frame_system::Config>::BlockWeights::get();
        let max_block = limits.max_block.ref_time();
        let init = (configs::AVERAGE_ON_INITIALIZE_RATIO * limits.max_block).ref_time();
        let normal = limits
            .get(DispatchClass::Normal)
            .max_total
            .expect("Normal has a maximum")
            .ref_time();
        (max_block - init, max_block - normal - init)
    }

    /// The mempool's worst `on_initialize` (E1), using the runtime's
    /// configured weights and the same composition as the hook
    /// (`weights::on_initialize_weight`, E1c): k =
    /// `MAX_FINALISED_ORDERS_PER_BLOCK` (8) orders finalised over 8
    /// expiry-bucket visits, each queuing its commitments, plus
    /// `MAX_PRUNED_ORDERS_PER_BLOCK` (8) orders pruned over 8 prune-bucket
    /// visits, plus a full independent sweep of retained answers.
    /// Since U1 each order is charged by its path, solved or
    /// unsolved, so the worst is the largest over every split of the 8 and
    /// the 8. Every term is non-decreasing in its inputs and each visit loop
    /// stops at 8, so this is the maximum. Ref time only.
    fn worst_mempool_on_initialize() -> u64 {
        use pallet_quantum_compute_mempool::{
            types::{
                MAX_FINALISED_ORDERS_PER_BLOCK as FINALISED, MAX_PRUNED_ORDERS_PER_BLOCK as PRUNED,
            },
            weights::on_initialize_weight,
        };
        (0..=FINALISED)
            .flat_map(|solved| (0..=PRUNED).map(move |pruned| (solved, pruned)))
            .map(|(solved, pruned)| {
                on_initialize_weight::<Runtime>(
                    solved,
                    FINALISED - solved,
                    u64::from(FINALISED),
                    pruned,
                    PRUNED - pruned,
                    u64::from(PRUNED),
                    pallet_quantum_compute_mempool::types::MAX_ANSWER_SWEEPS_PER_BLOCK,
                )
                .ref_time()
            })
            .max()
            .expect("at least one split")
    }

    /// Production-like state for probing a block's hooks (E1d): the local
    /// preset (`validator_onboarding::tests::ext`, built the way
    /// `build_state` builds it), so emission is enabled with the two routes
    /// every preset carries. The dev and local presets leave `StartAt`
    /// unset, so the chain sets it at the first block whose hooks read a
    /// nonzero time, block 2 (`Now` lags one block); emission-controller's
    /// hook runs there (the export-blocked presets set it to the launch
    /// instant and walk the same two routes from block 2). Returned at
    /// block 3 with a later time: from here on the chain walks both routes
    /// every block.
    fn production_like_ext() -> sp_io::TestExternalities {
        use frame_support::traits::OnInitialize;
        let mut ext = configs::validator_onboarding::tests::ext();
        ext.execute_with(|| {
            System::set_block_number(2);
            pallet_timestamp::Now::<Runtime>::put(MILLI_SECS_PER_BLOCK);
            <EmissionController as OnInitialize<BlockNumber>>::on_initialize(2);
            assert!(pallet_emission_controller::StartAt::<Runtime>::get().is_some());
            System::set_block_number(3);
            pallet_timestamp::Now::<Runtime>::put(2 * MILLI_SECS_PER_BLOCK);
        });
        ext
    }

    /// Every other pallet's `on_initialize` (E1b, E1d):
    /// `AllPalletsWithSystem`'s on `production_like_ext` at block 3, less
    /// the mempool's own call on the same state, each on a fresh copy of
    /// it. The mempool's share is priced at its worst by
    /// `worst_mempool_on_initialize` instead. Emission-controller's share is
    /// pinned to what the chain charges: `accrue` over the presets' two
    /// routes plus the clock read (EC1, EC1b). Ref time only.
    fn other_pallets_on_initialize() -> u64 {
        use frame_support::traits::OnInitialize;
        use pallet_emission_controller::weights::WeightInfo as _;
        fn at_block_3(on_initialize: impl FnOnce() -> Weight) -> Weight {
            production_like_ext().execute_with(on_initialize)
        }
        let all =
            at_block_3(|| <AllPalletsWithSystem as OnInitialize<BlockNumber>>::on_initialize(3));
        let mempool =
            at_block_3(|| <QuantumComputeMempool as OnInitialize<BlockNumber>>::on_initialize(3));
        let emission =
            at_block_3(|| <EmissionController as OnInitialize<BlockNumber>>::on_initialize(3));
        assert_eq!(
            emission,
            <Runtime as pallet_emission_controller::Config>::WeightInfo::accrue(2)
                .saturating_add(<Runtime as frame_system::Config>::DbWeight::get().reads(1)),
            "emission walks the presets' two routes"
        );
        let others = all
            .ref_time()
            .checked_sub(mempool.ref_time())
            .expect("the mempool is one of all the pallets");
        assert!(others >= emission.ref_time(), "the others include emission");
        others
    }

    /// An ordinary block's Mandatory weight between the inherents and the
    /// Normal extrinsics (E1d): `PostInherents` and every pallet's
    /// `on_poll`, on `production_like_ext` at block 3, with the election
    /// `Off`. Measured as the executive charges it: what the hooks register,
    /// plus what `on_poll` consumes from its meter. Ref time only.
    fn ordinary_post_inherents_and_on_poll() -> u64 {
        use frame_support::traits::{OnPoll, PostInherents};
        use pallet_election_provider_multi_block::{CurrentPhase, Phase};
        let max_block = <Runtime as frame_system::Config>::BlockWeights::get().max_block;
        production_like_ext().execute_with(|| {
            assert_eq!(CurrentPhase::<Runtime>::get(), Phase::Off);
            let registered = || {
                frame_system::BlockWeight::<Runtime>::get()
                    .total()
                    .ref_time()
            };
            let before = registered();
            <Runtime as frame_system::Config>::PostInherents::post_inherents();
            let mut meter = frame_support::weights::WeightMeter::with_limit(max_block);
            <AllPalletsWithSystem as OnPoll<BlockNumber>>::on_poll(3, &mut meter);
            let charged = (registered() - before) + meter.consumed().ref_time();
            assert!(charged > 0, "an ordinary block polls the election");
            charged
        })
    }

    /// The timestamp inherent every block carries (E1b): `Timestamp::set`'s
    /// weight plus the Mandatory class's base extrinsic weight. Ref time
    /// only.
    fn timestamp_inherent() -> u64 {
        use frame_support::dispatch::{DispatchClass, GetDispatchInfo};
        let limits = <Runtime as frame_system::Config>::BlockWeights::get();
        let set =
            RuntimeCall::Timestamp(pallet_timestamp::Call::set { now: 0 }).get_dispatch_info();
        assert_eq!(set.class, DispatchClass::Mandatory);
        set.call_weight
            .saturating_add(limits.get(DispatchClass::Mandatory).base_extrinsic)
            .ref_time()
    }

    /// The non-Normal headroom of the worst block outside session rotations
    /// and the era's two election-snapshot blocks (E1, E1b, E1d):
    /// `max_block` less the Normal maximum, the mempool's worst
    /// `on_initialize`, every other pallet's `on_initialize`, the timestamp
    /// inherent, an ordinary block's `PostInherents` and `on_poll`, and the
    /// base block weight -- what `on_idle` is left with when the Normal
    /// class is full. Not the 10% average initialisation allowance, which
    /// the worst case exceeds.
    ///
    /// Not modelled:
    /// - Session rotations. Session's `on_initialize` returns `max_block`
    ///   when it rotates, so the block admits no Normal commits and skips
    ///   `on_poll` and `on_idle`: it adds no backlog. It is left out
    ///   because this model cannot represent it, not because it is worse.
    /// - The era's two election-snapshot blocks, the two ordinary blocks
    ///   after `PlanningSession`'s rotation. They carry Mandatory weight
    ///   outside `on_initialize` -- `PostInherents`
    ///   (`RestartZeroWeightSnapshot`), the election's `on_poll` and its
    ///   data provider -- of 84.3 ms and 134.2 ms (claude's R8 measurements
    ///   at bot `9e9633d`, not re-measured since). With them, at bot
    ///   `0cc95c2`, test C there would drain 616 and 418 (318 at 1,024
    ///   nominators), against an inflow of about 2,030 (the bound less the
    ///   eight solved orders' charged calls): about 1,414 to 1,712 entries of
    ///   growth in each of those two blocks an era. The owner decides whether to
    ///   price them.
    fn worst_case_headroom() -> u64 {
        use frame_support::dispatch::DispatchClass;
        let limits = <Runtime as frame_system::Config>::BlockWeights::get();
        let normal = limits
            .get(DispatchClass::Normal)
            .max_total
            .expect("Normal has a maximum")
            .ref_time();
        limits
            .max_block
            .ref_time()
            .saturating_sub(normal)
            .saturating_sub(worst_mempool_on_initialize())
            .saturating_sub(other_pallets_on_initialize())
            .saturating_sub(timestamp_inherent())
            .saturating_sub(ordinary_post_inherents_and_on_poll())
            .saturating_sub(limits.base_block.ref_time())
    }

    /// `on_idle` cleanup's cost of draining `n` entries of one queued order
    /// (W3-001 rework): the counter read plus one pass and the pass's read
    /// past its limit.
    fn cleanup_cost(n: u32) -> u64 {
        use pallet_quantum_compute_mempool::weights::WeightInfo as _;
        let db = <Runtime as frame_system::Config>::DbWeight::get();
        db.reads(2)
            .saturating_add(
                <Runtime as pallet_quantum_compute_mempool::Config>::WeightInfo::cleanup_commitments(n),
            )
            .ref_time()
    }

    /// The block weight of one signed `commit_answer`, as `CheckWeight`
    /// counts it (B4a): the call's weight, plus the declared weights of the
    /// runtime's transaction extensions (none of it refunded by
    /// `WeightReclaim`: applying the extrinsic consumes exactly this), plus
    /// the Normal class's base weight for the extrinsic's charged length,
    /// which since stable2612 (#14359) is `base_extrinsic` plus
    /// `decode_extrinsic(charged length)` (`base_extrinsic_weight`, the
    /// function `CheckWeight` uses), read from a real signed extrinsic. Ref
    /// time only.
    fn commit_block_weight() -> u64 {
        use frame_support::dispatch::{DispatchClass, GetDispatchInfo};
        sp_io::TestExternalities::new(RuntimeGenesisConfig::default().build_storage().unwrap())
            .execute_with(|| {
                let sender = HybridPair::from_string("//Alice", None).unwrap();
                let who = account_id_from_public(&sender.public());
                let commit: RuntimeCall = pallet_quantum_compute_mempool::Call::commit_answer {
                    order_id: 0,
                    commitment: Default::default(),
                }
                .into();
                let xt = signed_test_extrinsic(&sender, who.into(), commit, 0);
                let info = xt.0.get_dispatch_info();
                let base = frame_system::Pallet::<Runtime>::base_extrinsic_weight(
                    DispatchClass::Normal,
                    Executive::charged_len(&xt),
                );
                info.total_weight().saturating_add(base).ref_time()
            })
    }

    /// B4a: how many commits a full Normal class admits when each is sent as
    /// a single signed extrinsic: the Normal maximum over
    /// `commit_block_weight` (call, extensions, base and the decode weight of
    /// its charged length). Single signed commits are the least efficient
    /// form, so the count stays at or under every measured form's ceiling
    /// (`commit_inflow_forms`) and under `commit_inflow_bound`. A formula,
    /// not a band, so a weights regeneration needs no edit here (earlier
    /// figures: 1,522 at `9e9633d` without the extension weight, about 1,006
    /// at bot `0cc95c2` without the decode weight).
    #[test]
    fn a_full_normal_class_admits_fewer_single_commits_than_any_other_form() {
        use frame_support::dispatch::DispatchClass;
        let normal = <Runtime as frame_system::Config>::BlockWeights::get()
            .get(DispatchClass::Normal)
            .max_total
            .expect("Normal has a maximum")
            .ref_time();
        let commits = normal / commit_block_weight();
        assert!(commits > 0);
        assert!(commits <= commit_inflow_bound(), "{commits} single commits");
        for (form, ceiling) in commit_inflow_forms() {
            assert!(
                commits <= ceiling,
                "{commits} single signed commits a block, more than {form}'s {ceiling}"
            );
        }
    }

    /// The block weight a commit costs in each way a signer can make many
    /// (mythos findings 1 and A), measured by applying real signed extrinsics
    /// through `Executive` and reading the Normal class's consumed weight:
    /// each form's ceiling, the Normal maximum less its fixed cost over its
    /// marginal cost a commit, fitted from two batch sizes. A commitment is
    /// keyed (order, solver), so many entries need many solvers or many open
    /// orders. The forms: a single signed commit; one `utility.batch_all` of
    /// `as_derivative` (0.181097 ms a call: 6.097 us plus two reads and a
    /// read-write at RocksDb weights -- utility's weights are the SDK's
    /// defaults, not ours), of `multisig.as_multi_threshold_1` or of
    /// `proxy.proxy` commits, one each per solver; `as_derivative` of a
    /// `batch` of commits to 32 open orders (nested: the origin change paid
    /// once per 32 commits); and one registered solver signing `batch_all`
    /// over many open orders (plain: no wrapper at all). No form can beat
    /// `commit_inflow_bound`, which charges a commit its call weight alone.
    /// Ref time only.
    fn commit_inflow_forms() -> Vec<(&'static str, u64)> {
        use frame_support::{assert_ok, dispatch::DispatchClass, traits::Currency as _};
        use pallet_quantum_compute_mempool::types::{
            Formulation, JobMode, MinerType, ResultDelivery, RewardResolution,
        };
        use sp_runtime::traits::Hash as _;
        const N: u16 = 576;
        const K: u64 = 32;
        let sender = HybridPair::from_string("//Alice", None).unwrap();
        let alice = account_id_from_public(&sender.public());
        let plain = HybridPair::from_string("//Bob", None).unwrap();
        let bob = account_id_from_public(&plain.public());
        sp_io::TestExternalities::new(RuntimeGenesisConfig::default().build_storage().unwrap())
            .execute_with(|| {
                System::set_block_number(1);
                let account = |tag: u8, i: u16| {
                    let mut bytes = [tag; 32];
                    bytes[..2].copy_from_slice(&i.to_le_bytes());
                    AccountId::new(bytes)
                };
                let name: frame_support::BoundedVec<u8, frame_support::traits::ConstU32<128>> =
                    b"commit-inflow".to_vec().try_into().unwrap();
                let spec_id = <Runtime as frame_system::Config>::Hashing::hash_of(&(
                    name.clone(),
                    Formulation::Ising,
                    None::<Hash>,
                    None::<Hash>,
                ));
                assert_ok!(QuantumComputeMempool::register_job_spec(
                    RuntimeOrigin::root(),
                    alice.clone(),
                    name,
                    Formulation::Ising,
                    None,
                    None,
                ));
                // 576 open orders, 32 a proposer, each open for 1,000 blocks.
                for proposer in (0..18).map(|j| account(13, j)) {
                    let _ = Balances::deposit_creating(&proposer, 100 * UNIT);
                    for _ in 0..32 {
                        assert_ok!(QuantumComputeMempool::propose_job(
                            RuntimeOrigin::signed(proposer.clone()),
                            spec_id,
                            pallet_quantum_compute_mempool::types::IsingParams {
                                nodes: vec![0, 1].try_into().unwrap(),
                                edges: vec![(0, 1)].try_into().unwrap(),
                                h_values: vec![0, 0].try_into().unwrap(),
                                j_values: vec![-1_000].try_into().unwrap(),
                                max_energy_milli: None,
                                min_diversity_milli: None,
                                min_solutions: None,
                            },
                            UNIT,
                            JobMode::Open,
                            RewardResolution::TopNEqual { n: 1 },
                            1_000,
                            100,
                            ResultDelivery::OnChainOnly,
                        ));
                    }
                }
                let others: Vec<AccountId> = (0..N).map(|i| account(11, i)).collect();
                let reals: Vec<AccountId> = (0..N).map(|i| account(9, i)).collect();
                let solvers = (0..N)
                    .chain(1_000..1_020)
                    .map(|i| pallet_utility::derivative_account_id(alice.clone(), i))
                    .chain(reals.iter().cloned())
                    .chain(others.iter().map(|other| {
                        let mut signatories = vec![alice.clone(), other.clone()];
                        signatories.sort();
                        pallet_multisig::Pallet::<Runtime>::multi_account_id(&signatories, 1)
                    }))
                    .chain([alice.clone(), bob.clone()]);
                for solver in solvers {
                    let _ = Balances::deposit_creating(&solver, 1_000 * UNIT);
                    assert_ok!(QuantumComputeMempool::register_solver(
                        RuntimeOrigin::signed(solver),
                        MinerType::Cpu,
                    ));
                }
                for real in &reals {
                    assert_ok!(Proxy::add_proxy(
                        RuntimeOrigin::signed(real.clone()),
                        alice.clone().into(),
                        configs::ProxyType::Any,
                        0,
                    ));
                }
                let commit = |order_id: u64, salt: u16| -> RuntimeCall {
                    pallet_quantum_compute_mempool::Call::commit_answer {
                        order_id,
                        commitment: sp_core::H256::repeat_byte(salt as u8),
                    }
                    .into()
                };
                let normal = <Runtime as frame_system::Config>::BlockWeights::get()
                    .get(DispatchClass::Normal)
                    .max_total
                    .expect("Normal has a maximum")
                    .ref_time();
                let consumed = || {
                    frame_system::BlockWeight::<Runtime>::get()
                        .get(DispatchClass::Normal)
                        .ref_time()
                };
                let mut nonces = (0, 0);
                let mut apply = |by_bob: bool, call: RuntimeCall| -> u64 {
                    let (pair, who, nonce) = if by_bob {
                        nonces.1 += 1;
                        (&plain, bob.clone(), nonces.1 - 1)
                    } else {
                        nonces.0 += 1;
                        (&sender, alice.clone(), nonces.0 - 1)
                    };
                    let before = consumed();
                    let applied = Executive::apply_extrinsic(signed_test_extrinsic(
                        pair,
                        who.into(),
                        call,
                        nonce,
                    ));
                    assert!(matches!(applied, Ok(Ok(()))), "{applied:?}");
                    consumed() - before
                };
                let batch_all = |calls: Vec<RuntimeCall>| -> RuntimeCall {
                    pallet_utility::Call::<Runtime>::batch_all {
                        calls: calls.into_iter().map(Into::into).collect(),
                    }
                    .into()
                };
                // Ceiling from two batches of `small` and `large` commits; the
                // marginal it fits is kept in `fitted` for the pins below.
                let fitted = core::cell::Cell::new(0u64);
                // The decode weight each commit of a batch adds: the
                // runtime's `decode_extrinsic` over the charged length the
                // batch grows by per commit.
                let decode_slope = |small: RuntimeCall, large: RuntimeCall, n: u64| -> u64 {
                    use frame_system::ExtensionsWeightInfo as _;
                    let charged = |call: RuntimeCall| {
                        Executive::charged_len(&signed_test_extrinsic(
                            &sender,
                            alice.clone().into(),
                            call,
                            0,
                        ))
                    };
                    let decode = |len: usize| {
                        <Runtime as frame_system::Config>::ExtensionsWeightInfo::decode_extrinsic(
                            u32::try_from(len).expect("fits"),
                        )
                        .ref_time()
                    };
                    // A generated table has a fixed term, so take the difference of the two
                    // decode weights, not the decode weight of the difference.
                    (decode(charged(large)) - decode(charged(small))) / n
                };
                let ceiling = |small: u64, large: u64, w_small: u64, w_large: u64| {
                    let marginal = (w_large - w_small) / (large - small);
                    fitted.set(marginal);
                    (normal - (w_small - small * marginal)) / marginal
                };
                // D10 (claude): the fits are pinned to the runtime's weights,
                // within 0.1%, on the marginal `ceiling` itself fitted -- a
                // fit that drifts low errs toward passing the bound test.
                // Plain: a commit's call weight plus `batch_all`'s per-call
                // slope. `as_derivative`: that plus `as_derivative`'s own
                // weight and the read-write it adds. Both also pay, per
                // commit, the decode weight of the length the commit adds
                // to the extrinsic's charged length (stable2612 #14359:
                // `CheckWeight` books `decode_extrinsic(charged length)`),
                // `decode_slope` below.
                let pin = |form: &str, expected: u64| {
                    let marginal = fitted.get();
                    assert!(
                        marginal.abs_diff(expected).saturating_mul(1_000) <= expected,
                        "the {form} form's fitted marginal is {marginal} ps, expected {expected} ps"
                    );
                };
                let (plain_marginal, derivative_marginal) = {
                    use pallet_utility::WeightInfo as _;
                    type U = <Runtime as pallet_utility::Config>::WeightInfo;
                    let plain = pallet_quantum_compute_mempool::weights::commit_answer_call_weight::<
                        Runtime,
                    >()
                    .ref_time()
                        + (U::batch_all(1).ref_time() - U::batch_all(0).ref_time());
                    let derivative = U::as_derivative()
                        .saturating_add(
                            <Runtime as frame_system::Config>::DbWeight::get().reads_writes(1, 1),
                        )
                        .ref_time();
                    (plain, plain + derivative)
                };
                let mut forms = Vec::new();
                frame_system::BlockWeight::<Runtime>::kill();
                forms.push(("single", normal / apply(true, commit(0, 0))));
                let wrapped = |form: usize, i: u16| -> RuntimeCall {
                    let call = Box::new(commit(0, i).into());
                    match form {
                        0 => {
                            pallet_utility::Call::<Runtime>::as_derivative { index: i, call }.into()
                        }
                        1 => pallet_multisig::Call::<Runtime>::as_multi_threshold_1 {
                            other_signatories: vec![others[usize::from(i)].clone()],
                            call,
                        }
                        .into(),
                        _ => pallet_proxy::Call::<Runtime>::proxy {
                            real: reals[usize::from(i)].clone().into(),
                            force_proxy_type: None,
                            call,
                        }
                        .into(),
                    }
                };
                for (form, name) in ["as_derivative", "as_multi_threshold_1", "proxy"]
                    .into_iter()
                    .enumerate()
                {
                    frame_system::BlockWeight::<Runtime>::kill();
                    let small = apply(
                        false,
                        batch_all((0..64).map(|i| wrapped(form, i)).collect()),
                    );
                    let large = apply(
                        false,
                        batch_all((64..N).map(|i| wrapped(form, i)).collect()),
                    );
                    let fit = ceiling(64, u64::from(N) - 64, small, large);
                    if form == 0 {
                        let decode = decode_slope(
                            batch_all((0..64).map(|i| wrapped(form, i)).collect()),
                            batch_all((64..N).map(|i| wrapped(form, i)).collect()),
                            u64::from(N) - 128,
                        );
                        pin(name, derivative_marginal + decode);
                    }
                    forms.push((name, fit));
                }
                // Nested: one `as_derivative` over a `batch` of K commits.
                let nested = |range: core::ops::Range<u16>| -> RuntimeCall {
                    batch_all(
                        range
                            .map(|i| {
                                pallet_utility::Call::<Runtime>::as_derivative {
                                    index: i,
                                    call: Box::new(
                                        pallet_utility::Call::<Runtime>::batch {
                                            calls: (0..K).map(|o| commit(o, i).into()).collect(),
                                        }
                                        .into(),
                                    ),
                                }
                                .into()
                            })
                            .collect(),
                    )
                };
                frame_system::BlockWeight::<Runtime>::kill();
                let small = apply(false, nested(1_000..1_004));
                let large = apply(false, nested(1_004..1_020));
                forms.push(("nested", ceiling(4 * K, 16 * K, small, large)));
                // Plain: one solver over many open orders, no wrapper.
                frame_system::BlockWeight::<Runtime>::kill();
                let small = apply(true, batch_all((1..33).map(|o| commit(o, 1)).collect()));
                let large = apply(true, batch_all((33..576).map(|o| commit(o, 1)).collect()));
                let plain = ceiling(32, 543, small, large);
                let decode = decode_slope(
                    batch_all((1..33).map(|o| commit(o, 1)).collect()),
                    batch_all((33..576).map(|o| commit(o, 1)).collect()),
                    543 - 32,
                );
                pin("plain", plain_marginal + decode);
                forms.push(("plain", plain));
                forms
            })
    }

    /// The most commits a full Normal class can admit, whatever the form
    /// (mythos finding A, claude): the Normal maximum over
    /// `commit_answer_call_weight`, the commit's declared charged weight, with
    /// no extension, base or container weight -- each of those only lowers
    /// the count, so no form can beat it, and no form needs listing. About
    /// 2,209 at bot `0cc95c2`, 2,216 at bot `7be4441`. The cleanup's liveness
    /// figures use it (the historical ones below at `0cc95c2`).
    fn commit_inflow_bound() -> u64 {
        use frame_support::dispatch::DispatchClass;
        <Runtime as frame_system::Config>::BlockWeights::get()
            .get(DispatchClass::Normal)
            .max_total
            .expect("Normal has a maximum")
            .ref_time()
            / pallet_quantum_compute_mempool::weights::commit_answer_call_weight::<Runtime>()
                .ref_time()
    }

    /// The commit inflow bound holds every measured form (mythos finding A):
    /// at bot `7be4441` a full Normal class admits 827 single signed commits,
    /// 1,355 through `as_derivative`, 1,317 through multisig, 1,292 through
    /// proxy, 1,821 nested and 1,853 plain, all under the bound of 2,216,
    /// which this pins within about 5% (at bot `0cc95c2`, before the
    /// stable2612 decode weight: 1,006, 1,732, 1,704, 1,646, 2,168, 2,191 and
    /// 2,209). Lists every form over it. `commit_inflow_forms` also pins the plain and `as_derivative`
    /// fits to the runtime's weights (D10), so a fit that drifts low can't
    /// pass here unseen.
    #[test]
    fn every_commit_form_stays_under_the_inflow_bound() {
        let bound = commit_inflow_bound();
        assert!(
            (2_100..=2_320).contains(&bound),
            "the commit inflow bound is {bound}"
        );
        let over: Vec<String> = commit_inflow_forms()
            .into_iter()
            .filter(|&(_, ceiling)| ceiling > bound)
            .map(|(form, ceiling)| format!("{form}: {ceiling} commits a block, over {bound}"))
            .collect();
        assert!(over.is_empty(), "{over:#?}");
    }

    /// L6, test A: the cleanup hook's minimum reserve -- the counter read,
    /// one pass's fixed cost, its extra read and one entry -- fits its half
    /// share of the non-Normal headroom of the worst block outside session
    /// rotations and the era's two election-snapshot blocks (E1b, E1d:
    /// `worst_case_headroom`), so even such a block makes progress.
    #[test]
    fn commitment_cleanup_reserve_fits_the_worst_block_outside_rotations_and_snapshots() {
        let headroom = worst_case_headroom();
        assert!(
            cleanup_cost(1) <= headroom / 2,
            "{} > {}",
            cleanup_cost(1),
            headroom / 2
        );
    }

    /// L6, test B: a full `MaxCommitmentCleanupPerBlock` pass, with its
    /// reserve, fits an empty block (`max_block` less the initialisation
    /// allowance): the cap bounds one pass to the block, not just the
    /// benchmark range.
    #[test]
    fn a_full_commitment_cleanup_pass_fits_an_empty_block() {
        let (empty, _) = cleanup_room();
        let cap =
            <Runtime as pallet_quantum_compute_mempool::Config>::MaxCommitmentCleanupPerBlock::get(
            );
        assert_eq!(cap, 4_096);
        assert!(
            cleanup_cost(cap) <= empty,
            "{} > {empty}",
            cleanup_cost(cap)
        );
    }

    /// L6, test C -- a REGRESSION GUARD FOR B8b's measured weights: in the
    /// worst block outside session rotations and the era's two
    /// election-snapshot blocks (E1d) -- the Normal class full, the
    /// mempool's worst `on_initialize`, every other pallet's
    /// `on_initialize`, the timestamp inherent and an ordinary block's
    /// `PostInherents` and `on_poll`, on production-like state (E1b, E1d:
    /// `worst_case_headroom`) -- the cleanup's half share of what is left
    /// still drains at least 850 entries. With the reference weights from
    /// bot `2e012d2`, it drains 1,157. Capacity rose because the separately
    /// charged `sweep_answers` benchmark now measures payload removals that
    /// the finalisation and pruning benchmarks previously included. This
    /// block includes eight finalisations, eight prunes, eight bucket visits
    /// for each pass and eight answer sweeps.
    ///
    /// Why 850 (owner decision, reconfirmed 2026-12-04): a full Normal class
    /// admits at most about 2,209 commits (`commit_inflow_bound`: its maximum
    /// over a commit's call weight, at bot `0cc95c2`; every form a signer can
    /// use stays under it, `commit_inflow_forms`), so a block that drains
    /// only 850 lets commitment storage grow by up to about 2,209 - 850 =
    /// 1,359 entries. The backlog drains once the spam stops (owner decision,
    /// option (i)). The commit price cannot raise this figure: it sets what
    /// the spam costs, not what a block drains.
    ///
    /// Historical estimates below use bot `0cc95c2` before answer sweeps.
    /// Under sustained spam, assume this block, not an ordinary one. Since U1
    /// an order is charged by the path it took, an unsolved one 14.6 entries
    /// of the cleanup's half-share drain (finalised and pruned), a solved one
    /// 125.4 (`on_initialize_weight`). Eight solved orders a block, the cap,
    /// make this block: each charges at least a minimal `propose_job` (1.5627
    /// ms) and a winning `submit_solution` at its caps (13.6165 ms:
    /// `WeightInfo::submit_solution(MaxNodes, MaxEdges, MaxSolutions)`, the
    /// most of its five benches, plus any transform steps run; a reveal costs
    /// more), so they leave room for about 2,030 commits against this block's
    /// drain of 949, and the queue grows by about 1,081 entries a block.
    /// Commit spam alone grows it too: an ordinary block drains about 1,960
    /// against the 2,209, about 249 a block, and unsolved orders don't change
    /// that much (about 260 to 346).
    ///
    /// Not priced here: `on_idle` starts at pallet `n % 32`, so in 4 of
    /// every 32 blocks miner-registry runs before the mempool; with a
    /// retention backlog its pass takes about 126.5 ms (its
    /// `prune_participation` of 1,000 entries, bot `0cc95c2`). Against the
    /// inflow bound (`commit_inflow_bound`, about 2,209), an ordinary block
    /// then drains 1,460, so the queue grows by about 749 entries in each such
    /// block, and the worst block 449 against about 2,030, about 1,581.
    /// Revive's deletion queue cannot be filled by an attacker since
    /// `d02e6a6`. The voter-snapshot block with an ordinary hook drains 1,429
    /// (1,329 at 1,024 nominators): the queue grows by about 780 (880).
    #[test]
    fn commitment_cleanup_drains_at_least_850_in_the_worst_block_outside_rotations_and_snapshots() {
        let headroom = worst_case_headroom();
        let fixed = cleanup_cost(0);
        let per_entry = cleanup_cost(1) - fixed;
        let cap =
            <Runtime as pallet_quantum_compute_mempool::Config>::MaxCommitmentCleanupPerBlock::get(
            );
        let drained = ((headroom / 2).saturating_sub(fixed) / per_entry).min(u64::from(cap));
        println!("commitment cleanup: drained={drained}");
        assert!(
            drained >= 850,
            "drained {drained} in the worst block outside rotations and snapshots < 850"
        );
    }

    #[test]
    fn reveal_proof_envelope_is_pinned_under_its_floor() {
        use frame_support::{dispatch::GetDispatchInfo, traits::Hooks};
        use pallet_quantum_compute_mempool::weights::{
            reveal_solution_proof_envelope, REVEAL_SOLUTION_PROOF_FLOOR,
            SUBMIT_SOLUTION_PROOF_FLOOR,
        };
        <QuantumComputeMempool as Hooks<BlockNumber>>::integrity_test();
        // QUI-2812 adds up to 20 identity probes and 19 more removals
        // to the submission and commitment. Count even write-only keys.
        // 1,222,619 + 5,058 + 20 × 5,070 + 19 × (105,156 + 5,051).
        let envelope = reveal_solution_proof_envelope::<Runtime>();
        assert_eq!(envelope, 3_423_010);
        assert!(envelope <= REVEAL_SOLUTION_PROOF_FLOOR);
        assert!(SUBMIT_SOLUTION_PROOF_FLOOR < REVEAL_SOLUTION_PROOF_FLOOR);
        let call: RuntimeCall = pallet_quantum_compute_mempool::Call::reveal_solution {
            order_id: 0,
            solutions: Default::default(),
            payee: None,
            salt: [0; 32],
        }
        .into();
        let info = call.get_dispatch_info();
        assert!(info.call_weight.proof_size() >= REVEAL_SOLUTION_PROOF_FLOOR);
        let limits = <Runtime as frame_system::Config>::BlockWeights::get();
        let normal = limits.get(frame_support::dispatch::DispatchClass::Normal);
        assert!(info.call_weight.all_lte(normal.max_extrinsic.unwrap()));
    }

    /// W3-001 B5d4: known-answer vectors for `answer_commitment`, so an
    /// off-chain miner can check its tag, field order and payee encoding. The
    /// hex values were computed independently (Python `hashlib.blake2b`,
    /// digest size 32) from the bytes spelled out below.
    #[test]
    fn answer_commitment_known_answer_vectors() {
        use codec::Encode;
        use frame_support::BoundedVec;
        use pallet_quantum_compute_mempool::types::WinnerPayee;
        let solver = AccountId::new([0x11; 32]);
        let salt = [0x33u8; 32];
        let solutions = BoundedVec::truncate_from(vec![
            BoundedVec::truncate_from(vec![1i8, -1, 1, -1]),
            BoundedVec::truncate_from(vec![-1i8, -1, 1, 1]),
        ]);
        // SCALE: compact(2) rows, each compact(4) spins as i8.
        assert_eq!(
            solutions.encode(),
            [0x08, 0x10, 0x01, 0xff, 0x01, 0xff, 0x10, 0xff, 0xff, 0x01, 0x01]
        );
        assert_eq!(
            hex::encode(sp_io::hashing::blake2_256(&solutions.encode())),
            "93565f7117e49bc0cf1d84cc15e16f68d5e87cb30951b49adb0236fd35727218"
        );
        let payee = WinnerPayee::V1 {
            chain_id: 20033,
            address: sp_core::H160::repeat_byte(0x22),
        };
        // The preimage: the 21 tag bytes (no length prefix), `order_id` as
        // u64 LE, the 32-byte account, the solutions hash, the payee as an
        // `Option` (0x00, or 0x01 then variant 0x00, `chain_id` u64 LE and the
        // 20 address bytes), then the 32 salt bytes: 126 or 155 bytes.
        for (payee, preimage_len, expected) in [
            (
                None,
                126,
                "64d23969b80227766ee9ccb0c1b34d652aceafcfe3894ec6ebdb4baf34fa8d60",
            ),
            (
                Some(payee),
                155,
                "f45d03413da58b61fd62d6f0167f498bd333b8c2d2dabac8aaface2c0683f5b4",
            ),
        ] {
            let mut preimage = b"quip-answer-commit-v1".to_vec();
            preimage.extend_from_slice(&7u64.to_le_bytes());
            preimage.extend_from_slice(solver.as_ref());
            preimage.extend_from_slice(&sp_io::hashing::blake2_256(&solutions.encode()));
            preimage.extend_from_slice(&payee.encode());
            preimage.extend_from_slice(&salt);
            assert_eq!(preimage.len(), preimage_len);
            let commitment =
                QuantumComputeMempool::answer_commitment(7, &solver, &solutions, &payee, &salt);
            assert_eq!(commitment.0, sp_io::hashing::blake2_256(&preimage));
            assert_eq!(hex::encode(commitment.0), expected);
        }
    }

    #[test]
    fn signed_payee_batch_binds_signer_and_rolls_back_failed_correlation() {
        use frame_support::{assert_ok, traits::Currency};
        use pallet_quantum_compute_mempool::{
            types::*, NextOrderId, OrderPayeeRequirements, OrderPayees,
        };
        let mut genesis = RuntimeGenesisConfig::default();
        genesis.quantum_compute_mempool.default_ising_spec_builder = Some(AccountId::new([1; 32]));
        let mut ext = sp_io::TestExternalities::new(genesis.build_storage().unwrap());
        ext.execute_with(|| {
            System::set_block_number(1);
            let signer = HybridPair::from_string("//Alice", None).unwrap();
            let caller = account_id_from_public(&signer.public());
            <Balances as Currency<AccountId>>::make_free_balance_be(&caller, 100 * UNIT);
            assert_ok!(QuantumComputeMempool::register_solver(
                RuntimeOrigin::signed(caller.clone()),
                MinerType::Cpu
            ));
            let spec = QuantumComputeMempool::default_ising_spec_id();
            // Runtime genesis must seed the canonical spec and empty payee maps.
            assert!(pallet_quantum_compute_mempool::JobSpecs::<Runtime>::contains_key(spec));
            assert!(OrderPayees::<Runtime>::iter().next().is_none());
            assert!(OrderPayeeRequirements::<Runtime>::iter().next().is_none());
            for (nonce, chain_id) in [(0, 1), (1, 20033)] {
                let destination = WinnerPayee::V1 {
                    chain_id,
                    address: sp_core::H160::repeat_byte(7),
                };
                let calls = vec![
                    RuntimeCall::System(frame_system::Call::remark_with_event {
                        remark: b"correlation-test".to_vec(),
                    }),
                    RuntimeCall::QuantumComputeMempool(
                        pallet_quantum_compute_mempool::Call::propose_job_with_payee_requirement {
                            spec_id: spec,
                            ising_params: IsingParams {
                                nodes: vec![0, 1].try_into().unwrap(),
                                edges: vec![(0, 1)].try_into().unwrap(),
                                h_values: vec![0, 0].try_into().unwrap(),
                                j_values: vec![-1000].try_into().unwrap(),
                                max_energy_milli: None,
                                min_diversity_milli: None,
                                min_solutions: None,
                            },
                            reward: UNIT,
                            mode: JobMode::Open,
                            resolution: RewardResolution::SingleBest,
                            deadline_blocks: 10,
                            block_wait: 5,
                            delivery: ResultDelivery::OnChainOnly,
                            required_chain_id: 20033,
                        },
                    ),
                    RuntimeCall::QuantumComputeMempool(
                        pallet_quantum_compute_mempool::Call::submit_solution_with_payee {
                            order_id: 0,
                            solutions: vec![vec![1, 1].try_into().unwrap()].try_into().unwrap(),
                            payee: destination,
                        },
                    ),
                ];
                let call = RuntimeCall::Utility(pallet_utility::Call::batch_all {
                    calls: calls.into_iter().map(Into::into).collect(),
                });
                let xt = signed_test_extrinsic(&signer, Address::Id(caller.clone()), call, nonce);
                let result = Executive::apply_extrinsic(xt).unwrap();
                if nonce == 0 {
                    assert_eq!(
                        result.unwrap_err(),
                        pallet_quantum_compute_mempool::Error::<Runtime>::PayeeChainMismatch.into()
                    );
                    assert_eq!(NextOrderId::<Runtime>::get(), 0);
                    assert_eq!(Balances::reserved_balance(&caller), EXISTENTIAL_DEPOSIT);
                    assert!(OrderPayeeRequirements::<Runtime>::get(0).is_none());
                    assert!(OrderPayees::<Runtime>::get(0, &caller).is_none());
                    assert!(!System::events().iter().any(|event| matches!(
                        event.event,
                        RuntimeEvent::System(frame_system::Event::Remarked { .. })
                    )));
                } else {
                    assert_ok!(result);
                    assert_eq!(NextOrderId::<Runtime>::get(), 1);
                    // W1-006: the reward is in the order's escrow account; the
                    // caller's reserve is its solver deposit plus the order's
                    // storage deposit (W3-006).
                    assert_eq!(
                        Balances::reserved_balance(&caller),
                        EXISTENTIAL_DEPOSIT
                            + pallet_quantum_compute_mempool::OrderDeposit::<Runtime>::get(0)
                                .unwrap_or(0)
                    );
                    assert_eq!(
                        Balances::free_balance(QuantumComputeMempool::escrow_account(0)),
                        UNIT
                    );
                    assert_eq!(OrderPayees::<Runtime>::get(0, &caller), Some(destination));
                    assert_eq!(OrderPayees::<Runtime>::iter_prefix(0).count(), 1);
                    assert_eq!(OrderPayeeRequirements::<Runtime>::get(0), Some(20033));
                }
            }
        });
    }

    #[test]
    fn production_proposer_limit_counts_outstanding_orders() {
        use frame_support::{
            assert_noop, assert_ok,
            traits::{Currency, Hooks},
        };
        use pallet_quantum_compute_mempool::{types::*, JobSpecs, ProposerOrders};
        let mut ext =
            sp_io::TestExternalities::new(RuntimeGenesisConfig::default().build_storage().unwrap());
        ext.execute_with(|| {
            System::set_block_number(1);
            let proposer = AccountId::new([1; 32]);
            assert!(ProposerOrders::<Runtime>::get(&proposer).is_empty());
            assert_eq!(
                <Runtime as pallet_quantum_compute_mempool::Config>::MaxOrdersPerProposer::get(),
                32
            );
            <Balances as Currency<AccountId>>::make_free_balance_be(&proposer, 100 * UNIT);
            assert_ok!(QuantumComputeMempool::register_job_spec(
                RuntimeOrigin::root(),
                proposer.clone(),
                b"cap-test".to_vec().try_into().unwrap(),
                Formulation::Ising,
                None,
                None
            ));
            let spec = JobSpecs::<Runtime>::iter_keys().next().unwrap();
            let propose = || {
                QuantumComputeMempool::propose_job(
                    RuntimeOrigin::signed(proposer.clone()),
                    spec,
                    IsingParams {
                        nodes: vec![0, 1].try_into().unwrap(),
                        edges: vec![(0, 1)].try_into().unwrap(),
                        h_values: vec![0, 0].try_into().unwrap(),
                        j_values: vec![-1000].try_into().unwrap(),
                        max_energy_milli: None,
                        min_diversity_milli: None,
                        min_solutions: None,
                    },
                    UNIT,
                    JobMode::Open,
                    RewardResolution::SingleBest,
                    10,
                    // W3-001 C3: block_wait at MinBlockWait (4).
                    4,
                    ResultDelivery::OnChainOnly,
                )
            };
            for _ in 0..32 {
                assert_ok!(propose());
            }
            assert_noop!(
                propose(),
                pallet_quantum_compute_mempool::Error::<Runtime>::OrderLimitReached
            );
            // Outstanding (open) orders hold their slots until they close.
            for block in 2..=10 {
                System::set_block_number(block);
                QuantumComputeMempool::on_initialize(block);
            }
            assert_eq!(ProposerOrders::<Runtime>::get(&proposer).len(), 32);
            // W3-006: unsolved, so each closes at expiry (block 11), at most 8
            // finalisations per block, and frees exactly its own slot.
            System::set_block_number(11);
            QuantumComputeMempool::on_initialize(11);
            assert_eq!(ProposerOrders::<Runtime>::get(&proposer).len(), 24);
            assert_ok!(propose());
            assert_eq!(ProposerOrders::<Runtime>::get(&proposer).len(), 25);
        });
    }

    #[test]
    fn h4_multisig_uses_hash_approval_then_executes_full_call() {
        use frame_support::{dispatch::GetDispatchInfo, traits::Currency, weights::Weight};

        let mut ext =
            sp_io::TestExternalities::new(RuntimeGenesisConfig::default().build_storage().unwrap());

        ext.execute_with(|| {
            System::set_block_number(1);

            let alice = HybridPair::from_string("//Alice", None).unwrap();
            let bob = HybridPair::from_string("//Bob", None).unwrap();
            let charlie = HybridPair::from_string("//Charlie", None).unwrap();
            let target = account_id_from_public(
                &HybridPair::from_string("//Dave", None).unwrap().public(),
            );
            let mut signatories = vec![
                account_id_from_public(&alice.public()),
                account_id_from_public(&bob.public()),
                account_id_from_public(&charlie.public()),
            ];
            signatories.sort();

            for account in &signatories {
                <Balances as Currency<AccountId>>::make_free_balance_be(account, 100 * UNIT);
            }
            let multisig = Multisig::multi_account_id(&signatories, 2);
            <Balances as Currency<AccountId>>::make_free_balance_be(&multisig, 10 * UNIT);

            let inner: RuntimeCall = BalancesCall::transfer_allow_death {
                dest: Address::Id(target.clone()),
                value: 3 * UNIT,
            }
            .into();
            let call_hash = sp_io::hashing::blake2_256(&inner.encode());

            let first_account = account_id_from_public(&alice.public());
            let mut first_others = signatories
                .iter()
                .filter(|account| **account != first_account)
                .cloned()
                .collect::<Vec<_>>();
            first_others.sort();
            let approval: RuntimeCall = pallet_multisig::Call::approve_as_multi {
                threshold: 2,
                other_signatories: first_others,
                maybe_timepoint: None,
                call_hash,
                max_weight: Weight::zero(),
            }
            .into();
            let approval_xt = signed_test_extrinsic(
                &alice,
                Address::Id(first_account),
                approval,
                0,
            );
            let approval_size = approval_xt.encode().len();
            assert!(Executive::apply_extrinsic(approval_xt).unwrap().is_ok());

            let timepoint = pallet_multisig::Multisigs::<Runtime>::get(&multisig, call_hash)
                .expect("first approval creates multisig state")
                .when;
            let final_account = account_id_from_public(&bob.public());
            let mut final_others = signatories
                .iter()
                .filter(|account| **account != final_account)
                .cloned()
                .collect::<Vec<_>>();
            final_others.sort();
            let final_call: RuntimeCall = pallet_multisig::Call::as_multi {
                threshold: 2,
                other_signatories: final_others,
                maybe_timepoint: Some(timepoint),
                max_weight: inner.get_dispatch_info().call_weight,
                call: alloc::boxed::Box::new(inner.into()),
            }
            .into();
            let final_xt =
                signed_test_extrinsic(&bob, Address::Id(final_account), final_call, 0);
            let final_size = final_xt.encode().len();
            assert!(Executive::apply_extrinsic(final_xt).unwrap().is_ok());

            eprintln!(
                "H4 multisig extrinsic sizes: approve_as_multi={approval_size}, as_multi={final_size}"
            );
            assert_eq!(Balances::free_balance(target), 3 * UNIT);
            assert!(pallet_multisig::Multisigs::<Runtime>::get(&multisig, call_hash).is_none());
        });
    }

    #[test]
    fn h4_utility_batch_all_and_derivative_transfer_work() {
        use frame_support::traits::Currency;
        use sp_core::crypto::Ss58Codec;

        let mut ext =
            sp_io::TestExternalities::new(RuntimeGenesisConfig::default().build_storage().unwrap());

        ext.execute_with(|| {
            System::set_block_number(1);

            let alice = HybridPair::from_string("//Alice", None).unwrap();
            let alice_account = account_id_from_public(&alice.public());
            <Balances as Currency<AccountId>>::make_free_balance_be(&alice_account, 100 * UNIT);

            let recipients = ["//Bob", "//Charlie", "//Dave"].map(|uri| {
                account_id_from_public(&HybridPair::from_string(uri, None).unwrap().public())
            });
            let calls = recipients
                .iter()
                .enumerate()
                .map(|(index, recipient)| {
                    RuntimeCall::from(BalancesCall::transfer_allow_death {
                        dest: Address::Id(recipient.clone()),
                        value: (index as Balance + 1) * UNIT,
                    })
                    .into()
                })
                .collect();
            let batch: RuntimeCall = pallet_utility::Call::batch_all { calls }.into();
            let batch_xt =
                signed_test_extrinsic(&alice, Address::Id(alice_account.clone()), batch, 0);
            assert!(Executive::apply_extrinsic(batch_xt).unwrap().is_ok());
            assert_eq!(Balances::free_balance(&recipients[0]), UNIT);
            assert_eq!(Balances::free_balance(&recipients[1]), 2 * UNIT);
            assert_eq!(Balances::free_balance(&recipients[2]), 3 * UNIT);

            let derivative = pallet_utility::derivative_account_id(alice_account.clone(), 7);
            <Balances as Currency<AccountId>>::make_free_balance_be(&derivative, 5 * UNIT);
            let derivative_target =
                account_id_from_public(&HybridPair::from_string("//Eve", None).unwrap().public());
            let derivative_call: RuntimeCall = pallet_utility::Call::as_derivative {
                index: 7,
                call: alloc::boxed::Box::new(
                    RuntimeCall::from(BalancesCall::transfer_allow_death {
                        dest: Address::Id(derivative_target.clone()),
                        value: 2 * UNIT,
                    })
                    .into(),
                ),
            }
            .into();
            let derivative_xt =
                signed_test_extrinsic(&alice, Address::Id(alice_account), derivative_call, 1);
            assert!(Executive::apply_extrinsic(derivative_xt).unwrap().is_ok());

            eprintln!(
                "utility derivative index 7 address: {}",
                derivative.to_ss58check()
            );
            assert_eq!(Balances::free_balance(derivative_target), 2 * UNIT);
        });
    }

    #[test]
    fn runtime_call_fits_utility_batching_limit() {
        assert!(core::mem::size_of::<RuntimeCall>() <= 1024);
    }

    #[test]
    fn h4_multisig_can_execute_utility_batch() {
        use frame_support::{dispatch::GetDispatchInfo, traits::Currency, weights::Weight};

        let mut ext =
            sp_io::TestExternalities::new(RuntimeGenesisConfig::default().build_storage().unwrap());

        ext.execute_with(|| {
            System::set_block_number(1);

            let alice = HybridPair::from_string("//Alice", None).unwrap();
            let bob = HybridPair::from_string("//Bob", None).unwrap();
            let charlie = HybridPair::from_string("//Charlie", None).unwrap();
            let mut signatories = vec![
                account_id_from_public(&alice.public()),
                account_id_from_public(&bob.public()),
                account_id_from_public(&charlie.public()),
            ];
            signatories.sort();
            for account in &signatories {
                <Balances as Currency<AccountId>>::make_free_balance_be(account, 100 * UNIT);
            }
            let multisig = Multisig::multi_account_id(&signatories, 2);
            <Balances as Currency<AccountId>>::make_free_balance_be(&multisig, 10 * UNIT);

            let recipients = ["//Dave", "//Eve"].map(|uri| {
                account_id_from_public(&HybridPair::from_string(uri, None).unwrap().public())
            });
            let inner: RuntimeCall = pallet_utility::Call::batch_all {
                calls: recipients
                    .iter()
                    .map(|recipient| {
                        RuntimeCall::from(BalancesCall::transfer_allow_death {
                            dest: Address::Id(recipient.clone()),
                            value: 2 * UNIT,
                        })
                        .into()
                    })
                    .collect(),
            }
            .into();
            let call_hash = sp_io::hashing::blake2_256(&inner.encode());

            let alice_account = account_id_from_public(&alice.public());
            let mut alice_others = signatories
                .iter()
                .filter(|account| **account != alice_account)
                .cloned()
                .collect::<Vec<_>>();
            alice_others.sort();
            let approval: RuntimeCall = pallet_multisig::Call::approve_as_multi {
                threshold: 2,
                other_signatories: alice_others,
                maybe_timepoint: None,
                call_hash,
                max_weight: Weight::zero(),
            }
            .into();
            let approval_xt =
                signed_test_extrinsic(&alice, Address::Id(alice_account), approval, 0);
            assert!(Executive::apply_extrinsic(approval_xt).unwrap().is_ok());

            let timepoint = pallet_multisig::Multisigs::<Runtime>::get(&multisig, call_hash)
                .expect("first approval creates multisig state")
                .when;
            let bob_account = account_id_from_public(&bob.public());
            let mut bob_others = signatories
                .iter()
                .filter(|account| **account != bob_account)
                .cloned()
                .collect::<Vec<_>>();
            bob_others.sort();
            let execution: RuntimeCall = pallet_multisig::Call::as_multi {
                threshold: 2,
                other_signatories: bob_others,
                maybe_timepoint: Some(timepoint),
                max_weight: inner.get_dispatch_info().call_weight,
                call: alloc::boxed::Box::new(inner.into()),
            }
            .into();
            let execution_xt = signed_test_extrinsic(&bob, Address::Id(bob_account), execution, 0);
            assert!(Executive::apply_extrinsic(execution_xt).unwrap().is_ok());

            assert_eq!(Balances::free_balance(&recipients[0]), 2 * UNIT);
            assert_eq!(Balances::free_balance(&recipients[1]), 2 * UNIT);
        });
    }

    #[test]
    fn h4_proxy_filters_calls_rejects_announcements_and_creates_pure_accounts() {
        use frame_support::traits::Currency;
        use sp_runtime::traits::{BlakeTwo256, Hash as _};

        let mut ext =
            sp_io::TestExternalities::new(RuntimeGenesisConfig::default().build_storage().unwrap());

        ext.execute_with(|| {
            System::set_block_number(1);

            let alice = HybridPair::from_string("//Alice", None).unwrap();
            let bob = HybridPair::from_string("//Bob", None).unwrap();
            let charlie = HybridPair::from_string("//Charlie", None).unwrap();
            let alice_account = account_id_from_public(&alice.public());
            let bob_account = account_id_from_public(&bob.public());
            let charlie_account = account_id_from_public(&charlie.public());
            for account in [&alice_account, &bob_account, &charlie_account] {
                <Balances as Currency<AccountId>>::make_free_balance_be(account, 100 * UNIT);
            }

            let add_immediate: RuntimeCall = pallet_proxy::Call::add_proxy {
                delegate: Address::Id(bob_account.clone()),
                proxy_type: configs::ProxyType::TransferOnly,
                delay: 0,
            }
            .into();
            let add_immediate_xt =
                signed_test_extrinsic(&alice, Address::Id(alice_account.clone()), add_immediate, 0);
            assert!(Executive::apply_extrinsic(add_immediate_xt)
                .unwrap()
                .is_ok());

            let recipient =
                account_id_from_public(&HybridPair::from_string("//Dave", None).unwrap().public());
            let transfer: RuntimeCall = BalancesCall::transfer_allow_death {
                dest: Address::Id(recipient.clone()),
                value: 4 * UNIT,
            }
            .into();
            let proxied_transfer: RuntimeCall = pallet_proxy::Call::proxy {
                real: Address::Id(alice_account.clone()),
                force_proxy_type: Some(configs::ProxyType::TransferOnly),
                call: alloc::boxed::Box::new(transfer.into()),
            }
            .into();
            let transfer_xt =
                signed_test_extrinsic(&bob, Address::Id(bob_account.clone()), proxied_transfer, 0);
            assert!(Executive::apply_extrinsic(transfer_xt).unwrap().is_ok());
            assert_eq!(Balances::free_balance(&recipient), 4 * UNIT);

            let rejected: RuntimeCall = pallet_proxy::Call::proxy {
                real: Address::Id(alice_account.clone()),
                force_proxy_type: Some(configs::ProxyType::TransferOnly),
                call: alloc::boxed::Box::new(
                    RuntimeCall::from(SystemCall::remark { remark: vec![1] }).into(),
                ),
            }
            .into();
            let rejected_xt =
                signed_test_extrinsic(&bob, Address::Id(bob_account.clone()), rejected, 1);
            assert!(Executive::apply_extrinsic(rejected_xt).unwrap().is_ok());
            assert!(System::events().iter().any(|record| matches!(
                &record.event,
                RuntimeEvent::Proxy(pallet_proxy::Event::ProxyExecuted { result: Err(_) })
            )));

            let add_delayed: RuntimeCall = pallet_proxy::Call::add_proxy {
                delegate: Address::Id(charlie_account.clone()),
                proxy_type: configs::ProxyType::TransferOnly,
                delay: 3,
            }
            .into();
            let add_delayed_xt =
                signed_test_extrinsic(&alice, Address::Id(alice_account.clone()), add_delayed, 1);
            assert!(Executive::apply_extrinsic(add_delayed_xt).unwrap().is_ok());

            let delayed_call: RuntimeCall = BalancesCall::transfer_keep_alive {
                dest: Address::Id(recipient),
                value: UNIT,
            }
            .into();
            let delayed_hash = BlakeTwo256::hash_of(&alloc::boxed::Box::new(delayed_call.clone()));
            let announce: RuntimeCall = pallet_proxy::Call::announce {
                real: Address::Id(alice_account.clone()),
                call_hash: delayed_hash,
            }
            .into();
            let announce_xt =
                signed_test_extrinsic(&charlie, Address::Id(charlie_account.clone()), announce, 0);
            assert!(Executive::apply_extrinsic(announce_xt).unwrap().is_ok());
            assert_eq!(
                pallet_proxy::Announcements::<Runtime>::get(&charlie_account)
                    .0
                    .len(),
                1
            );

            // The real account can reject the announced call immediately,
            // before the three-block execution delay has elapsed.
            let reject: RuntimeCall = pallet_proxy::Call::reject_announcement {
                delegate: Address::Id(charlie_account.clone()),
                call_hash: delayed_hash,
            }
            .into();
            let reject_xt =
                signed_test_extrinsic(&alice, Address::Id(alice_account.clone()), reject, 2);
            assert!(Executive::apply_extrinsic(reject_xt).unwrap().is_ok());
            assert!(
                pallet_proxy::Announcements::<Runtime>::get(&charlie_account)
                    .0
                    .is_empty()
            );

            let create_pure: RuntimeCall = pallet_proxy::Call::create_pure {
                proxy_type: configs::ProxyType::TransferOnly,
                delay: 0,
                index: 9,
            }
            .into();
            let create_pure_xt =
                signed_test_extrinsic(&alice, Address::Id(alice_account.clone()), create_pure, 3);
            assert!(Executive::apply_extrinsic(create_pure_xt).unwrap().is_ok());
            let pure = System::events()
                .iter()
                .find_map(|record| match &record.event {
                    RuntimeEvent::Proxy(pallet_proxy::Event::PureCreated { pure, .. }) => {
                        Some(pure.clone())
                    }
                    _ => None,
                })
                .expect("create_pure emits the custody account");
            assert!(pallet_proxy::Proxies::<Runtime>::contains_key(pure));
        });
    }

    #[test]
    fn h4_multisig_account_can_delegate_to_transfer_proxy() {
        use frame_support::{dispatch::GetDispatchInfo, traits::Currency, weights::Weight};

        let mut ext =
            sp_io::TestExternalities::new(RuntimeGenesisConfig::default().build_storage().unwrap());

        ext.execute_with(|| {
            System::set_block_number(1);

            let alice = HybridPair::from_string("//Alice", None).unwrap();
            let bob = HybridPair::from_string("//Bob", None).unwrap();
            let charlie = HybridPair::from_string("//Charlie", None).unwrap();
            let delegate = HybridPair::from_string("//Dave", None).unwrap();
            let mut signatories = vec![
                account_id_from_public(&alice.public()),
                account_id_from_public(&bob.public()),
                account_id_from_public(&charlie.public()),
            ];
            signatories.sort();
            for account in &signatories {
                <Balances as Currency<AccountId>>::make_free_balance_be(account, 100 * UNIT);
            }
            let delegate_account = account_id_from_public(&delegate.public());
            <Balances as Currency<AccountId>>::make_free_balance_be(&delegate_account, 100 * UNIT);
            let multisig = Multisig::multi_account_id(&signatories, 2);
            <Balances as Currency<AccountId>>::make_free_balance_be(&multisig, 20 * UNIT);

            let add_proxy: RuntimeCall = pallet_proxy::Call::add_proxy {
                delegate: Address::Id(delegate_account.clone()),
                proxy_type: configs::ProxyType::TransferOnly,
                delay: 0,
            }
            .into();
            let call_hash = sp_io::hashing::blake2_256(&add_proxy.encode());
            let alice_account = account_id_from_public(&alice.public());
            let mut alice_others = signatories
                .iter()
                .filter(|account| **account != alice_account)
                .cloned()
                .collect::<Vec<_>>();
            alice_others.sort();
            let approval: RuntimeCall = pallet_multisig::Call::approve_as_multi {
                threshold: 2,
                other_signatories: alice_others,
                maybe_timepoint: None,
                call_hash,
                max_weight: Weight::zero(),
            }
            .into();
            let approval_xt =
                signed_test_extrinsic(&alice, Address::Id(alice_account), approval, 0);
            assert!(Executive::apply_extrinsic(approval_xt).unwrap().is_ok());

            let timepoint = pallet_multisig::Multisigs::<Runtime>::get(&multisig, call_hash)
                .expect("first approval creates multisig state")
                .when;
            let bob_account = account_id_from_public(&bob.public());
            let mut bob_others = signatories
                .iter()
                .filter(|account| **account != bob_account)
                .cloned()
                .collect::<Vec<_>>();
            bob_others.sort();
            let execute_add: RuntimeCall = pallet_multisig::Call::as_multi {
                threshold: 2,
                other_signatories: bob_others,
                maybe_timepoint: Some(timepoint),
                max_weight: add_proxy.get_dispatch_info().call_weight,
                call: alloc::boxed::Box::new(add_proxy.into()),
            }
            .into();
            let execute_add_xt =
                signed_test_extrinsic(&bob, Address::Id(bob_account), execute_add, 0);
            assert!(Executive::apply_extrinsic(execute_add_xt).unwrap().is_ok());
            assert_eq!(pallet_proxy::Proxies::<Runtime>::get(&multisig).0.len(), 1);

            let recipient =
                account_id_from_public(&HybridPair::from_string("//Eve", None).unwrap().public());
            let proxy_transfer: RuntimeCall = pallet_proxy::Call::proxy {
                real: Address::Id(multisig.clone()),
                force_proxy_type: Some(configs::ProxyType::TransferOnly),
                call: alloc::boxed::Box::new(
                    RuntimeCall::from(BalancesCall::transfer_allow_death {
                        dest: Address::Id(recipient.clone()),
                        value: 3 * UNIT,
                    })
                    .into(),
                ),
            }
            .into();
            let proxy_transfer_xt =
                signed_test_extrinsic(&delegate, Address::Id(delegate_account), proxy_transfer, 0);
            assert!(Executive::apply_extrinsic(proxy_transfer_xt)
                .unwrap()
                .is_ok());
            assert_eq!(Balances::free_balance(recipient), 3 * UNIT);
        });
    }

    #[test]
    fn revive_configuration_matches_network_build() {
        assert_eq!(
            <Revive as frame_support::traits::PalletInfoAccess>::index(),
            14
        );
        assert_eq!(
            <EvmChainId as frame_support::traits::PalletInfoAccess>::index(),
            15
        );

        assert_eq!(configs::ReviveDepositPerByte::get(), 10 * MICRO_UNIT);
        assert_eq!(configs::ReviveDepositPerItem::get(), 200 * MILLI_UNIT);
        assert_eq!(
            configs::ReviveDepositPerChildTrieItem::get(),
            2 * MILLI_UNIT
        );
        assert_eq!(
            configs::ReviveCodeHashLockupDepositPercent::get(),
            sp_runtime::Perbill::from_percent(30)
        );
        assert_eq!(
            <<Runtime as pallet_revive::Config>::NativeToEthRatio as frame_support::traits::Get<
                u32,
            >>::get(),
            10u32.pow(18 - 12)
        );

        let mut ext =
            sp_io::TestExternalities::new(RuntimeGenesisConfig::default().build_storage().unwrap());
        ext.execute_with(|| {
            assert_eq!(
                <pallet_evm_chain_id::ChainId<Runtime> as frame_support::traits::Get<u64>>::get(),
                pallet_evm_chain_id::TESTNET_CHAIN_ID
            );
            assert_eq!(
                Revive::evm_base_fee(),
                sp_core::U256::from(1_000_000_000u64)
            );
        });
    }

    #[test]
    fn genesis_initializes_revive_account() {
        let mut ext =
            sp_io::TestExternalities::new(RuntimeGenesisConfig::default().build_storage().unwrap());

        ext.execute_with(|| {
            let account = Revive::account_id();
            assert!(System::account_exists(&account));

            assert_eq!(
                frame_system::Account::<Runtime>::get(&account).data.free,
                EXISTENTIAL_DEPOSIT
            );
        });
    }
}

// Create the runtime by composing the FRAME pallets that were previously configured.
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
    pub struct Runtime;

    #[runtime::pallet_index(0)]
    pub type System = frame_system;

    #[runtime::pallet_index(1)]
    pub type Timestamp = pallet_timestamp;

    #[runtime::pallet_index(2)]
    pub type Babe = pallet_babe;

    #[runtime::pallet_index(3)]
    pub type Grandpa = pallet_grandpa;

    #[runtime::pallet_index(4)]
    pub type Balances = pallet_balances;

    #[runtime::pallet_index(5)]
    pub type TransactionPayment = pallet_transaction_payment;

    // Pallet index 6 is retired. Spec 120 removed `pallet-sudo` so that Root is
    // reachable only through the council: a 2/3 motion dispatching via
    // `ValidatorAdmission::dispatch_as_root`. Never reuse index 6 for a new
    // pallet — its index is part of every stored storage key and extrinsic.

    // Pallet index 7 is retired. Never reuse it for a new pallet.

    #[runtime::pallet_index(8)]
    pub type Xqvm = pallet_xqvm;

    #[runtime::pallet_index(9)]
    pub type QuantumComputeMempool = pallet_quantum_compute_mempool;

    #[runtime::pallet_index(10)]
    pub type QuantumPow = pallet_quantum_pow;

    #[runtime::pallet_index(11)]
    pub type FaucetOps = pallet_faucet_ops;

    #[runtime::pallet_index(12)]
    pub type Session = pallet_session;

    #[runtime::pallet_index(13)]
    pub type MinerRegistry = pallet_miner_registry;

    #[runtime::pallet_index(14)]
    pub type Revive = pallet_revive;

    #[runtime::pallet_index(15)]
    pub type EvmChainId = pallet_evm_chain_id;

    #[runtime::pallet_index(16)]
    pub type Multisig = pallet_multisig;

    #[runtime::pallet_index(17)]
    pub type Utility = pallet_utility;

    #[runtime::pallet_index(18)]
    pub type Proxy = pallet_proxy;

    #[runtime::pallet_index(19)]
    pub type EmissionController = pallet_emission_controller;
    #[runtime::pallet_index(20)]
    pub type Foundation = pallet_collective<Instance1>;
    #[runtime::pallet_index(21)]
    pub type FoundationMembership = pallet_membership<Instance1>;
    #[runtime::pallet_index(22)]
    pub type ValidatorAdmission = pallet_validator_admission;
    #[runtime::pallet_index(23)]
    pub type Staking = pallet_staking;
    #[runtime::pallet_index(24)]
    pub type Historical = pallet_session::historical;
    #[runtime::pallet_index(25)]
    pub type MultiBlockElection = pallet_election_provider_multi_block;
    #[runtime::pallet_index(26)]
    pub type MultiBlockElectionVerifier = pallet_election_provider_multi_block::verifier;
    #[runtime::pallet_index(27)]
    pub type MultiBlockElectionUnsigned = pallet_election_provider_multi_block::unsigned;
    #[runtime::pallet_index(28)]
    pub type MultiBlockElectionSigned = pallet_election_provider_multi_block::signed;
    #[runtime::pallet_index(29)]
    pub type Authorship = pallet_authorship;
    #[runtime::pallet_index(30)]
    pub type Offences = pallet_offences;
    #[runtime::pallet_index(31)]
    pub type SlashPolicy = pallet_slash_policy;

    #[runtime::pallet_index(32)]
    pub type Vesting = pallet_vesting;
}
