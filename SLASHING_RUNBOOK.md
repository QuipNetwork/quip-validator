# W3 slashing operations

This work introduces automatic BABE/GRANDPA equivocation reports and a bounded
council discretionary slash route. It is merged and reviewed, but runtime
versions and release activation are owned by the integration release (W6), so
mainnet deployment still waits on the gates listed at the end of this document.

## What a report does

Nodes generate a historical key-ownership proof and submit unsigned equivocation
evidence through the consensus runtime APIs. The runtime checks actual hybrid
signatures and records accepted evidence in `Offences::Reports`. Staking uses
its stored exposure for the offence era; the zero exposure carried by
`DefaultExposureOf` in a membership proof is an identification compatibility
value, not the amount at risk.

`ReportLongevity = 432000` is transaction-pool validity/revalidation in blocks.
It does not guarantee that a proof remains actionable for that period. Historical
roots, bonded-era retention, and the report acceptance policy determine that.

`SlashDeferDuration` is fixed at 27 eras. The SDK schedules for
`offence_era + 28`, not 27 eras after the report. Reporters near that deadline
leave less time for appeal. Changing deferral while entries are pending also
changes the SDK's unlocking-chunk eligibility calculation at application time;
do not turn it into a mutable parameter.

The effective report-age window is **27 eras**: offences as old as
`active_era - 27` may still be reported. Calling it a 28-era reporting window is
incorrect; the 28th-era report is rejected. The oldest bonded era at age 28
would target a queue already processed at the
start of the current era. W3 uses one predicate for API preflight and the
authoritative offence-reporting guard. The latter runs before the historical
filter or any deduplication or maximum/span accounting is written. The effective
deadline is before the application era starts. APIs refuse age-28 submissions
with `None`; direct signed/unsigned report calls cannot bypass the reporter guard.

SDK `check_evidence` checks proof ownership and deduplication, not this age bound.
A direct report can therefore occupy pool space, and a report submitted at age 27
can cross the boundary before inclusion. `Some(())` confirms submission only.
Dispatch of a late report fails with the SDK consensus pallet's generic
`DuplicateOffenceReport` error, which also covers reporter rejection; it does not
prove an earlier report exists. No slash state is written on rejection.

## Current-session key ownership

BABE reports for the current session must bind the signing key to its active
validator. `ActiveBabeKeyOwner` checks the key's position in BABE's authority list
against the corresponding session validator after verifying the membership
proof. Changing `NextKeys` cannot redirect that report to the new key holder.
A replacement key that is not yet active is also rejected. The check runs during
unsigned-pool validation and dispatch; past-session proofs still use the stored
historical root unchanged.

The analogous GRANDPA current-session exposure remains open and is explicitly
accepted for this launch: GRANDPA still uses `Historical` without this wrapper.
If an active GRANDPA key is released and registered by another validator before
rotation, a current-session proof can identify the new holder and queue the slash
against that holder. The test
`accepted_grandpa_current_session_key_reassignment_remains_unwrapped` records this
scope limit. The BABE fix does not close QUIP-05/20's historical-key limitations
or extend the report-age window described above.

## Council discretionary slash

`SlashPolicy::discretionary_slash(stash, era, fraction)` checks active-era
bounds and nonzero stored exposure. A conservative additive fraction budget
counts accepted motions per stash over the configured window. It includes
cancelled slashes and retains the maximum supported history, so increasing the
window does not forget older motions. Parameters cannot raise the immutable
runtime ceiling or shorten the window below the bonding duration.

No single council motion can exceed the **configured** cumulative limit for any
stash within the rolling window (default 4%, never above the immutable 10%
ceiling), and no single dispatch can exceed the configured per-dispatch limit
(default 1%, never above the immutable 5% ceiling). Raising a configured limit
is a council decision within those ceilings; raising a ceiling requires a
runtime code upgrade.

The per-dispatch limit (`MaxDiscretionarySlashPerMotion`) defaults to 1% and can be set within 0.1%–5%. The
cumulative limit defaults to 4% and can be set within 1%–10%; it must be at least
the per-dispatch limit. The window defaults to 30 eras and may be increased to 84.
The default follows `BondingDuration`: the pallet requires `window >= BondingDuration`.
This is a storage default, so the change from 28 to 30 adds no genesis write and
does not rewrite an explicitly stored window; runtime 120 uses fresh genesis.
History is retained for 84 eras even when the selected window is shorter.
Each stash has a bounded vector with at most one entry per era. Entries outside
the configured window stop counting toward the budget; entries older than 84
eras are pruned on the next successful slash. Inactive stash keys are not swept.
`set_limits` changes all three values atomically within those rails. The
per-dispatch limit is checked on each `discretionary_slash` dispatch; a council
proposal batching several such calls still shares the per-stash cumulative
budget. Do not interpret the 1% default as a separate aggregate cap on an
arbitrary batch.

