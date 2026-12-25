//! `insert-hybrid-key` never echoes the secret URI (GregoAI wp-2 G-001).
//!
//! These tests drive the real `quip-network-node` binary and read what an
//! operator would see on the terminal: stdout and stderr of a failed insert.
//! A SURI that `sp-core` rejects for its *format* (a byte-order mark, a quote,
//! a line break) comes back as `SecretStringError::InvalidFormat`, whose
//! `InvalidCharacterInfo` holds a full copy of the input. Printing that error
//! printed the mnemonic and the password.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

/// A valid BIP-39 test mnemonic (the `7f7f…` vector of the reference
/// implementation). It is a published test vector, not a real secret, but the
/// tests treat it as one: no word of it may reach the terminal.
const PHRASE: &str = "legal winner thank year wave sausage worth useful legal winner thank yellow";
/// A password that is just as secret as the phrase.
const PASSWORD: &str = "Tr0ub4dor-hunter2";

const SCHEMES: [&str; 2] = ["hybrid-babe-h444", "hybrid-grandpa-h244"];

/// A fresh, empty directory under the system temp dir, removed on drop so
/// no SURI file or keystore is left behind.
struct ScratchDir(PathBuf);

impl ScratchDir {
    fn join(&self, name: impl AsRef<Path>) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn scratch_dir() -> ScratchDir {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "quip-insert-hybrid-key-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create scratch dir");
    ScratchDir(dir)
}

fn insert(scheme: &str, suri: &str, base_path: &Path) -> Output {
    insert_with(scheme, suri, base_path, &[])
}

fn insert_with(scheme: &str, suri: &str, base_path: &Path, extra: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_quip-network-node"))
        .args([
            "insert-hybrid-key",
            "--dev",
            "--scheme",
            scheme,
            "--suri",
            suri,
        ])
        .arg("--base-path")
        .arg(base_path)
        .args(extra)
        .output()
        .expect("run quip-network-node")
}

/// The secret fragments the output shows: each phrase word and the
/// password, matched case-insensitively so an escaped or re-cased copy also
/// counts.
fn echoed(out: &Output) -> Vec<&'static str> {
    let shown = format!(
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
    .to_lowercase();
    PHRASE
        .split(' ')
        .chain([PASSWORD])
        .filter(|secret| shown.contains(&secret.to_lowercase()))
        .collect()
}

/// What is wrong with a rejected insert's output, if anything.
fn rejection_problems(what: &str, out: &Output) -> Vec<String> {
    let mut problems = Vec::new();
    if out.status.success() {
        problems.push(format!("{what}: the insert should have failed"));
    }
    let stderr = String::from_utf8_lossy(&out.stderr);
    if !stderr.contains("invalid SURI") {
        problems.push(format!("{what}: stderr does not say the SURI is invalid"));
    }
    let shown = echoed(out);
    if !shown.is_empty() {
        problems.push(format!(
            "{what}: the output shows the secret fragments {shown:?}"
        ));
    }
    problems
}

/// Inputs that `sp-core` rejects for their format, each given both as a file
/// (the recommended form) and, where a shell could pass it, as a literal.
fn malformed_files() -> Vec<(&'static str, String)> {
    vec![
        ("a double-quoted phrase", format!("\"{PHRASE}\"\n")),
        ("a single-quoted phrase", format!("'{PHRASE}'\n")),
        (
            "one word per line",
            format!("{}\n", PHRASE.replace(' ', "\n")),
        ),
        (
            "a password with a line break",
            format!("{PHRASE}///{PASSWORD}\nx\n"),
        ),
    ]
}

