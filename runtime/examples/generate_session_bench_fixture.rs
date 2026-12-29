//! Generates the `pallet_session` benchmark fixture (Hacken WP2 F-2026-20514, decision 24).
//!
//! ```text
//! cargo run -p quip-protocol-runtime --example generate_session_bench_fixture -- --write
//! cp runtime/src/session_benchmarking/fixture.rs runtime-testnet/src/session_benchmarking/
//! ```
//!
//! Without `--write` it prints the file. `tests/session_bench_fixture.rs` fails if the
//! checked-in file and this generator disagree.

#[path = "../tests/support/session_bench_fixture.rs"]
mod session_bench_fixture_support;

use std::{env, fs, path::PathBuf};

fn main() {
    let rendered = session_bench_fixture_support::render();

    if env::args().any(|arg| arg == "--write") {
        let path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/session_benchmarking/fixture.rs");
        fs::create_dir_all(path.parent().expect("fixture has a parent"))
            .expect("fixture directory can be created");
        fs::write(&path, rendered).expect("fixture can be written");
        println!("wrote {}", path.display());
    } else {
        print!("{rendered}");
    }
}
