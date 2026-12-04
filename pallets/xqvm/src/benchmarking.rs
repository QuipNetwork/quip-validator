//! Benchmarking setup for pallet-xqvm.

use super::*;

#[allow(unused)]
use crate::Pallet as Xqvm;
use alloc::vec::Vec;
use frame_benchmarking::v2::*;
use frame_support::traits::fungible::{Inspect, Mutate};
use frame_support::traits::Get as _;
use frame_support::BoundedVec;
use frame_system::RawOrigin;
use sp_runtime::traits::Hash as _;
use sp_runtime::traits::Saturating as _;
use xqvm::{InstructionBuilder, Program};

/// Byte length of the XQBC wire-format header emitted by `Program::encode`.
const XQBC_HEADER_LEN: usize = 15;

/// The `HALT` opcode byte.
const HALT_OPCODE: u8 = 0xFF;

/// Opcode bytes for the hand-assembled shape below, which is assembled
/// directly so its block count and byte length are exact.
const TARGET_OPCODE: u8 = 0x00;
/// `JUMP` with a two-byte big-endian label: the index of the `TARGET` it
/// names, counting from 0 in program order.
const JUMP2_OPCODE: u8 = 0x03;
const NEXT_OPCODE: u8 = 0x07;
const RANGE_OPCODE: u8 = 0x08;
const PUSH1_OPCODE: u8 = 0x11;
const NOP_OPCODE: u8 = 0xF0;

/// Upper bounds of the block component and the nesting the shape uses.
/// Constants because `Linear` needs one; the benchmark asserts they do not
/// exceed the configured `MaxProgramBlocks`/`MaxLoopDepth`, which is where
/// the bounds actually live.
const MAX_BENCH_BLOCKS: u32 = 2_048;
const MAX_BENCH_LOOP_DEPTH: u32 = 32;

/// Upper bound of the `execute` output-slot component (W1-008 part 2). A
/// constant because `Linear` needs one; the benchmark asserts it does not
/// exceed the configured `MaxOutputSlots`, which is where the bound lives.
const MAX_BENCH_OUTPUT_SLOTS: u32 = 256;

/// Bytes of one loop level in the shape: `PUSH1 0; PUSH1 1; RANGE` opening
/// it and `NEXT` closing it.
const LOOP_LEVEL_BYTES: usize = 6;

/// Body bytes `build_blocks_program` needs for `blocks` blocks: `n` loop
/// levels at `LOOP_LEVEL_BYTES` each, then `t = blocks - 2n` `TARGET`s
/// chained by `t - 1` three-byte `JUMP2`s (`6n + 4t - 3`), with `n` as deep as
/// `MAX_BENCH_LOOP_DEPTH` and the block count allow.
fn blocks_shape(blocks: usize) -> (usize, usize, usize) {
    if blocks == 1 {
        return (0, 0, 0);
    }
    let nesting = (MAX_BENCH_LOOP_DEPTH as usize).min((blocks - 1) / 2);
    let targets = blocks - 2 * nesting;
    (
        nesting,
        targets,
        LOOP_LEVEL_BYTES * nesting + 4 * targets - 3,
    )
}