With the default settings, four successful 1% dispatches for one stash consume
its 4% budget, including when batched into one proposal; a fifth is rejected.
Each must independently increase staking's slash maximum: repeating the same
fraction for the same offence era can be a no-op and is rolled back instead.
Council can raise configured limits through `set_limits` within the 5% per-dispatch
and 10% cumulative hard ceilings. Changing those ceilings requires new runtime code.

A `SlashScheduled` event includes remaining budget and means a new staking queue
entry contains a positive validator or nominator amount. It does not mean funds
have already been burned. The call is rolled back unless it adds a non-zero queue
entry. A repeat on another era of an already-slashed span can add a zero-value
entry; that call is refused without emitting `SlashScheduled` or charging budget.

Direct `Staking::manual_slash` is Root-only. The council Root-dispatch entry point
rejects it, including nested Utility, Proxy, and Multisig calls. Root remains available to runtime
upgrade logic. Automatic consensus fractions are independent of the council
budget and may reach 100% of the relevant exposure.

The Root-dispatch deny-list rejects `Staking::manual_slash` and
`System::{set_storage,kill_storage,kill_prefix}` at every inspected depth.
Depth above eight produces `RootCallTooDeep`; more than 256 inspected calls
produces `RootCallTooLarge`. Policy-denied leaves produce `RootCallDenied`.
Presets, node wiring, and the governance matrix have no raw-storage dependency.

Changing these hard limits requires a **runtime code upgrade**. Governance is
expected to use a **spec-versioned** upgrade; the explicitly allowed emergency
paths (`set_code_without_checks`, `authorize_upgrade_without_checks`) do not
enforce a version bump, and using them for parameter changes is a process
violation, not a supported route.

The unchecked upgrade path is reserved for emergency halt/recovery; using it
to change a capped parameter is an incident. If no version increase is supplied,
the audit trail shows an unchecked code swap with no spec bump, and migration
hooks can be skipped. The filter enforces a code-change boundary; the versioning
and emergency-use requirements are governance policy.

## Appeal, application, and removal

1. Inspect `Staking::UnappliedSlashes[application_era]`, not the offence-era key.
   Here `application_era = offence_era + SlashDeferDuration + 1 = offence_era + 28`.
2. Council 2/3 submits `ValidatorAdmission::dispatch_as_root` containing
   `Staking::cancel_deferred_slash(application_era, indices)` before that era
   starts. Indices must be nonempty, unique, sorted, and refer to the current
   queue. Earlier cancellations shift later positions; inspect the queue again.
3. Cancellation removes pending entries. It does not undo applied slashes,
   restore maximum/span accounting, remove offence deduplication, or refund the
   discretionary budget. Re-reporting the same offence does not recreate it.
4. At the application era, confirm the queue was consumed and inspect staking
   slash events and issuance. `Slash = ()` burns the residual slashed imbalance;
   reporter rewards, if configured, are paid from that imbalance first.
5. A slash does **not** revoke admission or chill the validator in this SDK.
   Ejection is a two-call council motion using `Utility::batch_all` with the
   council origin: first `ValidatorAdmission::remove(stash)`, then
   `ValidatorAdmission::dispatch_as_root(Staking::force_new_era())`.
   Removal requires the council origin, so do not put the entire batch inside
   Root dispatch. Check the Root-dispatch receipt as well as batch success.
   Removal excludes the stash from future elections and invalidates any active
   election snapshot and queued solution. With eras running, a replacement round
   starts immediately. Forcing an era requests that transition and does not
   immediately disable BABE authoring.

   **`remove` alone is not an ejection.** It blocks *new* elections; a validator
   already present in an already-planned era keeps its place until that era ends
   (up to six sessions on mainnet). The batched `force_new_era` is what bounds
   the ejection to the current era, which is why both calls stay in one batch
   rather than being submitted as two separate motions.

   One side effect to know: if the multi-block election is in a manager-set
   `Emergency` phase, a removal rotates and restarts the round, which ends that
   Emergency. Do not use a removal motion to clear `Emergency`; use
   `ForceSetPhase` deliberately instead.

   If removal lands in the last block before the planning deadline, the fresh
   snapshot is not ready at that rotation. Planning defers by one session under
   normal block/session progression: the current era continues with its
   already-planned validators, and `ForceNew` stays pending until the fresh
   election succeeds. The new era may therefore start one session later. This
   bounded retry is expected and does not mean the ejection motion failed.
   Confirm the stash is absent from `ValidatorAdmission::Approved`, then check
   the new era's exposures and `Session::Validators` after activation to confirm
   it was excluded. An already-planned session can still contain the stash.

   `force_unstake` is separate: it removes staking state immediately, not a
   monetary penalty, and can affect a pending slash's ability to collect funds.

