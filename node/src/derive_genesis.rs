//! `key derive-genesis`: derive the public genesis values for a relaunch from one mnemonic.
//!
//! An operator gets the stash account (`tx_account_*`, the BABE key's account) and the hybrid
//! BABE (H4) and GRANDPA (H2) publics; a council member, the faucet authority or the Ising spec
//! builder gets the account only (`--account-only`). The output is TOML that pastes into an
//! `[[operator]]` table (or the account fields) of `runtime/src/relaunch-inputs.toml`.
//!
//! The derivation is exactly the keystore's: `insert-hybrid-key` with the same mnemonic (and
//! the node's `--password` set to the `--password-file` contents) files these publics, and the
//! 0.2.0 browser and Python signers give this account for `"<mnemonic>"` (or
//! `"<mnemonic>///<password>"`). The tests below check both.
//!
//! The mnemonic is never printed. With `--generate` it is written to `<DIR>/mnemonic` (mode
//! 0600, never overwritten).

use crate::insert_hybrid_key::{derive_public, read_suri, reject_empty_phrase, HybridScheme};
use clap::{builder::TypedValueParser, Parser, Subcommand};
use quip_crypto_primitives::substrate::sr25519_fndsa512::Public as HybridBabePublic;
use quip_transaction_crypto::account_id_from_public;
use sc_cli::{Error, SubstrateCli};
use sp_core::crypto::{ByteArray, ExposeSecret, SecretString, Ss58AddressFormat, Ss58Codec};
use std::{
    fs::{DirBuilder, OpenOptions},
    io::{Read, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
};
use zeroize::Zeroizing;

/// The `key` subcommands: every stock `sc-cli` one, plus `derive-genesis`.
#[derive(Debug, Subcommand)]
pub enum KeyCmd {
    #[allow(missing_docs)]
    #[command(flatten)]
    Stock(sc_cli::KeySubcommand),

    /// Derive the public genesis values (stash account, hybrid BABE and GRANDPA publics) for a
    /// relaunch from one mnemonic. Prints TOML for relaunch-inputs.toml; never the mnemonic.
    DeriveGenesis(DeriveGenesisCmd),
}

impl KeyCmd {
    /// Run the command.
    pub fn run<C: SubstrateCli>(&self, cli: &C) -> sc_cli::Result<()> {
        match self {
            Self::Stock(cmd) => cmd.run(cli),
            Self::DeriveGenesis(cmd) => cmd.run(),
        }
    }
}

/// The `key derive-genesis` command.
#[derive(Debug, Clone, Parser)]
pub struct DeriveGenesisCmd {
    /// Generate a fresh 24-word BIP-39 mnemonic and write it to `<DIR>/mnemonic` (mode 0600).
    /// Needs --out. The mnemonic is never printed; back the file up offline.
    #[arg(long, requires = "out", conflicts_with = "suri")]
    pub generate: bool,

    /// Write `mnemonic` (with --generate) and `public.toml` here. Created with mode 0700 if it
    /// does not exist. Existing files are never overwritten.
    #[arg(long, value_name = "DIR")]
    pub out: Option<PathBuf>,

    /// A file holding the bare mnemonic (its 12-24 words, no `//path` and no `///password`).
    /// Only a file: a mnemonic typed on the command line would land in shell history and the
    /// process list. Without this or --generate you are prompted, and the input is not shown.
    #[arg(long, value_name = "FILE", value_parser = clap::builder::StringValueParser::new().map(SecretString::new))]
    pub suri: Option<SecretString>,

    /// The validator keystore's password, in a file read verbatim. Use the same file (or the same
    /// text) as the node's --password option. Write it with `printf '%s' "$pw" > file`: a line
    /// break is refused, since the signers take the password as `<mnemonic>///<password>`.
    #[arg(long, value_name = "FILE")]
    pub password_file: Option<PathBuf>,

    /// Print only the account (`tx_account_ss58`, `tx_account_hex`): for a council member, the
    /// faucet authority or the Ising spec builder.
    #[arg(long, conflicts_with = "operator")]
    pub account_only: bool,

    /// The operator's position (1-3). Adds `operator = N` and
    /// `hostname = "bootnode-N.aglais.quip.network"`, the cross-check fields of its
    /// `[[operator]]` table.
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u8).range(1..=3))]
    pub operator: Option<u8>,
}

