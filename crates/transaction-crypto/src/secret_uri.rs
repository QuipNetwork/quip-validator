//! Fixed-wording helpers for secret URIs (SURIs) that never echo the input.
//!
//! `SecretStringError::InvalidFormat` carries a full copy of the input (`InvalidCharacterInfo`),
//! so its `Debug` and `Display` print the mnemonic and any password (Hacken WP2 F-2026-20493).
//! Callers report a SURI problem with these fixed words instead. The node's `insert-hybrid-key`
//! and the `derive_genesis_keys` example share this one table.

use sp_core::crypto::SecretStringError;

/// Why a SURI was rejected, in fixed words. Never includes the input.
pub fn rejection_reason(error: &SecretStringError) -> &'static str {
    match error {
        SecretStringError::InvalidFormat(_) => {
            "it contains a character that is not allowed (look for quotes, a byte-order mark or a \
             line break)"
        }
        // The hybrid pairs report a character outside the phrase class as `InvalidPhrase` too,
        // since their errors carry no input (polkadot-sdk 9335d0b).
        SecretStringError::InvalidPhrase => {
            "it is not a valid BIP-39 mnemonic, or it contains a character that is not allowed \
             (look for quotes, a byte-order mark or a line break)"
        }
        SecretStringError::InvalidPassword => "the password is not valid",
        SecretStringError::InvalidSeed => "the seed is not valid",
        SecretStringError::InvalidSeedLength => "the seed has the wrong length",
        SecretStringError::InvalidPath => "the derivation path is not valid",
    }
}

/// Rejects a SURI whose text before the first `///` is empty or whitespace-only (`""`, an empty
/// or whitespace-only file, `"///pw"`). sp-core would resolve the empty phrase to the public
/// development phrase and so to the public dev key (Hacken WP2 F-2026-0444). `//Alice`,
/// `//Alice///pw` and `/x` have a phrase part and are accepted (dev use; mainnet genesis is
/// guarded by #7). The error never includes the input.
pub fn check_phrase(uri: &str) -> Result<(), &'static str> {
    let phrase = uri.split("///").next().unwrap_or_default();
    if phrase.trim().is_empty() {
        return Err("the secret URI is empty; the secret URI is not shown");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use quip_crypto_primitives::substrate::sr25519_fndsa512;
    use sp_core::Pair as _;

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

    /// Rejected SURIs whose error Debug/Display used to carry the whole input (Hacken WP2
    /// F-2026-20493). Moved here from the `derive_genesis_keys` example, whose tests
    /// `cargo test` does not run.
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
            let text = rejection_reason(&err);
            assert!(!text.is_empty());
            for word in PHRASE.split(' ').chain(["Tr0ub4dor-hunter2"]) {
                assert!(!text.contains(word), "reason echoes {word:?}: {text}");
            }
        }
    }
}
