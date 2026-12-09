#![cfg_attr(not(feature = "std"), no_std)]

//! Pure transaction/account identity helpers for Quip's hybrid signer.
//!
//! This crate is intentionally bytes-oriented:
//! - it derives compact 32-byte account ids from hybrid public bytes
//! - it signs raw payload bytes with the H4 suite
//! - it encodes/decodes the runtime signature envelope as raw bytes
//!
//! The H4 suite itself (the `sr25519 + FN-DSA-512` keygen / sign / verify logic,
//! message framing, and seed derivation) is **not** reimplemented here. It uses
//! the shared, `sp`-free [`pqhybridsign::composite_delta`] implementation
//! with [`pqhybridsign::SrFn512`], which the runtime wrapper also uses — so browser
//! and runtime signing remain byte-identical by construction.
//!
//! What stays quip-specific and lives here: account-id derivation
//! (`quip-account-v1`), the SCALE transaction-signature envelope, and the
//! BIP39 / secret-URI → master-seed helpers. None of those exist in the shared
//! crate.
//!
//! It does not depend on runtime traits, `sp_core`, or `sp_io`.

extern crate alloc;

use alloc::vec::Vec;

use bip39::{Language, Mnemonic};
use blake2::digest::{Update, VariableOutput};
use blake2::Blake2bVar;
use codec::{Decode, DecodeWithMemTracking, Encode};
use pqhybridsign::composite_delta;
use pqhybridsign::suite::DeltaSuite;
use pqhybridsign::{SrFn512, MIN_FALCON512_SIG_LEN};
use zeroize::Zeroize;

const MASTER_SEED_LEN: usize = 32;
const CLASSICAL_SIGNATURE_LEN: usize = 64;
/// The sr25519 half at the front of an H4 public key.
const CLASSICAL_PUBLIC_LEN: usize = 32;
const DELTA_LEN: usize = 1;
const MIN_HYBRID_SIGNATURE_LEN: usize = CLASSICAL_SIGNATURE_LEN + DELTA_LEN + MIN_FALCON512_SIG_LEN;

/// Serialized H4 public-key length in bytes.
pub const HYBRID_PUBLIC_LEN: usize = SrFn512::PUBLIC_KEY_LEN;
/// Maximum serialized H4 signature length in bytes.
pub const HYBRID_SIGNATURE_LEN: usize = SrFn512::MAX_SIGNATURE_LEN;
/// Serialized H4 secret-key length in bytes.
pub const HYBRID_SECRET_LEN: usize = SrFn512::SECRET_KEY_LEN;
/// Fixed length of derived Quip account ids.
pub const ACCOUNT_ID_LEN: usize = 32;

/// Domain separator for account-id derivation from the hybrid public key.
pub const ACCOUNT_ID_DOMAIN: &[u8] = b"quip-account-v1";

/// Domain separator used by Substrate's ordinary hybrid `Pair::sign` path.
///
/// This must stay byte-for-byte aligned with the Polkadot SDK wrapper so
/// browser and Python transaction signatures verify in the runtime. It is
/// deliberately distinct from the hybrid VRF binding label.
pub const SUBSTRATE_PAIR_SIGNATURE_CONTEXT: &[u8] = b"quip/substrate-pair-signature/v1";

/// Error returned by byte-level hybrid transaction crypto helpers.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum HybridTxCryptoError {
    InvalidLength {
        expected: usize,
        actual: usize,
    },
    InvalidPublicKey,
    InvalidSecretKey,
    InvalidSeed,
    SigningFailed,
    /// The BIP39 phrase was not a valid English mnemonic.
    InvalidMnemonic,
    /// The secret URI contained `/`-prefixed derivation junctions, which the
    /// browser signer intentionally does not support.
    UnsupportedDerivationPath,
    /// The `///password` part of the secret URI contains a line feed (`\n`, so
    /// also `\r\n`), which sp-core's `AddressUri` refuses.
    InvalidPassword,
}

pub type HybridResult<T> = core::result::Result<T, HybridTxCryptoError>;

fn exact_array<const N: usize>(bytes: &[u8]) -> HybridResult<[u8; N]> {
    bytes
        .try_into()
        .map_err(|_| HybridTxCryptoError::InvalidLength {
            expected: N,
            actual: bytes.len(),
        })
}