/// Build a program of exactly `target_len` bytes with exactly `blocks` basic
/// blocks (as `ControlFlowShape` counts them), the shape the structural gate
/// does the most work for at that block count.
///
/// What `store_program` spends, since QUI-2516 replaced xqvm's full checker
/// with the structural gate (`crate::structural_gate`):
///
/// * `Program::decode`, the canonical re-encode and `ControlFlowShape` each
///   walk the bytes once: a cost per byte, whatever the opcodes are;
/// * `LoopNestingPhase` walks the instructions once with a stack of open
///   loops: per instruction;
/// * `JumpSpanPhase` checks every jump against the loop body it sits in, with
///   a binary search over the loop and target offsets: per jump, times the
///   logarithm of their count. That is the one term that is not linear in
///   bytes, and jumps are bounded by the block count (each needs a `TARGET`,
///   and each `TARGET` is a block leader).
///
/// The full checker's control-flow graph -- about 3 KiB and a microsecond per
/// block natively, and its re-walk of every loop region once per enclosing
/// loop -- is gone from `store_program`. mythos measured the gate natively
/// and saw no block-count effect over the byte cost (`audit-evidence/
/// 2026-11-25-mythos-checker-removal/`).
///
/// The shape: `n` nested `RANGE` loops, as deep as `MAX_BENCH_LOOP_DEPTH` and
/// the block count allow, around a chain `TARGET 0; JUMP2 1; TARGET 1;
/// JUMP2 2; ...; TARGET t-1` -- every block but the loop leaders carries a
/// jump, each a forward jump inside the innermost loop body (so the gate
/// admits it) that `JumpSpanPhase` must search for -- then `NOP` padding and
/// `HALT`. Each loop level is two leaders (after `RANGE`, after `NEXT`); a
/// `JUMP2` is followed by its own target, so it adds no leader; the first
/// `TARGET` shares the leader the last `RANGE` made. So `blocks = 2n + t`.
/// Under the full checker the shape was a run of unreferenced `TARGET`s, the
/// most CFG work per block; jumps are now what costs per block.
fn build_blocks_program(target_len: u32, blocks: u32) -> Vec<u8> {
    let len = target_len as usize;
    assert!(
        len > XQBC_HEADER_LEN,
        "minimum encoded program is header + HALT"
    );
    assert!(blocks >= 1, "every program has at least its entry block");
    let body = len - XQBC_HEADER_LEN - 1;
    let blocks = blocks as usize;
    let (nesting, targets, needed) = blocks_shape(blocks);
    assert!(
        needed <= body,
        "{blocks} blocks need {needed} body bytes; {body} available"
    );

    let mut code = Vec::with_capacity(body + 1);
    for _ in 0..nesting {
        code.extend_from_slice(&[PUSH1_OPCODE, 0, PUSH1_OPCODE, 1, RANGE_OPCODE]);
    }
    for label in 0..targets {
        code.push(TARGET_OPCODE);
        if label + 1 < targets {
            let next = u16::try_from(label + 1).expect("blocks <= MaxProgramBlocks fit a u16");
            code.push(JUMP2_OPCODE);
            code.extend_from_slice(&next.to_be_bytes());
        }
    }
    code.extend(core::iter::repeat_n(NEXT_OPCODE, nesting));
    code.resize(body, NOP_OPCODE);
    code.push(HALT_OPCODE);
    let bytes = Program::new(code).encode();

    assert_eq!(
        bytes.len(),
        len,
        "program must land on the requested length"
    );
    let decoded = Program::decode(&bytes).expect("well-formed container");
    let shape = ControlFlowShape::of(decoded.code());
    assert_eq!(
        shape.blocks as usize, blocks,
        "shape must have the requested blocks"
    );
    assert_eq!(
        shape.loop_depth as usize, nesting,
        "shape must nest as computed"
    );
    crate::structural_gate(&decoded)
        .expect("forward jumps inside the innermost loop body pass the gate");
    bytes
}

/// The most blocks `build_blocks_program` fits in a `target_len`-byte
/// program, capped at `blocks`.
fn fitting_blocks(target_len: u32, blocks: u32) -> u32 {
    let body = (target_len as usize).saturating_sub(XQBC_HEADER_LEN + 1);
    let mut b = blocks.max(1);
    while b > 1 && blocks_shape(b as usize).2 > body {
        b -= 1;
    }
    b
}

/// Build a valid XQVM program whose encoded byte length equals
/// `target_len`.
///
/// Layout: XQBC header + (target_len - XQBC_HEADER_LEN - 1) NOPs + HALT.
/// NOP and HALT are one byte each, so the encoded length is exact.
/// Minimum `target_len` is `XQBC_HEADER_LEN + 1` (header + HALT).
fn build_padded_program(target_len: u32) -> Vec<u8> {
    let len = target_len as usize;
    assert!(
        len > XQBC_HEADER_LEN,
        "minimum encoded program is header + HALT"
    );

    let mut b = InstructionBuilder::new();
    for _ in 0..(len - XQBC_HEADER_LEN - 1) {
        b.emit_nop();
    }
    b.emit_halt();
    let bytes = b.build().expect("NOP* HALT is a valid program").encode();

    assert_eq!(bytes.len(), len);
    assert!(
        Program::decode(&bytes).is_ok(),
        "program must round-trip through decode"
    );
    bytes
}

/// Build a valid XQVM program of exactly `target_len` bytes that halts on its
/// first step.
///
/// `HALT` comes first and the remaining bytes are NOPs, so decoding walks the
/// whole instruction stream while execution stops immediately. That separates
/// the per-byte decode cost from the per-step execution cost.
fn build_halt_first_program(target_len: u32) -> Vec<u8> {
    let len = target_len as usize;
    assert!(
        len > XQBC_HEADER_LEN,
        "minimum encoded program is header + HALT"
    );

    let mut b = InstructionBuilder::new();
    b.emit_halt();
    for _ in 0..(len - XQBC_HEADER_LEN - 1) {
        b.emit_nop();
    }
    let bytes = b.build().expect("HALT NOP* is a valid program").encode();

    assert_eq!(bytes.len(), len);
    assert!(
        Program::decode(&bytes).is_ok(),
        "program must round-trip through decode"
    );
    bytes
}

