//! The node's executor registers every host function a stock `polkadot-stable2612` executor
//! registers (`scripts/host-functions/upstream-polkadot-stable2612.txt`, the list the runtime
//! host-import gate checks against) plus the three Quip `ext_crypto_crypto_*` functions, each
//! once and with step A's signatures. A fork pin that drops or re-signs one of them fails here
//! before a node refuses to instantiate the runtime.

use sc_executor::{
    sp_wasm_interface::{Signature, ValueType},
    HostFunctions,
};
use std::collections::{BTreeMap, BTreeSet};

const UPSTREAM: &str =
    include_str!("../../scripts/host-functions/upstream-polkadot-stable2612.txt");

fn quip_functions() -> [(&'static str, Signature); 3] {
    use ValueType::{I32, I64};
    [
        (
            "ext_crypto_crypto_generate_version_1",
            Signature::new(vec![I32, I32, I64], Some(I64)),
        ),
        (
            "ext_crypto_crypto_public_keys_version_1",
            Signature::new(vec![I32, I32], Some(I64)),
        ),
        (
            "ext_crypto_crypto_sign_with_version_1",
            Signature::new(vec![I32, I32, I64, I64], Some(I64)),
        ),
    ]
}

fn registered() -> BTreeMap<String, Vec<Signature>> {
    let mut names = BTreeMap::<String, Vec<Signature>>::new();
    for function in crate::service::HostFunctions::host_functions() {
        names
            .entry(function.name().to_string())
            .or_default()
            .push(function.signature());
    }
    names
}

#[test]
fn the_node_registers_the_stable2612_host_functions_and_the_quip_ones_once() {
    let upstream: BTreeSet<&str> = UPSTREAM
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect();
    assert_eq!(upstream.len(), 112);
    let registered = registered();
    for name in &upstream {
        assert_eq!(registered.get(*name).map(Vec::len), Some(1), "{name}");
    }
    for (name, signature) in quip_functions() {
        assert_eq!(registered.get(name), Some(&vec![signature]), "{name}");
    }
    // Without the benchmarking host functions, the node registers exactly these.
    #[cfg(not(feature = "runtime-benchmarks"))]
    {
        let expected: BTreeSet<String> = upstream
            .iter()
            .map(|name| name.to_string())
            .chain(quip_functions().map(|(name, _)| name.to_string()))
            .collect();
        assert_eq!(
            registered.keys().cloned().collect::<BTreeSet<_>>(),
            expected
        );
    }
}
