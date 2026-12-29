"""Bound direct Desktop CI's Linux checks by fresh idle capacity."""
import os
import re
import time

from ci_macos_capacity import actions, available


def route_linux(env=os.environ, clock=time.time, read=actions):
    pool = env.get("LINUX_POOL")
    if not pool or env.get("LINUX_DIRECT") != "true":
        return

    # Tests and packaging share one runner label, so place them together.
    gtk = sum(env.get(key) == "true" for key in ("WANT_GTK", "WANT_GTK_PACKAGE"))
    lanes = [
        ("LINUX_2204_RUNNER", gtk, "ubuntu-22.04"),
        ("LINUX_RUNNER", int(env.get("WANT_LINUX_CORE") == "true"), "ubuntu-latest"),
        ("LINUX_CHECKS_RUNNER", int(env.get("WANT_PROBE") == "true"), "ubuntu-latest"),
    ]
    selected = [(key, cost, hosted) for key, cost, hosted in lanes
                if cost and env.get(key) == pool]
    if not selected:
        return

    slots = 0
    match = re.fullmatch(r"([0-9]{10}):([1-3])", env.get("LINUX_IDLE", ""))
    if match:
        stamp, count = map(int, match.groups())
        # The reporter can't see a pending assignment yet. Check other runs
        # too, and expire the signal even if the lookup itself was slow.
        if (0 <= clock() - stamp < 120
                and available(env.get("GITHUB_RUN_ID"), pool, read)
                and 0 <= clock() - stamp < 120):
            slots = count
    for key, cost, hosted in selected:
        if slots >= cost:
            slots -= cost
        else:
            env[key] = hosted
