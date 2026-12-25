//! Canonical family regeneration and witness checks.
//!
//! The validator never trusts miner-supplied coefficients. It rebuilds each
//! family instance from three inputs that it already holds:
//!
//! - the nonce, from [`crate::derive_nonce`]
//! - the family descriptor: family id, revision, and canonical parameter bytes
//! - the base topology, in registration order
//!
//! All generation code comes from the canonical `ising-generators` crate, so
//! the bytes match the solver-core golden vectors exactly.
//!
//! This module only regenerates and checks. It does not decide which family a
//! challenge uses. The pallet allowlist and activation steps control mining.

use alloc::vec::Vec;

use ising_generators::descriptor::{self, params_digest, Admitted, SizeBounds};
use ising_generators::family::{self, BaseTopology, SaltFault};

pub use ising_generators::codec::{CodecError, WitnessCodec};
pub use ising_generators::descriptor::{AdvertisedLimits, Contract, MAX_PARAMS_LEN};
pub use ising_generators::family::Defect;
/// The full Zephyr lattice `z(m, t)`, the base topology of every canonical
/// family. Benchmarks and tests build their fixtures from it.
pub use ising_generators::ice::topology::zephyr_lattice;
pub use ising_generators::instance::Instance;
pub use ising_generators::Code;

use crate::answer::AnswerCanonicalizer;
use crate::fixed::MilliEnergy;
use crate::validation::TopologyIndex;

/// Every family revision that the validator can regenerate.
///
/// The list is the set of canonical constructions in `ising-generators`.
/// Inclusion here does not authorize a revision for proof of work.
pub const CONTRACTS: &[Contract] = &[
    ising_generators::ice::glass::ICE_GLASS_V1,
    ising_generators::ice::twisted_dimer::TWISTED_DIMER_V1,
    ising_generators::ice::charge::CHARGED_ICE_V1,
    ising_generators::ice::fields::ICE_FIELDS_V1,
    ising_generators::routing::ROUTING_V1,
    ising_generators::polariton::POLARITON_V1,
    ising_generators::defects::DEFECTS_V1,
    ising_generators::flow::FLOW_V1,
];

/// Why a family challenge, instance, or witness is refused.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FamilyError {
    /// Admission refused the descriptor or the topology, with its stable code.
    Rejected(Code),
    /// The topology has a duplicate node, an unknown edge endpoint, or a count
    /// above `u32::MAX`.
    InvalidTopology,
    /// The nonce gives no instance: code 13 (a bound) or 14 (no instance).
    Skipped(Code),
    /// The canonical construction broke its contract for this nonce.
    GeneratorDefect(Defect),
    /// The instance was not built for this challenge.
    ForeignInstance,
    /// The witness has the wrong number of spins.
    WitnessLength { expected: usize, actual: usize },
    /// A witness entry is not `-1` or `+1`.
    InvalidSpin { index: usize, value: i8 },
    /// The witness breaks a hard constraint of the family.
    Infeasible,
    /// The energy does not fit in `i64`.
    ArithmeticOverflow,
    /// Compact witness preparation or decoding failed with its stable codec error.
    Codec(CodecError),
}

/// A family descriptor and base topology that passed admission.
///
/// Admission runs once per challenge. [`Self::regenerate`] then runs once per
/// nonce, and [`Self::verify_witness`] once per submitted witness.
///
/// Work is bounded at admission. The contract limits and `limits` cap the
/// node and edge counts of every instance, so generation and energy
/// evaluation are linear in sizes that admission has already accepted.
#[derive(Clone, Debug)]
pub struct FamilyChallenge<'a> {
    admitted: Admitted<'a>,
    topology: BaseTopology,
    bounds: SizeBounds,
}

