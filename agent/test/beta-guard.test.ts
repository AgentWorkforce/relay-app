/**
 * The beta-only release check: release.sh's beta_guard, run for real against
 * throwaway git repositories, and the Cloud flow's copy
 * (betaGuardViolations in flows/lib/release-worker.mjs) on the same commits.
 */
import test from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, rmSync, writeFileSync, mkdirSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { spawnSync } from "node:child_process";

const release = readFileSync(new URL("../release.sh", import.meta.url), "utf8");
const start = release.indexOf("beta_guard() {");
const guardFn = release.slice(start, release.indexOf("\n}\n", start) + 3);
assert.ok(start > 0 && guardFn.length > 100, "release.sh defines beta_guard");

interface Worker {
  betaGuardViolations(commits: Array<{ sha: string; message: string }>, doc: string): Array<{ sha: string; subject: string; key: string }>;
  trailerValues(message: string, key: string): string[];
  newChangelogNotes(before: string, after: string): string[];
  undeclaredNoteCommits(commits: Array<{ sha: string; message: string; ruled: boolean; addsNote: boolean }>): Array<{ sha: string; subject: string }>;
  ruledNoteCommits(commits: Array<{ sha: string; message: string; date: string; parent?: string }>, source: { touchesChangelog(sha: string): boolean; changelogAt(sha: string): string }): Array<{ sha: string; message: string; ruled: boolean; addsNote: boolean }>;
  DECLARE_SINCE: string;
}
const worker = await import(new URL("../../flows/lib/release-worker.mjs", import.meta.url).href) as Worker;

const doc = (...keys: string[]) => `# Beta features

| Key | Feature | Stable instead |
|---|---|---|
${keys.map((k) => `| \`${k}\` | Feature ${k} | Nothing |`).join("\n")}

| Build | Version | Beta features |
|---|---|---|
| \`not-a-key\` | x | y |
`;

class Repo {
  readonly dir = mkdtempSync(join(tmpdir(), "beta-guard-"));
  /** Committer date of the commits made from here on: after the declare rule starts unless a test sets it back. */
  when = "2027-01-05T00:00:00Z";
  constructor() {
    this.git("init", "-q", "-b", "main");
    this.commit("Initial", { "docs/beta-features.md": doc() });
  }
  git(...args: string[]): string {
    const r = spawnSync("git", args, {
      cwd: this.dir, encoding: "utf8",
      env: { ...process.env, GIT_AUTHOR_NAME: "t", GIT_AUTHOR_EMAIL: "t@example.com", GIT_COMMITTER_NAME: "t", GIT_COMMITTER_EMAIL: "t@example.com", GIT_CONFIG_GLOBAL: "/dev/null", GIT_COMMITTER_DATE: this.when },
    });
    assert.equal(r.status, 0, `git ${args.join(" ")}: ${r.stderr}`);
    return r.stdout.trim();
  }
  commit(message: string, files: Record<string, string> = {}): string {
    for (const [name, text] of Object.entries(files)) {
      mkdirSync(join(this.dir, name, ".."), { recursive: true });
      writeFileSync(join(this.dir, name), text);
    }
    if (Object.keys(files).length === 0) writeFileSync(join(this.dir, "n.txt"), `${Math.random()}\n`);
    this.git("add", "-A");
    this.git("commit", "-q", "-m", message);
    return this.git("rev-parse", "HEAD");
  }
  tag(name: string, at = "HEAD") { this.git("tag", "-a", name, at, "-m", name); }
  /** release.sh's beta_guard under release.sh's own shell options. */
  guard(channel: string, sha = this.git("rev-parse", "HEAD")) {
    const r = spawnSync("bash", ["-c", `set -euo pipefail\n${guardFn}\nbeta_guard "$@"`, "guard", channel, sha], { cwd: this.dir, encoding: "utf8" });
    return { status: r.status, out: r.stdout + r.stderr };
  }
  /** The Cloud copy, given what the API would return for the same range. */
  cloud(base: string, sha = this.git("rev-parse", "HEAD")) {
    const log = this.git("log", "--topo-order", "--format=%H%x00%B%x00", `${base}..${sha}`);
    const commits = [];
    const parts = log.split("\0");
    for (let i = 0; i + 1 < parts.length; i += 2) commits.push({ sha: parts[i]!.trim(), message: parts[i + 1]! });
    return worker.betaGuardViolations(commits, this.git("show", `${sha}:docs/beta-features.md`));
  }
  /** The Cloud copy of the declare rule, with what the API would return answered from git. */
  cloudNotes(base: string, sha = this.git("rev-parse", "HEAD")) {
    const show = (ref: string) => spawnSync("git", ["show", ref], { cwd: this.dir, encoding: "utf8" });
    const commits = this.git("rev-list", "--topo-order", `${base}..${sha}`).split("\n").filter(Boolean).map((c) => ({
      sha: c, message: this.git("log", "-1", "--format=%B", c), date: this.git("log", "-1", "--format=%cI", c),
      parent: this.git("log", "-1", "--format=%P", c).split(" ")[0] || undefined,
    }));
    return worker.undeclaredNoteCommits(worker.ruledNoteCommits(commits, {
      touchesChangelog: (c) => this.git("diff", "--name-only", "--no-renames", `${c}^`, c).split("\n").includes("CHANGELOG.md"),
      changelogAt: (c) => { const r = show(`${c}:CHANGELOG.md`); return r.status === 0 ? r.stdout : ""; },
    })).map((v) => v.sha);
  }
  done() { rmSync(this.dir, { recursive: true, force: true }); }
}

