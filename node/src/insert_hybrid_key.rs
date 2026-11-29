//! `insert-hybrid-key` subcommand: insert a hybrid post-quantum BABE or
//! GRANDPA session key into the validator's keystore.
//!
//! Stock `sc-cli` does also accept these schemes via `key insert --scheme
//! hybrid-babe-h444` / `--scheme hybrid-grandpa-h244` (see the sibling
//! patch in `QuipNetwork/polkadot-sdk@v0.2`), but this subcommand exists as
//! a more focused entry point:
//!
//! * the key type is fixed by the scheme (BABE → `babe`, GRANDPA → `gran`);
//!   there is no `--key-type` override, so a hybrid key cannot be filed under
//!   the wrong role;
//! * it pulls the hybrid `Pair` types directly from `quip-crypto-primitives`,
//!   so the code path is independent of any future drift in `sc_cli`.
//!
//! Both entry points write to the same on-disk format and are interchangeable
//! for runtime consumption.

use clap::{Parser, ValueEnum};
use quip_crypto_primitives::substrate::{
    ed25519_fndsa512::Pair as HybridGrandpaPair, sr25519_fndsa512::Pair as HybridBabePair,
};
use sc_cli::{Error, KeystoreParams, SharedParams, SubstrateCli};
use sc_keystore::LocalKeystore;
use sc_service::config::{BasePath, KeystoreConfig};
use sp_core::crypto::{ExposeSecret, SecretStringError};
use sp_core::Pair;
use sp_keystore::KeystorePtr;
use std::str::FromStr;

/// Hybrid post-quantum scheme to insert.
#[derive(Debug, Copy, Clone, PartialEq, Eq, ValueEnum)]
#[value(rename_all = "kebab-case")]
pub enum HybridScheme {
    /// Hybrid `sr25519 + FN-DSA-512` (H444) — BABE consensus.
    HybridBabeH444,
    /// Hybrid `ed25519 + FN-DSA-512` (H244) — GRANDPA finality.
    HybridGrandpaH244,
}

/// The `insert-hybrid-key` command.
#[derive(Debug, Clone, Parser)]
#[command(
    name = "insert-hybrid-key",
    about = "Insert a hybrid (post-quantum) BABE or GRANDPA session key into the keystore."
)]
pub struct InsertHybridKeyCmd {
    /// The secret key URI (BIP39 mnemonic or derivation path like `//Alice`).
    /// If the value names a file, the file's contents are used instead.
    #[arg(long)]
    pub suri: String,

    /// Which hybrid post-quantum scheme to insert.
    #[arg(long, value_name = "SCHEME", value_enum, ignore_case = true)]
    pub scheme: HybridScheme,

    #[allow(missing_docs)]
    #[clap(flatten)]
    pub shared_params: SharedParams,

    #[allow(missing_docs)]
    #[clap(flatten)]
    pub keystore_params: KeystoreParams,
}

impl InsertHybridKeyCmd {
    /// Run the command.
    pub fn run<C: SubstrateCli>(&self, cli: &C) -> sc_cli::Result<()> {
        let suri = read_suri(&self.suri)?;
        reject_empty_phrase(&suri)?;

        let base_path = self
            .shared_params
            .base_path()?
            .unwrap_or_else(|| BasePath::from_project("", "", &C::executable_name()));
        let chain_id = self.shared_params.chain_id(self.shared_params.is_dev());
        let chain_spec = cli.load_spec(&chain_id)?;
        let config_dir = base_path.config_dir(chain_spec.id());

        let (keystore_path, password) = match self.keystore_params.keystore_config(&config_dir)? {
            KeystoreConfig::Path { path, password } => (path, password),
            _ => unreachable!("keystore_config always returns Path; qed"),
        };
        // Derive with the keystore's password, as `sc-cli key insert` does.
        // The keystore stores the SURI and re-derives the pair from it on
        // every load with `from_string(&suri, keystore_password)`
        // (`LocalKeystore::key_pair_by_type`). A key derived here without
        // that password would be filed under a public key the keystore then
        // fails to reproduce (`PublicKeyMismatch`), and the validator would
        // not author.
        let password_str = password.as_ref().map(|p| p.expose_secret().as_str());
        if password_str.is_some() && suri_has_password(&suri) {
            return Err(Error::Input(
                "the SURI has its own `///` password, and a keystore password is set: the \
                 keystore password replaces the SURI's when the key is inserted and loaded, so \
                 the stored key would not be the one this SURI gives elsewhere. Remove one of \
                 the two; the SURI is not shown"
                    .into(),
            ));
        }

        // `Public` implements both `AsRef<[u8]>` and `AsRef<InnerPublic>` since
        // upstream `d125cbde` (polkadot-sdk v0.2). Bind the public to a local
        // first, then disambiguate the byte-slice borrow explicitly.
        let (key_type, public_bytes) = match self.scheme {
            HybridScheme::HybridBabeH444 => {
                let pair = HybridBabePair::from_string(&suri, password_str)
                    .map_err(|e| invalid_suri("hybrid-babe-h444", &e))?;
                let key_type = sp_consensus_babe::KEY_TYPE;
                let public = pair.public();
                let bytes: &[u8] = public.as_ref();
                (key_type, bytes.to_vec())
            }
            HybridScheme::HybridGrandpaH244 => {
                let pair = HybridGrandpaPair::from_string(&suri, password_str)
                    .map_err(|e| invalid_suri("hybrid-grandpa-h244", &e))?;
                let key_type = sp_consensus_grandpa::KEY_TYPE;
                let public = pair.public();
                let bytes: &[u8] = public.as_ref();
                (key_type, bytes.to_vec())
            }
        };

        let keystore: KeystorePtr = LocalKeystore::open(keystore_path, password)?.into();

        // `Keystore::insert` returns `Result<(), ()>`, so there is nothing to
        // show. The `()` pattern keeps it that way: if the error ever gains a
        // payload (which could hold the SURI), this stops compiling instead of
        // printing it.
        keystore
            .insert(key_type, &suri, &public_bytes)
            .map_err(|()| {
                Error::Input(format!("keystore insert failed for key_type={key_type:?}"))
            })?;

        // Informational only: never fails the command. Only stored specs are checked (the
        // testnet alias and spec files; the shipped testnet and relaunch specs are raw). The
        // code-built presets are skipped: rendering them, even as non-raw JSON, executes the
        // runtime, about a minute per insert in a debug build.
        let raw_spec = (!is_code_built_preset(&chain_id))
            .then(|| chain_spec.as_json(false).ok())
            .flatten()
            .filter(|json| json.contains("\"raw\""));
        if let Some(note) = genesis_note(raw_spec.as_deref(), &public_bytes) {
            eprintln!("{note}");
        }

        Ok(())
    }
}

