# Sourced by the scripts that start a `--dev` node and wait for its RPC (the browser-signer
# integration and the XQVM on-chain suite). Not executable on its own.
#
# wait_for_dev_node <node pid> <node log> [rpc url]
#
# Polls `system_health` until it answers, against a wall-clock deadline of
# QUIP_NODE_READY_TIMEOUT seconds (default 900). Fails closed: the node exiting, or the deadline
# passing, prints the node log and returns 1.
#
# Why 900 s: a debug node builds the dev genesis by running the runtime's genesis builder in Wasm,
# and compiles that Wasm with a debug-built wasmtime first. On a CI runner shared with cargo-test
# jobs this has taken about four minutes, past the previous 300 s. That work happens at node start,
# inside this window, so no earlier build step can take it out. A hung node still fails.

wait_for_dev_node() {
  local pid=$1 log=$2 url=${3:-http://127.0.0.1:9944}
  local timeout=${QUIP_NODE_READY_TIMEOUT-900}
  if ! [[ "$timeout" =~ ^[1-9][0-9]*$ ]]; then
    echo "ERROR: QUIP_NODE_READY_TIMEOUT must be a positive whole number of seconds, not '$timeout'" >&2
    return 1
  fi
  local deadline=$((SECONDS + timeout)) response
  while ((SECONDS < deadline)); do
    if ! kill -0 "$pid" 2>/dev/null; then
      cat "$log"
      echo "ERROR: node exited during startup" >&2
      return 1
    fi
    response="$(curl --silent --show-error --max-time 10 \
      --header 'content-type: application/json' \
      --data '{"id":1,"jsonrpc":"2.0","method":"system_health","params":[]}' \
      "$url" 2>/dev/null || true)"
    if [[ "$response" == *'"result"'* ]]; then
      return 0
    fi
    sleep 1
  done
  cat "$log"
  echo "ERROR: node did not become ready within ${timeout}s (QUIP_NODE_READY_TIMEOUT)" >&2
  return 1
}