/// The public values one mnemonic gives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Bundle {
    pub babe_pub: Vec<u8>,
    pub grandpa_pub: Vec<u8>,
    pub account: [u8; 32],
}

/// Derive the bundle exactly as the keystore derives the inserted keys:
/// `from_string(phrase, password)` for each scheme. The account is the BABE key's.
pub(crate) fn derive(phrase: &str, password: Option<&str>) -> sc_cli::Result<Bundle> {
    let (_, babe_pub) = derive_public(HybridScheme::HybridBabeH444, phrase, password)?;
    let (_, grandpa_pub) = derive_public(HybridScheme::HybridGrandpaH244, phrase, password)?;
    let public = HybridBabePublic::from_slice(&babe_pub)
        .map_err(|()| Error::Input("the derived BABE public has the wrong length".into()))?;
    let account: [u8; 32] = account_id_from_public(&public).into();
    Ok(Bundle {
        babe_pub,
        grandpa_pub,
        account,
    })
}

fn hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(2 + bytes.len() * 2);
    s.push_str("0x");
    for b in bytes {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

/// The SS58 address of `account` under the runtime's prefix (the one relaunch-inputs.toml
/// cross-checks).
fn ss58(account: [u8; 32]) -> String {
    let prefix = quip_protocol_runtime::configs::SS58Prefix::get();
    sp_core::crypto::AccountId32::from(account)
        .to_ss58check_with_version(Ss58AddressFormat::custom(u16::from(prefix)))
}

/// The TOML lines for relaunch-inputs.toml.
pub(crate) fn render(bundle: &Bundle, account_only: bool, operator: Option<u8>) -> String {
    let mut out = String::new();
    if let Some(n) = operator {
        out.push_str(&format!("operator = {n}\n"));
        out.push_str(&format!(
            "hostname = \"bootnode-{n}.aglais.quip.network\"\n"
        ));
    }
    out.push_str(&format!("tx_account_ss58 = \"{}\"\n", ss58(bundle.account)));
    out.push_str(&format!("tx_account_hex = \"{}\"\n", hex(&bundle.account)));
    if !account_only {
        out.push_str(&format!("babe_pub = \"{}\"\n", hex(&bundle.babe_pub)));
        out.push_str(&format!("grandpa_pub = \"{}\"\n", hex(&bundle.grandpa_pub)));
    }
    out
}

/// The bare mnemonic: refuses an empty phrase, any `/` (a path or an inline `///` password;
/// the password goes in --password-file), anything that is not an English BIP-39 phrase, and
/// the public development phrase.
fn check_bare_mnemonic(phrase: &str) -> sc_cli::Result<()> {
    reject_empty_phrase(phrase)?;
    if phrase.contains('/') {
        return Err(Error::Input(
            "the mnemonic must be bare: no `//path` and no `///password` (pass the password \
             with --password-file); the input is not shown"
                .into(),
        ));
    }
    let Ok(mnemonic) = bip39::Mnemonic::parse_in_normalized(bip39::Language::English, phrase)
    else {
        return Err(Error::Input(
            "the input is not an English BIP-39 mnemonic (12-24 words with a valid checksum); \
             the input is not shown"
                .into(),
        ));
    };
    // By entropy, not by text: a variant of the phrase (other spacing or case) derives the same
    // development keys.
    let dev =
        bip39::Mnemonic::parse_in_normalized(bip39::Language::English, sp_core::crypto::DEV_PHRASE)
            .expect("the development phrase is a valid mnemonic");
    if mnemonic.to_entropy() == dev.to_entropy() {
        return Err(Error::Input(
            "this is the public development mnemonic; genesis keys must be fresh".into(),
        ));
    }
    Ok(())
}

/// The password from --password-file, verbatim: refused when empty, not UTF-8, or containing a
/// line break.
fn read_password(path: &Path) -> sc_cli::Result<Zeroizing<String>> {
    let mut raw = Zeroizing::new(Vec::new());
    std::fs::File::open(path)?.read_to_end(&mut raw)?;
    let text = Zeroizing::new(String::from_utf8(raw.to_vec()).map_err(|_| {
        Error::Input("the password file is not UTF-8; the password is not shown".into())
    })?);
    if text.is_empty() {
        return Err(Error::Input(
            "the password file is empty; leave out --password-file for a keystore without a \
             password"
                .into(),
        ));
    }
    if text.contains(['\n', '\r']) {
        return Err(Error::Input(
            "the password file contains a line break. The signers take the password as \
             `<mnemonic>///<password>`, which cannot hold one, so the stash would be unusable \
             there. Write the file with `printf '%s' \"$pw\" > file` and use the same file as \
             the node's --password-filename; the password is not shown"
                .into(),
        ));
    }
    Ok(text)
}

/// Create `dir` (mode 0700) if it does not exist.
fn ensure_dir(dir: &Path) -> sc_cli::Result<()> {
    if !dir.is_dir() {
        DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    }
    Ok(())
}

/// Create `path` with `mode`, refusing an existing file, and write `contents`.
fn write_new(path: &Path, mode: u32, contents: &[u8]) -> sc_cli::Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(path)
        .map_err(|e| {
            Error::Input(format!(
                "cannot create {} ({e}); existing files are never overwritten",
                path.display()
            ))
        })?;
    file.write_all(contents)?;
    file.sync_all()?;
    Ok(())
}

