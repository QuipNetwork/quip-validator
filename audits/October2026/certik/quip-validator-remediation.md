# CertiK audit, October 2026: Remediation in `quip-validator`

This file records how `quip-validator` answers the CertiK findings QPA-01 to
QPA-12. The findings concern the `pqhybridsign` library and its users. In this
repository the users are the node, the two runtimes, and the transaction
signers for Rust, wasm, Python, and TypeScript.

The remediation moves the validator to `pqhybridsign` 0.2.0 at `85ba585` and to
the Quip `polkadot-sdk` fork at `8334e32`. Both revisions carry the CertiK
fixes.

In 0.2.0, every signature and every VRF output binds the full hybrid public
key. A hybrid seed is now 64 bytes of component seeds.

## Basis

| Item | Value |
|---|---|
| Remediation base | `6e433dc`, the head of `aeon-audit-October2026-remediation` |
| Remediation branch | `certik-audit-October2026-remediation` |
| Remediation merge | `6a4d346` and `3ea7633`, which merge `certik/audit/fixes-validator-port` up to head `99e35ba` |
| Original fixes | !160 to !173, on the `audit/certik/01-weak-ed25519-pubkeys` to `audit/certik/12-verifier-msg-length-disagreement` branches |
| Library pin | `pqhybridsign` `85ba585` (0.2.0) |
| SDK fork pin | `polkadot-sdk` `8334e32`, the head of the CertiK fixes in the fork |

The original fix branches sit on top of the `grego/audit-wp2/hybrid-keys`
work. That work changes the key derivation to QUIP HD v1, which 0.2.0
replaces. This remediation does not merge that base. It cherry-picks the grego
commits that still apply under 0.2.0:

- G-002, `888878f`, `1a34422` and `e8a2391`: the transaction envelope and the
  genesis presets refuse the sr25519 identity as the classical key.
- G-001, `d4dbb4b` to `220d4a4`: `insert-hybrid-key` never shows the secret
  URI, can prompt for it, and derives with the keystore password.
- `2e46ce9`, `a0b2f49`: one script regenerates every fixture that pins a development
  key, and a separate ignored test prints the preset hashes.
- `85d68df`: the Python and wasm signers report core errors through an
  input-free `Display`.

The cherry-picked commits have new identifiers. Their author and message are
the original ones, except for a removed tool attribution line.

## Findings

A commit identifier is a commit on the remediation branch. The original
commit is the validator fix for the finding.

| Finding | Original | Commit | Remediation |
|---|---|---|---|
| QPA-01 | `06551cc` (!160) | `913c58f` | Fixed. The genesis session-key guard from `1a34422` refuses a GRANDPA key with a small-order ed25519 half. The QPA-01 commit adds a test that the guard and the pinned library agree. |
| QPA-02 | `5c1beab` (!161) | `e4a1d81` | Fixed. The core checks the sr25519 half before it derives an account id or signs with an expanded key. The Python and wasm signers use the checked account id, and genesis goes through the session-key guard. |
| QPA-03 | `554082e` (!162) | `eac1edb` | Fixed. The signers and `insert-hybrid-key` keep fewer plain copies of secret seeds. The commit now handles the 64-byte component seeds. |
| QPA-04 | `a5a9839` (!163) | `63211f8` | Fixed by the library pin. |
| QPA-05 | `be59879` (!164) | `63211f8` | Fixed by `pqhybridsign` 0.2.0. Every signature binds the full public key, so the opt-in v2 signatures and the `local-v2` genesis are not ported. |
| QPA-06 | !167 | `63211f8` | Fixed by `pqhybridsign` 0.2.0. Every VRF output binds the full public key, so BABE needs no VRF version. The `local-v2` tests are not ported. |
| QPA-07 | `09a4e36` (!168) | `63211f8` | Fixed by the library and SDK pins. |
| QPA-08 | `664746f` (!169) | `63211f8` | Fixed by the library pin. |
| QPA-09 | `c2295c9` (!170) | `3501ecd` | Fixed. The signers refuse a payload whose H4 frame is longer than the sr25519 transcript limit. They check before they decode or copy the payload. `HybridTxSignature::try_sign` returns the failure as an error. |
| QPA-10 | `dc39395` (!171) | `63211f8` | Fixed by the library pin. |
| QPA-11 | `171b210` (!172) | `63211f8` | Fixed by the library pin. |
| QPA-12 | `74471b7`, `014c742` (!173) | `8eb24ab`, `1918efd` | Fixed by the library pin. A test signs a 640-byte payload and verifies it through the transaction envelope. |

## Changes from the 0.2.0 port

Commit `63211f8` moves both pins and ports the signers:

- `transaction-crypto-core` takes a 32-byte root seed or 64 bytes of component
  seeds. `seed_from_secret_uri` and `seed_from_mnemonic` return the component
  seeds in a buffer that `zeroize` wipes on drop.
- The Python, wasm and TypeScript signers accept both seed lengths.
- The commit regenerates the golden vectors.

The 0.2.0 frame for H4 adds a 32-byte public-key commitment. The QPA-09
length check reads the header length from `pqhybridsign` and does not repeat
the frame layout.

Commit `8b8e780` gives `HybridTxCryptoError` an input-free `Display`, which
the QPA-02 signer code needs. Commit `bdd0bb9` records `pqhybridsign` 0.2.0 in
the lockfile of the standalone Python workspace.

Commit `99e35ba` moves the SDK pin to `8334e32`. That SDK commit lets the
wasm runtime derive `//Alice`-style keys, so the development genesis presets
build in wasm as they do in native tests. Commit `ff8ed41` applies `rustfmt` to
the standalone Python crate.

## Effect on keys

The sr25519 half of every key stays the same. The post-quantum half of every
phrase-derived and `//Alice`-style key changes. Commit `956f3a4` regenerates
the values that pin such keys:

- the dev seeds in the JS signer tests, now 64 bytes
- the Alice account `ef4418c7…`, which both runtimes and the revive test pin
- the preset hashes in `genesis_legacy_hashes.json` for both runtimes

Runtime 120 is a chain-wipe relaunch, so no existing chain state depends on
the old keys. Validators must insert their H4 BABE and H2 GRANDPA keys again.

## Verification

Each check ran on the fix branch with Rust 1.95.0, the CI toolchain.

- `cargo fmt --all --check` passes.
- `cargo clippy --workspace --all-targets -- -D warnings` passes.
- `cargo test -p quip-protocol-runtime -p quip-testnet-runtime` passes: 225
  tests in each runtime, 1 ignored.
- `cargo test -p quip-network-node` passes: 24 tests.
- `cargo test` on `transaction-crypto-core`, `transaction-crypto` and
  `transaction-crypto-wasm` passes.
- `bash scripts/check-runtime-parity.sh` passes.
- `quip-network-node build-spec` builds the `dev` and `local` chain specs,
  which run the genesis presets in the wasm runtime.
- `bash scripts/test-browser-signer-integration.sh` passes.
- The browser signer job steps pass: `make wasm-signer`, then the JS
  typecheck, tests, and build.
- The Python signer tests pass: 17 tests through `maturin develop`.

## Open work before a release

1. Merge !175, the Aeon remediation, and the `polkadot-sdk` CertiK
   remediation (!16).
2. Tag or release `pqhybridsign` 0.2.0, and replace the git revision pins.
