#!/usr/bin/env python3
"""Assemble, check and publish the runtime Wasm release artefacts of a `v*` tag.

The `release-runtime-wasm` CI job runs, on a release tag:

    release-runtime-wasm.py assemble <tag> <wbuild-dir> <dist-dir>
    release-runtime-wasm.py check    <tag> <dist-dir>
    release-runtime-wasm.py publish  <tag> <dist-dir>

For each runtime, `dist-dir` gets three files:
- `<crate>-<tag>.compact.compressed.wasm`: the blob `on-chain-release-build` produces;
- `<blob>.blake2_256`: `0x` + its BLAKE2b-256, the code hash `authorize_upgrade` takes (the
  hash of the bytes `apply_authorized_upgrade` receives);
- `<blob>.sha256`: its SHA-256.

`SHA256SUMS` lists all six. `check` refuses a missing or empty file, a blob that is not a
compressed runtime, and any hash that does not match its blob. `publish` runs `check` first,
uploads the files to the project's generic package registry (`runtime-wasm/<tag>/`), creates
the GitLab release for the tag when there is none, and adds one asset link per file that is not
linked yet. It never changes an existing release's name or description.

Authentication: `RELEASE_API_TOKEN` (a project access token, `api` scope, Developer role) when
set, otherwise `CI_JOB_TOKEN`. A refused request fails the job and names the permission it
needs; publishing is never skipped.

This attaches the CI image's build. It is not a reproducible-build attestation.
"""

import hashlib
import json
import os
from pathlib import Path
import sys
import urllib.error
import urllib.parse
import urllib.request

# (cargo package, Wasm file stem) for each runtime.
RUNTIMES = (
    ("quip-protocol-runtime", "quip_protocol_runtime"),
    ("quip-testnet-runtime", "quip_testnet_runtime"),
)
# `sp_maybe_compressed_blob::ZSTD_PREFIX`: a compressed runtime starts with these bytes.
ZSTD_PREFIX = bytes([82, 188, 83, 118, 70, 219, 142, 5])
PACKAGE = "runtime-wasm"


class ReleaseError(Exception):
    pass


def blob_name(crate, tag):
    return f"{crate}-{tag}.compact.compressed.wasm"


def expected_files(tag):
    names = []
    for crate, _ in RUNTIMES:
        blob = blob_name(crate, tag)
        names += [blob, f"{blob}.blake2_256", f"{blob}.sha256"]
    return names


def blake2_256(data):
    return "0x" + hashlib.blake2b(data, digest_size=32).hexdigest()


def sha256(data):
    return hashlib.sha256(data).hexdigest()


def check_tag(tag):
    if not tag.startswith("v") or not tag[1:2].isdigit() or "/" in tag:
        raise ReleaseError(f"not a release tag: {tag!r}")


def assemble(tag, wbuild, dist):
    check_tag(tag)
    dist.mkdir(parents=True, exist_ok=True)
    sums = []
    for crate, stem in RUNTIMES:
        source = wbuild / crate / f"{stem}.compact.compressed.wasm"
        try:
            data = source.read_bytes()
        except OSError as error:
            raise ReleaseError(f"{crate}: no built blob at {source}: {error}") from error
        blob = blob_name(crate, tag)
        (dist / blob).write_bytes(data)
        (dist / f"{blob}.blake2_256").write_text(blake2_256(data) + "\n")
        (dist / f"{blob}.sha256").write_text(sha256(data) + "\n")
        sums.append(f"{sha256(data)}  {blob}")
    for name in expected_files(tag):
        if not name.endswith(".wasm"):
            sums.append(f"{sha256((dist / name).read_bytes())}  {name}")
    (dist / "SHA256SUMS").write_text("\n".join(sums) + "\n")
    check(tag, dist)