fn signature_wire_len(signature: &[u8; HYBRID_SIGNATURE_LEN]) -> usize {
    MIN_HYBRID_SIGNATURE_LEN + usize::from(signature[CLASSICAL_SIGNATURE_LEN])
}

fn validate_signature_padding(signature: &[u8; HYBRID_SIGNATURE_LEN]) -> HybridResult<usize> {
    let wire_len = signature_wire_len(signature);
    if signature[wire_len..].iter().any(|byte| *byte != 0) {
        return Err(HybridTxCryptoError::InvalidLength {
            expected: wire_len,
            actual: HYBRID_SIGNATURE_LEN,
        });
    }
    Ok(wire_len)
}

/// G-002 (GregoAI wp-2): the sr25519 half of an H4 public key must not be the
/// Ristretto identity.
///
/// For `A = identity`, schnorrkel's check `R == s·B - k·A` becomes `R == s·B`,
/// so `R = B, s = 1` verifies every message without a secret, and the
/// post-quantum half signs a message that depends only on the suite label,
/// context and payload. Such a key is post-quantum only while it claims to be
/// hybrid. Ristretto is a prime-order group and its encoding is canonical, so
/// the identity is the only degenerate point and `[0; 32]` its only encoding.
/// Every other encoding schnorrkel rejects is refused by the suite's verify.
/// This matches the SDK fork's `sr25519_public_is_valid` (quip crypto-core
/// `suite/classical_key.rs`).
fn classical_public_is_valid(public: &[u8; HYBRID_PUBLIC_LEN]) -> bool {
    public[..CLASSICAL_PUBLIC_LEN] != [0u8; CLASSICAL_PUBLIC_LEN]
}

/// Bytes-level transaction signature envelope.
#[derive(Clone, Debug, Eq, PartialEq, Hash, Encode, Decode, DecodeWithMemTracking)]
pub struct HybridTxSignatureBytes {
    pub public: [u8; HYBRID_PUBLIC_LEN],
    pub signature: [u8; HYBRID_SIGNATURE_LEN],
}

impl HybridTxSignatureBytes {
    /// Creates a bytes-level envelope after validating the input lengths and encodings.
    pub fn new(public: &[u8], signature: &[u8]) -> HybridResult<Self> {
        let public = exact_array(public)?;
        let signature = exact_array(signature)?;
        validate_signature_padding(&signature)?;

        Ok(Self { public, signature })
    }

    /// Returns the derived compact account id for the embedded public key.
    pub fn derived_account_id(&self) -> [u8; ACCOUNT_ID_LEN] {
        account_id_from_public_array(&self.public)
    }

    /// Verifies the embedded signature against the provided raw message bytes.
    ///
    /// A public key whose sr25519 half is the Ristretto identity is refused
    /// (G-002), as the SDK fork's `Public::to_suite_public` refuses it.
    pub fn verify(&self, message: &[u8]) -> bool {
        if !classical_public_is_valid(&self.public) {
            return false;
        }
        let Ok(wire_len) = validate_signature_padding(&self.signature) else {
            return false;
        };
        composite_delta::verify::<SrFn512>(
            &self.public,
            message,
            SUBSTRATE_PAIR_SIGNATURE_CONTEXT,
            &self.signature[..wire_len],
        )
    }

    /// SCALE-encodes the bytes-level envelope.
    pub fn encode_envelope(&self) -> Vec<u8> {
        self.encode()
    }

    /// Decodes a SCALE-encoded bytes-level envelope.
    pub fn decode_envelope(bytes: &[u8]) -> HybridResult<Self> {
        // The envelope is exactly a public key and a padded signature. SCALE decodes both from
        // the front and would ignore trailing bytes, so an off-chain caller could treat a padded
        // envelope as valid (Hacken WP2 F-2026-20515).
        let expected = HYBRID_PUBLIC_LEN + HYBRID_SIGNATURE_LEN;
        if bytes.len() != expected {
            return Err(HybridTxCryptoError::InvalidLength {
                expected,
                actual: bytes.len(),
            });
        }
        let decoded =
            Self::decode(&mut &bytes[..]).map_err(|_| HybridTxCryptoError::InvalidLength {
                expected: HYBRID_PUBLIC_LEN + HYBRID_SIGNATURE_LEN,
                actual: bytes.len(),
            })?;
        Self::new(&decoded.public, &decoded.signature)
    }
}

