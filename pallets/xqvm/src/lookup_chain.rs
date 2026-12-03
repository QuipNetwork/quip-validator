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
    /// `PUSH i; PUSH v; VECSET` on a `vec<int>` at independent pseudo-random
    /// indices: an indexed write per link.
    VectorWrite,
    /// `PUSH i; PUSH v; SETLINE` on an integer sample at independent
    /// pseudo-random indices: an indexed write per link.
    SampleWrite,
    /// As `SampleWrite` with `ADDLINE`, a separate read-modify-write path.
    SampleAdd,
    /// `ENERGY; POP` over a model of only quadratic terms whose `j`s scatter
    /// across a sample at the cap: every term reads the sample twice.
    EnergyScattered,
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
    i64::try_from(chain_budget(max_memory) / bytes)
        .unwrap_or(i64::MAX)
        .max(2)
}

/// Seven eighths of the VM's memory cap, less a small reserve.
fn chain_budget(max_memory: u64) -> u64 {
    (max_memory / 8).saturating_mul(7).saturating_sub(256)
}

/// `EnergyScattered`'s shape under `max_memory`: the model's (and the
/// sample's) variable count `n`, and its quadratic term count `q`. The
/// variables and the sample take half the budget (16 B a variable), the
/// terms the other half (48 B each). Each term is `(t, q + (t * a mod (n -
/// q)))` for `t < q`, so `i` ascends and `j` scatters over the variables
/// above them, and `q < n`.
pub fn energy_shape(max_memory: u64) -> (i64, i64) {
    let budget = chain_budget(max_memory);
    let n = i64::try_from(budget / 32).unwrap_or(i64::MAX).max(4);
    let half = budget.saturating_sub(16 * n as u64);
    let q = i64::try_from(half / 48).unwrap_or(i64::MAX).clamp(1, n - 1);
    (n, q)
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
        ChainShape::Vector | ChainShape::VectorWrite => chain_entries(max_memory, 16).min(65_536),
        // One 8 B assignment each.
        ChainShape::SampleWrite | ChainShape::SampleAdd => chain_entries(max_memory, 8),
        // The model's and the sample's variable count.
        ChainShape::EnergyScattered => energy_shape(max_memory).0,
    }
}

/// Steps the VM charges per link of `shape`'s chain under `max_memory`.
pub fn chain_steps_per_link(shape: ChainShape, max_memory: u64) -> u64 {
    use xqvm::metering::{
        BASE_STEPS, GRID_CELL_STEPS, MODEL_LOOKUP_STEPS, MODEL_QUAD_LOOKUP_STEPS,
        MODEL_QUAD_TERM_STEPS, SAMPLE_COPY_STEPS, VEC_LOOKUP_STEPS, VEC_WRITE_STEPS,
    };
    match shape {
        ChainShape::ModelLine => BASE_STEPS + MODEL_LOOKUP_STEPS,
        ChainShape::ModelQuad => 2 * BASE_STEPS + MODEL_QUAD_LOOKUP_STEPS,
        ChainShape::ColumnScan | ChainShape::ColumnScanWide => {
            let rows = (chain_size(shape, max_memory) / chain_columns(shape, max_memory)) as u64;
            3 * BASE_STEPS + rows * GRID_CELL_STEPS
        }
        ChainShape::IntegerSample | ChainShape::Vector => BASE_STEPS + VEC_LOOKUP_STEPS,
        ChainShape::VectorWrite | ChainShape::SampleWrite | ChainShape::SampleAdd => {
            3 * BASE_STEPS + VEC_WRITE_STEPS
        }
        ChainShape::EnergyScattered => {
            let (n, q) = energy_shape(max_memory);
            2 * BASE_STEPS + n as u64 * SAMPLE_COPY_STEPS + q as u64 * MODEL_QUAD_TERM_STEPS
        }
    }
}

/// The one-step opcodes in a link besides the lookup itself (claude R8 on
/// W8): the `PUSH j` before `GETQUAD`, the `PUSH col` and `POP` around
/// `COLSUM`, the two `PUSH`es before a write. Each costs about one
/// `execute_step` step and charges one step, so the runtime's guard takes
/// them out before holding the lookup to its own steps. For `ENERGY` the
/// lookups are its quadratic terms: its dispatch, its sequential read of the
/// sample (one step an element) and the `POP` are the rest.
pub fn chain_non_lookup_ops(shape: ChainShape, max_memory: u64) -> u64 {
    match shape {
        ChainShape::ModelQuad => 1,
        ChainShape::ColumnScan
        | ChainShape::ColumnScanWide
        | ChainShape::VectorWrite
        | ChainShape::SampleWrite
        | ChainShape::SampleAdd => 2,
        ChainShape::ModelLine | ChainShape::IntegerSample | ChainShape::Vector => 0,
        ChainShape::EnergyScattered => 2 + energy_shape(max_memory).0 as u64,
    }
}

/// Every shape, in benchmark order.
pub const ALL_SHAPES: [ChainShape; 10] = [
    ChainShape::ModelLine,
    ChainShape::ModelQuad,
    ChainShape::ColumnScan,
    ChainShape::ColumnScanWide,
    ChainShape::IntegerSample,
    ChainShape::Vector,
    ChainShape::VectorWrite,
    ChainShape::SampleWrite,
    ChainShape::SampleAdd,
    ChainShape::EnergyScattered,
];
