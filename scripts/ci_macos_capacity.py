"""Place at most one selected job per fresh mini pool signal.

The fleet publishes an idle timestamp, not a count or a reservation. Stale
or missing capacity sends trusted jobs to the configured overflow provider.
"""
import os
import time


def route(rows, env=os.environ, clock=time.time):
    for row in rows:
        row["swift_runner"] = row["runner"]

    overflow = env.get("MACOS_OVERFLOW", "")
    pool = env.get("MACOS_POOL", "")
    if (overflow != "blacksmith-6vcpu-macos-15" or not pool
            or env.get("MACOS_X64_CHECKS") != pool or env.get("INTEL_ONLY") == "true"):
        return

    stamp = env.get("MINI_IDLE_AT", "")
    idle = (env.get("GITHUB_RUN_ATTEMPT") == "1" and len(stamp) == 10
            and stamp.isascii() and stamp.isdecimal() and 0 <= clock() - int(stamp) < 120)
    lanes = [("runner", env.get("WANT_PACKAGE") == "true"),
             ("swift_runner", env.get("WANT_SWIFT") == "true"),
             ("core_runner", env.get("WANT_CORE") == "true")]
    # Prefer x64 packaging on a ready guest. Leave the other jobs parallel.
    for key, selected in lanes:
        for row in reversed(rows):
            use_mini = selected and idle
            row[key] = pool if use_mini else overflow
            if use_mini:
                idle = False
