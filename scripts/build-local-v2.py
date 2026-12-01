#!/usr/bin/env python3
"""Build the genesis-only v2 devnet using the validator's pinned dependencies."""

import argparse
import fcntl
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import tomllib


ROOT = Path(__file__).resolve().parents[1]
SDK_URL = "https://gitlab.com/quip.network/polkadot-sdk.git"
LIBRARY_URL = "https://gitlab.com/quip.network/pqhybridsign.git"
FLAG = "--cfg quip_local_v2_genesis"


def use_local_source(directory, url, packages):
    manifest = directory / "Cargo.toml"
    lines = manifest.read_text().splitlines(keepends=True)
    for i, line in enumerate(lines):
        if not line.lstrip().startswith("#") and url in line:
            name = line.split("=", 1)[0].strip()
            path = packages[name]
            lines[i], count = re.subn(
                rf'git = "{re.escape(url)}", rev = "[a-f0-9]+"',
                lambda m: "path = " + json.dumps(str(path)), line
            )
            if count != 1 or not (path / "Cargo.toml").is_file():
                raise ValueError(f"Could not resolve {name} in {manifest} to {path}")
    manifest.write_text("".join(lines))
    lock = directory / "Cargo.lock"
    if lock.exists():
        contents = lock.read_text()
        source = r"git\+" + re.escape(url) + r"\?rev=[a-f0-9]+"
        contents = re.sub(r'^source = "' + source + r'#[a-f0-9]+"\n', "", contents, flags=re.M)
        contents = re.sub(r" \(" + source + r"\)", "", contents)
        lock.write_text(contents)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--sdk", type=Path, help="override the pinned SDK with this checkout")
    parser.add_argument("--library", type=Path, help="override the pinned pqhybridsign with this checkout")
    parser.add_argument("cargo_args", nargs=argparse.REMAINDER, help="optional Cargo command after --")
    args = parser.parse_args()
    overrides = {}
    if args.sdk:
        sdk = args.sdk.resolve()
        deps = tomllib.loads((sdk / "Cargo.toml").read_text())["workspace"]["dependencies"]
        overrides[SDK_URL] = {
            name: sdk / dep["path"]
            for name, dep in deps.items() if isinstance(dep, dict) and "path" in dep
        }
    if args.library:
        overrides[LIBRARY_URL] = {"pqhybridsign": args.library.resolve() / "crates/pqhybridsign"}
    env = os.environ.copy()
    # Match .gitlab/ci-toolchain.Dockerfile for linking Substrate host imports.
    env.setdefault("WASM_BUILD_TOOLCHAIN", "1.95.0")
    target = ROOT / "target/local-v2"
    target.mkdir(parents=True, exist_ok=True)
    env["CARGO_TARGET_DIR"] = str(target)
    env.pop("CARGO_ENCODED_RUSTFLAGS", None)
    for key in ("RUSTFLAGS", "WASM_BUILD_RUSTFLAGS"):
        env[key] = (env.get(key, "") + " " + FLAG).strip()
    cargo_args = args.cargo_args
    if cargo_args[:1] == ["--"]:
        cargo_args = cargo_args[1:]
    install_node = not cargo_args
    cargo_args = cargo_args or ["build", "--locked", "-p", "quip-network-node"]

    # Stage the current working tree, including uncommitted sources. Ordinary
    # builds keep the release pins and lockfile, even if this build is interrupted.
    # The source path can be embedded in the Wasm and hence the genesis hash.
    # Keep it stable across invocations, including when multiple builds queue.
    with (target / "build.lock").open("a") as lockfile, tempfile.TemporaryDirectory(dir=target) as temp:
        fcntl.flock(lockfile, fcntl.LOCK_EX)
        stage = target / "workspace"
        if stage.exists():
            stage.rename(Path(temp) / "previous-workspace")
        stage.mkdir()
        # wasm-builder otherwise finds the ordinary validator lockfile above
        # CARGO_TARGET_DIR when it creates the embedded runtime workspace.
        env["WASM_BUILD_WORKSPACE_HINT"] = str(stage)
        for key in ("SKIP_WASM_BUILD", "SKIP_QUIP_PROTOCOL_RUNTIME_WASM_BUILD"):
            env.pop(key, None)
        files = subprocess.check_output(
            ["git", "ls-files", "--cached", "--others", "--exclude-standard", "-z"], cwd=ROOT
        )
        for entry in filter(None, files.split(b"\0")):
            rel = Path(os.fsdecode(entry))
            src = ROOT / rel
            if src.is_file():
                (stage / rel).parent.mkdir(parents=True, exist_ok=True)
                shutil.copy2(src, stage / rel)
        for url, packages in overrides.items():
            for directory in (stage, stage / "crates/transaction-crypto-py"):
                use_local_source(directory, url, packages)
        subprocess.run(["cargo", *cargo_args], cwd=stage, env=env, check=True)
        if install_node:
            # Tests and custom Cargo invocations also write into debug/.
            # Keep the launch binary paired with its own embedded genesis.
            binary = Path(temp) / "quip-network-node"
            binary.hardlink_to(target / "debug/quip-network-node")
            binary.replace(target / "quip-network-node")


if __name__ == "__main__":
    main()
