//! W8 (QUI-2543): the lookup-chain shapes `pallet-xqvm`'s benchmarks measure
//! and the runtime's guard test prices -- one-step opcodes whose work is a
//! lookup, each walked as a dependent chain over a structure built just under
//! the VM memory cap. The benchmark programs are built in `benchmarking`;
//! the sizes and the steps a link charges live here so the runtime can read
//! them without the benchmark feature.

/// The data structure a W8 lookup-chain bench (QUI-2543) builds before its
/// chain, and walks with one opcode per link.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChainShape {
    /// `GETLINE` on a model: a sparse-map lookup per link.
    ModelLine,
    /// `PUSH j; GETQUAD` on a model: a sparse-map lookup per link.
    ModelQuad,
    /// `PUSH col; COLSUM; POP` over a model grid: a full column per link,
    /// consecutive cells `SCAN_COLUMNS` (11) keys apart.
    ColumnScan,
    /// As `ColumnScan`, with consecutive cells `SCAN_COLUMNS_WIDE` (144) keys
    /// apart, so every cell is in a different internal node's subtree.
    ColumnScanWide,
    /// `GETLINE` on an integer sample: a vec index per link.
    IntegerSample,
    /// `VECGET` on a `vec<int>`: a vec index per link.
    Vector,
}

/// Columns of the `ColumnScan` grid: consecutive cells of a column are this
/// many keys apart, past one `BTreeMap` node's eleven, so a column walk does
/// not stay in one leaf.
pub const SCAN_COLUMNS: i64 = 11;

/// Columns of the `ColumnScanWide` grid (claude R8 on W8): a `BTreeMap`
/// subtree of height one -- an internal node and its at most 12 leaves --
/// holds at most 12 * 11 + 11 = 143 keys, so cells 144 keys apart never share
/// one and every lookup of a column walk descends through a different
/// internal node. About the square root of the grid at 1 MiB (22,931 cells),
/// so a column is still about 159 cells long.
pub const SCAN_COLUMNS_WIDE: i64 = 144;

/// The columns of a grid shape's model under `max_memory`: its stride, or the
/// whole grid when the cap holds fewer cells (the mock's 1 KiB).
pub fn chain_columns(shape: ChainShape, max_memory: u64) -> i64 {
    let stride = match shape {
        ChainShape::ColumnScanWide => SCAN_COLUMNS_WIDE,
        _ => SCAN_COLUMNS,
    };
    stride.min(chain_size(shape, max_memory))
}

/// The structure's entry count: as many as fit in seven eighths of the VM's
/// memory cap at `bytes` each, leaving the rest to the registers, the stack
/// and allocator rounding.
fn chain_entries(max_memory: u64, bytes: u64) -> i64 {
    let budget = (max_memory / 8).saturating_mul(7).saturating_sub(256);
    i64::try_from(budget / bytes).unwrap_or(i64::MAX).max(2)
}

/// The smallest step `>= from` coprime to `n`, so `x -> x * step mod n` and
/// `x -> x + step mod n` are permutations (the latter a single cycle).
#[cfg(feature = "runtime-benchmarks")]
pub(crate) fn coprime_step(n: i64, from: i64) -> i64 {
    fn gcd(a: i64, b: i64) -> i64 {
        if b == 0 {
            a
        } else {
            gcd(b, a % b)
        }
    }
    let mut step = from.max(1);
    while gcd(step, n) != 1 {
        step += 1;
    }
    step
}

/// The entry count a shape uses under `max_memory`.
pub fn chain_size(shape: ChainShape, max_memory: u64) -> i64 {
    match shape {
        // A variable (8 B) and a linear entry (32 B) each.
        ChainShape::ModelLine | ChainShape::ColumnScan | ChainShape::ColumnScanWide => {
            chain_entries(max_memory, 40)
        }
        // A variable (8 B) and a quadratic entry (48 B) each.
        ChainShape::ModelQuad => chain_entries(max_memory, 56),
        // One 8 B assignment each.
        ChainShape::IntegerSample => chain_entries(max_memory, 8),
        // 16 B a `VECPUSH`, at most 65,536 elements: 57,328 at 1 MiB.
        ChainShape::Vector => chain_entries(max_memory, 16).min(65_536),
    }
}

/// Steps the VM charges per link of `shape`'s chain under `max_memory`.
pub fn chain_steps_per_link(shape: ChainShape, max_memory: u64) -> u64 {
    use xqvm::metering::{
        BASE_STEPS, GRID_CELL_STEPS, MODEL_LOOKUP_STEPS, MODEL_QUAD_LOOKUP_STEPS, VEC_LOOKUP_STEPS,
    };
    match shape {
        ChainShape::ModelLine => BASE_STEPS + MODEL_LOOKUP_STEPS,
        ChainShape::ModelQuad => 2 * BASE_STEPS + MODEL_QUAD_LOOKUP_STEPS,
        ChainShape::ColumnScan | ChainShape::ColumnScanWide => {
            let rows = (chain_size(shape, max_memory) / chain_columns(shape, max_memory)) as u64;
            3 * BASE_STEPS + rows * GRID_CELL_STEPS
        }
        ChainShape::IntegerSample | ChainShape::Vector => BASE_STEPS + VEC_LOOKUP_STEPS,
    }
}

/// The one-step opcodes in a link besides the lookup itself (claude R8 on
/// W8): the `PUSH j` before `GETQUAD`, the `PUSH col` and `POP` around
/// `COLSUM`. Each costs about one `execute_step` step and charges one step,
/// so the runtime's guard takes them out before holding the lookup to its own
/// steps.
pub fn chain_non_lookup_ops(shape: ChainShape) -> u64 {
    match shape {
        ChainShape::ModelQuad => 1,
        ChainShape::ColumnScan | ChainShape::ColumnScanWide => 2,
        ChainShape::ModelLine | ChainShape::IntegerSample | ChainShape::Vector => 0,
    }
}

/// Every shape, in benchmark order.
pub const ALL_SHAPES: [ChainShape; 6] = [
    ChainShape::ModelLine,
    ChainShape::ModelQuad,
    ChainShape::ColumnScan,
    ChainShape::ColumnScanWide,
    ChainShape::IntegerSample,
    ChainShape::Vector,
];
