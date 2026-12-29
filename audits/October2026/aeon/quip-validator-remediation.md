# Aeon audit, October 2026: Remediation in `quip-validator`

This file records how `quip-validator` answers each finding in
`quip-validator-applicable.md`. Of the 28 applicable findings, 21 are fixed, 1 is
mitigated, and 6 are acknowledged without a fix. No applicable finding is open.

## Basis

| Item | Value |
|---|---|
| Report | *Quip Chain security audit*, Aeon, v1.1 final, 2026-11-17 |
| Audited pin | `28e2436` on `audit-october-2026` |
| Remediation base | `962ea17` on `audit-october-2026` |
| Remediation branch | `aeon-audit-October2026-remediation` |
| Remediation merge | `11c28b3`, which merges !129 at head `c2537fe` |
| Aeon fix-review head | `c2537fe`, the same commit as the merged head |
| polkadot-sdk fork pin | `8fcc7e2`, which contains the commission guard (`3e74664`) and the BABE segment fix |
| xqvm pin | `xquad` at `4a31c96` at the fix review; crates.io `xqvm =0.7.1` (VCS `0da5d8d`) on the reconciled line (see QUIP-02) |

The analysis compared each finding with the commits between `962ea17` and
`c2537fe`, and then checked the tree at `11c28b3` for the changed code. The
analysis did not run the test suite. Aeon read the test results from the CI logs
of `c2537fe`.

## Findings

Each commit identifier is a commit on the remediation branch.

