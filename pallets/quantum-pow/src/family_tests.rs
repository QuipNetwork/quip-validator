//! Family topologies: registration, activation, and proof verification.
//!
//! The fixtures are the canonical solver-core vectors vendored under
//! `crates/quantum-validation/tests/fixtures/solver-core`. The tests register
//! the z12 Zephyr topology under the `quip/ice-glass` revision 1 descriptor
//! of the `ice-glass-zephyr-z12` case.

use super::mock::*;
use super::tests::{proof_for, registered_topology};
use crate::{
    difficulty::EnergyBand,
    topology,
    types::{DifficultyConfig, FamilyDescriptor},
    weights::{family_proof_weight, FamilyWeightClass, WeightInfo},
    AllowedValueSetOf, BlockBestProof, DefaultTopology, Difficulties, LastProofBlockHash,
    MineableTopologies, PackedSpinBytesOf, QBlocks, RegisteredTopologies, TopologyEnergyBand,
};
use frame_support::{assert_noop, assert_ok, traits::Hooks, BoundedVec};
use ising_generators::blob;
use quantum_validation::{
    derive_nonce,
    families::{
        instance_energy, AdvertisedLimits, FamilyChallenge, Instance, CONTRACTS, MAX_PARAMS_LEN,
    },
    packed::pack_solution,
    AllowedValueSpec, MilliValue, MILLI_SCALE,
};
use serde_json::Value;
use sp_core::H256;

const FIXTURES: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../crates/quantum-validation/tests/fixtures/solver-core"
);
const SCALE: MilliValue = MILLI_SCALE as MilliValue;
const MINER: u64 = 1;

fn bounded<T, S: frame_support::traits::Get<u32>>(items: Vec<T>) -> BoundedVec<T, S> {
    items.try_into().ok().expect("fits the mock bounds")
}

fn set(values: &[MilliValue]) -> AllowedValueSpec<AllowedValueSetOf<Test>> {
    AllowedValueSpec::Set(bounded::<_, MaxAllowedValues>(values.to_vec()))
}

fn binary_spins() -> AllowedValueSpec<AllowedValueSetOf<Test>> {
    set(&[-SCALE, SCALE])
}

/// The z12 Zephyr topology in its vendored registration order.
fn z12() -> (BoundedVec<u32, MaxNodes>, BoundedVec<(u32, u32), MaxEdges>) {
    let bytes = std::fs::read(format!("{FIXTURES}/topologies/z12-zephyr.bin.gz"))
        .expect("the z12 fixture is vendored");
    let topo = blob::decode(&bytes)
        .and_then(|body| body.topology())
        .expect("the z12 fixture decodes");
    (bounded(topo.nodes), bounded(topo.edges))
}

/// The `quip/ice-glass` revision 1 descriptor of the z12 case.
fn ice_glass() -> FamilyDescriptor {
    let doc: Value = serde_json::from_str(
        &std::fs::read_to_string(format!("{FIXTURES}/families/ice_structure.json"))
            .expect("the ice-structure vectors are vendored"),
    )
    .expect("valid JSON");
    let case = doc["cases"]
        .as_array()
        .expect("cases")
        .iter()
        .find(|case| case["name"] == "ice-glass-zephyr-z12")
        .expect("the z12 case exists");
    let params = sp_core::bytes::from_hex(case["params_hex"].as_str().expect("params_hex"))
        .expect("params_hex is hex");
    FamilyDescriptor {
        family_id: bounded(
            case["family_id"]
                .as_str()
                .expect("family_id")
                .as_bytes()
                .to_vec(),
        ),
        revision: u32::try_from(case["revision"].as_u64().expect("revision")).expect("u32"),
        params: bounded(params),
    }
}

fn register(descriptor: Option<FamilyDescriptor>) -> frame_support::dispatch::DispatchResult {
    let (nodes, edges) = z12();
    QuantumPow::register_topology(
        RuntimeOrigin::root(),
        nodes,
        edges,
        set(&[0]),
        set(&[-SCALE, SCALE]),
        binary_spins(),
        descriptor,
    )
}

fn registered_hash() -> H256 {
    let mut hashes: Vec<H256> = RegisteredTopologies::<Test>::iter_keys().collect();
    assert_eq!(hashes.len(), 1, "exactly one topology is registered");
    hashes.pop().expect("one hash")
}

fn band() -> EnergyBand {
    EnergyBand {
        hard_milli: -40_000,
        easy_milli: -1_000,
    }
}

fn easy() -> DifficultyConfig {
    DifficultyConfig {
        min_solutions: 1,
        max_energy_milli: i64::MAX,
        min_diversity_milli: 0,
    }
}

/// The root steps that make a registered family topology mineable: band,
/// threshold, whitelist.
fn activate_family(hash: H256) {
    assert_ok!(QuantumPow::set_topology_energy_band(
        RuntimeOrigin::root(),
        hash,
        band()
    ));
    assert_ok!(QuantumPow::set_difficulty(
        RuntimeOrigin::root(),
        hash,
        easy()
    ));
    assert_ok!(QuantumPow::add_mineable_topology(
        RuntimeOrigin::root(),
        hash
    ));
}

/// Register the z12 ice-glass topology, give it a band and an easy
/// threshold, whitelist it, and register the miner.
fn mineable_family_topology() -> H256 {
    assert_ok!(register(Some(ice_glass())));
    let hash = registered_hash();
    activate_family(hash);
    assert_ok!(QuantumPow::register_miner(RuntimeOrigin::signed(MINER)));
    hash
}