BABE uses the session's disabled-validator set. When offence handling disables
an author, BABE rejects that author's later blocks for the rest of the session;
its assigned slots remain empty. The session's bounded disabling policy still
applies (a two-validator set has no disabling budget), so inspect
`Session::DisabledValidators` rather than assuming every report disables its
offender. Removal from admission affects subsequent elections.

## Launch operations

Before exporting either new network, provision its intended launch instant in
Unix seconds: `MAINNET_LAUNCH_AT` in the runtime source, or `launch_at` in
`runtime/src/relaunch-inputs.toml` (and its byte-identical copy in
`runtime-testnet/src/`) for the testnet relaunch. Both remain unset until the
owner supplies them, and the corresponding presets refuse export with a named
reason. This
does not add a runnable mainnet or relaunch chain alias.

The instant must match the intended launch: an earlier value backfills the
emission pots and overpays era one by the elapsed span; a later value prevents
authoring until that time. The timestamp inherent enforces
`now_ms / 1000 >= start_at` before staking anchors its first era. A launch slip
requires rebuilding the Wasm, regenerating the raw spec, and updating its hash
pin. The epoch is not a node CLI input. Dev, local, local3, rehearsal and the
existing live-testnet preset retain `start_at = None`.

A payout bot is required from launch (QUI-2065). Staking rewards are entitlements
until claimed, not immediate issuance. Claims expire after `HistoryDepth = 84`
eras; unclaimed rewards are never minted. Missing claims therefore reduce
realised APR below the 10M/year staking budget. Monitor outstanding claims and
alert before their retention deadline.

Also alert when an election is finalised through the on-chain fallback rather
than a queued multi-block election solution (W2, QUI-2065); a finalised epoch
alone does not show that the expected election pipeline operated.

The dedicated `SlashPolicy` pallet owns only slash policy and its budget ledger.
Deferral remains a compile-time constant because changing it with pending
slashes is unsafe. Quantum-pow reward and round-length settings remain in their
own pallet; they are not moved into this ledger.

## Disabled validators stop authoring (release note)

Hacken WP2 F-2026-20545. BABE now reads disabled validators from session
(`pallet_babe::Config::DisabledValidators = Session`; it was `()`, so the check
never fired). This is consensus-visible on any network that takes the upgrade:

- When an offence is reported, session's disabling strategy
  (`UpToLimitWithReEnablingDisablingStrategy`, factor 3) may disable the offender.
  At most `(n - 1) / 3` validators are disabled at once: none with 3 validators,
  one with 4 to 6, one with mainnet's 5.
- A disabled validator's own proposer panics in BABE `on_finalize`, so it
  produces no block for its slots until it is re-enabled or rotated out. Liveness
  drops by at most 1/n of slots for that period. Its blocks are not accepted by
  other nodes either.
- The live testnet keeps the old behaviour until the relaunch replaces it; a
  disabled validator there keeps authoring (accepted interim residual).

Pinned by `equivocating_validator_is_disabled_and_its_block_fails_in_on_finalize`
(`runtime/src/configs/slashing/tests.rs`).

## Release checks

Runtime 120 starts from fresh genesis. The genesis builder initializes
Offences' on-chain storage version to 1; the genesis tests also check the other
pallet versions and staking limits. Legacy upgrade migrations are removed for
this reset. Future in-place upgrades add migrations normally. Existing
pallet/call indices and signing versions remain unchanged by this reset.

Regenerate the new pallet's conservative initial weights and the admission
filter overhead on the serialized reference runner before release. Include the
handwritten `EquivocationWeights` delta for `ActiveBabeKeyOwner` explicitly:
`weights-staleness-check` cannot detect it, and the registered allowance is not
a measurement. Measure the extra current-session authority/validator reads and
comparison in both unsigned-pool validation and dispatch. Run the
runtime API evidence tests, deferred application/burn test, boundary regression,
council bypass tests, pallet budget tests, benchmark preflight, no_std build,
try-runtime checks, clippy, and workspace tests against the final design.

### Fully slashed validators and the election minimum (QUIP-10)

