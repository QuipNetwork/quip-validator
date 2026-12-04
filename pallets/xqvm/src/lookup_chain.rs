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
    /// across a sample at the cap: every term reads the sample twice. Its
    /// `i`s are dense (`i = t`), so their reads sweep forward: the most terms.
    EnergyScattered,
    /// As `EnergyScattered` with both reads of a term scattered (kimi R8 on
    /// W8): the `i`s at irregular gaps of 16 to 63 variables (128 to 504 B of
    /// sample, `energy_sparse_gap`; W8l), so a stride prefetcher has no
    /// constant stride to lock onto, and the `j`s scattered over as many
    /// variables above them. Fewer terms (698 against 9,554 at 1 MiB), each
    /// one dearer.
    EnergySparse,
}

/// The least gap between consecutive `i`s of `EnergySparse`: 16 sample
/// values of 8 B, 128 B, two cache lines.
pub const ENERGY_SPARSE_GAP: i64 = 16;

/// The spread of `EnergySparse`'s gaps above `ENERGY_SPARSE_GAP`: gaps run
/// from 16 to 16 + 47 = 63 values, 39.5 on average.
pub const ENERGY_SPARSE_SPREAD: i64 = 48;

/// The gap between `EnergySparse`'s `i_t` and `i_(t+1)` (architect R4 on
/// W8k, W8l): `ENERGY_SPARSE_GAP + scatter_index(ENERGY_SPARSE_SPREAD, t)`.
/// Consecutive gaps differ by `scatter_step(48)` = 31 mod 48, never 0, so no
/// two consecutive gaps are equal, and the sequence runs through all 48
/// gaps in golden-ratio order: quasi-random, at least two cache lines.
pub fn energy_sparse_gap(t: i64) -> i64 {
    ENERGY_SPARSE_GAP + scatter_index(ENERGY_SPARSE_SPREAD, t)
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

/// `EnergySparse`'s shape under `max_memory`: the variable count `n` and the
/// quadratic term count `q`. The `i`s are the prefix sums of
/// `energy_sparse_gap` over the lower half of the variables, `low = n / 2`
/// of them (`i_0 = 0`, `low` = the sum of the `q` gaps), and the `j`s scatter
/// over the upper half (`energy_sparse_terms`), so no `j` is an `i` and every
/// `j > i`, which a quadratic key needs to keep `i` first (keys are stored
/// with `i <= j`, and `ENERGY` walks them in key order). Each variable costs
/// 16 B (model and sample) and each term 48 B; `q` is the most terms whose
/// two halves fit the budget: `q = 698` and `n = 55,158` at 1 MiB (about
/// 1,312 B a term at the mean gap).
pub fn energy_sparse_shape(max_memory: u64) -> (i64, i64) {
    let budget = chain_budget(max_memory);
    let (mut q, mut low) = (0_i64, 0_i64);
    loop {
        let next = low + energy_sparse_gap(q);
        if 32 * next as u64 + 48 * (q as u64 + 1) > budget {
            break;
        }
        (q, low) = (q + 1, next);
    }
    if q == 0 {
        (q, low) = (1, energy_sparse_gap(0));
    }
    (2 * low, q)
}

/// `EnergySparse`'s terms `(i_t, j_t)` for `t < q`: `i_t` the sum of the
/// first `t` gaps, `j_t = low + scatter_index(low, t)` with `low = n / 2`.
#[cfg(feature = "runtime-benchmarks")]
pub(crate) fn energy_sparse_terms(max_memory: u64) -> alloc::vec::Vec<(i64, i64)> {
    let (n, q) = energy_sparse_shape(max_memory);
    let low = n / 2;
    let mut i = 0;
    (0..q)
        .map(|t| {
            let term = (i, low + scatter_index(low, t));
            i += energy_sparse_gap(t);
            term
        })
        .collect()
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
/// `m / 123`, 186 keys of `ModelLine`'s 22,931 at 1 MiB; within 512 visits,
/// about L1's reuse window for a dependent chain, `F = 233`, 12 keys. The steps used
/// before, `m / 3 + 1` and `5 * m / 8`, came back within a few entries every
/// third or eighth visit, so a chain was three or eight interleaved, almost
/// sequential streams: the same cache line, or the next, and prefetchable.
///
/// Each step moves about 0.38 or 0.62 of the structure (hundreds of KiB at
/// 1 MiB), across pages, so the hardware prefetchers, which follow streams
/// within a page, cannot follow it.
pub(crate) fn scatter_step(m: i64) -> i64 {
    let golden = (i128::from(m) * 6_180_339_887 + 5_000_000_000) / 10_000_000_000;
    coprime_step(m, i64::try_from(golden).unwrap_or(i64::MAX))
}

/// The multiplier of `ENERGY`'s term insertion order over `q` terms (claude
/// R8 on W8h, W8k): the `k`-th term inserted is `t = k * step mod q`.
/// `ENERGY` walks its terms in key order; inserted in that order, the
/// quadratic `BTreeMap`'s leaves would be allocated in key order too, and the
/// walk would read them almost sequentially in memory. A program may insert
/// in any order, so the benches insert in golden-ratio order and the leaves'
/// addresses are unrelated to their keys.
#[cfg(feature = "runtime-benchmarks")]
pub(crate) fn energy_insert_step(q: i64) -> i64 {
    scatter_step(q)
}

/// The `k`-th entry of the scattered visit order over `m` entries:
/// `k * scatter_step(m) mod m`. A dependent chain that starts at 0 and stores
/// `x + step mod m` at every `x` visits the same entries in the same order.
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
        ChainShape::EnergySparse => energy_sparse_shape(max_memory).0,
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
        ChainShape::EnergyScattered | ChainShape::EnergySparse => {
            let (n, q) = match shape {
                ChainShape::EnergySparse => energy_sparse_shape(max_memory),
                _ => energy_shape(max_memory),
            };
            2 * BASE_STEPS + n as u64 * SAMPLE_COPY_STEPS + q as u64 * MODEL_QUAD_TERM_STEPS
        }
    }
}