/// The first salt whose nonce gives an instance, with the instance the
/// verifier will rebuild for it.
fn salt_and_instance() -> ([u8; 32], Instance) {
    let (nodes, edges) = z12();
    let descriptor = ice_glass();
    let limits = AdvertisedLimits {
        max_nodes: u64::from(MaxNodes::get()),
        max_edges: u64::from(MaxEdges::get()),
        max_degree: 0,
    };
    let challenge = FamilyChallenge::admit(
        CONTRACTS,
        &descriptor.family_id,
        descriptor.revision,
        &descriptor.params,
        &nodes,
        &edges,
        &limits,
    )
    .expect("the fixture descriptor admits on z12");
    let last_proof_block_hash = LastProofBlockHash::<Test>::get().0;
    let miner = crate::Pallet::<Test>::account_to_bytes(&MINER);
    for counter in 0u8..=255 {
        let mut salt = [0u8; 32];
        salt[0] = counter;
        let nonce = derive_nonce(&last_proof_block_hash, &miner, &salt);
        if let Ok(instance) = challenge.regenerate(nonce.to_big_endian()) {
            return (salt, instance);
        }
    }
    panic!("no salt in 256 gives an ice-glass instance")
}

fn pack(spins: &[i8]) -> PackedSpinBytesOf<Test> {
    let milli: Vec<MilliValue> = spins.iter().map(|&s| MilliValue::from(s) * SCALE).collect();
    bounded(pack_solution(&milli, &binary_spins().as_slice()).expect("binary pack"))
}

fn proof(hash: H256, salt: [u8; 32], witnesses: &[&[i8]]) -> crate::QuantumProofOf<Test> {
    let last_proof_block_hash = LastProofBlockHash::<Test>::get().0;
    let miner = crate::Pallet::<Test>::account_to_bytes(&MINER);
    crate::types::QuantumProof {
        topology_hash: hash,
        nonce: derive_nonce(&last_proof_block_hash, &miner, &salt),
        salt,
        solutions: {
            let (nodes, edges) = z12();
            let descriptor = ice_glass();
            let challenge = FamilyChallenge::admit(
                CONTRACTS,
                &descriptor.family_id,
                descriptor.revision,
                &descriptor.params,
                &nodes,
                &edges,
                &AdvertisedLimits::default(),
            )
            .expect("admitted");
            let instance = challenge
                .regenerate(derive_nonce(&last_proof_block_hash, &miner, &salt).to_big_endian())
                .expect("generated");
            let codec = challenge.prepare_witness_codec(&instance).expect("codec");
            bounded(
                witnesses
                    .iter()
                    .map(|w| bounded(codec.encode(w).expect("compact")))
                    .collect(),
            )
        },
        device_access_time_us: 0,
    }
}

#[test]
fn family_topology_registers_under_its_own_hash() {
    new_test_ext().execute_with(|| {
        let (nodes, edges) = z12();
        let legacy_hash = topology::hash_topology(
            &nodes,
            &edges,
            &set(&[0]).as_slice(),
            &set(&[-SCALE, SCALE]).as_slice(),
            &binary_spins().as_slice(),
        );

        assert_ok!(register(Some(ice_glass())));
        let hash = registered_hash();
        assert_ne!(hash, legacy_hash, "the descriptor is part of the hash");
        let meta = RegisteredTopologies::<Test>::get(hash).expect("registered");
        assert_eq!(meta.family, Some(ice_glass()));
        assert_eq!(meta.nodes, nodes);

        // A family topology is never the auto-whitelisted default.
        assert_eq!(DefaultTopology::<Test>::get(), None);
        assert!(!MineableTopologies::<Test>::contains_key(hash));

        // The same graph registers again as a legacy topology, under the
        // legacy hash, without colliding.
        assert_ok!(register(None));
        assert!(RegisteredTopologies::<Test>::contains_key(legacy_hash));
        assert_eq!(DefaultTopology::<Test>::get(), Some(legacy_hash));

        // And the same descriptor cannot register twice.
        assert_noop!(
            register(Some(ice_glass())),
            crate::Error::<Test>::TopologyAlreadyRegistered
        );
    });
}

#[test]
fn family_registration_rejects_unknown_and_altered_descriptors() {
    new_test_ext().execute_with(|| {
        let mut unknown = ice_glass();
        unknown.family_id = bounded(b"quip/unknown".to_vec());
        assert_noop!(
            register(Some(unknown)),
            crate::Error::<Test>::FamilyRejected
        );

        let mut other_revision = ice_glass();
        other_revision.revision = 2;
        assert_noop!(
            register(Some(other_revision)),
            crate::Error::<Test>::FamilyRejected
        );

        let mut truncated = ice_glass();
        truncated.params = bounded(truncated.params[..truncated.params.len() - 1].to_vec());
        assert_noop!(
            register(Some(truncated)),
            crate::Error::<Test>::FamilyRejected
        );

        // The family is a ±1 model: a wider spin alphabet is refused.
        let (nodes, edges) = z12();
        assert_noop!(
            QuantumPow::register_topology(
                RuntimeOrigin::root(),
                nodes,
                edges,
                set(&[0]),
                set(&[-SCALE, SCALE]),
                set(&[-SCALE, 0, SCALE]),
                Some(ice_glass()),
            ),
            crate::Error::<Test>::FamilySpinSetRequired
        );

        // A graph the family cannot build on is refused at registration.
        assert_noop!(
            QuantumPow::register_topology(
                RuntimeOrigin::root(),
                bounded(vec![0, 1]),
                bounded(vec![(0, 1)]),
                set(&[0]),
                set(&[-SCALE, SCALE]),
                binary_spins(),
                Some(ice_glass()),
            ),
            crate::Error::<Test>::FamilyRejected
        );
        assert!(RegisteredTopologies::<Test>::iter_keys().next().is_none());
    });
}

