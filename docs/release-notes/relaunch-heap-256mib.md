# Runtime heap 256 MiB at relaunch (`:heappages` = 4096) (relaunch, unreleased)

Owner decision R2, 2026-12-27.

**What changes**
- **The relaunch runtime runs on a 256 MiB heap,** 4,096 pages, up from the executor's default of 128 MiB.
  - Its genesis writes the size to `:heappages`, from one constant, `RUNTIME_HEAP_PAGES`, in the runtime's genesis
    build.
  - This makes room for contract execution in the memory budget: revive's own term next to the existing ones.
- **On-chain execution follows `:heappages` whatever the node's flags say.** That covers block authoring and block
  import, and import runs on twice the heap. Validators need nothing.

**For governance and upgrades**
- **This runtime assumes `:heappages` = 4096.** Its importer budget (167 MiB of terms plus the 25 % floor) fits
  only the 256 MiB heap.
  - It reaches a chain through a genesis built by this runtime, which writes the key.
  - It must not be applied as an upgrade to a chain without the key, such as the current live testnet, unless
    the same upgrade also sets `:heappages` to 4096.
- **Root must not lower `:heappages`** with `System::set_heap_pages` while this runtime is live.

**For RPC and eth-rpc operators**
- **The node now defaults its off-chain heap to 4,096 pages.** Off-chain calls (`state_call`, eth-rpc's
  `eth_call`/`eth_estimateGas` dry runs, offchain workers, the transaction pool) don't read `:heappages`, so
  without this a contract call that fits a block could fail its dry run.
- **On-chain calls still fall back to the executor's default.** That fallback applies only on a chain without
  `:heappages`; the relaunch chain sets it.
- **An explicit `--default-heap-pages` replaces both defaults, but never overrides `:heappages`.** A chain's key
  always wins for on-chain calls.
  - Leave the flag unset, especially for nodes on the current live testnet, whose spec has no key and whose
    nodes all use the executor's default.
  - On the relaunch chain, a value below 4096 makes dry runs of large contract calls fail on your node only.
- **Memory:** the larger heap reserves address space per runtime instance. Physical memory is committed only
  as a call touches it, so resident memory follows what the calls use (plan §3.5a of the CreateX unit).
