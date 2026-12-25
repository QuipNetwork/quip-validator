# Hybrid key derivation and hardening: QUIP HD v1 under pqhybridsign 0.2.0 (unreleased)

Status: **unreleased.** These changes come from the October 2026 audit
remediation: GregoAI audit work package 2, batch 1 (findings G-001, G-002 and
G-003), and CertiK's pqhybridsign findings QPA-01 to QPA-03. They change how
every phrase-derived hybrid key is computed. Read "Release blockers" before
shipping anything from here.

**What changed from the original batch.** GregoAI's batch derived both halves
of a hybrid key from one QUIP HD chain (`hybrid_leaf`). That derivation does
**not** ship. CertiK's pqhybridsign 0.2.0 replaced it with a split
derivation: QUIP HD v1 still gives the post-quantum seed, and the classical
half comes from the ordinary Substrate path. The record of that change is
`audits/October2026/grego/quip-validator-remediation.md`, and pqhybridsign's
own record is in that repository under `audits/October2026/grego/`.

## What changes for users

- **Phrase-derived keys change.** A phrase gives each hybrid key's two halves
  on separate paths from the root:
  - the **classical half** is the Substrate key of the same secret URI
    (sr25519 for H3/H4, ed25519 for H1/H2), exactly as `subkey` and
    polkadot.js derive it, so it can be an existing Polkadot account;
  - the **post-quantum half** is the QUIP HD v1 seed: the standard BIP39 seed
    (PBKDF2-HMAC-SHA512 over the NFKD phrase, salt `"mnemonic"` + NFKD
    passphrase, 2048 rounds), then hardened derivation along
    `m/0x514E'/<level>'/20049'/0'/<index>'`. The levels are `0x102` (H1),
    `0x202` (H2, the GRANDPA suite), `0x302` (H3) and `0x402` (H4, the BABE
    and transaction suite). They are provisional Quip assignments.

  The `///password` is both the Substrate password and the BIP39 passphrase.
  Neither half reveals the other or the root. The same phrase, and `//Alice`
  and the other development accounts, give different keys and accounts than
  before. A 32-byte `0x` seed without junctions is split by the library as
  before; a 64-byte `0x` seed is the two component seeds.
- **Existing testnet keystores stop matching.** A node keystore re-derives its
  keys from the stored phrase on every start, so a testnet validator upgraded
  to this binary would get `PublicKeyMismatch` and stop authoring. See L5
  below.
- **The browser and Python signers take no junctions.** They take a bare
  phrase (optionally `///password`) or a raw `0x` seed, and they accept only
  what the node accepts: no uppercase `0X`, no `///` after a `0x` seed, and no
  character outside the node's phrase class (tabs, no-break spaces, quotes,
  line breaks). An account derived with junctions (`//…`) can't be imported
  into the signers in this release. The SDK fork's `key inspect` has no hybrid
  scheme, so its seed for such a path is an sr25519 seed for a different
  account (follow-up QUI-2531). The signers also refuse an empty phrase, since
  they have no development phrase.

## Node and runtime (quip-validator)

- `insert-hybrid-key`:
  - never prints the SURI it rejects (G-001);
  - prompts for the SURI, without echo, when `--suri` is omitted;
  - strips a UTF-8 byte-order mark from a SURI file;
  - derives with the keystore password, as the keystore does on every start;
  - **refuses a SURI `///password` together with a keystore password.** Pass
    the bare phrase and the node's `--password`, `--password-filename` or
    `--password-interactive` instead.
- Genesis refuses a BABE or GRANDPA session key whose classical half is
  degenerate (G-002): the sr25519 identity, or a small-order ed25519 point. This
  covers the mainnet and relaunch inputs and the live testnet preset. It runs
  the SDK's own check, and the live testnet preset is byte-for-byte unchanged.
- The dev, local, local3 and rehearsal presets carry the new keys, and their
  genesis hashes change. The live testnet spec (`chain-specs/quip-testnet.json`)
  does not change.
- `transaction-crypto-core`:
  - a phrase gives the H4 component seeds as above;
  - secret URIs follow the SDK fork's grammar without junctions, and the
    signer accepts only junction-free inputs that the node accepts;
  - the envelope `verify` refuses an sr25519 identity public key (G-002);
  - errors carry no input.