/// Build a fixed-length program that executes `iterations` loop steps.
///
/// `PUSH 0; PUSH iterations; RANGE; NEXT; HALT`, then padded with unreachable
/// NOPs to a constant encoded length so that varying `iterations` changes the
/// step count without changing the decode cost. `PUSH` is variable-width, so
/// the padding is what holds the length constant.
fn build_counted_loop_program(iterations: u32) -> Vec<u8> {
    /// Fixed encoded length for every counted-loop program. Comfortably above
    /// the longest `PUSH8` encoding of the loop bound.
    const LOOP_PROGRAM_LEN: usize = 64;

    let mut b = InstructionBuilder::new();
    b.emit_push(0);
    b.emit_push(i64::from(iterations));
    b.emit_range();
    b.emit_next();
    b.emit_halt();
    let core = b.build().expect("counted loop is a valid program").encode();

    assert!(
        core.len() <= LOOP_PROGRAM_LEN,
        "counted loop must fit the fixed length"
    );

    // Pad after HALT: scanned by decode, never executed.
    let mut b = InstructionBuilder::new();
    b.emit_push(0);
    b.emit_push(i64::from(iterations));
    b.emit_range();
    b.emit_next();
    b.emit_halt();
    for _ in 0..(LOOP_PROGRAM_LEN - core.len()) {
        b.emit_nop();
    }
    let bytes = b.build().expect("padded counted loop is valid").encode();

    assert_eq!(bytes.len(), LOOP_PROGRAM_LEN);
    assert!(
        Program::decode(&bytes).is_ok(),
        "program must round-trip through decode"
    );
    bytes
}

use crate::lookup_chain::{
    chain_columns, chain_size, coprime_step, energy_insert_step, energy_shape, energy_sparse_terms,
    scatter_index, scatter_step, ChainShape,
};

