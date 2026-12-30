#!/usr/bin/env python3
"""Direct Desktop Release only. Never resume or replace a GitHub release."""

import http.client
import importlib.util
import json
import os
from pathlib import Path
import re
import sys
from types import SimpleNamespace
from urllib.parse import quote


def sibling(script):
    # The workflow invokes this module with -I from the trusted main checkout.
    spec = importlib.util.spec_from_file_location(script, Path(__file__).resolve().with_name(script))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


candidate = sibling("release-candidate.py")
macos = sibling("macos-release-assets.py")
policy = sibling("release_policy.py")


def require(condition, message):
    if not condition:
        raise ValueError(message)


def names(version, profile, floor):
    require(candidate.VERSIONS["github"].fullmatch(version) and floor >= macos.LEGACY_FLOOR,
            "invalid release version or deployment floor")
    prefix = candidate.asset_prefix(profile)
    required = candidate.required_assets(version, profile) | {"install-macos.sh"}
    for arch in ("arm64", "x64"):
        required.add(f"{prefix}-{version}-macOS{floor}-{arch}.dmg")
    return required | {name + ".sha256" for name in required}


def inventory(directory, version, profile, floor):
    expected = names(version, profile, floor)
    require(directory.is_dir() and not directory.is_symlink() and
            {p.name for p in directory.iterdir()} == expected, "unexpected or missing release asset")
    files = {}
    for name in sorted(expected):
        path = directory / name
        require(not path.is_symlink() and path.is_file() and path.stat().st_size > 0,
                "expected a nonempty regular release asset")
        files[name] = (path.stat().st_size, "sha256:" + candidate.digest(path))
    prefix = candidate.asset_prefix(profile)
    for name, (_, digest) in files.items():
        if name.endswith(".sha256"):
            continue
        require((directory / (name + ".sha256")).read_bytes() == f"{digest[7:]}  {name}\n".encode(),
                "invalid release checksum")
        pinned = f"{prefix}-{version}-"
        if name.startswith(pinned):
            suffix = name[len(pinned):]
            # Only the default profile above the legacy floor ships a
            # different bridge image under the unfloored pinned name.
            if suffix.endswith(".dmg") and suffix.startswith("macOS-") and macos.bridges(floor, prefix):
                continue
            alias = prefix + "-" + suffix.replace(f"macOS{floor}-", "macOS-", 1)
            require(files[alias] == files[name], "alias differs from versioned package")
    return files


class GitHub:
    """Fixed hosts, one HTTPS request per call. No redirects or retries."""
    def __init__(self, repository, token):
        require(token and re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9-]*/[A-Za-z0-9_-][A-Za-z0-9_.-]*", repository),
                "invalid distribution repository or credential")
        self.base = "/repos/" + repository
        self.token = token

    def __call__(self, method, path, *, data=None, stream=None, size=None):
        headers = {"Authorization": "Bearer " + self.token, "User-Agent": "Desktop-Release",
                   "Accept": "application/vnd.github+json"}
        body = None
        if data is not None:
            headers["Content-Type"] = "application/json"
            body = json.dumps(data).encode()
        if stream is not None:
            body = stream
            headers.update({"Content-Type": "application/octet-stream", "Content-Length": str(size)})
        host = "uploads.github.com" if stream is not None else "api.github.com"
        conn = http.client.HTTPSConnection(host, timeout=300)
        try:
            conn.request(method, self.base + path, body, headers)
            response = conn.getresponse()
            require(response.status == (201 if method == "POST" else 200),
                    f"unexpected GitHub status {response.status}")
            return json.loads(response.read())
        finally:
            conn.close()


def check_tag(api, tag, owned=None):
    refs = api("GET", "/git/matching-refs/tags/" + tag)
    require(isinstance(refs, list) and all(r["ref"] != "refs/tags/" + tag for r in refs),
            "distribution tag already exists")
    # The tag lookup alone misses drafts. Enumerate authenticated pages.
    seen = set()
    for page in range(1, 1001):
        releases = api("GET", f"/releases?per_page=100&page={page}")
        require(isinstance(releases, list) and len(releases) <= 100, "invalid GitHub release list")
        for row in releases:
            rid = row["id"]
            require(type(rid) is int and rid > 0 and rid not in seen, "invalid or repeated release ID")
            seen.add(rid)
            require(row["tag_name"] != tag or (rid == owned and row["draft"] is True),
                    "conflicting release or draft")
        if len(releases) < 100:
            return seen
    raise ValueError("could not exhaust releases")


