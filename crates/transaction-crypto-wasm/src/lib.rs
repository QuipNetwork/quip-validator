//! Browser-WASM bindings for Quip transaction signing.
//!
//! The exported functions intentionally operate on hex strings. This keeps the
//! JavaScript boundary simple and mirrors the hex payloads used by polkadot-js
//! signers.

use quip_transaction_crypto_core::{
    checked_account_id_from_public, public_key_from_seed, seed_from_secret_uri_into,
    sign_extrinsic_payload as core_sign_extrinsic_payload,
    sign_payload_from_seed as core_sign_payload_from_seed,
    verify_extrinsic_envelope as core_verify_extrinsic_envelope, HybridTxSignatureBytes,
    ACCOUNT_ID_LEN, COMPONENT_SEEDS_LEN, ROOT_SEED_LEN,
};
use wasm_bindgen::prelude::*;
use zeroize::Zeroizing;

fn strip_hex_prefix(value: &str) -> &str {
    value
        .strip_prefix("0x")
        .or_else(|| value.strip_prefix("0X"))
        .unwrap_or(value)
}

fn decode_hex(name: &str, value: &str) -> Result<Vec<u8>, String> {
    hex::decode(strip_hex_prefix(value)).map_err(|error| format!("{name} must be hex: {error}"))
}

fn encode_hex(bytes: impl AsRef<[u8]>) -> String {
    let bytes = bytes.as_ref();
    let mut encoded = vec![0; 2 + bytes.len() * 2];
    encoded[..2].copy_from_slice(b"0x");
    hex::encode_to_slice(bytes, &mut encoded[2..]).expect("exact hex output length");
    String::from_utf8(encoded).expect("hex digits are ASCII")
}

/// Decodes a root seed or component seeds straight into a wiped buffer.
fn decode_seed(value: &str) -> Result<Zeroizing<Vec<u8>>, String> {
    let hex = strip_hex_prefix(value);
    let len = hex.len() / 2;
    if !hex.len().is_multiple_of(2) || (len != ROOT_SEED_LEN && len != COMPONENT_SEEDS_LEN) {
        return Err(format!(
            "seed must be {ROOT_SEED_LEN} or {COMPONENT_SEEDS_LEN} bytes encoded as hex"
        ));
    }
    let mut seed = Zeroizing::new(vec![0; len]);
    hex::decode_to_slice(hex, &mut seed[..]).map_err(|_| String::from("seed must be hex"))?;
    Ok(seed)
}

/// The core errors' `Display` carries no input, so a rejected secret URI
/// is never echoed back to the page.
fn crypto_error(context: &str, error: impl core::fmt::Display) -> String {
    format!("{context}: {error}")
}

fn public_from_seed_impl(seed_hex: &str) -> Result<String, String> {
    let seed = decode_seed(seed_hex)?;
    let public =
        public_key_from_seed(&seed).map_err(|error| crypto_error("invalid seed", error))?;

    Ok(encode_hex(public))
}

fn account_id_from_public_impl(public_hex: &str) -> Result<String, String> {
    let public = decode_hex("public", public_hex)?;

    checked_account_id_from_public(&public)
        .map(encode_hex)
        .map_err(|error| error.to_string())
}

fn seed_from_mnemonic_impl(secret_uri: &str) -> Result<String, String> {
    let mut seed = Zeroizing::new([0; COMPONENT_SEEDS_LEN]);
    seed_from_secret_uri_into(secret_uri, &mut seed)
        .map_err(|error| crypto_error("invalid secret URI", error))?;

    Ok(encode_hex(&seed[..]))
}

/// Checks the payload length from its hex before the payload is decoded.
fn check_payload_hex_len(payload: &str) -> Result<(), String> {
    quip_transaction_crypto_core::check_payload_len(strip_hex_prefix(payload).len() / 2)
        .map_err(|error| crypto_error("invalid payload", error))
}

fn sign_payload_from_seed_impl(seed_hex: &str, payload_hex: &str) -> Result<String, String> {
    check_payload_hex_len(payload_hex)?;
    let seed = decode_seed(seed_hex)?;
    let payload = decode_hex("payload", payload_hex)?;
    let envelope = core_sign_payload_from_seed(&seed, &payload)
        .map_err(|error| crypto_error("signing failed", error))?;

    Ok(encode_hex(envelope.encode_envelope()))
}

/// The extrinsic rule is applied in the core: a payload longer than 256 bytes is
/// hashed before it is signed, so no frame-length check is needed here.
fn sign_extrinsic_payload_from_seed_impl(
    seed_hex: &str,
    payload_hex: &str,
) -> Result<String, String> {
    let seed = decode_seed(seed_hex)?;
    let payload = decode_hex("payload", payload_hex)?;
    let envelope = core_sign_extrinsic_payload(&seed, &payload)
        .map_err(|error| crypto_error("signing failed", error))?;

    Ok(encode_hex(envelope.encode_envelope()))
}