#[test]
fn family_topology_needs_an_energy_band_before_it_can_mine() {
    new_test_ext().execute_with(|| {
        assert_ok!(register(Some(ice_glass())));
        let hash = registered_hash();

        assert_noop!(
            QuantumPow::add_mineable_topology(RuntimeOrigin::root(), hash),
            crate::Error::<Test>::EnergyBandMissing
        );
        assert_eq!(QuantumPow::energy_curve_for(hash), None);

        assert_noop!(
            QuantumPow::set_topology_energy_band(RuntimeOrigin::signed(MINER), hash, band()),
            sp_runtime::DispatchError::BadOrigin
        );
        assert_noop!(
            QuantumPow::set_topology_energy_band(
                RuntimeOrigin::root(),
                hash,
                EnergyBand {
                    hard_milli: -1_000,
                    easy_milli: -1_000,
                }
            ),
            crate::Error::<Test>::InvalidEnergyBand
        );
        assert_noop!(
            QuantumPow::set_topology_energy_band(RuntimeOrigin::root(), H256::zero(), band()),
            crate::Error::<Test>::TopologyNotRegistered
        );

        assert_ok!(QuantumPow::set_topology_energy_band(
            RuntimeOrigin::root(),
            hash,
            band()
        ));
        assert_eq!(TopologyEnergyBand::<Test>::get(hash), Some(band()));
        assert_eq!(QuantumPow::energy_curve_for(hash), band().curve());
        assert_ok!(QuantumPow::add_mineable_topology(
            RuntimeOrigin::root(),
            hash
        ));
        assert!(MineableTopologies::<Test>::contains_key(hash));

        // A legacy topology keeps its `expected_gse` curve; a band is refused.
        assert_ok!(register(None));
        let legacy = DefaultTopology::<Test>::get().expect("legacy default");
        assert_noop!(
            QuantumPow::set_topology_energy_band(RuntimeOrigin::root(), legacy, band()),
            crate::Error::<Test>::FamilyRejected
        );
    });
}

#[test]
fn family_proof_is_verified_against_the_regenerated_instance() {
    new_test_ext().execute_with(|| {
        let hash = mineable_family_topology();
        let (salt, instance) = salt_and_instance();
        let all_up = vec![1i8; instance.node_ids().len()];
        let energy = instance_energy(&instance, &all_up).expect("energy");

        let mut malformed = proof(hash, salt, &[&all_up]);
        malformed.solutions[0].pop();
        assert_noop!(
            QuantumPow::submit_proof(RuntimeOrigin::signed(MINER), malformed),
            crate::Error::<Test>::FamilyCodecInvalid
        );

        let mut legacy = proof(hash, salt, &[&all_up]);
        assert_ne!(legacy.solutions[0], pack(&all_up));
        legacy.solutions[0] = pack(&all_up);
        assert_noop!(
            QuantumPow::submit_proof(RuntimeOrigin::signed(MINER), legacy),
            crate::Error::<Test>::FamilyCodecInvalid
        );

        // The threshold is strict: the exact energy does not clear it.
        assert_ok!(QuantumPow::set_difficulty(
            RuntimeOrigin::root(),
            hash,
            DifficultyConfig {
                min_solutions: 1,
                max_energy_milli: energy,
                min_diversity_milli: 0,
            }
        ));
        assert_noop!(
            QuantumPow::submit_proof(RuntimeOrigin::signed(MINER), proof(hash, salt, &[&all_up])),
            crate::Error::<Test>::InsufficientEnergy
        );

        assert_ok!(QuantumPow::set_difficulty(
            RuntimeOrigin::root(),
            hash,
            DifficultyConfig {
                min_solutions: 1,
                max_energy_milli: energy + 1,
                min_diversity_milli: 0,
            }
        ));
        let submitted = proof(hash, salt, &[&all_up]);
        let archived_call = codec::Encode::encode(&crate::Call::<Test>::submit_proof {
            proof: submitted.clone(),
        });
        assert_ok!(QuantumPow::submit_proof(
            RuntimeOrigin::signed(MINER),
            submitted
        ));
        let record = BlockBestProof::<Test>::get().expect("best proof");
        assert_eq!(record.energy_milli, energy);
        assert_eq!(record.topology_hash, hash);

        // The win adjusts the family topology's difficulty on its band and
        // persists a qblock against the family hash.
        QuantumPow::on_finalize(1);
        let next = Difficulties::<Test>::get(hash).expect("adjusted");
        assert!(next.max_energy_milli <= energy + 1);
        assert!(next.max_energy_milli >= band().hard_milli);
        assert_eq!(QBlocks::<Test>::get(1).expect("qblock").topology_hash, hash);
        let winner = QuantumPow::qblock_with_nonce(1).expect("persisted nonce");
        let crate::Call::<Test>::submit_proof { proof: archived } =
            <crate::Call<Test> as codec::Decode>::decode(&mut &archived_call[..])
                .expect("archive call")
        else {
            panic!("submit_proof call")
        };
        assert_eq!(winner.solution.miner, MINER);
        assert_eq!(winner.solution.salt, archived.salt);
        assert_eq!(winner.solution.submitted_at, 1);
        assert_eq!(winner.nonce, archived.nonce);
        let meta = RegisteredTopologies::<Test>::get(winner.solution.topology_hash)
            .expect("stored topology");
        let descriptor = meta.family.as_ref().expect("family descriptor");
        let challenge = FamilyChallenge::admit(
            CONTRACTS,
            &descriptor.family_id,
            descriptor.revision,
            &descriptor.params,
            &meta.nodes,
            &meta.edges,
            &AdvertisedLimits::default(),
        )
        .expect("archived descriptor");
        let witnesses = challenge
            .decode_witnesses(
                winner.nonce.to_big_endian(),
                archived.solutions.iter().map(|b| b.as_slice()),
            )
            .expect("archive decode");
        assert_eq!(witnesses.spins, vec![all_up]);
        assert_eq!(
            witnesses.energies.iter().min(),
            Some(&winner.solution.energy_milli)
        );
    });
}

