# EIP-7702 (type 4) transactions enabled, one authorization, chain id pinned (relaunch, unreleased)

Owner decision, 2026-12-27. Details and reasons are in `docs/eip7702.md`.

## What changes for users and wallets

- **Type-4 (EIP-7702) `eth_transact` is accepted with exactly one authorization.** An ECDSA account can
  delegate its address to any contract and revoke the delegation (address 0).
- **Refused at submission, with `Invalid(Call)`:**
  - two or more authorizations;
  - an authorization with chain id 0 (Ethereum's "any chain");
  - an authorization with another chain's id, or a zero-padded form of ours;
  - a revocation (address 0) at nonce 0. There's nothing to revoke on a never-used account; revoke at
    nonce ≥ 1;
  - a malformed authorization list, including trailing bytes after the last entry.

  Sign authorizations for this chain's id (`eth_chainId`: 20033 testnet, 20049 mainnet), never 0.
- **Gas estimates don't apply these rules.** `eth_estimateGas`/`eth_call` can return a result for a
  transaction the node then refuses, and an estimate with a foreign-chain authorization silently runs
  without the delegation. The error on submission is a bare `{"code":1010,"message":"Invalid
  Transaction"}`, with no reason given (the same as for an unpayable fee). Resubmitting the same bytes gets
  `1013 Transaction Already Imported`.
- **Each delegated account keeps a permanent deposit of 0.20125 QUIP** at today's storage prices
  (`StorageDepositPerItem` 0.2 QUIP + `StorageDepositPerByte` 10 µQUIP × the 125-byte account entry).
  - It's charged to whoever submits the delegation (the account itself, or a relayer) and held on the
    delegated account.
  - **It stays held after a revocation, but who funds it can change.** The same submitter settles only
    the difference. A different submitter relaying the next authorization pays the full deposit, and the
    previous payer is refunded in full.
  - While a delegation is active, the hold also includes a share of the target's code deposit, which
    is released on revocation.
- **A relayer can delegate a never-used account.** An account's own first transaction can also carry
  its own authorization, at nonce 1.
- **Replay protection is per chain.** An authorization can't be replayed on this chain once its nonce is
  used. Another chain or fork that shares this chain id can't tell it apart, the same as for any signed
  transaction.
- **A delegated account's nonce can be raised by anyone** who calls it while its code runs `CREATE`.
  That makes its pending signed transactions stale. Ethereum behaves the same way.

## What changes for operators and governance

- Nothing to configure. The rules are in the runtime and apply in pool validation, block building and
  import.
- **Governance:** every Foundation-deployed contract is reviewed as if anyone holds an instance of it
  through EIP-7702, with the constructor not run, in any storage state that deployed code can write. A
  delegated account keeps its storage across revocations and re-delegations, so earlier targets with
  other layouts may have written it.
  - Storage guards set by a constructor (an owner, an `initialized` flag) don't protect a delegated
    instance, and a `CREATE` whose inputs come from storage counts as caller-supplied.
  - Code constants and immutables still guard. Immutables are shared by every instance and can't mark
    one as initialized.
  - `address(this) == <immutable SELF>` refuses every delegated instance.
  - Smart-account code must authenticate its initializer, because the relayer of a delegation could
    otherwise initialize it first.
- **Keep the storage deposit prices non-zero.** A delegated account is kept, and its old
  authorizations can't be replayed, only because its deposit stays held (`KeepSignedAccounts` doc).
  The runtime doesn't compile with either price at zero.
- Authorization weights are the SDK's (Parity's machine), like the rest of revive. The pre-genesis
  bench run measures them.
