#!/usr/bin/env python3
"""Self-test for release-runtime-wasm.py: stub blobs and a stub GitLab API, no build, no network.

- `assemble` then `check` pass on a full set;
- `check` fails when any one of the six artefacts or SHA256SUMS is missing, when one is empty,
  when a blob is tampered with (hash mismatch), when a blob is not a compressed runtime, and for
  a non-release tag;
- `publish` against a local stub API: uploads every file, creates the release when there is
  none, links every file once, leaves an existing release's description alone, adds only the
  missing links, and fails naming the needed permission when the token is refused (403), with a
  missing release refused too (no silent skip).
"""

from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import importlib.util
import json
from pathlib import Path
import shutil
import sys
import tempfile
import threading

HERE = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("release", HERE / "release-runtime-wasm.py")
release = importlib.util.module_from_spec(spec)
spec.loader.exec_module(release)

TAG = "v0.6.0-rc1"
failures = []


def expect(name, condition):
    print(f"{'ok  ' if condition else 'FAIL'} {name}")
    if not condition:
        failures.append(name)


def fails(name, fn, needle):
    try:
        fn()
    except release.ReleaseError as error:
        expect(f"{name}: refused ({error})", needle in str(error))
        return
    expect(f"{name}: refused", False)


def stub_wbuild(root):
    for i, (crate, stem) in enumerate(release.RUNTIMES):
        d = root / crate
        d.mkdir(parents=True)
        (d / f"{stem}.compact.compressed.wasm").write_bytes(release.ZSTD_PREFIX + bytes([i]) * 64)


def assembled(root):
    wbuild, dist = root / "wbuild", root / "dist"
    stub_wbuild(wbuild)
    release.assemble(TAG, wbuild, dist)
    return dist


class StubGitLab:
    """Just enough of the GitLab API: generic package PUT, release GET/POST, links GET/POST."""

    def __init__(self, release_exists=False, refuse=None, links=()):
        self.release = {"description": "hand-written notes"} if release_exists else None
        self.refuse = refuse  # (method, path fragment) answered with 403
        self.links = list(links)
        self.uploads = {}
        self.calls = []
        stub = self

        class Handler(BaseHTTPRequestHandler):
            def log_message(self, *args):
                pass

            def reply(self, status, body=None):
                raw = json.dumps(body).encode() if body is not None else b""
                self.send_response(status)
                self.send_header("Content-Length", str(len(raw)))
                self.end_headers()
                self.wfile.write(raw)

            def handle_any(self, method):
                length = int(self.headers.get("Content-Length") or 0)
                data = self.rfile.read(length) if length else b""
                path = self.path.split("/projects/", 1)[1].split("/", 1)[1]
                stub.calls.append((method, path, self.headers.get("JOB-TOKEN")))
                if stub.refuse and method == stub.refuse[0] and stub.refuse[1] in path:
                    return self.reply(403, {"message": "403 Forbidden"})
                if method == "GET" and path.startswith("packages/generic/"):
                    name = path.rsplit("/", 1)[1]
                    if name not in stub.uploads:
                        return self.reply(404)
                    self.send_response(200)
                    self.send_header("Content-Length", str(len(stub.uploads[name])))
                    self.end_headers()
                    return self.wfile.write(stub.uploads[name])
                if method == "PUT" and path.startswith("packages/generic/"):
                    stub.uploads[path.rsplit("/", 1)[1]] = data
                    return self.reply(201, {"message": "201 Created"})
                if path.endswith("/assets/links"):
                    if stub.release is None:
                        return self.reply(404)
                    if method == "GET":
                        return self.reply(200, [{"name": n} for n in stub.links])
                    stub.links.append(json.loads(data)["name"])
                    return self.reply(201, {})
                if method == "GET" and path.startswith("releases/"):
                    return self.reply(200, stub.release) if stub.release else self.reply(404)
                if method == "POST" and path == "releases":
                    stub.release = json.loads(data)
                    return self.reply(201, stub.release)
                return self.reply(400)

            def do_GET(self):
                self.handle_any("GET")

            def do_POST(self):
                self.handle_any("POST")

            def do_PUT(self):
                self.handle_any("PUT")

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

    def api(self):
        port = self.server.server_address[1]
        return release.Api(f"http://127.0.0.1:{port}/api/v4", 42, "JOB-TOKEN", "job-token")

    def close(self):
        self.server.shutdown()


