//! A session key-ownership proof bounded by type (GregoAI 006).
//!
//! `sp_session::MembershipProof` carries an unbounded `Vec<Vec<u8>>` of trie
//! nodes, and `Historical::check_proof` builds a duplicate-check set and a
//! memory database over every node before it queries any. One signed
//! equivocation report with hundreds of thousands of junk nodes exhausts the
//! runtime heap. [`BoundedMembershipProof`] has the same fields in the same
//! order, so an in-bound proof encodes byte-for-byte as a `MembershipProof`,
//! but its node list and each node are `BoundedVec`s. A proof with too many
//! nodes, or with a node too large, fails at decode before any node is
//! allocated, wherever it arrives: the pool, the author or a block import. A
//! proof within both but over `MAX_PROOF_BYTES` in total decodes, and the
//! proof systems' total-bytes guard rejects it before `Historical` reads any
//! state or touches a node.
//!
//! The bounds are structural, from the shape of the trie `historical` builds
//! for a session (`ProvingTrie::generate_for`, `LayoutV0`, no extension
//! nodes): one leaf per validator per session key type, `(key type, raw key)
//! -> validator index`, plus one leaf per validator, `index -> (account,
//! identification)`. A proof covers the two lookup paths. They are deliberately
//! loose: a bound that made a real equivocation unreportable would be worse.

use super::validator_onboarding::{MaxAdmittedAuthorities, MaxValidatorSetCap};
use crate::{AccountId, Runtime};
use alloc::vec::Vec;
use codec::{Decode, DecodeWithMemTracking, Encode};
use frame_support::{
    traits::{ConstU32, KeyOwnerProofSystem},
    BoundedVec,
};
use scale_info::TypeInfo;
use sp_core::crypto::{ByteArray, KeyTypeId};
use sp_session::{GetSessionNumber, GetValidatorCount, MembershipProof, ValidatorCount};
use sp_staking::SessionIndex;

/// The most validators a session can hold. Every session set comes from
/// staking's election, which elects at most `MaxValidatorSetCap` (50) from at
/// most `MaxAdmittedAuthorities` (64) admitted candidates; both consensus
/// pallets bound their authority lists at the same 64 (asserted below).
pub const MAX_SESSION_VALIDATORS: u32 = 64;

/// Session key types in the session pallet's `Keys`: BABE and GRANDPA (a test
/// checks `key_ids()`, which is not `const`).
pub const SESSION_KEY_TYPES: u32 = 2;

/// The largest raw session public key: both are hybrids, BABE sr25519 +
/// FN-DSA-512 and GRANDPA ed25519 + FN-DSA-512.
pub const MAX_RAW_SESSION_KEY: u32 = max(
    <sp_consensus_babe::AuthorityId as ByteArray>::LEN as u32,
    <sp_consensus_grandpa::AuthorityId as ByteArray>::LEN as u32,
);

/// The encoded size of `pallet_staking::DefaultExposureOf`'s identification,
/// a default `Exposure`: compact `total` 0, compact `own` 0 and an empty
/// `others` (one byte each). `Exposure` has no `MaxEncodedLen`; the value is
/// small only because the default is used, which
/// `identification_is_a_default_exposure` pins.
pub const DEFAULT_EXPOSURE_BYTES: u32 = 3;

/// The largest trie key: `(KeyTypeId, &[u8]).encode()`, four bytes of key
/// type, the compact length and the raw key. The index leaves' keys (a `u32`,
/// four bytes) are shorter.
pub const MAX_TRIE_KEY: u32 = 4 + compact_len(MAX_RAW_SESSION_KEY) + MAX_RAW_SESSION_KEY;

/// The largest trie value: the identification tuple `(AccountId,
/// Exposure)`; the key leaves hold a four-byte `u32` index.
pub const MAX_TRIE_VALUE: u32 = max(
    4,
    <AccountId as ByteArray>::LEN as u32 + DEFAULT_EXPOSURE_BYTES,
);

/// Leaves in a session trie at the cap: one per validator per key type, and
/// one identification leaf per validator.
pub const MAX_TRIE_LEAVES: u32 = MAX_SESSION_VALIDATORS * (SESSION_KEY_TYPES + 1);

/// The most nodes a proof can carry: every node of the whole trie. With no
/// extension nodes, each branch has at least two children, so a trie with `L`
/// leaves has at most `L - 1` branches. A valid proof carries only the two
/// lookup paths, far fewer.
pub const MAX_PROOF_NODES: u32 = 2 * MAX_TRIE_LEAVES - 1;

/// Child references in a branch: sixteen, each a compact length and a 32-byte
/// hash (an inline child is shorter than a hash by definition).
const BRANCH_CHILDREN_BYTES: u32 = 16 * (1 + 32);

