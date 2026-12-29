import json
import unittest
from pathlib import Path

from ci_linux_capacity import route_linux
from test_macos_ci import run_step

POOL = "checks-pool"


def active(path):
    return {"total_count": 1, "workflow_runs": [{"id": 10}]}


class LinuxCapacity(unittest.TestCase):
    def place(self, signal, read=active, clock=lambda: 1800000000, **values):
        env = dict(LINUX_POOL=POOL, LINUX_DIRECT="true", LINUX_IDLE=signal, GITHUB_RUN_ID="10",
                   LINUX_2204_RUNNER=POOL, LINUX_RUNNER=POOL, LINUX_CHECKS_RUNNER=POOL,
                   WANT_GTK="true", WANT_GTK_PACKAGE="true", WANT_LINUX_CORE="true",
                   WANT_PROBE="true", LINUX_ARM64_RUNNER="arm")
        env.update(values)
        route_linux(env, clock, read)
        self.assertEqual(env["LINUX_ARM64_RUNNER"], "arm")
        return env["LINUX_2204_RUNNER"], env["LINUX_RUNNER"], env["LINUX_CHECKS_RUNNER"]

    def test_capacity(self):
        self.assertEqual(self.place("1800000000:3", LINUX_RUNNER="ubuntu-latest"),
                         (POOL, "ubuntu-latest", POOL))
        self.assertEqual(self.place("1800000000:2"), (POOL, "ubuntu-latest", "ubuntu-latest"))
        self.assertEqual(self.place("1800000000:1"), ("ubuntu-22.04", POOL, "ubuntu-latest"))
        self.assertEqual(self.place("1800000000:1", WANT_GTK_PACKAGE="false"),
                         (POOL, "ubuntu-latest", "ubuntu-latest"))

    def test_missing_stale_busy_and_invalid(self):
        for value in ("", "bad", "1800000000:0", "1800000000:4", "1800000001:2", "1799999880:1"):
            self.assertEqual(self.place(value, self.fail),
                             ("ubuntu-22.04", "ubuntu-latest", "ubuntu-latest"))

    def test_queue_and_expiry(self):
        def competing(path):
            if "/jobs?" in path:
                return {"total_count": 1, "jobs": [{"status": "queued", "labels": [POOL]}]}
            return {"total_count": 2, "workflow_runs": [{"id": 10}, {"id": 11}]}
        for read in (competing, lambda path: {}):
            self.assertEqual(self.place("1800000000:3", read),
                             ("ubuntu-22.04", "ubuntu-latest", "ubuntu-latest"))
        self.assertEqual(self.place("1800000000:3", clock=iter([1800000119, 1800000120]).__next__),
                         ("ubuntu-22.04", "ubuntu-latest", "ubuntu-latest"))

    def test_release_and_other_pools(self):
        self.assertEqual(self.place("", LINUX_DIRECT="false"), (POOL, POOL, POOL))
        self.assertEqual(self.place("", LINUX_RUNNER="custom"), ("ubuntu-22.04", "custom", "ubuntu-latest"))

    def test_offline_matrix(self):
        output = run_step("matrices", LINUX_DIRECT="true", LINUX_POOL=POOL, LINUX_IDLE="",
                          LINUX_RUNNER=POOL, LINUX_CHECKS_RUNNER=POOL, LINUX_2204_RUNNER=POOL,
                          WANT_GTK="true", WANT_LINUX_CORE="true", WANT_PROBE="true",
                          LINUX_ARM64_RUNNER="arm", LINUX_2204_ARM64_RUNNER="jammy-arm",
                          FULL_MATRIX="true", INTEL_ONLY="false", MACOS_HEAVY_RUNNER="heavy",
                          MACOS_SECONDARY_RUNNER="secondary", MACOS_X64_RUNNER="intel",
                          MACOS_X64_CHECKS="", WINDOWS_RUNNER="win", WINDOWS_ARM64_RUNNER="win-arm")
        self.assertEqual(output["linux_checks"], "ubuntu-latest")
        for key, expected in (("linux", ["ubuntu-22.04", "jammy-arm"]),
                              ("linux_probe", ["ubuntu-latest", "arm"])):
            self.assertEqual([row["runner"] for row in json.loads(output[key])], expected)
            if key + "_x64" in output:
                self.assertEqual(json.loads(output[key + "_x64"])[0]["runner"], expected[0])

    def test_workflow(self):
        ci = (Path(__file__).resolve().parents[1] / ".github/workflows/desktop-ci.yml").read_text()
        self.assertIn("LINUX_IDLE: ${{ vars.CI_LINUX_IDLE }}", ci)
        self.assertLess(ci.index("route_linux()"), ci.index("matrices = {"))
        shell = ci.split("  shellcheck:\n")[1].split("    permissions:")[0]
        self.assertIn("github.workflow == 'Desktop CI' && !inputs.release-analytics && 'ubuntu-latest'", shell)
