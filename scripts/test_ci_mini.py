#!/usr/bin/env python3
"""Exercise the same matrix selector used by Desktop CI without live runners."""
from datetime import datetime, timezone
import json
import re
import subprocess
import unittest
import sys
import tempfile
import textwrap
from copy import deepcopy
from pathlib import Path

import ci_mini as mini


class MiniRouting(unittest.TestCase):
    def setUp(self):
        self.now = 1800000000
        self.env = dict(GITHUB_EVENT_NAME="workflow_dispatch", GITHUB_SHA="a"*40,
                        GITHUB_REPOSITORY=mini.REPO, GITHUB_RUN_ATTEMPT="1", GITHUB_RUN_ID="5",
                        REQUEST_ID="", PROBE_VERSION="0.0.0", SKIP_PACKAGES="false",
                        CHECKS_ARM64=mini.LABEL, CHECKS_X64=mini.LABEL,
                        MINI_LANES="core-arm64,swift-arm64,package-arm64",
                        IDLE_AT=str(self.now-1))
        self.ref("refs/heads/ci/"+"a"*12)
        self.select(*mini.LANES)
        self.rows = [dict(arch="arm64", runner="macos-15"), dict(arch="x64", runner="macos-15-intel")]
        self.runs = {"total_count": 1, "workflow_runs": [{"id": 5}]}
        self.queued = {"total_count": 0, "workflow_runs": []}
        self.jobs = [{"name": "Changed components", "status": "completed", "labels": ["ubuntu-latest"]}]

    def select(self, *lanes):
        self.env["SELECTION_JSON"] = json.dumps({
            key: str(lane in lanes).lower() for lane, key in mini.LANES.items()})

    def ref(self, ref):
        self.env.update(GITHUB_REF=ref, GITHUB_WORKFLOW_REF=f"{mini.REPO}/.github/workflows/desktop-ci.yml@{ref}")

    def read(self, path):
        if path.startswith("workflows/"):
            return self.queued if "status=queued" in path else self.runs
        self.assertEqual(path, "runs/4/jobs?per_page=100")
        return {"total_count": len(self.jobs), "jobs": self.jobs}

    def routed(self, **env):
        rows = deepcopy(self.rows)
        mini.route(rows, dict(self.env, **env), self.read, lambda: self.now)
        result = []
        for row in rows:
            for lane in mini.LANES:
                runner = row[lane+"_runner"]
                if runner == mini.LABEL:
                    result.append(lane+"-"+row["arch"])
                else:
                    self.assertEqual(runner, row["runner"])
        return result

    def test_one_slot_and_selected_lanes(self):
        self.assertEqual(self.routed(), ["core-arm64"])
        self.select("swift", "package")
        self.assertEqual(self.routed(), ["swift-arm64"])
        self.select("package")
        self.assertEqual(self.routed(), ["package-arm64"])
        self.assertEqual(self.routed(SKIP_PACKAGES="true"), [])
        self.select()
        self.assertEqual(self.routed(), [])

    def test_no_offer_without_opt_in(self):
        for change in [dict(MINI_LANES=""), dict(MINI_LANES="core-arm64,typo"),
                       dict(CHECKS_ARM64="unknown"), dict(CHECKS_ARM64="")]:
            self.assertEqual(self.routed(**change), [])

    def test_idle_expiration(self):
        for idle in ["", "busy", "0", str(self.now+1), str(self.now-120), str(self.now-9999)]:
            self.assertEqual(self.routed(IDLE_AT=idle), [])
        self.assertEqual(self.routed(IDLE_AT=str(self.now-119)), ["core-arm64"])

    def test_untrusted_and_release_events(self):
        for change in [dict(GITHUB_EVENT_NAME="pull_request"), dict(GITHUB_REPOSITORY="fork/relay-app"),
                       dict(REQUEST_ID="release"), dict(PROBE_VERSION="1.2.3"),
                       dict(GITHUB_RUN_ATTEMPT="2"), dict(GITHUB_WORKFLOW_REF="desktop-release.yml")]:
            self.assertEqual(self.routed(**change), [])
        for ref in ["refs/tags/ci/"+"a"*12, "refs/heads/main", "refs/heads/ci/"+"b"*12]:
            self.ref(ref)
            self.assertEqual(self.routed(), [])

    def test_rosetta_explicit_and_main_keeps_intel(self):
        for lane in mini.LANES:
            self.assertEqual(self.routed(MINI_LANES=lane+"-x64"), [lane+"-x64"])
        self.ref("refs/heads/main")
        self.env["GITHUB_EVENT_NAME"] = "push"
        self.assertEqual(self.routed(MINI_LANES="core-x64"), [])
        self.assertEqual(self.routed(), ["core-arm64"])
        self.ref("refs/heads/other")
        self.assertEqual(self.routed(), [])

    def test_competing_runs_and_ambiguous_capacity(self):
        self.runs["total_count"] = 2
        self.assertEqual(self.routed(), [])
        self.runs["workflow_runs"].append({"id": 4})
        self.jobs[0]["status"] = "in_progress"
        self.assertEqual(self.routed(), [])
        self.jobs[0]["status"] = "completed"
        self.jobs.append(dict(name="macOS core tests (arm64)", labels=[mini.LABEL]))
        for status in ("queued", "in_progress", "waiting"):
            self.jobs[-1]["status"] = status
            self.assertEqual(self.routed(), [])
        self.jobs[-1]["status"] = "completed"
        self.assertEqual(self.routed(), ["core-arm64"])

    def test_workflow_queued_while_jobs_running(self):
        self.queued = {"total_count": 1, "workflow_runs": [{"id": 4}]}
        self.jobs.append(dict(name="macOS Swift tests (arm64)", labels=[mini.LABEL], status="queued"))
        self.assertEqual(self.routed(), [])
        self.jobs[-1]["status"] = "in_progress"
        self.assertEqual(self.routed(), [])
        self.jobs[-1]["status"] = "completed"
        self.assertEqual(self.routed(), ["core-arm64"])

    def test_read_timeout_and_lost_freshness(self):
        def timeout(_):
            raise subprocess.TimeoutExpired("gh", 5)
        self.read = timeout
        self.assertEqual(self.routed(), [])
        def slow(_):
            self.now += 120
            return self.runs
        self.read = slow
        self.assertEqual(self.routed(), [])

    def overflow_rows(self, **overrides):
        env = dict(self.env, BLACKSMITH_LANES="core-arm64,swift-arm64")
        env.update(overrides)
        rows = deepcopy(self.rows)
        mini.route(rows, env, self.read_provider, lambda: self.now)
        self.assertEqual(rows[1]["swift_runner"], "macos-15-intel")
        self.assertEqual(rows[1]["core_runner"], "macos-15-intel")
        self.assertEqual(rows[0]["package_runner"], "macos-15")
        return rows[0]["swift_runner"], rows[0]["core_runner"]

    def read_provider(self, path):
        if path.startswith("workflows/fast-path.yml/"):
            return {"workflow_runs": [{"id": 73, "head_repository": {"full_name": mini.REPO}}]}
        if path == "runs/73/jobs?per_page=100":
            return {"total_count": 2, "jobs": self.provider_jobs}
        return self.read(path)

    def healthy_provider(self):
        finished = datetime.fromtimestamp(self.now - 60, timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
        self.provider_jobs = [
            dict(name=name, labels=[mini.BLACKSMITH], runner_name=mini.BLACKSMITH+"-abc",
                 completed_at=finished, conclusion="success")
            for name in ("macOS Swift tests (arm64)", "macOS core tests (arm64)")]

    def test_local_first_then_approved_overflow_candidates(self):
        self.healthy_provider()
        self.assertEqual(self.overflow_rows(), (mini.BLACKSMITH, mini.LABEL))
        self.assertEqual(self.overflow_rows(MINI_LANES="swift-arm64"), (mini.LABEL, mini.BLACKSMITH))
        self.assertEqual(self.overflow_rows(IDLE_AT=""), (mini.BLACKSMITH, mini.BLACKSMITH))
        self.assertEqual(self.overflow_rows(IDLE_AT="", BLACKSMITH_LANES="core-arm64"),
                         ("macos-15", mini.BLACKSMITH))
        self.select("core")
        self.assertEqual(self.overflow_rows(IDLE_AT=""), ("macos-15", mini.BLACKSMITH))
        self.ref("refs/heads/main")
        self.assertEqual(self.overflow_rows(IDLE_AT="", GITHUB_EVENT_NAME="push"),
                         ("macos-15", mini.BLACKSMITH))

    def test_no_paid_routing_for_untrusted_events_or_invalid_settings(self):
        def forbidden(path):
            self.fail(f"unexpected API call {path}")
        self.read_provider = forbidden
        for change in [dict(GITHUB_EVENT_NAME="pull_request"), dict(GITHUB_REPOSITORY="other/repo"),
                       dict(GITHUB_RUN_ATTEMPT="2"), dict(REQUEST_ID="release"),
                       dict(PROBE_VERSION="1.2.3"), dict(BLACKSMITH_LANES=""),
                       dict(BLACKSMITH_LANES="core-arm64,package-arm64"),
                       dict(BLACKSMITH_LANES="swift-x64"), dict(GITHUB_WORKFLOW_REF="caller")]:
            self.assertEqual(self.overflow_rows(IDLE_AT="", **change), ("macos-15", "macos-15"))

    def test_health_is_per_suite_and_time_bounded(self):
        for bad in [dict(conclusion="failure"), dict(labels=["other"]),
                    dict(completed_at="2024-01-01T00:00:00Z"), dict(runner_name="other")]:
            self.healthy_provider()
            self.provider_jobs[0].update(bad)
            self.assertEqual(self.overflow_rows(IDLE_AT=""), ("macos-15", mini.BLACKSMITH))
        self.healthy_provider()
        self.provider_jobs.pop()
        self.assertEqual(self.overflow_rows(IDLE_AT=""), ("macos-15", "macos-15"))

    def test_provider_timeout_keeps_valid_mini_only(self):
        def timed_out(path):
            if "fast-path" in path:
                raise subprocess.TimeoutExpired("gh", 5)
            return self.read(path)
        self.read_provider = timed_out
        self.assertEqual(self.overflow_rows(), ("macos-15", mini.LABEL))
        self.assertEqual(self.overflow_rows(IDLE_AT=""), ("macos-15", "macos-15"))

    def test_approval_is_required_for_each_paid_suite(self):
        workflow = (Path(__file__).resolve().parents[1]/".github/workflows/desktop-ci.yml").read_text()
        self.assertIn("BLACKSMITH_LANES: ${{ vars.CI_BLACKSMITH_LANES }}", workflow)
        def job(name):
            return re.split(r"^  [a-z-]+:", workflow.split(f"  {name}:\n", 1)[1], 1, flags=re.M)[0]

        for lane in ("swift", "core"):
            check = f"contains(fromJSON(needs.changes.outputs.macos-matrix).*.{lane}_runner, '{mini.BLACKSMITH}')"
            approval = job("approve-" + lane)
            self.assertIn(check, approval)
            self.assertIn("environment: fast-path", approval)
            self.assertIn("permissions: {}", approval)
            self.assertNotIn("uses:", approval)
            suite = job(f"macos-{lane}-tests")
            self.assertIn(f"needs: [changes, approve-{lane}]", suite)
            self.assertIn(f"(!{check} ||\n       needs.approve-{lane}.result == 'success')", suite)

    def test_real_matrix_step_with_stale_report(self):
        root = Path(__file__).resolve().parents[1]
        workflow = (root/".github/workflows/desktop-ci.yml").read_text()
        code = textwrap.dedent(workflow.split("python3 - <<'PY_MATRIX'\n")[1].split("\n          PY_MATRIX")[0])
        with tempfile.TemporaryDirectory() as tmp:
            output = Path(tmp)/"output"
            env = dict(self.env, FULL_MATRIX="true", IDLE_AT="1000000000",
                       GITHUB_OUTPUT=str(output), MACOS_ARM64_RUNNER="macos-15",
                       MACOS_X64_RUNNER="macos-15-intel")
            for key in ("LINUX", "LINUX_2204", "LINUX_2204_ARM64", "LINUX_ARM64", "WINDOWS", "WINDOWS_ARM64"):
                env[key+"_RUNNER"] = key
            subprocess.run([sys.executable, "-c", code], env=env, cwd=root, check=True)
            matrices = dict(line.split("=", 1) for line in output.read_text().splitlines())
            self.assertEqual(set(matrices), {"macos","linux","linux_probe","windows"})
            rows = json.loads(matrices["macos"])
            self.assertEqual([r["arch"] for r in rows], ["arm64","x64"])
            for lane in mini.LANES:
                self.assertEqual([r[lane+"_runner"] for r in rows], ["macos-15","macos-15-intel"])

    def test_swift_canary_worker_limits(self):
        workflow = (Path(__file__).resolve().parents[1]/".github/workflows/desktop-ci.yml").read_text()
        job = workflow.split("  macos-swift-tests:\n")[1].split("  macos-core-tests:\n")[0]
        self.assertIn("if: matrix.swift_runner == 'sf-mini-relay'\n"
                      '        run: echo "CARGO_BUILD_JOBS=2" >> "$GITHUB_ENV"', job)
        commands = [line for line in job.splitlines() if "swift test " in line]
        self.assertEqual(len(commands), 3)
        for line in commands:
            self.assertIn("swift test ${{ matrix.swift_runner == 'sf-mini-relay' && '--jobs 2' || '' }} --package-path", line)
        self.assertEqual(self.routed(MINI_LANES="swift-arm64"), ["swift-arm64"])
        self.select("core", "package")
        self.assertEqual(self.routed(MINI_LANES="swift-arm64"), [])

    def test_workflow_routes_only_the_three_native_jobs(self):
        workflow = (Path(__file__).resolve().parents[1]/".github/workflows/desktop-ci.yml").read_text()
        self.assertNotIn("CI_LINUX_CHECKS_", workflow.split("  macos-package:\n")[-1].split("  windows-package:\n")[0])
        self.assertEqual(workflow.count("route(selected)"), 1)
        for lane in mini.LANES:
            self.assertEqual(workflow.count("runs-on: ${{ matrix."+lane+"_runner }}"), 1)


if __name__ == "__main__":
    unittest.main()
