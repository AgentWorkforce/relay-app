#!/usr/bin/env python3
"""Offline, scripted direct release protocol. No network or real credentials."""
from copy import deepcopy
from hashlib import sha256
import os
from pathlib import Path
import tempfile
import unittest
from contextlib import redirect_stdout
from io import StringIO
from unittest.mock import patch

import publish_github as publish


def digest(data):
    return "sha256:" + sha256(data).hexdigest()


class Fake:
    def __init__(self):
        self.trace = []
        self.existing = []
        self.refs = []
        self.draft = None
        self.assets = []
        self.writes = []
        self.deny = None

    def authorize(self):
        self.trace.append("policy")
        if len(self.writes) == self.deny:
            raise ValueError("excluded")

    def __call__(self, method, path, *, data=None, stream=None, size=None):
        if method != "GET":
            assert self.trace[-1] == "policy"
            if path != "/releases":
                assert self.trace[-2] == "GET /releases/987"
            self.writes.append((method, path, data))
        self.trace.append(method + " " + path)
        if method == "GET":
            if path.startswith("/git/matching-refs/tags/"):
                return self.refs
            if path.startswith("/releases?"):
                start = (int(path.split("=")[-1]) - 1) * 100
                return (self.existing + ([self.draft] if self.draft else []))[start:start+100]
            if path == "/releases/987/assets?per_page=100":
                return deepcopy(self.assets)
            assert path == "/releases/987"
            return dict(self.draft)
        if path == "/releases":
            assert method == "POST" and data["draft"] is True and self.draft is None
            self.draft = dict(data, id=987)
            return dict(self.draft)
        if method == "POST":
            assert path.startswith("/releases/987/assets?name=")
            content = stream.read()
            assert len(content) == size
            uploaded = dict(id=len(self.assets)+100, state="uploaded", name=path.split("=")[1],
                            size=size, digest=digest(content))
            self.assets.append(uploaded)
            return dict(uploaded)
        assert method == "PATCH" and path == "/releases/987"
        self.draft.update(data)
        return dict(self.draft)


