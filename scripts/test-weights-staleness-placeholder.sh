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

echo "OK: placeholder scan reports stale with the sentinel (weights.rs, benchmark_weights.rs or runtime*/src/weights/*.rs) and clean without it."
