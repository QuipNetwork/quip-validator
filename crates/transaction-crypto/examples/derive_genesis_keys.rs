//! Derive hybrid genesis public material (BABE, GRANDPA, TX account) from a
//! single seed URI. Use this to produce the per-operator public bytes that get
//! committed into a regenerated `quip_testnet` genesis preset.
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
//! Derivation is the node's (QUIP HD v1 since WP2 batch 1). A phrase gives the
//! BABE key at `m/0x514E'/0x400'/20049'/0'/0'` (H4) and the GRANDPA key at
//! `m/0x514E'/0x200'/20049'/0'/0'` (H2). Up to two `//` junctions select the
//! account and index levels, and `///password` is the BIP39 passphrase. A
//! `0x` + 64-hex seed is used as is. Keys derived by a binary from before QUIP
//! HD differ for the same phrase.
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
use sp_core::{crypto::Ss58Codec, Pair as _};
use std::{io::Read, process::ExitCode};
use zeroize::Zeroizing;

fn hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push_str(&format!("{:02x}", b));
    }
    s
}

fn run() -> Result<(), &'static str> {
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
    let babe_pub = sr25519_fndsa512::Pair::from_string(uri, None)
        .map_err(|_| "invalid SURI for hybrid-babe-h444")?
        .public();
    let grandpa_pub = ed25519_fndsa512::Pair::from_string(uri, None)
        .map_err(|_| "invalid SURI for hybrid-grandpa-h244")?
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

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::from(2)
        }
    }
}
