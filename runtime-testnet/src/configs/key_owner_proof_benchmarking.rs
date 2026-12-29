//! Benchmarks of the key-ownership proof systems' `check_proof` at the bound
//! (GregoAI 006).
//!
//! A current-session proof makes `Historical::check_proof` rebuild the whole
//! session trie from the validators' hybrid keys before it checks the count:
//! 64 validators, two 929-byte keys each, 192 leaves. The SDK's equivocation
//! weights (35 µs + 175 ns per validator) never measured that. Each benchmark
//! seats `MAX_SESSION_VALIDATORS` validators in the current session, as
//! `key_owner_proof`'s real-proof tests do, and checks a real proof of the last
//! one's key, so BABE's active-owner check scans every authority.
//!
//! Which key shape costs most is not settled by structure: random keys put the
//! most key material in the trie (no shared prefixes), the comb makes the most
//! nodes and the deepest proof (68 nodes). Both are benchmarked for each
//! system, with the real proof and with the real proof padded to the bounds
//! (383 nodes, `MAX_PROOF_BYTES` in all), the costliest input a report can
//! carry: it passes every guard and the count check and fails only at
//! `ensure_no_unused_nodes`. `EquivocationWeights` charges the largest of a
//! system's four. Weights come from the reference machine only
//! (`scripts/run-benchmarks.sh`).

use super::{
    key_owner_proof::{
        BoundedMembershipProof, MAX_PROOF_BYTES, MAX_PROOF_NODES, MAX_PROOF_NODE_BYTES,
        MAX_SESSION_VALIDATORS,
    },
    slashing::{ActiveBabeKeyOwner, GrandpaKeyOwner},
};
use crate::{AccountId, Runtime};
use alloc::vec::Vec;
use codec::Encode;
use frame_benchmarking::v2::*;
use frame_support::{traits::KeyOwnerProofSystem, WeakBoundedVec};
use frame_system::Config;
use sp_core::crypto::{ByteArray, KeyTypeId};

/// The benchmarked "pallet": the runtime's two key-ownership proof systems.
pub struct Pallet<T: Config>(core::marker::PhantomData<T>);

/// The key shapes benchmarked.
#[derive(Clone, Copy)]
enum Shape {
    /// Independent random keys: the most key material in the trie.
    Random,
    /// Key `i` differs from a base key only at raw nibble 29 × `i`: a chain of
    /// 63 branches, the most nodes and the deepest proof.
    Comb,
}

fn bytes(seed: u32, len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(len + 32);
    let mut counter = 0u32;
    while out.len() < len {
        out.extend(sp_io::hashing::blake2_256(&(seed, counter).encode()));
        counter += 1;
    }
    out.truncate(len);
    out
}

fn keys(shape: Shape, seed: u32, len: usize) -> Vec<Vec<u8>> {
    match shape {
        Shape::Random => (0..MAX_SESSION_VALIDATORS)
            .map(|i| bytes(seed + i, len))
            .collect(),
        Shape::Comb => {
            let base = bytes(seed, len);
            (0..MAX_SESSION_VALIDATORS as usize)
                .map(|i| {
                    let mut key = base.clone();
                    let nibble = 29 * i;
                    key[nibble / 2] ^= if nibble % 2 == 0 { 0x80 } else { 0x08 };
                    key
                })
                .collect()
        }
    }
}

/// Seats 64 validators with `shape` keys in the current session (BABE
/// authorities in session order) and returns the last validator, its key of
/// `key_type`, and that key's proof from the proof system `S`.
fn setup<S>(
    shape: Shape,
    key_type: KeyTypeId,
) -> (AccountId, (KeyTypeId, Vec<u8>), BoundedMembershipProof)
where
    S: KeyOwnerProofSystem<(KeyTypeId, Vec<u8>), Proof = BoundedMembershipProof>,
{
    let babe = keys(shape, 1, <sp_consensus_babe::AuthorityId as ByteArray>::LEN);
    let grandpa = keys(
        shape,
        10_000,
        <sp_consensus_grandpa::AuthorityId as ByteArray>::LEN,
    );
    let validators: Vec<AccountId> = (0..MAX_SESSION_VALIDATORS)
        .map(|i| AccountId::from(sp_io::hashing::blake2_256(&(7u8, i).encode())))
        .collect();
    let mut authorities = Vec::new();
    for (i, who) in validators.iter().enumerate() {
        let keys = crate::SessionKeys {
            babe: sp_consensus_babe::AuthorityId::from_slice(&babe[i]).expect("a BABE key"),
            grandpa: sp_consensus_grandpa::AuthorityId::from_slice(&grandpa[i])
                .expect("a GRANDPA key"),
        };
        authorities.push((keys.babe.clone(), 1));
        pallet_session::NextKeys::<Runtime>::insert(who, crate::BoxedSessionKeys::from(keys));
    }
    pallet_session::Validators::<Runtime>::put(validators.clone());
    pallet_babe::Authorities::<Runtime>::put(
        WeakBoundedVec::try_from(authorities).expect("within MaxAuthorities"),
    );
    let last = validators.len() - 1;
    let raw = if key_type == sp_consensus_babe::KEY_TYPE {
        babe[last].clone()
    } else {
        grandpa[last].clone()
    };
    let proof = S::prove((key_type, raw.clone())).expect("a real proof is within the bounds");
    (validators[last].clone(), (key_type, raw), proof)
}