def check_release(row, rid, tag, beta, draft):
    require(type(row["id"]) is int and row["id"] == rid and row["draft"] is draft
            and row["tag_name"] == tag and row["prerelease"] is beta, "release identity or state changed")


def check_asset(row, name, expected):
    require(type(row["id"]) is int and row["id"] > 0 and row["state"] == "uploaded"
            and row["name"] == name and type(row["size"]) is int
            and (row["size"], row["digest"]) == expected, "incorrect GitHub asset receipt")
    return row["id"]


def publish(api, authorize, directory, files, tag, title, notes, beta):
    existing = check_tag(api, tag)
    draft = dict(tag_name=tag, target_commitish="main", name=title, body=notes, draft=True,
                 prerelease=beta, generate_release_notes=False)
    authorize()
    created = api("POST", "/releases", data=draft)
    rid = created["id"]
    require(type(rid) is int and rid > 0 and rid not in existing, "expected a new release ID")
    check_release(created, rid, tag, beta, True)
    endpoint = f"/releases/{rid}"
    receipts = {}

    def verify_draft():
        # The complete fixed set fits one page. Reject extra, missing,
        # renamed or replaced assets, including a same-name stale upload.
        assets = api("GET", endpoint + "/assets?per_page=100")
        require(isinstance(assets, list) and len(assets) == len(receipts) < 100, "draft inventory changed")
        remaining = dict(receipts)
        for asset in assets:
            name = asset["name"]
            require(name in remaining and check_asset(asset, name, files[name]) == remaining.pop(name),
                    "draft asset ID changed")
        check_release(api("GET", endpoint), rid, tag, beta, True)

    for name, expected in files.items():
        path = directory / name
        require(not path.is_symlink() and path.is_file() and
                "sha256:" + candidate.digest(path) == expected[1], "local release asset changed")
        with path.open("rb") as stream:
            require(os.fstat(stream.fileno()).st_size == expected[0], "local release asset changed")
            verify_draft()
            upload = endpoint + "/assets?name=" + quote(name, safe="")
            authorize()
            result = api("POST", upload, stream=stream, size=expected[0])
        asset_id = check_asset(result, name, expected)
        require(asset_id not in receipts.values(), "duplicate upload ID")
        receipts[name] = asset_id
    require(rid in check_tag(api, tag, rid), "draft disappeared from release list")
    verify_draft()
    patch = {"draft": False, "prerelease": beta, "make_latest": "false" if beta else "true"}
    authorize()
    check_release(api("PATCH", endpoint, data=patch), rid, tag, beta, False)
    return rid


def main():
    env = os.environ
    # Do not pass the upload credential into git, bash or the policy reader.
    api = GitHub(env["RELEASES_REPOSITORY"], env.pop("GH_TOKEN"))
    args = SimpleNamespace(repository=env["GITHUB_REPOSITORY"], run_id=env["GITHUB_RUN_ID"],
                           source_sha=env["SOURCE_SHA"], channel=env["CHANNEL"])
    version, profile = env["VERSION"], env["PROFILE"]
    beta = args.channel == "beta"
    require(env["POLICY_TOKEN"] and env["TAG"] == "v" + version and beta == ("-beta." in version)
            and candidate.asset_prefix(profile) == env["ASSET_PREFIX"], "invalid direct release inputs")
    directory = Path("release-assets")
    floor = macos.deployment_floor(Path("macos/Package.swift"))
    files = inventory(directory, version, profile, floor)
    notes = Path("release-notes.md")
    require(notes.is_file() and not notes.is_symlink(), "invalid release notes")
    rid = publish(api, lambda: policy.authorize(args), directory, files, env["TAG"], env["TITLE"],
                  notes.read_text(encoding="utf-8"), beta)
    print(f"Published {env['TAG']} with release ID {rid} and {len(files)} assets.")


if __name__ == "__main__":
    try:
        main()
    except Exception:
        sys.exit("Direct publication refused or outcome unknown. Reconcile by version before taking any action.")
