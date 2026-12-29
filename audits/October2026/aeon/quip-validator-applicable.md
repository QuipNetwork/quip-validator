# Aeon audit, October 2026: Findings that apply to `quip-validator`

Source: *Quip Chain security audit*, Aeon, version v1.1 final, dated 2026-11-17
(`quip-chain-audit-v1.1-final.pdf` in this folder).

This file reproduces section 6 of the report for the 28 of 31 findings
that apply to `quip-validator`. The text is converted from the PDF and keeps the wording of the
report. The PDF is the authoritative copy. Severities describe the audited pins. Statuses
are the results of the fix review of 2026-11-17.

## Applicable findings

| ID | Title | Severity | Status | Why it applies to this repository |
|---|---|---|---|---|
| [QUIP-01](#quip-01) | Low-slot genesis timestamp makes emission and staking mint decades of rewards | Medium | FIXED (fix review, Appendix E) | Target is the emission controller pallet and the staking payout configuration in this repository. |
| [QUIP-02](#quip-02) | Register-type verifier never finishes on a reachable all-Any join | High | FIXED (fix review, Appendix E) | The fault is in `xquad`. The validator runs the xqvm verifier in `pallet-xqvm` and the compute mempool, so the fix arrives here as a dependency pin. |
| [QUIP-03](#quip-03) | Status change between the target and voter snapshots breaks the desired count | Low | FIXED (fix review, Appendix E) | Target is the election adapter in the runtime configuration. |
| [QUIP-04](#quip-04) | Keyless election winner poisons the historical validator count | Low | ACKNOWLEDGED (fix review, Appendix E) | Target is the election provider in the runtime configuration. |
| [QUIP-05](#quip-05) | Copied historical root rejects a saved proof after the session ends | Low | ACKNOWLEDGED (fix review, Appendix E) | Upstream polkadot-sdk behavior that this runtime configuration exposes. The runtime wires the historical session pallet in `runtime/src/configs/election.rs`. |
| [QUIP-06](#quip-06) | Nominator exit consumes its unpaid reward page | Low | ACKNOWLEDGED (fix review, Appendix E) | Upstream polkadot-sdk behavior that this runtime configuration exposes. The `HistoryDepth` and `BondingDuration` values are set in this repository. |
| [QUIP-07](#quip-07) | Validator exit blocks its nominators' era payout | Low | ACKNOWLEDGED (fix review, Appendix E) | Upstream polkadot-sdk behavior that this runtime configuration exposes. The `HistoryDepth` and `BondingDuration` values are set in this repository. |
| [QUIP-08](#quip-08) | Self-vesting freeze blocks the solver's payout | Low | ACKNOWLEDGED (fix review, Appendix E) | Target is `claim_reward` in the compute mempool pallet. |
| [QUIP-09](#quip-09) | Stake unbonded after the election snapshot escapes its deferred slash | Low | FIXED (fix review, Appendix E) | Upstream polkadot-sdk behavior that this runtime configuration exposes. Targets are the election adapter and the election scheduler in this repository. |
| [QUIP-10](#quip-10) | Fully slashed approved validator stalls the election | Low | FIXED (fix review, Appendix E) | Target is the election adapter in the runtime configuration. |
| [QUIP-11](#quip-11) | Released BABE key binds an equivocation to the wrong owner | Low | FIXED (BABE case); GRANDPA analogue acknowledged (fix review, Appendix E) | Upstream polkadot-sdk behavior that this runtime configuration exposes. Targets are the BABE runtime API and the offence report wiring in this repository. |
| [QUIP-12](#quip-12) | Commission raised after the voter snapshot takes the nominator share | Medium | FIXED (fix review, Appendix E) | Upstream polkadot-sdk behavior that this runtime configuration exposes. Target is the election scheduler in this repository. The fix arrives here as a fork pin. |
| [QUIP-13](#quip-13) | Miner-registry v1 to v2 migration strands deposits | Low | FIXED (fresh genesis) (fix review, Appendix E) | Target is the miner-registry pallet migration. |
| [QUIP-14](#quip-14) | Mempool v1 migration strands job reward reserves | Low | FIXED (fresh genesis) (fix review, Appendix E) | Target is the compute mempool pallet upgrade hook. |
| [QUIP-15](#quip-15) | open_order_ids decodes every order before applying its limit | Low | FIXED (reported decode issue) (fix review, Appendix E) | Target is the compute mempool runtime API in this repository. |
| [QUIP-16](#quip-16) | Dead-code DROP makes the verifier reject a valid program | Informational | FIXED (fix review, Appendix E) | The fault is in `xquad`. The fix arrives here as a dependency pin. |
| [QUIP-17](#quip-17) | Negative depth cycle makes verification cost far more than its weight | Medium | FIXED at source; weights to calibrate (fix review, Appendix E) | The fault is in `xquad`. The fix arrives here as a dependency pin. |
| [QUIP-18](#quip-18) | quantum-pow v0/v1 storage wipe strands miner deposits | Low | FIXED (fresh genesis) (fix review, Appendix E) | Target is the quantum-pow pallet migration. |
| [QUIP-19](#quip-19) | SCLR erases a recorded stack underflow | Low | FIXED (fix review, Appendix E) | The fault is in `xquad` 0.4.0, which `pallet-xqvm` used. The fix arrives here as a dependency pin. |
| [QUIP-20](#quip-20) | Active key unprovable after one set_keys | Low | ACKNOWLEDGED (fix review, Appendix E) | Upstream polkadot-sdk behavior that this runtime configuration exposes. Target is the BABE runtime API in this repository. |
| [QUIP-21](#quip-21) | Epoch-boundary equivocation proof is built for the wrong session | Low | FIXED (fix review, Appendix E) | Target is the BABE runtime API in this repository. |
| [QUIP-22](#quip-22) | Reported equivocator keeps BABE authorship | Low | FIXED (fix review, Appendix E) | Target is the BABE pallet configuration in both runtimes. |
| [QUIP-26](#quip-26) | Reaped winner with a share below the existential deposit reverts settlement | Informational | FIXED at current limits (fix review, Appendix E) | Target is `claim_reward` in the compute mempool pallet. |
| [QUIP-27](#quip-27) | Over-cap expiry bucket stalls settlement for every user | Medium | FIXED (fix review, Appendix E) | Target is expiry settlement in the compute mempool pallet. |
| [QUIP-28](#quip-28) | Open order has no per-solver cap and never prunes its solutions | Low | FIXED (fix review, Appendix E) | Target is solution submission in the compute mempool pallet. |
| [QUIP-29](#quip-29) | Solver registration takes no deposit | Informational | FIXED (fix review, Appendix E) | Target is solver registration in the compute mempool pallet. |
| [QUIP-30](#quip-30) | Closed orders and their submissions are never pruned | Low | FIXED (closed orders) (fix review, Appendix E) | Target is order settlement in the compute mempool pallet. |
| [QUIP-31](#quip-31) | Omitted BABE VRF segment lets an incumbent grind its future key | Medium | MITIGATED; probabilistic tail remains (QUI-2352) (fix review, Appendix E) | Upstream polkadot-sdk behavior that this runtime configuration exposes. Targets are the session and BABE pallet configuration in this repository. The mitigation is a fork pin and a runtime call filter. |

## Findings that do not apply

- QUIP-23: Token wiring skips explicit security pins when defaults match.
- QUIP-24: Peer is set before the receive security config.
- QUIP-25: renounceOwnership leaves an irrevocable endpoint delegate.

## Detailed findings

<a id="quip-01"></a>

### QUIP-01: Low-slot genesis timestamp makes emission and staking mint decades of rewards

| Field | Value |
|---|---|
| Severity | Medium |
| Status | FIXED (fix review, Appendix E) |
| Work package | WP3 |
| Scope questions | WP3-Q10a |
| Target | quip-validator at 28e2436, pallets/emission-controller/src/lib.rs, Pallet::accrue quip-validator at 28e2436, runtime/src/configs/staking_rewards.rs, FixedStakingPayout::era_payout |

**Description.** Two reward paths take their start time from the first block timestamp they see, and both accept an ancient one. The pinned presets, including quip-mainnet, enable emission with start_at: None. The storage comment on StartAt states the intent: "None means anchor at the first nonzero on-chain timestamp, never Unix epoch". The code only rejects a timestamp of exactly 0, so a block 1 authored at slot 1 with a timestamp of 6000 ms (6 seconds after the Unix epoch) becomes the anchor.

- Emission controller (pallets/emission-controller/src/lib.rs, Pallet::accrue). The controller anchors its start to that 6-second timestamp. When the next block reports real wall-clock time, accrue funds the full entitlement for the gap between 1970 and today in a single block. The genesis routes then split that funding between the Ising and QVRF destinations.
- Staking rewards (runtime/src/configs/staking_rewards.rs, FixedStakingPayout::era_payout). Staking on_finalize anchors ActiveEra.start to the same early timestamp. At era end, era_payout sizes the reward from the time elapsed since that anchor, so the first era pays for a span of decades. payout_stakers then mints it.

Both come from one root cause: no lower bound on the launch time.

**Severity rationale.** Medium. The impact is minting and payout beyond the schedule (Appendix A): in the tests, the emission path funded more than a full year of entitlement in one block, and the first staking era paid 559,066,461,821,410,451,547 base units, about 559 million QUIP (559,066,461 QUIP), against under 100,000 QUIP for a normal era. At the same rate the controller funds about 56 years of emission, about 1.68 billion QUIP, into the Ising and QVRF pots. The test builds block 1 by hand at slot 1 with a 6000 ms timestamp. An honest node takes the block timestamp from its own clock, and the control test in the same file shows that a launch at wall-clock time mints the normal amount. A real chain reaches the bad state only at block 1 of a new chain, and only if one genesis validator authors that block at a low slot (any low slot works, not only slot 1): either a stock node with its system clock set back, which needs no code change, or a validator doing it on purpose. Reading the source, other nodes import such a block, because the BABE client and the timestamp inherent reject only future slots and times; we have not run this on a multi-node network. Because genesis validators are Foundation-selected operators and the window is a single, visible launch block, we lowered it one step. The quip-mainnet preset uses the same emission settings (Appendix B, note 1), and the guard costs one line.

**Exploit scenario.** The chain starts from the pinned genesis with emission enabled and no explicit start. The first block author, through a clock set back or on purpose, seals block 1 at a low slot with a matching early timestamp (slot 1 and 6000 ms in the test). The test builds this block by hand through Executive::initialize_block, without a seal or the client import path. Block 2 carries real time, but accrue anchors to the previous 6-second timestamp. Block 3 funds every year since 1970 in one go. On the staking side, the test rotates through era 0 at real time and calls payout_stakers, which mints about 559 million QUIP. A control launch anchored at wall-clock time mints under 100,000 QUIP.

**Reproduction.** Two tests, one per path (part-a = emission, part-b = staking):

```sh
SKIP_WASM_BUILD=1 cargo test --manifest-path quip-validator/Cargo.toml --locked -p quip-protocol-runtime --lib vv_poc_low_slot_genesis_backfill_through_executive -- --nocapture
SKIP_WASM_BUILD=1 cargo test --manifest-path quip-validator/Cargo.toml --locked -p quip-protocol-runtime --lib vv_poc_low_slot_era_start_backfills_staking -- --nocapture
```

**Expected:** each fails on the untouched code at the pin, exiting 101 and printing VV-BUG-REPRODUCED. Each passes once the matching fix.patch is applied. Files: handover/QUIP-01/part-a/, handover/QUIP-01/part-b/.

**Recommendation.**

- Short term: refuse any start anchor earlier than a configured earliest launch time. In accrue, return without anchoring while the start is unset and the observed time is below the bound (1700000000 s in the patch). With this guard the emission pallet suite passes 16/16. In staking, add a MinimumEraStart bound so that on_finalize sets ActiveEra.start only at or above it ( 1700000000000 ms in the patch). Note that the staking half of the patch touches the polkadot-sdk fork's pallet-staking.
- Long term: set an explicit emission start in each launch preset instead of anchoring to the first observed block.

<a id="quip-02"></a>

### QUIP-02: Register-type verifier never finishes on a reachable all-Any join

| Field | Value |
|---|---|
| Severity | High |
| Status | FIXED (fix review, Appendix E) |
| Work package | WP1 |
| Scope questions | WP1-Q21 |
| Target | xquad at 1e40da3, xqvm/src/dataflow/register.rs, RegTypeAnalysis::transfer /check_register_types_with_cfg |
| xqvm version | 0.4.0 and 0.5.0 (the file is identical in both); only the 0.4.0 path in pallet-xqvm is reachable by a signed user today |

**Description.** The register-type verifier in xqvm/src/dataflow/register.rs (RegTypeAnalysis::transfer and check_register_types_with_cfg) uses "incoming state equals the lattice top" as its test for an unreachable block, returning top and skipping the block's writes. The problem is that a genuinely reachable join can also carry all 256 registers at Any, which is byte-for-byte the same value as the lattice top. On a crafted cyclic program where every register is written, the solver cannot tell the reachable all-Any join from a dead block, so the work-list never settles on a fixed point and verification does not return. In testing, a 518-byte program (533 bytes with its container) with four CFG blocks and no static loop depth did not finish within the test's 2 s limit for the 256-register case, while the 255-register control exited immediately. The same inputs fit within the frozen runtime's program and block bounds, and transaction-pool validation does not run the verifier, so the transaction is accepted into the pool. The 0.5.0 copy runs only in the compute mempool at the Root-only register_job_spec, on programs that must first be stored through the 0.4.0 store_program, which hangs first. This is a non-termination (denial-of-service) and compute-beyond-weight defect, not a proof that an unsafe executable program is accepted.

**Severity rationale.** High. A signed store_program transaction from any funded account passes transaction-pool validation, which does not run the verifier, and is charged roughly 11,677,410,095 ps, about 0.7785% of the 1.5 trillion ps normal block limit. Once a block author selects it, its BlockBuilder_apply_extrinsic call did not return for over 30 s in a locally rebuilt frozen runtime (an earlier signed Wasm run at the same pin), while the 255-register control returned a verifier error in 1 ms; the handover test calls the verifier directly with a 2 s limit. This meets the High bullet "temporary halt" for the author that picks it. Reading the node code, the block author checks its deadline only between extrinsics and the transaction stays in every pool, so this may stop block production network wide (Critical); this is not yet shown on a multi-node network, which is the one open item for this finding.

**Exploit scenario.** An attacker encodes a 518-byte program whose CFG forms a cycle that writes all 256 registers, then submits it as a signed store_program transaction. The frozen runtime validates the transaction in the pool without dispatch and without running the verifier, and the bounded shape checks pass because the program fits the program-length and block-count limits. When a block author selects the transaction, BlockBuilder_apply_extrinsic invokes the register-type verifier, whose work-list never converges, and the call does not return for over 30 s. The 255-register control, by contrast, returns a verifier error in 1 ms. Nothing before dispatch can tell the two apart, because the pool never runs the verifier. The handover test calls the verifier directly rather than through a signed transaction and reproduces the hang: the untouched source does not finish within 2 s and prints the VV-BUG-REPRODUCED marker, and the patched source returns a VerifierStackFault in 1 ms.

**Reproduction.**

```sh
cargo test --manifest-path xquad/Cargo.toml -p xqvm --no-default-features --locked --test vv_poc_regtype_oscillation_guarded -- --nocapture --test-threads=1
```

**Expected:** fails on the untouched code at the pin, exiting non-zero and printing VV-BUG-REPRODUCED. Passes once fix.patch is applied. Files: handover/QUIP-02/.

**Recommendation.**

- Short term: The patch stops using "input equals top" as the reachability test. In xqvm/src/dataflow/register.rs, check_register_types_with_cfg now computes a CFG reachability set by walking successors from the entry block, stores it on RegTypeAnalysis, and has RegTypeAnalysis::transfer (plus the post-solve scan) skip a block only when it is genuinely unreachable rather than when its state happens to equal top. With this change the reachable all-Any join is no longer mistaken for dead code, the solver converges, and the same signed call returns a VerifierStackFault in 1 ms.

<a id="quip-03"></a>

### QUIP-03: Status change between the target and voter snapshots breaks the desired count

| Field | Value |
|---|---|
| Severity | Low |
| Status | FIXED (fix review, Appendix E) |
| Work package | WP3 |
| Scope questions | - |
| Target | quip-validator at 28e2436, runtime/src/configs/validator_onboarding.rs, AdmissionData::electing_voters |

**Description.** The validator election in runtime/src/configs/validator_onboarding.rs takes its target set and its voter set in two separate steps, and AdmissionData::electing_voters recomputes the live candidate set rather than reusing the targets already snapshotted for the round. When the first poll runs, the election stores two targets and records a desired-target count of 2. If one of those validators chills in the gap before the next poll, it is removed from AdmissionData::candidates, so the later voter snapshot stores only one voter. The validator can then call validate again to become a live candidate once more, leaving two live candidates against a voter snapshot that lists only one. A solution that elects one winner is rejected by the unsigned pre_dispatch check with the pinned Custom(4) code, which is the WrongWinnerCount error, and the on-chain fallback returns only one support. The result is an election round whose target count, voter snapshot, and accepted winner count no longer agree. With more approved validators than the minimum count, the fallback still meets the minimum, so staking accepts it and the era advances without the toggling validator. At the minimum count staking reports StakingElectionFailed, and a fresh, consistent round starts at the next session, so era rotation is delayed by one session. Blocks and finality are not affected.

**Severity rationale.** Low. An approved validator that chills and calls validate again between the target and voter snapshots makes the round's desired count disagree with its voters, so mined solutions are rejected and the on-chain fallback elects one fewer validator. This needs two status changes timed around the two snapshot polls; a plain chill only drops the validator itself. With the mainnet set above the minimum count the era still advances without that validator; at the minimum count the round fails and a fresh round starts next session. Blocks and finality are not affected. The test lowers the minimum validator count to 2 with a direct storage write (the presets use 3).

**Exploit scenario.** The proof-of-concept test sets MinimumValidatorCount to 2 with a direct storage write and calls MultiBlockElection::start, on_poll and elect directly, instead of through ElectionScheduler and staking era planning; chill and validate are real signed calls. It starts an election, polls once, and confirms the round stored two targets, a desired-target count of 2, and the victim validator in the target snapshot. Before the next poll it has the victim call chill, which removes it from AdmissionData::candidates, so the voter snapshot taken at the second poll holds only one voter. The victim then calls validate again, restoring two live candidates. When a mined solution electing the single snapshotted voter is offered, the unsigned pre_dispatch check rejects it with the Custom(4) WrongWinnerCount code, and the on-chain fallback produces only one support against the desired count of 2. A control that chills before both snapshots instead lowers the desired count to 1 and is accepted, which isolates the mismatch to a status change landing between the target and voter snapshots.

**Reproduction.**

```sh
SKIP_WASM_BUILD=1 cargo test --manifest-path quip-validator/Cargo.toml --locked -p quip-protocol-runtime --lib vv_poc_status_change_between_snapshots_breaks_desired_count -- --nocapture
```

**Expected:** fails on the untouched code at the pin, exiting non-zero and printing VV-BUG-REPRODUCED. Passes once fix.patch is applied. Files: handover/QUIP-03/.

**Recommendation.**

- Short term: Align the voter set with the targets already frozen for the round. The patch changes AdmissionData::electing_voters in runtime/src/configs/validator_onboarding.rs to read the stored PagedTargetSnapshot for the current round and build self-voters from it, falling back to AdmissionData::candidates only when no snapshot exists. This keeps the target count, the voter snapshot, and the accepted winner count consistent across a signed status change, and all 27 nearby onboarding tests passed with it applied.

<a id="quip-04"></a>

### QUIP-04: Keyless election winner poisons the historical validator count

| Field | Value |
|---|---|
| Severity | Low |
| Status | ACKNOWLEDGED (fix review, Appendix E) |
| Work package | WP3 |
| Scope questions | - |
| Target | quip-validator at 28e2436, runtime/src/configs/election.rs, AdmissionMultiBlockElection::elect |

**Description.** The election provider can export a winner that has purged its session keys. In runtime/src/configs/election.rs, AdmissionMultiBlockElection::elect checks only that each winner is still in the approved set, not that it still has queued keys in NextKeys. The historical pallet then stores a validator count that includes this keyless winner, while session rotation later filters out validators whose NextKeys are missing. The stored count and the activated set disagree. Equivocation reports filed during that session use the live set and still succeed, but reports filed after the session ends are checked against the stored count and fail. Because the stored entry is copied forward until the next era is planned, the gap lasts for the rest of that era. The proof-of-concept test exported a winner after it purged its keys, and a guard fix removed the keyless winner.

**Severity rationale.** Low. A validator that purges its keys after the snapshot is still exported as a winner, so the historical entry counts one more validator than the session that actually runs. Equivocation reports filed during the same session use the live set and still succeed; reports filed after the session ends fail the count check for the rest of that era. The proof-of-concept shows the export; the late-report rejection follows from the session pallet source and was not run.

**Exploit scenario.** The proof-of-concept test runs the election to select a winner, then calls Session::purge_keys for that winner so it stays approved but drops out of NextKeys. AdmissionMultiBlockElection::elect still exports it, so NoteHistoricalRoot records a validator count that includes a validator with no active keys. At rotation the keyless validator is filtered out, leaving the stored count larger than the active set, and a report filed after that session ends is checked against the stored count and rejected. The test calls AdmissionMultiBlockElection::elect directly after one poll, so it shows the export only; purge_keys is a real signed call.

**Reproduction.**

```sh
SKIP_WASM_BUILD=1 cargo test --manifest-path quip-validator/Cargo.toml --locked -p quip-protocol-runtime --lib vv_poc_keyless_winner_survives_election_export -- --nocapture
```

**Expected:** fails on the untouched code at the pin, exiting non-zero and printing VV-BUG-REPRODUCED. Passes once fix.patch is applied. Files: handover/QUIP-04/.

**Recommendation.**

- Short term: The patch extends the winner check in AdmissionMultiBlockElection::elect to reject any winner that is not in the approved set or is missing from pallet_session::NextKeys, invalidating the stale round so a keyless winner never reaches the historical count. It also raises the registered election weight to cover the per-winner key lookups.

<a id="quip-05"></a>

### QUIP-05: Copied historical root rejects a saved proof after the session ends

| Field | Value |
|---|---|
| Severity | Low |
| Status | ACKNOWLEDGED (fix review, Appendix E) |
| Work package | WP3 |
| Scope questions | - |
| Target | polkadot-sdk at d511a17, substrate/frame/session/src/historical/mod.rs, NoteHistoricalRoot::do_new_session / Historical::prove (unchanged upstream) quip-validator at 28e2436, runtime/src/configs/election.rs (wiring only) |
| Origin | Upstream polkadot-sdk behavior exposed by Quip's configuration |

**Description.** When a session begins without a planned key change, the historical pallet copies the previous session's root forward instead of recording the keys that are actually active. The copy is in unchanged upstream pallet-session (historical/mod.rs, NoteHistoricalRoot::do_new_session); runtime/src/configs/election.rs only wires it in the standard way. After exactly one signed Session::set_keys, a newly activated key becomes a BABE and GRANDPA authority in that session, but the copied root still describes the earlier keys and does not contain the new key. A BABE or GRANDPA equivocation proof for the new key validates while the session is live, but once that session ends the same proof is checked against the copied root and rejected with InvalidKeyOwnershipProof. The root is carried forward for every later session until staking plans the next era, so the gap lasts up to the rest of the era. Reports filed during the session, which is what the stock client does when it detects an equivocation, still succeed.

A second test (part-b) covers the rotated-key case. A validator equivocates, then rotates its keys with Session::set_keys. A proof for the old key then fails check_proof with InvalidKeyOwnershipProof for session 8, for two reasons: the current-session trie is rebuilt from NextKeys, where the rotated-away key is absent (the same gap as QUIP-20), and after the next session the stored root for that session was copied from a predecessor that never held the key. Equivocations reported before the rotation, or for sessions whose root was built at era planning, still slash.

**Severity rationale.** Low. After a validator rotates keys mid-era, the historical root for the sessions where the new key is active is copied from a predecessor that never had that key, and after a rotation the old key has no provable owner in the current-session trie. In-session reports through the stock client still work, but a BABE or GRANDPA report that lands after the session ends is rejected, for up to the rest of the era. Both tests save proofs and check them again later, which a real reporter does only when its report lands late. The impact is a narrow slashing-evasion window in unchanged upstream pallet-session code, a concrete but small defense-in-depth gap.

**Exploit scenario.** The proof-of-concept test activates a new consensus key with one signed Session::set_keys, then advances to the first session where that key is a BABE authority and whose historical root was copied from the predecessor. It builds BABE and GRANDPA equivocation evidence by hand, signed with the new key (a real equivocating validator can produce the same), and Historical::prove returns proofs that check_proof accepts while the session is current. The test saves these proofs and checks them again after one session rotation; both then fail check_proof with InvalidKeyOwnershipProof on both direct report paths, so the offence is never recorded. In part-b, the test signs hand-built equivocation headers with //Charlie, generates the ownership proof before a second set_keys and reuses it afterwards; check_proof returns InvalidKeyOwnershipProof for session 8 and no offence is queued. The stock BABE client builds the proof at report time and never saves one, so this path matters only for late reports and for reports made while the old key is still active after the rotation.

**Reproduction.** Two tests (part-a = copied root, part-b = rotated key):

```sh
SKIP_WASM_BUILD=1 cargo test --manifest-path quip-validator/Cargo.toml --locked -p quip-protocol-runtime --lib vv_poc_copied_root_rejects_saved_equivocation_proof -- --nocapture
SKIP_WASM_BUILD=1 cargo test --manifest-path quip-validator/Cargo.toml --locked -p quip-protocol-runtime --lib vv_poc_rotated_key_equivocation_proof -- --nocapture
```

**Expected:** each fails on the untouched code at the pin, exiting non-zero and printing VV-BUG-REPRODUCED. Each passes with its fix.patch. Files: handover/QUIP-05/part-a/, handover/QUIP-05/part-b/.

**Recommendation.**

- Short term: The patch makes NoteHistoricalRoot recompute and store the historical root from the keys actually becoming active (the queued keys) at session start whenever the queued set changed, rather than copying the predecessor root. A proof for the active key then still validates after the session ends.
- Short term (part-b): the patch records the keys actually active in the current session in a new CurrentSessionKeys storage value in the historical pallet and rebuilds the proving trie from those keys rather than from NextKeys, so a saved proof still validates after a rotation. Before production, add the storage migration and weight review that this patch leaves open.
- Note: both suggested patches change the polkadot-sdk fork (substrate/frame/session/src/historical/mod.rs). A fix in Quip's runtime config may be preferable if you want to keep the fork close to upstream.

<a id="quip-06"></a>

### QUIP-06: Nominator exit consumes its unpaid reward page

| Field | Value |
|---|---|
| Severity | Low |
| Status | ACKNOWLEDGED (fix review, Appendix E) |
| Work package | WP3 |
| Scope questions | - |
| Target | quip-validator at 28e2436, runtime/src/configs/validator_onboarding.rs, HistoryDepth /BondingDuration (values) polkadot-sdk at d511a17, substrate/frame/staking/src/pallet/impls.rs, make_payout (unchanged upstream) |
| Origin | Upstream polkadot-sdk behavior exposed by Quip's configuration |

**Description.** Staking keeps per-era reward data for HistoryDepth (84 eras, set in runtime/src/configs/validator_onboarding.rs), which outlasts the bonding duration (28 eras). These are Polkadot's own values, and the payout code is unchanged upstream pallet-staking. A nominator who earned a share in a past era can therefore exit completely before that era's reward page is ever claimed. Once the nominator chills, unbonds, and calls withdraw_unbonded after the bonding delay, the staking logic reaps the stash and removes its Payee record. When the retained reward page is finally paid out, the payout path looks up the now-missing Payee, finds nothing, and consumes the page while paying the former nominator zero. Rewards are minted only at payout time, so nothing is stranded in storage; the share is simply never minted. The loss needs the era to stay unclaimed for the whole 28-era unbonding period before the nominator withdraws, and payout_stakers is permissionless, so any account can claim it first.

**Severity rationale.** Low. The behavior is unchanged upstream pallet-staking code with Polkadot's own retention values ( HistoryDepth 84, BondingDuration 28), and it only costs a nominator who leaves an era unclaimed for the whole 28-era unbonding period and then withdraws. Anyone can call payout_stakers during that period, so the loss is avoidable, and no funds are stranded because unpaid rewards are simply never minted.

**Exploit scenario.** The proof-of-concept test bonds a nominator with 1,000 UNIT, nominates a live validator, and advances until the nominator sits in the live era exposure for era 1. It gives the validator era points with a direct Staking::reward_by_ids call (authorship does this on a real chain) so the era carries a positive reward budget, then advances past the era. The nominator chills, unbonds its entire stake, and after advancing to era 31 calls withdraw_unbonded, which reaps the stash and clears its Payee. The era 1 reward record is still present, but calling payout_stakers for that page leaves the former nominator's balance unchanged: the page is marked claimed while paying zero. This shows that an exit consumes the share when nobody claims the era during the 28-era unbonding period.

**Reproduction.**

```sh
SKIP_WASM_BUILD=1 cargo test --manifest-path quip-validator/Cargo.toml --locked -p quip-protocol-runtime --lib vv_poc_nominator_exit_consumes_unpaid_share -- --nocapture
```

**Expected:** fails on the untouched code at the pin, exiting non-zero and printing VV-BUG-REPRODUCED. Passes once fix.patch is applied. Files: handover/QUIP-06/.

**Recommendation.**

- Short term: Do not consume a retained reward page unpaid when the destination lookup fails. The patch changes the staking payout path so that when the Payee record is gone after the stash was reaped, make_payout falls back to paying the stash account directly rather than silently dropping the owed share. This preserves the earned reward for a nominator who exited before claiming, keeping the retained page meaningful for the full HistoryDepth.
- Note: the suggested patch changes the polkadot-sdk fork (substrate/frame/staking/src/pallet/impls.rs). A fix in Quip's runtime config may be preferable if you want to keep the fork close to upstream.

<a id="quip-07"></a>

### QUIP-07: Validator exit blocks its nominators' era payout

| Field | Value |
|---|---|
| Severity | Low |
| Status | ACKNOWLEDGED (fix review, Appendix E) |
| Work package | WP3 |
| Scope questions | - |
| Target | quip-validator at 28e2436, runtime/src/configs/validator_onboarding.rs, HistoryDepth /BondingDuration (values) polkadot-sdk at d511a17, substrate/frame/staking/src/pallet/impls.rs, do_payout_stakers /kill_stash (unchanged upstream) |
| Origin | Upstream polkadot-sdk behavior exposed by Quip's configuration |

**Description.** Staking keeps per-era reward data for HistoryDepth (84 eras, set in runtime/src/configs/validator_onboarding.rs), longer than the bonding duration (28 eras), but the exit path in unchanged upstream pallet-staking does not check for unpaid eras. When a validator chills, unbonds, and calls withdraw_unbonded after the bonding delay, the staking logic reaps the validator stash and deletes its ledger even though earlier eras still hold unpaid reward pages that belong to that validator. Once the ledger is gone, the nominators who backed that validator can no longer claim those retained pages: their payout_stakers call fails with NotStash. The exit needs a public unbond followed by 28 eras of waiting, and any account can claim the pending eras during that time, so the loss only hits eras left unclaimed for that whole period. If the same stash bonds again within HistoryDepth, payout should work again, because claim state and exposure are keyed by era and validator (read from source, not tested). The damage falls on the nominators, not the exiting validator.

**Severity rationale.** Low. It is unchanged upstream pallet-staking behavior with Polkadot's parameters: once an exited validator's ledger is removed, payout_stakers for its older eras fails with NotStash. The validator must unbond publicly and wait 28 eras, and any account can claim the pending eras during that time, so the loss only hits nominators whose rewards were left unclaimed for the whole period.

**Exploit scenario.** The proof-of-concept test bonds a nominator with 1,000 UNIT behind a live validator and advances until the nominator is in the live era exposure for era 1. It gives era points with a direct Staking::reward_by_ids call so era 1 carries a positive budget, then advances past the era. The validator then chills, unbonds its full stake, and after advancing to era 31 calls withdraw_unbonded, which succeeds and reaps the validator stash. With the era 1 reward page still present in storage, the nominator's payout_stakers call for that page now fails because the validator ledger is gone. The test confirms the validator exit completed while the nominator payout remained open, showing that any era nobody claimed during the unbonding period becomes unclaimable for the validator's backers.

**Reproduction.**

```sh
SKIP_WASM_BUILD=1 cargo test --manifest-path quip-validator/Cargo.toml --locked -p quip-protocol-runtime --lib vv_poc_validator_exit_blocks_nominator_payout -- --nocapture
```

**Expected:** fails on the untouched code at the pin, exiting non-zero and printing VV-BUG-REPRODUCED. Passes once fix.patch is applied. Files: handover/QUIP-07/.

**Recommendation.**

- Short term: Require retained reward pages to be settled before the stash is reaped. The patch guards the staking withdraw_unbonded kill path so that, before kill_stash, it scans the eras still held within HistoryDepth and returns a new UnclaimedRewards error if any claimable page for that validator remains. The patch also raises the call's declared weight to account for the extra reads across HistoryDepth, so an exiting validator must first let its nominators' retained pages be paid out.
- Note: the suggested patch changes the polkadot-sdk fork (substrate/frame/staking/src/pallet/impls.rs, substrate/frame/staking/src/pallet/mod.rs). A fix in Quip's runtime config may be preferable if you want to keep the fork close to upstream.

<a id="quip-08"></a>

### QUIP-08: Self-vesting freeze blocks the solver's payout

| Field | Value |
|---|---|
| Severity | Low |
| Status | ACKNOWLEDGED (fix review, Appendix E) |
| Work package | WP1 |
| Scope questions | - |
| Target | quip-validator at 28e2436, pallets/quantum-compute-mempool/src/lib.rs, Pallet::claim_reward |

**Description.** QUIP-08 is a settlement-escrow release failure in the quantum compute mempool. When a job is proposed, its reward is reserved on the proposer's account; at settlement, Pallet::claim_reward in pallets/quantum-compute-mempool/src/lib.rs unreserves that escrow and then transfers it to the winning solver. The problem is that a signed proposer can create a vesting freeze over their own balance without moving any funds, by self-targeting a vested transfer. Once that freeze is in place, claim_reward unreserves the escrow back into the proposer's free balance, but the follow-on transfer to the solver fails because the balance is Frozen. The failed transfer rolls the whole settlement back, so the escrow stays reserved and the solver is not paid while the lock holds. The proposer picks the vesting schedule: a near start only delays payment, while a far one makes it permanent, since force_remove_vesting_schedule is Root-only. The proposer cannot recover the escrow either, because reclaim_order is closed once a solution exists, so the attack costs the proposer the full reward it denies. Both the vesting and the claim were ordinary signed runtime extrinsics in the reproduction, so no privileged access is needed.

**Severity rationale.** Low. A proposer can create a vesting lock on its own account without moving funds and make claim_reward revert, but it cannot recover the escrow afterwards because reclaim_order is closed once a solution exists, so the attack costs the proposer the full reward it denies. The solver loses its expected payment for off-chain work; no funds move to the attacker.

**Exploit scenario.** In the proof-of-concept test a job spec is registered through Root (on a real chain genesis already inserts the default Ising spec), a solver registers and the proposer proposes a job, reserving the reward on the proposer's account. The solver submits a valid solution, so settlement is ready to pay out. Before settlement, the proposer sends a signed vested transfer that targets the proposer's own account, which creates a vesting freeze over their balance without moving any funds. When Pallet::claim_reward runs, it unreserves the escrow into the proposer's free balance and then tries to transfer it to the solver, but the transfer fails Frozen. The settlement rolls back, the escrow remains reserved, and the solver stays unpaid; the unchanged proof reproduced this and then passed once the production guard was applied.

**Reproduction.**

```sh
SKIP_WASM_BUILD=1 cargo test --manifest-path quip-validator/Cargo.toml --locked -p quip-protocol-runtime --test vv_poc_vest_freeze -- --nocapture
```

**Expected:** fails on the untouched code at the pin, exiting non-zero and printing VV-BUG-REPRODUCED. Passes once fix.patch is applied. Files: handover/QUIP-08/.

**Recommendation.**

- Short term: Reject a vested transfer whose source and target are the same account. The patch adds a guard in the vesting pallet's do_vested_transfer that returns InvalidScheduleParams when source == target, on the principle that a vested transfer must move funds before a lock is created. This removes the only step that let a proposer freeze their own balance without moving funds, so the later claim_reward transfer to the solver can no longer be blocked by a self-inflicted freeze. A more local fix in Quip's pallet is to pay the winner straight from the reserve (repatriate_reserved or a hold transfer), which a freeze does not block, instead of unreserving and then transferring.
- Note: the suggested patch changes the polkadot-sdk fork (substrate/frame/vesting/src/lib.rs). A fix in Quip's runtime config may be preferable if you want to keep the fork close to upstream.

<a id="quip-09"></a>

### QUIP-09: Stake unbonded after the election snapshot escapes its deferred slash

| Field | Value |
|---|---|
| Severity | Low |
| Status | FIXED (fix review, Appendix E) |
| Work package | WP3 |
| Scope questions | WP3-Q13b |
| Target | quip-validator at 28e2436, runtime/src/configs/validator_onboarding.rs, AdmissionData::electing_voters / election::PlanningSession quip-validator at 28e2436, runtime/src/configs/election.rs, ElectionScheduler::maybe_start |
| Origin | Upstream polkadot-sdk behavior exposed by Quip's configuration |

**Description.** Unbonded stake can leave before the deferred slash that should burn it. ElectionScheduler::maybe_start ( runtime/src/configs/election.rs) starts the next-era snapshot at session offset 3. AdmissionData::electing_voters ( runtime/src/configs/validator_onboarding.rs) freezes each validator's and nominator's stake into that era's exposure at that moment. However, upstream pallet-staking, unchanged in the fork, ties an unlock chunk to CurrentEra, while a deferred slash against the frozen exposure applies only when ActiveEra reaches the scheduled era. In the planning window CurrentEra runs one era ahead of ActiveEra. This is a known upstream gap in classic pallet-staking, fixed only in pallet-staking-async by polkadot-sdk #9079 ("Ensure withdrawals don't bypass slashing").

Two variants were proven:

- Validator, planning window (part-a). The validator raises its bond to 3,000 QUIP, then unbonds 1,000 QUIP after the snapshot. The snapshot keeps 3,000 QUIP. The 1,000 QUIP becomes withdrawable before the deferred slash lands, so the slash burns only 2,000 QUIP.
- Nominator, after the snapshot (part-b). The nominator is snapshotted at 3,000 UNIT, then chills and unbonds it all. It withdraws and transfers the full amount before the queued slash applies. This reproduces with a bonding duration of both 28 and 29, so lengthening the bonding window by one era does not fix it.

**Severity rationale.** Low. Stake unbonded between the next-era snapshot and the start of that era can be withdrawn before the deferred slash for that era applies, so part of the exposure escapes an equivocation slash. Only stake unbonded inside that window escapes, only for offences in that one era, and the unbond must come before the offence, so it needs a real equivocation by an admitted validator and an unbond planned before it. This matches a known upstream pallet-staking gap that Parity fixed only in pallet-staking-async (polkadot-sdk #9079). Both tests fail on the untouched code and pass with the fix below, and a control in which the nominator leaves before the snapshot is correctly excluded from the exposure.

**Exploit scenario.** A validator plans to equivocate, or a nominator acts with that foreknowledge: the unbond must come before the offence. After the next-era snapshot is taken, it unbonds. A BABE equivocation report is accepted and queues a deferred slash for era 30. The unlock chunk matures first. withdraw_unbonded releases the stake, it is transferred away, and the slash later burns less than the recorded exposure. The tests rotate sessions with helpers (setting BABE slot and timestamp storage directly in part-b) and build the equivocation from test keys; the timing and constants (BondingDuration 28, SlashDeferDuration 27) are the real ones.

**Reproduction.**

```sh
SKIP_WASM_BUILD=1 cargo test --manifest-path quip-validator/Cargo.toml --locked -p quip-protocol-runtime --lib vv_poc_post_snapshot_unbond_outlives_deferred_slash -- --nocapture
SKIP_WASM_BUILD=1 cargo test --manifest-path quip-validator/Cargo.toml --locked -p quip-protocol-runtime --lib vv_poc_era_offset_after_snapshot -- --nocapture
```

**Expected:** each fails on the untouched code at the pin, exiting 101 and printing VV-BUG-REPRODUCED. Each passes with its fix.patch. Files: handover/QUIP-09/part-a/, handover/QUIP-09/part-b/.

**Recommendation.**

- Short term: hold every unlock chunk until the era that could still slash its snapshotted exposure has been processed (part-b/fix.patch). It changes consolidate_unlocked in the staking fork to compute a safe era from ActiveEra, using SlashDeferDuration + 2 - BondingDuration. This covers both variants and keeps BondingDuration at 28, but in practice it lengthens every withdrawal by about one to two eras. The part-a patch, which raises BondingDuration from 28 to 29, closes only the first variant. It is included for reference only, because it changes an approved staking parameter.
- Long term: derive unbonding eligibility and slash application from the same era counter.

<a id="quip-10"></a>

### QUIP-10: Fully slashed approved validator stalls the election

| Field | Value |
|---|---|
| Severity | Low |
| Status | FIXED (fix review, Appendix E) |
| Work package | WP3 |
| Scope questions | WP3-Q15 |
| Target | quip-validator at 28e2436, runtime/src/configs/validator_onboarding.rs, AdmissionData::candidates / AdmissionData::desired_targets / AdmissionData::electing_voters |

**Description.** In runtime/src/configs/validator_onboarding.rs, AdmissionData::desired_targets and AdmissionData::candidates still count an approved validator as a target even after its entire stake has been slashed to zero, while AdmissionData::electing_voters builds each self-voter with that validator's live weight. When a full slash drops the weight to zero, the self-vote is filtered out, so the validator remains a desired target but contributes no voter. With the approved set still listing it, the desired-target count stays at 3, yet the multi-block election can only form two supports because the zero-weight target has no backing vote. When the validator set is at its minimum count, the election then fails and CurrentEra does not advance. Blocks and finality continue with the current validators; only era rotation stops, until the council removes the validator or lowers the minimum, or the validator re-bonds. Above the minimum count, the on-chain fallback elects one fewer validator and the era advances. A full slash needs offenders making up a third of the set in one slot: on mainnet (5 validators) one offence slashes about 36%. The validator stays approved, still holds session keys, and still counts toward the target, but can no longer be elected.

**Severity rationale.** Low. A fully slashed but still approved validator is counted as a target without a self vote, so mined solutions are rejected and the on-chain fallback elects one fewer validator. On the mainnet set this still meets the minimum count and the era advances; only a set at its minimum, such as Aglais with 3 validators and a minimum of 3, stops rotating eras until the council removes the validator or lowers the minimum, or the validator re-bonds. Block production and finality continue with the current set. The test raises the minimum validator count of the three-validator preset from 1 to 3, so losing any validator fails the election; the equivocation report and deferred slash go through the real APIs.

**Exploit scenario.** The proof-of-concept test starts the three-validator preset with its minimum validator count raised from 1 to 3 in the genesis config, and advances to era 1. It builds a genuine BABE equivocation proof, generates the key-ownership proof through the runtime API, and submits the report, which is accepted and queues a full slash for the offending validator at era 29. The test advances until the deferred slash applies and the validator's weight reaches zero, confirming the account is still approved, still holds session keys, and is still a staking validator. At that point AdmissionData::desired_targets returns 3 while the self-vote for the slashed validator is missing from AdmissionData::electing_voters, so the election yields only two supports, CurrentEra stays fixed, and a StakingElectionFailed event is emitted. On the untouched pinned runtime this reproduced the stalled election with the VV-BUG-REPRODUCED marker.

**Reproduction.**

```sh
SKIP_WASM_BUILD=1 cargo test --manifest-path quip-validator/Cargo.toml --locked -p quip-protocol-runtime --lib vv_poc_real_babe_slash_stalls_admission_election -- --nocapture
```

**Expected:** fails on the untouched code at the pin, exiting non-zero and printing VV-BUG-REPRODUCED. Passes once fix.patch is applied. Files: handover/QUIP-10/.

**Recommendation.**

- Short term: Remove a fully slashed validator from the election targets (AdmissionData::candidates and AdmissionData::desired_targets) until it re-bonds, so every counted target has a backing vote. The attached patch takes a narrower route to prove the cause: it floors each self-voter's stake at 1 with Staking::weight_of(who).max(1) in AdmissionData::electing_voters. With it the stalled-election test passes and all 24 nearby onboarding tests and the existing BABE report test still pass, but it can put a fully slashed validator back into the active set, so we do not recommend shipping it as is.

<a id="quip-11"></a>

### QUIP-11: Released BABE key binds an equivocation to the wrong owner

| Field | Value |
|---|---|
| Severity | Low |
| Status | FIXED (BABE case); GRANDPA analogue acknowledged (fix review, Appendix E) |
| Work package | WP3 |
| Scope questions | WP3-Q13e |
| Target | quip-validator at 28e2436, runtime/src/apis.rs, BabeApi::generate_key_ownership_proof quip-validator at 28e2436, runtime/src/configs/slashing.rs, GuardedReports::report_offence |
| Origin | Upstream polkadot-sdk behavior exposed by Quip's configuration |

**Description.** A released BABE key can be bound to the wrong owner. BABE equivocation reports find the offender by checking a key-ownership proof against a session trie that the historical pallet rebuilds from NextKeys. The rebuild is unchanged upstream pallet-session code; Quip's wiring (runtime/src/apis.rs, BabeApi::generate_key_ownership_proof; runtime/src/configs/mod.rs) matches upstream Westend. When a validator rotates away from a BABE key that is still an active authority, a second validator can register that released key as its own queued key. set_keys still requires a proof of possession signed by that key's secret over the second validator's account, so this needs two colluding validators (or two run by one operator). Two problems follow:

- Wrong owner slashed (part-a). Historical::check_proof returns the second validator as owner. A genuine equivocation signed with the released key slashes the second validator, and the real signer goes free.
- One offence, two slashes (part-b). The offences pallet derives the report id from the offence kind, slot and offender account (runtime/src/configs/slashing.rs, GuardedReports::report_offence). Reporting the same signed header pair once against each claimed owner gives two different ids. Both reports pass and both queue a slash, against the two colluding accounts.

**Severity rationale.** Low. A validator that rotates away from a still-active BABE key can hand that key to a second validator, which re-registers it with a proof of possession signed by the same secret key. Reports in that session then bind to the second validator, so two cooperating validators can move a slash onto the one with less at stake, and its nominators bear the loss. The impact would be Medium, but because this needs two Foundation-admitted validators to share a secret key, we lowered it one step. The nearby slashing tests (14 and 15) pass with the fix.

**Exploit scenario.** Validator A equivocates, then rotates to fresh keys. Validator B, cooperating with A, registers A's released BABE key as its own next key while that key is still a BABE authority, using a proof of possession signed with A's BABE secret key (the test builds it with Alice's key over Bob's account). A report signed with the released key now binds to B, so B is slashed and A is not. Reporting the same headers against A as well queues a second slash from the same evidence. The evidence is hand-built, and in part-b the test reports it twice by direct unsigned report calls, once with a proof saved before the rotation; the stock client does not save proofs.

**Reproduction.**

```sh
SKIP_WASM_BUILD=1 cargo test --manifest-path quip-validator/Cargo.toml --locked -p quip-protocol-runtime --lib vv_poc_equivocation_offender_misbind -- --nocapture
SKIP_WASM_BUILD=1 cargo test --manifest-path quip-validator/Cargo.toml --locked -p quip-protocol-runtime --lib vv_poc_same_slot_two_offender_slashes -- --nocapture
```

**Expected:** each fails on the untouched code at the pin, exiting 101 and printing VV-BUG-REPRODUCED. Each passes with its fix.patch. Files: handover/QUIP-11/part-a/, handover/QUIP-11/part-b/.

**Recommendation.**

- Short term: replace crate::Historical in the BABE report wiring with an ActiveBabeKeyOwner proof system. For a current-session report, it finds the key's index in Babe::authorities() and requires Session::validators() at that index to match the owner that Historical::check_proof returns. Any report where the two disagree is rejected. Both parts use this fix.
- Long term: stop a validator from queueing a key that is still an active authority for another validator.

<a id="quip-12"></a>

### QUIP-12: Commission raised after the voter snapshot takes the nominator share

| Field | Value |
|---|---|
| Severity | Medium |
| Status | FIXED (fix review, Appendix E) |
| Work package | WP3 |
| Scope questions | WP3-Q16 |
| Target | quip-validator at 28e2436, runtime/src/configs/election.rs, ElectionScheduler::maybe_start |
| Origin | Upstream polkadot-sdk behavior exposed by Quip's configuration |

**Description.** ElectionScheduler::maybe_start in runtime/src/configs/election.rs begins the multi-block election at session offset 3, and at that point AdmissionData snapshots the voters and targets for the next era, including each nominator's stake. The validate call in unchanged upstream pallet-staking, however, updates a validator's commission immediately, and the next era's exposure records that commission when it is planned, with payout_stakers later paying out against the stored value. So a validator can let nominators be snapshotted into its next-era exposure at a low commission, then raise its commission after the snapshot but before the era is planned. The raised commission is the one stored for the era and used at payout, so the nominators whose stake is already locked into the exposure receive a smaller share, or none, while the validator keeps the difference. A nominator cannot escape this by chilling after the snapshot, because its stake stays in the already-queued exposure. In the proof the validator raised commission to 100% after the snapshot and took the nominator's entire reward for that era. No principal is lost, but a validator can repeat this each era by lowering commission before the snapshot and raising it after.

**Severity rationale.** Medium ("economic loss to individual users"). A validator can raise its commission after the voter snapshot locks a nominator into the next era, and the era stores the raised value, so that era's nominator reward goes to the validator. Only rewards are lost, but any approved validator can repeat this each era by lowering commission before the snapshot. The behavior comes from unchanged upstream pallet-staking; Quip's early snapshot at session offset 3 sets the window.

**Exploit scenario.** The proof-of-concept test advances sessions by writing BABE slot and timestamp storage and gives points with note_author; this only handles time and does not change the result. It bonds a nominator with 10,000 UNIT behind a validator running at zero commission and advances until the election round completes, confirming the next-era voter snapshot recorded the nominator's full 10,000 UNIT vote. After the snapshot the nominator chills, but its stake remains in the queued era 2 exposure. The validator then calls validate to raise its commission to 100%, which the pinned code accepts, and when era 2 is planned the stored exposure carries both the nominator's 10,000 UNIT and the 100% commission. On payout for era 2 the nominator receives zero and the validator takes the entire reward point share. A control shows a validator that already runs at 100% commission before the snapshot simply attracts no nominator exposure, which isolates the loss to a commission raise landing after the snapshot.

**Reproduction.**

```sh
SKIP_WASM_BUILD=1 cargo test --manifest-path quip-validator/Cargo.toml --locked -p quip-protocol-runtime --lib vv_poc_commission_raise_after_voter_snapshot -- --nocapture
```

**Expected:** fails on the untouched code at the pin, exiting non-zero and printing VV-BUG-REPRODUCED. Passes once fix.patch is applied. Files: handover/QUIP-12/.

**Recommendation.**

- Short term: Block commission increases while an election holds a voter snapshot. The patch adds a CommissionChangeDuringElection error and changes the staking validate call so that, when a validator raises its commission above its current value, it ensures the election provider's status reports no active election before allowing the change. This stops a validator from raising commission after nominators are snapshotted into its next-era exposure, and the test passed once the guard rejected the post-snapshot increase.
- Note: the suggested patch changes the polkadot-sdk fork (substrate/frame/staking/src/pallet/mod.rs). A fix in Quip's runtime config may be preferable if you want to keep the fork close to upstream.

<a id="quip-13"></a>

### QUIP-13: Miner-registry v1 to v2 migration strands deposits

| Field | Value |
|---|---|
| Severity | Low |
| Status | FIXED (fresh genesis) (fix review, Appendix E) |
| Work package | WP1 |
| Scope questions | - |
| Target | quip-validator at 28e2436, pallets/miner-registry/src/migrations.rs, InnerMigrateToV2::on_runtime_upgrade |

**Description.** The miner-registry upgrade from storage version 1 to version 2 is handled by InnerMigrateToV2::on_runtime_upgrade in pallets/miner-registry/src/migrations.rs. The version gate runs this step only when the on-chain miner-registry storage is exactly at version 1, and the step drains every row through the current NodeDescriptor decoder. A genuine historical version 1 value ends right after its deposit field and lacks the two trailing optional fields that the current descriptor expects, so the current decoder cannot read it. When the drain step cannot decode such a row it deletes the entry without recovering the owner and deposit amount, so no unreserve is ever performed. The reserved deposit that backed that miner descriptor is left locked on the owner account with no record left to release it. The migration is wired into the Executive migration set at runtime/src/lib.rs:432-436 as MigrateToV2, a VersionedMigration<1, 2> that does nothing on a chain already at version 2.

**Severity rationale.** Low. The drain step deletes legacy version 1 rows without refunding their deposit, which strands each reserve for good. The trigger is very unlikely: no shipped or live chain holds miner-registry storage version 1. That version existed only in runtimes built between 2026-06-19 and 2026-06-25, on the earlier testnet, and runtimes 116, 117 and 120 relaunched from fresh genesis at version 2. The test forces the storage version to 1 by hand and writes the legacy value directly. This matters only if Quip ever upgrades a chain that still has such state; otherwise the migration is dead code to fix or remove.

**Exploit scenario.** The proof-of-concept test files a version 1 descriptor through set_descriptor, which reserves the deposit, then rewrites the stored value by hand (a direct storage write) to the historical version 1 byte layout by dropping its two trailing optional encodings. It forces the on-chain storage version to 1 and runs MigrateToV2::on_runtime_upgrade. After the migration the legacy row is gone and the storage version advances to 2, but the owner account still shows 152 units of reserved balance that nothing can release. The test fails on that non-zero remaining reserve and emits the VV-BUG-REPRODUCED marker. No external attacker is involved; the loss follows from the upgrade itself running over pre-existing funded state, which no live chain holds.

**Reproduction.**

```sh
SKIP_WASM_BUILD=1 cargo test --manifest-path quip-validator/Cargo.toml --locked -p pallet-miner-registry vv_poc_v1_descriptor_migration_refunds_legacy_reserve -- --nocapture
```

**Expected:** fails on the untouched code at the pin, exiting non-zero and printing VV-BUG-REPRODUCED. Passes once fix.patch is applied. Files: handover/QUIP-13/.

**Recommendation.**

- Short term: Decode each row with the historical version 1 layout before removing it, so the deposit can be unreserved even though the current NodeDescriptor decoder cannot read the old value. The patch replaces the raw drain with a translate over a LegacyNodeDescriptor type that matches the version 1 fields, calls unreserve on the decoded deposit, and returns None to delete the row. This refunds each stranded reserve during the migration rather than leaving it locked.

<a id="quip-14"></a>

### QUIP-14: Mempool v1 migration strands job reward reserves

| Field | Value |
|---|---|
| Severity | Low |
| Status | FIXED (fresh genesis) (fix review, Appendix E) |
| Work package | WP1 |
| Scope questions | - |
| Target | quip-validator at 28e2436, pallets/quantum-compute-mempool/src/lib.rs, Pallet::on_runtime_upgrade |

**Description.** QUIP-14 is a migration bug that strands reserved job rewards in the quantum compute mempool. When a job is proposed, its reward is reserved on the proposer's account and recorded in the JobOrders map. On a chain whose mempool storage version is below 2, Pallet::on_runtime_upgrade in pallets/quantum-compute-mempool/src/lib.rs runs a documented "v0.2 wipe" that clears the whole pallet prefix, including JobOrders, without first releasing the reserves those orders held. Because the order record is the only thing that ties a reserved reward to its owner and amount, deleting it leaves the reserve with no way to be reclaimed. A later reclaim_order call returns OrderNotFound before it reaches the unreserve step, so the reward stays locked on the proposer's account permanently.

**Severity rationale.** Low. The legacy wipe branch clears the pallet prefix without first releasing open order reserves, which locks each one for good. The trigger is very unlikely: no shipped or live chain is at mempool storage below version 2, the in-code version since 2026-06-19, and runtimes 116, 117 and 120 relaunched from fresh genesis. The branch fired once on the earlier testnet (testnet funds), which has since been wiped. The test forces the storage version to 1 by hand after a propose_job made with the current runtime. This matters only if Quip ever upgrades a chain that still has such state.

**Exploit scenario.** In the proof-of-concept test a proposer signs propose_job, which reserves a reward of 100 units and records the order in JobOrders. The test then forces the storage version to 1 by hand (the order is in the current encoding, not a real version 1 encoding) and calls Pallet::on_runtime_upgrade directly, which deletes the JobOrders entry without releasing the reserve. The proposer then calls reclaim_order to recover the reserved reward, but it returns OrderNotFound because the record is gone, so the unreserve never happens. The test confirmed the reserved balance stayed non-zero after the migration, demonstrating the stranded reward.

**Reproduction.**

```sh
SKIP_WASM_BUILD=1 cargo test --manifest-path quip-validator/Cargo.toml --locked -p pallet-quantum-compute-mempool --lib vv_poc_mempool_v1_reward_reserve -- --nocapture
```

**Expected:** fails on the untouched code at the pin, exiting non-zero and printing VV-BUG-REPRODUCED. Passes once fix.patch is applied. Files: handover/QUIP-14/.

**Recommendation.**

- Short term: Release the reserves before wiping the orders. The patch makes Pallet::on_runtime_upgrade, on the legacy wipe branch, iterate JobOrders first and unreserve each non-closed order's reward back to its proposer, accounting the extra reads and writes in the migration weight, before it clears the map. With the refund happening ahead of the wipe, no open order's reserve is left stranded. Removing the unreachable branch is an alternative.

<a id="quip-15"></a>

### QUIP-15: open_order_ids decodes every order before applying its limit

| Field | Value |
|---|---|
| Severity | Low |
| Status | FIXED (reported decode issue) (fix review, Appendix E) |
| Work package | WP1 |
| Scope questions | - |
| Target | quip-validator at 28e2436, runtime/src/apis.rs, QuantumComputeMempoolApi::open_order_ids |

**Description.** QUIP-15 is a resource-exhaustion issue in the mempool runtime API. The runtime exposes QuantumComputeMempoolApi::open_order_ids in runtime/src/apis.rs, and the pallet implementation iterates the complete OpenOrders index, fully decoding every order payload before the caller's limit is applied. Because the limit is enforced only after the decode-and-collect step, a request for a small number of IDs still pays to decode every open order on the chain. The API is reachable through state_call, a safe RPC method, on any node with public RPC, and the README tells validators to run with --unsafe-rpc-external and --rpc-cors=all. The cost of a single call therefore scales with the total number of open orders rather than with the requested limit, giving an unauthenticated caller a cheap way to make the node do a lot of work.

**Severity rationale.** Low. The cost lands only on RPC-serving nodes and does not touch consensus or funds. The API is reachable through state_call, a safe RPC method, on any node run with public RPC as the README recommends, and each call decodes every open order. The open set is bounded because each order locks at least 1 UNIT, each account holds at most 32, and orders expire within about 1,100 blocks; the test inserted its 10,000 orders directly into storage rather than through propose_job.

**Exploit scenario.** In the proof-of-concept test one real order is proposed and then 10,000 more orders are written directly into JobOrders and OpenOrders, bypassing propose_job's 1 UNIT reserve, the 32-orders-per-account cap, fees and block weight, for 10,001 open orders in total. On a real chain that many open orders need about 313 funded accounts locking about 10,001 UNIT, and orders leave the open set within about 1,100 blocks. The test calls open_order_ids with a limit of 1 and counts how many full order payloads are decoded. On the unchanged code it decoded all 10,001 orders to return a single ID, exiting 101 with the reproduction marker; the synthetic 10,001 minimal orders cost about 370 ms locally, and real orders can be much larger. An attacker reaching the API over public RPC could repeat such small-limit calls to force the node to re-decode the entire open-order set each time.

**Reproduction.**

```sh
SKIP_WASM_BUILD=1 cargo test --manifest-path quip-validator/Cargo.toml --offline -p pallet-quantum-compute-mempool --lib vv_poc_open_order_ids_limit_one_decodes_one_order -- --nocapture
```

**Expected:** fails on the untouched code at the pin, exiting non-zero and printing VV-BUG-REPRODUCED. Passes once fix.patch is applied. Files: handover/QUIP-15/.

**Recommendation.**

- Short term: Apply the limit before decoding order payloads. The patch collects the open order IDs from the key index, sorts them, and only then filters and decodes, taking up to limit entries so just the returned orders are decoded; with limit 1 the reproduction dropped from 10,001 decodes to one and exited 0. Note that this fix still scans and sorts all open IDs, so the remaining O(N) ID scan and the full deployment-scale resource budget should still be reviewed before relying on it under load.

**Related instance**. The miner-registry API has the same pattern. Pallet::participants_by_qblock in pallets/miner-registry/src/lib.rs (lines 636-660) collects every participant row of the qblock, sorts the whole list, and only then cuts it to the caller's limit (capped at 1,000). The runtime exposes it as MinerRegistryApi::participants_by_qblock (runtime/src/apis.rs, lines 359-366), so it is reachable through state_call like open_order_ids. Rows are added by the signed participate call (lines 579-615), one per account and qblock, and each account must first hold a descriptor with its deposit. In a native test with 1,024 participants, a call with limit 1 took about 11.7 ms, the same as a call with limit 1,000. This is not a separate finding: the measured cost is small, the test funded its accounts in a mock runtime, and we did not show that many enrolled accounts on a real chain or measure a full node. The recommendation above applies here too: filter by the cursor and stop after limit rows instead of collecting and sorting the full set. Keys under one qblock are stored in hashed order, so a stable page order needs either a sorted index or a documented hashed-order cursor.

<a id="quip-16"></a>

### QUIP-16: Dead-code DROP makes the verifier reject a valid program

| Field | Value |
|---|---|
| Severity | Informational |
| Status | FIXED (fix review, Appendix E) |
| Work package | WP1 |
| Scope questions | - |
| Target | xquad at 1e40da3, xqvm/src/dataflow/uninit.rs, check_uninit_registers_with_cfg /InitAnalysis::transfer |
| xqvm version | 0.4.0 and 0.5.0 (the file is identical in both) |

**Description.** The uninitialized-register check in xqvm/src/dataflow/uninit.rs (check_uninit_registers_with_cfg and InitAnalysis::transfer) decides whether a block is dead by comparing its incoming state to the lattice top instead of by CFG reachability. On the pinned source, InitAnalysis::transfer applies a block's DROP effects to a node that no live path reaches (lines 144-155), and the scan then treats that dead node's successor as reachable because its before-state differs from top (line 243). The VERIFIER specification defines an unreachable block by the same "entry state equals top" rule, so the code follows the spec's literal rule but not its intent that dead code never causes a rejection. As a result, a DROP on a dead path clears a register's init bit and a later read of that register, also on a dead path, is reported as reading an unset register. The verifier then rejects a program whose only defect is unreachable dead code. This is a false-rejection (completeness) issue: it refuses specially shaped valid programs and shows no attacker gain, fund loss, or state corruption.

**Severity rationale.** Informational. The only effect is that the verifier refuses a program whose sole fault is unreachable code, and the author can store an equivalent program by removing that code. No other user, fund or node is affected. It shares its root cause with QUIP-02: both analyses use "entry state equals top" as the test for dead code, a rule the VERIFIER specification also states.

**Exploit scenario.** A program author submits bytecode whose sole live path stops at the first HALT, followed by an unreachable block sequence that performs Target, DROP on register r0, a JUMP, then Target, LOAD of r0, and a final HALT. Because the dead DROP and LOAD live in separate CFG nodes after the halt, they can never execute. The verifier nonetheless applies the dead DROP, clears the init bit for r0, treats the dead successor as reachable, and reports the dead LOAD as reading an unset register, returning ReadUnsetRegister. The proof-of-concept test calls the verifier directly on raw bytecode, not through a signed store_program, and confirms this: the same DROP/LOAD pair on a live path is correctly rejected, while the dead-code variant is wrongly rejected on the untouched source and accepted after the patch.

**Reproduction.**

```sh
cargo test --manifest-path xquad/Cargo.toml --locked -p xqvm --no-default-features --test vv_poc_xquad_dead_uninit -- --nocapture
```

**Expected:** fails on the untouched code at the pin, exiting non-zero and printing VV-BUG-REPRODUCED. Passes once fix.patch is applied. Files: handover/QUIP-16/.

**Recommendation.**

- Short term: The patch replaces the "before-state equals top" proxy with real CFG reachability. In xqvm/src/dataflow/uninit.rs, check_uninit_registers_with_cfg builds a reachability set by walking successors from the entry block and stores it on InitAnalysis; InitAnalysis::transfer returns top for any block not in that set, and the final scan skips blocks using the set rather than the top comparison. Dead code no longer poisons init bits, so a program whose only fault is unreachable instructions is accepted.

<a id="quip-17"></a>

### QUIP-17: Negative depth cycle makes verification cost far more than its weight

| Field | Value |
|---|---|
| Severity | Medium |
| Status | FIXED at source; weights to calibrate (fix review, Appendix E) |
| Work package | WP1 |
| Scope questions | WP1-Q9 |
| Target | xquad at 1e40da3, xqvm/src/dataflow/bytecode.rs, StackDepthAnalysis::transfer /check_stack_depth_with_context |
| xqvm version | 0.4.0 (proven); 0.5.0 uses the same solver (not separately tested) |

**Description.** The stack-depth check in xqvm/src/dataflow/bytecode.rs (StackDepthAnalysis::transfer and check_stack_depth_with_context) runs its minimum-depth analysis through the generic data-flow solver. On a program that contains a decreasing (negative) depth cycle, the solver walks that cycle roughly once per possible stack item before it settles on an underflow result, The min-meet lowers the loop header depth by the cycle's net pop on each lap, so the number of laps equals the entry depth (the number of pushes) and the work is pushes times cycle blocks: quadratic in program size, bounded only by the program-size and block-count limits. The accept-or-reject decision stays correct: the cyclic program is still rejected. The cost, however, is not reflected in the weight charged to the signed call. In a signed Wasm measurement at the pinned runtime, one rejecting store_program call took about 394 ms while being charged about 13.7 ms of weight, about 29x. This is a compute-underpricing (cost) defect, not a soundness or completeness flaw.

**Severity rationale.** Medium ("compute beyond the weight paid"). A signed store_program call that the verifier rejects spends about 394 ms of Wasm execution while it is charged about 13.7 ms of weight, and a block of 103 such calls charged near the normal limit (1.447e12 ps) took 37.6 s to build at the pinned runtime, against 2.1 s for a control. That full block was built by a test harness; a real block author stops adding extrinsics at its deadline, so a real block holds about 10 such calls and takes about 4 s, which every importer repeats. This does not halt the chain, but any user can fill block time at a small fraction of its fee. The handover test itself is native and uses a 250 ms wall-clock threshold; the Wasm numbers come from earlier signed runs at the same pin, one of which logged a Wasm hash mismatch warning.

**Exploit scenario.** A signed bytecode submitter crafts a bounded program that fits the pinned program and block limits, for example about 17,020 bytes made of a long run of pushes feeding a tight cycle whose body decreases the stack depth. The program is submitted as a signed store_program transaction, which is precharged a bounded weight. When the verifier runs, check_stack_depth_with_context iterates the decreasing cycle many times, once per pushed item, before propagating underflow and rejecting the program. The result is verification work that is a large multiple of the charged weight. The proof-of-concept test treats the rejection taking longer than 250 ms as the reproduced bug and confirms the same test fails before the patch and passes after it on frozen source.

**Reproduction.**

```sh
cargo test --manifest-path xquad/Cargo.toml --locked -q -p xqvm --no-default-features --test vv_poc_a9_priority_fix -- --nocapture --test-threads=1
```

**Expected:** fails on the untouched code at the pin, exiting non-zero and printing VV-BUG-REPRODUCED. Passes once fix.patch is applied. Files: handover/QUIP-17/.

**Recommendation.**

- Short term: The patch adds a dedicated solve_stack_depth routine in xqvm/src/dataflow/bytecode.rs and points check_stack_depth_with_context at it instead of the generic solver. The routine tracks the witness path length to each block and, when a strictly decreasing cycle's witness has visited more blocks than the CFG contains, it concludes a negative cycle is present and propagates Underflow at once rather than iterating once per pushed item. This bounds the work to the CFG size while preserving loop-error precedence and offsets; all 261 xqvm library tests pass with the change.

**Related instance** (not closed by the patch above). The per-loop check in the same file has the same cost pattern, and the patch above does not remove it. Before the underflow scan, check_stack_depth_with_context calls simulate_body once for every RANGE/ITER loop region (lines 595-616). simulate_body (lines 374-411) walks the loop body with the same min-meet rule and puts a block back on its worklist each time its entry depth drops, so a decreasing cycle placed inside a loop body is again walked about once per pushed item, and the walk repeats for each loop that encloses it. On the untouched pin a native test took about 6,946 ms to verify such a program against about 12 ms for a control of equal length. With only the QUIP-17 patch applied it still took about 6,987 ms. With the QUIP-17 patch plus a second small change to the loop-region walk it took about 11 ms and returned the same LoopStackImbalance error, and all 261 xqvm library tests passed with both changes. These are native debug timings from a test that calls the verifier directly. We did not measure this shape through a signed store_program call in the runtime Wasm, where the pallet also limits loop nesting to 32 levels (MaxLoopDepth, runtime/src/configs/mod.rs, line 494), so no weight shortfall is claimed for it. The fix for QUIP-17 should cover both walks: bound the work of simulate_body on a decreasing cycle in the same way as the main solver, and add this program shape to the regression tests. The second change is not part of handover/QUIP-17/fix.patch; Appendix E records the fix review of Quip's QUIP-17 fix, which replaces the depth-proportional work in the stack analysis.

<a id="quip-18"></a>

### QUIP-18: quantum-pow v0/v1 storage wipe strands miner deposits

| Field | Value |
|---|---|
| Severity | Low |
| Status | FIXED (fresh genesis) (fix review, Appendix E) |
| Work package | WP1 |
| Scope questions | - |
| Target | quip-validator at 28e2436, pallets/quantum-pow/src/lib.rs, migration::v3::wipe |

**Description.** The quantum-pow pallet migrates pre-version-2 storage through migration::v3::wipe in pallets/quantum-pow/src/lib.rs, called from the pallet on_runtime_upgrade hook for any on-chain storage version below 2 (the code calls it the "legacy v0.2 wipe"). For versions 0 and 1 this step clears the whole pallet storage prefix, including the Miners map, without unreserving each miner's deposit first. Registration through register_miner reserves MinerDeposit, and the runtime sets MinerDeposit to one UNIT. Because wipe removes the Miners entries outright, a later deregister_miner call cannot find the record it needs to return the reserve. Each affected miner is therefore left with a reserved deposit that the pallet can no longer release.

**Severity rationale.** Low. The legacy wipe for quantum-pow storage versions 0 and 1 clears the Miners map without returning miner deposits. The trigger is very unlikely: no shipped or live chain holds those versions, which predate 2026-06-19 and existed only on the earlier testnet; runtimes 116, 117 and 120 relaunched from fresh genesis, and the pallet is at version 6 now. The test forces the old storage version by hand after a register_miner with the current runtime and calls the upgrade hook directly. This matters only if Quip ever upgrades a chain that still has such state.

**Exploit scenario.** The proof-of-concept test iterates over storage versions 0 and 1, registering a miner so that MinerDeposit is reserved, then forces that on-chain storage version by hand and calls the upgrade hook directly. After wipe the Miners entry is gone, so deregister_miner returns an error instead of refunding, and the reserved balance stays stranded on the account. The test records each stranded version and reserve and emits VV-BUG-REPRODUCED, while a safe control case confirms that deregistration without the wipe refunds the deposit cleanly. The loss stems from the upgrade running over pre-existing funded miners, not from any attacker action.

**Reproduction.**

```sh
SKIP_WASM_BUILD=1 cargo test --manifest-path quip-validator/Cargo.toml --locked -p pallet-quantum-pow --lib vv_poc_miner_deposit_migration -- --nocapture
```

**Expected:** fails on the untouched code at the pin, exiting non-zero and printing VV-BUG-REPRODUCED. Passes once fix.patch is applied. Files: handover/QUIP-18/.

**Recommendation.**

- Short term: Refund every miner's reserve before clearing the pallet prefix. The patch iterates the Miners map and calls unreserve on each stored deposit inside wipe, then clears the prefix as before, and it accounts for the extra reads and writes in the returned weight. This returns each deposit during the migration instead of stranding it.

<a id="quip-19"></a>

### QUIP-19: SCLR erases a recorded stack underflow

| Field | Value |
|---|---|
| Severity | Low |
| Status | FIXED (fix review, Appendix E) |
| Work package | WP1 |
| Scope questions | WP1-Q15 |
| Target | xquad at 1e40da3, xqvm/src/dataflow/bytecode.rs, compute_block_effect |
| xqvm version | 0.4.0 only (0.5.0 already fixed) |

**Description.** A stack-clear can erase a stack underflow the verifier has already recorded. The block-effect scan in xqvm/src/dataflow/bytecode.rs (compute_block_effect) tracks a static_underflow flag, and in 0.4.0 every SCLR resets it to false. Two shapes follow:

- Live second SCLR (part-a): SCLR, POP, SCLR, HALT. The POP underflows, but the second SCLR clears the flag, so the verifier returns Ok.
- Dead SCLR after HALT (part-b): SCLR, POP, HALT, SCLR. The scan also continues past HALT, so an unreachable SCLR clears the flag recorded for the live POP.

In both cases the verifier accepts the program, but the VM faults with StackUnderflow on first run. This is a soundness gap: the verifier accepts code the interpreter cannot run, though the VM still faults cleanly.

**Severity rationale.** Low, as a defense-in-depth gap. The verifier accepts a program it should reject, which breaks the store_program promise that an accepted program cannot fail for a reason the verifier covers. The fault is self-inflicted: the VM still detects the underflow at run time and fails the call cleanly, and whoever chose to run the program pays for the failed execute, which is not refunded. Only pallet-xqvm, which uses xqvm 0.4.0, is affected; the compute mempool re-verifies programs with 0.5.0, which keeps static_underflow set across SCLR and has a regression test for this sequence, so it is not exposed. The tests call xqvm verify and Vm::run directly on raw bytes rather than through a signed pallet transaction.

**Exploit scenario.** A submitter stores either sequence above. The 0.4.0 verifier accepts it, and every execution then faults immediately with StackUnderflow. The tests also cover a live-loop variant. A plain underflow with no SCLR is still rejected, and a safe halt is still accepted.

**Reproduction.**

```sh
cargo test --manifest-path xquad/Cargo.toml --locked -p xqvm --no-default-features --test vv_poc_second_sclr_underflow -- --nocapture
cargo test --manifest-path xquad/Cargo.toml --locked -p xqvm --no-default-features --test vv_poc_post_halt_sclr -- --nocapture
```

**Expected:** each fails on the untouched code at the pin, exiting 101 and printing VV-BUG-REPRODUCED. Each passes with its fix.patch. Files: handover/QUIP-19/part-a/, handover/QUIP-19/part-b/.

**Recommendation.**

- Short term: in compute_block_effect, remove the static_underflow = false reset on SCLR (part-a), as 0.5.0 already does, and stop the scan at the first HALT (part-b). With both changes, all 261 xqvm library tests pass.
- Long term: move pallet-xqvm to the same xqvm version as the mempool so the two verifiers cannot drift apart.

<a id="quip-20"></a>

### QUIP-20: Active key unprovable after one set_keys

| Field | Value |
|---|---|
| Severity | Low |
| Status | ACKNOWLEDGED (fix review, Appendix E) |
| Work package | WP3 |
| Scope questions | WP3-Q13d |
| Target | quip-validator at 28e2436, runtime/src/apis.rs, BabeApi::generate_key_ownership_proof |
| Origin | Upstream polkadot-sdk behavior exposed by Quip's configuration |

**Description.** In runtime/src/apis.rs, BabeApi::generate_key_ownership_proof delegates to Historical::prove, which rebuilds the session trie from NextKeys (Session::load_keys, unchanged upstream pallet-session). After a single signed Session::set_keys, a validator's previous BABE key is still an active authority for the rest of the current session and for the whole next session (its queued keys were fixed at the start of the current one), but it is no longer in NextKeys, so the rebuilt trie does not contain it. The GRANDPA runtime API in runtime/src/apis.rs has the same gap. The runtime API still returns an opaque proof for that absent key, yet Historical::check_proof cannot bind it to an owner, so an equivocation by the still-active key cannot be reported. The proof-of-concept test confirmed that the proof worked before the rekey and failed to identify an offender after one Session::set_keys. The rotated-key test under QUIP-05 (part-b) hits this same gap together with the copied root.

**Severity rationale.** Low. After one set_keys, the current-session trie is built from NextKeys, so the old key, which stays an authority for the rest of that session and the next one, has no provable owner. A validator can rotate first and then equivocate in that window without a report the stock client can build. The gap is bounded to about two sessions and sits in unchanged upstream pallet-session code.

**Exploit scenario.** The proof-of-concept test takes a validator whose BABE key is an active authority and performs one signed Session::set_keys to queue new keys. The old key remains in Babe::authorities(), but the runtime API rebuilds the trie from NextKeys and returns a proof for a key that is no longer a trie member. Historical::check_proof then cannot resolve an owner, so an equivocation signed with the still-active key produces no offence. The evidence is hand-built and the runtime API is called in test externalities, which matches the stock client call; the control step reuses a proof saved before the rekey, which real clients do not do.

**Reproduction.**

```sh
SKIP_WASM_BUILD=1 cargo test --manifest-path quip-validator/Cargo.toml --locked -p quip-protocol-runtime --lib vv_poc_active_key_unprovable_after_one_set_keys -- --nocapture
```

**Expected:** fails on the untouched code at the pin, exiting non-zero and printing VV-BUG-REPRODUCED. Passes once fix.patch is applied. Files: handover/QUIP-20/.

**Recommendation.**

- Short term: The proposed patch has Historical::prove reconstruct the trie from the queued keys only when that trie's root matches the stored HistoricalSessions root for the session, and additionally queries the trie so a non-membership result returns None instead of an unusable proof. A proof then succeeds only when it can actually name the active key's owner.
- Note: the suggested patch changes the polkadot-sdk fork (substrate/frame/session/src/historical/mod.rs). A fix in Quip's runtime config may be preferable if you want to keep the fork close to upstream.

<a id="quip-21"></a>

### QUIP-21: Epoch-boundary equivocation proof is built for the wrong session

| Field | Value |
|---|---|
| Severity | Low |
| Status | FIXED (fix review, Appendix E) |
| Work package | WP3 |
| Scope questions | WP3-Q13d |
| Target | quip-validator at 28e2436, runtime/src/apis.rs, BabeApi::generate_key_ownership_proof |

**Description.** The BABE client asks the runtime for a key-ownership proof at the parent of the equivocating header first, and only falls back to the best block when the runtime returns None. In runtime/src/apis.rs, BabeApi::generate_key_ownership_proof ignores the requested slot and always proves against the parent's state, as the upstream Westend and kitchensink runtimes also do. At an epoch boundary the parent still belongs to the previous session, so the runtime returns a proof for the prior session, and pallet-babe then rejects that session as wrong for the new slot. An equivocation in the first block of a new epoch, whatever slot it lands on, therefore cannot be reported. The proof-of-concept test built the exact first-slot proof and it failed on the untouched source with no offence recorded.

**Severity rationale.** Low. The stock BABE client asks for the ownership proof at the parent of the equivocating header, and at an epoch boundary that state is still in the previous session, so pallet-babe rejects the proof for the new slot. A validator can equivocate in the first block of each epoch without being reported. The runtime API matches upstream reference runtimes, and the window is one block per epoch. It was reproduced at the pin, and all 15 nearby slashing tests pass after the fix.

**Exploit scenario.** The proof-of-concept test requests an ownership proof for a slot in the next epoch and confirms the runtime returns a proof bound to the previous session. It then advances one session and submits an equivocation for that first-epoch slot. Because the proof names the prior session, pallet-babe rejects it for the new slot and records no offence. The headers are hand-built, and requesting the proof at the old-session state matches the stock client order (parent block first, best block only on None).

**Reproduction.**

```sh
SKIP_WASM_BUILD=1 cargo test --manifest-path quip-validator/Cargo.toml --locked -p quip-protocol-runtime --lib vv_poc_parent_session_proof_rejects_boundary_equivocation -- --nocapture
```

**Expected:** fails on the untouched code at the pin, exiting non-zero and printing VV-BUG-REPRODUCED. Passes once fix.patch is applied. Files: handover/QUIP-21/.

**Recommendation.**

- Short term: The patch changes BabeApi::generate_key_ownership_proof to take the requested slot and return None when that slot is at or beyond the start of the next epoch, so the BABE client retries at the current best block and obtains a proof for the correct session.

<a id="quip-22"></a>

### QUIP-22: Reported equivocator keeps BABE authorship

| Field | Value |
|---|---|
| Severity | Low |
| Status | FIXED (fix review, Appendix E) |
| Work package | WP3 |
| Scope questions | WP3-Q13b |
| Target | quip-validator at 28e2436, runtime/src/configs/mod.rs, pallet_babe::Config::DisabledValidators |

**Description.** Quip wires BABE's disabled-validator check to the empty tuple. In runtime/src/configs/mod.rs, pallet_babe::Config::DisabledValidators is (), whose is_disabled check always returns false. When an equivocation is reported, the offence path marks the offender disabled in the session pallet, but BABE's on_finalize consults its own DisabledValidators, which never reports anyone disabled. A reported and disabled equivocator can therefore keep authoring BABE blocks in both primary and secondary slots. The proof-of-concept test had a reported offender initialize a later block and it was accepted on the untouched source.

**Severity rationale.** Low. Quip sets pallet_babe::Config::DisabledValidators to (), so a validator disabled by the session pallet after an equivocation report keeps authoring BABE blocks in both primary and secondary slots. The pallet documents that disabled authors must be rejected, and upstream reference runtimes such as Westend and the kitchensink node wire this to Session. The test needs at least 4 validators (the rehearsal preset) so the disabling budget is not zero, and builds the later block by calling the BABE hooks directly with a hand-made pre-digest; a disabled validator's node produces such blocks for real. This is a concrete but small defense-in-depth gap. All 15 nearby slashing tests and runtime parity pass after the fix.

**Exploit scenario.** The proof-of-concept test reports a genuine BABE equivocation, which marks the offender disabled in the session pallet. It then has the same offender author a later block in one of its assigned secondary slots, selected by the pinned BABE assignment formula (primary slots lack the same check). BABE's on_finalize checks its DisabledValidators, which is () and returns false, so the block from the disabled offender is accepted.

**Reproduction.**

```sh
SKIP_WASM_BUILD=1 cargo test --manifest-path quip-validator/Cargo.toml --locked -p quip-protocol-runtime --lib vv_poc_offence_disable_bypass -- --nocapture
```

**Expected:** fails on the untouched code at the pin, exiting non-zero and printing VV-BUG-REPRODUCED. Passes once fix.patch is applied. Files: handover/QUIP-22/.

**Recommendation.**

- Short term: The patch sets pallet_babe::Config::DisabledValidators to crate::Session in both the production and testnet runtime configurations, so BABE's disabled check reads the same session disabled set the offence path updates. A reported equivocator is then refused as a block author for the rest of the session.

<a id="quip-26"></a>

### QUIP-26: Reaped winner with a share below the existential deposit reverts settlement

| Field | Value |
|---|---|
| Severity | Informational |
| Status | FIXED at current limits (fix review, Appendix E) |
| Work package | WP1 |
| Scope questions | - |
| Target | quip-validator at 28e2436, pallets/quantum-compute-mempool/src/lib.rs, Pallet::claim_reward |

**Description.** QUIP-26 is a settlement-blocking edge in the quantum compute mempool that the pinned parameters do not allow, reported as a defense-in-depth note. Pallet::claim_reward in pallets/quantum-compute-mempool/src/lib.rs pays every winner in one loop (lines 707-723). It skips a share only when the share is zero (line 709) and pays every other share with T::Currency::transfer(..., AllowDeath)? (line 712). A transfer of less than the existential deposit to an account that does not exist fails with BelowMinimum, and the ? then reverts the whole call, so no winner is paid and the order is not closed (line 725 is reached only when every transfer succeeds). register_solver (line 533) takes no deposit and adds no reference that keeps the account alive, so a solver can empty and reap its own account after its solution is accepted. reclaim_order refuses any order that has an accepted solution (line 756), so the proposer cannot take the reward back either. The order stays Expired with its reward reserved until someone funds the reaped winner above the existential deposit.

This is not reachable at the pin. The share has to be non-zero and below the existential deposit, and the pinned limits keep every share above it:

- the existential deposit is MILLI_UNIT = 1,000,000,000 base units (runtime/src/lib.rs, lines 305 and 309);
- the smallest reward an order can carry is QuantumMinReward = 1 UNIT = 1,000,000,000,000 base units (runtime/src/configs/mod.rs, line 606, enforced at lib.rs line 1146);
- at most MAX_REWARD_WINNERS = 32 solvers share a reward (pallets/quantum-compute-mempool/src/types.rs, line 6);
- the smallest share comes from TopNWeighted with 32 winners, where the last rank has weight 1 out of 32 x 33 / 2 = 528 ( pallets/quantum-compute-mempool/src/rewards.rs, lines 71-104). That share is 1 UNIT / 528 = 1,893,939,393 base units, about 1.89 times the existential deposit. TopNEqual gives at least 1 UNIT / 32 and SingleBest gives the whole reward. It becomes reachable if any one of these changes: the existential deposit rises above about 1.89 MILLI_UNIT, QuantumMinReward drops below 0.528 UNIT, or the winner cap rises to 45 or more (45 winners give a weight sum of 1,035, so the last share of a 1 UNIT reward falls below the existential deposit).

**Severity rationale.** Informational. No order on a chain running the pinned runtime can produce a share below the existential deposit, so there is no impact at the pin. The margin is thin (1.89 times) and depends on three constants set in three different files, none of which names this dependency. If the margin is lost, the effect is a blocked payout, not a loss: anyone can unblock the order by sending the reaped winner enough to exist again, although the winner can empty its account again. The test shows the revert only after it raises the existential deposit of the mock runtime from 1 to 1000 and uses a reward of 101.

**Exploit scenario.** This needs a runtime where a share can fall below the existential deposit, which the pin does not allow. The proof-of-concept test builds that case in the pallet's mock runtime: it changes the mock existential deposit from 1 to 1000, registers two solvers, and has a proposer open an order with a reward of 101 and TopNWeighted { n: 2 }, so the leader's share is 68 and the second solver's share is 33. Both solvers submit accepted solutions. The second solver then moves its whole balance out, which reaps its account. After the order expires, any account calls claim_reward. On the untouched pallet code the 33 unit transfer to the reaped account returns BelowMinimum and the whole settlement reverts: the leader is not paid, the order stays Expired and the 101 reward stays reserved. A second test confirms that reclaim_order then fails with NoSolutionsAccepted, and a third confirms that funding the reaped account with 1000 lets the settlement complete.

**Reproduction.**

```sh
SKIP_WASM_BUILD=1 cargo test --manifest-path quip-validator/Cargo.toml --locked -p pallet-quantum-compute-mempool --lib poc_reaped_sub_ed_winner_locks_order_reward -- --nocapture
```

**Expected:** fails on the untouched pallet code with claim_reward returning BelowMinimum, once test.patch has raised the mock existential deposit to 1000. Passes once fix.patch is applied. Files: handover/QUIP-26/.

**Recommendation.**

- Short term: Do not let one unpayable share revert the settlement. The patch changes the skip rule in the payout loop from "share is zero" to "share is below T::Currency::minimum_balance()", so a share too small to create an account is left with the proposer and the other winners are paid. A narrower option is to skip only when the transfer itself fails, so a live account still receives a small share. Also add a runtime integrity test that QuantumMinReward divided by the largest weight sum the winner cap allows stays at or above the existential deposit, so a later change to any of the three constants cannot open this case without a failing test.

<a id="quip-27"></a>

### QUIP-27: Over-cap expiry bucket stalls settlement for every user

| Field | Value |
|---|---|
| Severity | Medium |
| Status | FIXED (fix review, Appendix E) |
| Work package | WP1 |
| Scope questions | WP1-Q (compute mempool settlement) |
| Target | quip-validator at 28e2436, pallets/quantum-compute-mempool/src/lib.rs, Pallet::finalise_expired_orders |

**Description.** finalise_expired_orders in pallets/quantum-compute-mempool/src/lib.rs settles expired orders bucket by bucket, where a bucket is the block number at which the orders expire. Total work per block is capped at MAX_FINALISED_ORDERS_PER_BLOCK = 8 (pallets/quantum-compute-mempool/src/types.rs, line 10). When a single bucket holds more than 8 orders, the loop finalises 8 and runs if taken == order_budget { break; }, which leaves NextExpiryBucket on that same bucket. The cursor keeps draining that one bucket at 8 per block and does not advance to later buckets until it is empty. Because claim_reward and reclaim_order are gated on an order being finalised, an attacker who keeps more than 8 orders expiring in a single bucket grows the finalisation backlog without bound, and every honest user whose order expires in a later bucket waits behind that backlog for as long as the flood continues.

**Severity rationale.** Medium ("temporary freezing of user funds / network liveness"). The effect is a sustained cross-user liveness delay on settlement: all users' claim_reward and reclaim_order are held while the flood runs. Lowered from higher because it is capital-bounded (each griefing order reserves QuantumMinReward = 1 UNIT and is recoverable, and MaxOrdersPerProposer caps orders per account, so a sustained flood locks large capital), and settlement is delayed, not lost.

**Exploit scenario.** The demonstration test a6_expiry_bucket_over_cap_delays_settlement places 9 orders in a single expiry bucket. At the expiry block only 8 finalise; the 9th stays Opened, NextExpiryBucket stays on the full bucket, and the overflow settles only on the next block. An honest order placed in a later bucket cannot settle until the attacker's bucket drains. Extrapolating from the hard 8-per-block cap, more than 8 orders expiring per block grows the delay for every later order without bound while the flood lasts.

**Reproduction.**

```sh
# from the pinned quip-validator tree
cat handover/QUIP-27/a6_demo.rs >> pallets/quantum-compute-mempool/src/tests.rs
SKIP_WASM_BUILD=1 cargo test -p pallet-quantum-compute-mempool -- a6_expiry_bucket_over_cap_delays_settlement --nocapture
```

**Expected:** passes on the untouched pinned code, demonstrating the stall. Observed on Blacksmith at the pin (28e2436, CI run 43247209768): expired_at_b2=8, opened_at_b2=1, NextExpiryBucket stuck at 2, the 9th order settling only at the next block. The test demonstrates the stall on the untouched pinned code; the fix is a design choice, so no forced patch is attached. Files: handover/QUIP-27/.

**Recommendation.** The fix is a design choice for the Quip team, so we describe the direction rather than a forced patch:

- Do not let one over-full bucket starve later buckets. Options: carry a within-bucket resume cursor and still advance to later buckets within the per-block budget, so a single fat bucket cannot block orders that expire later; or bound how many orders may target one expiry bucket at propose_job time (spilling to the next bucket when full), so no bucket can exceed what one block drains; or raise MAX_FINALISED_ORDERS_PER_BLOCK with a weight review. Any of these bounds the cross-user delay to the per-block budget rather than the size of one attacker-controlled bucket.

<a id="quip-28"></a>

### QUIP-28: Open order has no per-solver cap and never prunes its solutions

| Field | Value |
|---|---|
| Severity | Low |
| Status | FIXED (fix review, Appendix E) |
| Work package | WP1 |
| Scope questions | WP1-Q (compute mempool) |
| Target | quip-validator at 28e2436, pallets/quantum-compute-mempool/src/lib.rs, Pallet::submit_solution_inner and OrderSolutions |

**Description.** An Open-mode order accepts a submission from every registered solver with no per-order cap ( submit_solution_inner, pallets/quantum-compute-mempool/src/lib.rs line 1299 onward), and the OrderSolutions double map (line 332) is never removed at settlement (claim_reward, reclaim_order, finalise_order). Combined with free solver registration (QUIP-29), an attacker registers many solver identities and floods one open order with submissions, growing per-order storage with no upper bound and leaving every entry in state after the order closes. The growth is bounded only by transaction fees.

**Severity rationale.** Low. Storage griefing with no fund or consensus impact. Bid-mode orders are bounded by the MaxBidMiners list, so only Open mode is unbounded. The cost to the attacker is transaction fees per submission, and the harm is permanent state that every node must keep.

**Exploit scenario.** The regression test a6f_open_order_caps_solvers_and_prunes registers more than the intended cap of distinct solvers and has each submit to one open order. On the untouched code every submission is stored (no cap) and all entries remain in OrderSolutions after claim_reward settles the order. With the fix, submissions past the cap of 32 are rejected and the order's solution entries are removed once it settles.

**Reproduction.**

```sh
# from the pinned quip-validator tree
cat handover/QUIP-28/a6f_tests.rs >> pallets/quantum-compute-mempool/src/tests.rs
SKIP_WASM_BUILD=1 cargo test -p pallet-quantum-compute-mempool a6f_   # 0/2 passed - fails on pinned
git apply handover/QUIP-28/quip28_fix.patch handover/QUIP-28/quip29_fix.patch
SKIP_WASM_BUILD=1 cargo test -p pallet-quantum-compute-mempool a6f_   # 2/2 passed
```

**Expected:** the two a6f_ tests compile against the unpatched pallet (they assert observable behaviour, is_err() plus an empty OrderSolutions prefix, not the fix-only error variant) and fail at runtime on the untouched code (the over-cap submission is accepted and the entries persist), then pass once the fix is applied. Verified on Blacksmith at the pin (28e2436, CI run 43247209768): fail-on-pin 0 passed; 2 failed, after-fix 2 passed; 0 failed. Verified together with QUIP-29, so both patches are applied in the run. Files: handover/QUIP-28/.

**Recommendation.**

- Add a per-open-order solver cap (a module constant, MAX_SOLVERS_PER_OPEN_ORDER = 32, mirroring MAX_FINALISED_ORDERS_PER_BLOCK): in submit_solution_inner, reject a new solver's submission once the order already holds that many distinct solvers.
- Remove the order's OrderSolutions entries when it becomes terminal (in finalise_order after payouts, and in claim_reward / reclaim_order), so settled orders do not leave unbounded state behind.

<a id="quip-29"></a>

### QUIP-29: Solver registration takes no deposit

| Field | Value |
|---|---|
| Severity | Informational |
| Status | FIXED (fix review, Appendix E) |
| Work package | WP1 |
| Scope questions | WP1-Q (compute mempool) |
| Target | quip-validator at 28e2436, pallets/quantum-compute-mempool/src/lib.rs, Pallet::register_solver |

**Description.** register_solver (pallets/quantum-compute-mempool/src/lib.rs lines 533-556) reserves no deposit and adds no consumer reference, so a single funded account can create unlimited solver identities for only transaction fees. On its own this has no direct fund or consensus impact; it is a sybil enabler that makes the storage griefing in QUIP-28 cheap.

**Severity rationale.** Informational. No harm in isolation: an attacker gains many identities but nothing they could not do by paying fees. Its importance is that it removes the cost floor under QUIP-28. We report it as a defence-in-depth hardening note.

**Exploit scenario.** The regression test a6f_solver_registration_reserves_deposit registers a solver from a funded account and checks the reserved balance. On the untouched code the reserved balance does not change (no deposit), so it stays 0 and the test fails. With the fix, registration reserves a deposit (the existential deposit), which deregister_solver releases.

**Reproduction.**

```sh
# from the pinned quip-validator tree
cat handover/QUIP-29/a6f_tests.rs >> pallets/quantum-compute-mempool/src/tests.rs
SKIP_WASM_BUILD=1 cargo test -p pallet-quantum-compute-mempool a6f_   # 0/2 passed - fails on pinned
git apply handover/QUIP-29/quip29_fix.patch handover/QUIP-29/quip28_fix.patch
SKIP_WASM_BUILD=1 cargo test -p pallet-quantum-compute-mempool a6f_   # 2/2 passed
```

**Expected:** fails on the untouched code (reserved_balance is 0, expected 1), passes once the fix is applied. Verified on Blacksmith at the pin (28e2436, CI run 43247209768): fail-on-pin 0 passed; 2 failed, after-fix 2 passed; 0 failed. Files: handover/QUIP-29/.

**Blast radius.** The deposit changes solver free-balance accounting. Running the whole pallet suite after the fix gives 91 passed; 5 failed: the five failures are existing settlement tests that assert exact post-settlement free balances, each now lower by one existential deposit per registered solver (for example claim_reward_single_best_transfers_and_closes_order expects 1_000_100, gets 1_000_099). These are expected, mechanical consequences of charging a deposit; adopting the fix means updating those expectations. We flag this so the Quip team weighs the deposit against that churn.

**Recommendation.**

- Reserve a deposit from the caller in register_solver (the existential deposit via T::Currency::minimum_balance() is enough to put a cost on each identity), and release it in deregister_solver. This puts a refundable cost floor under sybil solver creation and the QUIP-28 griefing. Config::Currency is already ReservableCurrency, so no trait-bound change is needed.

<a id="quip-30"></a>

### QUIP-30: Closed orders and their submissions are never pruned

| Field | Value |
|---|---|
| Severity | Low |
| Status | FIXED (closed orders) (fix review, Appendix E) |
| Work package | WP1 |
| Scope questions | WP1-Q (compute mempool) |
| Target | quip-validator at 28e2436, pallets/quantum-compute-mempool/src/lib.rs, Pallet::do_propose_job / Pal let::reclaim_order / Pallet::claim_reward |

**Description.** When an order reaches a terminal state, reclaim_order and claim_reward set it to Closed and write it back to JobOrders, and the order's OrderSolutions entries are left in place. Nothing ever removes a closed order or its submissions, so JobOrders and OrderSolutions only grow. On a long-lived chain, or under an attacker paying fees, this is permanent state that every node must keep forever.

**Severity rationale.** Low. No funds are lost and no single block is harmed; the effect is unbounded state growth over time. We raise it because the growth never stops and is driven by ordinary (and cheap) order activity, so it compounds over the life of the chain.

**Exploit scenario.** The demonstration test a6_closed_orders_and_submissions_are_never_pruned has a proposer settle six orders and confirms every closed order and its submissions remain in storage after settlement. The behaviour is the absence of any deletion path, not a single crafted call.

**Reproduction.**

```sh
# from the pinned quip-validator tree
cat handover/QUIP-30/a6_demo.rs >> pallets/quantum-compute-mempool/src/tests.rs
SKIP_WASM_BUILD=1 cargo test -p pallet-quantum-compute-mempool -- a6_closed_orders_and_submissions_are_never_pruned --nocapture
```

**Expected:** passes on the untouched pinned code, demonstrating that closed orders and their submissions persist. Observed on Blacksmith at the pin (28e2436, CI run 43247209768): after six orders settle, JobOrders holds 6 and OrderSolutions holds 6, none removed. The fix is a design choice, so no forced patch is attached. Files: handover/QUIP-30/.

**Recommendation.** The Quip team confirmed this is worth fixing and that the exact retention policy needs their input (they noted historical data can be served from indexing, and favour pruning submissions and closed orders older than a configurable number of blocks). We recommend:

- Add a configurable retention window and prune closed orders and their OrderSolutions entries older than that window (a scheduled sweep or a bounded prune on settlement), so state no longer grows without limit. The exact window is a design choice for the Quip team.

<a id="quip-31"></a>

### QUIP-31: Omitted BABE VRF segment lets an incumbent grind its future key

| Field | Value |
|---|---|
| Severity | Medium |
| Status | MITIGATED; probabilistic tail remains (QUI-2352) (fix review, Appendix E) |
| Work package | WP2 |
| Scope questions | WP2-Q14 |
| Target | quip-validator at 28e2436, runtime/src/configs/mod.rs, pallet_session and pallet_babe configuration; polkadot-sdk fork at d511a17, BABE and session pallets |
| Origin | Upstream polkadot-sdk pallet_babe / pallet_session timing, exposed by Quip's EpochDuration configuration. |

**Description.** BABE decides which validator may author in each epoch from per-epoch randomness, and validators rotate their session keys through set_keys. On the audited SDK pin, pallet_babe::randomness_change_epoch mixes (0..segment_idx) and excludes the actively filling VRF segment. With at most 256 primary VRFs in an epoch, none of that epoch's VRFs affect its successor's randomness. That value can be calculated from the prior randomness and epoch index before the key queue closes. An incumbent can generate candidate keys, score them against that predictable value, and install the one that wins the most slots. GRANDPA weight and finality do not change, and no funds are taken directly; this is a fairness and MEV-style bias of block production. The defect is in upstream polkadot-sdk BABE code and is exposed by Quip's epoch length (section 10.1). Our v1.0 explanation that the governing randomness was already published before the key deadline was incorrect.

**Severity rationale.** Medium ("miner/validator can gain an unfair advantage"). The omitted segment was reproduced against upstream SDK source; the key queue timing was shown in the runtime. The modelled edge is small: with two independent candidate keys at n=5 the expected primary eligibility rises by about 0.26 percentage points, a handful of extra authored blocks and a fraction of a QUIP per rekey, net of the rekey fee. It is a repeatable bias available to any incumbent, not a one-off, which is why it is a finding rather than a note. We keep the economic magnitude stated as modelled, since the per-validator net profit depends on the live validator set, key-generation cost and fee competition, which we did not measure end to end.

**Exploit scenario.** Three pieces of evidence establish the key queue and the omitted VRF contribution:

- Deterministic cutoff: on the production local3 runtime (EpochDuration = 2400 slots), a chosen alternative BABE key installed before the j -> j+1 rotation becomes the queued j+2 authority after that rotation. The NextRandomness read before rotation is for j+1, not j+2.
- Live real-VRF capstone: a 4.75-hour run of the real three-node hybrid chain recorded one epoch rotation. After rotation, NextRandomness held a real VRF value (0xbf0eba5c...4264); this observation does not show that j+2 randomness was published before the key cutoff.
- Upstream reproduction: on paritytech/polkadot-sdk master 9c5087e, a test with 100 VRF outputs showed that none entered the mixed randomness, and a 257-output test showed that the last output was dropped. Both fail on the base and pass when the segment range is inclusive. Private evidence: aeonfun/babe-randomness-poc, run 43909328652.

**Reproduction.**

```sh
# Deterministic cutoff (native runtime test)
SKIP_WASM_BUILD=1 cargo test -p quip-protocol-runtime --test b5_cutoff -- --nocapture --test-threads=1
# Live real-VRF capstone (boots the real three-node chain, ~4.75h) python3 -I skills/testnet/run.py --scenario b5-live --duration 17100
```

**Expected:** the cutoff test prints a B5-EVIDENCE JSON line; the live run writes result.json with pass: true, one observed epoch rotation and a real-VRF NextRandomness. Its foreknowledge_lead field was derived from the incorrect epoch interpretation and is not evidence for the finding. Both original runs were green on Blacksmith on the nimrod-quip main branch (live capstone 20261112T022711Z). The upstream reproduction is the causal proof. Original handover files: handover/QUIP-31/. Fix review. SDK PR #12 changes the range to (0..=segment_idx) and mixes the filling segment. The validator fix also rejects session-key changes during the last 64 slots and blocks council BABE config changes. Key selection after the final primary block can still exploit a secondary-only tail. This is a probabilistic mitigation, not elimination. The deterministic one-session key commitment delay is tracked as QUI-2352.

**Recommendation.** Ship the inclusive segment fix, retain the 64-slot cutoff with its stated honest-and-online-share assumptions, and implement the one-session commitment delay before treating the key-grinding window as eliminated.
