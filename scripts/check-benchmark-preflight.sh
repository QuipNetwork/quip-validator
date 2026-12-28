#!/usr/bin/env bash
set -euo pipefail

# Fast, non-pushing production-runtime benchmark preflight.
#
# This deliberately uses a debug node and low benchmark resolution: the goal
# is to exercise every benchmark against the production runtime constants, not
# to produce reference-machine measurements. Generated files live only in a
# temporary directory; tracked weights are never overwritten.
#
# Environment overrides:
#   STEPS / REPEAT   benchmark resolution (default 3 / 1)
#
# Three steps, not two: the weight writer fits a proof-size slope for every
# storage prefix, and a prefix that a component touches only above zero has a
# single sample at two steps (the top of the range). The stable2609 analysis
# rejects a one-sample fit instead of panicking past it, as
# `finalise_expired_orders` showed.

STEPS="${STEPS:-3}"
REPEAT="${REPEAT:-1}"

# decode_extrinsic (frame_system_extensions' only component benchmark, `l`) is
# measured on l in 0..=DECODE_EXTRINSIC_HIGH, not the SDK's 0..=100,000. The
# SDK sizes its batch for the 16 MiB DEFAULT_MAX_CALL_SIZE; this runtime decodes
# calls against 4 MiB, so above l of about 51,700 (Wasm: 17,244 nested empty
# remarks at 243 B each) the batch no longer fits and the runtime's hook
# (decode_benchmark_batch) trades nested calls for padding. The curve bends
# there, and one line fitted across the bend charges too little near it
# (mythos M3). Measuring only the dense, straight part keeps the bend from
# flattening the fitted slope; the bot commit's R8 checks the fit against the
# raw samples, the 50,001-51,731 band and the upgrade headroom. A runtime test
# fails if this value reaches the knee.
# Only this pallet's run may take --high: it caps component 0 of every
# benchmark in the invocation.
DECODE_EXTRINSIC_HIGH=50000

normalize_signature() {
  tr -d '[:space:]' | sed 's/,)/)/g'
}

extract_signature() {
  local name="$1"
  local file="$2"

  awk -v name="$name" '
    {
      if (!capturing) {
        pattern = "fn[[:space:]]+" name "[[:space:]]*\\("
        if (!match($0, pattern)) {
          next
        }
        capturing = 1
        signature = substr($0, RSTART)
      } else {
        signature = signature "\n" $0
      }

      terminator = index(signature, ";")
      if (terminator > 0) {
        print substr(signature, 1, terminator)
        exit
      }
    }
  ' "$file"
}

check_signature_helpers() {
  local single_line
  local wrapped

  single_line="$(
    extract_signature example <(
      printf '%s\n' 'fn example(nodes: u32, edges: u32) -> Weight;'
    ) | normalize_signature
  )"
  wrapped="$(
    extract_signature example <(
      printf '%s\n' \
        'fn example(' \
        '    nodes: u32,' \
        '    edges: u32,' \
        ') -> Weight;'
    ) | normalize_signature
  )"

  if [ -z "$single_line" ] || [ "$single_line" != "$wrapped" ]; then
    echo "ERROR: signature helper check failed" >&2
    echo "  single-line: $single_line" >&2
    echo "  wrapped:     $wrapped" >&2
    exit 1
  fi

  echo "Signature extraction/normalization checks passed."
}

check_quantum_pow_wrapper() {
  local file="$1"
  local normalized
  local required

  if [ ! -f "$file" ]; then
    echo "ERROR: Quantum PoW public weights wrapper not found at $file" >&2
    return 1
  fi

  normalized="$(tr -d '[:space:]' < "$file")"
  for required in \
    'usecrate::benchmark_weights' \
    'constSUBMIT_PROOF_K1_NODE:' \
    'constSUBMIT_PROOF_K2_EDGE:' \
    'constSUBMIT_PROOF_K3_SOLUTION_NODE:' \
    'constSUBMIT_PROOF_K4_SOLUTION_EDGE:' \
    'constSUBMIT_PROOF_K5_SOLUTION_SQ_NODE:' \
    'constSUBMIT_PROOF_K6_NODE_EDGE:' \
    'fnsubmit_proof_dimension_weight(' \
    '.saturating_add(solution_node_cost)' \
    '.saturating_add(solution_edge_cost)' \
    '.saturating_add(solution_squared_cost)' \
    '.saturating_add(node_edge_cost)' \
    'asBenchmarkWeightInfo>::submit_proof(0,0,0)' \
    '.saturating_add(submit_proof_dimension_weight(n,e,s))'; do
    if [[ "$normalized" != *"$required"* ]]; then
      echo "ERROR: Quantum PoW public weights wrapper lost invariant '$required'" >&2
      return 1
    fi
  done
}

