//! Shared by the integration tests that start a `--dev` node.

use std::time::{Duration, Instant};

/// The dev-node startup deadline: `QUIP_NODE_READY_TIMEOUT` seconds, default 900, the same variable
/// and syntax as `scripts/wait-for-dev-node.sh`. Under CI load a debug `--dev` node has taken about
/// four minutes to reach genesis, longer than a fixed 180 s. A malformed value fails the test rather
/// than falling back.
pub fn node_ready_deadline() -> (Instant, Duration) {
    let value = match std::env::var("QUIP_NODE_READY_TIMEOUT") {
        Ok(value) => Some(value),
        Err(std::env::VarError::NotPresent) => None,
        Err(std::env::VarError::NotUnicode(raw)) => Some(raw.to_string_lossy().into_owned()),
    };
    let timeout = parse_ready_timeout(value.as_deref()).unwrap_or_else(|error| panic!("{error}"));
    let deadline = Instant::now().checked_add(timeout).unwrap_or_else(|| {
        panic!(
            "QUIP_NODE_READY_TIMEOUT {}s is too far away",
            timeout.as_secs()
        )
    });
    (deadline, timeout)
}

/// `None` (unset) is the 900 s default. A value must be a positive whole number of seconds: digits
/// only, no leading zero. `0`, a sign, a fraction, an exponent, spaces and the empty string are
/// refused, as the shell wait refuses them.
pub fn parse_ready_timeout(value: Option<&str>) -> Result<Duration, String> {
    let Some(value) = value else {
        return Ok(Duration::from_secs(900));
    };
    let refuse = || {
        format!("QUIP_NODE_READY_TIMEOUT must be a positive whole number of seconds, not '{value}'")
    };
    if !value.starts_with(|c: char| ('1'..='9').contains(&c))
        || !value.bytes().all(|b| b.is_ascii_digit())
    {
        return Err(refuse());
    }
    value.parse().map(Duration::from_secs).map_err(|_| refuse())
}

#[test]
fn ready_timeout_parses_as_the_shell_wait_does() {
    assert_eq!(parse_ready_timeout(None), Ok(Duration::from_secs(900)));
    for (value, secs) in [("1", 1), ("42", 42), ("900", 900), ("3600", 3600)] {
        assert_eq!(
            parse_ready_timeout(Some(value)),
            Ok(Duration::from_secs(secs)),
            "{value:?}"
        );
    }
    for bad in [
        "",
        "0",
        "00",
        "012",
        "-5",
        "+5",
        "abc",
        "1.5",
        "1e3",
        "inf",
        " 5",
        "5 ",
        "5s",
        "99999999999999999999999",
    ] {
        let error = parse_ready_timeout(Some(bad)).expect_err(bad);
        assert!(
            error.contains("must be a positive whole number"),
            "{bad:?}: {error}"
        );
        assert!(error.contains(&format!("'{bad}'")), "{bad:?}: {error}");
    }
}
