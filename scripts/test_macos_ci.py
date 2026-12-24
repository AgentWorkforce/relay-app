"""Exercise the actual Desktop CI matrix, compatibility selection and runtime guard."""
import json
import os
from pathlib import Path
import subprocess
import tempfile
import textwrap
import unittest


ROOT = Path(__file__).resolve().parents[1]
CI = (ROOT / ".github/workflows/desktop-ci.yml").read_text()
RELEASE = (ROOT / ".github/workflows/desktop-release.yml").read_text()


def run_step(step, **env):
    body = CI.split(f"        id: {step}\n", 1)[1].split("        run: |\n", 1)[1].split("\n      #", 1)[0]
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