#[test]
fn family_proof_against_a_stale_or_unknown_hash_is_rejected() {
    new_test_ext().execute_with(|| {
        let hash = mineable_family_topology();
        let (salt, instance) = salt_and_instance();
        let all_up = vec![1i8; instance.node_ids().len()];

        // A hash nobody registered: the descriptor the miner assumed is
        // not the chain's.
        let mut other = [0u8; 32];
        other[..32].copy_from_slice(hash.as_bytes());
        other[0] ^= 1;
        assert_noop!(
            QuantumPow::submit_proof(
                RuntimeOrigin::signed(MINER),
                proof(H256::from(other), salt, &[&all_up])
            ),
            crate::Error::<Test>::TopologyNotRegistered
        );

        // The challenge rotated away from this topology: the hash still
        // exists but is no longer mineable.
        assert_ok!(QuantumPow::remove_mineable_topology(
            RuntimeOrigin::root(),
            hash
        ));
        assert_noop!(
            QuantumPow::submit_proof(RuntimeOrigin::signed(MINER), proof(hash, salt, &[&all_up])),
            crate::Error::<Test>::TopologyNotMineable
        );
    });
}

#[test]
fn family_snapshot_carries_the_descriptor() {
    new_test_ext().execute_with(|| {
        let hash = mineable_family_topology();
        let snapshot = QuantumPow::mining_snapshot(Some(hash)).expect("snapshot");
        assert_eq!(snapshot.family, Some(ice_glass()));
        assert_eq!(snapshot.topology_hash, hash);

        assert_ok!(register(None));
        let legacy = DefaultTopology::<Test>::get().expect("legacy default");
        assert_eq!(
            QuantumPow::mining_snapshot(Some(legacy))
                .expect("legacy snapshot")
                .family,
            None
        );
    });
}

/// The activation boundary: a legacy topology mines block 1, root switches
/// the single mineable slot to a family topology, the family mines block 2,
/// and block 1 replays unchanged.
#[test]
fn switching_the_mineable_topology_from_legacy_to_family_keeps_history() {
    new_test_ext().execute_with(|| {
        let (legacy_nodes, legacy_edges, legacy) = registered_topology();
        assert_ok!(QuantumPow::set_difficulty(
            RuntimeOrigin::root(),
            legacy,
            easy()
        ));
        assert_ok!(QuantumPow::register_miner(RuntimeOrigin::signed(MINER)));
        System::set_block_number(1);
        assert_ok!(QuantumPow::submit_proof(
            RuntimeOrigin::signed(MINER),
            proof_for(MINER, &legacy_nodes, &legacy_edges, legacy, &[0])
        ));
        QuantumPow::on_finalize(1);
        let legacy_block = QBlocks::<Test>::get(1).expect("block 1 is a legacy qblock");
        assert_eq!(legacy_block.topology_hash, legacy);
        let legacy_difficulty = Difficulties::<Test>::get(legacy).expect("adjusted on the win");

        // Block 2 opens a new round on block 1's hash.
        System::set_block_number(2);
        frame_system::Pallet::<Test>::set_parent_hash(H256::from([0x11; 32]));
        QuantumPow::on_initialize(2);

        // The whitelist holds the default plus one incoming topology, so the
        // switch is add, repoint the default, remove.
        assert_ok!(register(Some(ice_glass())));
        let family = RegisteredTopologies::<Test>::iter_keys()
            .find(|hash| *hash != legacy)
            .expect("the family topology is registered");
        activate_family(family);
        assert_ok!(QuantumPow::set_default_topology(
            RuntimeOrigin::root(),
            family
        ));
        assert_ok!(QuantumPow::remove_mineable_topology(
            RuntimeOrigin::root(),
            legacy
        ));

        // A legacy proof is refused before any topology work.
        assert_noop!(
            QuantumPow::submit_proof(
                RuntimeOrigin::signed(MINER),
                proof_for(MINER, &legacy_nodes, &legacy_edges, legacy, &[0])
            ),
            crate::Error::<Test>::TopologyNotMineable
        );

        // A family proof wins block 2.
        let (salt, instance) = salt_and_instance();
        let all_up = vec![1i8; instance.node_ids().len()];
        assert_ok!(QuantumPow::submit_proof(
            RuntimeOrigin::signed(MINER),
            proof(family, salt, &[&all_up])
        ));
        QuantumPow::on_finalize(2);
        assert_eq!(
            QBlocks::<Test>::get(2)
                .expect("block 2 is a family qblock")
                .topology_hash,
            family
        );

        // Block 1 replays as it was: same record, same derived nonce, and
        // the legacy difficulty entry did not move on the family win.
        let replay = QuantumPow::qblock_with_nonce(1).expect("block 1 replays");
        assert_eq!(replay.solution, legacy_block);
        assert_eq!(
            replay.nonce,
            derive_nonce(
                &legacy_block.last_proof_block_hash.0,
                &crate::Pallet::<Test>::account_to_bytes(&MINER),
                &legacy_block.salt
            )
        );
        assert_eq!(Difficulties::<Test>::get(legacy), Some(legacy_difficulty));
        let snapshot = QuantumPow::mining_snapshot(None).expect("default snapshot");
        assert_eq!(snapshot.topology_hash, family);
        assert_eq!(snapshot.family, Some(ice_glass()));

        // Block 3. MINER's proof already won block 2, and one proof per miner
        // per block (W3-009) is checked before the topology, so the switch
        // back is shown in a new block.
        System::set_block_number(3);
        frame_system::Pallet::<Test>::set_parent_hash(H256::from([0x22; 32]));
        QuantumPow::on_initialize(3);

        // The switch back is the same steps in reverse.
        assert_ok!(QuantumPow::add_mineable_topology(
            RuntimeOrigin::root(),
            legacy
        ));
        assert_ok!(QuantumPow::set_default_topology(
            RuntimeOrigin::root(),
            legacy
        ));
        assert_ok!(QuantumPow::remove_mineable_topology(
            RuntimeOrigin::root(),
            family
        ));
        assert_noop!(
            QuantumPow::submit_proof(
                RuntimeOrigin::signed(MINER),
                proof(family, salt, &[&all_up])
            ),
            crate::Error::<Test>::TopologyNotMineable
        );
    });
}

