# CreateX (vendored)

`runtime.bin` is CreateX's deployed runtime bytecode, placed at genesis at its canonical address
`0xba5Ed099633D3B313e4D5F7bdc1305d3c28ba5Ed` (`runtime/src/createx.rs`, owner decision 2026-12-27).

**Upstream:** [pcaversaccio/createx](https://github.com/pcaversaccio/createx) v1.0.0, commit
`cbac803268835138f86a69bfe01fcf05a50e0447`.
- **Authors:** pcaversaccio, with Matt Solomon as co-author, as credited in the source's NatSpec header.
- **License:** `AGPL-3.0-only`, per the source's SPDX header and the upstream `LICENSE`. That is the same license as
  this repository (`../../LICENSE`).

**Files**
- `CreateX.sol`: `src/CreateX.sol` at that commit, unmodified, for reference. It isn't compiled here.
  sha256 `13d2832a3fc05c30af6c79f7b901bce34a29f03e3fa38f18b54ca52ac9ae36f5`.
- `runtime.bin`: 11,838 B.
  - keccak256 `bd8a7ea8cfca7b4e5f5041d7d4b17bc317c5ce42cfbc42066a00cf26b43eb53f`. The current upstream README publishes
    it as the deployed runtime code hash. The v1.0.0 tag's README doesn't, but the tag rebuilds it (below);
  - sha256 `fa1034b5da300033bb261de1e072881577a156922124d913753a8c950758cdea`.

**How the bytes were obtained and checked**
- **Rebuilt from tag v1.0.0's creation code** (`scripts/contract_creation_bytecode_createx.json`, keccak256
  `12ec861579b63a3ab9db3b5a23c57d56402ad3061475b088f17054e2f2daf22f`, CreateX's published creation hash):
  - the constructor copies an 11,838-byte runtime template from offset `0xd8`;
  - with `_SELF`, the canonical address as a 32-byte word, written at the constructor's 25 `MSTORE` targets, the
    template is byte-identical to `runtime.bin`.
- **Fetch:** `eth_getCode` at the canonical address from Ethereum mainnet (two public RPCs) and Optimism. All three
  are byte-identical.
- **Rebuilt from the tagged compiler output**
  ([`artifacts/build-info/c6d951136e35b73916c5666d481ae5c8.json`](https://github.com/pcaversaccio/createx/blob/cbac803268835138f86a69bfe01fcf05a50e0447/artifacts/build-info/c6d951136e35b73916c5666d481ae5c8.json),
  solc `0.8.23+commit.f704f362`, sha256 `d4aabd6238eb57156cccdefc6ba9fa4cfa8f2e61b7f5eaba7991f81fcdf30ab2`):
  - take CreateX's `evm.deployedBytecode.object`;
  - fill its 25 `immutableReferences` (the `_SELF = address(this)` immutable, each a zeroed 32-byte `PUSH32` operand)
    with the canonical address, left-padded to 32 bytes.

  The result equals `runtime.bin` byte for byte.
- **Pinned by tests:** `runtime/src/createx.rs` checks both hashes and that every address-shaped `PUSH32` is the
  canonical address.