def main():
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        dist = assembled(root / "ok")
        release.check(TAG, dist)
        expect("a full set passes check", True)
        hashes = {n: (dist / n).read_text().strip() for n in release.expected_files(TAG) if n.endswith(".blake2_256")}
        expect("the code hash is 0x + 64 hex", all(h.startswith("0x") and len(h) == 66 for h in hashes.values()))

        for name in release.expected_files(TAG) + ["SHA256SUMS"]:
            case = root / f"missing-{name}"
            shutil.copytree(dist, case)
            (case / name).unlink()
            fails(f"missing {name}", lambda c=case: release.check(TAG, c), "missing artefact")
        case = root / "empty"
        shutil.copytree(dist, case)
        blob = release.blob_name(release.RUNTIMES[1][0], TAG)
        (case / f"{blob}.sha256").write_text("")
        fails("an empty hash file", lambda: release.check(TAG, case), "empty artefact")
        case = root / "tampered"
        shutil.copytree(dist, case)
        (case / blob).write_bytes((case / blob).read_bytes() + b"\0")
        fails("a tampered blob", lambda: release.check(TAG, case), "does not match")
        case = root / "uncompressed"
        shutil.copytree(dist, case)
        raw = b"\0asm" + bytes(60)
        (case / blob).write_bytes(raw)
        (case / f"{blob}.blake2_256").write_text(release.blake2_256(raw) + "\n")
        (case / f"{blob}.sha256").write_text(release.sha256(raw) + "\n")
        fails("an uncompressed blob", lambda: release.check(TAG, case), "not a compressed runtime")
        fails("a branch name as tag", lambda: release.check("main", dist), "not a release tag")
        fails("assemble without a build", lambda: release.assemble(TAG, root / "none", root / "d2"), "no built blob")

        names = release.expected_files(TAG) + ["SHA256SUMS"]
        stub = StubGitLab()
        release.publish(TAG, dist, stub.api())
        expect("publish uploads every file byte for byte", stub.uploads == {n: (dist / n).read_bytes() for n in names})
        expect("publish creates the missing release", stub.release and stub.release.get("tag_name") == TAG)
        expect("publish links every file once", sorted(stub.links) == sorted(names))
        expect("publish authenticates with the job token", all(c[2] == "job-token" for c in stub.calls))
        stub.close()

        stub = StubGitLab(release_exists=True, links=names[:2])
        release.publish(TAG, dist, stub.api())
        expect("an existing release keeps its description", stub.release == {"description": "hand-written notes"})
        expect("only the missing links are added", sorted(stub.links) == sorted(names))
        expect("no release is created when one exists", not any(c[:2] == ("POST", "releases") for c in stub.calls))
        stub.close()

        for refuse, needle in [
            (("POST", "releases"), "creating the release: HTTP 403"),
            (("PUT", "packages/generic"), "uploading"),
            (("POST", "assets/links"), "linking"),
        ]:
            stub = StubGitLab(refuse=refuse)
            fails(f"a refused {refuse[0]} {refuse[1]}", lambda s=stub: release.publish(TAG, dist, s.api()), needle)
            stub.close()
        stub = StubGitLab(refuse=("POST", "releases"))
        try:
            release.publish(TAG, dist, stub.api())
        except release.ReleaseError as error:
            expect("the refusal names the scope and role", "`api` scope" in str(error) and "Developer" in str(error))
        stub.close()

        # A re-run: identical files are skipped (no PUT), a file published with other bytes fails
        # the job before anything is replaced.
        stub = StubGitLab()
        release.publish(TAG, dist, stub.api())
        before = len([c for c in stub.calls if c[0] == "PUT"])
        release.publish(TAG, dist, stub.api())
        puts = len([c for c in stub.calls if c[0] == "PUT"])
        expect("a re-run with identical files uploads nothing", puts == before == len(names))
        expect("and links each file once", sorted(stub.links) == sorted(names))
        stub.uploads[names[3]] = b"another build"
        published = dict(stub.uploads)
        fails("a re-run with different bytes", lambda: release.publish(TAG, dist, stub.api()), "refusing to replace")
        expect("nothing published was replaced", stub.uploads == published)
        stub.close()
        stub = StubGitLab()
        stub.uploads[names[0]] = (dist / names[0]).read_bytes()
        release.publish(TAG, dist, stub.api())
        expect("a half-finished publish completes", stub.uploads == {n: (dist / n).read_bytes() for n in names})
        stub.close()

        case = root / "missing-for-publish"
        shutil.copytree(dist, case)
        (case / blob).unlink()
        stub = StubGitLab()
        fails("publish with an artefact missing", lambda: release.publish(TAG, case, stub.api()), "missing artefact")
        expect("nothing was uploaded", stub.uploads == {})
        stub.close()

    if failures:
        sys.exit(f"release-runtime-wasm self-test: {len(failures)} FAILED")
    print("release-runtime-wasm self-test: PASS")


if __name__ == "__main__":
    main()
