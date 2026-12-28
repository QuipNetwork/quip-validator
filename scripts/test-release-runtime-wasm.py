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

import hashlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import importlib.util
import json
from pathlib import Path
import shutil
import sys
import tempfile
import threading
import urllib.parse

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

    def __init__(self, release_exists=False, refuse=None, links=(), redirect=None):
        self.release = {"description": "hand-written notes"} if release_exists else None
        self.refuse = refuse  # (method, path fragment) answered with 403
        self.redirect = redirect  # (method, path fragment) answered with 302 to /elsewhere
        self.links = list(links)  # [{"name", "url"}]
        self.other_packages = 0  # fuzzy name matches listed before ours
        self.extra_files = []  # package file entries listed after the uploaded ones
        self.page_cap = 100  # the server's largest page, whatever per_page asks
        self.not_found = None  # (method, path fragment) answered with 404
        self.fuzzy_same_version = False  # a fuzzy match of our version with a same-named file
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
                if "/projects/" not in self.path:
                    stub.calls.append((method, self.path, self.headers.get("JOB-TOKEN")))
                    return self.reply(200, {})
                path = self.path.split("/projects/", 1)[1].split("/", 1)[1]
                stub.calls.append((method, path, self.headers.get("JOB-TOKEN")))
                base, _, raw_query = path.partition("?")
                query = dict(p.split("=", 1) for p in raw_query.split("&") if p)

                def paged(items):
                    size = min(int(query.get("per_page", 20)), stub.page_cap)
                    page = int(query.get("page", 1))
                    return self.reply(200, items[(page - 1) * size : page * size])

                if stub.redirect and method == stub.redirect[0] and stub.redirect[1] in path:
                    self.send_response(302)
                    self.send_header("Location", "/elsewhere")
                    self.send_header("Content-Length", "0")
                    self.end_headers()
                    return None
                if stub.not_found and method == stub.not_found[0] and stub.not_found[1] in path:
                    return self.reply(404, {"message": "404 Not Found"})
                if stub.refuse and method == stub.refuse[0] and stub.refuse[1] in path:
                    return self.reply(403, {"message": "403 Forbidden"})
                if method == "GET" and path.startswith("packages/generic/"):
                    # As on gitlab.com: a package download redirects to object storage.
                    self.send_response(302)
                    self.send_header("Location", "/elsewhere")
                    self.send_header("Content-Length", "0")
                    self.end_headers()
                    return None
                if method == "GET" and base == "packages":
                    version = urllib.parse.unquote(query.get("package_version", ""))
                    others = [
                        {"id": 1000 + i, "name": f"runtime-wasm-{i}", "version": version}
                        for i in range(stub.other_packages)
                    ]
                    ours = [{"id": 7, "name": "runtime-wasm", "version": version}]
                    fuzzy = [{"id": 1999, "name": "runtime-wasm-x", "version": version}]
                    return paged(
                        others
                        + (fuzzy if stub.fuzzy_same_version else [])
                        + (ours if stub.uploads else [])
                    )
                if method == "GET" and base.startswith("packages/1") and base.endswith("/package_files"):
                    return paged([{"file_name": "SHA256SUMS", "file_sha256": "0" * 64}])
                if method == "GET" and base == "packages/7/package_files":
                    return paged([
                        {"file_name": n, "file_sha256": hashlib.sha256(d).hexdigest()}
                        for n, d in stub.uploads.items()
                    ] + stub.extra_files)
                if method == "PUT" and path.startswith("packages/generic/"):
                    stub.uploads[path.rsplit("/", 1)[1]] = data
                    return self.reply(201, {"message": "201 Created"})
                if base.endswith("/assets/links"):
                    if stub.release is None:
                        return self.reply(404)
                    if method == "GET":
                        return paged(stub.links)
                    link = json.loads(data)
                    stub.links.append({"name": link["name"], "url": link["url"]})
                    return self.reply(201, {})
                if method == "GET" and base.startswith("releases/"):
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
        expect("publish links every file once, to its package URL", sorted(l["name"] for l in stub.links) == sorted(names) and all(l["url"].endswith(l["name"]) for l in stub.links))
        expect("publish authenticates with the job token", all(c[2] == "job-token" for c in stub.calls))
        stub.close()

        def link(api, name):
            return {"name": name, "url": api.url(f"packages/generic/runtime-wasm/{TAG}/{name}")}

        stub = StubGitLab(release_exists=True)
        stub.links = [link(stub.api(), n) for n in names[:2]]
        release.publish(TAG, dist, stub.api())
        expect("an existing release keeps its description", stub.release == {"description": "hand-written notes"})
        expect("only the missing links are added", sorted(l["name"] for l in stub.links) == sorted(names) and len(stub.links) == len(names))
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
        expect("and links each file once", sorted(l["name"] for l in stub.links) == sorted(names))
        stub.uploads[names[3]] = b"another build"
        published = dict(stub.uploads)
        fails("a re-run with different bytes", lambda: release.publish(TAG, dist, stub.api()), "refusing to replace")
        expect("nothing published was replaced", stub.uploads == published)
        expect("no package file was downloaded", not any(c[0] == "GET" and c[1].startswith("packages/generic/") for c in stub.calls))
        stub.close()
        stub = StubGitLab()
        stub.uploads[names[0]] = (dist / names[0]).read_bytes()
        release.publish(TAG, dist, stub.api())
        expect("a half-finished publish completes", stub.uploads == {n: (dist / n).read_bytes() for n in names})
        expect("without re-uploading the published file", sum(1 for c in stub.calls if c[0] == "PUT") == len(names) - 1)
        stub.close()

        # A link of the same name pointing elsewhere is a conflict: fail, add nothing, edit nothing.
        stub = StubGitLab(release_exists=True)
        stub.links = [{"name": n, "url": "https://example.invalid/other"} for n in names]
        before_links = list(stub.links)
        fails("existing links to other URLs", lambda: release.publish(TAG, dist, stub.api()), "another URL")
        expect("no link was added or changed", stub.links == before_links)
        expect("the release notes are untouched", stub.release == {"description": "hand-written notes"})
        stub.close()

        # A lone conflict on the last name: nothing is linked or uploaded first.
        stub = StubGitLab(release_exists=True)
        stub.links = [{"name": names[-1], "url": "https://example.invalid/other"}]
        before_links = list(stub.links)
        fails("a conflict on the last link only", lambda: release.publish(TAG, dist, stub.api()), "another URL")
        expect("no link was posted before it", stub.links == before_links and not any(c[0] == "POST" and c[1].endswith("assets/links") for c in stub.calls))
        expect("and the notes are untouched", stub.release == {"description": "hand-written notes"})
        stub.close()
        stub = StubGitLab()
        stub.uploads[names[-1]] = b"another build"
        fails("a published-file conflict on the last name", lambda: release.publish(TAG, dist, stub.api()), "refusing to replace")
        expect("nothing was uploaded before it", not any(c[0] == "PUT" for c in stub.calls))
        stub.close()

        # The registry lists are read to the end. Our package behind 100 fuzzy name matches on a
        # 20-item page server, with a conflicting SHA256SUMS: zero uploads.
        stub = StubGitLab()
        stub.page_cap = 20
        stub.other_packages = 100
        stub.uploads["SHA256SUMS"] = b"another build"
        fails("a conflict behind other packages' pages", lambda: release.publish(TAG, dist, stub.api()), "refusing to replace")
        expect("nothing was uploaded past the first page", not any(c[0] == "PUT" for c in stub.calls))
        stub.close()
        # A conflicting duplicate as file 101, after 100 matching entries: zero uploads, no links.
        stub = StubGitLab()
        for n in names:
            stub.uploads[n] = (dist / n).read_bytes()
        good = {"file_name": names[0], "file_sha256": hashlib.sha256((dist / names[0]).read_bytes()).hexdigest()}
        stub.extra_files = [good] * (100 - len(names)) + [{"file_name": names[0], "file_sha256": "f" * 64}]
        fails("a conflicting duplicate as file 101", lambda: release.publish(TAG, dist, stub.api()), "refusing to replace")
        expect("no link was added", stub.links == [])
        stub.close()
        # A link of another name that already owns one of our URLs: zero link POSTs.
        stub = StubGitLab(release_exists=True)
        stub.links = [{"name": "Checksums", "url": link(stub.api(), "SHA256SUMS")["url"]}]
        before_links = list(stub.links)
        fails("our URL linked under another name", lambda: release.publish(TAG, dist, stub.api()), "under another name")
        expect("no link was posted", stub.links == before_links and not any(c[0] == "POST" and "assets/links" in c[1] for c in stub.calls))
        expect("the notes are left alone", stub.release == {"description": "hand-written notes"})
        stub.close()
        # A server that never returns an empty page: refused, not compared against a truncated list.
        class Endless(release.Api):
            def call(self, method, path, what, **kwargs):
                if method == "GET" and "page=" in path:
                    return 200, [{"name": "x", "version": "y"}]
                return super().call(method, path, what, **kwargs)
        stub = StubGitLab()
        endless = Endless(stub.api().base, 42, "JOB-TOKEN", "job-token")
        fails("an endless list", lambda: release.publish(TAG, dist, endless), "refusing a truncated list")
        expect("nothing was uploaded", not any(c[0] == "PUT" for c in stub.calls))
        stub.close()

        # Fail-closed paths: a 404 anywhere but the release lookup fails, and nothing is skipped.
        for not_found, needle in [
            (("GET", "packages?"), "listing the published package: HTTP 404"),
            (("PUT", "packages/generic"), "uploading"),
            (("GET", "assets/links"), "reading release links: HTTP 404"),
            (("POST", "assets/links"), "linking"),
        ]:
            stub = StubGitLab()
            stub.not_found = not_found
            fails(f"a 404 on {not_found[0]} {not_found[1]}", lambda s=stub: release.publish(TAG, dist, s.api()), needle)
            stub.close()
        # An unreachable API fails with a ReleaseError, not as "nothing there".
        closed = StubGitLab()
        port = closed.server.server_address[1]
        closed.close()
        closed.server.server_close()
        unreachable = release.Api(f"http://127.0.0.1:{port}/api/v4", 42, "JOB-TOKEN", "job-token")
        fails("an unreachable API", lambda: release.publish(TAG, dist, unreachable), "listing the published package")
        # A fuzzy match of our version with a same-named, different file is ignored.
        stub = StubGitLab()
        stub.fuzzy_same_version = True
        stub.extra_files = []
        try:
            release.publish(TAG, dist, stub.api())
            refused = None
        except release.ReleaseError as error:
            refused = error
        expect(f"a fuzzy-matched package's files are ignored ({refused})", refused is None and sorted(stub.uploads) == sorted(names))
        expect("its file list is never read", not any("packages/1999" in c[1] for c in stub.calls))
        stub.close()
        # Header selection: RELEASE_API_TOKEN wins, else CI_JOB_TOKEN, else an error.
        import os
        saved = {k: os.environ.get(k) for k in ("CI_API_V4_URL", "CI_PROJECT_ID", "RELEASE_API_TOKEN", "CI_JOB_TOKEN")}
        try:
            os.environ.update({"CI_API_V4_URL": "http://127.0.0.1:1/api/v4", "CI_PROJECT_ID": "42"})
            os.environ.update({"RELEASE_API_TOKEN": "project", "CI_JOB_TOKEN": "job"})
            api = release.Api.from_env()
            expect("RELEASE_API_TOKEN goes as PRIVATE-TOKEN", (api.token_header, api.token) == ("PRIVATE-TOKEN", "project"))
            del os.environ["RELEASE_API_TOKEN"]
            api = release.Api.from_env()
            expect("else CI_JOB_TOKEN goes as JOB-TOKEN", (api.token_header, api.token) == ("JOB-TOKEN", "job"))
            del os.environ["CI_JOB_TOKEN"]
            fails("no token", release.Api.from_env, "no token")
        finally:
            for k, v in saved.items():
                if v is None:
                    os.environ.pop(k, None)
                else:
                    os.environ[k] = v

        # Redirects are refused: the 3xx fails the call and nothing follows it.
        for redirect in [("POST", "releases"), ("GET", "releases/")]:
            stub = StubGitLab(redirect=redirect)
            fails(f"a redirected {redirect[0]} {redirect[1]}", lambda s=stub: release.publish(TAG, dist, s.api()), "HTTP 302")
            expect(f"the redirect of {redirect[0]} {redirect[1]} was not followed", not any(c[1] == "/elsewhere" for c in stub.calls))
            stub.close()

        case = root / "duplicate-sum"
        shutil.copytree(dist, case)
        sums = (case / "SHA256SUMS").read_text()
        (case / "SHA256SUMS").write_text(f"{'0' * 64}  {names[0]}\n" + sums)
        fails("a SHA256SUMS row repeated", lambda: release.check(TAG, case), "twice")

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