class Direct(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.api = Fake()
        self.files = {}
        for name in ("one", "two"):
            data = name.encode()
            (self.root / name).write_bytes(data)
            self.files[name] = (len(data), digest(data))

    def release(self, *, beta=False, api=None):
        return publish.publish(api or self.api, self.api.authorize, self.root, self.files,
                               "v1", "title", "notes", beta)

    def test_new_draft_each_upload_and_release_are_authorized(self):
        for beta in (True, False):
            self.api = Fake()
            self.assertEqual(self.release(beta=beta), 987)
            self.assertEqual(self.api.trace.count("policy"), 4)
            self.assertEqual(self.api.writes[0][2], dict(tag_name="v1", target_commitish="main", name="title",
                             body="notes", draft=True, prerelease=beta, generate_release_notes=False))
            self.assertEqual(self.api.writes[-1][2],
                             dict(draft=False, prerelease=beta, make_latest="false" if beta else "true"))

    def test_pagination_and_existing_draft_public_release_or_tag(self):
        for draft in (True, False):
            self.api = Fake()
            self.api.existing = [dict(id=i+1, tag_name=f"other{i}") for i in range(100)]
            self.api.existing.append(dict(id=111, tag_name="v1", draft=draft))
            with self.assertRaises(ValueError):
                self.release()
            self.assertFalse(self.api.writes)
        self.api = Fake()
        self.api.refs.append({"ref": "refs/tags/v1"})
        with self.assertRaises(ValueError):
            self.release()
        self.assertFalse(self.api.writes)

    def test_blocking_before_any_mutation_never_retries_or_deletes(self):
        for index in range(4):
            self.api = Fake()
            self.api.deny = index
            with self.assertRaisesRegex(ValueError, "excluded"):
                self.release()
            self.assertEqual(len(self.api.writes), index)
            self.assertEqual(self.api.trace.count("policy"), index+1)
            if index:
                self.assertTrue(self.api.draft["draft"])

    def test_lost_reply_does_not_retry(self):
        for index in range(4):
            self.api = Fake()

            def lose(*args, **kwargs):
                value = self.api(*args, **kwargs)
                if len(self.api.writes) == index + 1:
                    raise TimeoutError()
                return value
            with self.assertRaises(TimeoutError):
                self.release(api=lose)
            self.assertEqual(len(self.api.writes), index+1)

    def test_unexpected_draft_id_state_or_tag_blocks_each_subsequent_write(self):
        for after in (1, 2, 3):
            for patch_row in (dict(id=432), dict(draft=False), dict(tag_name="other"), dict(prerelease=True)):
                self.api = Fake()

                def drift(*args, **kwargs):
                    response = self.api(*args, **kwargs)
                    if len(self.api.writes) == after:
                        self.api.draft.update(patch_row)
                    return response
                with self.assertRaises(ValueError):
                    self.release(api=drift)
                self.assertEqual(len(self.api.writes), after)

    def test_stale_extra_missing_replaced_or_malformed_draft_assets(self):
        for drift in ("extra", "missing", "duplicate", "id", "state", "name", "size", "digest"):
            self.api = Fake()

            def change(method, path, **kwargs):
                result = self.api(method, path, **kwargs)
                if method == "GET" and "/assets?" in path and len(result) == 2:
                    if drift == "extra":
                        result.append(dict(result[0]))
                    elif drift == "missing":
                        result.pop()
                    elif drift == "duplicate":
                        result[1] = dict(result[0])
                    else:
                        result[0][drift] = {"id": 123, "size": 44}.get(drift, "wrong")
                return result
            with self.assertRaises(ValueError):
                self.release(api=change)
            self.assertTrue(self.api.draft["draft"])

    def test_untrusted_upload_receipt_and_local_byte_change(self):
        def wrong(method, path, **kwargs):
            result = self.api(method, path, **kwargs)
            if method == "POST" and "/assets?" in path:
                result["digest"] = digest(b"other")
            return result
        with self.assertRaises(ValueError):
            self.release(api=wrong)
        self.assertEqual(len(self.api.writes), 2)
        self.api = Fake()
        (self.root / "one").write_bytes(b"bad")
        with self.assertRaises(ValueError):
            self.release()
        self.assertEqual(len(self.api.writes), 1)

    def test_transport_does_not_follow_redirect_or_accept_reused_id(self):
        client = publish.GitHub("example/test", "fake")
        with patch.object(publish.http.client, "HTTPSConnection") as connect:
            conn = connect.return_value
            conn.getresponse.return_value.status = 302
            with self.assertRaises(ValueError):
                client("POST", "/releases", data={})
            self.assertEqual(conn.request.call_count, 1)
            conn.close.assert_called_once()
        self.api.existing = [dict(id=987, tag_name="earlier")]
        with self.assertRaises(ValueError):
            self.release()
        self.assertEqual(len(self.api.writes), 1)

    def test_workflow_uses_current_producer_and_isolates_policy_reader(self):
        version = "2026.11.4-beta.3"
        assets = self.root / "release-assets"
        assets.mkdir()
        for name in publish.names(version, "", 15):
            if not name.endswith(".sha256"):
                (assets / name).write_bytes(b"fixture")
                (assets / (name + ".sha256")).write_text(f"{sha256(b'fixture').hexdigest()}  {name}\n")
        (self.root / "release-notes.md").write_text("Reviewed notes")
        (self.root / "macos").mkdir()
        (self.root / "macos/Package.swift").write_text('platforms: [.macOS("15.0")]')
        env = dict(RELEASES_REPOSITORY="example/distribution", GH_TOKEN="fixture-publisher",
                   GITHUB_REPOSITORY="example/source", GITHUB_RUN_ID="123", SOURCE_SHA="a"*40,
                   CHANNEL="beta", TAG="v" + version, VERSION=version, PROFILE="", ASSET_PREFIX="AgentRelay",
                   TITLE="Beta v" + version, POLICY_TOKEN="fixture-reader")

        def check(args):
            self.assertEqual(vars(args), dict(repository="example/source", source_sha="a"*40,
                                              run_id="123", channel="beta"))
            self.assertEqual(os.environ["POLICY_TOKEN"], "fixture-reader")
            self.assertNotIn("GH_TOKEN", os.environ)
            self.api.authorize()

        self.addCleanup(os.chdir, os.getcwd())
        os.chdir(self.root)
        with patch.dict(os.environ, env, clear=True), patch.object(publish, "GitHub", return_value=self.api) as api, \
                patch.object(publish.policy, "authorize", side_effect=check), redirect_stdout(StringIO()):
            publish.main()
        api.assert_called_once_with("example/distribution", "fixture-publisher")
        self.assertEqual(len(self.api.assets), 74)
        self.assertEqual(self.api.trace.count("policy"), 76)
        self.assertEqual(self.api.writes[-1][0], "PATCH")

    def test_exact_inventory_including_bridge_and_checksum_files(self):
        for profile in ("", "site-1"):
            root = self.root / ("release-" + profile)
            root.mkdir()
            version = "2026.11.4"
            expected = publish.names(version, profile, 15)
            self.assertEqual(len(expected), 74)
            for name in expected:
                if name.endswith(".sha256"):
                    continue
                data = b"bridge" if name.startswith("AgentRelay-2026.11.4-macOS-") and name.endswith(".dmg") else b"x"
                (root / name).write_bytes(data)
                (root / (name + ".sha256")).write_text(f"{sha256(data).hexdigest()}  {name}\n")
            self.assertEqual(set(publish.inventory(root, version, profile, 15)), expected)
            stale = root / "stale"
            stale.write_bytes(b"old")
            with self.assertRaises(ValueError):
                publish.inventory(root, version, profile, 15)
            stale.unlink()
            (root / "install.sh").write_bytes(b"changed")
            with self.assertRaises(ValueError):
                publish.inventory(root, version, profile, 15)
            (root / "install.sh").unlink()
            with self.assertRaises(ValueError):
                publish.inventory(root, version, profile, 15)


if __name__ == "__main__":
    unittest.main()
