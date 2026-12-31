"""Exercise the actual Desktop CI matrix, compatibility selection and runtime guard."""
import json
import os
import re
from pathlib import Path
import subprocess
import tempfile
import textwrap
import unittest

from ci_macos_capacity import available, route


ROOT = Path(__file__).resolve().parents[1]
CI = (ROOT / ".github/workflows/desktop-ci.yml").read_text()
RELEASE = (ROOT / ".github/workflows/desktop-release.yml").read_text()


def run_step(step, **env):
    body = CI.split(f"        id: {step}\n", 1)[1].split("        run: |\n", 1)[1]
    body = re.split(r"\n {0,8}\S", body, maxsplit=1)[0]
    with tempfile.TemporaryDirectory() as tmp:
        output = Path(tmp) / "output"
        subprocess.run(["bash", "-eo", "pipefail", "-c", textwrap.dedent(body)], check=True,
                       cwd=ROOT, env=dict(os.environ, GITHUB_OUTPUT=str(output), **env))
        return dict(line.split("=", 1) for line in output.read_text().splitlines())


def matrix(pool="", full="true", intel="false"):
    labels = dict.fromkeys(("LINUX_CHECKS_RUNNER", "LINUX_RUNNER", "LINUX_ARM64_RUNNER",
                            "LINUX_2204_RUNNER", "LINUX_2204_ARM64_RUNNER", "WINDOWS_RUNNER",
                            "WINDOWS_ARM64_RUNNER"), "other")
    result = run_step("matrices", **labels, INTEL_ONLY=intel, FULL_MATRIX=full,
                      MACOS_HEAVY_RUNNER="heavy", MACOS_SECONDARY_RUNNER="secondary",
                      MACOS_X64_RUNNER="intel", MACOS_X64_CHECKS=pool)
    return json.loads(result["macos"])


class LinuxMatrixChecks(unittest.TestCase):
    def test_x64_core_override_does_not_move_native_arm_or_gtk(self):
        gate = CI.split("          LINUX_RUNNER: >-", 1)[1].split("          LINUX_ARM64_RUNNER:", 1)[0]
        for guard in ("github.repository == 'AgentWorkforce/relay-app'", "github.workflow_ref == format(",
                      "!inputs.release-analytics", "!inputs.request-id", "!inputs.uncached-linux-core",
                      "steps.changes.outputs.shell == 'false' || steps.changes.outputs.probe == 'false'",
                      "vars.CI_LINUX_CHECKS_RUNNER || vars.CI_LINUX_RUNNER || 'ubuntu-latest'"):
            self.assertIn(guard, gate)
        for runner in ("checks-pool", "ubuntu-latest"):
            output = run_step("matrices", LINUX_RUNNER=runner, LINUX_CHECKS_RUNNER="checks-pool",
                              LINUX_ARM64_RUNNER="arm", LINUX_2204_RUNNER="jammy",
                              LINUX_2204_ARM64_RUNNER="jammy-arm", FULL_MATRIX="true",
                              MACOS_HEAVY_RUNNER="heavy", MACOS_SECONDARY_RUNNER="secondary",
                              MACOS_X64_RUNNER="intel", MACOS_X64_CHECKS="", INTEL_ONLY="false",
                              WINDOWS_RUNNER="win", WINDOWS_ARM64_RUNNER="win-arm")
            core = json.loads(output["linux_probe"])
            self.assertEqual([(r["runner"], r["zig_host"]) for r in core],
                             [(runner, "x86_64-linux"), ("arm", "aarch64-linux")])
            self.assertEqual([r["runner"] for r in json.loads(output["linux"])], ["jammy", "jammy-arm"])


