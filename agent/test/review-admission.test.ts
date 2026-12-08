/**
 * review.sh's local-build admission (build_admit): under one host-wide
 * admission lock, a round counts the build slots held (a slot is held while
 * its flock is, so a holder that exited frees it), needs
 * REVIEW_MIN_FREE_GIB GiB free for itself and for each running build, runs
 * disk-cleanup.sh --targets-only once when short, and defers when still short
 * or when both slots stay held. The test sources review.sh in a temp HOME
 * (slots and the admission lock live in its state/), with free space from
 * REVIEW_FREE_BYTES_CMD and a fake cleanup from REVIEW_DISK_CLEANUP. An
 * admitted holder execs `sleep`, which keeps the slot's fd 6 until it is
 * killed. Needs bash and flock. Nothing is written inside the repository.
 */
import { test } from "node:test";
import assert from "node:assert/strict";
import { spawn, type ChildProcess } from "node:child_process";
import { chmodSync, existsSync, mkdtempSync, readFileSync, realpathSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const script = fileURLToPath(new URL("../review.sh", import.meta.url));
const GiB = 1073741824;

const tmpBase = (() => {
  const repoRoot = realpathSync(fileURLToPath(new URL("../..", import.meta.url)));
  const t = realpathSync(tmpdir());
  return t === repoRoot || t.startsWith(`${repoRoot}/`) ? "/tmp" : t;
})();

/** A temp HOME with a free-space file (in GiB) and a fake cleanup that logs its arguments and may free space. */
function host(freeGib: number, cleanupFreesTo?: number) {
  const root = realpathSync(mkdtempSync(join(tmpBase, "review-admission-")));
  const free = join(root, "free");
  writeFileSync(free, `${freeGib * GiB}\n`);
  const cleanup = join(root, "cleanup.sh");
  writeFileSync(cleanup, `#!/bin/bash\necho "$*" >> "${root}/cleanup.calls"\n${cleanupFreesTo === undefined ? "" : `echo ${cleanupFreesTo * GiB} > "${free}"\n`}`);
  chmodSync(cleanup, 0o755);
  const env: NodeJS.ProcessEnv = {};
  for (const [k, v] of Object.entries(process.env)) if (!k.startsWith("GIT_") && !k.startsWith("REVIEW_")) env[k] = v;
  Object.assign(env, { HOME: root, REVIEW_MIN_FREE_GIB: "35", REVIEW_FREE_BYTES_CMD: `cat "${free}"`, REVIEW_DISK_CLEANUP: cleanup, REVIEW_BUILD_SLOT_WAIT_SECONDS: "0" });
  const procs: ChildProcess[] = [];
  let n = 0;
  /** One admission; an admitted one touches ready.<n> and holds its slot (exec sleep) until killed. */
  const admit = (extra: NodeJS.ProcessEnv = {}) => {
    const id = ++n;
    const p = spawn("bash", ["-c", `. "$1"
export RELAYFLOW_STATE_DIR=$HOME/rs.${id}
build_admit || exit 75
touch "$HOME/ready.${id}"
exec sleep 60`, "bash", script], { cwd: root, env: { ...env, ...extra }, stdio: ["ignore", "pipe", "pipe"] });
    procs.push(p);
    let out = "";
    p.stdout?.on("data", (d) => { out += d; });
    p.stderr?.on("data", (d) => { out += d; });
    const exited = new Promise<number | null>((res) => p.on("exit", (code) => res(code)));
    const ready = join(root, `ready.${id}`);
    return { id, p, exited, out: () => out, ready, deferred: () => (existsSync(join(root, `rs.${id}/logs/ci-deferred`)) ? readFileSync(join(root, `rs.${id}/logs/ci-deferred`), "utf8") : "") };
  };
  type Admission = ReturnType<typeof admit>;
  /** Wait until the admission is admitted (ready) or has exited; true if admitted. */
  const settle = async (a: Admission): Promise<boolean> => {
    let done = false;
    void a.exited.then(() => { done = true; });
    for (let i = 0; i < 400; i++) {
      if (existsSync(a.ready)) return true;
      if (done) return existsSync(a.ready);
      await new Promise((r) => setTimeout(r, 25));
    }
    throw new Error(`admission ${a.id} neither admitted nor deferred: ${a.out()}`);
  };
  const calls = () => (existsSync(join(root, "cleanup.calls")) ? readFileSync(join(root, "cleanup.calls"), "utf8") : "");
  const stop = async () => {
    for (const p of procs) if (p.exitCode === null && p.signalCode === null) p.kill("SIGKILL");
    await Promise.all(procs.map((p) => (p.exitCode !== null || p.signalCode !== null ? null : new Promise((r) => p.on("exit", r)))));
  };
  return { root, admit, settle, calls, stop, free };
}

test("enough room: admitted to slot 1 without a cleanup", async () => {
  const h = host(80);
  try {
    const a = h.admit();
    assert.equal(await h.settle(a), true, a.out());
    assert.match(a.out(), /local CI admitted: build slot 1 of 2, 80 GiB free/);
    assert.equal(h.calls(), "", "no cleanup when there is room");
  } finally { await h.stop(); }
});

test("short: the cleanup runs once with the reservation, then the round is admitted if it freed enough", async () => {
  const h = host(20, 40);
  try {
    const a = h.admit();
    assert.equal(await h.settle(a), true, a.out());
    assert.equal(h.calls(), `--targets-only --min-free ${35 * GiB}\n`);
    assert.match(a.out(), /20 GiB free, need 35 .*pruning idle cargo targets/);
  } finally { await h.stop(); }
});

test("still short after the cleanup: deferred, 'deferred: N GiB free, need 35', recorded, not admitted", async () => {
  const h = host(20, 25);
  try {
    const a = h.admit();
    assert.equal(await h.settle(a), false);
    assert.equal(await a.exited, 75);
    assert.equal(h.calls(), `--targets-only --min-free ${35 * GiB}\n`, "the cleanup ran once");
    assert.match(a.out(), /^deferred: 25 GiB free, need 35$/m);
    assert.match(a.out(), /local CI not run: it is not a pass/);
    assert.equal(a.deferred(), "deferred: 25 GiB free, need 35\n");
  } finally { await h.stop(); }
});

test("two parallel admissions at 50 GiB: exactly one is admitted, the other defers (needs 70 with one running)", async () => {
  const h = host(50);
  try {
    const [a, b] = [h.admit(), h.admit()];
    const results = await Promise.all([h.settle(a), h.settle(b)]);
    assert.deepEqual(results.slice().sort(), [false, true], `${a.out()}\n---\n${b.out()}`);
    const loser = results[0] ? b : a;
    assert.equal(await loser.exited, 75);
    assert.match(loser.out(), /^deferred: 50 GiB free, need 70 \(35 for this build and each of 1 running\)$/m);
    assert.equal(h.calls(), `--targets-only --min-free ${70 * GiB}\n`, "only the second ran the cleanup, asking for both reservations");
  } finally { await h.stop(); }
});

test("two parallel admissions at 80 GiB: both are admitted, to different slots", async () => {
  const h = host(80);
  try {
    const [a, b] = [h.admit(), h.admit()];
    assert.deepEqual(await Promise.all([h.settle(a), h.settle(b)]), [true, true], `${a.out()}\n---\n${b.out()}`);
    const slots = [a, b].map((x) => /build slot (\d) of 2/.exec(x.out())?.[1]).sort();
    assert.deepEqual(slots, ["1", "2"]);
  } finally { await h.stop(); }
});

test("a third admission is refused while two slots are held", async () => {
  const h = host(500);
  try {
    const [a, b] = [h.admit(), h.admit()];
    assert.deepEqual(await Promise.all([h.settle(a), h.settle(b)]), [true, true]);
    const c = h.admit();
    assert.equal(await h.settle(c), false);
    assert.equal(await c.exited, 75);
    assert.match(c.out(), /^deferred: no local build slot free after 0s \(two local builds are running\)$/m);
    assert.equal(h.calls(), "", "a full house is not a disk problem");
  } finally { await h.stop(); }
});

test("a slot whose holder exited is reclaimed, and its reservation no longer counts", async () => {
  const h = host(50);
  try {
    const a = h.admit();
    assert.equal(await h.settle(a), true);
    a.p.kill("SIGKILL");
    await a.exited;
    assert.ok(existsSync(join(h.root, "state/review-build-slot.1")), "the slot file stays");
    const b = h.admit();
    assert.equal(await h.settle(b), true, b.out());
    assert.match(b.out(), /local CI admitted: build slot 1 of 2, 50 GiB free/);
    assert.equal(h.calls(), "", "only 35 GiB was needed: the dead holder holds nothing");
  } finally { await h.stop(); }
});
