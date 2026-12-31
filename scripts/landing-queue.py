#!/usr/bin/env python3
"""Serial maintainer queue. Prepare and check one squash. Never write main."""
import argparse
from collections import Counter
import fcntl
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile
import time

STATE = Path.home() / "state/relay-app-landing"
REVIEW = "/opt/agent-host/review.sh"
LOG = "CHANGELOG.md"


def require(ok, reason):
    if not ok:
        raise ValueError(reason)


def git(*args, data=None, env=None):
    return subprocess.check_output(["git", "--no-replace-objects", *args],
                                   input=data, text=True, env=env).rstrip("\n")


def sha(value):
    require(re.fullmatch("[0-9a-f]{40}", value), "expected a full SHA")
    return value


def fetch(branch):
    ref = "refs/landing-queue/sources/" + branch
    git("fetch", "-q", "--no-tags", "--no-write-fetch-head", "origin",
        "+refs/heads/" + branch + ":" + ref)
    return sha(git("rev-parse", ref + "^{commit}"))


def pins(item):
    head = fetch(item["branch"])
    require(head == item["head"], "review branch changed, recheck review scope")
    main = fetch("main")
    require(head != item["base"], "empty review branch")
    require(git("merge-base", "--all", main, head) == item["base"],
            "review base changed or ambiguous")
    require(not git("diff", "--name-only", item["base"], head, "--", "flows"),
            "flow changes require separate admission")
    return main


def declarations(text):
    trailers = git("interpret-trailers", "--parse", "--no-divider", data=text)
    result = set()
    for line in trailers.split("\n"):
        name, _, value = line.partition(":")
        name, value = name.lower(), value.strip(" ")
        if name in ("stable", "beta-only", "beta-graduated", "co-authored-by"):
            if name == "stable" and value.lower() == "yes":
                value = "yes"
            result.add((name, value))
    return result


def bullets(text):
    return Counter(line for line in text.split("\n") if re.match(r"^[-*] \S", line))


def compose_notes(base, head, main):
    """Only independent, new single-line bullets. Keep main's released bytes."""
    def split(text):
        lines = text.splitlines(keepends=True)
        require(lines.count("## Unreleased\n") == 1, "ambiguous Unreleased heading")
        start = lines.index("## Unreleased\n") + 1
        end = next((i for i in range(start, len(lines)) if lines[i].startswith("## ")), len(lines))
        return lines[:start], lines[start:end], lines[end:]

    before, old, after = split(base)
    prefix, new, suffix = split(head)
    require((prefix, suffix) == (before, after), "non-Unreleased edits")
    added = [line for line in new if line.strip() and line not in old]
    require(added and len(added) == len(set(added)) and
            all(re.match(r"^[-*] \S", line) and line.endswith("\n") and
                line not in main.splitlines(keepends=True) for line in added),
            "missing, duplicate or multiline note")
    require([x for x in new if x.strip() and x not in added] == [x for x in old if x.strip()],
            "existing notes edited or reordered")
    prefix, body, suffix = split(main)
    spacing = [] if body and not body[0].strip() else ["\n"]
    return "".join(prefix + ["\n"] + added + spacing + body + suffix)


def compose(item, main):
    base, head = item["base"], item["head"]
    require(git("rev-parse", "--is-shallow-repository") == "false", "full history required")
    require(not git("rev-list", "--merges", base + ".." + head),
            "nonlinear review branch requires manual inspection")
    notes = [subprocess.check_output(["git", "--no-replace-objects", "show", f"{rev}:{LOG}"]).decode()
             for rev in (base, head, main)]
    declared = declarations(item["message"])
    for commit in git("rev-list", base + ".." + head).splitlines():
        require(declarations(git("show", "-s", "--format=%B", commit) + "\n") <= declared,
                "squash would drop a release declaration or co-author")
    merge = subprocess.run(["git", "--no-replace-objects", "merge-tree", "--write-tree",
                            "--name-only", "-z", main, head], stdout=subprocess.PIPE)
    parts = merge.stdout.split(b"\0")
    require(merge.returncode == 0 or
            (merge.returncode == 1 and parts[1:3] == [b"CHANGELOG.md", b""]),
            "merge conflict requires maintainer resolution")
    tree = sha(parts[0].decode())
    proposal = False
    if merge.returncode or (notes[0] != notes[1] and notes[0] != notes[2]):
        for rev in (base, head, main, tree):
            require(git("ls-tree", rev, "--", LOG).startswith("100644 blob "), "unexpected changelog mode")
        text = compose_notes(*notes)
        blob = git("hash-object", "-w", "--stdin", data=text)
        if blob != git("rev-parse", tree + ":" + LOG) or merge.returncode:
            # A resolution always needs its own review. Do not advance the queue.
            proposal = True
            with tempfile.TemporaryDirectory() as tmp:
                env = dict(os.environ, GIT_INDEX_FILE=tmp + "/index")
                git("read-tree", tree, env=env)
                git("update-index", "--cacheinfo", "100644", blob, LOG, env=env)
                tree = git("write-tree", env=env)
    # Compare the actual squash with its parent, including any proposed resolution.
    final_notes = subprocess.check_output(["git", "--no-replace-objects", "show", f"{tree}:{LOG}"]).decode()
    if bullets(final_notes) - bullets(notes[2]):
        require(("stable", "yes") in declared or
                any(name in ("beta-only", "beta-graduated") and re.fullmatch("[a-z0-9-]+", value)
                    for name, value in declared), "new note needs a release declaration")
    require(tree != git("rev-parse", main + "^{tree}"), "empty or already applied")
    name, email, date = git("show", "-s", "--format=%an%x00%ae%x00%aI", head).split("\0")
    env = dict(os.environ, GIT_AUTHOR_NAME=name, GIT_AUTHOR_EMAIL=email, GIT_AUTHOR_DATE=date)
    candidate = sha(git("commit-tree", tree, "-p", main, data=item["message"], env=env))
    return dict(main=main, candidate=candidate, tree=tree, proposal=proposal)