/// Every check that costs nothing runs before admission and regeneration,
/// so a rejected proof on those paths never pays for an instance.
#[test]
fn family_proof_cheap_rejections_come_before_generation() {
    new_test_ext().execute_with(|| {
        let hash = mineable_family_topology();
        let (salt, instance) = salt_and_instance();
        let all_up = vec![1i8; instance.node_ids().len()];

        assert_noop!(
            QuantumPow::submit_proof(RuntimeOrigin::signed(2), proof(hash, salt, &[&all_up])),
            crate::Error::<Test>::MinerNotRegistered
        );
        assert_noop!(
            QuantumPow::submit_proof(RuntimeOrigin::signed(MINER), proof(hash, salt, &[])),
            crate::Error::<Test>::NoSolutionsSubmitted
        );
        let mut stale = proof(hash, salt, &[&all_up]);
        stale.salt[31] ^= 1;
        assert_noop!(
            QuantumPow::submit_proof(RuntimeOrigin::signed(MINER), stale),
            crate::Error::<Test>::InvalidNonce
        );
    });
}

/// Registration bounds the descriptor: the parameter bytes have a hard cap,
/// and a descriptor that names a lattice other than the registered graph is
/// refused, so no accepted topology regenerates beyond the configured bounds.
#[test]
fn family_registration_bounds_the_descriptor() {
    new_test_ext().execute_with(|| {
        let mut oversized = ice_glass();
        let mut params = vec![0x01u8];
        params.resize(MAX_PARAMS_LEN, 0);
        oversized.params = bounded(params);
        assert_noop!(
            register(Some(oversized)),
            crate::Error::<Test>::FamilyRejected
        );

        // The z12 graph is z(1, 2). A descriptor for z(2, 2) does not fit it.
        let mut other_lattice = ice_glass();
        let mut params = other_lattice.params.to_vec();
        params[7] = 2;
        other_lattice.params = bounded(params);
        assert_noop!(
            register(Some(other_lattice)),
            crate::Error::<Test>::FamilyRejected
        );
        assert!(RegisteredTopologies::<Test>::iter_keys().next().is_none());

        // The admitted fixture regenerates to exactly the registered graph.
        assert_ok!(register(Some(ice_glass())));
        let hash = registered_hash();
        activate_family(hash);
        assert_ok!(QuantumPow::register_miner(RuntimeOrigin::signed(MINER)));
        let (_, instance) = salt_and_instance();
        let meta = RegisteredTopologies::<Test>::get(hash).expect("registered");
        assert_eq!(instance.node_ids().len(), meta.nodes.len());
        assert_eq!(instance.edges().len(), meta.edges.len());
        assert!(instance.node_ids().len() <= MaxNodes::get() as usize);
        assert!(instance.edges().len() <= MaxEdges::get() as usize);
    });
}

/// The largest proof the mock accepts: `MaxSolutions` distinct witnesses,
/// all required by the threshold, on the fixture topology.
#[test]
fn family_proof_with_max_solutions_is_accepted() {
    new_test_ext().execute_with(|| {
        let hash = mineable_family_topology();
        assert_ok!(QuantumPow::set_difficulty(
            RuntimeOrigin::root(),
            hash,
            DifficultyConfig {
                min_solutions: MaxSolutions::get(),
                ..easy()
            }
        ));
        let (salt, instance) = salt_and_instance();
        let spin_count = instance.node_ids().len();
        // MaxSolutions distinct answers (W1-004): all-up with one spin
        // flipped, a different spin per row. The instance has no isolated
        // spin and 24 > 2 spins, so no two rows are equal or global flips.
        // (Parity rows `(-1)^popcount(node ^ index)` are all one row or its
        // flip, a single answer.)
        assert!(isolated_positions(&instance).is_empty());
        let witnesses: Vec<Vec<i8>> = (0..MaxSolutions::get() as usize)
            .map(|index| {
                let mut row = vec![1i8; spin_count];
                row[index] = -1;
                row
            })
            .collect();
        let refs: Vec<&[i8]> = witnesses.iter().map(Vec::as_slice).collect();
        assert_ok!(QuantumPow::submit_proof(
            RuntimeOrigin::signed(MINER),
            proof(hash, salt, &refs)
        ));
        let record = BlockBestProof::<Test>::get().expect("accepted");
        let best = witnesses
            .iter()
            .map(|w| instance_energy(&instance, w).expect("energy"))
            .min()
            .expect("one witness");
        assert_eq!(record.energy_milli, best);
    });
}