/// A node header's nibble-count bytes for a partial key of `nibbles`: the
/// first byte holds up to 62, then one byte per 255 more (`node_header.rs`'s
/// `size_and_prefix_iterator`); rounded up by one.
const fn header_bytes(nibbles: u32) -> u32 {
    2 + nibbles / 255
}

/// The largest node: a header for the longest partial key, the partial key
/// itself (plus a padding byte for an odd nibble count), the two-byte child
/// bitmap, a value with its compact length, and sixteen child hashes. No node
/// has all of these at once; the bound adds them anyway.
pub const MAX_PROOF_NODE_BYTES: u32 = header_bytes(2 * MAX_TRIE_KEY)
    + (MAX_TRIE_KEY + 1)
    + 2
    + (compact_len(MAX_TRIE_VALUE) + MAX_TRIE_VALUE)
    + BRANCH_CHILDREN_BYTES;

/// The most bytes a valid proof's nodes can hold (the second guard, applied by
/// the proof systems). A valid proof carries the two lookup paths, and only
/// the leaf of each holds a value.
///
/// Along a path of `k` nodes, the `k - 1` branch steps each consume one key
/// nibble as the child index, so the partial keys, odd-nibble padding
/// included, take at most the full key's bytes. A node's header takes one
/// byte, one more once its partial key reaches 63 nibbles, and one more per
/// further 255 nibbles: up to `k + 2 × key / 255` bytes beyond the first,
/// which can exceed `header_bytes(2 × key)` (29 nodes of 63 nibbles carry 29).
/// The total still holds because each node's allowance below includes a
/// padding byte the partial keys never use, which absorbs one extra header
/// byte per node, and `header_bytes(2 × key)` covers the per-255 rest. Each
/// node also carries at most the bitmap and sixteen child hashes, and the
/// per-node allowance is counted for `MAX_PROOF_NODES` nodes, far more than
/// two paths hold.
///
/// About 206 KB, against about 580 KB for `MAX_PROOF_NODES` nodes of
/// `MAX_PROOF_NODE_BYTES`.
pub const MAX_PROOF_BYTES: u32 = 2
    * (MAX_TRIE_KEY
        + header_bytes(2 * MAX_TRIE_KEY)
        + compact_len(MAX_TRIE_VALUE)
        + MAX_TRIE_VALUE)
    + MAX_PROOF_NODES * (1 + 1 + 2 + BRANCH_CHILDREN_BYTES);

pub type MaxProofNodes = ConstU32<MAX_PROOF_NODES>;
pub type MaxProofNodeBytes = ConstU32<MAX_PROOF_NODE_BYTES>;

const fn max(a: u32, b: u32) -> u32 {
    if a > b {
        a
    } else {
        b
    }
}

/// The SCALE compact length prefix's size for `n`.
const fn compact_len(n: u32) -> u32 {
    if n < 1 << 6 {
        1
    } else if n < 1 << 14 {
        2
    } else if n < 1 << 30 {
        4
    } else {
        5
    }
}

/// A configured `ConstU32` bound, read at compile time.
trait ConstBound {
    const VALUE: u32;
}
impl<const N: u32> ConstBound for ConstU32<N> {
    const VALUE: u32 = N;
}

// The bounds hold only while the session set fits the consensus pallets'
// authority bounds, and those agree with `MAX_SESSION_VALIDATORS`.
const _: () = {
    assert!(
        <<Runtime as pallet_babe::Config>::MaxAuthorities as ConstBound>::VALUE
            == MAX_SESSION_VALIDATORS
    );
    assert!(
        <<Runtime as pallet_grandpa::Config>::MaxAuthorities as ConstBound>::VALUE
            == MAX_SESSION_VALIDATORS
    );
    assert!(MaxValidatorSetCap::get() <= MAX_SESSION_VALIDATORS);
    assert!(MaxAdmittedAuthorities::get() <= MAX_SESSION_VALIDATORS);
    assert!(MAX_PROOF_BYTES <= MAX_PROOF_NODES * MAX_PROOF_NODE_BYTES);
};

/// `sp_session::MembershipProof` with its trie nodes bounded by type: the same
/// fields in the same order, so an in-bound proof has the same encoding.
#[derive(Encode, Decode, DecodeWithMemTracking, Clone, Eq, PartialEq, Default, Debug, TypeInfo)]
pub struct BoundedMembershipProof {
    /// The session index on which the specific key is a member.
    pub session: SessionIndex,
    /// Trie nodes of a merkle proof of session membership.
    pub trie_nodes: BoundedVec<BoundedVec<u8, MaxProofNodeBytes>, MaxProofNodes>,
    /// The validator count of the session on which the specific key is a member.
    pub validator_count: ValidatorCount,
}

