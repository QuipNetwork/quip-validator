#!/usr/bin/env bash
# Fixture test for check-weights-staleness.sh's advisory heuristic on GregoAI
# 006's runtime-local benchmark: a change to one of pallet_key_owner_proof's
# inputs without regenerated runtime weights warns (exit 1); with the weights
# refreshed, or for an unrelated change, it is quiet (exit 0). It runs the
# script in a disposable git repository; working trees are never mutated.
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
cd "$tmp"
git init -q
git config user.name fixture
git config user.email fixture@example.invalid
# No background gc: it could still be writing .git when the trap removes it.
git config gc.auto 0
git config maintenance.auto false
mkdir -p runtime/src/configs runtime/src/weights pallets
printf 'pub fn bench() {}\n' > runtime/src/configs/key_owner_proof_benchmarking.rs
printf 'pub fn weight() {}\n' > runtime/src/weights/pallet_key_owner_proof.rs
printf 'type MaxAuthorities = ConstU32<64>;\ntype Other = ();\n' > runtime/src/configs/mod.rs
cat > runtime/src/lib.rs <<'RS'
impl_opaque_keys! {
    pub struct SessionKeys {
        pub babe: Babe,
        pub grandpa: Grandpa,
    }
}
fn other() {}
RS
git add -A && git commit -qm base
base="$(git rev-parse HEAD)"

run() { CI_MERGE_REQUEST_DIFF_BASE_SHA="$base" bash "$script" 2>&1; }
expect() {
  local want="$1" what="$2" out code
  set +e
  out="$(run)"; code=$?
  set -e
  [ "$code" -eq "$want" ] || fail "$what: expected exit $want, got $code (output: $out)"
  if [ "$want" -eq 1 ]; then
    printf '%s\n' "$out" | grep -q 'pallet_key_owner_proof' \
      || fail "$what: pallet_key_owner_proof not reported (output: $out)"
  fi
}
reset() { git reset -q --hard "$base"; }

# The benchmark module changed, its weights not regenerated: warn.
printf 'pub fn bench() { /* changed */ }\n' > runtime/src/configs/key_owner_proof_benchmarking.rs
git commit -qam bench
expect 1 "benchmark changed"

# ... with the weights regenerated in the same MR: quiet.
printf 'pub fn weight() { /* regenerated */ }\n' > runtime/src/weights/pallet_key_owner_proof.rs
git commit -qam weights
expect 0 "benchmark and weights changed"
reset

# A MaxAuthorities line changed in configs/mod.rs: warn.
printf 'type MaxAuthorities = ConstU32<128>;\ntype Other = ();\n' > runtime/src/configs/mod.rs
git commit -qam authorities
expect 1 "MaxAuthorities changed"
reset

# The same in a large diff: the match comes first and the diff runs on for
# megabytes, so a reader that stops at the match (`grep -q` under pipefail)
# would break the pipe and lose the warning.
{
  printf 'type MaxAuthorities = ConstU32<128>;\ntype Other = ();\n'
  awk 'BEGIN { for (i = 0; i < 200000; i++) printf "// filler line %d of a large change\n", i }'
} > runtime/src/configs/mod.rs
git commit -qam large
expect 1 "MaxAuthorities changed in a large diff"
reset

# A session key type added inside `impl_opaque_keys!`: warn, though the
# added line itself does not name SessionKeys.
cat > runtime/src/lib.rs <<'RS'
impl_opaque_keys! {
    pub struct SessionKeys {
        pub babe: Babe,
        pub grandpa: Grandpa,
        pub beefy: Beefy,
    }
}
fn other() {}
RS
git commit -qam keys
expect 1 "SessionKeys changed"
reset

# The macro's header in a form the extraction does not match (path-qualified),
# already on the base: a later key change must still warn. Without failing
# closed both sides extract nothing, compare equal, and stay quiet for good.
cat > runtime/src/lib.rs <<'RS'
sp_runtime::impl_opaque_keys! {
    pub struct SessionKeys {
        pub babe: Babe,
        pub grandpa: Grandpa,
    }
}
fn other() {}
RS
git commit -qam qualified
qualified_base="$(git rev-parse HEAD)"
cat > runtime/src/lib.rs <<'RS'
sp_runtime::impl_opaque_keys! {
    pub struct SessionKeys {
        pub babe: Babe,
        pub grandpa: Grandpa,
        pub beefy: Beefy,
    }
}
fn other() {}
RS
git commit -qam qualified-keys
base_saved="$base"; base="$qualified_base"
expect 1 "SessionKeys changed under an unmatched impl_opaque_keys! header"
# The reason is printed, so the warning points at the pattern to fix.
set +e
out="$(run)"
set -e
printf '%s\n' "$out" | grep 'impl_opaque_keys! block not found' >/dev/null \
  || fail "unmatched header: the 'block not found' reason is not printed (output: $out)"
