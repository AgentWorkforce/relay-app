#!/usr/bin/env python3
"""Real orchestration/ABI tests with an injected display; no native API calls."""
import base64
import ctypes as ct
from dataclasses import replace
import json
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest
from unittest import mock

import windows_test_display as display


def mode(width, height, *, bits=32, frequency=60, extra=0):
    value = display.DevMode(size=220, driver_extra=extra, width=width, height=height,
                            bits=bits, frequency=frequency)
    return bytes(value)


class FakeDisplay:
    def __init__(self, modes=None, dpi=96):
        self.original = mode(1024, 768)
        self.active = self.original
        self.advertised = modes if modes is not None else [mode(1440, 900), mode(1920, 1080)]
        self.dpi = dpi
        self.calls = []
        self.reject = set()
        self.fail_apply = None
        self.fail_restore = False
        self.scale_after = {}
        self.readback_wrong = False

    def primary(self):
        return r"\\.\DISPLAY1"

    def current(self, device):
        return self.active

    def modes(self, device):
        return iter(self.advertised)

    def test(self, device, value):
        self.calls.append(("test", value))
        return value not in self.reject

    def apply(self, device, value):
        self.calls.append(("apply", value))
        # Simulate a partial change even when the API reports failure.
        if not self.readback_wrong:
            self.active = value
        if value == self.original and self.fail_restore:
            raise RuntimeError("restore refused")
        if value == self.fail_apply:
            raise RuntimeError("apply refused after partial change")

    def measure(self):
        value = display.decode_mode(self.active)
        dpi = self.scale_after.get(value.width, self.dpi)
        return display.Measurement(value.width, value.height, value.width, value.height - 48,
                                   dpi, 8, 8, 23, 4)


