"""Use disposable local Git remotes. Never contact GitHub or the review host."""
from contextlib import redirect_stdout
import importlib.util
import io
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

spec = importlib.util.spec_from_file_location("landing", Path(__file__).with_name("landing-queue.py"))
q = importlib.util.module_from_spec(spec)
spec.loader.exec_module(q)
LOG = "## Unreleased\n\n- old\n\n## v1\n\n- released\n"


class Queue(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.addCleanup(os.chdir, os.getcwd())
        os.chdir(temp.name)
        root = Path.cwd()
        for change in (patch.object(q, "STATE", root / "state"),
                       patch.object(q, "REVIEW", str(root / "review.sh")),
                       patch.object(q, "validate_origin"),
                       patch.dict(os.environ, {"GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1"})):
            change.start()
            self.addCleanup(change.stop)
        q.git("init", "-q", "--bare", "remote.git")
        q.git("init", "-q", "-b", "main", "repo")
        os.chdir("repo")
        q.git("config", "user.name", "Test")
        q.git("config", "user.email", "test@example.org")
        q.git("remote", "add", "origin", str(root / "remote.git"))
        self.base = self.commit("main", "CHANGELOG.md", LOG)
        self.head = self.commit("review/demo", "file", "feature", "Feature\n\nStable: yes")
        Path("message").write_text("Feature\n\nStable: yes\n")
        self.driver()

    def driver(self, body=""):
        p = Path(q.REVIEW)
        p.write_text("""#!/bin/sh
set -eu
test "$2" = --ci-only && test "$3" = --final
echo "$1" >> ../runs
""" + body + """
echo '# CI: green'
echo '- PASS github: Actions'
echo "head: $1  clone: temp"
""")
        p.chmod(0o700)

    def commit(self, branch, file, content, message="update"):
        q.git("checkout", "-q", "-B", branch)
        Path(file).write_text(content)
        q.git("add", file)
        q.git("commit", "-qm", message)
        q.git("push", "-q", "origin", branch)
        return q.git("rev-parse", "HEAD")

    def call(self, *args):
        with patch.object(sys, "argv", ["queue", *args]), redirect_stdout(io.StringIO()) as out:
            q.main()
            return json.loads(out.getvalue())

    def add(self, head=None, branch="review/demo"):
        self.call("enqueue", "--branch", branch, "--head", head or self.head,
                  "--base", self.base, "--review", "round-1", "--message", "message")

    def advance(self, file="other", content="later"):
        q.git("checkout", "-q", "main")
        return self.commit("main", file, content)

    def test_squash_then_reuse_then_recheck(self):
        self.add()
        with self.assertRaisesRegex(ValueError, "duplicate"):
            self.add()
        one = self.call("run")
        self.assertEqual(one["state"], "checked")
        self.assertEqual(one, self.call("run"))
        self.assertEqual(one, self.call("verify", one["candidate"]))
        with self.assertRaisesRegex(ValueError, "candidate changed"):
            self.call("verify", self.base)
        self.assertEqual(Path("../runs").read_text().splitlines(), [one["candidate"]])
        self.assertEqual(q.fetch("main"), self.base)
        main = self.advance()
        with self.assertRaisesRegex(ValueError, "main advanced"):
            self.call("verify", one["candidate"])
        two = self.call("run")
        self.assertNotEqual(one["candidate"], two["candidate"])
        self.assertEqual(q.git("show", "-s", "--format=%P", two["candidate"]), main)
        self.assertEqual(q.git("show", two["candidate"] + ":other"), "later")
        self.assertEqual(q.git("show", two["candidate"] + ":file"), "feature")
        self.assertIn("Stable: yes", q.git("show", "-s", "--format=%B", two["candidate"]))
        self.assertEqual(q.fetch("review/demo"), self.head)

    def test_fifo_advances_only_after_exact_landing(self):
        self.add()
        q.git("checkout", "-q", "main")
        self.add(self.commit("review/b", "second", "b"), "review/b")
        first = self.call("run")
        self.assertEqual(self.call("run"), first)
        q.git("push", "-q", "origin", first["candidate"] + ":refs/heads/main")
        second = self.call("run")
        self.assertEqual(second["main"], first["candidate"])
        self.assertEqual(second["branch"], "review/b")

    def test_conflict(self):
        self.add()
        self.advance("file", "collision")
        with self.assertRaisesRegex(ValueError, "conflict"):
            self.call("run")
        self.assertFalse(Path("../runs").exists())

    def test_promoted_changelog_proposal_is_held(self):
        head = self.commit("review/demo", "CHANGELOG.md", LOG.replace("- old", "- new\n- old"))
        self.add(head)
        main = self.advance("CHANGELOG.md", LOG.replace("- old", "## v2\n\n- old"))
        item = self.call("run")
        self.assertEqual(item["state"], "resolution")
        self.assertEqual(q.git("show", item["candidate"] + ":CHANGELOG.md"),
                         "## Unreleased\n\n- new\n\n## v2\n\n- old\n\n## v1\n\n- released")
        with self.assertRaisesRegex(ValueError, "held"):
            self.call("run")
        self.assertEqual(q.fetch("main"), main)
        self.assertFalse(Path("../runs").exists())

    def test_changed_author_head(self):
        self.add()
        self.commit("review/demo", "file", "later")
        with self.assertRaisesRegex(ValueError, "branch changed"):
            self.call("run")

    def test_no_declaration_loss(self):
        Path("message").write_text("Missing trailer")
        self.add()
        with self.assertRaisesRegex(ValueError, "drop a release"):
            self.call("run")

    def test_deferred_is_not_a_pass(self):
        self.add()
        self.driver("exit 4")
        first = self.call("run")
        self.assertEqual(first["state"], "deferred")
        self.driver()
        self.assertEqual(self.call("run")["candidate"], first["candidate"])

    def test_wrong_head_and_failure_require_reconciliation(self):
        self.add()
        self.driver("set -- wrong")
        with self.assertRaisesRegex(ValueError, "wrong CI head"):
            self.call("run")
        with self.assertRaisesRegex(ValueError, "held"):
            self.call("run")
        self.call("retry", self.head)
        self.driver("exit 1")
        with self.assertRaisesRegex(ValueError, "CI failed"):
            self.call("run")
        self.call("withdraw", self.head)
        self.assertEqual(self.call("run")["state"], "empty")

    def test_main_moves_during_gate(self):
        self.add()
        with patch.object(q, "gate", side_effect=lambda _: self.advance() and "checked"):
            self.assertEqual(self.call("run")["state"], "stale")
        self.assertEqual(self.call("run")["state"], "checked")

    def test_withdraw_while_running(self):
        self.add()

        def withdraw(_):
            with self.assertRaises(BlockingIOError):
                self.call("run")
            self.call("withdraw", self.head)
            return "checked"

        with patch.object(q, "gate", side_effect=withdraw):
            with self.assertRaisesRegex(ValueError, "withdrawn"):
                self.call("run")
        self.assertEqual(self.call("status"), [])

    def test_interruption_does_not_replay(self):
        self.add()
        with patch.object(q, "gate", side_effect=KeyboardInterrupt):
            with self.assertRaises(KeyboardInterrupt):
                self.call("run")
        with self.assertRaisesRegex(ValueError, "held"):
            self.call("run")

    def test_legacy_deferred_and_missing_evidence(self):
        self.add()
        self.driver("exit 75")
        self.assertEqual(self.call("run")["state"], "deferred")
        self.driver('echo "# CI: green"; echo "head: $1  clone: temp"; exit 0')
        with self.assertRaisesRegex(ValueError, "missing GitHub gate"):
            self.call("run")

    def test_follow_stops_after_landing(self):
        self.add()

        def land(_):
            candidate = q.load()[0]["candidate"]
            q.git("push", "-q", "origin", candidate + ":refs/heads/main")

        with patch.object(q.time, "sleep", side_effect=land), redirect_stdout(io.StringIO()), \
                patch.object(sys, "argv", ["queue", "run", "--follow"]):
            q.main()
        self.assertEqual(self.call("status"), [])

    def test_no_automatic_resolution_of_edits(self):
        for change in ("- updated", "- old\n- new\n  continuation", "- old\n- released"):
            with self.assertRaises(ValueError):
                q.compose_notes(LOG, LOG.replace("- old", change), LOG)

    def test_missing_report(self):
        self.add()
        self.driver('echo "# CI: 1 red"')
        with self.assertRaisesRegex(ValueError, "missing green report"):
            self.call("run")

    def test_deleted_candidate_cannot_verify(self):
        self.add()
        item = self.call("run")
        q.git("push", "-q", "origin", ":refs/heads/review/queue-" + item["candidate"] + "-rebased")
        with self.assertRaises(subprocess.CalledProcessError):
            self.call("verify", item["candidate"])

    def test_no_implicit_flow_admission(self):
        self.head = self.commit("review/demo", "flows", "changed")
        with self.assertRaisesRegex(ValueError, "admission"):
            self.add()


if __name__ == "__main__":
    unittest.main()
