#!/usr/bin/env python3
"""Temporary display setup for ephemeral Windows GUI CI; never product code.

USER32 contracts: learn.microsoft.com/windows/win32/api/{wingdi/ns-wingdi-devmodew,
winuser/nf-winuser-enumdisplaysettingsexw,winuser/nf-winuser-changedisplaysettingsexw}.
No registry flags, mode injection, driver install or external dependencies.
"""
import argparse
import base64
import ctypes as ct
from dataclasses import asdict, dataclass
import json
import math
import os
import re
from pathlib import Path
import sys

U16, U32, I16, I32 = ct.c_uint16, ct.c_uint32, ct.c_int16, ct.c_int32


class DevMode(ct.Structure):
    # WCHAR is explicitly UTF-16, including in ABI tests on non-Windows hosts.
    _fields_ = [
        ("device_name", U16 * 32), ("spec_version", U16), ("driver_version", U16),
        ("size", U16), ("driver_extra", U16), ("fields", U32),
        # The display arm of DEVMODEW's 16-byte printer/display union.
        ("position_x", I32), ("position_y", I32), ("orientation", U32), ("fixed_output", U32),
        ("color", I16), ("duplex", I16), ("y_resolution", I16), ("tt_option", I16),
        ("collate", I16), ("form_name", U16 * 32), ("log_pixels", U16),
        ("bits", U32), ("width", U32), ("height", U32), ("flags", U32), ("frequency", U32),
        ("icm_method", U32), ("icm_intent", U32), ("media_type", U32), ("dither_type", U32),
        ("reserved1", U32), ("reserved2", U32), ("panning_width", U32), ("panning_height", U32),
    ]


class DisplayDevice(ct.Structure):
    _fields_ = [("size", U32), ("name", U16 * 32), ("description", U16 * 128),
                ("flags", U32), ("device_id", U16 * 128), ("device_key", U16 * 128)]


class Rect(ct.Structure):
    _fields_ = [("left", I32), ("top", I32), ("right", I32), ("bottom", I32)]


class MonitorInfo(ct.Structure):
    _fields_ = [("size", U32), ("monitor", Rect), ("work", Rect), ("flags", U32)]


def validate_abi():
    if (ct.sizeof(DevMode), DevMode.size.offset, DevMode.width.offset,
            DevMode.height.offset, ct.sizeof(DisplayDevice), ct.sizeof(MonitorInfo)) != (220, 68, 172, 176, 840, 40):
        raise RuntimeError("Unexpected USER32 Unicode ABI; refusing display operations")


def decode_mode(raw):
    if len(raw) != 220:
        raise ValueError("Invalid saved DEVMODEW length")
    mode = DevMode.from_buffer_copy(raw)
    if mode.size != 220 or mode.driver_extra != 0:
        raise ValueError(f"Unsupported DEVMODEW header: size={mode.size}, driver_extra={mode.driver_extra}, buffer={len(raw)}")
    return mode


def mode_identity(raw):
    mode = decode_mode(raw)
    return tuple(getattr(mode, name) for name in (
        "width", "height", "bits", "frequency", "flags", "orientation", "fixed_output",
        "position_x", "position_y", "panning_width", "panning_height"))


