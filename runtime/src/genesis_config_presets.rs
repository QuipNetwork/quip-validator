// This file is part of Substrate.

// Copyright (C) Parity Technologies (UK) Ltd.
// SPDX-License-Identifier: Apache-2.0

// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
// 	http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

mod legacy_dev_keys;
pub mod mainnet_allocation;
use mainnet_allocation::MainnetAllocation;

use crate::{
    AccountId, BalancesConfig, QuantumComputeMempoolConfig, RuntimeGenesisConfig, SessionConfig,
    SessionKeys, BABE_GENESIS_EPOCH_CONFIG,
};
use alloc::{collections::BTreeSet, format, string::String, vec, vec::Vec};
use codec::Encode;
use frame_support::build_struct_json_patch;
use quip_crypto_primitives::substrate::ed25519_fndsa512::{
    Pair as HybridGrandpaPair, Public as HybridGrandpaPublic,
};
use quip_crypto_primitives::substrate::sr25519_fndsa512::{
    Pair as HybridBabePair, Public as HybridBabePublic,
};
use quip_transaction_crypto::{account_id_from_public, HybridPair as HybridTxPair};
use serde_json::Value;
use sp_consensus_babe::AuthorityId as BabeId;
use sp_consensus_grandpa::AuthorityId as GrandpaId;
use sp_core::crypto::ByteArray;
use sp_core::Pair as _;
use sp_genesis_builder::{self, PresetId};
use sp_keyring::Ed25519Keyring;
use sp_keyring::Sr25519Keyring;

pub const LOCAL_THREE_VALIDATOR_RUNTIME_PRESET: &str = "local_three_validator";
pub const REHEARSAL_RUNTIME_PRESET: &str = "validator_rehearsal";

/// Identifier for the historical public testnet policy preset, kept for auditing.
///
/// Its output uses the caller's runtime artifact; rebuilding it does not reproduce
/// the published live genesis. The node's live aliases instead load the exact
/// byte-pinned `chain-specs/quip-testnet.json`, including its historical runtime.
pub const QUIP_TESTNET_RUNTIME_PRESET: &str = "quip_testnet";

fn babe_authority_from_seed(seed: &str) -> BabeId {
    HybridBabePair::from_string(seed, None)
        .expect("well-known dev seeds are valid for hybrid BABE authorities")
        .public()
        .into()
}

fn grandpa_authority_from_seed(seed: &str) -> GrandpaId {
    HybridGrandpaPair::from_string(seed, None)
        .expect("well-known dev seeds are valid for hybrid GRANDPA authorities")
        .public()
        .into()
}

fn tx_account_from_seed(seed: &str) -> AccountId {
    let pair = HybridTxPair::from_string(seed, None)
        .expect("well-known dev seeds are valid for hybrid transaction accounts");
    account_id_from_public(&pair.public())
}

/// Parse a hex string (with or without `0x` prefix, leading/trailing whitespace
/// from `include_str!`-loaded files is tolerated) into the raw byte vector.
///
/// `source` is the human-readable origin (e.g. the operator hex filename); it
/// is interpolated into the panic message so a malformed operator-supplied
/// file is identifiable from the runtime panic alone.
fn try_decode_hex(hex: &str, source: &str) -> Result<Vec<u8>, String> {
    sp_core::bytes::from_hex(hex.trim()).map_err(|e| format!("{source}: malformed hex: {e:?}"))
}

/// Build a BABE authority id from raw hybrid public key bytes.
///
/// The bytes must be the 929-byte SCALE-encoded `sr25519_fndsa512::Public`
/// (sr25519 32-byte prefix followed by the FN-DSA-512 public key). Used by
/// [`quip_testnet_config_genesis`] to commit operator-submitted public material
/// directly into genesis.
fn babe_authority_from_public_hex(hex: &str, source: &str) -> BabeId {
    try_babe_authority_from_public_hex(hex, source).unwrap_or_else(|e| panic!("{e}"))
}

fn try_babe_authority_from_public_hex(hex: &str, source: &str) -> Result<BabeId, String> {
    HybridBabePublic::from_slice(&try_decode_hex(hex, source)?)
        .map(Into::into)
        .map_err(|_| format!("{source}: hybrid BABE public has wrong byte length"))
}

/// Build a GRANDPA authority id from raw hybrid public key bytes.
fn grandpa_authority_from_public_hex(hex: &str, source: &str) -> GrandpaId {
    try_grandpa_authority_from_public_hex(hex, source).unwrap_or_else(|e| panic!("{e}"))
}

fn try_grandpa_authority_from_public_hex(hex: &str, source: &str) -> Result<GrandpaId, String> {
    HybridGrandpaPublic::from_slice(&try_decode_hex(hex, source)?)
        .map(Into::into)
        .map_err(|_| format!("{source}: hybrid GRANDPA public has wrong byte length"))
}

/// Build a transaction account id from its 32-byte raw hex (the `tx_account_hex`
/// emitted by `derive_genesis_keys`).
fn tx_account_from_hex(hex: &str, source: &str) -> AccountId {
    try_tx_account_from_hex(hex, source).unwrap_or_else(|e| panic!("{e}"))
}

fn try_tx_account_from_hex(hex: &str, source: &str) -> Result<AccountId, String> {
    let bytes = try_decode_hex(hex, source)?;
    let array: [u8; 32] = bytes
        .as_slice()
        .try_into()
        .map_err(|_| format!("{source}: tx account hex must decode to exactly 32 bytes"))?;
    Ok(AccountId::new(array))
}

// Returns the genesis config presets populated with given parameters.
//
// Each authority is a triple of `(account, babe, grandpa)`. The same account is
// used as both validator stash and controller in `pallet-session`, which is
// used as both stash and controller in classic staking.
struct GenesisRoles {
    foundation_members: Vec<AccountId>,
    faucet_authority: AccountId,
    ising_spec_builder: AccountId,
    /// Reject a genesis where a council seat is also a validator operator.
    /// Local presets keep the single-key convenience and leave this off; the
    /// mainnet preset must turn it on — V0 governance exists to separate the
    /// two roles, and a chain that starts with council == operators cannot
    /// reach that state without a governance change.
    require_council_disjoint: bool,
}

// Small local presets retain their single-key convenience. Rehearsal and the
// public testnet explicitly assign each role instead.
fn development_roles() -> GenesisRoles {
    let alice = tx_account_from_seed(&Sr25519Keyring::Alice.to_seed());
    GenesisRoles {
        foundation_members: vec![alice.clone()],
        faucet_authority: alice.clone(),
        ising_spec_builder: alice,
        require_council_disjoint: false,
    }
}

/// Council seats must not double as validator operators.
fn assert_council_disjoint(
    council: &[AccountId],
    operators: &[AccountId],
    require: bool,
) -> Result<(), &'static str> {
    if !require {
        return Ok(());
    }
    match council.iter().find(|who| operators.contains(who)) {
        Some(_) => Err("council member is also a validator operator"),
        None => Ok(()),
    }
}

/// The non-production presets: dev, local, local3, rehearsal, and the
/// historical live-testnet policy preset. They set no emission `start_at` and
/// self-anchor at their first accrual, so a backdated block 1 on them still
/// backfills the emission pots from that instant (staking is capped per era
/// by W2a, `FixedStakingPayout::payable_millis`). Only the launchable presets,
/// `quip-mainnet` and `quip-testnet-relaunch`, anchor emission at genesis.
/// Their guard checks that `start_at` is set, not that it is sane: a
/// `start_at` well before the real launch mints the whole gap at the first
/// accrual. The provisioning rule (SLASHING_RUNBOOK.md, before exporting
/// either new network) is that it is the intended launch instant.
fn testnet_genesis(
    initial_authorities: Vec<(AccountId, BabeId, GrandpaId)>,
    endowed_accounts: Vec<AccountId>,
    roles: GenesisRoles,
    chain_id: u64,
    minimum_validator_count: u32,
) -> Value {
    let funding = GenesisFunding {
        balances: endowed_accounts
            .into_iter()
            .map(|a| (a, TEST_CURRENCY_ENDOWMENT))
            .collect(),
        faucet: pallet_faucet_ops::GenesisConfig {
            state: pallet_faucet_ops::FaucetState::Enabled,
            authority: Some(roles.faucet_authority.clone()),
        },
        faucet_budget: 1_000_000_000 * crate::UNIT,
    };
    network_genesis(
        initial_authorities,
        funding,
        roles,
        chain_id,
        minimum_validator_count,
        None,
    )
}

struct GenesisFunding {
    balances: Vec<(AccountId, crate::Balance)>,
    faucet: pallet_faucet_ops::GenesisConfig<crate::Runtime>,
    faucet_budget: u128,
}

fn network_genesis(
    initial_authorities: Vec<(AccountId, BabeId, GrandpaId)>,
    funding: GenesisFunding,
    roles: GenesisRoles,
    chain_id: u64,
    minimum_validator_count: u32,
    start_at: Option<u64>,
) -> Value {
    assert!(
        !initial_authorities.is_empty() && initial_authorities.len() <= 32,
        "authority count must be 1..=32"
    );
    assert!((1..=initial_authorities.len() as u32).contains(&minimum_validator_count));
    let approved: Vec<_> = initial_authorities
        .iter()
        .map(|(who, _, _)| who.clone())
        .collect();
    let unique: alloc::collections::BTreeSet<_> = approved.iter().collect();
    assert_eq!(unique.len(), approved.len(), "duplicate validator stash");
    assert!(
        approved.iter().all(|who| funding
            .balances
            .iter()
            .any(|(account, balance)| account == who && *balance > VALIDATOR_BOND)),
        "every validator must be endowed above its bond"
    );
    assert_eq!(
        funding
            .balances
            .iter()
            .map(|(a, _)| a)
            .collect::<BTreeSet<_>>()
            .len(),
        funding.balances.len(),
        "duplicate endowed account"
    );
    assert!(
        !roles.foundation_members.is_empty(),
        "Foundation needs members"
    );
    let unique_members: alloc::collections::BTreeSet<_> = roles.foundation_members.iter().collect();
    assert_eq!(
        unique_members.len(),
        roles.foundation_members.len(),
        "duplicate Foundation member"
    );
    if let Err(why) = assert_council_disjoint(
        &roles.foundation_members,
        &approved,
        roles.require_council_disjoint,
    ) {
        panic!("{why}");
    }
    // SDK benchmark setups require low-bond validators and nominators. Keep
    // the production chainspec limits unchanged in every non-benchmark build.
    #[cfg(not(feature = "runtime-benchmarks"))]
    let (max_nominator_count, min_validator_bond, min_nominator_bond) = (
        Some(crate::configs::election::MaxNominators::get()),
        2_000 * crate::UNIT,
        10 * crate::UNIT,
    );
    #[cfg(feature = "runtime-benchmarks")]
    let (max_nominator_count, min_validator_bond, min_nominator_bond) = (None::<u32>, 0u128, 0u128);
    build_struct_json_patch!(RuntimeGenesisConfig {
        foundation_membership: pallet_membership::GenesisConfig {
            members: roles
                .foundation_members
                .try_into()
                .expect("Foundation members fit"),
            ..Default::default()
        },
        validator_admission: pallet_validator_admission::GenesisConfig {
            mode: pallet_validator_admission::AdmissionMode::FoundationOnly,
            approved: approved.clone(),
        },
        staking: pallet_staking::GenesisConfig {
            validator_count: approved.len() as u32,
            minimum_validator_count,
            max_validator_count: None,
            max_nominator_count: max_nominator_count,
            min_validator_bond: min_validator_bond,
            min_nominator_bond: min_nominator_bond,
            stakers: approved
                .iter()
                .map(|who| (
                    who.clone(),
                    who.clone(),
                    2_000 * crate::UNIT,
                    pallet_staking::StakerStatus::Validator
                ))
                .collect(),
            force_era: pallet_staking::Forcing::NotForcing,
            ..Default::default()
        },
        evm_chain_id: pallet_evm_chain_id::GenesisConfig {
            chain_id,
            ..Default::default()
        },
        balances: BalancesConfig {
            balances: funding.balances,
        },
        // The authority sets for BABE and GRANDPA are populated by
        // `pallet_session::GenesisConfig::build` via the registered
        // `OneSessionHandler::on_genesis_session` impls (see `SessionKeys`
        // in `lib.rs` and `pallet_session::Config::SessionHandler` in
        // `configs/mod.rs`). Setting `babe.authorities` / `grandpa.authorities`
        // here as well would call `initialize_genesis_authorities` twice and
        // panic with "Authorities are already initialized!" — only the BABE
        // epoch config needs to be patched in.
        babe: pallet_babe::GenesisConfig {
            epoch_config: BABE_GENESIS_EPOCH_CONFIG,
            ..Default::default()
        },
        session: SessionConfig {
            keys: initial_authorities
                .iter()
                .map(|(account, babe, grandpa)| {
                    (
                        account.clone(),
                        account.clone(),
                        SessionKeys {
                            babe: babe.clone(),
                            grandpa: grandpa.clone(),
                        }
                        .into(),
                    )
                })
                .collect::<Vec<_>>(),
            ..Default::default()
        },
        // Attribute the genesis default spec to this preset's configured builder.
        quantum_compute_mempool: QuantumComputeMempoolConfig {
            default_ising_spec_builder: Some(roles.ising_spec_builder),
        },
        faucet_ops: funding.faucet,
        emission_controller: pallet_emission_controller::GenesisConfig {
            enabled: true,
            start_at: start_at,
            // Split the controller's 30M QUIP/year equally between these pots.
            // Staking mints its separate 10M share on claims; adding a staking
            // route here would double-count that share of the 40M envelope.
            routes: vec![
                (
                    pallet_emission_controller::ISING_SUBNET,
                    sp_runtime::Perbill::from_percent(50)
                ),
                (
                    pallet_emission_controller::QVRF_SUBNET,
                    sp_runtime::Perbill::from_percent(50)
                ),
            ],
            faucet_budget: funding.faucet_budget,
            ..Default::default()
        },
    })
}

/// Mainnet export remains blocked until QUI-2080 provisions real accounts and session keys.
pub const QUIP_MAINNET_RUNTIME_PRESET: &str = "quip-mainnet";
pub const MAINNET_CHAIN_ID: u64 = 20_049;
/// Intended launch instant in Unix seconds, provisioned with the real launch inputs.
/// Earlier backfills emissions and era-one rewards; later blocks authoring until
/// then. A launch slip requires rebuilding the Wasm and regenerating/pinning the
/// raw spec. Never substitute the wall clock or a placeholder timestamp.
pub const MAINNET_LAUNCH_AT: Option<u64> = None;
const VALIDATOR_BOND: crate::Balance = 2_000 * crate::UNIT;
const TEST_CURRENCY_ENDOWMENT: crate::Balance = 1u128 << 60;

// Canonical labels also define the reserved sentinel set. Keep this independent
// of the unresolved marker so clearing the marker cannot hide placeholder seats.
const MAINNET_COUNCIL_LABELS: [&str; 6] = ["Rick", "Colton", "Vik", "Roman", "David", "BVI Admin"];
pub const MAINNET_COUNCIL_PLACEHOLDERS: &[&str] =
    &["Rick", "Colton", "Vik", "Roman", "David", "BVI Admin"];
const MAINNET_VALIDATOR_LABELS: [&str; 5] = [
    "Validator 1",
    "Validator 2",
    "Validator 3",
    "Validator 4",
    "Validator 5",
];
// Ten QUIP per account is an operating fee budget, not an economic allocation.
// BlockRatioFee<1, 1, ..> maps each picosecond of reference time to one base
// unit; UNIT = 10^12, so a 25 us reference-time component is 25,000,000 base
// units (0.000025 QUIP). Ten QUIP covers 400,000 such components, not 400,000
// complete extrinsics: actual fees also include base/length fees and can be
// higher for proof size. This budget is intended to exceed routine governance
// needs while remaining negligible against the 40M QUIP/year emission envelope.
// Council Consideration = () reserves no motion deposit, leaving only fees for
// council motions. Keep Option so an unset or unusable float still blocks export.
pub const MAINNET_VALIDATOR_FLOAT: Option<crate::Balance> = Some(10 * crate::UNIT);
pub const MAINNET_COUNCIL_FLOAT: Option<crate::Balance> = Some(10 * crate::UNIT);
pub const MAINNET_SPEC_BUILDER_FLOAT: Option<crate::Balance> = Some(10 * crate::UNIT);

#[derive(Clone)]
struct MainnetValidator {
    stash: AccountId,
    session_keys: Option<(BabeId, GrandpaId)>,
}

#[derive(Clone)]
struct MainnetInputs {
    council: Vec<AccountId>,
    council_placeholders: Vec<&'static str>,
    validators: Vec<MainnetValidator>,
    spec_builder: AccountId,
    validator_float: Option<crate::Balance>,
    council_float: Option<crate::Balance>,
    spec_builder_float: Option<crate::Balance>,
    allocation: MainnetAllocation,
    launch_at: Option<u64>,
}

/// Hash an account ID, not a signing seed. No key pair is generated or provisioned.
fn mainnet_placeholder(role: &str, label: &str) -> AccountId {
    AccountId::new(sp_io::hashing::blake2_256(
        &("quip/genesis-placeholder/v1", "mainnet", role, label).encode(),
    ))
}

fn reserved_mainnet_accounts() -> Vec<AccountId> {
    MAINNET_COUNCIL_LABELS
        .iter()
        .map(|label| mainnet_placeholder("council", label))
        .chain(
            MAINNET_VALIDATOR_LABELS
                .iter()
                .map(|label| mainnet_placeholder("validator", label)),
        )
        .chain(core::iter::once(mainnet_placeholder(
            "spec-builder",
            "Ising",
        )))
        .chain(core::iter::once(mainnet_allocation::custody_placeholder()))
        .collect()
}

fn mainnet_inputs() -> MainnetInputs {
    MainnetInputs {
        council: MAINNET_COUNCIL_LABELS
            .iter()
            .map(|label| mainnet_placeholder("council", label))
            .collect(),
        council_placeholders: MAINNET_COUNCIL_PLACEHOLDERS.to_vec(),
        validators: MAINNET_VALIDATOR_LABELS
            .iter()
            .map(|label| MainnetValidator {
                stash: mainnet_placeholder("validator", label),
                session_keys: None, // QUI-2080: real operator-supplied H4 BABE and H2 GRANDPA public keys.
            })
            .collect(),
        spec_builder: mainnet_placeholder("spec-builder", "Ising"),
        validator_float: MAINNET_VALIDATOR_FLOAT,
        council_float: MAINNET_COUNCIL_FLOAT,
        spec_builder_float: MAINNET_SPEC_BUILDER_FLOAT,
        allocation: MainnetAllocation::unresolved(),
        launch_at: MAINNET_LAUNCH_AT,
    }
}

fn resolved_float(value: Option<crate::Balance>, name: &str) -> Result<crate::Balance, String> {
    let value = value.ok_or_else(|| format!("mainnet genesis blocked: {name} is TBD"))?;
    if value == 0 || value < crate::EXISTENTIAL_DEPOSIT {
        return Err(format!(
            "mainnet genesis blocked: {name} must fund a usable operational account"
        ));
    }
    Ok(value)
}

fn resolved_launch_at(value: Option<u64>, name: &str) -> Result<u64, String> {
    let value =
        value.ok_or_else(|| format!("genesis blocked: {name} intended launch instant is TBD"))?;
    if value == 0 || value > u64::MAX / 1_000 {
        return Err(format!(
            "genesis blocked: {name} must be a nonzero Unix second representable by Timestamp"
        ));
    }
    Ok(value)
}

