#!/usr/bin/env bash
set -euo pipefail

# Usage:
#   scripts/check-weights-staleness.sh
#
# Warns when a merge request changes a pallet's benchmarkable surface without
# regenerating that pallet's weights. `benchmark-weights` is a manual job by
# design (it costs a serialized run on the reference machine), so forgetting it
# is otherwise silent: the MR merges with stale weights and the drift only
# surfaces later.
#
# This is a path-level heuristic, not an analysis. It cannot tell a comment
# change from a dispatch-path change, so it warns on some merge requests that
# genuinely need nothing. That is the intended trade — it is a reminder, not a
# gate. The calling job allows exit 1 so that a stale weight warns in CI.
#
# Classification:
#   touched    pallets/<name>/src/{lib,benchmarking}.rs changed
#   refreshed  pallets/<name>/src/{weights,benchmark_weights}.rs changed
#   stale      touched minus refreshed
#
# `touched` is filtered to pallets that actually have a benchmarking.rs in the
# tree. This excludes evm-chain-id, which carries no weights. Faucet and
# emission-controller now have benchmarks and are included automatically.
# Reading the tree rather than a hardcoded list means a pallet starts being
# covered the moment it gains benchmarks.
#
# quantum-pow's generated output is benchmark_weights.rs, not weights.rs, hence
# both names in the `refreshed` pattern.
#
# Required environment (CI-provided):
#   CI_MERGE_REQUEST_DIFF_BASE_SHA   merge-request pipelines only
#
# Exits 0 when clean, 1 when at least one pallet looks stale.

# Placeholder sentinel scan (W1-008). The path heuristic below counts any
# weights.rs edit as "refreshed", so a pallet that ships a generated weights.rs
# still carrying an unmeasured placeholder coefficient would pass as green while
# its production weight is wrong. A weights.rs containing BENCHMARK-PLACEHOLDER
# is therefore treated as stale regardless of the diff. The reference machine's
# `benchmark-weights` job overwrites the file and removes the sentinel, so this
# clears automatically once real weights land.
PALLETS_ROOT="${WEIGHTS_STALENESS_PALLETS_ROOT:-pallets}"
# Runtime-owned weight tables live in runtime*/src/weights/ (pallet_vesting,
# and GregoAI 006's runtime-local pallet_key_owner_proof), outside pallets/.
RUNTIMES_ROOT="${WEIGHTS_STALENESS_RUNTIMES_ROOT:-.}"
SENTINEL='BENCHMARK-PLACEHOLDER'

