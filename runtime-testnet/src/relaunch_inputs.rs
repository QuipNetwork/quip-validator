//! The testnet relaunch's release-time inputs, read from `relaunch-inputs.toml`.
//!
//! The file holds the public values the holders send back (their `key derive-genesis` bundles):
//! the operators' stash accounts and hybrid BABE/GRANDPA publics, the council, the faucet authority,
//! the Ising spec builder and the launch instant. Hybrid publics don't fit Rust constants, so the
//! file is read with `include_str!`; the preset (`genesis_config_presets`) turns it into typed
//! inputs and runs every release guard on them.
//!
//! The format is a small TOML subset, parsed here without a dependency, in `no_std`, since the
//! preset is also built inside the Wasm runtime:
//! - `#` starts a comment, outside a string;
//! - a value is `"string"` (no quotes or backslashes inside), an unsigned integer, or
//!   `["string", ...]` on one line;
//! - `[[operator]]` starts an operator table, and the top-level keys come before the first one;
//! - unknown keys, repeated keys and any other table are refused.
//!
//! Parsing only checks the shape. An empty string or an empty array is an unset value, which keeps
//! export blocked; the typed checks (hex, lengths, SS58 cross-checks, distinctness, freshness) are
//! the preset's.

use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};

/// The checked-in inputs, identical in both runtime crates.
pub const RELAUNCH_INPUTS: &str = include_str!("relaunch-inputs.toml");

/// One operator's public bundle, as written in its `[[operator]]` table.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OperatorBundle {
    /// The table's 1-based position, as a cross-check.
    pub operator: Option<u64>,
    pub hostname: String,
    pub tx_account_ss58: String,
    pub tx_account_hex: String,
    pub babe_pub: String,
    pub grandpa_pub: String,
}

impl OperatorBundle {
    /// No genesis value is filled in.
    pub fn is_empty(&self) -> bool {
        self.tx_account_hex.is_empty() && self.babe_pub.is_empty() && self.grandpa_pub.is_empty()
    }
}

/// The file's values, by name, before any typed check.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RawRelaunchInputs {
    pub launch_at: Option<u64>,
    pub council: Vec<String>,
    pub council_ss58: Vec<String>,
    pub faucet_authority: String,
    pub faucet_authority_ss58: String,
    pub ising_spec_builder: String,
    pub ising_spec_builder_ss58: String,
    pub operators: Vec<OperatorBundle>,
}

enum Value {
    Str(String),
    Int(u64),
    List(Vec<String>),
}

/// Reads `text` in the format above. Errors name the line.
pub fn parse(text: &str) -> Result<RawRelaunchInputs, String> {
    let mut inputs = RawRelaunchInputs::default();
    let mut seen_top: Vec<&str> = Vec::new();
    let mut seen_operator: Vec<&str> = Vec::new();
    let mut in_operator = false;
    for (index, raw) in text.lines().enumerate() {
        let line_no = index + 1;
        let fail = |what: &str| format!("relaunch-inputs.toml line {line_no}: {what}");
        let line = strip_comment(raw).map_err(|e| fail(&e))?.trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && !line.contains('=') {
            if line != "[[operator]]" {
                return Err(fail("the only table is [[operator]]"));
            }
            inputs.operators.push(OperatorBundle::default());
            seen_operator.clear();
            in_operator = true;
            continue;
        }
        let (key, value) = line
            .split_once('=')
            .ok_or_else(|| fail("expected `key = value`"))?;
        let key = key.trim();
        if !key.starts_with(|c: char| c.is_ascii_lowercase())
            || !key
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        {
            return Err(fail(
                "a key is a lower-case letter, then lower-case letters, digits and underscores",
            ));
        }
        let value = parse_value(value.trim()).map_err(|e| fail(&e))?;
        if in_operator {
            let operator = inputs.operators.last_mut().expect("a table was started");
            let key = match key {
                "operator" | "hostname" | "tx_account_ss58" | "tx_account_hex" | "babe_pub"
                | "grandpa_pub" => key,
                _ => return Err(fail(&format!("unknown operator key `{key}`"))),
            };
            if seen_operator.contains(&key) {
                return Err(fail(&format!("`{key}` is repeated in this operator table")));
            }
            seen_operator.push(key);
            match (key, value) {
                ("operator", Value::Int(n)) => operator.operator = Some(n),
                ("operator", _) => return Err(fail("`operator` is an integer")),
                (_, Value::Str(s)) => {
                    let field = match key {
                        "hostname" => &mut operator.hostname,
                        "tx_account_ss58" => &mut operator.tx_account_ss58,
                        "tx_account_hex" => &mut operator.tx_account_hex,
                        "babe_pub" => &mut operator.babe_pub,
                        _ => &mut operator.grandpa_pub,
                    };
                    *field = s;
                }
                _ => return Err(fail(&format!("`{key}` is a string"))),
            }
        } else {
            let key = match key {
                "launch_at"
                | "council"
                | "council_ss58"
                | "faucet_authority"
                | "faucet_authority_ss58"
                | "ising_spec_builder"
                | "ising_spec_builder_ss58" => key,
                _ => return Err(fail(&format!("unknown key `{key}`"))),
            };
            if seen_top.contains(&key) {
                return Err(fail(&format!("`{key}` is repeated")));
            }
            seen_top.push(key);
            match (key, value) {
                ("launch_at", Value::Int(n)) => inputs.launch_at = Some(n),
                ("launch_at", Value::Str(s)) if s.is_empty() => inputs.launch_at = None,
                ("launch_at", _) => return Err(fail("`launch_at` is Unix seconds, or \"\"")),
                ("council", Value::List(list)) => inputs.council = list,
                ("council", _) => return Err(fail("`council` is a list of strings")),
                ("council_ss58", Value::List(list)) => inputs.council_ss58 = list,
                ("council_ss58", _) => return Err(fail("`council_ss58` is a list of strings")),
                ("faucet_authority", Value::Str(s)) => inputs.faucet_authority = s,
                ("faucet_authority_ss58", Value::Str(s)) => inputs.faucet_authority_ss58 = s,
                ("ising_spec_builder", Value::Str(s)) => inputs.ising_spec_builder = s,
                ("ising_spec_builder_ss58", Value::Str(s)) => inputs.ising_spec_builder_ss58 = s,
                _ => return Err(fail(&format!("`{key}` is a string"))),
            }
        }
    }
    Ok(inputs)
}

