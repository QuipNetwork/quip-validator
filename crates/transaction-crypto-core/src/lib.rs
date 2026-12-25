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

use blake2::digest::{Update, VariableOutput};
use blake2::Blake2bVar;
use codec::{Decode, DecodeWithMemTracking, Encode};
use pqhybridsign::mnemonic::{self, HybridSuite};
use pqhybridsign::suite::DeltaSuite;
use pqhybridsign::{classical::Sr25519, component::ClassicalScheme};
use pqhybridsign::{composite_delta, derive, message};
use pqhybridsign::{SrFn512, MIN_FALCON512_SIG_LEN};
use zeroize::Zeroizing;

/// Length of a root seed, which the library splits into component seeds.
pub const ROOT_SEED_LEN: usize = 32;
/// Length of the component seeds: the sr25519 seed, then the FN-DSA-512 seed.
pub const COMPONENT_SEEDS_LEN: usize = 64;
const CLASSICAL_SIGNATURE_LEN: usize = 64;
/// The sr25519 half at the front of an H4 public key.
const CLASSICAL_PUBLIC_LEN: usize = Sr25519::PUBLIC_KEY_LEN;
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
    /// The payload and H4 framing exceed the transcript length limit.
    PayloadTooLong,
}

/// Messages carry no part of the input, so a rejected secret URI is never
/// echoed into a log or an exception.
impl core::fmt::Display for HybridTxCryptoError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::InvalidLength { expected, actual } => {
                write!(f, "expected {expected} bytes, got {actual}")
            }
            Self::InvalidPublicKey => f.write_str("invalid hybrid public key"),
            Self::InvalidSecretKey => f.write_str("invalid hybrid secret key"),
            Self::InvalidSeed => f.write_str(
                "invalid seed: expected 0x followed by 64 hex digits (a 32-byte root seed) \
                 or 128 hex digits (64 bytes of component seeds)",
            ),
            Self::SigningFailed => f.write_str("signing failed"),
            Self::InvalidMnemonic => f.write_str(
                "invalid secret phrase: expected an English BIP-39 mnemonic, optionally \
                 followed by ///password",
            ),
            Self::UnsupportedDerivationPath => f.write_str(
                "derivation paths (/ or //) are not supported here: derive the account \
                 elsewhere (for example with the node's `key inspect`) and import its 0x \
                 secret seed instead",
            ),
            Self::PayloadTooLong => f.write_str("payload exceeds the H4 transcript length limit"),
        }
    }
}

pub type HybridResult<T> = core::result::Result<T, HybridTxCryptoError>;

