//! Provisional upstream `pallet_session` weights, not Quip reference-machine measurements.
//! They were measured with classical session keys and under-count the hybrid proof checks
//! in `set_keys` (Hacken WP2 F-2026-20514). The benchmark-weights job replaces this alias
//! with the runtime-style table from `session_benchmarking` and mirrors it to both runtimes.
pub type WeightInfo<T> = pallet_session::weights::SubstrateWeight<T>;
