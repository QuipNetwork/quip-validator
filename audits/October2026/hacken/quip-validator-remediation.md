# Hacken audit, October 2026: Remediation in `quip-validator`

This file records how `quip-validator` answers each finding in
`quip-validator-applicable.md`. Of the 27 applicable findings, 25 have fixes in
this repository and 2 are open.

## Basis

| Item | Value |
|---|---|
| Report | Hacken work package 2, preliminary report of 2026-11-20 |
| Audited pin | `84d4075` (scope freeze). The remediation starts at `962ea17`, the head of `audit-october-2026` |
| Remediation branch | `hacken-audit-October2026-remediation` |
| Remediation merge | `09b7649`, which merges !181 at head `7c98240` |
| Fix history | !136 to !166 into `audit/oct-2026/h-rem` |
| polkadot-sdk pin | `f54dfd9` on `github.com/QuipNetwork/polkadot-sdk`, the head of the fork's Hacken remediation (`78fcfd1`) |

`audit/oct-2026/h-rem` starts at `962ea17` and holds only the Hacken fixes. The
SDK pin moved in two steps, repin A (`3205f90`) and repin B (`61b2627`), and
then to the merged fork head. The analysis compared each finding with the
commits between `962ea17` and `7c98240`.

## Findings

Each commit identifier is a commit on the remediation branch. The commit
messages name each finding by its Hacken identifier and a remediation number.