/// The error for a SURI that does not parse.
///
/// It names the kind of problem in fixed words and never shows the SURI:
/// `SecretStringError::InvalidFormat` carries a full copy of the input
/// (`InvalidCharacterInfo`), so its `Debug` and `Display` print the
/// mnemonic and the password. Only the variant is used here.
fn invalid_suri(scheme: &str, e: &SecretStringError) -> Error {
    let reason = quip_transaction_crypto::secret_uri::rejection_reason(e);
    Error::Input(format!(
        "invalid SURI for {scheme}: {reason}; the SURI is not shown"
    ))
}

/// The chain ids `load_spec` (`command.rs`) builds from a runtime preset rather than loading
/// stored JSON.
fn is_code_built_preset(chain_id: &str) -> bool {
    matches!(
        chain_id,
        "dev"
            | "local"
            | "rehearsal"
            | "validator_rehearsal"
            | "local3"
            | "local-3"
            | "local_three_validator"
    )
}

/// Printed after a successful insert when the key is not in the chain spec's genesis.
const NOT_IN_GENESIS_NOTE: &str =
    "note: the inserted key is not one of this chain spec's genesis BABE/GRANDPA authorities. \
     That is expected for a validator that registers with set_keys after inserting. For a \
     genesis operator, the likely causes are a keystore password (the genesis key must then be \
     derived from \"<mnemonic>///<password>\") or a different mnemonic";

/// The informational line to print after inserting `public`, if any (Hacken WP2 F-2026-20490,
/// decision 3 item 3). `spec_json` is the raw chain spec, where the genesis BABE and GRANDPA
/// authority lists are stored; `None` (no raw spec, or it could not be rendered) prints nothing.
///
/// The check is a byte search for the key in the raw genesis, not a decode of the authority
/// lists: it is informational and never fails. Comparing against on-chain session keys is the
/// node's startup probe (QUI-2555), where state is already open.
fn genesis_note(spec_json: Option<&str>, public: &[u8]) -> Option<&'static str> {
    let json = spec_json?.to_ascii_lowercase();
    let hex = sp_core::hexdisplay::HexDisplay::from(&public).to_string();
    (!json.contains(&hex)).then_some(NOT_IN_GENESIS_NOTE)
}

/// Rejects a SURI whose text before the first `///` is empty or whitespace-only (`""`, an
/// empty or whitespace-only file, `"///pw"`). sp-core would resolve the empty phrase to the
/// public development phrase and store the public dev key (Hacken WP2 F-2026-0444). `//Alice`,
/// `//Alice///pw` and `/x` have a phrase part and are accepted (dev use; mainnet genesis is
/// guarded by #7). The error does not show the input.
fn reject_empty_phrase(suri: &str) -> sc_cli::Result<()> {
    let phrase = suri.split("///").next().unwrap_or_default();
    if phrase.trim().is_empty() {
        return Err(Error::Input(
            "the secret URI is empty; the secret URI is not shown".into(),
        ));
    }
    Ok(())
}

