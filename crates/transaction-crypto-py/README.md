# quip-signer (Python)

CPython bindings for Quip's hybrid (H4 = `sr25519 + FN-DSA-512`) transaction
signer. A thin PyO3 wrapper over `quip-transaction-crypto-core` — the same
`sp`-free engine the browser WASM signer is built from — so the Python signer,
the browser signer, and the runtime verifier are byte-identical.

## Install

```bash
pip install quip-signer
```

Prebuilt abi3 wheels are published for **linux x86_64** and **linux aarch64**
(CPython ≥ 3.9). macOS and Windows resolve the sdist and build it locally, which
needs a [Rust toolchain](https://rustup.rs/) on the machine.

### Building from source (submodule)

If you can't use the published wheel — pinning to an unreleased commit, or
building on an unsupported platform — vendor `quip-validator` as a git
submodule (the same model the browser signer uses) and build the extension
locally with [maturin](https://www.maturin.rs/). The build drops the
git-ignored extension into `crates/transaction-crypto-py/python/quip_signer/`.

```bash
# from your downstream repo, with quip-validator pinned as a submodule:
make -C quip-validator py-signer        # builds the wheel + extension

# then either install the wheel...
pip install quip-validator/target/wheels/quip_signer-*.whl
# ...or, for an editable/dev install:
pip install -e quip-validator/crates/transaction-crypto-py
# ...or add the staging dir to PYTHONPATH after `make py-signer-develop`:
export PYTHONPATH="quip-validator/crates/transaction-crypto-py/python:$PYTHONPATH"
```

The submodule pin must be pushed to origin to be shareable (same as the WASM
signer flow).

## Usage

```python
import quip_signer

# from a BIP39 phrase (or a 0x-prefixed 64-hex seed)
signer = quip_signer.HybridSigner.from_mnemonic(
    "bottom drive obey lake curtain smoke basket hold race lonely fit walk"
)
public = signer.public_key        # 929 bytes
account = signer.account_id       # 32 bytes
envelope = signer.sign(b"payload bytes")   # SCALE-encoded HybridTxSignature

assert quip_signer.verify_envelope(b"payload bytes", envelope, account)

# free functions mirror the core byte API:
seed = quip_signer.seed_from_mnemonic("0x" + "07" * 32)
pub = quip_signer.public_from_seed(seed)
acct = quip_signer.account_id_from_public(pub)
env = quip_signer.sign_payload_from_seed(seed, b"hello")
```

Invalid input (bad seed length, malformed envelope, derivation junctions in a
URI, …) raises `quip_signer.QuipSignerError`.

## Payload contract (read before signing extrinsics)

`sign()` / `sign_payload_from_seed()` sign the bytes you hand them **exactly as
given**. There is no internal hashing and no length check, so two obligations
are yours:

1. **Do not apply the H4 domain prefix yourself.** The H4 scheme frames every
   message internally as
   `0x01 || "hybrid-sr25519-falcon512-v1\0" || len(ctx) || ctx || msg` before
   signing. The browser signer, the Python signer, and the runtime verifier all
   share this core, so they agree byte-for-byte. Pass the unframed payload;
   pre-applying the prefix double-frames the message and the runtime rejects the
   signature.

2. **Sign extrinsic payloads with the extrinsic functions.**
   Substrate signs `SignedPayload::using_encoded`, which substitutes
   `blake2_256(payload)` for the raw bytes whenever the SCALE-encoded payload
   exceeds **256 bytes**, and otherwise signs verbatim. The binding applies this
   rule for you in `sign_extrinsic_payload_from_seed`,
   `HybridSigner.sign_extrinsic_payload` and `verify_extrinsic_envelope` (the
   rule lives once, in Rust, shared with the WASM and browser signers). The raw
   functions (`sign_payload_from_seed`, `HybridSigner.sign`, `verify_envelope`)
   sign and verify the bytes as given: a >256-byte extrinsic payload signed with
   them gives a signature the runtime **silently rejects**.

   ```python
   envelope = signer.sign_extrinsic_payload(extrinsic_payload)
   assert quip_signer.verify_extrinsic_envelope(extrinsic_payload, envelope, signer.account_id)
   ```

## Building / testing in-repo

```bash
make py-signer-develop   # maturin develop into a local venv
make py-signer           # release wheel + size report
```
