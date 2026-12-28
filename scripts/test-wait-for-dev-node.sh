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

# A fake node: listens on a free port after `delay` seconds, then answers any POST with a result.
fake_node() { # delay -> sets fake_pid, fake_url
  local delay=$1 port
  port="$(python3 -I -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')"
  python3 -I - "$delay" "$port" >"$work/node-$port.log" 2>&1 <<'PY' &
import http.server, sys, time
time.sleep(float(sys.argv[1]))
class H(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def do_POST(self):
        self.rfile.read(int(self.headers.get("Content-Length") or 0))
        body = b'{"jsonrpc":"2.0","id":1,"result":{"peers":0}}'
        self.send_response(200); self.send_header("Content-Length", str(len(body))); self.end_headers()
        self.wfile.write(body)
print("fake node up", flush=True)
http.server.HTTPServer(("127.0.0.1", int(sys.argv[2])), H).serve_forever()
PY
  fake_pid=$!
  pids+=("$fake_pid")
  fake_url="http://127.0.0.1:$port"
  fake_log="$work/node-$port.log"
}

# A slow node within the deadline is ready.
fake_node 3
QUIP_NODE_READY_TIMEOUT=10 wait_for_dev_node "$fake_pid" "$fake_log" "$fake_url" >/dev/null 2>&1
check "a node ready after 3 s passes a 10 s deadline" 0 $?

# A node slower than the deadline fails, and says why.
fake_node 30
QUIP_NODE_READY_TIMEOUT=3 wait_for_dev_node "$fake_pid" "$fake_log" "$fake_url" >"$work/out" 2>&1
check "a node not ready within 3 s fails" 1 $?
grep -q "did not become ready within 3s" "$work/out"
check "the failure names the deadline" 0 $?

# The default is 900 s: a node ready after 3 s passes with no variable set.
fake_node 3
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

# A malformed deadline fails closed.
for bad in 0 -5 abc 1.5 ""; do
  QUIP_NODE_READY_TIMEOUT="$bad" wait_for_dev_node "$$" /dev/null "http://127.0.0.1:9" >/dev/null 2>&1
  check "QUIP_NODE_READY_TIMEOUT='$bad' is refused" 1 $?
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

if ((failures)); then
  echo "wait-for-dev-node self-test: $failures FAILED"
  exit 1
fi
echo "wait-for-dev-node self-test: PASS"