fn verify_extrinsic_envelope_impl(
    payload_hex: &str,
    envelope_hex: &str,
    account_id_hex: &str,
) -> Result<bool, String> {
    let payload = decode_hex("payload", payload_hex)?;
    let envelope_bytes = decode_hex("envelope", envelope_hex)?;
    let account_id = decode_hex("accountId", account_id_hex)?;

    if account_id.len() != ACCOUNT_ID_LEN {
        return Err(String::from("accountId must decode to 32 bytes"));
    }

    let envelope = HybridTxSignatureBytes::decode_envelope(&envelope_bytes)
        .map_err(|error| crypto_error("invalid envelope", error))?;

    Ok(
        envelope.derived_account_id().as_slice() == account_id.as_slice()
            && core_verify_extrinsic_envelope(&envelope, &payload),
    )
}

fn verify_envelope_impl(
    payload_hex: &str,
    envelope_hex: &str,
    account_id_hex: &str,
) -> Result<bool, String> {
    if check_payload_hex_len(payload_hex).is_err() {
        return Ok(false);
    }
    let payload = decode_hex("payload", payload_hex)?;
    let envelope_bytes = decode_hex("envelope", envelope_hex)?;
    let account_id = decode_hex("accountId", account_id_hex)?;

    if account_id.len() != ACCOUNT_ID_LEN {
        return Err(String::from("accountId must decode to 32 bytes"));
    }

    let envelope = HybridTxSignatureBytes::decode_envelope(&envelope_bytes)
        .map_err(|error| crypto_error("invalid envelope", error))?;

    Ok(
        envelope.derived_account_id().as_slice() == account_id.as_slice()
            && envelope.verify(&payload),
    )
}

/// Derive serialized H4 public key bytes from a 32-byte root seed or 64-byte
/// component seeds.
pub fn public_from_seed(seed_hex: &str) -> Result<String, JsValue> {
    public_from_seed_impl(seed_hex).map_err(|error| JsValue::from_str(&error))
}

/// The JavaScript entry point for [`public_from_seed`]. It owns the seed hex,
/// so the copy that wasm-bindgen makes is wiped when the call returns.
#[wasm_bindgen(js_name = publicFromSeed)]
pub fn wasm_public_from_seed(seed_hex: String) -> Result<String, JsValue> {
    public_from_seed(&Zeroizing::new(seed_hex))
}

/// Derive the compact 32-byte Quip account id from serialized H4 public bytes.
#[wasm_bindgen(js_name = accountIdFromPublic)]
pub fn account_id_from_public(public_hex: &str) -> Result<String, JsValue> {
    account_id_from_public_impl(public_hex).map_err(|error| JsValue::from_str(&error))
}

/// Derive the 64-byte H4 component seeds from a limited secret URI.
///
/// Accepts a `0x`-prefixed 64-digit hex root seed, 128-digit hex component
/// seeds, or an English BIP39 phrase optionally followed by `///<password>`.
/// A phrase gives the same seeds as the node's `Pair::from_phrase`. Derivation junctions (`//`, `/`) are
/// rejected. The returned seed hex can be passed to [`public_from_seed`] and
/// [`sign_payload_from_seed`].
pub fn seed_from_mnemonic(secret_uri: &str) -> Result<String, JsValue> {
    seed_from_mnemonic_impl(secret_uri).map_err(|error| JsValue::from_str(&error))
}

/// The JavaScript entry point for [`seed_from_mnemonic`]. It wipes its copies
/// of the secret URI and of the seed hex before it returns.
#[wasm_bindgen(js_name = seedFromMnemonic)]
pub fn wasm_seed_from_mnemonic(secret_uri: String) -> Result<js_sys::JsString, JsValue> {
    let hex = Zeroizing::new(seed_from_mnemonic(&Zeroizing::new(secret_uri))?);
    // Copy into the JS result while Rust still owns, and can wipe, the hex.
    Ok(js_sys::JsString::from(hex.as_str()))
}

/// Sign SCALE-encoded transaction payload bytes and return a SCALE-encoded
/// `HybridTxSignature` envelope.
///
/// The decoded payload is signed verbatim after checking the H4 frame length,
/// with no hashing.
/// The H4 framing (suite label, public key and context) is applied
/// intrinsically by the scheme, so callers must not pre-apply it.
/// This is raw-message signing. For a SCALE-encoded extrinsic payload use
/// [`sign_extrinsic_payload_from_seed`] (`signExtrinsicPayloadFromSeed`), which applies
/// Substrate's `SignedPayload` rule (`blake2_256` above 256 bytes); the higher-level
/// `QuipSigner` (`signRaw`) uses it for `payload` requests.
pub fn sign_payload_from_seed(seed_hex: &str, payload_hex: &str) -> Result<String, JsValue> {
    sign_payload_from_seed_impl(seed_hex, payload_hex).map_err(|error| JsValue::from_str(&error))
}

