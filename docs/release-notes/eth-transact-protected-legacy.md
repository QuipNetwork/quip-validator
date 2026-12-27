# Legacy Ethereum transactions must be EIP-155-protected for this chain (relaunch, unreleased)

Owner decision, 2026-12-27. Details are in `docs/eth-transact.md`.

- **Unprotected legacy transactions** (`v` = 27/28, no chain id) are refused at submission with
  `Invalid(Call)`, whichever path they arrive by: eth-rpc, even with `--allow-unprotected-txs`, or
  `author_submitExtrinsic`.
- **Foreign chain ids:** so is a legacy transaction signed for another chain id. Sign for this chain's id
  (`eth_chainId`: 20033 testnet, 20049 mainnet).
- **No keyless deployments:** "Nick's method" deployments (the Arachnid CREATE2 deployer, ERC-1820) can't
  be made on this chain. Use CreateX, which is placed at genesis.
- **Typed transactions** (EIP-2930, EIP-1559, EIP-7702) are unaffected.
