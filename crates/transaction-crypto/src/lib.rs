#![cfg_attr(not(feature = "std"), no_std)]

//! Transaction/account identity glue for Quip's hybrid runtime signer.
//!
//! This crate is intentionally small and policy-focused:
//! - it fixes the transaction signing scheme to H4 (`sr25519 + FN-DSA-512`)
//! - it derives compact 32-byte account ids from the hybrid public key
//! - it defines the transaction signature envelope that carries both:
//!   - the hybrid public key
//!   - the hybrid signature bytes
//!
//! It does not depend on FRAME or runtime code.
//!
//! # Security model
//!
//! Account ids are derived from the hybrid public key via
//! `blake2_256(ACCOUNT_ID_DOMAIN || hybrid_public_bytes)`. This relies on
//! blake2_256 collision resistance (~2^-128 birthday bound) to ensure two
//! distinct hybrid public keys cannot map to the same 32-byte [`AccountId32`].
//! A collision would credit the wrong owner on a verified signature — a
//! catastrophic silent failure the runtime cannot detect.
//!
//! Two invariants make this load-bearing assumption safe in this code:
//!
//! 1. [`ACCOUNT_ID_DOMAIN`] is a fixed byte string. Pinned by the
//!    `account_id_domain_is_pinned` test so a typo is caught at test time.
//! 2. [`HybridPublic`] has a fixed serialized length. This is what makes the
//!    unprefixed `domain || pubkey` concatenation unambiguous — see the
//!    comment on [`account_id_from_public`].
//!
//! Any refactor that truncates, projects, or otherwise reduces the entropy
//! of the hybrid public key input *will* silently weaken account-id collision
//! resistance. Do not change [`account_id_from_public`] without preserving
//! the property that the full pubkey bytes feed the hash.

pub mod secret_uri;

use codec::{Decode, DecodeWithMemTracking, Encode, MaxEncodedLen};
use quip_crypto_primitives::substrate::sr25519_fndsa512;
use quip_transaction_crypto_core::account_id_from_public_bytes;
use scale_info::TypeInfo;
use sp_core::Pair as _;
use sp_runtime::{
    traits::{IdentifyAccount, Lazy, Verify},
    AccountId32,
};

/// Hybrid H4 public key used for transaction signing.
pub type HybridPublic = sr25519_fndsa512::Public;

/// Hybrid H4 signature bytes used for transaction signing.
pub type HybridSignatureBytes = sr25519_fndsa512::Signature;

/// Hybrid H4 pair used for transaction signing.
pub type HybridPair = sr25519_fndsa512::Pair;

/// Compact account id used by the runtime for transaction signers.
pub type DerivedAccountId = AccountId32;

/// Derives the compact runtime account id from the H4 hybrid public key.
///
/// The mapping is: `blake2_256(ACCOUNT_ID_DOMAIN || hybrid_public_bytes)`.
///
/// The domain separator is *not* length-prefixed; this is unambiguous only
/// because [`HybridPublic`] has a fixed serialized length. See the crate-level
/// security note for why this invariant is load-bearing.
///
/// The `Vec` allocation is bounded (one allocation, no reallocation) and is
/// negligible next to the FN-DSA-512 verification that follows on every signed
/// extrinsic. A stack-buffer alternative would require either a const
/// pubkey-length at this layer of the type stack (not currently available
/// from `quip-crypto-primitives`) or a streaming hasher (would force a
/// host-hashing-module change tracked separately).
pub fn account_id_from_public(public: &HybridPublic) -> DerivedAccountId {
    // After upstream commit `d125cbde` (polkadot-sdk v0.2), `Public` now
    // implements both `AsRef<[u8]>` and `AsRef<InnerPublic>`, so the bare
    // `public.as_ref()` is ambiguous; we explicitly select the byte slice.
    let pub_bytes: &[u8] = public.as_ref();
    DerivedAccountId::new(account_id_from_public_bytes(pub_bytes))
}

