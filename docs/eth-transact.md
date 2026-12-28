# Ethereum transactions (`eth_transact`): what the runtime admits

`EthExtraImpl` (`runtime{,-testnet}/src/lib.rs`) runs on every `eth_transact`, in pool validation, block
building and block import, before revive decodes the payload. It refuses with `Invalid(Call)` (the payload
cap uses `Custom(1)`):

- a payload over `MAX_ETH_TRANSACT_PAYLOAD` (1,245,184 B);
- a payload that is not exactly its transaction's envelope (`eth_payload_not_exact`): trailing bytes, extra or
  unreadable items in any list, a short list header, or a list where a string belongs;
- a legacy transaction that is not EIP-155-protected for this chain (`legacy_chain_id_refused`, below);
- an EIP-7702 transaction that breaks the authorization rules (`authorization_list_refused`;
  [eip7702.md](eip7702.md)).

## Legacy transactions must be EIP-155-protected for this chain

**Owner decision, 2026-12-27.**

- **The rule:** a legacy transaction's `v` must be exactly `chain_id × 2 + 35` or `chain_id × 2 + 36`, for this
  chain's id (`eth_chainId`: 20033 testnet, 20049 mainnet).
- **Unprotected transactions are refused:** `v` = 27 or 28, signed without a chain id.
  - Revive itself admits them, for keyless "Nick's method" deployments.
  - But an unprotected transaction signed for any EVM chain would replay here at a matching nonce. That's
    the same reason an EIP-7702 authorization with chain id 0 is refused.
- **Deployments that rely on an unprotected transaction can't be made on this chain.** These are the keyless
  "Nick's method" deployments, such as the Arachnid CREATE2 deployer at `0x4e59b448…`, the ERC-1820 registry and
  EIP-2470's SingletonFactory.
  - The rule is about the signed transaction's format, not about who holds a key: the same deployment signed
    as an EIP-155 transaction for this chain is admitted.
  - CreateX, placed at genesis at its canonical address, is the deterministic deployer
    (`docs/release-notes/createx-at-genesis.md`).
- **eth-rpc's `--allow-unprotected-txs` flag doesn't make these transactions valid here.**
  - With eth-rpc's default settings, eth-rpc refuses an unprotected transaction itself, before the runtime
    sees it, with its own RPC error.
  - With the flag set, eth-rpc forwards it, and the runtime refuses it with `Invalid(Call)`.
  - Through `author_submitExtrinsic` the runtime refuses it the same way.
- **Foreign chain ids:** a legacy transaction signed for another chain id is refused at the same point.
  Revive would refuse it as well, since it derives the chain id from `v` and compares it with its own.
- **Typed transactions** (EIP-2930, EIP-1559, EIP-7702) carry the chain id in a field, and revive refuses a
  missing or foreign one.

Test (both runtimes): `tests::signed_accounts::a_legacy_transaction_must_be_protected_for_this_chain`.
- `v` = 27 and 28 are refused, and so is a foreign chain id. This chain's id is admitted and applies.
- The NC through revive's own conversion shows the unprotected transaction applying.
