/**
 * review.sh's manual route, the default: `review.sh <ref> --depth <d>` pins
 * the change in a packet and exits 5 (review pending) without Cloud, and
 * `review.sh <ref> --ci-only --final --manual-report <report.json>` records
 * the lead-attested round as release readiness only when the report holds
 * for the tested checkout and CI is green.
 *
 * Structure: each test runs the whole script. The fixture is a throwaway
 * "origin" repo (main and review/x) and the clone review.sh would make, made
 * beforehand at $HOME/reviews/review-x from that origin, so the script fetches
 * locally and never reaches GitHub. The clone carries a fake flows CLI at
 * flows/node_modules/.bin/flows (git clean keeps it) that records every call:
 * ci.flow.ts answers green (or red with the ci-red marker), anything else
 * exits 99. The secrets file has no FLOWS_CLOUD_TOKEN: Cloud is unavailable
 * throughout. Needs bash, git and jq. Nothing is written inside the repository.
 */
import { test } from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const script = fileURLToPath(new URL("../review.sh", import.meta.url));
const worker = fileURLToPath(new URL("../../flows/lib/release-worker.mjs", import.meta.url));
const LABEL = "lead-attested (layered-relay-app)";

const FAKE_FLOWS = `#!/bin/bash
printf '%s\\n' "$*" >> "$FAKE/calls"
[ -z "\${FLOWS_CLOUD_TOKEN:-}" ] || echo token >> "$FAKE/calls"
case "$*" in
  "run --local-agent flows/ci.flow.ts "*)
    mkdir -p "$RELAYFLOW_STATE_DIR/ci"
    if [ -f "$FAKE/ci-red" ] || [ -n "$(git status --porcelain)" ]; then echo "# CI: red" > "$RELAYFLOW_STATE_DIR/ci/report.md"; exit 1; fi
    echo "# CI: green" > "$RELAYFLOW_STATE_DIR/ci/report.md" ;;
  *) exit 99 ;;
esac
`;

const tmpBase = (() => {
  const repoRoot = realpathSync(fileURLToPath(new URL("../..", import.meta.url)));
  const t = realpathSync(tmpdir());
  return t === repoRoot || t.startsWith(`${repoRoot}/`) ? "/tmp" : t;
})();

type Packet = { roundId: string; head: string; mergeBase: string; sourceTree: string; diffSha256: string; depth: string; roles: string[]; files: string[]; route: string; ref: string; intent?: string };