const trailer = (subject: string, ...lines: string[]) => `${subject}\n\nBody.\n\n${lines.join("\n")}\nCo-Authored-By: Someone <s@example.com>\n`;

function withRepo(body: (repo: Repo) => void) {
  const repo = new Repo();
  try { body(repo); } finally { repo.done(); }
}

test("an ungated beta-only commit refuses stable, naming the commit and key", () => withRepo((r) => {
  r.tag("released-v2026.12.1");
  const bad = r.commit(trailer("Add the Skip call", "Beta-only: skip-call"));
  r.commit("Unrelated fix");
  const o = r.guard("stable");
  assert.equal(o.status, 1, o.out);
  assert.match(o.out, /refusing stable/);
  assert.ok(o.out.includes(bad.slice(0, 12)) && o.out.includes("Add the Skip call") && o.out.includes("Beta-only: skip-call"), o.out);
  assert.deepEqual(r.cloud("released-v2026.12.1").map((v) => [v.sha, v.key]), [[bad, "skip-call"]]);
}));

test("a gated beta-only commit passes", () => withRepo((r) => {
  r.tag("released-v2026.12.1");
  r.commit(trailer("Add the Skip call", "Beta-only: skip-call"), { "docs/beta-features.md": doc("skip-call") });
  const o = r.guard("stable");
  assert.equal(o.status, 0, o.out);
  assert.deepEqual(r.cloud("released-v2026.12.1"), []);
}));

test("a reverted beta-only commit passes; reverting the revert counts it again", () => withRepo((r) => {
  r.tag("released-v2026.12.1");
  r.commit(trailer("Add the Skip call", "Beta-only: skip-call"));
  r.git("revert", "--no-edit", "HEAD");
  let o = r.guard("stable");
  assert.equal(o.status, 0, o.out);
  assert.deepEqual(r.cloud("released-v2026.12.1"), []);
  r.git("revert", "--no-edit", "HEAD");
  o = r.guard("stable");
  assert.equal(o.status, 1, o.out);
  assert.equal(r.cloud("released-v2026.12.1").length, 1);
}));

test("a graduated feature passes; a graduation before the beta-only commit does not clear it", () => withRepo((r) => {
  r.tag("released-v2026.12.1");
  r.commit(trailer("Add the Skip call", "Beta-only: skip-call"), { "docs/beta-features.md": doc("skip-call") });
  r.commit(trailer("Graduate the Skip call", "Beta-graduated: skip-call"), { "docs/beta-features.md": doc() });
  let o = r.guard("stable");
  assert.equal(o.status, 0, o.out);
  assert.deepEqual(r.cloud("released-v2026.12.1"), []);
  r.commit(trailer("Another ungated part of the call", "Beta-only: skip-call"));
  o = r.guard("stable");
  assert.equal(o.status, 1, o.out);
  assert.equal(r.cloud("released-v2026.12.1").length, 1);
}));

