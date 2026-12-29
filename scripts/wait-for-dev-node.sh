# Sourced by the scripts that start a `--dev` node and wait for its RPC (the browser-signer
# integration and the XQVM on-chain suite). Not executable on its own.
#
# wait_for_dev_node <node pid> <node log> [rpc url]
#
# Polls `system_health` until a complete, well-formed reply arrives, against a wall-clock deadline
# of QUIP_NODE_READY_TIMEOUT seconds (default 900). Each request is capped by the time left, and
# the deadline and the node are checked again before success is returned, so a late reply cannot
# pass. Fails closed: the node exiting, or the deadline passing, prints the node log and returns 1.
#
# Why 900 s: under CI load a debug `--dev` node has reached genesis about four minutes after
# starting and has not answered RPC within the previous 300 s. The likely cost is building the dev
# genesis: the node runs the runtime's genesis builder in Wasm, compiled first by a debug-built
# wasmtime. That happens at node start, inside this window, so no earlier build step can take it
# out. A hung node still fails.
#
# The Rust integration tests that start a `--dev` node read the same variable, with the same syntax
# and default, through `node/tests/common/mod.rs`.

wait_for_dev_node() {
  local pid=$1 log=$2 url=${3:-http://127.0.0.1:9944}
  local timeout=${QUIP_NODE_READY_TIMEOUT-900}
  if ! [[ "$timeout" =~ ^[1-9][0-9]*$ ]]; then
    echo "ERROR: QUIP_NODE_READY_TIMEOUT must be a positive whole number of seconds, not '$timeout'" >&2
    return 1
  fi
  # The reply check needs python3; without it every poll would fail and look like a slow node.
  if ! command -v python3 >/dev/null 2>&1; then
    echo "ERROR: wait_for_dev_node needs python3 to check the node's reply" >&2
    return 1
  fi
  local deadline=$((SECONDS + timeout)) left response
  while ((SECONDS < deadline)); do
    if ! kill -0 "$pid" 2>/dev/null; then
      cat "$log"
      echo "ERROR: node exited during startup" >&2
      return 1
    fi
    left=$((deadline - SECONDS))
    # The deadline can pass between the loop test and here; curl's --max-time 0 means no limit.
    ((left > 0)) || break
    ((left > 10)) && left=10
    # A failed or incomplete transfer (curl's exit status) is not a reply.
    if response="$(curl --silent --fail --max-time "$left" \
      --header 'content-type: application/json' \
      --data '{"id":1,"jsonrpc":"2.0","method":"system_health","params":[]}' \
      "$url" 2>/dev/null)" &&
      printf '%s' "$response" | python3 -I -c '
import json, sys
reply = json.load(sys.stdin)
sys.exit(0 if isinstance(reply, dict) and isinstance(reply.get("result"), dict) else 1)
' 2>/dev/null &&
      ((SECONDS < deadline)) && kill -0 "$pid" 2>/dev/null; then
      return 0
    fi
    ((SECONDS < deadline)) && sleep 1
  done
  cat "$log"
  echo "ERROR: node did not become ready within ${timeout}s (QUIP_NODE_READY_TIMEOUT)" >&2
  return 1
}