check_quantum_compute_mempool_wrapper() {
  local file="$1"
  local normalized
  local required

  if [ ! -f "$file" ]; then
    echo "ERROR: Quantum Compute Mempool public weights wrapper not found at $file" >&2
    return 1
  fi
  normalized="$(normalize_signature < "$file")"
  for required in \
    'usecrate::benchmark_weights' \
    '.saturating_add(answer_sweep_weight::<T>(swept).max(scaled_sweep(W::sweep_answers(),swept)))' \
    'fnsweep_answers()->Weight;' \
    'fnprune_closed_orders(k:u32)->Weight;' \
    'asBenchmarkWeightInfo>::prune_closed_orders(k)' \
    'pubconstCLAIM_REWARD_PROOF_FLOOR:u64=1024*1024;' \
    'fnwith_claim_reward_proof_floor(' \
    'weight.max(Weight::from_parts(0,CLAIM_REWARD_PROOF_FLOOR))' \
    'claim_reward_weight::<benchmark_weights::SubstrateWeight<T>>()' \
    'claim_reward_weight::<()>()' \
    'with_claim_reward_proof_floor(W::claim_reward().max(W::claim_reward_dust()))' \
    'pubconstRECLAIM_ORDER_PROOF_FLOOR:u64=1024*1024;' \
    'weight.max(Weight::from_parts(0,RECLAIM_ORDER_PROOF_FLOOR))' \
    'with_reclaim_order_proof_floor(<benchmark_weights::SubstrateWeight<T>asBenchmarkWeightInfo>::reclaim_order())' \
    'with_reclaim_order_proof_floor(<()asBenchmarkWeightInfo>::reclaim_order())' \
    'pubconstPROPOSE_JOB_PROOF_FLOOR:u64=1024*1024;' \
    'weight.max(Weight::from_parts(0,PROPOSE_JOB_PROOF_FLOOR))' \
    'with_propose_job_proof_floor(<benchmark_weights::SubstrateWeight<T>asBenchmarkWeightInfo>::propose_job(' \
    'with_propose_job_proof_floor(<()asBenchmarkWeightInfo>::propose_job(' \
    'with_propose_job_proof_floor(<benchmark_weights::SubstrateWeight<T>asBenchmarkWeightInfo>::propose_job_with_payee_requirement(' \
    'with_propose_job_proof_floor(<()asBenchmarkWeightInfo>::propose_job_with_payee_requirement(' \
    'pubconstSUBMIT_SOLUTION_PROOF_FLOOR:u64=1024*1024+256*1024;' \
    'weight.max(Weight::from_parts(0,SUBMIT_SOLUTION_PROOF_FLOOR))' \
    'with_submit_solution_proof_floor(W::submit_solution(n,e,s).max(W::submit_solution_with_payee(n,e,s)).max(W::submit_solution_replacement(n,e,s)).max(W::submit_solution_clear_payee(n,e,s)).max(W::submit_solution_displacement(n,e,s)))' \
    'pubconstREVEAL_SOLUTION_PROOF_FLOOR:u64=4*1024*1024;' \
    'pub(crate)constREVEAL_WRITES_FIT_SHORTFALL:u64=6;' \
    'letfitted_writes=4+3*u64::from(s);eviction.saturating_sub(db.reads_writes(43,fitted_writes)).saturating_add(db.reads_writes(43,fitted_writes+REVEAL_WRITES_FIT_SHORTFALL))' \
    'leteviction=W::reveal_solution(n,e,s);with_reveal_solution_proof_floor(eviction.max(W::reveal_solution_displacement(n,e,s)).max(reveal_solution_db_floor(eviction,db,s)))' \
    'fnreveal_solution(n:u32,e:u32,s:u32)->Weight{reveal_solution_weight::<benchmark_weights::SubstrateWeight<T>>(n,e,s,T::DbWeight::get())}' \
    'fnreveal_solution(n:u32,e:u32,s:u32)->Weight{reveal_solution_weight::<()>(n,e,s,RocksDbWeight::get())}' \
    'fnsubmit_solution(n:u32,e:u32,s:u32)->Weight{submit_solution_weight::<benchmark_weights::SubstrateWeight<T>>(n,e,s)}' \
    'fnsubmit_solution_with_payee(n:u32,e:u32,s:u32)->Weight{submit_solution_weight::<benchmark_weights::SubstrateWeight<T>>(n,e,s)}' \
    'fnsubmit_solution(n:u32,e:u32,s:u32)->Weight{submit_solution_weight::<()>(n,e,s)}' \
    'fnsubmit_solution_with_payee(n:u32,e:u32,s:u32)->Weight{submit_solution_weight::<()>(n,e,s)}'; do
    if [[ "$normalized" != *"$required"* ]]; then
      echo "ERROR: Quantum Compute Mempool public wrapper lost invariant '$required'" >&2
      return 1
    fi
  done
}

