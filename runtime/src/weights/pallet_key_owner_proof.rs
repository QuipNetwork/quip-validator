//! Weights for `pallet_key_owner_proof` (GregoAI 006).
//!
//! BENCHMARK-PLACEHOLDER: not measured yet. These are deliberately high
//! stand-ins, written by hand in the shape `scripts/run-benchmarks.sh`
//! generates (`.maintain/frame-weight-template.hbs`), until the reference
//! machine's `benchmark-weights` job replaces this file with measured weights.
//! The release gate (`check-weights-staleness.sh --placeholders-only`) refuses
//! it until then. No figure here was timed.
//!
//! Every function charges the same placeholder:
//! - ref_time 25 ms, far above anything a 64-validator trie rebuild should
//!   cost, so an unmeasured check never undercharges;
//! - proof_size 329,236 B: the proof's bound, `MAX_PROOF_BYTES` (205,716 B),
//!   plus 64 `Session::NextKeys` reads at their largest, each a 72-byte
//!   storage key and a 1,858-byte pair of hybrid keys (1,930 B). A test checks
//!   this against the types.

#![cfg_attr(rustfmt, rustfmt_skip)]
#![allow(unused_parens)]
#![allow(unused_imports)]
#![allow(missing_docs)]
#![allow(dead_code)]

use frame_support::{traits::Get, weights::{Weight, constants::RocksDbWeight}};
use core::marker::PhantomData;

/// Weight functions needed for `pallet_key_owner_proof`.
pub trait WeightInfo {
	fn check_proof_babe_random() -> Weight;
	fn check_proof_babe_comb() -> Weight;
	fn check_proof_grandpa_random() -> Weight;
	fn check_proof_grandpa_comb() -> Weight;
	fn check_proof_babe_random_padded() -> Weight;
	fn check_proof_babe_comb_padded() -> Weight;
	fn check_proof_grandpa_random_padded() -> Weight;
	fn check_proof_grandpa_comb_padded() -> Weight;
}

/// Weights for `pallet_key_owner_proof` using the Substrate node and recommended hardware.
pub struct SubstrateWeight<T>(PhantomData<T>);
impl<T: frame_system::Config> WeightInfo for SubstrateWeight<T> {
	// BENCHMARK-PLACEHOLDER: 25 ms, 329,236 B.
	fn check_proof_babe_random() -> Weight {
		Weight::from_parts(25_000_000_000, 329_236)
	}
	// BENCHMARK-PLACEHOLDER: 25 ms, 329,236 B.
	fn check_proof_babe_comb() -> Weight {
		Weight::from_parts(25_000_000_000, 329_236)
	}
	// BENCHMARK-PLACEHOLDER: 25 ms, 329,236 B.
	fn check_proof_grandpa_random() -> Weight {
		Weight::from_parts(25_000_000_000, 329_236)
	}
	// BENCHMARK-PLACEHOLDER: 25 ms, 329,236 B.
	fn check_proof_grandpa_comb() -> Weight {
		Weight::from_parts(25_000_000_000, 329_236)
	}
	// BENCHMARK-PLACEHOLDER: 25 ms, 329,236 B.
	fn check_proof_babe_random_padded() -> Weight {
		Weight::from_parts(25_000_000_000, 329_236)
	}
	// BENCHMARK-PLACEHOLDER: 25 ms, 329,236 B.
	fn check_proof_babe_comb_padded() -> Weight {
		Weight::from_parts(25_000_000_000, 329_236)
	}
	// BENCHMARK-PLACEHOLDER: 25 ms, 329,236 B.
	fn check_proof_grandpa_random_padded() -> Weight {
		Weight::from_parts(25_000_000_000, 329_236)
	}
	// BENCHMARK-PLACEHOLDER: 25 ms, 329,236 B.
	fn check_proof_grandpa_comb_padded() -> Weight {
		Weight::from_parts(25_000_000_000, 329_236)
	}
}

// For backwards compatibility and tests.
impl WeightInfo for () {
	// BENCHMARK-PLACEHOLDER: 25 ms, 329,236 B.
	fn check_proof_babe_random() -> Weight {
		Weight::from_parts(25_000_000_000, 329_236)
	}
	// BENCHMARK-PLACEHOLDER: 25 ms, 329,236 B.
	fn check_proof_babe_comb() -> Weight {
		Weight::from_parts(25_000_000_000, 329_236)
	}
	// BENCHMARK-PLACEHOLDER: 25 ms, 329,236 B.
	fn check_proof_grandpa_random() -> Weight {
		Weight::from_parts(25_000_000_000, 329_236)
	}
	// BENCHMARK-PLACEHOLDER: 25 ms, 329,236 B.
	fn check_proof_grandpa_comb() -> Weight {
		Weight::from_parts(25_000_000_000, 329_236)
	}
	// BENCHMARK-PLACEHOLDER: 25 ms, 329,236 B.
	fn check_proof_babe_random_padded() -> Weight {
		Weight::from_parts(25_000_000_000, 329_236)
	}
	// BENCHMARK-PLACEHOLDER: 25 ms, 329,236 B.
	fn check_proof_babe_comb_padded() -> Weight {
		Weight::from_parts(25_000_000_000, 329_236)
	}
	// BENCHMARK-PLACEHOLDER: 25 ms, 329,236 B.
	fn check_proof_grandpa_random_padded() -> Weight {
		Weight::from_parts(25_000_000_000, 329_236)
	}
	// BENCHMARK-PLACEHOLDER: 25 ms, 329,236 B.
	fn check_proof_grandpa_comb_padded() -> Weight {
		Weight::from_parts(25_000_000_000, 329_236)
	}
}
