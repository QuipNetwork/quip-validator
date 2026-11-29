//! Derive hybrid genesis public material (BABE, GRANDPA, TX account) from a
//! single seed URI. Use this to produce the per-operator public bytes that get
//! committed into a regenerated `quip_testnet` genesis preset.
//!
//! Generate a fresh BIP39 mnemonic with:
//!     ./target/release/quip-network-node key generate
//! Then feed the value printed after `Secret phrase:` as the argument here:
//!     cd crates/transaction-crypto
//!     cargo run --example derive_genesis_keys --features std -- "<mnemonic>"
//!
//! The URI you feed in is the secret. Never paste it into commits or chat —
//! only the printed `*_pub` / `tx_account_*` lines are safe to share.

use codec::Encode;
use quip_crypto_primitives::substrate::{ed25519_fndsa512, sr25519_fndsa512};
use quip_transaction_crypto::account_id_from_public;
use sp_core::{
    crypto::{SecretStringError, Ss58Codec},
    Pair as _,
};

fn hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push_str(&format!("{:02x}", b));
    }
    s
}

fn main() {
    let uri = match std::env::args().nth(1) {
        Some(s) => s,
        None => {
            eprintln!(
                "usage: cargo run --example derive_genesis_keys --features std -- <SEED-URI>\n\n\
                 generate a fresh BIP39 mnemonic with:\n\
                 \t./target/release/quip-network-node key generate\n\
                 and pass the 'Secret phrase' value as <SEED-URI>."
            );
            std::process::exit(2);
        }
    };

    // An empty phrase would silently derive the public development key (Hacken WP2 F-2026-0444).
    if let Err(reason) = check_phrase(&uri) {
        eprintln!("{reason}");
        std::process::exit(2);
    }

    // Reject a bad SURI with a fixed reason. `SecretStringError`'s Debug and Display can
    // carry the whole input (the mnemonic), so they are never printed (Hacken WP2 F-2026-20493).
    let babe = sr25519_fndsa512::Pair::from_string(&uri, None).unwrap_or_else(|e| {
        eprintln!(
            "invalid SURI for hybrid-babe-h444: {}; the secret URI is not shown",
            reason(&e)
        );
        std::process::exit(2);
    });
    let grandpa = ed25519_fndsa512::Pair::from_string(&uri, None).unwrap_or_else(|e| {
        eprintln!(
            "invalid SURI for hybrid-grandpa-h244: {}; the secret URI is not shown",
            reason(&e)
        );
        std::process::exit(2);
    });

    let babe_pub = babe.public();
    let grandpa_pub = grandpa.public();
    let tx_account = account_id_from_public(&babe_pub);

    println!("# Submit these public values back to the release coordinator.");
    println!("# Keep the URI you fed in offline — never share it.");
    println!();
    println!("babe_pub        = 0x{}", hex(babe_pub.as_ref()));
    println!("grandpa_pub     = 0x{}", hex(grandpa_pub.as_ref()));
    println!("tx_account_ss58 = {}", tx_account.to_ss58check());
    println!("tx_account_hex  = 0x{}", hex(&tx_account.encode()));
}

/// Rejects a SURI whose text before the first `///` is empty or whitespace-only. Never
/// includes the input.
fn check_phrase(uri: &str) -> Result<(), &'static str> {
    let phrase = uri.split("///").next().unwrap_or_default();
    if phrase.trim().is_empty() {
        return Err("the secret URI is empty; the secret URI is not shown");
    }
    Ok(())
}

/// The shared fixed-wording table (`quip_transaction_crypto::secret_uri`).
fn reason(error: &SecretStringError) -> &'static str {
    quip_transaction_crypto::secret_uri::rejection_reason(error)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PHRASE: &str = "bottom drive obey lake curtain smoke basket hold race lonely fit walk";

    #[test]
    fn an_empty_phrase_is_rejected_and_dev_uris_are_not() {
        for uri in ["", " ", "\n", "///pw"] {
            assert!(check_phrase(uri).is_err(), "{uri:?}");
        }
        for uri in ["//Alice", "//Alice///pw", "/x", PHRASE] {
            assert!(check_phrase(uri).is_ok(), "{uri:?}");
        }
    }

    /// Rejected SURIs whose error Debug/Display used to carry the whole input.
    #[test]
    fn rejected_suris_are_refused_without_echoing_them() {
        let rejected = [
            format!("\"{PHRASE}\""),
            format!("{PHRASE}\n"),
            format!("\u{feff}{PHRASE}"),
            format!("{PHRASE}///Tr0ub4dor-hunter2\nx"),
            "bottom drive obey lake curtain smoke basket hold race lonely fit bottom".to_owned(),
        ];
        for suri in rejected {
            let err = sr25519_fndsa512::Pair::from_string(&suri, None)
                .err()
                .expect("the SURI must be rejected");
            let text = reason(&err);
            assert!(!text.is_empty());
            for word in PHRASE.split(' ').chain(["Tr0ub4dor-hunter2"]) {
                assert!(!text.contains(word), "reason echoes {word:?}: {text}");
            }
        }
    }
}