impl<'a> FamilyChallenge<'a> {
    /// Admit a descriptor against `contracts` and build its base topology.
    ///
    /// `contracts` is the caller's allowlist, usually a subset of
    /// [`CONTRACTS`]; a family outside it is refused with code 5. `nodes` and
    /// `edges` are native ids in registration order. The order is part of the
    /// challenge: the topology order digest covers it.
    ///
    /// # Errors
    ///
    /// [`FamilyError::Rejected`] with the admission code, or
    /// [`FamilyError::InvalidTopology`].
    pub fn admit(
        contracts: &'a [Contract],
        family_id: &'a [u8],
        revision: u32,
        params: &'a [u8],
        nodes: &[u32],
        edges: &[(u32, u32)],
        limits: &AdvertisedLimits,
    ) -> Result<Self, FamilyError> {
        // The validator holds the parameter bytes itself, so the digest it
        // checks is its own.
        let admitted = descriptor::admit(
            contracts,
            family_id,
            revision,
            params,
            &params_digest(params),
        )
        .map_err(FamilyError::Rejected)?;
        let topology =
            BaseTopology::new(nodes.to_vec(), edges).map_err(|_| FamilyError::InvalidTopology)?;
        let bounds = family::admit_topology(&admitted, &topology, topology.order_digest(), limits)
            .map_err(FamilyError::Rejected)?;
        Ok(Self {
            admitted,
            topology,
            bounds,
        })
    }

    /// The descriptor digest of the admitted descriptor.
    pub fn descriptor_digest(&self) -> [u8; 32] {
        self.admitted.descriptor().digest()
    }

    /// The topology order digest of the base topology.
    pub fn topology_order_digest(&self) -> [u8; 32] {
        *self.topology.order_digest()
    }

    /// The size bounds that admission computed for every instance.
    pub fn size_bounds(&self) -> SizeBounds {
        self.bounds
    }

    /// Rebuild the canonical instance of `nonce`.
    ///
    /// The canonical generator also checks the instance layout, the size
    /// bounds, and the family metadata.
    ///
    /// # Errors
    ///
    /// [`FamilyError::Skipped`] when the nonce gives no instance, or
    /// [`FamilyError::GeneratorDefect`].
    pub fn regenerate(&self, nonce: [u8; 32]) -> Result<Instance, FamilyError> {
        family::generate_instance(&self.admitted, &self.topology, &self.bounds, nonce).map_err(
            |fault| match fault {
                SaltFault::Skip(code) => FamilyError::Skipped(code),
                SaltFault::Defect(defect) => FamilyError::GeneratorDefect(defect),
            },
        )
    }

    /// Conservative maximum compact witness bytes over every admitted nonce.
    ///
    /// Soft codecs need at most one mode bit plus one bit per spin. Hard
    /// codecs store a subset of spin bits, so the same bound covers them.
    /// Admission caps nodes at u32::MAX, making this arithmetic safe.
    pub fn max_witness_len(&self) -> u64 {
        self.bounds.nodes / 8 + 1
    }

    /// Prepare the instance's codec once, then reuse it for every witness.
    ///
    /// # Errors
    ///
    /// Returns [`FamilyError::ForeignInstance`] for another topology or
    /// descriptor, or [`FamilyError::Codec`] for invalid codec metadata.
    pub fn prepare_witness_codec(&self, instance: &Instance) -> Result<WitnessCodec, FamilyError> {
        if *instance.descriptor_digest() != self.descriptor_digest()
            || instance.topology_order_digest() != self.topology.order_digest()
        {
            return Err(FamilyError::ForeignInstance);
        }
        ising_generators::registry::prepare_witness_codec(&self.admitted, instance)
            .map_err(FamilyError::Codec)
    }

    /// Regenerate, decode compact solutions, and verify their exact energies.
    ///
    /// The admitted descriptor and topology supply all context absent from
    /// archived extrinsic bytes. Preparation runs once for the entire proof.
    /// Spins retain instance node order; energies include the instance offset.
    ///
    /// The result also carries the W1-004/W1-012 answer canonicalizer of the
    /// same regenerated instance (see [`instance_canonicalizer`]), so a caller
    /// never builds it from prover-supplied data or from a second
    /// regeneration.
    ///
    /// # Errors
    ///
    /// Returns regeneration, codec, or witness errors from this challenge.
    pub fn decode_witnesses<'b>(
        &self,
        nonce: [u8; 32],
        witnesses: impl IntoIterator<Item = &'b [u8]>,
    ) -> Result<DecodedWitnesses, FamilyError> {
        let instance = self.regenerate(nonce)?;
        let codec = self.prepare_witness_codec(&instance)?;
        let mut spins = Vec::new();
        let mut energies = Vec::new();
        for bytes in witnesses {
            let row = codec.decode(bytes).map_err(FamilyError::Codec)?;
            energies.push(self.verify_witness(&instance, &row)?);
            spins.push(row);
        }
        let canonicalizer = instance_canonicalizer(&instance)?;
        Ok(DecodedWitnesses {
            spins,
            energies,
            canonicalizer,
        })
    }

    /// Check `spins` against `instance` and return its exact energy.
    ///
    /// `spins` has one entry per instance node, in instance node order. The
    /// checks run in this order: the instance belongs to this challenge, the
    /// witness length, the spin alphabet, and the hard constraints of the
    /// family.
    ///
    /// # Errors
    ///
    /// [`FamilyError::ForeignInstance`], [`FamilyError::WitnessLength`],
    /// [`FamilyError::InvalidSpin`], [`FamilyError::Infeasible`], or
    /// [`FamilyError::ArithmeticOverflow`].
    pub fn verify_witness(
        &self,
        instance: &Instance,
        spins: &[i8],
    ) -> Result<MilliEnergy, FamilyError> {
        if *instance.descriptor_digest() != self.descriptor_digest()
            || instance.topology_order_digest() != self.topology.order_digest()
        {
            return Err(FamilyError::ForeignInstance);
        }
        check_spins(instance, spins)?;
        if !family::feasible(&self.admitted, instance, spins) {
            return Err(FamilyError::Infeasible);
        }
        instance_energy(instance, spins)
    }
}

