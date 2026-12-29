//! W1-002 / V-A step 0: measurement harness (WP1-DESIGNS.md rev 3, V-A §1).
//!
//! Not the fix. Runs the compiled Wasm runtime through
//! `sc_executor::WasmExecutor` with the node's default heap, the way the
//! author (one runtime call per extrinsic) and the importer (one
//! `Core_execute_block`) do, and reports `address_space_used` from the
//! executor's own freeing-bump allocator. On polkadot-stable2609 a real
//! importer runs on twice the configured heap (#11557); the census measures
//! the single heap (`CallContext::Onchain { import: false }`), the stricter.
//!
//! Programs are written into `pallet_xqvm::Programs` at genesis, for speed. `execute` reads only
//! that map.
//!
//! A candidate cap L' is emulated by inputs whose total charge stays <= L': the
//! compiled cap is now `MaxVmMemory` = 1 MiB (W1-002), so a run that charges
//! <= L' <= 1 MiB never reaches the compiled check and allocates exactly what
//! it would under a cap of L'. Emulated L' values therefore stay at or below 1 MiB
//! with headroom for the k ~ 2 clone overhead; a larger L' would just hit the
//! real cap with `VmMemoryLimitExceeded` and is not a valid per-run measurement.
//!
//! Run in release (the native harness -- the executor's Wasm compile, block
//! building and hybrid signing -- is very slow in debug), with `<package>`
//! this copy's runtime: `quip-protocol-runtime` for runtime/,
//! `quip-testnet-runtime` for runtime-testnet/ (one line for both copies, so
//! the parity gate sees no difference):
//! `cargo test --release -p <package> --test vm_heap_census \
//!       -- --ignored --nocapture --test-threads 1`
//!
//! CI's cargo-test runs the non-ignored regression tests in release with
//! `cargo test --release --locked -p <package> --test vm_heap_census`; the
//! manifest's `test = false` keeps this file out of the debug `--tests` run.

use codec::{Decode, Encode};
use frame_support::{dispatch::DispatchClass, traits::Get, BoundedVec};
use quip_protocol_runtime::{
    configs::key_owner_proof::{
        BoundedMembershipProof, MAX_PROOF_BYTES, MAX_PROOF_NODES, MAX_PROOF_NODE_BYTES,
    },
    native_tx_extension, Address, Block, Header, Nonce, Runtime, RuntimeCall, RuntimeGenesisConfig,
    SignedPayload, UncheckedExtrinsic, ETH_TRANSACT_PAYLOAD_TOO_LARGE, MAX_ETH_TRANSACT_PAYLOAD,
    REVIVE_BLOB_BYTES, REVIVE_CALLDATA_BYTES, SLOT_DURATION, UNIT, WASM_BINARY,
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
    ApplyExtrinsicResult, BuildStorage, Digest, DigestItem, Storage,
};
use xqvm::{Instruction as I, InstructionBuilder, Register as R};

type Executor = WasmExecutor<SubstrateHostFunctions>;

const KIB: u64 = 1024;
const MIB: u64 = 1024 * 1024;
/// The runtime heap the census measures against, in MiB: `RUNTIME_HEAP_PAGES` (4,096) pages, 256 MiB,
/// the relaunch genesis's `:heappages` (owner decision R2, 2026-12-27).
const HEAP_MIB: f64 = (quip_protocol_runtime::configs::RUNTIME_HEAP_BYTES / MIB) as f64;

/// The census executor: the runtime heap is `RUNTIME_HEAP_PAGES`, as `:heappages` sets it for a
/// relaunch node's authoring and import.
fn census_executor() -> Executor {
    let pages = u32::try_from(quip_protocol_runtime::RUNTIME_HEAP_PAGES).expect("fits");
    let heap = sc_executor::HeapAllocStrategy::Static { extra_pages: pages };
    Executor::builder()
        .with_onchain_heap_alloc_strategy(heap)
        .with_offchain_heap_alloc_strategy(heap)
        .build()
}
/// The shipped per-run VM cap (`MaxVmMemory`, owner's second decision of
/// 2026-11-22: 1 MiB, a power of two).
const SHIPPED_CAP: u64 = 1_048_576;

fn mib(bytes: u32) -> f64 {
    f64::from(bytes) / MIB as f64
}

fn max_vm_memory() -> u64 {
    <quip_protocol_runtime::configs::MaxVmMemory as Get<u64>>::get()
}

fn max_steps() -> u64 {
    <quip_protocol_runtime::configs::MaxStepLimit as Get<u64>>::get()
}

// ---------------------------------------------------------------------------
// Programs. Each isolates one allocation family from the census.
// ---------------------------------------------------------------------------

fn encode(b: InstructionBuilder) -> Vec<u8> {
    b.build().expect("program builds").encode()
}

/// Auditor shape: `INPUT r0`, then 255 x (`LOAD r0`; `BSMX r_i`).
fn prog_auditor() -> Vec<u8> {
    let mut b = InstructionBuilder::new();
    b.emit_push(0).emit(I::Input { reg: R(0) });
    for i in 1..=255u8 {
        b.emit(I::Load { reg: R(0) }).emit(I::Bsmx { reg: R(i) });
    }
    b.emit(I::Halt {});
    encode(b)
}

/// calldata `[n, count, energy]`: allocate up to `count` samples of `n`
/// elements; if `energy != 0`, `ENERGY` against a size-1 model, which faults
/// VmSizeMismatch for n > 1 (n = 1 matches and succeeds). Before xqvm 0.6.0
/// ENERGY first cloned r1's sample buffer (uncharged); W1-013 removed the
/// clone, and the fault is unchanged.
fn prog_samples() -> Vec<u8> {
    let mut b = InstructionBuilder::new();
    let done = b.label();
    let end = b.label();
    b.emit_push(0).emit(I::Input { reg: R(0) });
    b.emit_push(1).emit(I::Input { reg: R(255) });
    b.emit_push(2).emit(I::Input { reg: R(253) });
    b.emit(I::Load { reg: R(0) }).emit(I::Bsmx { reg: R(1) });
    for i in 2..=252u8 {
        b.emit(I::Load { reg: R(255) })
            .emit_push(i64::from(i))
            .emit(I::Lt {})
            .emit_jump_if(done);
        b.emit(I::Load { reg: R(0) }).emit(I::Bsmx { reg: R(i) });
    }
    b.place(done).expect("label");
    b.emit(I::Load { reg: R(253) })
        .emit(I::Not {})
        .emit_jump_if(end);
    b.emit_push(1)
        .emit(I::Bqmx { reg: R(254) })
        .emit_energy(R(254), R(1))
        .emit(I::Pop {});
    b.place(end).expect("label");
    b.emit(I::Halt {});
    encode(b)
}

/// calldata `[n, equality]`: push `n` zeros into a `vec<int>`; if
/// `equality != 0`, `EQUALITY m, v, v` clones `v` twice before the quadratic
/// charge faults.
fn prog_vec() -> Vec<u8> {
    let mut b = InstructionBuilder::new();
    let end = b.label();
    b.emit_push(0).emit(I::Input { reg: R(0) });
    b.emit_push(1).emit(I::Input { reg: R(2) });
    b.emit(I::VecI { reg: R(1) });
    b.emit_push(0).emit(I::Load { reg: R(0) }).emit(I::Range {});
    b.emit_push(0).emit(I::VecPush { reg: R(1) });
    b.emit(I::Next {});
    b.emit(I::Load { reg: R(2) })
        .emit(I::Not {})
        .emit_jump_if(end);
    b.emit_push(1).emit(I::Bqmx { reg: R(3) });
    b.emit_push(0).emit_push(1).emit(I::Equality {
        model: R(3),
        indices: R(1),
        coeffs: R(1),
    });
    b.place(end).expect("label");
    b.emit(I::Halt {});
    encode(b)
}

/// calldata `[n]`: a size-`n` model with `n` linear coefficients.
fn prog_linear() -> Vec<u8> {
    let mut b = InstructionBuilder::new();
    b.emit_push(0).emit(I::Input { reg: R(0) });
    b.emit(I::Load { reg: R(0) }).emit(I::Bqmx { reg: R(1) });
    b.emit_push(0).emit(I::Load { reg: R(0) }).emit(I::Range {});
    b.emit(I::Lidx { reg: R(2) })
        .emit(I::Load { reg: R(2) })
        .emit_push(1)
        .emit(I::SetLine { reg: R(1) });
    b.emit(I::Next {});
    b.emit(I::Halt {});
    encode(b)
}

/// calldata `[n]`: the same model as [`prog_linear`], written in the order
/// that packs the coefficient `BTreeMap` worst: keys `0..5` first, then `n-1`
/// down to `5`. Every later key lands at edge 5 of the leftmost leaf, so each
/// split leaves a 5-entry leaf (the B-tree's minimum) that is never written
/// again: about 5.15 entries per 256-B node against 6.0 in ascending order.
/// The same charge, more chunks (claude_reviewer's repin R8 probe).
fn prog_linear_anchored() -> Vec<u8> {
    let mut b = InstructionBuilder::new();
    b.emit_push(0).emit(I::Input { reg: R(0) });
    b.emit(I::Load { reg: R(0) }).emit(I::Bqmx { reg: R(1) });
    b.emit_push(0).emit_push(5).emit(I::Range {});
    b.emit(I::Lidx { reg: R(2) })
        .emit(I::Load { reg: R(2) })
        .emit_push(1)
        .emit(I::SetLine { reg: R(1) });
    b.emit(I::Next {});
    b.emit_push(0)
        .emit(I::Load { reg: R(0) })
        .emit_push(5)
        .emit(I::Sub {})
        .emit(I::Range {});
    b.emit(I::Lidx { reg: R(2) })
        .emit(I::Load { reg: R(0) })
        .emit(I::Dec {})
        .emit(I::Load { reg: R(2) })
        .emit(I::Sub {})
        .emit_push(1)
        .emit(I::SetLine { reg: R(1) });
    b.emit(I::Next {});
    b.emit(I::Halt {});
    encode(b)
}

/// calldata `[n]`: a size-`n` model with `n-1` quadratic coefficients `(0, j)`.
fn prog_quad() -> Vec<u8> {
    let mut b = InstructionBuilder::new();
    b.emit_push(0).emit(I::Input { reg: R(0) });
    b.emit(I::Load { reg: R(0) }).emit(I::Bqmx { reg: R(1) });
    b.emit_push(1)
        .emit(I::Load { reg: R(0) })
        .emit(I::Dec {})
        .emit(I::Range {});
    b.emit(I::Lidx { reg: R(2) })
        .emit_push(0)
        .emit(I::Load { reg: R(2) })
        .emit_push(1)
        .emit(I::SetQuad { reg: R(1) });
    b.emit(I::Next {});
    b.emit(I::Halt {});
    encode(b)
}

/// The VM's value-stack limit (xqvm `Vm::STACK_LIMIT`, vm.rs:895). The stack
/// is a `Vec<i64>` bounded by this count, not by the VM memory meter.
const VM_STACK_LIMIT: usize = 8192;

/// Worst-case fixed per-run overhead (W1-002 R8 batch item 2): every
/// L-independent allocation the memory meter does not charge, each at its
/// static limit, in one program that `store_program`'s checks admit
/// (asserted in `i_worst_case_fixed_run`). calldata: 256 words.
/// - all 256 registers written (`INPUT` from 256 calldata words);
/// - `MaxLoopDepth` (32) nested one-iteration `RANGE` loops: since xqvm 0.6.0
///   (W1-011) the most frames a storable program can hold. A program stored
///   before 0.6.0 can hold more, because `execute` does not re-verify; the
///   runtime's pins assume no such program exists (the precondition in
///   `MaxVmMemory`'s docs);
/// - inside them the value stack pushed to `VM_STACK_LIMIT` (8,192), then
///   cleared, so the stack `Vec`'s whole doubling history is allocated;
/// - all 256 output slots written (`execute` declares 256);
/// - `NOP`-padded to exactly `MaxProgramSize`, so the stored bytes and the
///   decoded program are maximal.
fn prog_fixed_worst() -> Vec<u8> {
    fixed_worst_program(0, Pile::None, false)
}

/// Holder (i), R9 §A (QUI-2516): `prog_fixed_worst_jumps` with every holder
/// class at its maximum at once -- all 256 registers, all 256 OUTPUT clones,
/// `MaxLoopDepth` open loops and the value stack at `VM_STACK_LIMIT` -- and
/// then one more `PUSH`, which faults `StackOverflow`. Under the full checker
/// this was refused (`StackOverflowRisk`); the structural gate stores it. A
/// fault must not raise the run's high-water mark: census i compares it with
/// the completed run.
fn prog_fault_at_peak() -> Vec<u8> {
    let max_blocks = <quip_protocol_runtime::configs::MaxProgramBlocks as Get<u32>>::get() as usize;
    let max_depth = <quip_protocol_runtime::configs::MaxLoopDepth as Get<u32>>::get() as usize;
    fixed_worst_program(max_blocks - 1 - 2 * max_depth, Pile::None, true)
}

/// xqvm's loop-stack limit (`Vm::LOOP_LIMIT`). Up to xqvm 0.5.0 a back-edge
/// that re-entered a `RANGE`/`ITER` without its `NEXT` pushed another
/// uncharged `LoopFrame` each pass, so only this count bounded the loop stack.
/// xqvm 0.6.0's jump-span phase (W1-011) rejects such a jump at
/// `store_program`, so a storable program holds at most `MaxLoopDepth` frames;
/// the pile-up builders below remain only to check that they are rejected.
/// `execute` does not re-verify, so a program stored before 0.6.0 still piles
/// up to this limit (933,504 B with `ITER` slice copies); the pins hold only
/// on a chain with no such program (`MaxVmMemory`'s precondition).
const VM_LOOP_LIMIT: usize = 8192;

/// A loop-frame pile-up appended after the stack fill (claude's R8 finding).
/// Unstorable since xqvm 0.6.0 (W1-011): kept to assert the rejection.
#[derive(Clone, Copy, PartialEq)]
enum Pile {
    None,
    /// `RANGE` frames, re-entered by a counted back-edge to `VM_LOOP_LIMIT`.
    Range,
    /// `ITER` frames over a one-element vec: the same frame plus a charged
    /// one-element slice copy each.
    Iter,
}

/// Basic blocks a pile-up uses: its `TARGET`, the opener, the back-edge
/// `JUMPI` and the `NEXT`.
const PILE_BLOCKS: usize = 4;

/// `prog_fixed_worst` plus a chain of `TARGET; JUMP next` pairs that uses every
/// basic block `MaxProgramBlocks` leaves over, so decode's `checker::scan`
/// builds its largest `targets` (the kept jump table) and `jump_refs`
/// alongside everything else. A `JUMP` followed by a `TARGET` is ONE leader
/// in both the pallet's `ControlFlowShape` and the verifier's dataflow, so an
/// admitted program can carry about 2,048 targets AND 2,047 jumps together.
fn prog_fixed_worst_jumps() -> Vec<u8> {
    let max_blocks = <quip_protocol_runtime::configs::MaxProgramBlocks as Get<u32>>::get() as usize;
    let max_depth = <quip_protocol_runtime::configs::MaxLoopDepth as Get<u32>>::get() as usize;
    // The entry block, plus one block per RANGE and per NEXT of the loops,
    // plus one per jump of the chain.
    fixed_worst_program(max_blocks - 1 - 2 * max_depth, Pile::None, false)
}

/// `prog_fixed_worst_jumps`, plus a loop-frame pile-up to `VM_LOOP_LIMIT`
/// after the stack fill (the chain gives up the blocks the pile-up needs).
fn prog_fixed_worst_pile(pile: Pile) -> Vec<u8> {
    let max_blocks = <quip_protocol_runtime::configs::MaxProgramBlocks as Get<u32>>::get() as usize;
    let max_depth = <quip_protocol_runtime::configs::MaxLoopDepth as Get<u32>>::get() as usize;
    fixed_worst_program(max_blocks - 1 - 2 * max_depth - PILE_BLOCKS, pile, false)
}

fn fixed_worst_program(jumps: usize, pile: Pile, fault_at_peak: bool) -> Vec<u8> {
    let max_size = <quip_protocol_runtime::configs::MaxProgramSize as Get<u32>>::get() as usize;
    let max_depth = <quip_protocol_runtime::configs::MaxLoopDepth as Get<u32>>::get();
    let build = |pad: usize| {
        let mut b = InstructionBuilder::new();
        if jumps > 0 {
            let labels: Vec<_> = (0..=jumps).map(|_| b.label()).collect();
            for i in 0..jumps {
                b.place(labels[i]).expect("label");
                b.emit_jump(labels[i + 1]);
            }
            b.place(labels[jumps]).expect("label");
        }
        for i in 0..=255u8 {
            b.emit_push(i64::from(i)).emit(I::Input { reg: R(i) });
        }
        if fault_at_peak {
            // The OUTPUT clones first, so every holder is live at the fault.
            for i in 0..=255u8 {
                b.emit_push(i64::from(i)).emit(I::Output { reg: R(i) });
            }
        }
        for _ in 0..max_depth {
            b.emit_push(0).emit_push(1).emit(I::Range {});
        }
        for _ in 0..VM_STACK_LIMIT {
            b.emit_push(1);
        }
        if fault_at_peak {
            // The 8,193rd value: StackOverflow, with everything still held.
            b.emit_push(1);
        }
        b.emit(I::Sclr {});
        for _ in 0..max_depth {
            b.emit(I::Next {});
        }
        if pile != Pile::None {
            // r255 counts the passes; r254 is a one-element vec for ITER. The
            // stack's buffer from the fill above is still allocated, so the
            // frames pile up on top of it.
            b.emit_push(VM_LOOP_LIMIT as i64)
                .emit(I::Stow { reg: R(255) });
            if pile == Pile::Iter {
                b.emit(I::VecI { reg: R(254) });
                b.emit_push(0).emit(I::VecPush { reg: R(254) });
            }
            let again = b.label();
            b.place(again).expect("label");
            b.emit_push(0).emit_push(1);
            if pile == Pile::Iter {
                b.emit(I::Iter { reg: R(254) });
            } else {
                b.emit(I::Range {});
            }
            // Back above the opener while passes remain: one frame per pass.
            b.emit(I::Load { reg: R(255) })
                .emit(I::Dec {})
                .emit(I::Stow { reg: R(255) });
            b.emit(I::Load { reg: R(255) }).emit_jump_if(again);
            b.emit(I::Next {});
            // r254 and r255 back to plain integers for the OUTPUTs.
            b.emit_push(254).emit(I::Input { reg: R(254) });
            b.emit_push(255).emit(I::Input { reg: R(255) });
        }
        if !fault_at_peak {
            for i in 0..=255u8 {
                b.emit_push(i64::from(i)).emit(I::Output { reg: R(i) });
            }
        }
        for _ in 0..pad {
            b.emit(I::Nop {});
        }
        b.emit(I::Halt {});
        encode(b)
    };
    let unpadded = build(0).len();
    assert!(
        unpadded <= max_size,
        "worst-case program core must fit MaxProgramSize"
    );
    let bytes = build(max_size - unpadded);
    assert_eq!(
        bytes.len(),
        max_size,
        "NOP padding lands exactly on MaxProgramSize"
    );
    bytes
}

/// The `ITER` pile-up of W1-002 R8 item 10 (unstorable since xqvm 0.6.0,
/// W1-011; kept to assert the rejection). calldata `[e, frames]`: an `ITER`
/// pile-up of `frames` frames, each copying an `e`-element slice. A copy is charged at 8 B per element but lands in a
/// power-of-two allocator chunk, so `e = chunk/16 + 1` elements (just over half
/// the chunk) occupy the whole chunk -- about twice the charge -- and up to
/// `VM_LOOP_LIMIT` frames can fill one allocator order that 252 sample buffers
/// cannot reach.
fn prog_iter_slices() -> Vec<u8> {
    let mut b = InstructionBuilder::new();
    b.emit_push(0).emit(I::Input { reg: R(3) }); // r3 = e
    b.emit_push(1).emit(I::Input { reg: R(2) }); // r2 = frames (counter)
    b.emit(I::VecI { reg: R(1) });
    b.emit_push(0).emit(I::Load { reg: R(3) }).emit(I::Range {});
    b.emit_push(0).emit(I::VecPush { reg: R(1) });
    b.emit(I::Next {});
    let again = b.label();
    b.place(again).expect("label");
    b.emit_push(0)
        .emit(I::Load { reg: R(3) })
        .emit(I::Iter { reg: R(1) });
    b.emit(I::Load { reg: R(2) })
        .emit(I::Dec {})
        .emit(I::Stow { reg: R(2) });
    // Back above the opener only while passes remain (0 < counter): once it
    // reaches 0 the last frame's NEXT walks its slice and exits.
    b.emit_push(0)
        .emit(I::Load { reg: R(2) })
        .emit(I::Lt {})
        .emit_jump_if(again);
    b.emit(I::Next {});
    b.emit(I::Halt {});
    encode(b)
}

// ---------------------------------------------------------------------------
// Holder classes (W1-002 R8 item 19, from claude's probe on a34b96c). Besides
// loop frames, a run can keep small buffers alive in its 252 free registers
// and in up to 256 OUTPUT clones; in the orders where LOOP_LIMIT caps the
// frames, those holders fill an order further.
// ---------------------------------------------------------------------------

/// calldata `[e]`: r3 = e.
fn holders_head(b: &mut InstructionBuilder) {
    b.emit_push(0).emit(I::Input { reg: R(3) });
}

/// calldata `[e]`: r4..r255 each an e-element sample and 256 OUTPUT clones of
/// r4 -- every holder in the same allocator order. (Since xqvm 0.6.0, W1-011,
/// no loop-frame pile-up can follow: at most `MaxLoopDepth` frames.)
fn prog_holders_samples() -> Vec<u8> {
    let mut b = InstructionBuilder::new();
    holders_head(&mut b);
    for i in 4..=255u8 {
        b.emit(I::Load { reg: R(3) }).emit(I::Bsmx { reg: R(i) });
    }
    for s in 0..256u16 {
        b.emit_push(i64::from(s)).emit(I::Output { reg: R(4) });
    }
    b.emit(I::Halt {});
    encode(b)
}

/// No calldata. r4..r255 each a size-2 model with one linear and one
/// quadratic coefficient -- two BTreeMap root leaves (144 B and 184 B on
/// wasm32), so two 256-B-order chunks for 96 B of charge -- and 256 OUTPUT
/// clones of them. (It must not read calldata: it runs with none, and an
/// INPUT would fault VmCallDataIndex before any holder is built.)
fn prog_holders_models() -> Vec<u8> {
    let mut b = InstructionBuilder::new();
    for i in 4..=255u8 {
        b.emit_push(2).emit(I::Bqmx { reg: R(i) });
        b.emit_push(0).emit_push(1).emit(I::SetLine { reg: R(i) });
        b.emit_push(0)
            .emit_push(1)
            .emit_push(1)
            .emit(I::SetQuad { reg: R(i) });
    }
    for s in 0..256u16 {
        let r = 4 + u8::try_from(s % 252).expect("fits");
        b.emit_push(i64::from(s)).emit(I::Output { reg: R(r) });
    }
    b.emit(I::Halt {});
    encode(b)
}

/// Holder (ii), R9 §A (QUI-2516): the value stack filled to
/// `VM_STACK_LIMIT` by a 3-byte loop body (`PUSH1 1; NEXT`) instead of
/// 8,192 `PUSH` instructions. The full checker refused a loop that grows the
/// stack (`LoopStackImbalance`); the structural gate stores it, so a program
/// of a few dozen bytes now reaches the stack's whole doubling history.
fn prog_stack_loop() -> Vec<u8> {
    let mut b = InstructionBuilder::new();
    b.emit_push(0)
        .emit_push(VM_STACK_LIMIT as i64)
        .emit(I::Range {});
    b.emit_push(1);
    b.emit(I::Next {});
    b.emit(I::Halt {});
    encode(b)
}

/// Holder (iii), R9 §A (QUI-2516): a type-confused `EQUALITY` or `ATLEASTW`.
/// calldata `[e]`: r1 an `e`-element vec, used as both indices and
/// coefficients; r3 an integer where the model belongs. Both opcodes clone
/// the two vecs before anything else, so each run makes two uncharged
/// `e`-element copies and then faults: `RegisterType` at the model register,
/// or, for larger `e`, `MemoryLimitExceeded` at the expansion charge that
/// precedes it (`typeconf_run` derives which, natively). The full checker
/// refused it (`RegisterTypeMismatch`); the structural gate stores it.
fn prog_typeconf(atleastw: bool) -> Vec<u8> {
    let mut b = InstructionBuilder::new();
    b.emit_push(0).emit(I::Input { reg: R(0) });
    b.emit(I::VecI { reg: R(1) });
    b.emit_push(0).emit(I::Load { reg: R(0) }).emit(I::Range {});
    b.emit_push(0).emit(I::VecPush { reg: R(1) });
    b.emit(I::Next {});
    b.emit_push(7).emit(I::Stow { reg: R(3) });
    // EQUALITY pops penalty then target; ATLEASTW penalty then k, and k must
    // be positive to get past its first check.
    b.emit_push(i64::from(atleastw)).emit_push(1);
    if atleastw {
        b.emit(I::AtLeastW {
            model: R(3),
            indices: R(1),
            coeffs: R(1),
        });
    } else {
        b.emit(I::Equality {
            model: R(3),
            indices: R(1),
            coeffs: R(1),
        });
    }
    b.emit(I::Halt {});
    encode(b)
}

/// xqvm 0.6.0's charge rates the holder bounds use. They are private in
/// `vm.rs` (`VARIABLE_BYTES` at :351, `VEC_ELEMENT_BYTES` at :358), so they
/// are restated here and pinned natively by `holder_charge_rates_are_xqvm_s`.
/// An integer register, a sample element and a model variable each charge
/// `VARIABLE_BYTES`; an element appended to a `vec<int>` charges
/// `VEC_ELEMENT_BYTES`, twice its buffer size.
const VARIABLE_BYTES: u64 = 8;
const VEC_ELEMENT_BYTES: u64 = 16;

/// How a native run ended, for comparing two runs of the same program.
#[derive(Debug)]
struct NativeRun {
    result: Result<(), xqvm::Error>,
    used: u64,
    steps: u64,
}

impl NativeRun {
    /// The same run: it ended the same way at the same pc, after the same
    /// steps, holding the same charge. A `MemoryLimitExceeded` is compared
    /// without its `limit`, the one field that names the cap.
    fn same_as(&self, other: &Self) -> bool {
        fn key(r: &Result<(), xqvm::Error>) -> String {
            match r {
                Err(xqvm::Error::MemoryLimitExceeded {
                    pos,
                    requested,
                    used,
                    ..
                }) => format!("MemoryLimitExceeded {pos} {requested} {used}"),
                other => format!("{other:?}"),
            }
        }
        key(&self.result) == key(&other.result)
            && self.used == other.used
            && self.steps == other.steps
    }
}

/// Run `bytes` natively at memory cap `cap`, with an `execute` call's step
/// limit, output slots and calldata.
fn native_run(
    bytes: &[u8],
    calldata: &[i64],
    step_limit: u64,
    outputs: u32,
    cap: u64,
) -> NativeRun {
    let program = xqvm::Program::decode(bytes).expect("decodes");
    let mut vm = xqvm::Vm::new();
    vm.set_step_limit(step_limit);
    vm.set_memory_limit(cap);
    vm.set_output_slots(outputs as usize);
    vm.set_calldata(calldata.iter().map(|&v| xqvm::RegVal::Int(v)).collect());
    let result = vm.run(&program);
    NativeRun {
        result,
        used: vm.memory_used(),
        steps: vm.steps(),
    }
}

/// A step limit for a run that took `steps` natively: the same run on chain,
/// with a quarter's margin, never above `MaxStepLimit`.
fn step_budget(steps: u64) -> u64 {
    (steps * 5 / 4 + 100).min(max_steps())
}

/// The code offset of the first `EQUALITY`/`ATLEASTW` in `bytes`: the
/// instruction that clones its two vec operands before any charge.
fn clone_op_pos(bytes: &[u8]) -> usize {
    let program = xqvm::Program::decode(bytes).expect("decodes");
    xqvm::InstructionStream::new(program.code())
        .map(|item| item.expect("decodes"))
        .find(|(_, _, instr)| matches!(instr, I::Equality { .. } | I::AtLeastW { .. }))
        .map(|(pos, _, _)| pos)
        .expect("the program has a clone opcode")
}

/// A clone holder's fault, NON-MASKING (claude's R8 on A6c/A6d): only a fault
/// that follows the two vec clones counts -- `RegisterType` on `model`, which
/// only the clone opcode reads as a model, or `MemoryLimitExceeded` at the
/// clone opcode's own pc (its growth or expansion charge). An earlier fault,
/// such as `MemoryLimitExceeded` at the `VECPUSH` that builds the vec, never
/// made the clones and panics here instead of passing as the designed code.
fn post_clone_code(r: &Result<(), xqvm::Error>, model: u8, op_pos: usize, what: &str) -> u8 {
    match r {
        Err(xqvm::Error::RegisterType { reg, .. }) if *reg == model => REGISTER_TYPE_FAULT,
        Err(xqvm::Error::MemoryLimitExceeded { pos, .. }) if *pos == op_pos => VEC_EQUALITY_FAULT,
        other => panic!("{what}: {other:?} is not a fault after the clones at pc {op_pos}"),
    }
}

/// `bytes` with its code cut at `pos` and a `HALT` there: the run up to an
/// instruction, without it. (Loops left open are fine: `HALT` ends the run.)
fn truncate_at(bytes: &[u8], pos: usize) -> Vec<u8> {
    let program = xqvm::Program::decode(bytes).expect("decodes");
    let mut code = program.code()[..pos].to_vec();
    code.push(0xFF); // HALT
    xqvm::Program::new(code).encode()
}

/// Whether `r` is a fault after the clones at `op_pos` (see
/// [`post_clone_code`]), without panicking.
fn is_post_clone(r: &Result<(), xqvm::Error>, model: u8, op_pos: usize) -> bool {
    matches!(r, Err(xqvm::Error::RegisterType { reg, .. }) if *reg == model)
        || matches!(r, Err(xqvm::Error::MemoryLimitExceeded { pos, .. }) if *pos == op_pos)
}

/// The rates above, measured: an `INPUT` of an integer charges
/// `VARIABLE_BYTES`, each `VECPUSH` `VEC_ELEMENT_BYTES`, and a `BSMX` of `n`
/// elements `n * VARIABLE_BYTES`. If xqvm changes a rate, every holder bound
/// built on it is wrong, and this fails first.
#[test]
fn holder_charge_rates_are_xqvm_s() {
    let mut b = InstructionBuilder::new();
    b.emit_push(0).emit(I::Input { reg: R(0) });
    b.emit(I::Halt {});
    let input = native_run(&encode(b), &[5], max_steps(), 0, max_vm_memory());
    assert_eq!((input.result.is_ok(), input.used), (true, VARIABLE_BYTES));
    let vec = native_run(&prog_vec(), &[5, 0], max_steps(), 0, max_vm_memory());
    assert_eq!(
        (vec.result.is_ok(), vec.used),
        (true, 2 * VARIABLE_BYTES + 5 * VEC_ELEMENT_BYTES)
    );
    let mut b = InstructionBuilder::new();
    b.emit_push(5).emit(I::Bsmx { reg: R(1) });
    b.emit(I::Halt {});
    let sample = native_run(&encode(b), &[], max_steps(), 0, max_vm_memory());
    assert_eq!(
        (sample.result.is_ok(), sample.used),
        (true, 5 * VARIABLE_BYTES)
    );
}

/// A6 follow-up, shape 1: `ATLEASTW`'s success path with slack variables.
/// calldata `[e]`: r1 is `e` zeros (indices into a size-1 binary model) and r2
/// is `e` ones (weights), with k = 1, so the excess `e - 1` adds
/// bit_length(e - 1) slacks. Besides the two up-front vec clones, the success
/// path collects the indices (`Vec<usize>`) and clones the weights again
/// (`all_coeffs`), then pushes the slacks onto both, and each first push on an
/// exact-capacity vec reallocates it at double size. All of that is
/// uncharged; the quadratic expansion charge bounds `e` to a few hundred.
fn prog_atleastw_slack() -> Vec<u8> {
    let mut b = InstructionBuilder::new();
    b.emit_push(0).emit(I::Input { reg: R(0) });
    b.emit(I::VecI { reg: R(1) });
    b.emit(I::VecI { reg: R(2) });
    b.emit_push(0).emit(I::Load { reg: R(0) }).emit(I::Range {});
    b.emit_push(0).emit(I::VecPush { reg: R(1) });
    b.emit_push(1).emit(I::VecPush { reg: R(2) });
    b.emit(I::Next {});
    b.emit_push(1).emit(I::Bqmx { reg: R(3) });
    // k = 1, then penalty = 1
    b.emit_push(1).emit_push(1);
    b.emit(I::AtLeastW {
        model: R(3),
        indices: R(1),
        coeffs: R(2),
    });
    b.emit(I::Halt {});
    encode(b)
}

/// A6 follow-up, shape 2: holder iii inside a sample-holder run. calldata
/// `[e]`: r4..r254 each an `e`-element sample and 256 OUTPUT clones of r4,
/// as in `holders_samples`, then r255 an `e`-element vec and the
/// type-confused `EQUALITY`/`ATLEASTW` over it, so its two clones are made
/// while every holder's chunk is live.
fn prog_holders_typeconf(atleastw: bool) -> Vec<u8> {
    let mut b = InstructionBuilder::new();
    holders_head(&mut b);
    for i in 4..=254u8 {
        b.emit(I::Load { reg: R(3) }).emit(I::Bsmx { reg: R(i) });
    }
    for s in 0..256u16 {
        b.emit_push(i64::from(s)).emit(I::Output { reg: R(4) });
    }
    b.emit(I::VecI { reg: R(255) });
    b.emit_push(0).emit(I::Load { reg: R(3) }).emit(I::Range {});
    b.emit_push(0).emit(I::VecPush { reg: R(255) });
    b.emit(I::Next {});
    b.emit_push(7).emit(I::Stow { reg: R(2) });
    b.emit_push(i64::from(atleastw)).emit_push(1);
    if atleastw {
        b.emit(I::AtLeastW {
            model: R(2),
            indices: R(255),
            coeffs: R(255),
        });
    } else {
        b.emit(I::Equality {
            model: R(2),
            indices: R(255),
            coeffs: R(255),
        });
    }
    b.emit(I::Halt {});
    encode(b)
}

/// Mixed-family holder `mix_clone` (claude's R8 on A6c/A6d, shape 1 of its
/// (d)). calldata `[n, k, e]`: r4..r(3+k) each an `n`-element sample, then r1
/// an `e`-element vec and the type-confused `EQUALITY r3(int), r1, r1`, so one
/// run holds the samples, the vec and its two clones in the same order -- one
/// block more per order than the single-family runs.
fn prog_mix_clone() -> Vec<u8> {
    let mut b = InstructionBuilder::new();
    let done = b.label();
    b.emit_push(0).emit(I::Input { reg: R(0) });
    b.emit_push(1).emit(I::Input { reg: R(2) });
    b.emit_push(2).emit(I::Input { reg: R(255) });
    for k in 1..=251u8 {
        b.emit(I::Load { reg: R(2) })
            .emit_push(i64::from(k))
            .emit(I::Lt {})
            .emit_jump_if(done);
        b.emit(I::Load { reg: R(0) })
            .emit(I::Bsmx { reg: R(3 + k) });
    }
    b.place(done).expect("label");
    b.emit(I::VecI { reg: R(1) });
    b.emit_push(0)
        .emit(I::Load { reg: R(255) })
        .emit(I::Range {});
    b.emit_push(0).emit(I::VecPush { reg: R(1) });
    b.emit(I::Next {});
    b.emit_push(7).emit(I::Stow { reg: R(3) });
    b.emit_push(0).emit_push(1);
    b.emit(I::Equality {
        model: R(3),
        indices: R(1),
        coeffs: R(1),
    });
    b.emit(I::Halt {});
    encode(b)
}

/// Mixed-family holder `models_mix` (claude's R8 on A6c/A6d, shape 2 of its
/// (d)). calldata `[n]`: `holders_models`' 252 size-2 models and 256 OUTPUT
/// clones (1,016 BTreeMap nodes in the 256-B order), then r1 a size-`n` model
/// with `n` linear coefficients written in `linear_anchored`'s order, spending
/// the rest of the cap in the same run. Succeeds.
fn prog_models_mix() -> Vec<u8> {
    let mut b = InstructionBuilder::new();
    b.emit_push(0).emit(I::Input { reg: R(0) });
    for i in 4..=255u8 {
        b.emit_push(2).emit(I::Bqmx { reg: R(i) });
        b.emit_push(0).emit_push(1).emit(I::SetLine { reg: R(i) });
        b.emit_push(0)
            .emit_push(1)
            .emit_push(1)
            .emit(I::SetQuad { reg: R(i) });
    }
    for s in 0..256u16 {
        let r = 4 + u8::try_from(s % 252).expect("fits");
        b.emit_push(i64::from(s)).emit(I::Output { reg: R(r) });
    }
    b.emit(I::Load { reg: R(0) }).emit(I::Bqmx { reg: R(1) });
    b.emit_push(0).emit_push(5).emit(I::Range {});
    b.emit(I::Lidx { reg: R(2) })
        .emit(I::Load { reg: R(2) })
        .emit_push(1)
        .emit(I::SetLine { reg: R(1) });
    b.emit(I::Next {});
    b.emit_push(0)
        .emit(I::Load { reg: R(0) })
        .emit_push(5)
        .emit(I::Sub {})
        .emit(I::Range {});
    b.emit(I::Lidx { reg: R(2) })
        .emit(I::Load { reg: R(0) })
        .emit(I::Dec {})
        .emit(I::Load { reg: R(2) })
        .emit(I::Sub {})
        .emit_push(1)
        .emit(I::SetLine { reg: R(1) });
    b.emit(I::Next {});
    b.emit(I::Halt {});
    encode(b)
}

/// Mixed-family holder `holders_iter` (claude's follow-up R8 on A6c/A6d).
/// calldata `[e]`: r1 an `e`-element vec; r0 and r4..r255 `e`-element samples
/// (253); 256 OUTPUT clones of r4; then `MaxLoopDepth` nested `ITER r1` over
/// [0, e), each copying `e` elements into its frame; then, innermost, the
/// type-confused `EQUALITY r2(int), r1, r1` and its two clones. Every holder
/// slot a run has -- registers, OUTPUT slots, loop frames -- in one order.
fn prog_holders_iter() -> Vec<u8> {
    let depth = <quip_protocol_runtime::configs::MaxLoopDepth as Get<u32>>::get();
    let mut b = InstructionBuilder::new();
    b.emit_push(0).emit(I::Input { reg: R(3) });
    b.emit(I::VecI { reg: R(1) });
    b.emit_push(0).emit(I::Load { reg: R(3) }).emit(I::Range {});
    b.emit_push(0).emit(I::VecPush { reg: R(1) });
    b.emit(I::Next {});
    b.emit(I::Load { reg: R(3) }).emit(I::Bsmx { reg: R(0) });
    for i in 4..=255u8 {
        b.emit(I::Load { reg: R(3) }).emit(I::Bsmx { reg: R(i) });
    }
    for s in 0..256u16 {
        b.emit_push(i64::from(s)).emit(I::Output { reg: R(4) });
    }
    b.emit_push(7).emit(I::Stow { reg: R(2) });
    for _ in 0..depth {
        b.emit_push(0)
            .emit(I::Load { reg: R(3) })
            .emit(I::Iter { reg: R(1) });
    }
    b.emit_push(0).emit_push(1);
    b.emit(I::Equality {
        model: R(2),
        indices: R(1),
        coeffs: R(1),
    });
    for _ in 0..depth {
        b.emit(I::Next {});
    }
    b.emit(I::Halt {});
    encode(b)
}

/// Charges a holder program makes: 252 registers and 256 OUTPUT clones of
/// `per` bytes each, plus a margin for the INPUT register.
fn holders_charge(per: u64) -> u64 {
    (252 + 256) * per + 64
}

/// The holder runs at emulated cap `l`, each with its designed outcome. Every
/// run is bounded by its real charge (the rates above) and built through
/// [`Chain::legal_call`], which checks natively that a chain whose real cap is
/// `l` makes the same run; the emulating chain's 1 MiB cap would otherwise
/// admit runs no chain at `l` can make (claude's R8 on A6c/A6d: the 20.88·L'
/// that holder iii measured at 256 KiB was such an artifact).
/// - `holders_samples` in every order its 508 holders fit, with
///   e = chunk/16 + 1, 256 output slots; succeeds;
/// - `holders_models` in the 256-B order, 256 output slots; succeeds;
/// - `stack_loop` once (holder ii); succeeds;
/// - `typeconf_equality` and `typeconf_atleastw` (holder iii) in every order
///   an e = chunk/16 + 1 vec fits at 16 B an element, faulting after their
///   clones ([`post_clone_code`]);
/// - `holders_typeconf_equality` and `holders_typeconf_atleastw` in every
///   order the sample holders and the vec fit: holder iii's clones made while
///   every holder is live (A6 shape 2); faulting after the clones;
/// - `atleastw_slack` in every order until the run stops succeeding at a real
///   cap of `l`, so it reaches the success path's uncharged temporaries
///   (A6 shape 1, kimi's R8 on A6c/A6d); succeeds;
/// - `mix_clone` in every order c <= l/2: samples, a vec and its two clones in
///   one run (claude's R8 on A6c/A6d); faulting after the clones;
/// - `models_mix` once: the model holders and an anchored model spending the
///   rest of `l` in one run (claude's R8 on A6c/A6d); succeeds;
/// - `holders_iter` in every order its holders fit: every holder slot a run
///   has (253 samples, 256 OUTPUT clones, `MaxLoopDepth` ITER frames) plus a
///   vec and its two clones in one order (claude's follow-up R8); faulting
///   after the clones.
///
/// Clone holders go through [`Chain::legal_clone_call`] instead, which
/// compares the run up to the clone opcode across caps.
fn holder_sweep(chain: &Chain, l: u64, ms: u64) -> Vec<(String, RuntimeCall, Option<u8>)> {
    let mut out = Vec::new();
    let ok = |out: &mut Vec<(String, RuntimeCall, Option<u8>)>,
              name: String,
              (call, r): (RuntimeCall, Result<(), xqvm::Error>)| {
        assert!(r.is_ok(), "{name}: designed to succeed, got {r:?}");
        out.push((name, call, None));
    };
    // Every order the 508 holders fit: e = chunk/16 + 1 elements, just over
    // half the chunk, charged 8 B each (a sample and its OUTPUT clone).
    let mut chunk = 8u64;
    loop {
        let e = chunk / 16 + 1;
        if holders_charge(VARIABLE_BYTES * e) > l {
            break;
        }
        let steps = ((600 * e + 20_000).saturating_mul(5) / 4).min(ms);
        ok(
            &mut out,
            format!("holders_samples e={e}"),
            chain.legal_call("holders_samples", &[e as i64], steps, 256, l),
        );
        chunk <<= 1;
    }
    if holders_charge(96) <= l {
        ok(
            &mut out,
            "holders_models".into(),
            chain.legal_call("holders_models", &[], 20_000, 256, l),
        );
    }
    ok(
        &mut out,
        "stack_loop".into(),
        chain.legal_call("stack_loop", &[], (8 * VM_STACK_LIMIT as u64).min(ms), 0, l),
    );
    // Holder iii, each order a vec of e = chunk/16 + 1 elements lands in: the
    // INPUT and STOW integers plus the vec at 16 B an element must fit; its
    // two clones are uncharged.
    let mut chunk = 16u64;
    loop {
        let e = chunk / 16 + 1;
        if VEC_ELEMENT_BYTES * e + 2 * VARIABLE_BYTES > l {
            break;
        }
        for (name, atleastw) in [("typeconf_equality", false), ("typeconf_atleastw", true)] {
            let probe = native_run(
                &prog_typeconf(atleastw),
                &[e as i64],
                ms,
                0,
                max_vm_memory(),
            );
            let steps = step_budget(probe.steps).min(ms);
            let (call, code) = chain.legal_clone_call(name, &[e as i64], steps, 0, l, 3);
            out.push((format!("{name} e={e}"), call, Some(code)));
        }
        chunk <<= 1;
    }
    // A6 shape 2: holder iii while the sample holders are live, in every order
    // they and the vec fit: INPUT and STOW integers, 251 samples and 256
    // OUTPUT clones of e elements, and the vec.
    let mut chunk = 8u64;
    loop {
        let e = chunk / 16 + 1;
        if (251 + 256) * VARIABLE_BYTES * e + VEC_ELEMENT_BYTES * e + 2 * VARIABLE_BYTES > l {
            break;
        }
        for (name, atleastw) in [
            ("holders_typeconf_equality", false),
            ("holders_typeconf_atleastw", true),
        ] {
            let bytes = prog_holders_typeconf(atleastw);
            let probe = native_run(&bytes, &[e as i64], ms, 256, max_vm_memory());
            let steps = step_budget(probe.steps).min(ms);
            let (call, code) = chain.legal_clone_call(name, &[e as i64], steps, 256, l, 2);
            out.push((format!("{name} e={e}"), call, Some(code)));
        }
        chunk <<= 1;
    }
    // A6 shape 1: ATLEASTW's success path, in every order its vecs reach
    // while the run still succeeds at a real cap of `l` (the quadratic
    // expansion charge ends it at a few hundred elements).
    let mut slack_runs = 0usize;
    let mut chunk = 16u64;
    loop {
        let e = chunk / 16 + 1;
        let probe = native_run(&prog_atleastw_slack(), &[e as i64], ms, 0, l);
        if probe.result.is_err() {
            println!(
                "atleastw_slack at l={l}: e={e} no longer succeeds ({:?}); sweep ends",
                probe.result
            );
            break;
        }
        // The run took the slack path (claude's R8 on A6c..A6f): weights of
        // one and k = 1 leave an excess of e - 1, so bit_length(e - 1) slack
        // variables, and `memory_used` must be exactly the INPUT integer, the
        // two vecs, the size-1 model's variable, the slack variables and the
        // expansion charge over N = e + slacks terms (24·N² + 8·N).
        let slacks = u64::from(u64::BITS - (e - 1).leading_zeros());
        let n_terms = e + slacks;
        let expected_used = VARIABLE_BYTES
            + 2 * VEC_ELEMENT_BYTES * e
            + VARIABLE_BYTES
            + VARIABLE_BYTES * slacks
            + 24 * n_terms * n_terms
            + 8 * n_terms;
        assert!(
            slacks >= 1 && probe.used == expected_used,
            "atleastw_slack e={e}: {slacks} slacks, memory_used {} (expected {expected_used})",
            probe.used
        );
        let steps = step_budget(probe.steps).min(ms);
        let (call, r) = chain.legal_call("atleastw_slack", &[e as i64], steps, 0, l);
        assert!(
            r.is_ok(),
            "atleastw_slack e={e}: designed to succeed, got {r:?}"
        );
        out.push((format!("atleastw_slack e={e}"), call, None));
        slack_runs += 1;
        chunk <<= 1;
    }
    assert!(
        slack_runs >= 4,
        "atleastw_slack at l={l}: only {slack_runs} orders reach the success path (want >= 4)"
    );
    // mix_clone, each order c <= l/2: k samples of n = c/16 + 1 elements and a
    // vec of e = c/16 + 1, after the three INPUT and one STOW integers.
    let mut chunk = 32u64;
    loop {
        let n = chunk / 16 + 1;
        let e = chunk / 16 + 1;
        let fixed = 4 * VARIABLE_BYTES + VEC_ELEMENT_BYTES * e;
        if fixed > l {
            break;
        }
        let k = ((l - fixed) / (VARIABLE_BYTES * n)).min(251);
        let calldata = [n as i64, k as i64, e as i64];
        let probe = native_run(&prog_mix_clone(), &calldata, ms, 0, max_vm_memory());
        let steps = step_budget(probe.steps).min(ms);
        let (call, code) = chain.legal_clone_call("mix_clone", &calldata, steps, 0, l, 3);
        out.push((
            format!("mix_clone c={chunk} n={n} k={k} e={e}"),
            call,
            Some(code),
        ));
        chunk <<= 1;
    }
    // holders_iter, each order: the INPUT and STOW integers, the vec at 16 B
    // an element, 253 samples, 256 OUTPUT clones and `MaxLoopDepth` ITER
    // frames of e elements at 8 B each.
    let depth = u64::from(<quip_protocol_runtime::configs::MaxLoopDepth as Get<u32>>::get());
    let mut chunk = 16u64;
    loop {
        let e = chunk / 16 + 1;
        let charge =
            2 * VARIABLE_BYTES + VEC_ELEMENT_BYTES * e + (253 + 256 + depth) * VARIABLE_BYTES * e;
        if charge > l {
            break;
        }
        let probe = native_run(&prog_holders_iter(), &[e as i64], ms, 256, max_vm_memory());
        let steps = step_budget(probe.steps).min(ms);
        let (call, code) = chain.legal_clone_call("holders_iter", &[e as i64], steps, 256, l, 2);
        out.push((format!("holders_iter c={chunk} e={e}"), call, Some(code)));
        chunk <<= 1;
    }
    // models_mix once: the 508 model holders (96 B each), the INPUT integer
    // and an anchored model of n variables at 40 B each (a variable and a
    // linear entry), within `l`.
    let holders = 508 * 96 + VARIABLE_BYTES;
    if holders + 256 < l {
        let n = (l - holders - 256) / 40;
        let probe = native_run(&prog_models_mix(), &[n as i64], ms, 256, l);
        let steps = step_budget(probe.steps).min(ms);
        let (call, r) = chain.legal_call("models_mix", &[n as i64], steps, 256, l);
        assert!(
            r.is_ok(),
            "models_mix n={n}: designed to succeed, got {r:?}"
        );
        out.push((format!("models_mix n={n}"), call, None));
    } else {
        panic!("models_mix: its 508 holders ({holders} B) do not fit under l = {l} B");
    }
    out
}

fn prog_halt() -> Vec<u8> {
    let mut b = InstructionBuilder::new();
    b.emit(I::Halt {});
    encode(b)
}

fn outcome(r: &ApplyExtrinsicResult) -> String {
    match r {
        Ok(Ok(())) => "ok".into(),
        Ok(Err(e)) => format!("{e:?}").chars().take(80).collect(),
        Err(e) => format!("INVALID {e:?}"),
    }
}

/// The xqvm pallet's index in the runtime, and the designed post-allocation
/// faults (pallet error indices; `designed_fault_codes_are_the_pallet_errors`
/// pins them to the enum). A `samples` run with energy=1 and n > 1 computes
/// ENERGY of a size-1 model against an n-variable sample and faults on the
/// size mismatch; a `vec` run faults in EQUALITY over the built vectors.
const XQVM_PALLET_INDEX: u8 = 8;
const SAMPLES_ENERGY_FAULT: u8 = 30;
/// (`VmMemoryLimitExceeded`; also holder iii's fault at larger vecs.)
const VEC_EQUALITY_FAULT: u8 = 19;
/// Holder (iii)'s designed fault: the model register holds an integer.
const REGISTER_TYPE_FAULT: u8 = 21;
/// Holder (i)'s designed fault: the 8,193rd value.
const STACK_OVERFLOW_FAULT: u8 = 16;

/// `r` is the designed outcome: success (`None`) or exactly the xqvm module
/// error `Some(code)`. Any other result -- an early fault that never built
/// what the run is there to measure -- panics, naming `what`.
fn assert_designed_outcome(r: &ApplyExtrinsicResult, expect: Option<u8>, what: &str) {
    match expect {
        None => assert!(
            matches!(r, Ok(Ok(()))),
            "{what}: expected success, got {}",
            outcome(r)
        ),
        Some(code) => assert!(
            matches!(
                r,
                Ok(Err(sp_runtime::DispatchError::Module(m)))
                    if m.index == XQVM_PALLET_INDEX && m.error[0] == code
            ),
            "{what}: expected xqvm module error {code}, got {}",
            outcome(r)
        ),
    }
}

/// The designed outcome of an `order_sweep` run, by its label: `samples/o0`
/// (n = 1, the size-1 model matches) succeeds; every other `samples/o*` faults
/// on the size mismatch; `vec+equality` faults in EQUALITY by design; the rest
/// succeed.
fn sweep_designed_outcome(name: &str) -> Option<u8> {
    match name {
        "samples/o0" => None,
        n if n.starts_with("samples/") => Some(SAMPLES_ENERGY_FAULT),
        "vec+equality" => Some(VEC_EQUALITY_FAULT),
        _ => None,
    }
}

#[test]
fn designed_fault_codes_are_the_pallet_errors() {
    use frame_support::traits::PalletInfoAccess;
    assert_eq!(
        pallet_xqvm::Pallet::<Runtime>::index(),
        usize::from(XQVM_PALLET_INDEX)
    );
    assert_eq!(
        pallet_xqvm::Error::<Runtime>::VmSizeMismatch.encode(),
        [SAMPLES_ENERGY_FAULT]
    );
    assert_eq!(
        pallet_xqvm::Error::<Runtime>::VmMemoryLimitExceeded.encode(),
        [VEC_EQUALITY_FAULT]
    );
    assert_eq!(
        pallet_xqvm::Error::<Runtime>::VmRegisterType.encode(),
        [REGISTER_TYPE_FAULT]
    );
    assert_eq!(
        pallet_xqvm::Error::<Runtime>::VmStackOverflow.encode(),
        [STACK_OVERFLOW_FAULT]
    );
}

// ---------------------------------------------------------------------------
// Chain harness
// ---------------------------------------------------------------------------

/// `sc-basic-authorship`'s `MAX_SKIPPED_TRANSACTIONS`.
const MAX_SKIPPED_TRANSACTIONS: usize = 8;

struct Chain {
    executor: Executor,
    genesis: Storage,
    genesis_hash: H256,
    attacker: HybridPair,
    programs: Vec<(&'static str, H256, Vec<u8>)>,
}

impl Chain {
    fn new() -> Self {
        let attacker = HybridPair::from_seed_slice(&[0xA7; 32]).expect("valid seed");
        let attacker_id = account_id_from_public(&attacker.public());
        let mut genesis: Storage = RuntimeGenesisConfig {
            balances: pallet_balances::GenesisConfig {
                balances: vec![(attacker_id, 100_000 * UNIT)],
                ..Default::default()
            },
            ..Default::default()
        }
        .build_storage()
        .expect("genesis builds");
        let mut programs = Vec::new();
        for (name, bytes) in [
            ("auditor", prog_auditor()),
            ("samples", prog_samples()),
            ("vec", prog_vec()),
            ("linear", prog_linear()),
            ("linear_anchored", prog_linear_anchored()),
            ("quad", prog_quad()),
            ("halt", prog_halt()),
            ("fixed_worst", prog_fixed_worst()),
            ("fixed_worst_jumps", prog_fixed_worst_jumps()),
            ("holders_samples", prog_holders_samples()),
            ("holders_models", prog_holders_models()),
            ("fault_at_peak", prog_fault_at_peak()),
            ("stack_loop", prog_stack_loop()),
            ("typeconf_equality", prog_typeconf(false)),
            ("typeconf_atleastw", prog_typeconf(true)),
            ("atleastw_slack", prog_atleastw_slack()),
            ("holders_typeconf_equality", prog_holders_typeconf(false)),
            ("holders_typeconf_atleastw", prog_holders_typeconf(true)),
            ("mix_clone", prog_mix_clone()),
            ("models_mix", prog_models_mix()),
            ("holders_iter", prog_holders_iter()),
        ] {
            let program = xqvm::Program::decode(&bytes).expect("decodes");
            assert_eq!(program.encode(), bytes, "{name}: canonical");
            let verdict = pallet_xqvm::structural_gate(&program);
            println!(
                "program {name}: {} bytes, structural gate {}",
                bytes.len(),
                if verdict.is_ok() {
                    "accepts"
                } else {
                    "REJECTS"
                }
            );
            let hash = BlakeTwo256::hash(&bytes);
            let key = pallet_xqvm::Programs::<Runtime>::hashed_key_for(hash);
            genesis.top.insert(key, bytes.encode());
            programs.push((name, hash, bytes));
        }
        let genesis_hash = TestExternalities::new(genesis.clone())
            .execute_with(|| frame_system::BlockHash::<Runtime>::get(0));
        Self {
            executor: census_executor(),
            genesis,
            genesis_hash,
            attacker,
            programs,
        }
    }

    fn program(&self, name: &str) -> H256 {
        self.programs
            .iter()
            .find(|(n, _, _)| *n == name)
            .expect("known")
            .1
    }

    /// The `execute` call for a run sized for an emulated cap `l`, after
    /// checking natively that a chain whose REAL cap is `l` makes the same run
    /// (claude's R8 on A6c/A6d). The emulating chain's cap is the compiled
    /// `MaxVmMemory`, so a run that fits only under it -- one that would fault
    /// earlier at a real cap of `l` -- would put into the block what no chain
    /// at `l` can, and Σ at `l` would count it. Both native runs use the call's
    /// step limit, output slots and calldata; they must be the same run
    /// ([`NativeRun::same_as`]) holding at most `l`. Returns the call and the
    /// native result, for the caller's designed-outcome check.
    fn legal_call(
        &self,
        name: &str,
        calldata: &[i64],
        step_limit: u64,
        output_slots: u32,
        l: u64,
    ) -> (RuntimeCall, Result<(), xqvm::Error>) {
        let bytes = &self
            .programs
            .iter()
            .find(|(n, _, _)| *n == name)
            .expect("known")
            .2;
        let chain_cap = native_run(bytes, calldata, step_limit, output_slots, max_vm_memory());
        let real_cap = native_run(bytes, calldata, step_limit, output_slots, l);
        assert!(
            chain_cap.used <= l && chain_cap.same_as(&real_cap),
            "{name} {calldata:?} is not a run a chain at a real cap of {l} B makes: \
             at the chain cap {chain_cap:?}, at {l} B {real_cap:?}"
        );
        (
            self.execute_with_outputs(name, calldata, step_limit, output_slots),
            chain_cap.result,
        )
    }

    /// [`Chain::legal_call`] for a clone holder: a run whose last instruction
    /// is the type-confused `EQUALITY`/`ATLEASTW` on `model`, made to fault
    /// after its two clones. The whole run cannot be compared across caps --
    /// the opcode's growth and expansion charges come after the clones and
    /// allocate nothing, but one that fails at a real cap of `l` can pass at
    /// the emulating 1 MiB cap and fault on the step charge or the model type
    /// instead -- so the check is split at the opcode:
    /// - the run up to it ([`truncate_at`]) is the same run at both caps,
    ///   holding at most `l`, so the heap the clones are made into is one a
    ///   chain at `l` reaches;
    /// - the whole run faults after the clones at both caps
    ///   ([`post_clone_code`], non-masking).
    ///
    /// Returns the call and its designed fault code at the chain cap.
    fn legal_clone_call(
        &self,
        name: &str,
        calldata: &[i64],
        step_limit: u64,
        output_slots: u32,
        l: u64,
        model: u8,
    ) -> (RuntimeCall, u8) {
        let bytes = &self
            .programs
            .iter()
            .find(|(n, _, _)| *n == name)
            .expect("known")
            .2;
        let op = clone_op_pos(bytes);
        let prefix = truncate_at(bytes, op);
        let pre_chain = native_run(&prefix, calldata, step_limit, output_slots, max_vm_memory());
        let pre_real = native_run(&prefix, calldata, step_limit, output_slots, l);
        assert!(
            pre_chain.result.is_ok() && pre_chain.used <= l && pre_chain.same_as(&pre_real),
            "{name} {calldata:?}: the run up to the clones at pc {op} is not one a chain at a \
             real cap of {l} B makes: at the chain cap {pre_chain:?}, at {l} B {pre_real:?}"
        );
        let real = native_run(bytes, calldata, step_limit, output_slots, l);
        assert!(
            is_post_clone(&real.result, model, op),
            "{name} {calldata:?} at a real cap of {l} B: {:?} is not a fault after the clones \
             at pc {op}",
            real.result
        );
        let full = native_run(bytes, calldata, step_limit, output_slots, max_vm_memory());
        let code = post_clone_code(&full.result, model, op, &format!("{name} {calldata:?}"));
        (
            self.execute_with_outputs(name, calldata, step_limit, output_slots),
            code,
        )
    }

    /// `call` with its program swapped for `halt`, keeping its calldata,
    /// output slots and step limit, so the extrinsic encodes to the same
    /// length. Calls other than `execute` are kept as they are.
    fn as_halt(&self, call: &RuntimeCall) -> RuntimeCall {
        match call {
            RuntimeCall::Xqvm(pallet_xqvm::Call::execute {
                calldata,
                output_slots,
                step_limit,
                ..
            }) => pallet_xqvm::Call::<Runtime>::execute {
                program_hash: self.program("halt"),
                calldata: calldata.clone(),
                output_slots: *output_slots,
                step_limit: *step_limit,
            }
            .into(),
            other => other.clone(),
        }
    }

    /// The same-count control for a block of `calls`: the same extrinsics,
    /// each `execute` turned into a `halt` run ([`Chain::as_halt`]). Returns
    /// its importer high-water net of the empty block (`empty_import`): the
    /// block-level share -- decoding, per-extrinsic overhead and what the block
    /// allocates when it finalizes, including the allocator doubling the 85th
    /// extrinsic crosses at 256 KiB -- that a Σ measured against an empty
    /// block also contains.
    fn control_import(&self, calls: &[RuntimeCall], empty_import: u32) -> u32 {
        let control: Vec<RuntimeCall> = calls.iter().map(|c| self.as_halt(c)).collect();
        let supplied = control.len();
        let (block, applied) = self.author_fast(control);
        assert_eq!(
            applied.len(),
            supplied,
            "the builder includes every control run"
        );
        let (imported, heap) = self.import(&block);
        assert!(imported.is_ok(), "the control block imports");
        heap.saturating_sub(empty_import)
    }

    /// A fresh state at genesis. It carries `ReadRuntimeVersionExt` (backed by
    /// this executor), as a node's externalities do, so `set_code` and
    /// `apply_authorized_upgrade` can read a code's runtime version
    /// (QUI-2790 D3c); without it that read traps.
    fn state(&self) -> TestExternalities {
        let mut state = TestExternalities::new(self.genesis.clone());
        state.register_extension(sp_core::traits::ReadRuntimeVersionExt::new(
            self.executor.clone(),
        ));
        state
    }

    fn call(&self, state: &mut TestExternalities, method: &str, data: &[u8]) -> Vec<u8> {
        let wasm = WASM_BINARY.expect("wasm");
        let fetcher = WrappedRuntimeCode(wasm.into());
        let code = RuntimeCode {
            code_fetcher: &fetcher,
            heap_pages: None,
            hash: sp_io::hashing::blake2_256(wasm).to_vec(),
        };
        let (result, _) = self.executor.call(
            &mut state.ext(),
            &code,
            method,
            data,
            CallContext::Onchain { import: false },
        );
        result.unwrap_or_else(|e| panic!("{method}: {e}"))
    }

    /// One fresh-heap runtime call; returns (result, address_space_used).
    fn measured(
        &self,
        state: &mut TestExternalities,
        method: &str,
        data: &[u8],
    ) -> (Result<Vec<u8>, String>, u32) {
        let wasm = WASM_BINARY.expect("wasm");
        let blob = RuntimeBlob::uncompress_if_needed(wasm).expect("blob");
        let (result, stats) = self.executor.uncached_call_with_allocation_stats(
            blob,
            &mut state.ext(),
            false,
            method,
            data,
        );
        (
            result.map_err(|e| e.to_string()),
            stats.map(|s| s.address_space_used).unwrap_or_default(),
        )
    }

    fn sign(&self, call: RuntimeCall, nonce: Nonce) -> UncheckedExtrinsic {
        let mut state = self.state();
        self.sign_in(&mut state, call, nonce)
    }

    /// Sign inside an existing externalities (the implicit reads the genesis
    /// block hash from storage). Bulk callers reuse one state to avoid
    /// rebuilding genesis per extrinsic.
    fn sign_in(
        &self,
        state: &mut TestExternalities,
        call: RuntimeCall,
        nonce: Nonce,
    ) -> UncheckedExtrinsic {
        self.sign_by(state, &self.attacker, call, nonce)
    }

    /// Like `sign_in`, signed by `signer`.
    fn sign_by(
        &self,
        state: &mut TestExternalities,
        signer: &HybridPair,
        call: RuntimeCall,
        nonce: Nonce,
    ) -> UncheckedExtrinsic {
        let who = account_id_from_public(&signer.public());
        state.execute_with(|| {
            let ext = native_tx_extension(generic::Era::Immortal, nonce, 0);
            let payload = SignedPayload::new(call.clone(), ext.clone()).expect("payload");
            let sig = payload.using_encoded(|b| HybridTxSignature::sign(signer, b));
            generic::UncheckedExtrinsic::new_signed(call, Address::Id(who), sig, ext).into()
        })
    }

    fn header(&self, slot: u64) -> Header {
        self.header_at(1, self.genesis_hash, slot)
    }

    /// The header to initialize block `number` on `parent` at `slot`.
    fn header_at(&self, number: u32, parent: H256, slot: u64) -> Header {
        let pre = PreDigest::SecondaryPlain(SecondaryPlainPreDigest {
            authority_index: 0,
            slot: Slot::from(slot),
        });
        Header::new(
            number,
            H256::zero(),
            H256::zero(),
            parent,
            Digest {
                logs: vec![DigestItem::PreRuntime(BABE_ENGINE_ID, pre.encode())],
            },
        )
    }

    fn timestamp(slot: u64) -> UncheckedExtrinsic {
        generic::UncheckedExtrinsic::new_bare(
            pallet_timestamp::Call::<Runtime>::set {
                now: SLOT_DURATION * slot,
            }
            .into(),
        )
        .into()
    }

    /// Apply one extrinsic the way `sc-block-builder` does
    /// (`client/block-builder/src/lib.rs`, `push`): inside a storage
    /// transaction that is rolled back when the result is
    /// `Err(TransactionValidityError)` and committed otherwise. Without the
    /// rollback, `frame-executive` has already run `note_extrinsic` for the
    /// rejected extrinsic (`frame/executive/src/lib.rs`, before `apply`), so its
    /// `ExtrinsicData` would leak into the authored state root and the block
    /// could not import. Returns the apply result and, when `measure` is set,
    /// the fresh-heap high-water of the apply.
    fn apply_in_transaction(
        &self,
        state: &mut TestExternalities,
        xt: &UncheckedExtrinsic,
        measure: bool,
    ) -> (ApplyExtrinsicResult, u32) {
        state.execute_with(sp_io::storage::start_transaction);
        let (out, heap) = if measure {
            self.measured(state, "BlockBuilder_apply_extrinsic", &xt.encode())
        } else {
            (
                Ok(self.call(state, "BlockBuilder_apply_extrinsic", &xt.encode())),
                0,
            )
        };
        let out = out.unwrap_or_else(|e| panic!("author traps on apply: {e}"));
        let result = ApplyExtrinsicResult::decode(&mut &out[..]).expect("decodes");
        state.execute_with(|| {
            if result.is_err() {
                sp_io::storage::rollback_transaction();
            } else {
                sp_io::storage::commit_transaction();
            }
        });
        (result, heap)
    }

    /// Build block 1 the way a real block builder does, then `finalize_block`
    /// so the header carries the true state/extrinsics roots.
    ///
    /// Each apply runs in a rolled-back-on-reject storage transaction (see
    /// [`Self::apply_in_transaction`]). An extrinsic whose apply returns
    /// `Err(TransactionValidityError)` (e.g. `ExhaustsResources`) is dropped and
    /// the author moves on, as `sc-basic-authorship` does: it allows
    /// `MAX_SKIPPED_TRANSACTIONS` (8) rejections in total -- the counter is not
    /// reset by a later inclusion -- and ends the block at the next one (its
    /// soft-deadline extension is not modelled; this author is deterministic).
    /// Nonces are assigned at apply time from the count of included signed
    /// extrinsics, as a pool hands the builder the next ready transaction, so a
    /// dropped call does not turn every later call into a future nonce. A
    /// dispatch error `Ok(Err(_))` is a valid, paid extrinsic and is kept.
    ///
    /// Skip model, versus the real author: this harness counts EVERY outer
    /// `Err` as a skip and stops at the eighth. `sc-basic-authorship` (at
    /// sdk 8fcc7e2) counts two kinds of rejection towards its limit of 8 --
    /// a block-size-limit hit (basic_authorship.rs:426-452) and
    /// `ExhaustsResources` (:462-481) -- and drops any other invalid
    /// transaction without counting it (:484); past the limit it keeps trying
    /// until its soft deadline. A case that puts smaller calls after larger
    /// ones (as `g` does with its fillers) can therefore end up with a less
    /// full block than a real author would build, when early rejections are
    /// of an uncounted kind or the soft deadline would have allowed more tries.
    ///
    /// Returns the block, the included apply results in inclusion order, and
    /// the number of dropped calls (skipped plus never tried after the limit).
    fn author_with(
        &self,
        calls: Vec<RuntimeCall>,
        measure: bool,
    ) -> (Block, Vec<(ApplyExtrinsicResult, u32)>, usize) {
        let supplied = calls.len();
        let mut sign_state = self.state();
        let mut state = self.state();
        self.call(
            &mut state,
            "Core_initialize_block",
            &self.header(1).encode(),
        );
        let mut xts = vec![Self::timestamp(1)];
        let (ts, _) = self.apply_in_transaction(&mut state, &xts[0], false);
        assert_eq!(ts, Ok(Ok(())), "timestamp");
        let mut applied = Vec::new();
        let mut skipped = 0usize;
        for call in calls {
            let xt = self.sign_in(&mut sign_state, call, applied.len() as Nonce);
            match self.apply_in_transaction(&mut state, &xt, measure) {
                (Err(_), _) => {
                    if skipped == MAX_SKIPPED_TRANSACTIONS {
                        break;
                    }
                    skipped += 1;
                }
                (ok, heap) => {
                    applied.push((ok, heap));
                    xts.push(xt);
                }
            }
        }
        drop(sign_state);
        // Finalize on a fresh instance so nothing a pooled instance retained
        // from the applies can influence the authored header.
        let (out, _) = self.measured(&mut state, "BlockBuilder_finalize_block", &[]);
        let header = Header::decode(&mut &out.expect("finalize")[..]).expect("header");
        let dropped = supplied - applied.len();
        (
            Block {
                header,
                extrinsics: xts,
            },
            applied,
            dropped,
        )
    }

    /// Author with a per-apply fresh-heap measurement for every included
    /// extrinsic. Returns the block and (apply result, apply heap) per included
    /// extrinsic; the dropped count is `calls.len() - applied.len()`.
    fn author(&self, calls: Vec<RuntimeCall>) -> (Block, Vec<(ApplyExtrinsicResult, u32)>) {
        let (block, applied, _) = self.author_with(calls, true);
        (block, applied)
    }

    /// Like `author`, but applies through the cached executor path (no
    /// per-apply reinstantiation or heap measurement). Used by the combined
    /// test, which authors hundreds of extrinsics and only needs the import
    /// high-water.
    fn author_fast(&self, calls: Vec<RuntimeCall>) -> (Block, Vec<ApplyExtrinsicResult>) {
        let (block, applied, _) = self.author_with(calls, false);
        (block, applied.into_iter().map(|(r, _)| r).collect())
    }

    /// The first call `author_with` would drop, and why: authoring `calls` in order, the index
    /// and refusal of the first whose apply returns `Err` (the builder keeps only the count).
    fn first_refusal(
        &self,
        calls: Vec<RuntimeCall>,
    ) -> Option<(
        usize,
        sp_runtime::transaction_validity::TransactionValidityError,
    )> {
        let mut sign_state = self.state();
        let mut state = self.state();
        self.call(
            &mut state,
            "Core_initialize_block",
            &self.header(1).encode(),
        );
        let (ts, _) = self.apply_in_transaction(&mut state, &Self::timestamp(1), false);
        assert_eq!(ts, Ok(Ok(())), "timestamp");
        let mut included = 0usize;
        for (index, call) in calls.into_iter().enumerate() {
            let xt = self.sign_in(&mut sign_state, call, included as Nonce);
            match self.apply_in_transaction(&mut state, &xt, false) {
                (Err(refusal), _) => return Some((index, refusal)),
                _ => included += 1,
            }
        }
        None
    }

    fn import(&self, block: &Block) -> (Result<Vec<u8>, String>, u32) {
        self.measured(&mut self.state(), "Core_execute_block", &block.encode())
    }

    fn execute(&self, program: &str, calldata: &[i64], step_limit: u64) -> RuntimeCall {
        self.execute_with_outputs(program, calldata, step_limit, 0)
    }

    fn execute_with_outputs(
        &self,
        program: &str,
        calldata: &[i64],
        step_limit: u64,
        output_slots: u32,
    ) -> RuntimeCall {
        pallet_xqvm::Call::<Runtime>::execute {
            program_hash: self.program(program),
            calldata: calldata.to_vec().try_into().expect("calldata bound"),
            output_slots,
            step_limit,
        }
        .into()
    }
}

/// Harness regression (W1-002 R8 F1): a builder-rejected extrinsic must leave
/// no trace in the authored state. The rejected call is a remark one byte over
/// the Normal-class block length, so `CheckWeight` rejects it with
/// `ExhaustsResources` -- after `frame-executive` has already run
/// `note_extrinsic` for it, writing `ExtrinsicData` at the current extrinsic
/// index. A rejection does not advance that index, so a later included
/// extrinsic overwrites the entry; a rejection that is the LAST apply before
/// `finalize_block` is not overwritten, and only the per-apply rollback keeps
/// it out of the state root. Both positions are checked.
#[test]
fn author_rolls_back_a_rejected_extrinsic_and_the_block_imports() {
    let chain = Chain::new();
    let max_len = chain.state().execute_with(|| {
        *<Runtime as frame_system::Config>::BlockLength::get()
            .max
            .get(DispatchClass::Normal)
    }) as usize;
    let remark = |p: usize| -> RuntimeCall {
        frame_system::Call::<Runtime>::remark {
            remark: vec![0u8; p],
        }
        .into()
    };
    for (position, calls, included) in [
        (
            "middle",
            vec![remark(16), remark(max_len + 1), remark(16)],
            2,
        ),
        ("last", vec![remark(16), remark(max_len + 1)], 1),
    ] {
        let (block, applied, dropped) = chain.author_with(calls, false);
        assert_eq!(
            dropped, 1,
            "[{position}] the oversized remark must be dropped"
        );
        assert_eq!(applied.len(), included, "[{position}]");
        assert!(applied.iter().all(|(r, _)| matches!(r, Ok(Ok(())))));
        assert_eq!(block.extrinsics.len(), 1 + included, "[{position}]");
        let (imported, _) = chain.import(&block);
        assert!(
            imported.is_ok(),
            "[{position}] a block authored past a rejected extrinsic must import: {imported:?}"
        );
    }
}

// ---------------------------------------------------------------------------
// 1. PoC at base: direct, faulting, and batch-wrapped.
// ---------------------------------------------------------------------------

#[test]
fn a_poc_direct_faulting_and_batch_wrappers() {
    let chain = Chain::new();
    let ms = max_steps();
    println!("MaxStepLimit = {ms}, MaxVmMemory = {} B", max_vm_memory());
    let sizes = [8_193i64, 16_385, 32_769, 65_537, 1_048_577];
    let step_limit = 2_100_000u64.min(ms);
    let direct: Vec<RuntimeCall> = sizes
        .iter()
        .map(|&s| chain.execute("auditor", &[s], step_limit))
        .collect();

    let (empty, _) = chain.author(vec![]);
    let (_, empty_heap) = chain.import(&empty);
    let (halt_block, halt_applied) = chain.author(vec![chain.execute("halt", &[], 10)]);
    let (_, halt_import) = chain.import(&halt_block);
    println!(
        "baseline: empty-block import {:.2} MiB; HALT execute author {:.2} MiB, import {:.2} MiB",
        mib(empty_heap),
        mib(halt_applied[0].1),
        mib(halt_import)
    );

    let report = |label: &str, calls: Vec<RuntimeCall>| {
        let (block, applied) = chain.author(calls);
        for (r, heap) in &applied {
            println!(
                "  [{label}] author xt {:6.2} MiB  {}",
                mib(*heap),
                outcome(r)
            );
        }
        let (imported, heap) = chain.import(&block);
        println!(
            "  [{label}] IMPORT {:6.2} MiB  {}",
            mib(heap),
            match &imported {
                Ok(_) => "imported".to_string(),
                Err(e) => e
                    .lines()
                    .next()
                    .unwrap_or_default()
                    .chars()
                    .take(120)
                    .collect(),
            }
        );
        imported.is_ok()
    };

    println!("== direct x5 (calls 2-5 fault VmMemoryLimitExceeded)");
    let ok5 = report("direct5", direct.clone());
    println!("== direct x4");
    let ok4 = report("direct4", direct[..4].to_vec());

    let wrap = |kind: &str, call: RuntimeCall| -> RuntimeCall {
        let calls = vec![call];
        match kind {
            "batch" => pallet_utility::Call::<Runtime>::batch {
                calls: calls.into_iter().map(Into::into).collect(),
            }
            .into(),
            "batch_all" => pallet_utility::Call::<Runtime>::batch_all {
                calls: calls.into_iter().map(Into::into).collect(),
            }
            .into(),
            _ => pallet_utility::Call::<Runtime>::force_batch {
                calls: calls.into_iter().map(Into::into).collect(),
            }
            .into(),
        }
    };
    let mut wrapped = Vec::new();
    for kind in ["batch", "batch_all", "force_batch"] {
        println!("== 5 calls each wrapped alone in Utility::{kind}");
        let calls = direct.iter().cloned().map(|c| wrap(kind, c)).collect();
        wrapped.push((kind, report(kind, calls)));
    }
    println!("SUMMARY poc: direct5_imports={ok5} direct4_imports={ok4} wrapped={wrapped:?}");
    // W1-002 regression + mutation control. At the shipped per-run cap
    // (MaxVmMemory = 1 MiB) the whole-block VM growth stays under the runtime
    // heap, so the auditor's attack block -- which trapped every importer at the
    // old 16 MiB cap -- now imports, directly and under every batch wrapper.
    // Reverting MaxVmMemory to 16 MiB fails this test: the block traps on import.
    assert!(
        max_vm_memory() <= SHIPPED_CAP,
        "this regression assumes the shipped cap; MaxVmMemory is {} B",
        max_vm_memory()
    );
    assert!(
        ok5,
        "W1-002 fix: the 5-call attack block must import at the shipped cap"
    );
    assert!(ok4, "four-call block must import");
    for (kind, ok) in &wrapped {
        assert!(
            ok,
            "W1-002 fix: {kind}-wrapped attack block must import at the shipped cap"
        );
    }
}

// ---------------------------------------------------------------------------
// 2. Per-run footprint by allocation family, at emulated and compiled caps.
// ---------------------------------------------------------------------------

#[test]
#[ignore = "V-A step-0 evidence/measurement harness: slow, run manually"]
fn b_per_run_footprint_by_family() {
    let chain = Chain::new();
    let ms = max_steps();
    // The designed post-allocation faults: SAMPLES_ENERGY_FAULT and
    // VEC_EQUALITY_FAULT (module level, pinned to the pallet's enum).
    let (halt_block, halt_applied) = chain.author(vec![chain.execute("halt", &[], 10)]);
    let base_author = halt_applied[0].1;
    let (_, base_import) = chain.import(&halt_block);
    println!(
        "HALT baseline: author apply {:.3} MiB, import {:.3} MiB",
        mib(base_author),
        mib(base_import)
    );
    // importer_net is the binding figure: the whole run executes in the
    // block's single heap. O-A2 is sized against it (adjustment 3).
    println!("family,L_KiB,params,charged_B,author_MiB,author_net_MiB,import_MiB,import_net_MiB,import_ratio_to_L,outcome");
    // Emulated caps stay at or below the compiled 1 MiB cap, with headroom for the
    // k ~ 2 clone overhead (matching `c_block_order_sweep_at_emulated_caps`).
    // The old 16 MiB row is dropped: it exceeds the current cap, so it would
    // fault at `VmMemoryLimitExceeded` before reaching its intended allocation
    // and the measured footprint would be meaningless.
    for l in [MIB / 4, MIB / 2, MIB] {
        // Fifth tuple element: the designed outcome (None = success; Some(code)
        // = the exact post-allocation xqvm fault). energy=0 samples, `linear`
        // and `quad` complete; energy=1 samples and `vec` fault after allocating.
        let mut cases: Vec<(String, &str, Vec<i64>, u64, Option<u8>)> = Vec::new();
        // The full-L cases leave room for the program's own `INPUT` register
        // charges (8 B each), so a case at the compiled cap (L' = 1 MiB) still
        // fits it. The allocation stays in the same allocator order.
        const RUN_OVERHEAD: u64 = 64;
        let fit = l - RUN_OVERHEAD;
        for &(n, energy) in &[
            (fit / 8, 0i64),
            (fit / 8, 1),
            (l / 16 + 1, 1),
            (l / 32 + 1, 1),
        ] {
            let count = (l / (8 * n)).clamp(1, 252);
            cases.push((
                format!("n={n};count={count};energy={energy}"),
                "samples",
                vec![n as i64, count as i64, energy],
                8 * n * count,
                if energy == 0 {
                    None
                } else {
                    Some(SAMPLES_ENERGY_FAULT)
                },
            ));
        }
        for &n in &[l / 32 + 1, fit / 16] {
            cases.push((
                format!("n={n};equality=1"),
                "vec",
                vec![n as i64, 1],
                16 * n,
                Some(VEC_EQUALITY_FAULT),
            ));
        }
        cases.push((
            format!("n={}", l / 40),
            "linear",
            vec![(l / 40) as i64],
            40 * (l / 40),
            None,
        ));
        cases.push((
            format!("n={}", l / 56),
            "quad",
            vec![(l / 56) as i64],
            56 * (l / 56),
            None,
        ));
        for (params, family, calldata, charged, expect) in cases {
            let (block, applied) = chain.author(vec![chain.execute(family, &calldata, ms)]);
            let (r, author_heap) = &applied[0];
            let (_, import_heap) = chain.import(&block);
            let import_net = import_heap.saturating_sub(base_import);

            // Encode each case's designed outcome and assert exactly that: a
            // success, or the specific post-allocation xqvm fault. (The old
            // blanket `Ok(Ok(()))` wrongly treated the designed faults as
            // failures.)
            match expect {
                None => assert!(
                    matches!(r, Ok(Ok(()))),
                    "{family} ({params}) at L={} KiB: expected success, got {}",
                    l / KIB,
                    outcome(r),
                ),
                Some(code) => assert!(
                    matches!(
                        r,
                        Ok(Err(sp_runtime::DispatchError::Module(m)))
                            if m.index == XQVM_PALLET_INDEX && m.error[0] == code
                    ),
                    "{family} ({params}) at L={} KiB: expected xqvm module error {code}, got {}",
                    l / KIB,
                    outcome(r),
                ),
            }
            // Separately prove the target allocation really happened: the
            // importer footprint is a large fraction of the charged bytes, which
            // an early compiled-cap `VmMemoryLimitExceeded` (footprint ~0) could
            // not reach. Measured ratios run 0.78..2.02, so charged/2 is a safe
            // floor that still excludes a rejected allocation.
            assert!(
                u64::from(import_net) >= charged / 2,
                "{family} ({params}) at L={} KiB: footprint {import_net} B < charged/2 \
                 ({} B) -- allocation did not reach its target (early VmMemoryLimitExceeded?)",
                l / KIB,
                charged / 2,
            );

            // `vec` faults with VmMemoryLimitExceeded (19) by design, but an early
            // cap fault inside the VECPUSH loop would report the same code, and
            // the charged/2 footprint floor is met before EQUALITY is reached.
            // Pin the fault to EQUALITY itself: rerun the program natively at
            // the same memory and step limits and compare the fault offset.
            if family == "vec" {
                let program = xqvm::Program::decode(&prog_vec()).expect("decodes");
                let equality = xqvm::InstructionStream::new(program.code())
                    .filter_map(Result::ok)
                    .find(|(_, _, instr)| matches!(instr, I::Equality { .. }))
                    .map(|(pos, _, _)| pos)
                    .expect("prog_vec contains EQUALITY");
                let mut vm = xqvm::Vm::new();
                vm.set_memory_limit(max_vm_memory())
                    .set_step_limit(ms)
                    .set_calldata(calldata.iter().map(|&v| xqvm::RegVal::Int(v)).collect());
                let fault = vm.run(&program).expect_err("vec run faults");
                assert!(
                    matches!(fault, xqvm::Error::MemoryLimitExceeded { pos, .. } if pos == equality),
                    "{family} ({params}) at L={} KiB: expected the memory fault at EQUALITY \
                     (offset {equality}), got {fault:?}",
                    l / KIB,
                );
            }

            println!(
                "{family},{},{params},{charged},{:.3},{:.3},{:.3},{:.3},{:.2},{}",
                l / KIB,
                mib(*author_heap),
                mib(author_heap.saturating_sub(base_author)),
                mib(import_heap),
                mib(import_net),
                f64::from(import_net) / l as f64,
                outcome(r)
            );
        }
    }
}

// ---------------------------------------------------------------------------
// 3. Block-level order sweep at emulated caps, then import.
// ---------------------------------------------------------------------------

/// Mixed-family order sweep (correction 2). One run per allocator order filled
/// with samples (chunk `8 << o`, + ENERGY clone), PLUS one full-L run for each
/// family that fills small orders many sample buffers cannot reach:
///   - `linear`:  BTreeMap<usize,i64> leaf + internal node chunks,
///   - `quad`:    BTreeMap<(usize,usize),i64> node chunks,
///   - `vec`:     the vec<int> buffer order + the EQUALITY double-clone.
/// Each run charges <= `l`, so under a real cap L'=l none reaches the compiled
/// 1 MiB cap.
///
/// Every order a charge of <= `l` can reach is swept, which is NOT `chunk <= l`:
/// the top reachable order is next_pow2(l). At a non-power-of-two `l` (the
/// 1.5 MiB tried in dc3aa33) the charged sample itself -- chunk/16 + 1
/// elements, just over half of the next_pow2(l) chunk, still <= `l` -- lands in
/// the order above `l`'s, and its uncharged ENERGY clone doubles it there
/// (kimi's R8 on dc3aa33; Σ 29.5225·L at 1.5 MiB before the holder classes).
/// The shipped cap is a power of two for that reason. The loop runs while that
/// smallest occupant fits; at a power-of-two `l` it stops at `l`, as before.
fn order_sweep(chain: &Chain, l: u64, ms: u64) -> Vec<(String, RuntimeCall, u64)> {
    let mut out = Vec::new();
    let mut chunk = 8u64;
    let mut order = 0u32;
    loop {
        let n = if chunk == 8 { 1 } else { chunk / 16 + 1 };
        if 8 * n > l {
            break;
        }
        let count = (l / (8 * n)).clamp(1, 252);
        let charged = 8 * n * count;
        assert!(charged <= l);
        let steps_needed = ((n + 8) * (count + 2) + 4 * 256 + 1_000).min(ms);
        let (call, _) =
            chain.legal_call("samples", &[n as i64, count as i64, 1], steps_needed, 0, l);
        out.push((format!("samples/o{order}"), call, charged));
        chunk <<= 1;
        order += 1;
    }
    for (name, per) in [("linear", 40), ("linear_anchored", 40), ("quad", 56)] {
        let (call, _) = chain.legal_call(name, &[(l / per) as i64], ms, 0, l);
        out.push((name.into(), call, per * (l / per)));
    }
    // Non-masking: its designed `MemoryLimitExceeded` must come from the
    // EQUALITY after the clones, not from the VECPUSH that builds the vec.
    let (call, r) = chain.legal_call("vec", &[(l / 32 + 1) as i64, 1], ms, 0, l);
    post_clone_code(&r, 3, clone_op_pos(&prog_vec()), "vec+equality");
    out.push(("vec+equality".into(), call, 16 * (l / 32 + 1)));
    out
}

#[test]
#[ignore = "V-A step-0 evidence/measurement harness: slow, run manually"]
fn c_block_order_sweep_at_emulated_caps() {
    let chain = Chain::new();
    let ms = max_steps();
    let (empty, _) = chain.author(vec![]);
    let (_, empty_import) = chain.import(&empty);
    println!("empty-block import {:.3} MiB", mib(empty_import));
    // Mixed-family sweep is capped at 1 MiB: the linear/quad families build
    // ~l/40 and ~l/56 interpreted BTreeMap inserts each, so 2-4 MiB runs take
    // minutes in debug Wasm for no new information -- the ratio is linear in L'
    // (confirmed below) and the samples-only sweep already covered 2-4 MiB.
    println!("L_KiB,runs,block_bytes,author_max_MiB,import_MiB,import_minus_empty_MiB,ratio_to_L,n_faults");
    for l in [256 * KIB, 512 * KIB, MIB] {
        let sweep = order_sweep(&chain, l, ms);
        let calls: Vec<RuntimeCall> = sweep.iter().map(|(_, c, _)| c.clone()).collect();
        let (block, applied) = chain.author(calls);
        assert_eq!(applied.len(), sweep.len(), "every sweep run is included");
        for ((name, _, _), (r, _)) in sweep.iter().zip(&applied) {
            assert_designed_outcome(
                r,
                sweep_designed_outcome(name),
                &format!("census c {name} at L'={} KiB", l / KIB),
            );
        }
        let author_max = applied.iter().map(|(_, h)| *h).max().unwrap_or_default();
        let n_faults = applied
            .iter()
            .filter(|(r, _)| !matches!(r, Ok(Ok(()))))
            .count();
        let (imported, heap) = chain.import(&block);
        let net = heap.saturating_sub(empty_import);
        println!(
            "{},{},{},{:.3},{:.3},{:.3},{:.2},{}",
            l / KIB,
            sweep.len(),
            block.encode().len(),
            mib(author_max),
            mib(heap),
            mib(net),
            f64::from(net) / l as f64,
            n_faults
        );
        assert!(
            imported.is_ok(),
            "mixed sweep at L'={} KiB must import",
            l / KIB
        );
    }
}

// ---------------------------------------------------------------------------
// 4. Block residency: valid blocks, imported through finalize (A6h).
//
// Until A6h this section measured hand-built or nonce-repeating blocks that
// the importer rejects at apply or at `final_checks`. Those never finalize,
// and missed what `finalize` allocates (the `ExtrinsicData` re-read and the
// extrinsics-root encoding), several MiB at a full block. Census d now
// measures blocks the builder admitted, imported through finalize, and keeps
// a copy of each trapped at the last apply (no finalize) only as a control.
// ---------------------------------------------------------------------------

/// The body length the importer actually holds per extrinsic: `OpaqueExtrinsic`
/// stores the extrinsic body WITHOUT the outer SCALE compact length prefix
/// (sp-runtime lib.rs:990). Round `xt` through that type to get the exact
/// resident length, so padding targets the body, not the prefixed encoding.
fn opaque_body_len(xt: &UncheckedExtrinsic) -> usize {
    let enc = xt.encode();
    sp_runtime::OpaqueExtrinsic::try_from_encoded_extrinsic(&enc)
        .expect("round-trips to opaque")
        .inner()
        .len()
}

/// The largest `payload` for which `make(payload)` alone is admitted by the
/// builder, by bisection over single-extrinsic blocks; `lo` must be admitted
/// and `hi` refused, so `payload + 1` is refused (QUI-2548: the per-class
/// `BlockLength` counts the header and digest too, so this is the measured
/// limit rather than one derived from the constant).
fn largest_admitted_alone(
    chain: &Chain,
    make: &dyn Fn(usize) -> RuntimeCall,
    mut lo: usize,
    mut hi: usize,
) -> usize {
    let admitted = |p: usize| chain.author_fast(vec![make(p)]).0.extrinsics.len() == 2;
    assert!(admitted(lo), "bisection: {lo} is admitted");
    assert!(!admitted(hi), "bisection: {hi} is refused");
    while lo + 1 < hi {
        let mid = (lo + hi) / 2;
        if admitted(mid) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    lo
}

/// One item of a block built by [`author_items`]: a call the attacker signs
/// at its live nonce, or a ready extrinsic (an unsigned `eth_transact`).
enum Item {
    Signed(RuntimeCall),
    Raw(UncheckedExtrinsic),
}

/// Author a block mixing signed calls and ready extrinsics, as the builder
/// does: an extrinsic that fails to apply is skipped (claude_reviewer's
/// `author_items`, A10 R8). Returns the block and each item's apply result.
fn author_items(chain: &Chain, items: Vec<Item>) -> (Block, Vec<ApplyExtrinsicResult>) {
    let (block, results, ()) = author_items_probed(chain, items, || ());
    (block, results)
}

/// [`author_items`], also reading `probe` in the authored state after finalize: what the block's
/// extrinsics actually did, which an `Ok` apply result alone doesn't show for an `eth_transact`
/// (a reverted one is `Ok` too).
fn author_items_probed<T>(
    chain: &Chain,
    items: Vec<Item>,
    probe: impl FnOnce() -> T,
) -> (Block, Vec<ApplyExtrinsicResult>, T) {
    let who = account_id_from_public(&chain.attacker.public());
    let mut sign_state = chain.state();
    let mut state = chain.state();
    chain.call(
        &mut state,
        "Core_initialize_block",
        &chain.header(1).encode(),
    );
    let mut xts = vec![Chain::timestamp(1)];
    let (ts, _) = chain.apply_in_transaction(&mut state, &xts[0], false);
    assert_eq!(ts, Ok(Ok(())), "timestamp");
    let mut results = Vec::new();
    let mut skipped = 0usize;
    for item in items {
        let xt = match item {
            Item::Signed(call) => {
                let nonce =
                    state.execute_with(|| frame_system::Pallet::<Runtime>::account_nonce(&who));
                chain.sign_in(&mut sign_state, call, nonce)
            }
            Item::Raw(xt) => xt,
        };
        let (r, _) = chain.apply_in_transaction(&mut state, &xt, false);
        let failed = r.is_err();
        results.push(r);
        if failed {
            skipped += 1;
            if skipped > MAX_SKIPPED_TRANSACTIONS {
                break;
            }
        } else {
            xts.push(xt);
        }
    }
    drop(sign_state);
    let (out, _) = chain.measured(&mut state, "BlockBuilder_finalize_block", &[]);
    let header = Header::decode(&mut &out.expect("finalize")[..]).expect("header");
    let probed = state.execute_with(probe);
    (
        Block {
            header,
            extrinsics: xts,
        },
        results,
        probed,
    )
}

/// An unsigned `eth_transact` carrying `payload`.
fn eth_bare(payload: Vec<u8>) -> UncheckedExtrinsic {
    generic::UncheckedExtrinsic::new_bare(
        pallet_revive::Call::<Runtime>::eth_transact { payload }.into(),
    )
    .into()
}

/// The signed RLP payload of a legacy transaction from `eth` on `chain`.
fn eth_payload(
    chain: &Chain,
    eth: &pallet_revive::evm::Account,
    to: Option<sp_core::H160>,
    input: Vec<u8>,
    gas: sp_core::U256,
) -> Vec<u8> {
    eth_payload_at(chain, eth, to, input, gas, 0)
}

/// Like `eth_payload`, at `nonce`.
fn eth_payload_at(
    chain: &Chain,
    eth: &pallet_revive::evm::Account,
    to: Option<sp_core::H160>,
    input: Vec<u8>,
    gas: sp_core::U256,
    nonce: u64,
) -> Vec<u8> {
    use pallet_revive::evm::{Bytes, TransactionLegacyUnsigned, TransactionUnsigned};
    let (chain_id, base_fee) = chain.state().execute_with(|| {
        (
            <<Runtime as pallet_revive::Config>::ChainId as Get<u64>>::get(),
            pallet_revive::Pallet::<Runtime>::evm_base_fee(),
        )
    });
    let tx = TransactionLegacyUnsigned {
        chain_id: Some(sp_core::U256::from(chain_id)),
        gas,
        gas_price: base_fee,
        input: Bytes(input),
        nonce: sp_core::U256::from(nonce),
        to,
        value: sp_core::U256::zero(),
        ..Default::default()
    };
    eth.sign_transaction(TransactionUnsigned::TransactionLegacyUnsigned(tx))
        .signed_payload()
}

/// The signed RLP payload of an EIP-1559 transaction from `eth` on `chain`,
/// carrying `access_list` (part of the signed RLP).
fn eth_payload_1559(
    chain: &Chain,
    eth: &pallet_revive::evm::Account,
    to: Option<sp_core::H160>,
    input: Vec<u8>,
    access_list: pallet_revive::evm::AccessList,
    gas: sp_core::U256,
) -> Vec<u8> {
    use pallet_revive::evm::{Bytes, Transaction1559Unsigned, TransactionUnsigned};
    let (chain_id, base_fee) = chain.state().execute_with(|| {
        (
            <<Runtime as pallet_revive::Config>::ChainId as Get<u64>>::get(),
            pallet_revive::Pallet::<Runtime>::evm_base_fee(),
        )
    });
    let tx = Transaction1559Unsigned {
        chain_id: sp_core::U256::from(chain_id),
        gas,
        gas_price: base_fee,
        max_fee_per_gas: base_fee,
        max_priority_fee_per_gas: sp_core::U256::zero(),
        input: Bytes(input),
        nonce: sp_core::U256::zero(),
        to,
        value: sp_core::U256::zero(),
        access_list,
        ..Default::default()
    };
    eth.sign_transaction(TransactionUnsigned::Transaction1559Unsigned(tx))
        .signed_payload()
}

/// `addresses` entries of `keys` storage keys each.
fn eth_access_list(addresses: u8, keys: u8) -> pallet_revive::evm::AccessList {
    (0..addresses)
        .map(|a| pallet_revive::evm::AccessListEntry {
            address: sp_core::H160::repeat_byte(a.wrapping_add(1)),
            storage_keys: (0..keys)
                .map(|k| H256::repeat_byte(k.wrapping_add(1)))
                .collect(),
        })
        .collect()
}

/// A call to an account with no code whose payload is exactly `len` bytes.
fn eth_call_payload_of_len(
    chain: &Chain,
    eth: &pallet_revive::evm::Account,
    len: usize,
    gas: sp_core::U256,
) -> Vec<u8> {
    let to = Some(sp_core::H160::repeat_byte(0x11));
    let mut input = len - 512;
    for _ in 0..8 {
        let p = eth_payload(chain, eth, to, vec![0x5a; input], gas);
        if p.len() == len {
            return p;
        }
        input = input + len - p.len();
    }
    panic!("no input gives a {len}-B payload");
}

/// The input of the largest instantiate revive accepts at dispatch: a PVM blob
/// header naming exactly `REVIVE_BLOB_BYTES`, then `REVIVE_CALLDATA_BYTES` of
/// constructor data.
fn largest_pvm_instantiate_input() -> Vec<u8> {
    let blob = REVIVE_BLOB_BYTES as usize;
    let mut input = vec![0u8; blob + REVIVE_CALLDATA_BYTES as usize];
    input[..4].copy_from_slice(b"PVM\0");
    input[5..13].copy_from_slice(&(blob as u64).to_le_bytes());
    input
}

/// A10b (QUI-2548 follow-up): an `eth_transact` over
/// `MAX_ETH_TRANSACT_PAYLOAD` is invalid in every block. The builder's apply
/// refuses it with `Custom(ETH_TRANSACT_PAYLOAD_TOO_LARGE)` -- the same
/// `Checkable::check` an importer's `apply_extrinsic` runs -- so it is never
/// included, and a block carrying it anyway does not import, while the same
/// block without it does. (The executor reports a Wasm trap without the
/// runtime's panic message, so the import failure itself is not attributed
/// by its text.) The payload is not even RLP: the cap is checked before any
/// decode.
#[test]
fn a_block_with_an_oversize_eth_transact_fails_import() {
    use sp_runtime::transaction_validity::InvalidTransaction;
    let chain = Chain::new();
    let cap = MAX_ETH_TRANSACT_PAYLOAD as usize;
    let oversize = eth_bare(vec![0xffu8; cap + 1]);
    let (block, results) = author_items(&chain, vec![Item::Raw(oversize.clone())]);
    assert_eq!(
        block.extrinsics.len(),
        1,
        "the builder includes only the timestamp"
    );
    assert_eq!(
        results[0],
        Err(InvalidTransaction::Custom(ETH_TRANSACT_PAYLOAD_TOO_LARGE).into())
    );
    let (without, _) = chain.import(&block);
    assert!(without.is_ok(), "the block without it imports: {without:?}");
    let mut carrying = block.clone();
    carrying.extrinsics.push(oversize);
    let (imported, _) = chain.import(&carrying);
    assert!(imported.is_err(), "a block carrying it must not import");
}

/// QUI-2790 F52 in Wasm, as a node runs it: an Ethereum transaction to
/// `RUNTIME_PALLETS_ADDR` whose call counts exactly the runtime's
/// `MaxRuntimePalletsCallSize` (64 KiB, owner decision) while it is decoded is
/// valid in the pool and applied by the builder; one byte more is
/// `Invalid(Call)` in both. A remark counts its bytes. The gas limit is the
/// first the pool accepts at the cap, so the two differ only in the call.
#[test]
fn runtime_pallets_call_is_capped_at_64_kib_in_wasm() {
    use quip_protocol_runtime::RuntimeOrigin;
    use sp_runtime::transaction_validity::{InvalidTransaction, TransactionValidityError};
    let mut chain = Chain::new();
    let eth = pallet_revive::evm::Account::default();
    let mut genesis = chain.state();
    genesis.execute_with(|| {
        pallet_balances::Pallet::<Runtime>::force_set_balance(
            RuntimeOrigin::root(),
            Address::Id(eth.substrate_account()),
            10_000 * UNIT,
        )
        .expect("funds");
    });
    chain.genesis = snapshot(&mut genesis);
    // The owner's number; that the runtime is configured with it is checked
    // last, so a missing cap fails at the refusal below.
    let cap = 65_536;
    let to = Some(pallet_revive::RUNTIME_PALLETS_ADDR);
    let remark = |n: usize| -> Vec<u8> {
        RuntimeCall::System(frame_system::Call::remark {
            remark: vec![0u8; n],
        })
        .encode()
    };
    let xt = |n: usize, gas| eth_bare(eth_payload(&chain, &eth, to, remark(n), gas));
    let gas = [1_000_000u64, 100_000_000, 10_000_000_000, 1_000_000_000_000]
        .into_iter()
        .map(sp_core::U256::from)
        .find(|&gas| {
            chain
                .pool_validity(&mut chain.state(), &xt(cap, gas))
                .is_ok()
        })
        .expect("some gas limit admits a call at the cap");
    let refused = TransactionValidityError::Invalid(InvalidTransaction::Call);
    assert_eq!(
        chain.pool_validity(&mut chain.state(), &xt(cap + 1, gas)),
        Err(refused)
    );
    let (_, results) = author_items(
        &chain,
        vec![Item::Raw(xt(cap, gas)), Item::Raw(xt(cap + 1, gas))],
    );
    assert!(
        matches!(results[0], Ok(Ok(()))),
        "the builder applies the call at the cap: {:?}",
        results[0]
    );
    assert_eq!(
        results[1],
        Err(refused),
        "the builder refuses one byte more"
    );
    assert_eq!(
        <<Runtime as pallet_revive::Config>::MaxRuntimePalletsCallSize as Get<u32>>::get(),
        65_536
    );
}

/// QUI-2790 E3, in Wasm: the executive charges an extrinsic what its decode
/// allocates when that is more than its encoding (`DecodedLength`), in the
/// pool and in the builder alike. A batch of 16,000 empty remarks is about
/// 48 KB encoded but counts 243 B per remark (a 240-B `CachedCall` slot and its
/// 3-B kept copy), 3.9 MB, more than the Normal length: both refuse it
/// (`ExhaustsResources`), though it decodes (under the 4 MiB limit). A batch of
/// 1,000 is accepted by both.
#[test]
fn an_extrinsic_is_charged_its_decoded_size_in_wasm() {
    use sp_runtime::transaction_validity::{InvalidTransaction, TransactionValidityError};
    let chain = Chain::new();
    let normal = quip_protocol_runtime::configs::NORMAL_BLOCK_LENGTH as u64;
    let batch = |n: u32| remark_batch(BatchKind::Batch, n);
    let over = 16_000;
    assert!(u64::from(over) * NESTED_EMPTY_REMARK_COUNTED > normal);
    assert!(u64::from(over) * NESTED_EMPTY_REMARK_COUNTED < u64::from(DECODE_LIMIT));
    let big = chain.sign(batch(over), 0);
    assert!((big.encode().len() as u64) < normal / 32, "small encoded");
    let exhausts = TransactionValidityError::Invalid(InvalidTransaction::ExhaustsResources);
    assert_eq!(chain.pool_validity(&mut chain.state(), &big), Err(exhausts));
    assert_eq!(chain.apply_alone(batch(over)), Ok(Err(exhausts)));
    let small = chain.sign(batch(1_000), 0);
    assert!(chain.pool_validity(&mut chain.state(), &small).is_ok());
    assert_eq!(chain.apply_alone(batch(1_000)), Ok(Ok(Ok(()))));
    // At the boundary (mythos, E3 nit): a batch of n empty remarks counts
    // exactly n x 243 B (the preamble counts nothing), so the largest the
    // builder includes beside block 1's header and timestamp is the room over
    // 243, and one more is refused. This pins NESTED_EMPTY_REMARK_COUNTED.
    let room = normal - block_one_used(&chain) as u64;
    let n_max = u32::try_from(room / NESTED_EMPTY_REMARK_COUNTED).expect("fits");
    assert_eq!(
        chain.charged_len(&chain.sign(batch(n_max), 0)),
        n_max * NESTED_EMPTY_REMARK_COUNTED as u32,
        "the charged length is the call's count"
    );
    // Included (its dispatch fails, TooManyCalls, past utility's call limit,
    // which does not matter here); one more is refused.
    assert!(matches!(chain.apply_alone(batch(n_max)), Ok(Ok(_))));
    assert_eq!(chain.apply_alone(batch(n_max + 1)), Ok(Err(exhausts)));
    // The pool draws the same line (it validates on an empty block whose
    // digest-free header leaves it a little more room, so compare one call
    // further out), and the block the builder builds with the largest imports:
    // import charges what the builder did.
    assert!(chain
        .pool_validity(&mut chain.state(), &chain.sign(batch(n_max), 0))
        .is_ok());
    assert_eq!(
        chain.pool_validity(&mut chain.state(), &chain.sign(batch(n_max + 2), 0)),
        Err(exhausts)
    );
    let (block, _) = chain.author_fast(vec![batch(n_max)]);
    assert_eq!(
        block.extrinsics.len(),
        2,
        "the builder includes the largest"
    );
    let (imported, _) = chain.import(&block);
    assert!(imported.is_ok(), "the block imports: {imported:?}");
}

fn set_code_call(p: usize) -> RuntimeCall {
    frame_system::Call::<Runtime>::set_code { code: vec![0u8; p] }.into()
}

/// A weightless Operational call any signer can submit (claude_reviewer
/// C-D4a): `utility::with_weight(system::set_code(p bytes), 0)` declares
/// weight 0 with the inner call's class, so it fills the Operational length
/// where Normal fillers stop at the Normal length, and where VM runs have used
/// up the Normal weight. It is included and charged, and fails at dispatch
/// (`BadOrigin`).
fn op_filler_call(p: usize) -> RuntimeCall {
    pallet_utility::Call::<Runtime>::with_weight {
        call: Box::new(set_code_call(p).into()),
        weight: frame_support::weights::Weight::zero(),
    }
    .into()
}

/// Block residency, measured THROUGH FINALIZE (A6h; claude_reviewer's R8 on
/// A6c..A6f): what a VALID block -- signed with increasing nonces, admitted by
/// the builder, imported without a trap -- makes the importer hold. The term
/// is `VM_BLOCK_RESIDENCY`, and this test asserts the worst shape plus 1 MiB
/// of margin fits under it.
///
/// Why valid blocks: until A6h this test built blocks that repeat a nonce and
/// trap at apply, so they never finalize. `frame_system::finalize` re-reads
/// every `ExtrinsicData` entry and `extrinsics_data_root` encodes them as one
/// `Vec<Vec<u8>>` through a buffer that grows by doubling, so a block that
/// finalizes holds several MiB more. **A trapping block must never be this
/// term's worst case;** each shape below keeps a trapped copy (its last two
/// extrinsics swapped, so the last one's nonce fails at apply) -- trapped at
/// the last apply (no finalize) -- only as a control, and prints the
/// difference as the finalize share.
///
/// Shapes, all bounded by the builder (length and weight):
/// - fillers whose opaque body sits at each rounding boundary, from the
///   minimal remark (the smallest body, the most extrinsics) to bodies just
///   over each power of two (the worst decode rounding);
/// - one large remark from just over 2 MiB up to the largest the builder
///   admits (Normal, 3.5 MiB `BlockLength`), plus fillers at the worst
///   rounding (the largest decoded call is live while the rest of the block
///   is resident);
/// - the Operational class (QUI-2548): one signed `set_code` -- included even
///   though it fails at dispatch (`BadOrigin`) -- swept across the same 2 MiB
///   cliffs up to the largest the builder admits (3.75 MiB `BlockLength`),
///   plus Normal fillers while they still fit;
/// - weightless Operational fillers (claude_reviewer C-D4a, [`op_filler_call`],
///   2049-B bodies like the Normal ones), alone and after the remark and the
///   `set_code` on the 2 MiB plateau: any signer can fill the Operational room
///   past the Normal length with them.
///
/// A block with VM runs is census k's combined block; its high-water is the
/// real-block check of the whole budget.
#[test]
#[ignore = "V-A step-0 evidence/measurement harness: slow, run manually"]
fn d_encoded_block_residency_and_largest_extrinsic() {
    use core::mem::size_of;
    let chain = Chain::new();
    println!("size_of::<RuntimeCall>() = {} B", size_of::<RuntimeCall>());
    let (empty, _) = chain.author(vec![]);
    let (_, empty_import) = chain.import(&empty);
    // Oversupply: more than any class admits (Mandatory, inherents only, is the
    // largest at 5 MiB; Normal 3.5 MiB, Operational 3.75 MiB).
    let max_len = 5usize * 1024 * 1024;
    let remark = |p: usize| -> RuntimeCall {
        frame_system::Call::<Runtime>::remark {
            remark: vec![0u8; p],
        }
        .into()
    };
    let body0 = opaque_body_len(&chain.sign(remark(0), 0));
    let payload_for = |body: usize| body.saturating_sub(body0);
    println!("empty-remark opaque body {body0} B");
    // C-D4a: the weightless Operational filler at the Normal filler's body.
    let op_filler = op_filler_call(
        2049usize.saturating_sub(opaque_body_len(&chain.sign(op_filler_call(0), 0))),
    );

    // One shape: author it through the builder, check the head (`head` calls
    // that must all be included, in order) made it, import it valid, then the
    // trapped control. Returns the valid import's net high-water.
    let mut worst = (0u32, String::new());
    // `head_fails_at_dispatch`: the first call is a signed `set_code`,
    // included but failing at dispatch (`BadOrigin`), which is the point.
    let mut measure = |label: String,
                       calls: Vec<RuntimeCall>,
                       head: usize,
                       head_fails_at_dispatch: bool| {
        let supplied = calls.len();
        let (block, applied) = chain.author_fast(calls.clone());
        let included: Vec<RuntimeCall> = block.extrinsics[1..]
            .iter()
            .map(|xt| xt.0.function.clone())
            .collect();
        assert!(
            included.len() >= head && included[..head] == calls[..head],
            "{label}: the leading {head} call(s) must be included"
        );
        assert!(
            applied.iter().enumerate().all(|(i, r)| match r {
                Ok(Ok(())) => true,
                // A leading signed `set_code`, and the Operational fillers,
                // fail at dispatch with `BadOrigin`, which is the point; any
                // other dispatch error is not.
                Ok(Err(sp_runtime::DispatchError::BadOrigin)) => {
                    (head_fails_at_dispatch && i == 0) || included[i] == op_filler
                }
                Ok(Err(_)) => false,
                Err(_) => false,
            }),
            "{label}: every included extrinsic applies"
        );
        let (ok, heap) = chain.import(&block);
        assert!(ok.is_ok(), "{label}: the valid block imports: {ok:?}");
        let net = heap.saturating_sub(empty_import);
        // The trapped control needs a filler to swap; a block holding only the
        // big extrinsic has none.
        let control = if block.extrinsics.len() >= 3 {
            let mut trapped = block.clone();
            let n = trapped.extrinsics.len();
            trapped.extrinsics.swap(n - 2, n - 1);
            let (tok, theap) = chain.import(&trapped);
            assert!(tok.is_err(), "{label}: the control traps at apply");
            format!(
                "trapped at the last apply (no finalize) {:.3} MiB | finalize share {:.3} MiB",
                mib(theap.saturating_sub(empty_import)),
                mib(heap.saturating_sub(theap)),
            )
        } else {
            "no filler to trap (control n/a)".to_string()
        };
        println!(
            "(d) {label}: supplied {supplied}, included {}, encoded {:.3} MiB | VALID net {:.3} MiB \
             | {control}",
            applied.len(),
            block.encode().len() as f64 / MIB as f64,
            mib(net),
        );
        if net > worst.0 {
            worst = (net, label);
        }
    };

    // Fillers at each rounding boundary: the minimal remark, then bodies of
    // exactly a power of two and just over it.
    let mut bodies = vec![body0, 2048, 2049];
    let mut p2 = 4096usize;
    while p2 <= MIB as usize {
        bodies.push(p2 + 1);
        p2 <<= 2;
    }
    for body in bodies {
        let wire = chain.sign(remark(payload_for(body)), 1).encode().len();
        let count = max_len / wire + 16;
        measure(
            format!("fillers body {body} B"),
            (0..count).map(|_| remark(payload_for(body))).collect(),
            1,
            false,
        );
    }
    let op_wire = chain.sign(op_filler.clone(), 1).encode().len();
    let op_count = max_len / op_wire + 16;
    measure(
        "Operational fillers body 2049 B".to_string(),
        vec![op_filler.clone(); op_count],
        1,
        false,
    );
    // The 2 MiB plateau, where a big extrinsic beside fillers holds the most.
    let plateau = [2 * MIB as usize + 768, 2 * MIB as usize + 1024];
    // One large remark plus fillers at the worst rounding. The builder admits
    // a remark up to the Normal class's share of the block length; the
    // largest admitted is measured, and a larger one must be refused.
    let filler = payload_for(2049);
    let filler_wire = chain.sign(remark(filler), 1).encode().len();
    let mut largest_admitted = 0usize;
    let largest_remark = largest_admitted_alone(
        &chain,
        &remark,
        MIB as usize,
        quip_protocol_runtime::configs::NORMAL_BLOCK_LENGTH as usize,
    );
    println!(
        "(d) largest admitted Normal remark: payload {largest_remark} B, body {} B \
         (Normal BlockLength {} B)",
        body0 + largest_remark,
        quip_protocol_runtime::configs::NORMAL_BLOCK_LENGTH
    );
    // Remark payloads across the two cliffs at the 2 MiB order (the opaque
    // body is the payload plus `body0`): just below 2 MiB; just over it, where
    // the first payload copies reach the 4 MiB order; 2 MiB + 768 B, where
    // the rest do (the measured worst, a plateau to about 2 MiB + 1.2 KiB);
    // then larger remarks, with fewer fillers, up to the largest admitted.
    for big_body in [
        body0 + 2 * MIB as usize - 1,
        body0 + 2 * MIB as usize + 1,
        body0 + 2 * MIB as usize + 512,
        body0 + 2 * MIB as usize + 768,
        body0 + 2 * MIB as usize + 1024,
        2 * MIB as usize + 64 * KIB as usize + 1,
        3 * MIB as usize,
        3 * MIB as usize + 448 * KIB as usize,
        body0 + largest_remark,
    ] {
        let big = remark(payload_for(big_body));
        let (probe, _) = chain.author_fast(vec![big.clone()]);
        if probe.extrinsics.len() < 2 {
            println!("(d) a {big_body} B remark is not admitted by the builder");
            continue;
        }
        largest_admitted = largest_admitted.max(big_body);
        let mut calls = vec![big];
        calls.extend((0..max_len / filler_wire + 16).map(|_| remark(filler)));
        measure(
            format!("remark {big_body} B + 2049-B fillers"),
            calls,
            1,
            false,
        );
        if plateau.contains(&(big_body - body0)) {
            let mut calls = vec![remark(payload_for(big_body))];
            calls.extend(vec![op_filler.clone(); op_count]);
            measure(
                format!("remark {big_body} B + Operational 2049-B fillers"),
                calls,
                1,
                false,
            );
        }
    }
    assert!(
        largest_admitted >= 2 * MIB as usize,
        "a >2 MiB remark must be measured"
    );
    assert_eq!(
        largest_admitted,
        body0 + largest_remark,
        "the largest admitted Normal remark is measured"
    );

    // Operational (QUI-2548): a signed `set_code`, included though it fails at
    // dispatch, across the same cliffs and up to the largest admitted; Normal
    // fillers follow while the block is under the Normal limit.
    let sc_body0 = opaque_body_len(&chain.sign(set_code_call(0), 0));
    let largest_sc = largest_admitted_alone(
        &chain,
        &set_code_call,
        MIB as usize,
        quip_protocol_runtime::configs::OPERATIONAL_BLOCK_LENGTH as usize,
    );
    println!(
        "(d) largest admitted signed set_code: payload {largest_sc} B, body {} B \
         (Operational BlockLength {} B)",
        sc_body0 + largest_sc,
        quip_protocol_runtime::configs::OPERATIONAL_BLOCK_LENGTH
    );
    let mut sc_measured = 0usize;
    for sc_body in [
        sc_body0 + 2 * MIB as usize - 1,
        sc_body0 + 2 * MIB as usize + 1,
        sc_body0 + 2 * MIB as usize + 512,
        sc_body0 + 2 * MIB as usize + 768,
        sc_body0 + 2 * MIB as usize + 1024,
        2 * MIB as usize + 64 * KIB as usize + 1,
        3 * MIB as usize,
        3 * MIB as usize + 448 * KIB as usize,
        3 * MIB as usize + 640 * KIB as usize,
        sc_body0 + largest_sc,
    ] {
        let p = sc_body - sc_body0;
        assert!(
            p <= largest_sc,
            "{sc_body} B is within the Operational limit"
        );
        let mut calls = vec![set_code_call(p)];
        calls.extend((0..max_len / filler_wire + 16).map(|_| remark(filler)));
        measure(
            format!("signed set_code {sc_body} B (Operational) + 2049-B fillers"),
            calls,
            1,
            true,
        );
        if plateau.contains(&p) {
            let mut calls = vec![set_code_call(p)];
            calls.extend(vec![op_filler.clone(); op_count]);
            measure(
                format!("signed set_code {sc_body} B (Operational) + Operational 2049-B fillers"),
                calls,
                1,
                true,
            );
        }
        sc_measured = sc_measured.max(sc_body);
    }
    assert_eq!(
        sc_measured,
        sc_body0 + largest_sc,
        "the largest admitted signed set_code is measured"
    );

    // A10b: the `eth_transact` family, up to `MAX_ETH_TRANSACT_PAYLOAD`, valid
    // through finalize, each with the same fillers as a remark of the same
    // opaque body (measured above through `measure`, the control). Calls go
    // to an account with no code (the input is not read, so it dispatches).
    // The largest instantiates -- legacy, and EIP-1559 with an access list
    // filling the rest of the cap (A10c) -- are reverted under A9 (refused by
    // origin; `with_ethereum_context` returns `Ok` with a revert), not deployed,
    // and included. The remark family must stay the worst.
    let eth = pallet_revive::evm::Account::default();
    let fund: RuntimeCall = pallet_balances::Call::<Runtime>::transfer_keep_alive {
        dest: Address::Id(eth.substrate_account()),
        value: 10_000 * UNIT,
    }
    .into();
    let cap = MAX_ETH_TRANSACT_PAYLOAD as usize;
    let admitted = |payload: Vec<u8>| {
        let (_, results) = author_items(
            &chain,
            vec![Item::Signed(fund.clone()), Item::Raw(eth_bare(payload))],
        );
        matches!(results.get(1), Some(Ok(_)))
    };
    let gas = [
        100_000_000u64,
        1_000_000_000,
        10_000_000_000,
        100_000_000_000,
    ]
    .into_iter()
    .map(sp_core::U256::from)
    .find(|&gas| admitted(eth_call_payload_of_len(&chain, &eth, cap, gas)))
    .expect("some gas limit admits a payload at the cap");
    let mut shapes: Vec<(String, Vec<u8>)> =
        [256 * KIB as usize, 512 * KIB as usize, MIB as usize, cap]
            .into_iter()
            .map(|len| {
                (
                    format!("call payload {len} B"),
                    eth_call_payload_of_len(&chain, &eth, len, gas),
                )
            })
            .collect();
    let instantiate = eth_payload(&chain, &eth, None, largest_pvm_instantiate_input(), gas);
    assert!(
        instantiate.len() <= cap,
        "the largest instantiate fits the cap"
    );
    shapes.push((
        format!(
            "largest PVM instantiate (legacy; reverted under A9, not deployed), payload {} B",
            instantiate.len()
        ),
        instantiate,
    ));
    // An EVM create at the cap (A5b opens EVM creation to every signer): init code far over EIP-3860's
    // 49,152 B limit, so it is refused after decode, measured like the others.
    let evm_create = (0..=256usize)
        .map(|trim| {
            let overhead = eth_payload(&chain, &eth, None, Vec::new(), gas).len();
            eth_payload(&chain, &eth, None, vec![0u8; cap - overhead - trim], gas)
        })
        .find(|payload| payload.len() <= cap)
        .expect("some EVM create fits the cap");
    shapes.push((
        format!(
            "EVM create at the cap (init code over 49,152 B; refused after decode), payload {} B",
            evm_create.len()
        ),
        evm_create,
    ));
    // The largest instantiate with the largest access list that still fits.
    let typed = (1..=255u8)
        .rev()
        .map(|keys| {
            eth_payload_1559(
                &chain,
                &eth,
                None,
                largest_pvm_instantiate_input(),
                eth_access_list(40, keys),
                gas,
            )
        })
        .find(|payload| payload.len() <= cap)
        .expect("some access list fits");
    shapes.push((
        format!(
            "largest PVM instantiate (EIP-1559, access list to the cap; reverted under A9, not \
             deployed), payload {} B",
            typed.len()
        ),
        typed,
    ));
    let mut eth_worst = (0u32, String::new());
    for (label, payload) in shapes {
        let xt = eth_bare(payload);
        let body = opaque_body_len(&xt);
        let mut items = vec![Item::Signed(fund.clone()), Item::Raw(xt.clone())];
        items.extend((0..max_len / filler_wire + 16).map(|_| Item::Signed(remark(filler))));
        let (block, results) = author_items(&chain, items);
        assert!(
            matches!(results.get(1), Some(Ok(_)))
                && block.extrinsics.get(2).map(Encode::encode) == Some(xt.encode()),
            "(d) eth_transact {label}: included"
        );
        let (ok, heap) = chain.import(&block);
        assert!(
            ok.is_ok(),
            "(d) eth_transact {label}: the valid block imports: {ok:?}"
        );
        let net = heap.saturating_sub(empty_import);
        println!(
            "(d) eth_transact {label}: body {body} B, dispatch {:?}, included {}, encoded {:.3} MiB \
             | VALID net {:.3} MiB",
            results[1],
            block.extrinsics.len() - 1,
            block.encode().len() as f64 / MIB as f64,
            mib(net),
        );
        if net > eth_worst.0 {
            eth_worst = (net, label.clone());
        }
        let mut control = vec![remark(body.saturating_sub(body0))];
        control.extend((0..max_len / filler_wire + 16).map(|_| remark(filler)));
        measure(
            format!("remark {body} B (control for eth_transact {label}) + 2049-B fillers"),
            control,
            1,
            false,
        );
    }

    let (worst_net, worst_label) = worst;
    println!(
        "(d) eth_transact worst {:.3} MiB ({}); remark family worst {:.3} MiB",
        mib(eth_worst.0),
        eth_worst.1,
        mib(worst_net)
    );
    assert!(
        eth_worst.0 < worst_net,
        "an eth_transact shape ({}) holds {:.3} MiB, not below the remark family's {:.3} MiB",
        eth_worst.1,
        mib(eth_worst.0),
        mib(worst_net)
    );
    assert!(
        mib(eth_worst.0) <= 62.0,
        "an eth_transact shape holds {:.3} MiB, above 62 MiB -- report before committing",
        mib(eth_worst.0)
    );
    // GregoAI 006: equivocation reports. A signed report is a signed Normal
    // call with a free-length argument, its key-ownership proof, bounded by
    // type (`key_owner_proof`): over `MAX_PROOF_NODES` nodes or a node over
    // `MAX_PROOF_NODE_BYTES` fails at decode. So it is in the remark family,
    // and a block full of the largest reports must stay under its worst. Two
    // shapes, each as many as the builder admits: the decode maximum (over
    // `MAX_PROOF_BYTES`, so the total-bytes guard rejects each at dispatch),
    // and the largest within the total, which reaches `Historical`'s trie
    // build. Both are included with a failed dispatch. Each proof declares the
    // session's real validator count, so `Historical` passes its count check
    // and builds the trie (E4g: with a wrong count it stopped there,
    // "InvalidCount"); its `runtime::historical` log is read to pin that.
    // Gap: the census genesis seats no validators, so that rebuild is of an
    // empty trie; a 64-validator session's rebuild transients (192 hybrid-key
    // leaves) are not in these figures. The proof's own nodes are.
    let validators = chain
        .state()
        .execute_with(|| pallet_session::Validators::<Runtime>::get().len() as u32);
    // Install the collector, or find it already installed by this test; any
    // other logger would leave the pin below blind, so that fails here.
    let _ = log::set_logger(&HISTORICAL_LOGGER);
    assert!(
        core::ptr::eq(
            log::logger() as *const dyn log::Log as *const (),
            &HISTORICAL_LOGGER as *const HistoricalLog as *const (),
        ),
        "(d) the runtime::historical collector is the process's logger"
    );
    log::set_max_level(log::LevelFilter::Error);
    // Positive control for the pin (E4h): one within-total report declaring a
    // wrong count makes Historical stop at its count check, and the collector
    // sees "InvalidCount".
    {
        let within = MAX_PROOF_BYTES / MAX_PROOF_NODE_BYTES;
        let (block, results) =
            chain.author_fast(vec![equivocation_report(0, within, validators + 1)]);
        assert_eq!(
            results.len(),
            1,
            "(d) the wrong-count control report is included"
        );
        HISTORICAL_LOG.lock().unwrap().clear();
        let (ok, _) = chain.import(&block);
        let historical = std::mem::take(&mut *HISTORICAL_LOG.lock().unwrap());
        assert!(
            ok.is_ok(),
            "(d) the wrong-count control block imports: {ok:?}"
        );
        assert!(
            historical.iter().any(|line| line.contains("InvalidCount")),
            "(d) the wrong-count control: Historical's InvalidCount was not captured: {historical:?}"
        );
    }
    let mut report_worst = (0u32, String::new());
    for (label, nodes) in [
        ("decode maximum, over the total", MAX_PROOF_NODES),
        (
            "within the total, reaching Historical",
            MAX_PROOF_BYTES / MAX_PROOF_NODE_BYTES,
        ),
    ] {
        let calls: Vec<RuntimeCall> = (0..max_len as u32 / (nodes * MAX_PROOF_NODE_BYTES) + 4)
            .map(|i| equivocation_report(i, nodes, validators))
            .collect();
        let (block, results) = chain.author_fast(calls);
        let included = block.extrinsics.len() - 1;
        assert!(
            included >= 2
                && results.iter().all(|r| matches!(
                    r,
                    Ok(Err(sp_runtime::DispatchError::Module(e))) if e.index == 3
                )),
            "(d) equivocation reports, {label}: included with a failed GRANDPA dispatch: \
             {results:?}"
        );
        HISTORICAL_LOG.lock().unwrap().clear();
        let (ok, heap) = chain.import(&block);
        let historical = std::mem::take(&mut *HISTORICAL_LOG.lock().unwrap());
        assert!(
            ok.is_ok(),
            "(d) equivocation reports, {label}: the block imports: {ok:?}"
        );
        assert!(
            !historical.iter().any(|line| line.contains("InvalidCount")),
            "(d) equivocation reports, {label}: Historical stopped at its count check: \
             {historical:?}"
        );
        let net = heap.saturating_sub(empty_import);
        println!(
            "(d) equivocation reports, {label}: {included} x {nodes} nodes of \
             {MAX_PROOF_NODE_BYTES} B, extrinsic {} B, encoded {:.3} MiB | VALID net {:.3} MiB",
            block.extrinsics[1].encode().len(),
            block.encode().len() as f64 / MIB as f64,
            mib(net),
        );
        if net > report_worst.0 {
            report_worst = (net, label.to_string());
        }
    }
    println!(
        "(d) equivocation reports worst {:.3} MiB ({}); remark family worst {:.3} MiB",
        mib(report_worst.0),
        report_worst.1,
        mib(worst_net)
    );
    assert!(
        report_worst.0 < worst_net,
        "a block of equivocation reports ({}) holds {:.3} MiB, not below the remark family's \
         {:.3} MiB",
        report_worst.1,
        mib(report_worst.0),
        mib(worst_net)
    );
    let pinned = quip_protocol_runtime::configs::VM_BLOCK_RESIDENCY;
    println!(
        "RESIDENCY (valid blocks, through finalize): worst {:.3} MiB ({worst_label}); \
         largest admitted remark {largest_admitted} B, signed set_code {sc_measured} B; \
         pinned VM_BLOCK_RESIDENCY {:.1} MiB",
        mib(worst_net),
        pinned as f64 / MIB as f64,
    );
    assert!(
        u64::from(worst_net) + MIB <= pinned,
        "the worst valid block, {:.3} MiB ({worst_label}), plus 1 MiB of margin exceeds \
         VM_BLOCK_RESIDENCY ({:.1} MiB) -- re-pin it",
        mib(worst_net),
        pinned as f64 / MIB as f64,
    );
}

/// `Historical`'s `runtime::historical` log lines, which name why it rejected
/// a proof ("InvalidCount" for a count mismatch).
static HISTORICAL_LOG: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

struct HistoricalLog;
impl log::Log for HistoricalLog {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.target() == "runtime::historical"
    }
    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            HISTORICAL_LOG
                .lock()
                .unwrap()
                .push(record.args().to_string());
        }
    }
    fn flush(&self) {}
}
static HISTORICAL_LOGGER: HistoricalLog = HistoricalLog;

/// The signed RLP payload of an EIP-7702 (type 4) call from `eth` on `chain` to `to`, carrying
/// `access_list` and `authorization_list`.
fn eth_payload_7702(
    chain: &Chain,
    eth: &pallet_revive::evm::Account,
    to: sp_core::H160,
    input: Vec<u8>,
    access_list: pallet_revive::evm::AccessList,
    authorization_list: Vec<pallet_revive::evm::AuthorizationListEntry>,
    gas: sp_core::U256,
) -> Vec<u8> {
    use pallet_revive::evm::{Bytes, Transaction7702Unsigned, TransactionUnsigned};
    let (chain_id, base_fee) = chain.state().execute_with(|| {
        (
            <<Runtime as pallet_revive::Config>::ChainId as Get<u64>>::get(),
            pallet_revive::Pallet::<Runtime>::evm_base_fee(),
        )
    });
    let tx = Transaction7702Unsigned {
        chain_id: sp_core::U256::from(chain_id),
        gas,
        max_fee_per_gas: base_fee,
        max_priority_fee_per_gas: sp_core::U256::zero(),
        input: Bytes(input),
        nonce: sp_core::U256::zero(),
        to,
        value: sp_core::U256::zero(),
        access_list,
        authorization_list,
        ..Default::default()
    };
    eth.sign_transaction(TransactionUnsigned::Transaction7702Unsigned(tx))
        .signed_payload()
}

/// An authorization signed by the secp256k1 key `secret` for `chain_id`, delegating to `address`
/// at `nonce`.
fn signed_authorization(
    secret: [u8; 32],
    chain_id: u64,
    address: sp_core::H160,
    nonce: u64,
) -> pallet_revive::evm::AuthorizationListEntry {
    use sp_core::{Pair as _, U256};
    let mut auth = pallet_revive::evm::AuthorizationListEntry {
        chain_id: chain_id.into(),
        address,
        nonce: nonce.into(),
        ..Default::default()
    };
    let mut message = vec![0x05];
    message.extend_from_slice(&auth.rlp_encode_unsigned());
    let pair = sp_core::ecdsa::Pair::from_seed(&secret);
    let signature = pair.sign_prehashed(&sp_io::hashing::keccak_256(&message));
    let sig: &[u8] = signature.as_ref();
    auth.r = U256::from_big_endian(&sig[..32]);
    auth.s = U256::from_big_endian(&sig[32..64]);
    auth.y_parity = U256::from(sig[64]);
    auth
}

/// EIP-7702 at relaunch (owner decision 2026-12-27, one authorization per transaction): the
/// maximal type-4 `eth_transact`, a call to an account with no code at exactly
/// `MAX_ETH_TRANSACT_PAYLOAD`, the largest access list that fits and one signed authorization
/// for this chain (nonce 1, from a key whose account is at nonce 0, so revive recovers it and
/// then skips it on the nonce), next to the same call as EIP-1559 at the same size. For each:
/// the author's heap for applying it (a fresh instance after the funding transfer), and the
/// importer's net high-water for a block of it plus the fillers census d uses, through finalize.
/// The bounds: the import net plus 1 MiB of margin is at most `VM_BLOCK_RESIDENCY`, and the block
/// leaves a quarter of the runtime heap (`HEAP_MIB`) free. The type-4 row adds one decoded
/// `AuthorizationListEntry` (about 180 B), cloned into `eth_call`, and one key recovery.
/// What it measures: the decode-and-recovery case. The authorization is skipped on the nonce and
/// the call goes to an address with no code; `q2_type4_applied_delegation_at_cap` measures the
/// applied path.
#[test]
#[ignore = "EIP-7702 census row: slow, run manually (release)"]
fn q_type4_eth_transact_at_cap() {
    let chain = Chain::new();
    let (empty, _) = chain.author(vec![]);
    let (_, empty_import) = chain.import(&empty);
    let eth = pallet_revive::evm::Account::default();
    let fund: RuntimeCall = pallet_balances::Call::<Runtime>::transfer_keep_alive {
        dest: Address::Id(eth.substrate_account()),
        value: 10_000 * UNIT,
    }
    .into();
    let cap = MAX_ETH_TRANSACT_PAYLOAD as usize;
    let to = sp_core::H160::repeat_byte(0x11);
    let chain_id = chain
        .state()
        .execute_with(|| <<Runtime as pallet_revive::Config>::ChainId as Get<u64>>::get());
    let auth = signed_authorization([0x71; 32], chain_id, sp_core::H160::repeat_byte(0x22), 1);

    // A payload of exactly `cap` bytes: the largest 40-address access list whose payload with
    // an empty input still fits, then the input grown to land on the cap.
    let at_cap = |build: &dyn Fn(Vec<u8>, pallet_revive::evm::AccessList) -> Vec<u8>| {
        let list = (1..=255u8)
            .rev()
            .map(|keys| eth_access_list(40, keys))
            .find(|list| build(Vec::new(), list.clone()).len() <= cap)
            .expect("some access list fits");
        let mut input = cap - build(Vec::new(), list.clone()).len();
        for _ in 0..8 {
            let p = build(vec![0x5a; input], list.clone());
            if p.len() == cap {
                return p;
            }
            input = input + cap - p.len();
        }
        panic!("no input lands on the cap");
    };
    let author_heap = |xt: &UncheckedExtrinsic| {
        let mut state = chain.state();
        chain.call(
            &mut state,
            "Core_initialize_block",
            &chain.header(1).encode(),
        );
        let (ts, _) = chain.apply_in_transaction(&mut state, &Chain::timestamp(1), false);
        assert_eq!(ts, Ok(Ok(())), "timestamp");
        let who = account_id_from_public(&chain.attacker.public());
        let mut sign_state = chain.state();
        let nonce = state.execute_with(|| frame_system::Pallet::<Runtime>::account_nonce(&who));
        let funding = chain.sign_in(&mut sign_state, fund.clone(), nonce);
        let (funded, _) = chain.apply_in_transaction(&mut state, &funding, false);
        assert_eq!(funded, Ok(Ok(())), "funding");
        chain.apply_in_transaction(&mut state, xt, true)
    };
    let gas = [
        100_000_000u64,
        1_000_000_000,
        10_000_000_000,
        100_000_000_000,
    ]
    .into_iter()
    .map(sp_core::U256::from)
    .find(|&gas| {
        let p = at_cap(&|input, list| {
            eth_payload_7702(&chain, &eth, to, input, list, vec![auth.clone()], gas)
        });
        matches!(author_heap(&eth_bare(p)).0, Ok(_))
    })
    .expect("some gas limit admits the type-4 payload at the cap");
    let shapes = [
        (
            "EIP-1559 call at the cap, access list to the cap",
            at_cap(&|input, list| eth_payload_1559(&chain, &eth, Some(to), input, list, gas)),
        ),
        (
            "EIP-7702 call at the cap, one authorization, access list to the cap",
            at_cap(&|input, list| {
                eth_payload_7702(&chain, &eth, to, input, list, vec![auth.clone()], gas)
            }),
        ),
    ];
    let filler = 2049usize;
    let mut nets = Vec::new();
    for (label, payload) in shapes {
        assert_eq!(payload.len(), cap, "{label}: exactly at the cap");
        let xt = eth_bare(payload);
        let (applied, author) = author_heap(&xt);
        assert!(
            matches!(applied, Ok(_)),
            "{label}: the author applies it: {applied:?}"
        );
        let mut items = vec![Item::Signed(fund.clone()), Item::Raw(xt.clone())];
        items.extend((0..(5 * MIB as usize) / filler + 16).map(|_| {
            Item::Signed(
                frame_system::Call::<Runtime>::remark {
                    remark: vec![0u8; filler],
                }
                .into(),
            )
        }));
        let (block, results) = author_items(&chain, items);
        assert!(
            matches!(results.get(1), Some(Ok(_)))
                && block.extrinsics.get(2).map(Encode::encode) == Some(xt.encode()),
            "(q) {label}: included"
        );
        let (ok, heap) = chain.import(&block);
        assert!(ok.is_ok(), "(q) {label}: the valid block imports: {ok:?}");
        let net = heap.saturating_sub(empty_import);
        println!(
            "(q) {label}: payload {cap} B, dispatch {:?} | author apply heap {:.3} MiB | block of {} \
             extrinsics, encoded {:.3} MiB: importer high-water {:.3} MiB (net {:.3})",
            results[1],
            mib(author),
            block.extrinsics.len() - 1,
            block.encode().len() as f64 / MIB as f64,
            mib(heap),
            mib(net),
        );
        let pinned = quip_protocol_runtime::configs::VM_BLOCK_RESIDENCY;
        assert!(
            u64::from(net) + MIB <= pinned,
            "(q) {label}: net {:.3} MiB plus 1 MiB of margin exceeds VM_BLOCK_RESIDENCY",
            mib(net)
        );
        assert!(
            mib(heap) <= HEAP_MIB * 0.75,
            "(q) {label}: high-water {:.3} MiB leaves under 25 % of {HEAP_MIB} MiB free",
            mib(heap)
        );
        nets.push((author, net));
    }
    println!(
        "(q) type-4 minus EIP-1559 at the cap: author {:+} B, import net {:+} B",
        i64::from(nets[1].0) - i64::from(nets[0].0),
        i64::from(nets[1].1) - i64::from(nets[0].1),
    );
}

/// EIP-7702, the applied path (reviewers' request, 2026-12-27): a type-4 `eth_transact` at exactly
/// `MAX_ETH_TRANSACT_PAYLOAD`, the largest 40-address access list that fits, sent by an account to
/// itself in its first transaction with its own valid authorization (transaction nonce 0,
/// authorization nonce 1), delegating to a contract (`SSTORE(0, 0x2a); LOG0(0, 0); STOP`, placed
/// through revive's genesis `accounts`). Revive sets the delegation (the `DelegatedEOA` entry and
/// its deposit) and the call runs the contract's code against the account's storage. Measured as
/// in `q_type4_eth_transact_at_cap`: the author's apply heap and the importer's net high-water
/// for a block of it plus census d's fillers, with the same bounds.
#[test]
#[ignore = "EIP-7702 census row: slow, run manually (release)"]
fn q2_type4_applied_delegation_at_cap() {
    let mut chain = Chain::new();
    let target = sp_core::H160::repeat_byte(0x7a);
    let mut state = chain.state();
    state.execute_with(|| {
        use frame_support::traits::BuildGenesisConfig;
        pallet_revive::GenesisConfig::<Runtime> {
            accounts: vec![pallet_revive::genesis::Account {
                address: target,
                balance: sp_core::U256::zero(),
                nonce: 0,
                contract_data: Some(pallet_revive::genesis::ContractData {
                    code: pallet_revive::evm::Bytes(vec![
                        0x60, 0x2a, 0x60, 0x00, 0x55, 0x60, 0x00, 0x60, 0x00, 0xa0, 0x00,
                    ]),
                    storage: Default::default(),
                }),
            }],
            ..Default::default()
        }
        .build();
        assert!(
            !pallet_revive::Pallet::<Runtime>::code(&target).is_empty(),
            "the target contract is placed"
        );
    });
    chain.genesis = snapshot(&mut state);
    let (empty, _) = chain.author(vec![]);
    let (_, empty_import) = chain.import(&empty);
    let secret = [0x72u8; 32];
    let eth = pallet_revive::evm::Account::from_secret_key(secret);
    let fund: RuntimeCall = pallet_balances::Call::<Runtime>::transfer_keep_alive {
        dest: Address::Id(eth.substrate_account()),
        value: 10_000 * UNIT,
    }
    .into();
    let cap = MAX_ETH_TRANSACT_PAYLOAD as usize;
    let chain_id = chain
        .state()
        .execute_with(|| <<Runtime as pallet_revive::Config>::ChainId as Get<u64>>::get());
    let auth = signed_authorization(secret, chain_id, target, 1);
    let to = eth.address();
    let at_cap = |gas: sp_core::U256| {
        let build = |input: Vec<u8>, list: pallet_revive::evm::AccessList| {
            eth_payload_7702(&chain, &eth, to, input, list, vec![auth.clone()], gas)
        };
        let list = (1..=255u8)
            .rev()
            .map(|keys| eth_access_list(40, keys))
            .find(|list| build(Vec::new(), list.clone()).len() <= cap)
            .expect("some access list fits");
        let mut input = cap - build(Vec::new(), list.clone()).len();
        for _ in 0..8 {
            let p = build(vec![0x5a; input], list.clone());
            if p.len() == cap {
                return p;
            }
            input = input + cap - p.len();
        }
        panic!("no input lands on the cap");
    };
    let author_heap = |xt: &UncheckedExtrinsic| {
        let mut state = chain.state();
        chain.call(
            &mut state,
            "Core_initialize_block",
            &chain.header(1).encode(),
        );
        let (ts, _) = chain.apply_in_transaction(&mut state, &Chain::timestamp(1), false);
        assert_eq!(ts, Ok(Ok(())), "timestamp");
        let who = account_id_from_public(&chain.attacker.public());
        let mut sign_state = chain.state();
        let nonce = state.execute_with(|| frame_system::Pallet::<Runtime>::account_nonce(&who));
        let funding = chain.sign_in(&mut sign_state, fund.clone(), nonce);
        let (funded, _) = chain.apply_in_transaction(&mut state, &funding, false);
        assert_eq!(funded, Ok(Ok(())), "funding");
        let out = chain.apply_in_transaction(&mut state, xt, true);
        let delegated = state
            .execute_with(|| pallet_revive::AccountInfo::<Runtime>::get_delegation_target(&to));
        (out, delegated)
    };
    let gas = [
        100_000_000u64,
        1_000_000_000,
        10_000_000_000,
        100_000_000_000,
    ]
    .into_iter()
    .map(sp_core::U256::from)
    .find(|&gas| matches!(author_heap(&eth_bare(at_cap(gas))).0 .0, Ok(Ok(()))))
    .expect("some gas limit applies the type-4 payload at the cap");
    let payload = at_cap(gas);
    assert_eq!(payload.len(), cap, "exactly at the cap");
    let xt = eth_bare(payload);
    let ((applied, author), delegated) = author_heap(&xt);
    assert_eq!(applied, Ok(Ok(())), "the author applies it");
    assert_eq!(delegated, Some(target), "the delegation is applied");
    let filler = 2049usize;
    let mut items = vec![Item::Signed(fund.clone()), Item::Raw(xt.clone())];
    items.extend((0..(5 * MIB as usize) / filler + 16).map(|_| {
        Item::Signed(
            frame_system::Call::<Runtime>::remark {
                remark: vec![0u8; filler],
            }
            .into(),
        )
    }));
    let (block, results) = author_items(&chain, items);
    assert!(
        matches!(results.get(1), Some(Ok(Ok(()))))
            && block.extrinsics.get(2).map(Encode::encode) == Some(xt.encode()),
        "(q2) included and applied"
    );
    let (ok, heap) = chain.import(&block);
    assert!(ok.is_ok(), "(q2) the valid block imports: {ok:?}");
    let net = heap.saturating_sub(empty_import);
    println!(
        "(q2) EIP-7702 applied delegation at the cap (self, nonce 1, to a contract): payload {cap} B, \
         dispatch {:?} | author apply heap {:.3} MiB | block of {} extrinsics, encoded {:.3} MiB: \
         importer high-water {:.3} MiB (net {:.3})",
        results[1],
        mib(author),
        block.extrinsics.len() - 1,
        block.encode().len() as f64 / MIB as f64,
        mib(heap),
        mib(net),
    );
    let pinned = quip_protocol_runtime::configs::VM_BLOCK_RESIDENCY;
    assert!(
        u64::from(net) + MIB <= pinned,
        "(q2) net {:.3} MiB plus 1 MiB of margin exceeds VM_BLOCK_RESIDENCY",
        mib(net)
    );
    assert!(
        mib(heap) <= HEAP_MIB * 0.75,
        "(q2) high-water {:.3} MiB leaves under 25 % of {HEAP_MIB} MiB free",
        mib(heap)
    );
}

/// A signed `Grandpa::report_equivocation` whose key-ownership proof has
/// `nodes` distinct full-size nodes and declares `validator_count`. The
/// equivocation is two conflicting prevotes signed by a key that belongs to no
/// validator; the proof is junk, so the report is included with a failed
/// dispatch.
fn equivocation_report(i: u32, nodes: u32, validator_count: u32) -> RuntimeCall {
    use sp_consensus_grandpa::{localized_payload, AuthorityPair, EquivocationProof};
    let key = AuthorityPair::from_string("//NotAValidator", None).expect("valid seed");
    let (set_id, round) = (0u64, 1u64);
    let mut bytes = set_id.encode();
    bytes.push(0); // Equivocation::Prevote
    bytes.extend(round.encode());
    bytes.extend(key.public().encode());
    for t in [1u8, 2] {
        let target = (H256::repeat_byte(t), 1u32);
        bytes.extend(target.encode());
        bytes.extend(
            key.sign(&localized_payload(
                round,
                set_id,
                &(0u8, target.0, target.1),
            ))
            .encode(),
        );
    }
    let trie_nodes: Vec<BoundedVec<u8, _>> = (0..nodes)
        .map(|n| {
            let mut node = (i, n).encode();
            node.resize(MAX_PROOF_NODE_BYTES as usize, 0xab);
            node.try_into().expect("a full-size node")
        })
        .collect();
    pallet_grandpa::Call::<Runtime>::report_equivocation {
        equivocation_proof: Box::new(
            EquivocationProof::decode(&mut &bytes[..]).expect("an equivocation"),
        ),
        key_owner_proof: BoundedMembershipProof {
            session: 0,
            trie_nodes: trie_nodes.try_into().expect("within the node count"),
            validator_count,
        },
    }
    .into()
}

// ---------------------------------------------------------------------------
// Gap 1: largest LEGITIMATE run, not the adversarial families. Two runs are
// executed and measured: a synthetic model-building run (the
// seeded `linear` program; it is NOT from the checked-in conformance corpus,
// which holds no runnable program that builds a model worth measuring) and
// the maximal mempool transform.
// ---------------------------------------------------------------------------

/// Locate the checked-in xquad conformance fixture through `cargo metadata`, so
/// the path follows the pinned `xqvm` dependency rather than a machine-local
/// absolute path.
fn xquad_conformance_fixture() -> std::path::PathBuf {
    let output = std::process::Command::new(env!("CARGO"))
        .args(["metadata", "--format-version", "1", "--quiet"])
        .output()
        .expect("cargo metadata runs");
    assert!(
        output.status.success(),
        "cargo metadata failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let meta: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("cargo metadata emits JSON");
    let manifest = meta["packages"]
        .as_array()
        .expect("metadata packages")
        .iter()
        .find(|p| p["name"] == "xqvm")
        .and_then(|p| p["manifest_path"].as_str())
        .expect("xqvm package present in cargo metadata");
    std::path::Path::new(manifest)
        .parent()
        .expect("xqvm crate dir")
        .join("tests/fixtures/work-guard-spine.bin")
}

#[test]
#[ignore = "V-A step-0 evidence/measurement harness: slow, run manually"]
fn e_largest_legitimate_run() {
    let chain = Chain::new();
    let ms = max_steps();

    // --- Synthetic model-building run ---
    // This is a generated workload, not a conformance vector. The checked-in
    // `work-guard-spine.bin` (xqvm 0.6.0's name for the former
    // `kimi-spine-control.bin`, same sha256 3ffb4e71...) is a raw control-flow
    // STRESS stream (no XQBC header; wrapped, both the full checker and the
    // structural gate refuse it with JumpAcrossLoopBoundary), not a runnable
    // program -- decoding it as XQBC panics on BadMagic. So the
    // synthetic run is the seeded `linear` program, which builds an
    // n-variable model and sets n linear coefficients: it verifies, is
    // canonical, and runs to completion on chain.
    let synthetic = prog_linear();
    assert!(
        pallet_xqvm::structural_gate(&xqvm::Program::decode(&synthetic).expect("linear decodes"))
            .is_ok(),
        "the synthetic program must pass the structural gate"
    );
    let n: i64 = 4096;
    let (_, applied) = chain.author(vec![chain.execute("linear", &[n], ms)]);
    assert!(
        matches!(applied[0].0, Ok(Ok(()))),
        "the synthetic program must run successfully on chain: {}",
        outcome(&applied[0].0)
    );
    println!(
        "synthetic model-building run (linear, n={n}): {} program bytes, \
         author heap {:.3} MiB, ok",
        synthetic.len(),
        mib(applied[0].1),
    );

    // Fixture guard: the checked-in work-guard-spine.bin must be present (fail
    // loud if missing) and is the control-flow stress vector it claims to be --
    // raw code the structural gate refuses when wrapped, never a runnable program.
    let fixture = xquad_conformance_fixture();
    let fixture_bytes = std::fs::read(&fixture)
        .unwrap_or_else(|e| panic!("conformance fixture {} unreadable: {e}", fixture.display()));
    assert!(
        !fixture_bytes.is_empty(),
        "conformance fixture must be non-empty"
    );
    assert_eq!(
        pallet_xqvm::structural_gate(&xqvm::Program::new(fixture_bytes))
            .err()
            .map(|e| e.variant_name()),
        Some("JumpAcrossLoopBoundary"),
        "work-guard-spine.bin is a control-flow stress stream: wrapping it must be \
         refused by the structural gate, not run as a program"
    );

    // --- Largest legitimate mempool transform, through the REAL transform path ---
    // The pallet-xqvm `execute` ABI caps calldata at MaxCallDataLen (256) scalar
    // i64, so it cannot carry a 5000-spin solution: the old test fed the spin
    // vector through `execute` and silently truncated it to empty via
    // `unwrap_or_default`, measuring nothing. The mempool transports spins as one
    // `VecInt` and runs them through `XqvmAdapter::transform_solutions` -- the
    // pallet's own engine, one `Vm` (capped at MaxTransformVmMemory) per
    // solution, accumulating the `transformed: Vec<Vec<i8>>`. Drive that path at
    // the maximum load: QuantumMaxSolutions (20) solutions of QuantumMaxNodes
    // (5000) spins through a stored identity transform program, and assert
    // success and output shape.
    use pallet_quantum_compute_mempool::xqvm::QuantumVm as _;
    type MempoolVm = <Runtime as pallet_quantum_compute_mempool::Config>::VM;
    let max_solutions =
        <Runtime as pallet_quantum_compute_mempool::Config>::MaxSolutions::get() as usize;
    let max_nodes = <Runtime as pallet_quantum_compute_mempool::Config>::MaxNodes::get() as usize;

    let mut b = InstructionBuilder::new();
    b.emit_push(0).emit(I::Input { reg: R(0) }); // r0 = calldata[0] (the VecInt)
    b.emit_push(0).emit(I::Output { reg: R(0) }); // echo it to output slot 0
    b.emit(I::Halt {});
    let ident = encode(b);
    let ident_hash = BlakeTwo256::hash(&ident);

    let mut ext = TestExternalities::new(chain.genesis.clone());
    ext.execute_with(|| {
        let bounded: BoundedVec<u8, <Runtime as pallet_xqvm::Config>::MaxProgramSize> = ident
            .clone()
            .try_into()
            .expect("identity program fits MaxProgramSize");
        pallet_xqvm::Programs::<Runtime>::insert(ident_hash, bounded);

        let solver = account_id_from_public(&chain.attacker.public());
        let solutions: Vec<Vec<i8>> = (0..max_solutions)
            .map(|_| {
                (0..max_nodes)
                    .map(|i| if i % 2 == 0 { 1i8 } else { -1 })
                    .collect()
            })
            .collect();
        let transform = MempoolVm::transform_solutions(
            &BlakeTwo256::hash(b"ising-spec"),
            None,
            Some(&ident_hash),
            &solver,
            solutions,
        );
        let transformed = transform
            .result
            .expect("real identity transform must succeed at max load");
        assert_eq!(
            transformed.len(),
            max_solutions,
            "one transformed output per solution"
        );
        for (i, out) in transformed.iter().enumerate() {
            assert_eq!(out.len(), max_nodes, "solution {i} preserves its spin count");
            assert!(
                out.iter().all(|s| *s == 1 || *s == -1),
                "solution {i} spins stay ±1"
            );
        }
        // The `transformed` accumulator holds every solution's output at once.
        // The figure printed here is its PAYLOAD (QuantumMaxSolutions x
        // QuantumMaxNodes bytes), computed, not measured. Its heap footprint is
        // 164,520 B by the allocator's chunk rule (pinned in the budget test),
        // and the importer high-water of a real `submit_solution` block is
        // measured by `h_submit_solution_with_transform_imports`.
        println!(
            "real mempool transform: {max_solutions} x {max_nodes} spins ok, {} VM steps, retained payload {} KiB (computed)",
            transform.steps_used,
            (max_solutions * max_nodes) / 1024
        );
    });
}

// ---------------------------------------------------------------------------
// Gap 2: measured non-VM baseline. Maximal submit_proof -- the weight closure
// eagerly decodes the full TopologyMeta (W1-007), and apply decodes the
// maximal packed proof, before failing on the unregistered miner. The importer
// heap high-water is the decode baseline.
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// The fixed per-run term (W1-002 R8 batch item 2). The budget's `fixed_run`
// must be the measured WORST case of every L-independent allocation the VM
// memory meter does not charge -- not the HALT baseline.
// ---------------------------------------------------------------------------

#[test]
#[ignore = "V-A step-0 evidence/measurement harness: slow, run manually"]
fn i_worst_case_fixed_run() {
    use quip_protocol_runtime::configs::{
        vm_transform_retained_heap, MaxLoopDepth, MaxOutputSlots, MaxProgramBlocks, MaxProgramSize,
        VM_FIXED_RUN_ALLOWANCE, VM_FIXED_RUN_MEASURED,
    };
    let chain = Chain::new();
    let ms = max_steps();
    let calldata: Vec<i64> = (0..256).collect();

    let (empty, _) = chain.author(vec![]);
    let (_, empty_import) = chain.import(&empty);
    let (halt_block, halt_applied) = chain.author(vec![chain.execute("halt", &[], 10)]);
    let (_, halt_import) = chain.import(&halt_block);
    println!(
        "fixed_run: HALT baseline author {:.3} MiB, import net {:.3} MiB",
        mib(halt_applied[0].1),
        mib(halt_import.saturating_sub(empty_import)),
    );

    let mut worst = 0u32;
    for (name, bytes) in [
        ("fixed_worst", prog_fixed_worst()),
        ("fixed_worst_jumps", prog_fixed_worst_jumps()),
    ] {
        // Each program passes every check `store_program` applies. (They are
        // seeded at genesis for speed; on main, e40cfba filters `store_program`.)
        let program = xqvm::Program::decode(&bytes).expect("worst-case program decodes");
        assert_eq!(
            bytes.len(),
            MaxProgramSize::get() as usize,
            "{name}: maximal size"
        );
        assert_eq!(program.encode(), bytes, "{name}: canonical");
        assert!(
            pallet_xqvm::structural_gate(&program).is_ok(),
            "{name}: the structural gate admits it"
        );
        let shape = pallet_xqvm::ControlFlowShape::of(program.code());
        assert!(
            shape.blocks <= MaxProgramBlocks::get(),
            "{name}: within MaxProgramBlocks"
        );
        assert_eq!(
            shape.loop_depth,
            MaxLoopDepth::get(),
            "{name}: maximal loop nesting"
        );
        // 256 OUTPUT instructions write slots 0..=255; the header's lexical
        // count saturates at 255 by design (xqvm program.rs, "clamped to 255").
        assert_eq!(
            program.output_slots(),
            u8::MAX,
            "{name}: 256 OUTPUT instructions"
        );
        let (mut targets, mut jumps) = (0u32, 0u32);
        let mut stream = xqvm::InstructionStream::new(program.code());
        while let Some(Ok((_, _, instr))) = stream.next_instruction() {
            match instr {
                I::Target {} => targets += 1,
                I::Jump1 { .. } | I::Jump2 { .. } | I::JumpI1 { .. } | I::JumpI2 { .. } => {
                    jumps += 1
                }
                _ => {}
            }
        }
        if name != "fixed_worst" {
            assert_eq!(
                shape.blocks,
                MaxProgramBlocks::get(),
                "the jump chain uses every block MaxProgramBlocks allows"
            );
        }

        // The same run natively, to confirm the extremes are reached and not
        // faulted short: it completes with every output slot written.
        let mut vm = xqvm::Vm::new();
        vm.set_step_limit(ms);
        vm.set_memory_limit(max_vm_memory());
        vm.set_calldata(calldata.iter().copied().map(xqvm::RegVal::Int).collect());
        vm.set_output_slots(MaxOutputSlots::get() as usize);
        vm.run(&program)
            .unwrap_or_else(|e| panic!("{name}: runs to HALT natively: {e:?}"));

        let (block, applied) = chain.author(vec![chain.execute_with_outputs(
            name,
            &calldata,
            ms,
            MaxOutputSlots::get(),
        )]);
        assert!(
            matches!(applied[0].0, Ok(Ok(()))),
            "{name}: must succeed on chain: {}",
            outcome(&applied[0].0)
        );
        let (imported, import) = chain.import(&block);
        assert!(imported.is_ok(), "{name}: block must import: {imported:?}");
        let net = import.saturating_sub(empty_import);
        worst = worst.max(net);
        println!(
            "fixed_run {name}: {} B program, {} blocks ({targets} targets, {jumps} jumps), \
             stack {VM_STACK_LIMIT}, {} loops, 256 regs, {} outputs: author {:.3} MiB, \
             import {:.3} MiB, import net {:.3} MiB ({net} B)",
            bytes.len(),
            shape.blocks,
            shape.loop_depth,
            MaxOutputSlots::get(),
            mib(applied[0].1),
            mib(import),
            mib(net),
        );
    }
    // Holders (i) and (ii), R9 §A (QUI-2516): programs the full checker refused
    // and the structural gate stores. (i) holds every class at its maximum at
    // once and then faults StackOverflow; (ii) fills the stack from a 3-byte
    // loop body. Both count toward the fixed-run worst case, and (i) is
    // printed against the completed `fixed_worst_jumps` run: a fault must not
    // raise the high-water mark.
    let completed = worst;
    for (name, bytes, calldata, outputs, expect) in [
        (
            "fault_at_peak",
            prog_fault_at_peak(),
            calldata.clone(),
            MaxOutputSlots::get(),
            Some(STACK_OVERFLOW_FAULT),
        ),
        ("stack_loop", prog_stack_loop(), Vec::new(), 0, None),
    ] {
        let program = xqvm::Program::decode(&bytes).expect("decodes");
        assert_eq!(program.encode(), bytes, "{name}: canonical");
        assert!(
            pallet_xqvm::structural_gate(&program).is_ok(),
            "{name}: the structural gate admits it"
        );
        let (block, applied) = chain.author(vec![
            chain.execute_with_outputs(name, &calldata, ms, outputs)
        ]);
        assert_designed_outcome(&applied[0].0, expect, &format!("census i {name}"));
        let (imported, import) = chain.import(&block);
        assert!(imported.is_ok(), "{name}: block must import: {imported:?}");
        let net = import.saturating_sub(empty_import);
        worst = worst.max(net);
        println!(
            "fixed_run {name}: {} B program, outcome {}: author {:.3} MiB, import net \
             {:.3} MiB ({net} B; the completed fixed runs' worst is {completed} B)",
            bytes.len(),
            outcome(&applied[0].0),
            mib(applied[0].1),
            mib(net),
        );
    }
    // The loop-frame pile-ups that set the worst case under xqvm 0.5.0 are no
    // longer storable: 0.6.0's jump-span phase rejects their back-edge
    // (W1-011), so a program stored under 0.6.0 holds at most MaxLoopDepth
    // frames. One stored before it still piles up: `execute` does not
    // re-verify (pallet-xqvm's `execute_does_not_re_verify_a_stored_program`,
    // which pins `execute` only), nor does the mempool transform. The pins
    // assume a chain without one (`MaxVmMemory`'s precondition).
    for (name, bytes) in [
        ("fixed_worst_pile_range", prog_fixed_worst_pile(Pile::Range)),
        ("fixed_worst_pile_iter", prog_fixed_worst_pile(Pile::Iter)),
        ("iter_slices", prog_iter_slices()),
    ] {
        let program = xqvm::Program::decode(&bytes).expect("decodes");
        assert_eq!(
            pallet_xqvm::structural_gate(&program)
                .err()
                .map(|e| e.variant_name()),
            Some("JumpAcrossLoopBoundary"),
            "{name}: the pile-up must be rejected by the jump-span phase"
        );
    }
    println!(
        "fixed_run worst case (max of the above): {:.3} MiB ({worst} B); pinned \
         VM_FIXED_RUN_MEASURED {VM_FIXED_RUN_MEASURED} B",
        mib(worst)
    );
    // One-sided: a decrease passes; an increase fails until the pin is raised
    // from a measured run (and re-budgeted if it no longer fits).
    assert!(
        u64::from(worst) <= VM_FIXED_RUN_MEASURED,
        "the fixed per-run cost grew: measured {worst} B > pinned VM_FIXED_RUN_MEASURED \
         {VM_FIXED_RUN_MEASURED} B"
    );
    assert!(
        VM_FIXED_RUN_MEASURED.saturating_add(vm_transform_retained_heap())
            <= VM_FIXED_RUN_ALLOWANCE,
        "pinned fixed run {VM_FIXED_RUN_MEASURED} B + retained transform {} B exceeds the \
         {VM_FIXED_RUN_ALLOWANCE} B allowance",
        vm_transform_retained_heap()
    );
}

/// Census k's VM runs at cap `l`: the order sweep, the holder classes and the
/// stack run, with each run's label and designed outcome, and the sweep and
/// holder counts. Shared with the decode-expansion family (QUI-2790), which
/// combines them with its own block.
fn census_k_vm_runs(
    chain: &Chain,
    l: u64,
    ms: u64,
) -> (Vec<RuntimeCall>, Vec<(String, Option<u8>)>, usize, usize) {
    let sweep = order_sweep(chain, l, ms);
    // Each run's label and designed outcome, asserted once authored: a run
    // that faults early builds nothing, and Σ would silently lose it.
    let mut expected: Vec<(String, Option<u8>)> = sweep
        .iter()
        .map(|(name, _, _)| (name.clone(), sweep_designed_outcome(name)))
        .collect();
    let mut vm_calls: Vec<RuntimeCall> = sweep.into_iter().map(|(_, c, _)| c).collect();
    let n_sweep = vm_calls.len();
    // Holder classes (item 19): registers and OUTPUT clones in every order
    // they fit and the 256-B model order; and the value stack plus the
    // loop stack at their limits (census i's legal worst program, which
    // charges far below any cap here). No ITER pile-ups: since xqvm 0.6.0
    // (W1-011) a stored program cannot build one.
    let holders = holder_sweep(chain, l, ms);
    let n_holders = holders.len();
    for (name, call, expect) in holders {
        vm_calls.push(call);
        expected.push((name, expect));
    }
    let stack_calldata: Vec<i64> = (0..256).collect();
    // Its exact step count, natively, with a margin: a max-step limit
    // would crowd the other runs out of the block by weight.
    let stack_steps = {
        let program = xqvm::Program::decode(&prog_fixed_worst_jumps()).expect("decodes");
        let mut vm = xqvm::Vm::new();
        vm.set_step_limit(ms);
        vm.set_memory_limit(max_vm_memory());
        vm.set_calldata(
            stack_calldata
                .iter()
                .copied()
                .map(xqvm::RegVal::Int)
                .collect(),
        );
        vm.set_output_slots(256);
        vm.run(&program)
            .expect("the stack-holder run completes natively");
        (vm.steps() * 5 / 4).min(ms)
    };
    vm_calls.push(chain.execute_with_outputs(
        "fixed_worst_jumps",
        &stack_calldata,
        stack_steps,
        256,
    ));
    expected.push(("stack run (fixed_worst_jumps)".into(), None));
    (vm_calls, expected, n_sweep, n_holders)
}

/// Σ_orders evidence (W1-002 R8 items 10, 15, 19 and the xqvm 0.6.0 repin):
/// census g's combined block, with the register, OUTPUT and stack holder runs
/// and the `EQUALITY`/`ATLEASTW` vec-clone runs (holder iii, QUI-2546) added to
/// the mixed sweep, both swept to every reachable order
/// (next_pow2(L)). (Under xqvm 0.5.0 it also carried one `ITER` loop-frame
/// pile-up per order; 0.6.0 makes those unstorable.) At the shipped cap (1 MiB,
/// a power of two) and, for comparison, at an emulated 768 KiB: a
/// non-power-of-two cap of the same shape as the 1.5 MiB that was dropped
/// (3·2^18 against 3·2^19; a cap above the compiled 1 MiB cannot be emulated),
/// so the next-order case stays exercised. Asserts the shipped cap's Σ ratio
/// against `VM_SIGMA_ORDERS_PER_L` -- the comparison cap is expected to exceed
/// it, which is why the budget test requires power-of-two caps -- and that
/// every block imports and leaves at least a quarter of the heap free, after
/// printing every number.
///
/// **This test defines the pin**: Σ vs the empty block at the shipped cap must
/// not exceed `VM_SIGMA_ORDERS_PER_L` (STOP). It also prints the block's
/// same-count control ([`Chain::control_import`], the block-level share) and Σ
/// net of it (the VM's share, a lower bound), and STOPs if that net exceeds
/// the pin at either cap.
#[test]
#[ignore = "V-A step-0 evidence/measurement harness: slow, run manually"]
fn k_combined_block_with_holders_at_cap() {
    use sp_runtime::transaction_validity::{InvalidTransaction, TransactionValidityError};
    let chain = Chain::new();
    let ms = max_steps();
    assert_eq!(max_vm_memory(), SHIPPED_CAP, "pins the shipped 1 MiB cap");
    let k = quip_protocol_runtime::configs::VM_SIGMA_ORDERS_PER_L as f64;
    let (empty, _) = chain.author(vec![]);
    let (_, empty_import) = chain.import(&empty);
    let remark = |p: usize| -> RuntimeCall {
        frame_system::Call::<Runtime>::remark {
            remark: vec![0u8; p],
        }
        .into()
    };
    let body0 = opaque_body_len(&chain.sign(remark(0), 0));
    // The big remark on census d's worst plateau: a payload of 2 MiB + 1 KiB,
    // past both cliffs where its copies reach the 4 MiB allocator order.
    let big = remark(2 * MIB as usize + 1024);
    let fillers: Vec<RuntimeCall> = (0..1200)
        .map(|_| remark(2049usize.saturating_sub(body0)))
        .collect();
    // The shipped cap, and 768 KiB (not a power of two, emulated under the
    // compiled cap) for comparison only. Σ is asserted after both are
    // measured, so one run reports every number.
    // QUI-2548: the largest signed `set_code` admitted alone (Operational,
    // 3.75 MiB `BlockLength`), the start of the VM-then-set_code search below.
    let largest_sc_alone = largest_admitted_alone(
        &chain,
        &set_code_call,
        MIB as usize,
        quip_protocol_runtime::configs::OPERATIONAL_BLOCK_LENGTH as usize,
    );
    let mut sigma = Vec::new();
    let mut low_free = Vec::new();
    for l in [SHIPPED_CAP, 3 * MIB / 4] {
        let (vm_calls, expected, n_sweep, n_holders) = census_k_vm_runs(&chain, l, ms);
        let control = chain.control_import(&vm_calls, empty_import);
        let (vm_block, vm_applied) = chain.author_fast(vm_calls.clone());
        assert_eq!(vm_applied.len(), vm_calls.len(), "every VM run is included");
        for (r, (name, expect)) in vm_applied.iter().zip(&expected) {
            assert_designed_outcome(r, *expect, &format!("census k {name} at L={} KiB", l / KIB));
        }
        let (vm_ok, vm_heap) = chain.import(&vm_block);
        assert!(
            vm_ok.is_ok(),
            "sweep + iter at L={} KiB must import",
            l / KIB
        );
        let vm_net = vm_heap.saturating_sub(empty_import);
        let ratio = f64::from(vm_net) / l as f64;
        let ctl = f64::from(control) / l as f64;
        let net_ctl = f64::from(vm_net.saturating_sub(control)) / l as f64;
        println!(
            "Σ+holders@L={}KiB: {n_sweep} sweep + {n_holders} holder + 1 stack runs, importer net {:.3} MiB = {ratio:.4}·L vs empty; same-count control {ctl:.4}·L; net vs control {net_ctl:.4}·L (pinned {k}), import ok",
            l / KIB,
            mib(vm_net),
        );
        assert!(
            net_ctl <= k,
            "Σ at L={} KiB net of a same-count control (a lower bound) is {net_ctl:.4}·L, over the \
             pinned {k} -- STOP and report",
            l / KIB
        );
        sigma.push((l, ratio));
        // The combined blocks (option (a): architect, mythos and claude_reviewer, 2026-12-27,
        // at bench-bot `7be4441`). Since the stable2612 decode weight, the 2 MiB + 1 KiB remark
        // books about 0.58 s, so it and all of the VM runs no longer fit one block's weight, and
        // a block over the weight limit does not import (frame-executive stops at its first
        // over-limit extrinsic). So each block below is the largest an author can build of its
        // shape, weight-full by construction: a remark, then the longest run of VM runs that
        // still fits after it (the next run is refused with `ExhaustsResources`), then fillers;
        // or every VM run, then the largest remark that fits. Remarks just past each allocator
        // order below census d's 2 MiB plateau as well, since the remark's heap moves in steps
        // while VM runs trade against its weight (mythos). The last full combination, measured
        // at `eaf4378` before the bench-bot weights, is recorded in the evidence as not
        // reachable.
        let fits = |calls: &[RuntimeCall]| chain.author_fast(calls.to_vec()).1.len() == calls.len();
        // `head`, then `k` VM runs: the first `k`, or the last `k` if `from_end`.
        let with_runs = |head: &[RuntimeCall], k: usize, from_end: bool| -> Vec<RuntimeCall> {
            let mut v = head.to_vec();
            if from_end {
                v.extend(vm_calls[vm_calls.len() - k..].iter().cloned());
            } else {
                v.extend(vm_calls[..k].iter().cloned());
            }
            v
        };
        let longest_runs = |head: &[RuntimeCall], from_end: bool| -> usize {
            assert!(fits(head), "L={} KiB: the head alone fits", l / KIB);
            if fits(&with_runs(head, vm_calls.len(), from_end)) {
                return vm_calls.len();
            }
            let (mut lo, mut hi) = (0, vm_calls.len());
            while lo + 1 < hi {
                let mid = (lo + hi) / 2;
                if fits(&with_runs(head, mid, from_end)) {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            // One more run is refused for weight. Added at the end of a prefix, it is the
            // refused call; added at the front of a suffix, it shifts every later run, so the
            // first call over the limit can be any of them.
            let exhausts = TransactionValidityError::Invalid(InvalidTransaction::ExhaustsResources);
            match chain.first_refusal(with_runs(head, lo + 1, from_end)) {
                Some((index, refusal)) if refusal == exhausts => assert!(
                    from_end || index == head.len() + lo,
                    "L={} KiB: the run after the longest fitting prefix is the one refused, not \
                     call {index}",
                    l / KIB
                ),
                other => panic!(
                    "L={} KiB: one more VM run must be refused for weight, got {other:?}",
                    l / KIB
                ),
            }
            lo
        };
        // Author `calls`, check that the first `head` of them are included in order (the
        // builder includes in supplied order and only skips rejects), that oversupplied
        // fillers reach the block limit, and each included VM run's designed outcome
        // (`runs` are the indices into `vm_calls` of the VM runs at `calls[first_run..]`);
        // import and print.
        let mut measure_block = |name: String,
                                 calls: Vec<RuntimeCall>,
                                 head: usize,
                                 first_run: usize,
                                 runs: Vec<usize>,
                                 fillers_supplied: bool| {
            let supplied = calls.len();
            let (block, applied) = chain.author_fast(calls.clone());
            let included: Vec<RuntimeCall> = block.extrinsics[1..]
                .iter()
                .map(|xt| xt.0.function.clone())
                .collect();
            assert!(
                included.len() >= head && included[..head] == calls[..head],
                "[{name}] L={} KiB: the remark and its VM runs are included in order",
                l / KIB
            );
            if fillers_supplied {
                assert!(
                    applied.len() < supplied,
                    "[{name}] L={} KiB: the fillers reach the block limit",
                    l / KIB
                );
            }
            for (pos, run) in runs.iter().enumerate() {
                let (vm_name, expect) = &expected[*run];
                assert_designed_outcome(
                    &applied[first_run + pos],
                    *expect,
                    &format!("census k [{name}] {vm_name} at L={} KiB", l / KIB),
                );
            }
            let (imported, heap) = chain.import(&block);
            println!(
                "COMBINED+HOLDERS@L={}KiB [{name}]: supplied {supplied}, included {}, {} of {} VM runs, \
                 encoded {:.2} MiB; importer high-water {:.3} MiB (net {:.3}), {:.1} % of {HEAP_MIB} MiB free; \
                 import {}",
                l / KIB,
                applied.len(),
                runs.len(),
                vm_calls.len(),
                block.encode().len() as f64 / MIB as f64,
                mib(heap),
                mib(heap.saturating_sub(empty_import)),
                (HEAP_MIB - mib(heap)) / HEAP_MIB * 100.0,
                if imported.is_ok() { "IMPORTED" } else { "TRAP" }
            );
            assert!(
                imported.is_ok(),
                "[{name}] L={} KiB block must import",
                l / KIB
            );
            if mib(heap) > HEAP_MIB * 0.75 {
                low_free.push((l, name, mib(heap)));
            }
        };
        // A remark just past each allocator order up to census d's plateau (2 MiB + 1 KiB, the
        // `big` remark), then the longest prefix of VM runs that fits, then fillers.
        for payload in [
            256 * KIB as usize + 1024,
            512 * KIB as usize + 1024,
            MIB as usize + 1024,
            2 * MIB as usize + 1024,
        ] {
            let r = remark(payload);
            let k = longest_runs(std::slice::from_ref(&r), false);
            let mut calls = with_runs(std::slice::from_ref(&r), k, false);
            calls.extend(fillers.clone());
            measure_block(
                format!("remark {payload} B first, VM prefix"),
                calls,
                1 + k,
                1,
                (0..k).collect(),
                true,
            );
        }
        // The big remark, then the longest suffix of VM runs that fits (the holder and stack
        // runs first): an attacker chooses which runs follow the remark (claude_reviewer C3).
        {
            let k = longest_runs(std::slice::from_ref(&big), true);
            let mut calls = with_runs(std::slice::from_ref(&big), k, true);
            calls.extend(fillers.clone());
            measure_block(
                format!("remark {} B first, VM suffix", 2 * MIB + 1024),
                calls,
                1 + k,
                1,
                (vm_calls.len() - k..vm_calls.len()).collect(),
                true,
            );
        }
        // Every VM run, then the largest remark that fits (by bisection; one byte more is
        // refused), with the allocator order its copies reach.
        {
            let after_runs = |p: usize| {
                let mut v = vm_calls.clone();
                v.push(remark(p));
                v
            };
            let big_payload = 2 * MIB as usize + 1024;
            let p = if fits(&after_runs(big_payload)) {
                big_payload
            } else {
                let (mut lo, mut hi) = (0usize, big_payload);
                assert!(
                    fits(&after_runs(lo)),
                    "L={} KiB: an empty remark fits after the runs",
                    l / KIB
                );
                while lo + 1 < hi {
                    let mid = (lo + hi) / 2;
                    if fits(&after_runs(mid)) {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                assert!(
                    !fits(&after_runs(lo + 1)),
                    "L={} KiB: one byte more is refused",
                    l / KIB
                );
                lo
            };
            println!(
                "COMBINED+HOLDERS@L={}KiB [vm-first]: largest remark after all {} VM runs: payload {p} B \
                 (copies in the {} KiB allocator order)",
                l / KIB,
                vm_calls.len(),
                (p as u64 + ALLOC_HEADER).next_power_of_two() / KIB
            );
            let mut calls = after_runs(p);
            calls.extend(fillers.clone());
            measure_block(
                format!("all VM runs, then a {p} B remark"),
                calls,
                vm_calls.len() + 1,
                0,
                (0..vm_calls.len()).collect(),
                true,
            );
        }
        // claude_reviewer's `z_vm_then_setcode` at the new caps (QUI-2548):
        // every VM run, then the largest signed `set_code` that still fits the
        // Operational limits (included though it fails at dispatch). At the old
        // 5 MiB length a 4,196,352-B `set_code` here (the 8 MiB allocator order)
        // made the block unimportable. The payload is found by bisection
        // (claude_reviewer C1: since the stable2612 decode weight it can be bound by
        // weight rather than length) and checked both ways: it is included and one
        // byte more is not. Which limit binds is printed.
        //
        // This row stands in for the governance route's bare `apply_authorized_upgrade`
        // (which validation refuses unless its hash was authorized first) for the heap:
        // both are Operational and decode one `Vec<u8>` of code. Not for weight:
        // `CheckWeight` leaves an `apply_authorized_upgrade`'s code out of the decode length
        // (caefca1 frame-system check_weight.rs `decode_weight`), so the real 2.41 MB blob
        // books about 167.4 ms (its call weight, base and the decode of its 11 other bytes)
        // and the bare upgrade after these VM runs is bound by length, as this `set_code`
        // was before the bench-bot weights (3,718,826 B at `eaf4378`, in the same 4 MiB
        // allocator order as today's weight-bound payload). The real-blob two-step test
        // covers its inclusion and import.
        let vm_len: usize = vm_block.extrinsics[1..]
            .iter()
            .map(|xt| xt.encode().len())
            .sum();
        let with_sc = |p: usize| {
            let mut v = vm_calls.clone();
            v.push(set_code_call(p));
            chain.author_fast(v)
        };
        let sc_included = |block: &Block| {
            block.extrinsics.len() == vm_calls.len() + 2
                && matches!(
                    block.extrinsics.last().map(|xt| &xt.0.function),
                    Some(RuntimeCall::System(frame_system::Call::set_code { .. }))
                )
        };
        let length_bound = largest_sc_alone.saturating_sub(vm_len);
        let p = if sc_included(&with_sc(length_bound).0) {
            length_bound
        } else {
            let (mut lo, mut hi) = (0usize, length_bound);
            assert!(
                sc_included(&with_sc(lo).0),
                "L={} KiB: an empty set_code fits after the runs",
                l / KIB
            );
            while lo + 1 < hi {
                let mid = (lo + hi) / 2;
                if sc_included(&with_sc(mid).0) {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            lo
        };
        assert!(
            !sc_included(&with_sc(p + 1).0),
            "L={} KiB: a set_code one byte larger is refused",
            l / KIB
        );
        let binds = if p == length_bound {
            "length"
        } else {
            "weight"
        };
        let (block, applied) = with_sc(p);
        for (r, (name, expect)) in applied[..vm_calls.len()].iter().zip(&expected) {
            assert_designed_outcome(
                r,
                *expect,
                &format!("census k [vm-then-set_code] {name} at L={} KiB", l / KIB),
            );
        }
        let (imported, heap) = chain.import(&block);
        println!(
            "COMBINED+HOLDERS@L={}KiB [vm-then-set_code]: {} VM runs + a signed set_code of {p} B \
             ({binds} binds; largest alone {largest_sc_alone} B, VM extrinsics {vm_len} B), dispatch {:?}, \
             encoded {:.2} MiB; importer high-water {:.3} MiB (net {:.3}), {:.1} % of {HEAP_MIB} MiB \
             free; import {}",
            l / KIB,
            vm_calls.len(),
            applied.last(),
            block.encode().len() as f64 / MIB as f64,
            mib(heap),
            mib(heap.saturating_sub(empty_import)),
            (HEAP_MIB - mib(heap)) / HEAP_MIB * 100.0,
            if imported.is_ok() { "IMPORTED" } else { "TRAP" }
        );
        assert!(
            imported.is_ok(),
            "[vm-then-set_code] L={} KiB block must import: {imported:?}",
            l / KIB
        );
        if mib(heap) > HEAP_MIB * 0.75 {
            low_free.push((l, "vm-then-set_code".into(), mib(heap)));
        }
    }
    let ratio_of = |cap: u64| {
        sigma
            .iter()
            .find(|(l, _)| *l == cap)
            .map(|(_, ratio)| *ratio)
            .expect("measured")
    };
    let (shipped, comparison) = (ratio_of(SHIPPED_CAP), ratio_of(3 * MIB / 4));
    assert!(
        shipped <= k,
        "Σ at the shipped L={} KiB is {shipped:.4}·L, over the pinned {k} -- STOP and report",
        SHIPPED_CAP / KIB
    );
    // The non-power-of-two cap reaches the next allocator order, so it must
    // measure higher; if it does not, the sweeps stopped covering that order.
    assert!(
        comparison > shipped,
        "768 KiB measured {comparison:.4}·L, not above the shipped {shipped:.4}·L: \
         the next-order coverage of the sweeps has rotted"
    );
    assert!(
        low_free.is_empty(),
        "blocks leave under 25% of the {HEAP_MIB} MiB heap free: {low_free:?}"
    );
}

/// The benchmark's verify-worst `store_program` shape (pallet-xqvm
/// `build_blocks_program`): `nesting` RANGE levels around unreferenced
/// TARGETs, NOP-padded to `len` encoded bytes, `blocks` basic blocks.
fn prog_verify_worst(len: usize, blocks: usize, nesting: usize) -> Vec<u8> {
    const XQBC_HEADER_LEN: usize = 15;
    let body = len - XQBC_HEADER_LEN - 1;
    let targets = blocks - 2 * nesting;
    let mut code = Vec::with_capacity(body + 1);
    for _ in 0..nesting {
        code.extend_from_slice(&[0x11, 0, 0x11, 1, 0x08]); // PUSH1 0, PUSH1 1, RANGE
    }
    code.extend(core::iter::repeat_n(0x00u8, targets)); // TARGET
    code.extend(core::iter::repeat_n(0x07u8, nesting)); // NEXT
    code.resize(body, 0xF0); // NOP
    code.push(0xFF); // HALT
    let bytes = xqvm::Program::new(code).encode();
    assert_eq!(bytes.len(), len);
    bytes
}

/// Non-VM term check (W1-002 R8 item 15): `store_program` decodes the program
/// and runs the structural gate over it (block and depth count, loop nesting,
/// jump span). Under xqvm's full checker this peaked at 3.76 MiB, because the
/// checker's CFG grows with basic blocks; the gate measures 1.36 MiB. The
/// budget's non-VM term is sized on `submit_proof` (3.27 MiB, census f).
/// Measures author and importer heap of one `store_program` at
/// `MaxProgramSize` and `MaxProgramBlocks`, for the benchmark's nested shape
/// and census i's programs. The gate runs before the duplicate check, so a
/// program already seeded at genesis still spends the full check.
#[test]
#[ignore = "V-A step-0 evidence/measurement harness: slow, run manually"]
fn l_store_program_verify_peak() {
    use quip_protocol_runtime::configs::{MaxLoopDepth, MaxProgramBlocks, MaxProgramSize};
    let chain = Chain::new();
    let len = <MaxProgramSize as Get<u32>>::get() as usize;
    let blocks = <MaxProgramBlocks as Get<u32>>::get() as usize;
    let depth = <MaxLoopDepth as Get<u32>>::get() as usize;
    let (empty, _) = chain.author(vec![]);
    let (_, empty_import) = chain.import(&empty);
    for (name, bytes) in [
        (
            "bench nested",
            prog_verify_worst(len, blocks, depth.min((blocks - 1) / 2)),
        ),
        ("bench flat", prog_verify_worst(len, blocks, 0)),
        ("fixed_worst_jumps", prog_fixed_worst_jumps()),
    ] {
        let call: RuntimeCall = pallet_xqvm::Call::<Runtime>::store_program {
            bytecode: bytes.clone().try_into().expect("fits MaxProgramSize"),
        }
        .into();
        let (block, applied) = chain.author(vec![call]);
        let (imported, import) = chain.import(&block);
        println!(
            "store_program [{name}]: {} B, outcome {}, author apply {:.3} MiB, import net {:.3} MiB, import {}",
            bytes.len(),
            outcome(&applied[0].0),
            mib(applied[0].1),
            mib(import.saturating_sub(empty_import)),
            if imported.is_ok() { "ok" } else { "TRAP" }
        );
        assert!(imported.is_ok(), "[{name}] block must import");
        let net = u64::from(import.saturating_sub(empty_import));
        assert!(
            net <= quip_protocol_runtime::configs::VM_NON_VM_BASELINE,
            "[{name}] store_program import net {net} B exceeds the pinned non-VM term \
             VM_NON_VM_BASELINE ({} B)",
            quip_protocol_runtime::configs::VM_NON_VM_BASELINE
        );
    }
}

/// Σ_orders at emulated caps (W1-002 R8 items 10, 19 and the xqvm 0.6.0
/// repin), a SCALE CHECK: census c's mixed order sweep plus every holder run
/// ([`holder_sweep`]), at L' = 256 KiB, 512 KiB and 1 MiB. Census k at the
/// shipped cap is what defines the pin.
///
/// Three figures per cap (claude's and the architect's R8 on A6c/A6d):
/// - Σ vs the empty block. At a small L' this includes allocations that do
///   not scale with L' -- the fixed run and block-level overhead -- divided
///   by L'. Its step of about 0.56 MiB (about 2·L') at 256 KiB is a
///   block-level allocation made when the block finalizes (at 256 KiB the 85th
///   extrinsic crosses an allocator doubling; the same block trapped at apply
///   does not show it), not VM growth.
///   So over the pin it is REPORTED for investigation, not a STOP.
/// - The same-count control ([`Chain::control_import`]): the block-level share.
/// - Σ net of that control: the VM's share, a LOWER bound (the VM runs reuse
///   chunks the control's runs freed). Over the pin it is conclusive: STOP.
///
/// Two kinds of STOP, and both are needed: the legality checks
/// ([`Chain::legal_call`], [`Chain::legal_clone_call`]) are the STOP for a
/// run's SHAPE -- a run no chain at a real cap of L' makes panics there,
/// before it is measured -- and the Σ gates above are the STOP for SIZE. The
/// Σ gates alone do not stop an illegal run: one that adds about 2·L' only
/// reaches the vs-empty figure, which at most reports; at 512 KiB it passed
/// outright.
///
/// Up to xqvm 0.5.0 this test measured `ITER` loop-frame pile-ups (28.65·L'
/// at 256 KiB); 0.6.0's jump-span phase (W1-011) rejects them at
/// `store_program`, which census i asserts.
#[test]
#[ignore = "V-A step-0 evidence/measurement harness: slow, run manually"]
fn j_sigma_at_emulated_caps() {
    let chain = Chain::new();
    let ms = max_steps();
    let (empty, _) = chain.author(vec![]);
    let (_, empty_import) = chain.import(&empty);
    let k = quip_protocol_runtime::configs::VM_SIGMA_ORDERS_PER_L as f64;
    let mut worst = 0f64;
    let mut worst_net = 0f64;
    for lp in [256 * KIB, 512 * KIB, MIB] {
        let sweep = order_sweep(&chain, lp, ms);
        // Each run's label and designed outcome, as in census k: a run that
        // faults early builds nothing, and Σ would silently lose it. This is
        // the only coverage at L' = 256 and 512 KiB.
        let mut expected: Vec<(String, Option<u8>)> = sweep
            .iter()
            .map(|(name, _, _)| (name.clone(), sweep_designed_outcome(name)))
            .collect();
        let mut calls: Vec<RuntimeCall> = sweep.into_iter().map(|(_, c, _)| c).collect();
        let holders = holder_sweep(&chain, lp, ms);
        let n_holders = holders.len();
        for (name, call, expect) in holders {
            calls.push(call);
            expected.push((name, expect));
        }
        let supplied = calls.len();
        let control = chain.control_import(&calls, empty_import);
        let (block, applied) = chain.author(calls);
        assert_eq!(
            applied.len(),
            supplied,
            "the builder must include every run"
        );
        for ((r, _), (name, expect)) in applied.iter().zip(&expected) {
            assert_designed_outcome(
                r,
                *expect,
                &format!("census j {name} at L'={} KiB", lp / KIB),
            );
        }
        let (imported, heap) = chain.import(&block);
        assert!(
            imported.is_ok(),
            "sweep + holders at L'={} KiB must import",
            lp / KIB
        );
        let net = heap.saturating_sub(empty_import);
        let ratio = f64::from(net) / lp as f64;
        let ctl = f64::from(control) / lp as f64;
        let vm = f64::from(heap.saturating_sub(empty_import).saturating_sub(control)) / lp as f64;
        println!(
            "sweep + {n_holders} holder runs at L'={} KiB: {supplied} xts, \
             import net {:.3} MiB = {ratio:.2} x L' vs empty; same-count control \
             {ctl:.2} x L'; net vs control {vm:.2} x L' (pinned Σ multiple {k})",
            lp / KIB,
            mib(net),
        );
        if ratio > k {
            println!(
                "REPORT AND INVESTIGATE: Σ vs empty at L'={} KiB is {ratio:.2} x L' > {k}",
                lp / KIB
            );
        }
        worst = worst.max(ratio);
        worst_net = worst_net.max(vm);
    }
    println!("census j worst: {worst:.2} x L' vs empty, {worst_net:.2} x L' net vs control");
    assert!(
        worst_net <= k,
        "the VM's Σ, net of a same-count control (a lower bound), exceeds the pin \
         ({worst_net:.2} x L' > {k}) -- STOP and report"
    );
}

#[test]
#[ignore = "V-A step-0 evidence/measurement harness: slow, run manually"]
fn f_non_vm_baseline_submit_proof() {
    use quantum_validation::AllowedValueSpec;
    let chain = Chain::new();
    // Maximal topology: MaxNodes=5000 u32 nodes, MaxEdges=50000 (u32,u32) edges.
    let nodes: Vec<u32> = (0..5000u32).collect();
    let edges: Vec<(u32, u32)> = (0..50000u32).map(|e| (e % 5000, (e + 1) % 5000)).collect();
    type MaxN = <Runtime as pallet_quantum_pow::Config>::MaxNodes;
    type MaxE = <Runtime as pallet_quantum_pow::Config>::MaxEdges;
    type MaxA = <Runtime as pallet_quantum_pow::Config>::MaxAllowedValues;
    type Meta = pallet_quantum_pow::types::TopologyMeta<
        BoundedVec<u32, MaxN>,
        BoundedVec<(u32, u32), MaxE>,
        BoundedVec<quantum_validation::MilliValue, MaxA>,
        u32,
    >;
    let meta: Meta = pallet_quantum_pow::types::TopologyMeta {
        nodes: BoundedVec::try_from(nodes).unwrap(),
        edges: BoundedVec::try_from(edges).unwrap(),
        allowed_h_values: AllowedValueSpec::IntegerRange { min: -1, max: 1 },
        allowed_j_values: AllowedValueSpec::IntegerRange { min: -1, max: 1 },
        allowed_spin_values: AllowedValueSpec::IntegerRange { min: -1, max: 1 },
        registered_at: 0u32,
        // A plain topology (main's families, merged into the reconciled line).
        family: None,
    };
    let meta_enc = meta.encode();
    let topology_hash = BlakeTwo256::hash(&meta_enc);
    println!(
        "maximal TopologyMeta: {} B encoded (5000 nodes, 50000 edges)",
        meta_enc.len()
    );

    // Maximal packed proof: MaxSolutions=32 solutions, each MaxNodes=5000 bytes.
    let one_sol: Vec<u8> = vec![0b0101_0101u8; 5000];
    let solutions: Vec<BoundedVec<u8, MaxN>> = (0..32)
        .map(|_| BoundedVec::try_from(one_sol.clone()).unwrap())
        .collect();
    let proof = pallet_quantum_pow::types::QuantumProof {
        topology_hash,
        nonce: sp_core::U256::zero(),
        salt: [0u8; 32],
        solutions: BoundedVec::try_from(solutions).unwrap(),
        device_access_time_us: 0,
    };
    let call: RuntimeCall = pallet_quantum_pow::Call::<Runtime>::submit_proof { proof }.into();
    println!(
        "maximal QuantumProof: call encodes to {} B (32 x 5000-byte packed solutions)",
        call.encode().len()
    );

    // Seed the topology (meta and, since W1-007, its summary) and register the
    // signer as a miner. The weight closure now reads only the fixed-size
    // summary, so the full meta is decoded in dispatch, after the miner,
    // per-block and registration checks: a registered miner is what reaches
    // that decode, the worst case this baseline measures.
    let mut g = chain.genesis.clone();
    g.top.insert(
        pallet_quantum_pow::RegisteredTopologies::<Runtime>::hashed_key_for(topology_hash),
        meta_enc,
    );
    g.top.insert(
        pallet_quantum_pow::TopologySummary::<Runtime>::hashed_key_for(topology_hash),
        pallet_quantum_pow::types::TopologySummaryInfo {
            nodes: meta.nodes.len() as u32,
            edges: meta.edges.len() as u32,
            allowed_h_values: meta.allowed_h_values.clone(),
            allowed_j_values: meta.allowed_j_values.clone(),
            family_id: None,
        }
        .encode(),
    );
    let mut seeded = TestExternalities::new(g);
    seeded.execute_with(|| {
        pallet_quantum_pow::Pallet::<Runtime>::register_miner(
            quip_protocol_runtime::RuntimeOrigin::signed(account_id_from_public(
                &chain.attacker.public(),
            )),
        )
        .expect("miner registers");
    });
    let sub = Chain {
        executor: census_executor(),
        genesis: snapshot(&mut seeded),
        genesis_hash: chain.genesis_hash,
        attacker: HybridPair::from_seed_slice(&[0xA7; 32]).unwrap(),
        programs: vec![],
    };
    let (empty, _) = sub.author(vec![]);
    let (_, empty_import) = sub.import(&empty);
    // submit_proof from a registered miner on a registered topology: apply
    // decodes the proof, dispatch decodes the full meta, then the call fails a
    // later check (the topology is not mineable).
    let (block, applied) = sub.author(vec![call]);
    let (_, import_heap) = sub.import(&block);
    println!(
        "submit_proof: author heap {:.3} MiB, {}",
        mib(applied[0].1),
        outcome(&applied[0].0)
    );
    println!(
        "NON-VM BASELINE (importer, meta+proof decode) = {:.3} MiB net (empty baseline {:.3} MiB)",
        mib(import_heap.saturating_sub(empty_import)),
        mib(empty_import)
    );
}

// ---------------------------------------------------------------------------
// Combined end-to-end regression (owner/architect required). ONE importer
// block at the shipped 1 MiB cap carrying, together: the mixed-family order
// sweep (samples across orders + SETLINE/SETQUAD BTreeMap-node runs +
// vec+EQUALITY), the ~2 MiB signed remark (payload 2 MiB + 1 KiB, past the
// 2 MiB payload cliff) applied under a fresh nonce, and
// 2,049-byte-body fillers as far as weight/length allow. Asserts the block
// imports and prints the measured high-water against the pinned budget sum
// (`vm_importer_budget()`).
// Also measures the mixed-family Σ at the shipped L directly (not extrapolated).
// ---------------------------------------------------------------------------

#[test]
#[ignore = "V-A step-0 combined end-to-end: slow, run manually (owner-required)"]
fn g_combined_block_imports_at_cap() {
    let chain = Chain::new();
    let ms = max_steps();
    assert_eq!(
        max_vm_memory(),
        SHIPPED_CAP,
        "combined test pins the shipped 1 MiB cap"
    );
    let l = SHIPPED_CAP;

    // (1) Mixed-family Σ at the shipped L, measured standalone first.
    let sweep = order_sweep(&chain, l, ms);
    let sweep_calls: Vec<RuntimeCall> = sweep.iter().map(|(_, c, _)| c.clone()).collect();
    let (empty, _) = chain.author(vec![]);
    let (_, empty_import) = chain.import(&empty);
    let (sweep_block, sweep_applied) = chain.author_fast(sweep_calls.clone());
    assert_eq!(
        sweep_applied.len(),
        sweep.len(),
        "every sweep run is included"
    );
    for ((name, _, _), r) in sweep.iter().zip(&sweep_applied) {
        assert_designed_outcome(
            r,
            sweep_designed_outcome(name),
            &format!("census g {name} at L={} KiB", l / KIB),
        );
    }
    let (sweep_ok, sweep_heap) = chain.import(&sweep_block);
    let sweep_net = sweep_heap.saturating_sub(empty_import);
    println!(
        "Σ@L={}KiB: {} runs, importer net {:.3} MiB = {:.2}·L, import {}",
        l / KIB,
        sweep.len(),
        mib(sweep_net),
        f64::from(sweep_net) / l as f64,
        if sweep_ok.is_ok() { "ok" } else { "TRAP" }
    );
    assert!(
        sweep_ok.is_ok(),
        "mixed Σ sweep at the shipped cap must import"
    );

    // (2) Combined block, authored the real way. `Chain::author_fast` drops any
    // extrinsic the builder cannot fit (apply returns an outer Err such as
    // ExhaustsResources; nonces are assigned at apply time, so a drop leaves
    // no future nonce behind) and finalizes to a true header, so whatever it
    // admits is by definition an authorable block that a correct importer
    // must accept. Contents: the full
    // shipped-cap mixed-family sweep (all runs), the ~2 MiB signed remark (fresh
    // nonce) and 2,049-B-body fillers up to the length cap. The remark's
    // payload is 2 MiB + 1 KiB, on census d's worst plateau, past both cliffs
    // where its copies reach the 4 MiB allocator order (A6h); until A8 it was
    // a 2^21+1 opaque body, whose payload sat about 1.7 KB under the cliff.
    // Authored in both orders so neither the remark nor the sweep is privileged.
    let remark = |p: usize| -> RuntimeCall {
        frame_system::Call::<Runtime>::remark {
            remark: vec![0u8; p],
        }
        .into()
    };
    let body0 = opaque_body_len(&chain.sign(remark(0), 0));
    let big_payload = 2 * MIB as usize + 1024;
    let filler_payload = (2049usize).saturating_sub(body0);
    // More fillers than any block can hold, so the author fills the block
    // until the builder refuses (weight or length) and stops after its skip
    // limit: the block is builder-full, not stopped short by the harness.
    let fillers: Vec<RuntimeCall> = (0..1200).map(|_| remark(filler_payload)).collect();
    let big = remark(big_payload);

    // The pinned budget terms, derived from the runtime's shared items (Σ at the
    // cap + the fixed-run allowance + block residency + the non-VM baseline),
    // so a change to any of them flows through here.
    use quip_protocol_runtime::configs::vm_importer_budget;
    let term_sum_mib = vm_importer_budget() as f64 / MIB as f64;

    for (order, calls) in [
        ("remark-first", {
            let mut v = vec![big.clone()];
            v.extend(sweep_calls.clone());
            v.extend(fillers.clone());
            v
        }),
        ("sweep-first", {
            let mut v = sweep_calls.clone();
            v.push(big.clone());
            v.extend(fillers.clone());
            v
        }),
    ] {
        let supplied = calls.len();
        let (block, applied) = chain.author_fast(calls);
        let included = applied.len();
        let dropped = supplied - included;
        let (imported, heap) = chain.import(&block);
        let net = heap.saturating_sub(empty_import);
        let import_status = match &imported {
            Ok(_) => "IMPORTED".to_string(),
            Err(e) => format!(
                "TRAP: {}",
                e.lines()
                    .next()
                    .unwrap_or("")
                    .chars()
                    .take(160)
                    .collect::<String>()
            ),
        };
        println!(
            "COMBINED [{order}]: supplied {supplied}, included {included} (dropped {dropped} by the builder), block xts {}, encoded {:.2} MiB; importer high-water {:.3} MiB (net {:.3}); import {import_status}",
            block.extrinsics.len(),
            block.encode().len() as f64 / MIB as f64,
            mib(heap),
            mib(net),
        );
        assert!(
            dropped > 0,
            "[{order}] the builder never refused a filler, so the block is not full"
        );
        // A correct importer must accept a block the builder produced; a trap
        // here would be an author/importer divergence to stop and report.
        assert!(
            imported.is_ok(),
            "[{order}] authored block must import; got {import_status}",
        );
        assert!(
            mib(net) as f64 <= term_sum_mib,
            "[{order}] high-water {:.3} MiB exceeds the pinned budget terms {:.1} MiB -- STOP and report",
            mib(net),
            term_sum_mib,
        );
        assert!(
            mib(heap) as f64 <= HEAP_MIB * 0.75,
            "[{order}] high-water {:.3} MiB leaves under 25% of the {:.0} MiB heap free",
            mib(heap),
            HEAP_MIB,
        );
        // The block carries the ~2 MiB remark and the full sweep alongside as
        // many fillers as the builder accepted, so the remark and the full
        // sweep co-occur in one builder-full, importable block. Proven from
        // the block itself, not from a count the fillers alone could meet:
        // extrinsic 0 is the timestamp inherent, and `applied[i]` is the
        // result of extrinsic i + 1.
        assert_eq!(
            block.extrinsics.len(),
            included + 1,
            "[{order}] the block is the timestamp plus every applied extrinsic"
        );
        let mut vm_runs = Vec::new();
        let mut big_remarks = 0usize;
        for (xt, r) in block.extrinsics[1..].iter().zip(&applied) {
            match &xt.0.function {
                RuntimeCall::Xqvm(pallet_xqvm::Call::execute { .. }) => vm_runs.push(r),
                RuntimeCall::System(frame_system::Call::remark { remark })
                    if remark.len() > MIB as usize =>
                {
                    big_remarks += 1
                }
                _ => {}
            }
        }
        assert_eq!(
            vm_runs.len(),
            sweep.len(),
            "[{order}] every sweep run must be in the block (found {} of {})",
            vm_runs.len(),
            sweep.len(),
        );
        for ((name, _, _), r) in sweep.iter().zip(&vm_runs) {
            assert_designed_outcome(
                r,
                sweep_designed_outcome(name),
                &format!("census g [{order}] {name}"),
            );
        }
        assert_eq!(
            big_remarks, 1,
            "[{order}] the ~2 MiB remark must be in the block"
        );
        let vm_plus_remark = 1 + sweep.len();
        println!(
            "COMBINED [{order}]: remark + full {}-run sweep + {} fillers fit and import; {dropped} calls dropped by the builder",
            sweep.len(),
            included - vm_plus_remark,
        );
    }
}

// ---------------------------------------------------------------------------
// F3 (W1-002 R8): `submit_solution` with a transform program, end to end. One
// order is seeded at genesis through the real extrinsics (job spec with an
// identity transform, registered solver, an Open 5,000-node order); a block of
// maximal `submit_solution`s (QuantumMaxSolutions x QuantumMaxNodes spins, so
// every call runs QuantumMaxSolutions transform VMs and retains the
// `transformed` accumulator) is authored builder-full and imported under
// `WasmExecutor`. This measures the retained term in the importer's heap
// rather than restating it as payload arithmetic.
// ---------------------------------------------------------------------------

/// Copy every top-level key/value of `ext` into a genesis `Storage`.
fn snapshot(ext: &mut TestExternalities) -> Storage {
    let mut storage = Storage::default();
    ext.execute_with(|| {
        let mut key = Vec::new();
        while let Some(next) = sp_io::storage::next_key(&key) {
            let value = sp_io::storage::get(&next).expect("listed key has a value");
            storage.top.insert(next.clone(), value.to_vec());
            key = next;
        }
    });
    storage
}

#[test]
#[ignore = "V-A census: slow, run manually"]
fn h_submit_solution_with_transform_imports() {
    use pallet_quantum_compute_mempool::types;
    use quip_protocol_runtime::RuntimeOrigin;
    type Mempool = pallet_quantum_compute_mempool::Pallet<Runtime>;
    type Cfg = Runtime;
    let chain = Chain::new();
    let max_solutions = <Cfg as pallet_quantum_compute_mempool::Config>::MaxSolutions::get();
    let max_nodes = <Cfg as pallet_quantum_compute_mempool::Config>::MaxNodes::get();

    // Identity transform: echo calldata[0] (the spin VecInt) to output slot 0.
    let mut b = InstructionBuilder::new();
    b.emit_push(0).emit(I::Input { reg: R(0) });
    b.emit_push(0).emit(I::Output { reg: R(0) });
    b.emit(I::Halt {});
    let ident = encode(b);
    let ident_hash = BlakeTwo256::hash(&ident);

    let solver = account_id_from_public(&chain.attacker.public());
    let proposer = account_id_from_public(
        &HybridPair::from_seed_slice(&[0xB0; 32])
            .expect("valid seed")
            .public(),
    );
    let mut ext = TestExternalities::new(chain.genesis.clone());
    let order_id = ext.execute_with(|| {
        let bounded: BoundedVec<u8, <Cfg as pallet_xqvm::Config>::MaxProgramSize> =
            ident.clone().try_into().expect("fits");
        pallet_xqvm::Programs::<Cfg>::insert(ident_hash, bounded);
        let reward = <Cfg as pallet_quantum_compute_mempool::Config>::MinReward::get();
        let _ = <pallet_balances::Pallet<Cfg> as frame_support::traits::Currency<_>>::make_free_balance_be(
            &proposer,
            reward.saturating_mul(10),
        );
        let name: BoundedVec<u8, frame_support::traits::ConstU32<128>> =
            b"census-transform".to_vec().try_into().expect("fits");
        let spec_id = BlakeTwo256::hash_of(&(
            name.clone(),
            types::Formulation::Ising,
            None::<H256>,
            Some(ident_hash),
        ));
        Mempool::register_job_spec(
            RuntimeOrigin::root(),
            proposer.clone(),
            name,
            types::Formulation::Ising,
            None,
            Some(ident_hash),
        )
        .expect("job spec with transform registers");
        Mempool::register_solver(RuntimeOrigin::signed(solver.clone()), types::MinerType::Cpu)
            .expect("solver registers");
        let nodes: Vec<u32> = (0..max_nodes).collect();
        let edges: Vec<(u32, u32)> = (0..max_nodes).map(|i| (i, (i + 1) % max_nodes)).collect();
        let order_id = pallet_quantum_compute_mempool::NextOrderId::<Cfg>::get();
        Mempool::propose_job(
            RuntimeOrigin::signed(proposer.clone()),
            spec_id,
            types::IsingParams {
                nodes: nodes.try_into().expect("nodes fit"),
                edges: edges.try_into().expect("edges fit"),
                h_values: vec![0; max_nodes as usize].try_into().expect("h fit"),
                j_values: vec![-1_000; max_nodes as usize].try_into().expect("j fit"),
                max_energy_milli: None,
                min_diversity_milli: None,
                min_solutions: None,
            },
            reward,
            types::JobMode::Open,
            types::RewardResolution::TopNEqual {
                n: types::MAX_REWARD_WINNERS,
            },
            10,
            5,
            types::ResultDelivery::OnChainOnly,
        )
        .expect("order proposes");
        order_id
    });
    let seeded = Chain {
        executor: census_executor(),
        genesis: snapshot(&mut ext),
        genesis_hash: chain.genesis_hash,
        attacker: HybridPair::from_seed_slice(&[0xA7; 32]).expect("valid seed"),
        programs: vec![],
    };

    // More calls than a block can hold: the builder decides how many fit.
    let supplied = 64u32;
    // Every call comes from the one census signer, and a repeat submission is
    // accepted only if its best energy strictly improves (`SolutionNotImproved`
    // otherwise). On this ferromagnetic ring (J = -1000) each domain wall costs
    // energy, so call `v` alternates the first 2 * (supplied - v) spins and is
    // all +1 after: later calls have strictly fewer walls, so each one improves.
    let submit = |variant: u32| -> RuntimeCall {
        let frustrated = 2 * (supplied - variant);
        let solutions: Vec<BoundedVec<i8, _>> = (0..max_solutions)
            .map(|_| {
                (0..max_nodes)
                    .map(|i| {
                        if i < frustrated && i % 2 == 1 {
                            -1i8
                        } else {
                            1
                        }
                    })
                    .collect::<Vec<_>>()
                    .try_into()
                    .expect("spins fit")
            })
            .collect();
        pallet_quantum_compute_mempool::Call::<Cfg>::submit_solution {
            order_id,
            solutions: solutions.try_into().expect("solutions fit"),
        }
        .into()
    };
    let (empty, _) = seeded.author(vec![]);
    let (_, empty_import) = seeded.import(&empty);
    let (block, applied, dropped) = seeded.author_with((0..supplied).map(submit).collect(), true);
    for (i, (r, _)) in applied.iter().enumerate() {
        assert!(
            matches!(r, Ok(Ok(()))),
            "submit_solution {i} must succeed, got {}",
            outcome(r)
        );
    }
    assert!(!applied.is_empty(), "at least one submit_solution must fit");
    let author_max = applied.iter().map(|(_, h)| *h).max().unwrap_or_default();
    let (imported, import_heap) = seeded.import(&block);
    println!(
        "F3 submit_solution x{} ({max_solutions} x {max_nodes} spins, identity transform): \
         supplied {supplied}, dropped {dropped}, encoded {:.2} MiB; author apply max {:.3} MiB; \
         importer high-water {:.3} MiB (net of empty block {:.3})",
        applied.len(),
        block.encode().len() as f64 / MIB as f64,
        mib(author_max),
        mib(import_heap),
        mib(import_heap.saturating_sub(empty_import)),
    );
    assert!(
        imported.is_ok(),
        "seeded submit_solution block must import: {imported:?}"
    );
}

// ---------------------------------------------------------------------------
// QUI-2790 D1: the decode-expansion family. Until D3 the runtime decoded each
// call under `generic::UncheckedExtrinsic`'s default tracked `MAX_CALL_SIZE`,
// 16 MiB, which revive's wrapper inherits; since D3 it sets its own, 4 MiB
// (`quip_protocol_runtime::MAX_CALL_SIZE`). QUI-2548's closure bounded encoded
// length only. Types that expand on decode -- BABE report header digests, utility
// batch call lists, `Vec<Vec<u8>>` under Root-only calls reachable inside a
// batch -- reach several times that limit in importer heap from a few hundred
// KB of extrinsic. Measured red first (claude_reviewer R9: a block of three
// BABE reports plus a remark traps at import); D3's lower decode limit is
// meant to make it pass, and D4 flips the expectation.
// ---------------------------------------------------------------------------

/// A signed BABE `report_equivocation` whose two headers carry `n1` and `n2`
/// one-byte digest items (`RuntimeEnvironmentUpdated`: 1 B encoded, a whole
/// `DigestItem` in memory). The proof is a small `BoundedMembershipProof`, so the
/// headers are what is measured; the report fails at dispatch.
fn babe_digest_report(n1: u32, n2: u32) -> RuntimeCall {
    let logs = |n: u32| vec![DigestItem::RuntimeEnvironmentUpdated; n as usize];
    babe_report(logs(n1), logs(n2), vec![vec![0u8; 3]])
}

/// A signed BABE equivocation report with explicit header logs and explicit
/// key-owner-proof trie nodes (claude_reviewer R13's `r13_babe2`). Since
/// GregoAI 006 the proof is a `BoundedMembershipProof`: at most
/// `MAX_PROOF_NODES` nodes of at most `MAX_PROOF_NODE_BYTES` each, so a proof
/// past the bound cannot be built as a value, and asking for one panics
/// (claude_reviewer F25).
fn babe_report(
    logs1: Vec<DigestItem>,
    logs2: Vec<DigestItem>,
    trie_nodes: Vec<Vec<u8>>,
) -> RuntimeCall {
    use sp_consensus_babe::{AuthorityPair, EquivocationProof};
    let offender = AuthorityPair::from_string("//NotAValidator", None)
        .expect("valid seed")
        .public();
    let header = |logs: Vec<DigestItem>, t: u8| {
        Header::new(
            1,
            H256::repeat_byte(t),
            H256::zero(),
            H256::zero(),
            Digest { logs },
        )
    };
    pallet_babe::Call::<Runtime>::report_equivocation {
        equivocation_proof: Box::new(EquivocationProof {
            offender,
            slot: Slot::from(1u64),
            first_header: header(logs1, 1),
            second_header: header(logs2, 2),
        }),
        key_owner_proof: BoundedMembershipProof {
            session: 0,
            trie_nodes: trie_nodes
                .into_iter()
                .map(|node| node.try_into().expect("within MAX_PROOF_NODE_BYTES"))
                .collect::<Vec<_>>()
                .try_into()
                .expect("within MAX_PROOF_NODES"),
            validator_count: 64,
        },
    }
    .into()
}

/// The utility batch calls.
#[derive(Clone, Copy)]
enum BatchKind {
    Batch,
    BatchAll,
    ForceBatch,
}

/// A batch of `n` empty remarks: 3 B each encoded, a whole `RuntimeCall` each
/// in memory.
fn remark_batch(kind: BatchKind, n: u32) -> RuntimeCall {
    let remark: RuntimeCall = frame_system::Call::<Runtime>::remark { remark: vec![] }.into();
    let calls = vec![remark; n as usize];
    match kind {
        BatchKind::Batch => pallet_utility::Call::<Runtime>::batch {
            calls: calls.into_iter().map(Into::into).collect(),
        }
        .into(),
        BatchKind::BatchAll => pallet_utility::Call::<Runtime>::batch_all {
            calls: calls.into_iter().map(Into::into).collect(),
        }
        .into(),
        BatchKind::ForceBatch => pallet_utility::Call::<Runtime>::force_batch {
            calls: calls.into_iter().map(Into::into).collect(),
        }
        .into(),
    }
}

/// A census failure: (label, kind, detail).
type Failure = (String, &'static str, String);
const IMPORT_TRAPS: &str = "import traps";
const UNDER_FREE_FLOOR: &str = "high-water under the 25 % free floor";

/// `label` with each run of digits inside parentheses replaced by `#`, so
/// a pinned label does not depend on a searched n or a derived size.
fn mask_parenthesized_numbers(label: &str) -> String {
    let (mut out, mut depth, mut in_digits) = (String::new(), 0u32, false);
    for c in label.chars() {
        match c {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            _ => {}
        }
        if depth > 0 && c.is_ascii_digit() {
            if !in_digits {
                out.push('#');
            }
            in_digits = true;
        } else {
            in_digits = false;
            out.push(c);
        }
    }
    out
}

/// `size_of::<DigestItem>()` in the Wasm runtime (wasm32). The decode limit
/// counts it (codec's `on_before_alloc_mem` per chunk), and the searched
/// one-header limit confirms it: at the SDK's 16 MiB default, 838,801 items x
/// 20 B = 16,776,020 B; at the runtime's 4 MiB, 209,656 x 20 B = 4,193,120 B,
/// each just under the limit.
const DIGEST_ITEM_WASM_BYTES: u64 = 20;

/// The fewest digest items whose decoded `Vec<DigestItem>` is over
/// `top >> j` bytes, where `top` is the allocator order holding `n` items.
/// Codec's chunked decode ends with `reserve_exact(len)`, so the final buffer
/// is exactly `len x 20` bytes and the allocator rounds it up to a power of
/// two: this count takes the order `top >> (j - 1)`, one above what `n >> j`
/// items take. At n = 838,801 (top 16 MiB): j = 1 gives 419,431 and j = 2, 3
/// give claude_reviewer R9's 209,716 and 104,858.
fn babe_items_over(n: u32, j: u32) -> u32 {
    let top = (u64::from(n) * DIGEST_ITEM_WASM_BYTES).next_power_of_two();
    u32::try_from((top >> j) / DIGEST_ITEM_WASM_BYTES + 1).expect("fits u32")
}

#[test]
fn mask_parenthesized_numbers_masks_only_inside_parentheses() {
    assert_eq!(
        mask_parenthesized_numbers(
            "set_storage in as_multi (max_weight 0) at the limit (n = 699040)"
        ),
        "set_storage in as_multi (max_weight #) at the limit (n = #)"
    );
    assert_eq!(
        mask_parenthesized_numbers("BABE report, split just over half (419431 + 419370)"),
        "BABE report, split just over half (# + #)"
    );
    assert_eq!(
        mask_parenthesized_numbers("BABE reports in every order, limit down to limit/256 + 2 MiB"),
        "BABE reports in every order, limit down to limit/256 + 2 MiB"
    );
}

/// The Wasm allocator's per-allocation header: a block holds `size + 8` bytes
/// rounded up to a power of two.
const ALLOC_HEADER: u64 = 8;

/// `size_of::<CachedCall<RuntimeCall>>()` in the Wasm runtime (wasm32): the slot a call nested in
/// a batch, proxy, multisig or proposal takes in its `Vec` or `Box` since stable2612 (#14309).
/// (A plain `RuntimeCall` was 224 B: 16 MiB / 74,898 empty remarks at the SDK's default limit.)
/// The runtime test `decode_extrinsic_is_benchmarked_below_the_knee` hard-codes the same 240 B
/// (it cannot read this file): if this changes, update it and the bench scripts'
/// `DECODE_EXTRINSIC_HIGH` with it.
const CACHED_CALL_WASM_BYTES: u64 = 240;

/// An empty remark's encoding: pallet index, call index, compact length 0.
const EMPTY_REMARK_ENCODED_BYTES: u64 = 3;

/// What the decode counts for one empty remark nested in a batch: its `CachedCall` slot and the
/// copy of its encoding that its outermost `CachedCall` keeps (stable2612 #14309: the
/// `RecordingInput` counts each byte it copies). Measured: the batch limit at the runtime's
/// 4 MiB is 17,260 empty remarks, 4 MiB / 17,260 = 243.007 B (it was 18,724 at 224 B each).
const NESTED_EMPTY_REMARK_COUNTED: u64 = CACHED_CALL_WASM_BYTES + EMPTY_REMARK_ENCODED_BYTES;

/// The fewest `item`-byte elements whose buffer, with the allocator header,
/// is over `top >> j` bytes, where `top` is the allocator order that `n`
/// elements fill: the vector lands just over a power of two and takes the
/// order above it, about twice what the decode limit counts. Derived from the
/// searched `n`, so the compositions follow the limit when D3 lowers it.
fn items_over_order(n: u32, item: u64, j: u32) -> u32 {
    let top = (u64::from(n) * item).next_power_of_two();
    u32::try_from(((top >> j) - ALLOC_HEADER) / item + 1).expect("fits u32")
}

#[test]
fn items_over_order_reproduces_claudes_r13d_sizes() {
    // claude_reviewer R13d at n = 838,801: logs 419,431 + 209,715.
    assert_eq!(
        items_over_order(838_801, DIGEST_ITEM_WASM_BYTES, 1),
        419_431
    );
    assert_eq!(
        items_over_order(838_801, DIGEST_ITEM_WASM_BYTES, 2),
        209_715
    );
    let n = items_over_order(838_801, DIGEST_ITEM_WASM_BYTES, 2);
    assert!(u64::from(n) * DIGEST_ITEM_WASM_BYTES + ALLOC_HEADER > 4 * 1024 * 1024);
    assert!(u64::from(n - 1) * DIGEST_ITEM_WASM_BYTES + ALLOC_HEADER <= 4 * 1024 * 1024);
}

/// The derived boundaries reproduce claude_reviewer R9's trapping sizes at
/// today's limit, and the split crosses the 8 MiB order n/2 + 16 missed.
#[test]
fn babe_items_over_reproduces_r9_sizes() {
    let n = 838_801; // the one-header limit searched at 01b1cfa
    assert_eq!(babe_items_over(n, 1), 419_431);
    assert_eq!(babe_items_over(n, 2), 209_716);
    assert_eq!(babe_items_over(n, 3), 104_858);
    let eight_mib = 8 * 1024 * 1024;
    assert!(u64::from(babe_items_over(n, 1)) * DIGEST_ITEM_WASM_BYTES > eight_mib);
    assert!(u64::from(n / 2 + 16) * DIGEST_ITEM_WASM_BYTES < eight_mib);
}

/// `call` inside `Multisig::as_multi` with threshold 2, a real co-signatory and
/// `max_weight` 0. `as_multi` declares its own weight plus `max_weight`, not
/// the inner call's, so a large inner call is paid for by its length alone
/// (mythos, D1b). The first approval only records the call; it never runs.
fn as_multi_wrapping(call: RuntimeCall) -> RuntimeCall {
    pallet_multisig::Call::<Runtime>::as_multi {
        threshold: 2,
        other_signatories: vec![quip_protocol_runtime::AccountId::new([1; 32])],
        maybe_timepoint: None,
        call: Box::new(call.into()),
        max_weight: frame_support::weights::Weight::zero(),
    }
    .into()
}

/// A signed `MultiBlockElectionSigned::submit_page` whose compact solution
/// carries `n` single-target votes: 2 B each encoded, `(u32, u16)` each in
/// memory, with no voter bound at decode (`MaxVoters` is checked only later).
/// Outside the signed phase it fails at dispatch.
fn election_page(n: u32) -> RuntimeCall {
    election_page_votes(n, 0)
}

/// As `election_page`, with `n1` single votes and `n2` two-target votes.
fn election_page_votes(n1: u32, n2: u32) -> RuntimeCall {
    use quip_protocol_runtime::configs::election::NposCompactSolution16;
    use sp_runtime::PerU16;
    let solution = NposCompactSolution16 {
        votes1: vec![(0, 0); n1 as usize],
        votes2: vec![(0, [(0, PerU16::zero())], 0); n2 as usize],
        ..Default::default()
    };
    pallet_election_provider_multi_block::signed::Call::<Runtime>::submit_page {
        page: 0,
        maybe_solution: Some(Box::new(solution)),
    }
    .into()
}

/// A Root-only `System::kill_storage` of `n` empty keys (a `Vec<Vec<u8>>`)
/// inside a batch: the origin check runs only at dispatch, after decode.
fn kill_storage_in_batch(n: u32) -> RuntimeCall {
    let kill: RuntimeCall = frame_system::Call::<Runtime>::kill_storage {
        keys: vec![vec![]; n as usize],
    }
    .into();
    pallet_utility::Call::<Runtime>::batch {
        calls: vec![kill.into()],
    }
    .into()
}

impl Chain {
    /// One runtime call through the cached executor, without panicking.
    fn try_call(
        &self,
        state: &mut TestExternalities,
        method: &str,
        data: &[u8],
    ) -> Result<Vec<u8>, String> {
        let wasm = WASM_BINARY.expect("wasm");
        let fetcher = WrappedRuntimeCode(wasm.into());
        let code = RuntimeCode {
            code_fetcher: &fetcher,
            heap_pages: None,
            hash: sp_io::hashing::blake2_256(wasm).to_vec(),
        };
        self.executor
            .call(
                &mut state.ext(),
                &code,
                method,
                data,
                CallContext::Onchain { import: false },
            )
            .0
            .map_err(|e| e.to_string())
    }

    /// Whether the pool's `validate_transaction` gets past decoding `xt`:
    /// valid or invalid, but not a trap.
    fn pool_decodes(&self, xt: &UncheckedExtrinsic) -> bool {
        self.pool_trap(xt).is_none()
    }

    /// The trap, if the pool's `validate_transaction` traps on `xt`.
    fn pool_trap(&self, xt: &UncheckedExtrinsic) -> Option<String> {
        use sp_runtime::transaction_validity::TransactionSource;
        let data = (TransactionSource::External, xt, self.genesis_hash).encode();
        self.try_call(
            &mut self.state(),
            "TaggedTransactionQueue_validate_transaction",
            &data,
        )
        .err()
    }

    /// claude_reviewer F27: a search's failing end must fail at decode, not in
    /// the Wasm allocator; an allocator trap first would stop the search short
    /// of the limit, silently. See [`assert_decode_refusal`].
    fn assert_refused_at_decode(&self, xt: &UncheckedExtrinsic, what: &str) {
        let trap = self
            .pool_trap(xt)
            .unwrap_or_else(|| panic!("{what}: the pool decodes it"));
        assert_decode_refusal(&trap, &format!("{what}: the pool"));
    }

    /// The builder's verdict on `call`, signed, alone in block 1 after the
    /// timestamp: `Ok` with the `ApplyExtrinsicResult`, or `Err` with the
    /// executor's error if the apply traps (including an undecodable
    /// extrinsic). It tells a weight (`ExhaustsResources`), a length or a
    /// trap apart, where `included_alone` only says whether it fit (D1g).
    fn apply_alone(&self, call: RuntimeCall) -> Result<ApplyExtrinsicResult, String> {
        let mut state = self.state();
        self.call(
            &mut state,
            "Core_initialize_block",
            &self.header(1).encode(),
        );
        let (ts, _) = self.apply_in_transaction(&mut state, &Self::timestamp(1), false);
        assert_eq!(ts, Ok(Ok(())), "timestamp");
        let xt = self.sign(call, 0);
        self.try_call(&mut state, "BlockBuilder_apply_extrinsic", &xt.encode())
            .map(|out| ApplyExtrinsicResult::decode(&mut &out[..]).expect("decodes"))
    }

    /// Whether the block builder includes `call`, signed, alone in a block.
    fn included_alone(&self, call: RuntimeCall) -> bool {
        let (block, _) = self.author_fast(vec![call]);
        block.extrinsics.len() == 2
    }

    /// The largest `n <= hi` for which the builder includes `build(n)` alone:
    /// for a shape whose weight or length binds before the decode limit.
    fn largest_included_alone(&self, build: &dyn Fn(u32) -> RuntimeCall, hi: u32) -> u32 {
        assert!(self.included_alone(build(1)), "one element is included");
        let (mut lo, mut hi) = (1u32, hi);
        while hi - lo > 1 {
            let mid = lo + (hi - lo) / 2;
            if self.included_alone(build(mid)) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        lo
    }

    /// The largest `n` the pool decodes, and the largest the builder also
    /// includes alone, with whether the builder (weight or length) bound it
    /// first: `(decodable, included, builder_bound)`.
    fn largest_decodable_and_included(
        &self,
        build: &dyn Fn(u32) -> RuntimeCall,
    ) -> (u32, u32, bool) {
        let decodable = self.largest_pool_decodable(build);
        if self.included_alone(build(decodable)) {
            (decodable, decodable, false)
        } else {
            (
                decodable,
                self.largest_included_alone(build, decodable),
                true,
            )
        }
    }

    /// The largest `n` for which the pool decodes `build(n)`, signed: doubling,
    /// then bisection. The boundary is the runtime's, in Wasm, so it also pins
    /// the in-memory sizes the decode limit counts.
    fn largest_pool_decodable(&self, build: &dyn Fn(u32) -> RuntimeCall) -> u32 {
        let decodes = |n: u32| self.pool_decodes(&self.sign(build(n), 0));
        assert!(decodes(1), "one element decodes");
        let (mut lo, mut hi) = (1u32, 2u32);
        while decodes(hi) {
            lo = hi;
            hi = hi.checked_mul(2).expect("the decode limit bounds n");
        }
        while hi - lo > 1 {
            let mid = lo + (hi - lo) / 2;
            if decodes(mid) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        self.assert_refused_at_decode(&self.sign(build(hi), 0), "the search's first refused n");
        lo
    }
}

/// That `trap` is a decode refusal (claude_reviewer F27, F35; mythos F33). The
/// runtime refuses an extrinsic over the decode limit by panicking on its
/// input (the runtime API cannot decode it), which traps as a Wasm
/// `unreachable`. The allocator fails differently, and first would hide the
/// limit: out of space, or a single request over its 32 MiB maximum.
fn assert_decode_refusal(trap: &str, what: &str) {
    assert!(
        trap.contains("wasm `unreachable` instruction executed"),
        "{what} refuses it, but not at decode (no Wasm `unreachable`): {trap}"
    );
    assert!(
        !trap.contains("Allocator ran out of space")
            && !trap.contains("Requested allocation size is too large"),
        "{what} refuses it in the allocator, not at decode: {trap}"
    );
}

/// The judgement for a block without VM runs (QUI-2790 D4, the owner's rule,
/// mythos F58): a non-VM block must stay within 64 MiB -- its importer
/// high-water, net of the empty block, within `VM_BLOCK_RESIDENCY` -- and a
/// block over it fails (`NON_VM_OVER_RESIDENCY`). Only blocks carrying an
/// Operational Foundation upgrade proposal are judged on the floor (75 % of the runtime heap)
/// instead, and they do not come through here. The floor is also checked, as
/// an outer bound every block meets.
fn judge_non_vm(label: &str, heap: u32, net: u32, residency: u64, failures: &mut Vec<Failure>) {
    judge_floor(label, heap, failures);
    if u64::from(net) > residency {
        failures.push((
            label.to_string(),
            NON_VM_OVER_RESIDENCY,
            format!(
                "net {:.3} MiB > VM_BLOCK_RESIDENCY {:.1} MiB",
                mib(net),
                residency as f64 / MIB as f64
            ),
        ));
    }
}

/// The 25 % free floor: a high-water over 75 % of the runtime heap (`HEAP_MIB`) fails.
/// The owner's rule judges only blocks carrying an Operational Foundation
/// upgrade proposal on this floor alone (the F42 exception); for every other
/// block it is an outer bound beside the 64 MiB rule.
fn judge_floor(label: &str, heap: u32, failures: &mut Vec<Failure>) {
    if mib(heap) > HEAP_MIB * 0.75 {
        failures.push((
            label.to_string(),
            UNDER_FREE_FLOOR,
            format!(
                "high-water {:.3} MiB leaves less than 25 % of {HEAP_MIB} MiB free",
                mib(heap)
            ),
        ));
    }
}

/// An XQVM block's non-VM content over `VM_BLOCK_RESIDENCY`.
const XQVM_OVER_RESIDENCY: &str = "XQVM block's non-VM part over VM_BLOCK_RESIDENCY";

/// A block without VM runs (and without a Foundation upgrade proposal) over
/// `VM_BLOCK_RESIDENCY` (mythos F58).
const NON_VM_OVER_RESIDENCY: &str = "non-VM block over VM_BLOCK_RESIDENCY";

/// The blocks carrying an Operational Foundation upgrade proposal that census
/// m expects between the 64 MiB line and the floor (75 % of the runtime heap) -- the owner's F42
/// exception, the only blocks allowed there -- as an exact set, labels with
/// the numbers inside parentheses masked. None today: the worst, census k's VM
/// runs beside the largest proposal, is 61.74 MiB net.
const EXPECTED_UPGRADE_OVER_LINE: &[&str] = &[];

impl Chain {
    /// Whether the builder includes every one of `calls`, signed in order,
    /// alone in block 1 (no fillers).
    fn includes_all(&self, calls: &[RuntimeCall]) -> bool {
        let (block, _) = self.author_fast(calls.to_vec());
        block.extrinsics.len() == calls.len() + 1
    }

    /// The largest `t` in `1..=hi` for which the builder includes every call of
    /// `head(t)` alone in a block. `head`'s parts must not shrink as `t` grows.
    fn largest_fitting(&self, head: &dyn Fn(u32) -> Vec<RuntimeCall>, hi: u32) -> u32 {
        if self.includes_all(&head(hi)) {
            return hi;
        }
        assert!(self.includes_all(&head(1)), "the smallest head fits");
        let (mut lo, mut hi) = (1u32, hi);
        while hi - lo > 1 {
            let mid = lo + (hi - lo) / 2;
            if self.includes_all(&head(mid)) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        lo
    }

    /// The length the executive charges `xt`, in Wasm: what block 1's
    /// `BlockSize` grows by when the builder applies it after the timestamp
    /// (`DecodedLength`: max(encoded, counted decode)).
    fn charged_len(&self, xt: &UncheckedExtrinsic) -> u32 {
        let mut state = self.state();
        self.call(
            &mut state,
            "Core_initialize_block",
            &self.header(1).encode(),
        );
        let (ts, _) = self.apply_in_transaction(&mut state, &Self::timestamp(1), false);
        assert_eq!(ts, Ok(Ok(())), "timestamp");
        let before = state.execute_with(frame_system::Pallet::<Runtime>::block_size);
        let (r, _) = self.apply_in_transaction(&mut state, xt, false);
        assert!(r.is_ok(), "charged_len: the builder includes it: {r:?}");
        state.execute_with(frame_system::Pallet::<Runtime>::block_size) - before
    }
}

/// A census chain whose Foundation seats six members, the attacker among them,
/// so a `Foundation::propose` the attacker signs dispatches and is stored as
/// it would be on the network (claude_reviewer P3).
fn chain_with_foundation() -> Chain {
    use quip_protocol_runtime::{AccountId, RuntimeOrigin};
    let mut chain = Chain::new();
    let proposer = account_id_from_public(&chain.attacker.public());
    let mut members: Vec<AccountId> = (1u8..=5)
        .map(|i| AccountId::new([i; 32]))
        .chain([proposer])
        .collect();
    members.sort();
    let mut genesis = chain.state();
    genesis.execute_with(|| {
        quip_protocol_runtime::FoundationMembership::reset_members(RuntimeOrigin::root(), members)
            .expect("seats");
    });
    chain.genesis = snapshot(&mut genesis);
    chain
}

/// What block 1 holds before its extrinsics: the header (frame_system counts
/// its encoded size into the block length) and the timestamp.
fn block_one_used(chain: &Chain) -> usize {
    let mut state = chain.state();
    chain.call(
        &mut state,
        "Core_initialize_block",
        &chain.header(1).encode(),
    );
    let (ts, _) = chain.apply_in_transaction(&mut state, &Chain::timestamp(1), false);
    assert_eq!(ts, Ok(Ok(())), "timestamp");
    state.execute_with(|| frame_system::Pallet::<Runtime>::block_size()) as usize
}

/// A member's `Foundation::propose(4, dispatch_as_root(set_code(code)))` with
/// `p` bytes of code: the Operational call that carries an upgrade.
fn upgrade_proposal(p: usize) -> RuntimeCall {
    let proposal: RuntimeCall = pallet_validator_admission::Call::<Runtime>::dispatch_as_root {
        call: Box::new(set_code_call(p)),
    }
    .into();
    pallet_collective::Call::<Runtime, pallet_collective::Instance1>::propose {
        threshold: 4,
        length_bound: proposal.encoded_size() as u32,
        proposal: Box::new(proposal.into()),
    }
    .into()
}

/// QUI-2790 D1/D4: the decode-expansion family, measured against the budget.
/// Since E3 the executive charges each extrinsic max(encoded length, bytes its
/// decode counts) and the block length bounds the sum, so each shape is
/// searched to the largest `n` the builder includes alone (no longer the decode
/// limit), then measured there and at n/2 and n/4, alone with fillers. Blocks
/// of several parts -- multi-order blocks with and without the remark family's
/// worst (a 2 MiB remark), mythos F55's fitted block (one extrinsic per
/// allocator order, charged lengths filling Normal), the capped Ethereum calls
/// to the runtime pallets, census k's VM runs, the Foundation's upgrade
/// proposal -- are fitted: the largest scale at which the builder includes every
/// part. Refusals are asserted where the charged length or a cap is the point
/// (F48's at-limit orders, claude_reviewer's F52 shape).
///
/// The criterion is the owner's (D3/D4): zero import traps; non-VM blocks
/// within 64 MiB (`VM_BLOCK_RESIDENCY`); XQVM blocks keep their non-VM part
/// within 64 MiB; only blocks carrying an Operational Foundation upgrade
/// proposal are judged on the floor (at most 75 % of the runtime heap, 192 MiB of
/// 256 MiB; the F42 exception). Any block breaking it lands in `failures`.
/// The upgrade-proposal blocks between 64 MiB and the floor are pinned as an exact set
/// (none today). The worst non-VM block at D4 is census d's, 50.972 MiB: a
/// 2,099,621 B remark (or a signed `set_code` of that body) with weightless
/// Operational fillers to the Operational length (claude_reviewer C-D4a;
/// 49.970 MiB with Normal fillers), which census d holds within
/// `VM_BLOCK_RESIDENCY` less 1 MiB. This test's worst non-VM family block
/// (sections 1-2) is 45.900 MiB, `as_multi` kill_storage with 1-byte keys in
/// three orders; its worst non-VM part of an XQVM block is the same C-D4a
/// shape, 50.972 MiB, beside VM runs at 65.935 MiB (all net of the empty
/// block, at 796cd56). Heap measurement only, no timing.
#[test]
#[ignore = "QUI-2790 decode-expansion census: slow, run manually"]
fn m_decode_expansion_family() {
    let chain = Chain::new();
    let residency = quip_protocol_runtime::configs::VM_BLOCK_RESIDENCY;
    let ms = max_steps();
    let (empty, _) = chain.author(vec![]);
    let (empty_ok, empty_import) = chain.import(&empty);
    // Every net figure is relative to this block, so it must import
    // (claude_reviewer F17).
    assert!(
        empty_ok.is_ok(),
        "(m) the empty block imports: {empty_ok:?}"
    );
    let remark = |p: usize| -> RuntimeCall {
        frame_system::Call::<Runtime>::remark {
            remark: vec![0u8; p],
        }
        .into()
    };
    let body0 = opaque_body_len(&chain.sign(remark(0), 0));
    let big = remark(2 * MIB as usize + 1024);
    let fillers: Vec<RuntimeCall> = (0..1200)
        .map(|_| remark(2049usize.saturating_sub(body0)))
        .collect();
    let attacker = account_id_from_public(&chain.attacker.public());
    let proxy_real = Address::Id(attacker);
    let shapes: Vec<(&str, Box<dyn Fn(u32) -> RuntimeCall>)> = vec![
        (
            "BABE report, one header",
            Box::new(|n| babe_digest_report(n, 0)),
        ),
        (
            "BABE report, both headers",
            Box::new(|n| babe_digest_report(n, n)),
        ),
        // Small allocations (claude_reviewer F16): the decode limit counts a
        // Vec<u8>'s length, not the allocator's 8 B header and power-of-two
        // rounding, so a 1-byte vector holds 16 B of heap for 1 B counted.
        (
            "BABE report, one header of 1-byte Other digests",
            Box::new(|n| {
                babe_report(
                    vec![DigestItem::Other(vec![0u8]); n as usize],
                    vec![],
                    vec![vec![0u8; 3]],
                )
            }),
        ),
        // No key_owner_proof shape (claude_reviewer F25): GregoAI 006 bounds
        // the proof by type at MAX_PROOF_NODES nodes, so 1-byte trie nodes
        // stop at 383 (a few KB of heap), far below the decode limit; the
        // bounded proof's own worst, full-size nodes, is census d's
        // "equivocation reports" and equivocation_proof_poc's.
        (
            "utility::batch",
            Box::new(|n| remark_batch(BatchKind::Batch, n)),
        ),
        (
            "utility::batch_all",
            Box::new(|n| remark_batch(BatchKind::BatchAll, n)),
        ),
        (
            "utility::force_batch",
            Box::new(|n| remark_batch(BatchKind::ForceBatch, n)),
        ),
        (
            "batch in proxy",
            Box::new(move |n| {
                pallet_proxy::Call::<Runtime>::proxy {
                    real: proxy_real.clone(),
                    force_proxy_type: None,
                    call: Box::new(remark_batch(BatchKind::Batch, n).into()),
                }
                .into()
            }),
        ),
        (
            "batch in multisig",
            Box::new(|n| {
                pallet_multisig::Call::<Runtime>::as_multi_threshold_1 {
                    other_signatories: vec![quip_protocol_runtime::AccountId::new([1; 32])],
                    call: Box::new(remark_batch(BatchKind::Batch, n).into()),
                }
                .into()
            }),
        ),
        (
            // n inner batches of 37 empty remarks each (claude_reviewer R13c):
            // each inner Vec<RuntimeCall> is a separate, rounded allocation.
            "batch of inner batches (37 remarks each)",
            Box::new(|n| {
                pallet_utility::Call::<Runtime>::batch {
                    calls: vec![remark_batch(BatchKind::Batch, 37).into(); n as usize],
                }
                .into()
            }),
        ),
        (
            "kill_storage keys in a batch",
            Box::new(kill_storage_in_batch),
        ),
        ("signed election page", Box::new(election_page)),
        (
            "kill_storage in as_multi (max_weight 0)",
            Box::new(|n| {
                as_multi_wrapping(
                    frame_system::Call::<Runtime>::kill_storage {
                        keys: vec![vec![]; n as usize],
                    }
                    .into(),
                )
            }),
        ),
        (
            // The class's small-allocation variant: 1-byte keys, 13 B counted
            // (12 B Vec + 1 B) against about 28 B of heap each.
            "kill_storage in as_multi (max_weight 0), 1-byte keys",
            Box::new(|n| {
                as_multi_wrapping(
                    frame_system::Call::<Runtime>::kill_storage {
                        keys: vec![vec![0u8]; n as usize],
                    }
                    .into(),
                )
            }),
        ),
        (
            // The second weight-free wrapper (mythos, D1n): with_weight
            // declares the caller's `weight` and the inner call's class, and
            // ensure_root runs only at dispatch, after decode. kill_storage is
            // Operational, so this is admitted under the 3.75 MiB length.
            "kill_storage in with_weight (weight 0), 1-byte keys",
            Box::new(|n| {
                pallet_utility::Call::<Runtime>::with_weight {
                    call: Box::new(
                        frame_system::Call::<Runtime>::kill_storage {
                            keys: vec![vec![0u8]; n as usize],
                        }
                        .into(),
                    ),
                    weight: frame_support::weights::Weight::zero(),
                }
                .into()
            }),
        ),
        (
            "set_storage in as_multi (max_weight 0)",
            Box::new(|n| {
                as_multi_wrapping(
                    frame_system::Call::<Runtime>::set_storage {
                        items: vec![(vec![], vec![]); n as usize],
                    }
                    .into(),
                )
            }),
        ),
    ];

    // `limits[0]` below is this shape's limit.
    assert_eq!(shapes[0].0, "BABE report, one header");
    // Shapes are found by name, so inserting one cannot shift a reference.
    let idx = |name: &str| {
        shapes
            .iter()
            .position(|(n, _)| *n == name)
            .unwrap_or_else(|| panic!("no shape named {name}"))
    };

    // (label, kind, detail): D1d pins the (kind, label) pairs.
    let mut failures: Vec<Failure> = Vec::new();
    let mut upgrade_over_line: Vec<String> = Vec::new();
    // Authors `head` then `rest` (fillers), checks every head call is included
    // in order, imports, and returns (high-water, net, apply results in
    // inclusion order).
    let measure_with = |label: &str,
                        head: Vec<RuntimeCall>,
                        rest: &[RuntimeCall],
                        rest_name: &str,
                        failures: &mut Vec<Failure>| {
        let calls: Vec<RuntimeCall> = head.iter().cloned().chain(rest.iter().cloned()).collect();
        let (block, applied) = chain.author_fast(calls);
        let included: Vec<RuntimeCall> = block.extrinsics[1..]
            .iter()
            .map(|xt| xt.0.function.clone())
            .collect();
        assert!(
            included.len() >= head.len() && included[..head.len()] == head[..],
            "(m) {label}: every measured call is included, in order"
        );
        let (ok, heap) = chain.import(&block);
        let net = heap.saturating_sub(empty_import);
        println!(
            "(m) {label} + {rest_name}: included {}, encoded {:.3} MiB | importer high-water \
             {:.3} MiB (net {:.3}) | {}",
            applied.len(),
            block.encode().len() as f64 / MIB as f64,
            mib(heap),
            mib(net),
            if ok.is_ok() { "IMPORTED" } else { "TRAP" }
        );
        // Only the allocator running out counts as the budget's trap. Any
        // other import error (a state root, a bad extrinsic) means the
        // harness is broken, and fails here rather than as "over budget"
        // (claude_reviewer F17, mutant Q2b).
        if let Err(e) = &ok {
            assert!(
                e.contains("Allocator ran out of space"),
                "(m) {label}: import failed, but not by running out of heap: {e}"
            );
            failures.push((
                label.to_string(),
                IMPORT_TRAPS,
                e.lines().next().unwrap_or("").to_string(),
            ));
        }
        (heap, net, applied)
    };
    let measure = |label: &str, head: Vec<RuntimeCall>, failures: &mut Vec<Failure>| {
        measure_with(label, head, &fillers, "fillers", failures)
    };

    // 1. Each shape at the decode limit and the two orders below it.
    let mut limits = Vec::new();
    let mut limit_nets = Vec::new();
    for (name, build) in &shapes {
        // The largest the builder also includes: the decode limit binds, or
        // the shape's weight or length binds first.
        let (decodable, n, builder_bound) = chain.largest_decodable_and_included(build.as_ref());
        let binds = if builder_bound {
            "the builder (weight or length)"
        } else {
            "the decode limit"
        };
        let xt = chain.sign(build(n), 0);
        println!(
            "(m) {name}: largest pool-decodable n = {decodable}; largest included n = {n} \
             (bound by {binds}), extrinsic {} B",
            xt.encode().len()
        );
        // What stops n + 1 (D1g): a decode-limit shape traps on decode, a
        // builder-bound one is refused for weight or length.
        let next = match chain.apply_alone(build(n + 1)) {
            Ok(r) => format!("{r:?}"),
            Err(e) => format!("trap: {}", e.lines().next().unwrap_or("")),
        };
        println!("(m) {name}: builder on n + 1 = {}: {next}", n + 1);
        limits.push(n);
        // A builder-bound shape's larger n costs block weight or length, so
        // fewer fillers fit beside it and its net can fall as n grows.
        let note = if builder_bound {
            "; fewer fillers fit"
        } else {
            ""
        };
        for (order, k) in [("limit", 1u32), ("limit/2", 2), ("limit/4", 4)] {
            let label = format!("{name} at the {order} (n = {}){note}", n / k);
            let (heap, net, _) = measure(&label, vec![build(n / k)], &mut failures);
            if k == 1 {
                limit_nets.push(net);
            }
            judge_non_vm(&label, heap, net, residency, &mut failures);
        }
    }

    // NESTED_EMPTY_REMARK_COUNTED sizes the batch compositions, and the call
    // grows when a pallet adds a bigger call (mythos, D1o). Both searched
    // limits measure the same decode limit, so the BABE one (20 B per digest,
    // guarded by the split assertion below) implies what one nested empty
    // remark counts: 209,656 x 20 / 17,260 = 242.94 at stable2612 (a 240-B
    // `CachedCall` slot and its 3-B kept copy; 838,801 x 20 / 74,898 = 223.98,
    // a plain 224-B `RuntimeCall`, at 01b1cfa). The BABE report's other
    // allocations (about 1.2 KB counted) keep it a little under, so compare
    // rounded rather than to one item.
    {
        let babe_bytes = u64::from(limits[idx("BABE report, one header")]) * DIGEST_ITEM_WASM_BYTES;
        let implied = babe_bytes as f64 / f64::from(limits[idx("utility::batch")]);
        assert!(
            (implied - NESTED_EMPTY_REMARK_COUNTED as f64).abs() < 0.5,
            "(m) the searched limits imply {implied:.2} B per nested empty remark in Wasm, \
             not NESTED_EMPTY_REMARK_COUNTED = {NESTED_EMPTY_REMARK_COUNTED}: update the constants"
        );
    }

    // 1b. The worst single BABE report (claude_reviewer R9: 85.5 MiB): the
    //     digest split just over half in one header and the rest in the
    //     other, so the first header's buffer takes the next allocator order
    //     (mythos, D1c). The boundary is in bytes, not items: n/2 + 16
    //     (419,416 x 20 B = 8,388,320 B) stayed under 8 MiB and measured the
    //     same as both headers at the limit, so the first header now takes
    //     babe_items_over(n, 1) and is asserted to cost more.
    {
        let n = limits[0];
        let first = babe_items_over(n, 1);
        let label = format!(
            "BABE report, split just over half ({first} + {})",
            n - first
        );
        let (heap, net, _) = measure(
            &label,
            vec![babe_digest_report(first, n - first)],
            &mut failures,
        );
        let both = limit_nets[idx("BABE report, both headers")];
        assert!(
            net > both + 1024 * 1024,
            "(m) {label}: net {:.3} MiB is not above both headers at the limit ({:.3} MiB), \
             so the first header did not take the next order: check DIGEST_ITEM_WASM_BYTES",
            mib(net),
            mib(both)
        );
        judge_non_vm(&label, heap, net, residency, &mut failures);
    }

    // 1c. Rounding compositions, one per class (claude_reviewer F16): vectors
    //     sized just over half and a quarter of the order the class's limit
    //     fills (items_over_order, from the searched n), so each takes the
    //     order above it, and the rest of the decode limit filled where the
    //     class has room. At the limit only; D4 meets them at the new limit.
    //     The storage-key class's composition (D1p) is measured below rather
    //     than argued: live-byte arithmetic does not predict the high-water
    //     (claude_reviewer: Other digests hold about 28 MiB live, measure
    //     113.2). 9b2d363 argued this class needed none; measured, D1p's is a
    //     costliest measured single extrinsic that imports (123.7 MiB
    //     high-water), and the slot-vector composition after it is higher
    //     still (claude_reviewer F23: 125.76).
    // compositions[0] is the BABE one with trie nodes, [1] its Other-digest
    // variant. M4 and M7 use [1]: GregoAI 006's proof bound caps trie nodes,
    // so blocks that should outlive it are built from classes it does not
    // touch (claude_reviewer F21). [0]'s trie nodes are the bound's 383, not
    // searched: past it the proof cannot be built (F25), and the bound binds
    // long before the decode limit, which the assertions below pin.
    let mut compositions: Vec<(String, RuntimeCall)> = Vec::new();
    let other_rounding_k: u32;
    {
        let n = limits[idx("BABE report, one header")];
        let l1 = items_over_order(n, DIGEST_ITEM_WASM_BYTES, 1) as usize;
        let l2 = items_over_order(n, DIGEST_ITEM_WASM_BYTES, 2) as usize;
        let rte = DigestItem::RuntimeEnvironmentUpdated;
        let k = MAX_PROOF_NODES;
        let call = babe_report(
            vec![rte.clone(); l1],
            vec![rte.clone(); l2],
            vec![vec![0u8]; k as usize],
        );
        assert!(
            chain.pool_decodes(&chain.sign(call.clone(), 0)),
            "(m) BABE rounding with the bound's {k} trie nodes decodes"
        );
        assert!(
            chain.included_alone(call.clone()),
            "(m) BABE rounding with the bound's {k} trie nodes is included alone"
        );
        compositions.push((
            format!(
                "BABE rounding: logs just over 1/2 and 1/4 + 1-byte trie nodes ({l1} + {l2} + {k})"
            ),
            call,
        ));
        // The same rounding with the small allocations as 1-byte Other
        // digests in the second header instead of trie nodes (mythos, D1m):
        // GregoAI 006's proof bound caps trie nodes at 383, not digests.
        let build = |k: u32| {
            babe_report(
                vec![rte.clone(); l1],
                vec![DigestItem::Other(vec![0u8]); k as usize],
                vec![vec![0u8; 3]],
            )
        };
        let (_, k, _) = chain.largest_decodable_and_included(&build);
        other_rounding_k = k;
        compositions.push((
            format!(
                "BABE rounding, Other digests: logs just over 1/2 + 1-byte Other digests ({l1} + {k})"
            ),
            build(k),
        ));
    }
    {
        // D4: under the charged length three batches just over 1/2, 1/4 and
        // 1/8 of the order the batch limit fills no longer fit beside one
        // inner batch, so the top order drops until they do.
        let mut n = limits[idx("utility::batch")];
        let rounding = |n: u32| -> Vec<u32> {
            (1..=3)
                .map(|j| items_over_order(n, CACHED_CALL_WASM_BYTES, j))
                .collect()
        };
        let fits = |m: &[u32]| {
            let mut calls: Vec<RuntimeCall> = m
                .iter()
                .map(|&mj| remark_batch(BatchKind::Batch, mj))
                .collect();
            calls.push(remark_batch(BatchKind::Batch, 37));
            chain.included_alone(
                pallet_utility::Call::<Runtime>::batch {
                    calls: calls.into_iter().map(Into::into).collect(),
                }
                .into(),
            )
        };
        while !fits(&rounding(n)) {
            n = u32::try_from(
                (u64::from(n) * CACHED_CALL_WASM_BYTES).next_power_of_two()
                    / 2
                    / CACHED_CALL_WASM_BYTES,
            )
            .expect("fits");
        }
        let m = rounding(n);
        let build = |k: u32| -> RuntimeCall {
            let mut calls: Vec<RuntimeCall> = m
                .iter()
                .map(|&mj| remark_batch(BatchKind::Batch, mj))
                .collect();
            calls.extend(vec![remark_batch(BatchKind::Batch, 37); k as usize]);
            pallet_utility::Call::<Runtime>::batch {
                calls: calls.into_iter().map(Into::into).collect(),
            }
            .into()
        };
        let (_, k, _) = chain.largest_decodable_and_included(&build);
        compositions.push((
            format!(
                "batch rounding: inner batches just over 1/2, 1/4, 1/8 + inner batches of 37 \
                 ({} + {} + {} + {k})",
                m[0], m[1], m[2]
            ),
            build(k),
        ));
    }
    {
        // votes1 (u32, u16) and votes2 (u32, [(u16, PerU16); 1], u16) hold no
        // pointers, so their native size is the Wasm one.
        let v1 = core::mem::size_of::<(u32, u16)>() as u64;
        let v2 = core::mem::size_of::<(u32, [(u16, u16); 1], u16)>() as u64;
        // D4: the top order drops until the page fits the charged length.
        let page = |n: u32| -> (u32, u32) {
            let n1 = items_over_order(n, v1, 1);
            // votes2 just over a quarter of the same order.
            let top = (u64::from(n) * v1).next_power_of_two();
            let n2 = u32::try_from(((top >> 2) - ALLOC_HEADER) / v2 + 1).expect("fits u32");
            (n1, n2)
        };
        let mut n = limits[idx("signed election page")];
        while !chain.included_alone(election_page_votes(page(n).0, page(n).1)) {
            n = u32::try_from((u64::from(n) * v1).next_power_of_two() / 2 / v1).expect("fits");
        }
        let (n1, n2) = page(n);
        let call = election_page_votes(n1, n2);
        assert!(
            chain.included_alone(call.clone()),
            "(m) the election rounding page fits the block alone"
        );
        compositions.push((
            format!("election rounding: votes1 just over 1/2 + votes2 just over 1/4 ({n1} + {n2})"),
            call,
        ));
    }
    {
        // Storage keys in a weight-free wrapper (mythos, D1p). A key's bytes
        // are counted and encoded one for one, so the order that matters is
        // the length's, not the decode limit's: P is the largest power of two
        // at or under the 1-byte-keys shape's encoded size at its limit
        // (2 MiB today). Three keys just over P/2, P/4 and P/8 (each takes
        // the order above it), then 1-byte keys searched to the binding limit.
        let name = "kill_storage in as_multi (max_weight 0), 1-byte keys";
        let len = chain
            .sign((shapes[idx(name)].1)(limits[idx(name)]), 0)
            .encode()
            .len() as u64;
        let p = if len.is_power_of_two() {
            len
        } else {
            len.next_power_of_two() / 2
        };
        let key_lens: Vec<usize> = (1..=3)
            .map(|j| ((p >> j) - ALLOC_HEADER + 1) as usize)
            .collect();
        let build = |k: u32| {
            let mut keys: Vec<Vec<u8>> = key_lens.iter().map(|&b| vec![0u8; b]).collect();
            keys.extend(vec![vec![0u8]; k as usize]);
            as_multi_wrapping(frame_system::Call::<Runtime>::kill_storage { keys }.into())
        };
        let (_, k, _) = chain.largest_decodable_and_included(&build);
        compositions.push((
            format!(
                "storage-key rounding in as_multi: keys just over P/2, P/4, P/8 + 1-byte keys \
                 ({} + {} + {} + {k})",
                key_lens[0], key_lens[1], key_lens[2]
            ),
            build(k),
        ));
    }
    {
        // The storage-key class's slot-vector rounding (claude_reviewer F23,
        // its W3): a kill_storage of 1-byte keys whose 12 B slot buffer lands
        // just over half the order the 1-byte-keys shape fills (699,051 keys
        // at 16 MiB), then a second kill_storage with the rest, in a batch in
        // as_multi. Above D1p at today's limit, and the class's worst at
        // about 4 MiB counted (54.3 against D1p's 45.1), so D3's re-pin
        // carries it.
        let name = "kill_storage in as_multi (max_weight 0), 1-byte keys";
        let n1 = items_over_order(limits[idx(name)], 12, 1);
        let kill = |n: u32| -> RuntimeCall {
            frame_system::Call::<Runtime>::kill_storage {
                keys: vec![vec![0u8]; n as usize],
            }
            .into()
        };
        let build = |k: u32| {
            as_multi_wrapping(
                pallet_utility::Call::<Runtime>::batch {
                    calls: vec![kill(n1).into(), kill(k).into()],
                }
                .into(),
            )
        };
        let (_, k, _) = chain.largest_decodable_and_included(&build);
        compositions.push((
            format!(
                "storage-key slot rounding in as_multi: a slot vector just over 1/2 + the rest \
                 ({n1} + {k})"
            ),
            build(k),
        ));
    }
    for (label, call) in &compositions {
        let label = format!("{label} at the limit");
        let (heap, net, _) = measure(&label, vec![call.clone()], &mut failures);
        judge_non_vm(&label, heap, net, residency, &mut failures);
    }

    // D4 (QUI-2790): since E3 the executive charges each extrinsic
    // max(encoded, counted decode) and the block length bounds the sum, so a
    // block's parts are no longer sized by the decode limit. Each block below
    // is a function of a scale `s` (per mille of each part's limit) and is
    // fitted: the largest `s` for which the builder includes every part, alone
    // in a block. That is "the most heap subject to the charged length".
    let sc = |x: u32, s: u32| -> u32 {
        u32::try_from(u64::from(x) * u64::from(s) / 1000).expect("fits")
    };
    let fitted = |label: &str, head: &dyn Fn(u32) -> Vec<RuntimeCall>| -> (u32, Vec<RuntimeCall>) {
        let s = chain.largest_fitting(head, 1000);
        println!("(m) {label}: fitted at {s} per mille of the parts' limits");
        (s, head(s))
    };
    let n = limits[0];
    let babe = &shapes[idx("BABE report, one header")].1;
    let other = &shapes[idx("BABE report, one header of 1-byte Other digests")].1;
    let other_limit = limits[idx("BABE report, one header of 1-byte Other digests")];
    let batch_shape = &shapes[idx("utility::batch")].1;
    let batch_limit = limits[idx("utility::batch")];
    let ks_shape = &shapes[idx("kill_storage keys in a batch")].1;
    let ks_limit = limits[idx("kill_storage keys in a batch")];
    let keys_name = "kill_storage in as_multi (max_weight 0), 1-byte keys";
    let keys = &shapes[idx(keys_name)].1;
    let keys_limit = limits[idx(keys_name)];
    let with_big = |mut calls: Vec<RuntimeCall>| -> Vec<RuntimeCall> {
        calls.push(big.clone());
        calls
    };
    let babe_orders = |s: u32| -> Vec<RuntimeCall> {
        let t = sc(n, s);
        vec![babe(t), babe(t / 2), babe(t / 4)]
    };
    // claude_reviewer R9's block (one report, then two split reports whose
    // headers are just over a quarter and an eighth of the first's order).
    let r9 = |s: u32| -> Vec<RuntimeCall> {
        let t = sc(n, s);
        vec![
            babe_digest_report(t, 0),
            babe_digest_report(babe_items_over(t, 2), babe_items_over(t, 2)),
            babe_digest_report(babe_items_over(t, 3), babe_items_over(t, 3)),
        ]
    };
    let mixed = |s: u32| -> Vec<RuntimeCall> {
        vec![
            babe(sc(n, s)),
            batch_shape(sc(batch_limit, s) / 2),
            ks_shape(sc(ks_limit, s) / 4),
        ]
    };
    let m1 = |s: u32| -> Vec<RuntimeCall> {
        vec![
            other(sc(other_limit, s)),
            babe(sc(n, s) / 2),
            babe(sc(n, s) / 4),
        ]
    };
    // compositions[1]'s structure (logs just over half the first header's
    // order + 1-byte Other digests), scaled.
    let m4 = |s: u32| -> Vec<RuntimeCall> {
        let t = sc(n, s);
        let rte = DigestItem::RuntimeEnvironmentUpdated;
        vec![
            babe_report(
                vec![rte; items_over_order(t.max(1), DIGEST_ITEM_WASM_BYTES, 1) as usize],
                vec![DigestItem::Other(vec![0u8]); sc(other_rounding_k, s) as usize],
                vec![vec![0u8; 3]],
            ),
            babe(t / 2),
            babe(t / 4),
        ]
    };
    let keys_orders = |s: u32| -> Vec<RuntimeCall> {
        let t = sc(keys_limit, s);
        vec![keys(t), keys(t / 2), keys(t / 4)]
    };
    // The storage-key slot rounding (claude_reviewer F23) at `t` keys: a slot
    // vector just over half the order `t` keys' 12 B slots fill, then the rest.
    let slot = |t: u32| -> RuntimeCall {
        let n1 = items_over_order(t.max(2), 12, 1).min(t);
        let kill = |k: u32| -> RuntimeCall {
            frame_system::Call::<Runtime>::kill_storage {
                keys: vec![vec![0u8]; k as usize],
            }
            .into()
        };
        as_multi_wrapping(
            pallet_utility::Call::<Runtime>::batch {
                calls: vec![kill(n1).into(), kill(t - n1).into()],
            }
            .into(),
        )
    };
    let slot_keys = |s: u32| -> Vec<RuntimeCall> {
        let t = sc(keys_limit, s);
        vec![slot(t), keys(t / 2), keys(t / 4)]
    };

    // 2. Multi-order blocks, fitted, with and without the remark family's
    //    worst (a 2 MiB remark): BABE reports in three orders (claude_reviewer
    //    R9's trapping block), three shapes in three orders, claude_reviewer
    //    F16's M1 and M4, the costliest class in three orders (mythos D1m,
    //    claude_reviewer F22) and mythos F47's slot-vector block, and every
    //    BABE order down to /256 (mythos D1f).
    let walk = |s: u32| -> Vec<RuntimeCall> { (0..=8).map(|i| babe(sc(n, s) >> i)).collect() };
    let mut fitted_scale: std::collections::BTreeMap<&str, u32> = Default::default();
    let babe_orders_big = |s: u32| with_big(babe_orders(s));
    let r9_big = |s: u32| with_big(r9(s));
    let mixed_big = |s: u32| with_big(mixed(s));
    let keys_orders_big = |s: u32| with_big(keys_orders(s));
    let slot_keys_big = |s: u32| with_big(slot_keys(s));
    let blocks: Vec<(&str, &dyn Fn(u32) -> Vec<RuntimeCall>)> = vec![
        (
            "BABE reports in three orders + 2 MiB remark",
            &babe_orders_big,
        ),
        ("BABE reports in three orders", &babe_orders),
        (
            "claude_reviewer R9's block: BABE reports, split, in three orders + 2 MiB remark",
            &r9_big,
        ),
        (
            "claude_reviewer R9's block: BABE reports, split, in three orders",
            &r9,
        ),
        (
            "BABE, batch and kill_storage in three orders + 2 MiB remark",
            &mixed_big,
        ),
        (
            "M1: 1-byte Other-digest report + BABE one header at /2 and /4",
            &m1,
        ),
        (
            "M4: BABE rounding with Other digests + BABE one header at /2 and /4",
            &m4,
        ),
        (
            "as_multi kill_storage with 1-byte keys in three orders",
            &keys_orders,
        ),
        (
            "as_multi kill_storage with 1-byte keys in three orders + 2 MiB remark",
            &keys_orders_big,
        ),
        (
            "slot-vector composition + as_multi kill_storage with 1-byte keys at /2 and /4",
            &slot_keys,
        ),
        (
            "slot-vector composition + as_multi kill_storage with 1-byte keys at /2 and /4 \
             + 2 MiB remark",
            &slot_keys_big,
        ),
        ("BABE reports in every order, down to /256", &walk),
    ];
    for (label, head) in blocks {
        let (s, calls) = fitted(label, head);
        fitted_scale.insert(label, s);
        let (heap, net, _) = measure(label, calls, &mut failures);
        judge_non_vm(label, heap, net, residency, &mut failures);
    }

    // 2c. Copies of one shape do not add up (claude_reviewer F30, R16b): the
    //     importer decodes one extrinsic at a time (`LazyBlock`), drops it
    //     after its apply, and the allocator reuses freed blocks of the same
    //     order, so a block of as many copies as the length allows holds about
    //     what one copy does. A block's heap is its worst extrinsic plus the
    //     distinct orders beside it, which is what these compositions measure;
    //     an SDK change to eager decoding would break that silently, so this
    //     control keeps it visible. Not a budget check: within 2 MiB of one
    //     copy is "about the same". Since E3 one at-limit copy fills the block,
    //     so the copies are an eighth of the limit (mythos F57), and the count
    //     is what the Normal length allows by the charged length. No fillers:
    //     1,200 fillers hold about 21 MiB of their own, more than seven
    //     accumulating copies would add, so a baseline of one copy plus
    //     fillers could not see the copies add up. The baseline is one copy
    //     plus remarks of the copy's encoded length, one per further copy: the
    //     importer also holds heap in proportion to the block's encoded length
    //     (the block, its extrinsics and `ExtrinsicData` until finalize), which
    //     the block length bounds and the remark family measures, and the
    //     matched block has the same. The control also checks that it can
    //     fail: `copies` accumulating copies would exceed one copy by more than
    //     the tolerance.
    {
        let batch_in_as_multi = |n: u32| as_multi_wrapping(remark_batch(BatchKind::Batch, n));
        let batch_in_as_multi_limit = chain.largest_included_alone(
            &batch_in_as_multi,
            chain.largest_pool_decodable(&batch_in_as_multi),
        );
        let normal = quip_protocol_runtime::configs::NORMAL_BLOCK_LENGTH;
        for (name, copy) in [
            (
                "as_multi(max_weight 0) of a batch of empty remarks, an eighth of the limit",
                batch_in_as_multi(batch_in_as_multi_limit / 8),
            ),
            (
                "as_multi kill_storage with 1-byte keys, an eighth of the limit",
                keys(keys_limit / 8),
            ),
        ] {
            let (block, _) = chain.author_fast(vec![copy.clone(); 64]);
            let copies = block.extrinsics.len() - 1;
            let charged = chain.charged_len(&chain.sign(copy.clone(), 0));
            let room = normal - u32::try_from(block_one_used(&chain)).expect("fits");
            let by_length = (room / charged) as usize;
            assert!(
                copies >= 4 && copies == by_length,
                "(m) copies control, {name}: {copies} copies included, {by_length} by the \
                 charged length ({charged} B each)"
            );
            let net_of = |block: &Block| -> u32 {
                let (ok, heap) = chain.import(block);
                assert!(
                    ok.is_ok(),
                    "(m) copies control, {name}: the block imports: {ok:?}"
                );
                heap.saturating_sub(empty_import)
            };
            let copy_body = opaque_body_len(&chain.sign(copy.clone(), 0));
            let mut q = copy_body.saturating_sub(body0);
            while opaque_body_len(&chain.sign(remark(q), 0)) > copy_body {
                q -= 1;
            }
            let matched_calls: Vec<RuntimeCall> = std::iter::once(copy.clone())
                .chain((1..copies).map(|_| remark(q)))
                .collect();
            let (matched_block, matched_applied) = chain.author_fast(matched_calls);
            assert_eq!(
                matched_applied.len(),
                copies,
                "(m) copies control, {name}: the length-matched block is included whole"
            );
            let (one_block, one_applied) = chain.author_fast(vec![copy]);
            assert_eq!(
                one_applied.len(),
                1,
                "(m) copies control, {name}: one copy is included"
            );
            let one = net_of(&one_block);
            let matched = net_of(&matched_block);
            let many = net_of(&block);
            println!(
                "(m) copies control, {name}, no fillers: one copy net {:.3} MiB (block {} B); one \
                 copy + {} remarks of its length net {:.3} MiB (block {} B); {copies} copies net \
                 {:.3} MiB (block {} B)",
                mib(one),
                one_block.encode().len(),
                copies - 1,
                mib(matched),
                matched_block.encode().len(),
                mib(many),
                block.encode().len()
            );
            let copies_u64 = u64::try_from(copies).expect("fits");
            assert!(
                u64::from(one) * (copies_u64 - 1) > 2 * MIB,
                "(m) copies control, {name}: one copy holds {:.3} MiB net, too little for \
                 {copies} accumulating copies to exceed the 2 MiB tolerance; the control \
                 could not fail",
                mib(one)
            );
            assert!(
                u64::from(many) <= u64::from(matched) + 2 * MIB,
                "(m) copies control, {name}: {copies} copies hold {:.3} MiB net against {:.3} \
                 for one copy in a block of the same length; copies accumulate, so a block's \
                 heap is no longer its worst extrinsic plus distinct orders",
                mib(many),
                mib(matched)
            );
        }
    }

    // 2d. Distinct orders do add up (claude_reviewer F48, D3d): one extrinsic
    //     per allocator order. Each one is as_multi(max_weight 0) of a batch
    //     of c inner batches of s empty remarks. s puts every inner
    //     Vec<RuntimeCall> just over half of order 2^e, and c is the largest
    //     the pool decodes. Alone, each imports at 31 to 38 MiB net. But the
    //     freeing-bump allocator reuses a freed block only for the same order,
    //     and the executive holds two decoded copies during apply. So each
    //     order keeps about 15.5 MiB, and seven of them trap at import at
    //     4 MiB: a 124.97 MiB high-water at 93516dc, with every extrinsic
    //     included. Contrast 2c, where copies of one shape reuse one order. The
    //     orders are ranked by single-extrinsic net, largest first. The 2 MiB
    //     remark is not needed.
    //
    //     Since QUI-2790 E3 the executive charges each extrinsic what its decode
    //     allocates when that is more than its encoding (`DecodedLength`), and
    //     `CheckWeight` sums that against the block length. Each of these counts
    //     close to the 4 MiB decode limit, more than the Normal length, so the
    //     builder refuses every one of them (`ExhaustsResources`, even alone),
    //     builds the block from what fits, and the block imports.
    {
        let inner = |e: u32| -> u32 {
            u32::try_from(((1u64 << (e - 1)) - ALLOC_HEADER) / CACHED_CALL_WASM_BYTES + 1)
                .expect("an inner batch length fits u32")
        };
        let per_order = |e: u32| {
            let s = inner(e);
            move |c: u32| -> RuntimeCall {
                as_multi_wrapping(
                    pallet_utility::Call::<Runtime>::batch {
                        calls: vec![remark_batch(BatchKind::Batch, s).into(); c as usize],
                    }
                    .into(),
                )
            }
        };
        let head: Vec<RuntimeCall> = [17u32, 16, 14, 15, 18, 13, 19]
            .into_iter()
            .map(|e| {
                let build = per_order(e);
                let c = chain.largest_pool_decodable(&build);
                println!(
                    "(m) F48 order 2^{e}: {c} inner batches of {} empty remarks, extrinsic {} B",
                    inner(e),
                    chain.sign(build(c), 0).encode().len()
                );
                // What the decode counts for it (as_multi's call slot and
                // signatories, the copy of the batch's encoding its outermost
                // `CachedCall` keeps, then c x (one call slot + s calls)): over
                // the Normal length, so the refusal below is the charged length's.
                let batch_encoding = RuntimeCall::from(pallet_utility::Call::<Runtime>::batch {
                    calls: vec![remark_batch(BatchKind::Batch, inner(e)).into(); c as usize],
                })
                .encoded_size() as u64;
                let counted = CACHED_CALL_WASM_BYTES
                    + 32
                    + batch_encoding
                    + CACHED_CALL_WASM_BYTES * u64::from(c) * (1 + u64::from(inner(e)));
                assert!(
                    counted > u64::from(quip_protocol_runtime::configs::NORMAL_BLOCK_LENGTH),
                    "(m) F48 order 2^{e}: counts {counted} B, over the Normal length"
                );
                build(c)
            })
            .collect();
        let label =
            "claude_reviewer F48's block: as_multi batches, one per allocator order, seven orders";
        let calls: Vec<RuntimeCall> = head
            .iter()
            .cloned()
            .chain(fillers.iter().cloned())
            .collect();
        let (block, applied) = chain.author_fast(calls);
        let included: Vec<RuntimeCall> = block.extrinsics[1..]
            .iter()
            .map(|xt| xt.0.function.clone())
            .collect();
        let exhausts = Err(
            sp_runtime::transaction_validity::TransactionValidityError::Invalid(
                sp_runtime::transaction_validity::InvalidTransaction::ExhaustsResources,
            ),
        );
        let mut refused = 0;
        for call in &head {
            if !included.contains(call) {
                refused += 1;
                assert_eq!(
                    chain.apply_alone(call.clone()),
                    Ok(exhausts),
                    "(m) {label}: the builder refuses it alone for its charged length"
                );
            }
        }
        assert_eq!(
            refused,
            head.len(),
            "(m) {label}: all seven are refused (mythos F54)"
        );
        let (ok, heap) = chain.import(&block);
        println!(
            "(m) {label} + fillers: {refused} of {} refused, included {}, encoded {:.3} MiB | \
             importer high-water {:.3} MiB (net {:.3}) | {}",
            head.len(),
            applied.len(),
            block.encode().len() as f64 / MIB as f64,
            mib(heap),
            mib(heap.saturating_sub(empty_import)),
            if ok.is_ok() { "IMPORTED" } else { "TRAP" }
        );
        assert!(
            ok.is_ok(),
            "(m) {label}: the block the builder builds imports: {ok:?}"
        );
    }

    // 2e. The fitted block (mythos F55): what the charged length bounds. One
    //     extrinsic per allocator order (F48's mechanism: the allocator keeps
    //     each order's freed blocks for that order only), each an
    //     as_multi(max_weight 0) of c inner batches of s empty remarks, s just
    //     over half the order so every inner `Vec<RuntimeCall>` takes it, and
    //     c sized so the seven charged lengths share the Normal length. All
    //     are included; the block must import within the criterion. The
    //     charged sum is asserted to fill at least 90 % of the room.
    {
        let orders = [19u32, 18, 17, 16, 15, 14, 13];
        let inner = |e: u32| -> u32 {
            u32::try_from(((1u64 << (e - 1)) - ALLOC_HEADER) / CACHED_CALL_WASM_BYTES + 1)
                .expect("an inner batch length fits u32")
        };
        let per_order = |e: u32, c: u32| -> RuntimeCall {
            as_multi_wrapping(
                pallet_utility::Call::<Runtime>::batch {
                    calls: vec![remark_batch(BatchKind::Batch, inner(e)).into(); c as usize],
                }
                .into(),
            )
        };
        let normal = quip_protocol_runtime::configs::NORMAL_BLOCK_LENGTH;
        let room = normal - u32::try_from(block_one_used(&chain)).expect("fits");
        let share = u64::from(room) / orders.len() as u64;
        // A share of inner batches per order (each counts (s + 1) x 240 B of
        // slots and about 3s B of kept copy), scaled down together until the
        // builder includes all seven.
        let full: Vec<u32> = orders
            .iter()
            .map(|&e| {
                let per_batch = (u64::from(inner(e)) + 1) * CACHED_CALL_WASM_BYTES
                    + u64::from(inner(e)) * EMPTY_REMARK_ENCODED_BYTES;
                u32::try_from((share / per_batch).max(1)).expect("fits")
            })
            .collect();
        let head = |s: u32| -> Vec<RuntimeCall> {
            orders
                .iter()
                .zip(&full)
                .map(|(&e, &c)| per_order(e, sc(c, s).max(1)))
                .collect()
        };
        let label = "mythos F55's fitted block: one as_multi of inner remark batches per \
                     allocator order, 2^19 down to 2^13, charged lengths filling Normal";
        // Up to twice the share, so the orders whose inner batches are coarse
        // still fill the room.
        let s = chain.largest_fitting(&head, 2000);
        println!("(m) {label}: fitted at {s} per mille of the share");
        let calls = head(s);
        let charged: u32 = calls
            .iter()
            .map(|call| chain.charged_len(&chain.sign(call.clone(), 0)))
            .sum();
        println!(
            "(m) {label}: charged {charged} B of {room} B ({:.1} %)",
            f64::from(charged) * 100.0 / f64::from(room)
        );
        assert!(
            u64::from(charged) * 10 >= u64::from(room) * 9,
            "(m) {label}: the charged lengths fill at least 90 % of the Normal room"
        );
        let (heap, net, _) = measure(label, calls, &mut failures);
        judge_non_vm(label, heap, net, residency, &mut failures);
    }

    // 2f. The residual under the 64 KiB cap on Ethereum calls to the runtime
    //     pallets (claude_reviewer's E1b probe, QUI-2790 F52): that inner call
    //     is decoded in the transaction's check, after the executive charged
    //     the transaction's length, so the charged length does not count it.
    //     One capped transaction per allocator order, 2^3 to 2^16 (batches of
    //     inner remark batches for 2^8 and up, kill_storage keys just over
    //     half the order below), each counting at most 65,536 B, beside
    //     fillers, against the same block without them. Every transaction must
    //     be included, and the block must import within the criterion.
    {
        const CAP: u64 = 64 * 1024;
        let eth = pallet_revive::evm::Account::default();
        let fund: RuntimeCall = pallet_balances::Call::<Runtime>::transfer_keep_alive {
            dest: Address::Id(eth.substrate_account()),
            value: 10_000 * UNIT,
        }
        .into();
        let gas = sp_core::U256::from(1_000_000_000u64);
        let batches = |s: u32, c: u32| -> RuntimeCall {
            as_multi_wrapping(
                pallet_utility::Call::<Runtime>::batch {
                    calls: vec![remark_batch(BatchKind::Batch, s).into(); c as usize],
                }
                .into(),
            )
        };
        // as_multi's call slot (240) + other_signatories (32) + the copy of the
        // batch's encoding its outermost `CachedCall` keeps + c x (240 + s x 240).
        let batches_count = |s: u32, c: u32| {
            let encoding = RuntimeCall::from(pallet_utility::Call::<Runtime>::batch {
                calls: vec![remark_batch(BatchKind::Batch, s).into(); c as usize],
            })
            .encoded_size() as u64;
            CACHED_CALL_WASM_BYTES
                + 32
                + encoding
                + CACHED_CALL_WASM_BYTES * u64::from(c) * (1 + u64::from(s))
        };
        let inner = |e: u32| -> u32 {
            u32::try_from(((1u64 << (e - 1)) - ALLOC_HEADER) / CACHED_CALL_WASM_BYTES + 1)
                .expect("fits")
        };
        let key_vecs = |b: usize, k: usize| -> RuntimeCall {
            as_multi_wrapping(
                frame_system::Call::<Runtime>::kill_storage {
                    keys: vec![vec![0u8; b]; k],
                }
                .into(),
            )
        };
        // as_multi's call slot (240) + other_signatories (32) + the copy of the
        // kill_storage encoding its outermost `CachedCall` keeps + k x (12 + b).
        let keys_count = |b: usize, k: usize| {
            let encoding = RuntimeCall::from(frame_system::Call::<Runtime>::kill_storage {
                keys: vec![vec![0u8; b]; k],
            })
            .encoded_size() as u64;
            CACHED_CALL_WASM_BYTES + 32 + encoding + (12 + b as u64) * k as u64
        };
        let mut capped: Vec<(String, RuntimeCall)> = Vec::new();
        for e in 8u32..=16 {
            let s = inner(e);
            let mut c = u32::try_from((CAP - 272) / (CACHED_CALL_WASM_BYTES * (1 + u64::from(s))))
                .expect("fits");
            while c > 0 && batches_count(s, c) > CAP {
                c -= 1;
            }
            if c == 0 {
                continue;
            }
            assert!(batches_count(s, c) <= CAP);
            capped.push((format!("2^{e}: {c} batches of {s}"), batches(s, c)));
        }
        for (e, b) in [(3u32, 1usize), (4, 9), (5, 17), (6, 33), (7, 65)] {
            let mut k = usize::try_from((CAP - 272) / (12 + b as u64)).expect("fits");
            while k > 0 && keys_count(b, k) > CAP {
                k -= 1;
            }
            assert!(keys_count(b, k) <= CAP);
            capped.push((format!("2^{e}: {k} keys of {b} B"), key_vecs(b, k)));
        }
        let eth_items = || -> Vec<Item> {
            capped
                .iter()
                .enumerate()
                .map(|(nonce, (_, call))| {
                    Item::Raw(eth_bare(eth_payload_at(
                        &chain,
                        &eth,
                        Some(pallet_revive::RUNTIME_PALLETS_ADDR),
                        call.encode(),
                        gas,
                        nonce as u64,
                    )))
                })
                .collect()
        };
        let signed_fillers =
            || -> Vec<Item> { fillers.iter().cloned().map(Item::Signed).collect() };
        let mut base_items = vec![Item::Signed(fund.clone())];
        base_items.extend(signed_fillers());
        let (base_block, _) = author_items(&chain, base_items);
        let (base_ok, base_heap) = chain.import(&base_block);
        assert!(
            base_ok.is_ok(),
            "(m) the fund + fillers block imports: {base_ok:?}"
        );
        let mut items = vec![Item::Signed(fund)];
        items.extend(eth_items());
        items.extend(signed_fillers());
        let (block, results) = author_items(&chain, items);
        for ((label, _), r) in capped.iter().zip(&results[1..=capped.len()]) {
            assert!(
                matches!(r, Ok(Ok(_))),
                "(m) F52 residual: the capped call ({label}) is included: {r:?}"
            );
        }
        let (ok, heap) = chain.import(&block);
        let label = "claude_reviewer's E1b residual: one capped eth -> runtime-pallets call per \
                     allocator order, 2^3 to 2^16, + fillers";
        println!(
            "(m) {label}: {} capped calls included, block {} extrinsics, encoded {:.3} MiB | \
             importer high-water {:.3} MiB (net {:.3}), {:+.3} MiB over the same block without \
             them | {}",
            capped.len(),
            block.extrinsics.len() - 1,
            block.encode().len() as f64 / MIB as f64,
            mib(heap),
            mib(heap.saturating_sub(empty_import)),
            (f64::from(heap) - f64::from(base_heap)) / MIB as f64,
            if ok.is_ok() { "IMPORTED" } else { "TRAP" }
        );
        if let Err(e) = &ok {
            assert!(
                e.contains("Allocator ran out of space"),
                "(m) {label}: import failed, but not by running out of heap: {e}"
            );
            failures.push((
                label.to_string(),
                IMPORT_TRAPS,
                e.lines().next().unwrap_or("").to_string(),
            ));
        }
        judge_non_vm(
            label,
            heap,
            heap.saturating_sub(empty_import),
            residency,
            &mut failures,
        );
    }

    // 2g. claude_reviewer's F52 shape is refused (QUI-2790 E1b): an Ethereum
    //     transaction to the runtime pallets carrying a dense batch of batches
    //     (600 batches of 585 empty remarks, a payload under the 1.2 MB eth
    //     cap, about 78 MB decoded) is Invalid(Call) in the pool and the
    //     builder: its call counts far over 64 KiB.
    {
        let eth = pallet_revive::evm::Account::default();
        let fund: RuntimeCall = pallet_balances::Call::<Runtime>::transfer_keep_alive {
            dest: Address::Id(eth.substrate_account()),
            value: 10_000 * UNIT,
        }
        .into();
        let dense = as_multi_wrapping(
            pallet_utility::Call::<Runtime>::batch {
                calls: vec![remark_batch(BatchKind::Batch, 585).into(); 600],
            }
            .into(),
        );
        let payload = eth_payload_at(
            &chain,
            &eth,
            Some(pallet_revive::RUNTIME_PALLETS_ADDR),
            dense.encode(),
            sp_core::U256::from(1_000_000_000u64),
            0,
        );
        assert!(
            payload.len() <= MAX_ETH_TRANSACT_PAYLOAD as usize,
            "under the eth payload cap"
        );
        let xt = eth_bare(payload);
        let refused = sp_runtime::transaction_validity::TransactionValidityError::Invalid(
            sp_runtime::transaction_validity::InvalidTransaction::Call,
        );
        let mut funded = chain.state();
        let (_, results) = author_items(
            &chain,
            vec![Item::Signed(fund.clone()), Item::Raw(xt.clone())],
        );
        assert_eq!(
            results[1],
            Err(refused),
            "(m) F52 shape: the builder refuses it"
        );
        // The pool, with the account funded as the builder had it.
        funded.execute_with(|| {
            pallet_balances::Pallet::<Runtime>::force_set_balance(
                quip_protocol_runtime::RuntimeOrigin::root(),
                Address::Id(eth.substrate_account()),
                10_000 * UNIT,
            )
            .expect("funds");
        });
        assert_eq!(
            chain.pool_validity(&mut funded, &xt),
            Err(refused),
            "(m) F52 shape: the pool refuses it"
        );
        println!("(m) F52 shape (600 x 585 remarks, payload under the eth cap): refused, Invalid(Call), by the pool and the builder");
    }

    // 3. Blocks with census k's VM runs at the shipped cap (XQVM blocks):
    //    the high-water must leave a quarter of the runtime heap free, and the
    //    block's non-VM content -- the same parts without the VM runs -- must
    //    keep within VM_BLOCK_RESIDENCY (64 MiB), the budget the VM runs are
    //    counted beside. D1's case (claude's M5), claude_reviewer F18's M6 and
    //    M7, and the costliest class, each fitted beside the VM runs; then
    //    (claude_reviewer C-D4b) a signed `set_code`, and the same just over the
    //    2 MiB cliff with weightless Operational fillers (C-D4a). Each VM run
    //    must reach census k's designed outcome.
    let (vm_calls, expected, _, _) = census_k_vm_runs(&chain, SHIPPED_CAP, ms);
    // The XQVM rule for one block: census k's VM runs, then `extra`, then
    // `rest`; the floor on the whole block, and VM_BLOCK_RESIDENCY on its
    // non-VM part (the same block without the VM runs). Returns how many of
    // `rest` each block included.
    let judge_xqvm = |label: &str,
                      extra: Vec<RuntimeCall>,
                      rest: &[RuntimeCall],
                      rest_name: &str,
                      failures: &mut Vec<Failure>|
     -> (usize, usize) {
        let mut head = vm_calls.clone();
        head.extend(extra.iter().cloned());
        let head_len = head.len();
        let (heap, _, applied) = measure_with(label, head, rest, rest_name, failures);
        for (r, (name, expect)) in applied.iter().zip(&expected) {
            assert_designed_outcome(r, *expect, &format!("(m) {label}: census k {name}"));
        }
        judge_floor(label, heap, failures);
        let alone = format!("{label}, without the VM runs");
        let extra_len = extra.len();
        let (_, net, alone_applied) = measure_with(&alone, extra, rest, rest_name, failures);
        if u64::from(net) > residency {
            failures.push((
                alone,
                XQVM_OVER_RESIDENCY,
                format!(
                    "non-VM part net {:.3} MiB > VM_BLOCK_RESIDENCY {:.1} MiB",
                    mib(net),
                    residency as f64 / MIB as f64
                ),
            ));
        }
        (applied.len() - head_len, alone_applied.len() - extra_len)
    };
    let vm_blocks: Vec<(&str, &dyn Fn(u32) -> Vec<RuntimeCall>)> = vec![
        ("census k's VM runs + BABE reports in three orders", &babe_orders),
        ("M6: census k's VM runs + claude_reviewer R9's split BABE reports", &r9),
        (
            "M7: census k's VM runs + BABE rounding with Other digests + BABE one header at /2 and /4",
            &m4,
        ),
        (
            "census k's VM runs + as_multi kill_storage with 1-byte keys in three orders",
            &keys_orders,
        ),
    ];
    let mut vm_scale: std::collections::BTreeMap<&str, u32> = Default::default();
    for (label, extra) in vm_blocks {
        let (s, _) = fitted(label, &|s| {
            let mut head = vm_calls.clone();
            head.extend(extra(s));
            head
        });
        vm_scale.insert(label, s);
        judge_xqvm(label, extra(s), &fillers, "fillers", &mut failures);
    }
    // C-D4b: a signed `set_code` (no seat; included, fails at dispatch with
    // BadOrigin), the largest the charged length leaves beside the VM runs --
    // section 4's worst block without the Foundation.
    {
        let op = quip_protocol_runtime::configs::OPERATIONAL_BLOCK_LENGTH;
        let code = chain.largest_fitting(
            &|p| {
                let mut calls = vm_calls.clone();
                calls.push(set_code_call(p as usize));
                calls
            },
            op,
        );
        judge_xqvm(
            &format!("census k's VM runs + a signed set_code the length leaves beside them (code {code} B)"),
            vec![set_code_call(code as usize)],
            &fillers,
            "fillers",
            &mut failures,
        );
    }
    // C-D4a in an XQVM block: the VM runs use up the Normal weight, so Normal
    // fillers stop early; weightless Operational fillers fill the Operational
    // room, beside a signed `set_code` on the 2 MiB plateau.
    {
        let op_filler = op_filler_call(
            2049usize.saturating_sub(opaque_body_len(&chain.sign(op_filler_call(0), 0))),
        );
        let op_fillers = vec![op_filler; 5 * MIB as usize / 2049 + 16];
        for extra in [768usize, 1024] {
            let (with_vm, alone) = judge_xqvm(
                &format!("census k's VM runs + a signed set_code of 2 MiB + {extra} B"),
                vec![set_code_call(2 * MIB as usize + extra)],
                &op_fillers,
                "Operational fillers",
                &mut failures,
            );
            assert!(
                with_vm > 0 && alone > 0,
                "(m) C-D4a: the Operational fillers are included ({with_vm} beside the VM runs, \
                 {alone} without)"
            );
        }
    }

    // 4. The upgrade proposal beside the worst shapes (claude_reviewer F42,
    //    mythos F47): the largest `Foundation::propose(dispatch_as_root(
    //    set_code))` the length leaves beside them (it is Operational, so it
    //    fits where Normal fillers would not), on a chain that seats the
    //    proposer, so it dispatches and its proposal is stored. Each block's
    //    net is against that chain's empty block. The owner's F42 exception: a
    //    block carrying an Operational Foundation upgrade proposal is judged on
    //    the floor alone, with or without VM runs; its non-VM part is printed.
    {
        let council = chain_with_foundation();
        let (empty, _) = council.author(vec![]);
        let (empty_ok, council_empty) = council.import(&empty);
        assert!(
            empty_ok.is_ok(),
            "(m) the Foundation chain's empty block imports: {empty_ok:?}"
        );
        let op = quip_protocol_runtime::configs::OPERATIONAL_BLOCK_LENGTH;
        // The largest proposal the charged length leaves beside `head`,
        // searched up to census (o)'s ceiling for the proposal alone: since
        // stable2612 its kept copy counts the code twice, so a larger one is
        // refused at decode (and a search past it would hit that refusal).
        let largest_beside = |head: &[RuntimeCall]| -> u32 {
            council.largest_fitting(
                &|p| {
                    let mut calls = head.to_vec();
                    calls.push(upgrade_proposal(p as usize));
                    calls
                },
                (FOUNDATION_ONE_STEP_CODE_CEILING as u32).min(op),
            )
        };
        let r9_vm =
            r9(vm_scale["M6: census k's VM runs + claude_reviewer R9's split BABE reports"]);
        let mut vm_r9 = vm_calls.clone();
        vm_r9.extend(r9_vm.iter().cloned());
        let f42_code = largest_beside(&vm_r9);
        let keys_fit =
            keys_orders(fitted_scale["as_multi kill_storage with 1-byte keys in three orders"]);
        for (label, head, code, with_vm) in [
            (
                "F42: census k's VM runs + R9's split reports + the largest upgrade proposal \
                 beside them",
                vm_r9.clone(),
                f42_code,
                true,
            ),
            (
                "F42 without the VM runs: R9's split reports + the same upgrade proposal",
                r9_vm.clone(),
                f42_code,
                false,
            ),
            (
                "census k's VM runs + the largest upgrade proposal beside them",
                vm_calls.clone(),
                largest_beside(&vm_calls),
                true,
            ),
            (
                "F47: as_multi kill_storage with 1-byte keys in three orders + the largest \
                 upgrade proposal beside them",
                keys_fit.clone(),
                largest_beside(&keys_fit),
                false,
            ),
        ] {
            let mut calls = head.clone();
            calls.push(upgrade_proposal(code as usize));
            let (block, applied) = council.author_fast(calls.clone());
            let included: Vec<RuntimeCall> = block.extrinsics[1..]
                .iter()
                .map(|xt| xt.0.function.clone())
                .collect();
            assert!(
                included == calls,
                "(m) {label}: every call is included, in order (code {code} B)"
            );
            assert_eq!(
                applied[head.len()],
                Ok(Ok(())),
                "(m) {label}: the proposal dispatches"
            );
            if with_vm {
                for (r, (name, expect)) in applied.iter().zip(&expected) {
                    assert_designed_outcome(r, *expect, &format!("(m) {label}: census k {name}"));
                }
            }
            let (ok, heap) = council.import(&block);
            let net = heap.saturating_sub(council_empty);
            println!(
                "(m) {label} (code {code} B): included {}, encoded {:.3} MiB | importer \
                 high-water {:.3} MiB (net {:.3}) | {}",
                applied.len(),
                block.encode().len() as f64 / MIB as f64,
                mib(heap),
                mib(net),
                if ok.is_ok() { "IMPORTED" } else { "TRAP" }
            );
            if let Err(e) = &ok {
                assert!(
                    e.contains("Allocator ran out of space"),
                    "(m) {label}: import failed, but not by running out of heap: {e}"
                );
                failures.push((
                    label.to_string(),
                    IMPORT_TRAPS,
                    e.lines().next().unwrap_or("").to_string(),
                ));
            }
            // The owner's F42 exception: a block carrying an Operational
            // Foundation upgrade proposal is judged on the floor only; between
            // 64 MiB and the floor it is pinned below.
            judge_floor(label, heap, &mut failures);
            if u64::from(net) > residency {
                upgrade_over_line.push(label.to_string());
            }
        }
    }

    println!("(m) failures: {failures:#?}");
    println!(
        "(m) Foundation upgrade-proposal blocks over the {:.1} MiB line (VM_BLOCK_RESIDENCY; \
         the F42 exception): {upgrade_over_line:#?}",
        residency as f64 / MIB as f64
    );

    // The owner's rule (D3/D4, mythos F58): zero import traps; non-VM blocks
    // within 64 MiB; XQVM blocks keep their non-VM part within 64 MiB; only
    // blocks carrying an Operational Foundation upgrade proposal are judged on
    // the floor (at most 75 % of the runtime heap).
    assert!(
        failures.is_empty(),
        "QUI-2790: the decode-expansion family is over budget: {failures:#?}"
    );
    // The upgrade-proposal blocks between 64 MiB and the floor, pinned as an exact
    // set (architect, D4): they pass under the exception, but a block that
    // starts or stops crossing the line shows up here. Labels are compared with
    // the numbers inside parentheses masked.
    let mut expected_over: Vec<String> = EXPECTED_UPGRADE_OVER_LINE
        .iter()
        .map(|s| s.to_string())
        .collect();
    let mut got_over: Vec<String> = upgrade_over_line
        .iter()
        .map(|l| mask_parenthesized_numbers(l))
        .collect();
    expected_over.sort();
    got_over.sort();
    assert_eq!(
        got_over,
        expected_over,
        "(m) the set of Foundation upgrade-proposal blocks over the {:.1} MiB line \
         (VM_BLOCK_RESIDENCY) moved: got vs expected",
        residency as f64 / MIB as f64
    );
}

// ---------------------------------------------------------------------------
// QUI-2790 D2: the decode limit each legitimate maximum needs.
// ---------------------------------------------------------------------------

impl Chain {
    /// The builder's verdict on a bare `apply_authorized_upgrade` of `code`,
    /// alone in block 1 after the timestamp, with `code`'s hash authorized
    /// (version checked) in state: `Ok` with the apply result, or `Err` with
    /// the trap.
    fn apply_bare_authorized(&self, code: Vec<u8>) -> Result<ApplyExtrinsicResult, String> {
        let mut state = self.state();
        self.call(
            &mut state,
            "Core_initialize_block",
            &self.header(1).encode(),
        );
        let (ts, _) = self.apply_in_transaction(&mut state, &Self::timestamp(1), false);
        assert_eq!(ts, Ok(Ok(())), "timestamp");
        state.execute_with(|| {
            let hash = <Runtime as frame_system::Config>::Hashing::hash(&code);
            frame_system::Pallet::<Runtime>::do_authorize_upgrade(hash, true);
        });
        let xt: UncheckedExtrinsic = generic::UncheckedExtrinsic::new_bare(
            frame_system::Call::<Runtime>::apply_authorized_upgrade { code }.into(),
        )
        .into();
        self.try_call(&mut state, "BlockBuilder_apply_extrinsic", &xt.encode())
            .map(|out| ApplyExtrinsicResult::decode(&mut &out[..]).expect("decodes"))
    }

    /// The largest `m` for which the pool decodes `build(m)`, signed, by
    /// bisection on `[lo, hi]` (`lo` decodes, `hi` does not).
    fn largest_decodable_in(&self, build: &dyn Fn(u32) -> RuntimeCall, lo: u32, hi: u32) -> u32 {
        let decodes = |m: u32| self.pool_decodes(&self.sign(build(m), 0));
        assert!(decodes(lo), "the lower end decodes");
        self.assert_refused_at_decode(&self.sign(build(hi), 0), "the upper end");
        let (mut lo, mut hi) = (lo, hi);
        while hi - lo > 1 {
            let mid = lo + (hi - lo) / 2;
            if decodes(mid) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        self.assert_refused_at_decode(&self.sign(build(hi), 0), "the first refused m");
        lo
    }
}

/// A batch of `head` and then a pad that counts exactly `t` bytes beyond one
/// nested empty remark (`NESTED_EMPTY_REMARK_COUNTED`): `k` empty remarks
/// (243 B each: a 240-B `CachedCall` slot and the 3-B copy of its encoding the
/// outermost `CachedCall` keeps) and one remark of `m` bytes, which counts
/// its slot, its `m` bytes and its kept copy (`2 + compact(m) + m`). A remark
/// byte counts twice, so `k` and `m` are chosen together (`pad_split`) to hit
/// every `t` exactly, while the encoding stays small (3 B per empty remark).
/// Large raw byte vectors cannot probe the limit through the pool: a
/// top-level remark over about 8 MiB runs the Wasm allocator out in
/// `validate_transaction` (input copy plus decode copies) before the decode
/// limit counts it.
fn padded_batch(head: &[RuntimeCall], t: u32) -> RuntimeCall {
    let remark = |m: u32| -> RuntimeCall {
        frame_system::Call::<Runtime>::remark {
            remark: vec![0u8; m as usize],
        }
        .into()
    };
    let (k, m) = pad_split(t);
    let mut calls = head.to_vec();
    calls.extend(vec![remark(0); k as usize]);
    calls.push(remark(m));
    pallet_utility::Call::<Runtime>::batch {
        calls: calls.into_iter().map(Into::into).collect(),
    }
    .into()
}

/// What a nested remark of `m` bytes counts beyond a nested empty remark: its
/// `m` bytes and the `m + compact(m) - 1` more bytes of its kept copy.
fn remark_excess(m: u32) -> u64 {
    let compact = codec::Compact(m).encoded_size() as u64;
    2 * u64::from(m) + compact - 1
}

/// `(k, m)` for `padded_batch`: `k` empty remarks and a tail remark of `m`
/// bytes counting `k x NESTED_EMPTY_REMARK_COUNTED + remark_excess(m) = t`.
/// The tail's excess is even below 64 B and odd from 64 B, so one of the
/// four largest `k` leaves a reachable remainder for every `t` above 370
/// (checked for every `t` up to 4,300,000, above the 4 MiB limit); 186 `t`
/// from 1 to 370 have no split (odd below 128, even from 128). The searches
/// bisect from `t = 0` toward the decode limit, so every `t` they probe
/// besides 0 is far above 370, and a missing split panics rather than padding
/// wrongly (codex R8).
fn pad_split(t: u32) -> (u32, u32) {
    let per = NESTED_EMPTY_REMARK_COUNTED;
    let top = u64::from(t) / per;
    for k in (top.saturating_sub(3)..=top).rev() {
        let rest = u64::from(t) - k * per;
        for m in [rest / 2, rest.saturating_sub(1) / 2] {
            let m = u32::try_from(m).expect("fits");
            if remark_excess(m) == rest {
                return (u32::try_from(k).expect("fits"), m);
            }
        }
    }
    panic!("no pad split for t = {t}")
}

/// What the decode limit counts for `call` as an extrinsic's call: the
/// smallest `MAX_CALL_SIZE` at which it decodes. The extrinsic decodes its
/// call with `Call::decode_with_mem_limit(MAX_CALL_SIZE + 1)`
/// (sp-runtime unchecked_extrinsic.rs:416), which counts the allocations
/// inside the call and not the call itself, so this is measured in Wasm, by
/// difference: `t0` is the largest pad that decodes alone, `t1` the largest
/// beside `call`. Nested in the pad's batch, `call` adds one `CachedCall` slot,
/// the kept copy of its whole encoding and its own allocations, its own nested
/// calls sharing that copy. As an extrinsic's call it has neither the slot nor
/// that copy, but each call nested directly in it keeps its own
/// (`top_level_kept_copies`), so
/// `inner = t0 - t1 - CACHED_CALL_WASM_BYTES - encoded_size(call) + kept copies`.
fn counted_decode_bytes(chain: &Chain, t0: u32, call: &RuntimeCall) -> u64 {
    let head = [call.clone()];
    let t1 = chain.largest_decodable_in(&|t| padded_batch(&head, t), 0, t0 + 1);
    u64::from(t0 - t1) - CACHED_CALL_WASM_BYTES - call.encoded_size() as u64
        + top_level_kept_copies(call)
}

/// The bytes the calls nested directly in `call` keep as copies of their
/// encodings when `call` is an extrinsic's call (each is an outermost
/// `CachedCall`; calls nested deeper share their copy). Every call of the
/// pallets that hold nested calls as `CachedCall` (collective, proxy,
/// multisig, utility, revive) is listed (mythos L2); an unlisted utility call
/// panics rather than count low, and the other calls of collective, proxy and
/// multisig hold no nested call. `ValidatorAdmission::dispatch_as_root` holds
/// a plain `RuntimeCall`, which keeps no copy itself, so the first
/// `CachedCall`s below it are outermost: the helper recurses into it (codex
/// and mythos delta R8). Calls of other pallets hold no nested call.
fn top_level_kept_copies(call: &RuntimeCall) -> u64 {
    fn size<C: Encode>(call: &C) -> u64 {
        call.encoded_size() as u64
    }
    match call {
        RuntimeCall::Foundation(pallet_collective::Call::propose { proposal, .. })
        | RuntimeCall::Foundation(pallet_collective::Call::execute { proposal, .. }) => {
            size(proposal)
        }
        RuntimeCall::Foundation(_) => 0,
        RuntimeCall::Proxy(
            pallet_proxy::Call::proxy { call, .. }
            | pallet_proxy::Call::proxy_announced { call, .. },
        ) => size(call),
        RuntimeCall::Proxy(_) => 0,
        RuntimeCall::Multisig(
            pallet_multisig::Call::as_multi { call, .. }
            | pallet_multisig::Call::as_multi_threshold_1 { call, .. },
        ) => size(call),
        RuntimeCall::Multisig(_) => 0,
        RuntimeCall::Utility(
            pallet_utility::Call::batch { calls }
            | pallet_utility::Call::batch_all { calls }
            | pallet_utility::Call::force_batch { calls },
        ) => calls.iter().map(|call| size(call)).sum(),
        RuntimeCall::Utility(
            pallet_utility::Call::as_derivative { call, .. }
            | pallet_utility::Call::dispatch_as { call, .. }
            | pallet_utility::Call::dispatch_as_fallible { call, .. }
            | pallet_utility::Call::with_weight { call, .. },
        ) => size(call),
        RuntimeCall::Utility(pallet_utility::Call::if_else { main, fallback }) => {
            size(main) + size(fallback)
        }
        RuntimeCall::Utility(other) => {
            panic!("top_level_kept_copies: an unlisted utility call: {other:?}")
        }
        RuntimeCall::Revive(
            pallet_revive::Call::eth_substrate_call { call, .. }
            | pallet_revive::Call::dispatch_as_fallback_account { call },
        ) => size(call),
        RuntimeCall::ValidatorAdmission(pallet_validator_admission::Call::dispatch_as_root {
            call,
        }) => top_level_kept_copies(call),
        _ => 0,
    }
}

/// `top_level_kept_copies` stops at the first `CachedCall` on each path and
/// recurses through the plain `dispatch_as_root`: a batch of one empty remark
/// directly in `dispatch_as_root` keeps the remark's 3-B copy, and the same
/// root call as a Foundation proposal keeps only the proposal's copy.
#[test]
fn kept_copies_stop_at_the_first_cached_call() {
    let remark: RuntimeCall = frame_system::Call::<Runtime>::remark { remark: vec![] }.into();
    assert_eq!(remark.encoded_size(), 3);
    let batch: RuntimeCall = pallet_utility::Call::<Runtime>::batch {
        calls: vec![remark.clone().into()],
    }
    .into();
    let root: RuntimeCall = pallet_validator_admission::Call::<Runtime>::dispatch_as_root {
        call: Box::new(batch.clone()),
    }
    .into();
    assert_eq!(top_level_kept_copies(&batch), 3);
    assert_eq!(top_level_kept_copies(&root), 3);
    let propose: RuntimeCall =
        pallet_collective::Call::<Runtime, pallet_collective::Instance1>::propose {
            threshold: 4,
            length_bound: root.encoded_size() as u32,
            proposal: Box::new(root.clone().into()),
        }
        .into();
    assert_eq!(top_level_kept_copies(&propose), root.encoded_size() as u64);
}

/// The decode limit the runtime applies: its `MAX_CALL_SIZE`, passed to
/// revive's extrinsic wrapper and from there to sp-runtime's
/// `UncheckedExtrinsic` (QUI-2790 D3). D2's calibration asserts the runtime
/// agrees: the pad alone decodes up to exactly this less one call slot.
const DECODE_LIMIT: u32 = quip_protocol_runtime::MAX_CALL_SIZE as u32;

/// QUI-2790 D2: the smallest decode limit at which every legitimate maximum
/// still decodes, measured in Wasm and pinned, and checked against the
/// runtime's limit (D3: 4 MiB). The filled batch, which needs more, is
/// asserted rejected at that limit.
#[test]
#[ignore = "QUI-2790 D2 legitimate maxima: slow (bisection at the decode limit), run manually"]
fn n_legitimate_maxima_decode_limit() {
    let chain = Chain::new();
    let limit = DECODE_LIMIT;
    let remark = |m: u32| -> RuntimeCall {
        frame_system::Call::<Runtime>::remark {
            remark: vec![0u8; m as usize],
        }
        .into()
    };
    // Calibration: the pad alone counts one nested empty remark plus t, so
    // the largest that decodes is the limit less one nested empty remark --
    // the runtime's limit, to the byte.
    let t0 = chain.largest_decodable_in(&|t| padded_batch(&[], t), 0, limit);
    assert_eq!(
        u64::from(limit - t0),
        NESTED_EMPTY_REMARK_COUNTED,
        "(n) the pad alone decodes up to the limit less one nested empty remark"
    );
    // A call with no allocations needs nothing: the method's zero.
    let empty: RuntimeCall = frame_system::Call::<Runtime>::remark { remark: vec![] }.into();
    assert_eq!(
        counted_decode_bytes(&chain, t0, &empty),
        0,
        "(n) an empty remark counts 0"
    );
    // And a remark counts its bytes.
    assert_eq!(
        counted_decode_bytes(&chain, t0, &remark(1000)),
        1000,
        "(n) a remark counts its bytes"
    );

    let mut cases: Vec<(String, RuntimeCall)> = Vec::new();

    // 1. The runtime upgrade as the Foundation proposes it (runtime lib.rs
    //    the_foundation_upgrade_proposal_fits_the_operational_block_length):
    //    propose(4, dispatch_as_root(set_code(code))), the code as large as
    //    the Operational block length admits the signed extrinsic.
    let upgrade = |p: usize| -> RuntimeCall {
        let proposal: RuntimeCall = pallet_validator_admission::Call::<Runtime>::dispatch_as_root {
            call: Box::new(set_code_call(p)),
        }
        .into();
        pallet_collective::Call::<Runtime, pallet_collective::Instance1>::propose {
            threshold: 4,
            length_bound: proposal.encoded_size() as u32,
            proposal: Box::new(proposal.into()),
        }
        .into()
    };
    // Since stable2612 the proposal's kept copy counts its code a second time,
    // in the decode and in the charged length, so the charged length binds at
    // census (o)'s ceiling, below the decode limit (an encoding-sized proposal
    // filling the Operational length no longer decodes): what must decode is
    // the largest the builder includes, searched below the decode limit.
    let p = chain.largest_included_alone(
        &|p| upgrade(p as usize),
        FOUNDATION_ONE_STEP_CODE_CEILING as u32 + 1,
    ) as usize;
    assert_eq!(
        p, FOUNDATION_ONE_STEP_CODE_CEILING,
        "(n) the upgrade proposal's largest is census (o)'s"
    );
    cases.push((
        format!("Foundation upgrade proposal, the largest the builder includes (code {p} B)"),
        upgrade(p),
    ));
    // 1b. The same proposal through a proxy (claude_reviewer F28): the proxy
    //     call takes the inner call's class, Operational, and adds one call
    //     box.
    let proxied = |p: usize| -> RuntimeCall {
        pallet_proxy::Call::<Runtime>::proxy {
            real: Address::Id(quip_protocol_runtime::AccountId::new([2; 32])),
            force_proxy_type: None,
            call: Box::new(upgrade(p).into()),
        }
        .into()
    };
    let pp = chain.largest_included_alone(&|q| proxied(q as usize), p as u32 + 1) as usize;
    cases.push((
        format!(
            "the upgrade proposal through a proxy, the largest the builder includes (code {pp} B)"
        ),
        proxied(pp),
    ));
    // 1c. The bare apply_authorized_upgrade (claude_reviewer F28), the
    //     runtime's cheap route: a motion authorizes the code's hash, then
    //     anyone submits the code unsigned, Operational, with no call box. The
    //     largest code the builder includes with the hash authorized; it is the
    //     largest upgrade call there is.
    let bare_included = |q: usize| -> bool {
        match chain.apply_bare_authorized(vec![0u8; q]) {
            Ok(r) => r.is_ok(),
            Err(e) => panic!("(n) the bare upgrade of {q} B traps in the builder: {e}"),
        }
    };
    let op = quip_protocol_runtime::configs::OPERATIONAL_BLOCK_LENGTH as usize;
    let (mut lo, mut hi) = (op - 8192, op);
    assert!(
        bare_included(lo),
        "(n) the bare upgrade's lower end is included"
    );
    assert!(
        !bare_included(hi),
        "(n) the bare upgrade's upper end is not"
    );
    while hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        if bare_included(mid) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    println!(
        "(n) bare apply_authorized_upgrade: code {lo} B included, {hi} B: {:?}",
        chain.apply_bare_authorized(vec![0u8; hi])
    );
    cases.push((
        format!("bare apply_authorized_upgrade, the largest the builder includes (code {lo} B)"),
        frame_system::Call::<Runtime>::apply_authorized_upgrade {
            code: vec![0u8; lo],
        }
        .into(),
    ));

    // 2. eth_transact at its payload cap.
    let cap = MAX_ETH_TRANSACT_PAYLOAD as usize;
    // Its real path is unsigned (census d); the call decodes the same either
    // way, and the cap is checked before the runtime decodes it (A10b).
    cases.push((
        format!("eth_transact at MAX_ETH_TRANSACT_PAYLOAD ({cap} B)"),
        pallet_revive::Call::<Runtime>::eth_transact {
            payload: vec![0u8; cap],
        }
        .into(),
    ));

    // 3. The maximal QuantumProof: MaxSolutions packed solutions of MaxNodes
    //    bytes each (census f's shape).
    {
        type MaxN = <Runtime as pallet_quantum_pow::Config>::MaxNodes;
        let nodes = MaxN::get() as usize;
        let sols = <Runtime as pallet_quantum_pow::Config>::MaxSolutions::get() as usize;
        let one: BoundedVec<u8, MaxN> = vec![0b0101_0101u8; nodes].try_into().expect("MaxNodes");
        let proof = pallet_quantum_pow::types::QuantumProof {
            topology_hash: H256::repeat_byte(1),
            nonce: sp_core::U256::zero(),
            salt: [0u8; 32],
            solutions: vec![one; sols].try_into().expect("MaxSolutions"),
            device_access_time_us: 0,
        };
        cases.push((
            format!("submit_proof, {sols} solutions of {nodes} B"),
            pallet_quantum_pow::Call::<Runtime>::submit_proof { proof }.into(),
        ));
    }

    // 4. store_program at MaxProgramSize.
    let max_prog = <Runtime as pallet_xqvm::Config>::MaxProgramSize::get() as usize;
    cases.push((
        format!("store_program at MaxProgramSize ({max_prog} B)"),
        pallet_xqvm::Call::<Runtime>::store_program {
            bytecode: vec![0u8; max_prog].try_into().expect("fits MaxProgramSize"),
        }
        .into(),
    ));

    // 5. The largest legitimate election page: every voter of a page
    //    (VoterSnapshotPerBlock) with the most targets (votes16), within
    //    MinerMaxLength.
    {
        use quip_protocol_runtime::configs::election::{
            MinerMaxLength, NposCompactSolution16, VoterSnapshotPerBlock,
        };
        use sp_runtime::PerU16;
        let voters = VoterSnapshotPerBlock::get() as usize;
        let solution = NposCompactSolution16 {
            votes16: vec![(0, [(0, PerU16::zero()); 15], 0); voters],
            ..Default::default()
        };
        assert!(
            solution.encoded_size() <= MinerMaxLength::get() as usize,
            "(n) the page fits MinerMaxLength"
        );
        cases.push((
            format!("election page, {voters} voters x 16 targets"),
            pallet_election_provider_multi_block::signed::Call::<Runtime>::submit_page {
                page: 0,
                maybe_solution: Some(Box::new(solution)),
            }
            .into(),
        ));
    }

    // 6a. F29 (mythos, claude_reviewer): the calls whose types bound a large
    //     argument, each at its bounds. A compute job at the mempool's
    //     bounds: MaxNodes nodes and fields, MaxEdges edges and couplings,
    //     a Bid for MaxBidMiners miners of all eight types, and a callback
    //     endpoint of 256 B.
    {
        use pallet_quantum_compute_mempool::types::{
            IsingParams, JobMode, MinerType, ResultDelivery, RewardResolution,
        };
        type Mempool = Runtime;
        let nodes = <Mempool as pallet_quantum_compute_mempool::Config>::MaxNodes::get();
        let edges = <Mempool as pallet_quantum_compute_mempool::Config>::MaxEdges::get();
        let miners = <Mempool as pallet_quantum_compute_mempool::Config>::MaxBidMiners::get();
        let call: RuntimeCall = pallet_quantum_compute_mempool::Call::<Runtime>::propose_job {
            spec_id: H256::zero(),
            ising_params: IsingParams {
                nodes: (0..nodes)
                    .collect::<Vec<u32>>()
                    .try_into()
                    .expect("MaxNodes"),
                edges: vec![(0u32, 1u32); edges as usize]
                    .try_into()
                    .expect("MaxEdges"),
                h_values: vec![0i32; nodes as usize].try_into().expect("MaxNodes"),
                j_values: vec![0i32; edges as usize].try_into().expect("MaxEdges"),
                max_energy_milli: None,
                min_diversity_milli: None,
                min_solutions: None,
            },
            reward: UNIT,
            mode: JobMode::Bid {
                miners: Some(
                    vec![quip_protocol_runtime::AccountId::new([3; 32]); miners as usize]
                        .try_into()
                        .expect("MaxBidMiners"),
                ),
                miner_types: Some(vec![MinerType::Cpu; 8].try_into().expect("eight types")),
            },
            resolution: RewardResolution::SingleBest,
            deadline_blocks: 100,
            block_wait: 1,
            delivery: ResultDelivery::Callback {
                endpoint: vec![0u8; 256].try_into().expect("256 B"),
            },
        }
        .into();
        cases.push((
            format!("propose_job at the mempool's bounds ({nodes} nodes, {edges} edges)"),
            call,
        ));
    }
    // 6b. revive's code calls at the blob and calldata bounds.
    cases.push((
        format!("revive upload_code at REVIVE_BLOB_BYTES ({REVIVE_BLOB_BYTES} B)"),
        pallet_revive::Call::<Runtime>::upload_code {
            code: vec![0u8; REVIVE_BLOB_BYTES as usize],
            storage_deposit_limit: UNIT,
        }
        .into(),
    ));
    cases.push((
        format!(
            "revive instantiate_with_code at REVIVE_BLOB_BYTES + REVIVE_CALLDATA_BYTES \
             ({REVIVE_BLOB_BYTES} + {REVIVE_CALLDATA_BYTES} B)"
        ),
        pallet_revive::Call::<Runtime>::instantiate_with_code {
            value: 0,
            weight_limit: frame_support::weights::Weight::zero(),
            storage_deposit_limit: UNIT,
            code: vec![0u8; REVIVE_BLOB_BYTES as usize],
            data: vec![0u8; REVIVE_CALLDATA_BYTES as usize],
            salt: Some([0u8; 32]),
        }
        .into(),
    ));
    // 6c. A validator's set_keys: the hybrid session keys (boxed) and their
    //     two proofs of possession, which have fixed sizes.
    {
        use quip_crypto_primitives::substrate::{ed25519_fndsa512, sr25519_fndsa512};
        use sp_core::proof_of_possession::ProofOfPossessionGenerator;
        let owner = account_id_from_public(&chain.attacker.public()).encode();
        let mut babe = sr25519_fndsa512::Pair::from_string("//Alice", None).expect("seed");
        let mut grandpa = ed25519_fndsa512::Pair::from_string("//Alice", None).expect("seed");
        let keys: quip_protocol_runtime::BoxedSessionKeys = quip_protocol_runtime::SessionKeys {
            babe: babe.public().into(),
            grandpa: grandpa.public().into(),
        }
        .into();
        let proof = (
            babe.generate_proof_of_possession(&owner),
            grandpa.generate_proof_of_possession(&owner),
        )
            .encode();
        cases.push((
            format!(
                "session set_keys, hybrid keys and proofs ({} B proof)",
                proof.len()
            ),
            pallet_session::Call::<Runtime>::set_keys { keys, proof }.into(),
        ));
    }

    // 6. The largest batch utility dispatches: batched_calls_limit() calls,
    //    MAX_POSSIBLE_ALLOCATION / 3 / size_of::<CachedCall<RuntimeCall>>() rounded up to
    //    CALL_ALIGN (1024), evaluated with the Wasm size (frame/utility
    //    lib.rs:143). Two rows: transfers, and the same count of calls with
    //    one remark filling Normal's length (the most a legitimate batch can
    //    carry).
    let calls_limit = (sp_core::MAX_POSSIBLE_ALLOCATION as u64
        / 3
        / CACHED_CALL_WASM_BYTES.div_ceil(1024)
        / 1024) as usize;
    let transfer: RuntimeCall = pallet_balances::Call::<Runtime>::transfer_keep_alive {
        dest: Address::Id(quip_protocol_runtime::AccountId::new([1; 32])),
        value: 1,
    }
    .into();
    // batched_calls_limit() calls are over the block's weight, so the
    // builder refuses them: what must decode is the largest batch it
    // includes. Transfers first.
    let transfers = |n: u32| -> RuntimeCall {
        pallet_utility::Call::<Runtime>::batch {
            calls: vec![transfer.clone().into(); n as usize],
        }
        .into()
    };
    let n = chain.largest_included_alone(&transfers, calls_limit as u32);
    // How many fit moves with the weights (the batch is weight-bound), so its
    // pin below is a formula over this count.
    let transfers_included = u64::from(n);
    let transfer_encoded = transfer.encoded_size() as u64;
    cases.push((
        format!(
            "utility::batch of transfers, the largest the builder includes ({n} of {calls_limit})"
        ),
        transfers(n),
    ));
    // Then k empty remarks and one remark that fills the rest of Normal's
    // charged length: each empty remark counts its slot and kept copy (243 B),
    // the remark its bytes twice (stable2612: in its `Vec<u8>` and in the copy
    // its outermost `CachedCall` keeps), so this is the most a batch can count
    // per encoded byte. The tail is the largest remark the builder includes
    // alone in a batch (its charged length fills Normal's), searched below
    // about half the decode limit so that every probe decodes; the empty
    // remarks then push the count past the Normal length up to the limit.
    let normal = quip_protocol_runtime::configs::NORMAL_BLOCK_LENGTH as usize;
    let with = |k: u32, r: usize| -> RuntimeCall {
        let mut calls = vec![remark(0); k as usize];
        calls.push(remark(r as u32));
        pallet_utility::Call::<Runtime>::batch {
            calls: calls.into_iter().map(Into::into).collect(),
        }
        .into()
    };
    let r = chain.largest_included_alone(&|r| with(0, r as usize), (normal / 2 + 16_384) as u32)
        as usize;
    assert!(
        !chain.included_alone(with(0, r + 1)),
        "(n) the filled batch's tail is the largest remark the builder includes in a batch"
    );
    let filled = |k: u32| -> RuntimeCall { with(k, r) };
    // At the SDK's 16 MiB limit the builder included such a batch of 10,920
    // empty remarks (D2 at 01b1cfa), counting 6,081,684 B. It is valid and
    // dispatches, but no real sender builds it -- two independent payloads
    // glued together, whose extra count is the very decode expansion the limit
    // bounds -- so at the runtime's limit it is bracketed rather than pinned
    // (mythos F33): k + 1 is refused by the pool and the builder at decode
    // (claude_reviewer F27), and what the largest k that decodes counts is
    // within one call slot of the limit. Since E3 the executive charges k's
    // counted 4 MiB against the 3.5 MiB Normal length, so the builder refuses
    // k too, for its charged length (ExhaustsResources).
    let k = chain.largest_decodable_in(&filled, 0, 10_920);
    let filled_r = |k: u32| -> u64 {
        match filled(k) {
            RuntimeCall::Utility(pallet_utility::Call::batch { calls }) => {
                match calls.last().map(|call| &**call) {
                    Some(RuntimeCall::System(frame_system::Call::remark { remark })) => {
                        remark.len() as u64
                    }
                    _ => unreachable!("the filled batch ends with its remark"),
                }
            }
            _ => unreachable!("the filled batch is a batch"),
        }
    };
    // k nested empty remarks and the tail remark: its slot, bytes and copy.
    let counted = u64::from(k) * NESTED_EMPTY_REMARK_COUNTED
        + NESTED_EMPTY_REMARK_COUNTED
        + remark_excess(u32::try_from(filled_r(k)).expect("fits"));
    assert_eq!(
        chain.apply_alone(filled(k)),
        Ok(Err(
            sp_runtime::transaction_validity::TransactionValidityError::Invalid(
                sp_runtime::transaction_validity::InvalidTransaction::ExhaustsResources
            )
        )),
        "(n) the largest filled batch that decodes ({k} empty remarks) is refused for its \
         charged length"
    );
    let refused = chain.apply_alone(filled(k + 1));
    let builder_trap = refused.expect_err("(n) the builder refuses k + 1 at decode");
    assert_decode_refusal(&builder_trap, "(n) at k + 1, the builder");
    assert!(
        counted <= u64::from(limit) && u64::from(limit) - counted < NESTED_EMPTY_REMARK_COUNTED,
        "(n) the filled batch at k = {k} counts {counted} B, within one nested empty remark of the limit"
    );
    println!(
        "(n) filled batch: {k} empty remarks + a {} B remark decode (counting {counted} B, \
         {} B under the limit) and are refused for their charged length; {} are refused at \
         decode",
        filled_r(k),
        u64::from(limit) - counted,
        k + 1
    );

    let mut needs: Vec<(String, u64)> = Vec::new();
    for (label, call) in cases {
        // The bare upgrade's code is one `Vec<u8>` and nothing else allocates,
        // so it counts its length. Nested in the pad's batch it would also
        // count its kept copy, twice the limit's worth, and not decode at all
        // (stable2612), so its need is read off the call.
        let need = match &call {
            RuntimeCall::System(frame_system::Call::apply_authorized_upgrade { code }) => {
                code.len() as u64
            }
            _ => counted_decode_bytes(&chain, t0, &call),
        };
        let len = chain.sign(call.clone(), 0).encode().len();
        let applied = chain.apply_alone(call.clone());
        // D4: for every row the builder includes, the executive charges what
        // the decode limit counts (the preamble counts nothing), or the
        // encoded length if that is more.
        if matches!(applied, Ok(Ok(_))) {
            let charged = chain.charged_len(&chain.sign(call.clone(), 0));
            assert_eq!(
                u64::from(charged),
                need.max(len as u64),
                "(n) {label}: charged max(encoded, counted)"
            );
        }
        let verdict = match applied {
            Ok(r) => format!("{r:?}"),
            Err(e) => format!("trap: {}", e.lines().next().unwrap_or("")),
        };
        println!(
            "(n) {label}: needs a decode limit of {need} B ({:.3} MiB); extrinsic {len} B; \
             builder alone: {verdict}",
            need as f64 / MIB as f64
        );
        needs.push((label, need));
    }
    // Pinned in case order (D2 at 01b1cfa; the upgrade routes and F29 rows at
    // D3c; the nested rows re-measured at stable2612, where a call nested
    // directly in the extrinsic's call keeps a copy of its encoding that the
    // decode counts). Each is what the decode limit counts for the call; the
    // extrinsic's own bytes are not counted. The bare upgrade's "builder
    // alone" verdict above is for its signed form, which is longer; the bare
    // form's inclusion is what `apply_bare_authorized` checks.
    // None depends on the limit, and each is under it.
    let pinned: [u64; 12] = [
        3_931_996, // Foundation upgrade proposal (code 1,965,762 B: the code and its kept copy)
        3_931_995, // the proposal through a proxy (F28; code 1,965,638 B)
        3_931_985, // bare apply_authorized_upgrade (F28): the most code an upgrade carries
        1_245_184, // eth_transact at its cap
        160_384,   // submit_proof, 32 x 5000
        65_536,    // store_program at MaxProgramSize
        74_992,    // election page, 1,100 voters x 16
        640_776,   // propose_job: 5000 x (4 + 4) + 50,000 x (8 + 4) + 16 x 32 + 8 + 256 (F29)
        1_048_576, // upload_code at REVIVE_BLOB_BYTES (F29)
        1_179_648, // instantiate_with_code at blob + calldata (F29)
        3_320,     // set_keys: a 1,462 B proof + the boxed SessionKeys (F29)
        // The largest batch of transfers the builder includes, each counting a 240-B slot
        // and its 36-B kept copy: weight-bound, so the count comes from the measurement
        // (6,218 at the SDK's placeholder decode weight, 5,176 at bench-bot 7be4441).
        transfers_included * (CACHED_CALL_WASM_BYTES + transfer_encoded),
    ];
    assert_eq!(
        transfer_encoded, 36,
        "a transfer_keep_alive call's encoding"
    );
    let measured: Vec<u64> = needs.iter().map(|(_, n)| *n).collect();
    assert_eq!(
        measured, pinned,
        "(n) a legitimate maximum's decode need moved"
    );
    let (worst, floor) = needs.iter().max_by_key(|(_, n)| *n).expect("cases");
    println!(
        "(n) the smallest decode limit at which every legitimate maximum decodes: {floor} B \
         ({:.3} MiB), set by {worst}; the runtime's is {limit} B",
        *floor as f64 / MIB as f64
    );
    assert!(
        *floor < u64::from(limit),
        "(n) every legitimate maximum decodes at the runtime's limit"
    );
}

// ---------------------------------------------------------------------------
// QUI-2790 D3c: the runtime upgrade end to end at the largest admitted size.
// ---------------------------------------------------------------------------

/// This runtime's Wasm as an upgrade `can_set_code` accepts: decompressed,
/// `spec_version` raised by one in its embedded `runtime_version` section (the
/// section the node reads a blob's version from, so the code is never run),
/// and compressed again. `padded` makes it any length.
fn bumped_compressed_runtime() -> Vec<u8> {
    use sp_maybe_compressed_blob::{compress_weakly, decompress, CODE_BLOB_BOMB_LIMIT};
    let wasm = decompress(WASM_BINARY.expect("wasm"), CODE_BLOB_BOMB_LIMIT).expect("decompresses");
    let mut version = quip_protocol_runtime::VERSION;
    version.spec_version += 1;
    let bumped = sp_version::embed::embed_runtime_version(&wasm, version).expect("embeds");
    compress_weakly(&bumped, CODE_BLOB_BOMB_LIMIT).expect("compresses")
}

/// `compressed` padded to exactly `len` bytes with a zstd skippable frame (the
/// magic 0x184D2A50, a 4-byte little-endian size, then that many bytes) after
/// its compressed frame. Every length check -- the extrinsic, the block, the
/// decode limit -- counts the padding as code, and zstd skips it, so the node
/// still reads the blob's version and decompresses the same Wasm.
fn padded(compressed: &[u8], len: usize) -> Vec<u8> {
    let pad = len
        .checked_sub(compressed.len() + 8)
        .expect("room for the skippable frame header");
    let mut blob = compressed.to_vec();
    blob.extend_from_slice(&0x184D_2A50u32.to_le_bytes());
    blob.extend_from_slice(&u32::try_from(pad).expect("fits").to_le_bytes());
    blob.resize(len, 0);
    blob
}

impl Chain {
    /// The pool's verdict on `xt`; panics if `validate_transaction` traps.
    fn pool_validity(
        &self,
        state: &mut TestExternalities,
        xt: &UncheckedExtrinsic,
    ) -> sp_runtime::transaction_validity::TransactionValidity {
        use sp_runtime::transaction_validity::{TransactionSource, TransactionValidity};
        let data = (TransactionSource::External, xt, self.genesis_hash).encode();
        let out = self
            .try_call(state, "TaggedTransactionQueue_validate_transaction", &data)
            .unwrap_or_else(|e| panic!("the pool traps: {e}"));
        TransactionValidity::decode(&mut &out[..]).expect("decodes")
    }

    /// Author block `number` on `parent` in `state` (the parent's post-state)
    /// from ready extrinsics: the timestamp, then each of `xts`, which must
    /// all be included; then `finalize_block`. Returns the block and the
    /// dispatch results in order.
    fn author_ready(
        &self,
        state: &mut TestExternalities,
        number: u32,
        parent: H256,
        xts: Vec<UncheckedExtrinsic>,
    ) -> (Block, Vec<sp_runtime::DispatchResult>) {
        let slot = u64::from(number);
        self.call(
            state,
            "Core_initialize_block",
            &self.header_at(number, parent, slot).encode(),
        );
        let mut body = vec![Self::timestamp(slot)];
        let (ts, _) = self.apply_in_transaction(state, &body[0], false);
        assert_eq!(ts, Ok(Ok(())), "timestamp");
        let mut dispatched = Vec::new();
        for xt in xts {
            let (r, _) = self.apply_in_transaction(state, &xt, false);
            dispatched.push(r.unwrap_or_else(|e| panic!("block {number}: not included: {e:?}")));
            body.push(xt);
        }
        let (out, _) = self.measured(state, "BlockBuilder_finalize_block", &[]);
        let header = Header::decode(&mut &out.expect("finalize")[..]).expect("header");
        (
            Block {
                header,
                extrinsics: body,
            },
            dispatched,
        )
    }
}

/// F39: `code` is a runtime the node can load and run, and the node takes it
/// for the upgrade. The executor decompresses it (through the zstd skippable
/// frame that pads it), compiles and instantiates it, and runs `Core_version`,
/// which returns the compiled `VERSION`: `sp_version::embed` rewrote only the
/// `runtime_version` custom section, not the constant. The node and
/// `can_set_code` read the version from that section, and it gives
/// `spec_version + 1`.
fn assert_runs_as_upgrade(chain: &Chain, code: &[u8], what: &str) {
    use sp_core::traits::ReadRuntimeVersion as _;
    let fetcher = WrappedRuntimeCode(code.into());
    let runtime = RuntimeCode {
        code_fetcher: &fetcher,
        heap_pages: None,
        hash: sp_io::hashing::blake2_256(code).to_vec(),
    };
    let mut state = chain.state();
    let (out, _) = chain.executor.call(
        &mut state.ext(),
        &runtime,
        "Core_version",
        &[],
        CallContext::Offchain,
    );
    let out = out.unwrap_or_else(|e| panic!("{what}: :code does not load and run: {e}"));
    let ran = sp_version::RuntimeVersion::decode(&mut &out[..]).expect("decodes");
    let version = quip_protocol_runtime::VERSION;
    assert_eq!(
        (ran.spec_name.clone(), ran.spec_version),
        (version.spec_name.clone(), version.spec_version),
        "{what}: :code runs, and its Core_version is the compiled VERSION"
    );
    let read = chain
        .executor
        .read_runtime_version(code, &mut state.ext())
        .unwrap_or_else(|e| panic!("{what}: the node cannot read :code's version: {e}"));
    let read = sp_version::RuntimeVersion::decode(&mut &read[..]).expect("decodes");
    assert_eq!(
        (read.spec_name, read.spec_version),
        (version.spec_name, version.spec_version + 1),
        "{what}: the node reads :code as the upgrade"
    );
}

/// The events in `state`, as the block that produced them left them.
fn events_in(state: &mut TestExternalities) -> Vec<quip_protocol_runtime::RuntimeEvent> {
    state.execute_with(|| {
        frame_system::Pallet::<Runtime>::read_events_no_consensus()
            .map(|record| record.event)
            .collect()
    })
}

/// `:code` in `state`.
fn code_in(state: &mut TestExternalities) -> Option<Vec<u8>> {
    state
        .execute_with(|| sp_io::storage::get(sp_core::storage::well_known_keys::CODE))
        .map(|code| code.to_vec())
}

/// QUI-2790 D3c: a runtime upgrade's code is still carried and stored at the
/// decode limit, by both routes and at the largest size the builder admits:
/// the pool accepts the extrinsic that carries the code, the author includes
/// it, and a peer imports the blocks, after which `:code` is the new code. The
/// claim is transport and storage (F45): the new code is this runtime under a
/// bumped version section, so no migration runs and no behaviour changes;
/// this is not a test of a transition between two runtime versions.
///
/// The code is this runtime's Wasm with `spec_version` raised by one (so
/// `can_set_code` accepts it), padded to the target length with a zstd
/// skippable frame. The target is what block 1 has left after its header
/// (frame_system counts the header into the block length; this one carries a
/// BABE secondary-plain pre-digest) and the timestamp. These sizes are what
/// the census measures in that block, not a usable maximum: a primary slot's
/// pre-digest is 840 B, and an epoch-change block's `NextEpochData` takes
/// 60,012 B before any extrinsic, so keep upgrade blobs at or under 3,801,088 B
/// (see `MAX_CALL_SIZE`). Each route first checks that the builder includes
/// the code at that size and refuses one byte more (`ExhaustsResources`), so
/// the size is the largest admitted, not just a large one. The pool validates
/// on an empty block with a digest-free header and admits slightly more (the
/// bare upgrade up to 3,932,050 B at D3c).
///
/// - Bare: `apply_authorized_upgrade(code)` with the code's hash authorized
///   (the motion that authorizes it is small and is not repeated here; the
///   authorization is written into genesis). One block.
/// - Foundation, one step: a member's `Foundation::propose(4,
///   dispatch_as_root(set_code(code)))` with six members (mainnet's shape),
///   included and imported in block 1; four ayes and `close` in block 2
///   decode the stored proposal and dispatch it. Since stable2612 the nested
///   proposal is charged about twice its code, so this route carries at most
///   `FOUNDATION_ONE_STEP_CODE_CEILING` (1,965,762 B), less than a real
///   runtime: the code is plain bytes, which `set_code` refuses, and real
///   upgrades take the two-step route
///   (`the_two_step_upgrade_carries_the_real_spec_bumped_blob`). The largest
///   `utility::batch([remark])` is pinned beside it (`BATCH_REMARK_CEILING`).
///
/// `apply_authorized_upgrade`, `dispatch_as_root` and `close` all return `Ok`
/// when the code is rejected, so each route asserts the events: for the bare
/// route `CodeUpdated` and no `RejectedInvalidAuthorizedUpgrade`; for the
/// Foundation route `Executed` with `Ok`, `RootDispatched` with the
/// refusal, and no `CodeUpdated`. Each import is held to the owner's rule (QUI-2790 D4, mythos F58):
/// the bare `apply_authorized_upgrade` block and the `close` block carry no
/// Foundation upgrade proposal, so they stay within 64 MiB
/// (`VM_BLOCK_RESIDENCY`); only the `propose` block, which carries the
/// Operational Foundation upgrade proposal, is judged on the floor (at most 75 %
/// of the runtime heap, 192 MiB of 256 MiB; the F42 exception).
///
/// The bare route's stored `:code` is then loaded and run (F39, [`assert_runs_as_upgrade`]):
/// the executor decompresses it through the padding, compiles and
/// instantiates it, and `Core_version` returns the compiled `VERSION` -- the
/// current `spec_version`, because the bump is only in the embedded section --
/// while the node's version read of the same code gives `spec_version + 1`.
/// Host-side decompress and compile cost for a truly large runtime (up to
/// `CODE_BLOB_BOMB_LIMIT` decompressed) is outside the decode limit and not
/// covered here.
#[test]
#[ignore = "QUI-2790 D3c upgrade end to end: slow (4 MB blocks), run manually"]
fn o_runtime_upgrade_end_to_end_at_the_largest_admitted_size() {
    use frame_support::dispatch::GetDispatchInfo as _;
    use quip_protocol_runtime::{AccountId, RuntimeEvent, RuntimeOrigin};
    use sp_runtime::transaction_validity::{InvalidTransaction, TransactionValidityError};
    let mut chain = Chain::new();
    let op = quip_protocol_runtime::configs::OPERATIONAL_BLOCK_LENGTH as usize;
    // What block 1 holds before the upgrade: the header (frame_system counts
    // its encoded size into the block length) and the timestamp. The pool
    // validates on an empty block with a digest-free header, so it admits a
    // little more than the builder includes; the builder's is the bound.
    let used = {
        let mut state = chain.state();
        chain.call(
            &mut state,
            "Core_initialize_block",
            &chain.header(1).encode(),
        );
        let (ts, _) = chain.apply_in_transaction(&mut state, &Chain::timestamp(1), false);
        assert_eq!(ts, Ok(Ok(())), "timestamp");
        state.execute_with(|| frame_system::Pallet::<Runtime>::block_size()) as usize
    };
    let exhausts: ApplyExtrinsicResult = Err(TransactionValidityError::Invalid(
        InvalidTransaction::ExhaustsResources,
    ));
    let floor = HEAP_MIB * 0.75;
    let line = quip_protocol_runtime::configs::VM_BLOCK_RESIDENCY as f64 / MIB as f64;
    let compressed = bumped_compressed_runtime();
    // The node reads the padded blob's version: the new spec_version, this
    // network's spec_name.
    {
        use sp_core::traits::ReadRuntimeVersion as _;
        println!(
            "(o) upgrade code: the shipped Wasm {} B, spec-bumped and recompressed {} B",
            WASM_BINARY.expect("wasm").len(),
            compressed.len()
        );
        let blob = padded(&compressed, compressed.len() + 8 + 1000);
        let read = chain
            .executor
            .read_runtime_version(&blob, &mut chain.state().ext())
            .expect("the node reads the padded blob's version");
        let read = sp_version::RuntimeVersion::decode(&mut &read[..]).expect("decodes");
        assert_eq!(read.spec_name, quip_protocol_runtime::VERSION.spec_name);
        assert_eq!(
            read.spec_version,
            quip_protocol_runtime::VERSION.spec_version + 1
        );
    }
    let base = chain.genesis.clone();

    // Bare route.
    let bare = |code: Vec<u8>| -> UncheckedExtrinsic {
        generic::UncheckedExtrinsic::new_bare(
            frame_system::Call::<Runtime>::apply_authorized_upgrade { code }.into(),
        )
        .into()
    };
    let q0 = 3_800_000;
    let q = q0 + op - used - bare(vec![0; q0]).encode().len();
    assert_eq!(
        chain.apply_bare_authorized(padded(&compressed, q)),
        Ok(Ok(Ok(()))),
        "(o) bare: the largest is included"
    );
    assert_eq!(
        chain.apply_bare_authorized(padded(&compressed, q + 1)),
        Ok(exhausts),
        "(o) bare: one byte over the largest is refused"
    );
    assert_eq!(q, 3_931_985, "(o) bare: census n's largest bare upgrade");
    let code = padded(&compressed, q);
    let mut genesis = chain.state();
    genesis.execute_with(|| {
        let hash = <Runtime as frame_system::Config>::Hashing::hash(&code);
        frame_system::Pallet::<Runtime>::do_authorize_upgrade(hash, true);
    });
    chain.genesis = snapshot(&mut genesis);
    let xt = bare(code.clone());
    assert_eq!(
        xt.encode().len() + used,
        op,
        "(o) bare: fills the Operational length"
    );
    let validity = chain.pool_validity(&mut chain.state(), &xt);
    assert!(
        validity.is_ok(),
        "(o) bare: the pool accepts it: {validity:?}"
    );
    let (block, dispatched) =
        chain.author_ready(&mut chain.state(), 1, chain.genesis_hash, vec![xt]);
    assert_eq!(dispatched, vec![Ok(())], "(o) bare: included");
    let mut peer = chain.state();
    let (imported, heap) = chain.measured(&mut peer, "Core_execute_block", &block.encode());
    imported.unwrap_or_else(|e| panic!("(o) bare: the peer imports the block: {e}"));
    println!(
        "(o) bare apply_authorized_upgrade, code {q} B: imports, high-water {:.3} MiB",
        mib(heap)
    );
    assert!(
        mib(heap) <= line,
        "(o) bare: {:.3} MiB is over the {line:.1} MiB non-VM line (VM_BLOCK_RESIDENCY)",
        mib(heap)
    );
    let events = events_in(&mut peer);
    assert!(
        !events.iter().any(|e| matches!(
            e,
            RuntimeEvent::System(frame_system::Event::RejectedInvalidAuthorizedUpgrade { .. })
        )),
        "(o) bare: the upgrade is not rejected: {events:?}"
    );
    assert!(
        events.iter().any(|event| matches!(
            event,
            RuntimeEvent::System(frame_system::Event::CodeUpdated { .. })
        )),
        "(o) bare: CodeUpdated"
    );
    assert_eq!(
        code_in(&mut peer),
        Some(code.clone()),
        "(o) bare: :code is the new code"
    );
    assert_runs_as_upgrade(&chain, &code, "(o) bare");

    // Foundation route. Six members, the proposer (the attacker account) and
    // three funded voters among them.
    let voters: Vec<HybridPair> = (1u8..=3)
        .map(|i| HybridPair::from_seed_slice(&[0xC0 + i; 32]).expect("valid seed"))
        .collect();
    let proposer = account_id_from_public(&chain.attacker.public());
    let mut members: Vec<AccountId> = voters
        .iter()
        .map(|pair| account_id_from_public(&pair.public()))
        .chain((4u8..=5).map(|i| AccountId::new([i; 32])))
        .chain([proposer.clone()])
        .collect();
    members.sort();
    chain.genesis = base;
    let mut genesis = chain.state();
    genesis.execute_with(|| {
        for pair in &voters {
            pallet_balances::Pallet::<Runtime>::force_set_balance(
                RuntimeOrigin::root(),
                Address::Id(account_id_from_public(&pair.public())),
                1_000 * UNIT,
            )
            .expect("funds");
        }
        quip_protocol_runtime::FoundationMembership::reset_members(RuntimeOrigin::root(), members)
            .expect("seats");
    });
    chain.genesis = snapshot(&mut genesis);
    let proposal = |code: Vec<u8>| -> RuntimeCall {
        pallet_validator_admission::Call::<Runtime>::dispatch_as_root {
            call: Box::new(frame_system::Call::<Runtime>::set_code { code }.into()),
        }
        .into()
    };
    let propose = |code: Vec<u8>| -> RuntimeCall {
        let proposal = proposal(code);
        pallet_collective::Call::<Runtime, pallet_collective::Instance1>::propose {
            threshold: 4,
            length_bound: proposal.encoded_size() as u32,
            proposal: Box::new(proposal.into()),
        }
        .into()
    };
    // stable2612 (#14309): the proposal is a nested `CachedCall`, which keeps
    // a copy of its encoding that the decode and the charged length count, so
    // the one-step route is charged about twice its code and carries half of
    // what it did (3,930,279 B at a390439). The real spec-bumped blob no
    // longer fits it; real upgrades take the two-step route, which
    // `the_two_step_upgrade_carries_the_real_spec_bumped_blob` pins (owner
    // decision 2026-12-26). The code here is the largest the builder includes,
    // as plain bytes: no real runtime blob is that small.
    let p = FOUNDATION_ONE_STEP_CODE_CEILING;
    assert_eq!(
        chain.apply_alone(propose(vec![0; p])),
        Ok(Ok(Ok(()))),
        "(o) Foundation: the largest is included"
    );
    assert_eq!(
        chain.apply_alone(propose(vec![0; p + 1])),
        Ok(exhausts),
        "(o) Foundation: one byte over the largest is refused"
    );
    let code = vec![0u8; p];
    let xt = chain.sign(propose(code.clone()), 0);
    assert_eq!(
        chain.charged_len(&xt) as usize + used,
        op,
        "(o) Foundation: its charged length fills the Operational length"
    );
    let validity = chain.pool_validity(&mut chain.state(), &xt);
    assert!(
        validity.is_ok(),
        "(o) Foundation: the pool accepts it: {validity:?}"
    );
    let mut author = chain.state();
    let (block1, dispatched) = chain.author_ready(&mut author, 1, chain.genesis_hash, vec![xt]);
    assert_eq!(dispatched, vec![Ok(())], "(o) Foundation: propose included");
    let mut peer = chain.state();
    let (imported, heap) = chain.measured(&mut peer, "Core_execute_block", &block1.encode());
    imported.unwrap_or_else(|e| panic!("(o) Foundation: the peer imports block 1: {e}"));
    println!(
        "(o) Foundation propose, code {p} B: imports, high-water {:.3} MiB",
        mib(heap)
    );
    assert!(
        mib(heap) <= floor,
        "(o) Foundation block 1: {:.3} MiB leaves less than 25 % free",
        mib(heap)
    );
    let hash = pallet_collective::Pallet::<Runtime, pallet_collective::Instance1>::proposal_hash(
        &proposal(code.clone()),
        4,
    );
    assert!(events_in(&mut peer).iter().any(|e| matches!(
        e,
        RuntimeEvent::Foundation(pallet_collective::Event::Proposed { proposal_hash, .. })
            if proposal_hash == &hash
    )));
    // Block 2: four ayes (the proposer's is not implied), then close, which
    // decodes the stored proposal and dispatches it. The bytes are not a
    // runtime, so `set_code` refuses them: `dispatch_as_root` returns `Ok`
    // and reports the refusal in `RootDispatched`.
    let mut sign_state = chain.state();
    let mut vote = |approve_by: &HybridPair, nonce: Nonce| -> UncheckedExtrinsic {
        let call = pallet_collective::Call::<Runtime, pallet_collective::Instance1>::vote {
            proposal: hash,
            index: 0,
            approve: true,
        }
        .into();
        chain.sign_by(&mut sign_state, approve_by, call, nonce)
    };
    let mut xts = vec![vote(&chain.attacker, 1)];
    xts.extend(voters.iter().map(|pair| vote(pair, 0)));
    let close: RuntimeCall =
        pallet_collective::Call::<Runtime, pallet_collective::Instance1>::close {
            proposal_hash: hash,
            index: 0,
            proposal_weight_bound: proposal(code.clone()).get_dispatch_info().call_weight,
            length_bound: proposal(code.clone()).encoded_size() as u32,
        }
        .into();
    xts.push(chain.sign_by(&mut sign_state, &chain.attacker, close, 2));
    let (block2, dispatched) = chain.author_ready(&mut author, 2, block1.header.hash(), xts);
    assert_eq!(
        dispatched,
        vec![Ok(()); 5],
        "(o) Foundation: four ayes and close included"
    );
    let (imported, heap) = chain.measured(&mut peer, "Core_execute_block", &block2.encode());
    imported.unwrap_or_else(|e| panic!("(o) Foundation: the peer imports block 2: {e}"));
    println!(
        "(o) Foundation close (dispatches set_code, code {p} B): imports, high-water {:.3} MiB",
        mib(heap)
    );
    assert!(
        mib(heap) <= line,
        "(o) Foundation block 2 (close): {:.3} MiB is over the {line:.1} MiB non-VM line (VM_BLOCK_RESIDENCY)",
        mib(heap)
    );
    let events = events_in(&mut peer);
    assert!(
        events.iter().any(|e| matches!(
            e,
            RuntimeEvent::Foundation(pallet_collective::Event::Executed { result: Ok(()), .. })
        )),
        "(o) Foundation: the motion executes"
    );
    assert!(
        events.iter().any(|e| matches!(
            e,
            RuntimeEvent::ValidatorAdmission(pallet_validator_admission::Event::RootDispatched {
                result: Err(_)
            })
        )),
        "(o) Foundation: set_code is dispatched as Root and refuses the bytes"
    );
    assert!(
        !events.iter().any(|event| matches!(
            event,
            RuntimeEvent::System(frame_system::Event::CodeUpdated { .. })
        )),
        "(o) Foundation: no code update"
    );

    // utility::batch([remark]) carries half of what it did too: the largest
    // remark the builder includes (3,668,141 B at a390439), and one more byte
    // is refused for its charged length.
    let batch = |n: usize| -> RuntimeCall {
        pallet_utility::Call::<Runtime>::batch {
            calls: vec![RuntimeCall::from(frame_system::Call::<Runtime>::remark {
                remark: vec![0u8; n],
            })
            .into()],
        }
        .into()
    };
    let n = BATCH_REMARK_CEILING;
    assert!(
        matches!(chain.apply_alone(batch(n)), Ok(Ok(_))),
        "(o) batch([remark]): the largest is included"
    );
    assert_eq!(
        chain.apply_alone(batch(n + 1)),
        Ok(exhausts),
        "(o) batch([remark]): one byte over the largest is refused"
    );
    println!("(o) batch([remark]): the largest remark included is {n} B");
}

/// The largest code the one-step Foundation route carries,
/// `propose(4, dispatch_as_root(set_code(code)))`, alone in block 1 (census
/// (o), stable2612): its charged length, about twice the code, fills the
/// Operational length. It was 3,930,279 B before stable2612 (a390439).
const FOUNDATION_ONE_STEP_CODE_CEILING: usize = 1_965_762;

/// The largest remark a signed `utility::batch([remark])` carries alone in
/// block 1 (census (o), stable2612): its charged length fills the Normal
/// length. It was 3,668,141 B before stable2612 (a390439).
const BATCH_REMARK_CEILING: usize = 1_834_803;

/// The supported upgrade route, end to end with the real spec-bumped blob
/// (owner decision 2026-12-26): a Foundation motion
/// `dispatch_as_root(authorize_upgrade(hash))` (four ayes of six, then
/// `close`), then the code itself as a bare `apply_authorized_upgrade`, which
/// the pool accepts and the builder applies; `:code` is the blob afterwards.
/// The same blob through the one-step route is refused at decode: under
/// stable2612 the nested proposal counts its kept copy, so its code counts
/// twice. A later SDK that lifts that shows up here.
#[test]
fn the_two_step_upgrade_carries_the_real_spec_bumped_blob() {
    use frame_support::dispatch::GetDispatchInfo as _;
    use quip_protocol_runtime::{AccountId, RuntimeEvent, RuntimeOrigin};
    let mut chain = Chain::new();
    let code = bumped_compressed_runtime();
    let code_hash = <Runtime as frame_system::Config>::Hashing::hash(&code);
    let voters: Vec<HybridPair> = (1u8..=3)
        .map(|i| HybridPair::from_seed_slice(&[0xC0 + i; 32]).expect("valid seed"))
        .collect();
    let proposer = account_id_from_public(&chain.attacker.public());
    let mut members: Vec<AccountId> = voters
        .iter()
        .map(|pair| account_id_from_public(&pair.public()))
        .chain((4u8..=5).map(|i| AccountId::new([i; 32])))
        .chain([proposer])
        .collect();
    members.sort();
    let mut genesis = chain.state();
    genesis.execute_with(|| {
        for pair in &voters {
            pallet_balances::Pallet::<Runtime>::force_set_balance(
                RuntimeOrigin::root(),
                Address::Id(account_id_from_public(&pair.public())),
                1_000 * UNIT,
            )
            .expect("funds");
        }
        quip_protocol_runtime::FoundationMembership::reset_members(RuntimeOrigin::root(), members)
            .expect("seats");
    });
    chain.genesis = snapshot(&mut genesis);
    let motion = |call: RuntimeCall| -> (RuntimeCall, RuntimeCall) {
        let proposal: RuntimeCall = pallet_validator_admission::Call::<Runtime>::dispatch_as_root {
            call: Box::new(call),
        }
        .into();
        let propose = pallet_collective::Call::<Runtime, pallet_collective::Instance1>::propose {
            threshold: 4,
            length_bound: proposal.encoded_size() as u32,
            proposal: Box::new(proposal.clone().into()),
        }
        .into();
        (proposal, propose)
    };

    // The one-step route refuses the blob at decode, in the pool and the builder.
    let (_, one_step) =
        motion(frame_system::Call::<Runtime>::set_code { code: code.clone() }.into());
    let one_step = chain.sign(one_step, 0);
    let trap = chain
        .pool_trap(&one_step)
        .expect("the pool refuses the one-step blob at decode");
    assert_decode_refusal(&trap, "the one-step route, the pool");
    let mut state = chain.state();
    chain.call(
        &mut state,
        "Core_initialize_block",
        &chain.header(1).encode(),
    );
    let (ts, _) = chain.apply_in_transaction(&mut state, &Chain::timestamp(1), false);
    assert_eq!(ts, Ok(Ok(())), "timestamp");
    let trap = chain
        .try_call(
            &mut state,
            "BlockBuilder_apply_extrinsic",
            &one_step.encode(),
        )
        .expect_err("the builder refuses the one-step blob at decode");
    assert_decode_refusal(&trap, "the one-step route, the builder");

    // Block 1: the motion to authorize the code's hash.
    let (proposal, propose) =
        motion(frame_system::Call::<Runtime>::authorize_upgrade { code_hash }.into());
    let hash = pallet_collective::Pallet::<Runtime, pallet_collective::Instance1>::proposal_hash(
        &proposal, 4,
    );
    let mut author = chain.state();
    let mut sign_state = chain.state();
    let propose = chain.sign_by(&mut sign_state, &chain.attacker, propose, 0);
    let (block1, dispatched) =
        chain.author_ready(&mut author, 1, chain.genesis_hash, vec![propose]);
    assert_eq!(dispatched, vec![Ok(())], "propose included");
    // Block 2: four ayes and close, which authorizes the hash.
    let mut vote = |approve_by: &HybridPair, nonce: Nonce| -> UncheckedExtrinsic {
        let call = pallet_collective::Call::<Runtime, pallet_collective::Instance1>::vote {
            proposal: hash,
            index: 0,
            approve: true,
        }
        .into();
        chain.sign_by(&mut sign_state, approve_by, call, nonce)
    };
    let mut xts = vec![vote(&chain.attacker, 1)];
    xts.extend(voters.iter().map(|pair| vote(pair, 0)));
    let close: RuntimeCall =
        pallet_collective::Call::<Runtime, pallet_collective::Instance1>::close {
            proposal_hash: hash,
            index: 0,
            proposal_weight_bound: proposal.get_dispatch_info().call_weight,
            length_bound: proposal.encoded_size() as u32,
        }
        .into();
    xts.push(chain.sign_by(&mut sign_state, &chain.attacker, close, 2));
    let (block2, dispatched) = chain.author_ready(&mut author, 2, block1.header.hash(), xts);
    assert_eq!(dispatched, vec![Ok(()); 5], "four ayes and close included");
    let events = events_in(&mut author);
    assert!(
        events.iter().any(|e| matches!(
            e,
            RuntimeEvent::System(frame_system::Event::UpgradeAuthorized { code_hash: h, .. })
                if *h == code_hash
        )),
        "the motion authorizes the code's hash: {events:?}"
    );
    // Block 3: the code as a bare apply_authorized_upgrade, which the pool
    // accepts on the post-close state and the builder applies.
    let apply: UncheckedExtrinsic = generic::UncheckedExtrinsic::new_bare(
        frame_system::Call::<Runtime>::apply_authorized_upgrade { code: code.clone() }.into(),
    )
    .into();
    let data = (
        sp_runtime::transaction_validity::TransactionSource::External,
        &apply,
        block2.header.hash(),
    )
        .encode();
    author.execute_with(sp_io::storage::start_transaction);
    let out = chain
        .try_call(
            &mut author,
            "TaggedTransactionQueue_validate_transaction",
            &data,
        )
        .expect("the pool decodes the bare upgrade");
    author.execute_with(sp_io::storage::rollback_transaction);
    let validity = sp_runtime::transaction_validity::TransactionValidity::decode(&mut &out[..])
        .expect("decodes");
    assert!(
        validity.is_ok(),
        "the pool accepts the bare upgrade: {validity:?}"
    );
    let (block3, dispatched) =
        chain.author_ready(&mut author, 3, block2.header.hash(), vec![apply]);
    assert_eq!(
        dispatched,
        vec![Ok(())],
        "apply_authorized_upgrade included"
    );
    let mut peer = chain.state();
    for block in [&block1, &block2, &block3] {
        let (imported, _) = chain.measured(&mut peer, "Core_execute_block", &block.encode());
        imported.unwrap_or_else(|e| panic!("the peer imports block {}: {e}", block.header.number));
    }
    let events = events_in(&mut peer);
    assert!(
        !events.iter().any(|e| matches!(
            e,
            RuntimeEvent::System(frame_system::Event::RejectedInvalidAuthorizedUpgrade { .. })
        )),
        "the upgrade is not rejected: {events:?}"
    );
    assert!(
        events.iter().any(|e| matches!(
            e,
            RuntimeEvent::System(frame_system::Event::CodeUpdated { .. })
        )),
        "CodeUpdated"
    );
    assert_eq!(code_in(&mut peer), Some(code.clone()), ":code is the blob");
    assert_runs_as_upgrade(&chain, &code, "the two-step upgrade");
}

// ---------------------------------------------------------------------------
// (p) Family proofs: the Wasm heap of `submit_proof` on a family topology
// (architect decision on claude_reviewer's F-L1, before step B). main's family
// path regenerates the instance in dispatch, and 257911a builds the W1-004
// canonicalizer over it, so neither shows in (f)'s plain-topology baseline.
// One row per weight class, on the benchmarks' worst-case fixture under the
// runtime bounds (5,000 nodes, 50,000 edges): ice (ice-glass on the lattice
// with the most edges), routing (two-commodity routing), square (polariton
// with the largest side and the most charge pairs). Each class submits an
// accepted proof of `MaxSolutions` distinct witnesses; for the square class
// that is the uncharged descriptor on the same graph, because no salt of the
// 256 tried gives the charged one an instance, plus a skipped-nonce row for its costliest
// refusal. Each row measures the author's heap for the extrinsic and the
// importer's net heap for the block.
// ---------------------------------------------------------------------------

mod family_census {
    use super::*;
    use quantum_validation::{
        derive_nonce,
        families::{
            instance_canonicalizer, zephyr_lattice, AdvertisedLimits, FamilyChallenge, Instance,
            CONTRACTS,
        },
        AllowedValueSpec, MilliValue, MILLI_SCALE,
    };

    type QuantumPow = pallet_quantum_pow::Pallet<Runtime>;
    type Descriptor = pallet_quantum_pow::types::FamilyDescriptor;
    const SCALE: MilliValue = MILLI_SCALE as MilliValue;

    fn bounded<T, S: Get<u32>>(items: Vec<T>) -> BoundedVec<T, S> {
        items.try_into().ok().expect("fits the runtime bounds")
    }

    fn set<S: Get<u32>>(values: &[MilliValue]) -> AllowedValueSpec<BoundedVec<MilliValue, S>> {
        AllowedValueSpec::Set(bounded(values.to_vec()))
    }

    /// The canonical parameter encoding: the format byte, then every field as
    /// `tag` (u16 LE), payload length (u32 LE), payload (as the benchmarks).
    fn params(fields: &[(u16, &[u8])]) -> Vec<u8> {
        let mut out = vec![0x01];
        for (tag, payload) in fields {
            out.extend_from_slice(&tag.to_le_bytes());
            out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            out.extend_from_slice(payload);
        }
        out
    }

    fn descriptor(family_id: &[u8], params: Vec<u8>) -> Descriptor {
        Descriptor {
            family_id: bounded(family_id.to_vec()),
            revision: 1,
            params: bounded(params),
        }
    }

    fn ice_glass(m: u16, t: u8) -> Descriptor {
        descriptor(
            b"quip/ice-glass",
            params(&[(1, &m.to_le_bytes()), (2, &[t]), (3, &200u16.to_le_bytes())]),
        )
    }

    fn routing(m: u16, t: u8) -> Descriptor {
        descriptor(
            b"quip/two-commodity-routing",
            params(&[(1, &m.to_le_bytes()), (2, &[t]), (3, &16u16.to_le_bytes())]),
        )
    }

    fn polariton(m: u16, t: u8, side: u16, pairs: u16) -> Descriptor {
        descriptor(
            b"quip/polariton-static",
            params(&[
                (1, &m.to_le_bytes()),
                (2, &[t]),
                (3, &side.to_le_bytes()),
                (4, &pairs.to_le_bytes()),
            ]),
        )
    }

    fn limits() -> AdvertisedLimits {
        AdvertisedLimits {
            max_nodes: u64::from(<Runtime as pallet_quantum_pow::Config>::MaxNodes::get()),
            max_edges: u64::from(<Runtime as pallet_quantum_pow::Config>::MaxEdges::get()),
            max_degree: 0,
        }
    }

    fn admit<'a>(
        d: &'a Descriptor,
        nodes: &[u32],
        edges: &[(u32, u32)],
    ) -> Option<FamilyChallenge<'a>> {
        FamilyChallenge::admit(
            CONTRACTS,
            &d.family_id,
            d.revision,
            &d.params,
            nodes,
            edges,
            &limits(),
        )
        .ok()
    }

    type Lattice = (u16, u8, Vec<u32>, Vec<(u32, u32)>);

    /// Every full Zephyr lattice within the runtime bounds, most edges first.
    fn lattices() -> Vec<Lattice> {
        let min_nodes = u64::from(<Runtime as pallet_quantum_pow::Config>::MinNodes::get());
        let max_nodes = u64::from(<Runtime as pallet_quantum_pow::Config>::MaxNodes::get());
        let max_edges = <Runtime as pallet_quantum_pow::Config>::MaxEdges::get() as usize;
        let mut out = Vec::new();
        for t in 1..=8u8 {
            for m in 1..=32u16 {
                let count = 4 * u64::from(t) * u64::from(m) * (2 * u64::from(m) + 1);
                if count > max_nodes {
                    break;
                }
                if count < min_nodes {
                    continue;
                }
                if let Some((nodes, edges)) = zephyr_lattice(m, t) {
                    if edges.len() <= max_edges {
                        out.push((m, t, nodes, edges));
                    }
                }
            }
        }
        out.sort_by_key(|lattice| core::cmp::Reverse(lattice.3.len()));
        out
    }

    /// The benchmarks' worst-case fixture of each weight class, with the
    /// uncharged descriptor on the same graph for the square class (its
    /// accept path when no salt gives the charged one an instance, as in the
    /// square benchmark).
    struct Fixture {
        class: &'static str,
        descriptor: Descriptor,
        nodes: Vec<u32>,
        edges: Vec<(u32, u32)>,
        uncharged: Option<Descriptor>,
    }

    fn fixtures() -> Vec<Fixture> {
        let lattices = lattices();
        let fixture = |class, d: Descriptor, n: &Vec<u32>, e: &Vec<(u32, u32)>, u| Fixture {
            class,
            descriptor: d,
            nodes: n.clone(),
            edges: e.clone(),
            uncharged: u,
        };
        let ice = lattices
            .iter()
            .find_map(|(m, t, n, e)| {
                let d = ice_glass(*m, *t);
                admit(&d, n, e)
                    .is_some()
                    .then(|| fixture("ice", d.clone(), n, e, None))
            })
            .expect("an ice-glass lattice admits");
        let route = lattices
            .iter()
            .find_map(|(m, t, n, e)| {
                let d = routing(*m, *t);
                admit(&d, n, e)
                    .is_some()
                    .then(|| fixture("routing", d.clone(), n, e, None))
            })
            .expect("a two-commodity routing lattice admits");
        let mut by_width: Vec<_> = lattices.iter().collect();
        by_width.sort_by_key(|lattice| core::cmp::Reverse((lattice.0, lattice.1)));
        let square = by_width
            .iter()
            .find_map(|(m, t, n, e)| {
                (2..=64u16).rev().find_map(|side| {
                    let interior = u32::from(side.saturating_sub(2)).pow(2);
                    let pairs = u16::try_from(interior / 2).unwrap_or(u16::MAX).min(2048);
                    let d = polariton(*m, *t, side, pairs);
                    admit(&d, n, e).is_some().then(|| {
                        let uncharged = polariton(*m, *t, side, 0);
                        fixture("square", d.clone(), n, e, Some(uncharged))
                    })
                })
            })
            .expect("a polariton lattice admits");
        vec![ice, route, square]
    }

    /// Whether `result` is the dispatch error `expected` of pallet-quantum-pow
    /// (by pallet index and error bytes; the decoded result has no message).
    fn is_pow_error(
        result: &ApplyExtrinsicResult,
        expected: pallet_quantum_pow::Error<Runtime>,
    ) -> bool {
        let sp_runtime::DispatchError::Module(want) = sp_runtime::DispatchError::from(expected)
        else {
            return false;
        };
        matches!(
            result,
            Ok(Err(sp_runtime::DispatchError::Module(got)))
                if got.index == want.index && got.error == want.error
        )
    }

    /// Register the family topology, mineable with an easy threshold (one
    /// answer: every submitted witness is still decoded, verified, given an
    /// energy and canonicalized, while the diverse selection runs on one row),
    /// register the miner, and return the seeded state, the topology hash, and
    /// the first salt whose block-1 nonce gives an instance or, with
    /// `want_skip`, a skipped nonce.
    fn seed(
        chain: &Chain,
        d: &Descriptor,
        nodes: &[u32],
        edges: &[(u32, u32)],
        want_skip: bool,
    ) -> Option<(Storage, H256, [u8; 32], Option<Instance>)> {
        use quip_protocol_runtime::RuntimeOrigin;
        let mut ext = TestExternalities::new(chain.genesis.clone());
        let miner = account_id_from_public(&chain.attacker.public());
        let found = ext.execute_with(|| {
            assert!(QuantumPow::register_topology(
                RuntimeOrigin::root(),
                bounded(nodes.to_vec()),
                bounded(edges.to_vec()),
                set(&[0]),
                set(&[-SCALE, SCALE]),
                set(&[-SCALE, SCALE]),
                Some(d.clone()),
            )
            .is_ok());
            let hash = pallet_quantum_pow::RegisteredTopologies::<Runtime>::iter_keys()
                .find(|hash| {
                    pallet_quantum_pow::RegisteredTopologies::<Runtime>::get(hash)
                        .is_some_and(|meta| meta.family.as_ref() == Some(d))
                })
                .expect("the family topology is registered");
            assert!(QuantumPow::set_topology_energy_band(
                RuntimeOrigin::root(),
                hash,
                pallet_quantum_pow::difficulty::EnergyBand {
                    hard_milli: -2_000_000,
                    easy_milli: -1_000_000,
                },
            )
            .is_ok());
            pallet_quantum_pow::Difficulties::<Runtime>::insert(
                hash,
                pallet_quantum_pow::types::DifficultyConfig {
                    min_solutions: 1,
                    max_energy_milli: i64::MAX,
                    min_diversity_milli: 0,
                },
            );
            pallet_quantum_pow::MineableTopologies::<Runtime>::insert(hash, ());
            assert!(QuantumPow::register_miner(RuntimeOrigin::signed(miner.clone())).is_ok());
            // The nonce `submit_proof` derives in block 1: block 1's
            // `on_initialize` seeds `LastProofBlockHash` with its parent, the
            // genesis hash the census authors on.
            let seed_hash = chain.genesis_hash.0;
            let miner_bytes = QuantumPow::account_to_bytes(&miner);
            let challenge = admit(d, nodes, edges).expect("admitted");
            (0u8..=255).find_map(|counter| {
                let mut salt = [0u8; 32];
                salt[0] = counter;
                let nonce = derive_nonce(&seed_hash, &miner_bytes, &salt);
                match (challenge.regenerate(nonce.to_big_endian()), want_skip) {
                    (Ok(instance), false) => Some((hash, salt, Some(instance))),
                    (Err(quantum_validation::families::FamilyError::Skipped(_)), true) => {
                        Some((hash, salt, None))
                    }
                    _ => None,
                }
            })
        });
        let (hash, salt, instance) = found?;
        Some((snapshot(&mut ext), hash, salt, instance))
    }

    /// The side and the dense position of each link of a square-lattice
    /// instance, from its metadata region: a section count (u16 LE), then per
    /// section the kind (u16 LE), the payload length (u32 LE) and the payload.
    /// Kind 4 (charges) starts with the side (u16 LE); kind 5 (incidence) is
    /// the window origin (two u16 LE), then one u32 LE position per link.
    /// `None` for an instance without both sections.
    fn square_links(instance: &Instance) -> Option<(u16, Vec<u32>)> {
        let md = instance.metadata();
        let u16_at = |at: usize| Some(u16::from_le_bytes(md.get(at..at + 2)?.try_into().ok()?));
        let u32_at = |at: usize| Some(u32::from_le_bytes(md.get(at..at + 4)?.try_into().ok()?));
        let (mut side, mut positions) = (None, None);
        let mut at = 2;
        for _ in 0..u16_at(0)? {
            let (kind, len) = (u16_at(at)?, u32_at(at + 2)? as usize);
            let payload = md.get(at + 6..at + 6 + len)?;
            match kind {
                4 => side = Some(u16::from_le_bytes(payload.get(..2)?.try_into().ok()?)),
                5 => {
                    positions = Some(
                        payload
                            .get(4..)?
                            .chunks_exact(4)
                            .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                            .collect(),
                    )
                }
                _ => {}
            }
            at += 6 + len;
        }
        Some((side?, positions?))
    }

    /// Line flips of all-up on a square-lattice instance. The open lattice of
    /// side `L` has `(L + 1)^2` vertices, `y * (L + 1) + x`; each vertex owns a
    /// `+x` link when `x < L` and a `+y` link when `y < L`, `+x` first, and spin
    /// +1 points along the axis. On the uncharged polariton every interior
    /// label is 0, and all-up meets it: an interior vertex has one arrow in and
    /// one out on each axis. Flipping every link of an interior row (or
    /// column) swaps the in-link and out-link of each interior vertex on it, so
    /// their charges stay 0, and only the free boundary ends change. Each line
    /// is another feasible witness (energy 0, like all-up). This is the
    /// open-boundary form of claude_reviewer's B2 p4 plaquette flips: from
    /// all-up no plaquette is a directed cycle, but each boundary-to-boundary
    /// line is a directed path. Empty for any other instance.
    fn line_flips(instance: &Instance) -> Vec<Vec<i8>> {
        let Some((side, positions)) = square_links(instance) else {
            return Vec::new();
        };
        let side = u32::from(side);
        let mut links = Vec::new();
        for y in 0..=side {
            for x in 0..=side {
                if x < side {
                    links.push((x, y, 'x'));
                }
                if y < side {
                    links.push((x, y, 'y'));
                }
            }
        }
        if links.len() != positions.len() {
            return Vec::new();
        }
        let up = vec![1i8; instance.node_ids().len()];
        let line = |axis: char, at: u32| {
            let mut row = up.clone();
            for (&(x, y, a), &p) in links.iter().zip(&positions) {
                if a == axis && (if axis == 'x' { y } else { x }) == at {
                    row[p as usize] = -1;
                }
            }
            row
        };
        (1..side)
            .flat_map(|at| [line('x', at), line('y', at)])
            .collect()
    }

    /// Up to `MaxSolutions` distinct encodable answers on `instance` (all-up,
    /// then the square lattice's line flips, then single flips, deduplicated
    /// by the W1-004 canonicalizer), compact-encoded; `None` when not even
    /// one encodes.
    fn witnesses(challenge: &FamilyChallenge<'_>, instance: &Instance) -> Option<Vec<Vec<u8>>> {
        let codec = challenge.prepare_witness_codec(instance).ok()?;
        let canonicalizer = instance_canonicalizer(instance).ok()?;
        let want = <Runtime as pallet_quantum_pow::Config>::MaxSolutions::get() as usize;
        let up = vec![1i8; codec.spin_count()];
        let mut seen = Vec::new();
        let mut out = Vec::new();
        let singles = (0..codec.spin_count()).map(|p| {
            let mut row = up.clone();
            row[p] = -1;
            row
        });
        for row in core::iter::once(up.clone())
            .chain(line_flips(instance))
            .chain(singles)
        {
            if out.len() == want {
                break;
            }
            let canonical = canonicalizer.canonical(&row).ok()?;
            if seen.contains(&canonical) {
                continue;
            }
            if let Ok(bytes) = codec.encode(&row) {
                seen.push(canonical);
                out.push(bytes);
            }
        }
        (!out.is_empty()).then_some(out)
    }

    /// One measured row: the author's heap for the extrinsic, the importer's
    /// net heap for the block, and whether the call was accepted.
    fn measure(
        chain: &Chain,
        class: &str,
        d: &Descriptor,
        genesis: Storage,
        hash: H256,
        salt: [u8; 32],
        solutions: Vec<Vec<u8>>,
        shape: String,
    ) -> (u32, u32, ApplyExtrinsicResult) {
        let miner = account_id_from_public(&chain.attacker.public());
        let count = solutions.len();
        let proof = pallet_quantum_pow::types::QuantumProof {
            topology_hash: hash,
            nonce: derive_nonce(
                &chain.genesis_hash.0,
                &QuantumPow::account_to_bytes(&miner),
                &salt,
            ),
            salt,
            solutions: bounded(solutions.into_iter().map(bounded).collect()),
            device_access_time_us: 0,
        };
        let call: RuntimeCall = pallet_quantum_pow::Call::<Runtime>::submit_proof { proof }.into();
        let sub = Chain {
            executor: census_executor(),
            genesis,
            genesis_hash: chain.genesis_hash,
            attacker: HybridPair::from_seed_slice(&[0xA7; 32]).unwrap(),
            programs: vec![],
        };
        let (empty, _) = sub.author(vec![]);
        let (_, empty_import) = sub.import(&empty);
        let (block, applied) = sub.author(vec![call]);
        let (imported, import_heap) = sub.import(&block);
        let net = import_heap.saturating_sub(empty_import);
        println!(
            "(p) {class}: {} ({shape}), {count} witnesses: author heap {:.3} MiB, {} | importer net {:.3} MiB, import {}",
            String::from_utf8_lossy(&d.family_id),
            mib(applied[0].1),
            outcome(&applied[0].0),
            mib(net),
            if imported.is_ok() { "ok" } else { "FAILED" }
        );
        assert!(imported.is_ok(), "(p) {class}: the block imports");
        (applied[0].1, net, applied[0].0)
    }

    #[test]
    #[ignore = "family-proof heap census: slow, run manually (release)"]
    fn p_family_proof_heap_per_weight_class() {
        let chain = Chain::new();
        let mut rows = Vec::new();
        for f in fixtures() {
            let base = format!("{} base nodes, {} base edges", f.nodes.len(), f.edges.len());
            // The accept path: the charged descriptor, or the uncharged one on
            // the same graph when no salt gives the charged one an instance.
            let mut accept = vec![(f.descriptor.clone(), "")];
            if let Some(u) = &f.uncharged {
                accept.push((u.clone(), " uncharged"));
            }
            let mut accepted = false;
            for (d, tag) in accept {
                let Some((genesis, hash, salt, Some(instance))) =
                    seed(&chain, &d, &f.nodes, &f.edges, false)
                else {
                    println!("(p) {}{tag}: no salt in 256 gives an instance", f.class);
                    continue;
                };
                let challenge = admit(&d, &f.nodes, &f.edges).expect("admitted");
                let Some(solutions) = witnesses(&challenge, &instance) else {
                    println!("(p) {}{tag}: no encodable witness", f.class);
                    continue;
                };
                let shape = format!(
                    "{base}; instance {} nodes, {} edges",
                    instance.node_ids().len(),
                    instance.edges().len()
                );
                let class = format!("{}{tag}", f.class);
                let count = solutions.len();
                let (author, net, result) =
                    measure(&chain, &class, &d, genesis, hash, salt, solutions, shape);
                assert!(
                    matches!(result, Ok(Ok(()))),
                    "(p) {class}: the proof is accepted: {}",
                    outcome(&result)
                );
                assert_eq!(
                    count,
                    <Runtime as pallet_quantum_pow::Config>::MaxSolutions::get() as usize,
                    "(p) {class}: the proof carries MaxSolutions witnesses"
                );
                rows.push((class, author, net));
                accepted = true;
                break;
            }
            assert!(accepted, "(p) {}: an accepted proof is measured", f.class);
            // The square class's costliest path: a nonce the charged
            // construction skips after every draw failed. Refused, but only
            // after the regeneration runs.
            if f.uncharged.is_some() {
                let Some((genesis, hash, salt, None)) =
                    seed(&chain, &f.descriptor, &f.nodes, &f.edges, true)
                else {
                    panic!("(p) {}: no salt in 256 gives a skipped nonce", f.class);
                };
                let class = format!("{} skipped nonce", f.class);
                let (author, net, result) = measure(
                    &chain,
                    &class,
                    &f.descriptor,
                    genesis,
                    hash,
                    salt,
                    vec![vec![0]],
                    base.clone(),
                );
                // Only `FamilyNonceSkipped` shows the nonce check passed and
                // the regeneration ran; any earlier refusal measures less.
                assert!(
                    is_pow_error(&result, pallet_quantum_pow::Error::FamilyNonceSkipped),
                    "(p) {class}: refused with FamilyNonceSkipped: {}",
                    outcome(&result)
                );
                println!("(p) {class}: refused with FamilyNonceSkipped as expected");
                rows.push((class, author, net));
            }
        }
        let peak = rows.iter().map(|(_, a, n)| (*a).max(*n)).max().unwrap();
        println!(
            "(p) FAMILY PEAK {:.3} MiB over {} rows",
            mib(peak),
            rows.len()
        );
    }
}

/// Revive census (CreateX unit, plan §3.6): hand-assembled EVM runtime code, placed through revive's
/// genesis `accounts`, so no deploy origin is involved; and the harness the rows share.
mod revive_census {
    use super::*;

    /// The heaps each revive row runs at: 2,048 pages (128 MiB, the executor's default) and
    /// `RUNTIME_HEAP_PAGES` (4,096 pages, 256 MiB, the relaunch heap, decision R2 of 2026-12-27).
    /// The pinned figures and the stops are the relaunch heap's.
    pub(super) const HEAP_PAGES: [u32; 2] = [2048, RELAUNCH_PAGES];
    const RELAUNCH_PAGES: u32 = quip_protocol_runtime::RUNTIME_HEAP_PAGES as u32;

    /// Whether `pages` is the relaunch heap, where the stops apply.
    pub(super) fn at_relaunch(pages: u32) -> bool {
        u64::from(pages) == quip_protocol_runtime::RUNTIME_HEAP_PAGES
    }

    /// `REVIVE_SIGMA` in MiB.
    pub(super) fn revive_sigma_mib() -> f64 {
        quip_protocol_runtime::configs::REVIVE_SIGMA as f64 / MIB as f64
    }

    /// `chain` executing with a heap of `pages` 64 KiB pages, on-chain and off-chain.
    pub(super) fn with_heap(chain: &mut Chain, pages: u32) {
        let heap = sc_executor::HeapAllocStrategy::Static { extra_pages: pages };
        chain.executor = Executor::builder()
            .with_onchain_heap_alloc_strategy(heap)
            .with_offchain_heap_alloc_strategy(heap)
            .build();
    }

    /// `EVM_MEMORY_BYTES`, revive's per-frame EVM memory cap.
    pub(super) const FRAME_MEMORY: u64 = 1024 * 1024;
    /// `CALLDATA_BYTES`, revive's cap on a call's input.
    pub(super) const CALLDATA: u64 = 128 * 1024;

    /// Rows A and E: called with words `(d, m)`, every frame grows its EVM memory to `m` bytes (one
    /// `MSTORE` at `m - 32`), records `d` with `SSTORE(d, 1)`, and while `d > 0` calls itself with
    /// `(d - 1, m)`. With `d = 25` that is revive's 26 frames (the root plus `CALL_STACK_DEPTH` 25).
    pub(super) fn recursion() -> Vec<u8> {
        vec![
            0x60, 0x01, 0x60, 0x20, 0x35, 0x60, 0x20, 0x90, 0x03, 0x52, // MSTORE(m - 32, 1)
            0x60, 0x00, 0x35, // d
            0x60, 0x01, 0x81, 0x55, // SSTORE(d, 1)
            0x80, 0x15, 0x60, 0x32, 0x57, // if d == 0, to the end
            0x60, 0x01, 0x90, 0x03, 0x60, 0x00, 0x52, // MSTORE(0, d - 1)
            0x60, 0x20, 0x35, 0x60, 0x20, 0x52, // MSTORE(32, m)
            0x60, 0x00, 0x60, 0x00, 0x60, 0x40, 0x60, 0x00, 0x60,
            0x00, // ret 0/0, args 0/64, value 0
            0x30, 0x5a, 0xf1, 0x50, 0x00, // CALL(gas, self, ...), POP, STOP
            0x5b, 0x00, // end: STOP
        ]
    }

    /// Row E's gradual variant: [`recursion`], but each frame grows its memory step by step, doubling
    /// from 32 B (`MSTORE` at `k - 32` for `k` = 32, 64, ... `m`), so every frame reallocates through
    /// each allocator order below `m` instead of allocating `m` at once.
    pub(super) fn recursion_doubling() -> Vec<u8> {
        let mut code = vec![
            0x60, 0x20, // k = 32
            0x5b, // loop:
            0x60, 0x20, 0x35, 0x81, 0x11, 0x60, 0x19,
            0x57, // if k > m, to the end of the loop
            0x60, 0x01, 0x81, 0x60, 0x20, 0x90, 0x03, 0x52, // MSTORE(k - 32, 1)
            0x60, 0x01, 0x1b, // k <<= 1
            0x60, 0x02, 0x56, // to the loop
            0x5b, 0x50, // end of the loop: POP k
        ];
        // The rest of `recursion` after its single `MSTORE`, with its end target moved.
        let mut tail = recursion()[10..].to_vec();
        let moved = 0x32 - 10 + code.len();
        let end = tail
            .iter()
            .position(|b| *b == 0x32)
            .expect("the end target");
        tail[end] = u8::try_from(moved).expect("fits");
        code.extend(tail);
        code
    }

    /// Row B: row A at 1 MiB frames, and each call passes `CALLDATA_BYTES` of input and returns
    /// `CALLDATA_BYTES`, which the caller copies back into its memory. Called with word `d`.
    pub(super) fn recursion_with_calldata() -> Vec<u8> {
        vec![
            0x60, 0x01, 0x62, 0x0f, 0xff, 0xe0, 0x52, // MSTORE(1 MiB - 32, 1)
            0x60, 0x00, 0x35, // d
            0x60, 0x01, 0x81, 0x55, // SSTORE(d, 1)
            0x80, 0x15, 0x60, 0x2c, 0x57, // if d == 0, to the return
            0x60, 0x01, 0x90, 0x03, 0x60, 0x00, 0x52, // MSTORE(0, d - 1)
            0x62, 0x02, 0x00, 0x00, 0x60, 0x00, // ret 0 / 128 KiB
            0x62, 0x02, 0x00, 0x00, 0x60, 0x00, // args 0 / 128 KiB
            0x60, 0x00, 0x30, 0x5a, 0xf1, 0x50, // value 0, CALL(gas, self, ...), POP
            0x5b, 0x62, 0x02, 0x00, 0x00, 0x60, 0x00, 0xf3, // return: RETURN(0, 128 KiB)
        ]
    }

    /// Row E's calldata variant: called with words `(d, m, c)`, every frame grows its memory to `m`,
    /// records `d`, and while `d > 0` calls itself with `(d - 1, m, c)`, passing `c` bytes of input and
    /// taking `c` bytes back; every frame returns `c` bytes. With `c` = the frame order (capped at
    /// `CALLDATA_BYTES`), the calldata and return buffers land in the same size class as the frame.
    pub(super) fn recursion_with_order_calldata() -> Vec<u8> {
        vec![
            0x60, 0x01, 0x60, 0x20, 0x35, 0x60, 0x20, 0x90, 0x03, 0x52, // MSTORE(m - 32, 1)
            0x60, 0x00, 0x35, // d
            0x60, 0x01, 0x81, 0x55, // SSTORE(d, 1)
            0x80, 0x15, 0x60, 0x39, 0x57, // if d == 0, to the return
            0x60, 0x01, 0x90, 0x03, 0x60, 0x00, 0x52, // MSTORE(0, d - 1)
            0x60, 0x20, 0x35, 0x60, 0x20, 0x52, // MSTORE(32, m)
            0x60, 0x40, 0x35, 0x60, 0x40, 0x52, // MSTORE(64, c)
            0x60, 0x40, 0x35, 0x60, 0x00, // ret 0 / c
            0x60, 0x40, 0x35, 0x60, 0x00, // args 0 / c
            0x60, 0x00, 0x30, 0x5a, 0xf1, 0x50, // value 0, CALL(gas, self, ...), POP
            0x5b, 0x60, 0x40, 0x35, 0x60, 0x00, 0xf3, // return: RETURN(0, c)
        ]
    }

    /// Row C's initcode, exactly 49,152 B (EIP-3860's `MAX_INITCODE`): the constructor grows its
    /// memory to 1 MiB, copies its own code into memory and `CREATE`s that, so each new contract's
    /// constructor creates the next until revive's depth refuses. Each stores its child's address in
    /// its slot 0 (revive emits no event for a nested create), and returns empty runtime code.
    pub(super) fn self_creating_initcode() -> Vec<u8> {
        self_creating_initcode_at(FRAME_MEMORY)
    }

    /// [`self_creating_initcode`] with constructor memory `m` (at most 1 MiB) in place of 1 MiB.
    pub(super) fn self_creating_initcode_at(m: u64) -> Vec<u8> {
        let at = u32::try_from(m - 32).expect("fits").to_be_bytes();
        let mut code = vec![
            0x60, 0x01, 0x62, at[1], at[2], at[3], 0x52, // MSTORE(m - 32, 1)
            0x38, 0x60, 0x00, 0x60, 0x00, 0x39, // CODECOPY(0, 0, codesize)
            0x38, 0x60, 0x00, 0x60, 0x00, 0xf0, // CREATE(0, 0, codesize)
            0x60, 0x00, 0x55, // SSTORE(0, the child's address, or 0 if refused)
            0x00, // STOP: empty runtime code
        ];
        code.resize(49_152, 0);
        code
    }

    /// Row C's root contract: it copies its calldata (the initcode) into memory and `CREATE`s it,
    /// which starts the chain. (It can't carry the initcode itself: 49,152 B is over EIP-170's
    /// 24,576 B code limit, which revive's genesis enforces.)
    pub(super) fn creating_root() -> Vec<u8> {
        vec![
            0x36, 0x60, 0x00, 0x60, 0x00, 0x37, // CALLDATACOPY(0, 0, calldatasize)
            0x36, 0x60, 0x00, 0x60, 0x00, 0xf0, // CREATE(0, 0, calldatasize)
            0x60, 0x00, 0x55, 0x00, // SSTORE(0, the child's address), STOP
        ]
    }

    /// Row D: emits `count` events of 64 KiB each (`LOG0` of memory `0..65,536`).
    pub(super) fn logs(count: u8) -> Vec<u8> {
        vec![
            0x60, count, // the counter
            0x5b,  // loop:
            0x80, 0x15, 0x60, 0x16, 0x57, // if the counter is 0, to the end
            0x62, 0x01, 0x00, 0x00, 0x60, 0x00, 0xa0, // LOG0(0, 64 KiB)
            0x60, 0x01, 0x90, 0x03, 0x60, 0x02, 0x56, // counter - 1, to the loop
            0x5b, 0x00, // end: STOP
        ]
    }

    /// Row E's worst variant, for rows F and H: places the calldata recursion with its code padded to
    /// 24,576 B, the CREATE-chain root and a receipt-limit emitter at `0x<tag>…`, `0x<tag+1>…` and
    /// `0x<tag+2>…`. Returns, from `eth` at consecutive nonces, each at the smallest gas limit that
    /// applies it: the 9 transactions at frame orders 1 MiB … 4 KiB with calldata of their order, a
    /// CREATE chain at each constructor-memory order 1 MiB … 64 KiB, and a receipt-limit transaction.
    pub(super) fn worst_sigma(
        chain: &mut Chain,
        eth: &pallet_revive::evm::Account,
        funding: &[RuntimeCall],
        tag: u8,
    ) -> Vec<UncheckedExtrinsic> {
        let (with_calldata, creating, receipt) = (
            sp_core::H160::repeat_byte(tag),
            sp_core::H160::repeat_byte(tag.wrapping_add(1)),
            sp_core::H160::repeat_byte(tag.wrapping_add(2)),
        );
        place(
            chain,
            vec![
                (with_calldata, padded(recursion_with_order_calldata())),
                (creating, creating_root()),
                (receipt, logs(RECEIPT_LIMIT_LOGS)),
            ],
        );
        let input = |m: u64| [word(25), word(m), word(m.min(CALLDATA))].concat();
        let chain: &Chain = chain;
        let call = |to, input: Vec<u8>, gas, nonce| {
            eth_bare(payload(chain, eth, Some(to), input, Vec::new(), gas, nonce))
        };
        // Each shape at the smallest gas limit that applies it, so the block's weight holds as many
        // of them as it can (an eth transaction reserves its gas limit's weight).
        let shapes: Vec<(sp_core::H160, Vec<u8>)> = (12..=20u32)
            .rev()
            .map(|bits| (with_calldata, input(1u64 << bits)))
            .chain(
                (16..=20u32)
                    .rev()
                    .map(|bits| (creating, self_creating_initcode_at(1u64 << bits))),
            )
            .chain([(receipt, Vec::new())])
            .collect();
        shapes
            .into_iter()
            .enumerate()
            .map(|(nonce, (to, data))| {
                let gas = gas_that_applies(chain, funding, |gas| call(to, data.clone(), gas, 0));
                call(to, data, gas, nonce as u64)
            })
            .collect()
    }

    /// Row E's pinned set, for row H's regression layout: places row A's recursion at `0x<tag>…` and
    /// returns the 9 transactions at frame orders 1 MiB … 4 KiB from `eth`, at nonces 0..9 and the
    /// smallest gas limit that applies them.
    pub(super) fn plain_sigma(
        chain: &mut Chain,
        eth: &pallet_revive::evm::Account,
        funding: &[RuntimeCall],
        tag: u8,
    ) -> Vec<UncheckedExtrinsic> {
        let contract = sp_core::H160::repeat_byte(tag);
        place(chain, vec![(contract, recursion())]);
        let chain: &Chain = chain;
        let call = |m: u64, gas, nonce| {
            let input = [word(25), word(m)].concat();
            eth_bare(payload(
                chain,
                eth,
                Some(contract),
                input,
                Vec::new(),
                gas,
                nonce,
            ))
        };
        let gas = gas_that_applies(chain, funding, |gas| call(FRAME_MEMORY, gas, 0));
        (12..=20u32)
            .rev()
            .enumerate()
            .map(|(nonce, bits)| call(1u64 << bits, gas, nonce as u64))
            .collect()
    }

    /// The largest revive-Σ measured to share a block with census d's 2 MiB remark, for row H: places
    /// the calldata recursion and the CREATE-chain root at `0x<tag>…` and `0x<tag+1>…`, and returns the
    /// 9 transactions at frame orders 1 MiB … 4 KiB with calldata of their order plus one CREATE chain
    /// (constructor memory 1 MiB), from `eth` at nonces 0..10, each at the smallest gas limit that
    /// applies it.
    pub(super) fn calldata_sigma(
        chain: &mut Chain,
        eth: &pallet_revive::evm::Account,
        funding: &[RuntimeCall],
        tag: u8,
    ) -> Vec<UncheckedExtrinsic> {
        let (with_calldata, creating) = (
            sp_core::H160::repeat_byte(tag),
            sp_core::H160::repeat_byte(tag.wrapping_add(1)),
        );
        place(
            chain,
            vec![
                (with_calldata, recursion_with_order_calldata()),
                (creating, creating_root()),
            ],
        );
        let input = |m: u64| [word(25), word(m), word(m.min(CALLDATA))].concat();
        let chain: &Chain = chain;
        let call = |to, input: Vec<u8>, gas, nonce| {
            eth_bare(payload(chain, eth, Some(to), input, Vec::new(), gas, nonce))
        };
        (12..=20u32)
            .rev()
            .map(|bits| (with_calldata, input(1u64 << bits)))
            .chain([(creating, self_creating_initcode())])
            .enumerate()
            .map(|(nonce, (to, data))| {
                let gas = gas_that_applies(chain, funding, |gas| call(to, data.clone(), gas, 0));
                call(to, data, gas, nonce as u64)
            })
            .collect()
    }

    /// `code` padded with zero bytes to EIP-170's 24,576 B, the most a frame can load. Execution never
    /// reaches the padding.
    pub(super) fn padded(mut code: Vec<u8>) -> Vec<u8> {
        code.resize(24_576, 0);
        code
    }

    /// The most 64 KiB events one transaction keeps: 31. A 32nd goes over `MAX_RECEIPT_LOGS_BYTES`
    /// (2 MiB counts the encoded logs) and the frame fails, keeping none.
    pub(super) const RECEIPT_LIMIT_LOGS: u8 = 31;

    /// The number of `ContractEmitted` events so far in the block.
    pub(super) fn events_emitted() -> usize {
        frame_system::Pallet::<Runtime>::events()
            .iter()
            .filter(|record| {
                matches!(
                    record.event,
                    quip_protocol_runtime::RuntimeEvent::Revive(
                        pallet_revive::Event::ContractEmitted { .. }
                    )
                )
            })
            .count()
    }

    /// `chain` with each `(address, code)` placed in its genesis.
    pub(super) fn place(chain: &mut Chain, contracts: Vec<(sp_core::H160, Vec<u8>)>) {
        let mut state = chain.state();
        state.execute_with(|| {
            use frame_support::traits::BuildGenesisConfig;
            pallet_revive::GenesisConfig::<Runtime> {
                accounts: contracts
                    .iter()
                    .map(|(address, code)| pallet_revive::genesis::Account {
                        address: *address,
                        balance: sp_core::U256::zero(),
                        nonce: 0,
                        contract_data: Some(pallet_revive::genesis::ContractData {
                            code: pallet_revive::evm::Bytes(code.clone()),
                            storage: Default::default(),
                        }),
                    })
                    .collect(),
                ..Default::default()
            }
            .build();
            for (address, _) in &contracts {
                assert!(
                    !pallet_revive::Pallet::<Runtime>::code(address).is_empty(),
                    "the contract is placed"
                );
            }
        });
        chain.genesis = snapshot(&mut state);
    }

    /// A 32-byte big-endian word.
    pub(super) fn word(value: u64) -> Vec<u8> {
        let mut out = vec![0u8; 24];
        out.extend_from_slice(&value.to_be_bytes());
        out
    }

    /// A signed EIP-1559 call (or create, with `to` = `None`) from `eth` at `nonce`.
    pub(super) fn payload(
        chain: &Chain,
        eth: &pallet_revive::evm::Account,
        to: Option<sp_core::H160>,
        input: Vec<u8>,
        access_list: pallet_revive::evm::AccessList,
        gas: u64,
        nonce: u64,
    ) -> Vec<u8> {
        use pallet_revive::evm::{Bytes, Transaction1559Unsigned, TransactionUnsigned};
        let (chain_id, base_fee) = chain.state().execute_with(|| {
            (
                <<Runtime as pallet_revive::Config>::ChainId as Get<u64>>::get(),
                pallet_revive::Pallet::<Runtime>::evm_base_fee(),
            )
        });
        let tx = Transaction1559Unsigned {
            chain_id: sp_core::U256::from(chain_id),
            gas: gas.into(),
            gas_price: base_fee,
            max_fee_per_gas: base_fee,
            input: Bytes(input),
            nonce: nonce.into(),
            to,
            access_list,
            ..Default::default()
        };
        eth.sign_transaction(TransactionUnsigned::Transaction1559Unsigned(tx))
            .signed_payload()
    }

    /// The attacker's transfer funding `eth`.
    pub(super) fn fund(eth: &pallet_revive::evm::Account) -> RuntimeCall {
        pallet_balances::Call::<Runtime>::transfer_keep_alive {
            dest: Address::Id(eth.substrate_account()),
            value: 10_000 * UNIT,
        }
        .into()
    }

    /// What one extrinsic did when the author applied it alone in block 1 (fresh heap), after the
    /// funding transfers `funding`: its result, the author's apply heap, and `probe` read in the state
    /// right after it (then rolled back).
    pub(super) fn alone<T>(
        chain: &Chain,
        funding: &[RuntimeCall],
        xt: &UncheckedExtrinsic,
        probe: impl FnOnce() -> T,
    ) -> (Result<ApplyExtrinsicResult, String>, u32, T) {
        let mut state = chain.state();
        chain.call(
            &mut state,
            "Core_initialize_block",
            &chain.header(1).encode(),
        );
        let (ts, _) = chain.apply_in_transaction(&mut state, &Chain::timestamp(1), false);
        assert_eq!(ts, Ok(Ok(())), "timestamp");
        let who = account_id_from_public(&chain.attacker.public());
        let mut sign_state = chain.state();
        for call in funding {
            let nonce = state.execute_with(|| frame_system::Pallet::<Runtime>::account_nonce(&who));
            let signed = chain.sign_in(&mut sign_state, call.clone(), nonce);
            let (funded, _) = chain.apply_in_transaction(&mut state, &signed, false);
            assert_eq!(funded, Ok(Ok(())), "funding");
        }
        state.execute_with(sp_io::storage::start_transaction);
        let (out, heap) = chain.measured(&mut state, "BlockBuilder_apply_extrinsic", &xt.encode());
        let result = out.map(|out| ApplyExtrinsicResult::decode(&mut &out[..]).expect("decodes"));
        let probed = state.execute_with(probe);
        state.execute_with(sp_io::storage::rollback_transaction);
        (result, heap, probed)
    }

    /// The first gas limit in `limits` at which `xt_for(gas)` applies successfully alone.
    pub(super) fn gas_that_applies(
        chain: &Chain,
        funding: &[RuntimeCall],
        xt_for: impl Fn(u64) -> UncheckedExtrinsic,
    ) -> u64 {
        [
            1_000_000_000u64,
            10_000_000_000,
            100_000_000_000,
            1_000_000_000_000,
        ]
        .into_iter()
        .find(|&gas| matches!(alone(chain, funding, &xt_for(gas), || ()).0, Ok(Ok(Ok(())))))
        .expect("some gas limit applies it")
    }

    /// Which of the depth slots `0..=26` `contract` has written.
    pub(super) fn depth_slots(contract: sp_core::H160) -> Vec<u64> {
        (0..=26u64)
            .filter(|slot| {
                let mut key = [0u8; 32];
                key[24..].copy_from_slice(&slot.to_be_bytes());
                matches!(
                    pallet_revive::Pallet::<Runtime>::get_storage(contract, key),
                    Ok(Some(_))
                )
            })
            .collect()
    }

    /// The length of the creation chain from `root`: each contract's slot 0 holds its child's address.
    pub(super) fn chain_length(root: sp_core::H160) -> usize {
        let mut length = 0;
        let mut at = root;
        while length < 64 {
            let child = match pallet_revive::Pallet::<Runtime>::get_storage(at, [0u8; 32]) {
                Ok(Some(value)) if value.iter().any(|b| *b != 0) => {
                    sp_core::H160::from_slice(&value[value.len() - 20..])
                }
                _ => break,
            };
            length += 1;
            at = child;
        }
        length
    }

    /// A block of `items` authored, then imported: (each item's apply result, the importer's
    /// high-water, net of the empty block's).
    pub(super) fn in_block(
        chain: &Chain,
        items: Vec<Item>,
    ) -> (Vec<ApplyExtrinsicResult>, u32, u32) {
        let (results, heap, net, ()) = in_block_probed(chain, items, || ());
        (results, heap, net)
    }

    /// [`in_block`], also reading `probe` in the authored block's state after finalize.
    pub(super) fn in_block_probed<T>(
        chain: &Chain,
        items: Vec<Item>,
        probe: impl FnOnce() -> T,
    ) -> (Vec<ApplyExtrinsicResult>, u32, u32, T) {
        let (empty, _) = chain.author(vec![]);
        let (_, empty_import) = chain.import(&empty);
        let (block, results, probed) = author_items_probed(chain, items, probe);
        let (ok, heap) = chain.import(&block);
        assert!(ok.is_ok(), "the block imports: {ok:?}");
        (results, heap, heap.saturating_sub(empty_import), probed)
    }

    /// The gas limit at which `xt_for(gas)`, applied alone after `funding`, builds the longest
    /// creation chain below `root`, and that length. The first gas that dispatches can revert
    /// early with no chain (an `eth_transact` revert is still `Ok`), so the choice is by depth.
    pub(super) fn deepest_create_gas(
        chain: &Chain,
        funding: &[RuntimeCall],
        xt_for: impl Fn(u64) -> UncheckedExtrinsic,
        root: sp_core::H160,
        label: &str,
    ) -> (u64, usize) {
        [
            1_000_000_000u64,
            10_000_000_000,
            100_000_000_000,
            1_000_000_000_000,
        ]
        .into_iter()
        .filter_map(
            |gas| match alone(chain, funding, &xt_for(gas), || chain_length(root)) {
                (Ok(Ok(Ok(()))), _, length) => {
                    println!("{label} eth create, gas {gas}: chain length {length}");
                    Some((gas, length))
                }
                _ => None,
            },
        )
        .max_by_key(|(_, length)| *length)
        .expect("some gas limit applies the create")
    }
}

/// Revive census row A (CreateX plan §3.6): self-recursion to revive's full depth of 26 frames, each
/// frame's EVM memory grown to `EVM_MEMORY_BYTES` (1 MiB). One `eth_transact`, as the author
/// applies it alone and in a block the importer executes. `d = 26` is the control: a 27th frame is
/// refused. Reports the heaps; the bounds come with the heap decision.
#[test]
#[ignore = "revive census row: slow, run manually (release)"]
fn ra_revive_recursion_full_frames() {
    for pages in revive_census::HEAP_PAGES {
        ra_revive_recursion_full_frames_at(pages);
    }
}

fn ra_revive_recursion_full_frames_at(pages: u32) {
    use revive_census::*;
    let mut chain = Chain::new();
    revive_census::with_heap(&mut chain, pages);
    let contract = sp_core::H160::repeat_byte(0x0a);
    place(&mut chain, vec![(contract, recursion())]);
    let eth = pallet_revive::evm::Account::from_secret_key([0xa1; 32]);
    let funding = [fund(&eth)];
    let xt = |d: u64, gas: u64| {
        let input = [word(d), word(FRAME_MEMORY)].concat();
        eth_bare(payload(
            &chain,
            &eth,
            Some(contract),
            input,
            Vec::new(),
            gas,
            0,
        ))
    };
    let gas = gas_that_applies(&chain, &funding, |gas| xt(25, gas));
    let (result, author, written) = alone(&chain, &funding, &xt(25, gas), || depth_slots(contract));
    println!(
        "(rA) [{pages} pages] recursion d = 25, 1 MiB frames: dispatch {result:?}, depth slots {written:?}, author \
         apply heap {:.3} MiB",
        mib(author)
    );
    assert_eq!(
        written,
        (0..=25).collect::<Vec<_>>(),
        "(rA) [{pages} pages] all 26 frames ran"
    );
    let (over, over_heap, over_written) =
        alone(&chain, &funding, &xt(26, gas), || depth_slots(contract));
    println!(
        "(rA) [{pages} pages] control d = 26: dispatch {over:?}, slots {over_written:?}, author heap {:.3} MiB",
        mib(over_heap)
    );
    assert!(
        !over_written.contains(&0),
        "(rA) [{pages} pages] a 27th frame is refused"
    );
    let (results, heap, net) = in_block(
        &chain,
        vec![Item::Signed(funding[0].clone()), Item::Raw(xt(25, gas))],
    );
    assert!(
        matches!(results.get(1), Some(Ok(Ok(())))),
        "(rA) [{pages} pages] applied: {results:?}"
    );
    println!(
        "(rA) [{pages} pages] block import high-water {:.3} MiB (net of the empty block {:.3} MiB)",
        mib(heap),
        mib(net)
    );
    if at_relaunch(pages) {
        assert!(
            mib(net) <= revive_sigma_mib(),
            "(rA) STOP: net {:.3} MiB over REVIVE_SIGMA {:.1} MiB",
            mib(net),
            revive_sigma_mib()
        );
    }
}

/// Revive census row B: row A, and each frame calls the next with `CALLDATA_BYTES` (128 KiB) of input
/// and returns `CALLDATA_BYTES`, which the caller copies into its memory.
#[test]
#[ignore = "revive census row: slow, run manually (release)"]
fn rb_revive_recursion_with_calldata() {
    for pages in revive_census::HEAP_PAGES {
        rb_revive_recursion_with_calldata_at(pages);
    }
}

fn rb_revive_recursion_with_calldata_at(pages: u32) {
    use revive_census::*;
    let mut chain = Chain::new();
    revive_census::with_heap(&mut chain, pages);
    let contract = sp_core::H160::repeat_byte(0x0b);
    place(&mut chain, vec![(contract, recursion_with_calldata())]);
    let eth = pallet_revive::evm::Account::from_secret_key([0xb1; 32]);
    let funding = [fund(&eth)];
    let xt = |d: u64, gas: u64| {
        eth_bare(payload(
            &chain,
            &eth,
            Some(contract),
            word(d),
            Vec::new(),
            gas,
            0,
        ))
    };
    let gas = gas_that_applies(&chain, &funding, |gas| xt(25, gas));
    let (result, author, written) = alone(&chain, &funding, &xt(25, gas), || depth_slots(contract));
    println!(
        "(rB) [{pages} pages] recursion d = 25 with {CALLDATA} B of input and output per call: dispatch {result:?}, \
         depth slots {written:?}, author apply heap {:.3} MiB",
        mib(author)
    );
    assert_eq!(
        written,
        (0..=25).collect::<Vec<_>>(),
        "(rB) [{pages} pages] all 26 frames ran"
    );
    let (results, heap, net) = in_block(
        &chain,
        vec![Item::Signed(funding[0].clone()), Item::Raw(xt(25, gas))],
    );
    assert!(
        matches!(results.get(1), Some(Ok(Ok(())))),
        "(rB) [{pages} pages] applied: {results:?}"
    );
    println!(
        "(rB) [{pages} pages] block import high-water {:.3} MiB (net {:.3} MiB)",
        mib(heap),
        mib(net)
    );
    if at_relaunch(pages) {
        assert!(
            mib(net) <= revive_sigma_mib(),
            "(rB) STOP: net {:.3} MiB over REVIVE_SIGMA {:.1} MiB",
            mib(net),
            revive_sigma_mib()
        );
    }
}

/// Revive census row C: a CREATE chain. A placed root contract `CREATE`s 49,152 B of initcode
/// (EIP-3860's maximum) whose constructor grows its memory to 1 MiB and `CREATE`s a copy of itself,
/// until revive's depth refuses.
#[test]
#[ignore = "revive census row: slow, run manually (release)"]
fn rc_revive_create_chain() {
    for pages in revive_census::HEAP_PAGES {
        rc_revive_create_chain_at(pages);
    }
}

fn rc_revive_create_chain_at(pages: u32) {
    use revive_census::*;
    let mut chain = Chain::new();
    revive_census::with_heap(&mut chain, pages);
    let root = sp_core::H160::repeat_byte(0x0c);
    place(&mut chain, vec![(root, creating_root())]);
    let eth = pallet_revive::evm::Account::from_secret_key([0xc1; 32]);
    let funding = [fund(&eth)];
    let xt = |gas: u64| {
        eth_bare(payload(
            &chain,
            &eth,
            Some(root),
            self_creating_initcode(),
            Vec::new(),
            gas,
            0,
        ))
    };
    // The gas limit that runs the chain deepest: a nested CREATE that runs out of gas returns 0
    // and its constructor still succeeds, so the first limit that applies may stop early.
    let (gas, _) = [
        1_000_000_000u64,
        10_000_000_000,
        100_000_000_000,
        1_000_000_000_000,
    ]
    .into_iter()
    .filter_map(
        |gas| match alone(&chain, &funding, &xt(gas), || chain_length(root)) {
            (Ok(Ok(Ok(()))), _, length) => {
                println!("(rC) [{pages} pages] gas {gas}: chain length {length}");
                Some((gas, length))
            }
            _ => None,
        },
    )
    .max_by_key(|(_, length)| *length)
    .expect("some gas limit applies the chain");
    let (result, author, created) = alone(&chain, &funding, &xt(gas), || chain_length(root));
    println!(
        "(rC) [{pages} pages] CREATE chain of 49,152 B initcode, 1 MiB constructor memory: dispatch {result:?}, \
         contracts created {created}, author apply heap {:.3} MiB",
        mib(author)
    );
    assert!(
        created >= 20,
        "(rC) [{pages} pages] the chain runs deep: {created} contracts"
    );
    let (results, heap, net) = in_block(
        &chain,
        vec![Item::Signed(funding[0].clone()), Item::Raw(xt(gas))],
    );
    assert!(
        matches!(results.get(1), Some(Ok(Ok(())))),
        "(rC) [{pages} pages] applied: {results:?}"
    );
    println!(
        "(rC) [{pages} pages] block import high-water {:.3} MiB (net {:.3} MiB)",
        mib(heap),
        mib(net)
    );
    if at_relaunch(pages) {
        assert!(
            mib(net) <= revive_sigma_mib(),
            "(rC) STOP: net {:.3} MiB over REVIVE_SIGMA {:.1} MiB",
            mib(net),
            revive_sigma_mib()
        );
    }
}

/// Revive census row D: the largest access list the payload cap allows, and a call emitting
/// `MAX_RECEIPT_LOGS_BYTES` (2 MiB) of events: 64 KiB events, as many as revive keeps (31; a 32nd
/// goes over the limit and the frame keeps none).
#[test]
#[ignore = "revive census row: slow, run manually (release)"]
fn rd_revive_access_list_and_logs() {
    for pages in revive_census::HEAP_PAGES {
        rd_revive_access_list_and_logs_at(pages);
    }
}

fn rd_revive_access_list_and_logs_at(pages: u32) {
    use revive_census::*;
    let mut chain = Chain::new();
    revive_census::with_heap(&mut chain, pages);
    let emitters: Vec<(u8, sp_core::H160)> = (28..=32u8)
        .map(|count| (count, sp_core::H160::repeat_byte(count)))
        .collect();
    place(
        &mut chain,
        emitters
            .iter()
            .map(|(count, address)| (*address, logs(*count)))
            .collect(),
    );
    let eth = pallet_revive::evm::Account::from_secret_key([0xd1; 32]);
    let funding = [fund(&eth)];
    let cap = MAX_ETH_TRANSACT_PAYLOAD as usize;
    let at_cap = |to: sp_core::H160, gas: u64| {
        let build = |list| payload(&chain, &eth, Some(to), Vec::new(), list, gas, 0);
        // The most storage keys that fit: 255 per address for as many addresses as fit, then
        // one more address with as many keys as fit.
        let addresses = (1..=255u8)
            .rev()
            .find(|&n| build(eth_access_list(n, 255)).len() <= cap)
            .expect("some access list fits");
        let mut list = eth_access_list(addresses, 255);
        let extra = (1..=255u8).rev().find_map(|keys| {
            let mut longer = list.clone();
            longer.extend(eth_access_list(addresses.saturating_add(1), keys).pop());
            (build(longer.clone()).len() <= cap).then_some(longer)
        });
        if let Some(longer) = extra {
            list = longer;
        }
        eth_bare(build(list))
    };
    // The most 64 KiB events revive keeps in one transaction. An eth transaction whose contract
    // reverts still dispatches `Ok`, so the search checks that every event was kept.
    let (count, to, gas) = emitters
        .iter()
        .rev()
        .find_map(|(count, to)| {
            [
                1_000_000_000u64,
                10_000_000_000,
                100_000_000_000,
                1_000_000_000_000,
            ]
            .into_iter()
            .find(|&gas| {
                let (result, _, kept) = alone(&chain, &funding, &at_cap(*to, gas), events_emitted);
                matches!(result, Ok(Ok(Ok(())))) && kept == usize::from(*count)
            })
            .map(|gas| (*count, *to, gas))
        })
        .expect("some event count is kept");
    assert_eq!(
        count, RECEIPT_LIMIT_LOGS,
        "(rD) the receipt limit keeps 31 events of 64 KiB"
    );
    let xt = at_cap(to, gas);
    let len = xt.encode().len();
    let (result, author, kept) = alone(&chain, &funding, &xt, events_emitted);
    assert_eq!(kept, usize::from(count), "(rD) every event is kept");
    println!(
        "(rD) [{pages} pages] access list to the cap (extrinsic {len} B) and {count} events of 64 KiB: dispatch \
         {result:?}, author apply heap {:.3} MiB",
        mib(author)
    );
    let (results, heap, net) = in_block(
        &chain,
        vec![Item::Signed(funding[0].clone()), Item::Raw(xt)],
    );
    assert!(
        matches!(results.get(1), Some(Ok(Ok(())))),
        "(rD) [{pages} pages] applied: {results:?}"
    );
    println!(
        "(rD) [{pages} pages] block import high-water {:.3} MiB (net {:.3} MiB)",
        mib(heap),
        mib(net)
    );
    if at_relaunch(pages) {
        assert!(
            mib(net) <= revive_sigma_mib(),
            "(rD) STOP: net {:.3} MiB over REVIVE_SIGMA {:.1} MiB",
            mib(net),
            revive_sigma_mib()
        );
    }
}

/// Revive census row E, revive-Σ: one block of row-A transactions, each at a different frame-memory
/// order (1 MiB, 512 KiB, ... 4 KiB), so the freeing-bump allocator's free lists cannot reuse one
/// transaction's frames for the next. Against row A alone.
#[test]
#[ignore = "revive census row: slow, run manually (release)"]
fn re_revive_sigma_across_frame_orders() {
    for pages in revive_census::HEAP_PAGES {
        re_revive_sigma_across_frame_orders_at(pages);
    }
}

fn re_revive_sigma_across_frame_orders_at(pages: u32) {
    use revive_census::*;
    let mut chain = Chain::new();
    revive_census::with_heap(&mut chain, pages);
    let (at_once, doubling, with_calldata, creating, padded_calldata, receipt) = (
        sp_core::H160::repeat_byte(0x0e),
        sp_core::H160::repeat_byte(0x1e),
        sp_core::H160::repeat_byte(0x2e),
        sp_core::H160::repeat_byte(0x3e),
        sp_core::H160::repeat_byte(0x4e),
        sp_core::H160::repeat_byte(0x5e),
    );
    place(
        &mut chain,
        vec![
            (at_once, recursion()),
            (doubling, recursion_doubling()),
            (with_calldata, recursion_with_order_calldata()),
            (creating, creating_root()),
            (padded_calldata, padded(recursion_with_order_calldata())),
            (receipt, logs(RECEIPT_LIMIT_LOGS)),
        ],
    );
    let eth = pallet_revive::evm::Account::from_secret_key([0xe1; 32]);
    let funding = [fund(&eth)];
    let call = |contract: sp_core::H160, input: Vec<u8>, gas: u64, nonce: u64| {
        eth_bare(payload(
            &chain,
            &eth,
            Some(contract),
            input,
            Vec::new(),
            gas,
            nonce,
        ))
    };
    let frames = |m: u64| [word(25), word(m)].concat();
    let frames_and_calldata = |m: u64| [word(25), word(m), word(m.min(CALLDATA))].concat();
    // One gas limit that applies every shape: the largest of their smallest.
    let gas = [
        (at_once, frames(FRAME_MEMORY)),
        (doubling, frames(FRAME_MEMORY)),
        (with_calldata, frames_and_calldata(FRAME_MEMORY)),
        (creating, self_creating_initcode()),
        (padded_calldata, frames_and_calldata(FRAME_MEMORY)),
        (receipt, Vec::new()),
    ]
    .into_iter()
    .map(|(contract, input)| {
        gas_that_applies(&chain, &funding, |gas| {
            call(contract, input.clone(), gas, 0)
        })
    })
    .max()
    .expect("shapes");
    let (_, single, _) = alone(
        &chain,
        &funding,
        &call(at_once, frames(FRAME_MEMORY), gas, 0),
        || (),
    );
    let (_, single_doubling, written) = alone(
        &chain,
        &funding,
        &call(doubling, frames(FRAME_MEMORY), gas, 0),
        || depth_slots(doubling),
    );
    assert_eq!(
        written,
        (0..=25).collect::<Vec<_>>(),
        "(rE) the doubling contract runs 26 frames"
    );
    let orders = |bits: std::ops::RangeInclusive<u32>| -> Vec<u64> {
        bits.rev().map(|b| 1u64 << b).collect()
    };
    let pinned = orders(12..=20);
    let mut ascending = pinned.clone();
    ascending.reverse();
    let of = |contract: sp_core::H160,
              input: &dyn Fn(u64) -> Vec<u8>,
              ms: &[u64]|
     -> Vec<(sp_core::H160, Vec<u8>)> {
        ms.iter().map(|&m| (contract, input(m))).collect()
    };
    let create_chain = vec![(creating, self_creating_initcode())];
    let create_chains_per_order: Vec<(sp_core::H160, Vec<u8>)> = orders(16..=20)
        .into_iter()
        .map(|m| (creating, self_creating_initcode_at(m)))
        .collect();
    let receipt_tx = vec![(receipt, Vec::new())];
    let variants: Vec<(&str, Vec<(sp_core::H160, Vec<u8>)>)> =
        vec![
        (
            "the pinned set: 9 orders, 1 MiB down to 4 KiB",
            of(at_once, &frames, &pinned),
        ),
        ("16 orders, 1 MiB down to 32 B", of(at_once, &frames, &orders(5..=20))),
        (
            "the 9 orders twice",
            of(at_once, &frames, &[pinned.clone(), pinned.clone()].concat()),
        ),
        ("the 9 orders ascending", of(at_once, &frames, &ascending)),
        (
            "the 9 orders, each frame growing by doubling",
            of(doubling, &frames, &pinned),
        ),
        (
            "the 9 orders, each call passing and returning calldata of its order (at most 128 KiB)",
            of(with_calldata, &frames_and_calldata, &pinned),
        ),
        (
            "the 9 orders and a CREATE chain",
            [of(at_once, &frames, &pinned), create_chain.clone()].concat(),
        ),
        (
            "the 9 orders with calldata of their order, and a CREATE chain",
            [of(with_calldata, &frames_and_calldata, &pinned), create_chain.clone()].concat(),
        ),
        (
            "the 9 orders with calldata of their order, code padded to 24,576 B",
            of(padded_calldata, &frames_and_calldata, &pinned),
        ),
        (
            "the pinned set and a receipt-limit transaction (31 events of 64 KiB)",
            [of(at_once, &frames, &pinned), receipt_tx.clone()].concat(),
        ),
        (
            "the pinned set and a CREATE chain at each constructor-memory order (1 MiB ... 64 KiB)",
            [of(at_once, &frames, &pinned), create_chains_per_order.clone()].concat(),
        ),
        (
            "all of them: calldata of each order with padded code, a CREATE chain at each order and a \
             receipt-limit transaction",
            [
                of(padded_calldata, &frames_and_calldata, &pinned),
                create_chains_per_order.clone(),
                receipt_tx.clone(),
            ]
            .concat(),
        ),
    ];
    let mut nets = Vec::new();
    for (name, txs) in &variants {
        let mut items = vec![Item::Signed(funding[0].clone())];
        items.extend(txs.iter().enumerate().map(|(nonce, (contract, input))| {
            Item::Raw(call(*contract, input.clone(), gas, nonce as u64))
        }));
        let (results, heap, net) = in_block(&chain, items);
        let applied = results
            .iter()
            .skip(1)
            .filter(|r| matches!(r, Ok(Ok(()))))
            .count();
        println!(
            "(rE) [{pages} pages] revive-Σ, {name}: {applied} of {} applied: block import high-water \
             {:.3} MiB (net {:.3} MiB)",
            txs.len(),
            mib(heap),
            mib(net)
        );
        assert_eq!(applied, txs.len(), "(rE) {name}: every transaction applies");
        nets.push(net);
    }
    println!(
        "(rE) [{pages} pages] row A alone {:.3} MiB; row A growing by doubling alone {:.3} MiB; revive-Σ \
         worst of the variants {:.3} MiB",
        mib(single),
        mib(single_doubling),
        mib(nets.iter().copied().max().unwrap_or_default())
    );
    let worst = nets.iter().copied().max().unwrap_or_default();
    if at_relaunch(pages) {
        assert!(
            mib(worst) * 1.25 <= revive_sigma_mib(),
            "(rE) STOP: revive-Σ {:.3} MiB + 25 % exceeds REVIVE_SIGMA {:.1} MiB -- re-pin it",
            mib(worst),
            revive_sigma_mib()
        );
    }
}

/// Revive census row F: row E's worst revive-Σ block (calldata of each order with padded code,
/// CREATE chains and a receipt-limit transaction) with census k's VM runs (its Σ sweep, holders and stack run at the shipped cap) in the same
/// block, as many of each as the block admits.
#[test]
#[ignore = "revive census row: slow, run manually (release)"]
fn rf_revive_sigma_with_the_vm_worst() {
    for pages in revive_census::HEAP_PAGES {
        rf_revive_sigma_with_the_vm_worst_at(pages);
    }
}

fn rf_revive_sigma_with_the_vm_worst_at(pages: u32) {
    use revive_census::*;
    let mut chain = Chain::new();
    revive_census::with_heap(&mut chain, pages);
    let eth = pallet_revive::evm::Account::from_secret_key([0xf1; 32]);
    let funding = [fund(&eth)];
    let revive = worst_sigma(&mut chain, &eth, &funding, 0x2f);
    let (vm_calls, _, n_sweep, n_holders) = census_k_vm_runs(&chain, SHIPPED_CAP, max_steps());
    let mut items = vec![Item::Signed(funding[0].clone())];
    items.extend(revive.iter().cloned().map(Item::Raw));
    items.extend(vm_calls.iter().cloned().map(Item::Signed));
    let (results, heap, net) = in_block(&chain, items);
    let revive_applied = results
        .iter()
        .skip(1)
        .take(revive.len())
        .filter(|r| matches!(r, Ok(Ok(()))))
        .count();
    let vm_included = results
        .iter()
        .skip(1 + revive.len())
        .filter(|r| r.is_ok())
        .count();
    println!(
        "(rF) [{pages} pages] revive-Σ ({revive_applied} of {} applied) + census k's VM runs ({vm_included} of {} \
         included; {n_sweep} sweep + {n_holders} holder + stack): block import high-water {:.3} MiB \
         (net {:.3} MiB)",
        revive.len(),
        vm_calls.len(),
        mib(heap),
        mib(net)
    );
    assert_eq!(
        revive_applied,
        revive.len(),
        "(rF) [{pages} pages] every revive transaction applies"
    );
}

/// Revive census row G: census d's residency worst (the 2 MiB + 1 KiB remark on its worst plateau
/// and 2,049 B remarks to the block limit) with one row-A transaction in the same block.
#[test]
#[ignore = "revive census row: slow, run manually (release)"]
fn rg_revive_recursion_in_the_residency_worst_block() {
    for pages in revive_census::HEAP_PAGES {
        rg_revive_recursion_in_the_residency_worst_block_at(pages);
    }
}

fn rg_revive_recursion_in_the_residency_worst_block_at(pages: u32) {
    use revive_census::*;
    let mut chain = Chain::new();
    revive_census::with_heap(&mut chain, pages);
    let contract = sp_core::H160::repeat_byte(0x10);
    place(&mut chain, vec![(contract, recursion())]);
    let eth = pallet_revive::evm::Account::from_secret_key([0x91; 32]);
    let funding = [fund(&eth)];
    let xt = |gas: u64| {
        let input = [word(25), word(FRAME_MEMORY)].concat();
        eth_bare(payload(
            &chain,
            &eth,
            Some(contract),
            input,
            Vec::new(),
            gas,
            0,
        ))
    };
    let gas = gas_that_applies(&chain, &funding, xt);
    let remark = |p: usize| -> RuntimeCall {
        frame_system::Call::<Runtime>::remark {
            remark: vec![0u8; p],
        }
        .into()
    };
    let body0 = opaque_body_len(&chain.sign(remark(0), 0));
    let mut items = vec![
        Item::Signed(funding[0].clone()),
        Item::Raw(xt(gas)),
        Item::Signed(remark(2 * MIB as usize + 1024)),
    ];
    items.extend((0..1200).map(|_| Item::Signed(remark(2049usize.saturating_sub(body0)))));
    let (results, heap, net) = in_block(&chain, items);
    let included = results.iter().filter(|r| r.is_ok()).count();
    println!(
        "(rG) [{pages} pages] row A + census d's residency worst: revive {:?}, big remark {:?}, {included} included: \
         block import high-water {:.3} MiB (net {:.3} MiB)",
        results.get(1),
        results.get(2),
        mib(heap),
        mib(net)
    );
    assert!(
        matches!(results.get(1), Some(Ok(Ok(())))),
        "(rG) [{pages} pages] the revive transaction applies"
    );
    assert!(
        matches!(results.get(2), Some(Ok(Ok(())))),
        "(rG) [{pages} pages] the big remark applies"
    );
    if at_relaunch(pages) {
        let split = quip_protocol_runtime::configs::VM_BLOCK_RESIDENCY as f64 / MIB as f64
            + revive_sigma_mib();
        assert!(
            mib(net) <= split,
            "(rG) STOP: net {:.3} MiB over VM_BLOCK_RESIDENCY + REVIVE_SIGMA {split:.1} MiB",
            mib(net)
        );
    }
}

/// Revive census row I (open EVM deployment, owner decision 2026-12-28, Linear QUI-2871 E9): a
/// top-level EVM create by an account outside the Foundation, which `ReviveInstantiateOrigin` now
/// admits. The init code is row C's, at EIP-3860's 49,152 B limit: the constructor grows its memory
/// to 1 MiB and `CREATE`s its own code, so the chain runs as deep as revive allows. Measured as an
/// `eth_transact` create (`to: None`) and as a signed `instantiate_with_code`, each applied alone and
/// imported in a block, and once more as an EIP-1559 create whose access list fills the payload
/// towards `MAX_ETH_TRANSACT_PAYLOAD`; the stop is row C's, net ≤ `REVIVE_SIGMA`.
#[test]
#[ignore = "revive census row: slow, run manually (release)"]
fn ri_revive_top_level_create() {
    for pages in revive_census::HEAP_PAGES {
        ri_revive_top_level_create_at(pages);
    }
}

fn ri_revive_top_level_create_at(pages: u32) {
    use revive_census::*;
    let mut chain = Chain::new();
    revive_census::with_heap(&mut chain, pages);
    let attacker = account_id_from_public(&chain.attacker.public());
    let not_member = chain.state().execute_with(|| {
        !pallet_membership::Members::<Runtime, pallet_membership::Instance1>::get()
            .contains(&attacker)
    });
    assert!(
        not_member,
        "(rI) the signed creator is outside the Foundation"
    );

    // The `eth_transact` create: the root contract is the first created at the signer's address.
    let eth = pallet_revive::evm::Account::from_secret_key([0xe1; 32]);
    let funding = [fund(&eth)];
    let root = pallet_revive::create1(&eth.address(), 0);
    let xt = |gas: u64| {
        eth_bare(payload(
            &chain,
            &eth,
            None,
            self_creating_initcode(),
            Vec::new(),
            gas,
            0,
        ))
    };
    // The gas limit that runs the chain deepest, as row C picks it.
    let (gas, _) = deepest_create_gas(&chain, &funding, xt, root, &format!("(rI) [{pages} pages]"));
    let (result, author, created) = alone(&chain, &funding, &xt(gas), || chain_length(root));
    println!(
        "(rI) [{pages} pages] eth create of 49,152 B initcode, 1 MiB constructor memory: dispatch \
         {result:?}, chain below the root {created}, author apply heap {:.3} MiB",
        mib(author)
    );
    assert!(
        created >= 20,
        "(rI) [{pages} pages] the chain runs deep: {created} contracts"
    );
    let (results, heap, net, in_block_depth) = in_block_probed(
        &chain,
        vec![Item::Signed(funding[0].clone()), Item::Raw(xt(gas))],
        || chain_length(root),
    );
    assert!(
        matches!(results.get(1), Some(Ok(Ok(())))),
        "(rI) [{pages} pages] the eth create applies: {results:?}"
    );
    println!(
        "(rI) [{pages} pages] eth create: chain below the root in the block {in_block_depth}, \
         block import high-water {:.3} MiB (net {:.3} MiB)",
        mib(heap),
        mib(net)
    );
    assert!(
        in_block_depth >= 20,
        "(rI) [{pages} pages] the eth create in the block runs deep: {in_block_depth} contracts"
    );
    if at_relaunch(pages) {
        assert!(
            mib(net) <= revive_sigma_mib(),
            "(rI) STOP: eth create net {:.3} MiB over REVIVE_SIGMA {:.1} MiB",
            mib(net),
            revive_sigma_mib()
        );
    }

    // The same deep create carried in a payload near the cap: EIP-1559 with an access list (255
    // keys per address) as long as still fits `MAX_ETH_TRANSACT_PAYLOAD`, so the block both decodes
    // a large payload and runs the chain.
    let eth_big = pallet_revive::evm::Account::from_secret_key([0xe3; 32]);
    let funding_big = [fund(&eth_big)];
    let root_big = pallet_revive::create1(&eth_big.address(), 0);
    let cap = MAX_ETH_TRANSACT_PAYLOAD as usize;
    let big_payload = |addresses: u8, gas: u64| {
        payload(
            &chain,
            &eth_big,
            None,
            self_creating_initcode(),
            eth_access_list(addresses, 255),
            gas,
            0,
        )
    };
    let addresses = (1..=255u8)
        .rev()
        .find(|&addresses| big_payload(addresses, 1_000_000_000_000).len() <= cap)
        .expect("some access list fits the cap");
    let xt_big = |gas: u64| eth_bare(big_payload(addresses, gas));
    let (gas_big, _) = deepest_create_gas(
        &chain,
        &funding_big,
        xt_big,
        root_big,
        &format!("(rI) [{pages} pages] near-cap"),
    );
    let (results, heap, net, big_depth) = in_block_probed(
        &chain,
        vec![
            Item::Signed(funding_big[0].clone()),
            Item::Raw(xt_big(gas_big)),
        ],
        || chain_length(root_big),
    );
    println!(
        "(rI) [{pages} pages] near-cap eth create ({addresses} access-list addresses, payload {} B \
         of {cap}): chain below the root in the block {big_depth}, block import high-water {:.3} \
         MiB (net {:.3} MiB)",
        big_payload(addresses, gas_big).len(),
        mib(heap),
        mib(net)
    );
    assert!(
        matches!(results.get(1), Some(Ok(Ok(())))),
        "(rI) [{pages} pages] the near-cap eth create applies: {results:?}"
    );
    assert!(
        big_depth >= 20,
        "(rI) [{pages} pages] the near-cap eth create in the block runs deep: {big_depth} contracts"
    );
    if at_relaunch(pages) {
        assert!(
            mib(net) <= revive_sigma_mib(),
            "(rI) STOP: near-cap eth create net {:.3} MiB over REVIVE_SIGMA {:.1} MiB",
            mib(net),
            revive_sigma_mib()
        );
    }

    // The same create as a signed `instantiate_with_code` from the census signer. A substrate
    // account must first map itself to its EVM address (`map_account`, which an eth signer gets
    // automatically), so that goes first, at nonce 0. The create's weight limit plus the call's own
    // weight must fit `max_extrinsic`, so the limit is the largest of a ladder below it that applies
    // alone, as the eth path picks its gas. A top-level create's address is `create1` of the
    // signer's address and its signing nonce, 1 here.
    let map: RuntimeCall = pallet_revive::Call::<Runtime>::map_account {}.into();
    let max_extrinsic = <Runtime as frame_system::Config>::BlockWeights::get()
        .get(DispatchClass::Normal)
        .max_extrinsic
        .expect("a normal extrinsic limit");
    let instantiate = |weight_limit: frame_support::weights::Weight| -> RuntimeCall {
        pallet_revive::Call::<Runtime>::instantiate_with_code {
            value: 0,
            weight_limit,
            storage_deposit_limit: 1_000 * UNIT,
            code: self_creating_initcode(),
            data: Vec::new(),
            salt: None,
        }
        .into()
    };
    let signed_root = {
        use pallet_revive::AddressMapper as _;
        pallet_revive::create1(
            &<Runtime as pallet_revive::Config>::AddressMapper::to_address(&attacker),
            1,
        )
    };
    let (weight_limit, signed_created) = [2u64, 4, 8, 16]
        .into_iter()
        .map(|part| max_extrinsic.saturating_div(part))
        .find_map(|weight_limit| {
            match alone(&chain, &[map.clone()], &chain.sign(instantiate(weight_limit), 1), || {
                chain_length(signed_root)
            }) {
                (Ok(Ok(Ok(()))), _, length) => Some((weight_limit, length)),
                (result, _, _) => {
                    println!(
                        "(rI) [{pages} pages] signed create, weight limit {weight_limit:?}: {result:?}"
                    );
                    None
                }
            }
        })
        .expect("some weight limit applies the signed create");
    println!(
        "(rI) [{pages} pages] signed create, weight limit {weight_limit:?}: chain below the root \
         {signed_created}"
    );
    assert!(
        signed_created >= 20,
        "(rI) [{pages} pages] the signed chain runs deep: {signed_created} contracts"
    );
    let (results, heap, net, signed_in_block_depth) = in_block_probed(
        &chain,
        vec![Item::Signed(map), Item::Signed(instantiate(weight_limit))],
        || chain_length(signed_root),
    );
    assert!(
        matches!(results.first(), Some(Ok(Ok(())))),
        "(rI) [{pages} pages] the signer maps its account: {results:?}"
    );
    assert!(
        matches!(results.get(1), Some(Ok(Ok(())))),
        "(rI) [{pages} pages] the signed create applies: {results:?}"
    );
    println!(
        "(rI) [{pages} pages] signed instantiate_with_code: chain below the root in the block \
         {signed_in_block_depth}, block import high-water {:.3} MiB (net {:.3} MiB)",
        mib(heap),
        mib(net)
    );
    assert!(
        signed_in_block_depth >= 20,
        "(rI) [{pages} pages] the signed create in the block runs deep: {signed_in_block_depth} \
         contracts"
    );
    if at_relaunch(pages) {
        assert!(
            mib(net) <= revive_sigma_mib(),
            "(rI) STOP: signed create net {:.3} MiB over REVIVE_SIGMA {:.1} MiB",
            mib(net),
            revive_sigma_mib()
        );
    }
}

/// Revive census row J: row I's `eth_transact` create in census d's residency-worst block (the
/// 2 MiB + 1 KiB remark on its worst plateau and 2,049 B remarks to the block limit), as row G does
/// for a call. The stop is row G's: net ≤ `VM_BLOCK_RESIDENCY` + `REVIVE_SIGMA`.
#[test]
#[ignore = "revive census row: slow, run manually (release)"]
fn rj_revive_top_level_create_in_the_residency_worst_block() {
    for pages in revive_census::HEAP_PAGES {
        rj_revive_top_level_create_in_the_residency_worst_block_at(pages);
    }
}

fn rj_revive_top_level_create_in_the_residency_worst_block_at(pages: u32) {
    use revive_census::*;
    let mut chain = Chain::new();
    revive_census::with_heap(&mut chain, pages);
    let eth = pallet_revive::evm::Account::from_secret_key([0xe2; 32]);
    let funding = [fund(&eth)];
    let xt = |gas: u64| {
        eth_bare(payload(
            &chain,
            &eth,
            None,
            self_creating_initcode(),
            Vec::new(),
            gas,
            0,
        ))
    };
    // The create's root is the first contract created at the signer's address. Its gas is row I's,
    // chosen by depth: the first gas that dispatches builds no chain.
    let root = pallet_revive::create1(&eth.address(), 0);
    let (gas, _) = deepest_create_gas(&chain, &funding, xt, root, &format!("(rJ) [{pages} pages]"));
    let remark = |p: usize| -> RuntimeCall {
        frame_system::Call::<Runtime>::remark {
            remark: vec![0u8; p],
        }
        .into()
    };
    let body0 = opaque_body_len(&chain.sign(remark(0), 0));
    let mut items = vec![
        Item::Signed(funding[0].clone()),
        Item::Raw(xt(gas)),
        Item::Signed(remark(2 * MIB as usize + 1024)),
    ];
    items.extend((0..1200).map(|_| Item::Signed(remark(2049usize.saturating_sub(body0)))));
    let (results, heap, net, depth) = in_block_probed(&chain, items, || chain_length(root));
    let included = results.iter().filter(|r| r.is_ok()).count();
    println!(
        "(rJ) [{pages} pages] row I's eth create + census d's residency worst: revive {:?}, chain \
         below the root in the block {depth}, big remark {:?}, {included} included: block import \
         high-water {:.3} MiB (net {:.3} MiB)",
        results.get(1),
        results.get(2),
        mib(heap),
        mib(net)
    );
    assert!(
        matches!(results.get(1), Some(Ok(Ok(())))),
        "(rJ) [{pages} pages] the eth create applies"
    );
    assert!(
        depth >= 20,
        "(rJ) [{pages} pages] the eth create in the block runs deep: {depth} contracts"
    );
    assert!(
        matches!(results.get(2), Some(Ok(Ok(())))),
        "(rJ) [{pages} pages] the big remark applies"
    );
    if at_relaunch(pages) {
        let split = quip_protocol_runtime::configs::VM_BLOCK_RESIDENCY as f64 / MIB as f64
            + revive_sigma_mib();
        assert!(
            mib(net) <= split,
            "(rJ) STOP: net {:.3} MiB over VM_BLOCK_RESIDENCY + REVIVE_SIGMA {split:.1} MiB",
            mib(net)
        );
    }
}

/// Revive census row H: rows E, F and G in one block, as far as the block's weight and length allow.
/// Measured in four layouts (see the body); the heaviest carries the calldata revive-Σ (9 orders and a
/// CREATE chain), the remark, the VM runs and fillers. Contents:
/// row E's worst revive-Σ (`worst_sigma`: calldata of each order with padded code, CREATE chains at
/// each order and a receipt-limit transaction), census k's VM runs, census d's
/// 2 MiB + 1 KiB remark, and 2,049 B remarks to the block limit. Reports what was included of each,
/// which says what limited the block.
#[test]
#[ignore = "revive census row: slow, run manually (release)"]
fn rh_revive_sigma_vm_worst_and_residency_in_one_block() {
    for pages in revive_census::HEAP_PAGES {
        rh_revive_sigma_vm_worst_and_residency_in_one_block_at(pages);
    }
}

fn rh_revive_sigma_vm_worst_and_residency_in_one_block_at(pages: u32) {
    use revive_census::*;
    let mut chain = Chain::new();
    revive_census::with_heap(&mut chain, pages);
    let eth = pallet_revive::evm::Account::from_secret_key([0x81; 32]);
    let eth_plain = pallet_revive::evm::Account::from_secret_key([0x82; 32]);
    let eth_calldata = pallet_revive::evm::Account::from_secret_key([0x83; 32]);
    let (funding, funding_plain, funding_calldata) =
        ([fund(&eth)], [fund(&eth_plain)], [fund(&eth_calldata)]);
    let worst = worst_sigma(&mut chain, &eth, &funding, 0x21);
    let plain = plain_sigma(&mut chain, &eth_plain, &funding_plain, 0x11);
    let calldata = calldata_sigma(&mut chain, &eth_calldata, &funding_calldata, 0x31);
    let (vm_calls, _, _, _) = census_k_vm_runs(&chain, SHIPPED_CAP, max_steps());
    let remark = |p: usize| -> RuntimeCall {
        frame_system::Call::<Runtime>::remark {
            remark: vec![0u8; p],
        }
        .into()
    };
    let body0 = opaque_body_len(&chain.sign(remark(0), 0));
    // The groups a layout puts in its block, in order; each records where it starts.
    #[derive(Clone, Copy, PartialEq)]
    enum Group {
        Revive,
        Big,
        Vm,
        Fillers,
    }
    // Four layouts. The block's weight and length decide what fits, so each is measured:
    // - the pinned revive-Σ (9 plain orders), then census d's 2 MiB + 1 KiB remark, the VM runs and
    //   fillers: the mixed block that motivated R2 (f0a64ca measured 97.77 MiB), kept as a
    //   regression case;
    // - the largest revive-Σ measured to share a block with the remark (9 orders with calldata of
    //   their order and a CREATE chain), then the remark, the VM runs and fillers: the heaviest
    //   block measured;
    // - the worst revive-Σ first, then the VM runs, the remark and fillers;
    // - the remark first, then the worst revive-Σ right after it, the VM runs and fillers.
    let layouts: Vec<(&str, &[RuntimeCall], Vec<UncheckedExtrinsic>, Vec<Group>)> = vec![
        (
            "pinned revive-Σ, then the remark, VM runs and fillers",
            &funding_plain,
            plain.clone(),
            vec![Group::Revive, Group::Big, Group::Vm, Group::Fillers],
        ),
        (
            "calldata revive-Σ, then the remark, VM runs and fillers",
            &funding_calldata,
            calldata.clone(),
            vec![Group::Revive, Group::Big, Group::Vm, Group::Fillers],
        ),
        (
            "worst revive-Σ first, then VM runs, the remark and fillers",
            &funding,
            worst.clone(),
            vec![Group::Revive, Group::Vm, Group::Big, Group::Fillers],
        ),
        (
            "the remark first, then the worst revive-Σ, VM runs and fillers",
            &funding,
            worst.clone(),
            vec![Group::Big, Group::Revive, Group::Vm, Group::Fillers],
        ),
    ];
    let mut heaviest = 0u32;
    for (name, funding, revive, order) in layouts {
        let mut items = vec![Item::Signed(funding[0].clone())];
        let mut spans = Vec::new();
        for group in &order {
            let start = items.len();
            match group {
                Group::Revive => items.extend(revive.iter().cloned().map(Item::Raw)),
                Group::Big => items.push(Item::Signed(remark(2 * MIB as usize + 1024))),
                Group::Vm => items.extend(vm_calls.iter().cloned().map(Item::Signed)),
                Group::Fillers => items.extend(
                    (0..1200).map(|_| Item::Signed(remark(2049usize.saturating_sub(body0)))),
                ),
            }
            spans.push((*group, start, items.len() - start));
        }
        let (results, heap, net) = in_block(&chain, items);
        heaviest = heaviest.max(heap);
        // (attempted, included, dispatched successfully) for a group. A builder that stops after
        // `MAX_SKIPPED_TRANSACTIONS` refusals leaves the rest unattempted.
        let tally = |group: Group| {
            let (_, start, count) = *spans.iter().find(|(g, _, _)| *g == group).expect("group");
            let attempted: Vec<_> = results.iter().skip(start).take(count).collect();
            (
                attempted.len(),
                count,
                attempted.iter().filter(|r| r.is_ok()).count(),
                attempted.iter().filter(|r| matches!(r, Ok(Ok(())))).count(),
            )
        };
        let (revive_try, revive_n, revive_in, revive_ok) = tally(Group::Revive);
        let (_, _, _, big_ok) = tally(Group::Big);
        let (vm_try, vm_n, vm_in, _) = tally(Group::Vm);
        let (filler_try, _, filler_in, _) = tally(Group::Fillers);
        let refusals: std::collections::BTreeSet<String> = results
            .iter()
            .filter_map(|r| r.as_ref().err().map(|e| format!("{e:?}")))
            .collect();
        println!(
            "(rH) [{pages} pages] {name}: revive-Σ {revive_ok} dispatched / {revive_in} included / \
             {revive_try} attempted of {revive_n}, big remark {}, VM runs {vm_in} included / {vm_try} \
             attempted of {vm_n}, fillers {filler_in} included / {filler_try} attempted; refusals \
             {refusals:?}: block import high-water {:.3} MiB (net {:.3} MiB)",
            big_ok == 1,
            mib(heap),
            mib(net)
        );
        assert!(
            refusals
                .iter()
                .all(|r| r.contains("ExhaustsResources") || r.contains("Future")),
            "(rH) {name}: only resource refusals: {refusals:?}"
        );
        if order[0] == Group::Revive {
            // Revive-Σ leads: all of it dispatches, and most of the VM runs follow.
            assert_eq!(
                revive_ok, revive_n,
                "(rH) {name}: every revive transaction dispatches"
            );
            assert!(
                vm_in * 10 >= vm_n * 9,
                "(rH) {name}: at least 90 % of the VM runs are included"
            );
        } else {
            assert_eq!(big_ok, 1, "(rH) {name}: the big remark applies");
        }
        if order == [Group::Revive, Group::Big, Group::Vm, Group::Fillers] {
            // The regression case carries everything, as f0a64ca measured it.
            assert_eq!(big_ok, 1, "(rH) {name}: the big remark applies");
            assert!(
                filler_in >= 100,
                "(rH) {name}: the fillers reach the block's limit: {filler_in}"
            );
        }
        if at_relaunch(pages) {
            assert!(
                mib(heap) <= HEAP_MIB * 0.75,
                "(rH) STOP: {name}: high-water {:.3} MiB leaves under 25 % of the {HEAP_MIB} MiB heap \
                 free",
                mib(heap)
            );
        }
    }
    println!(
        "(rH) [{pages} pages] heaviest layout: {:.3} MiB",
        mib(heaviest)
    );
}