/// Derives the compact Quip account id from serialized H4 public bytes, refusing bytes that
/// are not an H4 public key (Hacken WP2 F-2026-20516): the input must be exactly
/// `HYBRID_PUBLIC_LEN` (929) bytes, its sr25519 half must decode (and not be the identity,
/// #11's rule) and its FN-DSA-512 half must decode. Before, any input was hashed into an
/// account id that no key controls.
pub fn account_id_from_public_bytes(public: &[u8]) -> HybridResult<[u8; ACCOUNT_ID_LEN]> {
    let public: &[u8; HYBRID_PUBLIC_LEN] = exact_array_ref(public)?;
    if !public_key_halves_decode(public) {
        return Err(HybridTxCryptoError::InvalidPublicKey);
    }
    Ok(account_id_from_public_array(public))
}

fn exact_array_ref<const N: usize>(bytes: &[u8]) -> HybridResult<&[u8; N]> {
    bytes
        .try_into()
        .map_err(|_| HybridTxCryptoError::InvalidLength {
            expected: N,
            actual: bytes.len(),
        })
}

/// Whether both halves of an H4 public key decode, with the same crates and versions
/// `pqhybridsign` links (`schnorrkel` 0.11.5, `fn-dsa` 0.4.0).
fn public_key_halves_decode(public: &[u8; HYBRID_PUBLIC_LEN]) -> bool {
    use fn_dsa::VerifyingKey as _;
    let (classical, pq) = public.split_at(CLASSICAL_PUBLIC_LEN);
    // The Ristretto identity has exactly one encoding, 32 zero bytes.
    let identity = classical.iter().all(|byte| *byte == 0);
    !identity
        && schnorrkel::PublicKey::from_bytes(classical).is_ok()
        && fn_dsa::VerifyingKey512::decode(pq).is_some()
}

/// The account id of an already-parsed H4 public key (the typed path: runtime signers,
/// envelopes, signer handles). Infallible and byte-identical to the checked byte-level API.
pub fn account_id_from_public_array(public: &[u8; HYBRID_PUBLIC_LEN]) -> [u8; ACCOUNT_ID_LEN] {
    let mut hasher = Blake2bVar::new(ACCOUNT_ID_LEN).expect("32-byte Blake2 output is valid");
    hasher.update(ACCOUNT_ID_DOMAIN);
    hasher.update(public);

    let mut out = [0u8; ACCOUNT_ID_LEN];
    hasher
        .finalize_variable(&mut out)
        .expect("output length matches buffer");
    out
}

/// Derives serialized H4 public bytes from a 32-byte H4 master seed.
pub fn public_key_from_seed(seed: &[u8]) -> HybridResult<[u8; HYBRID_PUBLIC_LEN]> {
    let seed = exact_array::<MASTER_SEED_LEN>(seed)?;
    let mut secret = [0u8; HYBRID_SECRET_LEN];
    let mut public = [0u8; HYBRID_PUBLIC_LEN];
    let result = composite_delta::keypair_from_seed::<SrFn512>(&seed, &mut secret, &mut public)
        .map_err(|_| HybridTxCryptoError::InvalidSeed);
    secret.zeroize();
    result.map(|()| public)
}