def save(queue):
    with tempfile.NamedTemporaryFile("w", dir=STATE, delete=False) as f:
        json.dump(queue, f, indent=2)
        f.flush()
        os.fsync(f.fileno())
    os.replace(f.name, STATE / "queue.json")
    directory = os.open(STATE, os.O_RDONLY)
    try:
        os.fsync(directory)
    finally:
        os.close(directory)


def gate(candidate):
    # Fetch an exact commit through the existing host admission and CI driver.
    with tempfile.TemporaryDirectory(prefix="landing-") as scratch:
        env = dict(os.environ, TMPDIR=scratch,
                   PATH=str(Path.home() / ".cargo/bin") + ":" + os.environ["PATH"])
        proc = subprocess.run([REVIEW, candidate, "--ci-only", "--final"],
                              stdout=subprocess.PIPE, text=True, env=env, umask=0o022)
    with (STATE / (candidate + ".log")).open("a") as log:
        log.write(proc.stdout)
    if proc.returncode in (4, 75):
        return "deferred"
    require(proc.returncode == 0, "CI failed or refused")
    lines = proc.stdout.splitlines()
    require(lines and lines[-1].startswith(f"head: {candidate}  clone: "), "wrong CI head")
    headers = [x for x in lines if x.startswith("# CI:")]
    require(len(headers) == 1 and re.fullmatch(
        r"# CI: green(, with \d+ step\(s\) failing only under local load)?", headers[0]
    ) and not any(x.startswith("- FAIL ") for x in lines), "missing green report")
    require("- PASS github: Actions" in lines or
            ("Lanes selected: none (always-on checks only)" in lines and
             "GitHub Actions: not needed" in lines), "missing GitHub gate")
    return "checked"


def load():
    path = STATE / "queue.json"
    return json.loads(path.read_text()) if path.exists() else []


def run(queue, lock):
    while queue:
        item = queue[0]
        prev = item.get("candidate")
        if prev and item["state"] == "checked" and git("merge-base", prev, fetch("main")) == prev:
            queue.pop(0)
            save(queue)
            continue
        require(item["state"] not in ("checking", "blocked", "resolution"),
                "held: reconcile prior attempt before retry or withdrawal")
        main = pins(item)
        if main != item.get("main") or item["state"] == "stale":
            item.update(compose(item, main), state="prepared")
            # Keep the object reachable even across aggressive local GC.
            git("update-ref", "refs/landing-queue/candidates/" + item["candidate"], item["candidate"])
            save(queue)
        candidate = item["candidate"]
        require(git("show", "-s", "--format=%P %T", sha(candidate)) == main + " " + item["tree"],
                "candidate parent or tree changed")
        if item["state"] != "checked":
            # Only publish our content-addressed review ref. Never push the
            # source branch, main, tags or a release workflow dispatch.
            ref = "refs/heads/review/queue-" + candidate + "-rebased"
            git("push", "-q", "--no-follow-tags", "--recurse-submodules=no",
                "origin", candidate + ":" + ref)
            if item["proposal"]:
                item["state"] = "resolution"
                save(queue)
                return item
            item["state"] = "checking"
            save(queue)
            # Allow new submissions and holds during a long build. A separate
            # consumer lock stays held. A crash leaves "checking" for reconciliation.
            fcntl.flock(lock, fcntl.LOCK_UN)
            result = "blocked"
            try:
                result = gate(candidate)
            finally:
                fcntl.flock(lock, fcntl.LOCK_EX)
                queue = load()
                retained = bool(queue and queue[0] == item)
                if retained:
                    item = queue[0]
                    item["state"] = result
                    save(queue)
            require(retained, "entry withdrawn during CI, discard result")
        try:
            if pins(item) != main:
                item["state"] = "stale"
                save(queue)
        except Exception:
            item["state"] = "blocked"
            save(queue)
            raise
        return item
    return {"state": "empty"}



