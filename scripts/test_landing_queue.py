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
validate_origin = q.validate_origin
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

    def cloud(self, **changes):
        # Simulate the installed driver, including the on-disk Flow receipt chain.
        tree = q.git("rev-parse", self.head + "^{tree}")
        names = ["adversarial-review", "context-review"]
        reports = {
            "plan/plan.json": dict(depth="standard", flows=names, change=dict(mergeBase=self.base)),
            "cloud/input/meta.json": dict(head=self.head, ref=self.head, mergeBase=self.base, depth="standard"),
            "cloud/run.json": dict(ok=True, runId="run-1"),
            "cloud/status.json": dict(ok=True, run=dict(run_id="run-1", status="completed", completion_reason="success")),
            "cloud/summary.json": dict(depth="standard", lead="claude", lensesUnavailable=[], grokAbsent=False,
                                       reviewers={"correctness": "claude", "security": "codex", "failure-modes": "grok"},
                                       flows={n: dict(blocking=0, total=0) for n in names}),
            "cloud/release-readiness.json": dict(sourceTree=tree, reviewRunId="run-1", reviewReported=True,
                                                  openBlockers=0, blockerFixesReviewed=True, localCiPassed=True),
        }
        for name in names:
            reports[name + "/report.json"] = dict(findings=[])
        self.reports = reports
        self.state = q.STATE.parent / "reviews" / self.head / ".relayflow"
        self.cloud_calls = []

        def driver(argv, **kwargs):
            self.cloud_calls.append(argv)
            for key, data in reports.items():
                out = self.state / key
                out.parent.mkdir(parents=True, exist_ok=True)
                out.write_text(json.dumps(data))
            for name in names:
                (self.state / name / "report.md").write_text("verified")
            return subprocess.CompletedProcess(argv, changes.get("code", 0))

        return driver

    def submit(self, driver):
        original = subprocess.run

        def invoke(argv, **kwargs):
            if argv[0] == q.REVIEW and "--intent" in argv:
                return driver(argv, **kwargs)
            return original(argv, **kwargs)

        with patch.object(Path, "home", return_value=q.STATE.parent), patch.object(subprocess, "run", invoke):
            return self.call("submit", "--branch", "review/demo", "--head", self.head,
                             "--base", self.base, "--intent", "review me", "--message", "message")

    def test_cloud_to_exact_squash_once(self):
        driver = self.cloud()
        entry = self.submit(driver)
        self.assertEqual(entry["state"], "checked")
        self.assertEqual(entry["review"], "run-1")
        self.assertEqual(self.cloud_calls, [[q.REVIEW, self.head, "--intent", "review me", "--lead", "claude"]])
        self.assertEqual(Path("../runs").read_text().splitlines(), [entry["candidate"]])
        self.assertEqual(q.fetch("main"), self.base)
        self.call("withdraw", self.head)
        with self.assertRaisesRegex(ValueError, "prior attempt"):
            self.submit(driver)
        self.assertEqual(len(self.cloud_calls), 1)

    def test_cloud_ambiguous_submission_cannot_retry(self):
        driver = self.cloud(code=3)
        with self.assertRaisesRegex(ValueError, "held"):
            self.submit(driver)
        with self.assertRaisesRegex(ValueError, "prior attempt"):
            self.submit(driver)
        self.assertEqual(len(self.cloud_calls), 1)
        self.assertEqual(self.call("status"), [])

    def test_attempt_survives_cleanup_after_ambiguous_submission(self):
        driver = self.cloud(code=3)
        with self.assertRaisesRegex(ValueError, "held"):
            self.submit(driver)
        # Simulate hourly cleanup removing the entire disposable review clone.
        self.state.parent.rename(self.state.parent.with_name("retired-clone"))
        self.assertFalse(self.state.exists())
        self.assertTrue((q.STATE / "cloud-attempts" / self.head / "request.json").is_file())
        with self.assertRaisesRegex(ValueError, "prior attempt"):
            self.submit(driver)
        self.assertEqual(len(self.cloud_calls), 1)
        self.assertEqual(self.call("status"), [])

    def test_cloud_grok_absent(self):
        driver = self.cloud()
        summary = self.reports["cloud/summary.json"]
        summary["grokAbsent"] = True
        summary["reviewers"]["failure-modes"] = "claude"
        self.submit(driver)
        self.assertEqual(len(self.cloud_calls), 1)

    def test_cloud_red_or_mismatched_evidence(self):
        driver = self.cloud()
        driver([])
        item = dict(head=self.head, base=self.base)
        for key, delta in [
            ("cloud/run.json", dict(runId="other")),
            ("cloud/status.json", dict(ok=False)),
            ("cloud/status.json", dict(run=dict(run_id="run-1", status="completed", completion_reason="timeout"))),
            ("cloud/summary.json", dict(lead="codex")),
            ("cloud/summary.json", dict(reviewers=None)),
            ("cloud/summary.json", dict(grokAbsent=True)),
            ("cloud/summary.json", dict(reviewers={"correctness": "claude", "security": "claude", "failure-modes": "grok"})),
            ("cloud/summary.json", dict(flows={**self.reports["cloud/summary.json"]["flows"],
                "context-review": dict(blocking=0, total=0, failed="verifier refused")})),
            ("cloud/release-readiness.json", dict(reviewReported=False)),
            ("cloud/release-readiness.json", dict(blockerFixesReviewed=False)),
            ("cloud/release-readiness.json", dict(reviewRunId="other")),
            ("cloud/status.json", dict(run=dict(run_id="run-1", status="failed", completion_reason="timeout"))),
            ("cloud/input/meta.json", dict(head=self.base)),
            ("cloud/input/meta.json", dict(mergeBase=self.head)),
            ("cloud/summary.json", dict(flows={})),
            ("cloud/summary.json", dict(lensesUnavailable=["missing"])),
            ("cloud/release-readiness.json", dict(sourceTree=self.head)),
            ("cloud/release-readiness.json", dict(localCiPassed=False)),
            ("cloud/release-readiness.json", dict(openBlockers=1)),
            ("context-review/report.json", dict(findings=[dict(severity="major")])),
        ]:
            with self.subTest(key=key, delta=delta):
                path = self.state / key
                path.write_text(json.dumps({**self.reports[key], **delta}))
                with self.assertRaises(ValueError):
                    q.cloud_receipt(self.state, item)
                path.write_text(json.dumps(self.reports[key]))

        (self.state / "context-review/report.md").write_text("")
        with self.assertRaises(ValueError):
            q.cloud_receipt(self.state, item)

    def test_cloud_branch_moved_while_reviewing(self):
        driver = self.cloud()

        def moved(*args, **kwargs):
            self.commit("review/demo", "file", "new head")
            return driver(*args, **kwargs)

        with self.assertRaisesRegex(ValueError, "branch changed"):
            self.submit(moved)
        self.assertEqual(self.call("status"), [])

    def test_hold_while_cloud_review_is_running(self):
        driver = self.cloud()

        def hold(*args, **kwargs):
            self.assertEqual(self.call("withdraw", self.head)["state"], "held")
            return driver(*args, **kwargs)

        with self.assertRaisesRegex(ValueError, "held during submission"):
            self.submit(hold)
        self.assertEqual(self.call("status"), [])
        self.assertTrue((q.STATE / "cloud-attempts" / self.head / "verified.json").exists())

    def test_cloud_completed_with_blocker(self):
        driver = self.cloud()
        self.reports["cloud/summary.json"]["flows"]["context-review"].update(total=1, blocking=1)
        self.reports["context-review/report.json"]["findings"].append(dict(severity="blocker"))
        with self.assertRaisesRegex(ValueError, "unreconciled"):
            self.submit(driver)
        self.assertEqual(self.call("status"), [])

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

    def note(self, message, source="Feature", bullet="- new"):
        q.git("checkout", "-q", "main")
        head = self.commit("review/note", q.LOG, LOG.replace("- old", bullet + "\n- old"), source)
        Path("message").write_text(message)
        self.add(head, "review/note")
        return self.call("run")

    def test_source_trailer_after_divider_cannot_disappear(self):
        with self.assertRaisesRegex(ValueError, "drop a release"):
            self.note("Feature\n", "Feature\n\nBody.\n---\nMore body.\n\nBeta-only: demo")

    def test_trailer_before_divider_and_prose_does_not_declare_note(self):
        with self.assertRaisesRegex(ValueError, "new note"):
            self.note("Feature\n\nStable: yes\n---\nThis is later prose.\n")

    def test_unicode_separator_cannot_create_a_trailer(self):
        self.assertFalse(q.declarations("Feature\n\nOther: prose\u2028Stable: yes\n"))

    def test_final_trailer_after_divider_and_exact_message(self):
        message = "Feature\n\n---\n\nStable: yes\n"
        item = self.note(message)
        self.assertEqual(item["state"], "checked")
        raw = subprocess.check_output(["git", "cat-file", "commit", item["candidate"]])
        self.assertEqual(raw.split(b"\n\n", 1)[1], message.encode())

    def test_repeated_bullet_needs_declaration(self):
        with self.assertRaisesRegex(ValueError, "new note"):
            self.note("Feature\n", bullet="- released")

    def test_moving_existing_bullet_is_not_new(self):
        self.assertFalse(q.bullets("- b\n- a\n") - q.bullets("- a\n- b\n"))

    def test_uppercase_beta_value_is_not_a_declaration(self):
        with self.assertRaisesRegex(ValueError, "new note"):
            self.note("Feature\n\nBeta-only: Example\n")

    def test_trailer_names_and_stable_yes_ignore_case(self):
        self.assertEqual(self.note("Feature\n\nsTaBle: YES\n", "Feature\n\nStable: yes")["state"], "checked")

    def test_graduation_sha_and_coauthor_are_preserved(self):
        trailers = ["Beta-graduated: demo", "Stable: " + self.base,
                    "Co-Authored-By: Test <co@example.org>"]
        source = "Feature\n\n" + "\n".join(trailers)
        head = self.commit("review/demo", "file", "more", source)
        for missing in trailers:
            with self.subTest(missing=missing):
                message = "Feature\n\nStable: yes\n" + "\n".join(t for t in trailers if t != missing)
                with self.assertRaisesRegex(ValueError, "drop a release"):
                    q.compose(dict(base=self.base, head=head, message=message), self.base)
        self.assertEqual(self.note(source + "\n", source)["state"], "checked")

    def test_origin_must_match_for_fetch_and_push(self):
        with self.assertRaisesRegex(ValueError, "single relay-app"):
            validate_origin()
        q.git("remote", "set-url", "origin", "https://github.com/AgentWorkforce/relay-app.git")
        validate_origin()
        q.git("remote", "set-url", "--push", "origin", "https://example.org/other.git")
        with self.assertRaisesRegex(ValueError, "single relay-app"):
            validate_origin()

    def test_wrong_base(self):
        self.base = self.advance()
        with self.assertRaisesRegex(ValueError, "review base"):
            self.add()

    def test_shallow_history(self):
        self.add()
        Path(".git/shallow").write_text(self.base + "\n")
        with self.assertRaisesRegex(ValueError, "full history"):
            self.call("run")

    def test_nonlinear_topic(self):
        q.git("checkout", "-q", "main")
        self.commit("review/side", "side", "change")
        q.git("checkout", "-q", "review/demo")
        q.git("merge", "--no-edit", "review/side")
        q.git("push", "-q", "origin", "review/demo")
        self.add(q.git("rev-parse", "HEAD"))
        with self.assertRaisesRegex(ValueError, "nonlinear"):
            self.call("run")

    def test_enqueue_during_ci(self):
        self.add()
        q.git("checkout", "-q", "main")
        second = self.commit("review/b", "second", "b")

        def enqueue(_):
            self.add(second, "review/b")
            return "checked"

        with patch.object(q, "gate", side_effect=enqueue):
            self.call("run")
        self.assertEqual([(r["head"], r["state"]) for r in self.call("status")],
                         [(self.head, "checked"), (second, "queued")])

    def test_restart_with_persisted_checking(self):
        self.add()
        self.driver("exit 75")
        item = self.call("run")
        q.save([dict(item, state="checking")])
        with self.assertRaisesRegex(ValueError, "held"):
            self.call("run")
        self.assertEqual(self.call("status")[0]["state"], "checking")
        self.assertEqual(Path("../runs").read_text().splitlines(), [item["candidate"]])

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
