#!/usr/bin/env bash
set -euo pipefail

# CI sets CARGO_TARGET_DIR to a host volume outside the project dir, so the
# binary is not under ./target. Honour it for the default; an explicit
# QUIP_NODE_BINARY still wins.
node_binary="${QUIP_NODE_BINARY:-${CARGO_TARGET_DIR:-target}/debug/quip-network-node}"
node_log="$(mktemp)"
node_pid=""

# Sandboxed macOS shells may not expose the login keychain to
# rustls-native-certs even though the system PEM bundle is readable.
if [[ -z "${SSL_CERT_FILE:-}" ]] &&
  [[ "$(uname -s)" == "Darwin" ]] &&
  [[ -f /etc/ssl/cert.pem ]]; then
  export SSL_CERT_FILE=/etc/ssl/cert.pem
fi

cleanup() {
  if [[ -n "$node_pid" ]] && kill -0 "$node_pid" 2>/dev/null; then
    kill "$node_pid"
    wait "$node_pid" 2>/dev/null || true
  fi
  rm -f "$node_log"
}
trap cleanup EXIT

"$node_binary" --dev --tmp --no-prometheus >"$node_log" 2>&1 &
node_pid="$!"

# The node builds genesis and sets up the Wasm runtime before it answers RPC. The wait is a
# wall-clock deadline, QUIP_NODE_READY_TIMEOUT seconds (default 900); see wait-for-dev-node.sh.
# shellcheck source=wait-for-dev-node.sh
. "$(dirname "${BASH_SOURCE[0]}")/wait-for-dev-node.sh"
wait_for_dev_node "$node_pid" "$node_log"

npm run test:integration --prefix js/quip-signer
