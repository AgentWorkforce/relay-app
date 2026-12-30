import os
from pathlib import Path
import subprocess
import tempfile
import unittest
from argparse import Namespace
from unittest.mock import patch

import release_policy as policy


class ReleasePolicyTests(unittest.TestCase):
    def test_strict_policy(self):
        policy.check_exclusions('["91"]', "9")
        for raw in ['["9"]', '["91","91"]', '[] []', '[9]', '["01"]',
                    '["9007199254740992"]', '["9\\n"]', '\u00a0[]', 'null', '']:
            with self.subTest(raw=raw), self.assertRaises(ValueError):
                policy.check_exclusions(raw, "9")

    @patch.dict(os.environ, GITHUB_REPOSITORY="example/app", POLICY_TOKEN="fixture")
    def test_current_policy_after_source_guard(self):
        args = Namespace(repository="example/app", source_sha="a" * 40, channel="stable", run_id="9")
        with patch.object(policy, "stable_guard") as guard, patch.object(
                subprocess, "check_output", side_effect=[b"[]", b'["9"]', OSError()]) as api:
            policy.authorize(args)
            guard.assert_called_once_with(policy.ROOT, args.source_sha)
            self.assertIn("refs/heads/main", api.call_args.args[0][-1])
            with self.assertRaises(ValueError):
                policy.authorize(args)
            with self.assertRaises(OSError):
                policy.authorize(args)

    def test_stable_checks_source_instead_of_checkout(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "agent").mkdir()
            (root / "agent/release.sh").write_bytes((policy.ROOT / "agent/release.sh").read_bytes())

            def git(*args):
                return subprocess.check_output(["git", *args], cwd=root, text=True).strip()

            git("init", "-q")
            git("config", "user.email", "test@example.invalid")
            git("config", "user.name", "Test")
            git("commit", "--allow-empty", "-qm", "base")
            git("tag", "released-v2026.1.1")
            (root / "CHANGELOG.md").write_text("- new note\n")
            git("add", "CHANGELOG.md")
            with patch.dict(os.environ, GIT_COMMITTER_DATE="2030-01-01T00:00:00Z"):
                git("commit", "-qm", "undeclared")
            blocked = git("rev-parse", "HEAD")
            git("commit", "--allow-empty", "-qm", "declare\n\nStable: " + blocked)
            policy.stable_guard(root, git("rev-parse", "HEAD"))
            with self.assertRaises(subprocess.CalledProcessError):
                policy.stable_guard(root, blocked)

    def test_feed_rechecks_before_rate_limit_retry(self):
        import desktop_feed as feed
        from unittest.mock import MagicMock
        transport = MagicMock()
        response = transport.return_value.__enter__.return_value
        response.status, response.read.return_value = 429, b""
        client = feed.Client("https://feed.invalid", "fixture", "fake", open_url=transport,
                             sleep=lambda _: None, out=lambda _: None)
        with patch.dict(os.environ, POLICY_TOKEN="fixture", GITHUB_REPOSITORY="example/app",
                        CANDIDATE_RUN_ID="1", SOURCE_SHA="a"*40, CHANNEL="beta",
                        GH_TOKEN="publisher", DESKTOP_FEED_PUBLISHER_TOKEN="publisher"), patch.object(
                            subprocess, "run", side_effect=[None, OSError()]) as verifier:
            with self.assertRaises(feed.FeedError):
                client.call("POST", "/test", body={})
            self.assertEqual(transport.call_count, 1)
            self.assertEqual(verifier.call_count, 2)
            self.assertNotIn("publisher", verifier.call_args.kwargs["env"].values())

    def test_refusal_after_draft_stops_all_promote_destinations(self):
        import yaml
        workflow = yaml.safe_load((policy.ROOT / ".github/workflows/desktop-promote.yml").read_text())
        tested = 0
        for job in workflow["jobs"].values():
            steps = job["steps"]
            for i, step in enumerate(steps):
                if step.get("name") not in ("Publish prepared assets", "Publish the pull bundle"):
                    continue
                tested += 1
                self.assertIn("Reject excluded candidate runs", [s.get("name") for s in steps[:i]])
                self.assertTrue(any("release-candidate.py verify" in s.get("run", "") for s in steps[:i]))
                self.assertNotIn("continue-on-error", step)
                with tempfile.TemporaryDirectory() as directory:
                    root = Path(directory)
                    (root / "pull").mkdir()
                    (root / "proof").touch()
                    for tool, body in {
                        "python3": 'test ! -e draft || exit 41',
                        "gh": 'echo "$*" >> calls; case "$1 $2" in "release create") touch draft;; api*) echo "[]";; esac',
                    }.items():
                        (root / tool).write_text("#!/bin/sh\n" + body + "\n")
                        (root / tool).chmod(0o755)
                    env = dict(PATH=directory + ":" + os.environ["PATH"], GH_TOKEN="fake", POLICY_TOKEN="fake",
                               CHANNEL="stable", VERSION="1", SOURCE_SHA="a"*40, CANDIDATE_RUN_ID="1",
                               TITLE="fixture", BUNDLE_PATH="proof", RELEASES_REPOSITORY="example/releases",
                               PULL_RELEASES_REPOSITORY="example/pull", GITHUB_REPOSITORY="example/app")
                    result = subprocess.run(["bash", "-c", step["run"]], cwd=root, env=env)
                    self.assertEqual(result.returncode, 41)
                    self.assertNotIn("release edit", (root / "calls").read_text())
        self.assertEqual(tested, 3)


if __name__ == "__main__":
    unittest.main()
