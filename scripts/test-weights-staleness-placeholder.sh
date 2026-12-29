#!/usr/bin/env bash
# Mutation control for the BENCHMARK-PLACEHOLDER staleness scan added to
# check-weights-staleness.sh (W1-008 part 2). It proves the scan reports stale
# with the sentinel present and clean without it, so a broken scan (always-pass
# or always-fail) flips one assertion.
#
# Disposable fixtures, pointed at via WEIGHTS_STALENESS_PALLETS_ROOT and
# WEIGHTS_STALENESS_RUNTIMES_ROOT (runtime*/src/weights/), keep this
# stable after the reference machine regenerates the real weights and the
# sentinel disappears from the tree. Working trees are never mutated.
set -euo pipefail

repo_root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
script="$repo_root/scripts/check-weights-staleness.sh"
# The fixture sets the advisory skip itself where it tests it: on a merge
# request into the default branch, CI puts WEIGHTS_STALENESS_PLACEHOLDERS_IN_GATE=1
# in this job's environment, and an inherited value would change the cases.
# The switch's guard reads the MR's target and default branch, so those are
# cleared too and set per case, as are the scan-root hooks (E5r): a pipeline
# variable must not point the fixture's scans away from its own tree.
unset WEIGHTS_STALENESS_PLACEHOLDERS_IN_GATE CI_MERGE_REQUEST_TARGET_BRANCH_NAME CI_DEFAULT_BRANCH \
  WEIGHTS_STALENESS_PALLETS_ROOT WEIGHTS_STALENESS_RUNTIMES_ROOT

fail() { echo "FAIL: $1" >&2; exit 1; }

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/demo/src"

mkdir -p "$tmp/rt"
run() {
  WEIGHTS_STALENESS_PALLETS_ROOT="$tmp" WEIGHTS_STALENESS_RUNTIMES_ROOT="$tmp/rt" \
    bash "$script" --placeholders-only 2>&1
}

# With the sentinel: the scan must report stale (exit 1) and name the pallet.
cat > "$tmp/demo/src/weights.rs" <<'RS'
// BENCHMARK-PLACEHOLDER(W1-008)
pub fn x() {}
RS
set +e
out="$(run)"; code=$?
set -e
[ "$code" -eq 1 ] || fail "sentinel present: expected exit 1, got $code (output: $out)"
printf '%s\n' "$out" | grep -q 'demo' || fail "sentinel present: pallet 'demo' not reported"

# Without the sentinel: the scan must pass (exit 0).
cat > "$tmp/demo/src/weights.rs" <<'RS'
pub fn x() {}
RS
set +e
out="$(run)"; code=$?
set -e
[ "$code" -eq 0 ] || fail "sentinel absent: expected exit 0, got $code (output: $out)"

# The sentinel in a benchmark_weights.rs must be found too: pallets with a split
# weight surface (the mempool, quantum-pow) keep part of it there.
cat > "$tmp/demo/src/benchmark_weights.rs" <<'RS'
// BENCHMARK-PLACEHOLDER(W1-008)
pub fn y() {}
RS
set +e
out="$(run)"; code=$?
set -e
[ "$code" -eq 1 ] || fail "sentinel in benchmark_weights.rs: expected exit 1, got $code (output: $out)"
printf '%s\n' "$out" | grep -q 'demo' || fail "sentinel in benchmark_weights.rs: pallet 'demo' not reported"
rm "$tmp/demo/src/benchmark_weights.rs"

# A runtime-owned weight table (GregoAI 006's pallet_key_owner_proof lives in
# runtime*/src/weights/, outside pallets/): the sentinel there is found, in
# either runtime, and named by its path.
for runtime in runtime runtime-testnet; do
  mkdir -p "$tmp/rt/$runtime/src/weights"
  cat > "$tmp/rt/$runtime/src/weights/demo_table.rs" <<'RS'
// BENCHMARK-PLACEHOLDER: not measured yet.
pub fn z() {}
RS
  set +e
  out="$(run)"; code=$?
  set -e
  [ "$code" -eq 1 ] || fail "sentinel in $runtime/src/weights: expected exit 1, got $code (output: $out)"
  printf '%s\n' "$out" | grep -q "$runtime/src/weights/demo_table.rs" \
    || fail "sentinel in $runtime/src/weights: the file is not reported (output: $out)"
  # Negative control: the same table without the sentinel passes.
  cat > "$tmp/rt/$runtime/src/weights/demo_table.rs" <<'RS'
pub fn z() {}
RS
  set +e
  out="$(run)"; code=$?
  set -e
  [ "$code" -eq 0 ] || fail "no sentinel in $runtime/src/weights: expected exit 0, got $code (output: $out)"
done

# The gate cannot be switched off: `--placeholders-only` ignores the
# advisory job's WEIGHTS_STALENESS_PLACEHOLDERS_IN_GATE.
cat > "$tmp/rt/runtime/src/weights/demo_table.rs" <<'RS'
// BENCHMARK-PLACEHOLDER: not measured yet.
pub fn z() {}
RS
set +e
out="$(WEIGHTS_STALENESS_PLACEHOLDERS_IN_GATE=1 CI_MERGE_REQUEST_TARGET_BRANCH_NAME=main CI_DEFAULT_BRANCH=main run)"; code=$?
set -e
[ "$code" -eq 1 ] || fail "the gate's scan obeyed the advisory skip: expected exit 1, got $code (output: $out)"
rm "$tmp/rt/runtime/src/weights/demo_table.rs"

echo "OK: placeholder scan reports stale with the sentinel (weights.rs, benchmark_weights.rs or runtime*/src/weights/*.rs) and clean without it."
