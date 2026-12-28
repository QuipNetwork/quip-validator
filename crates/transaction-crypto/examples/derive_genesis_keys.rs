//! Derive hybrid genesis public material (BABE, GRANDPA, TX account) from a
//! single seed URI. Use this to produce the per-operator public bytes that get
//! committed into a regenerated `quip_testnet` genesis preset.
//!
//! For a relaunch, prefer the node's `quip-network-node key derive-genesis`: it
//! generates the mnemonic into a mode-600 file, takes the keystore password from
//! a file, and prints TOML for `runtime/src/relaunch-inputs.toml`. Both derive
//! the same keys.
//!
//! Generate a fresh BIP39 mnemonic with:
//!     ./target/release/quip-network-node key generate
//! Save the phrase in a private file, then read it through stdin:
//!     cd crates/transaction-crypto
//!     cargo run --example derive_genesis_keys --features std -- - < /path/to/mnemonic
//!
//! The URI you feed in is the secret. Never paste it into commits or chat —
//! only the printed `*_pub` / `tx_account_*` lines are safe to share.
//!
//! Derivation is the node's (pqhybridsign 0.2.0). A phrase gives each key's two
//! halves on separate paths: the classical half is the Substrate key of the
//! same secret URI (sr25519 for BABE, H4; ed25519 for GRANDPA, H2), as `subkey`
//! derives it, and the post-quantum half is the QUIP HD v1 seed at
//! `m/0x514E'/<level>'/20049'/0'/<index>'` (levels `0x402` and `0x202`,
//! provisional). Hard junctions apply to the classical half as in Substrate
//! (soft junctions are refused) and pick the post-quantum index: none is 0,
//! one canonical number below 2^31 is that index, and any other path is a
//! hash of its chain codes. `///password`
//! is both the Substrate password and the BIP39 passphrase. A `0x` + 64-hex
//! root seed is split by the library, and `0x` + 128 hex digits is the two
//! component seeds. Keys derived by an earlier binary differ for the same
//! phrase.
//!
//! If the validator's keystore has a password, derive with it here as
//! `"<mnemonic>///<keystore password>"`, and insert the bare mnemonic with the
//! node's `--password` option: the keystore re-derives with its password on
//! every start, so genesis must hold the same keys. Two caveats:
//!
//! - `--password-filename` is read verbatim, including a trailing newline, and
//!   a SURI password cannot contain a newline. So `"<mnemonic>///<pw>"` never
//!   matches a password file that ends in one. Write the file with
//!   `printf '%s' "$pw" > file`, or use `--password` or
//!   `--password-interactive`.
//! - The `tx_account_*` printed here comes from the BABE key derived with
//!   `///<pw>`. To control that account from the browser or Python signer,
//!   enter `"<mnemonic>///<pw>"` there too; the bare mnemonic gives a
//!   different account.

use codec::Encode;
use quip_crypto_primitives::substrate::{ed25519_fndsa512, sr25519_fndsa512};
use quip_transaction_crypto::account_id_from_public;
use sp_core::{
    crypto::{SecretStringError, Ss58Codec},
    Pair as _,
};
use std::{io::Read, process::ExitCode};
use zeroize::Zeroizing;

fn hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push_str(&format!("{:02x}", b));
    }
    s
}

fn run() -> Result<(), String> {
    let arg = Zeroizing::new(
        std::env::args()
            .nth(1)
            .ok_or("usage: derive_genesis_keys <SEED-URI|->")?,
    );
    let mut input = Zeroizing::new(String::new());
    let uri = if *arg == "-" {
        std::io::stdin()
            .read_to_string(&mut input)
            .map_err(|_| "could not read SURI from stdin")?;
        input
            .strip_suffix("\r\n")
            .or_else(|| input.strip_suffix('\n'))
            .unwrap_or(&input)
    } else {
        arg.as_str()
    };

    // An empty phrase would silently derive the public development key (Hacken WP2 F-2026-0444).
    check_phrase(uri)?;

    // Reject a bad SURI with a fixed reason from the shared table. `SecretStringError`'s Debug
    // and Display can carry the whole input (the mnemonic), so they are never printed (Hacken
    // WP2 F-2026-20493).
    let babe_pub = sr25519_fndsa512::Pair::from_string(uri, None)
        .map_err(|e| invalid_suri("hybrid-babe-h444", &e))?
        .public();
    let grandpa_pub = ed25519_fndsa512::Pair::from_string(uri, None)
        .map_err(|e| invalid_suri("hybrid-grandpa-h244", &e))?
        .public();
    let tx_account = account_id_from_public(&babe_pub);

    println!("# Submit these public values back to the release coordinator.");
    println!("# Keep the URI you fed in offline — never share it.");
    println!();
    println!("babe_pub        = 0x{}", hex(babe_pub.as_ref()));
    println!("grandpa_pub     = 0x{}", hex(grandpa_pub.as_ref()));
    println!("tx_account_ss58 = {}", tx_account.to_ss58check());
    println!("tx_account_hex  = 0x{}", hex(&tx_account.encode()));
    Ok(())
}

/// The shared empty-phrase check (`quip_transaction_crypto::secret_uri`).
fn check_phrase(uri: &str) -> Result<(), String> {
    quip_transaction_crypto::secret_uri::check_phrase(uri).map_err(String::from)
}

/// The error for a SURI that does not parse, with the reason from the shared fixed-wording
/// table (`quip_transaction_crypto::secret_uri`). It never shows the SURI.
fn invalid_suri(scheme: &str, error: &SecretStringError) -> String {
    format!(
        "invalid SURI for {scheme}: {}; the secret URI is not shown",
        quip_transaction_crypto::secret_uri::rejection_reason(error)
    )
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::from(2)
        }
    }
}