/// The weight model charges each family by its class, charges an unknown
/// family the maximum of the classes, and charges admission on top of the
/// legacy registration weight.
#[test]
fn family_weights_follow_the_class_of_the_family() {
    for (id, class) in [
        (&b"quip/ice-glass"[..], FamilyWeightClass::Ice),
        (b"quip/twisted-ice-dimer", FamilyWeightClass::Ice),
        (b"quip/charged-ice", FamilyWeightClass::Ice),
        (b"quip/ice-fields", FamilyWeightClass::Ice),
        (b"quip/two-commodity-routing", FamilyWeightClass::Routing),
        (b"quip/polariton-static", FamilyWeightClass::Square),
        (b"quip/flow-static", FamilyWeightClass::Square),
        (b"quip/defects-static", FamilyWeightClass::Square),
        (b"quip/not-a-family", FamilyWeightClass::Unknown),
    ] {
        assert_eq!(
            FamilyWeightClass::of(id),
            class,
            "{}",
            String::from_utf8_lossy(id)
        );
    }

    let solutions = MaxSolutions::get();
    let ice = family_proof_weight::<()>(b"quip/ice-glass", solutions);
    let routing = family_proof_weight::<()>(b"quip/two-commodity-routing", solutions);
    let square = family_proof_weight::<()>(b"quip/polariton-static", solutions);
    let unknown = family_proof_weight::<()>(b"quip/not-a-family", solutions);
    assert_eq!(ice, <() as WeightInfo>::submit_family_proof_ice(solutions));
    assert!(unknown.all_gte(ice));
    assert!(unknown.all_gte(routing));
    assert!(unknown.all_gte(square));
    assert!(
        family_proof_weight::<()>(b"quip/ice-glass", 1).all_lte(ice),
        "more witnesses never cost less"
    );
    assert!(<() as WeightInfo>::register_family_topology()
        .all_gt(frame_support::weights::Weight::zero()));
}

/// Hard codecs cannot encode infeasible spins and reject inconsistent forest bits.
#[test]
fn family_proof_rejects_an_infeasible_hard_witness() {
    struct RestoreBounds;
    impl Drop for RestoreBounds {
        fn drop(&mut self) {
            MaxNodes::set(32);
            MaxEdges::set(128);
        }
    }
    let _restore = RestoreBounds;
    MaxNodes::set(160);
    MaxEdges::set(2_000);
    new_test_ext().execute_with(|| {
        let doc: Value = serde_json::from_str(include_str!(
            "../../../crates/quantum-validation/tests/fixtures/solver-core/families/polariton.json"
        )).expect("fixture");
        let case = &doc["cases"][0];
        assert_eq!(case["name"], "polariton-l2");
        let descriptor = FamilyDescriptor {
            family_id: bounded(b"quip/polariton-static".to_vec()),
            revision: 1,
            params: bounded(sp_core::bytes::from_hex(case["params_hex"].as_str().expect("params")).expect("hex")),
        };
        let bytes = include_bytes!(
            "../../../crates/quantum-validation/tests/fixtures/solver-core/topologies/routing-small.bin.gz"
        );
        let topology = blob::decode(bytes).and_then(|body| body.topology()).expect("topology");
        assert_ok!(QuantumPow::register_topology(
            RuntimeOrigin::root(), bounded(topology.nodes.clone()), bounded(topology.edges.clone()),
            set(&[0]), set(&[-SCALE, SCALE]), binary_spins(), Some(descriptor.clone()),
        ));
        let hash = registered_hash();
        activate_family(hash);
        assert_ok!(QuantumPow::register_miner(RuntimeOrigin::signed(MINER)));
        let challenge = FamilyChallenge::admit(
            CONTRACTS, &descriptor.family_id, 1, &descriptor.params,
            &topology.nodes, &topology.edges, &AdvertisedLimits::default(),
        ).expect("admitted");
        let salt = [0; 32];
        let nonce = derive_nonce(&LastProofBlockHash::<Test>::get().0,
            &crate::Pallet::<Test>::account_to_bytes(&MINER), &salt);
        let instance = challenge.regenerate(nonce.to_big_endian()).expect("instance");
        let codec = challenge.prepare_witness_codec(&instance).expect("codec");
        let infeasible = (0..(1u32 << codec.spin_count())).find_map(|mask| {
            let spins: Vec<i8> = (0..codec.spin_count())
                .map(|i| if mask & (1 << i) == 0 { -1 } else { 1 }).collect();
            (challenge.verify_witness(&instance, &spins)
                == Err(quantum_validation::families::FamilyError::Infeasible)).then_some(spins)
        }).expect("infeasible spins");
        assert_eq!(codec.encode(&infeasible),
            Err(quantum_validation::families::CodecError::Infeasible));
        assert_eq!(codec.max_encoded_len(), 2);
        let invalid = (0..=u16::MAX).find_map(|bits| {
            let bytes = bits.to_le_bytes();
            (codec.decode(&bytes) == Err(quantum_validation::families::CodecError::Infeasible))
                .then_some(bytes)
        }).expect("infeasible compact forest");
        let proof = crate::types::QuantumProof {
            topology_hash: hash, nonce, salt,
            solutions: bounded(vec![bounded(invalid.to_vec())]),
            device_access_time_us: 0,
        };
        assert_noop!(QuantumPow::submit_proof(RuntimeOrigin::signed(MINER), proof),
            crate::Error::<Test>::FamilyCodecInvalid);
    });
}