Only approved validators with staking intent, session keys and positive vote
weight count as election targets. A fully slashed validator is excluded from
both the target count and self-votes. The solver and fallback therefore agree.
If this leaves fewer winners than `MinimumValidatorCount`, staking keeps the
current era and emits `StakingElectionFailed`: the minimum is a safety floor.
Rebond the validator, or remove it from admission and admit a funded replacement.
This fix does not promise uninterrupted era progression at the minimum count.

### Stake changes between election snapshots (QUIP-03)

Voters use the round's saved target page. Chilling an intent between target and
voter collection does not silently remove its self-vote. If a saved target loses
all voting weight in that interval, `System::PostInherents` restarts the round
before the next `on_poll`; the replacement page excludes zero-weight targets.
The bounded checks and round cleanup register mandatory weight explicitly.
Their conservative allowance must be measured on the reference runner.

The `InvalidateAdmissionRound` success assertion follows the SDK control flow:
the Root `ForceRotateRound` operation succeeds and leaves the phase `Off`, so
`start()` succeeds; `ForceNone` skips the restart.

### Own bond below the minimum (QUI-2811)

A validator is an election target only while its own active bond is at least
`MinValidatorBond` (`AdmissionData::candidates()`). If a target falls below it
after its round has collected the target page, by a slash or a raised minimum,
`System::PostInherents` restarts the round without it, so at the voter snapshot
every target's own bond is at least the minimum. While a round holds a stash in
its target snapshot, `unbond` cannot take that stash below the minimum
(`BondLockedForElection`); a round stuck in `Emergency` keeps the hold until
governance resolves it.

At genesis `VALIDATOR_BOND` equals `MinValidatorBond` (2,000 QUIP), so **any
slash drops a validator from later elections until it tops up**. After a slash,
call `bond_extra` to bring the own bond back to at least the minimum before the
next election's target snapshot. Several validators slashed at once can leave
fewer winners than `MinimumValidatorCount`. Staking then keeps the current era
and emits `StakingElectionFailed`, as in QUIP-10; the current validators keep
validating, and eras resume once enough of them have topped up. Verified:
`pallet-staking`'s `try_trigger_new_era` returns no new era below
`MinimumValidatorCount` (fork `staking/src/pallet/impls.rs:666-689`), and
`real_babe_slash_excludes_zero_weight_and_rebond_restores_eras` holds the era
with 2 of 3 winners and resumes it after the top-up. Raising the minimum above
every validator's bond leaves no candidate: one restart, an empty target page
and an empty election (`raising_the_minimum_above_every_target_leaves_no_candidate`);
that the era is then kept the same way is inferred from the same staking path.

### Accepted key-purge limitation (QUIP-04)

QUIP-04 remains an Accepted Low. A validator may purge its session keys after
its election snapshot, and the saved solution can still export that winner.
There is no new purge-key call filter or export-time key check.

Reports against a validator for offences in the session in which it purged its
own keys fail until that session ends: `Historical` rebuilds the current-session
trie from `NextKeys`, which `purge_keys` deletes. A late resubmission using a proof
built before the purge succeeds after the session ends, but the stock client
builds proofs at detection time and does not resubmit. Late reports for later
sessions in the era may also fail while the copied historical root persists.
No funds move to an attacker; the slashing and disabling are avoided unless
someone resubmits. The accepted regression deliberately preserves this behavior.


### Genesis election accounting

The production session genesis builder runs staking's initial election through
`AdmissionElection`. Its provider and SDK solver register block weight even
though this work creates genesis off chain. The genesis adapter removes that
weight key after success or error, so genesis has a defined zero weight
independent of the candidate set or solver path. Block elections retain their
charges. The storage gate requires the exact legacy charge to disappear and
compares every other genesis key unchanged; it never recaptures the fixture.
The vendored live-testnet raw spec is not regenerated by this correction.

`Executive::initialize_block` enters `System::initialize`, which removes the
previous block-weight key. The three-seed block-one import control proves this
makes genesis weight inert: absent, exact legacy and arbitrary larger seed
weights produce the same imported state root and subsequent election charges.
This proves inertness during block execution, not that the genesis cleanup is
needed. The evidence for key absence is the storage gate's `!contains_key`
assertion and
`production_genesis_election_has_zero_weight_but_block_elections_charge`, which
checks empty and funded production genesis plus success and error paths. The
genesis fixture specifically requires key absence, rather than encoded zero
bytes, because those are different storage states.

The audit admission read bounds and the zero-weight snapshot guard are
conservative, unmeasured allowances. Measure the 64-candidate provider reads,
target-page check and restart cleanup on the reference runner before release;
these handwritten weights are not covered by the automatic staleness warning.