/// Derives the 32-byte H4 master seed from a limited secret URI.
///
/// This mirrors the supported subset of substrate's `Pair::from_string`:
///
/// - a `0x`-prefixed 64-digit hex string is used directly as the master seed;
/// - otherwise the input is an English BIP39 phrase, optionally followed by
///   `///<password>`.
///
/// Derivation junctions (`//hard`, `/soft`) and the leading-`/` dev-phrase
/// shortcut are intentionally **not** supported: a `/` outside the `///`
/// password separator is rejected rather than silently ignored, so an imported
/// account can never derive to an address the runtime would not recognize.
pub fn master_seed_from_secret_uri(uri: &str) -> HybridResult<[u8; MASTER_SEED_LEN]> {
    let (phrase, password) = match uri.split_once("///") {
        Some((phrase, password)) => (phrase, Some(password)),
        None => (uri, None),
    };
    // The password follows sp-core's `AddressUri` (Hacken WP2 F-2026-20513): it runs to the end
    // of the string and must not contain a line feed, so a trailing `\n` or `\r\n` is refused
    // instead of silently deriving a different account. A lone `\r` is accepted, as upstream,
    // so the node and the signers stay in parity. The phrase keeps its trimming.
    if password.is_some_and(|password| password.contains('\n')) {
        return Err(HybridTxCryptoError::InvalidPassword);
    }
    let phrase = phrase.trim();

    // A raw seed is `0x` (lower-case prefix, as `AddressUri`) and 64 hex digits of either case.
    if let Some(hex) = phrase.strip_prefix("0x") {
        return decode_seed_hex(hex);
    }
    if phrase.starts_with("0X") {
        return Err(HybridTxCryptoError::InvalidSeed);
    }

    if phrase.contains('/') {
        return Err(HybridTxCryptoError::UnsupportedDerivationPath);
    }

    master_seed_from_mnemonic(phrase, password)
}

/// Derives the 32-byte H4 master seed from an English BIP39 phrase.
///
/// This matches substrate's `Pair::from_phrase`: the mnemonic entropy is run
/// through `substrate_bip39::seed_from_entropy` (PBKDF2-HMAC-SHA512, salt
/// `"mnemonic" || password`, 2048 rounds) and the first 32 bytes of the 64-byte
/// output are taken as the master seed.
pub fn master_seed_from_mnemonic(
    phrase: &str,
    password: Option<&str>,
) -> HybridResult<[u8; MASTER_SEED_LEN]> {
    // `parse_in_normalized` expects already-NFKD input and, unlike `parse_in`,
    // does not pull in `unicode-normalization`. English BIP39 words are
    // lowercase ASCII (always NFKD) and NFKD never changes case, so this yields
    // the same entropy as substrate's `parse_in` for every valid English
    // mnemonic.
    let mnemonic = Mnemonic::parse_in_normalized(Language::English, phrase)
        .map_err(|_| HybridTxCryptoError::InvalidMnemonic)?;
    let (entropy, entropy_len) = mnemonic.to_entropy_array();

    let mut big_seed =
        substrate_bip39::seed_from_entropy(&entropy[..entropy_len], password.unwrap_or(""))
            .map_err(|_| HybridTxCryptoError::InvalidMnemonic)?;

    let mut seed = [0u8; MASTER_SEED_LEN];
    seed.copy_from_slice(&big_seed[..MASTER_SEED_LEN]);
    big_seed.zeroize();

    Ok(seed)
}

/// Decodes a 64-digit hex string into a 32-byte master seed.
fn decode_seed_hex(hex: &str) -> HybridResult<[u8; MASTER_SEED_LEN]> {
    if hex.len() != MASTER_SEED_LEN * 2 {
        return Err(HybridTxCryptoError::InvalidSeed);
    }

    let mut seed = [0u8; MASTER_SEED_LEN];
    for (index, byte) in seed.iter_mut().enumerate() {
        let hi = hex_digit(hex.as_bytes()[index * 2])?;
        let lo = hex_digit(hex.as_bytes()[index * 2 + 1])?;
        *byte = (hi << 4) | lo;
    }

    Ok(seed)
}

fn hex_digit(ch: u8) -> HybridResult<u8> {
    match ch {
        b'0'..=b'9' => Ok(ch - b'0'),
        b'a'..=b'f' => Ok(ch - b'a' + 10),
        b'A'..=b'F' => Ok(ch - b'A' + 10),
        _ => Err(HybridTxCryptoError::InvalidSeed),
    }
}