/// A W8 lookup-chain program (QUI-2543): build `shape`'s structure, just
/// under the VM's memory cap, then walk `links` links of it, fully unrolled.
///
/// The structure is filled in a pseudo-random insertion order (`j * a mod
/// n`), and each entry holds the index of the next one to read (`k + s mod
/// n`, one cycle through every entry), so every lookup depends on the one
/// before it. `s` is `scatter_step` (W8h): the walk jumps across the
/// structure and no visit within 512 of another (about L1's reuse window;
/// W8n) lands within two cache lines or one `BTreeMap` leaf of it, so no
/// prefetch and no warm path. The write
/// shapes and `ENERGY`'s `j`s visit `scatter_index` the same way. `links` is
/// the measured component; the structure is the same at every point, so the
/// slope is the cost of running one link: its dispatch, its program bytes'
/// load and decode, and its lookup. Building and storing the program is
/// setup, outside the timed block (`setup_chain`, W8o).
pub(crate) fn build_chain_program(shape: ChainShape, max_memory: u64, links: u32) -> Vec<u8> {
    use xqvm::{Instruction as I, Register as R};
    let n = chain_size(shape, max_memory);
    let mut b = InstructionBuilder::new();
    let (s0, s1) = (R(0), R(1));
    // The fill loop: for j in 0..count, push `k = j * a mod m` (and for the
    // pointer shapes `next = k + s mod m`) and store it. Its order only
    // decides where the structure's nodes are allocated; the read chains'
    // visits scatter in key space (`scatter_step`), and keys far apart sit in
    // different nodes, so the visits scatter in address too, whatever this
    // order. `ENERGY`, which walks in key order, inserts its terms scattered
    // instead (`energy_insert_step`).
    let fill = |b: &mut InstructionBuilder,
                count: i64,
                m: i64,
                store: &dyn Fn(&mut InstructionBuilder)| {
        let a = coprime_step(m, m / 3 + 1);
        b.emit_push(0).emit_push(count).emit(I::Range {});
        b.emit(I::LVal { reg: s1 }).emit(I::Load { reg: s1 });
        b.emit_push(a)
            .emit(I::Mul {})
            .emit_push(m)
            .emit(I::Modulo {});
        store(b);
        b.emit(I::Next {});
    };
    let next = |b: &mut InstructionBuilder, m: i64| {
        let step = scatter_step(m);
        b.emit(I::Copy {})
            .emit_push(step)
            .emit(I::Add {})
            .emit_push(m)
            .emit(I::Modulo {});
    };
    match shape {
        ChainShape::ModelLine => {
            b.emit_push(n).emit(I::Bqmx { reg: s0 });
            fill(&mut b, n, n, &|b| {
                next(b, n);
                b.emit(I::SetLine { reg: s0 });
            });
            b.emit_push(0);
            for _ in 0..links {
                b.emit(I::GetLine { reg: s0 });
            }
        }
        ChainShape::ModelQuad => {
            // Pairs `(k, n - 1)` for `k < n - 1`, each holding the next `k`.
            let m = n - 1;
            b.emit_push(n).emit(I::Bqmx { reg: s0 });
            fill(&mut b, m, m, &|b| {
                next(b, m);
                b.emit_push(m).emit(I::Swap {});
                b.emit(I::SetQuad { reg: s0 });
            });
            b.emit_push(0);
            for _ in 0..links {
                b.emit_push(m).emit(I::GetQuad { reg: s0 });
            }
        }
        ChainShape::ColumnScan | ChainShape::ColumnScanWide => {
            let columns = chain_columns(shape, max_memory);
            let rows = n / columns;
            let cells = rows * columns;
            b.emit_push(cells).emit(I::Bqmx { reg: s0 });
            // Every cell populated (value 1), so every lookup of a scan hits.
            fill(&mut b, cells, cells, &|b| {
                b.emit_push(1).emit(I::SetLine { reg: s0 });
            });
            b.emit_push(rows)
                .emit_push(columns)
                .emit(I::Resize { reg: s0 });
            for link in 0..links {
                b.emit_push(i64::from(link) % columns);
                b.emit(I::ColSum { reg: s0 }).emit(I::Pop {});
            }
        }
        ChainShape::IntegerSample => {
            // Domain {0, ..., n - 1}: every index is a value it may hold.
            b.emit_push(n).emit_push(n).emit(I::Xsmx { reg: s0 });
            fill(&mut b, n, n, &|b| {
                next(b, n);
                b.emit(I::SetLine { reg: s0 });
            });
            b.emit_push(0);
            for _ in 0..links {
                b.emit(I::GetLine { reg: s0 });
            }
        }
        ChainShape::Vector => {
            // `vec[j] = j + s mod n`, appended in index order.
            let step = scatter_step(n);
            b.emit(I::VecI { reg: s0 });
            b.emit_push(0).emit_push(n).emit(I::Range {});
            b.emit(I::LVal { reg: s1 }).emit(I::Load { reg: s1 });
            b.emit_push(step)
                .emit(I::Add {})
                .emit_push(n)
                .emit(I::Modulo {});
            b.emit(I::VecPush { reg: s0 });
            b.emit(I::Next {});
            b.emit_push(0);
            for _ in 0..links {
                b.emit(I::VecGet { reg: s0 });
            }
        }
        ChainShape::VectorWrite => {
            // A zeroed vec, then writes at independent pseudo-random indices.
            b.emit(I::VecI { reg: s0 });
            b.emit_push(0).emit_push(n).emit(I::Range {});
            b.emit_push(0).emit(I::VecPush { reg: s0 });
            b.emit(I::Next {});
            for link in 0..i64::from(links) {
                b.emit_push(scatter_index(n, link)).emit_push(1);
                b.emit(I::VecSet { reg: s0 });
            }
        }
        ChainShape::SampleWrite | ChainShape::SampleAdd => {
            // An integer sample whose domain fits any number of `+1`s the
            // chain can make at one index.
            b.emit_push(n).emit_push(1 << 20).emit(I::Xsmx { reg: s0 });
            for link in 0..i64::from(links) {
                b.emit_push(scatter_index(n, link)).emit_push(1);
                b.emit(match shape {
                    ChainShape::SampleWrite => I::SetLine { reg: s0 },
                    _ => I::AddLine { reg: s0 },
                });
            }
        }
        ChainShape::EnergyScattered => {
            // Terms `(t, q + scatter_index(n - q, t))`: `i` ascends, `j`
            // scatters.
            // Inserted in scattered order: the `k`-th is term `t = k * st mod
            // q` (`energy_insert_step`).
            let (n, q) = energy_shape(max_memory);
            let a = scatter_step(n - q);
            b.emit_push(n).emit(I::Bqmx { reg: s0 });
            b.emit_push(0).emit_push(q).emit(I::Range {});
            b.emit(I::LVal { reg: s1 }).emit(I::Load { reg: s1 });
            b.emit_push(energy_insert_step(q))
                .emit(I::Mul {})
                .emit_push(q)
                .emit(I::Modulo {});
            // t t -> t j
            b.emit(I::Copy {})
                .emit_push(a)
                .emit(I::Mul {})
                .emit_push(n - q)
                .emit(I::Modulo {})
                .emit_push(q)
                .emit(I::Add {});
            b.emit_push(1).emit(I::SetQuad { reg: s0 });
            b.emit(I::Next {});
            b.emit_push(n).emit(I::Bsmx { reg: R(2) });
            for _ in 0..links {
                b.emit(I::Energy {
                    model: s0,
                    sample: R(2),
                });
                b.emit(I::Pop {});
            }
        }
        ChainShape::EnergySparse => {
            // Terms `(i_t, j_t)` from `energy_sparse_terms`: the `i`s at
            // irregular gaps of 16 to 63 values, the `j`s scattered over the
            // upper half. Inserted in `energy_insert_step` order, unrolled:
            // `i_t` is a prefix sum the VM could not form out of order.
            let terms = energy_sparse_terms(max_memory);
            let q = terms.len() as i64;
            let step = energy_insert_step(q);
            b.emit_push(n).emit(I::Bqmx { reg: s0 });
            for k in 0..q {
                let (i, j) = terms[(k * step % q) as usize];
                b.emit_push(i).emit_push(j).emit_push(1);
                b.emit(I::SetQuad { reg: s0 });
            }
            b.emit_push(n).emit(I::Bsmx { reg: R(2) });
            for _ in 0..links {
                b.emit(I::Energy {
                    model: s0,
                    sample: R(2),
                });
                b.emit(I::Pop {});
            }
        }
    }
    b.emit_halt();
    b.build().expect("a lookup-chain program is valid").encode()
}