check_wrapper_guard() {
  local temp_dir
  local plain_generated

  check_quantum_pow_wrapper pallets/quantum-pow/src/weights.rs
  check_quantum_compute_mempool_wrapper pallets/quantum-compute-mempool/src/weights.rs

  temp_dir="$(mktemp -d "${TMPDIR:-/tmp}/quip-wrapper-guard.XXXXXX")"
  trap 'rm -rf "$temp_dir"' RETURN
  plain_generated="$temp_dir/weights.rs"
  printf '%s\n' \
    'use frame_support::weights::Weight;' \
    'pub trait WeightInfo {' \
    '    fn submit_proof(n: u32, e: u32, s: u32) -> Weight;' \
    '}' \
    > "$plain_generated"

  if check_quantum_pow_wrapper "$plain_generated" >/dev/null 2>&1; then
    echo "ERROR: signature-compatible plain FRAME output passed the wrapper guard" >&2
    return 1
  fi

  if check_quantum_compute_mempool_wrapper pallets/quantum-compute-mempool/src/benchmark_weights.rs >/dev/null 2>&1; then
    echo "ERROR: generated mempool weights passed the public wrapper guard" >&2
    return 1
  fi

  local case_name
  for case_name in claim_reward_dust submit_solution_replacement submit_solution_clear_payee prune_closed_orders answer_sweep_weight sweep_answers reveal_solution_db_floor REVEAL_WRITES_FIT_SHORTFALL; do
    sed "s/$case_name/unused_case/g" pallets/quantum-compute-mempool/src/weights.rs > "$plain_generated"
    if check_quantum_compute_mempool_wrapper "$plain_generated" >/dev/null 2>&1; then
      echo "ERROR: unconsumed $case_name passed the wrapper guard" >&2
      return 1
    fi
  done

  # E1c and QUI-2813: pass the actual answer sweep count to the shared hook weight.
  local hook
  hook="$(awk '/^[[:space:]]*fn on_initialize\(/ {f = 1} f {print} f && /^[[:space:]]*}/ {exit}' pallets/quantum-compute-mempool/src/lib.rs | normalize_signature)"
  if [[ "$hook" != *'letswept=Self::sweep_answers(now);'* ]]; then
    echo "ERROR: on_initialize no longer counts swept answers" >&2
    return 1
  fi
  if [[ "$hook" != *'weights::on_initialize_weight::<T>(finalised.solved,finalised.unsolved,buckets_visited,pruned.solved,pruned.unsolved,prune_buckets,swept)'* ]]; then
    echo "ERROR: on_initialize no longer charges weights::on_initialize_weight" >&2
    return 1
  fi
  # E1e: anchor on the generic's `<`, so a same-prefix sibling such as
  # `on_initialize_weight_floor` defined first is not extracted instead.
  # U1: `on_initialize_weight` delegates to `on_initialize_weight_with` with
  # the configured `WeightInfo` and the same sweep count.
  local on_initialize_weight
  on_initialize_weight="$(awk '/^pub fn on_initialize_weight</ {f = 1} f {print} f && /^}/ {exit}' pallets/quantum-compute-mempool/src/weights.rs | normalize_signature)"
  if [[ "$on_initialize_weight" != *'{on_initialize_weight_with::<T,<Tascrate::Config>::WeightInfo>(finalised,finalised_unsolved,buckets_visited,pruned,pruned_unsolved,prune_buckets,swept)}' ]]; then
    echo "ERROR: on_initialize_weight no longer delegates to on_initialize_weight_with" >&2
    return 1
  fi
  local composition
  composition="$(awk '/^pub fn on_initialize_weight_with</ {f = 1} f {print} f && /^}/ {exit}' pallets/quantum-compute-mempool/src/weights.rs | normalize_signature)"
  # U1 and QUI-2813: after the larger finalisation intercept, charge the
  # componentwise maximum of the hand floor and the scaled sweep benchmark.
  if [[ "$composition" != *'{W::finalise_expired_orders(0).max(W::finalise_unsolved_orders(0)).saturating_add(answer_sweep_weight::<T>(swept).max(scaled_sweep(W::sweep_answers(),swept))).saturating_add(per_order(W::finalise_expired_orders,finalised))'* ]]; then
    echo "ERROR: on_initialize_weight lost the finalise intercept max, answer sweep max or solved slope" >&2
    return 1
  fi
  if [[ "$composition" != *'.saturating_add(per_order(W::finalise_unsolved_orders,finalised_unsolved))'* ]]; then
    echo "ERROR: on_initialize_weight no longer charges unsolved finalised orders" >&2
    return 1
  fi
  # P1: the prune-bucket visits are added to the measured side, inside the max.
  if [[ "$composition" != *'W::prune_closed_orders(0).max(W::prune_unsolved_orders(0)).saturating_add(per_order(W::prune_closed_orders,pruned)).saturating_add(per_order(W::prune_unsolved_orders,pruned_unsolved)).saturating_add(T::DbWeight::get().reads(prune_buckets)).saturating_add(Weight::from_parts(0,5_000u64.saturating_mul(prune_buckets))).max(closed_order_pruning_weight::<T>(pruned,prune_buckets))'* ]]; then
    echo "ERROR: closed-order hook lost its componentwise pruning floor" >&2
    return 1
  fi
  local per_order
  per_order="$(awk '/^fn per_order\(/ {f = 1} f {print} f && /^}/ {exit}' pallets/quantum-compute-mempool/src/weights.rs | normalize_signature)"
  if [[ "$per_order" != 'fnper_order(f:fn(u32)->Weight,k:u32)->Weight{f(k).saturating_sub(f(0))}' ]]; then
    echo "ERROR: per_order is no longer a measured slope" >&2
    return 1
  fi

  echo "Quantum PoW and Quantum Compute Mempool public wrapper guard checks passed."
}