/// Restores the mock's node and edge bounds when a test that widens them ends.
struct RestoreBounds;
impl Drop for RestoreBounds {
    fn drop(&mut self) {
        MaxNodes::set(32);
        MaxEdges::set(128);
    }
}

/// A registered, mineable `family_id` revision 1 topology on the vendored
/// routing-small base, with the descriptor of the fixture's first case.
/// The caller widens the mock bounds first (routing-small has 160 nodes).
fn routing_small_family(
    family_id: &[u8],
    fixture: &str,
) -> (H256, FamilyDescriptor, blob::Topology) {
    let doc: Value = serde_json::from_str(fixture).expect("fixture");
    let case = &doc["cases"][0];
    let descriptor = FamilyDescriptor {
        family_id: bounded(family_id.to_vec()),
        revision: 1,
        params: bounded(
            sp_core::bytes::from_hex(case["params_hex"].as_str().expect("params")).expect("hex"),
        ),
    };
    let bytes = include_bytes!(
        "../../../crates/quantum-validation/tests/fixtures/solver-core/topologies/routing-small.bin.gz"
    );
    let topology = blob::decode(bytes)
        .and_then(|body| body.topology())
        .expect("topology");
    assert_ok!(QuantumPow::register_topology(
        RuntimeOrigin::root(),
        bounded(topology.nodes.clone()),
        bounded(topology.edges.clone()),
        set(&[0]),
        set(&[-SCALE, SCALE]),
        binary_spins(),
        Some(descriptor.clone()),
    ));
    let hash = registered_hash();
    activate_family(hash);
    assert_ok!(QuantumPow::register_miner(RuntimeOrigin::signed(MINER)));
    (hash, descriptor, topology)
}

/// The nonce `submit_proof` derives for `MINER` and `salt`.
fn family_nonce(salt: &[u8; 32]) -> sp_core::U256 {
    derive_nonce(
        &LastProofBlockHash::<Test>::get().0,
        &crate::Pallet::<Test>::account_to_bytes(&MINER),
        salt,
    )
}

/// A proof of `witnesses`, each compact-encoded for `instance`.
fn encoded_proof(
    hash: H256,
    salt: [u8; 32],
    challenge: &FamilyChallenge,
    instance: &Instance,
    witnesses: &[&[i8]],
) -> crate::QuantumProofOf<Test> {
    let codec = challenge.prepare_witness_codec(instance).expect("codec");
    crate::types::QuantumProof {
        topology_hash: hash,
        nonce: family_nonce(&salt),
        salt,
        solutions: bounded(
            witnesses
                .iter()
                .map(|w| bounded(codec.encode(w).expect("feasible witness")))
                .collect(),
        ),
        device_access_time_us: 0,
    }
}

/// Positions of `instance` with no field and no non-zero coupling.
fn isolated_positions(instance: &Instance) -> Vec<usize> {
    let mut coupled = vec![false; instance.node_ids().len()];
    for (&(u, v), &coupling) in instance.edges().iter().zip(instance.j()) {
        if coupling != 0 {
            coupled[u as usize] = true;
            coupled[v as usize] = true;
        }
    }
    (0..coupled.len())
        .filter(|&position| instance.h()[position] == 0 && !coupled[position])
        .collect()
}

/// Submit `proof` at a `min_solutions` gate on a fresh copy of the state:
/// `Ok` when the proof meets it.
fn submit_at_gate(
    hash: H256,
    min_solutions: u32,
    proof: crate::QuantumProofOf<Test>,
) -> frame_support::dispatch::DispatchResult {
    frame_support::storage::with_transaction(|| {
        assert_ok!(QuantumPow::set_difficulty(
            RuntimeOrigin::root(),
            hash,
            DifficultyConfig {
                min_solutions,
                ..easy()
            }
        ));
        let result = QuantumPow::submit_proof(RuntimeOrigin::signed(MINER), proof);
        frame_support::storage::TransactionOutcome::Rollback(Ok::<_, sp_runtime::DispatchError>(
            result,
        ))
    })
    .expect("rolled back")
}

/// W1-004 on the family path, on an instance with no isolated spins
/// (ice-glass on z12): a global-flip pair is one answer, and two rows that
/// differ in a coupled spin are two.
#[test]
fn family_proof_counts_a_global_flip_pair_once() {
    new_test_ext().execute_with(|| {
        let hash = mineable_family_topology();
        let (salt, instance) = salt_and_instance();
        assert!(
            isolated_positions(&instance).is_empty(),
            "the ice-glass instance has no isolated spin"
        );
        let up = vec![1i8; instance.node_ids().len()];
        let down: Vec<i8> = up.iter().map(|s| -s).collect();
        let mut other = up.clone();
        other[0] = -1;

        let flip_pair = proof(hash, salt, &[&up, &down]);
        assert_eq!(
            submit_at_gate(hash, 2, flip_pair.clone()),
            Err(crate::Error::<Test>::InsufficientSolutions.into())
        );
        assert_ok!(submit_at_gate(hash, 1, flip_pair));

        assert_ok!(submit_at_gate(hash, 2, proof(hash, salt, &[&up, &other])));
    });
}

