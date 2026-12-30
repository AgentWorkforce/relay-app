// Small GitHub effects used by cloud-release.flow.ts. Decisions and waits live
// in the flow; no credentials, polling loops or release state live on the host.
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { mkdirSync, writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { withReleaseGithubToken, RELEASE_APP_SECRETS } from './release-github-auth.mjs';

export const REPO = 'AgentWorkforce/relay-app';
const sha = /^[0-9a-f]{40}$/;
// Match the host's numeric ledger and the publication verifier exactly.
const validId = value => ['number', 'string'].includes(typeof value) &&
  /^[1-9][0-9]{0,15}$/.test(String(value)) && Number.isSafeInteger(Number(value));
export function freshCiRun(run, now = Date.now()) {
  const created = Date.parse(run.created_at);
  // Match release-ci-evidence.py: seven days old, five minutes of clock skew.
  return Number.isFinite(created) && created <= now + 5 * 60_000 && now - created <= 7 * 24 * 60 * 60_000;
}
export function validate(input) {
  if (!input || !['prepare', 'publish', 'tick', 'inventory'].includes(input.operation)) throw Error('operation must be prepare, publish, tick or inventory');
  if (!['beta', 'stable'].includes(input.channel)) throw Error('channel must be beta or stable');
  if (!/^[a-zA-Z0-9-]{8,80}$/.test(input.requestId ?? '')) throw Error('a unique request ID is required');
  if (!/^(?:|[a-z0-9]+(?:-[a-z0-9]+)*)$/.test(input.profile ?? '') || (input.profile?.length ?? 0) > 40) throw Error('invalid profile');
  if (!/^[a-zA-Z0-9][a-zA-Z0-9._/-]{0,180}$/.test(input.ref ?? 'main') || (input.ref ?? '').includes('..')) throw Error('invalid source ref');
  for (const key of ['gateRunId', 'candidateRunId']) if (input[key] !== undefined && !validId(input[key])) throw Error(`invalid ${key}`);
  return input;
}
export function candidateIdentity(run, log) {
  if (run.repository?.full_name !== REPO || run.head_repository?.full_name !== REPO || run.path !== '.github/workflows/desktop-release.yml') throw Error('not a source-repository candidate producer');
  const source = [...log.matchAll(/\bSource ([0-9a-f]{40})\b/g)].map(m => m[1]);
  const version = [...log.matchAll(/\bReleasing v([0-9]{4}\.[0-9]{1,2}\.[0-9]+(?:-beta\.[0-9]+)?)\b/g)].map(m => m[1]);
  if (new Set(source).size !== 1 || new Set(version).size !== 1) throw Error('candidate has no unambiguous Source/version lines');
  if (run.event === 'workflow_dispatch' && source[0] !== run.head_sha) throw Error('candidate Source differs from dispatched commit');
  if (!['workflow_dispatch', 'workflow_run'].includes(run.event)) throw Error('unsupported candidate event');
  const profiles = [...log.matchAll(/\bProfile ([a-z0-9-]+)\b/g)].map(m => m[1]);
  const gates = [...log.matchAll(/\bCI run ([1-9][0-9]*)\b/g)].map(m => Number(m[1]));
  if (!validId(run.id) || !gates.every(validId)) throw Error('invalid candidate or gate run id');
  if (new Set(profiles).size > 1 || new Set(gates).size > 1) throw Error('candidate has ambiguous profile/CI identity');
  return { candidateRunId: run.id, sourceSha: source[0], version: version[0], channel: version[0].includes('-beta.') ? 'beta' : 'stable', profile: profiles[0] ?? '', gateRunId: gates[0] };
}
export function assertReadiness(receipt, tree) {
  if (!receipt || receipt.sourceTree !== tree || receipt.reviewReported !== true || receipt.openBlockers !== 0 || receipt.blockerFixesReviewed !== true || receipt.localCiPassed !== true || !/^[a-zA-Z0-9-]{1,100}$/.test(receipt.reviewRunId ?? '')) throw Error('the lead must attest a reported review, no open blockers, reviewed blocker fixes and green local CI for this exact tree');
}
export const RETRY_TESTS = new Set([
  'probe_copy::tests::a_missing_or_older_copy_is_replaced_and_an_identical_one_kept',
  'session_navigation::native::output::tests::deadline_closes_reader_without_waiting_for_or_killing_a_descendant',
]);
export function knownFlake(log) {
  const failures = [...log.matchAll(/\btest ([\w:]+) \.\.\. FAILED/g)].map(m => m[1]);
  return failures.length > 0 && failures.every(name => RETRY_TESTS.has(name)) && !/error: could not compile|error\[E[0-9]+\]/.test(log);
}
export function matchingRun(runs, title, sourceSha) {
  const matches = runs.filter(run => run.display_title === title && (!sourceSha || run.head_sha === sourceSha) && run.event === 'workflow_dispatch');
  if (matches.length > 1) throw Error(`ambiguous workflow dispatch for ${title}; refusing another dispatch`);
  return matches[0];
}
// The beta-only release check, agent/release.sh's beta_guard for the Cloud
// flow (docs/beta-features.md#the-release-check). Keys are the backticked
// first cells of the `| Key | Feature |` table.
export function betaFeatureKeys(doc) {
  const keys = new Set(); let table = false;
  for (const line of (doc ?? '').split('\n')) {
    if (/^\| *Key *\| *Feature *\|/.test(line)) { table = true; continue; }
    if (!table) continue;
    if (!line.startsWith('|')) break;
    const key = /^\| *`([a-z0-9-]*)` *\|/.exec(line);
    if (key) keys.add(key[1]);
  }
  return keys;
}
// Values of one trailer key (case-insensitive), read as git does: the last
// paragraph after the subject, when every line in it is a trailer or a
// continuation, or a quarter are and one is a Signed-off-by or cherry-pick line.
export function trailerValues(message, key) {
  const paragraphs = message.replace(/\r/g, '').trimEnd().split(/\n[ \t]*\n/);
  if (paragraphs.length < 2) return [];
  const lines = paragraphs.at(-1).split('\n');
  const trailer = /^([A-Za-z0-9-]+)[ \t]*:[ \t]*(.*)$/;
  const entries = [];
  let others = 0, generated = false, picked = 0;
  for (const line of lines) {
    if (/^[ \t]/.test(line) && entries.length) { entries.at(-1).value += ' ' + line.trim(); continue; }
    if (line.startsWith('#')) continue;
    if (line.startsWith('(cherry picked from commit ')) { generated = true; picked++; continue; }
    const match = trailer.exec(line);
    if (match) { entries.push({ key: match[1], value: match[2] }); if (/^signed-off-by$/i.test(match[1])) generated = true; }
    else others++;
  }
  if (!entries.length || (others && !(generated && (entries.length + picked) * 3 >= others))) return [];
  return entries.filter(entry => entry.key.toLowerCase() === key.toLowerCase()).map(entry => entry.value.trim()).filter(Boolean);
}
// The line `git revert` writes, alone on its line: a commit that only quotes
// the words in prose reverts nothing.
const REVERTS = /^This reverts commit ([0-9a-f]{40})\.?$/gm;
/** commits newest first, [{ sha, message }]; returns [{ sha, subject, key }] that refuse stable. */
export function betaGuardViolations(commits, doc) {
  const keys = betaFeatureKeys(doc);
  const cancelled = new Set(); const graduated = new Set(); const bad = [];
  for (const { sha: commitSha, message } of commits) {
    if (cancelled.has(commitSha)) continue;
    for (const match of message.matchAll(REVERTS)) cancelled.add(match[1]);
    for (const key of trailerValues(message, 'Beta-graduated')) graduated.add(key);
    for (const key of trailerValues(message, 'Beta-only')) {
      if (!graduated.has(key) && !keys.has(key)) bad.push({ sha: commitSha, subject: message.split('\n')[0], key });
    }
  }
  return bad;
}
/** Commits committed before this are not held to the declare rule. release.sh's `since` is the same moment. */
export const DECLARE_SINCE = '2027-01-15T00:00:00Z';
const bullets = text => text.split('\n').filter(line => /^[-*] \S/.test(line));
/** The bullets `after` has that `before` did not, counted by occurrence: a moved bullet is not new. */
export function newChangelogNotes(before, after) {
  const had = new Map();
  for (const line of bullets(before)) had.set(line, (had.get(line) ?? 0) + 1);
  return bullets(after).filter(line => { const left = had.get(line) ?? 0; if (left) had.set(line, left - 1); return !left; });
}
/**
 * commits newest first, [{ sha, message, date, parent }] (date the committer
 * date, parent the first parent's sha or undefined). source reads the
 * repository: touchesChangelog(sha) and changelogAt(sha), '' when the file
 * is absent. Returns [{ sha, message, ruled, addsNote }] for
 * undeclaredNoteCommits: ruled from DECLARE_SINCE on, addsNote when the
 * commit's changelog has a bullet its parent's did not. A bullet deleted or
 * reworded later still counts: what the commit shipped may still be there.
 */
export function ruledNoteCommits(commits, source) {
  return commits.map(({ sha: commitSha, message, date, parent }) => {
    const ruled = Date.parse(date) >= Date.parse(DECLARE_SINCE);
    const addsNote = ruled && source.touchesChangelog(commitSha)
      && newChangelogNotes(parent ? source.changelogAt(parent) : '', source.changelogAt(commitSha)).length > 0;
    return { sha: commitSha, message, ruled, addsNote };
  });
}
/**
 * commits newest first, [{ sha, message, ruled, addsNote }]. Returns
 * [{ sha, subject }] that refuse stable: release.sh's undeclared list. A
 * reverted commit's trailers and reverts do not count; its note still needs
 * a declaration.
 */
export function undeclaredNoteCommits(commits, resolvePrefix) {
  const cancelled = new Set(); const declared = new Set(); const bad = [];
  for (const { sha: commitSha, message, ruled, addsNote } of commits) {
    let said = declared.has(commitSha);
    if (!cancelled.has(commitSha)) {
      for (const match of message.matchAll(REVERTS)) cancelled.add(match[1]);
      if ([...trailerValues(message, 'Beta-only'), ...trailerValues(message, 'Beta-graduated')].some(key => /^[a-z0-9-]+$/.test(key))) said = true;
      for (const value of trailerValues(message, 'Stable')) {
        if (/^yes$/i.test(value)) said = true;
        else if (/^[0-9a-f]{7,40}$/.test(value)) {
          const matches = commits.filter(entry => entry.sha.startsWith(value));
          // The live caller also resolves abbreviations across the repository,
          // including objects outside the release range. Never infer on API error.
          if (matches.length === 1 && (value.length === 40 || !resolvePrefix || resolvePrefix(value) === matches[0].sha)) declared.add(matches[0].sha);
        }
      }
    }
    if (ruled && addsNote && !said) bad.push({ sha: commitSha, subject: message.split('\n')[0] });
  }
  return bad;
}
const stableTag = /^refs\/tags\/released-v([0-9]{4})\.([0-9]+)\.([0-9]+)$/;
function betaGuard(sourceSha) {
  const refs = [];
  for (let page = 1; ; page++) { const batch = api(`git/matching-refs/tags/released-v?per_page=100&page=${page}`); refs.push(...batch); if (batch.length < 100) break; }
  const tags = refs.map(ref => ({ name: ref.ref.slice('refs/tags/'.length), version: stableTag.exec(ref.ref)?.slice(1).map(Number) }))
    .filter(tag => tag.version).sort((a, b) => b.version[0] - a.version[0] || b.version[1] - a.version[1] || b.version[2] - a.version[2]);
  let base; let commits = [];
  for (const tag of tags) {
    const first = api(`compare/${encodeURIComponent(tag.name)}...${sourceSha}?per_page=100&page=1`);
    if (first.status !== 'ahead' && first.status !== 'identical') continue;
    base = tag.name; commits = [...first.commits];
    for (let page = 2; commits.length < first.total_commits; page++) {
      const batch = api(`compare/${encodeURIComponent(tag.name)}...${sourceSha}?per_page=100&page=${page}`).commits;
      if (!batch.length) throw Error(`beta check: compare ${base}...${sourceSha} listed ${commits.length} of ${first.total_commits} commits; refusing`);
      commits.push(...batch);
    }
    commits.reverse(); // compare lists oldest first
    break;
  }
  if (!base) {
    for (let page = 1; page <= 10; page++) {
      const batch = api(`commits?sha=${sourceSha}&per_page=100&page=${page}`);
      commits.push(...batch);
      if (batch.length < 100) break;
    }
  }
  let doc = '';
  try { doc = Buffer.from(api(`contents/docs/beta-features.md?ref=${sourceSha}`).content ?? '', 'base64').toString('utf8'); }
  catch (error) { if (!String(error.stderr).includes('404')) throw error; }
  const bad = betaGuardViolations(commits.map(entry => ({ sha: entry.sha, message: entry.commit.message })), doc);
  if (bad.length) throw Error(`refusing stable: these beta-only commits since ${base ?? 'the last 1000 commits'} have no row in docs/beta-features.md at ${sourceSha} (ungated, or graduated without a Beta-graduated trailer): ${bad.map(entry => `${entry.sha.slice(0, 12)} ${entry.subject} (Beta-only: ${entry.key})`).join('; ')}`);
  const changelogs = new Map();
  const checked = ruledNoteCommits(commits.map(entry => ({ sha: entry.sha, message: entry.commit.message, date: entry.commit.committer.date, parent: entry.parents[0]?.sha })), {
    // GitHub pages a commit's files: every page is read, so a large commit is not guessed at.
    touchesChangelog: commitSha => {
      for (let page = 1; ; page++) {
        const files = api(`commits/${commitSha}?per_page=100&page=${page}`).files ?? [];
        if (files.some(file => file.filename === 'CHANGELOG.md')) return true;
        if (files.length < 100) return false;
      }
    },
    // The file itself, not a patch: GitHub leaves large patches out.
    changelogAt: commitSha => {
      if (!changelogs.has(commitSha)) {
        // Untrimmed: a bullet's trailing spaces are part of the line release.sh compares.
        try { changelogs.set(commitSha, execFileSync('gh', ['api', '-H', 'Accept: application/vnd.github.raw', `repos/${REPO}/contents/CHANGELOG.md?ref=${commitSha}`], { encoding: 'utf8', env: env(), maxBuffer: 64 * 1024 * 1024, stdio: ['pipe', 'pipe', 'pipe'] })); }
        catch (error) { if (!String(error.stderr).includes('404')) throw error; changelogs.set(commitSha, ''); }
      }
      return changelogs.get(commitSha);
    },
  });
  const undeclared = undeclaredNoteCommits(checked, prefix => commit(prefix).sha);
  if (undeclared.length) throw Error(`refusing stable: these commits since ${base ?? 'the last 1000 commits'} add a changelog note without saying which channel it is for (end the commit message with \`Stable: yes\` or \`Beta-only: <key>\`; for a commit already on main, land a commit whose message ends with \`Stable: <its sha>\` once it is ready for stable): ${undeclared.map(entry => `${entry.sha.slice(0, 12)} ${entry.subject}`).join('; ')}`);
}
const env = () => {
  if (!process.env.DESKTOP_RELEASE_GH_TOKEN) throw Error('Cloud release credential DESKTOP_RELEASE_GH_TOKEN is not configured');
  const child = { ...process.env, GH_TOKEN: process.env.DESKTOP_RELEASE_GH_TOKEN };
  for (const name of [...RELEASE_APP_SECRETS, 'DESKTOP_RELEASE_GH_TOKEN', 'GITHUB_TOKEN']) delete child[name];
  return child;
};
const rawCommand = (bin, args, input) => execFileSync(bin, args, { encoding: 'utf8', input, env: env(), maxBuffer: 64 * 1024 * 1024, stdio: ['pipe', 'pipe', 'pipe'] });
const command = (...args) => rawCommand(...args).trim();
const api = (path, body) => {
  const out = command('gh', ['api', `repos/${REPO}/${path}`, ...(body === undefined ? [] : ['--method', 'POST', '--input', '-'])], body === undefined ? undefined : JSON.stringify(body));
  return out ? JSON.parse(out) : {};
};
// Resolve against reviewed main even when resuming an older flow after a human wait.
function candidateExclusions() {
  const data = JSON.parse(rawCommand('gh', ['api', `repos/${REPO}/contents/agent/candidate-exclusions.json?ref=refs/heads/main`, '-H', 'Accept: application/vnd.github.raw+json']));
  if (!Array.isArray(data) || !data.every(value => typeof value === 'string' && validId(value)) || new Set(data).size !== data.length) throw Error('invalid candidate exclusions');
  return new Set(data);
}
function checkCandidate(value, excluded) {
  if (!validId(value)) throw Error('invalid candidate run id');
  if (excluded.has(String(value))) throw Error(`candidate run ${value} is excluded from promotion`);
}
const run = runId => {
  if (!validId(runId)) throw Error('invalid workflow run id');
  return api(`actions/runs/${runId}`);
};
const jobs = (runId, attempt) => {
  const path = attempt ? `attempts/${attempt}/jobs?` : 'jobs?filter=latest&';
  const all = []; let page = 1;
  for (;;) { const batch = api(`actions/runs/${runId}/${path}per_page=100&page=${page++}`).jobs; all.push(...batch); if (batch.length < 100) return all; }
};
const commit = ref => api(`commits/${encodeURIComponent(ref)}`);
const ciEvidence = (runId, sourceSha) => {
  if (!validId(runId)) throw Error('invalid CI run id');
  return JSON.parse(command('python3', ['scripts/release-ci-evidence.py', '--run-id', String(runId), '--source-sha', sourceSha]));
};
const identity = candidateRunId => {
  const producer = run(candidateRunId);
  if (String(producer.id) !== String(candidateRunId)) throw Error('candidate run mismatch');
  const resolve = jobs(candidateRunId).filter(job => job.name === 'Resolve version');
  if (resolve.length !== 1 || resolve[0].conclusion !== 'success') throw Error('candidate has not resolved its identity');
  return { ...candidateIdentity(producer, command('gh', ['api', `repos/${REPO}/actions/jobs/${resolve[0].id}/logs`])), status: producer.status, conclusion: producer.conclusion };
};
const list = workflow => api(`actions/workflows/${workflow}/runs?per_page=100`).workflow_runs;
export function dispatchInputs(phase, input, plan) {
  const digest = createHash('sha256').update(JSON.stringify({ phase, source: plan.sourceSha, candidate: plan.candidateRunId, gate: plan.gateRunId, channel: input.channel, profile: input.profile ?? '' })).digest('hex').slice(0, 16);
  const requestRoot = input.operation === 'tick' ? `tick-${plan.sourceSha}-${input.channel}-${input.profile || 'default'}` : input.requestId;
  const request = `${requestRoot}-${phase}-${digest}`;
  const inputs = { 'request-id': request };
  if (phase === 'gate') Object.assign(inputs, { 'full-matrix': 'true', 'force-all': 'true', 'skip-packages': 'true' });
  if (phase === 'prepare') Object.assign(inputs, { channel: input.channel, profile: input.profile ?? '', 'prepare-only': 'true', 'ci-run-id': String(plan.gateRunId), 'expected-source-sha': plan.sourceSha });
  if (phase === 'promote') Object.assign(inputs, { channel: input.channel, profile: input.profile ?? '', version: plan.version, 'candidate-run-id': String(plan.candidateRunId) });
  return inputs;
}
// A job can fail *after* publishing. Keep successful destinations visible
// even when another step fails. A failed write is never evidence of no write.
export function promotionReceipt(attemptJobs) {
  function only(items, name) {
    const matches = items?.filter(item => item.name === name);
    return matches?.length === 1 ? matches[0] : undefined;
  }
  function outcome(job, name) {
    const result = only(job?.steps, name)?.conclusion;
    return result === 'success' ? 'published' : result === 'skipped' ? 'skipped' : 'unknown';
  }
  const primary = only(attemptJobs, 'Verify and publish prepared candidate');
  const bridge = only(attemptJobs, 'Publish the candidate to the bridge repository');
  const pullRequest = only(primary?.steps, 'Prepare the pull feed request')?.conclusion;
  // Older workers could report success for a dry run or a version collision.
  // Require both the separate dry-run step and matching envelope evidence.
  const publish = outcome(primary, 'Publish prepared assets to the cloud feed');
  const retained = only(primary?.steps, 'Keep the published envelope')?.conclusion === 'success' &&
    only(primary?.steps, 'Confirm published envelope retention')?.conclusion === 'success';
  const feed = publish === 'published' && (pullRequest !== 'skipped' || !retained) ? 'unknown' : publish;
  const destinations = {
    github: outcome(primary, 'Publish prepared assets'),
    feed,
    pull: outcome(primary, 'Publish the pull bundle'),
    bridge: bridge?.conclusion === 'skipped' ? 'skipped' :
      feed === 'published' ? outcome(bridge, 'Publish prepared assets') : 'unknown',
  };
  // Cloud does not request a bridge. Exactly one primary destination is required.
  const states = Object.values(destinations);
  const complete = primary?.conclusion === 'success' && bridge?.conclusion === 'skipped' &&
    !states.includes('unknown') && states.filter(state => state === 'published').length === 1 &&
    pullRequest === (destinations.pull === 'published' ? 'success' : 'skipped');
  return { destinations, complete };
}
export function perform(action, payload) {
  const { input, plan = {}, phase, runId } = payload;
  if (input) validate(input);
  if (action === 'check-candidate' || (action === 'dispatch' && phase === 'promote')) {
    checkCandidate(plan.candidateRunId, candidateExclusions());
    if (action === 'check-candidate') return { eligible: true };
  }
  if (action === 'inventory') {
    const excluded = candidateExclusions();
    const rows = [];
    for (const producer of list('desktop-release.yml')) {
      if (excluded.has(String(producer.id))) continue;
      try { const row = identity(producer.id); if (row.channel === input.channel && row.profile === (input.profile ?? '')) rows.push(row); } catch { /* incomplete identity is not a candidate */ }
    }
    return rows;
  }
  if (action === 'resolve') {
    if (input.operation === 'publish') {
      const excluded = candidateExclusions();
      let candidateRunId = input.candidateRunId;
      if (!candidateRunId) {
        for (const producer of list('desktop-release.yml').filter(r => r.conclusion === 'success' && !excluded.has(String(r.id)))) {
          try { const row = identity(producer.id); if (row.channel === input.channel && row.profile === (input.profile ?? '')) { candidateRunId = row.candidateRunId; break; } } catch { /* skipped producer or unreadable logs is never a candidate */ }
        }
      }
      if (!candidateRunId) throw Error('no ready candidate; prepare one first');
      checkCandidate(candidateRunId, excluded);
      const row = identity(candidateRunId);
      if (row.status !== 'completed' || row.conclusion !== 'success') throw Error('candidate is not ready; wait for its existing Cloud/Actions run');
      if (row.channel !== input.channel || row.profile !== (input.profile ?? '')) throw Error('candidate channel/profile mismatch');
      const sourceTree = commit(row.sourceSha).commit.tree.sha;
      assertReadiness(input.readiness, sourceTree);
      if (row.channel === 'stable') betaGuard(row.sourceSha);
      return { ...row, sourceTree, gateRunId: input.gateRunId ?? row.gateRunId };
    }
    const source = commit(input.ref ?? 'main');
    if (!sha.test(source.sha)) throw Error('source did not resolve to a commit');
    const plan = { sourceSha: source.sha, sourceTree: source.commit.tree.sha, ref: input.ref ?? 'main', gateRunId: input.gateRunId };
    if (input.operation === 'tick') {
      const excluded = candidateExclusions();
      // Inventory is reconstructed from immutable producers, not host JSON.
      for (const producer of list('desktop-release.yml')) {
        if (excluded.has(String(producer.id))) continue;
        if (producer.status === 'completed' && producer.conclusion !== 'success') continue;
        try { const row = identity(producer.id); if (row.channel === input.channel && row.profile === (input.profile ?? '')) {
          if (row.sourceSha === source.sha) return { ...plan, ...row, current: true };
          if (producer.conclusion === 'success') {
            const diff = api(`compare/${row.sourceSha}...${source.sha}`);
            if (diff.status === 'ahead' && diff.files?.length < 300) {
              const lanes = command('python3', ['scripts/ci-changes.py'], diff.files.flatMap(file => [file.filename, ...(file.previous_filename ? [file.previous_filename] : [])]).join('\0') + '\0');
              if (!lanes.includes('=true')) return { ...plan, ...row, current: true };
            }
          }
          break; // newest candidate of this channel/profile decides
        } } catch { /* no complete candidate */ }
      }
    }
    if (!plan.gateRunId) {
      const green = api(`actions/workflows/desktop-ci.yml/runs?head_sha=${source.sha}&branch=main&event=push&status=success&per_page=20`).workflow_runs;
      const reusable = green.find(run => freshCiRun(run));
      if (reusable && validId(reusable.id)) plan.gateRunId = reusable.id;
    }
    return plan;
  }
  if (action === 'dispatch') {
    const workflow = { gate: 'desktop-ci.yml', prepare: 'desktop-release.yml', promote: 'desktop-promote.yml' }[phase];
    if (!workflow) throw Error('invalid worker phase');
    const ref = phase === 'promote' ? 'main' : plan.ref;
    const expected = phase === 'promote' ? commit('main').sha : plan.sourceSha;
    if (phase !== 'promote' && commit(ref).sha !== expected) throw Error('source ref moved; resolve and gate the new source in a new flow');
    const inputs = dispatchInputs(phase, input, plan);
    const runs = list(workflow);
    let title = `cloud-release/${inputs['request-id']}`;
    let existing = matchingRun(runs, title, phase === 'promote' ? undefined : expected);
    if (phase === 'prepare' && existing) {
      const excluded = candidateExclusions();
      // One deterministic replacement for a *known* excluded tick producer.
      // Never rotate a reservation on timeout, unknown identity or POST error.
      if (input.operation === 'tick' && validId(existing.id) && excluded.has(String(existing.id))) {
        inputs['request-id'] += '-replacement';
        title = `cloud-release/${inputs['request-id']}`;
        existing = matchingRun(runs, title, expected);
      }
      if (existing) checkCandidate(existing.id, excluded);
    }
    if (existing) return { runId: existing.id };
    // GitHub dispatch has no idempotency key. Reserve an atomic, durable ref
    // before POST. A lost response never causes a second dispatch: a retry
    // only discovers the admitted run, or stops for an operator to inspect.
    const lock = `release-requests/${inputs['request-id']}`;
    let reserved = false;
    try { api('git/refs', { ref: `refs/heads/${lock}`, sha: plan.sourceSha }); reserved = true; }
    catch (error) {
      if (!String(error.stderr).includes('422')) throw error;
      const held = api(`git/ref/heads/${lock}`);
      if (held.object.sha !== plan.sourceSha) throw Error('request reservation points to another source');
    }
    if (reserved) api(`actions/workflows/${workflow}/dispatches`, { ref, inputs });
    return { title, workflow, sourceSha: phase === 'promote' ? undefined : expected };
  }
  if (action === 'find') {
    const found = matchingRun(list(payload.dispatch.workflow), payload.dispatch.title, payload.dispatch.sourceSha);
    if (found && payload.dispatch.workflow === 'desktop-release.yml') checkCandidate(found.id, candidateExclusions());
    return found ? { runId: found.id } : {};
  }
  if (action === 'inspect') { const current = run(runId); return { status: current.status, conclusion: current.conclusion, attempt: current.run_attempt }; }
  if (action === 'verify-gate') return ciEvidence(plan.gateRunId, plan.sourceSha);
  if (action === 'candidate') {
    const row = identity(runId);
    checkCandidate(runId, candidateExclusions());
    if (row.status !== 'completed' || row.conclusion !== 'success' || row.sourceSha !== plan.sourceSha || row.channel !== input.channel || row.profile !== (input.profile ?? '')) throw Error('producer is not a successful candidate of the expected source/channel/profile');
    return row;
  }
  if (action === 'retry') {
    // Only CI can be retried. Recheck its associated producer, including the
    // overlapping prepare run, immediately before the single failed-job POST.
    if (phase !== 'gate' || !validId(runId) || String(plan.gateRunId) !== String(runId)) return { retried: false };
    const current = run(runId);
    if (String(current.id) !== String(runId) || current.path !== '.github/workflows/desktop-ci.yml' ||
        current.repository?.full_name !== REPO || current.head_repository?.full_name !== REPO ||
        current.head_sha !== plan.sourceSha || !['push', 'workflow_dispatch'].includes(current.event)) return { retried: false };
    if (current.status !== 'completed' || current.conclusion !== 'failure' || current.run_attempt !== 1) return { retried: false };
    const failed = jobs(runId).filter(job => job.conclusion === 'failure');
    if (!failed.length || failed.some(job => !knownFlake(command('gh', ['api', `repos/${REPO}/actions/jobs/${job.id}/logs`])))) return { retried: false };
    checkCandidate(plan.candidateRunId, candidateExclusions());
    api(`actions/runs/${runId}/rerun-failed-jobs`, {});
    return { retried: true };
  }
  if (action === 'tag') {
    if (!validId(runId) || !validId(plan.candidateRunId) || input.operation !== 'publish') throw Error('invalid promotion identity');
    const promoted = run(runId);
    const title = `cloud-release/${dispatchInputs('promote', input, plan)['request-id']}`;
    if (String(promoted.id) !== String(runId) || promoted.path !== '.github/workflows/desktop-promote.yml' ||
        promoted.repository?.full_name !== REPO || promoted.head_repository?.full_name !== REPO ||
        promoted.head_branch !== 'main' || promoted.event !== 'workflow_dispatch' || promoted.display_title !== title ||
        promoted.status !== 'completed' || promoted.run_attempt !== 1) {
      return { tagged: false, reconcile: 'unverified promotion or multiple attempts' };
    }
    let receipt;
    try { receipt = promotionReceipt(jobs(runId, promoted.run_attempt)); }
    catch { return { tagged: false, reconcile: 'destination evidence unavailable' }; }
    const { destinations } = receipt;
    if (!receipt.complete || promoted.conclusion !== 'success') return { tagged: false, destinations, reconcile: 'incomplete promotion' };
    function authorized() {
      try { checkCandidate(plan.candidateRunId, candidateExclusions()); return true; }
      catch { return false; }
    }
    const refused = { tagged: false, destinations, reconcile: 'candidate excluded or policy unavailable' };
    if (!authorized()) return refused;
    if (input.profile) return { tagged: false, destinations };
    const tag = `released-v${plan.version}`;
    // An annotated tag is created once. Existing tags are peeled and checked,
    // never force-updated, including after a lost response or flow restart.
    let existing;
    try { existing = api(`git/ref/tags/${tag}`); } catch (error) { if (!String(error.stderr).includes('404')) throw error; }
    if (existing) {
      let object = existing.object;
      while (object.type === 'tag') object = api(`git/tags/${object.sha}`).object;
      if (object.sha !== plan.sourceSha) throw Error('released tag points elsewhere; refusing to move it');
    } else {
      // Policy may change during lookup or between the two writes. A tag
      // object alone is not a shipped ref and never authorizes its creation.
      if (!authorized()) return refused;
      const annotated = api('git/tags', { tag, message: `relay-app v${plan.version}; candidate ${plan.candidateRunId}, promote ${runId}`, object: plan.sourceSha, type: 'commit' });
      if (!authorized()) return refused;
      api('git/refs', { ref: `refs/tags/${tag}`, sha: annotated.sha });
    }
    return { tagged: true, tag, destinations };
  }
  if (action === 'result') {
    mkdirSync('release-state', { recursive: true });
    const result = payload.result;
    if (result.status === 'published' && result.channel === 'stable' && !result.profile) {
      const directory = `release-state/promoted/v${result.version}`;
      command('gh', ['run', 'download', String(result.promoteRunId), '--repo', REPO, '--name', `promoted-changelog-v${result.version}`, '--dir', directory]);
    }
    writeFileSync('release-state/result.json', JSON.stringify(result, null, 2) + '\n');
    return result;
  }
  throw Error(`unknown release worker action: ${action}`);
}
if (process.argv[1] === fileURLToPath(import.meta.url)) {
  try {
    const result = await withReleaseGithubToken(token => {
      process.env.DESKTOP_RELEASE_GH_TOKEN = token;
      try { return perform(process.argv[2], JSON.parse(Buffer.from(process.argv[3], 'base64').toString('utf8'))); }
      finally { delete process.env.DESKTOP_RELEASE_GH_TOKEN; }
    });
    console.log(JSON.stringify(result));
  }
  catch (error) { console.error(error.message); process.exitCode = 1; }
}