case "${1:-}" in
  --check-signature-helpers)
    check_signature_helpers
    exit 0
    ;;
  --check-wrapper-guard)
    check_wrapper_guard
    exit 0
    ;;
  '')
    ;;
  *)
    echo "Usage: $0 [--check-signature-helpers|--check-wrapper-guard]" >&2
    exit 2
    ;;
esac

check_quantum_pow_wrapper pallets/quantum-pow/src/weights.rs
check_quantum_compute_mempool_wrapper pallets/quantum-compute-mempool/src/weights.rs

python3 scripts/check-vesting-weights.py --self-test
python3 scripts/check-session-weights.py --self-test

echo "== Building debug node with runtime-benchmarks =="
cargo build --features runtime-benchmarks -p quip-network-node

BIN="${CARGO_TARGET_DIR:-target}/debug/quip-network-node"
OUTPUT_DIR="$(mktemp -d "${TMPDIR:-/tmp}/quip-benchmark-preflight.XXXXXX")"
trap 'rm -rf "$OUTPUT_DIR"' EXIT

LIST_FILE="$OUTPUT_DIR/benchmarks.csv"
"$BIN" benchmark pallet --list > "$LIST_FILE"
python3 scripts/check-vesting-weights.py --inventory "$LIST_FILE"
python3 scripts/check-session-weights.py --inventory "$LIST_FILE"

mapfile -t pallets < <(
  awk -F', ' '/^[a-z0-9_]+(::[a-z0-9_]+)*, / && $1 != "pallet" {print $1}' "$LIST_FILE" \
    | sort -u
)