/// The one-step opcodes in a link besides the lookup itself (claude R8 on
/// W8): the `PUSH j` before `GETQUAD`, the `PUSH col` and `POP` around
/// `COLSUM`, the two `PUSH`es before a write. Each costs about one
/// `execute_step` step and charges one step, so the runtime's guard takes
/// them out before holding the lookup to its own steps. For `ENERGY` the
/// lookups are its quadratic terms, and the rest of the work is its dispatch
/// and the `POP` (claude R8 on W8h: no sample read; see
/// `chain_unworked_steps`).
pub fn chain_non_lookup_ops(shape: ChainShape, _max_memory: u64) -> u64 {
    match shape {
        ChainShape::ModelQuad => 1,
        ChainShape::ColumnScan
        | ChainShape::ColumnScanWide
        | ChainShape::VectorWrite
        | ChainShape::SampleWrite
        | ChainShape::SampleAdd
        | ChainShape::EnergyScattered
        | ChainShape::EnergySparse => 2,
        ChainShape::ModelLine | ChainShape::IntegerSample | ChainShape::Vector => 0,
    }
}

/// Steps a link charges for work the VM never does (claude R8 on W8h, W8j):
/// `ENERGY`'s `sample_len * SAMPLE_COPY_STEPS`. `exec_energy` reads the
/// sample in place and its loop visits only the model's entries, so those
/// steps buy nothing. The guard neither credits them at the `execute_step`
/// slope nor prices them: they are a safe overcharge it ignores. Zero for
/// every other shape.
pub fn chain_unworked_steps(shape: ChainShape, max_memory: u64) -> u64 {
    use xqvm::metering::SAMPLE_COPY_STEPS;
    match shape {
        ChainShape::EnergyScattered => energy_shape(max_memory).0 as u64 * SAMPLE_COPY_STEPS,
        ChainShape::EnergySparse => energy_sparse_shape(max_memory).0 as u64 * SAMPLE_COPY_STEPS,
        _ => 0,
    }
}

