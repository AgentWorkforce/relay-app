"""Prefer one disposable mini, then approved ARM test overflow, then hosted."""
from datetime import datetime
import json
import os
import re
import subprocess
import time

REPO = "AgentWorkforce/relay-app"
LABEL = "sf-mini-relay"
BLACKSMITH = "blacksmith-6vcpu-macos-15"
FAST_PATH_TESTS = {"swift": "macOS Swift tests (arm64)", "core": "macOS core tests (arm64)"}
LANES = {"core": "macos_core", "swift": "macos", "package": "macos_package"}


def trusted(env):
    ref = env["GITHUB_REF"]
    if (env["GITHUB_REPOSITORY"] != REPO or
            env["GITHUB_WORKFLOW_REF"] != f"{REPO}/.github/workflows/desktop-ci.yml@{ref}" or
            env["GITHUB_RUN_ATTEMPT"] != "1"):
        return False
    if env["GITHUB_EVENT_NAME"] == "push":
        return ref == "refs/heads/main"
    return (env["GITHUB_EVENT_NAME"] == "workflow_dispatch" and
            ref == "refs/heads/ci/" + env["GITHUB_SHA"][:12] and
            not env["REQUEST_ID"] and env["PROBE_VERSION"] == "0.0.0")


def api(path):
    data = subprocess.check_output(["gh", "api", f"repos/{REPO}/actions/{path}"],
                                   timeout=5, stderr=subprocess.DEVNULL)
    return json.loads(data)


def uncontested(run_id, read):
    # A heartbeat can still be fresh after a different run claimed the VM.
    # On concurrent selection or an incomplete view, prefer hosted capacity.
    # GitHub can report a workflow as queued while some of its jobs run.
    active = set()
    for status in ("queued", "in_progress"):
        runs = read(f"workflows/desktop-ci.yml/runs?status={status}&per_page=5")
        if runs["total_count"] != len(runs["workflow_runs"]):
            return False
        active.update(str(run["id"]) for run in runs["workflow_runs"])
    if run_id not in active or len(active) > 5:
        return False
    for other in sorted(active - {run_id}):
        result = read(f"runs/{other}/jobs?per_page=100")
        jobs = result["jobs"]
        if result["total_count"] != len(jobs) or not any(
                j["name"] == "Changed components" and j["status"] == "completed" for j in jobs):
            return False
        if any(LABEL in j["labels"] and j["status"] != "completed" for j in jobs):
            return False
    return True


def choose(env, rows, read=api, clock=time.time):
    lanes = env.get("MINI_LANES", "").split(",")
    if not all(re.fullmatch(r"(core|swift|package)-(arm64|x64)", item) for item in lanes):
        return None
    idle = env.get("IDLE_AT", "")
    if not trusted(env) or not re.fullmatch(r"[1-9][0-9]{9}", idle):
        return None
    if not 0 <= clock() - int(idle) < 120:
        return None
    selection = json.loads(env["SELECTION_JSON"])
    for item in lanes:
        lane, arch = item.split("-")
        if selection[LANES[lane]] != "true" or (lane == "package" and env["SKIP_PACKAGES"] == "true"):
            continue
        if arch == "x64" and env["GITHUB_EVENT_NAME"] == "push":
            continue  # Keep main's Intel execution native.
        if env.get("CHECKS_" + arch.upper()) != LABEL or not any(r["arch"] == arch for r in rows):
            continue
        if uncontested(env["GITHUB_RUN_ID"], read) and 0 <= clock() - int(idle) < 120:
            return lane, arch
        break
    return None


def overflow(env, rows, choice, read, clock):
    # Require a recent successful fast-path test on this exact provider.
    # A healthy run is evidence of service, not a capacity reservation.
    enabled = set(env.get("BLACKSMITH_LANES", "").split(","))
    if not enabled.issubset({"swift-arm64", "core-arm64"}) or not trusted(env):
        return set()
    if not any(row["arch"] == "arm64" and row["runner"] == "macos-15" for row in rows):
        return set()
    selection = json.loads(env["SELECTION_JSON"])
    wanted = {lane for lane in ("swift", "core")
              if lane + "-arm64" in enabled and selection[LANES[lane]] == "true"
              and choice != (lane, "arm64")}
    if not wanted:
        return set()
    runs = read("workflows/fast-path.yml/runs?event=workflow_dispatch&per_page=1")
    if not isinstance(runs["workflow_runs"], list) or not runs["workflow_runs"]:
        return set()
    run = runs["workflow_runs"][0]
    if run["head_repository"]["full_name"] != REPO:
        return set()
    result = read(f"runs/{int(run['id'])}/jobs?per_page=100")
    if len(result["jobs"]) != result["total_count"]:
        return set()
    healthy = set()
    for job in result["jobs"]:
        if (job["labels"] != [BLACKSMITH] or job["conclusion"] != "success"
                or not isinstance(job["runner_name"], str)
                or not job["runner_name"].startswith(BLACKSMITH + "-")):
            continue
        finished = datetime.strptime(job["completed_at"], "%Y-%m-%dT%H:%M:%S%z").timestamp()
        if 0 <= clock() - finished < 86400:
            for lane in wanted:
                if job["name"] == FAST_PATH_TESTS[lane]:
                    healthy.add(lane)
    return healthy


def route(rows, env=os.environ, read=api, clock=time.time):
    try:
        choice = choose(env, rows, read, clock)
    except (KeyError, TypeError, ValueError, OSError, subprocess.SubprocessError):
        print("Mini status unavailable.")
        choice = None
    try:
        paid = overflow(env, rows, choice, read, clock)
    except (KeyError, TypeError, ValueError, OSError, subprocess.SubprocessError):
        print("Blacksmith status unavailable. Using GitHub for overflow.")
        paid = set()
    if choice and not 0 <= clock() - int(env["IDLE_AT"]) < 120:
        choice = None
    for row in rows:
        for lane in LANES:
            runner = row["runner"]
            if choice == (lane, row["arch"]):
                runner = LABEL
            elif row["arch"] == "arm64" and lane in paid and runner == "macos-15":
                runner = BLACKSMITH
                print(f"Requesting fast-path approval for {lane}-arm64")
            row[lane + "_runner"] = runner
    print(f"SF mini selection: {choice or 'none'}")