scan_placeholders() {
  local found="" w
  # Both generated weight files: pallets with a split weight surface (the
  # mempool, quantum-pow) keep part of it in benchmark_weights.rs.
  for w in "$PALLETS_ROOT"/*/src/weights.rs "$PALLETS_ROOT"/*/src/benchmark_weights.rs; do
    [ -f "$w" ] || continue
    if grep -q "$SENTINEL" "$w"; then
      found+="$(basename "$(dirname "$(dirname "$w")")")"$'\n'
    fi
  done
  # Runtime weight files are named by their path: both runtimes carry a copy.
  for w in "$RUNTIMES_ROOT"/runtime*/src/weights/*.rs; do
    [ -f "$w" ] || continue
    if grep -q "$SENTINEL" "$w"; then
      found+="${w#"$RUNTIMES_ROOT"/}"$'\n'
    fi
  done
  printf '%s' "$found" | sed '/^$/d' | sort -u
}

# `--placeholders-only`: scan the tree for placeholder weights and exit, without
# needing a merge-request diff. Used by the mutation-control test and by the
# blocking `benchmark-placeholder-gate` CI job on release tags and on merge
# requests into the default branch.
if [ "${1:-}" = "--placeholders-only" ]; then
  placeholder_stale="$(scan_placeholders)"
  if [ -n "$placeholder_stale" ]; then
    echo "STALE (placeholder weights): these pallets or runtime weight files ship an unmeasured ${SENTINEL}:"
    printf '%s\n' "$placeholder_stale" | sed 's/^/  - /'
    echo
    echo "Play the manual 'benchmark-weights' job to regenerate real weights and drop the sentinel."
    exit 1
  fi
  echo "OK: no pallet ships a ${SENTINEL} weight."
  exit 0
fi

base="${CI_MERGE_REQUEST_DIFF_BASE_SHA:?not a merge-request pipeline (needs GIT_DEPTH 0)}"

changed="$(git diff --name-only "$base"...HEAD)"

# Use extended regexes for alternation on both GNU and BSD sed.
# Keep # as the delimiter because the patterns contain |.
pallets_matching() {
  printf '%s\n' "$changed" | sed -E -n "$1" | sed '/^$/d' | sort -u
}

touched_all="$(pallets_matching 's#^pallets/([^/]*)/src/(lib|benchmarking)\.rs$#\1#p')"
refreshed="$(pallets_matching 's#^pallets/([^/]*)/src/(weights|benchmark_weights)\.rs$#\1#p')"

touched=""
unbenchmarked=""
while IFS= read -r pallet; do
  [ -n "$pallet" ] || continue
  if [ -f "pallets/$pallet/src/benchmarking.rs" ]; then
    touched+="$pallet"$'\n'
  else
    unbenchmarked+="$pallet"$'\n'
  fi
done <<<"$touched_all"

stale="$(comm -23 \
  <(printf '%s' "$touched" | sed '/^$/d') \
  <(printf '%s\n' "$refreshed" | sed '/^$/d'))"

# GregoAI 006's runtime-local benchmark, pallet_key_owner_proof: its weights
# (runtime*/src/weights/pallet_key_owner_proof.rs) depend on runtime files, not
# a pallet crate -- the benchmark module, the proof bounds, the proof systems'
# wrappers, BABE/GRANDPA `MaxAuthorities` (a changed line in configs/mod.rs),
# and the session key types (the `impl_opaque_keys!` block in lib.rs).
kop_inputs="$(printf '%s\n' "$changed" \
  | grep -E '^runtime(-testnet)?/src/configs/(key_owner_proof|key_owner_proof_benchmarking|slashing)\.rs$' \
  || true)"
# Not `grep -q`: under pipefail, grep exiting at the first match can SIGPIPE
# `git diff` on a large diff, failing the pipeline and skipping the warning.
if git diff "$base"...HEAD -- runtime/src/configs/mod.rs runtime-testnet/src/configs/mod.rs \
  | grep -E '^[-+][^-+].*MaxAuthorities' >/dev/null; then
  kop_inputs+=$'\n'"configs/mod.rs (MaxAuthorities)"
fi
# The key types set the trie the benchmarks rebuild. A diff line inside the
# macro need not mention it, so compare the whole block at the merge base and
# at HEAD.
merge_base="$(git merge-base "$base" HEAD)"
opaque_keys() { git show "$1:$2" 2>/dev/null | sed -n '/^impl_opaque_keys! {/,/^}/p'; }
for runtime_dir in runtime runtime-testnet; do
  lib="$runtime_dir/src/lib.rs"
  head_keys="$(opaque_keys HEAD "$lib" || true)"
  if git cat-file -e "HEAD:$lib" 2>/dev/null && [ -z "$head_keys" ]; then
    # Fail closed: a header this pattern no longer matches (path-qualified,
    # no space before the brace, indented) would otherwise hide every later
    # change to the key types.
    kop_inputs+=$'\n'"$lib (impl_opaque_keys! block not found)"
  elif [ "$(opaque_keys "$merge_base" "$lib")" != "$head_keys" ]; then
    kop_inputs+=$'\n'"$lib (SessionKeys)"
  fi
done
kop_refreshed="$(printf '%s\n' "$changed" \
  | grep -E '^runtime(-testnet)?/src/weights/pallet_key_owner_proof\.rs$' || true)"
# Why pallet_key_owner_proof is stale, printed under it below (claude F14):
# without the reasons a fail-closed warning reads like any other.
kop_reasons=""
if [ -n "$(printf '%s' "$kop_inputs" | sed '/^$/d')" ] && [ -z "$kop_refreshed" ]; then
  stale+=$'\n'"pallet_key_owner_proof (runtime*/src/weights/pallet_key_owner_proof.rs)"
  stale="$(printf '%s\n' "$stale" | sed '/^$/d')"
  kop_reasons="$(printf '%s\n' "$kop_inputs" | sed '/^$/d')"