/// The steps a link charges for its lookups alone, which the guard holds the
/// link's measured lookup cost to: its charged steps less its other
/// one-step opcodes and its unworked steps. For `ENERGY`, `q *
/// MODEL_QUAD_TERM_STEPS`.
pub fn chain_lookup_steps(shape: ChainShape, max_memory: u64) -> u64 {
    chain_steps_per_link(shape, max_memory)
        - chain_non_lookup_ops(shape, max_memory)
        - chain_unworked_steps(shape, max_memory)
}

/// The largest `c` each shape's benchmark runs, its `Linear<0, _>` upper
/// bound. A pallet test checks these against the benchmarks' metadata.
pub fn chain_max_links(shape: ChainShape) -> u32 {
    match shape {
        ChainShape::ModelLine | ChainShape::IntegerSample | ChainShape::Vector => 16_384,
        ChainShape::ModelQuad => 8_192,
        ChainShape::ColumnScan => 128,
        ChainShape::ColumnScanWide => 1_024,
        ChainShape::VectorWrite | ChainShape::SampleWrite | ChainShape::SampleAdd => 4_096,
        ChainShape::EnergyScattered | ChainShape::EnergySparse => 64,
    }
}

/// The program bytes of `chain_max_links(shape)` links of `shape`'s chain
/// under `max_memory` (architect R4 on the second bot run, W8p). The runtime
/// charges every program byte through `WeightInfo::execute(s, o)`, which
/// covers the load, decode and verify a chain bench's timed block also
/// measures, so the guard credits a link its share of these bytes at
/// `execute`'s per-byte slope instead of counting them against the lookup.
///
/// Computed from the encoded widths directly, with xqvm's own encoder: a
/// link's bytes vary only with the width of the index it pushes (a write's
/// scattered index, a column number), so the total over the bench's whole
/// range of `c`, divided by `chain_max_links`, is the per-link mean the
/// bench's fit over that range sees. It does not call the benchmark builder,
/// which is benchmark-only; a benchmark-feature test holds the two equal.
pub fn chain_link_bytes(shape: ChainShape, max_memory: u64) -> u64 {
    use xqvm::{Instruction as I, InstructionBuilder, Register as R};
    let n = chain_size(shape, max_memory);
    let mut b = InstructionBuilder::new();
    for link in 0..i64::from(chain_max_links(shape)) {
        match shape {
            ChainShape::ModelLine | ChainShape::IntegerSample => {
                b.emit(I::GetLine { reg: R(0) });
            }
            ChainShape::ModelQuad => {
                b.emit_push(n - 1).emit(I::GetQuad { reg: R(0) });
            }
            ChainShape::ColumnScan | ChainShape::ColumnScanWide => {
                b.emit_push(link % chain_columns(shape, max_memory))
                    .emit(I::ColSum { reg: R(0) })
                    .emit(I::Pop {});
            }
            ChainShape::Vector => {
                b.emit(I::VecGet { reg: R(0) });
            }
            ChainShape::VectorWrite => {
                b.emit_push(scatter_index(n, link))
                    .emit_push(1)
                    .emit(I::VecSet { reg: R(0) });
            }
            ChainShape::SampleWrite => {
                b.emit_push(scatter_index(n, link))
                    .emit_push(1)
                    .emit(I::SetLine { reg: R(0) });
            }
            ChainShape::SampleAdd => {
                b.emit_push(scatter_index(n, link))
                    .emit_push(1)
                    .emit(I::AddLine { reg: R(0) });
            }
            ChainShape::EnergyScattered | ChainShape::EnergySparse => {
                b.emit(I::Energy {
                    model: R(0),
                    sample: R(2),
                })
                .emit(I::Pop {});
            }
        }
    }
    let encoded = |b: InstructionBuilder| b.build().map(|p| p.encode().len()).unwrap_or(0);
    (encoded(b).saturating_sub(encoded(InstructionBuilder::new()))) as u64
}