/// Store `shape`'s chain program of `c` links, built under the VM memory
/// cap, and return the caller and the program's hash (W8o). The chain
/// benches call this before their timed block: the build, the hash and the
/// insert are setup no on-chain program pays, and building a write shape's
/// links costs more per link than running them (architect R4 on the second
/// bot run).
pub(crate) fn setup_chain<T: Config>(shape: ChainShape, c: u32) -> (T::AccountId, T::Hash) {
    let caller: T::AccountId = whitelisted_caller();
    let bytecode = build_chain_program(shape, T::MaxVmMemory::get(), c);
    let hash = T::Hashing::hash(&bytecode);
    let bounded: BoundedVec<u8, T::MaxProgramSize> = bytecode
        .try_into()
        .expect("chain program fits MaxProgramSize");
    crate::Programs::<T>::insert(hash, bounded);
    (caller, hash)
}

#[benchmarks]
mod benchmarks {
    use super::*;

    /// Fund `who` well past any deposit a benchmarked program can cost, so
    /// the hold in `store_program` is never what fails.
    fn fund<T: Config>(who: &T::AccountId) {
        let existential = <T::Currency as Inspect<T::AccountId>>::minimum_balance();
        let deposit = Pallet::<T>::deposit_for(T::MaxProgramSize::get());
        let target = existential
            .saturating_add(deposit)
            .saturating_mul(1_000u32.into());
        let _ = T::Currency::set_balance(who, target);
    }

    /// Cost of `store_program` in its two dimensions: `s` bytes to decode,
    /// re-encode and walk through the structural gate, and `b` basic blocks,
    /// almost every one carrying a jump the gate's jump-span phase searches
    /// for (`build_blocks_program`).
    ///
    /// FRAME varies one component with the others at their maximum, so the
    /// `s` series is 2,048 blocks at full nesting plus `NOP` padding (the
    /// per-byte slope) and the `b` series is 64 KiB with a growing block and
    /// jump count (the per-block slope). Below 8,141 B the maximum block
    /// count does not fit and is clamped to what does (`fitting_blocks`);
    /// that bends the first few of fifty `s` points and nothing else.
    ///
    /// Whether `b` stays a priced, refunded component: it is kept, because
    /// jumps -- the gate's one term that is not linear in bytes -- are bounded
    /// by it. mythos saw no block-count effect natively; if the reference
    /// machine also fits a negligible per-block slope, `b` can be dropped in a
    /// later change, which would also drop the `MaxProgramBlocks` pre-charge
    /// and its refund.
    #[benchmark]
    fn store_program(s: Linear<16, { 65_536 }>, b: Linear<1, MAX_BENCH_BLOCKS>) {
        assert!(
            MAX_BENCH_BLOCKS <= T::MaxProgramBlocks::get(),
            "benchmark block range must stay within MaxProgramBlocks"
        );
        assert!(
            MAX_BENCH_LOOP_DEPTH <= T::MaxLoopDepth::get(),
            "benchmark nesting must stay within MaxLoopDepth"
        );
        let caller: T::AccountId = whitelisted_caller();
        fund::<T>(&caller);
        let bytecode = build_blocks_program(s, fitting_blocks(s, b));
        let bounded: BoundedVec<u8, T::MaxProgramSize> =
            bytecode.try_into().expect("s <= MaxProgramSize");

        #[extrinsic_call]
        store_program(RawOrigin::Signed(caller), bounded);
    }

    /// Cost of `execute` as a function of stored program length, with
    /// execution itself held to a single step.
    ///
    /// The program is `HALT` followed by `s - XQBC_HEADER_LEN - 1` NOPs, so
    /// the VM stops at step 1 while `Program::decode` still walks all `s`
    /// bytes. Decoding rebuilds the jump table through `checker::scan`,
    /// which is linear in instruction count; NOPs are one byte each, so this
    /// is the worst case per byte.
    #[benchmark]
    fn execute(s: Linear<16, { 65_536 }>, o: Linear<0, { MAX_BENCH_OUTPUT_SLOTS }>) {
        assert!(
            MAX_BENCH_OUTPUT_SLOTS <= T::MaxOutputSlots::get(),
            "benchmark output-slot range must stay within MaxOutputSlots"
        );
        let caller: T::AccountId = whitelisted_caller();

        let bytecode = build_halt_first_program(s);
        let hash = T::Hashing::hash(&bytecode);
        let bounded: BoundedVec<u8, T::MaxProgramSize> =
            bytecode.try_into().expect("s <= MaxProgramSize");
        crate::Programs::<T>::insert(&hash, bounded);

        let calldata: BoundedVec<i64, T::MaxCallDataLen> = BoundedVec::default();

        // `o` declared output slots are pre-charged and not refunded, so the
        // benchmark declares them on the call. The HALT-first program writes
        // none; the cost measured is sizing and returning the output vector.
        #[extrinsic_call]
        execute(RawOrigin::Signed(caller), hash, calldata, o, 1u64);
    }