@dataclass(frozen=True)
class Measurement:
    width: int
    height: int
    work_width: int
    work_height: int
    dpi: int
    frame_x: int
    frame_y: int
    caption: int
    padding: int

    def required(self):
        scale = self.dpi / 96
        # Native frame/caption plus 32 logical pixels of extra margin.
        return (math.ceil((1280 + 32) * scale) + 2 * (self.frame_x + self.padding),
                math.ceil((800 + 32) * scale) + 2 * (self.frame_y + self.padding) + self.caption)

    def fits(self):
        # 1440x900 is the CI fixture's logical workspace contract, not the
        # product's window minimum. It deliberately exceeds required() so
        # the GTK monitor preflight and the exact 1280-client/1008-table
        # allocation tests have the same floor across native DPI/backends.
        # A runner unable to advertise this workspace must fail the lane;
        # shrinking or skipping the fixture would hide a missing regression.
        width, height = self.required()
        return (self.dpi >= 96 and self.work_width >= width and self.work_height >= height
                and self.work_width * 96 // self.dpi >= 1440
                and self.work_height * 96 // self.dpi >= 900)

    def report(self):
        return {**asdict(self), "logical_work_width": self.work_width * 96 // self.dpi,
                "logical_work_height": self.work_height * 96 // self.dpi,
                "required_outer_pixels": self.required(), "suitable": self.fits()}


class WindowsDisplay:
    def __init__(self):
        validate_abi()
        self.api = ct.WinDLL("user32", use_last_error=True)
        signatures = {
            "EnumDisplayDevicesW": ([ct.c_wchar_p, U32, ct.POINTER(DisplayDevice), U32], I32),
            "EnumDisplaySettingsExW": ([ct.c_wchar_p, U32, ct.POINTER(DevMode), U32], I32),
            "ChangeDisplaySettingsExW": ([ct.c_wchar_p, ct.POINTER(DevMode), ct.c_void_p, U32, ct.c_void_p], I32),
            "SetThreadDpiAwarenessContext": ([ct.c_void_p], ct.c_void_p),
            "CreateWindowExW": ([U32, ct.c_wchar_p, ct.c_wchar_p, U32, I32, I32, I32, I32,
                                  ct.c_void_p, ct.c_void_p, ct.c_void_p, ct.c_void_p], ct.c_void_p),
            "DestroyWindow": ([ct.c_void_p], I32), "GetDpiForWindow": ([ct.c_void_p], U32),
            "MonitorFromWindow": ([ct.c_void_p, U32], ct.c_void_p),
            "GetMonitorInfoW": ([ct.c_void_p, ct.POINTER(MonitorInfo)], I32),
            "GetSystemMetricsForDpi": ([I32, U32], I32),
        }
        for name, (args, result) in signatures.items():
            function = getattr(self.api, name)
            function.argtypes, function.restype = args, result

    def primary(self):
        for index in range(64):
            device = DisplayDevice(size=ct.sizeof(DisplayDevice))
            if not self.api.EnumDisplayDevicesW(None, index, ct.byref(device), 0):
                break
            if device.flags & 5 == 5:  # ATTACHED_TO_DESKTOP | PRIMARY_DEVICE
                return bytes(device.name).decode("utf-16-le").split("\0", 1)[0]
        raise RuntimeError("No attached primary display")

    def read(self, device, index=0xFFFFFFFF):
        mode = DevMode(size=ct.sizeof(DevMode))
        # The legacy EnumDisplaySettingsW wrapper can return its older
        # public structure size. Ex preserves the full caller-sized ABI.
        # Flags zero: only monitor-compatible, current-orientation modes.
        if not self.api.EnumDisplaySettingsExW(device, index, ct.byref(mode), 0):
            return None
        decode_mode(bytes(mode))
        return bytes(mode)

    def current(self, device):
        mode = self.read(device)
        if mode is None:
            raise RuntimeError("Cannot read current display mode")
        return mode

    def modes(self, device):
        for index in range(4096):
            mode = self.read(device, index)
            if mode is None:
                return
            yield mode
        raise RuntimeError("Display mode enumeration exceeded its bound")

    def test(self, device, raw):
        return self.api.ChangeDisplaySettingsExW(device, ct.byref(decode_mode(raw)), None, 2, None) == 0

    def apply(self, device, raw):
        # Flags ZERO: dynamic mode only, never CDS_UPDATEREGISTRY/GLOBAL/NORESET.
        result = self.api.ChangeDisplaySettingsExW(device, ct.byref(decode_mode(raw)), None, 0, None)
        if result != 0:
            raise RuntimeError(f"Dynamic display change refused with code {result}")

    def measure(self):
        previous = self.api.SetThreadDpiAwarenessContext(ct.c_void_p(-4))  # PER_MONITOR_AWARE_V2
        if not previous:
            raise RuntimeError("Cannot measure an unvirtualized display/DPI")
        window = None
        try:
            # Built-in STATIC class, no WS_VISIBLE: never presents a probe window.
            window = self.api.CreateWindowExW(0, "STATIC", "Agent Relay CI display probe",
                                               0x80000000, 0, 0, 1, 1, None, None, None, None)
            if not window:
                raise RuntimeError("Cannot create the hidden DPI probe")
            dpi = self.api.GetDpiForWindow(window)
            info = MonitorInfo(size=ct.sizeof(MonitorInfo))
            monitor = self.api.MonitorFromWindow(window, 1)
            if not dpi or not self.api.GetMonitorInfoW(monitor, ct.byref(info)) or not info.flags & 1:
                raise RuntimeError("Cannot measure the primary display work area")
            metric = lambda index: self.api.GetSystemMetricsForDpi(index, dpi)
            if dpi < 96 or min(metric(32), metric(33), metric(4)) <= 0 or metric(92) < 0:
                raise RuntimeError("Cannot verify native frame metrics/DPI")
            return Measurement(info.monitor.right - info.monitor.left, info.monitor.bottom - info.monitor.top,
                               info.work.right - info.work.left, info.work.bottom - info.work.top,
                               dpi, metric(32), metric(33), metric(4), metric(92))
        finally:
            try:
                if window and not self.api.DestroyWindow(window):
                    raise RuntimeError("Could not destroy hidden DPI probe")
            finally:
                if not self.api.SetThreadDpiAwarenessContext(previous):
                    raise RuntimeError("Could not restore thread DPI context")


def check_context(environment, platform, preparing):
    if platform != "win32" or environment.get("GITHUB_ACTIONS") != "true" or environment.get("RUNNER_OS") != "Windows":
        raise RuntimeError("Display helper is restricted to Windows Actions CI")
    # Blacksmith's check-run id belongs to its setup hook's environment,
    # not later steps. Its per-job Windows runner name, boot measurements
    # and matching repository binding persist in the job itself. Restrict
    # the fallback to that exact provider family, never arbitrary self-hosted.
    blacksmith = bool(re.fullmatch(r"blacksmith-(?:2|4|8|16|32)vcpu-windows-2025-[a-z0-9]+",
                                  environment.get("RUNNER_NAME", "")))
    boot = all(environment.get(key, "").isdigit() for key in (
        "BLACKSMITH_RUNNER_MESSAGE_WAIT_MS", "BLACKSMITH_RUNNER_ACQUIRE_JOB_MS"))
    repository = environment.get("GITHUB_REPOSITORY", "")
    bound = bool(repository and environment.get("GITHUB_REPO_NAME") == repository)
    ephemeral = (environment.get("RUNNER_ENVIRONMENT") == "github-hosted" or
                 (blacksmith and (environment.get("BLACKSMITH_CHECK_RUN_ID", "").isdigit()
                                  or (boot and bound))))
    if preparing and not ephemeral:
        raise RuntimeError("Refusing display changes on an unrecognized/non-ephemeral runner")


def checked_path(path, environment):
    root = Path(environment["RUNNER_TEMP"]).resolve(strict=True)
    path = Path(path).resolve()
    if not path.is_relative_to(root) or path == root:
        raise RuntimeError("Display snapshot must stay under RUNNER_TEMP")
    return path


def write_state(path, state):
    temporary = path.with_name(path.name + ".tmp")
    # A killed earlier save can leave an incomplete temporary snapshot.
    # Remove only our known temporary name; never follow a stale symlink.
    temporary.unlink(missing_ok=True)
    with temporary.open("x", encoding="utf-8") as output:
        json.dump(state, output)
        output.flush()
        os.fsync(output.fileno())
    temporary.replace(path)


def restore(display, path, run_id):
    state = json.loads(path.read_text(encoding="utf-8"))
    if state["version"] != 1 or state["run_id"] != run_id:
        raise RuntimeError("Display snapshot belongs to another run/version")
    original = base64.b64decode(state["original"], validate=True)
    decode_mode(original)
    device = state["device"]
    if ((state["changed"] and not state["restored"])
            or mode_identity(display.current(device)) != mode_identity(original)):
        display.apply(device, original)
    if mode_identity(display.current(device)) != mode_identity(original):
        raise RuntimeError(f"Original mode did not restore: expected={mode_identity(original)}, actual={mode_identity(display.current(device))}")
    state["restored"] = True
    write_state(path, state)
    print("Original display mode restored and verified", mode_identity(original))


def apply_supported_mode(display, device, original, before, state, path):
    insets = (before.width - before.work_width, before.height - before.work_height)
    required = before.required()
    modes = list(display.modes(device))
    suitable = [raw for raw in modes if decode_mode(raw).bits == 32
                and decode_mode(raw).width - insets[0] >= max(required[0], math.ceil(1440 * before.dpi / 96))
                and decode_mode(raw).height - insets[1] >= max(required[1], math.ceil(900 * before.dpi / 96))]
    suitable.sort(key=lambda raw: (
        (decode_mode(raw).width, decode_mode(raw).height) != (1920, 1080),
        decode_mode(raw).width * decode_mode(raw).height,
        abs(decode_mode(raw).frequency - 60), mode_identity(raw)))
    chosen = None
    last_area = 0
    for candidate in suitable:
        mode = decode_mode(candidate)
        if mode.width * mode.height <= last_area:
            continue
        # A mode may change effective scaling: only larger advertised
        # modes are tried after a measured logical-work-area refusal.
        if (mode.width - insets[0] < max(required[0], math.ceil(1440 * before.dpi / 96))
                or mode.height - insets[1] < max(required[1], math.ceil(900 * before.dpi / 96))):
            continue
        if not display.test(device, candidate):
            continue
        state["changed"] = True
        write_state(path, state)
        display.apply(device, candidate)
        actual = mode_identity(display.current(device))
        if actual != mode_identity(candidate):
            raise RuntimeError(f"Applied mode readback differs: requested={mode_identity(candidate)}, actual={actual}")
        measured = display.measure()
        print("Candidate measured:", json.dumps(measured.report(), sort_keys=True))
        if measured.fits():
            chosen = candidate
            break
        last_area = mode.width * mode.height
        display.apply(device, original)
        if mode_identity(display.current(device)) != mode_identity(original):
            raise RuntimeError("Original mode did not restore between candidates")
        before = measured
        insets = (measured.width - measured.work_width, measured.height - measured.work_height)
        required = measured.required()
    if chosen is None:
        raise RuntimeError(f"No suitable supported/CDS_TEST-approved mode; advertised={[mode_identity(raw) for raw in modes]}")

def prepare(display, path, run_id):
    if path.exists():
        raise RuntimeError("Refusing to overwrite an existing display snapshot")
    device = display.primary()
    original, before = display.current(device), display.measure()
    state = {"version": 1, "run_id": run_id, "device": device,
             "original": base64.b64encode(original).decode("ascii"), "changed": False, "restored": False}
    # Durable original snapshot BEFORE any display change, including partial failure.
    with path.open("x", encoding="utf-8") as output:
        json.dump(state, output)
        output.flush()
        os.fsync(output.fileno())
    print("Display before:", json.dumps(before.report(), sort_keys=True))
    try:
        if not before.fits():
            apply_supported_mode(display, device, original, before, state, path)
        after = display.measure()
        print("Display ready:", json.dumps(after.report(), sort_keys=True))
        if not after.fits():
            raise RuntimeError("Logical work area cannot contain 1280x800 plus native frame/margin")
    except BaseException:
        restore(display, path, run_id)
        raise


def run_key(environment):
    keys = ("GITHUB_RUN_ID", "GITHUB_RUN_ATTEMPT", "RUNNER_NAME")
    if any(not environment.get(key) for key in keys):
        raise RuntimeError("Missing run/attempt/runner identity for display snapshot")
    return "|".join(environment[key] for key in keys)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("operation", choices=["prepare", "restore"])
    parser.add_argument("--state", required=True)
    args = parser.parse_args()
    check_context(os.environ, sys.platform, args.operation == "prepare")
    path = checked_path(args.state, os.environ)
    if args.operation == "restore" and not path.exists():
        print("No display change was prepared")
        return
    identity = run_key(os.environ)
    display = WindowsDisplay()
    if args.operation == "prepare":
        prepare(display, path, identity)
    else:
        restore(display, path, identity)


if __name__ == "__main__":
    main()
