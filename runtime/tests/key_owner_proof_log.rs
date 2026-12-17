//! GregoAI 006: `key_owner_proof::prove` names the bound a generated proof is
//! over, in a `warn` log line, so a bound regression does not pass for a
//! missing authority.
//!
//! A test binary of its own: the runtime's lib tests share one process, whose
//! global logger `construct_runtime`'s integrity test installs
//! (`sp_tracing::try_init_simple`). Here nothing else does, so the first test
//! to run installs the collector below, and each test asserts that it is the
//! process's logger.

use quip_protocol_runtime::configs::key_owner_proof::{
    bound, prove_or_warn, OverBound, LOG_TARGET, MAX_PROOF_BYTES, MAX_PROOF_NODES,
    MAX_PROOF_NODE_BYTES, MAX_SESSION_VALIDATORS,
};
use sp_session::MembershipProof;
use std::cell::RefCell;

std::thread_local! {
    static LINES: RefCell<Vec<(log::Level, String)>> = const { RefCell::new(Vec::new()) };
}

/// Collects the proof module's log records per thread, so the tests, which
/// run in parallel, do not see each other's lines.
struct Collector;
impl log::Log for Collector {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.target() == LOG_TARGET
    }
    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            LINES.with(|lines| {
                lines
                    .borrow_mut()
                    .push((record.level(), record.args().to_string()))
            });
        }
    }
    fn flush(&self) {}
}
static COLLECTOR: Collector = Collector;

/// Runs `f` with this thread's collected lines cleared, and returns its
/// result with the warnings it logged.
fn with_warnings<R>(f: impl FnOnce() -> R) -> (R, Vec<String>) {
    // Whichever test runs first installs it; it is the only logger here.
    let _ = log::set_logger(&COLLECTOR);
    log::set_max_level(log::LevelFilter::Warn);
    assert!(
        std::ptr::eq(
            log::logger() as *const dyn log::Log as *const (),
            &COLLECTOR as *const Collector as *const (),
        ),
        "the collector is the process's logger"
    );
    LINES.with(|lines| lines.borrow_mut().clear());
    let result = f();
    let lines = LINES.with(|lines| lines.borrow_mut().drain(..).collect::<Vec<_>>());
    let warnings = lines
        .into_iter()
        .filter(|(level, _)| *level == log::Level::Warn)
        .map(|(_, line)| line)
        .collect();
    (result, warnings)
}

fn proof(nodes: Vec<Vec<u8>>) -> MembershipProof {
    MembershipProof {
        session: 3,
        trie_nodes: nodes,
        validator_count: MAX_SESSION_VALIDATORS,
    }
}

#[test]
fn each_bound_is_named_in_a_warning() {
    let node = MAX_PROOF_NODE_BYTES as usize;
    let cases = [
        (
            vec![vec![1u8]; MAX_PROOF_NODES as usize + 1],
            OverBound::NodeCount(384),
            "node count: 384 nodes, bound 383",
        ),
        (
            vec![vec![1u8], vec![2u8; node + 1]],
            OverBound::NodeBytes(1_512),
            "node size: a 1512 B node, bound 1511 B",
        ),
        // 137 full-size nodes: in bounds for decode, 1,291 B over the total.
        (
            vec![vec![0u8; node]; 137],
            OverBound::TotalBytes(207_007),
            "total size: 207007 B, bound 205716 B",
        ),
    ];
    for (nodes, over, text) in cases {
        assert_eq!(bound(proof(nodes.clone())), Err(over));
        let (kept, warnings) = with_warnings(|| {
            prove_or_warn(sp_consensus_grandpa::KEY_TYPE, Some(proof(nodes))).is_some()
        });
        assert!(!kept);
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].contains(text), "{}", warnings[0]);
        assert!(
            warnings[0].contains("dropping a generated `gran` key-ownership proof"),
            "{}",
            warnings[0]
        );
    }
}

/// In-bound proofs, one at exactly `MAX_PROOF_BYTES` among them, and no proof
/// at all (an unknown key) log nothing.
#[test]
fn kept_proofs_and_unknown_keys_do_not_warn() {
    let node = MAX_PROOF_NODE_BYTES as usize;
    let mut at_total = vec![vec![0u8; node]; MAX_PROOF_BYTES as usize / node];
    at_total.push(vec![0u8; MAX_PROOF_BYTES as usize % node]);
    for nodes in [vec![vec![1u8, 2, 3]], at_total] {
        let (kept, warnings) = with_warnings(|| {
            prove_or_warn(sp_consensus_grandpa::KEY_TYPE, Some(proof(nodes))).is_some()
        });
        assert!(kept);
        assert!(warnings.is_empty(), "{warnings:?}");
    }
    let (kept, warnings) =
        with_warnings(|| prove_or_warn(sp_consensus_grandpa::KEY_TYPE, None).is_some());
    assert!(!kept);
    assert!(warnings.is_empty(), "{warnings:?}");
}