class DisplayTests(unittest.TestCase):
    def setUp(self):
        self.output = mock.patch("builtins.print")
        self.output.start()
        self.addCleanup(self.output.stop)
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        self.path = Path(self.directory.name) / "original.json"

    def test_unicode_abi_and_full_snapshot_round_trip(self):
        display.validate_abi()
        value = display.DevMode.from_buffer_copy(mode(1920, 1080))
        value.position_x, value.orientation, value.frequency = -100, 2, 59
        raw = bytes(value)
        self.assertEqual(len(raw), 220)
        self.assertEqual(display.mode_identity(base64.b64decode(base64.b64encode(raw))),
                         display.mode_identity(raw))
        self.assertEqual(display.DevMode.fields.offset, 72)
        self.assertEqual(display.DevMode.bits.offset, 168)
        self.assertEqual(ct.sizeof(display.DisplayDevice), 840)

    def test_native_boundary_uses_only_test_and_nonpersistent_apply_flags(self):
        calls = []
        def change(device, pointer, window, flags, extra):
            raw = bytes(ct.cast(pointer, ct.POINTER(display.DevMode)).contents)
            calls.append((flags, raw))
            return 0
        backend = display.WindowsDisplay.__new__(display.WindowsDisplay)
        backend.api = SimpleNamespace(ChangeDisplaySettingsExW=change)
        raw = mode(1920, 1080)
        self.assertTrue(backend.test("device", raw))
        backend.apply("device", raw)
        self.assertEqual(calls, [(2, raw), (0, raw)])
        backend.api.ChangeDisplaySettingsExW = lambda *args: 1  # restart required
        with self.assertRaisesRegex(RuntimeError, "code 1"):
            backend.apply("device", raw)

    def test_enumeration_uses_full_unicode_ex_abi_and_monitor_compatible_modes(self):
        calls = []
        def enum(device, index, pointer, flags):
            value = ct.cast(pointer, ct.POINTER(display.DevMode)).contents
            calls.append((device, index, flags, value.size, value.driver_extra))
            value.width, value.height, value.bits = 1920, 1080, 32
            return 1
        backend = display.WindowsDisplay.__new__(display.WindowsDisplay)
        backend.api = SimpleNamespace(EnumDisplaySettingsExW=enum)
        self.assertEqual(display.mode_identity(backend.current("device"))[:3], (1920, 1080, 32))
        self.assertEqual(calls, [("device", 0xFFFFFFFF, 0, 220, 0)])
        def malformed(device, index, pointer, flags):
            value = ct.cast(pointer, ct.POINTER(display.DevMode)).contents
            value.size = 188
            return 1
        backend.api.EnumDisplaySettingsExW = malformed
        with self.assertRaisesRegex(ValueError, "size=188, driver_extra=0, buffer=220"):
            backend.current("device")
        backend.api.EnumDisplaySettingsExW = lambda *args: 0
        self.assertIsNone(backend.read("device", 17))

    def test_blacksmith_hook_local_id_is_not_required_for_bound_ephemeral_job(self):
        env = {"GITHUB_ACTIONS": "true", "RUNNER_OS": "Windows",
               "RUNNER_ENVIRONMENT": "self-hosted",
               "RUNNER_NAME": "blacksmith-4vcpu-windows-2025-2tp7toro53b5ptch",
               "BLACKSMITH_RUNNER_MESSAGE_WAIT_MS": "678",
               "BLACKSMITH_RUNNER_ACQUIRE_JOB_MS": "999",
               "GITHUB_REPO_NAME": "AgentWorkforce/relay-app",
               "GITHUB_REPOSITORY": "AgentWorkforce/relay-app"}
        display.check_context(env, "win32", True)
        for replacement in [{"RUNNER_NAME": "persistent-windows"},
                            {"BLACKSMITH_RUNNER_ACQUIRE_JOB_MS": ""},
                            {"GITHUB_REPO_NAME": "other/repo"},
                            {"GITHUB_REPOSITORY": ""},
                            {"RUNNER_NAME": "blacksmith-4vcpu-ubuntu-2404-job"}]:
            with self.subTest(replacement=replacement):
                with self.assertRaisesRegex(RuntimeError, "non-ephemeral"):
                    display.check_context({**env, **replacement}, "win32", True)

    def test_private_driver_bytes_and_truncation_are_refused(self):
        for raw in [mode(1920, 1080, extra=4), bytes(219), bytes(221)]:
            with self.assertRaises(ValueError):
                display.decode_mode(raw)

    def test_unknown_persistent_or_non_windows_host_refused(self):
        env = {"GITHUB_ACTIONS": "true", "RUNNER_OS": "Windows"}
        with self.assertRaisesRegex(RuntimeError, "non-ephemeral"):
            display.check_context(env, "win32", True)
        with self.assertRaisesRegex(RuntimeError, "Windows Actions"):
            display.check_context(env, "darwin", True)
        display.check_context({**env, "RUNNER_ENVIRONMENT": "github-hosted"}, "win32", True)
        display.check_context({**env, "RUNNER_NAME": "blacksmith-4vcpu-windows-2025-fixture01", "BLACKSMITH_CHECK_RUN_ID": "123"}, "win32", True)
        # Restoration remains possible if provider metadata disappears.
        display.check_context(env, "win32", False)

    def test_cli_refuses_before_constructing_any_native_api(self):
        with mock.patch.object(display, "WindowsDisplay") as native, \
                mock.patch.object(display.sys, "platform", "darwin"), \
                mock.patch.object(display.sys, "argv", ["helper", "prepare", "--state", str(self.path)]), \
                mock.patch.dict(display.os.environ, {"GITHUB_ACTIONS": "true", "RUNNER_OS": "Windows"}):
            with self.assertRaisesRegex(RuntimeError, "Windows Actions"):
                display.main()
            native.assert_not_called()

    def test_workflow_prepares_and_always_restores_around_existing_native_suite(self):
        workflow = (Path(__file__).resolve().parent.parent / ".github/workflows/desktop-ci.yml").read_text()
        windows = workflow.split("  windows-tests:", 1)[1].split("  linux-package:", 1)[0]
        prepare = windows.index("name: Prepare the Windows GUI test display")
        suite = windows.index("name: Test the app's window")
        restore = windows.index("name: Restore the Windows GUI test display")
        self.assertLess(prepare, suite)
        self.assertLess(suite, restore)
        self.assertIn("--test linux_app_gtk", windows[suite:restore])
        self.assertIn("if: always()", windows[restore:].split("- name:", 1)[0])
        self.assertIn("windows_test_display.py restore", windows[restore:])
        setup = windows.index("name: Set up Python for Windows GUI display tooling")
        self.assertLess(setup, prepare)
        self.assertIn("actions/setup-python@", windows[setup:prepare])
        self.assertIn("architecture: ${{ matrix.arch }}", windows[setup:prepare])
        for start in [prepare, suite]:
            step = windows[start:].split("- name:", 1)[0]
            self.assertNotIn("continue-on-error", step)

    def test_state_must_stay_under_runner_temp(self):
        env = {"RUNNER_TEMP": self.directory.name}
        self.assertEqual(display.checked_path(self.path, env), self.path.resolve())
        with self.assertRaises(RuntimeError):
            display.checked_path(self.path.parent.parent / "outside", env)

    def test_success_tests_supported_mode_before_apply_and_restores_original(self):
        fake = FakeDisplay()
        display.prepare(fake, self.path, "run")
        self.assertEqual(fake.active, mode(1920, 1080))
        self.assertEqual(fake.calls[:2], [("test", fake.active), ("apply", fake.active)])
        saved = json.loads(self.path.read_text())
        self.assertEqual(base64.b64decode(saved["original"]), fake.original)
        display.restore(fake, self.path, "run")
        self.assertEqual(fake.active, fake.original)
        self.assertTrue(json.loads(self.path.read_text())["restored"])

    def test_final_measurement_refusal_still_fails_and_restores(self):
        fake = FakeDisplay()
        fake.original = fake.active = mode(1920, 1080)
        enough = fake.measure()
        insufficient = replace(enough, work_width=1024, work_height=720)
        with mock.patch.object(fake, "measure", side_effect=[enough, insufficient]):
            with self.assertRaisesRegex(RuntimeError, "Logical work area"):
                display.prepare(fake, self.path, "run")
        self.assertEqual(fake.active, fake.original)
        self.assertTrue(json.loads(self.path.read_text())["restored"])

    def test_restore_without_snapshot_never_constructs_native_api(self):
        env = {"GITHUB_ACTIONS": "true", "RUNNER_OS": "Windows",
               "RUNNER_TEMP": self.directory.name}
        with mock.patch.object(display, "WindowsDisplay") as native, \
                mock.patch.object(display.sys, "platform", "win32"), \
                mock.patch.object(display.sys, "argv", ["helper", "restore", "--state", str(self.path)]), \
                mock.patch.dict(display.os.environ, env, clear=True):
            display.main()
            native.assert_not_called()
        self.assertFalse(self.path.exists())

    def test_restore_replaces_a_stale_interrupted_save(self):
        fake = FakeDisplay()
        display.prepare(fake, self.path, "run")
        temporary = self.path.with_name(self.path.name + ".tmp")
        temporary.write_text("incomplete earlier save", encoding="utf-8")
        display.restore(fake, self.path, "run")
        self.assertEqual(fake.active, fake.original)
        self.assertTrue(json.loads(self.path.read_text())["restored"])
        self.assertFalse(temporary.exists())

    def test_already_suitable_display_is_not_changed_and_cleanup_is_idempotent(self):
        fake = FakeDisplay()
        fake.original = fake.active = mode(1920, 1080)
        display.prepare(fake, self.path, "run")
        display.restore(fake, self.path, "run")
        display.restore(fake, self.path, "run")
        self.assertEqual(fake.calls, [])

    def test_post_change_scale_refusal_restores_when_no_larger_mode_exists(self):
        fake = FakeDisplay([mode(1920, 1080)])
        fake.scale_after[1920] = 144
        with self.assertRaisesRegex(RuntimeError, "No suitable"):
            display.prepare(fake, self.path, "run")
        self.assertEqual(fake.active, fake.original)
        self.assertTrue(json.loads(self.path.read_text())["restored"])

    def test_physical_1080p_at_150_percent_is_not_logically_sufficient(self):
        fake = FakeDisplay([mode(1920, 1080), mode(2560, 1440)], dpi=144)
        display.prepare(fake, self.path, "run")
        self.assertEqual(fake.active, mode(2560, 1440))
        self.assertNotIn(("test", mode(1920, 1080)), fake.calls)
        display.restore(fake, self.path, "run")

    def test_scale_change_tries_only_larger_supported_mode(self):
        fake = FakeDisplay([mode(1920, 1080), mode(2560, 1440)])
        fake.scale_after[1920] = 144
        display.prepare(fake, self.path, "run")
        self.assertEqual(fake.active, mode(2560, 1440))
        self.assertEqual([raw for call, raw in fake.calls if call == "apply"],
                         [mode(1920, 1080), fake.original, mode(2560, 1440)])

    def test_unsupported_or_test_refused_modes_fail_without_change(self):
        for fake in [FakeDisplay([mode(1280, 800)]), FakeDisplay([mode(1920, 1080, bits=16)])]:
            with self.subTest(modes=fake.advertised):
                path = self.path.with_name(str(len(fake.advertised)) + str(display.decode_mode(fake.advertised[0]).bits))
                with self.assertRaisesRegex(RuntimeError, "No suitable"):
                    display.prepare(fake, path, "run")
                self.assertEqual(fake.active, fake.original)
                self.assertFalse(any(call == "apply" for call, _ in fake.calls))
        fake = FakeDisplay()
        fake.reject.update(fake.advertised)
        with self.assertRaisesRegex(RuntimeError, "No suitable"):
            display.prepare(fake, self.path, "run")
        self.assertEqual(fake.active, fake.original)

    def test_partial_apply_failure_restores_before_propagating(self):
        fake = FakeDisplay()
        fake.fail_apply = mode(1920, 1080)
        with self.assertRaisesRegex(RuntimeError, "partial change"):
            display.prepare(fake, self.path, "run")
        self.assertEqual(fake.active, fake.original)
        self.assertTrue(json.loads(self.path.read_text())["restored"])

    def test_readback_mismatch_fails_and_cleanup_restores(self):
        fake = FakeDisplay()
        fake.readback_wrong = True
        with self.assertRaisesRegex(RuntimeError, "readback"):
            display.prepare(fake, self.path, "run")
        self.assertEqual(fake.active, fake.original)

    def test_restore_failure_is_loud_and_snapshot_survives(self):
        fake = FakeDisplay()
        display.prepare(fake, self.path, "run")
        fake.fail_restore = True
        with self.assertRaisesRegex(RuntimeError, "restore refused"):
            display.restore(fake, self.path, "run")
        self.assertFalse(json.loads(self.path.read_text())["restored"])

    def test_snapshot_identity_changes_with_attempt_and_runner(self):
        env = {"GITHUB_RUN_ID": "123", "GITHUB_RUN_ATTEMPT": "1", "RUNNER_NAME": "one"}
        key = display.run_key(env)
        self.assertNotEqual(key, display.run_key({**env, "GITHUB_RUN_ATTEMPT": "2"}))
        self.assertNotEqual(key, display.run_key({**env, "RUNNER_NAME": "two"}))
        with self.assertRaisesRegex(RuntimeError, "identity"):
            display.run_key({})

    def test_foreign_snapshot_or_existing_snapshot_is_not_overwritten(self):
        fake = FakeDisplay()
        display.prepare(fake, self.path, "run")
        original = self.path.read_bytes()
        with self.assertRaisesRegex(RuntimeError, "overwrite"):
            display.prepare(fake, self.path, "run")
        with self.assertRaisesRegex(RuntimeError, "another run"):
            display.restore(fake, self.path, "other")
        self.assertEqual(self.path.read_bytes(), original)

    def test_work_area_must_include_native_frame_and_logical_margin(self):
        enough = display.Measurement(1920, 1080, 1920, 1032, 96, 8, 8, 23, 4)
        self.assertTrue(enough.fits())
        self.assertFalse(replace(enough, dpi=144).fits())
        self.assertFalse(replace(enough, work_width=1280, work_height=800).fits())


if __name__ == "__main__":
    unittest.main()
