# CreateX at genesis: open EVM deployment (relaunch, unreleased)

Owner decision 2026-12-27: CreateX at relaunch.

**What changes**
- **CreateX is at its canonical address, `0xba5Ed099633D3B313e4D5F7bdc1305d3c28ba5Ed`, from genesis.**
  - It's CreateX's deployed runtime bytecode (11,838 B), the same bytes as on Ethereum mainnet and Optimism.
  - Its keccak256 is `0xbd8a7ea8cfca7b4e5f5041d7d4b17bc317c5ce42cfbc42066a00cf26b43eb53f`, the runtime code
    hash CreateX's current README publishes. The v1.0.0 tag rebuilds the same bytes from its creation code, whose
    keccak is CreateX's published creation hash (`contracts/createx/README.md`). Check it with `eth_getCode` and
    keccak256 before relying on it.
  - The account starts at nonce 1, like any contract revive creates.
- **Anyone can deploy EVM code.** CreateX `CREATE`s, `CREATE2`s and `CREATE3`s whatever init code its caller
  passes, and a nested EVM `CREATE` takes no origin check.
  - Top-level instantiation (`instantiate`, `instantiate_with_code`, an `eth_transact` with no `to`) and PVM
    code (`upload_code`) stay limited to Root and the Foundation (`ReviveDeployOrigin`).
  - The memory budget covers EVM contracts through `REVIVE_SIGMA`, an empirical allowance: the worst of the
    adversarial EVM shapes the census measures, plus 25 %. It isn't a proven bound on every contract, and a shape
    found above it means a re-measure and re-pin. The earlier rule that a contract which creates caller-supplied
    code must never be deployed is retired.
- **Addresses match other chains** for the same deployer, salt and init code. `deployCreate2` and
  `deployCreate3` land where CreateX's `computeCreate2Address` and `computeCreate3Address` predict, and a
  revive-created CREATE3 proxy creates its child at nonce 1, as CreateX assumes.
  - Salts with cross-chain redeploy protection mix in `block.chainid` (20033 testnet, 20049 mainnet), so
    they give chain-specific addresses, as intended.

**For dapp developers**
- **Use CreateX for deterministic deployments.** Keyless "Nick's method" deployments, such as the Arachnid
  CREATE2 deployer, can't be made on this chain, because the runtime refuses unprotected legacy transactions.
- **Don't rely on CreateX's generated salt for unpredictability.** When no salt is given, CreateX mixes
  `block.prevrandao` into its pseudo-random salt. Revive returns a constant there, so that salt is more
  predictable than on Ethereum. Pass your own salt.
- **Don't delegate an account to CreateX with EIP-7702.** CreateX's immutable `_SELF` is always the canonical
  address. A delegated account would predict CreateX's addresses rather than its own, and after a
  deploy-and-initialise call it would refund an amount equal to CreateX's balance out of its own.
- **Ether sent to CreateX can be taken by anyone.** A deploy-and-initialise call refunds CreateX's whole
  balance to the caller's `refundAddress`, as on every other chain.

**For chain-spec authors**
- **Every genesis built through the runtime carries CreateX** (`build_state`, the path every preset and generated
  spec takes). A hand-written raw spec bypasses it, as it does `:heappages`, so generate relaunch specs through
  the runtime.
- **A genesis config can't put anything else at CreateX's address.** The build fails with a named error for
  other code there, a balance-only or nonce-only entry, the code with a balance, storage or another nonce,
  a second entry, a `balances` entry for CreateX's account, or that account in revive's `mappedAccounts`. An
  identical entry is accepted.
- **Every genesis contract holds its own code reference, with no deposit.** Revive's genesis stores a placed
  contract's code with no reference for the contract itself (refcount 0) and a recorded deposit it never holds.
  An EIP-7702 delegation to the contract followed by its clearing would then delete the code, and refund that
  deposit out of other uploaders' held deposits.
  - `build_state` gives the code one reference per contract, deposit 0 and revive's pallet account as owner,
    as a Root upload stores it.
  - It rewrites revive's `CodeInfoOf` through a mirror of a private SDK layout, and fails the build if the value
    isn't what revive's genesis writes. **Re-read it at every SDK repin.** A fork fix of revive's genesis
    replaces it, with the same genesis bytes.
- **Genesis issuance grows by one existential deposit.** Revive's genesis mints the ED into each account it
  creates: its own pallet account, and now CreateX's. Total issuance is the allocations plus two EDs.

**What doesn't change**
- **The live testnet.** Its pinned raw spec is untouched. CreateX reaches the relaunch genesis only.
- **Weights.** CreateX runs as ordinary EVM code, priced by revive's weights like any other contract.