/// Whether `suri` carries an explicit `///` password, even an empty one.
///
/// Parses with sp-core's own SURI grammar. A SURI that does not parse has no
/// password to conflict with; it is rejected by the derivation instead, with
/// an error that does not show it.
fn suri_has_password(suri: &str) -> bool {
    sp_core::crypto::SecretUri::from_str(suri).is_ok_and(|uri| uri.password.is_some())
}

/// If `suri` names a readable file, return its trimmed contents; otherwise
/// return `suri` as-is.
///
/// Mirrors the file-or-literal handling in `sc_cli::commands::utils::read_uri`
/// without depending on its non-prompted code path.
fn read_suri(suri: &str) -> sc_cli::Result<String> {
    let path = std::path::Path::new(suri);
    if path.is_file() {
        let raw = std::fs::read_to_string(path)
            .map_err(|e| Error::Input(format!("failed to read SURI file {suri}: {e}")))?;
        Ok(raw.trim().to_owned())
    } else {
        Ok(suri.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hybrid_scheme_cli_names_match_sdk_key_schemes() {
        assert_eq!(
            <HybridScheme as ValueEnum>::from_str("hybrid-babe-h444", false),
            Ok(HybridScheme::HybridBabeH444),
        );
        assert_eq!(
            <HybridScheme as ValueEnum>::from_str("hybrid-grandpa-h244", false),
            Ok(HybridScheme::HybridGrandpaH244),
        );
    }

    /// An explicit `///` password, even an empty one, is detected; a SURI
    /// without one, or one that does not parse, is not.
    #[test]
    fn an_explicit_suri_password_is_detected() {
        assert!(suri_has_password(&format!("{PHRASE}///pw")));
        assert!(suri_has_password(&format!("{PHRASE}///")));
        assert!(suri_has_password("//Alice///pw"));
        assert!(!suri_has_password(PHRASE));
        assert!(!suri_has_password("//Alice"));
        assert!(!suri_has_password(&format!("\"{PHRASE}\"///pw")));
    }

    #[test]
    fn a_key_in_the_genesis_gets_no_note_and_a_key_outside_it_does() {
        let key = [0xabu8, 0x01, 0xff];
        let spec_with = r#"{"genesis":{"raw":{"top":{"0x01":"0x0cab01ff00"}}}}"#;
        let spec_without = r#"{"genesis":{"raw":{"top":{"0x01":"0x0c0000"}}}}"#;
        assert_eq!(genesis_note(Some(spec_with), &key), None);
        assert_eq!(
            genesis_note(Some(spec_without), &key),
            Some(NOT_IN_GENESIS_NOTE)
        );
        // An upper-case spec still matches.
        assert_eq!(genesis_note(Some(&spec_with.to_uppercase()), &key), None);
        // No spec: no note, never an error.
        assert_eq!(genesis_note(None, &key), None);
    }

    /// The role is fixed by the scheme: `--key-type` is not an option.
    #[test]
    fn the_key_type_flag_is_rejected() {
        let parsed = InsertHybridKeyCmd::try_parse_from([
            "insert-hybrid-key",
            "--scheme",
            "hybrid-babe-h444",
            "--suri",
            "//Alice",
            "--key-type",
            "gran",
        ]);
        assert!(parsed.is_err(), "--key-type must not parse");
    }

    #[test]
    fn an_empty_phrase_is_rejected_and_dev_uris_are_not() {
        for suri in ["", " ", "\n", "\t\r\n", "///pw", "  ///pw"] {
            let err = reject_empty_phrase(suri).expect_err("empty phrase must be rejected");
            assert!(!err.to_string().contains("pw"), "{err}");
        }
        for suri in ["//Alice", "//Alice///pw", "/x", PHRASE] {
            assert!(reject_empty_phrase(suri).is_ok(), "{suri:?}");
        }
    }

    /// A published BIP-39 test vector, standing in for a secret.
    const PHRASE: &str =
        "legal winner thank year wave sausage worth useful legal winner thank yellow";

    /// The echo came from the SDK error itself: `InvalidFormat` holds a copy
    /// of the SURI. `invalid_suri` keeps only the variant.
    #[test]
    fn the_invalid_suri_error_names_the_problem_without_the_suri() {
        let quoted = format!("\"{PHRASE}///hunter2\"");
        let Err(e) = HybridBabePair::from_string(&quoted, None) else {
            panic!("a quoted SURI must not parse");
        };
        assert!(matches!(e, SecretStringError::InvalidFormat(_)));
        assert!(
            format!("{e:?}").contains("sausage"),
            "the SDK error carries the SURI"
        );

        let shown = invalid_suri("hybrid-babe-h444", &e);
        for text in [format!("{shown}"), format!("{shown:?}")] {
            assert!(text.contains("invalid SURI for hybrid-babe-h444"), "{text}");
            for secret in PHRASE.split(' ').chain(["hunter2"]) {
                assert!(!text.contains(secret), "{text} shows {secret:?}");
            }
        }
    }
}