    /// Cost of `execute` as a function of executed steps, with program length
    /// held constant.
    ///
    /// The program is a `RANGE` loop with an empty body, so each iteration is
    /// a single `NEXT`, and the encoding is padded to a fixed length so the
    /// per-byte decode cost measured by `execute(s)` does not leak into this
    /// slope.
    ///
    /// `NEXT` is the most expensive of the cheaply-constructible opcodes, so
    /// it is the right floor to calibrate against: it charges one step like
    /// `NOP`, the unit a step is defined as, but costs more to dispatch.
    ///
    /// Since xqvm 0.4.0 the floor is also a ceiling for the opcodes it does
    /// not reach. Operand-scaling opcodes no longer run unbounded work for
    /// one step (QUI-1056); they charge additional steps in proportion to
    /// the work, each unit calibrated upstream so that it is not cheaper
    /// than the operation it stands for. Pricing every step at this slope is
    /// therefore conservative for them too.
    #[benchmark]
    fn execute_step(t: Linear<0, { 50_000 }>) {
        let caller: T::AccountId = whitelisted_caller();

        let bytecode = build_counted_loop_program(t);
        let hash = T::Hashing::hash(&bytecode);
        let bounded: BoundedVec<u8, T::MaxProgramSize> = bytecode
            .try_into()
            .expect("loop program fits MaxProgramSize");
        crate::Programs::<T>::insert(&hash, bounded);

        let calldata: BoundedVec<i64, T::MaxCallDataLen> = BoundedVec::default();

        // PUSH, PUSH, RANGE, t x NEXT, HALT -- plus headroom, so the step
        // limit is never the binding constraint.
        let step_limit = u64::from(t).saturating_add(16);

        #[extrinsic_call]
        execute(RawOrigin::Signed(caller), hash, calldata, 0u32, step_limit);
    }

    /// W8 (QUI-2543): the timed part of a lookup-chain bench, dispatching
    /// `execute` on a chain program `setup_chain` stored. The runtime checks
    /// each slope, less the link's other opcodes and its program bytes
    /// (charged through `execute(s, o)`), against the steps a link charges at
    /// `XqvmWeightPerStep`.
    fn run_chain<T: Config>(caller: T::AccountId, hash: T::Hash) {
        let calldata: BoundedVec<i64, T::MaxCallDataLen> = BoundedVec::default();
        assert!(Pallet::<T>::execute(
            RawOrigin::Signed(caller).into(),
            hash,
            calldata,
            0,
            T::MaxStepLimit::get(),
        )
        .is_ok());
    }

    /// `GETLINE` on a model just under the VM memory cap (12 steps a link).
    #[benchmark]
    fn execute_model_getline_chain(c: Linear<0, 16_384>) {
        let (caller, hash) = setup_chain::<T>(ChainShape::ModelLine, c);
        #[block]
        {
            run_chain::<T>(caller, hash);
        }
    }

    /// `PUSH j; GETQUAD` on a model just under the VM memory cap (21 steps a
    /// link).
    #[benchmark]
    fn execute_model_getquad_chain(c: Linear<0, 8_192>) {
        let (caller, hash) = setup_chain::<T>(ChainShape::ModelQuad, c);
        #[block]
        {
            run_chain::<T>(caller, hash);
        }
    }

    /// `PUSH col; COLSUM; POP` over the largest grid under the VM memory cap,
    /// 11 columns, so each scan walks every row at a stride of 11 keys.
    #[benchmark]
    fn execute_strided_colsum(c: Linear<0, 128>) {
        let (caller, hash) = setup_chain::<T>(ChainShape::ColumnScan, c);
        #[block]
        {
            run_chain::<T>(caller, hash);
        }
    }

    /// `PUSH col; COLSUM; POP` over the largest grid under the VM memory cap,
    /// 144 columns (claude R8 on W8): each scan walks every row at a stride
    /// of 144 keys, so every cell sits under a different internal node.
    #[benchmark]
    fn execute_strided_colsum_wide(c: Linear<0, 1_024>) {
        let (caller, hash) = setup_chain::<T>(ChainShape::ColumnScanWide, c);
        #[block]
        {
            run_chain::<T>(caller, hash);
        }
    }

    /// `PUSH i; PUSH 1; VECSET` at independent pseudo-random indices of the
    /// largest `vec<int>` under the VM memory cap (6 steps a link).
    #[benchmark]
    fn execute_vecset_scattered(c: Linear<0, 4_096>) {
        let (caller, hash) = setup_chain::<T>(ChainShape::VectorWrite, c);
        #[block]
        {
            run_chain::<T>(caller, hash);
        }
    }

    /// `PUSH i; PUSH 1; SETLINE` at independent pseudo-random indices of the
    /// largest integer sample under the VM memory cap (6 steps a link).
    #[benchmark]
    fn execute_sample_setline_scattered(c: Linear<0, 4_096>) {
        let (caller, hash) = setup_chain::<T>(ChainShape::SampleWrite, c);
        #[block]
        {
            run_chain::<T>(caller, hash);
        }
    }

