# Legacy Ethereum transactions must be EIP-155-protected for this chain (relaunch, unreleased)

Owner decision, 2026-12-27. Details are in `docs/eth-transact.md`.

- **Unprotected legacy transactions** (`v` = 27/28, no chain id) are refused at submission. The runtime
  refuses them with `Invalid(Call)` whichever path they arrive by:
  - `author_submitExtrinsic`;
  - eth-rpc with `--allow-unprotected-txs`.
  With eth-rpc's default settings, eth-rpc refuses them first, with its own RPC error.
- **Foreign chain ids:** so is a legacy transaction signed for another chain id. Sign for this chain's id
  (`eth_chainId`: 20033 testnet, 20049 mainnet).
- **No deployments through unprotected transactions:** keyless "Nick's method" deployments (the Arachnid
  CREATE2 deployer, ERC-1820, EIP-2470's SingletonFactory) can't be made on this chain.
  - CreateX is to be placed at genesis as the deterministic deployer (a separate change).
- **Typed transactions** (EIP-2930, EIP-1559, EIP-7702) are unaffected.