/// `proof` padded with distinct junk nodes to the bounds: exactly
/// `MAX_PROOF_NODES` nodes and exactly `MAX_PROOF_BYTES` in all, each node
/// within `MAX_PROOF_NODE_BYTES`. It passes decode, the total guard, BABE's
/// active-owner check and Historical's count check, so `check_proof` pays the
/// trie rebuild, the duplicate set over every node, `into_memory_db` hashing
/// every byte and both lookups, and fails only at `ensure_no_unused_nodes`.
/// A failed report is charged its declared weight, so the charge must cover
/// this (mythos, E5d).
fn pad_to_bounds(proof: &BoundedMembershipProof) -> BoundedMembershipProof {
    let mut padded = proof.clone();
    let junk = (MAX_PROOF_NODES as usize).saturating_sub(proof.trie_nodes.len());
    let room = (MAX_PROOF_BYTES as usize).saturating_sub(proof.node_bytes());
    // The worst case for Historical's duplicate check: it inserts every node
    // into a `BTreeSet`, whose in-node search is linear from the left. Junk
    // nodes share one fill and differ only in a big-endian counter in their
    // last four bytes, and are appended in ascending order. So every
    // comparison runs to the counter, and each insert is greater than every
    // key on its path, so each visited node's keys are all compared
    // (claude_reviewer F8; descending order would stop at each node's first
    // key). The first junk node takes the remainder bytes; the rest are equal.
    let len = room / junk;
    assert!(len >= 4, "room for the counter");
    for n in 0..junk {
        let size = if n == 0 { len + room % junk } else { len };
        let mut node = alloc::vec![0xee; size - 4];
        node.extend((n as u32).to_be_bytes());
        padded
            .trie_nodes
            .try_push(node.try_into().expect("within MAX_PROOF_NODE_BYTES"))
            .expect("within MAX_PROOF_NODES");
    }
    assert_eq!(padded.trie_nodes.len(), MAX_PROOF_NODES as usize);
    assert_eq!(padded.node_bytes(), MAX_PROOF_BYTES as usize);
    assert!(padded
        .trie_nodes
        .iter()
        .all(|node| node.len() <= MAX_PROOF_NODE_BYTES as usize));
    assert!(padded.within_total_bound());
    // Distinct nodes, so Historical's duplicate check passes too.
    let distinct: alloc::collections::BTreeSet<&[u8]> = padded
        .trie_nodes
        .iter()
        .map(|node| node.as_slice())
        .collect();
    assert_eq!(distinct.len(), padded.trie_nodes.len());
    // Pin the shape: after the first, consecutive junk nodes share all but
    // their last four bytes, in ascending order.
    let junk_nodes = &padded.trie_nodes[proof.trie_nodes.len() + 1..];
    for pair in junk_nodes.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        assert_eq!(a.len(), b.len());
        assert_eq!(a[..a.len() - 4], b[..b.len() - 4], "junk shares its prefix");
        assert!(a < b, "junk ascends");
    }
    padded
}

#[benchmarks]
mod benchmarks {
    use super::*;

    #[benchmark]
    fn check_proof_babe_random() {
        let (owner, key, proof) =
            setup::<ActiveBabeKeyOwner>(Shape::Random, sp_consensus_babe::KEY_TYPE);
        let result;
        #[block]
        {
            result = ActiveBabeKeyOwner::check_proof(key, proof);
        }
        assert_eq!(result.map(|(who, _)| who), Some(owner));
    }

    #[benchmark]
    fn check_proof_babe_comb() {
        let (owner, key, proof) =
            setup::<ActiveBabeKeyOwner>(Shape::Comb, sp_consensus_babe::KEY_TYPE);
        let result;
        #[block]
        {
            result = ActiveBabeKeyOwner::check_proof(key, proof);
        }
        assert_eq!(result.map(|(who, _)| who), Some(owner));
    }

    #[benchmark]
    fn check_proof_grandpa_random() {
        let (owner, key, proof) =
            setup::<GrandpaKeyOwner>(Shape::Random, sp_consensus_grandpa::KEY_TYPE);
        let result;
        #[block]
        {
            result = GrandpaKeyOwner::check_proof(key, proof);
        }
        assert_eq!(result.map(|(who, _)| who), Some(owner));
    }

