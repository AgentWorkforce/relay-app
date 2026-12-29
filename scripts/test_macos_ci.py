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


class MacChecks(unittest.TestCase):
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

    def test_only_embedded_webrtc_may_be_universal(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for name, command in (("file", "echo Mach-O"), ("lipo", 'cat "$2"')):
                tool = root / name
                tool.write_text("#!/bin/sh\n" + command + "\n")
                tool.chmod(0o755)

            def check(bundle, target, expected):
                result = subprocess.run(["bash", "scripts/check-macos-arch.sh", target, str(bundle)],
                                        cwd=ROOT, env=dict(os.environ, PATH=tmp + ":" + os.environ["PATH"]),
                                        text=True, capture_output=True)
                self.assertEqual(result.returncode, expected, result)

            for suffix, version in (("app", "Versions/A/"), ("xctest", "")):
                bundle = root / f"Agent Relay.{suffix}"
                contents = bundle / "Contents"
                vendor = contents / "Frameworks/WebRTC.framework" / version / "WebRTC"
                vendor.parent.mkdir(parents=True)
                for target, thin, wrong in (("arm64", "arm64", "x86_64"), ("x64", "x86_64", "arm64")):
                    universal = f"{thin} {wrong}"
                    vendor.write_text(universal)
                    for path in ("MacOS/Relay", "Helpers/probe", "Frameworks/Other.framework/Other",
                                 "Frameworks/WebRTC.framework/Resources/extra"):
                        binary = contents / path
                        binary.parent.mkdir(parents=True, exist_ok=True)
                        binary.write_text(thin)
                        check(bundle, target, 0)
                        binary.write_text(universal)
                        check(bundle, target, 1)
                        binary.unlink()
                    vendor.write_text(wrong)
                    check(bundle, target, 1)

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
        overflow = "blacksmith-6vcpu-macos-15"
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
        for opts in (dict(INTEL_ONLY="true"), dict(MACOS_POOL="other"), dict(MACOS_OVERFLOW="")):
            self.assertEqual(placed(**opts), [["heavy", "heavy", "secondary"], ["pool"] * 3])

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
                   MACOS_OVERFLOW="blacksmith-6vcpu-macos-15")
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