    /// As `execute_sample_setline_scattered`, with `ADDLINE`.
    #[benchmark]
    fn execute_sample_addline_scattered(c: Linear<0, 4_096>) {
        let (caller, hash) = setup_chain::<T>(ChainShape::SampleAdd, c);
        #[block]
        {
            run_chain::<T>(caller, hash);
        }
    }

    /// `ENERGY; POP` over a model of only quadratic terms whose `j`s scatter
    /// across a sample, the two splitting the VM memory cap (28,664 variables
    /// and 9,554 terms at 1 MiB): `c` evaluations.
    #[benchmark]
    fn execute_energy_scattered(c: Linear<0, 64>) {
        let (caller, hash) = setup_chain::<T>(ChainShape::EnergyScattered, c);
        #[block]
        {
            run_chain::<T>(caller, hash);
        }
    }

    /// `ENERGY; POP` over a model of only quadratic terms whose `i`s are 16 to
    /// 63 variables (128 to 504 B of sample) apart at irregular gaps and
    /// whose `j`s scatter over as many variables above them, so both reads of
    /// a term miss and no stride prefetch helps (kimi R8, W8l): 55,158
    /// variables and 698 terms at 1 MiB, `c` evaluations.
    #[benchmark]
    fn execute_energy_sparse(c: Linear<0, 64>) {
        let (caller, hash) = setup_chain::<T>(ChainShape::EnergySparse, c);
        #[block]
        {
            run_chain::<T>(caller, hash);
        }
    }

    /// `GETLINE` on the largest integer sample under the VM memory cap (9
    /// steps a link).
    #[benchmark]
    fn execute_sample_getline_chain(c: Linear<0, 16_384>) {
        let (caller, hash) = setup_chain::<T>(ChainShape::IntegerSample, c);
        #[block]
        {
            run_chain::<T>(caller, hash);
        }
    }

    /// `VECGET` on the largest `vec<int>` under the VM memory cap, at most
    /// 65,536 elements: 16 B a `VECPUSH` fits 57,328 at 1 MiB (9 steps a link).
    #[benchmark]
    fn execute_vecget_chain(c: Linear<0, 16_384>) {
        let (caller, hash) = setup_chain::<T>(ChainShape::Vector, c);
        #[block]
        {
            run_chain::<T>(caller, hash);
        }
    }

    /// Cost of `remove_program` as a function of stored program length.
    ///
    /// The program is stored through the extrinsic rather than inserted
    /// directly, so the deposit exists and the release path is measured
    /// rather than skipped. A `NOP` sled is the right shape here: removal
    /// reads the bytes to learn their length and neither decodes nor
    /// verifies them, so cost is driven by length alone.
    #[benchmark]
    fn remove_program(s: Linear<16, { 65_536 }>) {
        let caller: T::AccountId = whitelisted_caller();
        fund::<T>(&caller);

        let bytecode = build_padded_program(s);
        let hash = T::Hashing::hash(&bytecode);
        let bounded: BoundedVec<u8, T::MaxProgramSize> =
            bytecode.try_into().expect("s <= MaxProgramSize");

        Xqvm::<T>::store_program(RawOrigin::Signed(caller.clone()).into(), bounded)
            .expect("program stores");

        #[extrinsic_call]
        remove_program(RawOrigin::Signed(caller), hash);
    }

    /// Cost of `evict_program`, the root-origin twin of `remove_program`.
    ///
    /// Benchmarked separately rather than assumed equal: it skips the owner
    /// check and takes a different origin, and a weight that is asserted
    /// rather than measured is the mistake QUI-1054 was about.
    #[benchmark]
    fn evict_program(s: Linear<16, { 65_536 }>) {
        let caller: T::AccountId = whitelisted_caller();
        fund::<T>(&caller);

        let bytecode = build_padded_program(s);
        let hash = T::Hashing::hash(&bytecode);
        let bounded: BoundedVec<u8, T::MaxProgramSize> =
            bytecode.try_into().expect("s <= MaxProgramSize");

        Xqvm::<T>::store_program(RawOrigin::Signed(caller).into(), bounded)
            .expect("program stores");

        #[extrinsic_call]
        evict_program(RawOrigin::Root, hash);
    }

    impl_benchmark_test_suite!(Xqvm, crate::mock::new_test_ext(), crate::mock::Test);
}

/// The W8 chain programs run as built, at the runtime's 1 MiB memory cap as
/// well as the mock's, and each link charges the steps the runtime's guard
/// divides by.
#[cfg(test)]
mod lookup_chain_programs {
    use super::*;
    use crate::lookup_chain::{
        chain_link_instructions, chain_max_links, chain_steps_per_link, ALL_SHAPES,
        CHAIN_STEP_FLOOR,
    };