def cloud_receipt(state, item):
    """A successful transport or a zero exit on its own is not a review."""
    def read(name):
        return json.loads((state / name).read_text())

    submitted = read("cloud/run.json")
    run_id = submitted["runId"]
    status = read("cloud/status.json")
    run_info = status["run"]
    require(submitted["ok"] is True and isinstance(run_id, str) and run_id.strip()
            and status["ok"] is True and run_info["run_id"] == run_id
            and run_info["status"] == "completed" and run_info["completion_reason"] == "success",
            "unconfirmed Cloud run")
    meta = read("cloud/input/meta.json")
    plan = read("plan/plan.json")
    summary = read("cloud/summary.json")
    depth = plan["depth"]
    require(meta["head"] == meta["ref"] == item["head"] and
            meta["mergeBase"] == plan["change"]["mergeBase"] == item["base"]
            and meta["depth"] == depth == summary["depth"] and depth in ("small", "standard", "deep")
            and summary["lead"] == "claude", "wrong review scope")
    reviewers = summary.get("reviewers")
    absent = summary.get("grokAbsent")
    require(type(absent) is bool and reviewers == {
        "correctness": "claude", "security": "codex",
        "failure-modes": "claude" if absent else "grok",
    }, "missing or inconsistent mixed review")
    expected = ["adversarial-review"] + ([] if depth == "small" else ["context-review"])
    require(plan["flows"] == expected and set(summary["flows"]) == set(expected)
            and not summary["lensesUnavailable"], "incomplete review")
    for name in expected:
        result = summary["flows"][name]
        findings = read(name + "/report.json")["findings"]
        require(isinstance(findings, list) and len(findings) == result["total"]
                and all(f["severity"] in ("minor", "nit") for f in findings),
                "unreconciled verifier findings")
        require(not result.get("failed") and type(result["blocking"]) is int and result["blocking"] == 0
                and type(result["total"]) is int and result["total"] >= 0
                and (state / name / "report.md").read_text().strip(), "missing or blocking findings")
    ready = read("cloud/release-readiness.json")
    require(ready["sourceTree"] == git("rev-parse", item["head"] + "^{tree}")
            and ready["reviewRunId"] == run_id and ready["reviewReported"] is True
            and ready["localCiPassed"] is True and ready["blockerFixesReviewed"] is True
            and type(ready["openBlockers"]) is int and ready["openBlockers"] == 0,
            "unverified review or local CI")
    return run_id