/// Signs raw payload bytes with a 32-byte H4 master seed and returns the bytes-level envelope.
///
/// # Payload contract
///
/// `payload` is signed **exactly as given** — this function performs no hashing
/// and no length check. Two caller obligations follow:
///
/// - **H4 domain separation is intrinsic; do NOT pre-apply it.** The H4 scheme
///   frames every message internally as
///   `0x01 ‖ "hybrid-sr25519-falcon512-v1\0" ‖ len(ctx) ‖ ctx ‖ msg` before
///   hashing/signing, using [`SUBSTRATE_PAIR_SIGNATURE_CONTEXT`] as `ctx`.
///   Browser, runtime, and Python all go through the same core, so they agree
///   byte-for-byte. Callers pass the unframed payload; pre-applying the prefix
///   or context yourself would double-frame and the runtime would reject the
///   signature.
/// - **The Substrate >256-byte rule is the caller's job.** Substrate signs
///   `SignedPayload::using_encoded`, which substitutes `blake2_256(payload)`
///   for the raw bytes whenever the SCALE-encoded payload exceeds 256 bytes.
///   That is an extrinsic convention, not part of H4, so this function does not
///   apply it. A caller that hands a >256-byte extrinsic payload here verbatim
///   gets a signature the runtime silently rejects. Use [`sign_extrinsic_payload`] for
///   extrinsic payloads; this function is raw-message signing.
pub fn sign_payload_from_seed(seed: &[u8], payload: &[u8]) -> HybridResult<HybridTxSignatureBytes> {
    let seed = exact_array::<MASTER_SEED_LEN>(seed)?;
    let mut secret = [0u8; HYBRID_SECRET_LEN];
    let mut public = [0u8; HYBRID_PUBLIC_LEN];
    if composite_delta::keypair_from_seed::<SrFn512>(&seed, &mut secret, &mut public).is_err() {
        secret.zeroize();
        return Err(HybridTxCryptoError::InvalidSeed);
    }
    let result = sign_payload_with_arrays(&secret, &public, payload);
    secret.zeroize();
    result
}

/// Substrate's `SignedPayload::using_encoded` threshold: an encoded payload longer than this is
/// signed as its `blake2_256` hash.
const MAX_UNHASHED_PAYLOAD_LEN: usize = 256;

/// The bytes the runtime verifies a transaction signature over: the SCALE-encoded payload,
/// or its `blake2_256` hash when it is longer than [`MAX_UNHASHED_PAYLOAD_LEN`].
fn extrinsic_message(payload: &[u8]) -> Vec<u8> {
    if payload.len() <= MAX_UNHASHED_PAYLOAD_LEN {
        return payload.to_vec();
    }
    let mut hasher = Blake2bVar::new(32).expect("32-byte Blake2 output is valid");
    hasher.update(payload);
    let mut digest = [0u8; 32];
    hasher
        .finalize_variable(&mut digest)
        .expect("output length matches buffer");
    digest.to_vec()
}

/// Signs a SCALE-encoded extrinsic payload the way the runtime verifies it: `blake2_256` above
/// 256 bytes, verbatim otherwise (Hacken WP2 F-2026-20584). The rule lives here, once, for the
/// WASM signer, the Python signer and `quip-signer`'s provider.
pub fn sign_extrinsic_payload(seed: &[u8], payload: &[u8]) -> HybridResult<HybridTxSignatureBytes> {
    sign_payload_from_seed(seed, &extrinsic_message(payload))
}

/// Verifies an envelope over a SCALE-encoded extrinsic payload with the same rule as
/// [`sign_extrinsic_payload`].
pub fn verify_extrinsic_envelope(envelope: &HybridTxSignatureBytes, payload: &[u8]) -> bool {
    envelope.verify(&extrinsic_message(payload))
}