/// Signer identity wrapper for runtime transaction verification.
///
/// This newtype exists so the runtime can implement `IdentifyAccount` locally
/// while still using the underlying hybrid public key wrapper.
#[derive(
    Clone,
    Debug,
    Eq,
    PartialEq,
    Ord,
    PartialOrd,
    Hash,
    Encode,
    Decode,
    DecodeWithMemTracking,
    MaxEncodedLen,
    TypeInfo,
)]
pub struct HybridTxPublic(pub HybridPublic);

impl From<HybridPublic> for HybridTxPublic {
    fn from(public: HybridPublic) -> Self {
        Self(public)
    }
}

impl From<HybridTxPublic> for HybridPublic {
    fn from(public: HybridTxPublic) -> Self {
        public.0
    }
}

impl AsRef<HybridPublic> for HybridTxPublic {
    fn as_ref(&self) -> &HybridPublic {
        &self.0
    }
}

impl IdentifyAccount for HybridTxPublic {
    type AccountId = DerivedAccountId;

    fn into_account(self) -> Self::AccountId {
        account_id_from_public(&self.0)
    }
}

/// Runtime transaction signature envelope.
///
/// Carries the full hybrid public key alongside the hybrid signature so
/// runtime verification can:
/// 1. verify the embedded public key derives the claimed `AccountId`
/// 2. verify the hybrid signature under the embedded public key
///
/// The two fields are *not* validated against each other at construction.
/// [`Verify::verify`] is the only path that establishes the relationship;
/// [`Self::new`] and the [`Decode`] path produce envelopes whose fields may
/// be unrelated until `verify` succeeds.
///
/// `MaxEncodedLen` is intentionally not derived because [`HybridSignatureBytes`]
/// (`sr25519_fndsa512::Signature`) does not yet implement it upstream, even
/// though its size is known at compile time via const generics. Add the
/// derive once the upstream gap is closed.
#[derive(Clone, Debug, Eq, PartialEq, Hash, Encode, Decode, DecodeWithMemTracking, TypeInfo)]
pub struct HybridTxSignature {
    pub public: HybridPublic,
    pub signature: HybridSignatureBytes,
}

impl HybridTxSignature {
    /// Builds the envelope from explicit parts without validating that
    /// `signature` is a real signature under `public`.
    ///
    /// Use [`Self::sign`] to produce an envelope whose parts are guaranteed
    /// to be consistent; reserve `new` for deserialization shims and tests.
    pub fn new(public: HybridPublic, signature: HybridSignatureBytes) -> Self {
        Self { public, signature }
    }

    /// Signs the message with the given hybrid H4 pair and returns the full
    /// transaction signature envelope.
    ///
    /// The scheme applies the H4 domain prefix to `message`. When signing a
    /// Substrate `SignedPayload`, the caller must apply `blake2_256` first if
    /// the SCALE-encoded payload exceeds 256 bytes.
    ///
    /// Use [`Self::try_sign`] for caller-controlled payloads that can exceed the H4 frame limit.
    #[cfg(feature = "std")]
    pub fn sign(pair: &HybridPair, message: &[u8]) -> Self {
        Self::try_sign(pair, message).expect("legacy signing requires a supported H4 frame length")
    }

    /// Sign a caller-supplied payload, reporting an unsupported H4 frame length.
    #[cfg(feature = "std")]
    pub fn try_sign(
        pair: &HybridPair,
        message: &[u8],
    ) -> Result<Self, quip_crypto_primitives::SigningError> {
        Ok(Self::new(pair.public(), pair.try_sign(message)?))
    }

    /// Returns the derived compact account id for the embedded public key.
    pub fn derived_account_id(&self) -> DerivedAccountId {
        account_id_from_public(&self.public)
    }
}

impl Verify for HybridTxSignature {
    type Signer = HybridTxPublic;

