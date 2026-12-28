#!/usr/bin/env bash
# Self-test for scripts/wait-for-dev-node.sh, with a fake node: a local HTTP server that answers
# `system_health` only after a delay. Seconds; no node build.
set -uo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=wait-for-dev-node.sh
. "$here/wait-for-dev-node.sh"

work="$(mktemp -d)"
pids=()
cleanup() {
  for p in "${pids[@]}"; do kill "$p" 2>/dev/null; done
  wait 2>/dev/null
  rm -rf "$work"
}
trap cleanup EXIT
failures=0
check() { # name expected-status actual-status
  if [[ "$2" == "$3" ]]; then echo "ok   $1"; else echo "FAIL $1 (expected $2, got $3)"; failures=$((failures + 1)); fi
}

# A fake node on a free port. Modes:
# - listen <delay>: starts listening after <delay> seconds, then answers at once;
# - late <delay>: listens at once, but answers each request after <delay> seconds;
# - truncated: listens at once, and sends a body shorter than its Content-Length;
# - error: listens at once, and answers with a JSON-RPC error, not a result.
fake_node() { # mode [delay] -> sets fake_pid, fake_url, fake_log
  local mode=$1 delay=${2:-0} port
  port="$(python3 -I -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')"
  python3 -I - "$mode" "$delay" "$port" >"$work/node-$port.log" 2>&1 <<'PY' &
import http.server, sys, time
mode, delay, port = sys.argv[1], float(sys.argv[2]), int(sys.argv[3])
if mode == "listen":
    time.sleep(delay)
class H(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def do_POST(self):
        self.rfile.read(int(self.headers.get("Content-Length") or 0))
        if mode == "late":
            time.sleep(delay)
        body = b'{"jsonrpc":"2.0","id":1,"result":{"peers":0}}'
        if mode == "error":
            body = b'{"jsonrpc":"2.0","id":1,"error":{"code":-32601,"message":"result"}}'
        if mode == "null":
            body = b'{"jsonrpc":"2.0","id":1,"result":null}'
        length = len(body)
        if mode == "truncated":
            body = body[: body.index(b"result") + 8]
        self.send_response(200); self.send_header("Content-Length", str(length)); self.end_headers()
        self.wfile.write(body); self.wfile.flush()
        if mode == "truncated":
            self.close_connection = True
print("fake node up", flush=True)
http.server.ThreadingHTTPServer(("127.0.0.1", port), H).serve_forever()
PY
  fake_pid=$!
  pids+=("$fake_pid")
  fake_url="http://127.0.0.1:$port"
  fake_log="$work/node-$port.log"
}

# A slow node within the deadline is ready.
fake_node listen 3
QUIP_NODE_READY_TIMEOUT=10 wait_for_dev_node "$fake_pid" "$fake_log" "$fake_url" >/dev/null 2>&1
check "a node ready after 3 s passes a 10 s deadline" 0 $?

# A node slower than the deadline fails, and says why.
fake_node listen 30
QUIP_NODE_READY_TIMEOUT=3 wait_for_dev_node "$fake_pid" "$fake_log" "$fake_url" >"$work/out" 2>&1
check "a node not ready within 3 s fails" 1 $?
grep -q "did not become ready within 3s" "$work/out"
check "the failure names the deadline" 0 $?

# A reply that arrives after the deadline is not readiness (each request is capped by the time
# left, and the deadline is checked again before success).
fake_node late 4
QUIP_NODE_READY_TIMEOUT=2 wait_for_dev_node "$fake_pid" "$fake_log" "$fake_url" >"$work/out" 2>&1
check "a reply later than the deadline fails" 1 $?

# A truncated reply, cut off after the word "result", is not readiness.
fake_node truncated
QUIP_NODE_READY_TIMEOUT=4 wait_for_dev_node "$fake_pid" "$fake_log" "$fake_url" >"$work/out" 2>&1
check "a truncated reply fails" 1 $?

# A JSON-RPC error that mentions "result" is not readiness.
fake_node error
QUIP_NODE_READY_TIMEOUT=4 wait_for_dev_node "$fake_pid" "$fake_log" "$fake_url" >"$work/out" 2>&1
check "an error reply fails" 1 $?

# The deadline passing just before a request: curl is never started with --max-time 0. The PID
# check (`kill -0`) is stubbed to move the clock past the deadline, as a slow second would.
(
  calls="$work/curl-calls"
  : >"$calls"
  kill() { SECONDS=$((SECONDS + 100)); return 0; }
  curl() { echo "$*" >>"$calls"; return 7; }
  QUIP_NODE_READY_TIMEOUT=5 wait_for_dev_node "$$" /dev/null "http://127.0.0.1:9" >"$work/out" 2>&1
  status=$?
  [[ $status == 1 && ! -s "$calls" ]] && grep -q "did not become ready within 5s" "$work/out"
)
check "no request is made once the deadline has passed" 0 $?

# Without python3 the wait says so at once instead of looking like a slow node.
(
  command() { [[ "$1 $2" == "-v python3" ]] && return 1; builtin command "$@"; }
  QUIP_NODE_READY_TIMEOUT=60 wait_for_dev_node "$$" /dev/null "http://127.0.0.1:9" >"$work/out" 2>&1
  status=$?
  [[ $status == 1 ]] && grep -q "needs python3" "$work/out"
)
check "a missing python3 is reported, not waited out" 0 $?

# A null result is not readiness: `result` must be an object.
fake_node null
QUIP_NODE_READY_TIMEOUT=4 wait_for_dev_node "$fake_pid" "$fake_log" "$fake_url" >"$work/out" 2>&1
check "a null result fails" 1 $?

# The default is 900 s: a node ready after 3 s passes with no variable set.
fake_node listen 3
(unset QUIP_NODE_READY_TIMEOUT; wait_for_dev_node "$fake_pid" "$fake_log" "$fake_url" >/dev/null 2>&1)
check "the default deadline passes a slow node" 0 $?
grep -q 'QUIP_NODE_READY_TIMEOUT-900' "$here/wait-for-dev-node.sh"
check "the default is 900 s" 0 $?

# A node that exits fails at once, not at the deadline.
sleep 0.1 &
gone=$!
wait "$gone"
start=$SECONDS
QUIP_NODE_READY_TIMEOUT=60 wait_for_dev_node "$gone" /dev/null "http://127.0.0.1:9" >"$work/out" 2>&1
check "an exited node fails" 1 $?
(( SECONDS - start < 10 ))
check "and fails without waiting for the deadline" 0 $?

# A malformed deadline fails closed, at once and with its reason. Against an exited pid, so a value
# that slipped through to the wait would fail with a different message rather than hang.
sleep 0.1 &
dead=$!
wait "$dead"
for bad in 0 -5 abc 1.5 ""; do
  QUIP_NODE_READY_TIMEOUT="$bad" wait_for_dev_node "$dead" /dev/null "http://127.0.0.1:9" >"$work/out" 2>&1
  status=$?
  [[ $status == 1 ]] && grep -q "must be a positive whole number" "$work/out"
  check "QUIP_NODE_READY_TIMEOUT='$bad' is refused with its reason" 0 $?
done

# The Python live-spec smoke takes the same default and variable.
default="$(cd "$here" && python3 -I -c 'import importlib.util, os
os.environ.pop("QUIP_NODE_READY_TIMEOUT", None)
s = importlib.util.spec_from_file_location("smoke", "smoke-live-testnet-spec.py"); m = importlib.util.module_from_spec(s); s.loader.exec_module(m)
print(m.default_ready_timeout())')"
check "the live-spec smoke defaults to 900 s" 900.0 "$default"
set_to="$(cd "$here" && QUIP_NODE_READY_TIMEOUT=42 python3 -I -c 'import importlib.util
s = importlib.util.spec_from_file_location("smoke", "smoke-live-testnet-spec.py"); m = importlib.util.module_from_spec(s); s.loader.exec_module(m)
print(m.default_ready_timeout())')"
check "and honours QUIP_NODE_READY_TIMEOUT" 42.0 "$set_to"
for bad in 1.5 inf 1e999 0 "" abc; do
  (cd "$here" && QUIP_NODE_READY_TIMEOUT="$bad" python3 -I -c 'import importlib.util
s = importlib.util.spec_from_file_location("smoke", "smoke-live-testnet-spec.py"); m = importlib.util.module_from_spec(s); s.loader.exec_module(m)
m.default_ready_timeout()' >/dev/null 2>&1)
  check "the live-spec smoke refuses QUIP_NODE_READY_TIMEOUT='$bad'" 1 $?
done
# An explicit --timeout works whatever the variable says, and must be finite.
(cd "$here" && QUIP_NODE_READY_TIMEOUT=abc python3 -I smoke-live-testnet-spec.py --help >/dev/null 2>&1)
check "--help works with a malformed variable" 0 $?
(cd "$here" && python3 -I smoke-live-testnet-spec.py /bin/true --log-dir "$work/smoke" --timeout inf >"$work/out" 2>&1)
check "--timeout inf is refused" 1 $?
grep -q "positive and finite" "$work/out"
check "with its reason" 0 $?

if ((failures)); then
  echo "wait-for-dev-node self-test: $failures FAILED"
  exit 1
fi
echo "wait-for-dev-node self-test: PASS"