    #[benchmark]
    fn check_proof_grandpa_comb() {
        let (owner, key, proof) =
            setup::<GrandpaKeyOwner>(Shape::Comb, sp_consensus_grandpa::KEY_TYPE);
        let result;
        #[block]
        {
            result = GrandpaKeyOwner::check_proof(key, proof);
        }
        assert_eq!(result.map(|(who, _)| who), Some(owner));
    }

    /// The real proof padded to the bounds: rejected, at the most cost.
    #[benchmark]
    fn check_proof_babe_random_padded() {
        let (owner, key, proof) =
            setup::<ActiveBabeKeyOwner>(Shape::Random, sp_consensus_babe::KEY_TYPE);
        let padded = pad_to_bounds(&proof);
        let result;
        #[block]
        {
            result = ActiveBabeKeyOwner::check_proof(key.clone(), padded);
        }
        assert!(result.is_none());
        // The padding alone is why: the real proof is accepted.
        assert_eq!(
            ActiveBabeKeyOwner::check_proof(key, proof).map(|(who, _)| who),
            Some(owner)
        );
    }

    /// The real proof padded to the bounds: rejected, at the most cost.
    #[benchmark]
    fn check_proof_babe_comb_padded() {
        let (owner, key, proof) =
            setup::<ActiveBabeKeyOwner>(Shape::Comb, sp_consensus_babe::KEY_TYPE);
        let padded = pad_to_bounds(&proof);
        let result;
        #[block]
        {
            result = ActiveBabeKeyOwner::check_proof(key.clone(), padded);
        }
        assert!(result.is_none());
        // The padding alone is why: the real proof is accepted.
        assert_eq!(
            ActiveBabeKeyOwner::check_proof(key, proof).map(|(who, _)| who),
            Some(owner)
        );
    }

    /// The real proof padded to the bounds: rejected, at the most cost.
    #[benchmark]
    fn check_proof_grandpa_random_padded() {
        let (owner, key, proof) =
            setup::<GrandpaKeyOwner>(Shape::Random, sp_consensus_grandpa::KEY_TYPE);
        let padded = pad_to_bounds(&proof);
        let result;
        #[block]
        {
            result = GrandpaKeyOwner::check_proof(key.clone(), padded);
        }
        assert!(result.is_none());
        // The padding alone is why: the real proof is accepted.
        assert_eq!(
            GrandpaKeyOwner::check_proof(key, proof).map(|(who, _)| who),
            Some(owner)
        );
    }

    /// The real proof padded to the bounds: rejected, at the most cost.
    #[benchmark]
    fn check_proof_grandpa_comb_padded() {
        let (owner, key, proof) =
            setup::<GrandpaKeyOwner>(Shape::Comb, sp_consensus_grandpa::KEY_TYPE);
        let padded = pad_to_bounds(&proof);
        let result;
        #[block]
        {
            result = GrandpaKeyOwner::check_proof(key.clone(), padded);
        }
        assert!(result.is_none());
        // The padding alone is why: the real proof is accepted.
        assert_eq!(
            GrandpaKeyOwner::check_proof(key, proof).map(|(who, _)| who),
            Some(owner)
        );
    }

    impl_benchmark_test_suite!(
        Pallet,
        sp_io::TestExternalities::new_empty(),
        crate::Runtime
    );
}

/// The runtime's benchmark registry lists the four benchmarks under
/// `pallet_key_owner_proof`, the name `scripts/run-benchmarks.sh` regenerates
/// (what `benchmark pallet --list` prints, without building the node).
#[cfg(test)]
mod registration {
    use super::*;
    use codec::Decode;

    #[test]
    fn the_benchmarks_are_listed() {
        sp_io::TestExternalities::new_empty().execute_with(|| {
            let out = crate::apis::api::dispatch("Benchmark_benchmark_metadata", &false.encode())
                .expect("the benchmark API exists");
            let (list, _) = <(
                Vec<frame_benchmarking::BenchmarkList>,
                Vec<frame_support::traits::StorageInfo>,
            )>::decode(&mut &out[..])
            .expect("the metadata decodes");
            let ours = list
                .iter()
                .find(|pallet| pallet.pallet == b"pallet_key_owner_proof")
                .expect("pallet_key_owner_proof is listed");
            let names: Vec<&[u8]> = ours
                .benchmarks
                .iter()
                .map(|benchmark| benchmark.name.as_slice())
                .collect();
            assert_eq!(
                names,
                [
                    &b"check_proof_babe_random"[..],
                    b"check_proof_babe_comb",
                    b"check_proof_grandpa_random",
                    b"check_proof_grandpa_comb",
                    b"check_proof_babe_random_padded",
                    b"check_proof_babe_comb_padded",
                    b"check_proof_grandpa_random_padded",
                    b"check_proof_grandpa_comb_padded",
                ]
            );
        });
    }
}