function fixture() {
  const root = mkdtempSync(join(tmpBase, "review-manual-"));
  const fake = join(root, "fake");
  const clone = join(root, "reviews/review-x");
  mkdirSync(fake);
  mkdirSync(join(root, "tmp"));
  const env: NodeJS.ProcessEnv = {};
  for (const [k, v] of Object.entries(process.env)) if (!k.startsWith("GIT_") && !/API_KEY|FLOWS_CLOUD|REVIEW_/.test(k)) env[k] = v;
  Object.assign(env, { HOME: root, FAKE: fake, REVIEW_SECRETS_FILE: join(root, "secrets.env"), TMPDIR: join(root, "tmp"), REVIEW_MIN_FREE_GIB: "0" });
  writeFileSync(join(root, "secrets.env"), "TYPESAFE_API_KEY=ts\nFLOWS_CLOUD_TOKEN=\n");
  const sh = (cmd: string) => {
    const r = spawnSync("bash", ["-c", cmd], { cwd: root, env, encoding: "utf8" });
    assert.equal(r.status, 0, r.stderr);
    return r.stdout;
  };
  sh(`set -e
g() { git -c user.email=t@t -c user.name=t "$@"; }
git init -q -b main origin && cd origin
printf '.relayflow/\\nflows/node_modules/\\n' > .gitignore && echo a > app.txt && git add -A && g commit -qm base
git checkout -q -b review/x && echo b >> app.txt && g commit -qam "Make the app say b"
git checkout -q main
cd .. && mkdir reviews && git clone -q origin reviews/review-x && mkdir -p reviews/review-x/flows/node_modules/.bin`);
  writeFileSync(join(clone, "flows/node_modules/.bin/flows"), FAKE_FLOWS);
  chmodSync(join(clone, "flows/node_modules/.bin/flows"), 0o755);
  const state = join(clone, ".relayflow/manual-review");
  const run = (...args: string[]) => {
    const r = spawnSync("bash", [script, ...args], { cwd: root, env, encoding: "utf8" });
    return { status: r.status, out: r.stdout, err: r.stderr };
  };
  return {
    root, fake, clone, state, sh, run,
    head: () => sh("git -C origin rev-parse review/x").trim(),
    tree: () => sh("git -C origin rev-parse 'review/x^{tree}'").trim(),
    packet: () => JSON.parse(readFileSync(join(state, "packet.json"), "utf8")) as Packet,
    readiness: () => join(state, "release-readiness.json"),
    calls: () => (existsSync(join(fake, "calls")) ? readFileSync(join(fake, "calls"), "utf8").trim().split("\n") : []),
    /** Writes a report (a valid one for the packet, changed by `edit`) and returns its path. */
    report: (edit: (r: Record<string, any>) => void = () => {}) => {
      const p = JSON.parse(readFileSync(join(state, "packet.json"), "utf8")) as Packet;
      const r: Record<string, any> = {
        roundId: p.roundId, label: LABEL, lead: "layered-relay-app", author: "relay-app-2",
        head: p.head, mergeBase: p.mergeBase, sourceTree: p.sourceTree, diffSha256: p.diffSha256, depth: p.depth,
        reviewers: p.roles.map((role, i) => ({ role, name: `reviewer-${i}`, cli: i % 2 ? "codex" : "claude", model: i % 2 ? "gpt-5.5" : "claude-opus-5-5", requestMessageId: `req-${i}`, replyMessageId: `rep-${i}` })),
        verifier: { name: "verifier-1", cli: "grok", model: "grok-5", requestMessageId: "req-v", replyMessageId: "rep-v" },
        openBlockers: 0, blockerFixesReviewed: true,
      };
      edit(r);
      const file = join(root, `report-${Math.random().toString(36).slice(2)}.json`);
      writeFileSync(file, JSON.stringify(r));
      return file;
    },
  };
}

function passesReleaseCheck(receipt: unknown, tree: string) {
  // The worker's path goes in the environment: as argv[1] the module would run as the entry point.
  const r = spawnSync(process.execPath, ["--input-type=module", "-e",
    "const { assertReadiness } = await import(process.env.WORKER); assertReadiness(JSON.parse(process.argv[1]), process.argv[2]);",
    JSON.stringify(receipt), tree], { encoding: "utf8", env: { PATH: process.env.PATH, WORKER: worker } });
  return r.status === 0;
}