fi

if [ -n "$unbenchmarked" ]; then
  echo "Ignoring pallets with no benchmarking.rs (nothing regenerates their weights):"
  printf '%s' "$unbenchmarked" | sed 's/^/  - /'
  echo
fi

# Not `grep -q` (E5j's class): on a long changed-file list, grep exiting at
# the match can break the pipe, fail the pipeline under pipefail, and drop
# the NOTE.
if printf '%s\n' "$changed" | grep -x 'runtime/src/benchmarks.rs' >/dev/null; then
  echo "NOTE: runtime/src/benchmarks.rs changed — the registered pallet set may have moved."
  echo
fi

# A fail-closed SessionKeys check names what to fix: once the macro's header
# changes form, every later MR warns until the pattern here is updated.
printf '%s\n' "$kop_reasons" | sed -n 's/^\(.*\) (impl_opaque_keys! block not found)$/\1/p' \
  | while IFS= read -r lib; do
    echo "NOTE: $lib: impl_opaque_keys! block not found; update the pattern in scripts/check-weights-staleness.sh."
    echo
  done

# On merge requests into the default branch the blocking
# benchmark-placeholder-gate scans for placeholders itself, so the advisory job
# sets WEIGHTS_STALENESS_PLACEHOLDERS_IN_GATE=1 there and the scan runs once
# per pipeline (GregoAI 006, MR !186). `--placeholders-only`, the gate's mode,
# returns above and never reads it.
#
# The switch is honoured only on a merge request into the default branch,
# where the gate runs (mythos, E5q). Supplied anywhere else -- a project,
# group or manual pipeline variable on an MR into another branch -- it is
# ignored, so a placeholder still warns where no gate would catch it.
defer_placeholders=0
if [ "${WEIGHTS_STALENESS_PLACEHOLDERS_IN_GATE:-}" = "1" ]; then
  if [ -n "${CI_DEFAULT_BRANCH:-}" ] \
    && [ "${CI_MERGE_REQUEST_TARGET_BRANCH_NAME:-}" = "$CI_DEFAULT_BRANCH" ]; then
    defer_placeholders=1
  else
    echo "NOTE: WEIGHTS_STALENESS_PLACEHOLDERS_IN_GATE=1 ignored: this merge request targets '${CI_MERGE_REQUEST_TARGET_BRANCH_NAME:-}', not the default branch '${CI_DEFAULT_BRANCH:-}', so no gate scans for placeholders here."
    echo
  fi
fi
if [ "$defer_placeholders" = "1" ]; then
  placeholder_stale=""
  echo "Placeholder scan: left to benchmark-placeholder-gate in this pipeline."
  echo
else
  placeholder_stale="$(scan_placeholders)"
fi

if [ -z "$stale" ] && [ -z "$placeholder_stale" ]; then
  if [ "$defer_placeholders" = "1" ]; then
    echo "OK: no pallet changed its benchmarkable surface without refreshed weights (placeholder weights: see benchmark-placeholder-gate)."
  else
    echo "OK: no pallet changed its benchmarkable surface without refreshed weights, and none ships a placeholder weight."
  fi
  exit 0
fi

if [ -n "$stale" ]; then
  echo "WARNING: these pallets changed lib.rs/benchmarking.rs but their weights were not regenerated:"
  printf '%s\n' "$stale" | sed 's/^/  - /'
  # pallet_key_owner_proof is appended last, so its reasons follow it.
  if [ -n "$kop_reasons" ]; then
    printf '%s\n' "$kop_reasons" | sed 's/^/      because: /'
  fi
  echo
fi

if [ -n "$placeholder_stale" ]; then
  echo "WARNING: these pallets or runtime weight files ship an unmeasured ${SENTINEL} weight (W1-008):"
  printf '%s\n' "$placeholder_stale" | sed 's/^/  - /'
  echo
fi

echo "If the change can affect weights, play the manual 'benchmark-weights' job on this MR."
echo "If it cannot (comments, tests, internal refactor with no dispatch-path change), ignore this."
exit 1
