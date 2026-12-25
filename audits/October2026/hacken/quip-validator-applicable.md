# Hacken audit, October 2026: Findings that apply to `quip-validator`

The source is the Hacken report *Blockchain Protocol Security Analysis Report* for Postquant (`Hacken_Postquant_L1_Quip_WP2_Hybrid_Signature_Integration_Nov2026.pdf` in this folder).
It is the preliminary report of 2026-11-20 for work package 2, the integration of `pqhybridsign` into the Quip chain.
Hacken reviewed the polkadot-sdk fork at `d511a17` and `quip-validator` at `84d4075`.

This file lists the 27 of 32 findings that apply to `quip-validator`.
A finding applies when the report names a file in this repository, or when its fix changes this repository.
For each finding the file gives the classification, the affected files, and the remediation text of the report.
The PDF holds the description and the evidence of each finding. The PDF is the authoritative copy.
The Assets cells of F-2026-20514, F-2026-20527 and F-2026-20545 correct the report's repository labels; the file paths are as the report gives them.
Every finding has the status Pending Fix in the preliminary report.

The report lists 32 findings. By severity, 1 is High, 6 are Medium, 16 are Low, and 9 are Info.

## Applicable findings

| ID | Title | Severity | Why it applies to this repository |
|---|---|---|---|
| [F-2026-20487](#f-2026-20487) | BABE Session Key Also Controls the Operator Transaction Account | High | The report names `crates/transaction-crypto/src/lib.rs`, `node/src/insert_hybrid_key.rs`, `runtime/src/genesis_config_presets.rs`. |
| [F-2026-20489](#f-2026-20489) | Browser Signer Authorises Transactions from Message Requests | Medium | The report names `crates/transaction-crypto-core/src/lib.rs`, `crates/transaction-crypto-wasm/src/lib.rs`, `js/quip-signer/src/index.ts`. |
| [F-2026-20490](#f-2026-20490) | Hybrid Key Insertion Ignores Keystore Password And Stalls Finality | Medium | The report names `node/src/insert_hybrid_key.rs`. |
| [F-2026-20513](#f-2026-20513) | Secret URI Parser Keeps A Trailing Newline And Derives A Different Account | Medium | The report names `crates/transaction-crypto-core/src/lib.rs`, `crates/transaction-crypto-wasm/src/lib.rs`. |
| [F-2026-20525](#f-2026-20525) | Browser Signature Can Be Submitted as a False Equivocation | Medium | The report names `crates/transaction-crypto-core/src/lib.rs`, `crates/transaction-crypto-wasm/src/lib.rs`. |
| [F-2026-20542](#f-2026-20542) | Testnet Relaunch Reuses Live Consensus Keys, Making Old Signatures Slashable | Medium | The report names `runtime/src/genesis_config_presets.rs`. |
| [F-2026-20777](#f-2026-20777) | Omitted Development Phrase In The Mainnet Key Guard Lets Anyone Control A Validator Seated With It | Medium | The report names `node/src/insert_hybrid_key.rs`, `runtime/src/genesis_config_presets.rs`. |
| [F-2026-0444](#f-2026-0444) | Empty Secret URI Silently Resolves To The Public Development Key And Stops The Validator From Authoring And Voting | Low | The report names `node/src/insert_hybrid_key.rs`, `runtime/src/genesis_config_presets.rs`. |
| [F-2026-20492](#f-2026-20492) | Genesis GRANDPA Keys Are Checked by Length Only, Letting One Unusable Key Halt Finality | Low | The report names `runtime/src/genesis_config_presets.rs`. |
| [F-2026-20493](#f-2026-20493) | Secret URI Is Disclosed in Error Messages | Low | The report names `node/src/insert_hybrid_key.rs`. |
| [F-2026-20494](#f-2026-20494) | Weak Classical Public Keys Are Accepted | Low | The fix adds the same weak-key check to the transaction envelope verifier and to the genesis session-key check in this repository. |
| [F-2026-20495](#f-2026-20495) | Keystore Does Not Bind a Key to Its Scheme | Low | The report names `node/src/insert_hybrid_key.rs`. |
| [F-2026-20496](#f-2026-20496) | Hard-Derived Hybrid Keys Reduce to the Classical Scalar | Low | The fix moves this repository to the new junction derivation and regenerates the junction-derived development keys. |
| [F-2026-20515](#f-2026-20515) | Browser Envelope Verification Ignores Trailing Bytes | Low | The report names `crates/transaction-crypto-core/src/lib.rs`, `crates/transaction-crypto-wasm/src/lib.rs`. |
| [F-2026-20516](#f-2026-20516) | Account Export Hashes Bytes That Are Not A Hybrid Key | Low | The report names `crates/transaction-crypto-core/src/lib.rs`, `crates/transaction-crypto/src/lib.rs`, `crates/transaction-crypto-wasm/src/lib.rs`. |
| [F-2026-20522](#f-2026-20522) | Browser Signer Returns The Master Seed To Page Memory Where Copies Stay Uncleared | Low | The report names `crates/transaction-crypto-core/src/lib.rs`, `crates/transaction-crypto-wasm/src/lib.rs`. |
| [F-2026-20527](#f-2026-20527) | Hybrid Transactions Make Block Length the Binding Resource, Which Is Underpriced | Low | The report names `crates/transaction-crypto-core/src/lib.rs`, `crates/transaction-crypto/src/lib.rs`, `runtime/src/configs/mod.rs`. |
| [F-2026-20529](#f-2026-20529) | Browser Signer Does Not Check the Genesis Hash of the Payload | Low | The report names `crates/transaction-crypto-wasm/src/lib.rs`, `js/quip-signer/src/index.ts`. |
| [F-2026-20545](#f-2026-20545) | Disabled Validators Keep Producing Blocks | Low | The report names `runtime/src/configs/mod.rs`. |
| [F-2026-20546](#f-2026-20546) | Revert Command Leaves Block-Production Epoch Data Behind | Low | The report names `node/src/command.rs`. |
| [F-2026-20585](#f-2026-20585) | Epoch Authorship Query Re-Derives The Hybrid Key For Every Slot And Occupies Node CPU | Low | The report names `runtime/src/lib.rs`. |
| [F-2026-20514](#f-2026-20514) | Session Key Proof Verification Is Under-Weighted | Info | The report names `runtime/src/configs/mod.rs`, `runtime/src/lib.rs`. |
| [F-2026-20517](#f-2026-20517) | Grinding Tests Lock The Pre-Output Hash And Not The Protocol Bytes | Info | The import test that the remediation asks for is a node test in this repository. |
| [F-2026-20519](#f-2026-20519) | Suite Tests Omit The Empty Nonce Passed By Pair Signing | Info | The report names `crates/transaction-crypto-core/src/lib.rs`. |
| [F-2026-20544](#f-2026-20544) | Hybrid Consensus Tests Do Not Exercise Hybrid Keys | Info | The hybrid BABE import test and the hybrid VRF randomness test are in this repository. |
| [F-2026-20584](#f-2026-20584) | Raw Signing Exports Omit The 256-Byte Hash And The Chain Rejects The Extrinsic | Info | The report names `crates/transaction-crypto-core/src/lib.rs`, `crates/transaction-crypto-wasm/src/lib.rs`. |
| [F-2026-20586](#f-2026-20586) | Unprefixed Session Key Host Functions Block An Upstream Executor | Info | The report names `runtime/src/apis.rs`. |

## Findings that do not apply

- F-2026-20520 (Hybrid Key Construction Leaves Secret Copies In Process Memory). The report names files in the polkadot-sdk fork only.
- F-2026-20536 (Keystore Listing Copies Every Secret Into Unwiped Memory). The report names files in the polkadot-sdk fork only.
- F-2026-20518 (VRF Input Keeps A Transcript The Block Proof Does Not Sign). The report names files in the polkadot-sdk fork only.
- F-2026-20521 (Negative Tests for Signature Parsing Are Missing). The report names files in the polkadot-sdk fork only.
- F-2026-20524 (Hybrid VRF Proofs Are Verified Redundantly, Including An Unweighted Check In BABE Block Finalization). The report names files in the polkadot-sdk fork only.

## Detailed findings

<a id="f-2026-20487"></a>

### F-2026-20487: BABE Session Key Also Controls the Operator Transaction Account

| Field | Value |
|---|---|
| Severity | High |
| Impact rate | 5/5 |
| Likelihood rate | 2/5 |
| Status | Pending Fix |
| Assets | `crates/transaction-crypto/src/lib.rs` (quip-validator)<br>`node/src/insert_hybrid_key.rs` (quip-validator)<br>`runtime/src/genesis_config_presets.rs` (quip-validator) |

#### Remediation (report text)

Derive the BABE key, the GRANDPA key, and the transaction account from separate hard derivation paths. Derive the transaction account from its own key, never from the BABE public key. Store only the session-key derivations in the validator keystore. Keep the master mnemonic and the stash, Foundation, and faucet keys off validator hosts. On the live testnet, move sudo, the faucet authority, and Foundation membership to dedicated cold-storage or multisig accounts, or relaunch with a disjoint council. Reject genesis configurations in which a stash, Foundation, faucet, or spec-builder account equals account_id_from_public of any BABE authority key.

<a id="f-2026-20489"></a>

### F-2026-20489: Browser Signer Authorises Transactions from Message Requests

| Field | Value |
|---|---|
| Severity | Medium |
| Impact rate | 4/5 |
| Likelihood rate | 2/5 |
| Status | Pending Fix |
| Assets | `crates/transaction-crypto-core/src/lib.rs` (quip-validator)<br>`crates/transaction-crypto-wasm/src/lib.rs` (quip-validator)<br>`js/quip-signer/src/index.ts` (quip-validator) |

#### Remediation (report text)

Handle the two request types separately in QuipSigner.signRaw. Apply the transaction payload rule only to payload requests. Reject bytes requests, or wrap the message in the standard `<Bytes>…</Bytes>` envelope. Add a dedicated message-signing function to transaction-crypto-core and transaction-crypto-wasm that uses a signing context the runtime never accepts for transactions, and use it for bytes requests. Pass the request type and the original, unhashed data to the secret provider. Hash inside the trusted boundary where the user approves the request. Support structured transaction signing, so the wallet can decode and display the call, nonce, era and target chain before approval. Add a test confirming that a bytes request containing a valid transaction payload never produces a signature the runtime accepts.

<a id="f-2026-20490"></a>

### F-2026-20490: Hybrid Key Insertion Ignores Keystore Password And Stalls Finality

| Field | Value |
|---|---|
| Severity | Medium |
| Impact rate | 4/5 |
| Likelihood rate | 2/5 |
| Status | Pending Fix |
| Assets | `node/src/insert_hybrid_key.rs` (quip-validator)<br>`substrate/client/cli/src/commands/insert_key.rs` (polkadot-sdk) |

#### Remediation (report text)

Derive the public key with the keystore password before storing it, as key insert does. Reject an insertion when the secret does not re-derive to the public key being stored. Report a key as available only after a signing check succeeds, and report a signing failure as the validator being unable to participate.

<a id="f-2026-20513"></a>

### F-2026-20513: Secret URI Parser Keeps A Trailing Newline And Derives A Different Account

| Field | Value |
|---|---|
| Severity | Medium |
| Impact rate | 2/5 |
| Likelihood rate | 3/5 |
| Status | Pending Fix |
| Assets | `crates/transaction-crypto-core/src/lib.rs` (quip-validator)<br>`crates/transaction-crypto-wasm/src/lib.rs` (quip-validator) |

#### Remediation (report text)

In master_seed_from_secret_uri, reject a password that contains a newline, and accept a hex seed only when the prefix is lowercase 0x. Add a test that this function rejects a trailing newline, a Windows newline, and an uppercase 0X prefix, and that an empty password derives the same seed as HybridPair::from_string.

<a id="f-2026-20525"></a>

### F-2026-20525: Browser Signature Can Be Submitted as a False Equivocation

| Field | Value |
|---|---|
| Severity | Medium |
| Impact rate | 3/5 |
| Likelihood rate | 2/5 |
| Status | Pending Fix |
| Assets | `quip/primitives/crypto/src/substrate/signature.rs` (polkadot-sdk)<br>`substrate/primitives/consensus/babe` (polkadot-sdk)<br>`substrate/frame/babe` (polkadot-sdk)<br>`crates/transaction-crypto-core/src/lib.rs` (quip-validator)<br>`crates/transaction-crypto-wasm/src/lib.rs` (quip-validator) |

#### Remediation (report text)

Sign block seals under their own context, so a signature made for a message or a transaction cannot seal a header. Sign and verify proofs of possession under their own context, rather than through the ordinary signature path. Give finality votes their own context, separate from block seals, transactions, and proofs of possession. Reject bytes requests in the browser signer, or wrap them so the signed bytes cannot be a header pre-hash. Show the operator which role a request is asking for. Require an equivocation report to carry a valid leader-election proof for each header, and require the authority index in each header to be the reported key's index. Derive the block-production key and the transaction account from separate secrets, and do not load the block-production key into the browser signer.

<a id="f-2026-20542"></a>

### F-2026-20542: Testnet Relaunch Reuses Live Consensus Keys, Making Old Signatures Slashable

| Field | Value |
|---|---|
| Severity | Medium |
| Impact rate | 3/5 |
| Likelihood rate | 2/5 |
| Status | Pending Fix |
| Assets | `runtime/src/genesis_config_presets.rs` (quip-validator) |

#### Remediation (report text)

Generate a new account, block-production key, and finality key for every operator before the relaunch. Run validate_mainnet_network_keys, or the same comparison, on the relaunch preset so a key used on the live testnet is rejected at genesis. Include a chain identifier in the finality vote and the block seal, so a signature from one chain fails on another. Do not run the live testnet and the relaunch with the same block-production keys at the same time.

<a id="f-2026-20777"></a>

### F-2026-20777: Omitted Development Phrase In The Mainnet Key Guard Lets Anyone Control A Validator Seated With It

| Field | Value |
|---|---|
| Severity | Medium |
| Impact rate | 5/5 |
| Likelihood rate | 1/5 |
| Status | Pending Fix |
| Assets | `node/src/insert_hybrid_key.rs` (quip-validator)<br>`runtime/src/genesis_config_presets.rs` (quip-validator)<br>`substrate/client/cli/src/commands/insert_key.rs` (polkadot-sdk) |

#### Remediation (report text)

Add the development phrase with no derivation path to the forbidden set in validate_mainnet_network_keys, in the production runtime and in the testnet runtime copy, and add that input to the collision test. Reject an empty secret and a secret with no phrase in insert-hybrid-key, in the hybrid schemes of key insert, and in the genesis derivation tool.

<a id="f-2026-0444"></a>

### F-2026-0444: Empty Secret URI Silently Resolves To The Public Development Key And Stops The Validator From Authoring And Voting

| Field | Value |
|---|---|
| Severity | Low |
| Impact rate | 3/5 |
| Likelihood rate | 1/5 |
| Status | Pending Fix |
| Assets | `node/src/insert_hybrid_key.rs` (quip-validator)<br>`runtime/src/genesis_config_presets.rs` (quip-validator)<br>`substrate/client/cli/src/commands/insert_key.rs` (polkadot-sdk) |

#### Remediation (report text)

Reject an empty or whitespace-only secret URI, from a file or --suri, and reject a URI whose text before the first /// is empty, in insert-hybrid-key and in the hybrid schemes of key insert. //Alice and //Alice///password stay accepted. In validate_mainnet_network_keys, also block the BABE key, GRANDPA key and account derived from from_string("").

<a id="f-2026-20492"></a>

### F-2026-20492: Genesis GRANDPA Keys Are Checked by Length Only, Letting One Unusable Key Halt Finality

| Field | Value |
|---|---|
| Severity | Low |
| Impact rate | 4/5 |
| Likelihood rate | 1/5 |
| Status | Pending Fix |
| Assets | `runtime/src/genesis_config_presets.rs` (quip-validator) |

#### Remediation (report text)

Reject a genesis block-production or finality key unless it decodes as a valid public key for that scheme. Require a proof of possession for each genesis finality key, checked when the preset is built, so the key is both well formed and held by the operator. Check the exported raw specification in continuous integration, confirming that every finality authority decodes and matches the preset. Launch with at least four finality authorities, so finality can continue if one key is unusable.

<a id="f-2026-20493"></a>

### F-2026-20493: Secret URI Is Disclosed in Error Messages

| Field | Value |
|---|---|
| Severity | Low |
| Impact rate | 3/5 |
| Likelihood rate | 1/5 |
| Status | Pending Fix |
| Assets | `substrate/client/cli` (polkadot-sdk)<br>`node/src/insert_hybrid_key.rs` (quip-validator) |

#### Remediation (report text)

Report a rejected secret by the kind of failure and, where useful, the position of the bad character. Never print the secret itself, in either debug or display form. Keep using the file the insertion command already accepts, and wipe the secret from memory after use. Apply the same limit to the stock key insert path, which prints this error the same way.

<a id="f-2026-20494"></a>

### F-2026-20494: Weak Classical Public Keys Are Accepted

| Field | Value |
|---|---|
| Severity | Low |
| Impact rate | 1/5 |
| Likelihood rate | 1/5 |
| Status | Pending Fix |
| Assets | `quip/primitives/crypto-core/src/suite/ed25519_fndsa512.rs` (polkadot-sdk)<br>`quip/primitives/crypto-core/src/suite/sr25519_fndsa512.rs` (polkadot-sdk) |

#### Remediation (report text)

Reject an ed25519 half that has small order, and require its encoding to be canonical. Reject the all-zero sr25519 public key. Run these checks when a public key is decoded and when session keys are registered, so a weak key cannot enter an authority set or an account. Add tests that an identity or small-order classical half is rejected for both suites, including through hybrid verification.

<a id="f-2026-20495"></a>

### F-2026-20495: Keystore Does Not Bind a Key to Its Scheme

| Field | Value |
|---|---|
| Severity | Low |
| Impact rate | 2/5 |
| Likelihood rate | 1/5 |
| Status | Pending Fix |
| Assets | `substrate/client/keystore` (polkadot-sdk)<br>`node/src/insert_hybrid_key.rs` (quip-validator) |

#### Remediation (report text)

Bind each hybrid scheme to its role at insertion, and reject a role that does not match the scheme. Record the scheme in the keystore file, and return a key only when the recorded scheme matches the one being requested. Report a key as present only after it re-derives under the requested scheme, and use that check for finality lookup and the session-key RPCs.

<a id="f-2026-20496"></a>

### F-2026-20496: Hard-Derived Hybrid Keys Reduce to the Classical Scalar

| Field | Value |
|---|---|
| Severity | Low |
| Impact rate | 3/5 |
| Likelihood rate | 1/5 |
| Status | Pending Fix |
| Assets | `quip/primitives/crypto/src/substrate/sr25519_fndsa512.rs` (polkadot-sdk) |

#### Remediation (report text)

Derive an H4 hard junction from the master seed itself, as the finality suite already derives from its seed, and version the change because it produces different keys. Until that derivation exists, reject hard paths for H4 keys and state that a bare mnemonic is required. Add a test that a child derived from the parent scalar alone is not the H4 child once the derivation includes the master seed.

<a id="f-2026-20515"></a>

### F-2026-20515: Browser Envelope Verification Ignores Trailing Bytes

| Field | Value |
|---|---|
| Severity | Low |
| Impact rate | 1/5 |
| Likelihood rate | 1/5 |
| Status | Pending Fix |
| Assets | `crates/transaction-crypto-core/src/lib.rs` (quip-validator)<br>`crates/transaction-crypto-wasm/src/lib.rs` (quip-validator) |

#### Remediation (report text)

In decode_envelope, reject a buffer whose length is not HYBRID_PUBLIC_LEN plus HYBRID_SIGNATURE_LEN. In verify_envelope, return that length error to the caller. Add a test that verify_envelope rejects an envelope with one byte after a valid encoding.

<a id="f-2026-20516"></a>

### F-2026-20516: Account Export Hashes Bytes That Are Not A Hybrid Key

| Field | Value |
|---|---|
| Severity | Low |
| Impact rate | 2/5 |
| Likelihood rate | 1/5 |
| Status | Pending Fix |
| Assets | `crates/transaction-crypto-core/src/lib.rs` (quip-validator)<br>`crates/transaction-crypto/src/lib.rs` (quip-validator)<br>`crates/transaction-crypto-wasm/src/lib.rs` (quip-validator) |

#### Remediation (report text)

In account_id_from_public_bytes and the WebAssembly account export, reject input that is not 929 bytes or that does not decode as an H4 public key. In sign_payload_from_secret, derive the public key from the secret and reject a supplied public key that differs.

<a id="f-2026-20522"></a>

### F-2026-20522: Browser Signer Returns The Master Seed To Page Memory Where Copies Stay Uncleared

| Field | Value |
|---|---|
| Severity | Low |
| Impact rate | 2/5 |
| Likelihood rate | 1/5 |
| Status | Pending Fix |
| Assets | `crates/transaction-crypto-core/src/lib.rs` (quip-validator)<br>`crates/transaction-crypto-wasm/src/lib.rs` (quip-validator) |

#### Remediation (report text)

Keep the master seed inside the WebAssembly module. Create the signer from the phrase, hold the seed in memory that wipes itself, and export the public key, a sign operation, and an explicit wipe. Take a signer handle in publicFromSeed and signPayloadFromSeed. Do not return the seed from seedFromMnemonic. Clear the decoded hex buffer in decode_hex on the public-key path and the signing path. Clear the local seed array in public_key_from_seed and sign_payload_from_seed on success and on error. Clear the phrase entropy in master_seed_from_mnemonic on success and on error, and clear the seed array in seed_from_mnemonic after the hex string is built.

<a id="f-2026-20527"></a>

### F-2026-20527: Hybrid Transactions Make Block Length the Binding Resource, Which Is Underpriced

| Field | Value |
|---|---|
| Severity | Low |
| Impact rate | 2/5 |
| Likelihood rate | 2/5 |
| Status | Pending Fix |
| Assets | `crates/transaction-crypto-core/src/lib.rs` (quip-validator)<br>`crates/transaction-crypto/src/lib.rs` (quip-validator)<br>`runtime/src/configs/mod.rs` (quip-validator) |

#### Remediation (report text)

Price length so that a full length allowance costs about what a full compute allowance costs. That is about 381,000 planck per byte, which makes a 1,722-byte transfer pay about 0.00066 units in length fees. Check that against the product's fee goals before choosing the rate. Let the length fee respond to block fullness, or price bytes separately from compute, so that a length-bound block is not cheaper than a compute-bound block. State the worst-case transaction size for the hybrid envelope, 1,722 bytes for a standard transfer, in the runtime limits, and confirm the block length allowance is sized for it. Record the envelope size as a residual of the H4 scheme, since reducing it requires a change in the library.

<a id="f-2026-20529"></a>

### F-2026-20529: Browser Signer Does Not Check the Genesis Hash of the Payload

| Field | Value |
|---|---|
| Severity | Low |
| Impact rate | 3/5 |
| Likelihood rate | 1/5 |
| Status | Pending Fix |
| Assets | `crates/transaction-crypto-wasm/src/lib.rs` (quip-validator)<br>`js/quip-signer/src/index.ts` (quip-validator) |

#### Remediation (report text)

Decode the fixed fields at the end of a transaction payload before signing, and reject the request when its genesis hash differs from the one configured for the account. Make the genesis hash a required account setting rather than an optional label. Show the chain, call, nonce, and era to the user before they approve, and refuse a request that cannot be decoded. Use a separate key for each network, so that a signature for one network cannot be applied to another.

<a id="f-2026-20545"></a>

### F-2026-20545: Disabled Validators Keep Producing Blocks

| Field | Value |
|---|---|
| Severity | Low |
| Impact rate | 2/5 |
| Likelihood rate | 2/5 |
| Status | Pending Fix |
| Assets | `runtime/src/configs/mod.rs` (quip-validator)<br>`substrate/frame/babe/src/lib.rs` (polkadot-sdk) |

#### Remediation (report text)

Point the block-production pallet's disabled-validator setting at the session pallet, so a disabled author is rejected. Stop a local validator from authoring once it is disabled, so an honest node does not produce a block the runtime will reject. Add a runtime test that reports a validator and then rejects a block that validator authors.

<a id="f-2026-20546"></a>

### F-2026-20546: Revert Command Leaves Block-Production Epoch Data Behind

| Field | Value |
|---|---|
| Severity | Low |
| Impact rate | 1/5 |
| Likelihood rate | 1/5 |
| Status | Pending Fix |
| Assets | `node/src/command.rs` (quip-validator) |

#### Remediation (report text)

Call the block-production revert in the same cleanup, before the finality revert, as the upstream Substrate node does. Add a node test that reverts across an epoch change and then imports the replacement chain. Tell operators not to sign a different block or vote for a different chain over a range they have already signed. Signing a second, conflicting block for the same slot is an equivocation.

<a id="f-2026-20585"></a>

### F-2026-20585: Epoch Authorship Query Re-Derives The Hybrid Key For Every Slot And Occupies Node CPU

| Field | Value |
|---|---|
| Severity | Low |
| Impact rate | 2/5 |
| Likelihood rate | 2/5 |
| Status | Pending Fix |
| Assets | `substrate/client/keystore/src/local.rs` (polkadot-sdk)<br>`substrate/client/consensus/babe/src/authorship.rs` (polkadot-sdk)<br>`substrate/client/consensus/babe/rpc/src/lib.rs` (polkadot-sdk)<br>`runtime/src/lib.rs` (quip-validator) |

#### Remediation (report text)

In the epoch authorship query, build each local block-production key once and reuse that pair for every slot of the query. Run that slot walk outside the async RPC handler.

<a id="f-2026-20514"></a>

### F-2026-20514: Session Key Proof Verification Is Under-Weighted

| Field | Value |
|---|---|
| Severity | Info |
| Impact rate |  |
| Likelihood rate |  |
| Status | Pending Fix |
| Assets | `quip/primitives/crypto/src/substrate/signature.rs` (polkadot-sdk)<br>`runtime/src/configs/mod.rs` (quip-validator)<br>`runtime/src/lib.rs` (quip-validator) |

#### Remediation (report text)

Replace pallet_session::weights::SubstrateWeight on the session configuration with a set_keys weight measured on this runtime with hybrid block-production and finality keys.

<a id="f-2026-20517"></a>

### F-2026-20517: Grinding Tests Lock The Pre-Output Hash And Not The Protocol Bytes

| Field | Value |
|---|---|
| Severity | Info |
| Impact rate |  |
| Likelihood rate |  |
| Status | Pending Fix |
| Assets | `quip/primitives/crypto/src/substrate/sr25519_fndsa512.rs` (polkadot-sdk)<br>`substrate/client/consensus/babe/src/tests.rs` (polkadot-sdk) |

#### Remediation (report text)

In a_second_valid_proof_has_the_same_vrf_output and grinding_many_valid_proofs_cannot_move_the_output, assert that make_bytes returns the same bytes for both proofs under the slot-score context and under RANDOMNESS_VRF_CONTEXT. Add a block-production import test that builds a hybrid authority with the on-disk keystore and rejects a primary seal after its post-quantum binding changes.

<a id="f-2026-20519"></a>

### F-2026-20519: Suite Tests Omit The Empty Nonce Passed By Pair Signing

| Field | Value |
|---|---|
| Severity | Info |
| Impact rate |  |
| Likelihood rate |  |
| Status | Pending Fix |
| Assets | `quip/primitives/crypto-core/src/suite/ed25519_fndsa512.rs` (polkadot-sdk)<br>`quip/primitives/crypto-core/src/suite/sr25519_fndsa512.rs` (polkadot-sdk)<br>`quip/primitives/crypto/src/substrate/signature.rs` (polkadot-sdk)<br>`crates/transaction-crypto-core/src/lib.rs` (quip-validator) |

#### Remediation (report text)

Add an H2 test and an H4 test that sign two different messages with the empty nonce passed by the pair sign method and by the transaction signer, and require the signatures to differ.

<a id="f-2026-20544"></a>

### F-2026-20544: Hybrid Consensus Tests Do Not Exercise Hybrid Keys

| Field | Value |
|---|---|
| Severity | Info |
| Impact rate |  |
| Likelihood rate |  |
| Status | Pending Fix |
| Assets | `substrate/client/consensus/babe` (polkadot-sdk) |

#### Remediation (report text)

Port the block-production client tests to a keystore that holds hybrid keys. Reject a seal whose classical half is invalid, a seal whose post-quantum half is invalid, and a verifiable-random-function proof for the wrong slot. Make the finality test helper accept a 929-byte authority id, and run the finality pallet tests in continuous integration. Add a test that the randomness deposited at the end of a block is the bytes derived from the verified hybrid proof.

<a id="f-2026-20584"></a>

### F-2026-20584: Raw Signing Exports Omit The 256-Byte Hash And The Chain Rejects The Extrinsic

| Field | Value |
|---|---|
| Severity | Info |
| Impact rate |  |
| Likelihood rate |  |
| Status | Pending Fix |
| Assets | `crates/transaction-crypto-core/src/lib.rs` (quip-validator)<br>`crates/transaction-crypto-wasm/src/lib.rs` (quip-validator) |

#### Remediation (report text)

Add a function in the shared core and in the WebAssembly export that applies the 256-byte rule before signing. Name the existing sign functions as raw-message signing. Add a test that signs a payload longer than 256 bytes through the WebAssembly export and compares the signed bytes with the runtime.

<a id="f-2026-20586"></a>

### F-2026-20586: Unprefixed Session Key Host Functions Block An Upstream Executor

| Field | Value |
|---|---|
| Severity | Info |
| Impact rate |  |
| Likelihood rate |  |
| Status | Pending Fix |
| Assets | `quip/primitives/crypto/src/substrate/signature.rs` (polkadot-sdk)<br>`substrate/primitives/io/src/lib.rs` (polkadot-sdk)<br>`runtime/src/apis.rs` (quip-validator) |

#### Remediation (report text)

Document ext_crypto_crypto_generate_version_1 and ext_crypto_crypto_sign_with_version_1 as required executor imports. Leave missing host functions forbidden. Move the three host functions onto a separate runtime interface and register that interface on the node. Instantiate this runtime in CI with an executor limited to the upstream host-function set. Fail the job when instantiation fails.
