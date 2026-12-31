"""Place at most one selected job per fresh mini pool signal.

The fleet publishes an idle timestamp, not a count or a reservation. Stale
or missing capacity sends trusted jobs to the configured overflow provider.
"""
import json
import os
import subprocess
import sys
import time


def actions(path):
    result = subprocess.check_output(
        ["gh", "api", "repos/AgentWorkforce/relay-app/actions/" + path],
        timeout=3, stderr=subprocess.DEVNULL)
    return json.loads(result)


def available(run_id, pool, read):
    """Bound the lookup and prefer overflow if the queue view is incomplete."""
    try:
        active = set()
        desktop = set()
        # A queued workflow can already have running jobs.
        for workflow in ("desktop-ci", "fast-path"):
            for status in ("queued", "in_progress"):
                runs = read(f"workflows/{workflow}.yml/runs?status={status}&per_page=5")
                if runs["total_count"] != len(runs["workflow_runs"]):
                    return False
                ids = {int(run["id"]) for run in runs["workflow_runs"]}
                active.update(ids)
                if workflow == "desktop-ci":
                    desktop.update(ids)
        current = int(run_id)
        if current not in desktop or len(active) > 5:
            return False
        for other in sorted(active - {current}):
            result = read(f"runs/{other}/jobs?per_page=100")
            jobs = result["jobs"]
            if result["total_count"] != len(jobs):
                return False
            if any(job["status"] != "completed" and pool in job["labels"] for job in jobs):
                return False
            # Give earlier runs first choice while their matrix is being built.
            if other in desktop and other < current and not any(
                    job["name"] == "Changed components" and job["status"] == "completed"
                    for job in jobs):
                return False
        return True
    except (KeyError, TypeError, ValueError, OSError, subprocess.SubprocessError):
        return False


def route(rows, env=os.environ, clock=time.time, read=actions):
    for row in rows:
        row["swift_runner"] = row["runner"]

    overflow = env.get("MACOS_OVERFLOW", "")
    if overflow and overflow != "macos-15":
        print("::warning::Unsupported macOS overflow runner. Using static routing.", file=sys.stderr)
    pool = env.get("MACOS_POOL", "")
    if (overflow != "macos-15" or not pool
            or env.get("MACOS_X64_CHECKS") != pool or env.get("INTEL_ONLY") == "true"):
        return

    # A failed-jobs rerun can reuse a previous matrix. Preserve a non-overflow
    # label so runs-on can check the attempt at job dispatch as well.
    for row in rows:
        row["retry_runner"] = pool
    if env.get("GITHUB_RUN_ATTEMPT") != "1":
        for row in rows:
            row.update(runner=pool, swift_runner=pool, core_runner=pool)
        return

    stamp = env.get("MINI_IDLE_AT", "")
    idle = (len(stamp) == 10
            and stamp.isascii() and stamp.isdecimal() and 0 <= clock() - int(stamp) < 120)
    lanes = [("runner", env.get("WANT_PACKAGE") == "true"),
             ("swift_runner", env.get("WANT_SWIFT") == "true"),
             ("core_runner", env.get("WANT_CORE") == "true")]
    if idle and any(selected for _, selected in lanes):
        idle = (available(env.get("GITHUB_RUN_ID"), pool, read)
                and 0 <= clock() - int(stamp) < 120)
    # Prefer x64 packaging on a ready guest. Leave the other jobs parallel.
    for key, selected in lanes:
        for row in reversed(rows):
            use_mini = selected and idle
            row[key] = pool if use_mini else overflow
            if use_mini:
                idle = False
