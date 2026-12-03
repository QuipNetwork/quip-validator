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
/// terms the other half (48 B each). Each term is `(t, q + scatter_index(n
/// - q, t))` for `t < q`, so `i` ascends and `j` scatters over the variables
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

/// The step every scattered visit order takes over `m` entries (W8h,
/// architect R4): `round(m * 0.6180339887)`, the golden-ratio fraction of
/// `m`, moved up to the next value coprime to `m` so `k -> k * step mod m`
/// visits every entry once.
///
/// Why the golden ratio: by the three-distance theorem, the points `k * step
/// mod m` for `k < L` fall at most three gap lengths apart, and two visits
/// come close only at Fibonacci lags `F`, about `m / (sqrt(5) * F)` apart.
/// Within the 64 visits a CPU can have in flight the worst is `F = 55`:
/// `m / 123`, 186 keys of `ModelLine`'s 22,931 at 1 MiB. The steps used
/// before, `m / 3 + 1` and `5 * m / 8`, came back within a few entries every
/// third or eighth visit, so a chain was three or eight interleaved, almost
/// sequential streams: the same cache line, or the next, and prefetchable.
///
/// Each step moves about 0.38 or 0.62 of the structure (hundreds of KiB at
/// 1 MiB), across pages, so the hardware prefetchers, which follow streams
/// within a page, cannot follow it.
#[cfg(feature = "runtime-benchmarks")]
pub(crate) fn scatter_step(m: i64) -> i64 {
    let golden = (i128::from(m) * 6_180_339_887 + 5_000_000_000) / 10_000_000_000;
    coprime_step(m, i64::try_from(golden).unwrap_or(i64::MAX))
}

/// The `k`-th entry of the scattered visit order over `m` entries:
/// `k * scatter_step(m) mod m`. A dependent chain that starts at 0 and stores
/// `x + step mod m` at every `x` visits the same entries in the same order.
#[cfg(feature = "runtime-benchmarks")]
pub(crate) fn scatter_index(m: i64, k: i64) -> i64 {
    let index = i128::from(k) * i128::from(scatter_step(m)) % i128::from(m);
    i64::try_from(index).unwrap_or(0)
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

#[cfg(all(test, feature = "runtime-benchmarks"))]
mod tests {
    use super::*;

    /// The scattered visits of `shape`'s measured part under `max_memory`,
    /// as `build_chain_program` makes them: the modulus `m` and the offset
    /// added to `scatter_index(m, k)`. `None` for the column scans, which walk
    /// a column at a fixed stride by design and are priced as grid cells.
    fn scatter_domain(shape: ChainShape, max_memory: u64) -> Option<(i64, i64)> {
        let n = chain_size(shape, max_memory);
        match shape {
            ChainShape::ModelLine
            | ChainShape::IntegerSample
            | ChainShape::Vector
            | ChainShape::VectorWrite
            | ChainShape::SampleWrite
            | ChainShape::SampleAdd => Some((n, 0)),
            // Pairs `(k, n - 1)` for `k < n - 1`, walked by `k`.
            ChainShape::ModelQuad => Some((n - 1, 0)),
            // `ENERGY` reads its terms in key order, `t` ascending; term `t`'s
            // `j` is `q + scatter_index(n - q, t)`.
            ChainShape::EnergyScattered => {
                let (n, q) = energy_shape(max_memory);
                Some((n - q, q))
            }
            ChainShape::ColumnScan | ChainShape::ColumnScanWide => None,
        }
    }

    /// The least index distance between two visits that puts them in
    /// different cache-line pairs, or in different `BTreeMap` leaves.
    ///
    /// - A vec element is 16 B and a sample assignment 8 B, so 8 or 16
    ///   indices are 128 B: two 64 B cache lines, the pair an adjacent-line
    ///   prefetcher fetches together.
    /// - A model's coefficients live in a `BTreeMap` whose nodes hold at most
    ///   `2 * B - 1 = 11` keys (`B = 6`). Every key in `0..m` is present (the
    ///   fill writes them all; `ModelQuad`'s keys `(k, n - 1)` rank by `k`),
    ///   so a leaf holds a run of at most 11 consecutive keys, and two keys 11
    ///   or more apart are never in one leaf. Leaves are separate
    ///   allocations, made in the fill's scattered insertion order, so their
    ///   addresses are unrelated to their keys.
    fn min_distance(shape: ChainShape) -> i64 {
        match shape {
            ChainShape::Vector | ChainShape::VectorWrite => 8,
            ChainShape::IntegerSample
            | ChainShape::SampleWrite
            | ChainShape::SampleAdd
            | ChainShape::EnergyScattered => 16,
            ChainShape::ModelLine | ChainShape::ModelQuad => 11,
            ChainShape::ColumnScan | ChainShape::ColumnScanWide => 0,
        }
    }

    /// W8h (architect R4): within the first 4,096 visits of every scattered
    /// walk at 1 MiB (each bench's largest `c` or 4,096, whichever is less;
    /// `ENERGY`'s 64 links each walk 9,554 terms, so its first 4,096 `j`s),
    /// no two visits up to 64 apart land within `min_distance` of each other.
    /// Structural: no timing.
    #[test]
    fn scattered_walks_keep_nearby_visits_apart() {
        const MAX_MEMORY: u64 = 1_048_576;
        const VISITS: i64 = 4_096;
        const MAX_LAG: i64 = 64;
        let mut checked = 0;
        for shape in ALL_SHAPES {
            let Some((m, offset)) = scatter_domain(shape, MAX_MEMORY) else {
                continue;
            };
            let visits: Vec<i64> = (0..VISITS).map(|k| offset + scatter_index(m, k)).collect();
            let (mut closest, mut at) = (i64::MAX, (0, 0));
            for lag in 1..=MAX_LAG {
                for k in 0..(VISITS - lag) {
                    let (a, b) = (visits[k as usize], visits[(k + lag) as usize]);
                    if (b - a).abs() < closest {
                        closest = (b - a).abs();
                        at = (k, lag);
                    }
                }
            }
            assert!(
                closest >= min_distance(shape),
                "{shape:?}: visits {} and {} are {closest} apart (step {} over {m}), under {}",
                at.0,
                at.0 + at.1,
                scatter_step(m),
                min_distance(shape),
            );
            checked += 1;
        }
        assert_eq!(checked, 8, "every scattered shape is checked");
    }
}