def submit(args):
    """One explicit request, one Cloud attempt, then the existing final gate."""
    head = sha(args.head)
    intent = args.intent.strip()
    require(intent and args.branch.startswith("review/") and not args.branch.startswith("review/queue-"),
            "expected a review branch and intent")
    git("check-ref-format", "refs/heads/" + args.branch)
    item = dict(branch=args.branch, head=head, base=sha(args.base), message=Path(args.message).read_text())
    require(item["message"].strip(), "missing message")
    main = pins(item)
    require(not compose(item, main)["proposal"], "resolve and review the changelog first")
    state = Path.home() / "reviews" / head / ".relayflow"
    attempts = STATE / "cloud-attempts"
    STATE.mkdir(mode=0o700, parents=True, exist_ok=True)
    attempts.mkdir(mode=0o700, exist_ok=True)
    attempt = attempts / head
    with (STATE / "lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        require(not any(x["branch"] == args.branch or x["head"] == head for x in load()),
                "duplicate queue entry")
        require(not attempt.exists() and not (state / "cloud").exists(),
                "prior attempt: reconcile before any new review")
        # Persist before submission. Never infer rejection from a timeout or process death.
        attempt.mkdir(mode=0o700)
        with (attempt / "request.json").open("x") as request:
            json.dump(dict(item, intent=intent), request)
            request.flush()
            os.fsync(request.fileno())
        for directory in (attempt, attempts, STATE):
            fd = os.open(directory, os.O_RDONLY)
            try:
                os.fsync(fd)
            finally:
                os.close(fd)
    with (attempt / "driver.log").open("x") as log:
        result = subprocess.run([REVIEW, head, "--intent", intent, "--lead", "claude"],
                                stdout=log, stderr=subprocess.STDOUT)
    require(result.returncode == 0, f"Cloud review or CI held, reconcile {attempt}/driver.log")
    item.update(review=cloud_receipt(state, item), state="queued")
    # Hourly cleanup can remove the review clone. Keep the verified result
    # with the attempt, without copying the uploaded source or Cloud URLs.
    with (attempt / "verified.json").open("x") as receipt:
        json.dump(dict(item, tree=git("rev-parse", head + "^{tree}"),
                       summary=json.loads((state / "cloud/summary.json").read_text())), receipt)
        receipt.flush()
        os.fsync(receipt.fileno())
    with (STATE / "lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        queue = load()
        require(not any(x["branch"] == args.branch or x["head"] == head for x in queue),
                "duplicate queue entry")
        require(not (attempt / "hold").exists(), "review held during submission")
        pins(item)
        queue.append(item)
        save(queue)
    # Never advance an unrelated request or run a second consumer.
    with (STATE / "consumer").open("a") as consumer:
        try:
            fcntl.flock(consumer, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            return item
        with (STATE / "lock").open("a") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
            queue = load()
            if queue and queue[0] == item:
                return run(queue, lock)
            return next((entry for entry in queue if entry["head"] == head), {"state": "removed"})


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)
    cloud = sub.add_parser("submit")
    for key in ("branch", "head", "base", "intent", "message"):
        cloud.add_argument("--" + key, required=True)
    add = sub.add_parser("enqueue")
    for key in ("branch", "head", "base", "review", "message"):
        add.add_argument("--" + key, required=True)
    for action in ("retry", "withdraw"):
        sub.add_parser(action).add_argument("head")
    sub.add_parser("run").add_argument("--follow", action="store_true")
    sub.add_parser("status")
    sub.add_parser("verify").add_argument("candidate")
    args = parser.parse_args()
    # The gate fetches from this repository even if a different origin was configured.
    validate_origin()
    if args.command == "submit":
        try:
            submitted = submit(args)
        except (KeyError, TypeError, AttributeError) as error:
            raise ValueError("incomplete Cloud evidence, reconcile the attempt") from error
        print(json.dumps(submitted, indent=2))
        return
    previous = None
    while True:
        result = dispatch(args)
        if result != previous:
            print(json.dumps(result, indent=2), flush=True)
            previous = result
        if args.command != "run" or not args.follow or result["state"] in ("empty", "resolution"):
            return
        time.sleep(60)


def validate_origin():
    require(git("rev-parse", "--show-prefix") == "", "run from the repository root")
    for options in ([], ["--push"]):
        require(git("remote", "get-url", *options, "--all", "origin") in (
            "https://github.com/AgentWorkforce/relay-app.git",
            "git@github.com:AgentWorkforce/relay-app.git",
        ), "expected a single relay-app origin")


def dispatch(args):
    STATE.mkdir(parents=True, exist_ok=True, mode=0o700)
    with (STATE / "lock").open("a") as lock, (STATE / "consumer").open("a") as consumer:
        if args.command in ("run", "retry"):
            fcntl.flock(consumer, fcntl.LOCK_EX | fcntl.LOCK_NB)
        if args.command != "status":
            fcntl.flock(lock, fcntl.LOCK_EX)
        queue = load()
        if args.command == "verify":
            require(queue and queue[0]["state"] == "checked", "no checked entry")
            item = queue[0]
            candidate = sha(args.candidate)
            require(candidate == item["candidate"], "candidate changed")
            require(git("show", "-s", "--format=%P %T", candidate) ==
                    item["main"] + " " + item["tree"], "candidate parent or tree changed")
            require(fetch("review/queue-" + candidate + "-rebased") == candidate,
                    "remote candidate changed")
            require(pins(item) == item["main"], "main advanced, check again")
            return item
        if args.command == "enqueue":
            require(args.branch.startswith("review/"), "expected a review branch")
            git("check-ref-format", "refs/heads/" + args.branch)
            message = Path(args.message).read_text()
            require(message.strip() and args.review.strip(), "missing message or review reference")
            item = dict(branch=args.branch, head=sha(args.head), base=sha(args.base),
                        review=args.review, message=message, state="queued")
            require(not any(x["head"] == item["head"] or x["branch"] == item["branch"]
                            for x in queue), "duplicate queue entry")
            pins(item)
            queue.append(item)
            save(queue)
        elif args.command in ("retry", "withdraw"):
            item = next((x for x in queue if x["head"] == args.head), None)
            if args.command == "withdraw" and not item:
                attempt = STATE / "cloud-attempts" / sha(args.head)
                require(attempt.is_dir(), "unknown queue entry")
                (attempt / "hold").touch()
                return {"head": args.head, "state": "held"}
            require(item, "unknown queue entry")
            if args.command == "withdraw":
                queue.remove(item)
            else:
                require(item["state"] in ("blocked", "checking"), "no interrupted or failed check")
                item["state"] = "prepared"
            save(queue)
        elif args.command == "run":
            return run(queue, lock)
        return queue


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        raise SystemExit(str(error))