| Finding | Commit | Remediation |
|---|---|---|
| QUIP-01 | `6a330ec` | Fixed. The mainnet and relaunch-testnet presets now require an explicit emission start, and the preset export refuses to run while the launch constant is unset. A `TimestampFloor` hook on the timestamp pallet rejects a block whose timestamp is earlier than that start. The hook runs before staking anchors the first era, so one guard covers the emission path and the staking path.<br><br>Not taken: the fixed 1700000000 floor inside `accrue`, and the `MinimumEraStart` bound in the fork's `pallet-staking`. The runtime hook gives the same protection and keeps the fork unchanged. The development, local, and rehearsal presets keep an unset start, so the floor is inactive on those networks. |
| QUIP-02 | `ca2dd1c`, `41c2bb8`, `2ecd7cd` | Fixed. The workspace pins one xqvm source, `xquad` at `4a31c96`. In that revision the register analysis uses real CFG reachability and has a work bound, so the reported program is rejected in bounded time. Both execution pallets use the pin, and signed `store_program` regression tests cover the all-register cycle.<br><br>Follow-up (met on the reconciled line, below): the pin is a git revision. The fix review asks Quip to publish an xqvm release that contains `xquad` !242, then repin and run the signed regression tests again.<br><br>Reconciled line: the workspace pins the crates.io release `xqvm =0.7.1` (VCS `0da5d8d`), not a git revision; the `4a31c96` pin above is what Aeon reviewed. Since QUI-2516, `store_program` runs the structural gate (`pallet_xqvm::structural_gate`) rather than the full register analysis, so the reported program is stored and faults at `execute` within the caller's step budget instead of being refused at store. The signed regressions cover that path: `audit_signed_all_register_cycle_is_stored_and_faults_without_hanging` in pallet-xqvm, and the runtime's XQVM admission tests, which store the all-register cycle on every dispatch path once the runtime-121 admission pause is lifted. |
| QUIP-03 | `8d7b49c` | Fixed as recommended. `electing_voters` reads the target snapshot saved for the round and builds the self-voters from it. The live candidate set is used only when no snapshot exists. A round whose saved target has zero weight restarts before voter collection. |
| QUIP-04 | `104a729`, `1f84aad` | Acknowledged, with no code change. The slashing runbook records the late-report window and states that reports in the purge session fail. A regression test pins the accepted behavior.<br><br>Not taken: the check in `elect` that rejects a winner without queued session keys. Quip accepted the finding as a low because the fix costs more than the finding. No funds move to an attacker. |
| QUIP-05 | `0cb20f8` | Acknowledged. The current-session ownership check added for QUIP-11 covers BABE reports in the current session. A saved proof that lands after the session ends still fails, and the slashing runbook records that limitation.<br><br>Not taken: the two patches to the fork's historical session pallet. The first recomputes the root from the queued keys. The second adds a `CurrentSessionKeys` storage value, which needs a storage migration and a weight review. Quip kept the pallet equal to upstream. Reports through the stock client, which reports in the same session, still succeed. |
| QUIP-06 | none | Acknowledged, with no code change. The payout path is unchanged upstream `pallet-staking`, and `HistoryDepth` stays at 84 eras. The fix review records the case as an upstream-equivalent reward exit.<br><br>Not taken: the fork patch that pays the stash account when the `Payee` record is gone. Quip also rejected an 85-era bonding duration, which the commit message of `5f9b5a0` records. The loss needs an era to stay unclaimed for the whole unbonding period, and any account can call `payout_stakers` first. This repository does not hold the written reason that Quip gave to Aeon. |
| QUIP-07 | none | Acknowledged, with no code change. The exit path is unchanged upstream `pallet-staking`. The disposition is the same as for QUIP-06.<br><br>Not taken: the fork patch that makes `withdraw_unbonded` fail with `UnclaimedRewards` while a claimable page remains. Any account can claim the pending eras during the unbonding period. This repository does not hold the written reason that Quip gave to Aeon. |
| QUIP-08 | `29f7415` | Acknowledged, with no code change. `claim_reward` still calls `unreserve` and then `transfer`. The README records the decision.<br><br>Not taken: the self-transfer guard in the fork's vesting pallet, and the payout from the reserve with `repatriate_reserved`. `repatriate_reserved` cannot move frozen funds at the pinned fork revision. A payout through `slash_reserved` emits a `Slashed` event on every settlement. An escrow built on holds is a redesign that Quip judged too large for a low finding. The attack costs the proposer the full reward. |
| QUIP-09 | `5f9b5a0`, `fa7bea4` | Fixed. `BondingDuration` is 30 eras in both runtimes, so stake that unbonds after the election snapshot stays bonded until the deferred slash applies. The handover tests for the validator case and the nominator case run in both runtimes. A metadata gate pins the constant change.<br><br>Not taken: the fork patch to `consolidate_unlocked`, which keeps `BondingDuration` at 28 and holds each unlock chunk until its slash era passes. The report shows that 29 eras closes only the validator case. Quip calculated 30 eras as the smallest duration that closes both cases, and changed the runtime parameter. The long-term recommendation, one era counter for unbonding and slashing, is not done. |
| QUIP-10 | `f8a31bd` | Fixed as recommended. Election candidates, desired targets, and live self-voters all require positive voting weight, so a fully slashed validator is no longer a target. The election does not use the `max(1)` vote floor from the handover patch, which the report advises against. The handover test runs in both runtimes. |
| QUIP-11 | `0cb20f8`, `d70229f` | Fixed for BABE as recommended. An `ActiveBabeKeyOwner` wrapper around the historical session proof checks the active BABE index of the key against `Session::Validators`. A report where the two owners disagree is rejected. Proofs for past sessions use the stored historical root as before.<br><br>Not taken: the same wrapper for GRANDPA, and the long-term rule that stops a validator from queueing a key that is still active for another validator. Quip accepted the GRANDPA case for this launch, and a test and the slashing runbook record it. |
| QUIP-12 | `f2c0f35` | Fixed as recommended, in the fork. The fork pin moved to a revision where `validate` rejects a commission increase while an asynchronous election is active, with the new `CommissionChangeDuringElection` error. An account with no current validator entry can register only at zero commission during a round, which closes re-entry after `chill`. Runtime regression tests cover the reward path, and a metadata gate pins the new error. |
| QUIP-13 | `e143c45` | Fixed by removal. The miner-registry migration no longer exists, and the runtime has no migration list. Runtime 120 starts from a fresh genesis, so no chain holds storage version 1.<br><br>Not taken: the legacy decoder that refunds each deposit during the migration. The migration had no chain to run on. A later in-place upgrade must add its own migration. |
| QUIP-14 | `e143c45` | Fixed by removal, which the report gives as an alternative. The compute mempool pallet has no upgrade hook and no wipe branch.<br><br>Not taken: the refund of open order reserves before the wipe. The branch was unreachable on a fresh genesis. |
| QUIP-15 | `fa5dc3c` | Fixed for the reported decode issue. `open_order_ids` sorts the keys first and decodes only the records that fill the requested page. The handover test decoded 10,001 records before the fix. It now decodes 1 record. The same change applies key-first paging to `participants_by_qblock`, the related instance in the report.<br><br>Reconciled line: both calls now read O(limit) keys. `participants_by_qblock` pages from the map's storage iterator (W1-009). `open_order_ids` (API version 2) reads at most `limit` keys, capped at 1,000, in storage order from the cursor's storage key, and returns a `next` cursor; a storage-proof test bounds the page read. This closes residual risk R7. |
| QUIP-16 | `ca2dd1c`, `41c2bb8`, `2ecd7cd` | Fixed. The xqvm pin for QUIP-02 contains this fix. The uninitialized-register check uses real CFG reachability, so a `DROP` in dead code no longer causes a rejection. Signed `store_program` regression tests cover unreachable reads. <br><br>Reconciled line: since QUI-2516 `store_program` runs no register analysis, so a dead `DROP` cannot cause a rejection at all; a live read of an unset register is stored and faults at `execute` with `VmUnsetRegister` within the caller's step budget (pallet-xqvm `audit_signed_dead_and_live_reads_and_the_stack_peak_fault_at_execute`). |
| QUIP-17 | `ca2dd1c`, `41c2bb8`, `2ecd7cd` | Fixed at source. The xqvm pin for QUIP-02 contains this fix. The stack analysis checks exact heights in one CFG traversal, so its work no longer grows with the stack depth. The pinned revision also bounds the per-loop walk, which is the related instance in the report.<br><br>Follow-up: the verifier weights are conservative values that no benchmark measured. The fix review asks for a weight calibration on the reference machine and a release gate on `UNMEASURED` markers. QUI-2353 tracks that work. <br><br>Reconciled line: the stack analysis is no longer what bounds these programs. Since QUI-2516, `store_program` runs only the structural gate, so both QUIP-17 programs (xquad `v0.6.0` vectors `decreasing_depth_cycle_underflows` and `decreasing_depth_cycle_in_loop_underflows`) are stored, and `execute` faults with `VmStackUnderflow` within the caller's step budget, the caller paying. The xqvm source is the crates.io release `=0.7.1` (VCS `0da5d8d`). Tests: pallet-xqvm `audit_programs_are_stored_and_fault_within_budget`, and the runtime's XQVM admission tests on every dispatch path. The weights follow-up above is unchanged. |
| QUIP-18 | `e143c45` | Fixed by removal. The quantum-pow pallet has no upgrade hook and no wipe.<br><br>Not taken: the refund of each miner deposit inside the wipe. The wipe had no chain to run on. |
| QUIP-19 | `ca2dd1c` | Fixed. `pallet-xqvm` and the compute mempool now inherit one workspace xqvm dependency. That version keeps the underflow flag across `SCLR`. This is the long-term recommendation, and it removes the 0.4.0 verifier from the build. |
| QUIP-20 | `0cb20f8` | Acknowledged. After one `set_keys`, the previous key stays an active authority but has no provable owner, so an equivocation by that key cannot be reported. The slashing runbook records the limitation.<br><br>Not taken: the patch to `Historical::prove` in the fork's historical session pallet. Quip kept the pallet equal to upstream, as for QUIP-05. The 64-slot key cutoff for QUIP-31 limits when a key change can happen, but it does not close this case. |
| QUIP-21 | `4c3e455` | Fixed as recommended. `generate_key_ownership_proof` reads the requested slot and returns `None` when the slot is at or after the start of the next epoch. The BABE client then retries at the best block and gets a proof for the correct session. The handover test runs in both runtimes. |
| QUIP-22 | `5951f38` | Fixed as recommended. `pallet_babe::Config::DisabledValidators` is `Session` in both runtimes. A validator that the session pallet disables can no longer author a BABE block in that session. |
| QUIP-26 | `49bfaee` | Fixed as recommended. The payout loop skips a share below the existential deposit and leaves that amount with the proposer. The order still closes. Compile-time assertions check that the minimum reward covers the smallest 32-way share. |
| QUIP-27 | `1919dc0`, `3a75994` | Fixed with the first option in the report. Expiry still processes at most eight orders per block. The oldest bucket gets a four-order share, and a scan cursor serves later due buckets with the rest. One full bucket can no longer block later buckets.<br><br>Remaining: a sustained backlog larger than eight orders per block still delays settlement. The README states that no fixed completion time exists in that case. |
| QUIP-28 | `b20c955` | Fixed as recommended. An open order accepts at most 32 distinct solvers, and an admitted solver can still improve its submission. Expiry and both close paths delete the solution payloads. The retention sweep for QUIP-30 deletes the remaining records. |
| QUIP-29 | `b93a842`, `1807c46`, `4c099b9` | Fixed as recommended. `register_solver` reserves one existential deposit, and `deregister_solver` refunds it. The five settlement tests that the report names have updated balance expectations. |
| QUIP-30 | `00d1d49` | Fixed for closed orders. A bounded sweep deletes each closed order and all its records after 28 eras of blocks. The sweep processes at most eight orders per block, and order identifiers are never reused.<br><br>Remaining: an expired order that nobody settles or reclaims keeps its records and its escrow. The sweep does not delete it, because deletion would strand the reward. |
| QUIP-31 | `5d39f7a`, `3bd62d1`, `b9fc8ac` | Mitigated. The fork pin moved to a revision where epoch rotation consumes the active VRF segment, which is the inclusive segment fix. The runtime rejects `set_keys` and `purge_keys` in the last 64 BABE slots of each epoch. The council call policy rejects `Babe::plan_config_change`, because the cutoff depends on the genesis BABE configuration.<br><br>Not done yet: the one-session key commitment delay, which the report requires before the key-grinding window counts as closed. QUI-2352 tracks that change, and it is outside runtime 120. Until then a probabilistic tail stays open, and the README gives the bound. |

