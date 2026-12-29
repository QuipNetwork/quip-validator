#!/usr/bin/env python3
"""Check the pallet_session benchmark inventory and generated weight signatures.

Hacken WP2 F-2026-20514: the runtime benchmarks `set_keys` and `purge_keys` itself
(`runtime/src/session_benchmarking.rs`, precomputed hybrid keys), and the generated
runtime-style table must implement exactly the two `pallet_session::WeightInfo` methods.
"""
import re
import sys
from pathlib import Path

NAMES = {"set_keys", "purge_keys"}


def validate_inventory(text):
    names = []
    lines = text.split("\n")
    if lines[-1] == "":
        lines.pop()
    for number, line in enumerate(lines, 1):
        row = re.fullmatch(r"([a-z0-9_]+(?:::[a-z0-9_]+)*), ([^\s,\"']+)", line)
        if row is None:
            raise ValueError(f"malformed benchmark inventory row {number}: expected 'pallet, benchmark'")
        pallet, benchmark = row.groups()
        if pallet == "pallet":
            if number != 1 or benchmark not in ("extrinsic", "benchmark"):
                raise ValueError(f"malformed benchmark inventory header at row {number}")
        elif pallet == "pallet_session":
            names.append(benchmark)
    if len(names) != len(NAMES) or set(names) != NAMES:
        raise ValueError(
            "expected exactly the two pallet_session benchmarks; "
            f"missing={sorted(NAMES - set(names))}, "
            f"unexpected={sorted(set(names) - NAMES)}, rows={len(names)}"
        )


def validate(text):
    if not re.search(r"impl\s*<[^>]+>\s+pallet_session::WeightInfo\s+for\s+WeightInfo<T>", text):
        raise ValueError("expected runtime-style pallet_session::WeightInfo implementation")
    methods = re.findall(r"\bfn\s+(\w+)\s*\(([^)]*)\)\s*->\s*Weight\s*\{", text)
    if len(methods) != len(NAMES) or {name for name, _ in methods} != NAMES:
        raise ValueError("expected exactly the set_keys and purge_keys weight functions")
    for name, parameters in methods:
        if parameters.strip():
            raise ValueError(f"{name}: expected no parameters")


def self_test():
    inventory = "pallet, benchmark\nframe_system, remark\n" + "".join(
        f"pallet_session, {name}\n" for name in sorted(NAMES)
    )
    validate_inventory(inventory)
    invalid_inventories = ["frame_system, remark\n"]
    invalid_inventories += [inventory.replace(f"pallet_session, {name}\n", "") for name in sorted(NAMES)]
    invalid_inventories += [inventory + "pallet_session, unexpected\n", inventory + "pallet_session, set_keys\n"]
    invalid_inventories += [inventory.replace("pallet_session, ", " pallet_session, ", 1)]
    invalid_inventories += [inventory + suffix for suffix in (
        'frame_system, "remark\npallet_session, unexpected\n"\n',
        '"pallet_session, unexpected\n',
        "frame_system, remark, extra\n",
        "\n",
    )]
    for invalid in invalid_inventories:
        try:
            validate_inventory(invalid)
        except ValueError:
            continue
        raise AssertionError("invalid session benchmark inventory was accepted")
    print("Session inventory gate: exact inventory passes; absent/missing/extra/duplicate paths fail")
    valid = "impl<T: frame_system::Config> pallet_session::WeightInfo for WeightInfo<T> {\n"
    valid += "\n".join(f"fn {name}() -> Weight {{ Weight::zero() }}" for name in sorted(NAMES)) + "\n}"
    validate(valid)
    mutations = [valid.replace(name, "missing_" + name) for name in sorted(NAMES)]
    mutations += [valid.replace("fn set_keys()", "fn set_keys(n: u32, )"),
                  valid.replace("pallet_session::WeightInfo", "WeightInfo"),
                  "pub type WeightInfo<T> = pallet_session::weights::SubstrateWeight<T>;\n"]
    for invalid in mutations:
        try:
            validate(invalid)
        except ValueError:
            continue
        raise AssertionError("invalid generated session weight fixture was accepted")
    print("Session generated-weight gate: valid output passes; missing paths, parameters, template, alias fail")


if __name__ == "__main__":
    try:
        if len(sys.argv) == 3 and sys.argv[1] == "--inventory":
            with Path(sys.argv[2]).open(newline="") as inventory:
                validate_inventory(inventory.read())
            print("Session inventory gate: PASS (exactly set_keys and purge_keys)")
        elif sys.argv[1:] == ["--self-test"]:
            self_test()
        elif len(sys.argv) == 2:
            validate(Path(sys.argv[1]).read_text())
            print("Session generated-weight gate: PASS (two runtime-style functions)")
        else:
            sys.exit("Usage: check-session-weights.py <generated-file>|--self-test|--inventory <csv-file>")
    except (OSError, ValueError) as error:
        sys.exit(f"Session generated-weight gate: {error}")