test("beta is never checked", () => withRepo((r) => {
  r.tag("released-v2026.12.1");
  r.commit(trailer("Add the Skip call", "Beta-only: skip-call"));
  const o = r.guard("beta");
  assert.equal(o.status, 0, o.out);
  assert.equal(o.out, "");
}));

test("no trailers passes", () => withRepo((r) => {
  r.tag("released-v2026.12.1");
  r.commit("Fix a thing");
  r.commit("Beta-only: in the subject is not a trailer");
  const o = r.guard("stable");
  assert.equal(o.status, 0, o.out);
  assert.match(o.out, /since released-v2026\.12\.1/);
  assert.deepEqual(r.cloud("released-v2026.12.1"), []);
}));

test("the range starts at the newest stable tag below the source: beta tags and other branches' tags do not count", () => withRepo((r) => {
  r.commit(trailer("Old ungated beta work", "Beta-only: old"));
  r.tag("released-v2026.12.1");
  const base = r.git("rev-parse", "HEAD");
  r.commit(trailer("New ungated beta work", "Beta-only: new"));
  r.tag("released-v2026.12.2-beta.1");
  r.tag("released-v2026.12.9", base); // newer version, same commit: still an ancestor
  // A hotfix from released-v2026.12.1, with a newer stable on main it does not contain.
  r.git("checkout", "-q", "-b", "hotfix/2026.12.1-x", base);
  r.commit("Hotfix");
  const hotfix = r.git("rev-parse", "HEAD");
  r.git("checkout", "-q", "main");
  r.commit("More main");
  r.tag("released-v2026.12.10");
  let o = r.guard("stable", hotfix);
  assert.equal(o.status, 0, o.out);
  assert.match(o.out, /since released-v2026\.12\.9/);
  // main from released-v2026.12.10 on: the new ungated work is below it.
  o = r.guard("stable");
  assert.equal(o.status, 0, o.out);
  // main from released-v2026.12.9: the beta tag does not end the range.
  r.git("tag", "-d", "released-v2026.12.10");
  o = r.guard("stable");
  assert.equal(o.status, 1, o.out);
  assert.match(o.out, /Beta-only: new/);
  assert.doesNotMatch(o.out, /Beta-only: old/);
}));

test("with no stable tag below the source, the last 1000 commits are checked", () => withRepo((r) => {
  r.commit(trailer("Ungated beta work", "Beta-only: x"));
  const o = r.guard("stable");
  assert.equal(o.status, 1, o.out);
  assert.match(o.out, /last 1000 commits/);
}));

const log = (...bullets: string[]) => `# Changelog\n\n## Unreleased\n\n${bullets.map((b) => `${/^[-*] /.test(b) ? b : `- ${b}`}\n`).join("")}\n## v2026.12.1\n\n- Old note.\n`;
/** Both copies on the same history: the subjects each refuses for an undeclared note. */
function both(r: Repo, base = "released-v2026.12.1") {
  const o = r.guard("stable");
  const subjects = r.cloudNotes(base).map((c) => r.git("log", "-1", "--format=%s", c));
  for (const subject of subjects) assert.ok(o.out.includes(subject), `release.sh misses ${subject}: ${o.out}`);
  assert.equal(o.status === 1 && /without saying which channel/.test(o.out), subjects.length > 0, o.out);
  return subjects.sort();
}