impl BoundedMembershipProof {
    /// The total size of the proof's nodes.
    pub fn node_bytes(&self) -> usize {
        self.trie_nodes.iter().map(|node| node.len()).sum()
    }

    /// The second guard, after the decode bounds: the nodes' total size is
    /// within `MAX_PROOF_BYTES`. The proof systems check it before
    /// `Historical::check_proof` touches any node.
    pub fn within_total_bound(&self) -> bool {
        self.node_bytes() <= MAX_PROOF_BYTES as usize
    }
}

const LOG_TARGET: &str = "runtime::key_owner_proof";

/// The bound a proof is over, with the proof's size against it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverBound {
    /// More nodes than `MAX_PROOF_NODES`.
    NodeCount(usize),
    /// A node larger than `MAX_PROOF_NODE_BYTES`.
    NodeBytes(usize),
    /// Nodes larger than `MAX_PROOF_BYTES` in total.
    TotalBytes(usize),
}

impl core::fmt::Display for OverBound {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        match self {
            Self::NodeCount(n) => write!(f, "node count: {n} nodes, bound {MAX_PROOF_NODES}"),
            Self::NodeBytes(n) => {
                write!(f, "node size: a {n} B node, bound {MAX_PROOF_NODE_BYTES} B")
            }
            Self::TotalBytes(n) => write!(f, "total size: {n} B, bound {MAX_PROOF_BYTES} B"),
        }
    }
}

/// Converts a generated proof, or names the bound it is over.
pub fn bound(proof: MembershipProof) -> Result<BoundedMembershipProof, OverBound> {
    let nodes = proof.trie_nodes.len();
    let largest = proof.trie_nodes.iter().map(Vec::len).max().unwrap_or(0);
    let bounded = BoundedMembershipProof::try_from(proof).map_err(|_| {
        if nodes > MAX_PROOF_NODES as usize {
            OverBound::NodeCount(nodes)
        } else {
            OverBound::NodeBytes(largest)
        }
    })?;
    if !bounded.within_total_bound() {
        return Err(OverBound::TotalBytes(bounded.node_bytes()));
    }
    Ok(bounded)
}

/// `Historical::prove` on the bounded type: `None` when the generated proof is
/// over any bound, the node count, a node's size or the total.
pub fn prove<D: AsRef<[u8]>>(key: (KeyTypeId, D)) -> Option<BoundedMembershipProof> {
    let key_type = key.0;
    prove_or_warn(key_type, crate::Historical::prove(key))
}

/// The bounded proof, or `None`. A real proof over a bound is a bound
/// regression, not a missing authority, so it is logged at `warn`: the BABE
/// and GRANDPA clients log a `None` only at debug, as "offender is not part of
/// the authority set".
fn prove_or_warn(
    key_type: KeyTypeId,
    proof: Option<MembershipProof>,
) -> Option<BoundedMembershipProof> {
    match bound(proof?) {
        Ok(proof) => Some(proof),
        Err(over) => {
            log::warn!(
                target: LOG_TARGET,
                "dropping a generated {key_type:?} key-ownership proof over its {over}",
            );
            None
        }
    }
}

impl GetSessionNumber for BoundedMembershipProof {
    fn session(&self) -> SessionIndex {
        self.session
    }
}

impl GetValidatorCount for BoundedMembershipProof {
    fn validator_count(&self) -> ValidatorCount {
        self.validator_count
    }
}

impl From<BoundedMembershipProof> for MembershipProof {
    fn from(proof: BoundedMembershipProof) -> Self {
        MembershipProof {
            session: proof.session,
            trie_nodes: proof
                .trie_nodes
                .into_iter()
                .map(BoundedVec::into_inner)
                .collect(),
            validator_count: proof.validator_count,
        }
    }
}

impl TryFrom<MembershipProof> for BoundedMembershipProof {
    /// The proof is returned unchanged when a node, or the node count, is over
    /// its bound.
    type Error = MembershipProof;

