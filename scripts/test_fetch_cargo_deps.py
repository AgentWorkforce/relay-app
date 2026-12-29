#!/usr/bin/env python3
"""Local fetch regressions: fake failures plus real Cargo lock enforcement.

No application builds, external network, shared Cargo cache, or real artifacts.
Run with python3 scripts/test_fetch_cargo_deps.py (PyYAML for workflow checks).
"""

import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import textwrap
import time
import unittest

import yaml


ROOT = Path(__file__).resolve().parents[1]
SCRIPT = ROOT / "scripts/fetch-cargo-deps.sh"
TARGET = "x86_64-unknown-linux-gnu"
TIMEOUT = shutil.which("timeout")
CARGO = shutil.which("cargo")


def executable(path, source):
    path.write_text(textwrap.dedent(source).lstrip())
    path.chmod(0o755)


class FetchTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory(prefix="cargo-fetch-test-")
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name)
        self.bin = self.root / "bin"
        self.bin.mkdir()
        (self.root / "desktop-core").mkdir()
        self.lock = self.root / "desktop-core/Cargo.lock"
        self.lock.write_text("fixture lock must remain unchanged\n")
        (self.root / "desktop-core/Cargo.toml").write_text("fixture manifest\n")
        self.env = {
            **os.environ,
            "PATH": f"{self.bin}:{os.environ['PATH']}",
            "FETCH_TEST_ROOT": str(self.root),
            "FETCH_TEST_TIMEOUT": TIMEOUT,
            "CARGO_HOME": str(self.root / "cargo-home"),
            "CARGO_TARGET_DIR": str(self.root / "target"),
        }
        executable(self.bin / "cargo", r'''
            #!/usr/bin/env python3
            import json, os, signal, subprocess, sys, time
            from pathlib import Path
            root = Path(os.environ["FETCH_TEST_ROOT"])
            calls = root / "calls.jsonl"
            previous = calls.read_text().splitlines() if calls.exists() else []
            with calls.open("a") as output:
                output.write(json.dumps({"args": sys.argv[1:], "env": {
                    key: os.environ.get(key) for key in
                    ("SSL_CERT_FILE", "CARGO_NET_RETRY", "CARGO_HTTP_TIMEOUT", "CARGO_NET_OFFLINE")
                }}) + "\n")
            step = json.loads((root / "plan.json").read_text())[len(previous)]
            print(step.get("message", ""), flush=True)
            if step.get("hang"):
                # Both the fetch and its child ignore TERM: timeout must kill
                # the process group, not leave git/HTTP workers holding locks.
                if not step.get("ignore_term", True):
                    time.sleep(20)
                signal.signal(signal.SIGTERM, signal.SIG_IGN)
                subprocess.Popen([sys.executable, "-c",
                    "import signal,time,pathlib; signal.signal(signal.SIGTERM, signal.SIG_IGN); "
                    "time.sleep(1.6); pathlib.Path('escaped-child').write_text('bad')"])
                time.sleep(20)
            sys.exit(step.get("status", 0))
        ''')
        executable(self.bin / "timeout", r'''
            #!/usr/bin/env python3
            import json, os, sys
            from pathlib import Path
            root = Path(os.environ["FETCH_TEST_ROOT"])
            with (root / "timeouts.jsonl").open("a") as output:
                output.write(json.dumps(sys.argv[1:]) + "\n")
            # Exercise real GNU timeout and process-group cleanup, but with a
            # short test deadline instead of waiting five minutes per failure.
            os.execv(os.environ["FETCH_TEST_TIMEOUT"],
                     ["timeout", "--kill-after=0.1s", "1s", *sys.argv[3:]])
        ''')
        executable(self.bin / "sleep", r'''
            #!/usr/bin/env python3
            import os, sys
            from pathlib import Path
            with (Path(os.environ["FETCH_TEST_ROOT"]) / "sleeps").open("a") as output:
                output.write(sys.argv[1] + "\n")
        ''')

    def run_fetch(self, plan, *, workflow=False):
        (self.root / "plan.json").write_text(json.dumps(plan))
        if workflow:
            jobs = yaml.safe_load((ROOT / ".github/workflows/desktop-ci.yml").read_text())["jobs"]
            # The split workflow keeps linux-core as an aggregate check.
            if "linux-core-x64" in jobs:
                job = jobs["linux-core-x64"]
                self.assertEqual(job["steps"], jobs["linux-core-arm64"]["steps"])
            else:
                job = jobs["linux-core"]
            step = next(s for s in job["steps"] if s["name"] == "Build the probe against glibc 2.34")
            scripts = self.root / "scripts"
            scripts.mkdir()
            shutil.copy(SCRIPT, scripts / SCRIPT.name)
            executable(scripts / "build-probe.sh", r'''
                #!/usr/bin/env python3
                import json, os, sys, time
                from pathlib import Path
                # Longer than the test fetch timeout: builds must be unbounded.
                time.sleep(1.2)
                Path("build.json").write_text(json.dumps({
                    "args": sys.argv[1:], "offline": os.environ.get("CARGO_NET_OFFLINE")}))
                sys.exit(int(os.environ.get("FETCH_TEST_BUILD_STATUS", "0")))
            ''')
            command = ["bash", "-c", step["run"].replace("${{ matrix.rust_target }}", TARGET)]
            self.env.update(CI_PROBE_VERSION="0.0.0", GLIBC_FLOOR="2.34")
        else:
            command = ["bash", str(SCRIPT), "desktop-core/Cargo.toml", TARGET]
        result = subprocess.run(command, cwd=self.root, env=self.env, text=True,
                                capture_output=True, timeout=15)
        calls_file = self.root / "calls.jsonl"
        self.calls = [json.loads(line) for line in calls_file.read_text().splitlines()] if calls_file.exists() else []
        self.assertEqual(self.lock.read_text(), "fixture lock must remain unchanged\n")
        for call in self.calls:
            self.assertEqual(call["args"][:8], ["fetch", "--manifest-path", "desktop-core/Cargo.toml",
                                               "--target", TARGET, "--locked", "--color", "never"])
        return result

    def test_warm_cache_avoids_network_and_preserves_trust_environment(self):
        self.env["SSL_CERT_FILE"] = "fixture-trust-setting"
        result = self.run_fetch([{}])
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(len(self.calls), 1)
        self.assertEqual(self.calls[0]["args"][-1], "--offline")
        self.assertEqual(self.calls[0]["env"]["SSL_CERT_FILE"], "fixture-trust-setting")
        self.assertIn("locked cache ready", result.stdout)

    def test_transient_failure_recovers_with_bounded_network_settings(self):
        result = self.run_fetch([{"status": 101},
                                 {"status": 101, "message": "revision not found\n[28] Timeout was reached"}, {}])
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(len(self.calls), 3)
        for call in self.calls[1:]:
            self.assertNotIn("--offline", call["args"])
            self.assertEqual(call["env"]["CARGO_NET_RETRY"], "2")
            self.assertEqual(call["env"]["CARGO_HTTP_TIMEOUT"], "30")
            self.assertEqual(call["env"]["CARGO_NET_OFFLINE"], "false")
        self.assertEqual((self.root / "sleeps").read_text(), "5\n")
        budgets = [json.loads(line)[:2] for line in (self.root / "timeouts.jsonl").read_text().splitlines()]
        self.assertEqual(budgets, [["--kill-after=10s", "30s"],
                                  ["--kill-after=10s", "300s"], ["--kill-after=10s", "300s"]])

    def test_transient_exhaustion_preserves_failure_and_skips_build(self):
        result = self.run_fetch([{"status": 101}] + [
            {"status": 101, "message": "failed to get successful HTTP response: 503"}] * 3,
            workflow=True)
        self.assertEqual(result.returncode, 101, result.stderr)
        self.assertEqual(len(self.calls), 4)
        self.assertEqual((self.root / "sleeps").read_text(), "5\n10\n")
        self.assertFalse((self.root / "build.json").exists())

    def test_permanent_and_unknown_errors_are_not_retried(self):
        errors = ["checksum mismatch", "SSL certificate problem", "authentication failed",
                  "revision not found", "lock file needs to be updated", "failed to parse manifest",
                  "failed to select a version", "unrecognized failure",
                  "[28] Timeout was reached\nchecksum mismatch"]
        for message in errors:
            with self.subTest(message=message):
                (self.root / "calls.jsonl").unlink(missing_ok=True)
                result = self.run_fetch([{"status": 101}, {"status": 101, "message": message}])
                self.assertEqual(result.returncode, 101, result.stderr)
                self.assertEqual(len(self.calls), 2)
                self.assertFalse((self.root / "sleeps").exists())

    def test_hung_fetches_and_children_are_killed_and_build_is_skipped(self):
        result = self.run_fetch([{"status": 101}] + [{"hang": True}] * 3, workflow=True)
        self.assertEqual(result.returncode, 137, result.stderr)
        self.assertEqual(len(self.calls), 4)
        time.sleep(1.8)
        self.assertFalse((self.root / "escaped-child").exists())
        self.assertFalse((self.root / "build.json").exists())

    def test_hung_cache_check_stops_before_network(self):
        result = self.run_fetch([{"hang": True}])
        self.assertEqual(result.returncode, 137, result.stderr)
        self.assertEqual(len(self.calls), 1)

    def test_term_timeout_can_recover(self):
        result = self.run_fetch([{"status": 101}, {"hang": True, "ignore_term": False}, {}])
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("exit 124", result.stdout)
        self.assertEqual(len(self.calls), 3)

    def test_signal_exit_is_not_retried(self):
        result = self.run_fetch([{"status": 101}, {"status": 143, "message": "timed out"}])
        self.assertEqual(result.returncode, 143, result.stderr)
        self.assertEqual(len(self.calls), 2)

    def test_missing_lock_stops_before_cargo(self):
        self.lock.unlink()
        result = subprocess.run(["bash", str(SCRIPT), "desktop-core/Cargo.toml", TARGET],
                                cwd=self.root, env=self.env, text=True, capture_output=True, timeout=5)
        self.assertEqual(result.returncode, 2, result.stderr)
        self.assertFalse((self.root / "calls.jsonl").exists())
        self.assertFalse(self.lock.exists())

    def test_diagnostic_write_failure_stops_before_build(self):
        executable(self.bin / "tee", "#!/bin/sh\ncat >/dev/null\nexit 1\n")
        result = self.run_fetch([{}], workflow=True)
        self.assertEqual(result.returncode, 1, result.stderr)
        self.assertFalse((self.root / "build.json").exists())

    def test_workflow_build_is_offline_unbounded_and_keeps_arguments(self):
        result = self.run_fetch([{"status": 101}, {}], workflow=True)
        self.assertEqual(result.returncode, 0, result.stderr)
        build = json.loads((self.root / "build.json").read_text())
        self.assertEqual(build, {"offline": "true", "args": ["--target", TARGET, "--version", "0.0.0",
                                                            "--glibc", "2.34", "--out", "probe-build"]})

    def test_build_failure_is_not_retried(self):
        self.env["FETCH_TEST_BUILD_STATUS"] = "42"
        result = self.run_fetch([{}], workflow=True)
        self.assertEqual(result.returncode, 42, result.stderr)
        self.assertEqual(len(self.calls), 1)