## Related change

The remediation also closes residual risk R13 from section 2.5 of the report,
which is not a numbered finding. Commit `5f9b5a0` sets the GRANDPA
`SetIdSessionEntries` value to 181.

## Open work before a release

The remediation branch is not a release. The fix review lists these
prerequisites:

1. Publish an xqvm release that contains `xquad` !242. Replace the
   git pin, and run the signed `store_program` regression tests again.
   Disposition on the reconciled line: the git pin is replaced by the
   crates.io release `xqvm =0.7.1`, and the signed regressions run again on
   it (pallet-xqvm's audit-program tests and the runtime's admission tests).
   They no longer test a store-time refusal: since QUI-2516 the programs are
   stored and fault at `execute` within budget (see QUIP-02 and QUIP-17).
2. Tag or release the polkadot-sdk fork stack that contains the commission guard
   and the BABE segment fix, and replace the git revision pin.
3. Calibrate the weights on the reference machine, and add a release gate that
   fails on `UNMEASURED` markers. QUI-2353 tracks this work.
4. Ship the one-session key commitment delay for QUIP-31. QUI-2352 tracks this
   work.
5. Review the QUIP-26 payout skip again if the production payout floor changes.
6. Set the mainnet and relaunch-testnet launch constants for QUIP-01. The preset
   export refuses to run until they are set.
