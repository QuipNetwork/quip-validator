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
        SecretStringError::InvalidPhrase => "it is not a valid BIP-39 mnemonic",
        SecretStringError::InvalidPassword => "the password is not valid",
        SecretStringError::InvalidSeed => "the seed is not valid",
        SecretStringError::InvalidSeedLength => "the seed has the wrong length",
        SecretStringError::InvalidPath => "the derivation path is not valid",
    }
}