def check(tag, dist):
    check_tag(tag)
    for name in expected_files(tag) + ["SHA256SUMS"]:
        path = dist / name
        if not path.is_file():
            raise ReleaseError(f"missing artefact: {name}")
        if path.stat().st_size == 0:
            raise ReleaseError(f"empty artefact: {name}")
    for crate, _ in RUNTIMES:
        blob = blob_name(crate, tag)
        data = (dist / blob).read_bytes()
        if not data.startswith(ZSTD_PREFIX):
            raise ReleaseError(f"{blob} is not a compressed runtime (no ZSTD_PREFIX)")
        recorded = (dist / f"{blob}.blake2_256").read_text().strip()
        if recorded != blake2_256(data):
            raise ReleaseError(f"{blob}.blake2_256 does not match the blob")
        recorded = (dist / f"{blob}.sha256").read_text().strip()
        if recorded != sha256(data):
            raise ReleaseError(f"{blob}.sha256 does not match the blob")
    listed = {}
    for line in (dist / "SHA256SUMS").read_text().splitlines():
        digest, _, name = line.partition("  ")
        if name in listed:
            raise ReleaseError(f"SHA256SUMS lists {name} twice")
        listed[name] = digest
    if set(listed) != set(expected_files(tag)):
        raise ReleaseError("SHA256SUMS does not list exactly the six artefacts")
    for name, digest in listed.items():
        if sha256((dist / name).read_bytes()) != digest:
            raise ReleaseError(f"SHA256SUMS does not match {name}")
    print(f"release-runtime-wasm: check PASS ({tag}: {len(listed)} artefacts)")


class _NoRedirect(urllib.request.HTTPRedirectHandler):
    """Refuses every redirect: an authenticated call that is redirected fails on its 3xx, and the
    token is never sent to another URL."""

    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None


_OPENER = urllib.request.build_opener(_NoRedirect)


class Api:
    """The few GitLab API calls `publish` makes."""

    def __init__(self, base, project, token_header, token):
        self.base = base.rstrip("/")
        self.project = urllib.parse.quote(str(project), safe="")
        self.token_header = token_header
        self.token = token

    @classmethod
    def from_env(cls):
        base = os.environ.get("CI_API_V4_URL")
        project = os.environ.get("CI_PROJECT_ID")
        if not base or not project:
            raise ReleaseError("CI_API_V4_URL and CI_PROJECT_ID must be set")
        if os.environ.get("RELEASE_API_TOKEN"):
            return cls(base, project, "PRIVATE-TOKEN", os.environ["RELEASE_API_TOKEN"])
        if os.environ.get("CI_JOB_TOKEN"):
            return cls(base, project, "JOB-TOKEN", os.environ["CI_JOB_TOKEN"])
        raise ReleaseError("no token: set RELEASE_API_TOKEN, or run in CI (CI_JOB_TOKEN)")

    def url(self, path):
        return f"{self.base}/projects/{self.project}/{path}"

    def get_all(self, path, what, max_pages=100):
        """Every item of a paginated GET list: pages 1, 2, … until an empty page, whatever page
        size the server caps at. More than `max_pages` pages fails rather than compare against a
        truncated list."""
        items = []
        separator = "&" if "?" in path else "?"
        for page in range(1, max_pages + 1):
            _, batch = self.call("GET", f"{path}{separator}per_page=100&page={page}", what)
            if not batch:
                return items
            items.extend(batch)
        raise ReleaseError(f"{what}: more than {max_pages} pages; refusing a truncated list")

    def call(self, method, path, what, body=None, data=None, allow_404=False):
        """Returns (status, parsed JSON or None). A 404 is returned only when `allow_404`; any
        other status but 200/201 raises, naming what was being done and the permission it
        needs."""
        headers = {self.token_header: self.token}
        if body is not None:
            data = json.dumps(body).encode()
            headers["Content-Type"] = "application/json"
        request = urllib.request.Request(self.url(path), data=data, method=method, headers=headers)
        try:
            with _OPENER.open(request, timeout=120) as response:
                status, body_bytes = response.status, response.read()
        except urllib.error.HTTPError as error:
            status, body_bytes = error.code, error.read()
        except urllib.error.URLError as error:
            raise ReleaseError(f"{what}: {error.reason}") from error
        if status in (200, 201):
            return status, (json.loads(body_bytes) if body_bytes else None)
        if status == 404 and allow_404:
            return status, None
        hint = ""
        if status in (401, 403):
            who = "RELEASE_API_TOKEN" if self.token_header == "PRIVATE-TOKEN" else "CI_JOB_TOKEN"
            hint = (
                f"; {who} was refused. {what} needs a token with the `api` scope and at least the "
                "Developer role on this project: set RELEASE_API_TOKEN (masked, protected) to a "
                "project access token with both"
            )
        raise ReleaseError(f"{what}: HTTP {status}{hint}")