benchmark_count="$(
  awk -F', ' '/^[a-z0-9_]+(::[a-z0-9_]+)*, / && $1 != "pallet" {count++} END {print count + 0}' \
    "$LIST_FILE"
)"

if [ "${#pallets[@]}" -eq 0 ] || [ "$benchmark_count" -eq 0 ]; then
  echo "ERROR: discovered no runtime benchmarks" >&2
  exit 1
fi

echo "== Discovered $benchmark_count benchmarks across ${#pallets[@]} pallets =="

# Every `benchmark pallet` invocation builds genesis from the chain spec and
# compiles the runtime blob, about 70 seconds on the CI runners, while the
# benchmarks themselves take seconds at this resolution. Run the pallets in
# four invocations instead of one each: the template pallets together, the
# mempool with its extra benchmarks, vesting and session without the template
# (their runtime-style weight modules), and frame_system_extensions alone with
# --high (DECODE_EXTRINSIC_HIGH). With a
# directory as --output the CLI writes one <pallet>.rs per pallet, `::`
# becoming `_`.
run_benchmarks() {
  local pallet_list="$1"
  shift
  echo "-- ${pallet_list//,/ }"
  "$BIN" benchmark pallet \
    --pallets "$pallet_list" \
    --extrinsic '*' \
    --steps "$STEPS" \
    --repeat "$REPEAT" \
    --min-duration 0 \
    --output "$OUTPUT_DIR" \
    "$@"
}

template_pallets=()
untemplated_pallets=()
for pallet in "${pallets[@]}"; do
  case "$pallet" in
    pallet_quantum_compute_mempool | frame_system_extensions) ;;
    pallet_vesting | pallet_session) untemplated_pallets+=("$pallet") ;;
    *) template_pallets+=("$pallet") ;;
  esac
done
template_list="$(IFS=,; echo "${template_pallets[*]}")"
untemplated_list="$(IFS=,; echo "${untemplated_pallets[*]}")"

# Excluded benchmarks: when the runtime benchmarks pallet_revive, exactly one,
# pallet_revive::v2_migration_step.
# - The benchmark inserts one old-format `CodeInfoOf` entry and asserts that the step's walk of the
#   whole map costs two step weights. Any contract at genesis adds an entry, and CreateX is at
#   genesis, so it costs three and fails.
# - The migration isn't wired: `Executive`'s migrations are `()` and there is no multi-block
#   migrator. Revive is priced on `SubstrateWeight`, so the weight is unused, and run-benchmarks.sh
#   never runs revive.
# - The runtime test `revive_v2_migration_step_on_the_createx_genesis` runs the step natively on this
#   genesis instead.
# - Follow-up A in the CreateX plan forks the benchmark to clear `CodeInfoOf` first, as the v3-v6
#   benchmarks clear their maps, and removes this exclusion and its guard.
# Fail closed: with pallet_revive listed, the list is exactly that name and the benchmark must still
# be listed. Without pallet_revive (an inventory that doesn't benchmark it) nothing is excluded.
excluded_benchmarks=()
case " ${pallets[*]} " in
  *" pallet_revive "*)
    excluded_benchmarks=(pallet_revive::v2_migration_step)
    if [ "${#excluded_benchmarks[@]}" -ne 1 ] ||
      [ "${excluded_benchmarks[0]}" != "pallet_revive::v2_migration_step" ]; then
      echo "ERROR: the preflight excludes exactly pallet_revive::v2_migration_step; got: ${excluded_benchmarks[*]}" >&2
      exit 1
    fi
    if ! awk -F', ' '$1 == "pallet_revive" && $2 == "v2_migration_step" {found = 1} END {exit !found}' \
      "$LIST_FILE"; then
      echo "ERROR: pallet_revive::v2_migration_step is no longer a runtime benchmark: remove its exclusion" >&2
      exit 1
    fi
    ;;
esac
exclude_args=()
if [ "${#excluded_benchmarks[@]}" -gt 0 ]; then
  exclude_args=(--exclude-extrinsics "$(IFS=,; echo "${excluded_benchmarks[*]}")")
fi

run_benchmarks "$template_list" --template .maintain/frame-weight-template.hbs \
  ${exclude_args[@]+"${exclude_args[@]}"}