test("a changelog note with no channel refuses stable; Stable: yes, Beta-only, Beta-graduated and a later Stable: <sha> declare it", () => withRepo((r) => {
  r.commit("Start", { "CHANGELOG.md": log() });
  r.tag("released-v2026.12.1");
  const bad = r.commit("Add a thing", { "CHANGELOG.md": log("A thing.") });
  r.commit(trailer("Add another", "Stable: yes"), { "CHANGELOG.md": log("A thing.", "Another.") });
  r.commit(trailer("Add beta work", "Beta-only: skip-call"), { "CHANGELOG.md": log("A thing.", "Another.", "Beta work."), "docs/beta-features.md": doc("skip-call") });
  r.commit(trailer("Graduate the call", "Beta-graduated: skip-call"), { "CHANGELOG.md": log("A thing.", "Another.", "Beta work.", "Everyone has the call."), "docs/beta-features.md": doc() });
  r.commit("No note at all");
  const o = r.guard("stable");
  assert.ok(o.out.includes(bad.slice(0, 12)), o.out);
  assert.deepEqual(both(r), ["Add a thing"]);
  assert.equal(r.guard("beta").status, 0);
  r.commit(trailer("Declare the thing", `Stable: ${bad.slice(0, 12)}`));
  assert.deepEqual(both(r), []);
  assert.match(r.guard("stable").out, /no undeclared changelog note/);
  // A reverted declaration counts for nothing; a quoted revert line reverts nothing.
  r.git("revert", "--no-edit", "HEAD");
  assert.deepEqual(both(r), ["Add a thing"]);
  r.commit(trailer("Declare the thing again", `Stable: ${bad}`));
  assert.deepEqual(both(r), []);
  r.commit(`Mention a revert\n\nThe text "This reverts commit ${r.git("rev-parse", "HEAD")}" appears here in prose.\n`);
  assert.deepEqual(both(r), []);
}));

test("an undeclared note counts whatever its bullet mark, and one removal cancels one addition only", () => withRepo((r) => {
  r.commit("Start", { "CHANGELOG.md": log("Same text.") });
  r.tag("released-v2026.12.1");
  r.commit("Star bullet", { "CHANGELOG.md": log("Same text.", "* A starred feature.") });
  assert.deepEqual(both(r), ["Star bullet"]);
  r.commit(trailer("Declare it", `Stable: ${r.git("rev-parse", "HEAD")}`));
  assert.deepEqual(both(r), []);
  // Removes "Same text." once, from Unreleased, and adds it twice below.
  r.commit("Move one, add one", { "CHANGELOG.md": `${log("* A starred feature.")}- Same text.\n- Same text.\n` });
  assert.deepEqual(both(r), ["Move one, add one"]);
}));

test("commits from before the rule and moved bullets need no declaration", () => withRepo((r) => {
  r.when = "2026-12-30T23:59:59Z";
  r.commit("Start", { "CHANGELOG.md": log() });
  r.tag("released-v2026.12.1");
  r.commit("Old undeclared note", { "CHANGELOG.md": log("Old way.") });
  r.when = "2026-12-31T00:00:00Z";
  // The promoted changelog: the released bullet moves under its version heading.
  const promoted = "# Changelog\n\n## Unreleased\n\n## v2026.12.2\n\n- Old way.\n\n## v2026.12.1\n\n- Old note.\n";
  r.commit("Promote the changelog", { "CHANGELOG.md": promoted });
  assert.deepEqual(both(r), []);
  r.commit("New undeclared note", { "CHANGELOG.md": promoted.replace("## Unreleased\n\n", "## Unreleased\n\n- New way.  \n") });
  assert.deepEqual(both(r), ["New undeclared note"]);
}));

test("deleting, rewording or reverting an undeclared note does not clear it; only a declaration does", () => withRepo((r) => {
  r.commit("Start", { "CHANGELOG.md": log("Ready change.") });
  r.tag("released-v2026.12.1");
  const feature = r.commit("Add a feature", { "CHANGELOG.md": log("Ready change.", "New feature."), "feature.txt": "code\n" });
  r.commit("Drop the note only", { "CHANGELOG.md": log("Ready change.") });
  assert.deepEqual(both(r), ["Add a feature"]);
  r.commit(trailer("Reword it", "Stable: yes"), { "CHANGELOG.md": log("Ready change.", "A new feature.") });
  assert.deepEqual(both(r), ["Add a feature"]);
  r.commit(trailer("Declare the feature", `Stable: ${feature}`));
  assert.deepEqual(both(r), []);
  // A second, identical bullet is a new note, and its exact revert still leaves it to declare.
  const twin = r.commit("Add the same bullet again", { "CHANGELOG.md": log("Ready change.", "Ready change.", "A new feature.") });
  r.git("revert", "--no-edit", "HEAD");
  assert.deepEqual(both(r), ["Add the same bullet again"]);
  r.commit(trailer("It was reverted", `Stable: ${twin}`));
  assert.deepEqual(both(r), []);
}));