/// A fresh 24-word English mnemonic from 32 bytes of OS randomness.
fn generate_mnemonic() -> sc_cli::Result<Zeroizing<String>> {
    let mut entropy = Zeroizing::new([0u8; 32]);
    getrandom::getrandom(&mut entropy[..])
        .map_err(|e| Error::Input(format!("no OS randomness: {e}")))?;
    let mnemonic = bip39::Mnemonic::from_entropy_in(bip39::Language::English, &entropy[..])
        .map_err(|_| Error::Input("mnemonic generation failed".into()))?;
    Ok(Zeroizing::new(mnemonic.to_string()))
}

impl DeriveGenesisCmd {
    /// Run the command.
    pub fn run(&self) -> sc_cli::Result<()> {
        let password = self
            .password_file
            .as_deref()
            .map(read_password)
            .transpose()?;
        let public_toml = self.out.as_ref().map(|dir| dir.join("public.toml"));
        if let Some(path) = &public_toml {
            if path.exists() {
                return Err(Error::Input(format!(
                    "{} exists; existing files are never overwritten",
                    path.display()
                )));
            }
        }

        let (bundle, mnemonic_path) = if self.generate {
            let dir = self
                .out
                .as_deref()
                .expect("clap: --generate requires --out");
            let phrase = generate_mnemonic()?;
            check_bare_mnemonic(&phrase)?;
            let bundle = derive(&phrase, password.as_deref().map(String::as_str))?;
            ensure_dir(dir)?;
            let path = dir.join("mnemonic");
            let mut contents = Zeroizing::new(phrase.as_bytes().to_vec());
            contents.push(b'\n');
            write_new(&path, 0o600, &contents)?;
            (bundle, Some(path))
        } else {
            if let Some(suri) = &self.suri {
                if !Path::new(suri.expose_secret()).is_file() {
                    return Err(Error::Input(
                        "--suri takes a file holding the mnemonic, not the mnemonic itself (it \
                         would land in shell history and the process list); leave --suri out to \
                         be prompted. The value is not shown"
                            .into(),
                    ));
                }
            }
            let input = read_suri(
                self.suri.as_ref().map(|s| s.expose_secret().as_str()),
                || rpassword::prompt_password("Mnemonic (input hidden): "),
            )?;
            let phrase = input.as_str();
            check_bare_mnemonic(phrase)?;
            (
                derive(phrase, password.as_deref().map(String::as_str))?,
                None,
            )
        };

        let toml = render(&bundle, self.account_only, self.operator);
        print!("{toml}");
        if let Some(path) = &public_toml {
            ensure_dir(path.parent().expect("joined onto --out"))?;
            write_new(path, 0o644, toml.as_bytes())?;
        }
        match mnemonic_path {
            Some(path) => eprintln!(
                "The lines above are public and safe to share. The mnemonic is in {} (mode \
                 0600): back it up offline and never share it.",
                path.display()
            ),
            None => eprintln!(
                "The lines above are public and safe to share. Never share the mnemonic or the \
                 password they come from."
            ),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::insert_hybrid_key::HybridScheme;
    use quip_crypto_primitives::substrate::{ed25519_fndsa512, sr25519_fndsa512};
    use sc_keystore::LocalKeystore;
    use sp_core::Pair as _;
    use sp_keystore::Keystore;

    /// The signers' golden vectors (`crates/transaction-crypto-core`), generated from the H4
    /// signer the browser and Python signers wrap.
    const GOLDEN: &str =
        include_str!("../../crates/transaction-crypto-core/tests/golden_vectors.txt");
    /// The phrase and password the golden `bip39_public` and `bip39_pw_public` come from
    /// (`generate_golden_vectors.rs`).
    const GOLDEN_PHRASE: &str = sp_core::crypto::DEV_PHRASE;
    const GOLDEN_PASSWORD: &str = "hunter2";

    fn golden(key: &str) -> String {
        GOLDEN
            .lines()
            .find_map(|l| l.trim().strip_prefix(&format!("{key}=")).map(str::to_owned))
            .unwrap_or_else(|| panic!("golden key {key}"))
    }

    /// What the 0.2.0 browser and Python signers derive for `uri`: the shared core's
    /// `seed_from_secret_uri_into`, `public_key_from_seed` and `checked_account_id_from_public`
    /// (the wasm and PyO3 bindings call exactly these).
    fn signer_account(uri: &str) -> ([u8; 32], Vec<u8>) {
        let mut seed = Zeroizing::new([0u8; quip_transaction_crypto_core::COMPONENT_SEEDS_LEN]);
        quip_transaction_crypto_core::seed_from_secret_uri_into(uri, &mut seed).unwrap();
        let public = quip_transaction_crypto_core::public_key_from_seed(&seed[..]).unwrap();
        let account =
            quip_transaction_crypto_core::checked_account_id_from_public(&public).unwrap();
        (account, public.to_vec())
    }

    #[derive(Debug, Parser)]
    struct TestCli {
        #[command(subcommand)]
        key: KeyCmd,
    }

    fn parse(args: &[&str]) -> Result<KeyCmd, clap::Error> {
        TestCli::try_parse_from(std::iter::once("key").chain(args.iter().copied())).map(|c| c.key)
    }

    #[test]
    fn the_stock_key_subcommands_still_parse() {
        assert!(matches!(parse(&["generate"]).unwrap(), KeyCmd::Stock(_)));
        assert!(matches!(
            parse(&["inspect", "//Alice"]).unwrap(),
            KeyCmd::Stock(_)
        ));
        assert!(matches!(
            parse(&["generate-node-key"]).unwrap(),
            KeyCmd::Stock(_)
        ));
        assert!(matches!(
            parse(&[
                "insert",
                "--suri",
                "//Alice",
                "--key-type",
                "babe",
                "--scheme",
                "sr25519"
            ])
            .unwrap(),
            KeyCmd::Stock(_)
        ));
    }

    #[test]
    fn derive_genesis_flags_parse_and_conflict() {
        let KeyCmd::DeriveGenesis(cmd) = parse(&[
            "derive-genesis",
            "--generate",
            "--out",
            "d",
            "--operator",
            "2",
        ])
        .unwrap() else {
            panic!("derive-genesis")
        };
        assert!(cmd.generate && cmd.operator == Some(2) && cmd.out == Some("d".into()));
        assert!(matches!(
            parse(&["derive-genesis"]).unwrap(),
            KeyCmd::DeriveGenesis(_)
        ));
        for bad in [
            &["derive-genesis", "--generate"][..],
            &["derive-genesis", "--generate", "--out", "d", "--suri", "f"],
            &["derive-genesis", "--account-only", "--operator", "1"],
            &["derive-genesis", "--operator", "0"],
            &["derive-genesis", "--operator", "4"],
        ] {
            assert!(parse(bad).is_err(), "{bad:?} parses");
        }
    }

    #[test]
    fn the_parsed_command_does_not_show_the_suri() {
        let cmd = parse(&["derive-genesis", "--suri", "secret words here"]).unwrap();
        assert!(!format!("{cmd:?}").contains("secret words"));
    }

    /// Signer parity: the account and BABE public equal the signers' golden vectors and what the
    /// signers' shared core derives, without and with a password.
    #[test]
    fn the_account_is_the_signers_account() {
        for (password, golden_key, uri) in [
            (None, "bip39_public", GOLDEN_PHRASE.to_string()),
            (
                Some(GOLDEN_PASSWORD),
                "bip39_pw_public",
                format!("{GOLDEN_PHRASE}///{GOLDEN_PASSWORD}"),
            ),
        ] {
            let bundle = derive(GOLDEN_PHRASE, password).unwrap();
            assert_eq!(
                hex(&bundle.babe_pub)[2..],
                golden(golden_key),
                "{golden_key}"
            );
            let (account, public) = signer_account(&uri);
            assert_eq!(bundle.babe_pub, public, "{golden_key}: public");
            assert_eq!(bundle.account, account, "{golden_key}: account");
            let account_only = render(&bundle, true, None);
            assert_eq!(account_only.lines().count(), 2);
            assert!(account_only.contains(&hex(&account)));
            assert!(render(&bundle, false, None).starts_with(&account_only));
        }
        // The password changes everything.
        assert_ne!(
            derive(GOLDEN_PHRASE, None).unwrap().account,
            derive(GOLDEN_PHRASE, Some(GOLDEN_PASSWORD))
                .unwrap()
                .account
        );
    }

    /// Keystore parity: inserting the mnemonic as `insert-hybrid-key` does (with the keystore
    /// password the node is started with) files exactly the derived publics, and the keystore,
    /// reopened, signs with them.
    #[test]
    fn the_keystore_files_the_derived_publics() {
        for password in [None, Some("a keystore password")] {
            let bundle = derive(GOLDEN_PHRASE, password).unwrap();
            let dir = tempfile::tempdir().unwrap();
            let open = || {
                LocalKeystore::open(dir.path(), password.map(|p| SecretString::new(p.into())))
                    .unwrap()
            };
            let keystore = open();
            for (scheme, public) in [
                (HybridScheme::HybridBabeH444, &bundle.babe_pub),
                (HybridScheme::HybridGrandpaH244, &bundle.grandpa_pub),
            ] {
                let (key_type, inserted) = derive_public(scheme, GOLDEN_PHRASE, password).unwrap();
                assert_eq!(&inserted, public, "{scheme:?} {password:?}");
                keystore.insert(key_type, GOLDEN_PHRASE, &inserted).unwrap();
            }
            drop(keystore);
            let keystore = open();
            let msg = b"derive-genesis";
            let babe = sr25519_fndsa512::Public::from_slice(&bundle.babe_pub).unwrap();
            let sig = keystore
                .sign_with(
                    sp_consensus_babe::KEY_TYPE,
                    sr25519_fndsa512::CRYPTO_ID,
                    &bundle.babe_pub,
                    msg,
                )
                .unwrap()
                .expect("the keystore holds the BABE key");
            let sig = sr25519_fndsa512::Signature::from_slice(&sig).unwrap();
            assert!(sr25519_fndsa512::Pair::verify(&sig, msg, &babe));
            let grandpa = ed25519_fndsa512::Public::from_slice(&bundle.grandpa_pub).unwrap();
            let sig = keystore
                .sign_with(
                    sp_consensus_grandpa::KEY_TYPE,
                    ed25519_fndsa512::CRYPTO_ID,
                    &bundle.grandpa_pub,
                    msg,
                )
                .unwrap()
                .expect("the keystore holds the GRANDPA key");
            let sig = ed25519_fndsa512::Signature::from_slice(&sig).unwrap();
            assert!(ed25519_fndsa512::Pair::verify(&sig, msg, &grandpa));
        }
    }

    #[test]
    fn only_a_fresh_bare_mnemonic_is_accepted() {
        let fresh = generate_mnemonic().unwrap();
        assert_eq!(fresh.split(' ').count(), 24);
        check_bare_mnemonic(&fresh).unwrap();
        for bad in [
            String::new(),
            "   ".into(),
            "//Alice".into(),
            format!("{}//0", fresh.as_str()),
            format!("{}///pw", fresh.as_str()),
            "0x".to_owned() + &"11".repeat(32),
            "notaword ".repeat(12).trim().to_owned(),
            GOLDEN_PHRASE.into(),
            GOLDEN_PHRASE.replace(' ', "  "),
            format!(" {} ", GOLDEN_PHRASE.to_uppercase()),
        ] {
            let err = check_bare_mnemonic(&bad).expect_err(&bad).to_string();
            assert!(!err.contains(fresh.as_str()), "the error shows the input");
        }
    }

    /// `--suri` takes only a file: a mnemonic given as its value is refused, unshown.
    #[test]
    fn the_suri_must_be_a_file() {
        let phrase = generate_mnemonic().unwrap();
        let cmd = DeriveGenesisCmd {
            generate: false,
            out: None,
            suri: Some(SecretString::new(phrase.to_string())),
            password_file: None,
            account_only: true,
            operator: None,
        };
        let err = cmd.run().expect_err("a literal mnemonic").to_string();
        assert!(err.contains("--suri takes a file"), "{err}");
        assert!(
            !err.contains(phrase.as_str()),
            "the error shows the mnemonic"
        );
    }

    #[test]
    fn the_password_file_is_read_verbatim_and_checked() {
        let dir = tempfile::tempdir().unwrap();
        let file = |name: &str, bytes: &[u8]| {
            let p = dir.path().join(name);
            std::fs::write(&p, bytes).unwrap();
            p
        };
        assert_eq!(
            read_password(&file("ok", b" pw with spaces "))
                .unwrap()
                .as_str(),
            " pw with spaces "
        );
        for (name, bytes) in [
            ("empty", &b""[..]),
            ("newline", b"Zq9pass\n"),
            ("crlf", b"Zq9pass\r\n"),
            ("inner", b"Zq9\npass"),
            ("binary", b"\xff\xfe"),
        ] {
            let err = read_password(&file(name, bytes))
                .expect_err(name)
                .to_string();
            assert!(!err.contains("Zq9"), "{name}: the error shows the password");
        }
    }

    #[test]
    fn generate_writes_a_private_mnemonic_and_never_overwrites() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("operator-2");
        let cmd = |generate: bool| DeriveGenesisCmd {
            generate,
            out: Some(out.clone()),
            suri: (!generate)
                .then(|| SecretString::new(out.join("mnemonic").display().to_string())),
            password_file: None,
            account_only: false,
            operator: Some(2),
        };
        cmd(true).run().unwrap();
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&out.join("mnemonic")), 0o600);
        assert_eq!(mode(&out), 0o700);
        let phrase = std::fs::read_to_string(out.join("mnemonic")).unwrap();
        let public = std::fs::read_to_string(out.join("public.toml")).unwrap();
        assert!(!public.contains(phrase.trim()));
        assert_eq!(
            public,
            render(&derive(phrase.trim(), None).unwrap(), false, Some(2))
        );
        // A second run refuses: public.toml exists, and the mnemonic is untouched.
        assert!(cmd(true).run().is_err());
        assert_eq!(
            std::fs::read_to_string(out.join("mnemonic")).unwrap(),
            phrase
        );
        // Re-deriving from the written file into a fresh directory gives the same lines.
        std::fs::remove_file(out.join("public.toml")).unwrap();
        cmd(false).run().unwrap();
        assert_eq!(
            std::fs::read_to_string(out.join("public.toml")).unwrap(),
            public
        );
    }

    /// The output pastes into relaunch-inputs.toml: the runtime's own reader and SS58 check
    /// accept it as an operator table.
    #[test]
    fn the_output_pastes_into_relaunch_inputs() {
        use quip_protocol_runtime::relaunch_inputs::{parse, ss58_account};
        let bundle = derive(&generate_mnemonic().unwrap(), Some("pw")).unwrap();
        let mut text = String::from(
            "launch_at = \"\"\ncouncil = []\nfaucet_authority = \"\"\nising_spec_builder = \"\"\n",
        );
        for n in 1..=3u8 {
            text.push_str("[[operator]]\n");
            text.push_str(&render(&bundle, false, Some(n)));
        }
        let inputs = parse(&text).unwrap();
        assert_eq!(inputs.operators.len(), 3);
        let op = &inputs.operators[1];
        assert_eq!(op.operator, Some(2));
        assert_eq!(op.hostname, "bootnode-2.aglais.quip.network");
        assert_eq!(op.tx_account_hex, hex(&bundle.account));
        assert_eq!(op.babe_pub, hex(&bundle.babe_pub));
        assert_eq!(op.grandpa_pub, hex(&bundle.grandpa_pub));
        let (prefix, account) = ss58_account(&op.tx_account_ss58).unwrap();
        assert_eq!(prefix, quip_protocol_runtime::configs::SS58Prefix::get());
        assert_eq!(account, bundle.account);
        // The preset requires each operator's stash to be its BABE key's account; the printed
        // stash is that by construction.
        let babe = HybridBabePublic::from_slice(&bundle.babe_pub).unwrap();
        let derived: [u8; 32] = account_id_from_public(&babe).into();
        assert_eq!(
            derived, bundle.account,
            "the stash is the BABE key's account"
        );
    }
}