- Operator tooling: `scripts/derive-operator-keys.sh` and the
  `derive_genesis_keys` example document the derivation. When the keystore has
  a password, derive the genesis material with `"<mnemonic>///<password>"` and
  insert the bare mnemonic with the node's password option. Two caveats:
  - `--password-filename` is read verbatim, including a trailing newline, and
    a SURI password cannot contain a newline, so `"<mnemonic>///<pw>"` never
    matches a password file that ends in one. Write the file with
    `printf '%s' "$pw" > file`, or use `--password` or
    `--password-interactive`.
  - The TX (stash) account comes from the BABE key derived with `///<pw>`.
    To control it from the browser or Python signer, enter
    `"<mnemonic>///<pw>"` there too; the bare mnemonic gives a different
    account.

## SDK fork (QuipNetwork/polkadot-sdk, `audit-october-2026`)

- `from_phrase` and `from_string`/`from_string_with_seed` for all four hybrid
  suites use the split derivation above. A pair's seed is the 64-byte
  component seeds. In a phrase SURI, hard junctions apply to the classical
  half as in Substrate and pick the QUIP HD index of the post-quantum half
  (a soft junction is refused): none is
  index 0, one canonical number below 2^31 is that index, and any other path
  (`//Alice`, `//01`, more than one junction) is the low 31 bits of the
  `blake2_256` of its junction chain codes. A password that is not in
  Unicode NFC is refused, by the node and the signers alike.
- On a raw `0x` root seed, a hard junction applies pqhybridsign's HKDF
  junction, replacing sr25519/ed25519 hierarchical derivation (G-003). Soft
  junctions are refused. `0X` is read as a phrase and refused, any `///` after
  a `0x` seed is refused, and an empty phrase still means the development
  phrase.
- Weak classical keys are refused (G-002): the suites admit keys through
  pqhybridsign 0.2.0's checks (the sr25519 identity for H3/H4; the small-order
  ed25519 encodings for H1/H2, with strict RFC 8032 Ed25519 since F-02), and
  the VRF verifies through pqhybridsign, which refuses the identity too.
- SURI parse errors carry no part of the input, in the hybrid pairs and in the
  `sc-cli` key commands.
- The BABE and GRANDPA `AuthorityPair` types forward `from_string_with_seed`
  to the inner hybrid pair. Otherwise `AuthorityPair::from_string("//Alice")`
  would silently differ from the inner pair.
- pqhybridsign is pinned by git revision to the release candidate until 0.2.0
  is published.

## pqhybridsign 0.2.0 (unpublished)

- The `mnemonic` feature: `pq_seed` (QUIP HD v1 for the post-quantum half),
  the Substrate sr25519 and ed25519 seeds, and the BIP39 root seed.
  `keypair_from_component_seeds` builds a key from the two seeds. GregoAI's
  `quip-hd` feature and `hybrid_leaf` are not in this release.
- Strict RFC 8032 Ed25519 verification (F-02): a consensus-rule change, so it
  ships only with a coordinated relaunch, never a rolling upgrade.

## npm `@quip-network/quip-signer` 0.2.0 (unpublished, breaking)

See `js/quip-signer/CHANGELOG.md`. Phrase keys move to the split derivation;
the secret-URI rules above apply; errors carry no input; `verifyEnvelope`
refuses the sr25519 identity.

## PyPI `quip-signer`, next release (breaking)

See `crates/transaction-crypto-py/CHANGELOG.md`. The changes are the same as
for npm. The version is the node release version.

## Release blockers

- **L5, testnet key rotation.** No testnet node may run this binary before a
  key-rotation plan exists. Upgraded validators would stop authoring, and
  signer users' phrase accounts move. A fresh mainnet genesis does not need the
  plan.
- **Relaunch only.** Strict Ed25519 (F-02) changes which signatures verify, so
  old and new binaries must not share a chain.
- **The node release is a breaking change**, and the PyPI wheel takes the same
  version.
- **`spec_version`** must be set at integration above the version main runs.
  `js/quip-signer/test/revive-fund-account.mjs` follows it through
  `scripts/regenerate-quip-hd-fixtures.sh`.
- **Publish pqhybridsign 0.2.0, then repin.** The validator workspace, the
  Python signer crate and the SDK fork all pin it by git revision.

## Follow-ups outside this batch

- **L1:** quip-miner still derives keys the old way.
- **L2:** xqsa's `quip-signer` version pin is stale.
- **L3:** record the QUIP HD algorithm levels in ethereum-sdk's registry.
- **L4:** update §9 and §10 of the external hybrid-signature specification.

QUI-2531 tracks a hybrid `key inspect` scheme in the SDK fork, so that an
account derived with junctions can be exported and imported into the signers.

## Regenerating fixtures

Every checked-in value that pins a phrase- or `//Alice`-derived key is
regenerated by:

```bash
npm ci --prefix js/quip-signer
bash scripts/regenerate-quip-hd-fixtures.sh
```