class MacChecks(unittest.TestCase):
    def test_snapshot_builds_restore_without_saving_branch_scoped_caches(self):
        actions = re.findall(
            r"^        uses: (\./\.github/actions/(?:swift-cache|rust-lane-cache|windows-toolchain|windows-build-cache)|Swatinem/rust-cache@\S+)(?: #.*)?\n"
            r"        with:\n((?:          .*\n)+)", CI, re.M)
        self.assertEqual(len(actions), 13)
        for action, inputs in actions:
            key = "save-if" if action.startswith("Swatinem/") else "save"
            self.assertIn(key + ": ${{ !startsWith(github.ref, 'refs/heads/ci/') }}", inputs, action)

    def test_fast_path_uses_check_slots_only_after_approval_on_main(self):
        workflow = (ROOT / ".github/workflows/fast-path.yml").read_text()
        jobs = dict(re.findall(r"^  ([a-z-]+):\n((?:    .*\n|\n)*)", workflow.split("jobs:", 1)[1], re.M))
        routed = {
            "macos-swift-tests": "MACOS_CHECKS_HEAVY",
            "macos-core-tests": "MACOS_CHECKS_SECONDARY",
            "linux-core": "LINUX_CHECKS",
            "probe": "LINUX_CHECKS",
            "linux-tests": "LINUX_CHECKS_2204",
            "linux-package": "LINUX_CHECKS_2204",
        }
        self.assertEqual({name for name, job in jobs.items() if "vars.CI_" in job}, set(routed))
        self.assertIn("environment: fast-path", jobs["source"])
        for name, slot in routed.items():
            self.assertRegex(jobs[name], r"needs: (?:\[)?source\b")
            self.assertIn(f"github.ref == 'refs/heads/main' && !startsWith(inputs.ref, 'refs/pull/') && needs.source.outputs.sha == github.sha && vars.CI_{slot}_RUNNER ||", jobs[name])


    def test_dispatch_does_not_queue_behind_builds(self):
        changes = CI.split("  changes:\n", 1)[1].split("    permissions:", 1)[0]
        self.assertIn("runs-on: &coordination ubuntu-latest", changes)
        for job in ("macos", "linux", "windows", "linux-probe-glibc", "snapshot-evidence"):
            body = CI.split(f"\n  {job}:\n", 1)[1].split("    steps:", 1)[0]
            self.assertIn("runs-on: *coordination", body)

    def test_full_and_representative(self):
        arm, x64 = matrix("pool")
        self.assertEqual(matrix("pool", full="false"), [arm])
        self.assertEqual((arm["runner"], arm["core_runner"]), ("heavy", "secondary"))
        self.assertEqual((x64["runner"], x64["core_runner"]), ("pool", "pool"))
        self.assertEqual((x64["swift_arch"], x64["rust_target"]), ("x86_64", "x86_64-apple-darwin"))
        self.assertTrue(x64["allow_rosetta"])
        self.assertEqual(matrix()[1]["runner"], "intel")
        self.assertFalse(matrix()[1]["allow_rosetta"])

    def test_release_and_nightly(self):
        self.assertEqual(matrix("pool", full="false", intel="true"), [matrix()[1]])
        selected = run_step("changes", INTEL_ONLY="true", FORCE_ALL="true")
        self.assertEqual({k for k, v in selected.items() if v == "true"},
                         {"macos", "macos_core", "macos_package"})
        gate = next(line for line in CI.splitlines() if "MACOS_X64_CHECKS:" in line)
        for guard in ("github.workflow == 'Desktop CI'", "!inputs.release-analytics",
                      "!inputs.intel-only", "github.repository == 'AgentWorkforce/relay-app'"):
            self.assertIn(guard, gate)
        self.assertIn("intel-only: ${{ needs.ci-status.outputs.tested == 'true' }}", RELEASE)
        self.assertNotIn("CI_MACOS_CHECKS_X64_RUNNER", RELEASE)
        self.assertEqual(CI.count("ALLOW_ROSETTA: ${{ matrix.allow_rosetta || false }}"), 3)

    def test_cargo_runner_checks_the_launched_test_and_preserves_args(self):
        for triple, arch in (("X86_64", "x64"), ("AARCH64", "arm64")):
            self.assertIn(f"CARGO_TARGET_{triple}_APPLE_DARWIN_RUNNER: ./scripts/run-macos-test.sh {arch}", CI)
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            binary = root / "cargo output"
            for path, command in [(binary, 'echo "executed $1 and $2"; exit 17'),
                                  (root / "file", "echo Mach-O"), (root / "lipo", "echo x86_64")]:
                path.write_text("#!/bin/sh\n" + command + "\n")
                path.chmod(0o755)
            for target, code in [("arm64", 1), ("x64", 17)]:
                result = subprocess.run(["./scripts/run-macos-test.sh", target, str(binary), "a b", "c"],
                                        cwd=ROOT, env=dict(os.environ, PATH=tmp + ":" + os.environ["PATH"]),
                                        text=True, capture_output=True)
                self.assertEqual(result.returncode, code, result)
                self.assertEqual("executed a b and c" in result.stdout, target == "x64")

    def test_overflow_requires_trusted_direct_runs(self):
        gate = CI.split("MACOS_OVERFLOW: >-", 1)[1].split("MACOS_POOL:", 1)[0]
        for guard in ("github.workflow_ref == format(", "github.workflow == 'Desktop CI'",
                      "github.repository == 'AgentWorkforce/relay-app'", "!inputs.release-analytics",
                      "!inputs.intel-only", "!inputs.request-id", "github.event_name == 'push'",
                      "github.event_name == 'workflow_dispatch'", "vars.CI_MACOS_CHECKS_OVERFLOW_RUNNER"):
            self.assertIn(guard, gate)
        self.assertNotIn("pull_request", gate)
        self.assertNotIn("CI_MACOS_CHECKS_OVERFLOW_RUNNER", RELEASE)

    def test_overflow_respects_signal_and_selected_lanes(self):
        overflow = "macos-15"
        env = dict(MACOS_POOL="pool", MACOS_X64_CHECKS="pool", MACOS_OVERFLOW=overflow,
                   GITHUB_RUN_ID="2", GITHUB_RUN_ATTEMPT="1", MINI_IDLE_AT="1800000000", WANT_SWIFT="true",
                   WANT_PACKAGE="true", WANT_CORE="true")
        def placed(**overrides):
            rows = matrix("pool")
            route(rows, dict(env, **overrides), lambda: 1800000010,
                  lambda _: {"total_count": 1, "workflow_runs": [{"id": 2}]})
            return [[row[key] for key in ("runner", "swift_runner", "core_runner")] for row in rows]
        self.assertEqual(placed(), [[overflow] * 3, ["pool", overflow, overflow]])
        self.assertEqual(placed(WANT_PACKAGE="false")[1], [overflow, "pool", overflow])
        self.assertEqual(placed(WANT_PACKAGE="false", WANT_SWIFT="false")[1], [overflow, overflow, "pool"])
        for stamp in ("", "bad", "1800000011", "1799999890"):
            self.assertEqual(placed(MINI_IDLE_AT=stamp), [[overflow] * 3] * 2)
        for attempt in ("2", "3", ""):
            self.assertEqual(placed(GITHUB_RUN_ATTEMPT=attempt), [["pool"] * 3] * 2)
        rows = matrix("pool")
        route(rows, dict(env, MINI_IDLE_AT=""))
        self.assertEqual([r["retry_runner"] for r in rows], ["pool", "pool"])
        for key in ("runner", "core_runner", "swift_runner"):
            self.assertIn("runs-on: ${{ github.run_attempt != '1' && matrix.retry_runner || matrix." + key + " }}", CI)
        self.assertNotIn("retry_runner", matrix(intel="true")[0])
        for opts in (dict(INTEL_ONLY="true"), dict(MACOS_POOL="other"), dict(MACOS_OVERFLOW=""),
                     dict(MACOS_OVERFLOW="blacksmith-6vcpu-macos-15")):
            self.assertEqual(placed(**opts), [["heavy", "heavy", "secondary"], ["pool"] * 3])

    def test_fast_path_contention(self):
        def read(path):
            if path.startswith("workflows/"):
                run = 1 if "fast-path" in path else 2
                return {"total_count": 1, "workflow_runs": [{"id": run}]}
            self.assertEqual(path, "runs/1/jobs?per_page=100")
            return {"total_count": 1, "jobs": [{"status": "queued", "labels": ["pool"]}]}
        self.assertFalse(available("2", "pool", read))
        self.assertTrue(available("2", "other-pool", read))

    def test_pool_contention(self):
        def free(jobs, other=1):
            def read(path):
                if path.startswith("workflows/"):
                    ids = [2] if "queued" in path else [other]
                    return {"total_count": len(ids), "workflow_runs": [{"id": i} for i in ids]}
                self.assertEqual(path, f"runs/{other}/jobs?per_page=100")
                return {"total_count": len(jobs), "jobs": jobs}
            return available("2", "pool", read)
        selecting = {"name": "Changed components", "status": "in_progress", "labels": ["ubuntu-latest"]}
        ready = dict(selecting, status="completed")
        self.assertFalse(free([selecting]))
        self.assertTrue(free([selecting], other=3))
        for status in ("queued", "in_progress"):
            job = {"name": "package", "status": status, "labels": ["pool"]}
            self.assertFalse(free([ready, job]))
            self.assertFalse(free([ready, job], other=3))
            self.assertTrue(free([ready, dict(job, labels=["other"])]))
            self.assertTrue(free([ready, dict(job, status="completed")]))

    def test_queue_lookup_errors_and_expiry(self):
        def offline(_):
            raise subprocess.TimeoutExpired("gh", 3)
        self.assertFalse(available("2", "pool", offline))
        self.assertFalse(available("2", "pool", lambda _: {}))
        self.assertFalse(available("2", "pool", lambda _: {"total_count": 6, "workflow_runs": [{"id": 2}]}))
        env = dict(MACOS_POOL="pool", MACOS_X64_CHECKS="pool", GITHUB_RUN_ATTEMPT="1",
                   GITHUB_RUN_ID="2", MINI_IDLE_AT="1800000000", WANT_PACKAGE="true",
                   MACOS_OVERFLOW="macos-15")
        rows = matrix("pool")
        timestamps = iter([1800000119, 1800000120])
        route(rows, env, lambda: next(timestamps),
              lambda _: {"total_count": 1, "workflow_runs": [{"id": 2}]})
        self.assertEqual(rows[1]["runner"], env["MACOS_OVERFLOW"])

    def test_native_required_by_default(self):
        with tempfile.TemporaryDirectory() as tmp:
            for command, body in {"uname": "echo Darwin", "sysctl": "echo 1", "arch": 'exit "$STATUS"'}.items():
                path = Path(tmp) / command
                path.write_text("#!/bin/sh\n" + body + "\n")
                path.chmod(0o755)
            for allow, status, succeeds in [("false", "0", False), ("true", "1", False), ("true", "0", True)]:
                result = subprocess.run(["bash", "scripts/ensure-macos-runtime.sh", "x64"], cwd=ROOT,
                                        env=dict(os.environ, PATH=tmp + ":" + os.environ["PATH"],
                                                 ALLOW_ROSETTA=allow, STATUS=status), capture_output=True)
                self.assertEqual(result.returncode == 0, succeeds, result)


if __name__ == "__main__":
    unittest.main()