test("the default route with no Cloud token: a pinned packet, exit 5, no flows call, no readiness", () => {
  const fx = fixture();
  const r = fx.run("review/x", "--depth", "standard", "--intent", "make it say b");
  assert.equal(r.status, 5, r.err);
  const p = fx.packet();
  assert.match(p.roundId, /^relay-[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/);
  assert.equal(p.route, "manual");
  assert.equal(p.ref, "review/x");
  assert.equal(p.head, fx.head());
  assert.equal(p.mergeBase, fx.sh("git -C origin rev-parse main").trim());
  assert.equal(p.sourceTree, fx.tree());
  assert.equal(p.diffSha256, fx.sh(`sha256sum < "${join(fx.state, "change.patch")}" | cut -c1-64`).trim());
  // The round standard: the full-index, colourless, rename-free diff of merge base..HEAD.
  assert.equal(p.diffSha256, fx.sh(`git -C origin diff --full-index --no-color --no-ext-diff --no-renames ${p.mergeBase} ${p.head} | sha256sum | cut -c1-64`).trim());
  assert.match(readFileSync(join(fx.state, "change.patch"), "utf8"), /^index [0-9a-f]{40}\.\.[0-9a-f]{40} /m, "full blob IDs in the patch");
  assert.deepEqual(p.files, ["app.txt"]);
  assert.equal(p.depth, "standard");
  assert.deepEqual(p.roles, ["adversarial", "context"]);
  assert.equal(p.intent, "make it say b");
  assert.match(r.out, new RegExp(`^# Manual review pending: ${p.roundId}$`, "m"));
  assert.match(r.out, /^review pending: no review has run and no release readiness is written/m);
  assert.deepEqual(fx.calls(), [], "no flows call: nothing reaches Cloud or runs a flow");
  assert.ok(!existsSync(fx.readiness()));
  assert.ok(!existsSync(join(fx.clone, ".relayflow/cloud")));
  // The same pins keep the pending round's ID.
  assert.equal(fx.run("review/x", "--depth", "standard", "--intent", "make it say b").status, 5);
  assert.equal(fx.packet().roundId, p.roundId);
});

test("--cloud with no token exits 3 with no fallback to the manual route", () => {
  const fx = fixture();
  const r = fx.run("review/x", "--cloud", "--depth", "standard");
  assert.equal(r.status, 3, r.err);
  assert.match(r.err, /^round refused: cloud_auth_missing/);
  assert.ok(!existsSync(join(fx.state, "packet.json")), "no packet");
  assert.deepEqual(fx.calls(), []);
});

test("argument refusals: --lead/--lenses need --cloud, the manual route needs --depth, --manual-report needs --ci-only --final", () => {
  const fx = fixture();
  for (const args of [["--depth", "small", "--lead", "codex"], ["--depth", "small", "--lenses", "grok"]]) {
    const r = fx.run("review/x", ...args);
    assert.equal(r.status, 2, args.join(" "));
    assert.match(r.err, /--lead and --lenses pick Cloud workers: they need --cloud/);
  }
  assert.equal(fx.run("review/x").status, 2);
  assert.equal(fx.run("review/x", "--ci-only", "--cloud").status, 2);
  assert.equal(fx.run("review/x", "--ci-only", "--manual-report", join(fx.root, "secrets.env")).status, 2);
  assert.equal(fx.run("review/x", "--ci-only", "--final", "--manual-report", join(fx.root, "missing.json")).status, 6);
  assert.deepEqual(fx.calls(), []);
  assert.ok(!existsSync(join(fx.clone, ".relayflow")), "nothing ran");
});

test("a valid lead-attested report with green CI writes readiness with the relay- round ID and the manual marker", () => {
  const fx = fixture();
  assert.equal(fx.run("review/x", "--depth", "deep").status, 5);
  const p = fx.packet();
  const r = fx.run("review/x", "--ci-only", "--final", "--manual-report", fx.report());
  assert.equal(r.status, 0, `${r.out}${r.err}`);
  assert.match(r.out, new RegExp(`^manual round ${p.roundId} recorded \\(lead-attested \\(layered-relay-app\\)\\)`, "m"));
  const receipt = JSON.parse(readFileSync(fx.readiness(), "utf8"));
  assert.deepEqual(receipt, {
    sourceTree: fx.tree(), reviewRunId: p.roundId, reviewReported: true, openBlockers: 0,
    blockerFixesReviewed: true, localCiPassed: true, route: "manual", attestation: LABEL,
  });
  assert.ok(existsSync(join(fx.state, "report.json")), "the report is kept beside the readiness");
  assert.ok(passesReleaseCheck(receipt, fx.tree()), "the release worker accepts the receipt");
  assert.ok(!passesReleaseCheck(receipt, "0".repeat(40)), "only for its own tree");
  assert.ok(passesReleaseCheck({ ...receipt, reviewRunId: "0d3c9f6e-1111-2222-3333-444455556666", route: "cloud", attestation: undefined }, fx.tree()), "a Cloud receipt too");
  const ci = fx.calls();
  assert.equal(ci.length, 1);
  assert.match(ci[0] ?? "", /^run --local-agent flows\/ci\.flow\.ts --input \{"base":"origin\/main","github":true\}$/);
  // A later --ci-only without the report removes it.
  const again = fx.run("review/x", "--ci-only", "--final");
  assert.equal(again.status, 0, again.err);
  assert.match(again.out, /^no --manual-report: CI only; no release readiness written$/m);
  assert.ok(!existsSync(fx.readiness()));
});

test("no readiness without a valid report: each refusal exits 6 (before CI) with its reason", () => {
  const fx = fixture();
  assert.equal(fx.run("review/x", "--depth", "standard").status, 5);
  const cases: [string, (r: Record<string, any>) => void, RegExp][] = [
    ["self-review", (r) => { r.reviewers[0].name = "Relay-App-2"; }, /reviewer Relay-App-2 is the author or the lead: no self-review/],
    ["lead reviews", (r) => { r.reviewers[1].name = "layered-relay-app"; }, /is the author or the lead/],
    ["author is lead", (r) => { r.author = "layered-relay-app"; }, /the author layered-relay-app is the lead/],
    ["verifier is a reviewer", (r) => { r.verifier.name = "reviewer-1"; }, /the verifier reviewer-1 is the author, the lead or one of the reviewers/],
    ["tree mismatch", (r) => { r.sourceTree = "f".repeat(40); }, /^manual report refused: sourceTree f{40} is not the pending round's/m],
    ["open blocker", (r) => { r.openBlockers = 1; }, /openBlockers is 1, not 0/],
    ["blocker fixes unreviewed", (r) => { r.blockerFixesReviewed = false; }, /blockerFixesReviewed is not true/],
    ["Fable reviewer", (r) => { r.reviewers[0].model = "claude-fable-5"; }, /runs on Fable, which is lead-only/],
    ["Fable verifier", (r) => { r.verifier.cli = "fable"; }, /verifier verifier-1 runs on Fable/],
    ["Claude on Haiku", (r) => { r.reviewers[0].model = "claude-haiku-5"; }, /not Sonnet or Opus/],
    ["no model", (r) => { delete r.reviewers[1].model; }, /has no requested cli and model recorded/],
    ["no reply message ID", (r) => { r.reviewers[0].replyMessageId = ""; }, /has no request and reply message IDs/],
    ["no verifier message ID", (r) => { delete r.verifier.requestMessageId; }, /verifier verifier-1 has no request and reply message IDs/],
    ["missing role", (r) => { r.reviewers.pop(); }, /no reviewer reported the context role/],
    ["wrong label", (r) => { r.label = "approved"; }, /label "approved" is not "lead-attested \(layered-relay-app\)"/],
    ["no lead", (r) => { delete r.lead; }, /names no lead or no author/],
    ["bad round ID", (r) => { r.roundId = "run-1"; }, /round ID run-1 is not relay-<uuid>/],
    ["another round", (r) => { r.roundId = "relay-00000000-0000-4000-8000-000000000000"; }, /is not the pending round/],
    ["author with an @ prefix", (r) => { r.reviewers[0].name = " @Relay-App-2 "; }, /reviewer  @Relay-App-2  is the author or the lead: no self-review/],
    ["author at a host address", (r) => { r.reviewers[1].name = "relay-app-2@sf-mac-mini-desktop"; }, /reviewer relay-app-2@sf-mac-mini-desktop is the author or the lead/],
    ["lead at a host address", (r) => { r.reviewers[1].name = "@layered-relay-app@host-1.example.test"; }, /reviewer @layered-relay-app@host-1\.example\.test is the author or the lead/],
    ["lead's subagent", (r) => { r.reviewers[0].name = "layered-relay-app (opus subagent)"; }, /reviewer layered-relay-app \(opus subagent\) is the author or the lead/],
    ["author's subagent", (r) => { r.reviewers[0].name = "relay-app-2(sonnet)"; }, /reviewer relay-app-2\(sonnet\) is the author or the lead/],
    ["verifier is the lead's subagent", (r) => { r.verifier.name = "Layered-Relay-App (grok)"; }, /the verifier Layered-Relay-App \(grok\) is the author, the lead or one of the reviewers/],
    ["verifier is a reviewer at a host", (r) => { r.verifier.name = "@reviewer-0@sf-mac-mini-desktop"; }, /the verifier @reviewer-0@sf-mac-mini-desktop is the author, the lead or one of the reviewers/],
    ["wrong lead", (r) => { r.lead = "relay-app-3"; }, /the lead relay-app-3 is not layered-relay-app/],
    ["lead's subagent as lead", (r) => { r.lead = "layered-relay-app (opus)"; }, /the lead layered-relay-app \(opus\) is not layered-relay-app/],
    ["blank request message ID", (r) => { r.reviewers[0].requestMessageId = "  \t "; }, /reviewer reviewer-0 has no request and reply message IDs/],
    ["blank verifier reply ID", (r) => { r.verifier.replyMessageId = " "; }, /verifier verifier-1 has no request and reply message IDs/],
    ["verifier reuses a reply ID", (r) => { r.verifier.replyMessageId = " rep-0 "; }, /the verifier verifier-1 reuses a reviewer's message ID rep-0/],
    ["verifier reuses a request ID", (r) => { r.verifier.requestMessageId = "req-1"; }, /the verifier verifier-1 reuses a reviewer's message ID req-1/],
    ["Claude Sonnet at standard", (r) => { r.reviewers[0].model = "claude-sonnet-5"; }, /reviewer reviewer-0 runs Claude on claude-sonnet-5: a standard round needs Opus \(Sonnet only at small\)/],
    ["Claude Sonnet verifier at standard", (r) => { Object.assign(r.verifier, { cli: "claude", model: "claude-sonnet-5" }); }, /verifier verifier-1 runs Claude on claude-sonnet-5: a standard round needs Opus/],
  ];
  for (const [name, edit, why] of cases) {
    const r = fx.run("review/x", "--ci-only", "--final", "--manual-report", fx.report(edit));
    assert.equal(r.status, 6, `${name}: ${r.out}${r.err}`);
    assert.match(r.err, why, name);
    assert.match(r.err, /^manual report refused: .*; no release readiness written$/m, name);
    assert.ok(!existsSync(fx.readiness()), name);
  }
  writeFileSync(join(fx.root, "bad.json"), "not json");
  assert.equal(fx.run("review/x", "--ci-only", "--final", "--manual-report", join(fx.root, "bad.json")).status, 6);
  assert.deepEqual(fx.calls(), [], "a refused report runs no CI");
});

test("the checkout moved since the packet: the old report is refused; no packet at all is refused too", () => {
  const fx = fixture();
  const none = fx.run("review/x", "--ci-only", "--final", "--manual-report", (() => {
    const file = join(fx.root, "orphan.json");
    writeFileSync(file, "{}");
    return file;
  })());
  assert.equal(none.status, 6);
  assert.match(none.err, /no pending manual round for review\/x/);
  assert.equal(fx.run("review/x", "--depth", "small").status, 5);
  const report = fx.report();
  fx.sh(`cd origin && git checkout -q review/x && echo c >> app.txt && git -c user.email=t@t -c user.name=t commit -qam more && git checkout -q main`);
  const r = fx.run("review/x", "--ci-only", "--final", "--manual-report", report);
  assert.equal(r.status, 6, r.out);
  assert.match(r.err, /head [0-9a-f]{40} is not the tested checkout's [0-9a-f]{40}/);
  assert.ok(!existsSync(fx.readiness()));
});

test("red CI with a valid report writes no readiness", () => {
  const fx = fixture();
  assert.equal(fx.run("review/x", "--depth", "small").status, 5);
  writeFileSync(join(fx.fake, "ci-red"), "");
  const r = fx.run("review/x", "--ci-only", "--final", "--manual-report", fx.report());
  assert.equal(r.status, 1, r.out);
  assert.match(r.err, /CI is not green: the manual round is not recorded; no release readiness written/);
  assert.ok(!existsSync(fx.readiness()));
});

test("one reviewer may cover two roles; Claude Sonnet is accepted at small", () => {
  const two = fixture();
  assert.equal(two.run("review/x", "--depth", "standard").status, 5);
  const both = two.run("review/x", "--ci-only", "--final", "--manual-report", two.report((r) => {
    for (const rev of r.reviewers) Object.assign(rev, { name: "rev-a@sf-mac-mini-desktop", cli: "claude", model: "claude-opus-5-5", requestMessageId: "req-a", replyMessageId: "rep-a" });
  }));
  assert.equal(both.status, 0, `${both.out}${both.err}`);
  assert.ok(existsSync(two.readiness()));
  const small = fixture();
  assert.equal(small.run("review/x", "--depth", "small").status, 5);
  const sonnet = small.run("review/x", "--ci-only", "--final", "--manual-report", small.report((r) => {
    r.reviewers[0].model = "claude-sonnet-5";
    Object.assign(r.verifier, { cli: "claude", model: "claude-sonnet-5" });
  }));
  assert.equal(sonnet.status, 0, `${sonnet.out}${sonnet.err}`);
  assert.ok(existsSync(small.readiness()));
});

test("the report is read once: the validated copy is the one recorded, whatever happens to the original", () => {
  const fx = fixture();
  assert.equal(fx.run("review/x", "--depth", "small").status, 5);
  const report = fx.report();
  const original = readFileSync(report, "utf8");
  const r = fx.run("review/x", "--ci-only", "--final", "--manual-report", report);
  assert.equal(r.status, 0, `${r.out}${r.err}`);
  assert.equal(readFileSync(join(fx.state, "report.json"), "utf8"), original);
  assert.ok(!existsSync(join(fx.state, "report.pending.json")), "the working copy became report.json");
});

test("a ref with shell metacharacters is printed shell-quoted in the follow-up commands", () => {
  const fx = fixture();
  const ref = "review/q$(id);b";
  fx.sh(`git -C origin branch 'review/q$(id);b' review/x && git clone -q origin reviews/review-q--id--b && mkdir -p reviews/review-q--id--b/flows/node_modules/.bin`);
  const quoted = fx.sh(`printf %q '${ref}'`);
  assert.equal(quoted, "review/q\\$\\(id\\)\\;b");
  const unquote = (s: string) => fx.sh(`eval "set -- ${s.replace(/[\\"$`]/g, "\\$&")}"; printf %s "$1"`);
  assert.equal(unquote(quoted), ref, "pasted back, it is the ref");
  // No pending round yet: the hint names the packet command, quoted.
  const none = fx.run(ref, "--ci-only", "--final", "--manual-report", join(fx.root, "secrets.env"));
  assert.equal(none.status, 6, none.err);
  assert.ok(none.err.includes(`no pending manual round for ${quoted} here`), none.err);
  assert.ok(none.err.includes(`run review.sh ${quoted} --depth <depth> first`), none.err);
  assert.ok(!none.err.includes(`review.sh ${ref} `), none.err);
  const r = fx.run(ref, "--depth", "small");
  assert.equal(r.status, 5, r.err);
  assert.ok(r.out.includes(`record the lead-attested report with: review.sh ${quoted} --ci-only --final --manual-report <report.json>`), r.out);
  assert.ok(!r.out.includes(`review.sh ${ref} `), r.out);
  assert.equal(JSON.parse(readFileSync(join(fx.root, "reviews/review-q--id--b/.relayflow/manual-review/packet.json"), "utf8")).ref, ref, "the packet keeps the raw ref");
  assert.deepEqual(fx.calls(), []);
});