fn babe_public_is_valid(babe: &BabeId) -> bool {
    AsRef::<HybridBabePublic>::as_ref(babe)
        .to_suite_public()
        .is_ok()
}

/// Custom chain specs may supply active or future authorities without going
/// through a preset or submitting a session ownership proof (QPA-02).
pub(super) fn build_state(json: &[u8]) -> sp_genesis_builder::Result {
    use frame_support::traits::BuildGenesisConfig;

    let config: RuntimeGenesisConfig =
        serde_json::from_slice(json).map_err(|e| format!("Invalid JSON blob: {e}"))?;
    for (field, entries) in [
        ("session.keys", &config.session.keys),
        (
            "session.nonAuthorityKeys",
            &config.session.non_authority_keys,
        ),
    ] {
        if let Some(index) = entries
            .iter()
            .position(|(_, _, keys)| !babe_public_is_valid(&keys.0.babe))
        {
            return Err(format!("Invalid BABE public key in {field}[{index}]"));
        }
    }
    if let Some(index) = config
        .babe
        .authorities
        .iter()
        .position(|(key, _)| !babe_public_is_valid(key))
    {
        return Err(format!(
            "Invalid BABE public key in babe.authorities[{index}]"
        ));
    }
    config.build();
    // The runtime heap (owner decision R2, 2026-12-27): `:heappages`, which block authoring and import
    // read, from the one constant. Written here rather than through a config field, so no preset or
    // JSON patch can set it differently. (A hand-written raw spec bypasses `build_state`; the relaunch
    // spec is generated through it, and the relaunch-spec check that asserts `:heappages` comes with
    // the CreateX placement change.)
    sp_io::storage::set(
        sp_core::storage::well_known_keys::HEAP_PAGES,
        &codec::Encode::encode(&crate::RUNTIME_HEAP_PAGES),
    );
    Ok(())
}

/// G-002 (GregoAI wp-2): a session key whose classical half is a degenerate
/// point (the sr25519 identity, a small-order ed25519 point) signs for anyone,
/// so the SDK fork's `Public::to_suite_public` refuses it, and every
/// verification surface with it. Genesis must not commit to such a key.
///
/// Hacken WP2 F-2026-20492 (decision 9): the same call parses both halves, so a key
/// that does not decode for its own scheme (H4 for BABE, H2 for GRANDPA) is refused
/// too; a length check alone accepts any 929 bytes.
fn session_keys_are_valid(babe: &BabeId, grandpa: &GrandpaId) -> Result<(), &'static str> {
    if !babe_public_is_valid(babe) {
        return Err("BABE key");
    }
    if AsRef::<HybridGrandpaPublic>::as_ref(grandpa)
        .to_suite_public()
        .is_err()
    {
        return Err("GRANDPA key");
    }
    Ok(())
}

fn validate_session_keys(authorities: &[(AccountId, BabeId, GrandpaId)]) -> Result<(), String> {
    for (index, (_, babe, grandpa)) in authorities.iter().enumerate() {
        session_keys_are_valid(babe, grandpa).map_err(|kind| {
            format!(
                "genesis blocked: Validator {} {kind} does not decode for its scheme or has a degenerate classical half",
                index + 1
            )
        })?;
    }
    // Decoding alone does not catch scheme confusion: both keys are 929 bytes, an sr25519
    // point can also decode as ed25519, and the FN-DSA half has one format in both suites.
    for (index, (_, _, grandpa)) in authorities.iter().enumerate() {
        if authorities
            .iter()
            .any(|(_, babe, _)| babe.as_slice() == grandpa.as_slice())
        {
            return Err(format!(
                "genesis blocked: Validator {} GRANDPA key is also a BABE key",
                index + 1
            ));
        }
    }
    let babe: BTreeSet<_> = authorities.iter().map(|(_, key, _)| key.encode()).collect();
    let grandpa: BTreeSet<_> = authorities.iter().map(|(_, _, key)| key.encode()).collect();
    if babe.len() != authorities.len() || grandpa.len() != authorities.len() {
        return Err("genesis blocked: duplicate BABE or GRANDPA session key".into());
    }
    Ok(())
}

/// Keys and accounts a fresh network must not reuse (Hacken WP2 F-2026-20777, decision 7):
/// the testnet operators the repo holds, the dev keyring derived with the current derivation
/// (`to_seed()` and `//Name`, plus the bare development phrase), and the pinned legacy dev keys
/// (`legacy_dev_keys`, generated at the audit base). The derived entries follow a derivation
/// change; the pinned ones keep the old, public values covered.
struct ForbiddenKeys {
    entries: Vec<(&'static str, AccountId, BabeId, GrandpaId)>,
}

impl ForbiddenKeys {
    /// `relaunch` is the testnet relaunch's operator set once it is filled in: mainnet passes
    /// it (append-only history of networks), the relaunch itself does not.
    fn build(relaunch: Option<&[(AccountId, BabeId, GrandpaId)]>) -> Self {
        let dev_seeds: BTreeSet<_> = Sr25519Keyring::iter()
            .flat_map(|key| [key.to_seed(), format!("//{}", <&'static str>::from(key))])
            .collect();
        let derived = |source: &'static str, seed: &str| {
            (
                source,
                tx_account_from_seed(seed),
                babe_authority_from_seed(seed),
                grandpa_authority_from_seed(seed),
            )
        };
        let entries = quip_testnet_authorities()
            .into_iter()
            .map(|(stash, babe, grandpa)| ("testnet operator", stash, babe, grandpa))
            .chain(
                dev_seeds
                    .iter()
                    .map(|seed| derived("standard dev keyring", seed)),
            )
            .chain(core::iter::once(derived(
                "bare development phrase",
                sp_core::crypto::DEV_PHRASE,
            )))
            .chain(
                relaunch
                    .into_iter()
                    .flatten()
                    .cloned()
                    .map(|(stash, babe, grandpa)| ("relaunch operator", stash, babe, grandpa)),
            )
            .collect();
        Self { entries }
    }

    fn account(&self, who: &AccountId) -> Option<&'static str> {
        let bytes: &[u8] = who.as_ref();
        self.entries
            .iter()
            .find(|entry| &entry.1 == who)
            .map(|entry| entry.0)
            .or_else(|| {
                legacy_dev_keys::LEGACY_ACCOUNTS
                    .iter()
                    .any(|pinned| pinned.as_slice() == bytes)
                    .then_some("pinned legacy dev key")
            })
    }

    fn babe(&self, key: &BabeId) -> Option<&'static str> {
        self.entries
            .iter()
            .find(|entry| &entry.2 == key)
            .map(|entry| entry.0)
            .or_else(|| pinned_digest(legacy_dev_keys::LEGACY_BABE_KEY_DIGESTS, key.as_slice()))
    }

    fn grandpa(&self, key: &GrandpaId) -> Option<&'static str> {
        self.entries
            .iter()
            .find(|entry| &entry.3 == key)
            .map(|entry| entry.0)
            .or_else(|| pinned_digest(legacy_dev_keys::LEGACY_GRANDPA_KEY_DIGESTS, key.as_slice()))
    }
}

/// Whether `blake2_256(public)` is one of the pinned legacy key digests.
fn pinned_digest(pinned: &[[u8; 32]], public: &[u8]) -> Option<&'static str> {
    pinned
        .contains(&sp_io::hashing::blake2_256(public))
        .then_some("pinned legacy dev key")
}

/// Rejects a privileged account that is the transaction account of a genesis BABE key (Hacken
/// WP2 F-2026-20487, decision 1): whoever holds that BABE key's keystore also controls the
/// account. Mainnet passes validator stashes too; the testnet relaunch does not, because there
/// the stash is the BABE-derived account by design (accepted for the testnet).
fn validate_no_babe_derived_accounts(
    network: &str,
    authorities: &[(AccountId, BabeId, GrandpaId)],
    accounts: &[(String, &AccountId)],
) -> Result<(), String> {
    for (index, (_, babe, _)) in authorities.iter().enumerate() {
        let babe_public = HybridBabePublic::from_slice(babe.as_slice()).map_err(|()| {
            format!(
                "{network} genesis blocked: BABE key {} is malformed",
                index + 1
            )
        })?;
        let derived = account_id_from_public(&babe_public);
        if let Some((role, _)) = accounts.iter().find(|(_, who)| **who == derived) {
            return Err(format!(
                "{network} genesis blocked: {role} is the account of genesis BABE key {}",
                index + 1
            ));
        }
    }
    Ok(())
}

/// Rejects a mainnet genesis that reuses a forbidden key or account in any privileged role:
/// validator stashes and session keys, and every account in `accounts` (council seats, the
/// custody account, the Ising spec builder and any faucet authority).
fn validate_mainnet_network_keys(
    authorities: &[(AccountId, BabeId, GrandpaId)],
    accounts: &[(String, &AccountId)],
) -> Result<(), String> {
    // The relaunch's operators join mainnet's forbidden set once filled in. A malformed inputs file
    // blocks mainnet too, rather than leaving those keys unchecked.
    let relaunch = relaunch_inputs()
        .map_err(|reason| format!("mainnet genesis blocked: relaunch inputs unreadable: {reason}"))?
        .operators;
    check_network_keys(
        "mainnet",
        &ForbiddenKeys::build(relaunch.as_ref().map(|operators| &operators[..])),
        authorities,
        accounts,
    )
}

/// The fresh-network key check shared by mainnet and the testnet relaunch (decisions 6 and 7),
/// against a prebuilt forbidden set.
fn check_network_keys(
    network: &str,
    forbidden: &ForbiddenKeys,
    authorities: &[(AccountId, BabeId, GrandpaId)],
    accounts: &[(String, &AccountId)],
) -> Result<(), String> {
    for (index, (stash, babe, grandpa)) in authorities.iter().enumerate() {
        let collision = forbidden
            .account(stash)
            .map(|source| ("stash", source))
            .or_else(|| forbidden.babe(babe).map(|source| ("BABE key", source)))
            .or_else(|| {
                forbidden
                    .grandpa(grandpa)
                    .map(|source| ("GRANDPA key", source))
            });
        if let Some((kind, source)) = collision {
            return Err(format!(
                "{network} genesis blocked: Validator {} {kind} is reused from {source}",
                index + 1
            ));
        }
    }
    for (role, who) in accounts {
        if let Some(source) = forbidden.account(who) {
            return Err(format!(
                "{network} genesis blocked: {role} is reused from {source}"
            ));
        }
    }
    Ok(())
}

fn validate_mainnet_funding(
    funding: &GenesisFunding,
    validators: &[AccountId],
    council: &[AccountId],
    builder: &AccountId,
    custody: &AccountId,
    allocation_total: crate::Balance,
) -> Result<(), String> {
    let expected: BTreeSet<_> = validators
        .iter()
        .chain(council)
        .chain(core::iter::once(builder))
        .chain(core::iter::once(custody))
        .collect();
    let actual: BTreeSet<_> = funding
        .balances
        .iter()
        .map(|(account, _)| account)
        .collect();
    if expected.len() != 13 || actual.len() != funding.balances.len() || actual != expected {
        return Err("mainnet genesis blocked: endowments must be exactly five validators, six council seats, one dedicated spec builder and one custody account".into());
    }
    if funding
        .balances
        .iter()
        .any(|(who, amount)| who == custody && *amount != allocation_total)
    {
        return Err(
            "mainnet genesis blocked: custody endowment must equal the allocation total".into(),
        );
    }
    let reserved = reserved_mainnet_accounts();
    if funding
        .balances
        .iter()
        .any(|(account, _)| reserved.contains(account))
    {
        return Err("mainnet genesis blocked: reserved placeholder account in endowments".into());
    }
    if funding
        .balances
        .iter()
        .any(|(_, balance)| *balance == TEST_CURRENCY_ENDOWMENT)
    {
        return Err("mainnet genesis blocked: testnet-default endowment is forbidden".into());
    }
    if funding.balances.iter().any(|(account, balance)| {
        *balance < crate::EXISTENTIAL_DEPOSIT
            || (validators.contains(account) && *balance <= VALIDATOR_BOND)
    }) {
        return Err(
            "mainnet genesis blocked: unusable float or validator endowment not above its bond"
                .into(),
        );
    }
    funding
        .balances
        .iter()
        .try_fold(crate::EXISTENTIAL_DEPOSIT, |total, (_, amount)| {
            total.checked_add(*amount)
        })
        .ok_or_else(|| String::from("mainnet genesis blocked: total issuance overflows"))?;
    if funding.faucet.state != pallet_faucet_ops::FaucetState::PermanentlyDisabled
        || funding.faucet.authority.is_some()
        || funding.faucet_budget != 0
    {
        return Err("mainnet genesis blocked: faucet must be PermanentlyDisabled with no authority and zero budget".into());
    }
    Ok(())
}

fn mainnet_genesis(inputs: MainnetInputs) -> Result<Value, String> {
    let actual_placeholders: BTreeSet<_> = MAINNET_COUNCIL_LABELS
        .iter()
        .copied()
        .filter(|label| {
            inputs
                .council
                .contains(&mainnet_placeholder("council", label))
        })
        .collect();
    let declared: BTreeSet<_> = inputs.council_placeholders.iter().copied().collect();
    if actual_placeholders != declared || declared.len() != inputs.council_placeholders.len() {
        return Err("mainnet genesis blocked: MAINNET_COUNCIL_PLACEHOLDERS does not match the configured placeholder seats".into());
    }
    if !declared.is_empty() {
        return Err(format!(
            "mainnet genesis blocked: unresolved council placeholders: {}",
            inputs.council_placeholders.join(", ")
        ));
    }
    let validators: Vec<_> = inputs.validators.iter().map(|v| v.stash.clone()).collect();
    if inputs.council.len() != 6
        || inputs.council.iter().collect::<BTreeSet<_>>().len() != 6
        || validators.len() != 5
        || validators.iter().collect::<BTreeSet<_>>().len() != 5
    {
        return Err("mainnet genesis blocked: exactly six distinct council seats and five distinct validators are required".into());
    }
    assert_council_disjoint(&inputs.council, &validators, true).map_err(String::from)?;
    if inputs.council.contains(&inputs.spec_builder) || validators.contains(&inputs.spec_builder) {
        return Err(
            "mainnet genesis blocked: Ising spec builder must be a dedicated account".into(),
        );
    }
    let reserved = reserved_mainnet_accounts();
    if validators
        .iter()
        .chain(&inputs.council)
        .chain(core::iter::once(&inputs.spec_builder))
        .any(|a| reserved.contains(a))
    {
        return Err("mainnet genesis blocked: unresolved validator, council or spec-builder placeholder account".into());
    }
    let authorities = inputs
        .validators
        .into_iter()
        .enumerate()
        .map(|(i, v)| {
            let (babe, grandpa) = v.session_keys.ok_or_else(|| {
                format!(
                    "mainnet genesis blocked: Validator {} BABE/GRANDPA session keys are TBD",
                    i + 1
                )
            })?;
            Ok((v.stash, babe, grandpa))
        })
        .collect::<Result<Vec<_>, String>>()?;
    validate_session_keys(&authorities)?;
    let launch_at = resolved_launch_at(inputs.launch_at, "MAINNET_LAUNCH_AT")?;
    let validator_float = resolved_float(inputs.validator_float, "MAINNET_VALIDATOR_FLOAT")?;
    let council_float = resolved_float(inputs.council_float, "MAINNET_COUNCIL_FLOAT")?;
    let spec_builder_float =
        resolved_float(inputs.spec_builder_float, "MAINNET_SPEC_BUILDER_FLOAT")?;
    let stash_balance = VALIDATOR_BOND.checked_add(validator_float).ok_or_else(|| {
        String::from("mainnet genesis blocked: validator bond plus float overflows")
    })?;
    let operational: Vec<_> = validators
        .iter()
        .chain(&inputs.council)
        .chain(core::iter::once(&inputs.spec_builder))
        .cloned()
        .collect();
    let allocation_total = inputs.allocation.validate(&operational)?;
    let funding = GenesisFunding {
        balances: validators
            .iter()
            .cloned()
            .map(|a| (a, stash_balance))
            .chain(inputs.council.iter().cloned().map(|a| (a, council_float)))
            .chain(core::iter::once((
                inputs.spec_builder.clone(),
                spec_builder_float,
            )))
            .chain(core::iter::once((
                inputs.allocation.custody.clone(),
                allocation_total,
            )))
            .collect(),
        faucet: pallet_faucet_ops::GenesisConfig {
            state: pallet_faucet_ops::FaucetState::PermanentlyDisabled,
            authority: None,
        },
        faucet_budget: 0,
    };
    validate_mainnet_funding(
        &funding,
        &validators,
        &inputs.council,
        &inputs.spec_builder,
        &inputs.allocation.custody,
        allocation_total,
    )?;
    let privileged: Vec<(String, &AccountId)> = inputs
        .council
        .iter()
        .enumerate()
        .map(|(index, who)| (format!("council seat {}", index + 1), who))
        .chain(core::iter::once((
            String::from("custody account"),
            &inputs.allocation.custody,
        )))
        .chain(core::iter::once((
            String::from("Ising spec builder"),
            &inputs.spec_builder,
        )))
        .chain(
            funding
                .faucet
                .authority
                .as_ref()
                .map(|who| (String::from("faucet authority"), who)),
        )
        .collect();
    validate_mainnet_network_keys(&authorities, &privileged)?;
    let with_stashes: Vec<(String, &AccountId)> = authorities
        .iter()
        .enumerate()
        .map(|(index, (stash, _, _))| (format!("Validator {} stash", index + 1), stash))
        .chain(privileged.iter().cloned())
        .collect();
    validate_no_babe_derived_accounts("mainnet", &authorities, &with_stashes)?;
    Ok(network_genesis(
        authorities,
        funding,
        GenesisRoles {
            foundation_members: inputs.council,
            faucet_authority: inputs.spec_builder.clone(), // Unused: the explicit faucet config has no authority.
            ising_spec_builder: inputs.spec_builder,
            require_council_disjoint: true,
        },
        MAINNET_CHAIN_ID,
        3,
        Some(launch_at),
    ))
}

/// Build mainnet only after all launch inputs are resolved. Raw-spec provenance
/// and proof of key possession are separate QUI-2080 launch gates.
pub fn quip_mainnet_config_genesis() -> Result<Value, String> {
    resolved_launch_at(MAINNET_LAUNCH_AT, "MAINNET_LAUNCH_AT")?;
    mainnet_genesis(mainnet_inputs())
}

/// Return the development genesis config.
pub fn development_config_genesis() -> Value {
    testnet_genesis(
        vec![(
            tx_account_from_seed(&Sr25519Keyring::Alice.to_seed()),
            babe_authority_from_seed(&Sr25519Keyring::Alice.to_seed()),
            grandpa_authority_from_seed(&Ed25519Keyring::Alice.to_seed()),
        )],
        vec![
            tx_account_from_seed(&Sr25519Keyring::Alice.to_seed()),
            tx_account_from_seed(&Sr25519Keyring::Bob.to_seed()),
            tx_account_from_seed(&Sr25519Keyring::AliceStash.to_seed()),
            tx_account_from_seed(&Sr25519Keyring::BobStash.to_seed()),
        ],
        development_roles(),
        pallet_evm_chain_id::LOCAL_CHAIN_ID,
        1,
    )
}