run_benchmarks pallet_quantum_compute_mempool --extra \
  --template .maintain/frame-weight-template.hbs
run_benchmarks "$untemplated_list"
# Its own invocation, without the template (as run-benchmarks.sh generates it),
# and the only one with --high (see DECODE_EXTRINSIC_HIGH).
run_benchmarks frame_system_extensions --high "$DECODE_EXTRINSIC_HIGH"

for pallet in "${pallets[@]}"; do
  output="$OUTPUT_DIR/${pallet//::/_}.rs"
  if [ ! -s "$output" ]; then
    echo "ERROR: benchmark run generated no $output for $pallet" >&2
    exit 1
  fi

  if [ "$pallet" = "pallet_quantum_compute_mempool" ]; then
    bash scripts/run-benchmarks.sh --verify-regenerated-mempool "$output"
  fi

  if [ "$pallet" = "pallet_vesting" ]; then
    # Check all nine external-trait signatures, including while the tracked
    # module still aliases explicitly provisional upstream weights.
    python3 scripts/check-vesting-weights.py "$output"
    continue
  fi

  if [ "$pallet" = "pallet_session" ]; then
    # Both runtime-style signatures, including while the tracked module still
    # aliases the provisional upstream weights (Hacken F-2026-20514).
    python3 scripts/check-session-weights.py "$output"
    continue
  fi

  pallet_dir="pallets/$(echo "${pallet#pallet_}" | tr '_' '-')"
  tracked_weights="$pallet_dir/src/weights.rs"
  public_weights="$tracked_weights"
  if [ -f "$pallet_dir/src/benchmark_weights.rs" ]; then
    tracked_weights="$pallet_dir/src/benchmark_weights.rs"
  fi
  if [ ! -f "$tracked_weights" ]; then
    continue
  fi

  while IFS='|' read -r _ extrinsic; do
    tracked_signature="$(extract_signature "$extrinsic" "$tracked_weights")"
    generated_signature="$(extract_signature "$extrinsic" "$output")"

    if [ -z "$tracked_signature" ] || [ -z "$generated_signature" ]; then
      echo "ERROR: missing WeightInfo signature for $pallet::$extrinsic" >&2
      exit 1
    fi

    if [ "$(printf '%s' "$tracked_signature" | normalize_signature)" != \
      "$(printf '%s' "$generated_signature" | normalize_signature)" ]; then
      echo "ERROR: generated signature differs for $pallet::$extrinsic" >&2
      echo "  tracked:   $tracked_signature" >&2
      echo "  generated: $generated_signature" >&2
      exit 1
    fi

    if [ "$public_weights" != "$tracked_weights" ]; then
      public_signature="$(extract_signature "$extrinsic" "$public_weights")"
      if [ -z "$public_signature" ] || \
        [ "$(printf '%s' "$public_signature" | normalize_signature)" != \
          "$(printf '%s' "$generated_signature" | normalize_signature)" ]; then
        echo "ERROR: public wrapper signature differs for $pallet::$extrinsic" >&2
        echo "  public:    $public_signature" >&2
        echo "  generated: $generated_signature" >&2
        exit 1
      fi
    fi
  done < <(
    awk -F', ' -v pallet="$pallet" \
      '$1 == pallet {print $1 "|" $2}' \
      "$LIST_FILE"
  )
done

OVERHEAD_OUTPUT_DIR="$OUTPUT_DIR/overhead"
mkdir -p "$OVERHEAD_OUTPUT_DIR"

echo "== Checking runtime execution-overhead benchmark =="
"$BIN" benchmark overhead \
  --dev \
  --wasm-execution compiled \
  --warmup 1 \
  --repeat 1 \
  --max-ext-per-block 1 \
  --weight-path "$OVERHEAD_OUTPUT_DIR"

for output in block_weights.rs extrinsic_weights.rs; do
  if [ ! -s "$OVERHEAD_OUTPUT_DIR/$output" ]; then
    echo "ERROR: overhead benchmark did not generate $output" >&2
    exit 1
  fi
done

echo "== Production-runtime benchmark preflight passed =="
echo "Executed $benchmark_count pallet benchmarks and the overhead smoke test without modifying tracked weights."