base="$base_saved"
reset

# Negative control: another line of configs/mod.rs changed: quiet.
printf 'type MaxAuthorities = ConstU32<64>;\ntype Other = u8;\n' > runtime/src/configs/mod.rs
git commit -qam other
expect 0 "unrelated configs/mod.rs change"
reset

# Negative control: another line of lib.rs changed: quiet.
cat > runtime/src/lib.rs <<'RS'
impl_opaque_keys! {
    pub struct SessionKeys {
        pub babe: Babe,
        pub grandpa: Grandpa,
    }
}
fn other() { let _ = 1; }
RS
git commit -qam lib-other
expect 0 "unrelated lib.rs change"

# The advisory scan reports a placeholder weight -- unless the pipeline's
# blocking gate scans for it (WEIGHTS_STALENESS_PLACEHOLDERS_IN_GATE=1, set on
# merge requests into the default branch), so it runs once per pipeline.
printf '// BENCHMARK-PLACEHOLDER\npub fn w() {}\n' > runtime/src/weights/demo_table.rs
git add -A && git commit -qm placeholder
set +e
out="$(run)"; code=$?
set -e
[ "$code" -eq 1 ] && printf '%s\n' "$out" | grep 'demo_table.rs' >/dev/null \
  || fail "placeholder in an MR: not reported (exit $code, output: $out)"
set +e
out="$(WEIGHTS_STALENESS_PLACEHOLDERS_IN_GATE=1 CI_MERGE_REQUEST_TARGET_BRANCH_NAME=main CI_DEFAULT_BRANCH=main run)"; code=$?
set -e
[ "$code" -eq 0 ] && printf '%s\n' "$out" | grep 'left to benchmark-placeholder-gate' >/dev/null \
  || fail "placeholder left to the gate: expected exit 0 and the note (exit $code, output: $out)"
# Supplied on an MR into another branch, or with no MR target at all, the
# switch is ignored with a NOTE and the placeholder still warns (E5q).
for env in "CI_MERGE_REQUEST_TARGET_BRANCH_NAME=grego-audit CI_DEFAULT_BRANCH=main" "CI_DEFAULT_BRANCH=main" ""; do
  set +e
  # $env is word-split on purpose: zero, one or two NAME=value words.
  # shellcheck disable=SC2086
  out="$(env WEIGHTS_STALENESS_PLACEHOLDERS_IN_GATE=1 $env CI_MERGE_REQUEST_DIFF_BASE_SHA="$base" bash "$script" 2>&1)"; code=$?
  set -e
  [ "$code" -eq 1 ] && printf '%s\n' "$out" | grep 'demo_table.rs' >/dev/null \
    && printf '%s\n' "$out" | grep 'WEIGHTS_STALENESS_PLACEHOLDERS_IN_GATE=1 ignored' >/dev/null \
    || fail "switch outside an MR into the default branch ('$env'): expected the NOTE and the placeholder reported, exit 1 (exit $code, output: $out)"
done
reset

# The benchmarks.rs NOTE survives a long changed-file list: the file sorts
# before thousands of others, so a reader that stops at the match would break
# the pipe and drop the NOTE.
mkdir -p zz
printf 'pub fn benches() {}\n' > runtime/src/benchmarks.rs
for i in $(seq 1 6000); do printf '%s\n' "$i" > "zz/changed_file_$i.txt"; done
git add -A && git commit -qm many
set +e
out="$(run)"
set -e
printf '%s\n' "$out" | grep 'NOTE: runtime/src/benchmarks.rs changed' >/dev/null \
  || fail "benchmarks.rs in a long changed-file list: the NOTE was dropped (output: $out)"
reset

echo "OK: pallet_key_owner_proof's inputs flag its runtime weights as stale, and only those."