/// Return the local genesis config preset.
pub fn local_config_genesis() -> Value {
    testnet_genesis(
        vec![
            (
                tx_account_from_seed(&Sr25519Keyring::Alice.to_seed()),
                babe_authority_from_seed(&Sr25519Keyring::Alice.to_seed()),
                grandpa_authority_from_seed(&Ed25519Keyring::Alice.to_seed()),
            ),
            (
                tx_account_from_seed(&Sr25519Keyring::Bob.to_seed()),
                babe_authority_from_seed(&Sr25519Keyring::Bob.to_seed()),
                grandpa_authority_from_seed(&Ed25519Keyring::Bob.to_seed()),
            ),
        ],
        Sr25519Keyring::iter()
            .filter(|v| v != &Sr25519Keyring::One && v != &Sr25519Keyring::Two)
            .map(|v| tx_account_from_seed(&v.to_seed()))
            .collect::<Vec<_>>(),
        development_roles(),
        pallet_evm_chain_id::LOCAL_CHAIN_ID,
        1,
    )
}

/// Return the three-validator local genesis config preset.
pub fn local_three_validator_config_genesis() -> Value {
    testnet_genesis(
        vec![
            (
                tx_account_from_seed(&Sr25519Keyring::Alice.to_seed()),
                babe_authority_from_seed(&Sr25519Keyring::Alice.to_seed()),
                grandpa_authority_from_seed(&Ed25519Keyring::Alice.to_seed()),
            ),
            (
                tx_account_from_seed(&Sr25519Keyring::Bob.to_seed()),
                babe_authority_from_seed(&Sr25519Keyring::Bob.to_seed()),
                grandpa_authority_from_seed(&Ed25519Keyring::Bob.to_seed()),
            ),
            (
                tx_account_from_seed(&Sr25519Keyring::Charlie.to_seed()),
                babe_authority_from_seed(&Sr25519Keyring::Charlie.to_seed()),
                grandpa_authority_from_seed(&Ed25519Keyring::Charlie.to_seed()),
            ),
        ],
        Sr25519Keyring::iter()
            .filter(|v| v != &Sr25519Keyring::One && v != &Sr25519Keyring::Two)
            .map(|v| tx_account_from_seed(&v.to_seed()))
            .collect::<Vec<_>>(),
        development_roles(),
        pallet_evm_chain_id::LOCAL_CHAIN_ID,
        1,
    )
}

/// Existing operator public material, shared by the live and relaunch presets.
fn quip_testnet_authorities() -> Vec<(AccountId, BabeId, GrandpaId)> {
    let op1_babe = babe_authority_from_public_hex(
        include_str!("genesis_quip_testnet/operator_1_babe.hex"),
        "genesis_quip_testnet/operator_1_babe.hex",
    );
    let op1_grandpa = grandpa_authority_from_public_hex(
        include_str!("genesis_quip_testnet/operator_1_grandpa.hex"),
        "genesis_quip_testnet/operator_1_grandpa.hex",
    );
    let op2_babe = babe_authority_from_public_hex(
        include_str!("genesis_quip_testnet/operator_2_babe.hex"),
        "genesis_quip_testnet/operator_2_babe.hex",
    );
    let op2_grandpa = grandpa_authority_from_public_hex(
        include_str!("genesis_quip_testnet/operator_2_grandpa.hex"),
        "genesis_quip_testnet/operator_2_grandpa.hex",
    );
    let op3_babe = babe_authority_from_public_hex(
        include_str!("genesis_quip_testnet/operator_3_babe.hex"),
        "genesis_quip_testnet/operator_3_babe.hex",
    );
    let op3_grandpa = grandpa_authority_from_public_hex(
        include_str!("genesis_quip_testnet/operator_3_grandpa.hex"),
        "genesis_quip_testnet/operator_3_grandpa.hex",
    );

    let op1_account = tx_account_from_hex(
        "c5c1e685e181d2939fddaf43e61455c0f00a99d2716d59b1f90674e5c0292510",
        "operator_1 tx_account_hex literal",
    );
    let op2_account = tx_account_from_hex(
        "40f5f2aeab073dfa95c96e48eba57b4afbdd2d118ff4acf60987a8c8bf8bf32b",
        "operator_2 tx_account_hex literal",
    );
    let op3_account = tx_account_from_hex(
        "d88854de054c7534450cddace65332a98d12ba06ff3adb39f9ad40f129b37aa7",
        "operator_3 tx_account_hex literal",
    );

    vec![
        (op1_account, op1_babe, op1_grandpa),
        (op2_account, op2_babe, op2_grandpa),
        (op3_account, op3_babe, op3_grandpa),
    ]
}

/// Return the public quip-testnet genesis config preset.
///
/// Each authority slot is held by an independent operator who generated their
/// own libp2p node-key and hybrid BABE/GRANDPA keys offline (see
/// `scripts/derive-operator-keys.sh`). Only the
/// public bytes are committed in this repository; private material lives on
/// each operator's host.
///
/// Fresh spec-119 genesis gives all three operators Foundation membership.
/// Operator 1 is also faucet authority and Ising spec builder until ops
/// provisions separate role accounts; this preset does not migrate live state.
///
/// Spec 120 drops `pallet_sudo` entirely, so no preset carries a sudo key. The
/// council reaches Root through `ValidatorAdmission::dispatch_as_root` behind a
/// 2/3 collective motion instead of a single-key escape hatch.
pub fn quip_testnet_config_genesis() -> Value {
    quip_testnet_genesis_from(quip_testnet_authorities())
}

/// The live testnet preset over the given operator authorities. The operator
/// keys are committed as raw public bytes, so they go through the same
/// [`validate_session_keys`] guard as the mainnet and relaunch inputs; valid
/// keys pass through unchanged.
fn quip_testnet_genesis_from(authorities: Vec<(AccountId, BabeId, GrandpaId)>) -> Value {
    if validate_session_keys(&authorities).is_err() {
        panic!(
            "live testnet genesis blocked: an operator session key is duplicated or has \
             a degenerate classical half (G-002)"
        );
    }
    let accounts: Vec<_> = authorities
        .iter()
        .map(|(account, _, _)| account.clone())
        .collect();
    let op1 = accounts[0].clone();
    testnet_genesis(
        authorities,
        accounts.clone(),
        GenesisRoles {
            foundation_members: accounts,
            // This is the existing live preset. QUI-2080 selects the new
            // disjoint-council relaunch explicitly instead of rewriting it.
            faucet_authority: op1.clone(),
            ising_spec_builder: op1,
            require_council_disjoint: false,
        },
        pallet_evm_chain_id::TESTNET_CHAIN_ID,
        3,
    )
}

/// QUI-2080 selects this fresh genesis explicitly; the live preset is unchanged.
pub const QUIP_TESTNET_RELAUNCH_RUNTIME_PRESET: &str = "quip-testnet-relaunch";
/// The relaunch's release-time inputs come from `relaunch-inputs.toml` (`crate::relaunch_inputs`):
/// the six operators (stash, BABE key, GRANDPA key), the council, the faucet authority, the Ising
/// spec builder and the launch instant. Each blocks export while unset. They are public values the
/// holders send back (`key derive-genesis`), filled in at release; see README.md "Relaunch release
/// inputs".
/// - **Operators:** fresh, with no key or stash of the live testnet, the dev keyring, the bare
///   development phrase or the pinned legacy keys (Hacken WP2 F-2026-20542, decision 6). Once
///   filled in they join the forbidden set of later networks (mainnet).
/// - **Faucet authority and Ising spec builder:** non-operator accounts, neither the account of a
///   genesis BABE key (Hacken WP2 F-2026-20487, decision 1 item 2). The relaunch genesis endows only
///   the operators and the council; the council funds these two right after launch, since both make
///   signed calls. The rule is in README.md "Relaunch release inputs"; the release runbook (outside
///   this repo, QUI-2563) must copy it (decision 1, amendment and correction, 2026-11-30).
/// - **Council:** three real, independently held accounts (QUI-2080), disjoint from the operators.
/// - **`launch_at`:** the same timing and rebuild requirements as mainnet.
fn relaunch_inputs() -> Result<RelaunchInputs, String> {
    relaunch_inputs_from(crate::relaunch_inputs::RELAUNCH_INPUTS)
}

/// `text` (the format of `relaunch-inputs.toml`) as typed inputs. An empty value is unset. A filled
/// value must be well formed: 0x hex of the right length, three council accounts, six operator
/// tables, each with its stash and both publics, each `operator` equal to the table's position, and
/// each `tx_account_ss58` encoding its `tx_account_hex` with this chain's SS58 prefix.
fn relaunch_inputs_from(text: &str) -> Result<RelaunchInputs, String> {
    let blocked = |reason: String| format!("testnet relaunch genesis blocked: {reason}");
    let raw = crate::relaunch_inputs::parse(text).map_err(blocked)?;
    let ss58_prefix = crate::configs::SS58Prefix::get();
    // Every hex value is written `0x` and exactly twice its byte length in hex digits, checked
    // before the (permissive) decoder: no odd length, no padding, no whitespace.
    let hex = |value: &str, source: &str, bytes: usize| -> Result<(), String> {
        let Some(digits) = value.strip_prefix("0x") else {
            return Err(blocked(format!("{source} must start with 0x")));
        };
        if digits.len() != 2 * bytes || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(blocked(format!(
                "{source} must be 0x and exactly {} hex digits",
                2 * bytes
            )));
        }
        Ok(())
    };
    // Every account comes with its SS58 address, which must encode the same account with this
    // chain's prefix: a mistyped hex value would otherwise become a genesis account (N1).
    let same_account = |address: &str, who: &AccountId, source: &str| -> Result<(), String> {
        let (prefix, encoded) = crate::relaunch_inputs::ss58_account(address)
            .map_err(|e| blocked(format!("{source}: {e}")))?;
        if prefix != ss58_prefix {
            return Err(blocked(format!(
                "{source} uses SS58 prefix {prefix}, not this chain's {ss58_prefix}"
            )));
        }
        if encoded != <AccountId as AsRef<[u8; 32]>>::as_ref(who)[..] {
            return Err(blocked(format!(
                "{source} encodes a different account than its hex value"
            )));
        }
        Ok(())
    };
    let account = |value: &str,
                   address: &str,
                   source: String,
                   address_source: String|
     -> Result<Option<AccountId>, String> {
        if value.is_empty() {
            if !address.is_empty() {
                return Err(blocked(format!(
                    "{address_source} is set but {source} is empty"
                )));
            }
            return Ok(None);
        }
        if address.is_empty() {
            return Err(blocked(format!("{address_source} is empty")));
        }
        hex(value, &source, 32)?;
        let who = try_tx_account_from_hex(value, &source).map_err(blocked)?;
        same_account(address, &who, &address_source)?;
        Ok(Some(who))
    };
    let council_ss58_count = |expected: usize| -> Result<(), String> {
        if raw.council_ss58.len() == expected {
            Ok(())
        } else {
            Err(blocked(format!(
                "relaunch-inputs.toml `council_ss58` lists {} addresses, not the {expected} of `council`",
                raw.council_ss58.len()
            )))
        }
    };
    let council = match raw.council.len() {
        0 => {
            council_ss58_count(0)?;
            None
        }
        3 => {
            council_ss58_count(3)?;
            let mut seats = Vec::new();
            for (index, (value, address)) in raw.council.iter().zip(&raw.council_ss58).enumerate() {
                seats.push(
                    account(
                        value,
                        address,
                        format!("relaunch-inputs.toml council[{index}]"),
                        format!("relaunch-inputs.toml council_ss58[{index}]"),
                    )?
                    .expect("a list item is not empty"),
                );
            }
            Some([seats[0].clone(), seats[1].clone(), seats[2].clone()])
        }
        n => {
            return Err(blocked(format!(
                "relaunch-inputs.toml `council` lists {n} accounts, not three"
            )))
        }
    };
    let faucet_authority = account(
        &raw.faucet_authority,
        &raw.faucet_authority_ss58,
        "relaunch-inputs.toml `faucet_authority`".into(),
        "relaunch-inputs.toml `faucet_authority_ss58`".into(),
    )?;
    let ising_spec_builder = account(
        &raw.ising_spec_builder,
        &raw.ising_spec_builder_ss58,
        "relaunch-inputs.toml `ising_spec_builder`".into(),
        "relaunch-inputs.toml `ising_spec_builder_ss58`".into(),
    )?;
    let operators = if raw.operators.iter().all(|operator| operator.is_empty()) {
        None
    } else {
        if raw.operators.len() != RELAUNCH_OPERATORS {
            return Err(blocked(format!(
                "relaunch-inputs.toml lists {} [[operator]] tables, not six",
                raw.operators.len()
            )));
        }
        let mut authorities = Vec::new();
        for (index, operator) in raw.operators.iter().enumerate() {
            let position = index + 1;
            let source =
                |field: &str| format!("relaunch-inputs.toml operator {position} `{field}`");
            match operator.operator {
                None => return Err(blocked(format!("{} is missing", source("operator")))),
                Some(number) if number != position as u64 => {
                    return Err(blocked(format!(
                    "relaunch-inputs.toml [[operator]] table {position} says operator = {number}"
                )))
                }
                Some(_) => {}
            }
            for (field, value) in [
                ("tx_account_ss58", &operator.tx_account_ss58),
                ("tx_account_hex", &operator.tx_account_hex),
                ("babe_pub", &operator.babe_pub),
                ("grandpa_pub", &operator.grandpa_pub),
            ] {
                if value.is_empty() {
                    return Err(blocked(format!("{} is empty", source(field))));
                }
            }
            for (field, value, bytes) in [
                ("tx_account_hex", &operator.tx_account_hex, 32),
                ("babe_pub", &operator.babe_pub, HybridBabePublic::LEN),
                (
                    "grandpa_pub",
                    &operator.grandpa_pub,
                    HybridGrandpaPublic::LEN,
                ),
            ] {
                hex(value, &source(field), bytes)?;
            }
            let stash =
                try_tx_account_from_hex(&operator.tx_account_hex, &source("tx_account_hex"))
                    .map_err(blocked)?;
            same_account(
                &operator.tx_account_ss58,
                &stash,
                &source("tx_account_ss58"),
            )?;
            let babe = try_babe_authority_from_public_hex(&operator.babe_pub, &source("babe_pub"))
                .map_err(blocked)?;
            let grandpa = try_grandpa_authority_from_public_hex(
                &operator.grandpa_pub,
                &source("grandpa_pub"),
            )
            .map_err(blocked)?;
            authorities.push((stash, babe, grandpa));
        }
        // On this testnet an operator's stash is its BABE key's account (README "Relaunch release
        // inputs"), and the six stashes are distinct. Checked here, with named errors, rather
        // than left to the genesis builder's assertion.
        for (index, (stash, babe, _)) in authorities.iter().enumerate() {
            let position = index + 1;
            let derived = HybridBabePublic::from_slice(babe.as_slice())
                .map(|public| account_id_from_public(&public))
                .map_err(|()| {
                    blocked(format!(
                        "relaunch-inputs.toml operator {position} `babe_pub` is malformed"
                    ))
                })?;
            if *stash != derived {
                return Err(blocked(format!(
                    "relaunch-inputs.toml operator {position} `tx_account_hex` is not the account \
                     of its `babe_pub` (the testnet stash is the BABE key's account)"
                )));
            }
            if let Some(earlier) = authorities[..index].iter().position(|(s, _, _)| s == stash) {
                return Err(blocked(format!(
                    "relaunch-inputs.toml operators {} and {position} have the same stash",
                    earlier + 1
                )));
            }
        }
        Some(core::array::from_fn(|index| authorities[index].clone()))
    };
    Ok(RelaunchInputs {
        council,
        operators,
        faucet_authority,
        ising_spec_builder,
        launch_at: raw.launch_at,
    })
}

/// The release-time inputs of the testnet relaunch; each blocks export while unset.
#[derive(Clone)]
struct RelaunchInputs {
    council: Option<[AccountId; 3]>,
    operators: Option<[(AccountId, BabeId, GrandpaId); RELAUNCH_OPERATORS]>,
    faucet_authority: Option<AccountId>,
    ising_spec_builder: Option<AccountId>,
    /// The intended launch instant (`relaunch-inputs.toml` `launch_at`, Aeon QUIP-01).
    launch_at: Option<u64>,
}
/// The relaunch starts with six validators, one per operator (QUI-2873, G7).
pub const RELAUNCH_OPERATORS: usize = 6;
/// What each relaunch genesis account gets: the six operators and the three council seats, 450
/// million AGLS in all (QUI-2873, G3). The development presets keep `TEST_CURRENCY_ENDOWMENT`.
pub const TESTNET_RELAUNCH_ENDOWMENT: crate::Balance = 50_000_000 * crate::UNIT;
/// The most the faucet can mint. With the endowments it makes the launch supply 600 million AGLS,
/// the mainnet figure (QUI-2873, G4).
pub const TESTNET_RELAUNCH_FAUCET_BUDGET: u128 = 150_000_000 * crate::UNIT;

fn testnet_relaunch_genesis(inputs: RelaunchInputs) -> Result<Value, String> {
    let council = inputs.council.ok_or_else(|| String::from(
        "testnet relaunch genesis blocked: relaunch-inputs.toml `council` needs three real council account IDs provisioned through QUI-2080",
    ))?.to_vec();
    if council.iter().collect::<BTreeSet<_>>().len() != 3 {
        return Err(
            "testnet relaunch genesis blocked: three distinct council seats are required".into(),
        );
    }
    if council
        .iter()
        .any(|account| reserved_mainnet_accounts().contains(account))
    {
        return Err(
            "testnet relaunch genesis blocked: reserved placeholder council account".into(),
        );
    }
    let authorities = inputs
        .operators
        .ok_or_else(|| String::from(
            "testnet relaunch genesis blocked: relaunch-inputs.toml [[operator]] tables need six fresh operator authorities chosen at release",
        ))?
        .to_vec();
    validate_session_keys(&authorities)?;
    let operators: Vec<_> = authorities
        .iter()
        .map(|(account, _, _)| account.clone())
        .collect();
    assert_council_disjoint(&council, &operators, true)
        .map_err(|reason| format!("testnet relaunch genesis blocked: {reason}"))?;
    let faucet_authority = inputs.faucet_authority.ok_or_else(|| String::from(
        "testnet relaunch genesis blocked: relaunch-inputs.toml `faucet_authority` needs a non-operator faucet authority chosen at release",
    ))?;
    let ising_spec_builder = inputs.ising_spec_builder.ok_or_else(|| String::from(
        "testnet relaunch genesis blocked: relaunch-inputs.toml `ising_spec_builder` needs a non-operator Ising spec builder chosen at release",
    ))?;
    let privileged: Vec<(String, &AccountId)> = council
        .iter()
        .enumerate()
        .map(|(index, who)| (format!("council seat {}", index + 1), who))
        .chain(core::iter::once((
            String::from("faucet authority"),
            &faucet_authority,
        )))
        .chain(core::iter::once((
            String::from("Ising spec builder"),
            &ising_spec_builder,
        )))
        .collect();
    // Fresh-network guard (decision 6): no live-testnet, dev or pinned legacy key or account.
    check_network_keys(
        "testnet relaunch",
        &ForbiddenKeys::build(None),
        &authorities,
        &privileged,
    )?;
    validate_no_babe_derived_accounts("testnet relaunch", &authorities, &privileged)?;
    let launch_at = resolved_launch_at(inputs.launch_at, RELAUNCH_LAUNCH_AT)?;
    let funding = GenesisFunding {
        balances: operators
            .iter()
            .chain(&council)
            .cloned()
            .map(|a| (a, TESTNET_RELAUNCH_ENDOWMENT))
            .collect(),
        faucet: pallet_faucet_ops::GenesisConfig {
            state: pallet_faucet_ops::FaucetState::Enabled,
            authority: Some(faucet_authority.clone()),
        },
        faucet_budget: TESTNET_RELAUNCH_FAUCET_BUDGET,
    };
    Ok(network_genesis(
        authorities,
        funding,
        GenesisRoles {
            foundation_members: council,
            faucet_authority,
            ising_spec_builder,
            require_council_disjoint: true,
        },
        pallet_evm_chain_id::TESTNET_CHAIN_ID,
        3,
        Some(launch_at),
    ))
}