def published_sha256(api, tag):
    """{file name: set of SHA-256s} of the files already in this tag's generic package, from the
    packages API. Several entries for one name (a registry that allows duplicates) all count."""
    query = urllib.parse.urlencode(
        {"package_type": "generic", "package_name": PACKAGE, "package_version": tag}
    )
    # Both lists are read to the end: the name filter is fuzzy, and an exact match or a conflicting
    # duplicate can sit on any page.
    packages = api.get_all(f"packages?{query}", "listing the published package")
    digests = {}
    for package in packages:
        if package.get("name") != PACKAGE or package.get("version") != tag:
            continue
        files = api.get_all(
            f"packages/{package['id']}/package_files", "listing the published package's files"
        )
        for entry in files:
            digests.setdefault(entry.get("file_name"), set()).add(entry.get("file_sha256"))
    return digests


def publish(tag, dist, api):
    check(tag, dist)
    names = expected_files(tag) + ["SHA256SUMS"]
    tag_path = urllib.parse.quote(tag, safe="")
    package = f"packages/generic/{PACKAGE}/{tag_path}"
    # A file already published for this tag is never replaced: a re-run (a retried job, or a tag
    # pushed again) rebuilds, and the build is not reproducible, so a new upload could change the
    # blob and code hash behind links someone has already used. Published files are compared by
    # the SHA-256 the packages API reports, with no download (gitlab.com answers a package
    # download with a redirect, which `call` refuses). Identical files are skipped, which makes a
    # retry after a half-finished publish safe; a different one fails the job.
    # Every published file is compared before anything is uploaded, so a conflict on the last
    # file leaves the registry as it was.
    published = published_sha256(api, tag)
    for name in names:
        if name in published and published[name] != {sha256((dist / name).read_bytes())}:
            raise ReleaseError(
                f"{name} is already published for {tag} with different bytes; refusing to "
                "replace it (a rebuild is not reproducible, and its hash may be in use)"
            )
    for name in names:
        data = (dist / name).read_bytes()
        if name in published:
            print(f"release-runtime-wasm: {name} already published, identical; skipped")
            continue
        api.call(
            "PUT",
            f"{package}/{urllib.parse.quote(name, safe='')}",
            f"uploading {name} to the generic package registry",
            data=data,
        )
    status, _ = api.call("GET", f"releases/{tag_path}", "reading the release", allow_404=True)
    if status == 404:
        api.call(
            "POST",
            "releases",
            "creating the release",
            body={
                "tag_name": tag,
                "name": tag,
                "description": (
                    f"Runtime Wasm for {tag}: both runtimes' `on-chain-release-build` blobs, "
                    "with their BLAKE2b-256 code hashes (for `authorize_upgrade`) and SHA-256. "
                    "Built in CI on the pinned toolchain image; not a reproducible-build "
                    "attestation."
                ),
            },
        )
        print(f"release-runtime-wasm: created release {tag}")
    links = api.get_all(f"releases/{tag_path}/assets/links", "reading release links")
    linked = {}
    url_owners = {}
    for link in links:
        linked.setdefault(link.get("name"), set()).add(link.get("url"))
        url_owners.setdefault(link.get("url"), set()).add(link.get("name"))
    urls = {name: api.url(f"{package}/{urllib.parse.quote(name, safe='')}") for name in names}
    # Every existing link is checked before any is added. A link of one of these names that points
    # anywhere else is a conflict, never left to stand in for the file, and never edited.
    # GitLab requires link names and URLs to be unique, so a URL already owned by a link of another
    # name is a conflict too.
    for name in names:
        if name in linked and linked[name] != {urls[name]}:
            raise ReleaseError(
                f"the release already links {name} to another URL; refusing to treat it as "
                "this file's link (existing links and notes are left as they are)"
            )
        others = url_owners.get(urls[name], set()) - {name}
        if others:
            raise ReleaseError(
                f"the release already links {name}'s URL under another name "
                f"({', '.join(sorted(map(str, others)))}); existing links and notes are left as "
                "they are"
            )
    for name in names:
        url = urls[name]
        if name in linked:
            continue
        api.call(
            "POST",
            f"releases/{tag_path}/assets/links",
            f"linking {name} to the release",
            body={"name": name, "url": url, "link_type": "package"},
        )
    print(f"release-runtime-wasm: published {len(names)} files for {tag}")


def main(argv):
    try:
        if len(argv) == 5 and argv[1] == "assemble":
            assemble(argv[2], Path(argv[3]), Path(argv[4]))
        elif len(argv) == 4 and argv[1] == "check":
            check(argv[2], Path(argv[3]))
        elif len(argv) == 4 and argv[1] == "publish":
            publish(argv[2], Path(argv[3]), Api.from_env())
        else:
            sys.exit(__doc__)
    except ReleaseError as error:
        sys.exit(f"release-runtime-wasm: FAIL: {error}")


if __name__ == "__main__":
    main(sys.argv)