test("a hotfix on a release from before the rule is held to it; the rule does not hang on the docs", () => withRepo((r) => {
  r.when = "2026-12-01T00:00:00Z";
  r.commit("Start", { "CHANGELOG.md": log() });
  r.commit("Old undeclared note", { "CHANGELOG.md": log("Old way.") });
  r.tag("released-v2026.12.1");
  r.when = "2027-01-05T00:00:00Z";
  r.git("rm", "-q", "docs/beta-features.md");
  r.commit("Hotfix with a note", { "CHANGELOG.md": log("Old way.", "Hotfix.") });
  assert.deepEqual(both(r), ["Hotfix with a note"]);
}));

test("a --- line in the message does not hide or forge a trailer", () => withRepo((r) => {
  r.commit("Start", { "CHANGELOG.md": log() });
  r.tag("released-v2026.12.1");
  r.commit("Add a thing\n\nBody.\n---\nMore body.\n\nStable: yes\n", { "CHANGELOG.md": log("A thing.") });
  assert.deepEqual(both(r), []);
  r.commit("Add another\n\nStable: yes\n---\nProse after the divider.\n", { "CHANGELOG.md": log("A thing.", "Another.") });
  const ungated = r.commit("Beta work\n\nBody.\n---\nMore.\n\nBeta-only: zzz\n");
  const o = r.guard("stable");
  assert.equal(o.status, 1, o.out);
  assert.ok(o.out.includes("Beta-only: zzz"), o.out);
  assert.deepEqual(r.cloud("released-v2026.12.1").map((v) => v.sha), [ungated]);
  assert.deepEqual(r.cloudNotes("released-v2026.12.1").map((c) => r.git("log", "-1", "--format=%s", c)), ["Add another"]);
}));

test("a trailer that is not a key declares nothing; both copies start the rule at the same moment", () => withRepo((r) => {
  r.commit("Start", { "CHANGELOG.md": log() });
  r.tag("released-v2026.12.1");
  r.commit(trailer("Odd key", "Beta-graduated: !"), { "CHANGELOG.md": log("A thing.") });
  r.commit(trailer("Shouted key", "Beta-graduated: MISSING"), { "CHANGELOG.md": log("A thing.", "More.") });
  r.commit(trailer("Shouted name", "BETA-GRADUATED: fine-key"), { "CHANGELOG.md": log("A thing.", "More.", "Most.") });
  assert.deepEqual(both(r), ["Odd key", "Shouted key"]);
  const since = /since=([0-9]+)/.exec(guardFn)?.[1];
  assert.equal(Number(since) * 1000, Date.parse(worker.DECLARE_SINCE));
}));

test("the Cloud copy reads trailers as git does", () => {
  const cases = [
    "Subject\n\nBeta-only: a\n",
    "Subject only Beta-only: a\n",
    "Beta-only: a\n",
    "Subject\n\nBeta-only: a\n\nLater prose.\n",
    "Subject\n\nSome prose line\nBeta-only: a\n",
    "Subject\n\nSome prose line\nother prose\nmore prose\nBeta-only: a\nSigned-off-by: x <x@example.com>\n",
    "Subject\n\nbeta-ONLY:  a  \nCo-Authored-By: c <c@example.com>\n",
    "Subject\n\nBeta-only: a\nBeta-only: b\n",
    "Subject\n\nBody.\n---\nMore.\n\nBeta-only: a\n",
    "Subject\n\nBeta-only: a\n---\nProse.\n",
    "Subject\n\nBeta-only: a\n#12 fixed\n",
    "Subject\n\none\ntwo\nthree\nfour\nBeta-only: a\n(cherry picked from commit 0123456789abcdef0123456789abcdef01234567)\n",
  ];
  for (const message of cases) {
    const r = spawnSync("git", ["interpret-trailers", "--parse", "--no-divider"], { input: message, encoding: "utf8" });
    const fromGit = r.stdout.split("\n").flatMap((l) => /^beta-only: *(.*[^ ]) *$/i.exec(l)?.[1] ?? []);
    assert.deepEqual(worker.trailerValues(message, "Beta-only"), fromGit, JSON.stringify(message));
  }
});