/// The name `resolved_launch_at` reports for the relaunch's launch instant.
const RELAUNCH_LAUNCH_AT: &str = "relaunch-inputs.toml `launch_at`";

/// Refuse export until `relaunch-inputs.toml` supplies every input, well formed.
pub fn quip_testnet_relaunch_config_genesis() -> Result<Value, String> {
    let inputs = relaunch_inputs()?;
    resolved_launch_at(inputs.launch_at, RELAUNCH_LAUNCH_AT)?;
    testnet_relaunch_genesis(inputs)
}

/// Four-validator rehearsal with a safety floor of four; dev seeds are not
/// independent production operators. Add a replacement before removing a member.
pub fn rehearsal_config_genesis() -> Value {
    let seeds = ["//Alice", "//Bob", "//Charlie", "//Dave"];
    let mut foundation_members: Vec<_> = seeds[..3]
        .iter()
        .map(|seed| tx_account_from_seed(seed))
        .collect();
    foundation_members.sort();
    let faucet_authority = tx_account_from_seed("//Eve");
    let mut endowed_accounts: Vec<_> = seeds
        .iter()
        .map(|seed| tx_account_from_seed(seed))
        .collect();
    endowed_accounts.push(faucet_authority.clone());
    testnet_genesis(
        seeds
            .iter()
            .map(|seed| {
                (
                    tx_account_from_seed(seed),
                    babe_authority_from_seed(seed),
                    grandpa_authority_from_seed(seed),
                )
            })
            .collect(),
        endowed_accounts,
        GenesisRoles {
            foundation_members,
            faucet_authority,
            ising_spec_builder: tx_account_from_seed("//Alice"),
            require_council_disjoint: false,
        },
        pallet_evm_chain_id::LOCAL_CHAIN_ID,
        4,
    )
}

// The default SDK panic handler only logs its message before an opaque Wasm
// trap. Register this deliberate refusal with the host so callers receive the
// reason even when runtime logging is disabled in release builds.
fn refuse_preset_export(reason: String) -> ! {
    #[cfg(substrate_runtime)]
    {
        sp_io::panic_handler::abort_on_panic(&reason)
    }
    #[cfg(not(substrate_runtime))]
    {
        panic!("{reason}")
    }
}

/// Provides the JSON representation of predefined genesis config for given `id`.
pub fn get_preset(id: &PresetId) -> Option<Vec<u8>> {
    let patch = match id.as_ref() {
        sp_genesis_builder::DEV_RUNTIME_PRESET => development_config_genesis(),
        sp_genesis_builder::LOCAL_TESTNET_RUNTIME_PRESET => local_config_genesis(),
        LOCAL_THREE_VALIDATOR_RUNTIME_PRESET => local_three_validator_config_genesis(),
        QUIP_TESTNET_RUNTIME_PRESET => quip_testnet_config_genesis(),
        QUIP_MAINNET_RUNTIME_PRESET => {
            quip_mainnet_config_genesis().unwrap_or_else(|reason| refuse_preset_export(reason))
        }
        QUIP_TESTNET_RELAUNCH_RUNTIME_PRESET => quip_testnet_relaunch_config_genesis()
            .unwrap_or_else(|reason| refuse_preset_export(reason)),
        REHEARSAL_RUNTIME_PRESET => rehearsal_config_genesis(),
        _ => return None,
    };
    Some(
        serde_json::to_string(&patch)
            .expect("serialization to json is expected to work. qed.")
            .into_bytes(),
    )
}