/// The verified witnesses of one family proof, from one regeneration.
pub struct DecodedWitnesses {
    /// One `±1` row per witness, in instance node order.
    pub spins: Vec<Vec<i8>>,
    /// The exact energy of each row, offset included.
    pub energies: Vec<MilliEnergy>,
    /// The answer canonicalizer of the instance the rows were verified on.
    pub canonicalizer: AnswerCanonicalizer,
}

/// The W1-004/W1-012 answer canonicalizer for `instance`: the plain path's
/// [`AnswerCanonicalizer`] over the instance's own fields and couplings.
///
/// A spin is isolated when its field is 0 and none of its couplings is
/// non-zero, and the global flip is decided by the first coupled spin,
/// exactly as for a plain topology. Instance edges are node positions; they
/// are mapped back to node ids for the topology index.
///
/// # Errors
///
/// [`FamilyError::InvalidTopology`] when the instance does not form a
/// topology index or its field and coupling counts do not match it. Both are
/// excluded by `Instance::new`.
pub fn instance_canonicalizer(instance: &Instance) -> Result<AnswerCanonicalizer, FamilyError> {
    let node_ids = instance.node_ids();
    let node_at = |position: u32| {
        usize::try_from(position)
            .ok()
            .and_then(|p| node_ids.get(p))
            .copied()
            .ok_or(FamilyError::InvalidTopology)
    };
    let edges = instance
        .edges()
        .iter()
        .map(|&(u, v)| Ok((node_at(u)?, node_at(v)?)))
        .collect::<Result<Vec<_>, FamilyError>>()?;
    let index = TopologyIndex::new(node_ids, &edges).map_err(|_| FamilyError::InvalidTopology)?;
    AnswerCanonicalizer::new(instance.h(), instance.j(), &index)
        .map_err(|_| FamilyError::InvalidTopology)
}

/// The witness length and the `{-1, +1}` alphabet.
fn check_spins(instance: &Instance, spins: &[i8]) -> Result<(), FamilyError> {
    let expected = instance.node_ids().len();
    if spins.len() != expected {
        return Err(FamilyError::WitnessLength {
            expected,
            actual: spins.len(),
        });
    }
    match spins.iter().position(|&s| s != 1 && s != -1) {
        Some(index) => Err(FamilyError::InvalidSpin {
            index,
            value: spins[index],
        }),
        None => Ok(()),
    }
}