#[test]
fn a_malformed_suri_file_is_rejected_without_echo() {
    let dir = scratch_dir();
    let mut problems = Vec::new();
    for scheme in SCHEMES {
        for (i, (what, contents)) in malformed_files().into_iter().enumerate() {
            let file = dir.join(format!("suri-{scheme}-{i}"));
            std::fs::write(&file, contents).expect("write SURI file");
            let what = format!("{scheme}, file with {what}");
            let out = insert(scheme, file.to_str().unwrap(), &dir.join("base"));
            problems.extend(rejection_problems(&what, &out));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn a_malformed_literal_suri_is_rejected_without_echo() {
    let dir = scratch_dir();
    let mut problems = Vec::new();
    for scheme in SCHEMES {
        for (what, literal) in [
            ("a trailing newline", format!("{PHRASE}\n")),
            ("a trailing carriage return", format!("{PHRASE}\r")),
            ("a double-quoted phrase", format!("\"{PHRASE}\"")),
        ] {
            let what = format!("{scheme}, literal with {what}");
            problems.extend(rejection_problems(
                &what,
                &insert(scheme, &literal, &dir.join("base")),
            ));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// The positive control: the same harness inserts a well-formed SURI, so the
/// rejections above are not an artefact of how the binary is driven.
#[test]
fn a_well_formed_suri_file_is_inserted() {
    let dir = scratch_dir();
    for scheme in SCHEMES {
        let file = dir.join(format!("suri-{scheme}"));
        std::fs::write(&file, format!("{PHRASE}\n")).expect("write SURI file");
        let out = insert(scheme, file.to_str().unwrap(), &dir.join("base"));
        assert!(
            out.status.success(),
            "{scheme}: insert failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(echoed(&out).is_empty(), "{scheme}: {:?}", echoed(&out));
    }
}

/// The keystore file names under `base`: `<key type hex><public key hex>`.
fn keystore_entries(base: &Path) -> Vec<String> {
    let keystore = base.join("chains").join("dev").join("keystore");
    let mut names: Vec<String> = std::fs::read_dir(&keystore)
        .unwrap_or_else(|e| panic!("read {}: {e}", keystore.display()))
        .map(|entry| {
            entry
                .expect("keystore entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    names.sort();
    names
}

/// A SURI file saved with a UTF-8 byte-order mark (Windows editors do this)
/// inserts the same key as the plain file.
#[test]
fn a_suri_file_with_a_byte_order_mark_inserts_the_same_key() {
    let dir = scratch_dir();
    for scheme in SCHEMES {
        let plain = dir.join(format!("plain-{scheme}"));
        let bom = dir.join(format!("bom-{scheme}"));
        std::fs::write(&plain, format!("{PHRASE}\n")).expect("write SURI file");
        std::fs::write(&bom, format!("\u{feff}{PHRASE}\r\n")).expect("write SURI file");

        let plain_base = dir.join(format!("plain-base-{scheme}"));
        let bom_base = dir.join(format!("bom-base-{scheme}"));
        for (file, base) in [(&plain, &plain_base), (&bom, &bom_base)] {
            let out = insert(scheme, file.to_str().unwrap(), base);
            assert!(
                out.status.success(),
                "{scheme}: insert of {} failed: {}",
                file.display(),
                String::from_utf8_lossy(&out.stderr)
            );
            assert!(echoed(&out).is_empty(), "{scheme}: {:?}", echoed(&out));
        }
        let plain_keys = keystore_entries(&plain_base);
        assert_eq!(plain_keys.len(), 1, "{scheme}: {plain_keys:?}");
        assert_eq!(keystore_entries(&bom_base), plain_keys, "{scheme}");
    }
}

/// The keystore stores the SURI and re-derives the key with its own password
/// on every load (`LocalKeystore::key_pair_by_type`). A key inserted on a node
/// run with `--password` must be the one that password derives, or it fails
/// to load with `PublicKeyMismatch` and the validator does not author
/// (design v2 §7).
#[test]
fn a_key_inserted_under_a_keystore_password_loads_with_it() {
    use quip_crypto_primitives::substrate::{ed25519_fndsa512, sr25519_fndsa512};
    use sc_keystore::LocalKeystore;
    use sp_core::crypto::{ByteArray, Pair, SecretString};

    const KEYSTORE_PASSWORD: &str = "keystore-pw";
    let dir = scratch_dir();
    let file = dir.join("suri");
    std::fs::write(&file, format!("{PHRASE}\n")).expect("write SURI file");
    for scheme in SCHEMES {
        let base = dir.join(format!("base-{scheme}"));
        let out = insert_with(
            scheme,
            file.to_str().unwrap(),
            &base,
            &["--password", KEYSTORE_PASSWORD],
        );
        assert!(
            out.status.success(),
            "{scheme}: insert failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let keystore = LocalKeystore::open(
            base.join("chains").join("dev").join("keystore"),
            Some(SecretString::new(KEYSTORE_PASSWORD.to_owned())),
        )
        .expect("open keystore");
        let loaded = match scheme {
            "hybrid-babe-h444" => {
                let want = sr25519_fndsa512::Pair::from_string(PHRASE, Some(KEYSTORE_PASSWORD))
                    .expect("pair")
                    .public();
                let found = keystore
                    .key_pair::<sp_consensus_babe::AuthorityPair>(&want.clone().into())
                    .expect("the key loads without PublicKeyMismatch");
                found.map(|pair| pair.public().to_raw_vec() == want.to_raw_vec())
            }
            _ => {
                let want = ed25519_fndsa512::Pair::from_string(PHRASE, Some(KEYSTORE_PASSWORD))
                    .expect("pair")
                    .public();
                let found = keystore
                    .key_pair::<sp_consensus_grandpa::AuthorityPair>(&want.clone().into())
                    .expect("the key loads without PublicKeyMismatch");
                found.map(|pair| pair.public().to_raw_vec() == want.to_raw_vec())
            }
        };
        assert_eq!(
            loaded,
            Some(true),
            "{scheme}: the inserted key is not the one the keystore password derives"
        );
        assert_eq!(keystore_entries(&base).len(), 1, "{scheme}");
    }
}

/// With a keystore password set, the keystore password replaces a SURI's own
/// `///` password at insert and at load, so the stored key would not be the
/// one `phrase///pw` gives elsewhere (the signers, `derive_genesis_keys`). The insert
/// is refused, without showing the SURI, and nothing is written.
#[test]
fn a_suri_password_and_a_keystore_password_together_are_refused() {
    let dir = scratch_dir();
    for (i, suri) in [format!("{PHRASE}///{PASSWORD}"), format!("{PHRASE}///")]
        .iter()
        .enumerate()
    {
        let file = dir.join(format!("suri-{i}"));
        std::fs::write(&file, format!("{suri}\n")).expect("write SURI file");
        for scheme in SCHEMES {
            let base = dir.join(format!("base-{scheme}-{i}"));
            let out = insert_with(
                scheme,
                file.to_str().unwrap(),
                &base,
                &["--password", "kspw"],
            );
            assert!(!out.status.success(), "{scheme}: must be refused");
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert!(stderr.contains("own `///` password"), "{scheme}: {stderr}");
            assert!(echoed(&out).is_empty(), "{scheme}: {:?}", echoed(&out));
            let keystore = base.join("chains").join("dev").join("keystore");
            let entries = std::fs::read_dir(&keystore).map(|d| d.count()).unwrap_or(0);
            assert_eq!(entries, 0, "{scheme}: nothing may be written");

            // Without a keystore password the same SURI inserts.
            let control = insert(
                scheme,
                file.to_str().unwrap(),
                &dir.join(format!("ok-{scheme}-{i}")),
            );
            assert!(
                control.status.success(),
                "{scheme}: {}",
                String::from_utf8_lossy(&control.stderr)
            );
        }
    }
}

/// `--password-filename` is read verbatim: a password file holding
/// "secret\n" is the password "secret\n". A key inserted with it loads under
/// that file (the node started with the same option) and not under
/// `--password secret`. This pins why the help says to reuse the node's own
/// option.
#[test]
fn a_password_file_is_read_verbatim_including_its_newline() {
    use quip_crypto_primitives::substrate::sr25519_fndsa512;
    use sc_keystore::LocalKeystore;
    use sp_core::crypto::{Pair, SecretString};

    let dir = scratch_dir();
    let suri_file = dir.join("suri");
    std::fs::write(&suri_file, format!("{PHRASE}\n")).expect("write SURI file");
    let password_file = dir.join("keystore-password");
    std::fs::write(&password_file, "secret\n").expect("write password file");
    let base = dir.join("base");
    let out = insert_with(
        "hybrid-babe-h444",
        suri_file.to_str().unwrap(),
        &base,
        &["--password-filename", password_file.to_str().unwrap()],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let keystore_dir = base.join("chains").join("dev").join("keystore");
    let open = |password: &str| {
        LocalKeystore::open(&keystore_dir, Some(SecretString::new(password.to_owned())))
            .expect("open keystore")
    };
    let public = |password: &str| {
        sr25519_fndsa512::Pair::from_string(PHRASE, Some(password))
            .expect("pair")
            .public()
    };
    // The node started with the same file loads the key.
    let with_file = open("secret\n")
        .key_pair::<sp_consensus_babe::AuthorityPair>(&public("secret\n").into())
        .expect("loads with the file's password");
    assert!(
        with_file.is_some(),
        "the key is the one the file's verbatim password derives"
    );
    // A node started with `--password secret` does not find a key for it.
    let with_flag = open("secret")
        .key_pair::<sp_consensus_babe::AuthorityPair>(&public("secret").into())
        .expect("lookup");
    assert!(
        with_flag.is_none(),
        "no key exists for the password without the newline"
    );
}

/// After an insert, a key that is not a genesis authority of the chain spec gets an
/// informational line; a genesis authority's key does not (Hacken WP2 F-2026-20490, decision 3
/// item 3). The check reads raw specs only, so the test builds the raw `--dev` spec once (one
/// authority, Alice: `//Alice`) and inserts against that file.
#[test]
fn a_non_genesis_key_gets_an_informational_line() {
    let dir = scratch_dir();
    let spec = dir.join("dev-raw.json");
    let built = Command::new(env!("CARGO_BIN_EXE_quip-network-node"))
        .args([
            "build-spec",
            "--chain",
            "dev",
            "--raw",
            "--disable-default-bootnode",
        ])
        .output()
        .expect("run build-spec");
    assert!(
        built.status.success(),
        "build-spec: {}",
        String::from_utf8_lossy(&built.stderr)
    );
    std::fs::write(&spec, &built.stdout).expect("write raw spec");

    let insert_on_spec = |scheme: &str, suri: &str, base: &Path| {
        Command::new(env!("CARGO_BIN_EXE_quip-network-node"))
            .args([
                "insert-hybrid-key",
                "--scheme",
                scheme,
                "--suri",
                suri,
                "--chain",
            ])
            .arg(&spec)
            .arg("--base-path")
            .arg(base)
            .output()
            .expect("run quip-network-node")
    };
    for scheme in SCHEMES {
        let alice = insert_on_spec(scheme, "//Alice", &dir.join(format!("alice-{scheme}")));
        let alice_err = String::from_utf8_lossy(&alice.stderr);
        assert!(alice.status.success(), "{scheme}: {alice_err}");
        assert!(
            !alice_err.contains("genesis BABE/GRANDPA authorities"),
            "{scheme}: {alice_err}"
        );

        let charlie = insert_on_spec(scheme, "//Charlie", &dir.join(format!("charlie-{scheme}")));
        let charlie_err = String::from_utf8_lossy(&charlie.stderr);
        assert!(
            charlie.status.success(),
            "{scheme}: insert still succeeds: {charlie_err}"
        );
        assert!(
            charlie_err.contains("genesis BABE/GRANDPA authorities"),
            "{scheme}: {charlie_err}"
        );
    }
}

/// Each scheme lands under its own role: H444 under `babe`, H244 under `gran`
/// (Hacken WP2 F-2026-20495, decision 12). The keystore file name starts with the
/// key type in hex.
#[test]
fn each_scheme_lands_under_its_role() {
    let dir = scratch_dir();
    for (scheme, role_hex) in [
        ("hybrid-babe-h444", "62616265"),
        ("hybrid-grandpa-h244", "6772616e"),
    ] {
        let base = dir.join(format!("role-{scheme}"));
        let out = insert(scheme, "//Alice", &base);
        assert!(
            out.status.success(),
            "{scheme}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let entries = keystore_entries(&base);
        assert_eq!(entries.len(), 1, "{scheme}: {entries:?}");
        assert!(entries[0].starts_with(role_hex), "{scheme}: {entries:?}");
    }
}

/// An empty SURI, from a file or literal, is refused and nothing is stored (Hacken WP2
/// F-2026-0444, decision 8); `//Alice` still inserts.
#[test]
fn an_empty_suri_is_refused_without_storing_a_key() {
    let dir = scratch_dir();
    let empty = dir.join("empty");
    let newline = dir.join("newline");
    let spaces = dir.join("spaces");
    std::fs::write(&empty, "").expect("write");
    std::fs::write(&newline, "\n").expect("write");
    std::fs::write(&spaces, "   \t\n").expect("write");
    for scheme in SCHEMES {
        for (label, suri) in [
            ("empty file", empty.to_str().unwrap()),
            ("newline-only file", newline.to_str().unwrap()),
            ("whitespace-only file", spaces.to_str().unwrap()),
            ("empty literal", ""),
            ("password only", "///pw"),
        ] {
            let base = dir.join(format!("empty-{scheme}-{}", label.replace(' ', "-")));
            let out = insert(scheme, suri, &base);
            let err = String::from_utf8_lossy(&out.stderr);
            assert!(!out.status.success(), "{scheme}, {label}: must fail");
            assert!(
                err.contains("the secret URI is empty"),
                "{scheme}, {label}: {err}"
            );
            assert!(
                !base.join("chains").join("dev").join("keystore").exists()
                    || keystore_entries(&base).is_empty(),
                "{scheme}, {label}: nothing may be stored"
            );
        }
        let ok = insert(scheme, "//Alice", &dir.join(format!("alice8-{scheme}")));
        assert!(ok.status.success(), "{scheme}: //Alice must insert");
    }
}