/// List of supported presets.
pub fn preset_names() -> Vec<PresetId> {
    vec![
        PresetId::from(sp_genesis_builder::DEV_RUNTIME_PRESET),
        PresetId::from(sp_genesis_builder::LOCAL_TESTNET_RUNTIME_PRESET),
        PresetId::from(LOCAL_THREE_VALIDATOR_RUNTIME_PRESET),
        PresetId::from(QUIP_TESTNET_RUNTIME_PRESET),
        PresetId::from(QUIP_MAINNET_RUNTIME_PRESET),
        PresetId::from(QUIP_TESTNET_RELAUNCH_RUNTIME_PRESET),
        PresetId::from(REHEARSAL_RUNTIME_PRESET),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use codec::Encode;

    /// Pinned hex of `tx_account_from_seed("//Alice")`. Acts as a canary for
    /// silent changes to `quip_transaction_crypto::ACCOUNT_ID_DOMAIN` or the
    /// H4 keyring derivation: any such change re-keys every account at
    /// genesis, and this constant is the cheapest grep target for catching
    /// that regression.
    const ALICE_PINNED_ACCOUNT_HEX: &str =
        "ef4418c711610edc7d40fdaf369add6766083f326204aed80d4304b0c2c81c56";

    fn hex_encode(bytes: &[u8]) -> alloc::string::String {
        const TABLE: &[u8; 16] = b"0123456789abcdef";
        let mut out = alloc::string::String::with_capacity(bytes.len() * 2);
        for b in bytes {
            out.push(TABLE[(b >> 4) as usize] as char);
            out.push(TABLE[(b & 0xF) as usize] as char);
        }
        out
    }

    // Recursively merges `patch` into `target` the same way `sc-chain-spec`
    // does before calling the runtime's `GenesisBuilder::build_state`. The
    // runtime presets return a *patch* (only the fields the preset touches),
    // but `build_state` needs a *full* config — without this merge, the
    // deserialise step fails with "missing field `system`" before we ever
    // reach the panic we are guarding against.
    fn merge_json(target: &mut Value, patch: Value) {
        use serde_json::map::Entry;
        match (target, patch) {
            (Value::Object(t), Value::Object(p)) => {
                for (k, v) in p {
                    match t.entry(k) {
                        Entry::Occupied(mut e) => merge_json(e.get_mut(), v),
                        Entry::Vacant(e) => {
                            e.insert(v);
                        }
                    }
                }
            }
            (t, p) => *t = p,
        }
    }

    // Exercise the same `build_state` path the runtime API uses for genesis
    // construction. The constructor-only assertions this replaces never
    // touched `BuildGenesisConfig::build`, so they happily returned valid
    // JSON while the storage build panicked on `pallet-babe` /
    // `pallet-session` double-initialisation of the authority set.
    fn assert_preset_builds_storage_with_chain_id(patch: Value, expected_chain_id: u64) {
        use frame_support::traits::Get;

        let mut full = serde_json::to_value(crate::RuntimeGenesisConfig::default())
            .expect("default runtime genesis config serialises");
        let expected_faucet: Option<AccountId> =
            serde_json::from_value(patch["faucetOps"]["authority"].clone()).unwrap();
        // Spec 120 removed pallet-sudo: no preset may carry a sudo key, and a
        // stray one must fail the genesis build rather than silently return.
        assert!(
            patch.get("sudo").is_none(),
            "spec 120 genesis must not configure pallet_sudo"
        );
        let mut expected_members: Vec<AccountId> =
            serde_json::from_value(patch["foundationMembership"]["members"].clone()).unwrap();
        expected_members.sort();
        merge_json(&mut full, patch);
        let bytes = serde_json::to_vec(&full).expect("merged runtime config serialises");
        sp_io::TestExternalities::new_empty().execute_with(|| {
            build_state(&bytes).expect("genesis preset builds storage without panic");
            // R2: every built genesis carries the runtime heap.
            assert_eq!(
                sp_io::storage::get(sp_core::storage::well_known_keys::HEAP_PAGES)
                    .map(|bytes| bytes.to_vec()),
                Some(crate::RUNTIME_HEAP_PAGES.to_le_bytes().to_vec()),
                "genesis `:heappages` is RUNTIME_HEAP_PAGES"
            );
            // F1: genesis starts congestion pricing at its floor, today's fee.
            assert_eq!(
                pallet_transaction_payment::NextFeeMultiplier::<crate::Runtime>::get(),
                pallet_transaction_payment::Multiplier::from_u32(1)
            );
            assert_eq!(
                pallet_faucet_ops::State::<crate::Runtime>::get(),
                pallet_faucet_ops::FaucetState::Enabled
            );
            assert_eq!(
                pallet_faucet_ops::Authority::<crate::Runtime>::get(),
                expected_faucet
            );
            assert_eq!(
                pallet_collective::Members::<crate::Runtime, pallet_collective::Instance1>::get(),
                expected_members
            );
            #[cfg(not(feature = "runtime-benchmarks"))]
            {
                assert_eq!(
                    pallet_staking::MaxNominatorsCount::<crate::Runtime>::get(),
                    Some(1024)
                );
                assert_eq!(
                    pallet_staking::MinValidatorBond::<crate::Runtime>::get(),
                    2_000 * crate::UNIT
                );
                assert_eq!(
                    pallet_staking::MinNominatorBond::<crate::Runtime>::get(),
                    10 * crate::UNIT
                );
            }
            #[cfg(feature = "runtime-benchmarks")]
            {
                assert_eq!(
                    pallet_staking::MaxNominatorsCount::<crate::Runtime>::get(),
                    None
                );
                assert_eq!(pallet_staking::MinValidatorBond::<crate::Runtime>::get(), 0);
            }
            assert!(pallet_emission_controller::Enabled::<crate::Runtime>::get());
            assert_eq!(
                pallet_emission_controller::Routes::<crate::Runtime>::get().len(),
                2
            );
            assert_eq!(
                pallet_emission_controller::FaucetBudget::<crate::Runtime>::get(),
                1_000_000_000 * crate::UNIT
            );
            assert_ne!(
                crate::EmissionController::pot(0),
                crate::EmissionController::pot(1)
            );
            assert_eq!(
                <pallet_evm_chain_id::ChainId<crate::Runtime> as Get<u64>>::get(),
                expected_chain_id
            );
        });
    }

    #[test]
    fn rehearsal_preset_keeps_four_validator_floor() {
        let patch = rehearsal_config_genesis();
        assert_eq!(patch["staking"]["minimumValidatorCount"], 4);
        assert_eq!(patch["staking"]["stakers"].as_array().unwrap().len(), 4);
        let members: Vec<AccountId> =
            serde_json::from_value(patch["foundationMembership"]["members"].clone()).unwrap();
        let mut expected: Vec<_> = ["//Alice", "//Bob", "//Charlie"]
            .iter()
            .map(|seed| tx_account_from_seed(seed))
            .collect();
        expected.sort();
        assert_eq!(members, expected);
        let faucet = tx_account_from_seed("//Eve");
        assert!(!members.contains(&faucet));
        assert_eq!(
            patch["faucetOps"]["authority"],
            serde_json::to_value(&faucet).unwrap()
        );
        let balances: Vec<(AccountId, crate::Balance)> =
            serde_json::from_value(patch["balances"]["balances"].clone()).unwrap();
        assert!(balances
            .iter()
            .any(|(who, balance)| who == &faucet && *balance > 0));
        assert_preset_builds_storage_with_chain_id(patch, pallet_evm_chain_id::LOCAL_CHAIN_ID);
    }

    /// V0 governance exists to separate the council from the validator set.
    /// The mainnet preset turns the requirement on; local presets keep the
    /// single-key convenience.
    #[test]
    fn council_must_be_disjoint_from_operators_when_required() {
        let seat = AccountId::from([7; 32]);
        let other = AccountId::from([8; 32]);
        assert_eq!(
            assert_council_disjoint(&[seat.clone()], &[seat.clone()], true),
            Err("council member is also a validator operator")
        );
        assert!(assert_council_disjoint(&[seat.clone()], &[seat], false).is_ok());
        assert!(assert_council_disjoint(&[other], &[AccountId::from([9; 32])], true).is_ok());
    }

    #[test]
    fn development_preset_builds() {
        assert_preset_builds_storage_with_chain_id(
            development_config_genesis(),
            pallet_evm_chain_id::LOCAL_CHAIN_ID,
        );
    }

    #[test]
    fn local_preset_builds() {
        assert_preset_builds_storage_with_chain_id(
            local_config_genesis(),
            pallet_evm_chain_id::LOCAL_CHAIN_ID,
        );
    }

    #[test]
    fn local_three_validator_preset_builds() {
        assert_preset_builds_storage_with_chain_id(
            local_three_validator_config_genesis(),
            pallet_evm_chain_id::LOCAL_CHAIN_ID,
        );
    }

    #[test]
    fn quip_testnet_preset_builds() {
        let patch = quip_testnet_config_genesis();
        let members = patch["foundationMembership"]["members"].as_array().unwrap();
        let approved = patch["validatorAdmission"]["approved"].as_array().unwrap();
        assert_eq!(members.len(), 3);
        assert_eq!(members, approved);
        assert!(members[0] != members[1] && members[0] != members[2] && members[1] != members[2]);
        assert_eq!(patch["faucetOps"]["authority"], members[0]);
        assert_eq!(
            patch["quantumComputeMempool"]["defaultIsingSpecBuilder"],
            members[0]
        );
        assert_preset_builds_storage_with_chain_id(patch, pallet_evm_chain_id::TESTNET_CHAIN_ID);
    }

    #[test]
    fn quip_testnet_preset_is_registered() {
        let json = get_preset(&PresetId::from(QUIP_TESTNET_RUNTIME_PRESET));
        assert!(json.is_some(), "quip_testnet preset must be registered");
        let bytes = json.unwrap();
        assert!(!bytes.is_empty(), "preset must produce non-empty JSON");
    }

    /// Pinned operator-1 account hex. Catches silent breaks in either the
    /// hybrid public-key wire format or the `account_id_from_public` derivation
    /// (which would re-key every genesis account and brick the testnet).
    const OPERATOR_1_PINNED_ACCOUNT_HEX: &str =
        "c5c1e685e181d2939fddaf43e61455c0f00a99d2716d59b1f90674e5c0292510";

    #[test]
    fn quip_testnet_operator_1_account_is_pinned() {
        // Drive the same derivation `quip_testnet_config_genesis` uses: parse
        // the committed BABE public bytes, then derive the account id via
        // `account_id_from_public`. A regression in either step (hybrid public
        // wire format, account id domain separator) re-keys every operator at
        // genesis, so this assertion is the load-bearing canary.
        let op1_babe = HybridBabePublic::from_slice(
            &try_decode_hex(
                include_str!("genesis_quip_testnet/operator_1_babe.hex"),
                "genesis_quip_testnet/operator_1_babe.hex",
            )
            .unwrap(),
        )
        .expect("operator_1_babe.hex must decode to a valid hybrid BABE public");
        let derived = account_id_from_public(&op1_babe);
        let derived_hex = hex_encode(&derived.encode());
        assert_eq!(
            derived_hex, OPERATOR_1_PINNED_ACCOUNT_HEX,
            "operator-1 account derivation drift. If intentional, update \
             OPERATOR_1_PINNED_ACCOUNT_HEX and the committed operator hex files \
             together: {derived_hex}",
        );
    }

    #[test]
    fn alice_account_id_is_pinned() {
        let alice = tx_account_from_seed(&Sr25519Keyring::Alice.to_seed());
        let hex = hex_encode(&alice.encode());
        assert_eq!(
            hex, ALICE_PINNED_ACCOUNT_HEX,
            "Alice's derived account id changed. If this is intentional, update \
             ALICE_PINNED_ACCOUNT_HEX above with the new value: {hex}",
        );
    }
    // Captured by running get_preset in both feature configurations: first on
    // unmodified 59a095c, then again each time the dev keys' derivation
    // changed: SDK repin A's HKDF junction derivation (Hacken WP2 F-2026-20496),
    // which changed every preset with junction-derived dev keys but not
    // quip_testnet (operator keys), and pqhybridsign 0.2.0's component seeds.
    // Comparing serialized bytes catches drift the parity gate cannot: the
    // same accidental change in both runtime trees.
    //
    // To regenerate, run the ignored `print_legacy_preset_hashes` below, once
    // per profile; `scripts/regenerate-quip-hd-fixtures.sh` does this and
    // writes the file. This test has no switch that turns its check off.
    #[test]
    fn legacy_preset_bytes_match_pre_launch_base() {
        let fixture: Value =
            serde_json::from_str(include_str!("genesis_legacy_hashes.json")).unwrap();
        let profile = if cfg!(feature = "runtime-benchmarks") {
            "benchmark"
        } else {
            "production"
        };
        let expected = fixture[profile].as_object().unwrap();
        assert_eq!(expected.len(), 5);
        for (name, hash) in expected {
            let bytes = get_preset(&PresetId::from(name.clone())).unwrap();
            assert_eq!(
                hex_encode(&sp_io::hashing::blake2_256(&bytes)),
                hash.as_str().unwrap(),
                "legacy preset changed: {name}"
            );
        }
    }

    /// Prints `legacy_hash <profile> <preset> <hash>` for every preset in
    /// genesis_legacy_hashes.json, from this build's `get_preset`. It checks
    /// nothing, so it is ignored by default; the regeneration script runs it
    /// with `--ignored --nocapture`.
    #[test]
    #[ignore = "prints the preset hashes for scripts/regenerate-quip-hd-fixtures.sh"]
    fn print_legacy_preset_hashes() {
        let fixture: Value =
            serde_json::from_str(include_str!("genesis_legacy_hashes.json")).unwrap();
        let profile = if cfg!(feature = "runtime-benchmarks") {
            "benchmark"
        } else {
            "production"
        };
        for name in fixture[profile].as_object().unwrap().keys() {
            let bytes = get_preset(&PresetId::from(name.clone())).unwrap();
            let hash = hex_encode(&sp_io::hashing::blake2_256(&bytes));
            println!("legacy_hash {profile} {name} {hash}");
        }
    }

    // Fixture-only identities, in a separate derivation domain from every
    // legacy/dev preset. Never a production fallback or real keys. The floats
    // use the approved mainnet policy; negative tests override them explicitly.
    const FIXTURE_LAUNCH_AT: u64 = 1_763_000_000;

    fn ready_mainnet_fixture() -> MainnetInputs {
        MainnetInputs {
            council: (40..46).map(|i| AccountId::new([i; 32])).collect(),
            council_placeholders: vec![],
            validators: (1..=5)
                .map(|index| {
                    let seed = format!("//QUI2083MainnetFixture//Validator{index}");
                    MainnetValidator {
                        // A separate stash: a stash equal to the BABE-derived account is
                        // refused on mainnet (decision 1).
                        stash: tx_account_from_seed(&format!("{seed}//stash")),
                        session_keys: Some((
                            babe_authority_from_seed(&seed),
                            grandpa_authority_from_seed(&seed),
                        )),
                    }
                })
                .collect(),
            spec_builder: AccountId::new([90; 32]),
            validator_float: MAINNET_VALIDATOR_FLOAT,
            council_float: MAINNET_COUNCIL_FLOAT,
            spec_builder_float: MAINNET_SPEC_BUILDER_FLOAT,
            allocation: mainnet_allocation::fixture(),
            launch_at: Some(FIXTURE_LAUNCH_AT),
        }
    }

    fn funding_from_patch(patch: &Value) -> GenesisFunding {
        GenesisFunding {
            balances: serde_json::from_value(patch["balances"]["balances"].clone()).unwrap(),
            faucet: serde_json::from_value(patch["faucetOps"].clone()).unwrap(),
            faucet_budget: serde_json::from_value(
                patch["emissionController"]["faucetBudget"].clone(),
            )
            .unwrap(),
        }
    }

    fn assert_launch_storage(
        patch: Value,
        chain_id: u64,
        validator_count: u32,
        council_count: usize,
    ) {
        use frame_support::traits::Get;
        let funding = funding_from_patch(&patch);
        let mut full = serde_json::to_value(crate::RuntimeGenesisConfig::default()).unwrap();
        assert!(patch.get("sudo").is_none());
        assert_eq!(patch["staking"]["validatorCount"], validator_count);
        assert_eq!(patch["staking"]["minimumValidatorCount"], 3);
        assert_eq!(patch["emissionController"]["enabled"], true);
        assert_eq!(patch["emissionController"]["startAt"], FIXTURE_LAUNCH_AT);
        let council: Vec<AccountId> =
            serde_json::from_value(patch["foundationMembership"]["members"].clone()).unwrap();
        let approved: Vec<AccountId> =
            serde_json::from_value(patch["validatorAdmission"]["approved"].clone()).unwrap();
        assert_eq!(council.len(), council_count);
        assert_eq!(approved.len(), validator_count as usize);
        assert!(assert_council_disjoint(&council, &approved, true).is_ok());
        let builder: AccountId = serde_json::from_value(
            patch["quantumComputeMempool"]["defaultIsingSpecBuilder"].clone(),
        )
        .unwrap();
        let keys: Vec<(AccountId, AccountId, crate::BoxedSessionKeys)> =
            serde_json::from_value(patch["session"]["keys"].clone()).unwrap();
        assert_eq!(keys.len(), validator_count as usize);
        merge_json(&mut full, patch);
        sp_io::TestExternalities::new_empty().execute_with(|| {
            build_state(&serde_json::to_vec(&full).unwrap()).unwrap();
            assert_eq!(
                pallet_transaction_payment::NextFeeMultiplier::<crate::Runtime>::get(),
                pallet_transaction_payment::Multiplier::from_u32(1)
            );
            assert_eq!(
                pallet_evm_chain_id::Eip155ChainId::<crate::Runtime>::get(),
                chain_id
            );
            assert_eq!(
                <pallet_evm_chain_id::ChainId<crate::Runtime> as Get<u64>>::get(),
                chain_id
            );
            assert_eq!(
                pallet_staking::ValidatorCount::<crate::Runtime>::get(),
                validator_count
            );
            assert_eq!(
                pallet_staking::MinimumValidatorCount::<crate::Runtime>::get(),
                3
            );
            #[cfg(not(feature = "runtime-benchmarks"))]
            {
                assert_eq!(
                    pallet_staking::MaxNominatorsCount::<crate::Runtime>::get(),
                    Some(1024)
                );
                assert_eq!(
                    pallet_staking::MinValidatorBond::<crate::Runtime>::get(),
                    2_000 * crate::UNIT
                );
                assert_eq!(
                    pallet_staking::MinNominatorBond::<crate::Runtime>::get(),
                    10 * crate::UNIT
                );
            }
            #[cfg(feature = "runtime-benchmarks")]
            {
                assert_eq!(
                    pallet_staking::MaxNominatorsCount::<crate::Runtime>::get(),
                    None
                );
                assert_eq!(pallet_staking::MinValidatorBond::<crate::Runtime>::get(), 0);
                assert_eq!(pallet_staking::MinNominatorBond::<crate::Runtime>::get(), 0);
            }
            let actual_council =
                pallet_collective::Members::<crate::Runtime, pallet_collective::Instance1>::get();
            assert_eq!(
                actual_council.iter().collect::<BTreeSet<_>>(),
                council.iter().collect()
            );
            assert_eq!(
                pallet_validator_admission::Mode::<crate::Runtime>::get(),
                pallet_validator_admission::AdmissionMode::FoundationOnly
            );
            assert_eq!(
                pallet_validator_admission::Approved::<crate::Runtime>::get()
                    .iter()
                    .collect::<BTreeSet<_>>(),
                approved.iter().collect()
            );
            assert_eq!(
                pallet_session::Validators::<crate::Runtime>::get()
                    .iter()
                    .collect::<BTreeSet<_>>(),
                approved.iter().collect()
            );
            for (stash, controller, session_keys) in keys {
                assert_eq!(stash, controller);
                assert_eq!(
                    pallet_session::NextKeys::<crate::Runtime>::get(&stash),
                    Some(session_keys)
                );
                let ledger = pallet_staking::Ledger::<crate::Runtime>::get(&stash).unwrap();
                assert_eq!(ledger.active, 2_000 * crate::UNIT);
                assert_eq!(ledger.total, 2_000 * crate::UNIT);
                assert_eq!(ledger.stash, stash);
            }
            for (who, amount) in &funding.balances {
                let account = frame_system::Account::<crate::Runtime>::get(who);
                assert_eq!(account.data.free + account.data.reserved, *amount);
            }
            assert_eq!(pallet_vesting::Vesting::<crate::Runtime>::iter().count(), 0);
            assert_eq!(
                pallet_vesting::StorageVersion::<crate::Runtime>::get(),
                pallet_vesting::Releases::V1
            );
            // SDK 845eb99 frame/revive/src/lib.rs:791-800 mints one ED
            // into this named pallet account. This is the only technical
            // genesis deposit outside the explicit operational allocations.
            let revive_account = pallet_revive::Pallet::<crate::Runtime>::account_id();
            assert!(funding
                .balances
                .iter()
                .all(|(who, _)| who != &revive_account));
            let revive = frame_system::Account::<crate::Runtime>::get(&revive_account);
            assert_eq!(revive.data.free, crate::EXISTENTIAL_DEPOSIT);
            assert_eq!(revive.data.reserved, 0);
            assert_eq!(
                pallet_balances::TotalIssuance::<crate::Runtime>::get(),
                funding
                    .balances
                    .iter()
                    .map(|(_, amount)| amount)
                    .sum::<u128>()
                    .checked_add(crate::EXISTENTIAL_DEPOSIT)
                    .unwrap()
            );
            assert_eq!(
                pallet_faucet_ops::State::<crate::Runtime>::get(),
                funding.faucet.state
            );
            assert_eq!(
                pallet_faucet_ops::Authority::<crate::Runtime>::get(),
                funding.faucet.authority
            );
            assert!(pallet_emission_controller::Enabled::<crate::Runtime>::get());
            assert_eq!(
                pallet_emission_controller::StartAt::<crate::Runtime>::get(),
                Some(FIXTURE_LAUNCH_AT)
            );
            assert_eq!(
                pallet_emission_controller::FaucetBudget::<crate::Runtime>::get(),
                funding.faucet_budget
            );
            assert_eq!(
                pallet_emission_controller::FaucetIssued::<crate::Runtime>::get(),
                0
            );
            assert_eq!(
                pallet_emission_controller::Routes::<crate::Runtime>::get().to_vec(),
                vec![
                    (
                        pallet_emission_controller::ISING_SUBNET,
                        sp_runtime::Perbill::from_percent(50)
                    ),
                    (
                        pallet_emission_controller::QVRF_SUBNET,
                        sp_runtime::Perbill::from_percent(50)
                    ),
                ]
            );
            let spec_id =
                <crate::Runtime as pallet_quantum_compute_mempool::Config>::DefaultIsingSpecId::get(
                );
            assert_eq!(
                pallet_quantum_compute_mempool::JobSpecs::<crate::Runtime>::get(spec_id)
                    .unwrap()
                    .builder,
                builder
            );
        });
    }

    #[test]
    fn mainnet_fixture_builds_the_decided_policy() {
        let inputs = ready_mainnet_fixture();
        let patch = mainnet_genesis(inputs.clone()).unwrap();
        let funding = funding_from_patch(&patch);
        let validators: Vec<_> = inputs.validators.iter().map(|v| v.stash.clone()).collect();
        validate_mainnet_funding(
            &funding,
            &validators,
            &inputs.council,
            &inputs.spec_builder,
            &inputs.allocation.custody,
            inputs.allocation.total.unwrap(),
        )
        .unwrap();
        assert_eq!(funding.balances.len(), 13);
        for (who, amount) in &funding.balances {
            let expected = if validators.contains(who) {
                2_010 * crate::UNIT
            } else if who == &inputs.allocation.custody {
                100 * crate::UNIT
            } else {
                10 * crate::UNIT
            };
            assert_eq!(*amount, expected);
            assert_ne!(*amount, 1u128 << 60);
        }
        assert_eq!(
            funding.faucet.state,
            pallet_faucet_ops::FaucetState::PermanentlyDisabled
        );
        assert!(funding.faucet.authority.is_none());
        assert_eq!(funding.faucet_budget, 0);
        let explicit_issuance = funding
            .balances
            .iter()
            .map(|(_, amount)| amount)
            .sum::<u128>();
        // Approved operational funds plus the synthetic 100-UNIT custody fixture.
        assert_eq!(explicit_issuance, 10_220 * crate::UNIT);
        assert_eq!(
            explicit_issuance.checked_add(crate::EXISTENTIAL_DEPOSIT),
            Some(10_220 * crate::UNIT + crate::UNIT / 1_000)
        );
        // This also checks actual TotalIssuance and the named Revive account.
        assert_launch_storage(patch, 20_049, 5, 6);
    }

    #[test]
    fn mainnet_allocation_readiness_is_enforced_by_genesis() {
        for case in 0..7 {
            let mut input = ready_mainnet_fixture();
            let expected = match case {
                0 => {
                    input.allocation.total = None;
                    "MAINNET_ALLOCATION_TOTAL is TBD"
                }
                1 => {
                    input.allocation.custody = mainnet_allocation::custody_placeholder();
                    "unresolved mainnet custody placeholder"
                }
                2 => {
                    input.allocation.recipients = None;
                    "MAINNET_ALLOCATION_RECIPIENTS is TBD"
                }
                3 => {
                    input.allocation.terms = None;
                    "MAINNET_ALLOCATION_TERMS is TBD"
                }
                4 => {
                    input.allocation.custody = input.validators[0].stash.clone();
                    "custody must be a dedicated account"
                }
                5 => {
                    input.allocation.terms.as_mut().unwrap().cadence_blocks = 0;
                    "positive cadence"
                }
                _ => {
                    input.allocation.total = Some(crate::UNIT);
                    "exceed custody funding"
                }
            };
            assert!(
                mainnet_genesis(input).unwrap_err().contains(expected),
                "case {case}"
            );
        }
    }

    #[test]
    fn mainnet_allocation_funds_only_custody_and_allows_validator_recipients() {
        let mut input = ready_mainnet_fixture();
        let recipient = input.allocation.recipients.as_ref().unwrap()[0].clone();
        let funding = funding_from_patch(&mainnet_genesis(input.clone()).unwrap());
        assert!(!funding.balances.iter().any(|(who, _)| who == &recipient));
        let stash = input.validators[0].stash.clone();
        input.allocation.recipients = Some(vec![stash.clone()]);
        input.allocation.terms.as_mut().unwrap().tranches[0].recipient = stash.clone();
        let patch = mainnet_genesis(input).unwrap();
        assert_eq!(funding_from_patch(&patch).balances, funding.balances);
        assert_launch_storage(patch, 20_049, 5, 6);
    }

    #[test]
    fn mainnet_custody_is_included_in_checked_total_issuance() {
        let mut input = ready_mainnet_fixture();
        input.allocation.total = Some(u128::MAX);
        assert_eq!(
            mainnet_genesis(input).unwrap_err(),
            "mainnet genesis blocked: total issuance overflows"
        );
    }

    #[test]
    fn mainnet_rejects_aggregate_allocation_overflow() {
        let mut inputs = ready_mainnet_fixture();
        inputs.validator_float = Some(7 * crate::UNIT);
        inputs.council_float = Some(u128::MAX / 2);
        inputs.spec_builder_float = Some(13 * crate::UNIT);
        // Each allocation fits; the six council allocations together do not.
        assert!(VALIDATOR_BOND
            .checked_add(inputs.validator_float.unwrap())
            .is_some());
        assert!(inputs.council_float.unwrap().checked_mul(6).is_none());
        assert_eq!(
            mainnet_genesis(inputs).err().as_deref(),
            Some("mainnet genesis blocked: total issuance overflows")
        );
    }

    #[test]
    fn mainnet_rejects_aggregate_overflow_from_revive_deposit() {
        let mut inputs = ready_mainnet_fixture();
        let funding = funding_from_patch(&mainnet_genesis(inputs.clone()).unwrap());
        let other_allocations = funding
            .balances
            .iter()
            .filter(|(account, _)| account != &inputs.spec_builder)
            .try_fold(0u128, |total, (_, amount)| total.checked_add(*amount))
            .unwrap();
        let builder_float = u128::MAX.checked_sub(other_allocations).unwrap();
        // The explicit allocations sum to MAX exactly. Only the separately
        // minted revive ED makes total issuance unrepresentable.
        let explicit_sum = other_allocations.checked_add(builder_float).unwrap();
        assert_eq!(explicit_sum, u128::MAX);
        assert!(explicit_sum
            .checked_add(crate::EXISTENTIAL_DEPOSIT)
            .is_none());
        inputs.spec_builder_float = Some(builder_float);
        assert_eq!(
            mainnet_genesis(inputs).err().as_deref(),
            Some("mainnet genesis blocked: total issuance overflows")
        );
    }

    fn assert_mainnet_network_key_collisions_rejected(component: usize) {
        let fixture = ready_mainnet_fixture();
        // Spell these independently of the gate's keyring iteration, covering
        // both legacy to_seed() and canonical SDK stash derivation forms.
        let seeds = ["//Alice", "//AliceStash", "//Alice//stash", "//One"];
        let cases = quip_testnet_authorities()
            .into_iter()
            .map(|keys| ("testnet operator", keys))
            .chain(seeds.iter().map(|seed| {
                (
                    "standard dev keyring",
                    (
                        tx_account_from_seed(seed),
                        babe_authority_from_seed(seed),
                        grandpa_authority_from_seed(seed),
                    ),
                )
            }));
        for (source, (stash, babe, grandpa)) in cases {
            let mut inputs = fixture.clone();
            // Alter only one field on the last validator, leaving all earlier
            // readiness, funding and within-network uniqueness checks valid.
            let validator = inputs.validators.last_mut().unwrap();
            let kind = match component {
                0 => {
                    validator.stash = stash;
                    "stash"
                }
                1 => {
                    validator.session_keys.as_mut().unwrap().0 = babe;
                    "BABE key"
                }
                _ => {
                    validator.session_keys.as_mut().unwrap().1 = grandpa;
                    "GRANDPA key"
                }
            };
            let expected =
                format!("mainnet genesis blocked: Validator 5 {kind} is reused from {source}");
            assert_eq!(
                mainnet_genesis(inputs).err().as_deref(),
                Some(expected.as_str())
            );
        }
    }

    /// The pinned legacy set rejects on its own, with no derived entries: the bare development
    /// phrase's account from the report and a legacy account are refused as "pinned legacy dev
    /// key" (Hacken WP2 F-2026-20777, decision 7; review round 1). pqhybridsign 0.2.0 gives the
    /// bare phrase a new FN-DSA half (its QUIP HD v1 seed), so the phrase's current keys are not
    /// in the static pinned set; the guard's derived "bare development phrase" entry refuses
    /// them, as it refuses the current `//Alice` (the test below).
    #[test]
    fn the_pinned_set_alone_rejects_the_bare_dev_phrase_and_a_legacy_account() {
        let pinned_only = ForbiddenKeys { entries: vec![] };
        let report = "220a8eaedde5b9f4e5ed509298ef2dbe461e8be3f55f0ad6e8d49038f6c334d5";
        let legacy_bare_phrase = legacy_dev_keys::LEGACY_ACCOUNTS
            .iter()
            .find(|bytes| hex_encode(bytes.as_slice()) == report)
            .map(|bytes| AccountId::from(*bytes))
            .expect("the report's bare dev phrase account stays pinned");
        assert_eq!(
            pinned_only.account(&legacy_bare_phrase),
            Some("pinned legacy dev key")
        );
        let legacy = AccountId::from(legacy_dev_keys::LEGACY_ACCOUNTS[0]);
        assert_eq!(pinned_only.account(&legacy), Some("pinned legacy dev key"));

        let phrase = sp_core::crypto::DEV_PHRASE;
        let account = tx_account_from_seed(phrase);
        let babe = babe_authority_from_seed(phrase);
        let grandpa = grandpa_authority_from_seed(phrase);
        assert_ne!(account, legacy_bare_phrase);
        assert_eq!(pinned_only.account(&account), None);
        assert_eq!(pinned_only.babe(&babe), None);
        assert_eq!(pinned_only.grandpa(&grandpa), None);

        let forbidden = ForbiddenKeys::build(None);
        assert_eq!(forbidden.account(&account), Some("bare development phrase"));
        assert_eq!(forbidden.babe(&babe), Some("bare development phrase"));
        assert_eq!(forbidden.grandpa(&grandpa), Some("bare development phrase"));
    }

    /// SDK repin A (HKDF hard junctions, Hacken WP2 F-2026-20496) changed every junction-derived
    /// key. The pinned legacy set is static, so it still holds the pre-change `//Alice`; the
    /// guard derives the current `//Alice` at runtime. Both are forbidden, and they differ
    /// (decision 7, as amended for #13: the pinned list stays byte-identical).
    #[test]
    fn junction_derived_alice_differs_from_its_pinned_legacy_key_and_both_are_forbidden() {
        // `tx_account_from_seed("//Alice")` at the audit base (the pre-repin canary value).
        const LEGACY_ALICE_ACCOUNT: &str =
            "4de1b06b817f61f830d5b046e4fed5c124aa52ea97ba077817c225e56e757ac9";
        let legacy = legacy_dev_keys::LEGACY_ACCOUNTS
            .iter()
            .find(|bytes| hex_encode(bytes.as_slice()) == LEGACY_ALICE_ACCOUNT)
            .map(|bytes| AccountId::from(*bytes))
            .expect("the pre-change //Alice account stays pinned");
        let current = tx_account_from_seed("//Alice");
        let babe = babe_authority_from_seed("//Alice");
        let grandpa = grandpa_authority_from_seed("//Alice");

        assert_ne!(current, legacy);
        assert_eq!(
            pinned_digest(legacy_dev_keys::LEGACY_BABE_KEY_DIGESTS, babe.as_slice()),
            None
        );
        assert_eq!(
            pinned_digest(
                legacy_dev_keys::LEGACY_GRANDPA_KEY_DIGESTS,
                grandpa.as_slice()
            ),
            None
        );

        let forbidden = ForbiddenKeys::build(None);
        assert_eq!(forbidden.account(&legacy), Some("pinned legacy dev key"));
        for found in [
            forbidden.account(&current),
            forbidden.babe(&babe),
            forbidden.grandpa(&grandpa),
        ] {
            let source = found.expect("the current //Alice keys are forbidden");
            assert_ne!(source, "pinned legacy dev key");
        }
    }

    /// QUI-2562 (decision 7 item 5): the pinned lists carry the dev keys of the two derivations
    /// that were public before pqhybridsign 0.2.0. A known key of each set is pinned on its own:
    /// `//Alice`'s account at Hacken's `218dfc0` (repin A, HKDF junctions) and at GregoAI's
    /// `94ed81d` (QUIP HD `hybrid_leaf`), each as that head's runtime pinned it. Neither is the
    /// current `//Alice`, which the derived entries cover.
    #[test]
    fn the_pinned_lists_carry_the_repin_a_and_hybrid_leaf_dev_keys() {
        let pinned_only = ForbiddenKeys { entries: vec![] };
        let current = tx_account_from_seed("//Alice");
        for (head, alice) in [
            (
                "218dfc0",
                "c31b8806b6d2f7f9f65cd3d0a0883c62f75249847aa9e57368638337002b4de1",
            ),
            (
                "94ed81d",
                "a1d2764702d2e458c1885ae8e4604ef52550066ff7337f07cfbd7b9ffb24d3d0",
            ),
        ] {
            let account = legacy_dev_keys::LEGACY_ACCOUNTS
                .iter()
                .find(|bytes| hex_encode(bytes.as_slice()) == alice)
                .map(|bytes| AccountId::from(*bytes))
                .unwrap_or_else(|| panic!("//Alice at {head} is pinned"));
            assert_eq!(pinned_only.account(&account), Some("pinned legacy dev key"));
            assert_ne!(account, current, "//Alice at {head} is the current one");
        }
        // Each list: the audit base set (21) plus the two appended sets (20 and 21 entries that
        // were not pinned yet), without repeats.
        for list in [
            legacy_dev_keys::LEGACY_BABE_KEY_DIGESTS,
            legacy_dev_keys::LEGACY_GRANDPA_KEY_DIGESTS,
            legacy_dev_keys::LEGACY_ACCOUNTS,
        ] {
            assert_eq!(list.len(), 21 + 20 + 21);
            assert_eq!(list.iter().collect::<BTreeSet<_>>().len(), list.len());
        }
    }

    /// #9's helper refuses a genesis session key with a degenerate classical half, now that SDK
    /// repin A refuses it in `to_suite_public` (Hacken WP2 F-2026-20494, decision 11 item 3).
    #[test]
    fn genesis_refuses_a_degenerate_classical_half() {
        use sp_core::crypto::ByteArray;
        let babe = babe_authority_from_seed("//Alice");
        let grandpa = grandpa_authority_from_seed("//Alice");
        let with_classical = |key: &[u8], classical: [u8; 32]| {
            let mut bytes = key.to_vec();
            bytes[..32].copy_from_slice(&classical);
            bytes
        };
        let grandpa_with = |classical: [u8; 32]| {
            GrandpaId::from_slice(&with_classical(grandpa.as_slice(), classical)).unwrap()
        };
        assert_eq!(session_keys_are_valid(&babe, &grandpa), Ok(()));

        // H4: the sr25519 half is the Ristretto identity (32 zero bytes).
        let babe_identity = BabeId::from_slice(&with_classical(babe.as_slice(), [0; 32])).unwrap();
        assert_eq!(
            session_keys_are_valid(&babe_identity, &grandpa),
            Err("BABE key")
        );
        let alice = tx_account_from_seed("//Alice");
        let refused = validate_session_keys(&[(alice, babe_identity, grandpa.clone())]);
        assert_eq!(
            refused,
            Err("genesis blocked: Validator 1 BABE key does not decode for its scheme or has a degenerate classical half".into())
        );

        // H2: the ed25519 identity (y = 1), a small-order point.
        let mut ed25519_identity = [0u8; 32];
        ed25519_identity[0] = 1;
        assert_eq!(
            session_keys_are_valid(&babe, &grandpa_with(ed25519_identity)),
            Err("GRANDPA key")
        );

        // H2: y = p + 3 is a non-canonical encoding of a point that is not small-order
        // (ZIP-215 decodes it); its canonical twin y = 3 is accepted.
        let mut canonical = [0u8; 32];
        canonical[0] = 3;
        let mut non_canonical = [0xffu8; 32];
        non_canonical[0] = 0xf0;
        non_canonical[31] = 0x7f;
        assert_eq!(
            session_keys_are_valid(&babe, &grandpa_with(canonical)),
            Ok(())
        );
        assert_eq!(
            session_keys_are_valid(&babe, &grandpa_with(non_canonical)),
            Err("GRANDPA key")
        );
    }

    /// The bare development phrase's account from the report is pinned.
    #[test]
    fn the_reports_bare_dev_phrase_account_is_pinned() {
        let report = "220a8eaedde5b9f4e5ed509298ef2dbe461e8be3f55f0ad6e8d49038f6c334d5";
        assert!(legacy_dev_keys::LEGACY_ACCOUNTS
            .iter()
            .any(|account| hex_encode(account) == report));
    }

    /// A key matches the pinned set by its `blake2_256` digest, and only then.
    #[test]
    fn pinned_digest_matches_by_blake2_256() {
        let key = [7u8; 929];
        let pinned = [sp_io::hashing::blake2_256(&key)];
        assert_eq!(pinned_digest(&pinned, &key), Some("pinned legacy dev key"));
        assert_eq!(pinned_digest(&pinned, &[8u8; 929]), None);
    }

    /// Every privileged account role rejects every forbidden account: each pinned legacy
    /// account, a derived dev keyring account, the bare development phrase and a testnet
    /// operator, in each of council seat, custody account, Ising spec builder and faucet
    /// authority. Checked against one prebuilt forbidden set (building it derives the dev
    /// keyring, which is slow in a debug build).
    #[test]
    fn every_forbidden_account_is_rejected_in_every_privileged_role() {
        let forbidden = ForbiddenKeys::build(None);
        let source_of = |who: &AccountId| {
            forbidden
                .entries
                .iter()
                .find(|entry| &entry.1 == who)
                .map(|entry| entry.0)
                .unwrap_or("pinned legacy dev key")
        };
        let accounts: Vec<AccountId> = [
            tx_account_from_seed("//Alice"),
            tx_account_from_seed(sp_core::crypto::DEV_PHRASE),
            quip_testnet_authorities()[0].0.clone(),
        ]
        .into_iter()
        .chain(
            legacy_dev_keys::LEGACY_ACCOUNTS
                .iter()
                .map(|bytes| AccountId::from(*bytes)),
        )
        .collect();
        for who in &accounts {
            for role in [
                "council seat 1",
                "custody account",
                "Ising spec builder",
                "faucet authority",
            ] {
                let expected = format!(
                    "mainnet genesis blocked: {role} is reused from {}",
                    source_of(who)
                );
                assert_eq!(
                    check_network_keys("mainnet", &forbidden, &[], &[(role.into(), who)])
                        .err()
                        .as_deref(),
                    Some(expected.as_str())
                );
            }
        }
        // A fresh account passes.
        let fresh = tx_account_from_seed("//Hacken7FreshAccount");
        assert_eq!(
            check_network_keys(
                "mainnet",
                &forbidden,
                &[],
                &[("council seat 1".into(), &fresh)]
            ),
            Ok(())
        );
    }

    /// The wiring: mainnet_genesis passes council seats, the custody account and the Ising
    /// spec builder to the guard.
    #[test]
    fn mainnet_genesis_checks_council_custody_and_spec_builder() {
        let who = tx_account_from_seed(sp_core::crypto::DEV_PHRASE);
        for role in ["council seat 1", "custody account", "Ising spec builder"] {
            let mut inputs = ready_mainnet_fixture();
            match role {
                "council seat 1" => inputs.council[0] = who.clone(),
                "custody account" => inputs.allocation.custody = who.clone(),
                _ => inputs.spec_builder = who.clone(),
            }
            let expected =
                format!("mainnet genesis blocked: {role} is reused from bare development phrase");
            assert_eq!(
                mainnet_genesis(inputs).err().as_deref(),
                Some(expected.as_str())
            );
        }
    }

    /// The bare development phrase is rejected as a validator stash, BABE key and GRANDPA key.
    #[test]
    fn mainnet_rejects_bare_dev_phrase_validator_keys() {
        let seed = sp_core::crypto::DEV_PHRASE;
        for (component, kind) in [(0, "stash"), (1, "BABE key"), (2, "GRANDPA key")] {
            let mut inputs = ready_mainnet_fixture();
            let validator = inputs.validators.last_mut().unwrap();
            match component {
                0 => validator.stash = tx_account_from_seed(seed),
                1 => validator.session_keys.as_mut().unwrap().0 = babe_authority_from_seed(seed),
                _ => validator.session_keys.as_mut().unwrap().1 = grandpa_authority_from_seed(seed),
            }
            let expected = format!(
                "mainnet genesis blocked: Validator 5 {kind} is reused from bare development phrase"
            );
            assert_eq!(
                mainnet_genesis(inputs).err().as_deref(),
                Some(expected.as_str())
            );
        }
    }

    #[test]
    fn mainnet_rejects_cross_network_stash() {
        assert_mainnet_network_key_collisions_rejected(0);
    }

    /// G-002: a session key with a degenerate classical half is refused, by
    /// the same SDK check every verification surface uses.
    #[test]
    fn genesis_refuses_session_keys_with_a_degenerate_classical_half() {
        let authority = |seed: &str| {
            (
                tx_account_from_seed(seed),
                babe_authority_from_seed(seed),
                grandpa_authority_from_seed(seed),
            )
        };
        let honest = vec![authority("//Alice"), authority("//Bob")];
        assert_eq!(validate_session_keys(&honest), Ok(()));
        // Every testnet operator key passes the check too.
        assert_eq!(validate_session_keys(&quip_testnet_authorities()), Ok(()));

        // The sr25519 identity, and the ed25519 identity (`y = 1`), which is
        // small-order.
        let sr25519_identity = [0u8; 32];
        let mut ed25519_identity = [0u8; 32];
        ed25519_identity[0] = 1;
        for (component, classical) in [(1, sr25519_identity), (2, ed25519_identity)] {
            let mut authorities = honest.clone();
            let (_, babe, grandpa) = authorities.last_mut().unwrap();
            let kind = if component == 1 {
                let mut bytes = babe.to_raw_vec();
                bytes[..32].copy_from_slice(&classical);
                *babe = HybridBabePublic::from_slice(&bytes).unwrap().into();
                "BABE key"
            } else {
                let mut bytes = grandpa.to_raw_vec();
                bytes[..32].copy_from_slice(&classical);
                *grandpa = HybridGrandpaPublic::from_slice(&bytes).unwrap().into();
                "GRANDPA key"
            };
            assert_eq!(
                validate_session_keys(&authorities),
                Err(format!(
                    "genesis blocked: Validator 2 {kind} does not decode for its scheme or has a degenerate classical half"
                ))
            );
        }
    }

    /// The live testnet preset's bytes are pinned on their own, so a failure
    /// in another preset (as in `legacy_preset_bytes_match_pre_launch_base`,
    /// which stops at the first mismatch) cannot mask a change to them.
    #[test]
    fn quip_testnet_preset_bytes_are_pinned() {
        let fixture: Value =
            serde_json::from_str(include_str!("genesis_legacy_hashes.json")).unwrap();
        let profile = if cfg!(feature = "runtime-benchmarks") {
            "benchmark"
        } else {
            "production"
        };
        let bytes = get_preset(&PresetId::from("quip_testnet")).unwrap();
        assert_eq!(
            hex_encode(&sp_io::hashing::blake2_256(&bytes)),
            fixture[profile]["quip_testnet"].as_str().unwrap(),
            "the live testnet preset changed"
        );
    }

    /// The live testnet preset runs the same guard over its operator keys: an
    /// operator key with a degenerate classical half stops it. That valid keys
    /// leave the preset unchanged is `quip_testnet_preset_bytes_are_pinned`.
    #[test]
    fn live_testnet_preset_guards_its_operator_keys() {
        let mut authorities = quip_testnet_authorities();
        let (_, babe, _) = authorities.last_mut().unwrap();
        let mut bytes = babe.to_raw_vec();
        bytes[..32].fill(0);
        *babe = HybridBabePublic::from_slice(&bytes).unwrap().into();
        let Err(panic) = std::panic::catch_unwind(|| quip_testnet_genesis_from(authorities)) else {
            panic!("a degenerate operator key must stop the preset");
        };
        assert_eq!(
            panic.downcast_ref::<&str>().copied(),
            Some(
                "live testnet genesis blocked: an operator session key is duplicated or has \
                 a degenerate classical half (G-002)"
            )
        );
    }

    #[test]
    fn qpa02_genesis_checks_babe_authorities_before_writing_storage() {
        use codec::Decode;

        let (account, babe, grandpa) = quip_testnet_authorities().remove(0);
        let mut public = babe.to_raw_vec();
        for prefix in [[0; 32], [0xff; 32]] {
            public[..32].copy_from_slice(&prefix);
            let invalid_babe: BabeId = HybridBabePublic::from_slice(&public).unwrap().into();
            let session = serde_json::json!([[account, account, { "babe": invalid_babe, "grandpa": grandpa }]]);
            for (pallet, field, entries) in [
                ("session", "keys", session.clone()),
                ("session", "nonAuthorityKeys", session),
                (
                    "babe",
                    "authorities",
                    serde_json::json!([[invalid_babe, 1]]),
                ),
            ] {
                let mut config = serde_json::to_value(RuntimeGenesisConfig::default()).unwrap();
                config[pallet][field] = entries;
                // Call the runtime API without storage. Rejection must precede any pallet writes.
                let json = serde_json::to_vec(&config).unwrap();
                let output =
                    crate::apis::api::dispatch("GenesisBuilder_build_state", &json.encode())
                        .unwrap();
                assert_eq!(
                    sp_genesis_builder::Result::decode(&mut output.as_slice()).unwrap(),
                    Err(format!("Invalid BABE public key in {pallet}.{field}[0]")),
                );
            }
        }
    }

    #[test]
    fn qpa01_grandpa_key_admission_agrees_with_the_pinned_library() {
        use pqhybridsign::{classical::Ed25519, component::ClassicalScheme};

        let authorities = quip_testnet_authorities();
        for (_, babe, grandpa) in &authorities {
            assert!(Ed25519::public_key_is_valid(&grandpa.to_raw_vec()[..32]));
            assert_eq!(session_keys_are_valid(babe, grandpa), Ok(()));
        }

        let (_, babe, grandpa) = &authorities[0];
        let mut public = grandpa.to_raw_vec();
        // The order-four point with y = 0, encoded as both 0 and p under ZIP-215.
        let mut noncanonical_zero = [0xff; 32];
        noncanonical_zero[0] = 0xed;
        noncanonical_zero[31] = 0x7f;
        for prefix in [[0; 32], noncanonical_zero] {
            public[..32].copy_from_slice(&prefix);
            let key = HybridGrandpaPublic::from_slice(&public).unwrap().into();
            assert!(!Ed25519::public_key_is_valid(&prefix));
            assert_eq!(session_keys_are_valid(babe, &key), Err("GRANDPA key"));
        }

        // A non-canonical encoding of a point that is not small-order: y = p + 3 encodes
        // the point of y = 3. Genesis admission (the fork's `to_suite_public`) and the
        // pinned library's key check must agree on both encodings, because both decide
        // which GRANDPA keys are valid (strict RFC 8032 refuses a non-canonical A).
        let mut canonical = [0u8; 32];
        canonical[0] = 3;
        let mut non_canonical = [0xffu8; 32];
        non_canonical[0] = 0xf0;
        non_canonical[31] = 0x7f;
        for (prefix, encoding) in [(canonical, "y = 3"), (non_canonical, "y = p + 3")] {
            public[..32].copy_from_slice(&prefix);
            let key = HybridGrandpaPublic::from_slice(&public).unwrap().into();
            assert_eq!(
                session_keys_are_valid(babe, &key).is_ok(),
                Ed25519::public_key_is_valid(&prefix),
                "genesis admission and pqhybridsign disagree on {encoding}"
            );
        }
        assert!(Ed25519::public_key_is_valid(&canonical));
        assert!(!Ed25519::public_key_is_valid(&non_canonical));
    }

    #[test]
    fn mainnet_rejects_cross_network_babe_key() {
        assert_mainnet_network_key_collisions_rejected(1);
    }

    #[test]
    fn mainnet_rejects_cross_network_grandpa_key() {
        assert_mainnet_network_key_collisions_rejected(2);
    }

    #[test]
    fn mainnet_placeholders_are_pinned_and_export_is_blocked() {
        assert_eq!(
            MAINNET_COUNCIL_PLACEHOLDERS,
            ["Rick", "Colton", "Vik", "Roman", "David", "BVI Admin"]
        );
        let accounts = reserved_mainnet_accounts();
        assert_eq!(accounts.iter().collect::<BTreeSet<_>>().len(), 13);
        assert_eq!(
            accounts.last(),
            Some(&mainnet_allocation::custody_placeholder())
        );
        assert_eq!(
            hex_encode(&sp_io::hashing::blake2_256(
                &accounts[..12].to_vec().encode()
            )),
            "b6e46344fd96bb4deee3a025c407e7a9d502b8c40ad962a535ceb0160c2d9da2"
        );
        assert_eq!(MAINNET_VALIDATOR_FLOAT, Some(10 * crate::UNIT));
        assert_eq!(MAINNET_COUNCIL_FLOAT, Some(10 * crate::UNIT));
        assert_eq!(MAINNET_SPEC_BUILDER_FLOAT, Some(10 * crate::UNIT));
        assert!(mainnet_inputs()
            .validators
            .iter()
            .all(|v| v.session_keys.is_none()));
        assert!(preset_names().contains(&PresetId::from("quip-mainnet")));
        let reason = quip_mainnet_config_genesis().unwrap_err();
        assert_eq!(
            reason,
            "genesis blocked: MAINNET_LAUNCH_AT intended launch instant is TBD"
        );
        let panic =
            std::panic::catch_unwind(|| get_preset(&PresetId::from("quip-mainnet"))).unwrap_err();
        assert_eq!(panic.downcast_ref::<String>().unwrap(), &reason);
    }

    #[test]
    fn mainnet_gate_rejects_inconsistent_markers_and_each_missing_input() {
        let fixture = ready_mainnet_fixture();
        let mut input = mainnet_inputs();
        input.council_placeholders.clear();
        assert!(mainnet_genesis(input)
            .unwrap_err()
            .contains("does not match"));
        let mut input = fixture.clone();
        input.council_placeholders = MAINNET_COUNCIL_PLACEHOLDERS.to_vec();
        assert!(mainnet_genesis(input)
            .unwrap_err()
            .contains("does not match"));
        for case in 0..4 {
            let mut input = fixture.clone();
            match case {
                0 => {
                    input.council.pop();
                }
                1 => {
                    input.validators.pop();
                }
                2 => input.council[1] = input.council[0].clone(),
                _ => input.validators[1].stash = input.validators[0].stash.clone(),
            }
            assert!(mainnet_genesis(input)
                .unwrap_err()
                .contains("exactly six distinct council seats and five distinct validators"));
        }
        for index in 0..5 {
            let mut input = fixture.clone();
            input.validators[index].session_keys = None;
            assert!(mainnet_genesis(input).unwrap_err().contains(&format!(
                "Validator {} BABE/GRANDPA session keys are TBD",
                index + 1
            )));
        }
        for field in 0..3 {
            let mut input = fixture.clone();
            let name = match field {
                0 => {
                    input.validator_float = None;
                    "MAINNET_VALIDATOR_FLOAT"
                }
                1 => {
                    input.council_float = None;
                    "MAINNET_COUNCIL_FLOAT"
                }
                _ => {
                    input.spec_builder_float = None;
                    "MAINNET_SPEC_BUILDER_FLOAT"
                }
            };
            let expected = format!("mainnet genesis blocked: {name} is TBD");
            assert_eq!(
                mainnet_genesis(input).err().as_deref(),
                Some(expected.as_str())
            );
        }
        for value in [0, crate::EXISTENTIAL_DEPOSIT - 1] {
            for (field, name) in [
                "MAINNET_VALIDATOR_FLOAT",
                "MAINNET_COUNCIL_FLOAT",
                "MAINNET_SPEC_BUILDER_FLOAT",
            ]
            .iter()
            .enumerate()
            {
                let mut input = fixture.clone();
                match field {
                    0 => input.validator_float = Some(value),
                    1 => input.council_float = Some(value),
                    _ => input.spec_builder_float = Some(value),
                }
                let expected = format!(
                    "mainnet genesis blocked: {name} must fund a usable operational account"
                );
                assert_eq!(
                    mainnet_genesis(input).err().as_deref(),
                    Some(expected.as_str())
                );
            }
        }
        let mut input = fixture.clone();
        input.validator_float = Some(u128::MAX);
        assert!(mainnet_genesis(input).unwrap_err().contains("overflows"));
        let mut input = fixture.clone();
        input.council[0] = input.validators[0].stash.clone();
        assert!(mainnet_genesis(input)
            .unwrap_err()
            .contains("also a validator"));
        let mut input = fixture.clone();
        input.spec_builder = input.council[0].clone();
        assert!(mainnet_genesis(input)
            .unwrap_err()
            .contains("dedicated account"));
        for role in 0..3 {
            let mut input = fixture.clone();
            // Put a sentinel into a different role as well: role swapping must not bypass the gate.
            let sentinel = mainnet_placeholder("validator", "Validator 1");
            match role {
                0 => input.council[0] = sentinel,
                1 => input.validators[0].stash = sentinel,
                _ => input.spec_builder = sentinel,
            }
            assert!(mainnet_genesis(input)
                .unwrap_err()
                .contains("placeholder account"));
        }
        for key_kind in 0..2 {
            let mut input = fixture.clone();
            let duplicate = input.validators[0].session_keys.clone().unwrap();
            let keys = input.validators[1].session_keys.as_mut().unwrap();
            if key_kind == 0 {
                keys.0 = duplicate.0;
            } else {
                keys.1 = duplicate.1;
            }
            assert!(mainnet_genesis(input)
                .unwrap_err()
                .contains("duplicate BABE or GRANDPA"));
        }
    }

    #[test]
    fn mainnet_funding_rejects_wrong_allocations_and_faucet() {
        let input = ready_mainnet_fixture();
        let validators: Vec<_> = input.validators.iter().map(|v| v.stash.clone()).collect();
        let patch = mainnet_genesis(input.clone()).unwrap();
        for case in 0..10 {
            let mut funding = funding_from_patch(&patch);
            match case {
                0 => funding.balances[0].1 = VALIDATOR_BOND,
                1 => funding.balances[0].1 = VALIDATOR_BOND - 1,
                2 => funding.balances[0].1 = TEST_CURRENCY_ENDOWMENT,
                3 => funding.balances.push(funding.balances[0].clone()),
                4 => funding.balances[0].0 = AccountId::new([99; 32]),
                5 => funding.faucet_budget = 1,
                6 => funding.faucet.state = pallet_faucet_ops::FaucetState::Paused,
                7 => funding.faucet.state = pallet_faucet_ops::FaucetState::Enabled,
                8 => funding.faucet.authority = Some(input.spec_builder.clone()),
                _ => {
                    funding
                        .balances
                        .iter_mut()
                        .find(|(who, _)| who == &input.allocation.custody)
                        .unwrap()
                        .1 += crate::UNIT
                }
            }
            assert!(
                validate_mainnet_funding(
                    &funding,
                    &validators,
                    &input.council,
                    &input.spec_builder,
                    &input.allocation.custody,
                    input.allocation.total.unwrap()
                )
                .is_err(),
                "case {case}"
            );
        }
    }
    // The runtime API must preserve the descriptive refusal, not merely trap
    // opaquely or omit the preset name. Run with an actual non-benchmark Wasm.
    #[cfg(not(feature = "runtime-benchmarks"))]
    #[test]
    fn wasm_preset_api_lists_new_networks_and_reports_why_export_is_blocked() {
        use codec::Decode;
        use sp_core::traits::{CallContext, CodeExecutor, RuntimeCode, WrappedRuntimeCode};
        let wasm = crate::WASM_BINARY.expect("this test requires a real runtime Wasm build");
        let fetcher = WrappedRuntimeCode(wasm.into());
        let code = RuntimeCode {
            code_fetcher: &fetcher,
            heap_pages: None,
            hash: sp_io::hashing::blake2_256(wasm).to_vec(),
        };
        let executor =
            sc_executor::WasmExecutor::<sp_io::SubstrateHostFunctions>::builder().build();
        let mut ext = sp_io::TestExternalities::new_empty();
        let (names, native) = executor.call(
            &mut ext.ext(),
            &code,
            "GenesisBuilder_preset_names",
            &[],
            CallContext::Offchain,
        );
        assert!(!native);
        let names = Vec::<String>::decode(&mut &names.unwrap()[..]).unwrap();
        assert!(names.iter().any(|name| name == "quip-mainnet"));
        assert!(names.iter().any(|name| name == "quip-testnet-relaunch"));
        let args = Some(PresetId::from("quip-testnet-relaunch")).encode();
        let (result, native) = executor.call(
            &mut ext.ext(),
            &code,
            "GenesisBuilder_get_preset",
            &args,
            CallContext::Offchain,
        );
        assert!(!native);
        let reason = result.unwrap_err().to_string();
        assert!(
            reason.contains("relaunch-inputs.toml `launch_at` intended launch instant is TBD"),
            "{reason}"
        );
        let args = Some(PresetId::from("quip-mainnet")).encode();
        let (result, native) = executor.call(
            &mut ext.ext(),
            &code,
            "GenesisBuilder_get_preset",
            &args,
            CallContext::Offchain,
        );
        assert!(!native);
        let reason = result.unwrap_err().to_string();
        assert!(
            reason.contains("genesis blocked: MAINNET_LAUNCH_AT intended launch instant is TBD"),
            "{reason}"
        );
    }
    #[test]
    fn relaunch_council_is_deferred_and_export_is_blocked() {
        assert_eq!(super::relaunch_inputs().unwrap().council, None);
        assert!(preset_names().contains(&PresetId::from("quip-testnet-relaunch")));
        assert!(preset_names().contains(&PresetId::from("quip-mainnet")));
        let reason = quip_testnet_relaunch_config_genesis().unwrap_err();
        assert!(reason.contains("relaunch-inputs.toml `launch_at` intended launch instant is TBD"));
        let panic =
            std::panic::catch_unwind(|| get_preset(&PresetId::from("quip-testnet-relaunch")))
                .unwrap_err();
        assert_eq!(panic.downcast_ref::<String>().unwrap(), &reason);
    }

    /// Fixture-only non-operator accounts for the relaunch release inputs.
    fn relaunch_faucet_authority() -> AccountId {
        AccountId::new([53; 32])
    }

    fn relaunch_spec_builder() -> AccountId {
        AccountId::new([54; 32])
    }

    /// Fixture-only fresh relaunch operators (stash = BABE-derived account, the accepted
    /// testnet design), not a claim of provisioned keys.
    fn fresh_relaunch_operators() -> [(AccountId, BabeId, GrandpaId); RELAUNCH_OPERATORS] {
        core::array::from_fn(|index| {
            let seed = format!("//QUI2080//RelaunchFixture//Operator{index}");
            (
                tx_account_from_seed(&seed),
                babe_authority_from_seed(&seed),
                grandpa_authority_from_seed(&seed),
            )
        })
    }

    fn relaunch_inputs(council: [AccountId; 3]) -> RelaunchInputs {
        RelaunchInputs {
            council: Some(council),
            operators: Some(fresh_relaunch_operators()),
            faucet_authority: Some(relaunch_faucet_authority()),
            ising_spec_builder: Some(relaunch_spec_builder()),
            launch_at: Some(FIXTURE_LAUNCH_AT),
        }
    }

    fn hex_of(bytes: &[u8]) -> String {
        format!("0x{}", hex::encode(bytes))
    }

    /// `relaunch-inputs.toml` text for `inputs`, every value filled, with each operator's
    /// `tx_account_ss58` in this chain's format.
    fn relaunch_inputs_text(inputs: &RelaunchInputs) -> String {
        use sp_core::crypto::Ss58Codec;
        let council = inputs
            .council
            .as_ref()
            .unwrap()
            .iter()
            .map(|seat| format!("\"{}\"", hex_of(seat.as_ref())))
            .collect::<Vec<_>>()
            .join(", ");
        let council_ss58 = inputs
            .council
            .as_ref()
            .unwrap()
            .iter()
            .map(|seat| format!("\"{}\"", seat.to_ss58check()))
            .collect::<Vec<_>>()
            .join(", ");
        let faucet = inputs.faucet_authority.as_ref().unwrap();
        let builder = inputs.ising_spec_builder.as_ref().unwrap();
        let mut text = format!(
            "launch_at = {}\ncouncil = [{council}]\ncouncil_ss58 = [{council_ss58}]\nfaucet_authority = \"{}\"\nfaucet_authority_ss58 = \"{}\"\nising_spec_builder = \"{}\"\nising_spec_builder_ss58 = \"{}\"\n",
            inputs.launch_at.unwrap(),
            hex_of(faucet.as_ref()),
            faucet.to_ss58check(),
            hex_of(builder.as_ref()),
            builder.to_ss58check(),
        );
        for (index, (stash, babe, grandpa)) in inputs.operators.as_ref().unwrap().iter().enumerate()
        {
            text += &format!(
                "\n[[operator]]\noperator = {}\nhostname = \"bootnode-{}.aglais.quip.network\"\ntx_account_ss58 = \"{}\"\ntx_account_hex = \"{}\"\nbabe_pub = \"{}\"\ngrandpa_pub = \"{}\"\n",
                index + 1,
                index + 1,
                stash.to_ss58check(),
                hex_of(stash.as_ref()),
                hex_of(babe.as_ref()),
                hex_of(grandpa.as_ref()),
            );
        }
        text
    }

    /// A fixture-filled `relaunch-inputs.toml` reads back as the fixture's typed inputs and exports
    /// the same genesis.
    #[test]
    fn a_filled_relaunch_inputs_file_exports() {
        let fixture = relaunch_inputs(fixture_council());
        let text = relaunch_inputs_text(&fixture);
        let parsed = super::relaunch_inputs_from(&text).expect("the filled file reads");
        assert_eq!(parsed.council, fixture.council);
        assert_eq!(parsed.operators, fixture.operators);
        assert_eq!(parsed.faucet_authority, fixture.faucet_authority);
        assert_eq!(parsed.ising_spec_builder, fixture.ising_spec_builder);
        assert_eq!(parsed.launch_at, fixture.launch_at);
        assert_eq!(
            testnet_relaunch_genesis(parsed).expect("the filled file exports"),
            testnet_relaunch_genesis(fixture).unwrap()
        );
    }

    /// The shipped file reads, every value unset, and the preset refuses export naming what's
    /// missing first, the launch instant.
    #[test]
    fn the_shipped_relaunch_inputs_block_export() {
        let shipped = super::relaunch_inputs().expect("the shipped file reads");
        assert!(shipped.council.is_none());
        assert!(shipped.operators.is_none());
        assert!(shipped.faucet_authority.is_none());
        assert!(shipped.ising_spec_builder.is_none());
        assert!(shipped.launch_at.is_none());
        let reason = quip_testnet_relaunch_config_genesis().unwrap_err();
        assert!(
            reason.contains("relaunch-inputs.toml `launch_at`"),
            "{reason}"
        );
    }

    /// Each malformed value in an otherwise filled file is refused with its own error.
    #[test]
    fn malformed_relaunch_inputs_are_refused() {
        use sp_core::crypto::{Ss58AddressFormat, Ss58Codec};
        let fixture = relaunch_inputs(fixture_council());
        let text = relaunch_inputs_text(&fixture);
        let operators = fixture.operators.clone().unwrap();
        let [(stash1, babe1, _), (stash2, _, _), ..] = &operators;
        let council: Vec<String> = fixture_council()
            .iter()
            .map(|seat| hex_of(seat.as_ref()))
            .collect();
        let replace_once = |from: &str, to: &str| {
            assert_eq!(text.matches(from).count(), 1, "{from}");
            text.replacen(from, to, 1)
        };
        let short_babe = hex_of(&AsRef::<[u8]>::as_ref(babe1)[..100]);
        let cases: Vec<(String, String)> = vec![
            (
                replace_once(&format!("\"{}\", ", council[0]), ""),
                "lists 2 accounts, not three".into(),
            ),
            (
                replace_once(&council[1], "0xzz"),
                "council[1] must be 0x and exactly 64 hex digits".into(),
            ),
            (
                replace_once(&council[2], "0x1234"),
                "council[2] must be 0x and exactly 64 hex digits".into(),
            ),
            (
                replace_once(&hex_of(babe1.as_ref()), &short_babe),
                "operator 1 `babe_pub` must be 0x and exactly".into(),
            ),
            // Exact hex: 63 digits (a leading zero dropped) and trailing whitespace are refused,
            // though the decoder alone would accept both.
            (
                replace_once(&council[0], &format!("0x{}", &council[0][3..])),
                "council[0] must be 0x and exactly 64 hex digits".into(),
            ),
            (
                replace_once(&format!("\"{}\"", council[0]), &format!("\"{} \"", council[0])),
                "council[0] must be 0x and exactly 64 hex digits".into(),
            ),
            // A stash that is not its row's BABE key account: two rows' BABE keys swapped.
            (
                {
                    let (_, babe2, _) = &operators[1];
                    let (a, b) = (hex_of(babe1.as_ref()), hex_of(babe2.as_ref()));
                    replace_once(&a, "SWAP").replacen(&b, &a, 1).replacen("SWAP", &b, 1)
                },
                "operator 1 `tx_account_hex` is not the account of its `babe_pub`".into(),
            ),
            // The same operator twice: same stash (and companion), the BABE check passes.
            (
                {
                    let (_, babe2, grandpa2) = &operators[1];
                    let (_, _, grandpa1) = &operators[0];
                    let mut t = replace_once(&stash2.to_ss58check(), &stash1.to_ss58check());
                    t = t.replacen(&hex_of(stash2.as_ref()), &hex_of(stash1.as_ref()), 1);
                    t = t.replacen(&hex_of(babe2.as_ref()), &hex_of(babe1.as_ref()), 1);
                    t.replacen(&hex_of(grandpa2.as_ref()), &hex_of(grandpa1.as_ref()), 1)
                },
                "operators 1 and 2 have the same stash".into(),
            ),
            (
                replace_once(
                    &format!("babe_pub = \"{}\"", hex_of(babe1.as_ref())),
                    "babe_pub = \"\"",
                ),
                "operator 1 `babe_pub` is empty".into(),
            ),
            (
                replace_once(&stash1.to_ss58check(), &stash2.to_ss58check()),
                "operator 1 `tx_account_ss58` encodes a different account".into(),
            ),
            (
                replace_once(
                    &stash1.to_ss58check(),
                    &stash1.to_ss58check_with_version(Ss58AddressFormat::custom(0)),
                ),
                "uses SS58 prefix 0, not this chain's 42".into(),
            ),
            (
                replace_once(&stash1.to_ss58check(), &{
                    let mut address = stash1.to_ss58check().into_bytes();
                    let last = address.len() - 1;
                    address[last] = if address[last] == b'2' { b'3' } else { b'2' };
                    String::from_utf8(address).unwrap()
                }),
                "operator 1 `tx_account_ss58`".into(),
            ),
            (
                replace_once("operator = 1\n", "operator = 2\n"),
                "[[operator]] table 1 says operator = 2".into(),
            ),
            (
                text[..text.rfind("\n[[operator]]").unwrap() + 1].to_string(),
                "lists 5 [[operator]] tables, not six".into(),
            ),
            (
                format!("nickname = \"x\"\n{text}"),
                "unknown key `nickname`".into(),
            ),
            // N1: every account comes with its SS58 address, which must match.
            (
                replace_once(&format!(", \"{}\"]", fixture_council()[2].to_ss58check()), "]"),
                "`council_ss58` lists 2 addresses, not the 3 of `council`".into(),
            ),
            (
                replace_once(
                    &fixture_council()[1].to_ss58check(),
                    &fixture_council()[0].to_ss58check(),
                ),
                "council_ss58[1] encodes a different account than its hex value".into(),
            ),
            (
                replace_once(
                    &format!(
                        "faucet_authority_ss58 = \"{}\"",
                        fixture.faucet_authority.as_ref().unwrap().to_ss58check()
                    ),
                    "faucet_authority_ss58 = \"\"",
                ),
                "`faucet_authority_ss58` is empty".into(),
            ),
            (
                replace_once(
                    &format!(
                        "ising_spec_builder = \"{}\"",
                        hex_of(fixture.ising_spec_builder.as_ref().unwrap().as_ref())
                    ),
                    "ising_spec_builder = \"\"",
                ),
                "`ising_spec_builder_ss58` is set but relaunch-inputs.toml `ising_spec_builder` is empty".into(),
            ),
            (
                replace_once("operator = 1\n", ""),
                "operator 1 `operator` is missing".into(),
            ),
            (
                replace_once(
                    &format!("tx_account_ss58 = \"{}\"", stash1.to_ss58check()),
                    "tx_account_ss58 = \"\"",
                ),
                "operator 1 `tx_account_ss58` is empty".into(),
            ),
            // N3: hex values start with 0x.
            (
                replace_once(&council[0], &council[0][2..]),
                "council[0] must start with 0x".into(),
            ),
            (
                replace_once(&hex_of(babe1.as_ref()), &hex_of(babe1.as_ref())[2..]),
                "operator 1 `babe_pub` must start with 0x".into(),
            ),
        ];
        for (case, expected) in cases {
            let error = super::relaunch_inputs_from(&case)
                .err()
                .unwrap_or_else(|| panic!("accepted; expected {expected}"));
            assert!(error.contains(&expected), "expected {expected}: {error}");
            assert!(
                error.starts_with("testnet relaunch genesis blocked: "),
                "{error}"
            );
        }
        // A zero launch instant reads, and the export refuses it.
        let zero = super::relaunch_inputs_from(&replace_once(
            &format!("launch_at = {FIXTURE_LAUNCH_AT}"),
            "launch_at = 0",
        ))
        .unwrap();
        assert!(testnet_relaunch_genesis(zero)
            .unwrap_err()
            .contains("nonzero Unix second"));
    }

    /// The release guards run on values read from the file: repeated council seats, a council seat
    /// that is an operator's stash, an operator key from the live testnet, and a faucet authority
    /// that is a BABE key's account.
    #[test]
    fn relaunch_inputs_file_runs_the_release_guards() {
        let fixture = relaunch_inputs(fixture_council());
        let operators = fixture.operators.clone().unwrap();
        let live = quip_testnet_authorities()[0].clone();
        let mut repeated = fixture.clone();
        repeated.council = Some([
            fixture_council()[0].clone(),
            fixture_council()[0].clone(),
            fixture_council()[2].clone(),
        ]);
        let mut overlapping = fixture.clone();
        overlapping.council = Some([
            operators[0].0.clone(),
            fixture_council()[1].clone(),
            fixture_council()[2].clone(),
        ]);
        let mut stale = fixture.clone();
        let mut with_live = operators.clone();
        with_live[0] = live;
        stale.operators = Some(with_live);
        let mut derived = fixture.clone();
        derived.faucet_authority = Some(operators[0].0.clone());
        // Each case names the guard that must fire (N4).
        for (case, inputs, guard) in [
            (
                "repeated council seat",
                repeated,
                "three distinct council seats are required",
            ),
            (
                "council seat is an operator",
                overlapping,
                "council member is also a validator operator",
            ),
            (
                "live testnet operator",
                stale,
                "Validator 1 stash is reused from",
            ),
            (
                "BABE-derived faucet authority",
                derived,
                "faucet authority is the account of genesis BABE key",
            ),
        ] {
            let read = super::relaunch_inputs_from(&relaunch_inputs_text(&inputs))
                .unwrap_or_else(|e| panic!("{case}: {e}"));
            let error = testnet_relaunch_genesis(read).expect_err(case);
            assert!(
                error.starts_with("testnet relaunch genesis blocked: "),
                "{case}: {error}"
            );
            assert!(
                error.contains(guard),
                "{case}: expected {guard:?}, got {error}"
            );
        }
    }

    fn fixture_council() -> [AccountId; 3] {
        [
            AccountId::new([50; 32]),
            AccountId::new([51; 32]),
            AccountId::new([52; 32]),
        ]
    }

    fn session_key_fixture(seed: &str) -> (AccountId, BabeId, GrandpaId) {
        (
            tx_account_from_seed(seed),
            babe_authority_from_seed(seed),
            grandpa_authority_from_seed(seed),
        )
    }

    /// The live testnet's committed keys, and the dev keyring, pass the scheme check.
    #[test]
    fn committed_and_dev_session_keys_decode_for_their_schemes() {
        assert_eq!(validate_session_keys(&quip_testnet_authorities()), Ok(()));
        assert_eq!(
            validate_session_keys(&[session_key_fixture("//Alice"), session_key_fixture("//Bob")]),
            Ok(())
        );
    }

    /// A malformed FN-DSA half or a classical half that is not a curve point is refused, for
    /// each key (decision 9 item 1). The degenerate-classical-half case is #11's test.
    #[test]
    fn session_keys_that_do_not_decode_are_refused() {
        let corrupt = |bytes: &[u8], at: core::ops::Range<usize>, value: u8| {
            let mut bytes = bytes.to_vec();
            bytes[at].fill(value);
            bytes
        };
        let valid = session_key_fixture("//Hacken9Valid");
        // Byte 32 is the FN-DSA-512 verifying key's header (logn); 0 is not a valid header.
        let bad_pq_babe = corrupt(valid.1.as_slice(), 32..33, 0x00);
        let bad_point_babe = corrupt(valid.1.as_slice(), 0..32, 0xff);
        let bad_pq_grandpa = corrupt(valid.2.as_slice(), 32..33, 0x00);
        // Not 0xff x 32 for ed25519: that `y >= p` is non-canonical but reduces to a curve point
        // (ZIP-215 accepts it; the canonical rule is #11). Use a small `y` that is off the curve.
        let bad_point_grandpa = (2u8..=255)
            .map(|y| {
                let mut bytes = valid.2.to_raw_vec();
                bytes[..32].fill(0);
                bytes[0] = y;
                bytes
            })
            .find(|bytes| {
                let key = GrandpaId::from_slice(bytes).unwrap();
                AsRef::<HybridGrandpaPublic>::as_ref(&key)
                    .to_suite_public()
                    .is_err()
            })
            .expect("some small y is off the curve");
        for (babe, grandpa, kind) in [
            (bad_pq_babe, valid.2.to_raw_vec(), "BABE key"),
            (bad_point_babe, valid.2.to_raw_vec(), "BABE key"),
            (valid.1.to_raw_vec(), bad_pq_grandpa, "GRANDPA key"),
            (valid.1.to_raw_vec(), bad_point_grandpa, "GRANDPA key"),
        ] {
            let authority = (
                valid.0.clone(),
                BabeId::from_slice(&babe).unwrap(),
                GrandpaId::from_slice(&grandpa).unwrap(),
            );
            let expected =
                format!("genesis blocked: Validator 1 {kind} does not decode for its scheme or has a degenerate classical half");
            assert_eq!(
                validate_session_keys(&[authority]).err().as_deref(),
                Some(expected.as_str())
            );
        }
    }

    /// A BABE key in a GRANDPA slot (its own, or another validator's) is refused even when
    /// it decodes as an H2 key, which only the equality check catches (decision 9 item 1).
    #[test]
    fn a_babe_key_in_a_grandpa_slot_is_refused() {
        // Find a seed whose BABE key also decodes as H2, so the decode check passes and the
        // refusal must come from the equality check.
        let swapped = (0..256)
            .map(|i| session_key_fixture(&format!("//Hacken9Swap{i}")))
            .find(|(_, babe, _)| {
                let as_grandpa = GrandpaId::from_slice(babe.as_slice()).unwrap();
                AsRef::<HybridGrandpaPublic>::as_ref(&as_grandpa)
                    .to_suite_public()
                    .is_ok()
            })
            .expect("some BABE key decodes as an H2 key");
        let second = session_key_fixture("//Hacken9Second");
        let own = GrandpaId::from_slice(swapped.1.as_slice()).unwrap();
        let mut other_babe = second.clone();
        other_babe.1 = swapped.1.clone();
        // Own BABE key in its own GRANDPA slot.
        let authorities = [
            (swapped.0.clone(), swapped.1.clone(), own.clone()),
            second.clone(),
        ];
        assert_eq!(
            validate_session_keys(&authorities).err().as_deref(),
            Some("genesis blocked: Validator 1 GRANDPA key is also a BABE key")
        );
        // Validator 2's BABE key used as validator 1's GRANDPA key.
        let first = session_key_fixture("//Hacken9First");
        let authorities = [(first.0.clone(), first.1.clone(), own), other_babe];
        assert_eq!(
            validate_session_keys(&authorities).err().as_deref(),
            Some("genesis blocked: Validator 1 GRANDPA key is also a BABE key")
        );
    }

    /// Raw-spec test (decision 9 item 3): build the genesis storage from the preset, read the
    /// BABE and GRANDPA authorities back, and check they equal the preset's keys and pass the
    /// scheme check. Run for the relaunch fixture (fresh keys) and the dev preset.
    #[test]
    fn built_genesis_authorities_equal_the_preset_keys_and_decode() {
        let cases: [(Value, Vec<(AccountId, BabeId, GrandpaId)>); 2] = [
            (
                testnet_relaunch_genesis(relaunch_inputs(fixture_council())).unwrap(),
                fresh_relaunch_operators().to_vec(),
            ),
            (
                development_config_genesis(),
                vec![(
                    tx_account_from_seed(&Sr25519Keyring::Alice.to_seed()),
                    babe_authority_from_seed(&Sr25519Keyring::Alice.to_seed()),
                    grandpa_authority_from_seed(&Ed25519Keyring::Alice.to_seed()),
                )],
            ),
        ];
        for (patch, preset) in cases {
            let mut full = serde_json::to_value(crate::RuntimeGenesisConfig::default()).unwrap();
            merge_json(&mut full, patch);
            sp_io::TestExternalities::new_empty().execute_with(|| {
                build_state(&serde_json::to_vec(&full).unwrap()).unwrap();
                let babe: Vec<BabeId> = pallet_babe::Authorities::<crate::Runtime>::get()
                    .into_iter()
                    .map(|(key, _)| key)
                    .collect();
                let grandpa: Vec<GrandpaId> =
                    pallet_grandpa::Pallet::<crate::Runtime>::grandpa_authorities()
                        .into_iter()
                        .map(|(key, _)| key)
                        .collect();
                let expected_babe: Vec<BabeId> = preset.iter().map(|(_, b, _)| b.clone()).collect();
                let expected_grandpa: Vec<GrandpaId> =
                    preset.iter().map(|(_, _, g)| g.clone()).collect();
                assert_eq!(babe, expected_babe);
                assert_eq!(grandpa, expected_grandpa);
                let rebuilt: Vec<_> = preset
                    .iter()
                    .zip(babe.into_iter().zip(grandpa))
                    .map(|((stash, _, _), (b, g))| (stash.clone(), b, g))
                    .collect();
                assert_eq!(validate_session_keys(&rebuilt), Ok(()));
            });
        }
    }

    /// The relaunch operators are a release input that blocks export (decision 6 item 1).
    #[test]
    fn relaunch_operators_block_export_until_set() {
        assert!(super::relaunch_inputs().unwrap().operators.is_none());
        let mut inputs = relaunch_inputs(fixture_council());
        inputs.operators = None;
        assert!(testnet_relaunch_genesis(inputs)
            .unwrap_err()
            .contains("relaunch-inputs.toml [[operator]] tables"));
    }

    /// The relaunch runs the fresh-network guard (decision 6 items 2 and 4, inverted pin): a
    /// stash, BABE key or GRANDPA key of the live testnet, the dev keyring or the bare
    /// development phrase is refused in an operator slot; fresh keys pass (other tests).
    #[test]
    fn relaunch_rejects_live_testnet_and_dev_keys() {
        let live = quip_testnet_authorities()[0].clone();
        let alice = (
            tx_account_from_seed("//Alice"),
            babe_authority_from_seed("//Alice"),
            grandpa_authority_from_seed("//Alice"),
        );
        let bare = sp_core::crypto::DEV_PHRASE;
        let bare = (
            tx_account_from_seed(bare),
            babe_authority_from_seed(bare),
            grandpa_authority_from_seed(bare),
        );
        for (source, keys) in [
            ("testnet operator", live),
            ("standard dev keyring", alice),
            ("bare development phrase", bare),
        ] {
            for (component, kind) in [(0, "stash"), (1, "BABE key"), (2, "GRANDPA key")] {
                let mut operators = fresh_relaunch_operators();
                match component {
                    0 => operators[0].0 = keys.0.clone(),
                    1 => operators[0].1 = keys.1.clone(),
                    _ => operators[0].2 = keys.2.clone(),
                }
                let mut inputs = relaunch_inputs(fixture_council());
                inputs.operators = Some(operators);
                let expected = format!(
                    "testnet relaunch genesis blocked: Validator 1 {kind} is reused from {source}"
                );
                assert_eq!(
                    testnet_relaunch_genesis(inputs).err().as_deref(),
                    Some(expected.as_str())
                );
            }
        }
    }

    /// Append-only history: once the relaunch operators are filled in, mainnet refuses them.
    #[test]
    fn mainnet_forbids_the_relaunch_operators_once_set() {
        let relaunch = fresh_relaunch_operators();
        let forbidden = ForbiddenKeys::build(Some(&relaunch[..]));
        let expected =
            "mainnet genesis blocked: Validator 1 BABE key is reused from relaunch operator";
        let candidate = [(
            tx_account_from_seed("//Hacken6FreshStash"),
            relaunch[0].1.clone(),
            grandpa_authority_from_seed("//Hacken6Fresh"),
        )];
        assert_eq!(
            check_network_keys("mainnet", &forbidden, &candidate, &[])
                .err()
                .as_deref(),
            Some(expected)
        );
        assert_eq!(
            check_network_keys("mainnet", &ForbiddenKeys::build(None), &candidate, &[]),
            Ok(())
        );
    }

    /// The faucet authority and the Ising spec builder are release inputs that block export
    /// (decision 1 item 2), like the council.
    #[test]
    fn relaunch_faucet_authority_and_spec_builder_block_export_until_set() {
        let shipped = super::relaunch_inputs().unwrap();
        assert_eq!(shipped.faucet_authority, None);
        assert_eq!(shipped.ising_spec_builder, None);
        let mut inputs = relaunch_inputs(fixture_council());
        inputs.faucet_authority = None;
        assert!(testnet_relaunch_genesis(inputs)
            .unwrap_err()
            .contains("relaunch-inputs.toml `faucet_authority`"));
        let mut inputs = relaunch_inputs(fixture_council());
        inputs.ising_spec_builder = None;
        assert!(testnet_relaunch_genesis(inputs)
            .unwrap_err()
            .contains("relaunch-inputs.toml `ising_spec_builder`"));
    }

    /// The relaunch refuses a faucet authority or spec builder that is the account of a
    /// genesis BABE key (decision 1 item 1); operator 1's account is one.
    #[test]
    fn relaunch_rejects_babe_derived_faucet_authority_and_spec_builder() {
        let operator = fresh_relaunch_operators()[0].0.clone();
        for role in ["faucet authority", "Ising spec builder"] {
            let mut inputs = relaunch_inputs(fixture_council());
            match role {
                "faucet authority" => inputs.faucet_authority = Some(operator.clone()),
                _ => inputs.ising_spec_builder = Some(operator.clone()),
            }
            let expected = format!(
                "testnet relaunch genesis blocked: {role} is the account of genesis BABE key 1"
            );
            assert_eq!(
                testnet_relaunch_genesis(inputs).err().as_deref(),
                Some(expected.as_str())
            );
        }
    }

    /// The relaunch keeps the accepted testnet design: an operator's stash is its
    /// BABE-derived account, and that is not refused.
    #[test]
    fn relaunch_accepts_stashes_equal_to_babe_derived_accounts() {
        for (stash, babe, _) in fresh_relaunch_operators() {
            let public = HybridBabePublic::from_slice(babe.as_slice()).unwrap();
            assert_eq!(account_id_from_public(&public), stash);
        }
        assert!(testnet_relaunch_genesis(relaunch_inputs(fixture_council())).is_ok());
    }

    /// Mainnet refuses the account of a genesis BABE key as a validator stash, a council
    /// seat, the custody account or the Ising spec builder (decision 1 item 1). The fixture
    /// with separate accounts passes (other tests build it).
    #[test]
    fn mainnet_rejects_babe_derived_account_in_every_role() {
        for role in [
            "Validator 1 stash",
            "council seat 1",
            "custody account",
            "Ising spec builder",
        ] {
            let mut inputs = ready_mainnet_fixture();
            let babe = inputs.validators[0]
                .session_keys
                .as_ref()
                .unwrap()
                .0
                .clone();
            let derived =
                account_id_from_public(&HybridBabePublic::from_slice(babe.as_slice()).unwrap());
            match role {
                "Validator 1 stash" => inputs.validators[0].stash = derived,
                "council seat 1" => inputs.council[0] = derived,
                "custody account" => inputs.allocation.custody = derived,
                _ => inputs.spec_builder = derived,
            }
            let expected =
                format!("mainnet genesis blocked: {role} is the account of genesis BABE key 1");
            assert_eq!(
                mainnet_genesis(inputs).err().as_deref(),
                Some(expected.as_str())
            );
        }
    }

    #[test]
    fn launch_presets_require_an_explicit_representable_epoch() {
        assert_eq!(MAINNET_LAUNCH_AT, None);
        assert_eq!(super::relaunch_inputs().unwrap().launch_at, None);
        let fixture = ready_mainnet_fixture();
        let council = [
            AccountId::new([50; 32]),
            AccountId::new([51; 32]),
            AccountId::new([52; 32]),
        ];
        for launch_at in [None, Some(0), Some(u64::MAX)] {
            let mut input = fixture.clone();
            input.launch_at = launch_at;
            assert!(mainnet_genesis(input)
                .unwrap_err()
                .contains("MAINNET_LAUNCH_AT"));
            assert!(testnet_relaunch_genesis(RelaunchInputs {
                launch_at,
                ..relaunch_inputs(council.clone())
            })
            .unwrap_err()
            .contains("relaunch-inputs.toml `launch_at`"));
        }
    }

    /// W2c (W3-002): emission is anchored at genesis on the launchable
    /// presets once provisioned, through their builders (their exports refuse
    /// while unprovisioned), and on no other preset.
    #[test]
    fn only_the_launchable_presets_anchor_emission_at_genesis() {
        let council = [
            AccountId::new([50; 32]),
            AccountId::new([51; 32]),
            AccountId::new([52; 32]),
        ];
        let mainnet = mainnet_genesis(ready_mainnet_fixture()).unwrap();
        let relaunch = testnet_relaunch_genesis(relaunch_inputs(council)).unwrap();
        for patch in [&mainnet, &relaunch] {
            assert_eq!(patch["emissionController"]["startAt"], FIXTURE_LAUNCH_AT);
        }
        assert!(quip_mainnet_config_genesis().is_err());
        assert!(quip_testnet_relaunch_config_genesis().is_err());
        for patch in [
            development_config_genesis(),
            local_config_genesis(),
            local_three_validator_config_genesis(),
            rehearsal_config_genesis(),
            quip_testnet_config_genesis(),
        ] {
            assert!(patch["emissionController"]["startAt"].is_null());
        }
    }

    #[test]
    fn relaunch_fixture_builds_disjoint_council_with_fresh_operators() {
        // Fixture-only account IDs, not a claim of provisioned council keys.
        let council = [
            AccountId::new([50; 32]),
            AccountId::new([51; 32]),
            AccountId::new([52; 32]),
        ];
        let patch = testnet_relaunch_genesis(relaunch_inputs(council.clone())).unwrap();
        let legacy = quip_testnet_config_genesis();
        let expected_operators: Vec<AccountId> = fresh_relaunch_operators()
            .into_iter()
            .map(|(stash, _, _)| stash)
            .collect();
        assert_eq!(
            patch["validatorAdmission"]["approved"],
            serde_json::to_value(&expected_operators).unwrap()
        );
        // Inverted (decision 6 item 4): the relaunch no longer reuses the live keys.
        assert_ne!(patch["session"], legacy["session"]);
        assert_ne!(patch["staking"], legacy["staking"]);
        assert_eq!(
            patch["foundationMembership"]["members"],
            serde_json::to_value(&council).unwrap()
        );
        let funding = funding_from_patch(&patch);
        assert_eq!(funding.balances.len(), 9);
        assert_eq!(
            funding
                .balances
                .iter()
                .map(|(a, _)| a)
                .collect::<BTreeSet<_>>(),
            expected_operators.iter().chain(&council).collect()
        );
        assert!(funding
            .balances
            .iter()
            .all(|(_, amount)| *amount == 50_000_000 * crate::UNIT));
        assert_eq!(
            funding.faucet.state,
            pallet_faucet_ops::FaucetState::Enabled
        );
        assert_eq!(funding.faucet.authority, Some(relaunch_faucet_authority()));
        assert_eq!(funding.faucet_budget, 150_000_000 * crate::UNIT);
        // Launch supply: nine endowments plus all the faucet can mint (QUI-2873, G3 and G4).
        assert_eq!(
            funding
                .balances
                .iter()
                .map(|(_, amount)| amount)
                .sum::<u128>()
                + funding.faucet_budget,
            600_000_000 * crate::UNIT
        );
        assert_eq!(
            patch["quantumComputeMempool"]["defaultIsingSpecBuilder"],
            serde_json::to_value(relaunch_spec_builder()).unwrap()
        );
        assert_launch_storage(patch, 20_033, 6, 3);
    }

    #[test]
    fn relaunch_rejects_duplicate_operator_and_placeholder_council_seats() {
        let council = [
            AccountId::new([50; 32]),
            AccountId::new([51; 32]),
            AccountId::new([52; 32]),
        ];
        let mut duplicate = council.clone();
        duplicate[1] = duplicate[0].clone();
        assert!(testnet_relaunch_genesis(relaunch_inputs(duplicate))
            .unwrap_err()
            .contains("distinct council seats"));
        for (operator, _, _) in fresh_relaunch_operators() {
            let mut overlapping = council.clone();
            overlapping[0] = operator;
            assert!(testnet_relaunch_genesis(relaunch_inputs(overlapping))
                .unwrap_err()
                .contains("also a validator operator"));
        }
        for sentinel in reserved_mainnet_accounts() {
            let mut unresolved = council.clone();
            unresolved[0] = sentinel;
            assert!(testnet_relaunch_genesis(relaunch_inputs(unresolved))
                .unwrap_err()
                .contains("reserved placeholder council account"));
        }
    }
}