/// `line` up to a `#` outside a string; refuses an unterminated string.
fn strip_comment(line: &str) -> Result<&str, String> {
    let mut in_string = false;
    for (at, byte) in line.bytes().enumerate() {
        match byte {
            b'"' => in_string = !in_string,
            b'#' if !in_string => return Ok(&line[..at]),
            _ => {}
        }
    }
    if in_string {
        return Err("unterminated string".to_string());
    }
    Ok(line)
}

fn parse_value(text: &str) -> Result<Value, String> {
    if let Some(inner) = text.strip_prefix('[') {
        let inner = inner
            .strip_suffix(']')
            .ok_or("a list is `[\"…\", …]` on one line")?
            .trim();
        if inner.is_empty() {
            return Ok(Value::List(Vec::new()));
        }
        let items = inner
            .split(',')
            .map(|item| parse_string(item.trim()))
            .collect::<Result<Vec<_>, _>>()?;
        if items.iter().any(String::is_empty) {
            return Err("a list item is not empty".to_string());
        }
        return Ok(Value::List(items));
    }
    if text.starts_with('"') {
        return parse_string(text).map(Value::Str);
    }
    if !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()) {
        return text
            .parse::<u64>()
            .map(Value::Int)
            .map_err(|_| "the integer doesn't fit u64".to_string());
    }
    Err(format!("`{text}` is not a string, an integer or a list"))
}

fn parse_string(text: &str) -> Result<String, String> {
    let inner = text
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .ok_or_else(|| format!("`{text}` is not a \"string\""))?;
    if inner.contains('"') || inner.contains('\\') {
        return Err("a string holds no quotes or backslashes".to_string());
    }
    Ok(inner.to_string())
}

/// The 32-byte account an SS58 address encodes, for a one-byte prefix (0–63), with its checksum
/// (the first two bytes of `blake2b-512("SS58PRE" ‖ prefix ‖ account)`) verified.
pub fn ss58_account(address: &str) -> Result<(u8, [u8; 32]), String> {
    let bytes = base58_decode(address).ok_or_else(|| format!("`{address}` is not base58"))?;
    if bytes.len() != 35 {
        return Err(format!(
            "`{address}` is not a one-byte-prefix SS58 address of a 32-byte account"
        ));
    }
    let prefix = bytes[0];
    if prefix >= 64 {
        return Err(format!("`{address}` has a two-byte SS58 prefix"));
    }
    let mut preimage = b"SS58PRE".to_vec();
    preimage.extend_from_slice(&bytes[..33]);
    let checksum = {
        use blake2::Digest as _;
        blake2::Blake2b512::digest(&preimage)
    };
    if bytes[33..] != checksum[..2] {
        return Err(format!("`{address}` has a bad SS58 checksum"));
    }
    let mut account = [0u8; 32];
    account.copy_from_slice(&bytes[1..33]);
    Ok((prefix, account))
}