    fn steps(shape: ChainShape, max_memory: u64, links: u32) -> u64 {
        let program = Program::decode(&build_chain_program(shape, max_memory, links))
            .expect("a well-formed container");
        let mut vm = xqvm::Vm::new();
        vm.set_memory_limit(max_memory)
            .set_step_limit(u64::MAX >> 1);
        if let Err(error) = vm.run(&program) {
            panic!("{shape:?} at {max_memory} B with {links} links: {error:?}");
        }
        vm.steps()
    }

    #[test]
    fn each_chain_runs_under_the_cap_and_charges_its_steps_per_link() {
        for max_memory in [1_024, 1_048_576] {
            for shape in ALL_SHAPES {
                let base = steps(shape, max_memory, 0);
                let per_link = (steps(shape, max_memory, 64) - base) / 64;
                assert_eq!(
                    per_link,
                    chain_steps_per_link(shape, max_memory),
                    "{shape:?} at {max_memory} B"
                );
            }
        }
    }

    /// `chain_max_links` is each bench's real `c` range (claude R8 item 6 on
    /// W8n), read from the benchmarks' own metadata.
    #[test]
    fn each_bench_runs_its_chain_to_chain_max_links() {
        use frame_benchmarking::{BenchmarkParameter, Benchmarking};
        let metadata = <Xqvm<crate::mock::Test> as Benchmarking>::benchmarks(true);
        for shape in ALL_SHAPES {
            let name = match shape {
                ChainShape::ModelLine => "execute_model_getline_chain",
                ChainShape::ModelQuad => "execute_model_getquad_chain",
                ChainShape::ColumnScan => "execute_strided_colsum",
                ChainShape::ColumnScanWide => "execute_strided_colsum_wide",
                ChainShape::IntegerSample => "execute_sample_getline_chain",
                ChainShape::Vector => "execute_vecget_chain",
                ChainShape::VectorWrite => "execute_vecset_scattered",
                ChainShape::SampleWrite => "execute_sample_setline_scattered",
                ChainShape::SampleAdd => "execute_sample_addline_scattered",
                ChainShape::EnergyScattered => "execute_energy_scattered",
                ChainShape::EnergySparse => "execute_energy_sparse",
            };
            let bench = metadata
                .iter()
                .find(|bench| bench.name == name.as_bytes())
                .unwrap_or_else(|| panic!("{name}: no such benchmark"));
            assert_eq!(
                bench.components,
                vec![(BenchmarkParameter::c, 0, chain_max_links(shape))],
                "{name}"
            );
        }
    }

    /// Every chain at its largest `c` and a 1 MiB cap, setup included, fits
    /// `CHAIN_STEP_FLOOR`, and the floor is within 10% of the largest run.
    #[test]
    fn each_chain_at_its_largest_c_fits_the_step_floor() {
        let mut largest = (0, ChainShape::ModelLine);
        for shape in ALL_SHAPES {
            let total = steps(shape, 1_048_576, chain_max_links(shape));
            assert!(
                total <= CHAIN_STEP_FLOOR,
                "{shape:?} at c = {}: {total} steps, over {CHAIN_STEP_FLOOR}",
                chain_max_links(shape)
            );
            if total > largest.0 {
                largest = (total, shape);
            }
        }
        assert!(
            CHAIN_STEP_FLOOR <= largest.0 + largest.0 / 10,
            "CHAIN_STEP_FLOOR {CHAIN_STEP_FLOOR} is loose: the largest run is {:?} at {}",
            largest.1,
            largest.0
        );
    }

    /// W8o: moving the build out of the timed block didn't change what runs.
    /// The program `setup_chain` stores for `VectorWrite` at `c = 3` is the
    /// builder's program, byte for byte.
    #[test]
    fn setup_chain_stores_the_built_program() {
        use crate::mock::{new_test_ext, Test};
        new_test_ext().execute_with(|| {
            let (_, hash) = setup_chain::<Test>(ChainShape::VectorWrite, 3);
            let stored = crate::Programs::<Test>::get(hash).expect("stored");
            let max_memory = <Test as crate::Config>::MaxVmMemory::get();
            assert_eq!(
                stored.into_inner(),
                build_chain_program(ChainShape::VectorWrite, max_memory, 3)
            );
        });
    }

    /// W8q: `chain_link_instructions`, which the runtime's guard credits at
    /// `execute`'s per-byte slope, is what the builder emits: decoding the
    /// program at `chain_max_links` links and at none, the instruction counts
    /// differ by `chain_max_links * chain_link_instructions`, for every shape.
    #[test]
    fn chain_link_instructions_is_the_builders_growth() {
        let instructions = |shape: ChainShape, links: u32| -> u64 {
            let bytes = build_chain_program(shape, 1_048_576, links);
            let program = Program::decode(&bytes).expect("a well-formed container");
            xqvm::InstructionStream::new(program.code()).count() as u64
        };
        for shape in ALL_SHAPES {
            let links = chain_max_links(shape);
            assert_eq!(
                instructions(shape, links) - instructions(shape, 0),
                u64::from(links) * chain_link_instructions(shape),
                "{shape:?}"
            );
        }
    }
}
