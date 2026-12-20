# Accounts that have signed are never reaped: GregoAI 010 (QUI-2810, unreleased)

Status: **unreleased.** Part of the October 2026 GregoAI remediation. The
runtime change needs the SDK fork at `7323f72e8ac` or later for EVM payments to
emptied accounts (see below).

## What was wrong

Reaping an account deleted its nonce. Once the address was funded again, its
nonce restarted at 0 and anyone could resubmit its old signed transactions in
order: re-pay old recipients, restore a revoked proxy, or replay a
single-signatory multisig call. Ethereum transactions are immortal, so the
nonce is their only same-chain replay guard; immortal native extrinsics had the
same exposure, and mortal ones inside their era.

## What changes

- **An account that has signed a transaction is never reaped.** Its first
  signed transaction (native or Ethereum) adds a permanent provider reference.
  The `System::Account` record (an 80-byte key and an 80-byte value) and its
  nonce stay forever, even at zero balance, so old transactions are refused as
  `Stale`. Dust below the existential deposit is still burned.
- **`transfer_all(keep_alive: false)` still empties the balance**, but the
  account record stays. An account that holds consumer references (session
  keys, proxies, held deposits) can now sweep its free balance to 0.
- **Ethereum unused-gas refunds stay on the account.** After an Ethereum
  `transfer_all`, a refund of at least the existential deposit now lands on the
  kept account (before, the sweep reaped it and the refund was skipped). A
  smaller refund cannot be credited to an empty account, so it is added to the
  fee and burned, as before.
- **EVM payments to an emptied account work as before.** With the SDK fork,
  pallet-revive tops up a recipient whose free balance plus the payment would
  stay below the existential deposit, exactly as it tops up an account that
  does not exist: the payer also pays the existential deposit. A payment of at
  least the existential deposit to an emptied account carries no top-up.
- Accounts that never sign (keyless deployers, pure proxies, multisig accounts)
  are unaffected and can still be reaped.
- Fees are unchanged. No transaction extension, `transaction_version`, signer
  or metadata change; no migration.

## Rules for operators and governance

- **Fresh genesis only.** The pin is taken when an account's nonce becomes 1.
  Ship this runtime only with the testnet reset and the mainnet launch, never
  by `set_code` onto a live chain: accounts there that have already signed
  (nonce 1 or more) would never be pinned.
- **Governance must not `dispatch_as` a keyed account that has never signed.**
  A Root or council `utility::dispatch_as(Signed(member), <revive deploy>)` for
  a Foundation member that has never signed (directly or through a proxy added
  by a motion) raises its nonce without a signature, so that member is never
  pinned and its transactions stay replayable after a sweep. Deploy through
  `ReviveRootDeployer` instead. If it happens anyway, it cannot be repaired:
  that account must never be reaped (keep its free balance at or above the
  existential deposit, or keep a deposit reserved, for example its revive
  mapping), or its key must be retired for a fresh one, which is pinned at its
  first signature.
