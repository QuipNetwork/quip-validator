#!/usr/bin/env python3
"""Exercise local-v2 BABE authoring, peer import, and the v1 rejection control."""

import argparse
from contextlib import ExitStack, contextmanager
import json
from pathlib import Path
import re
import signal
import socket
import subprocess
import time
import urllib.request


BUILD = Path(__file__).resolve().parents[1] / "target/local-v2"
NODE = BUILD / "quip-network-node"
CONTROL = BUILD / "debug/examples/local_v2_babe_control"
CHAIN = ["--chain", "local-v2"]


def rpc(port, method, *params):
    body = json.dumps({"jsonrpc": "2.0", "id": 1, "method": method, "params": params})
    request = urllib.request.Request(f"http://127.0.0.1:{port}", body.encode(),
                                     {"Content-Type": "application/json"})
    with urllib.request.urlopen(request, timeout=4) as response:
        result = json.load(response)
    if "error" in result:
        raise RuntimeError(f"{method}: {result['error']}")
    return result["result"]


def wait_for(process, check, description, timeout=150):
    deadline = time.monotonic() + timeout
    while process.poll() is None and time.monotonic() < deadline:
        try:
            result = check()
            if result:
                return result
        except (OSError, TimeoutError):
            pass
        time.sleep(0.5)
    raise RuntimeError(f"Waiting for {description} failed (node exit {process.poll()}); see node logs")


def ports():
    # Reserve all four at once so the kernel gives each role a different port.
    with ExitStack() as stack:
        sockets = [stack.enter_context(socket.socket()) for _ in range(4)]
        for sock in sockets:
            sock.bind(("127.0.0.1", 0))
        return [sock.getsockname()[1] for sock in sockets]


def peer_address(base, port):
    key = subprocess.run([NODE, "key", "generate-node-key", *CHAIN, "--base-path", base],
                         check=True, capture_output=True, text=True)
    peer, = re.findall(r"^([A-Za-z0-9]{40,})$", key.stderr, re.MULTILINE)
    return f"/ip4/127.0.0.1/tcp/{port}/p2p/{peer}"


@contextmanager
def run_node(base, p2p, rpc_port, peer, *args):
    command = [NODE, *CHAIN, "--base-path", base, "--listen-addr", f"/ip4/127.0.0.1/tcp/{p2p}",
               "--rpc-port", str(rpc_port), "--reserved-only", "--reserved-nodes", peer,
               "--no-mdns", "--no-telemetry", "--no-prometheus", "--disable-log-color", *args]
    with base.with_suffix(".log").open("w") as log:
        process = subprocess.Popen(command, stdout=log, stderr=subprocess.STDOUT)
        try:
            yield process
        finally:
            if process.poll() is None:
                process.send_signal(signal.SIGINT)
                try:
                    process.wait(timeout=20)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait()


def file_import(observer, name, blocks):
    path = observer.parent / f"{name}.jsonl"
    with path.open("w") as stream:
        for block in blocks:
            print(json.dumps(block), file=stream)
    result = subprocess.run([NODE, "import-blocks", *CHAIN, "--base-path", observer, path],
                            stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, timeout=180)
    path.with_suffix(".log").write_text(result.stdout)
    return result


def exercise(run):
    author, observer = run / "author", run / "observer"
    author_p2p, author_rpc, observer_p2p, observer_rpc = ports()
    author_peer = peer_address(author, author_p2p)
    observer_peer = peer_address(observer, observer_p2p)
    with run_node(author, author_p2p, author_rpc, observer_peer,
                  "--alice", "--validator", "--force-authoring") as alice:
        genesis = wait_for(alice, lambda: rpc(author_rpc, "chain_getBlockHash", 0), "author genesis")
        parents = []
        for height in range(1, 65):
            block_hash = wait_for(alice, lambda: rpc(author_rpc, "chain_getBlockHash", height),
                                  f"authored block {height}", timeout=60)
            block = rpc(author_rpc, "chain_getBlock", block_hash)
            epoch = rpc(author_rpc, "state_call", "BabeApi_current_epoch", "0x", block_hash)
            check = subprocess.run([CONTROL], input=json.dumps([block["block"]["header"], epoch]),
                                   text=True, stdout=subprocess.PIPE, check=True, timeout=30)
            control = json.loads(check.stdout)
            if control is not None:
                break
            parents.append(block)
        else:
            raise RuntimeError("Alice authored no primary block in the first 64 blocks")

        # Give the observer the parents only. Its first attempt at this height uses v1.
        if parents:
            file_import(observer, "parents", parents).check_returncode()
        legacy = {"block": dict(block["block"], header=control["header"]), "justifications": None}
        rejected = file_import(observer, "v1-import", [legacy])
        if rejected.returncode == 0 or not any(
            control["hash"] in line and "VRF verification failed" in line
            for line in rejected.stdout.splitlines()
        ):
            raise RuntimeError(f"Expected a BABE VRF rejection for the v1 control; see {run}/v1-import.log")

        # Reopen the same database with no authority keys and sync the v2 block over P2P.
        with run_node(observer, observer_p2p, observer_rpc, author_peer) as peer:
            if wait_for(peer, lambda: rpc(observer_rpc, "chain_getBlockHash", 0), "observer genesis") != genesis:
                raise RuntimeError("Observer and author genesis hashes differ")
            wait_for(peer, lambda: rpc(observer_rpc, "system_health")["peers"], "reserved peer connection")
            wait_for(peer, lambda: rpc(observer_rpc, "chain_getBlockHash", height) == block_hash,
                     f"peer import of primary block {height}")
            if rpc(observer_rpc, "chain_getBlock", block_hash)["block"] != block["block"]:
                raise RuntimeError("Observer returned a different primary block")
            if rpc(observer_rpc, "chain_getHeader", control["hash"]) is not None:
                raise RuntimeError("Observer stored the rejected v1 header")
    return {"genesis": genesis, "epoch": control["epoch"], "slot": control["slot"], "height": height,
            "v2_authored_and_imported": block_hash, "v1_rejected": control["hash"]}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path, help="new directory for node databases, logs and result")
    args = parser.parse_args()
    if not NODE.is_file() or not CONTROL.is_file():
        parser.error("build the local-v2 node and local_v2_babe_control example first")
    args.directory.mkdir(parents=True, exist_ok=False)
    result = json.dumps(exercise(args.directory.resolve()), indent=2)
    (args.directory / "result.json").write_text(result + "\n")
    print(result)