/// Bitcoin-alphabet base58, leading `1`s as zero bytes.
fn base58_decode(text: &str) -> Option<Vec<u8>> {
    const ALPHABET: &[u8; 58] = b"123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";
    if text.is_empty() {
        return None;
    }
    let mut number: Vec<u8> = Vec::new(); // big-endian base-256 digits
    for byte in text.bytes() {
        let mut carry = ALPHABET.iter().position(|&c| c == byte)? as u32;
        for digit in number.iter_mut().rev() {
            carry += u32::from(*digit) * 58;
            *digit = (carry & 0xff) as u8;
            carry >>= 8;
        }
        while carry > 0 {
            number.insert(0, (carry & 0xff) as u8);
            carry >>= 8;
        }
    }
    let zeros = text.bytes().take_while(|&b| b == b'1').count();
    let mut out = alloc::vec![0u8; zeros];
    out.extend(number);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shipped_file_parses_with_every_value_unset() {
        let inputs = parse(RELAUNCH_INPUTS).expect("the shipped file parses");
        assert_eq!(inputs.launch_at, None);
        assert!(inputs.council.is_empty());
        assert!(inputs.faucet_authority.is_empty());
        assert!(inputs.ising_spec_builder.is_empty());
        assert_eq!(inputs.operators.len(), 6);
        for (index, operator) in inputs.operators.iter().enumerate() {
            assert_eq!(operator.operator, Some(index as u64 + 1));
            assert!(operator.is_empty());
        }
    }

    #[test]
    fn the_parser_refuses_what_the_format_doesnt_allow() {
        let cases: &[(&str, &str)] = &[
            ("unknown = \"x\"\n", "unknown key `unknown`"),
            ("council = []\ncouncil = []\n", "`council` is repeated"),
            ("[operator]\n", "the only table is [[operator]]"),
            (
                "[[operator]]\nnickname = \"x\"\n",
                "unknown operator key `nickname`",
            ),
            (
                "[[operator]]\nbabe_pub = \"0x\"\nbabe_pub = \"0x\"\n",
                "`babe_pub` is repeated in this operator table",
            ),
            (
                "[[operator]]\nlaunch_at = 1\n",
                "unknown operator key `launch_at`",
            ),
            ("faucet_authority = \"0x1\n", "unterminated string"),
            (
                "faucet_authority = 0x12\n",
                "is not a string, an integer or a list",
            ),
            ("faucet_authority = 12\n", "`faucet_authority` is a string"),
            ("launch_at = \"soon\"\n", "`launch_at` is Unix seconds"),
            ("launch_at = 99999999999999999999\n", "doesn't fit u64"),
            ("council = [\"0x1\", \"\"]\n", "a list item is not empty"),
            ("council = [\"0x1\"\n", "on one line"),
            ("council = \"0x1\"\n", "`council` is a list of strings"),
            ("hostname\n", "expected `key = value`"),
            ("Council = []\n", "a key is a lower-case letter"),
            ("2council = []\n", "a key is a lower-case letter"),
            (
                "[[operator]]\noperator = \"1\"\n",
                "`operator` is an integer",
            ),
            ("faucet_authority = \"a\\b\"\n", "no quotes or backslashes"),
            (
                "faucet_authority = \"a\"\"b\"\n",
                "no quotes or backslashes",
            ),
            ("faucet_authority = \"a\\\"b\"\n", "unterminated string"),
        ];
        for (text, expected) in cases {
            let error = parse(text).expect_err(text);
            assert!(error.contains(expected), "{text:?}: {error}");
            assert!(error.starts_with("relaunch-inputs.toml line "), "{error}");
        }
    }

    #[test]
    fn comments_and_hashes_inside_strings() {
        let inputs = parse("faucet_authority = \"0xab#cd\" # a comment\n# whole line\n").unwrap();
        assert_eq!(inputs.faucet_authority, "0xab#cd");
    }

    #[test]
    fn ss58_round_trips_and_refuses_bad_addresses() {
        use sp_core::crypto::Ss58Codec;
        let account = sp_core::crypto::AccountId32::new([7u8; 32]);
        let address = account.to_ss58check();
        assert_eq!(ss58_account(&address), Ok((42, [7u8; 32])));
        // A changed character breaks the checksum or the alphabet.
        let mut corrupted = address.clone().into_bytes();
        let last = corrupted.len() - 1;
        corrupted[last] = if corrupted[last] == b'a' { b'b' } else { b'a' };
        assert!(ss58_account(core::str::from_utf8(&corrupted).unwrap()).is_err());
        assert!(ss58_account("0OIl").is_err(), "outside the alphabet");
        assert!(ss58_account("").is_err());
    }
}