/// The exact energy of `spins` on `instance`, in milli, offset included.
///
/// The energy is `offset + sum(h_i s_i) + sum(J_uv s_u s_v)` with checked
/// `i64` accumulation. This function does not check hard constraints; use
/// [`FamilyChallenge::verify_witness`] for a proof.
///
/// # Errors
///
/// [`FamilyError::WitnessLength`], [`FamilyError::InvalidSpin`], or
/// [`FamilyError::ArithmeticOverflow`].
pub fn instance_energy(instance: &Instance, spins: &[i8]) -> Result<MilliEnergy, FamilyError> {
    check_spins(instance, spins)?;
    let overflow = FamilyError::ArithmeticOverflow;
    let mut energy = instance.offset_milli();
    for (&field, &spin) in instance.h().iter().zip(spins) {
        energy = energy
            .checked_add(i64::from(field) * i64::from(spin))
            .ok_or(overflow)?;
    }
    for (&(u, v), &coupling) in instance.edges().iter().zip(instance.j()) {
        // `Instance::new` guarantees every edge position is below the node
        // count, and `check_spins` fixed the witness length to that count.
        let spin_at = |position: u32| {
            usize::try_from(position)
                .ok()
                .and_then(|p| spins.get(p))
                .map(|&s| i64::from(s))
                .ok_or(overflow)
        };
        energy = energy
            .checked_add(i64::from(coupling) * spin_at(u)? * spin_at(v)?)
            .ok_or(overflow)?;
    }
    Ok(energy)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::answer::canonical_answer_row;
    use alloc::vec;
    use ising_generators::instance::{InstanceLimits, InstanceParts};

    /// Nodes 10, 20, 30, 40 (sparse ids, so a position read as an id fails),
    /// edges by position (0, 1) and (1, 2), node 40 with no field and no
    /// edge, so it is isolated.
    fn instance(h: [i32; 4], j: [i32; 2]) -> Instance {
        Instance::new(
            InstanceParts {
                descriptor_digest: [0; 32],
                topology_order_digest: [0; 32],
                nonce: None,
                node_ids: vec![10, 20, 30, 40],
                edges: vec![(0, 1), (1, 2)],
                h: h.to_vec(),
                j: j.to_vec(),
                offset_milli: 0,
                // A metadata region with zero entries.
                metadata: vec![0, 0],
            },
            &InstanceLimits::FAM_37,
            &[],
            None,
        )
        .expect("a well-formed instance")
    }

    /// The instance canonicalizer is the plain path's, over the instance's
    /// own topology: the same canonical row as `canonical_answer_row` on the
    /// equivalent plain topology, for every row.
    #[test]
    fn instance_canonicalizer_matches_the_plain_canonical_form() {
        let h = [0, 0, 0, 0];
        let j = [1_000, -1_000];
        let canonicalizer = instance_canonicalizer(&instance(h, j)).expect("canonicalizer");
        let plain = TopologyIndex::new(&[10, 20, 30, 40], &[(10, 20), (20, 30)]).expect("index");
        for mask in 0u8..16 {
            let row: Vec<i8> = (0..4)
                .map(|i| if mask & (1 << i) == 0 { -1 } else { 1 })
                .collect();
            assert_eq!(
                canonicalizer.canonical(&row).expect("row"),
                canonical_answer_row(&row, &h, &j, &plain).expect("row"),
                "{row:?}"
            );
        }
    }

    /// Isolated spin variants and global flips share a canonical form; a
    /// change in a coupled spin does not.
    #[test]
    fn instance_canonicalizer_collapses_flips_and_isolated_spins_only() {
        let canonicalizer = instance_canonicalizer(&instance([0, 0, 0, 0], [1_000, -1_000]))
            .expect("canonicalizer");
        let canonical = |row: &[i8]| canonicalizer.canonical(row).expect("row");
        let base = [1, -1, 1, 1];
        assert_eq!(
            canonical(&base),
            canonical(&[1, -1, 1, -1]),
            "isolated spin"
        );
        assert_eq!(canonical(&base), canonical(&[-1, 1, -1, -1]), "global flip");
        assert_ne!(canonical(&base), canonical(&[1, 1, 1, 1]), "coupled spin");
    }

    /// A field or a non-zero coupling makes a spin non-isolated, as on the
    /// plain path; a zero coupling does not.
    #[test]
    fn instance_canonicalizer_reads_fields_and_couplings() {
        let differs = |h: [i32; 4], j: [i32; 2], position: usize| {
            let canonicalizer = instance_canonicalizer(&instance(h, j)).expect("canonicalizer");
            let base = [1i8, 1, 1, 1];
            let mut changed = base;
            changed[position] = -1;
            canonicalizer.canonical(&base).expect("row")
                != canonicalizer.canonical(&changed).expect("row")
        };
        assert!(!differs([0, 0, 0, 0], [1_000, -1_000], 3), "isolated");
        assert!(differs([0, 0, 0, 500], [1_000, -1_000], 3), "a field");
        assert!(!differs([0, 0, 0, 0], [1_000, 0], 2), "a zero coupling");
        assert!(differs([0, 0, 0, 0], [1_000, -1_000], 2), "a coupling");
    }
}
