//! CreateX at its canonical address in every genesis this runtime builds (owner decision 2026-12-27:
//! CreateX at relaunch).
//!
//! The runtime code is CreateX's deployed runtime bytecode, vendored as
//! `contracts/createx/runtime.bin`. It was fetched with `eth_getCode` at `CREATEX_ADDRESS` from
//! Ethereum mainnet and Optimism (byte-identical), and its keccak256 is the runtime code hash
//! CreateX's current README publishes for the canonical deployment. The v1.0.0 tag's README doesn't
//! carry that hash, but the tag rebuilds the bytes: its creation code (keccak `0x12ec8615…f22f`,
//! CreateX's published creation hash) holds this runtime as its template, with `_SELF` written at
//! its 25 `MSTORE` targets (`contracts/createx/README.md`).
//!
//! **The code is only correct at `CREATEX_ADDRESS`.** CreateX's source has
//! `address internal immutable _SELF = address(this)`, so the deployed bytes embed the address as
//! 25 `PUSH32` immediates. `_SELF` serves as the `emitter` of its revert errors, as the account
//! whose balance a deploy-and-initialise call refunds to `refundAddress`, and as the default
//! deployer of the `computeCreateAddress`, `computeCreate2Address` and `computeCreate3Address`
//! overloads that CreateX's own deployments use to predict addresses. No `_SELF` check guards
//! against delegated execution. `genesis_config_presets::build_state` places the code at this
//! address, and nowhere else.

use sp_core::H160;

/// CreateX's canonical address, `0xba5Ed099633D3B313e4D5F7bdc1305d3c28ba5Ed`.
pub const CREATEX_ADDRESS: H160 = H160([
    0xba, 0x5e, 0xd0, 0x99, 0x63, 0x3d, 0x3b, 0x31, 0x3e, 0x4d, 0x5f, 0x7b, 0xdc, 0x13, 0x05, 0xd3,
    0xc2, 0x8b, 0xa5, 0xed,
]);

/// CreateX's deployed runtime bytecode (11,838 B).
pub const CREATEX_RUNTIME_CODE: &[u8] = include_bytes!("../../contracts/createx/runtime.bin");

/// keccak256 of `CREATEX_RUNTIME_CODE`: revive's code hash for EVM code, and the runtime code hash
/// CreateX publishes (`0xbd8a7ea8…eb53f`).
pub const CREATEX_CODE_HASH: [u8; 32] = [
    0xbd, 0x8a, 0x7e, 0xa8, 0xcf, 0xca, 0x7b, 0x4e, 0x5f, 0x50, 0x41, 0xd7, 0xd4, 0xb1, 0x7b, 0xc3,
    0x17, 0xc5, 0xce, 0x42, 0xcf, 0xbc, 0x42, 0x06, 0x6a, 0x00, 0xcf, 0x26, 0xb4, 0x3e, 0xb5, 0x3f,
];

/// The nonce CreateX's account carries at genesis. A contract revive creates starts at nonce 1
/// (`exec.rs`: "Contracts nonce starts at 1"), and CreateX's `CREATE` path predicts addresses from
/// its own nonce, so the placed account starts where a deployed one would.
pub const CREATEX_GENESIS_NONCE: u32 = 1;

#[cfg(test)]
mod tests {
    use super::*;

    /// The vendored bytes are the ones reviewed: their keccak256 (revive's code hash, and the hash
    /// CreateX publishes) and their sha256, as recorded with the fetch.
    #[test]
    fn the_vendored_createx_code_is_pinned() {
        assert_eq!(CREATEX_RUNTIME_CODE.len(), 11_838);
        assert_eq!(
            sp_io::hashing::keccak_256(CREATEX_RUNTIME_CODE),
            CREATEX_CODE_HASH
        );
        assert_eq!(
            hex(&sp_io::hashing::keccak_256(CREATEX_RUNTIME_CODE)),
            "bd8a7ea8cfca7b4e5f5041d7d4b17bc317c5ce42cfbc42066a00cf26b43eb53f"
        );
        assert_eq!(
            hex(&sp_io::hashing::sha2_256(CREATEX_RUNTIME_CODE)),
            "fa1034b5da300033bb261de1e072881577a156922124d913753a8c950758cdea"
        );
        // What revive's genesis path checks, so the placement can't be skipped for them: EIP-170's
        // size limit and EIP-3541's reserved first byte.
        assert!(CREATEX_RUNTIME_CODE.len() <= 24_576);
        assert_ne!(CREATEX_RUNTIME_CODE.first(), Some(&0xEF));
    }

    /// The immutable `_SELF` is baked into the code as `PUSH32 <address>`: every address-shaped
    /// `PUSH32` immediate (12 zero bytes, then 20) is `CREATEX_ADDRESS`, all 25 of them, and the
    /// address appears nowhere else in the code. So the code belongs at exactly that address.
    #[test]
    fn the_createx_code_embeds_its_own_address() {
        let code = CREATEX_RUNTIME_CODE;
        let mut embedded = Vec::new();
        let mut at = 0;
        while at < code.len() {
            let op = code[at];
            // PUSH1 (0x60) … PUSH32 (0x7f) carry 1 … 32 immediate bytes.
            let immediate = if (0x60..=0x7f).contains(&op) {
                usize::from(op - 0x5f)
            } else {
                0
            };
            if op == 0x7f {
                let word = &code[at + 1..at + 33];
                if word[..12] == [0u8; 12] {
                    embedded.push(H160::from_slice(&word[12..]));
                }
            }
            at += 1 + immediate;
        }
        assert_eq!(embedded.len(), 25, "address-shaped PUSH32 immediates");
        assert!(embedded.iter().all(|address| *address == CREATEX_ADDRESS));
        let occurrences = code
            .windows(20)
            .filter(|window| *window == CREATEX_ADDRESS.as_bytes())
            .count();
        assert_eq!(occurrences, 25, "the address only as those immediates");
    }

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    }
}
