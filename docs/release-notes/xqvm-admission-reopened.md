# XQVM program admission reopens (runtime 122, unreleased)

Status: **unreleased.** Part of the reconciled audit line (spec 122 /
transaction 8, a relaunch from fresh genesis).

## What was paused

Runtime 121 (main, `e40cfba`) refused `Xqvm.store_program` in the base call
filter on every dispatch path, pending a verifier update. Stored programs
could still execute, and no signed account could store a new one.

## Why it can reopen

Admission no longer depends on the full checker, whose analysis cost the
audits reported. On the reconciled line:

- **`store_program` runs a bounded structural gate** (QUI-2516, W1-001): the
  decode, the canonical-bytes check, the block and loop-depth bounds, and the
  `LoopNestingPhase` and `JumpSpanPhase` passes (W1-011). It runs no
  register or stack analysis (W1-014), so its cost does not grow with the
  shapes that QUIP-02, QUIP-16 and QUIP-17 reported.
- **The VM bounds every run** at `execute`: the caller's step budget, a
  1 MiB memory cap per run freed on drop (W1-002), and the stack. The audit
  programs that reach a fault (QUIP-02's all-register cycle, both QUIP-17
  cycles, W1-003's register meet, W1-014's dead-block write, QUIP-16's live
  read) are stored and fault there, the caller paying; QUIP-16's dead read
  is never reached and runs to `HALT`.
- **xqvm 0.7.1** reads the operands of `EQUALITY`, `ATLEAST` and `ATLEASTW` in
  place instead of making heap copies the memory budget did not see.
- **The decode limits** (QUI-2790): an extrinsic's call decodes within
  `MAX_CALL_SIZE` and is charged at its decoded size, so no wrapper carries
  an oversized program past the pool or block import.

## What changes for users

- Any funded signed account can store a program again, on every path (plain
  signed, utility batches and wrappers, proxy, multisig, Revive's Ethereum
  dispatch, block application), against the program deposit.
- An invalid or over-limit program is refused with its own error
  (`InvalidBytecode`, `LoopNestingTooDeep`, `TooManyBlocks`,
  `VerifierJumpAcrossLoopBoundary`, ...), not `system.CallFiltered`.
- A program whose faults the old checker caught at store is now stored and
  faults at `execute` with a VM error (`VmStackUnderflow`, `VmUnsetRegister`,
  ...), within the step limit the caller paid for.
- The base call filter keeps only the session-key cutoff.

The runtime's XQVM admission tests pin all of the above on every dispatch
path the pause covered.
