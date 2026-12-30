import test from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, mkdirSync, writeFileSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { spawnSync } from "node:child_process";

const root = new URL("../../", import.meta.url);
const blocked = 123456;
const policy = JSON.stringify([String(blocked)]);

test("both Desktop Promote jobs reject excluded, malformed and ambiguous inputs before publishing", () => {
  const workflow = readFileSync(new URL(".github/workflows/desktop-promote.yml", root), "utf8");
  const steps = [...workflow.matchAll(/ref: refs\/heads\/main\n +fetch-depth: 0\n +persist-credentials: false\n\n +- name: Reject excluded candidate runs\n +run: \|\n((?:          [^\n]*\n)+)/g)];
  assert.equal(steps.length, 2);
  const dir = mkdtempSync(join(tmpdir(), "promote-policy-"));
  try {
    mkdirSync(join(dir, "agent"));
    for (const [, script] of steps) {
      rmSync(join(dir, "agent/candidate-exclusions.json"), { force: true });
      assert.ok(script);
      assert.notEqual(spawnSync("bash", ["-c", script], { cwd: dir, env: { PATH: process.env.PATH, CANDIDATE_RUN_ID: "123" } }).status, 0);
      for (const [value, id, allowed] of [
        [policy, String(blocked), false], [policy, "0" + blocked, false], [policy, "123", true],
        ["[]\n[]", "123", false], ["", "123", false], ['["1234","1234"]', "123", false],
        ['["1\\n"]', "123", false], ["[1]", "123", false], ["[]", "9007199254740992", false],
      ] as const) {
        writeFileSync(join(dir, "agent/candidate-exclusions.json"), value);
        const result: { status: number | null } = spawnSync("bash", ["-c", script], { cwd: dir, env: { PATH: process.env.PATH, CANDIDATE_RUN_ID: id } });
        assert.equal(result.status === 0, allowed, value + " " + id);
      }
    }
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

const tickHead = "a".repeat(40);
const excludedRun = 50001;
const tickPolicy = JSON.stringify([String(excludedRun)]);
type TickRow = Record<string, unknown>;

function tick(rows: TickRow[], options: { refresh?: boolean; policy?: string; failPolicy?: boolean; lockError?: boolean } = {}) {
  const dir = mkdtempSync(join(tmpdir(), "tick-policy-"));
  try {
    mkdirSync(join(dir, "build/relay-app"), { recursive: true });
    mkdirSync(join(dir, "state"));
    const state = join(dir, "state/candidates.json");
    writeFileSync(state, JSON.stringify(rows));
    const fake = (name: string, body: string) => writeFileSync(join(dir, name),
      '#!/bin/bash\nprintf "%s %s\\n" "' + name + '" "$*" >> "$HOME/calls"\n' + body, { mode: 0o755 });
    fake("flock", options.lockError ? "exit 69" : "exit 0");
    fake("sleep", "exit 0");
    fake("git", `
[ "$GIT_NO_REPLACE_OBJECTS" = 1 ] || exit 1
case "$*" in
  "fetch -q --no-tags origin +refs/heads/main:refs/remotes/origin/main") ;;
  "rev-parse --verify refs/remotes/origin/main^{commit}") echo ${tickHead} ;;
  "show ${tickHead}:agent/candidate-exclusions.json") ${options.failPolicy ? "exit 4" : 'printf "%s" "$POLICY"'} ;;
  "show ${tickHead}:scripts/ci-changes.py") echo 'print("shell=false")' ;;
  cat-file*) ;;
  *) exit 1 ;;
esac`);
    fake("gh", `
case "$*" in
  *"--event workflow_run"*) echo '{"databaseId":${excludedRun},"createdAt":"2026-12-29"}' ;;
  *"--event workflow_dispatch"*) echo 50002 ;;
  "run list "*) echo 0 ;;
  "run view "*) echo "completed success" ;;
  "api --allow-escape-sequences"*) printf 'Releasing v2026.12.2\\nSource ${tickHead}\\n' ;;
  "api "*"/jobs "*) echo 888 ;;
  "api "*) echo v2026.12.1 ;;
  "workflow run "*) ;;
  *) exit 1 ;;
esac`);
    const result = spawnSync("bash", ["agent/tick.sh", ...(options.refresh ? ["--refresh"] : [])], {
      cwd: root, encoding: "utf8", env: { HOME: dir, PATH: dir + ":" + process.env.PATH, POLICY: options.policy ?? tickPolicy },
    });
    return { ...result, rows: JSON.parse(readFileSync(state, "utf8")) as TickRow[], calls: readFileSync(join(dir, "calls"), "utf8") };
  } finally { rmSync(dir, { recursive: true, force: true }); }
}

test("tick preserves version-taken and in-flight marks and rechecks unblocked rows", () => {
  const rows = ["pending", "ready", "promoting", "tagging", "published", "ready", "ready"].map((status, i) => ({
    status, version: i === 5 ? "2026.12.1-beta.1" : null, run_id: i === 6 ? 123 : excludedRun,
  }));
  const result = tick(rows, { refresh: true });
  assert.equal(result.status, 0, result.stderr);
  assert.doesNotMatch(result.calls, /gh run view/);
  assert.deepEqual(result.rows.map(r => r.status),
    ["stale:excluded", "stale:excluded", "promoting", "tagging", "published", "stale:version-taken", "ready"]);
  const restored = tick(result.rows, { refresh: true, policy: "[]" });
  assert.equal(restored.status, 0, restored.stderr);
  assert.match(restored.calls, /gh run view 50001/);
  assert.deepEqual(restored.rows.map(r => r.status),
    ["ready", "ready", "promoting", "tagging", "published", "stale:version-taken", "ready"]);
});

test("excluded adoption cannot evict a row or block a same-source replacement", () => {
  const full = Array.from({ length: 40 }, (_, i) => ({ run_id: i + 1, channel: "stable", status: "ready" }));
  const refresh = tick(full, { refresh: true });
  assert.equal(refresh.status, 0, refresh.stderr);
  assert.deepEqual(refresh.rows, full);
  for (const sha of [tickHead, "b".repeat(40)]) {
    const replacement = tick([{ channel: "beta", run_id: excludedRun, sha, status: "ready" }]);
    assert.equal(replacement.status, 0, replacement.stderr);
    assert.match(replacement.calls, /gh workflow run desktop-release.yml/);
    assert.equal(replacement.rows.at(-1)?.run_id, 50002);
    const again = tick(replacement.rows);
    assert.equal(again.status, 0, again.stderr);
    assert.doesNotMatch(again.calls, /gh workflow run/);
  }
});

test("tick aborts on failed policy lookup, bad IDs and lock errors without adopting or dispatching", () => {
  for (const options of [{ failPolicy: true }, { policy: '["9007199254740992"]' }, { lockError: true }]) {
    const result = tick([], options);
    assert.notEqual(result.status, 0);
    assert.deepEqual(result.rows, []);
    assert.doesNotMatch(result.calls, /^gh /m);
  }
});