    fn try_from(proof: MembershipProof) -> Result<Self, MembershipProof> {
        let MembershipProof {
            session,
            trie_nodes,
            validator_count,
        } = proof;
        let unchanged = |trie_nodes| MembershipProof {
            session,
            trie_nodes,
            validator_count,
        };
        // Each node goes through `BoundedVec::try_from`, which hands an
        // oversized node back whole, so the proof can be rebuilt in order.
        let mut nodes = trie_nodes.into_iter();
        let mut bounded: Vec<BoundedVec<u8, MaxProofNodeBytes>> =
            Vec::with_capacity(nodes.len().min(MAX_PROOF_NODES as usize));
        while let Some(node) = nodes.next() {
            match BoundedVec::try_from(node) {
                Ok(node) => bounded.push(node),
                Err(node) => {
                    let trie_nodes = bounded
                        .into_iter()
                        .map(BoundedVec::into_inner)
                        .chain(core::iter::once(node))
                        .chain(nodes)
                        .collect();
                    return Err(unchanged(trie_nodes));
                }
            }
        }
        match BoundedVec::try_from(bounded) {
            Ok(trie_nodes) => Ok(Self {
                session,
                trie_nodes,
                validator_count,
            }),
            Err(bounded) => Err(unchanged(
                bounded.into_iter().map(BoundedVec::into_inner).collect(),
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sp_runtime::traits::OpaqueKeys;

    fn proof(nodes: Vec<Vec<u8>>) -> MembershipProof {
        MembershipProof {
            session: 7,
            trie_nodes: nodes,
            validator_count: 50,
        }
    }

    /// The figures the bounds come to today: a change in a key type's size,
    /// the account type or the authority cap moves them, and this test names
    /// the new figures for review.
    #[test]
    fn bounds_come_from_the_session_keys() {
        assert_eq!(
            [
                MAX_RAW_SESSION_KEY,
                MAX_TRIE_KEY,
                MAX_TRIE_VALUE,
                MAX_TRIE_LEAVES,
                MAX_PROOF_NODES,
                MAX_PROOF_NODE_BYTES,
                MAX_PROOF_BYTES
            ],
            [929, 935, 35, 192, 383, 1_511, 205_716]
        );
        println!(
            "raw key {MAX_RAW_SESSION_KEY} B, trie key {MAX_TRIE_KEY} B, value \
             {MAX_TRIE_VALUE} B; {MAX_PROOF_NODES} nodes of at most {MAX_PROOF_NODE_BYTES} B, \
             {MAX_PROOF_BYTES} B in all"
        );
    }

    /// The trie's key types are the ones the bounds count, and every raw key
    /// fits `MAX_RAW_SESSION_KEY`.
    #[test]
    fn session_key_types_are_counted() {
        // The type `historical` builds the trie from, not `SessionKeys` itself.
        let ids = <Runtime as pallet_session::Config>::Keys::key_ids();
        assert_eq!(ids.len() as u32, SESSION_KEY_TYPES);
        assert_eq!(
            ids,
            [sp_consensus_babe::KEY_TYPE, sp_consensus_grandpa::KEY_TYPE]
        );
        assert_eq!(<AccountId as ByteArray>::LEN, 32);
    }

    /// The identification leaf's value, `(account, identification)`, fits
    /// `MAX_TRIE_VALUE` only because the configured converter,
    /// `DefaultExposureOf`, gives every current validator a default `Exposure`.
    /// A converter returning a real exposure (stakes, nominators) would
    /// outgrow it, and this test fails: the state records each validator's
    /// bonded stake as its exposure in the active era, as staking does after
    /// an election, so only a default-exposure converter passes.
    #[test]
    fn identification_is_a_default_exposure() {
        use sp_runtime::traits::Convert;
        type FullIdentificationOf =
            <Runtime as pallet_session::historical::Config>::FullIdentificationOf;

        super::super::validator_onboarding::tests::ext().execute_with(|| {
            let validators = pallet_session::Validators::<Runtime>::get();
            assert!(!validators.is_empty());
            pallet_staking::ActiveEra::<Runtime>::put(pallet_staking::ActiveEraInfo {
                index: 0,
                start: None,
            });
            for who in &validators {
                let stake = pallet_staking::Ledger::<Runtime>::get(who)
                    .expect("a genesis validator is bonded")
                    .active;
                assert!(stake > 0);
                pallet_staking::ErasStakersOverview::<Runtime>::insert(
                    0,
                    who,
                    sp_staking::PagedExposureMetadata {
                        total: stake,
                        own: stake,
                        nominator_count: 0,
                        page_count: 0,
                    },
                );
            }
            for who in validators {
                let identification = FullIdentificationOf::convert(who.clone())
                    .expect("a current validator is identified");
                assert_eq!(identification, sp_staking::Exposure::default());
                assert_eq!(identification.encode().len() as u32, DEFAULT_EXPOSURE_BYTES);
                assert_eq!((who, identification).encode().len() as u32, MAX_TRIE_VALUE);
            }
        });
    }

    /// An in-bound proof encodes byte-for-byte as a `MembershipProof`, decodes
    /// as either, and converts both ways unchanged.
    #[test]
    fn in_bound_proofs_encode_as_membership_proofs() {
        let cases = [
            proof(vec![]),
            proof(vec![vec![1, 2, 3], vec![0xff; 600]]),
            proof(vec![vec![9; MAX_PROOF_NODE_BYTES as usize]]),
            proof(
                (0..MAX_PROOF_NODES)
                    .map(|i| i.to_le_bytes().to_vec())
                    .collect(),
            ),
        ];
        for plain in cases {
            let bounded = BoundedMembershipProof::try_from(plain.clone()).unwrap();
            assert_eq!(bounded.encode(), plain.encode());
            assert_eq!(
                BoundedMembershipProof::decode(&mut &plain.encode()[..]).unwrap(),
                bounded
            );
            assert_eq!(MembershipProof::from(bounded.clone()), plain);
            assert_eq!(bounded.session(), 7);
            assert_eq!(bounded.validator_count(), 50);
        }
    }

    /// One node over the count, or one byte over the node size, fails both
    /// decode and conversion.
    #[test]
    fn out_of_bound_proofs_fail_to_decode() {
        let too_many = proof(
            (0..=MAX_PROOF_NODES)
                .map(|i| i.to_le_bytes().to_vec())
                .collect(),
        );
        // The oversized node sits between in-bound ones, so a conversion that
        // dropped or reordered nodes on the way back would show.
        let too_big = proof(vec![
            vec![1],
            vec![9; MAX_PROOF_NODE_BYTES as usize + 1],
            vec![2, 3],
        ]);
        for plain in [too_many, too_big] {
            assert!(BoundedMembershipProof::decode(&mut &plain.encode()[..]).is_err());
            assert_eq!(BoundedMembershipProof::try_from(plain.clone()), Err(plain));
        }
    }

    /// The count is rejected from the length prefix alone: a proof claiming
    /// 458,753 nodes with none present fails without reading any.
    #[test]
    fn an_oversized_count_fails_before_any_node() {
        let mut bytes = 7u32.encode();
        bytes.extend(codec::Compact(458_753u32).encode());
        bytes.extend(50u32.encode());
        let err = BoundedMembershipProof::decode(&mut &bytes[..]).unwrap_err();
        assert!(
            err.to_string().contains("BoundedVec exceeds its limit"),
            "{err}"
        );
    }
}

/// `prove` names the bound a generated proof is over, in a `warn` log line.
#[cfg(test)]
mod over_bound_log {
    use super::*;
    use core::cell::RefCell;

    std::thread_local! {
        static LINES: RefCell<Vec<(log::Level, String, String)>> = const { RefCell::new(Vec::new()) };
    }

    /// Collects this module's log records per thread, so parallel tests don't
    /// mix and other tests' logging is not kept.
    struct Collector;
    impl log::Log for Collector {
        fn enabled(&self, metadata: &log::Metadata) -> bool {
            metadata.target() == LOG_TARGET
        }
        fn log(&self, record: &log::Record) {
            if !self.enabled(record.metadata()) {
                return;
            }
            LINES.with(|lines| {
                lines.borrow_mut().push((
                    record.level(),
                    record.target().into(),
                    record.args().to_string(),
                ))
            });
        }
        fn flush(&self) {}
    }
    static COLLECTOR: Collector = Collector;

    fn proof(nodes: Vec<Vec<u8>>) -> MembershipProof {
        MembershipProof {
            session: 3,
            trie_nodes: nodes,
            validator_count: MAX_SESSION_VALIDATORS,
        }
    }

    fn warnings_for(proof: MembershipProof) -> (bool, Vec<String>) {
        // Another test may have installed it already; either way it is ours.
        let _ = log::set_logger(&COLLECTOR);
        log::set_max_level(log::LevelFilter::Warn);
        LINES.with(|lines| lines.borrow_mut().clear());
        let kept = prove_or_warn(sp_consensus_grandpa::KEY_TYPE, Some(proof)).is_some();
        let lines = LINES.with(|lines| lines.borrow_mut().drain(..).collect::<Vec<_>>());
        let warnings = lines
            .into_iter()
            .filter(|(level, target, _)| *level == log::Level::Warn && target == LOG_TARGET)
            .map(|(_, _, line)| line)
            .collect();
        (kept, warnings)
    }

    #[test]
    fn each_bound_is_named_in_a_warning() {
        let node = MAX_PROOF_NODE_BYTES as usize;
        // 137 full-size nodes: in bounds for decode, 1,291 B over the total.
        let over_total = vec![vec![0u8; node]; 137];
        let cases = [
            (
                vec![vec![1u8]; MAX_PROOF_NODES as usize + 1],
                OverBound::NodeCount(384),
                "node count: 384 nodes, bound 383",
            ),
            (
                vec![vec![1u8], vec![2u8; node + 1]],
                OverBound::NodeBytes(1_512),
                "node size: a 1512 B node, bound 1511 B",
            ),
            (
                over_total,
                OverBound::TotalBytes(207_007),
                "total size: 207007 B, bound 205716 B",
            ),
        ];
        for (nodes, over, text) in cases {
            assert_eq!(bound(proof(nodes.clone())), Err(over));
            let (kept, warnings) = warnings_for(proof(nodes));
            assert!(!kept);
            assert_eq!(warnings.len(), 1, "{warnings:?}");
            assert!(warnings[0].contains(text), "{}", warnings[0]);
            assert!(
                warnings[0].contains("dropping a generated"),
                "{}",
                warnings[0]
            );
        }
    }

    /// In-bound proofs, and no proof at all (an unknown key), log nothing.
    #[test]
    fn kept_proofs_and_unknown_keys_do_not_warn() {
        let at_total = {
            let node = MAX_PROOF_NODE_BYTES as usize;
            let mut nodes = vec![vec![0u8; node]; MAX_PROOF_BYTES as usize / node];
            nodes.push(vec![0u8; MAX_PROOF_BYTES as usize % node]);
            nodes
        };
        for nodes in [vec![vec![1u8, 2, 3]], at_total] {
            let (kept, warnings) = warnings_for(proof(nodes));
            assert!(kept);
            assert!(warnings.is_empty(), "{warnings:?}");
        }
        let _ = log::set_logger(&COLLECTOR);
        log::set_max_level(log::LevelFilter::Warn);
        LINES.with(|lines| lines.borrow_mut().clear());
        assert!(prove_or_warn(sp_consensus_grandpa::KEY_TYPE, None).is_none());
        assert!(LINES.with(|lines| lines.borrow().is_empty()));
    }
}

/// The total-bytes guard: its predicate at the exact boundary
/// (claude_reviewer's `reviewer_total_bound_is_exact`, adopted), and both
/// proof systems applying it before any storage read. A rejected result alone
/// cannot show the guard ran: `Historical` also rejects every over-total proof,
/// after rebuilding the trie and hashing every node.
#[cfg(test)]
mod total_guard {
    use super::*;
    use crate::configs::slashing::{ActiveBabeKeyOwner, GrandpaKeyOwner};

    /// A decodable proof whose nodes total `total` bytes: full-size nodes,
    /// then the remainder.
    fn proof_of(total: usize) -> BoundedMembershipProof {
        let full = MAX_PROOF_NODE_BYTES as usize;
        let mut nodes = Vec::new();
        let mut left = total;
        while left > 0 {
            let len = left.min(full);
            nodes.push(BoundedVec::try_from(vec![0u8; len]).unwrap());
            left -= len;
        }
        BoundedMembershipProof {
            session: 0,
            trie_nodes: BoundedVec::try_from(nodes).unwrap(),
            validator_count: MAX_SESSION_VALIDATORS,
        }
    }

    #[test]
    fn the_total_bound_is_exact() {
        let at = proof_of(MAX_PROOF_BYTES as usize);
        assert_eq!(at.node_bytes(), MAX_PROOF_BYTES as usize);
        assert!(
            at.within_total_bound(),
            "a proof at MAX_PROOF_BYTES is in bound"
        );
        assert!(!proof_of(MAX_PROOF_BYTES as usize + 1).within_total_bound());
        // mythos's case: 137 full-size nodes, 207,007 B.
        let full_137 = proof_of(137 * MAX_PROOF_NODE_BYTES as usize);
        assert_eq!(
            (full_137.trie_nodes.len(), full_137.node_bytes()),
            (137, 207_007)
        );
        assert!(!full_137.within_total_bound());
        let largest = proof_of((MAX_PROOF_NODES * MAX_PROOF_NODE_BYTES) as usize);
        assert_eq!(largest.trie_nodes.len(), MAX_PROOF_NODES as usize);
        assert!(
            !largest.within_total_bound(),
            "the largest decodable proof is rejected"
        );
        sp_io::TestExternalities::new_empty().execute_with(|| {
            let key = (sp_consensus_babe::KEY_TYPE, vec![0u8; 1]);
            assert!(ActiveBabeKeyOwner::check_proof(key, largest.clone()).is_none());
            let key = (sp_consensus_grandpa::KEY_TYPE, vec![0u8; 1]);
            assert!(GrandpaKeyOwner::check_proof(key, largest).is_none());
        });
    }

    /// Both systems reject an over-total proof before reading any storage, so
    /// `Historical` never runs for it. The reads go through a recording
    /// backend: the guard's rejection records nothing, while a bogus in-bound
    /// proof, the control, reads state on its way to being rejected.
    #[test]
    fn over_total_proofs_are_rejected_before_any_read() {
        let mut ext = super::super::validator_onboarding::tests::ext();
        ext.commit_all().unwrap();
        let over = proof_of(MAX_PROOF_BYTES as usize + 1);
        let within = proof_of(MAX_PROOF_BYTES as usize);
        let babe = (sp_consensus_babe::KEY_TYPE, vec![0u8; 1]);
        let grandpa = (sp_consensus_grandpa::KEY_TYPE, vec![0u8; 1]);
        let checks: [(&str, Box<dyn Fn(BoundedMembershipProof) -> bool>); 2] = [
            (
                "BABE",
                Box::new(|proof| ActiveBabeKeyOwner::check_proof(babe.clone(), proof).is_some()),
            ),
            (
                "GRANDPA",
                Box::new(|proof| GrandpaKeyOwner::check_proof(grandpa.clone(), proof).is_some()),
            ),
        ];
        for (system, check) in checks {
            let (accepted, reads) = ext.execute_and_prove(|| check(over.clone()));
            assert!(!accepted);
            assert!(reads.is_empty(), "{system}: an over-total proof read state");
            let (accepted, reads) = ext.execute_and_prove(|| check(within.clone()));
            assert!(!accepted);
            assert!(
                !reads.is_empty(),
                "{system}: the in-bound control read nothing"
            );
        }
    }
}

/// Real proofs at the 64-validator cap with hybrid-size keys, generated and
/// checked through the configured proof systems (claude_reviewer's probe,
/// adopted in E2b). Each shape pins its worst proof exactly, so a change in
/// the SDK's trie format shows up here, and prints its margins to the bounds.
#[cfg(test)]
mod real_proofs {
    use super::*;
    use crate::configs::slashing::{ActiveBabeKeyOwner, GrandpaKeyOwner};
    use frame_support::WeakBoundedVec;
    use pallet_session::historical::IdentificationTuple;

    /// The most nodes, the largest node and the largest total over a set of
    /// proofs.
    type Worst = (usize, usize, usize);

    fn bytes(seed: u32, len: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(len + 32);
        let mut counter = 0u32;
        while out.len() < len {
            out.extend(sp_core::hashing::blake2_256(&(seed, counter).encode()));
            counter += 1;
        }
        out.truncate(len);
        out
    }

    fn babe_len() -> usize {
        <sp_consensus_babe::AuthorityId as ByteArray>::LEN
    }

    fn grandpa_len() -> usize {
        <sp_consensus_grandpa::AuthorityId as ByteArray>::LEN
    }

    /// Proves `key` through `S` and checks the proof: it converts (`prove`
    /// would return `None` otherwise), encodes as `Historical`'s own proof,
    /// decodes back as the bounded type, is within the total bound, and `S`
    /// accepts it for `owner`.
    fn check_through<S>(key: (KeyTypeId, Vec<u8>), owner: &AccountId) -> Worst
    where
        S: KeyOwnerProofSystem<
            (KeyTypeId, Vec<u8>),
            Proof = BoundedMembershipProof,
            IdentificationTuple = IdentificationTuple<Runtime>,
        >,
    {
        let plain = crate::Historical::prove(key.clone()).expect("every session key is provable");
        let bounded = S::prove(key.clone()).expect("a real proof is within the bounds");
        assert_eq!(bounded.encode(), plain.encode());
        assert_eq!(
            BoundedMembershipProof::decode(&mut &plain.encode()[..]).unwrap(),
            bounded
        );
        assert_eq!(bounded.validator_count, MAX_SESSION_VALIDATORS);
        assert!(bounded.within_total_bound());
        let worst = (
            bounded.trie_nodes.len(),
            bounded
                .trie_nodes
                .iter()
                .map(|node| node.len())
                .max()
                .unwrap_or(0),
            bounded.node_bytes(),
        );
        let (identified, _) = S::check_proof(key, bounded).expect("the proof system accepts it");
        assert_eq!(&identified, owner);
        worst
    }

    /// Seats 64 validators with these raw keys in the current session (BABE
    /// authorities in session order) and proves every key of both types.
    fn prove_all(name: &str, babe: Vec<Vec<u8>>, grandpa: Vec<Vec<u8>>) -> Worst {
        sp_io::TestExternalities::new_empty().execute_with(|| {
            assert_eq!(babe.len() as u32, MAX_SESSION_VALIDATORS);
            let validators: Vec<AccountId> = (0..MAX_SESSION_VALIDATORS)
                .map(|i| AccountId::from(sp_core::hashing::blake2_256(&(7u8, i).encode())))
                .collect();
            let mut authorities = Vec::new();
            for (i, who) in validators.iter().enumerate() {
                let keys = crate::SessionKeys {
                    babe: sp_consensus_babe::AuthorityId::from_slice(&babe[i]).unwrap(),
                    grandpa: sp_consensus_grandpa::AuthorityId::from_slice(&grandpa[i]).unwrap(),
                };
                authorities.push((keys.babe.clone(), 1));
                pallet_session::NextKeys::<Runtime>::insert(
                    who,
                    crate::BoxedSessionKeys::from(keys),
                );
            }
            pallet_session::Validators::<Runtime>::put(validators.clone());
            pallet_babe::Authorities::<Runtime>::put(
                WeakBoundedVec::try_from(authorities).unwrap(),
            );
            let mut worst = (0, 0, 0);
            for (i, who) in validators.iter().enumerate() {
                for proof in [
                    check_through::<ActiveBabeKeyOwner>(
                        (sp_consensus_babe::KEY_TYPE, babe[i].clone()),
                        who,
                    ),
                    check_through::<GrandpaKeyOwner>(
                        (sp_consensus_grandpa::KEY_TYPE, grandpa[i].clone()),
                        who,
                    ),
                ] {
                    worst = (
                        worst.0.max(proof.0),
                        worst.1.max(proof.1),
                        worst.2.max(proof.2),
                    );
                }
            }
            let (nodes, node, total) = worst;
            println!(
                "{name}: {nodes} nodes ({} under {MAX_PROOF_NODES}), largest node {node} B \
                 ({} under {MAX_PROOF_NODE_BYTES}), largest proof {total} B ({} under \
                 {MAX_PROOF_BYTES})",
                MAX_PROOF_NODES as usize - nodes,
                MAX_PROOF_NODE_BYTES as usize - node,
                MAX_PROOF_BYTES as usize - total,
            );
            worst
        })
    }

    #[test]
    fn random_hybrid_keys_at_the_cap() {
        let n = MAX_SESSION_VALIDATORS;
        let worst = prove_all(
            "random keys",
            (0..n).map(|i| bytes(i, babe_len())).collect(),
            (0..n).map(|i| bytes(10_000 + i, grandpa_len())).collect(),
        );
        assert_eq!(worst, (8, 943, 2_622));
    }

    /// Every key of a type shares all but its last two bytes, then fans out
    /// 16 ways (high nibble), then 4 ways (low nibble), then a two-nibble leaf:
    /// a branch with the longest partial key and 16 hashed children, the
    /// largest node a 64-validator trie can hold. It sits 40 B under
    /// `MAX_PROOF_NODE_BYTES`.
    #[test]
    fn long_shared_prefix_then_full_fanout() {
        let shape = |seed: u32, len: usize| -> Vec<Vec<u8>> {
            let prefix = bytes(seed, len - 2);
            (0..MAX_SESSION_VALIDATORS)
                .map(|i| {
                    let mut key = prefix.clone();
                    key.push((((i % 16) as u8) << 4) | (i / 16) as u8);
                    key.push(bytes(seed + 1 + i, 1)[0]);
                    key
                })
                .collect()
        };
        let worst = prove_all(
            "long prefix, fan-out",
            shape(1, babe_len()),
            shape(500, grandpa_len()),
        );
        assert_eq!(worst, (6, 1_471, 2_314));
    }

    /// A comb: key `i` differs from a base key only at raw nibble 29 × `i`, so
    /// the trie is a chain of 63 branches, the deepest path 64 keys can make.
    #[test]
    fn comb_of_63_branches() {
        let shape = |seed: u32, len: usize| -> Vec<Vec<u8>> {
            let base = bytes(seed, len);
            (0..MAX_SESSION_VALIDATORS as usize)
                .map(|i| {
                    let mut key = base.clone();
                    let nibble = 29 * i;
                    key[nibble / 2] ^= if nibble % 2 == 0 { 0x80 } else { 0x08 };
                    key
                })
                .collect()
        };
        let worst = prove_all("comb", shape(3, babe_len()), shape(700, grandpa_len()));
        assert_eq!(worst, (68, 943, 6_064));
    }

    /// A comb whose branches also fan out: 15 keys leave the chain at each of
    /// four depths and 4 at a fifth, with long partial keys between them.
    #[test]
    fn fanout_comb() {
        let shape = |seed: u32, len: usize| -> Vec<Vec<u8>> {
            let base = bytes(seed, len);
            (0..MAX_SESSION_VALIDATORS as usize)
                .map(|i| {
                    let mut key = base.clone();
                    let level = i / 15;
                    let nibble = 400 * level + 10;
                    let value = (i % 15 + 1) as u8;
                    key[nibble / 2] ^= if nibble % 2 == 0 { value << 4 } else { value };
                    key
                })
                .collect()
        };
        let worst = prove_all(
            "fan-out comb",
            shape(5, babe_len()),
            shape(900, grandpa_len()),
        );
        assert_eq!(worst, (10, 937, 4_016));
    }
}