fn sign_payload_with_arrays(
    secret: &[u8; HYBRID_SECRET_LEN],
    public: &[u8; HYBRID_PUBLIC_LEN],
    payload: &[u8],
) -> HybridResult<HybridTxSignatureBytes> {
    let mut signature = [0u8; HYBRID_SIGNATURE_LEN];
    let wire_len = composite_delta::sign_deterministic::<SrFn512>(
        secret,
        payload,
        SUBSTRATE_PAIR_SIGNATURE_CONTEXT,
        b"",
        &mut signature,
    )
    .map_err(|_| HybridTxCryptoError::SigningFailed)?;
    if wire_len != signature_wire_len(&signature) {
        return Err(HybridTxCryptoError::SigningFailed);
    }
    HybridTxSignatureBytes::new(public, &signature)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_id_domain_is_pinned() {
        assert_eq!(ACCOUNT_ID_DOMAIN, b"quip-account-v1");
    }

    #[test]
    fn substrate_pair_signature_context_is_pinned() {
        assert_eq!(
            SUBSTRATE_PAIR_SIGNATURE_CONTEXT,
            b"quip/substrate-pair-signature/v1"
        );
    }

    #[test]
    fn same_public_key_derives_same_account_id() {
        let public = public_key_from_seed(&[1u8; 32]).unwrap();
        let first = account_id_from_public_bytes(public.as_ref()).unwrap();
        let second = account_id_from_public_bytes(public.as_ref()).unwrap();

        assert_eq!(first, second);
    }

    /// Bytes that are not an H4 public key get no account id (Hacken WP2 F-2026-20516).
    #[test]
    fn account_id_refuses_bytes_that_are_not_a_hybrid_key() {
        let valid = public_key_from_seed(&[1u8; 32]).unwrap();
        let mut bad_pq = valid;
        bad_pq[CLASSICAL_PUBLIC_LEN] = 0; // FN-DSA-512 header byte
        let mut identity = valid;
        identity[..CLASSICAL_PUBLIC_LEN].fill(0);
        let mut not_a_point = valid;
        not_a_point[..CLASSICAL_PUBLIC_LEN].fill(0xff);
        for (label, bytes) in [
            ("empty", alloc::vec![]),
            ("32 bytes", alloc::vec![7u8; 32]),
            ("928 bytes", valid[..HYBRID_PUBLIC_LEN - 1].to_vec()),
            ("929 bytes, FN-DSA half does not decode", bad_pq.to_vec()),
            ("929 bytes, sr25519 identity", identity.to_vec()),
            ("929 bytes, sr25519 half not a point", not_a_point.to_vec()),
        ] {
            assert!(account_id_from_public_bytes(&bytes).is_err(), "{label}");
        }
    }

    /// The checked API and the typed path give the same account id (vector: seed [1; 32]).
    #[test]
    fn checked_and_typed_account_ids_are_byte_identical() {
        let public = public_key_from_seed(&[1u8; 32]).unwrap();
        assert_eq!(
            account_id_from_public_bytes(&public).unwrap(),
            account_id_from_public_array(&public)
        );
    }

    #[test]
    fn different_public_keys_derive_different_account_ids() {
        let alice = public_key_from_seed(&[1u8; 32]).unwrap();
        let bob = public_key_from_seed(&[2u8; 32]).unwrap();

        assert_ne!(
            account_id_from_public_bytes(alice.as_ref()).unwrap(),
            account_id_from_public_bytes(bob.as_ref()).unwrap()
        );
    }

    #[test]
    fn sign_and_verify_roundtrip() {
        let envelope = sign_payload_from_seed(&[7u8; 32], b"quip-message").unwrap();
        assert!(envelope.verify(b"quip-message"));
        assert!(!envelope.verify(b"wrong-message"));
    }

    #[test]
    fn public_key_from_seed_matches_signed_envelope_public() {
        let public = public_key_from_seed(&[7u8; 32]).unwrap();
        let envelope = sign_payload_from_seed(&[7u8; 32], b"quip-message").unwrap();

        assert_eq!(public, envelope.public);
    }

    #[test]
    fn envelope_round_trips_through_scale() {
        let envelope = sign_payload_from_seed(&[9u8; 32], b"quip-message").unwrap();
        let encoded = envelope.encode_envelope();
        let decoded = HybridTxSignatureBytes::decode_envelope(&encoded).unwrap();

        assert_eq!(decoded, envelope);
        assert!(decoded.verify(b"quip-message"));
    }

    #[test]
    fn envelope_decode_rejects_empty_bytes() {
        assert!(HybridTxSignatureBytes::decode_envelope(&[]).is_err());
    }

    #[test]
    fn tampered_signature_rejects() {
        let mut envelope = sign_payload_from_seed(&[11u8; 32], b"quip-message").unwrap();
        envelope.signature[envelope.signature.len() / 2] ^= 0xFF;

        assert!(!envelope.verify(b"quip-message"));
    }

    /// The compressed Ristretto basepoint `B`.
    const RISTRETTO_BASEPOINT: &str =
        "e2f2ae0a6abc4e71a884a961c500515f58e30b6aa582dd8db6a65945e08d2d76";

    /// An honest envelope with its sr25519 half replaced by the identity and
    /// the classical signature by the secret-free forgery `R = B, s = 1`
    /// (schnorrkel's marker bit set).
    fn identity_half_forgery(message: &[u8]) -> HybridTxSignatureBytes {
        let mut forged = sign_payload_from_seed(&[7u8; 32], message).unwrap();
        forged.public[..CLASSICAL_PUBLIC_LEN].fill(0);
        for (index, byte) in forged.signature[..32].iter_mut().enumerate() {
            *byte = u8::from_str_radix(&RISTRETTO_BASEPOINT[2 * index..2 * index + 2], 16).unwrap();
        }
        forged.signature[32..CLASSICAL_SIGNATURE_LEN].fill(0);
        forged.signature[32] = 1;
        forged.signature[CLASSICAL_SIGNATURE_LEN - 1] |= 0x80;
        forged
    }

    /// The forgery is real: the suite's own verify accepts it, so the G-002
    /// check in `verify` is what refuses it.
    #[test]
    fn the_identity_half_forgery_passes_the_bare_suite_verify() {
        let forged = identity_half_forgery(b"quip-message");
        let wire_len = validate_signature_padding(&forged.signature).unwrap();
        assert!(composite_delta::verify::<SrFn512>(
            &forged.public,
            b"quip-message",
            SUBSTRATE_PAIR_SIGNATURE_CONTEXT,
            &forged.signature[..wire_len],
        ));
    }

    #[test]
    fn verify_refuses_the_sr25519_identity_half() {
        let forged = identity_half_forgery(b"quip-message");
        assert!(!forged.verify(b"quip-message"));
        // Decoding the envelope does not bypass it.
        let decoded = HybridTxSignatureBytes::decode_envelope(&forged.encode_envelope()).unwrap();
        assert!(!decoded.verify(b"quip-message"));
    }

    #[test]
    fn noncanonical_signature_padding_rejects() {
        let envelope = sign_payload_from_seed(&[11u8; 32], b"quip-message").unwrap();
        let mut padded = envelope.signature;
        padded[CLASSICAL_SIGNATURE_LEN] = 0;
        assert_eq!(
            HybridTxSignatureBytes::new(&envelope.public, &padded),
            Err(HybridTxCryptoError::InvalidLength {
                expected: MIN_HYBRID_SIGNATURE_LEN,
                actual: HYBRID_SIGNATURE_LEN,
            })
        );
    }

    #[test]
    fn wrong_seed_length_rejects() {
        assert!(public_key_from_seed(&[1u8; 31]).is_err());
    }

    // Standard BIP39 test vector phrase.
    const TEST_PHRASE: &str =
        "bottom drive obey lake curtain smoke basket hold race lonely fit walk";

    #[test]
    fn mnemonic_seed_is_deterministic() {
        let first = master_seed_from_mnemonic(TEST_PHRASE, None).unwrap();
        let second = master_seed_from_mnemonic(TEST_PHRASE, None).unwrap();

        assert_eq!(first, second);
    }

    #[test]
    fn mnemonic_password_changes_seed() {
        let no_password = master_seed_from_mnemonic(TEST_PHRASE, None).unwrap();
        let with_password = master_seed_from_mnemonic(TEST_PHRASE, Some("hunter2")).unwrap();

        assert_ne!(no_password, with_password);
    }

    #[test]
    fn secret_uri_password_matches_explicit_password() {
        let split =
            master_seed_from_secret_uri(&alloc::format!("{TEST_PHRASE}///hunter2")).unwrap();
        let explicit = master_seed_from_mnemonic(TEST_PHRASE, Some("hunter2")).unwrap();

        assert_eq!(split, explicit);
    }

    #[test]
    fn secret_uri_accepts_hex_seed() {
        let seed = master_seed_from_secret_uri(
            "0x0707070707070707070707070707070707070707070707070707070707070707",
        )
        .unwrap();

        assert_eq!(seed, [7u8; MASTER_SEED_LEN]);
    }

    #[test]
    fn secret_uri_refuses_a_line_feed_in_the_password() {
        for suffix in ["\n", "\r\n", "\nmore"] {
            assert_eq!(
                master_seed_from_secret_uri(&alloc::format!("{TEST_PHRASE}///hunter2{suffix}")),
                Err(HybridTxCryptoError::InvalidPassword),
                "{suffix:?}"
            );
        }
    }

    #[test]
    fn secret_uri_accepts_a_lone_carriage_return_in_the_password_as_upstream() {
        let uri = alloc::format!("{TEST_PHRASE}///hunter2\r");
        assert_eq!(
            master_seed_from_secret_uri(&uri),
            master_seed_from_mnemonic(TEST_PHRASE, Some("hunter2\r"))
        );
    }

    #[test]
    fn secret_uri_refuses_an_upper_case_hex_prefix() {
        assert_eq!(
            master_seed_from_secret_uri(
                "0X0707070707070707070707070707070707070707070707070707070707070707",
            ),
            Err(HybridTxCryptoError::InvalidSeed)
        );
    }

    #[test]
    fn secret_uri_accepts_upper_case_hex_digits() {
        let seed = master_seed_from_secret_uri(
            "0xABABABABABABABABABABABABABABABABABABABABABABABABABABABABABABABAB",
        )
        .unwrap();
        assert_eq!(seed, [0xab; MASTER_SEED_LEN]);
    }

    #[test]
    fn a_phrase_with_a_trailing_newline_and_no_password_still_derives_its_account() {
        assert_eq!(
            master_seed_from_secret_uri(&alloc::format!("{TEST_PHRASE}\n")),
            master_seed_from_secret_uri(TEST_PHRASE)
        );
    }

    #[test]
    fn secret_uri_rejects_derivation_junctions() {
        assert_eq!(
            master_seed_from_secret_uri(&alloc::format!("{TEST_PHRASE}//0")),
            Err(HybridTxCryptoError::UnsupportedDerivationPath)
        );
    }

    #[test]
    fn secret_uri_rejects_invalid_phrase() {
        assert_eq!(
            master_seed_from_secret_uri("not a real mnemonic phrase at all"),
            Err(HybridTxCryptoError::InvalidMnemonic)
        );
    }

    #[test]
    fn an_envelope_with_a_trailing_byte_is_refused() {
        let seed = master_seed_from_mnemonic(TEST_PHRASE, None).unwrap();
        let envelope = sign_payload_from_seed(&seed, b"quip-message").unwrap();
        let mut bytes = envelope.encode();
        assert!(HybridTxSignatureBytes::decode_envelope(&bytes).is_ok());
        bytes.push(0);
        assert_eq!(
            HybridTxSignatureBytes::decode_envelope(&bytes),
            Err(HybridTxCryptoError::InvalidLength {
                expected: HYBRID_PUBLIC_LEN + HYBRID_SIGNATURE_LEN,
                actual: HYBRID_PUBLIC_LEN + HYBRID_SIGNATURE_LEN + 1,
            })
        );
    }

    /// The extrinsic rule: verbatim up to 256 bytes, `blake2_256` above (Hacken WP2
    /// F-2026-20584).
    #[test]
    fn extrinsic_signing_applies_the_signed_payload_rule() {
        let seed = master_seed_from_mnemonic(TEST_PHRASE, None).unwrap();
        for length in [1usize, 255, 256] {
            let payload = alloc::vec![7u8; length];
            let extrinsic = sign_extrinsic_payload(&seed, &payload).unwrap();
            assert_eq!(
                extrinsic,
                sign_payload_from_seed(&seed, &payload).unwrap(),
                "{length}"
            );
            assert!(verify_extrinsic_envelope(&extrinsic, &payload));
        }
        for length in [257usize, 4096] {
            let payload = alloc::vec![7u8; length];
            let extrinsic = sign_extrinsic_payload(&seed, &payload).unwrap();
            let mut hasher = Blake2bVar::new(32).unwrap();
            hasher.update(&payload);
            let mut digest = [0u8; 32];
            hasher.finalize_variable(&mut digest).unwrap();
            assert_eq!(
                extrinsic,
                sign_payload_from_seed(&seed, &digest).unwrap(),
                "{length}"
            );
            assert!(verify_extrinsic_envelope(&extrinsic, &payload));
            assert!(
                !extrinsic.verify(&payload),
                "{length}: the raw bytes are not what is signed"
            );
        }
    }

    #[test]
    fn mnemonic_seed_signs_and_verifies() {
        let seed = master_seed_from_mnemonic(TEST_PHRASE, None).unwrap();
        let envelope = sign_payload_from_seed(&seed, b"quip-message").unwrap();

        assert!(envelope.verify(b"quip-message"));
    }
}