/// The JavaScript entry point for [`sign_payload_from_seed`]. It owns the
/// seed hex, so the copy that wasm-bindgen makes is wiped when the call
/// returns.
#[wasm_bindgen(js_name = signPayloadFromSeed)]
pub fn wasm_sign_payload_from_seed(seed_hex: String, payload_hex: &str) -> Result<String, JsValue> {
    sign_payload_from_seed(&Zeroizing::new(seed_hex), payload_hex)
}

/// Verify a SCALE-encoded `HybridTxSignature` envelope for the given payload
/// and compact account id.
#[wasm_bindgen(js_name = verifyEnvelope)]
pub fn verify_envelope(
    payload_hex: &str,
    envelope_hex: &str,
    account_id_hex: &str,
) -> Result<bool, JsValue> {
    verify_envelope_impl(payload_hex, envelope_hex, account_id_hex)
        .map_err(|error| JsValue::from_str(&error))
}

/// Sign a SCALE-encoded extrinsic payload the way the runtime verifies it (`blake2_256` above
/// 256 bytes, verbatim otherwise) and return the SCALE-encoded envelope (Hacken WP2
/// F-2026-20584). The seed is a 32-byte root seed or 64-byte component seeds.
pub fn sign_extrinsic_payload_from_seed(
    seed_hex: &str,
    payload_hex: &str,
) -> Result<String, JsValue> {
    sign_extrinsic_payload_from_seed_impl(seed_hex, payload_hex)
        .map_err(|error| JsValue::from_str(&error))
}

/// The JavaScript entry point for [`sign_extrinsic_payload_from_seed`]. It owns
/// the seed hex, so the copy that wasm-bindgen makes is wiped when the call
/// returns.
#[wasm_bindgen(js_name = signExtrinsicPayloadFromSeed)]
pub fn wasm_sign_extrinsic_payload_from_seed(
    seed_hex: String,
    payload_hex: &str,
) -> Result<String, JsValue> {
    sign_extrinsic_payload_from_seed(&Zeroizing::new(seed_hex), payload_hex)
}

