//! The `pallet_session` benchmark fixture matches its generator (Hacken WP2 F-2026-20514).
//!
//! The runtime's unit tests (`session_benchmarking::tests`) check that the fixture's proofs
//! pass `set_keys` and that a corrupted proof fails it.

#[path = "support/session_bench_fixture.rs"]
mod session_bench_fixture_support;

#[test]
fn checked_in_session_bench_fixture_matches_generator() {
    assert_eq!(
        include_str!("../src/session_benchmarking/fixture.rs"),
        session_bench_fixture_support::render(),
        "regenerate with `cargo run -p quip-protocol-runtime --example \
         generate_session_bench_fixture -- --write` and copy it to runtime-testnet"
    );
}