/// The most steps one W8 benchmark run takes at a 1 MiB VM memory cap, its
/// setup and all `chain_max_links` links included, rounded up (claude R8
/// item 6 on W8n). Each bench runs inside one `execute` at
/// `T::MaxStepLimit`, so the runtime's `MaxStepLimit` must allow it. The
/// largest is `EnergyScattered` at `c = 64`; a pallet test runs every chain
/// at its largest `c` and holds this bound within 10% of the largest.
pub const CHAIN_STEP_FLOOR: u64 = 4_200_000;

/// Every shape, in benchmark order.
pub const ALL_SHAPES: [ChainShape; 11] = [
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
    ChainShape::EnergySparse,
];

#[cfg(test)]
mod step_tests {
    use super::*;
    use xqvm::metering::MODEL_QUAD_TERM_STEPS;

    /// `CHAIN_STEP_FLOOR` is a literal, so hold it above what the charges
    /// compute (architect on R8-6): every shape's charged steps a link at
    /// 1 MiB times its largest `c`, the links alone. A charge raised later
    /// fails here in the default build; the benchmark-feature test
    /// `each_chain_at_its_largest_c_fits_the_step_floor` also counts each
    /// chain's setup.
    #[test]
    fn the_step_floor_covers_every_chain_at_its_largest_c() {
        let (shape, steps) = ALL_SHAPES
            .iter()
            .map(|&shape| {
                let links = u64::from(chain_max_links(shape));
                (shape, chain_steps_per_link(shape, 1_048_576) * links)
            })
            .max_by_key(|&(_, steps)| steps)
            .expect("ALL_SHAPES is not empty");
        assert!(
            steps <= CHAIN_STEP_FLOOR,
            "{shape:?}: {steps} charged steps at its largest c, over {CHAIN_STEP_FLOOR}"
        );
    }

    /// W8j: the unworked-steps split changes only the `ENERGY` shapes. Every
    /// other shape's lookup steps are its charged steps less its other
    /// opcodes, as before; an `ENERGY` link's are its quadratic terms alone,
    /// and its credit is its dispatch and `POP`.
    #[test]
    fn only_energy_has_unworked_steps() {
        for max_memory in [1_024, 1_048_576] {
            for shape in ALL_SHAPES {
                let steps = chain_steps_per_link(shape, max_memory);
                let others = chain_non_lookup_ops(shape, max_memory);
                let q = match shape {
                    ChainShape::EnergyScattered => Some(energy_shape(max_memory).1),
                    ChainShape::EnergySparse => Some(energy_sparse_shape(max_memory).1),
                    _ => None,
                };
                match q {
                    None => {
                        assert_eq!(chain_unworked_steps(shape, max_memory), 0, "{shape:?}");
                        assert_eq!(
                            chain_lookup_steps(shape, max_memory),
                            steps - others,
                            "{shape:?} at {max_memory} B"
                        );
                    }
                    Some(q) => {
                        assert_eq!(others, 2, "{shape:?}");
                        assert_eq!(
                            chain_lookup_steps(shape, max_memory),
                            q as u64 * MODEL_QUAD_TERM_STEPS,
                            "{shape:?} at {max_memory} B"
                        );
                    }
                }
            }
        }
    }
}

#[cfg(all(test, feature = "runtime-benchmarks"))]
mod tests {
    use super::*;

    /// The largest index distance two visits can be apart and still share a
    /// 128 B cache-line pair, plus one, for an 8 B value: a sample's
    /// assignment, or a `vec<int>` value (`Vec<i64>`; the 16 B
    /// `VEC_ELEMENT_BYTES` is the memory charge, not the access width).
    const VALUE_DISTANCE: i64 = 16;