    fn verify<L: Lazy<[u8]>>(
        &self,
        mut msg: L,
        signer: &<Self::Signer as IdentifyAccount>::AccountId,
    ) -> bool {
        let derived = self.derived_account_id();
        if derived != *signer {
            log::trace!(
                target: "quip::tx-verify",
                "account-id mismatch: claimed={signer:?} derived={derived:?}",
            );
            return false;
        }

        let ok = HybridPair::verify(&self.signature, msg.get(), &self.public);
        if !ok {
            log::trace!(
                target: "quip::tx-verify",
                "crypto verify failed for signer={signer:?}",
            );
        }
        ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use codec::Decode;
    use quip_transaction_crypto_core::{
        checked_account_id_from_public, public_key_from_seed, seed_from_mnemonic,
        seed_from_secret_uri, sign_payload_from_seed, HybridTxSignatureBytes,
    };

    const TEST_PHRASE: &str =
        "bottom drive obey lake curtain smoke basket hold race lonely fit walk";

    #[test]
    fn same_public_key_derives_same_account_id() {
        let pair = HybridPair::from_string("//Alice", None).unwrap();
        let first = account_id_from_public(&pair.public());
        let second = account_id_from_public(&pair.public());

        assert_eq!(first, second);
    }

    #[test]
    fn different_public_keys_derive_different_account_ids() {
        let alice = HybridPair::from_string("//Alice", None).unwrap();
        let bob = HybridPair::from_string("//Bob", None).unwrap();

        assert_ne!(
            account_id_from_public(&alice.public()),
            account_id_from_public(&bob.public())
        );
    }

    #[test]
    fn hybrid_tx_signature_verifies_for_matching_account() {
        let pair = HybridPair::from_string("//Alice", None).unwrap();
        let account_id = account_id_from_public(&pair.public());
        let signature = HybridTxSignature::sign(&pair, b"quip-message");

        assert!(signature.verify(&b"quip-message"[..], &account_id));
    }

    #[test]
    fn runtime_signature_scale_matches_core_envelope() {
        let pair = HybridPair::from_string("//Alice", None).unwrap();
        let seed = pair.to_raw_vec();
        let message = b"quip-signer-fixture";

        let runtime_signature = HybridTxSignature::sign(&pair, message);
        let core_envelope = sign_payload_from_seed(&seed, message).unwrap();

        assert_eq!(runtime_signature.encode(), core_envelope.encode_envelope());
        assert_eq!(runtime_signature.public.encode(), core_envelope.public);
        assert_eq!(
            runtime_signature.signature.encode(),
            core_envelope.signature
        );
    }

    /// G-002 parity: the identity-half forgery (sr25519 half `A = 0`,
    /// classical signature `R = B, s = 1`) is refused by the core envelope's
    /// `verify` and by the runtime `Verify`, which goes through the SDK fork's
    /// `HybridPair::verify`; the honest envelope passes both.
    #[test]
    fn core_and_sdk_agree_on_the_sr25519_identity_half() {
        const RISTRETTO_BASEPOINT: &str =
            "e2f2ae0a6abc4e71a884a961c500515f58e30b6aa582dd8db6a65945e08d2d76";
        let message = b"G-002 weak classical half";
        let pair = HybridPair::from_seed_slice(&[7u8; 32]).unwrap();
        let honest = sign_payload_from_seed(&[7u8; 32], message).unwrap();

        let mut forged = honest.clone();
        forged.public[..32].fill(0);
        for (index, byte) in forged.signature[..32].iter_mut().enumerate() {
            *byte = u8::from_str_radix(&RISTRETTO_BASEPOINT[2 * index..2 * index + 2], 16).unwrap();
        }
        forged.signature[32..64].fill(0);
        forged.signature[32] = 1;
        forged.signature[63] |= 0x80;

        let runtime = |bytes: &HybridTxSignatureBytes| {
            HybridTxSignature::new(
                HybridPublic::decode(&mut &bytes.public[..]).unwrap(),
                HybridSignatureBytes::decode(&mut &bytes.signature[..]).unwrap(),
            )
        };
        let honest_rt = runtime(&honest);
        assert_eq!(honest_rt.public, pair.public());
        assert!(honest.verify(message));
        assert!(honest_rt.verify(&message[..], &honest_rt.derived_account_id()));
        assert!(honest_rt.public.to_suite_public().is_ok());

        let forged_rt = runtime(&forged);
        assert!(!forged.verify(message), "core accepted the identity half");
        assert!(
            !forged_rt.verify(&message[..], &forged_rt.derived_account_id()),
            "the SDK accepted the identity half"
        );
        assert!(forged_rt.public.to_suite_public().is_err());
    }

    /// Every secret URI form the signers take: the signer positives of
    /// Grego's QUIP HD parity file (less the decomposed password, below), plus
    /// 64 bytes of component seeds.
    const SIGNER_ACCEPTS: &[(&str, &str)] = &[
        ("bare phrase", "legal winner thank year wave sausage worth useful legal winner thank yellow"),
        ("surrounding and doubled spaces", "  legal  winner thank year wave sausage worth useful legal winner thank yellow "),
        ("empty password", "legal winner thank year wave sausage worth useful legal winner thank yellow///"),
        ("password", "legal winner thank year wave sausage worth useful legal winner thank yellow///pw"),
        ("NFKD password, precomposed", "legal winner thank year wave sausage worth useful legal winner thank yellow///caf\u{e9}"),
        ("password containing a slash", "legal winner thank year wave sausage worth useful legal winner thank yellow///p/w"),
        ("raw seed", "0x2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a"),
        ("raw seed in uppercase hex digits", "0x2A2A2A2A2A2A2A2A2A2A2A2A2A2A2A2A2A2A2A2A2A2A2A2A2A2A2A2A2A2A2A2A"),
    ];

    /// The signer negatives of the same file, and its decomposed-password
    /// positive: pqhybridsign 0.2.0's mnemonic code refuses a password in
    /// decomposed form, in the node and the signers alike.
    const SIGNER_REFUSES: &[(&str, &str)] = &[
        ("NFKD password, decomposed", "legal winner thank year wave sausage worth useful legal winner thank yellow///cafe\u{301}"),
        ("uppercase 0X", "0X2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a"),
        ("raw seed of 31 bytes", "0x2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a"),
        ("raw seed with an empty ///", "0x2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a///"),
        ("raw seed with ///pw", "0x2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a///pw"),
        ("raw seed //01", "0x2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a//01"),
        ("raw seed //+1", "0x2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a//+1"),
        ("raw seed //2147483648", "0x2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a//2147483648"),
        ("raw seed soft junction", "0x2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a/1"),
        ("raw seed third junction", "0x2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a//1//2//3"),
        ("raw seed junction (signers take no junctions)", "0x2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a2a//1"),
        ("soft junction", "legal winner thank year wave sausage worth useful legal winner thank yellow/soft"),
        ("empty junction", "legal winner thank year wave sausage worth useful legal winner thank yellow//"),
        ("dev phrase, empty SURI (signers have no dev phrase)", ""),
        ("dev phrase with ///pw (signers have no dev phrase)", "///pw"),
        ("third junction", "legal winner thank year wave sausage worth useful legal winner thank yellow//1//2//3"),
        ("non-canonical //01", "legal winner thank year wave sausage worth useful legal winner thank yellow//01"),
        ("non-canonical //00", "legal winner thank year wave sausage worth useful legal winner thank yellow//00"),
        ("plus sign //+1", "legal winner thank year wave sausage worth useful legal winner thank yellow//+1"),
        ("//2147483648, 2^31", "legal winner thank year wave sausage worth useful legal winner thank yellow//2147483648"),
        ("//4294967296, 2^32", "legal winner thank year wave sausage worth useful legal winner thank yellow//4294967296"),
        ("junction (signers take no junctions)", "legal winner thank year wave sausage worth useful legal winner thank yellow//1"),
        ("named junction (signers take no junctions)", "legal winner thank year wave sausage worth useful legal winner thank yellow//Alice"),
        ("tab, newline and no-break space between words", "legal\twinner thank year wave sausage worth useful legal winner thank\u{a0}yellow\n"),
        ("fi ligature in the phrase", "bottom drive obey lake curtain smoke basket hold race lonely \u{fb01}t walk"),
        ("bad checksum", "legal winner thank year wave sausage worth useful legal winner thank legal"),
        ("unknown word", "legal winner thank year wave sausage worth useful legal winner thank quipq"),
    ];

    /// The signers accept only what the node's H4 `Pair::from_string` accepts,
    /// and give the node's key for it: the same component seeds and the same
    /// public key.
    #[test]
    fn every_secret_uri_the_signer_accepts_gives_the_nodes_key() {
        let components = seed_from_secret_uri(TEST_PHRASE).unwrap();
        let components_uri = format!("0x{}", hex_lower(&components[..]));
        let accepts = SIGNER_ACCEPTS
            .iter()
            .map(|(name, uri)| (*name, uri.to_string()))
            .chain([("component seeds", components_uri)]);
        for (name, uri) in accepts {
            let core_seed = seed_from_secret_uri(&uri).unwrap_or_else(|e| panic!("{name}: {e}"));
            let (pair, node_seed) = HybridPair::from_string_with_seed(&uri, None)
                .unwrap_or_else(|e| panic!("{name}: the node refuses it: {e:?}"));
            assert_eq!(
                core_seed.to_vec(),
                node_seed
                    .expect("a junction-free URI yields a seed")
                    .as_ref()
                    .to_vec(),
                "{name}: seeds"
            );
            assert_eq!(
                public_key_from_seed(&core_seed[..]).unwrap().to_vec(),
                pair.public().encode(),
                "{name}: public key"
            );
        }
    }

    /// What the signers refuse, the node refuses too, unless it needs what the
    /// signers deliberately lack: a junction or the development phrase.
    #[test]
    fn every_secret_uri_the_signer_refuses_is_refused_by_the_node_or_needs_a_junction() {
        for (name, uri) in SIGNER_REFUSES {
            assert!(
                seed_from_secret_uri(uri).is_err(),
                "{name}: the signer accepts it"
            );
            let needs_signer_gap = uri.split("///").next().unwrap_or("").contains('/')
                || uri.split("///").next().unwrap_or("").is_empty();
            if HybridPair::from_string(uri, None).is_ok() {
                assert!(
                    needs_signer_gap,
                    "{name}: the node accepts it, the signer refuses it"
                );
            }
        }
    }

    fn hex_lower(bytes: &[u8]) -> String {
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    #[test]
    fn mnemonic_seed_matches_substrate_from_phrase() {
        let core_seed = seed_from_secret_uri(TEST_PHRASE).unwrap();
        let (pair, substrate_seed) = HybridPair::from_phrase(TEST_PHRASE, None).unwrap();

        // The browser-derived component seeds must equal the node's seeds...
        assert_eq!(core_seed.to_vec(), substrate_seed.as_ref().to_vec());
        // ...and therefore produce the same public key and account id.
        let public = public_key_from_seed(&core_seed[..]).unwrap();
        assert_eq!(pair.public().encode(), public);
    }

    #[test]
    fn mnemonic_password_seed_matches_substrate() {
        let core_seed = seed_from_mnemonic(TEST_PHRASE, Some("hunter2")).unwrap();
        let (_pair, substrate_seed) =
            HybridPair::from_phrase(TEST_PHRASE, Some("hunter2")).unwrap();

        assert_eq!(core_seed.to_vec(), substrate_seed.as_ref().to_vec());
    }

    /// An empty `///` password gives the same seed in core and in the SDK, and the same seed
    /// as no password (Hacken WP2 F-2026-20513: core and node parse SURIs in parity).
    #[test]
    fn empty_secret_uri_password_matches_substrate_from_string() {
        let uri = format!("{TEST_PHRASE}///");
        let core_seed = seed_from_secret_uri(&uri).unwrap();
        let (_pair, substrate_seed) = HybridPair::from_string_with_seed(&uri, None).unwrap();
        assert_eq!(
            core_seed.to_vec(),
            substrate_seed
                .expect("phrase without junctions yields a seed")
                .as_ref()
                .to_vec()
        );
        assert_eq!(*core_seed, *seed_from_secret_uri(TEST_PHRASE).unwrap());
    }

    #[test]
    fn secret_uri_password_matches_substrate_from_string() {
        let uri = format!("{TEST_PHRASE}///hunter2");
        let core_seed = seed_from_secret_uri(&uri).unwrap();
        let (_pair, substrate_seed) = HybridPair::from_string_with_seed(&uri, None).unwrap();

        assert_eq!(
            core_seed.to_vec(),
            substrate_seed
                .expect("phrase without junctions yields a seed")
                .as_ref()
                .to_vec()
        );
    }

    #[test]
    fn account_id_helper_matches_core_public_derivation() {
        let pair = HybridPair::from_string("//Alice", None).unwrap();
        let seed = pair.to_raw_vec();
        let public = public_key_from_seed(&seed).unwrap();

        assert_eq!(pair.public().encode(), public);
        assert_eq!(
            account_id_from_public(&pair.public()).as_ref(),
            account_id_from_public_bytes(&public)
        );
    }

    /// Core's accept/reject of public key bytes equals the SDK's `to_suite_public` on the same
    /// inputs, so the two rules cannot drift (Hacken WP2 F-2026-20516). The sr25519 identity is
    /// compared too (F-2026-20494, CertiK QPA-02).
    #[test]
    fn core_account_check_matches_sdk_to_suite_public() {
        let valid = HybridPair::from_string("//Alice", None)
            .unwrap()
            .public()
            .encode();
        let mut bad_pq = valid.clone();
        bad_pq[32] = 0;
        let mut not_a_point = valid.clone();
        not_a_point[..32].fill(0xff);
        let mut other_bad_pq = valid.clone();
        other_bad_pq[32..].fill(0xff);
        let mut identity = valid.clone();
        identity[..32].fill(0);
        for (label, bytes) in [
            ("valid", valid),
            ("sr25519 identity", identity),
            ("FN-DSA header", bad_pq),
            ("sr25519 not a point", not_a_point),
            ("FN-DSA body", other_bad_pq),
        ] {
            let core = checked_account_id_from_public(&bytes).is_ok();
            let sdk = <HybridPublic as sp_core::crypto::ByteArray>::from_slice(&bytes)
                .map(|public| public.to_suite_public().is_ok())
                .unwrap_or(false);
            assert_eq!(core, sdk, "{label}");
        }
    }

    /// Hacken WP2 F-2026-20496 / GregoAI W2-003 under pqhybridsign 0.2.0's split
    /// derivation: a hard-derived H4 key keeps its own FN-DSA-512 half, so the child is not
    /// fixed by the classical derivation alone.
    /// - Phrase SURIs: the classical half is the Substrate sr25519 key of the same SURI
    ///   (Substrate HDKD), and each junction path picks its own QUIP HD post-quantum index, so
    ///   `//Alice`, `//Bob` and the bare development phrase have distinct FN-DSA halves.
    /// - Raw root seeds: a hard junction derives a new root with pqhybridsign's HKDF junction,
    ///   so `0x<root>//1` has a different FN-DSA half from `0x<root>`.
    ///
    /// The finding's key shape is the scalar-only child: the sr25519 HDKD seed of the SURI used
    /// as the child's whole H4 seed, as at the audit base. For `//Alice` and `0x<root>//1` the
    /// FN-DSA half must differ from that key's, which the inequalities above cannot show on
    /// their own (they also hold for scalar-only children; claude_reviewer C1).
    #[test]
    fn a_hard_derived_h4_key_keeps_its_own_post_quantum_half() {
        let public = |uri: &str| {
            HybridPair::from_string(uri, None)
                .unwrap_or_else(|e| panic!("{uri}: {e:?}"))
                .public()
                .encode()
        };
        let pq_half = |encoded: &[u8]| encoded[32..].to_vec();

        let parent = public(sp_core::crypto::DEV_PHRASE);
        let alice = public("//Alice");
        let bob = public("//Bob");
        assert_ne!(
            pq_half(&alice),
            pq_half(&parent),
            "//Alice shares the parent's PQ half"
        );
        assert_ne!(
            pq_half(&bob),
            pq_half(&parent),
            "//Bob shares the parent's PQ half"
        );
        assert_ne!(
            pq_half(&alice),
            pq_half(&bob),
            "//Alice and //Bob share a PQ half"
        );
        for (uri, encoded) in [("//Alice", &alice), ("//Bob", &bob)] {
            let classical = sp_core::sr25519::Pair::from_string(uri, None)
                .unwrap()
                .public();
            assert_eq!(
                &encoded[..32],
                AsRef::<[u8]>::as_ref(&classical),
                "{uri}: the classical half is the Substrate sr25519 key"
            );
        }

        let root = format!("0x{}", "2a".repeat(32));
        let root_key = public(&root);
        let child = public(&format!("{root}//1"));
        assert_ne!(
            pq_half(&child),
            pq_half(&root_key),
            "a raw-seed hard junction shares the parent's PQ half"
        );
        assert_ne!(child[..32], root_key[..32]);

        // Not the scalar-only child (the F-2026-20496 shape): the sr25519 HDKD seed of the
        // same SURI, used as the whole H4 seed.
        let scalar_only = |uri: &str| {
            let (_, seed) = sp_core::sr25519::Pair::from_string_with_seed(uri, None)
                .unwrap_or_else(|e| panic!("{uri}: {e:?}"));
            let seed = seed.unwrap_or_else(|| panic!("{uri}: no derived seed"));
            HybridPair::from_seed_slice(&seed)
                .unwrap_or_else(|e| panic!("{uri}: {e:?}"))
                .public()
                .encode()
        };
        for (uri, encoded) in [
            ("//Alice".to_string(), &alice),
            (format!("{root}//1"), &child),
        ] {
            assert_ne!(
                pq_half(encoded),
                pq_half(&scalar_only(&uri)),
                "{uri}: the PQ half is the scalar-only child's (F-2026-20496)"
            );
        }
    }

    #[test]
    fn hybrid_tx_signature_rejects_wrong_account() {
        let pair = HybridPair::from_string("//Alice", None).unwrap();
        let wrong_pair = HybridPair::from_string("//Bob", None).unwrap();
        let wrong_account = account_id_from_public(&wrong_pair.public());
        let signature = HybridTxSignature::sign(&pair, b"quip-message");

        assert!(!signature.verify(&b"quip-message"[..], &wrong_account));
    }

    #[test]
    fn hybrid_tx_signature_rejects_wrong_message() {
        let pair = HybridPair::from_string("//Alice", None).unwrap();
        let account_id = account_id_from_public(&pair.public());
        let signature = HybridTxSignature::sign(&pair, b"quip-message");

        assert!(!signature.verify(&b"wrong-message"[..], &account_id));
    }

    #[test]
    fn account_id_domain_is_pinned() {
        // Changing this string re-keys every account at genesis. If that's
        // really the intent, bump the version segment ("v1" -> "v2") in
        // lockstep with the migration plan.
        assert_eq!(
            quip_transaction_crypto_core::ACCOUNT_ID_DOMAIN,
            b"quip-account-v1"
        );
    }

    #[test]
    fn hybrid_tx_signature_rejects_tampered_signature_bytes() {
        let pair = HybridPair::from_string("//Alice", None).unwrap();
        let account_id = account_id_from_public(&pair.public());
        let mut signature = HybridTxSignature::sign(&pair, b"quip-message");

        // SCALE-out, flip a byte, SCALE back in. The signature field is
        // opaque from this crate's perspective, so we mutate via the wire form.
        let mut encoded = signature.signature.encode();
        let mid = encoded.len() / 2;
        encoded[mid] ^= 0xFF;
        signature.signature =
            HybridSignatureBytes::decode(&mut &encoded[..]).expect("re-decode after byte flip");

        assert!(!signature.verify(&b"quip-message"[..], &account_id));
    }

    #[test]
    fn hybrid_tx_signature_rejects_tampered_public_bytes() {
        let pair = HybridPair::from_string("//Alice", None).unwrap();
        let original_account = account_id_from_public(&pair.public());
        let mut signature = HybridTxSignature::sign(&pair, b"quip-message");

        // Flip a byte in the embedded pubkey. The derived account id no
        // longer matches the original signer, so verify rejects on the
        // account-derivation branch (before crypto verify even runs).
        let mut encoded = signature.public.encode();
        encoded[0] ^= 0xFF;
        signature.public =
            HybridPublic::decode(&mut &encoded[..]).expect("re-decode after byte flip");

        assert!(!signature.verify(&b"quip-message"[..], &original_account));
    }

    #[test]
    fn hybrid_tx_signature_round_trips_through_scale() {
        let pair = HybridPair::from_string("//Alice", None).unwrap();
        let account_id = account_id_from_public(&pair.public());
        let signature = HybridTxSignature::sign(&pair, b"quip-message");

        let encoded = signature.encode();
        let decoded = HybridTxSignature::decode(&mut &encoded[..]).expect("round-trip");

        assert_eq!(decoded, signature);
        assert!(decoded.verify(&b"quip-message"[..], &account_id));
    }

    #[test]
    fn hybrid_tx_signature_decode_rejects_empty_bytes() {
        let bytes: &[u8] = &[];
        assert!(HybridTxSignature::decode(&mut &bytes[..]).is_err());
    }

    #[test]
    fn hybrid_tx_signature_decode_rejects_truncated_bytes() {
        let pair = HybridPair::from_string("//Alice", None).unwrap();
        let signature = HybridTxSignature::sign(&pair, b"quip-message");
        let mut encoded = signature.encode();
        encoded.truncate(encoded.len() / 2);
        assert!(HybridTxSignature::decode(&mut &encoded[..]).is_err());
    }

    #[test]
    fn account_id_helper_matches_identify_account() {
        let pair = HybridPair::from_string("//Alice", None).unwrap();
        let public = pair.public();

        let direct = account_id_from_public(&public);
        let via_identify = HybridTxPublic(public).into_account();

        assert_eq!(direct, via_identify);
    }

    #[test]
    fn hybrid_tx_signature_rejects_same_length_different_content() {
        // The pre-existing "wrong-message" test compares "quip-message"
        // (12 bytes) vs "wrong-message" (13 bytes). Add a same-length but
        // bit-different replay to catch a hypothetical length-only check.
        let pair = HybridPair::from_string("//Alice", None).unwrap();
        let account_id = account_id_from_public(&pair.public());
        let signature = HybridTxSignature::sign(&pair, b"AAAA-message");

        assert!(!signature.verify(&b"BBBB-message"[..], &account_id));
    }

    #[test]
    fn hybrid_tx_signature_verify_is_idempotent() {
        let pair = HybridPair::from_string("//Alice", None).unwrap();
        let account_id = account_id_from_public(&pair.public());
        let signature = HybridTxSignature::sign(&pair, b"quip-message");

        assert!(signature.verify(&b"quip-message"[..], &account_id));
        assert!(signature.verify(&b"quip-message"[..], &account_id));
    }

    #[test]
    fn hybrid_tx_signature_handles_empty_message() {
        let pair = HybridPair::from_string("//Alice", None).unwrap();
        let account_id = account_id_from_public(&pair.public());
        let signature = HybridTxSignature::sign(&pair, b"");

        assert!(signature.verify(&b""[..], &account_id));
    }
}
