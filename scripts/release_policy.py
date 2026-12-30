"""Authorize one Desktop publication boundary from the trusted tools checkout."""
import argparse
import json
import os
from pathlib import Path
import re
import subprocess

ROOT = Path(__file__).resolve().parents[1]


def valid_id(value):
    return (isinstance(value, str) and re.fullmatch("[1-9][0-9]{0,15}", value)
            and int(value) <= 9007199254740991)


def check_exclusions(raw, run_id):
    entries = json.loads(raw)
    if (not valid_id(run_id) or not isinstance(entries, list)
            or not all(map(valid_id, entries)) or len(set(entries)) != len(entries)):
        raise ValueError("invalid candidate ID or exclusion list")
    if run_id in entries:
        raise ValueError("excluded candidate producer")


def stable_guard(root, source):
    # Execute only the trusted checkout's function, never a producer script.
    # Refuse incomplete release ranges, including older shallow workflows.
    env = dict(os.environ, GIT_NO_REPLACE_OBJECTS="1")
    if subprocess.check_output(["git", "rev-parse", "--is-shallow-repository"],
                               cwd=root, env=env).strip() != b"false":
        raise ValueError("stable publication requires full history")
    subprocess.run(["git", "cat-file", "-e", source + "^{commit}"], cwd=root, env=env, check=True)
    guard = re.search(r"^beta_guard\(\) \{\n.*?^\}$",
                      (root / "agent/release.sh").read_text(), re.M | re.S)
    if not guard:
        raise ValueError("missing stable declaration guard")
    subprocess.run(["bash", "-ec", 'set -o pipefail\n' + guard[0] + '\nbeta_guard stable "$1"',
                    "release-policy", source], cwd=root, env=env, check=True)


def authorize(args):
    if (not re.fullmatch(r"[\w.-]+/[\w.-]+", args.repository)
            or args.repository != os.environ["GITHUB_REPOSITORY"]
            or not re.fullmatch("[a-f0-9]{40}", args.source_sha)
            or args.channel not in ("stable", "beta")):
        raise ValueError("invalid publication identity")
    if args.channel == "stable":
        stable_guard(ROOT, args.source_sha)
    # Read main last, after the potentially slow history walk. Never read
    # policy from candidate bytes, a local ref, or a prior job's result.
    token = os.environ.get("POLICY_TOKEN") or os.environ["GH_TOKEN"]
    if not token:
        raise ValueError("missing policy reader")
    raw = subprocess.check_output(
        ["gh", "api", "--hostname", "github.com", "-H", "Accept: application/vnd.github.raw+json",
         f"repos/{args.repository}/contents/agent/candidate-exclusions.json?ref=refs/heads/main"],
        env=dict(os.environ, GH_TOKEN=token), timeout=30)
    check_exclusions(raw.decode("utf-8"), args.run_id)
    print(f"Authorized {args.run_id} at {args.source_sha} for {args.channel}", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("repository", "run-id", "source-sha", "channel"):
        parser.add_argument("--" + name, required=True)
    authorize(parser.parse_args())
