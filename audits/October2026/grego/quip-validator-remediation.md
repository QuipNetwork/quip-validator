# Grego audit, October 2026: Remediation in `quip-validator`

This file records how `quip-validator` answers each finding in
`quip-validator-applicable.md`. Of the 26 applicable findings, 23 are fixed,
1 is open (W1-005), and the owner will not fix 1 (W3-007). W1-001 has no
description in the export, and the change for W1-003 removes the code path
that its title names.

Status: on 2026-12-25, on the project owner's decision and ahead of
Grego's retest, this branch was synced with `audit-october-2026` (Aeon and
CertiK) and moved to the merged polkadot-sdk fork and the pqhybridsign
release candidate. The hybrid key code is now pqhybridsign 0.2.0's
(CertiK's); Grego's tests and checks were kept or ported where 0.2.0 lacked
them. "After the sync" below describes that state.

## Basis

| Item | Value |
|---|---|
| Scans | GregoAI wp-1 (2026-11-09), wp-2 (2026-11-11), and wp-3 (2026-11-09) |
| Audited pin | `84d4075` (scope freeze). Some findings cite the later pins `962ea17` and `28e2436` |
| Remediation base | `962ea17` on `audit-october-2026` |
| Remediation branch | `grego-audit-October2026-remediation` |
| wp-1 merge | `99d61b7`, which merges !132 at head `1a8461c` |
| wp-1 and wp-3 merge | `8c6c58d`, which merges !134 at head `08ac62e` |
| wp-3 merge | `12d8dd9`, which merges !135 at head `a16ecb0` |
| wp-2 merge | `3c34405`, which merges !177 at head `c15906f` |
| xqvm repin merge | `a2365db`, which merges !178 at head `8ebc287` |
| polkadot-sdk fork pin | `5b78048e828` on `gitlab.com/quip.network/polkadot-sdk`: the polkadot-sdk grego remediation head `6bc2115` plus QUI-2790 D3a, which makes the extrinsic's call decode limit a const parameter (`MAX_CALL_SIZE`) that the runtime sets. `6bc2115` merges the hybrid key fixes (polkadot-sdk !17) and the revive dry-run clamp (polkadot-sdk !18) |
| pqhybridsign pin | `0c8eaa81`, QUIP HD v1 (pqhybridsign !44), at the remediation head. After the sync: the release candidate `26f3692` (pqhybridsign `audit-october-2026`, version 0.2.0), in the root and in `crates/transaction-crypto-py` |
| polkadot-sdk pin after the sync | `ec03a36` on `github.com/QuipNetwork/polkadot-sdk`, the merge of polkadot-sdk #29 into `audit-october-2026` (all 74 crates) |
| Sync merge | `296228f`: merges `audit-october-2026` at `4ce166d` into `94ed81d`. CertiK's validator port carries rebased copies of 16 of the 31 wp-2 commits; the 24 conflicts resolve to 0.2.0's code except the `insert-hybrid-key` `InvalidPhrase` message and test and Grego's F1 fee check in the genesis tests. The `hybrid_leaf` parity tests are removed, and so are the second copies of two rebased genesis tests and Grego's `clean_suri_text`, which `SuriInput` replaces. |
| Follow-ups | `fbca34b` makes the signers accept only the secret URIs the node accepts; `c8ee280` rewrites the docs for 0.2.0's derivation |
| xqvm pin | `=0.7.0` from crates.io, which contains `xquad` !256; `=0.7.1` on the reconciled line (operands of EQUALITY / ATLEAST / ATLEASTW read in place) |

The stack !132, !134, and !135 starts from the Aeon remediation head `c2537fe`,
so the Aeon commits in it are the same commits as on
`aeon-audit-October2026-remediation`. The merge commit of !177 resolves the
SDK pin, because both branches changed it. The analysis compared each finding
with the commits between `962ea17` and the remediation head. A workspace
`cargo check --tests` passes on `c15906f`. The pipelines of the merged MRs
ran the test suites.

The stack pinned xqvm to `4f6fa85`, a review revision of `xquad` !256 that is
on no branch, so a clean build could not fetch it. !178 pins the 0.7.0
release instead. Its pipeline passed `cargo-test`, `runtime-parity`, and
`release:build-pypi`.

## Findings

Each commit identifier is a commit on the remediation branch. The commit
messages name the wp-2 findings G-001 to G-003.

| Finding | Commit | Remediation |
|---|---|---|
| W1-001 | `1385766` | Addressed by removal. The export gives a title for this finding but no description. Before it takes the deposit, `store_program` now skips the full xqvm checker with its stack-depth analysis. It runs the decode, the canonical-bytes check, the control-flow shape limits, and two lexical passes (`LoopNestingPhase` and `JumpSpanPhase`). The VM bounds the stack at run time. |
| W1-002 | `615cf4b`, `a34b96c`, `6a603c3`, `2c48070` | Fixed. Each VM run has a cap of 1 MiB, `MaxVmMemory` for `execute` and `MaxTransformVmMemory` for the compute mempool, and a runtime test requires both caps to be powers of two. With memory freed on drop after every run, the heap of one block depends on the cap and the allocator orders, whatever the number of runs. A heap census in both runtimes measures that bound. The pinned values keep it 32 MiB under the 128 MiB node heap.<br><br>Not taken: the block-scoped memory counter in `execute`, and a rule that the author runs its finished block in one runtime call. The census shows that the per-run cap bounds the block with no new storage. <br><br>Reconciled line (polkadot-stable2609): block import now runs on twice the configured heap upstream (polkadot-sdk #11557: `CallContext::Onchain { import: true }` doubles the on-chain heap allocation strategy), while block building keeps the configured heap. The census and the PoCs keep measuring the builder's single heap (`import: false`), the stricter of the two, so the bound above holds with the import margin on top. |
| W1-003 | `1385766`, `1f28cd8`, `cea3c5f` | Fixed. `store_program` no longer runs the register analysis, so the reported program cannot reach the solver. Job-spec registration checks only that the program exists and decodes. The pinned xqvm also treats `Unset` as the bottom of the register lattice and gives the solver a work budget, the fix that `xquad` !242 made for the Aeon finding QUIP-02.<br><br>Not taken: the transaction-pool filter on `store_program` and the RPC rule for `state_call`. They were interim measures until the runtime upgrade. |
| W1-004 | `cc9bd45`, `0a6c7d6`, `1dfd646` | Fixed. `validate_proof` and `submit_solution` count only distinct answers. Two rows are copies when they are equal or global spin flips of each other, and the count uses the canonical answer from W1-012.<br><br>Not taken: the minimum distance between every pair of rows. The owner decided on 2026-11-23 to keep diversity measured on the rows as given (`a51e1e0`).<br><br>Family proofs: from the reconciled line on, the rule also covers proofs against family topologies, which main added after the audit. The commit "quantum-pow: apply the W1-004 distinct-answer rule to family proofs" builds the same `AnswerCanonicalizer` from the family instance regenerated on chain (`quantum_validation::families::instance_canonicalizer`, returned by `decode_witnesses`), and every row must pass `verify_witness` before it is collapsed. Without it, a polariton witness's isolated spins could be varied freely, so one answer met any `min_solutions` gate. |
| W1-005 | none | Open. The difficulty controller still sizes the hardening step after a win from the energy that the winner reveals. No commit on this branch changes `difficulty.rs`. |
| W1-006 | `5fe80b6`, `1abea5b`, `5b1e390` | Fixed. `propose_job` transfers the reward to an escrow account that belongs to the order, so a freeze on the proposer can no longer block payout. The transfer refuses funds that the proposer cannot spend. A remainder that a reaped proposer cannot receive goes to the first-ranked winner.<br><br>Not taken: a hold with `transfer_on_hold`. The escrow account gives the same separation from the proposer's balance. |
| W1-007 | `847604e` | Fixed. The `submit_proof` weight, the energy curve, and the difficulty API read a small `TopologySummary` record, not the full topology. A missing summary means that the topology is not registered.<br><br>Not taken: the weight that reads no storage and refunds from the maximum topology. The summary read has a fixed, small size. |
| W1-008 | `8accd04`, `aea3261`, `6dff087` | Fixed. The `execute` weight has an output-slots component, so the declared output area is paid for. The reference-machine weights set its coefficient. The pinned xqvm reads bytecode through a cursor with no label table. That change, `xquad` `3775c62` in 0.4.2, removes the unpriced CPU work.<br><br>Not taken: the per-target weight term and the block-level integrity test. |
| W1-009 | `004ad11`, `7dc4731`, `17e7278` | Fixed. `participants_by_qblock` reads at most `limit` rows from the cursor's storage key, and the runtime API is at version 2. `on_idle` deletes participation older than 5,040 qblocks, a bounded number of entries in each block. |
| W1-010 | `a961a20`, `3fc2066` | Fixed as recommended. `TopologyIndex` resolves each edge's endpoint positions once, and scoring reads the positions directly, so the map lookups in the scoring loop are gone. The mempool benchmarks run on a topology with scattered, shuffled node ids and distinct edges, and the reference-machine weights come from that layout. |
| W1-011 | `73a2e86`, `6f2cdd7`, `1385766` | Fixed. `store_program` runs `JumpSpanPhase` from xqvm 0.6.0, which rejects a jump into or out of a loop body. The pallet reports it as `VerifierJumpAcrossLoopBoundary`. |
| W1-012 | `f8805a0`, `04342d5`, `cee6bd5` | Fixed. A ranking place belongs to an answer, not to an account. For the best row the pallet stores the hash of its canonical form. An `OrderAnswers` index then refuses a second solver with the same answer. Solver registration holds a deposit since the Aeon fix for QUIP-29. |
| W1-013 | `6dff087`, `4d95e79` | Fixed. The pinned xqvm reads the `ENERGY` sample in place, with no clone (`xquad` !248). The heap census re-measured the VM budget under that version. |
| W1-014 | `1385766`, `73a2e86` | Fixed. `store_program` no longer runs the register checks, and the pinned xqvm skips dead blocks in them (`xquad` !249). |
| W2-001 | `5407141`, `f01d378`, `ce1b784`, `b7be219`, `960ac29`, `bccc958`, `796c179` | Fixed as recommended. `insert-hybrid-key` asks for the secret URI on the terminal when `--suri` is omitted. Its errors use fixed text with no secret, and it strips a UTF-8 BOM from a file. The fork pin adds the same rule to the `sc-cli` key commands.<br><br>After the sync: the fork's hybrid pairs return input-free errors too (polkadot-sdk `9335d0b`), so a quoted secret URI is `InvalidPhrase`. The browser, Python and core signers accept only junction-free secret URIs that the node also accepts (`fbca34b`); before that commit they accepted an uppercase `0X` seed, a `///password` after a `0x` seed (and ignored it), and tabs, no-break spaces, line breaks or a ligature in the phrase. |
| W2-002 | `feaef1d`, `99c4f4f`, `6e2578f`, `c15906f` | Fixed. The envelope verify refuses the sr25519 identity as the classical half, and genesis refuses session keys with a degenerate classical half. The fork pin makes the H1 to H4 suites refuse small-order ed25519 halves and the sr25519 identity. The check applies to signatures and to VRF output.<br><br>After the sync: the checks inside `pqhybridsign` are in the pinned release candidate (CertiK QPA-01 and QPA-02; F-02 makes Ed25519 strict RFC 8032), and genesis keeps CertiK's QPA-02 check of every BABE authority before it writes storage. |
| W2-003 | `c59a47f`, `75db76e`, `fd0cc05`, `4b3ba64`, `93e938e` | Fixed. The fork and `pqhybridsign` derive hard junctions with the QUIP HD construction, so a derived H4 key keeps its FN-DSA half. The signers use the same derivation, a golden parity file checks them, and the fixtures that hold derived keys are regenerated. Every key derived from a phrase changes, so the release notes (`93e938e`) list the testnet key rotation as a release blocker.<br><br>After the sync: **Grego's `hybrid_leaf` does not ship.** pqhybridsign 0.2.0 derives a phrase key's halves on separate paths: the classical half is the Substrate key of the same secret URI, and the post-quantum half is QUIP HD v1 (`mnemonic::pq_seed`) at account 0 and an index taken from the junctions. A derived H4 key still keeps its FN-DSA half: a phrase junction picks the post-quantum index, and a raw root seed derives hard junctions with pqhybridsign's HKDF junction. The golden parity file is removed with `hybrid_leaf` (its generator was deleted in pqhybridsign `1091d98`); a test in `transaction-crypto` checks instead that every secret URI the signers take gives the node's component seeds and public key. `scripts/regenerate-quip-hd-fixtures.sh` at the new pins reproduces every checked-in derived key with no change, and `docs/release-notes/quip-hd-v1.md` is rewritten for 0.2.0 (`c8ee280`). |
| W3-001 | `3d6b823`, `d4554a1`, `ee2e13b`, `646172d`, `1800a13`, `4e501d9`, `782bf78`, `fedcb33` | Fixed with commit-reveal. Each solver commits to a hash of its answer and a salt, then reveals in a later block. Reveals rank at the block of their commitment. The ranking key orders by energy first, with ties broken by commitment block and then by arrival order. A copied commitment cannot be revealed by another solver. `MinBlockWait` is 4 blocks.<br><br>Not taken: a commitment deposit, and a separate commit phase that closes before reveals start. The owner removed the deposit on 2026-12-01. A commitment pays only its transaction fee. |
| W3-002 | `6a330ec` | Fixed by the Aeon fix for QUIP-01, which this branch contains. A `TimestampFloor` hook rejects a block whose timestamp is earlier than the explicit launch time. The mainnet and relaunch-testnet presets refuse to export until that time is set.<br><br>Not taken: the fixed floor inside `accrue`. The hook runs before staking anchors its first era, so one check covers both paths. |
| W3-003 | `fa4f45f` | Fixed as recommended. The weight annotation of `dispatch_as_root` reads the inner dispatch info once, so the estimate grows linearly with depth. Tests in both runtimes validate a 60-deep nest under a 10-second watchdog.<br><br>Not taken: the depth check before the weight computation. The depth limit still runs at dispatch. |
| W3-004 | `421fb7a`, `c15906f` | Fixed in the fork. The `pallet-revive` dry run clamps its weight limit to one block, and the eth dry run and `trace_call` refuse a pallet call heavier than one block. Runtime tests run a looping constructor with twice the block weight and with `Weight::MAX`.<br><br>Not taken in code: the RPC deployment rules and the upstream report. These are operations work. |
| W3-005 | `cce4933`, `63ec847`, `2c48070`, `722c9f7` | Fixed. `LengthToFee` charges 0.1 µQUIP for each byte, and a Normal block costs about 0.41 QUIP to fill. `BlockLength` is 3.5 MiB for Normal and 3.75 MiB for Operational, and `eth_transact` refuses a payload larger than 1,245,184 bytes before it decodes it.<br><br>Not taken: the rate of 1 µQUIP for each byte. The owner chose a tenth of that rate. |
| W3-006 | `b4823d5`, `e8d88ec`, `9e96ca3`, `2c08a2d`, `14f8435` | Fixed. Each job order holds a storage deposit for its maximal record size, and the pallet releases it once when it prunes the order. Unsolved orders close themselves at expiry. `claim_reward` and `reclaim_order` finalise a due order themselves, so the expiry queue cannot delay settlement. The decode issue in `open_order_ids` is fixed by the Aeon fix for QUIP-15. |
| W3-007 | none | Won't fix. The owner keeps chain id 20033 for the relaunch testnet, so Ethereum transactions signed on the earlier testnet stay valid on a relaunched one. The relaunch testnet preset uses `TESTNET_CHAIN_ID` (20033), and `DefaultChainId` falls back to it.<br><br>The replay within one chain, after an account is reaped and its nonce restarts at 0, is GregoAI finding 010. QUI-2810 fixes it separately: an account that has signed a transaction is never reaped (`docs/release-notes/qui-2810-keep-signed-accounts.md`). GregoAI rates the mainnet case a "just in case" report. |
| W3-008 | `15467cc`, `419f675`, `cea3c5f`, `7c70a44` | Fixed at source. The pinned xqvm charges a model lookup in `GETLINE` and `GETQUAD` 6 steps, and indexed vec and sample access 2 or 3 steps. The prices come from the validator's dependent-chain benchmarks. A runtime guard holds `MaxStepLimit` above the largest benchmarked chain.<br><br>Follow-up, done in `8ebc287` (!178): the stack first pinned `4f6fa85`, which lacks `97f13bf`. With the 0.7.0 release, which contains `97f13bf`, a one-cell grid scan of a model pays at least one model lookup. |
| W3-009 | `acdbcc3`, `4c8f124`, `4388e48`, `55819bb` | Fixed. A miner gets one accepted proof in each block. After the 8-proof limit, a proof is accepted only if it beats the block's best proof. A miner that deregistered is not paid. At most 400 miners can have an accepted proof in one block. |

## Open work before a release

The remediation branch is not a release. These items remain:

1. Fix W1-005, or record why it is acknowledged.
2. Run the W8 weight benchmarks on the reference machine under xqvm 0.7.0.
   The pipeline runs them only as manual jobs.
3. Replace the polkadot-sdk and `pqhybridsign` git pins (`ec03a36`, `26f3692`)
   with tagged releases.
4. Rotate the testnet keys that were derived from a phrase, as the QUIP HD
   release notes require.
5. Calibrate the `UNMEASURED` weights on the reference machine. QUI-2353
   tracks this work.

## Consensus note

`audit-october-2026` with all four remediations carries three consensus-rule
changes. Old and new binaries disagree on signatures and blocks:

1. Strict RFC 8032 Ed25519 verification (pqhybridsign F-02), from the
   pqhybridsign release candidate this branch pins. Old binaries also accept
   signatures that only ZIP-215 accepts.
2. The pqhybridsign 0.2.0 signature framing, from the same pin: the message
   prefix byte is `0x02` (0.1.0: `0x01`), and the signed message commits to the
   composite public key. Old and new binaries disagree on every hybrid
   signature.
3. The BABE seal domain (Hacken F-2026-20525): a seal signs
   `"quip/babe-seal/v1" ‖ pre_hash`, not the bare pre-hash. It comes with the
   Hacken remediation (quip-validator !193, polkadot-sdk #30), not with this
   branch.

Deploy them only with the coordinated chain-wipe relaunch (Runtime 120), with
every validator on the new binary, never as a rolling upgrade.
