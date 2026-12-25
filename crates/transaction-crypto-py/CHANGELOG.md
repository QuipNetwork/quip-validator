# Changelog

The `quip-signer` version is the quip-validator node release version, set by
the release commit (see `pyproject.toml`, `dynamic = ["version"]`).

## Unreleased (breaking)

Ships with the first node release that includes it, which must be at least
0.6.0 (a breaking change after 0.5.1).

### Breaking

- **Phrase-derived keys change.** `seed_from_mnemonic` and
  `HybridSigner.from_mnemonic` now use the transaction suite's (H4) two
  component seeds, 64 bytes: the sr25519 seed is the Substrate seed of the
  phrase, so the classical half is the phrase's ordinary Substrate sr25519
  key, and the FN-DSA-512 seed is the QUIP HD v1 post-quantum seed
  (`m/0x514E'/0x402'/20049'/0'/0'` of the standard BIP39 seed; the `0x402`
  level is provisional). This is what the node and the Quip SDK derive for the
  same phrase. Earlier releases split Substrate's entropy-based seed into both halves, so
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
- **Error text changed.** `QuipSignerError` messages describe the problem and
  never include the input. Before, they were the Rust error's variant name.
- **`account_id_from_public` checks the key (Hacken WP2 F-2026-20516).** It
  refuses bytes that are not a 929-byte H4 public key with a valid sr25519 half
  and an FN-DSA-512 half that decodes.

### Added

- `sign_extrinsic_payload_from_seed`, `verify_extrinsic_envelope` and
  `HybridSigner.sign_extrinsic_payload` apply the runtime's extrinsic rule
  (blake2-256 above 256 bytes) in Rust (Hacken WP2 F-2026-20584). The existing
  `sign_payload_from_seed` and `HybridSigner.sign` sign the bytes as given.

### Security

- `verify_envelope` refuses a public key whose sr25519 half is the Ristretto
  identity (GregoAI wp-2 G-002). Such a key's classical signature can be forged
  without a secret.

### Tests

- `tests/test_api.py` checks that the secret URIs the node refuses are refused.