    /// The least key distance that puts two model keys in different
    /// `BTreeMap` leaves. A node holds at most `2 * B - 1 = 11` keys (`B =
    /// 6`). Every key in `0..m` is present (the fill writes them all;
    /// `ModelQuad`'s keys `(k, n - 1)` rank by `k`), so a leaf holds a run of
    /// at most 11 consecutive keys, and two keys 11 or more apart are never
    /// in one leaf.
    ///
    /// That is what keeps a read chain's lookups off shared cache lines, not
    /// the fill order (claude R8 on W8h): the read chains fill in `m / 3 + 1`
    /// order, three interleaved ascending streams, so their leaves are laid
    /// out roughly in key order, three ways. A different leaf is still a
    /// different line: a leaf node holds 11 keys and 11 values plus its
    /// header, about 190 B for `ModelLine`'s keys and more for `ModelQuad`'s
    /// pairs, so even adjacent leaves are three or more cache lines apart.
    /// And the walk's visits are far apart in key: at least 87 keys within
    /// 64 visits, several leaves and several KB, and at least 12 within the
    /// whole visit window. (`ENERGY` inserts its terms scattered, since its
    /// walk is in key order.)
    const KEY_DISTANCE: i64 = 11;

    /// How many visits apart two visits of a walk are checked (claude R8
    /// finding 5c on W8h). A dependent chain reuses whatever is still in L1,
    /// not just the 64 lookups a CPU has in flight: 512 visits at a line or
    /// two each is most of a 32 to 64 KiB L1, so visits this close must not
    /// share a line either. Golden-ratio order first comes back within a
    /// bound at lags of 749 and beyond.
    const MAX_LAG: usize = 512;

    /// How many insertions apart two `ENERGY` terms are checked for sharing a
    /// leaf. Insertion order matters only for where leaves are allocated, not
    /// for visits in flight, so the window is shorter. Golden-ratio order
    /// over `q` terms comes back near itself only at Fibonacci lags `F`,
    /// about `q / (sqrt(5) * F)` keys apart, which stays at 11 keys or more
    /// for `F <= q / (11 * sqrt(5))`: 28 for `EnergySparse`'s 698 terms, so
    /// the largest Fibonacci lag under it, 21. (It keeps 19 keys apart within
    /// 21 insertions, and comes back to 4 at lag 34.)
    const INSERT_LAG: usize = 21;

    /// The visits of `shape`'s measured part under `max_memory`, as
    /// `build_chain_program` makes them, at most `count` of each sequence,
    /// with the least distance each must keep within its lag window:
    /// `(label, visits, distance, window)`.
    /// Empty for the column scans, which walk a column at a fixed stride by
    /// design and are priced as grid cells.
    fn visit_sequences(
        shape: ChainShape,
        max_memory: u64,
        count: i64,
    ) -> Vec<(&'static str, Vec<i64>, i64, usize)> {
        let walk = |m: i64, offset: i64, visits: i64| -> Vec<i64> {
            (0..visits.min(count))
                .map(|k| offset + scatter_index(m, k))
                .collect()
        };
        // The terms' insertion order, by `t`, which ranks their keys.
        let insertions = |q: i64| -> Vec<i64> {
            let step = energy_insert_step(q);
            (0..q.min(count)).map(|k| k * step % q).collect()
        };
        let n = chain_size(shape, max_memory);
        match shape {
            ChainShape::ModelLine => vec![("key", walk(n, 0, n), KEY_DISTANCE, MAX_LAG)],
            // Pairs `(k, n - 1)` for `k < n - 1`, walked by `k`.
            ChainShape::ModelQuad => vec![("key", walk(n - 1, 0, n - 1), KEY_DISTANCE, MAX_LAG)],
            ChainShape::IntegerSample
            | ChainShape::Vector
            | ChainShape::VectorWrite
            | ChainShape::SampleWrite
            | ChainShape::SampleAdd => vec![("index", walk(n, 0, n), VALUE_DISTANCE, MAX_LAG)],
            // `ENERGY` reads its terms in key order, `t` ascending; term `t`
            // reads the sample at `i = t` (a forward sweep, by design) and at
            // `j = q + scatter_index(n - q, t)`. Its terms are inserted in
            // `energy_insert_step` order, keyed by `t`.
            ChainShape::EnergyScattered => {
                let (n, q) = energy_shape(max_memory);
                vec![
                    ("j", walk(n - q, q, q), VALUE_DISTANCE, MAX_LAG),
                    ("insert", insertions(q), KEY_DISTANCE, INSERT_LAG),
                ]
            }
            // Term `t` reads `i_t` and `j_t` (`energy_sparse_terms`).
            ChainShape::EnergySparse => {
                let terms = energy_sparse_terms(max_memory);
                let q = terms.len() as i64;
                let take = |f: fn(&(i64, i64)) -> i64| -> Vec<i64> {
                    terms.iter().take(count as usize).map(f).collect()
                };
                vec![
                    ("i", take(|term| term.0), VALUE_DISTANCE, MAX_LAG),
                    ("j", take(|term| term.1), VALUE_DISTANCE, MAX_LAG),
                    ("insert", insertions(q), KEY_DISTANCE, INSERT_LAG),
                ]
            }
            ChainShape::ColumnScan | ChainShape::ColumnScanWide => Vec::new(),
        }
    }