/// W1-004 on the family path with isolated spins: polariton on routing-small
/// regenerates an instance whose isolated spins any feasible witness may set
/// freely. Rows that differ only there are one answer; rows that differ in a
/// coupled spin, beyond a global flip, are two.
#[test]
fn family_proof_counts_isolated_spin_variants_once() {
    let _restore = RestoreBounds;
    MaxNodes::set(160);
    MaxEdges::set(2_000);
    new_test_ext().execute_with(|| {
        let (hash, descriptor, topology) = routing_small_family(
            b"quip/polariton-static",
            include_str!(
                "../../../crates/quantum-validation/tests/fixtures/solver-core/families/polariton.json"
            ),
        );
        let challenge = FamilyChallenge::admit(
            CONTRACTS,
            &descriptor.family_id,
            1,
            &descriptor.params,
            &topology.nodes,
            &topology.edges,
            &AdvertisedLimits::default(),
        )
        .expect("admitted");
        let salt = [0; 32];
        let instance = challenge
            .regenerate(family_nonce(&salt).to_big_endian())
            .expect("instance");
        let isolated = isolated_positions(&instance);
        assert!(!isolated.is_empty(), "the polariton instance has isolated spins");

        let base = vec![-1i8; instance.node_ids().len()];
        let mut variant = base.clone();
        variant[isolated[0]] = 1;
        let mut all_isolated_up = base.clone();
        for &position in &isolated {
            all_isolated_up[position] = 1;
        }
        for row in [&base, &variant, &all_isolated_up] {
            assert_eq!(
                challenge.verify_witness(&instance, row).map(|_| ()),
                Ok(()),
                "each row is a valid witness on its own"
            );
        }
        let variants = encoded_proof(
            hash,
            salt,
            &challenge,
            &instance,
            &[&base, &variant, &all_isolated_up],
        );
        assert_eq!(
            submit_at_gate(hash, 2, variants.clone()),
            Err(crate::Error::<Test>::InsufficientSolutions.into())
        );
        assert_ok!(submit_at_gate(hash, 1, variants));

        // A second answer: a feasible row whose coupled spins are neither the
        // base's nor their flip.
        let distinct = (0u32..(1 << instance.node_ids().len()))
            .map(|mask| {
                (0..instance.node_ids().len())
                    .map(|i| if mask & (1 << i) == 0 { -1 } else { 1 })
                    .collect::<Vec<i8>>()
            })
            .find(|row| {
                let same = |sign: i8| {
                    (0..row.len())
                        .filter(|p| !isolated.contains(p))
                        .all(|p| row[p] == sign * base[p])
                };
                challenge.verify_witness(&instance, row).is_ok() && !same(1) && !same(-1)
            })
            .expect("a second feasible answer");
        assert_ok!(submit_at_gate(
            hash,
            2,
            encoded_proof(hash, salt, &challenge, &instance, &[&base, &distinct])
        ));
    });
}

/// A row is checked on its own before W1-004 collapses it: on defects-static
/// the global flip of a feasible witness breaks a hard constraint. The
/// canonicalizer puts it in the witness's class, yet `verify_witness` refuses
/// it, the codec cannot encode it, and a proof carrying bytes that decode to
/// an infeasible configuration is refused rather than counted.
#[test]
fn family_proof_refuses_an_invalid_flipped_row_instead_of_collapsing_it() {
    let _restore = RestoreBounds;
    MaxNodes::set(160);
    MaxEdges::set(2_000);
    new_test_ext().execute_with(|| {
        let (hash, descriptor, topology) = routing_small_family(
            b"quip/defects-static",
            include_str!(
                "../../../crates/quantum-validation/tests/fixtures/solver-core/families/defects.json"
            ),
        );
        let challenge = FamilyChallenge::admit(
            CONTRACTS,
            &descriptor.family_id,
            1,
            &descriptor.params,
            &topology.nodes,
            &topology.edges,
            &AdvertisedLimits::default(),
        )
        .expect("admitted");
        let salt = [0; 32];
        let nonce = family_nonce(&salt);
        let instance = challenge.regenerate(nonce.to_big_endian()).expect("instance");
        let n = instance.node_ids().len();
        let feasible = (0u32..(1 << n))
            .map(|mask| {
                (0..n)
                    .map(|i| if mask & (1 << i) == 0 { -1 } else { 1 })
                    .collect::<Vec<i8>>()
            })
            .find(|row| challenge.verify_witness(&instance, row).is_ok())
            .expect("a feasible witness");
        let flipped: Vec<i8> = feasible.iter().map(|s| -s).collect();

        let canonicalizer =
            quantum_validation::families::instance_canonicalizer(&instance).expect("canonicalizer");
        assert_eq!(
            canonicalizer.canonical(&flipped),
            canonicalizer.canonical(&feasible),
            "the canonicalizer alone would collapse the pair"
        );
        assert_eq!(
            challenge.verify_witness(&instance, &flipped),
            Err(quantum_validation::families::FamilyError::Infeasible)
        );
        let codec = challenge.prepare_witness_codec(&instance).expect("codec");
        assert_eq!(
            codec.encode(&flipped),
            Err(quantum_validation::families::CodecError::Infeasible)
        );
        let infeasible_bytes = (0..=u16::MAX)
            .map(u16::to_le_bytes)
            .find(|bytes| {
                codec.decode(&bytes[..codec.max_encoded_len()])
                    == Err(quantum_validation::families::CodecError::Infeasible)
            })
            .expect("bytes that decode to an infeasible configuration");
        let mut refused = encoded_proof(hash, salt, &challenge, &instance, &[&feasible]);
        refused
            .solutions
            .try_push(bounded(infeasible_bytes[..codec.max_encoded_len()].to_vec()))
            .expect("room for a second witness");
        assert_eq!(
            submit_at_gate(hash, 1, refused),
            Err(crate::Error::<Test>::FamilyCodecInvalid.into())
        );
        assert_ok!(submit_at_gate(
            hash,
            1,
            encoded_proof(hash, salt, &challenge, &instance, &[&feasible])
        ));
    });
}
