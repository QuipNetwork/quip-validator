# Changelog

## 0.2.0 (unreleased, breaking)

Not published yet. The WASM module it wraps comes from the same quip-validator
build.

### Breaking

- **Phrase-derived keys change.** `seedFromMnemonic`, and therefore
  `DevSeedProvider.fromMnemonics`, now return the transaction suite's (H4) two
  component seeds, 64 bytes: the sr25519 seed is the Substrate seed of the
  phrase, so the classical half is the phrase's ordinary Substrate sr25519
  key, and the FN-DSA-512 seed is the QUIP HD v1 post-quantum seed
  (`m/0x514E'/0x402'/20049'/0'/0'` of the standard BIP39 seed; the `0x402`
  level is provisional). This is what the node and the Quip SDK derive for the
  same phrase. 0.1.0 split Substrate's entropy-based seed into both halves, so
  the same phrase now gives a different account. Re-import such accounts from
  the phrase, or keep using their `0x` seed: a 32-byte `0x` seed derives
  exactly as before, and a 64-byte one is the two component seeds.
- **Secret URIs follow the node's grammar, without derivation.** Rejected now:
  - a phrase character other than ASCII letters, digits and spaces (tabs,
    no-break spaces, quotes, line breaks);
  - an empty phrase (`""`, `///pw`): there is no development phrase here;
  - an uppercase `0X` prefix;
  - `///` after a `0x` seed, even an empty one;
  - any `/` or `//` junction, as before. The signers take a bare phrase
    (optionally `///password`) or a raw `0x` seed. An account derived with
    junctions (`//…`) can't be imported into the signers in this release; a
    hybrid `key inspect` scheme in the SDK fork is follow-up QUI-2531.
  A `/` inside the password (`phrase///p/w`) is part of the password.
- **Error text changed.** WASM errors describe the problem and never include
  the input. `seedFromMnemonic` errors start with `invalid secret URI:`.
- **Signing requests carry their kind (Hacken WP2 F-2026-20489, F-2026-20525).**
  `QuipSecretProvider.signPayload(address, payloadHex)` is replaced by
  `sign({ address, dataHex, kind })`. `QuipSigner.signRaw` requires `type`:
  `payload` is a transaction payload, and one of 64 bytes or less is refused;
  `bytes` is a message, wrapped as `<Bytes>…</Bytes>` (an Ethereum-prefixed
  message too) and never signed as a transaction. A missing or unknown `type`
  is refused. `messageToSign` and `verifySignedPayload` are removed.
- **The WASM module needs the extrinsic exports (F-2026-20584).**
  `QuipWasmCrypto` requires `signExtrinsicPayloadFromSeed` and
  `verifyExtrinsicEnvelope`, which apply the runtime's rule (blake2-256 above
  256 bytes) in Rust; `signPayloadFromSeed` signs a message as given.

### Security

- `verifyEnvelope` refuses a public key whose sr25519 half is the Ristretto
  identity (GregoAI wp-2 G-002). Such a key's classical signature can be forged
  without a secret.

### Tests

- `npm test` checks, through the real WASM build, that the secret URIs the
  node refuses are refused, and the H4 golden vectors.

## 0.1.0

First version.
