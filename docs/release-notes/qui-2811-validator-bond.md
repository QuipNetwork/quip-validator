# Validator bond at risk: GregoAI 011 (QUI-2811, unreleased)

Status: **unreleased.** Part of the October 2026 GregoAI remediation. The
runtime changes need the SDK fork at `399bbd98f5f` or later.

## What changes for validators and operators

- **Keep your own bond at the minimum.** A validator is an election target only
  while its own active bond is at least `MinValidatorBond` (2,000 QUIP on the
  new networks, which is also the genesis bond). Any slash therefore drops it
  from later elections until it calls `bond_extra`. Top up before the next
  election's target snapshot. If several validators are below the minimum at
  once and fewer than `MinimumValidatorCount` remain, the chain keeps the
  current era and emits `StakingElectionFailed` until enough have topped up.
  See `SLASHING_RUNBOOK.md`, "Own bond below the minimum (QUI-2811)".
- **No unbonding below the minimum during an election.** While a round holds a
  stash in its target snapshot, `unbond` (and `chill` followed by `unbond`, in
  any batch) cannot take its bond below `MinValidatorBond`; it fails with
  `BondLockedForElection`. The hold ends when the round rotates. A round stuck
  in `Emergency` keeps every snapshotted target held until governance resolves
  it.
- **A validator's own stake survives backer truncation.** With more than 64
  backers, a winner's support keeps its own self-vote at its full stake; the
  64 slots are filled around it. The election verifier rejects a solution that
  drops it (`SelfVoteMissing`).
- **`unbond` costs slightly more.** Its declared weight now includes the hold's
  check (four reads and one target page of proof).

## What changes for clients

Two error variants are appended to metadata; no existing index changes:
- `Staking::BondLockedForElection` (index 35);
- the multi-block verifier's `FeasibilityError::SelfVoteMissing` (index 11),
  reported in its `VerificationFailed` event.
