#!/usr/bin/env python3
"""Fail if a runtime Wasm imports a host function nobody declared (Hacken WP2 F-2026-20586).

Every function the runtime imports must be either a host function that a stock
polkadot-sdk `polkadot-stable2609-1` executor registers
(scripts/host-functions/upstream-polkadot-stable2609-1.txt) or a documented Quip
host function (scripts/host-functions/quip-allowlist.txt). The check is a subset
test, not equality: a runtime imports only the host functions it uses.

Usage: check-runtime-host-imports.py RUNTIME.wasm [RUNTIME.wasm ...]
Pass the uncompressed `*.compact.wasm` produced by the release runtime build.
"""

from __future__ import annotations

import sys
from pathlib import Path

LISTS = Path(__file__).resolve().parent / "host-functions"
UPSTREAM = LISTS / "upstream-polkadot-stable2609-1.txt"
QUIP = LISTS / "quip-allowlist.txt"

KIND_FUNCTION, KIND_TABLE, KIND_MEMORY, KIND_GLOBAL = 0, 1, 2, 3


def read_list(path: Path) -> set[str]:
    names = set()
    for line in path.read_text().splitlines():
        line = line.strip()
        if line and not line.startswith("#"):
            names.add(line)
    return names


class Reader:
    def __init__(self, data: bytes, pos: int = 0) -> None:
        self.data = data
        self.pos = pos

    def byte(self) -> int:
        if self.pos >= len(self.data):
            raise ValueError("truncated Wasm")
        value = self.data[self.pos]
        self.pos += 1
        return value

    def leb(self) -> int:
        result = shift = 0
        while True:
            b = self.byte()
            result |= (b & 0x7F) << shift
            if not b & 0x80:
                return result
            shift += 7

    def name(self) -> str:
        length = self.leb()
        raw = self.data[self.pos : self.pos + length]
        if len(raw) != length:
            raise ValueError("truncated Wasm name")
        self.pos += length
        return raw.decode("utf-8")

    def limits(self) -> None:
        flags = self.byte()
        self.leb()
        if flags & 0x01:
            self.leb()


def imports(data: bytes) -> list[tuple[str, str, int]]:
    """(module, name, kind) for every import in a Wasm binary."""
    if data[:4] != b"\0asm":
        raise ValueError("not a Wasm binary (compressed? pass the *.compact.wasm)")
    r = Reader(data, 8)
    found = []
    while r.pos < len(data):
        section, size = r.byte(), r.leb()
        end = r.pos + size
        if section == 2:
            for _ in range(r.leb()):
                module, name, kind = r.name(), r.name(), r.byte()
                if kind == KIND_FUNCTION:
                    r.leb()
                elif kind == KIND_TABLE:
                    r.byte()
                    r.limits()
                elif kind == KIND_MEMORY:
                    r.limits()
                elif kind == KIND_GLOBAL:
                    r.byte()
                    r.byte()
                else:
                    raise ValueError(f"unknown import kind {kind}")
                found.append((module, name, kind))
        r.pos = end
    return found


def check(path: Path, allowed: set[str]) -> list[str]:
    errors = []
    functions = 0
    for module, name, kind in imports(path.read_bytes()):
        if kind == KIND_MEMORY and (module, name) == ("env", "memory"):
            continue
        if kind != KIND_FUNCTION or module != "env":
            errors.append(f"{path}: unexpected import {module}.{name} (kind {kind})")
            continue
        functions += 1
        if name not in allowed:
            errors.append(
                f"{path}: undeclared host function {name}: add it to "
                "scripts/host-functions/quip-allowlist.txt with a reason, or remove the import"
            )
    if not errors:
        print(f"{path}: {functions} host-function imports, all declared")
    return errors


def main(argv: list[str]) -> int:
    if len(argv) < 2:
        print(__doc__, file=sys.stderr)
        return 2
    upstream, quip = read_list(UPSTREAM), read_list(QUIP)
    overlap = upstream & quip
    if overlap:
        print(f"quip-allowlist.txt repeats upstream names: {sorted(overlap)}", file=sys.stderr)
        return 1
    errors = []
    for arg in argv[1:]:
        try:
            errors += check(Path(arg), upstream | quip)
        except (OSError, ValueError, UnicodeDecodeError) as error:
            errors.append(f"{arg}: {error}")
    for error in errors:
        print(error, file=sys.stderr)
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
