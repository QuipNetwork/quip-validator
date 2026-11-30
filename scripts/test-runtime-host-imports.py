#!/usr/bin/env python3
"""Negative fixtures for check-runtime-host-imports.py (Hacken WP2 F-2026-20586).

A gate nobody has watched fail is not a gate: each fixture is a minimal Wasm
binary built here, and the checker must accept or refuse it as stated.
"""

from __future__ import annotations

import importlib.util
import subprocess
import sys
import tempfile
from pathlib import Path

SCRIPTS = Path(__file__).resolve().parent
CHECKER = SCRIPTS / "check-runtime-host-imports.py"

spec = importlib.util.spec_from_file_location("checker", CHECKER)
checker = importlib.util.module_from_spec(spec)
spec.loader.exec_module(checker)


def leb(n: int) -> bytes:
    out = bytearray()
    while True:
        b = n & 0x7F
        n >>= 7
        out.append(b | (0x80 if n else 0))
        if not n:
            return bytes(out)


def name(s: str) -> bytes:
    raw = s.encode()
    return leb(len(raw)) + raw


def section(section_id: int, body: bytes) -> bytes:
    return bytes([section_id]) + leb(len(body)) + body


def wasm(functions: list[str], extra: list[bytes] = ()) -> bytes:
    """A module with one `() -> ()` type, `env.memory` and the given function imports."""
    types = section(1, leb(1) + b"\x60\x00\x00")
    entries = [name("env") + name("memory") + b"\x02\x00\x01"]
    entries += [name("env") + name(f) + b"\x00" + leb(0) for f in functions]
    entries += list(extra)
    imports = section(2, leb(len(entries)) + b"".join(entries))
    return b"\0asm\x01\x00\x00\x00" + types + imports


def run(binary: bytes) -> subprocess.CompletedProcess:
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp) / "runtime.compact.wasm"
        path.write_bytes(binary)
        return subprocess.run(
            [sys.executable, str(CHECKER), str(path)], capture_output=True, text=True
        )


def expect(label: str, binary: bytes, ok: bool, needle: str = "") -> None:
    result = run(binary)
    passed = result.returncode == 0
    assert passed == ok, f"{label}: exit {result.returncode}\n{result.stdout}{result.stderr}"
    assert needle in result.stdout + result.stderr, f"{label}: missing {needle!r}"
    print(f"ok - {label}")


upstream = checker.read_list(checker.UPSTREAM)
quip = checker.read_list(checker.QUIP)

# The committed lists are the generated ones: 110 upstream names, 3 Quip names, disjoint.
assert len(upstream) == 110, len(upstream)
assert quip == {
    "ext_crypto_crypto_generate_version_1",
    "ext_crypto_crypto_public_keys_version_1",
    "ext_crypto_crypto_sign_with_version_1",
}, quip
assert not upstream & quip
print("ok - committed lists")

expect(
    "upstream and Quip imports pass",
    wasm(["ext_storage_get_version_1", "ext_crypto_crypto_sign_with_version_1"]),
    True,
    "2 host-function imports, all declared",
)
expect(
    "an undeclared host function fails",
    wasm(["ext_storage_get_version_1", "ext_quip_new_thing_version_1"]),
    False,
    "undeclared host function ext_quip_new_thing_version_1",
)
expect(
    "a newer version of an upstream function fails",
    wasm(["ext_storage_get_version_9"]),
    False,
    "undeclared host function ext_storage_get_version_9",
)
expect(
    "an import from another module fails",
    wasm([], [name("other") + name("ext_storage_get_version_1") + b"\x00" + leb(0)]),
    False,
    "unexpected import other.ext_storage_get_version_1",
)
expect(
    "a compressed or non-Wasm file fails",
    b"\x52\xbc\x53\x76\x46\xdb\x8e\x05" + b"\x00" * 16,
    False,
    "not a Wasm binary",
)
print("runtime host-import gate fixtures passed")