@unittest.skipUnless(CARGO, "Cargo is required for the local fixture")
class RealCargoTests(unittest.TestCase):
    def test_real_cargo_cache_probe_and_stale_lock_without_compiling(self):
        with tempfile.TemporaryDirectory(prefix="cargo-fetch-real-") as directory:
            root = Path(directory)
            env = {**os.environ, "CARGO_HOME": str(root / "cargo-home"),
                   "CARGO_TARGET_DIR": str(root / "target"), "CARGO_NET_OFFLINE": "true"}

            def run(*args, check=True):
                return subprocess.run(args, cwd=root, env=env, text=True, capture_output=True,
                                      timeout=15, check=check)

            (root / "src").mkdir()
            (root / "src/lib.rs").write_text("")
            manifest = root / "Cargo.toml"
            manifest.write_text('[package]\nname="fetch-consumer"\nversion="0.0.0"\nedition="2021"\n')
            run(CARGO, "generate-lockfile", "--offline", "--manifest-path", str(manifest))
            lock = root / "Cargo.lock"
            original = lock.read_bytes()
            result = run("bash", str(SCRIPT), str(manifest), TARGET)
            self.assertIn("locked cache ready", result.stdout)
            self.assertNotIn("online attempt", result.stdout)
            self.assertEqual(lock.read_bytes(), original)
            self.assertFalse((root / "target").exists())
            # Adding a local dependency needs a lock update. Neither the
            # offline check nor the online fallback may silently accept it.
            dependency = root / "dependency"
            (dependency / "src").mkdir(parents=True)
            (dependency / "src/lib.rs").write_text("pub fn fixture() {}\n")
            (dependency / "Cargo.toml").write_text('[package]\nname="fetch-fixture"\nversion="0.0.0"\nedition="2021"\n')
            with manifest.open("a") as output:
                output.write('[dependencies]\nfetch-fixture={path="dependency"}\n')
            result = run("bash", str(SCRIPT), str(manifest), TARGET, check=False)
            self.assertEqual(result.returncode, 101, result.stderr)
            self.assertNotIn("online attempt 2", result.stdout)
            self.assertEqual(lock.read_bytes(), original)
            self.assertFalse((root / "target").exists())


if __name__ == "__main__":
    unittest.main()