| Finding | Commit | Remediation |
|---|---|---|
| F-2026-20487 | `810bc55`, `720a233` | Fixed at genesis. On mainnet, `validate_no_babe_derived_accounts` refuses a validator stash, council seat, custody account, Ising spec builder, or faucet authority that equals `account_id_from_public` of a genesis BABE key. The testnet relaunch runs the same check for the council, the faucet authority, and the spec builder, which become release inputs.<br><br>Not taken: separate derivation paths in the key tooling (`derive_genesis_keys` and `derive-operator-keys.sh`). Relaunch validator stashes may still equal BABE-derived accounts, which the commit calls the accepted testnet design. No commit on this branch changes the live testnet. |
| F-2026-20489 | `8e198f2`, `a1a2e80`, `a92aa52` | Fixed in the signer. `QuipSigner.signRaw` keeps the transaction rule for `payload` requests and wraps `bytes` requests in `<Bytes>` and `</Bytes>`, also when the message has an Ethereum prefix. It refuses an unknown request type. The secret provider receives the request kind and the unhashed data.<br><br>Not taken: a separate message-signing context in the core and WebAssembly crates (QUI-2556), and a structured display of the transaction before approval (QUI-2557). The commit defers both. |
| F-2026-20490 | `be6db36`, `bd70357`, `508558f`, `3736706`, `cc3b579` | Fixed. `insert-hybrid-key` derives the key with the keystore password, as `key insert` does. A `///` password together with a keystore password is refused. After an insert, the command notes a key that is not a genesis authority. The operator docs give the derivation rule.<br><br>Not taken: a signing check before the node reports a key as available. The commits record no reason. |
| F-2026-20513 | `fbd5f6d` | Fixed as recommended. `master_seed_from_secret_uri` refuses a password that contains a newline, and accepts a hex seed only with a lowercase `0x` prefix, as the `AddressUri` parser of `sp-core` does. |
| F-2026-20525 | `61f8b26`, `61b2627` | Fixed. The signer refuses a `payload` request of 64 bytes or less, so it cannot sign a pre-hash or a seal message. Repin B brings the BABE seal domain from the fork. A runtime test pins the smallest signed payload above the refusal bound.<br><br>Not taken: removing the raw-message signing APIs. The commit names them as the accepted residual. |
| F-2026-20542 | `0a06258`, `25a8a0a` | Fixed. The relaunch takes its operators as a release input and runs the fresh-network guard of mainnet. A live testnet key, a development key, or a pinned legacy key fails in any operator slot. The README states the rule of fresh keys for each network.<br><br>Not taken: a chain identifier in GRANDPA votes and BABE seals. The commit records this item as not done. |
| F-2026-20777 | `7afb85b`, `677fa9c`, `395dd37`, `5660e38` | Fixed as recommended. The mainnet key guard also refuses the bare development phrase, the pinned legacy development keys, and every privileged account, in both runtimes. `insert-hybrid-key` and `derive_genesis_keys` refuse an empty secret URI. |
| F-2026-0444 | `395dd37`, `5660e38`, `7afb85b` | Fixed. `insert-hybrid-key` and `derive_genesis_keys` refuse an empty or whitespace-only secret URI, and one whose text before the first `///` is empty. The mainnet guard refuses the keys that the empty phrase derives. |
| F-2026-20492 | `03517b4`, `48514c0` | Fixed in part. Genesis keys must decode for their scheme: H4 for BABE and H2 for GRANDPA. The check also refuses a GRANDPA key that equals a BABE key. One test builds the genesis storage and reads the authorities back.<br><br>Not taken: a proof of possession for each genesis GRANDPA key, and a launch with at least four GRANDPA authorities. The commit records both as not done. |
| F-2026-20493 | `bc2c837`, `e40b46d`, `80a4d3f`, `c7da248` | Fixed. `insert-hybrid-key`, `derive_genesis_keys`, and `derive-operator-keys.sh` report a rejected secret URI by a fixed reason from one shared table, and never print the URI. |
| F-2026-20494 | `158719a`, `48514c0` | Fixed. The fork refuses weak classical halves. In this repository the envelope verifier refuses the sr25519 identity, and the genesis check refuses a session key with a weak classical half. |
| F-2026-20495 | `99428ec` | Fixed at insertion. `insert-hybrid-key` takes the key type from the scheme, and the `--key-type` option is removed.<br><br>Not taken: detection of a key that is already misfiled. The commit moves it to QUI-2555. |
| F-2026-20496 | `3205f90` | Fixed in the fork. Repin A brings the HKDF junction derivation, and this commit regenerates the development keys that come from junction paths. |
| F-2026-20515 | `829da1f` | Fixed as recommended. `decode_envelope` refuses any length other than 1,660 bytes, and the WebAssembly and Python bindings return that error. |
| F-2026-20516 | `7673341`, `44b8106` | Fixed. `account_id_from_public_bytes` refuses input that is not a 929-byte H4 key. The WebAssembly and Python exports return that error. `sign_payload_from_secret` is removed, because it had no callers. A parity test compares the check with the fork. |
| F-2026-20522 | none | Open. No commit on the remediation branch changes how the browser signer holds the master seed. |
| F-2026-20527 | `284aaf8` | Fixed in part. Transaction length costs 10^5 planck per byte, the rate the owner chose for the GregoAI finding W3-005. The runtime limits state the 1,722-byte transfer and the 1,660-byte envelope.<br><br>Not taken: the rate of about 381,000 planck per byte, and a length fee that responds to block fullness. The commit records the constant multiplier as accepted. |
| F-2026-20529 | none | Open. No commit on the remediation branch adds a genesis hash check to the browser signer. |
| F-2026-20545 | `e97a36d`, `7752cf0` | Fixed as recommended. Both runtimes set `DisabledValidators` to `Session`, so BABE refuses a block from a disabled validator, and a test shows it. The runbook and the README describe the change. The live testnet is not upgraded. |
| F-2026-20546 | `6924f9d`, `094e454` | Fixed as recommended. The revert command reverts BABE before GRANDPA, as upstream does. A node test reverts across an epoch change, and the README warns operators about signing a second chain. |
| F-2026-20585 | `91dda5a` | Fixed by removal. The node no longer serves `babe_epochAuthorship`.<br><br>Not taken: building each key once for the query. Removing the RPC removes the cost. The measurement of the slot worker cost needs the reference machine and is not done. |
| F-2026-20514 | `073ef20`, `b821f58`, `1c1f462` | Fixed as recommended. The runtime benchmarks `set_keys` and `purge_keys` itself, with BABE and GRANDPA keys and proofs of possession computed offline for a fixed caller, because the benchmark host cannot generate hybrid keys. A test fails if the checked-in keys and proofs differ from their generator. The `set_keys` benchmark takes the worst case: the caller already has keys, so both old key owners are cleared, and both hybrid proofs are verified. Before the measured call it checks that a damaged BABE or GRANDPA proof is refused. Both runtimes take `WeightInfo` from the runtime's own `pallet_session` table. The benchmark-weights job generated it on the reference machine in `1c1f462`: `set_keys` costs 515.8 µs, against 51.5 µs in the upstream weights, because both hybrid proofs are verified in the runtime's Wasm, the classical halves as well as the FN-DSA-512 halves. These figures were measured with pqhybridsign 0.1.0 and polkadot-sdk `f54dfd9`. |
| F-2026-20517 | `c18c039` | Fixed. A node test runs blocks through the import queue of the node and shows that the BABE verifier refuses forged hybrid blocks. The grinding tests are in the fork. |
| F-2026-20519 | `d07e23a` | Fixed. The golden envelope test requires that envelopes signed with the empty nonce differ, and that each verifies only over its own message. |
| F-2026-20544 | `c18c039`, `d9f01e5` | Fixed. The node test covers the BABE import of hybrid blocks. A runtime test shows that a primary block deposits the randomness of its hybrid VRF proof. |
| F-2026-20584 | `bd0633c`, `1bd3f59`, `7c98240` | Fixed as recommended. The core, WebAssembly, and Python crates have extrinsic signing functions that hash a payload longer than 256 bytes. The docs describe the old functions as raw-message signing. Tests compare the output with the envelopes that the runtime generates. |
| F-2026-20586 | `42137c2`, `8c1043b`, `651538e` | Fixed with a CI gate. CI refuses a runtime that imports a host function outside the upstream set and the two documented Quip functions. The README lists the required host functions.<br><br>Not taken: moving the host functions to a separate runtime interface. The commit records this as a decision. |

## Open work before a release

1. Fix F-2026-20522 and F-2026-20529, or record why each is acknowledged.
2. Replace the polkadot-sdk git pin `f54dfd9` with a tagged release. Then run
   the benchmark-weights job again at the final head, because every table the
   job generates (the Quip pallets, `pallet_session`, `pallet_vesting`, block and
   extrinsic weights) was measured at `f54dfd9` with pqhybridsign 0.1.0. The SDK
   pallets that use upstream `SubstrateWeight` tables keep Parity's figures.
3. Launch the relaunch and mainnet with fresh keys, because the BABE seal
   domain changes consensus.