/// Verify an envelope over a SCALE-encoded extrinsic payload with the runtime's rule, and that
/// its public key derives `account_id`.
#[wasm_bindgen(js_name = verifyExtrinsicEnvelope)]
pub fn verify_extrinsic_envelope(
    payload_hex: &str,
    envelope_hex: &str,
    account_id_hex: &str,
) -> Result<bool, JsValue> {
    verify_extrinsic_envelope_impl(payload_hex, envelope_hex, account_id_hex)
        .map_err(|error| JsValue::from_str(&error))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEED_HEX: &str = "0x0707070707070707070707070707070707070707070707070707070707070707";
    const PAYLOAD_HEX: &str = "0x717569702d7369676e65722d66697874757265";

    #[test]
    fn signs_and_verifies_envelope() {
        let public = public_from_seed_impl(SEED_HEX).unwrap();
        let account = account_id_from_public_impl(&public).unwrap();
        let envelope = sign_payload_from_seed_impl(SEED_HEX, PAYLOAD_HEX).unwrap();

        assert!(verify_envelope_impl(PAYLOAD_HEX, &envelope, &account).unwrap());
        assert!(!verify_envelope_impl("0x77726f6e67", &envelope, &account).unwrap());
    }

    /// The export returns the decoder's error for a padded envelope (Hacken WP2 F-2026-20515).
    #[test]
    fn verify_envelope_refuses_a_trailing_byte() {
        let public = public_from_seed_impl(SEED_HEX).unwrap();
        let account = account_id_from_public_impl(&public).unwrap();
        let envelope = sign_payload_from_seed_impl(SEED_HEX, PAYLOAD_HEX).unwrap();
        let padded = format!("{envelope}00");
        let err = verify_envelope_impl(PAYLOAD_HEX, &padded, &account).unwrap_err();
        assert!(
            err.contains("invalid envelope") && err.contains("expected 1660 bytes, got 1661"),
            "{err}"
        );
    }

    /// Bytes that are not an H4 public key get no account id (Hacken WP2 F-2026-20516).
    #[test]
    fn account_id_refuses_bytes_that_are_not_a_hybrid_key() {
        let public = public_from_seed_impl(SEED_HEX).unwrap();
        let public = public.trim_start_matches("0x");
        let mut bad_pq = public.to_string();
        bad_pq.replace_range(64..66, "00"); // FN-DSA-512 header byte
        for (label, hex) in [
            ("empty", String::from("0x")),
            ("32 bytes", format!("0x{}", "07".repeat(32))),
            ("928 bytes", format!("0x{}", &public[..public.len() - 2])),
            (
                "929 bytes, FN-DSA half does not decode",
                format!("0x{bad_pq}"),
            ),
        ] {
            assert!(account_id_from_public_impl(&hex).is_err(), "{label}");
        }
        assert!(account_id_from_public_impl(&format!("0x{public}")).is_ok());
    }

    /// A > 256-byte payload signed with the extrinsic export verifies under the runtime rule;
    /// the raw export signs it verbatim, which the runtime rule does not accept.
    #[test]
    fn extrinsic_export_applies_the_signed_payload_rule() {
        let public = public_from_seed_impl(SEED_HEX).unwrap();
        let account = account_id_from_public_impl(&public).unwrap();
        let long = format!("0x{}", "07".repeat(300));
        let short = format!("0x{}", "07".repeat(200));

        let extrinsic = sign_extrinsic_payload_from_seed_impl(SEED_HEX, &long).unwrap();
        assert!(verify_extrinsic_envelope_impl(&long, &extrinsic, &account).unwrap());
        let raw = sign_payload_from_seed_impl(SEED_HEX, &long).unwrap();
        assert!(!verify_extrinsic_envelope_impl(&long, &raw, &account).unwrap());

        assert_eq!(
            sign_extrinsic_payload_from_seed_impl(SEED_HEX, &short).unwrap(),
            sign_payload_from_seed_impl(SEED_HEX, &short).unwrap()
        );
    }

    #[test]
    fn account_id_rejects_non_hex_public() {
        assert!(account_id_from_public_impl("not-hex").is_err());
    }

    #[test]
    fn qpa02_account_id_checks_the_supplied_h4_public_key() {
        let mut public = decode_hex("public", &public_from_seed_impl(SEED_HEX).unwrap()).unwrap();
        for prefix in [[0; 32], [0xff; 32]] {
            public[..32].copy_from_slice(&prefix);
            assert_eq!(
                account_id_from_public_impl(&encode_hex(&public)).unwrap_err(),
                "invalid hybrid public key"
            );
        }
        assert!(account_id_from_public_impl("0x00").is_err());
    }

    const TEST_PHRASE: &str =
        "bottom drive obey lake curtain smoke basket hold race lonely fit walk";

    #[test]
    fn mnemonic_derives_signable_seed() {
        let seed = seed_from_mnemonic_impl(TEST_PHRASE).unwrap();
        let public = public_from_seed_impl(&seed).unwrap();
        let account = account_id_from_public_impl(&public).unwrap();
        let envelope = sign_payload_from_seed_impl(&seed, PAYLOAD_HEX).unwrap();

        assert!(verify_envelope_impl(PAYLOAD_HEX, &envelope, &account).unwrap());
    }

    #[test]
    fn mnemonic_rejects_derivation_junctions() {
        let error = seed_from_mnemonic_impl(&format!("{TEST_PHRASE}//0")).unwrap_err();
        // The message says what the signer takes (a phrase or a 0x seed) and
        // does not echo the phrase.
        assert!(
            error.starts_with("invalid secret URI: derivation paths"),
            "{error}"
        );
        assert!(error.contains("0x"), "{error}");
        assert!(
            !error.contains("bottom") && !error.contains("walk"),
            "{error}"
        );
    }

    /// The browser signer accepts only what the node accepts. These forms were
    /// accepted before (an uppercase `0X` seed; a `///password` after a seed,
    /// which was ignored; a tab, a no-break space, a line break or a ligature
    /// in the phrase); the node refuses every one. transaction-crypto-core
    /// checks the full list.
    #[test]
    fn mnemonic_accepts_only_what_the_node_accepts() {
        let root = "2a".repeat(32);
        for uri in [
            format!("0X{root}"),
            format!("0x{root}///"),
            format!("0x{root}///pw"),
            format!("{TEST_PHRASE}///pw\nx"),
            TEST_PHRASE.replacen(' ', "\t", 1),
            TEST_PHRASE.replacen(' ', "\u{a0}", 1),
            format!("{TEST_PHRASE}\n"),
            format!("\u{feff}{TEST_PHRASE}"),
            TEST_PHRASE.replace("fit", "\u{fb01}t"),
            String::new(),
            String::from("//Alice"),
        ] {
            let error = seed_from_mnemonic_impl(&uri).expect_err(&format!("{uri:?}"));
            assert!(
                !error.contains("bottom") && !error.contains("walk"),
                "{error}"
            );
        }
    }
}