    /// W8h (architect R4), W8i (kimi R8), W8n (claude R8): within the first
    /// 4,096 visits of every scattered walk at 1 MiB (each bench's largest
    /// `c` or 4,096, whichever is less; an `ENERGY` link walks all its terms,
    /// so its first 4,096 `j`s, and `EnergySparse`'s 698 `i`s and `j`s), no
    /// two visits up to `MAX_LAG` (512) apart are closer than the sequence's
    /// least distance: 16 values (128 B) for samples and vecs, 11 keys for
    /// models. W8k: and no two `ENERGY` terms inserted up to `INSERT_LAG`
    /// (21) apart are within 11 keys. Structural: no timing.
    #[test]
    fn scattered_walks_keep_nearby_visits_apart() {
        const MAX_MEMORY: u64 = 1_048_576;
        const VISITS: i64 = 4_096;
        let (mut checked, mut under) = (0, Vec::new());
        for shape in ALL_SHAPES {
            for (label, visits, distance, window) in visit_sequences(shape, MAX_MEMORY, VISITS) {
                let (mut closest, mut at) = (i64::MAX, (0, 0));
                for lag in 1..=window.min(visits.len().saturating_sub(1)) {
                    for k in 0..(visits.len() - lag) {
                        let apart = (visits[k + lag] - visits[k]).abs();
                        if apart < closest {
                            (closest, at) = (apart, (k, lag));
                        }
                    }
                }
                if closest < distance {
                    under.push(format!(
                        "{shape:?} {label}: visits {} and {} are {closest} apart, under {distance}",
                        at.0,
                        at.0 + at.1,
                    ));
                }
                checked += 1;
            }
        }
        assert!(under.is_empty(), "{}", under.join("; "));
        assert_eq!(checked, 12, "every scattered sequence is checked");
    }

    /// W8l (architect R4 on W8k): `EnergySparse`'s `i`s advance by at least
    /// 16 values (two cache lines) and by an irregular stride: no two
    /// consecutive gaps are equal over its first 4,096 terms (all 698 at
    /// 1 MiB), so a stride prefetcher has nothing to lock onto. The terms
    /// are `ENERGY`'s walk order, `i` ascending.
    #[test]
    fn energy_sparse_gaps_are_wide_and_irregular() {
        for max_memory in [1_024, 1_048_576] {
            let terms = energy_sparse_terms(max_memory);
            let (n, q) = energy_sparse_shape(max_memory);
            assert_eq!(terms.len() as i64, q);
            assert!(terms.iter().all(|&(i, j)| i < n / 2 && n / 2 <= j && j < n));
            let gaps: Vec<i64> = terms
                .iter()
                .take(4_096)
                .zip(terms.iter().skip(1))
                .map(|(a, b)| b.0 - a.0)
                .collect();
            // A literal 16 (128 B of 8 B values), not `ENERGY_SPARSE_GAP`:
            // lowering the constant must fail this test too (claude R8 on
            // W8l).
            if let Some(t) = gaps.iter().position(|&gap| gap < 16) {
                panic!("at {max_memory} B: gap {t} is {}, under 16", gaps[t]);
            }
            if let Some(t) = gaps.windows(2).position(|pair| pair[0] == pair[1]) {
                panic!(
                    "at {max_memory} B: gaps {t} and {} are both {}",
                    t + 1,
                    gaps[t]
                );
            }
        }
    }
}