fn exact_array<const N: usize>(bytes: &[u8]) -> HybridResult<&[u8; N]> {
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

/// Check the H4 length and admit its sr25519 component using the pinned library.
fn check_sr25519_public(public: &[u8]) -> HybridResult<&[u8; HYBRID_PUBLIC_LEN]> {
    let key = exact_array::<HYBRID_PUBLIC_LEN>(public)?;
    if !Sr25519::public_key_is_valid(&key[..CLASSICAL_PUBLIC_LEN]) {
        return Err(HybridTxCryptoError::InvalidPublicKey);
    }
    Ok(key)
}

/// Bytes-level transaction signature envelope.
#[derive(Clone, Debug, Eq, PartialEq, Hash, Encode, Decode, DecodeWithMemTracking)]
pub struct HybridTxSignatureBytes {
    pub public: [u8; HYBRID_PUBLIC_LEN],
    pub signature: [u8; HYBRID_SIGNATURE_LEN],
}

impl HybridTxSignatureBytes {
    /// Checks field lengths and signature padding. Call `verify` before trusting the key.
    pub fn new(public: &[u8], signature: &[u8]) -> HybridResult<Self> {
        let public = *exact_array(public)?;
        let signature = *exact_array(signature)?;
        validate_signature_padding(&signature)?;

        Ok(Self { public, signature })
    }

    /// Returns the derived compact account id for the embedded public key.
    pub fn derived_account_id(&self) -> [u8; ACCOUNT_ID_LEN] {
        account_id_from_public_bytes(&self.public)
    }

    /// Verifies the embedded signature against the provided raw message bytes.
    ///
    /// A public key whose sr25519 half is the Ristretto identity is refused
    /// (G-002), as the SDK fork's `Public::to_suite_public` refuses it.
    pub fn verify(&self, message: &[u8]) -> bool {
        // Skip PQ verification for the canonical identity. The suite also checks
        // the decoded sr25519 point during signature verification.
        if self.public[..CLASSICAL_PUBLIC_LEN] == [0; CLASSICAL_PUBLIC_LEN] {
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
        let decoded =
            Self::decode(&mut &bytes[..]).map_err(|_| HybridTxCryptoError::InvalidLength {
                expected: HYBRID_PUBLIC_LEN + HYBRID_SIGNATURE_LEN,
                actual: bytes.len(),
            })?;
        Self::new(&decoded.public, &decoded.signature)
    }
}

/// Hashes the supplied bytes using the Quip account-id domain.
/// Use [`checked_account_id_from_public`] when importing an external key.
pub fn account_id_from_public_bytes(public: &[u8]) -> [u8; ACCOUNT_ID_LEN] {
    let mut hasher = Blake2bVar::new(ACCOUNT_ID_LEN).expect("32-byte Blake2 output is valid");
    hasher.update(ACCOUNT_ID_DOMAIN);
    hasher.update(public);

    let mut out = [0u8; ACCOUNT_ID_LEN];
    hasher
        .finalize_variable(&mut out)
        .expect("output length matches buffer");
    out
}

/// Fills `secret` and `public` from a 32-byte root seed or 64-byte component seeds.
///
/// This matches `Pair::from_seed_slice` in the Polkadot SDK: the library
/// splits a root seed with its suite-separated HKDF, and component seeds are
/// the sr25519 seed followed by the FN-DSA-512 seed.
fn keypair_from_seed_bytes(
    seed: &[u8],
    secret: &mut [u8; HYBRID_SECRET_LEN],
    public: &mut [u8; HYBRID_PUBLIC_LEN],
) -> HybridResult<()> {
    let result = match seed.len() {
        ROOT_SEED_LEN => {
            let root = exact_array::<ROOT_SEED_LEN>(seed)?;
            composite_delta::keypair_from_seed::<SrFn512>(root, secret, public)
        }
        COMPONENT_SEEDS_LEN => {
            let (classical, pq) = seed.split_at(ROOT_SEED_LEN);
            let classical = exact_array::<ROOT_SEED_LEN>(classical)?;
            composite_delta::keypair_from_component_seeds::<SrFn512>(classical, pq, secret, public)
        }
        actual => {
            return Err(HybridTxCryptoError::InvalidLength {
                expected: COMPONENT_SEEDS_LEN,
                actual,
            })
        }
    };
    result.map_err(|_| HybridTxCryptoError::InvalidSeed)
}

/// Derives an account id after checking the H4 length and sr25519 public key.
pub fn checked_account_id_from_public(public: &[u8]) -> HybridResult<[u8; ACCOUNT_ID_LEN]> {
    Ok(account_id_from_public_bytes(check_sr25519_public(public)?))
}

/// Derives serialized H4 public bytes from a 32-byte root seed or 64-byte component seeds.
pub fn public_key_from_seed(seed: &[u8]) -> HybridResult<[u8; HYBRID_PUBLIC_LEN]> {
    let mut secret = Zeroizing::new([0u8; HYBRID_SECRET_LEN]);
    let mut public = [0u8; HYBRID_PUBLIC_LEN];
    keypair_from_seed_bytes(seed, &mut secret, &mut public)?;
    Ok(public)
}

/// Derives the H4 component seeds from a limited secret URI.
///
/// This mirrors the supported subset of the Polkadot SDK's `Pair::from_string`:
///
/// - `0x` and 64 hex digits is a root seed, split by the library HKDF;
/// - `0x` and 128 hex digits is the two component seeds;
/// - otherwise the input is an English BIP39 phrase, optionally followed by
///   `///<password>`, as in [`seed_from_mnemonic`].
///
/// Derivation junctions (`//hard`, `/soft`) and the leading-`/` dev-phrase
/// shortcut are not supported. A `/` outside the `///` password separator is
/// rejected rather than ignored, so an imported account never derives to an
/// address that the SDK would not give for the same URI.
pub fn seed_from_secret_uri(uri: &str) -> HybridResult<Zeroizing<[u8; COMPONENT_SEEDS_LEN]>> {
    let (phrase, password) = match uri.split_once("///") {
        Some((phrase, password)) => (phrase, Some(password)),
        None => (uri, None),
    };
    let phrase = phrase.trim();

    if let Some(hex) = phrase
        .strip_prefix("0x")
        .or_else(|| phrase.strip_prefix("0X"))
    {
        return seed_from_hex(hex);
    }

    if phrase.contains('/') {
        return Err(HybridTxCryptoError::UnsupportedDerivationPath);
    }

    seed_from_mnemonic(phrase, password)
}

/// Writes the same seeds as [`seed_from_secret_uri`] into caller-owned
/// storage. On error the destination keeps its original contents.
pub fn seed_from_secret_uri_into(
    uri: &str,
    out: &mut [u8; COMPONENT_SEEDS_LEN],
) -> HybridResult<()> {
    out.copy_from_slice(&seed_from_secret_uri(uri)?[..]);
    Ok(())
}

/// Derives the H4 component seeds from an English BIP39 phrase.
///
/// This matches the Polkadot SDK's `Pair::from_phrase`. The sr25519 seed is
/// the Substrate mini-secret of the phrase, so the classical half is the
/// Substrate sr25519 account of the same phrase. The FN-DSA-512 seed is the
/// QUIP HD leaf at account 0 and index 0. `password` is both the Substrate
/// password and the BIP39 passphrase.
pub fn seed_from_mnemonic(
    phrase: &str,
    password: Option<&str>,
) -> HybridResult<Zeroizing<[u8; COMPONENT_SEEDS_LEN]>> {
    let password = password.unwrap_or("");
    let classical = mnemonic::substrate_sr25519_seed(phrase, password, "")
        .map_err(|_| HybridTxCryptoError::InvalidMnemonic)?;
    let root = mnemonic::bip39_root_seed_from_mnemonic(phrase, password)
        .map_err(|_| HybridTxCryptoError::InvalidMnemonic)?;
    let pq = mnemonic::pq_seed(&root, HybridSuite::SrFn512, 0, 0)
        .map_err(|_| HybridTxCryptoError::InvalidSeed)?;

    let mut seed = Zeroizing::new([0u8; COMPONENT_SEEDS_LEN]);
    seed[..ROOT_SEED_LEN].copy_from_slice(&classical[..]);
    seed[ROOT_SEED_LEN..].copy_from_slice(&pq[..]);
    Ok(seed)
}

/// Decodes a hex root seed or hex component seeds into component seeds.
fn seed_from_hex(hex: &str) -> HybridResult<Zeroizing<[u8; COMPONENT_SEEDS_LEN]>> {
    let mut seed = Zeroizing::new([0u8; COMPONENT_SEEDS_LEN]);
    match hex.len() {
        len if len == ROOT_SEED_LEN * 2 => {
            let mut root = Zeroizing::new([0u8; ROOT_SEED_LEN]);
            decode_hex(hex, &mut root[..])?;
            let (classical, pq) = seed.split_at_mut(ROOT_SEED_LEN);
            let classical: &mut [u8; ROOT_SEED_LEN] = classical
                .try_into()
                .map_err(|_| HybridTxCryptoError::InvalidSeed)?;
            derive::derive_component_seeds(&root, SrFn512::LABEL, classical, pq)
                .map_err(|_| HybridTxCryptoError::InvalidSeed)?;
        }
        len if len == COMPONENT_SEEDS_LEN * 2 => decode_hex(hex, &mut seed[..])?,
        _ => return Err(HybridTxCryptoError::InvalidSeed),
    }
    Ok(seed)
}

fn decode_hex(hex: &str, out: &mut [u8]) -> HybridResult<()> {
    for (index, byte) in out.iter_mut().enumerate() {
        let hi = hex_digit(hex.as_bytes()[index * 2])?;
        let lo = hex_digit(hex.as_bytes()[index * 2 + 1])?;
        *byte = (hi << 4) | lo;
    }
    Ok(())
}

fn hex_digit(ch: u8) -> HybridResult<u8> {
    match ch {
        b'0'..=b'9' => Ok(ch - b'0'),
        b'a'..=b'f' => Ok(ch - b'a' + 10),
        b'A'..=b'F' => Ok(ch - b'A' + 10),
        _ => Err(HybridTxCryptoError::InvalidSeed),
    }
}

/// Checks that a payload of `len` bytes fits the H4 signing frame.
///
/// The frame `M'` holds the library header (prefix, suite label, public-key
/// commitment and context) followed by the payload, and sr25519 refuses a
/// transcript field longer than its limit. Callers run this before they copy
/// or decode a payload, so an oversized payload costs nothing.
pub fn check_payload_len(len: usize) -> HybridResult<()> {
    let header = message::m_prime_len(SrFn512::LABEL, SUBSTRATE_PAIR_SIGNATURE_CONTEXT, &[])
        .map_err(|_| HybridTxCryptoError::PayloadTooLong)?;
    match header.checked_add(len) {
        Some(frame) if frame <= Sr25519::MAX_TRANSCRIPT_FIELD_LEN => Ok(()),
        _ => Err(HybridTxCryptoError::PayloadTooLong),
    }
}

/// Signs raw payload bytes with a 32-byte root seed or 64-byte component seeds
/// and returns the bytes-level envelope.
///
/// # Payload contract
///
/// `payload` is signed **exactly as given** after [`check_payload_len`]. This
/// function performs no hashing. Two caller obligations follow:
///
/// - **H4 domain separation is intrinsic; do NOT pre-apply it.** The H4 scheme
///   frames every message internally, with the suite label, the full hybrid
///   public key, and [`SUBSTRATE_PAIR_SIGNATURE_CONTEXT`] as `ctx`, before
///   hashing/signing. Browser, runtime, and Python all go through the same
///   core, so they agree byte-for-byte. Callers pass the unframed payload;
///   pre-applying the prefix or context yourself would double-frame and the
///   runtime would reject the signature.
/// - **The Substrate >256-byte rule is the caller's job.** Substrate signs
///   `SignedPayload::using_encoded`, which substitutes `blake2_256(payload)`
///   for the raw bytes whenever the SCALE-encoded payload exceeds 256 bytes.
///   That is an extrinsic convention, not part of H4, so this function does not
///   apply it. A caller that hands a >256-byte extrinsic payload here verbatim
///   gets a signature the runtime silently rejects. Hash first, then sign the
///   32-byte digest.
pub fn sign_payload_from_seed(seed: &[u8], payload: &[u8]) -> HybridResult<HybridTxSignatureBytes> {
    check_payload_len(payload.len())?;
    let mut secret = Zeroizing::new([0u8; HYBRID_SECRET_LEN]);
    let mut public = [0u8; HYBRID_PUBLIC_LEN];
    keypair_from_seed_bytes(seed, &mut secret, &mut public)?;
    sign_payload_with_arrays(&secret, &public, payload)
}

/// Signs raw payload bytes with expanded H4 secret bytes and matching public bytes.
///
/// The payload contract is identical to [`sign_payload_from_seed`]: the bytes
/// are length-checked and signed verbatim with no hashing, the H4 domain separation
/// is applied intrinsically by the scheme, and applying Substrate's >256-byte
/// `blake2_256` rule is the caller's responsibility.
pub fn sign_payload_from_secret(
    secret: &[u8],
    public: &[u8],
    payload: &[u8],
) -> HybridResult<HybridTxSignatureBytes> {
    check_payload_len(payload.len())?;
    let public = check_sr25519_public(public)?;
    sign_payload_with_arrays(exact_array(secret)?, public, payload)
}

fn sign_payload_with_arrays(
    secret: &[u8; HYBRID_SECRET_LEN],
    public: &[u8; HYBRID_PUBLIC_LEN],
    payload: &[u8],
) -> HybridResult<HybridTxSignatureBytes> {
    let mut scratch = [0u8; HYBRID_PUBLIC_LEN];
    let key = composite_delta::signing_key::<SrFn512>(secret, public, &mut scratch)
        .map_err(|_| HybridTxCryptoError::InvalidSecretKey)?;
    let mut signature = [0u8; HYBRID_SIGNATURE_LEN];
    let wire_len = composite_delta::sign_deterministic::<SrFn512>(
        &key,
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
        let first = account_id_from_public_bytes(public.as_ref());
        let second = account_id_from_public_bytes(public.as_ref());

        assert_eq!(first, second);
    }

    #[test]
    fn different_public_keys_derive_different_account_ids() {
        let alice = public_key_from_seed(&[1u8; 32]).unwrap();
        let bob = public_key_from_seed(&[2u8; 32]).unwrap();

        assert_ne!(
            account_id_from_public_bytes(alice.as_ref()),
            account_id_from_public_bytes(bob.as_ref())
        );
    }

    #[test]
    fn qpa02_expanded_key_signing_checks_the_supplied_sr25519_key() {
        let mut public = [0; HYBRID_PUBLIC_LEN];
        let mut secret = [0; HYBRID_SECRET_LEN];
        composite_delta::keypair_from_seed::<SrFn512>(&[7; 32], &mut secret, &mut public).unwrap();
        assert!(sign_payload_from_secret(&secret, &public, b"quip")
            .unwrap()
            .verify(b"quip"));
        for prefix in [[0; CLASSICAL_PUBLIC_LEN], [0xff; CLASSICAL_PUBLIC_LEN]] {
            public[..CLASSICAL_PUBLIC_LEN].copy_from_slice(&prefix);
            assert_eq!(
                sign_payload_from_secret(&secret, &public, b"quip"),
                Err(HybridTxCryptoError::InvalidPublicKey)
            );
        }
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
    fn long_raw_payload_verifies_through_the_transaction_envelope() {
        let mut message = [0x51; 640];
        let signed = sign_payload_from_seed(&[9; 32], &message).unwrap();
        let mut envelope =
            HybridTxSignatureBytes::decode_envelope(&signed.encode_envelope()).unwrap();
        assert!(envelope.verify(&message));

        message[639] ^= 1;
        assert!(!envelope.verify(&message));
        message[639] ^= 1;
        envelope.signature[0] ^= 1;
        assert!(!envelope.verify(&message));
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

    /// The pinned library enforces the same identity rejection as the envelope.
    #[test]
    fn the_bare_suite_refuses_the_sr25519_identity_half() {
        let forged = identity_half_forgery(b"quip-message");
        let wire_len = validate_signature_padding(&forged.signature).unwrap();
        assert!(!composite_delta::verify::<SrFn512>(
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
        let first = seed_from_mnemonic(TEST_PHRASE, None).unwrap();
        let second = seed_from_mnemonic(TEST_PHRASE, None).unwrap();

        assert_eq!(*first, *second);
    }

    #[test]
    fn mnemonic_password_changes_both_halves() {
        let no_password = seed_from_mnemonic(TEST_PHRASE, None).unwrap();
        let with_password = seed_from_mnemonic(TEST_PHRASE, Some("hunter2")).unwrap();

        assert_ne!(no_password[..ROOT_SEED_LEN], with_password[..ROOT_SEED_LEN]);
        assert_ne!(no_password[ROOT_SEED_LEN..], with_password[ROOT_SEED_LEN..]);
    }

    #[test]
    fn mnemonic_seed_halves_follow_substrate_and_quip_hd() {
        let seed = seed_from_mnemonic(TEST_PHRASE, None).unwrap();
        let classical = mnemonic::substrate_sr25519_seed(TEST_PHRASE, "", "").unwrap();
        let root = mnemonic::bip39_root_seed_from_mnemonic(TEST_PHRASE, "").unwrap();
        let pq = mnemonic::pq_seed(&root, HybridSuite::SrFn512, 0, 0).unwrap();

        assert_eq!(seed[..ROOT_SEED_LEN], classical[..]);
        assert_eq!(seed[ROOT_SEED_LEN..], pq[..]);
    }

    #[test]
    fn secret_uri_password_matches_explicit_password() {
        let split = seed_from_secret_uri(&alloc::format!("{TEST_PHRASE}///hunter2")).unwrap();
        let explicit = seed_from_mnemonic(TEST_PHRASE, Some("hunter2")).unwrap();

        assert_eq!(*split, *explicit);
    }

    #[test]
    fn secret_uri_hex_root_matches_root_seed() {
        let seed = seed_from_secret_uri(
            "0x0707070707070707070707070707070707070707070707070707070707070707",
        )
        .unwrap();

        assert_eq!(
            public_key_from_seed(&seed[..]).unwrap(),
            public_key_from_seed(&[7u8; ROOT_SEED_LEN]).unwrap()
        );
    }

    #[test]
    fn secret_uri_accepts_hex_component_seeds() {
        let components = seed_from_mnemonic(TEST_PHRASE, None).unwrap();
        let mut uri = alloc::string::String::from("0x");
        for byte in components.iter() {
            uri.push_str(&alloc::format!("{byte:02x}"));
        }

        assert_eq!(*seed_from_secret_uri(&uri).unwrap(), *components);
    }

    #[test]
    fn secret_uri_rejects_other_hex_lengths() {
        assert_eq!(
            seed_from_secret_uri("0x0707").map(|seed| *seed),
            Err(HybridTxCryptoError::InvalidSeed)
        );
    }

    #[test]
    fn secret_uri_rejects_derivation_junctions() {
        assert_eq!(
            seed_from_secret_uri(&alloc::format!("{TEST_PHRASE}//0")).map(|seed| *seed),
            Err(HybridTxCryptoError::UnsupportedDerivationPath)
        );
    }

    #[test]
    fn secret_uri_rejects_invalid_phrase() {
        assert_eq!(
            seed_from_secret_uri("not a real mnemonic phrase at all").map(|seed| *seed),
            Err(HybridTxCryptoError::InvalidMnemonic)
        );
    }

    /// The frame is the prefix and context-length bytes, the suite label, the
    /// 32-byte public-key commitment, the context and the payload. A 32-bit
    /// `usize` cannot exceed the sr25519 limit.
    #[cfg(target_pointer_width = "64")]
    #[test]
    fn h4_payload_limit_includes_the_signature_frame() {
        let header = 2 + SrFn512::LABEL.len() + 32 + SUBSTRATE_PAIR_SIGNATURE_CONTEXT.len();
        let max_payload = u32::MAX as usize - header;
        assert_eq!(check_payload_len(max_payload), Ok(()));
        assert_eq!(
            check_payload_len(max_payload + 1),
            Err(HybridTxCryptoError::PayloadTooLong)
        );
        assert_eq!(
            check_payload_len(usize::MAX),
            Err(HybridTxCryptoError::PayloadTooLong)
        );
    }

    #[test]
    fn error_messages_do_not_echo_the_secret_uri() {
        let bad_phrase = "zebra quartz plinth mango";
        let with_path = alloc::format!("{TEST_PHRASE}//hunter2");
        let bad_hex = alloc::format!("0x{}", "5e".repeat(33));
        for uri in [bad_phrase, with_path.as_str(), bad_hex.as_str()] {
            let message = alloc::string::ToString::to_string(
                &seed_from_secret_uri(uri).map(|_| ()).unwrap_err(),
            );
            for word in uri.split(['/', ' ']).filter(|word| word.len() > 3) {
                assert!(!message.contains(word), "{message:?} echoes {word:?}");
            }
        }
    }

    #[test]
    fn secret_uri_into_preserves_the_destination_on_error() {
        let mut out = [0xab; COMPONENT_SEEDS_LEN];
        let bad_hex = alloc::format!("0x{}0g", "11".repeat(31));
        for uri in [bad_hex.as_str(), "not a mnemonic", "//Alice"] {
            assert!(seed_from_secret_uri_into(uri, &mut out).is_err());
            assert_eq!(out, [0xab; COMPONENT_SEEDS_LEN]);
        }
        seed_from_secret_uri_into(TEST_PHRASE, &mut out).unwrap();
        assert_eq!(out, *seed_from_mnemonic(TEST_PHRASE, None).unwrap());
    }

    #[test]
    fn mnemonic_seed_signs_and_verifies() {
        let seed = seed_from_mnemonic(TEST_PHRASE, None).unwrap();
        let envelope = sign_payload_from_seed(&seed[..], b"quip-message").unwrap();

        assert!(envelope.verify(b"quip-message"));
    }

    #[test]
    fn secret_signing_matches_seed_signing() {
        let mut secret = [0u8; HYBRID_SECRET_LEN];
        let mut public = [0u8; HYBRID_PUBLIC_LEN];
        keypair_from_seed_bytes(&[3u8; ROOT_SEED_LEN], &mut secret, &mut public).unwrap();

        assert_eq!(
            sign_payload_from_secret(&secret, &public, b"quip-message").unwrap(),
            sign_payload_from_seed(&[3u8; ROOT_SEED_LEN], b"quip-message").unwrap()
        );
    }

    #[test]
    fn secret_signing_rejects_a_mismatched_public_key() {
        let mut secret = [0u8; HYBRID_SECRET_LEN];
        let mut public = [0u8; HYBRID_PUBLIC_LEN];
        keypair_from_seed_bytes(&[3u8; ROOT_SEED_LEN], &mut secret, &mut public).unwrap();
        let other = public_key_from_seed(&[4u8; ROOT_SEED_LEN]).unwrap();

        assert_eq!(
            sign_payload_from_secret(&secret, &other, b"quip-message"),
            Err(HybridTxCryptoError::InvalidSecretKey)
        );
    }
}
