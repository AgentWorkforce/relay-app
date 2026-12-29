import test from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, mkdirSync, writeFileSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { spawnSync } from "node:child_process";

const root = new URL("../../", import.meta.url);
const policy = readFileSync(new URL("agent/candidate-exclusions.json", root), "utf8");
const blocked = 52558054797;

test("both Desktop Promote jobs reject excluded, malformed and ambiguous inputs before publishing", () => {
  const workflow = readFileSync(new URL(".github/workflows/desktop-promote.yml", root), "utf8");
  const steps = [...workflow.matchAll(/ref: main\n +persist-credentials: false\n\n +- name: Reject excluded candidate runs\n +run: \|\n((?:          [^\n]*\n)+)/g)];
  assert.equal(steps.length, 2);
  const dir = mkdtempSync(join(tmpdir(), "promote-policy-"));
  try {
    mkdirSync(join(dir, "agent"));
    for (const [, script] of steps) {
      assert.ok(script);
      for (const [value, id, allowed] of [
        [policy, String(blocked), false], [policy, "0" + blocked, false], [policy, "123", true],
        ["[]\n[]", "123", false], ["", "123", false], ['["1234","1234"]', "123", false],
        ['["1\\n"]', "123", false], ["[1]", "123", false],
      ] as const) {
        writeFileSync(join(dir, "agent/candidate-exclusions.json"), value);
        const result: { status: number | null } = spawnSync("bash", ["-c", script], { cwd: dir, env: { PATH: process.env.PATH, CANDIDATE_RUN_ID: id } });
        assert.equal(result.status === 0, allowed, value + " " + id);
      }
    }
  } finally { rmSync(dir, { recursive: true, force: true }); }
});

test("tick preserves version-taken and in-flight marks while removing excluded pending and ready candidates", () => {
  const dir = mkdtempSync(join(tmpdir(), "tick-policy-"));
  try {
    mkdirSync(join(dir, "build/relay-app"), { recursive: true });
    mkdirSync(join(dir, "state"));
    const state = join(dir, "state/candidates.json");
    const statuses = ["pending", "ready", "promoting", "tagging", "published", "ready", "ready"];
    writeFileSync(state, JSON.stringify(statuses.map((status, i) => ({
      status, version: i === 5 ? "2026.12.1-beta.1" : null, run_id: i === 6 ? 123 : blocked,
    }))));
    writeFileSync(join(dir, "gh"), '#!/bin/bash\nif [ "$1" = api ]; then echo v2026.12.1; fi\n', { mode: 0o755 });
    writeFileSync(join(dir, "git"), '#!/bin/bash\nif [ "$1" = show ]; then echo "$POLICY"; fi\n', { mode: 0o755 });
    const result = spawnSync("bash", ["agent/tick.sh", "--refresh"], {
      cwd: root, encoding: "utf8", env: { HOME: dir, PATH: dir + ":" + process.env.PATH, POLICY: policy },
    });
    assert.equal(result.status, 0, result.stderr);
    assert.deepEqual(JSON.parse(readFileSync(state, "utf8")).map((r: {status: string}) => r.status),
      ["stale:excluded", "stale:excluded", "promoting", "tagging", "published", "stale:version-taken", "ready"]);
  } finally { rmSync(dir, { recursive: true, force: true }); }
});
