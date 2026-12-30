import test from 'node:test';
import assert from 'node:assert/strict';
import { REPO, promotionReceipt, undeclaredNoteCommits, validate, candidateIdentity, assertReadiness, knownFlake, matchingRun, dispatchInputs, freshCiRun } from './release-worker.mjs';
import { requestFromArgs, submission } from './release-launcher.mjs';
const input = { operation: 'prepare', channel: 'stable', requestId: 'request-12345', ref: 'main' };
const plan = { sourceSha: 'a'.repeat(40), sourceTree: 'b'.repeat(40), gateRunId: 123, candidateRunId: 456, version: '2026.11.5' };
test('discovered CI freshness matches the verifier boundaries, including invalid clocks', () => {
  const now = Date.parse('2026-11-11T00:00:00Z');
  for (const [age, expected] of [[7 * 86400_000, true], [7 * 86400_000 + 1, false], [-5 * 60_000, true], [-5 * 60_000 - 1, false]]) {
    assert.equal(freshCiRun({ created_at: new Date(now - age).toISOString() }, now), expected);
  }
  assert.equal(freshCiRun({ created_at: 'invalid' }, now), false);
});
test('candidate identity uses the Source line, never an automatic run newer head SHA', () => {
  const producer = { id: 45, repository: { full_name: REPO }, head_repository: { full_name: REPO }, path: '.github/workflows/desktop-release.yml', event: 'workflow_run', head_sha: 'd'.repeat(40) };
  const log = `Releasing v2026.11.5\nSource ${plan.sourceSha}\nCI run 123\n`;
  assert.equal(candidateIdentity(producer, log).sourceSha, plan.sourceSha);
  assert.throws(() => candidateIdentity({ ...producer, event: 'workflow_dispatch' }, log), /differs/);
  assert.throws(() => candidateIdentity(producer, log + `Source ${'f'.repeat(40)}\n`), /unambiguous/);
  assert.throws(() => candidateIdentity({ ...producer, repository: { full_name: 'fork/repo' } }, log));
});
test('readiness must be an explicit lead attestation for the exact tree', () => {
  const receipt = { sourceTree: plan.sourceTree, reviewRunId: 'cloud-round-1', reviewReported: true, openBlockers: 0, blockerFixesReviewed: true, localCiPassed: true };
  assert.doesNotThrow(() => assertReadiness(receipt, plan.sourceTree));
  for (const [name, value] of [['sourceTree', 'wrong'], ['reviewReported', false], ['openBlockers', 1], ['blockerFixesReviewed', false], ['localCiPassed', false]]) assert.throws(() => assertReadiness({ ...receipt, [name]: value }, plan.sourceTree));
  assert.throws(() => assertReadiness(undefined, plan.sourceTree));
});
test('only named known flaky failures qualify; mixed failures and compilation errors stop', () => {
  const log = 'test probe_copy::tests::a_missing_or_older_copy_is_replaced_and_an_identical_one_kept ... FAILED';
  assert.equal(knownFlake(log), true);
  assert.equal(knownFlake(log + '\ntest real::bug ... FAILED'), false);
  assert.equal(knownFlake(log + '\nerror: could not compile'), false);
  assert.equal(knownFlake('transport failed'), false);
});
test('request correlation binds candidate, channel, profile and gate; no newest-run guessing', () => {
  const fields = dispatchInputs('prepare', input, plan);
  assert.equal(fields['ci-run-id'], '123');
  assert.equal(fields['expected-source-sha'], plan.sourceSha);
  assert.equal(fields['prepare-only'], 'true');
  assert.notEqual(fields['request-id'], dispatchInputs('prepare', { ...input, profile: 'acme' }, plan)['request-id']);
  assert.notEqual(fields['request-id'], dispatchInputs('prepare', input, { ...plan, gateRunId: 124 })['request-id']);
  assert.equal(dispatchInputs('gate', { ...input, operation: 'tick' }, plan)['request-id'], dispatchInputs('gate', { ...input, operation: 'tick', requestId: 'different-request' }, plan)['request-id']);
  const run = { id: 1, display_title: 'title', head_sha: plan.sourceSha, event: 'workflow_dispatch' };
  assert.equal(matchingRun([run, { ...run, display_title: 'other', id: 2 }], 'title', plan.sourceSha).id, 1);
  assert.throws(() => matchingRun([run, run], 'title', plan.sourceSha), /ambiguous/);
});
test('bridge parses existing commands and refuses publication without readiness', () => {
  assert.equal(requestFromArgs(['prepare', 'stable', 'hotfix/2026.11.4-fix', '--gate', '123'], undefined, 'request-12345').gateRunId, '123');
  assert.throws(() => requestFromArgs(['stable', '--run', '456']), /readiness/);
  assert.throws(() => requestFromArgs(['prepare', 'stable', 'main', '--force', 'true']), /unknown/);
  assert.throws(() => validate({ ...input, ref: 'main;bad' }));
  assert.throws(() => validate({ ...input, candidateRunId: '-1' }));
  assert.equal(submission('{"ok":true,"runId":"cloud-1"}').runId, 'cloud-1');
  assert.throws(() => submission('{"ok":false,"code":"cloud_unreachable"}'), /Do not resubmit blindly/);
});

// Exercise the actual effect helper against a local fake GitHub executable.
// No network, workflow dispatch, tag mutation or real credential is used.
import { mkdtempSync, mkdirSync, writeFileSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { spawnSync } from 'node:child_process';
function effectsFixture(overrides = {}) {
  const root = mkdtempSync(join(tmpdir(), 'release-effects-')); const statePath = join(root, 'state.json');
  writeFileSync(statePath, JSON.stringify({ calls: [], refs: {}, sourceSha: plan.sourceSha, runs: [], ...overrides }));
  const script = `#!/usr/bin/env node
const fs=require('node:fs'); const s=JSON.parse(fs.readFileSync(process.env.FAKE_GITHUB,'utf8'));
if(['DESKTOP_RELEASE_GH_APP_ID','DESKTOP_RELEASE_GH_INSTALLATION_ID','DESKTOP_RELEASE_GH_APP_PRIVATE_KEY','DESKTOP_RELEASE_GH_TOKEN','GITHUB_TOKEN'].some(k=>process.env[k])){console.error('App credentials leaked to subprocess');process.exit(1);}
const argv=process.argv.slice(2); const path=argv[1]; const body=argv.includes('--input')?JSON.parse(fs.readFileSync(0,'utf8')):undefined;
s.calls.push({path,body}); let out={}; let failure='';
if(Object.hasOwn(s.responses??{},path)){const response=s.responses[path];if(response.error)failure=response.error;else out=response;}
else if(path.includes('/commits/'))out={sha:s.sourceSha,commit:{tree:{sha:'${plan.sourceTree}'}}};
else if(path.includes('/actions/workflows/')&&path.includes('/runs?'))out={workflow_runs:s.runs};
else if(path.endsWith('/git/refs')) { if(s.refs[body.ref])failure='HTTP 422';else s.refs[body.ref]=body.sha; }
else if(path.includes('/git/ref/heads/'))out={object:{sha:s.refs['refs/heads/'+path.split('/git/ref/heads/')[1]]}};
else if(path.includes('/actions/runs/'))out=s.producer??{};
else if(path.includes('/git/ref/tags/'))out={object:{type:'commit',sha:'f'.repeat(40)}};
if(s.after?.[path]) Object.assign(s.responses,s.after[path]);
fs.writeFileSync(process.env.FAKE_GITHUB,JSON.stringify(s)); if(failure){console.error(failure);process.exit(1)}console.log(typeof out==='string'?out:JSON.stringify(out));
`;
  writeFileSync(join(root, 'gh'), script, { mode: 0o755 });
  return {
    // Authentication has its own HTTP/JWT tests. Exercise the real synchronous
    // effects behind that boundary with a fake token and executable here.
    call(action, payload, token = 'fake-only') { return spawnSync(process.execPath, ['--input-type=module', '-e', `import { perform } from './flows/lib/release-worker.mjs'; try { console.log(JSON.stringify(perform(process.argv[1], JSON.parse(Buffer.from(process.argv[2], 'base64').toString())))); } catch (e) { console.error(e.message); process.exitCode=1; }`, action, Buffer.from(JSON.stringify(payload)).toString('base64')], { cwd: new URL('../..', import.meta.url), encoding: 'utf8', env: { ...process.env, PATH: `${root}:${process.env.PATH}`, FAKE_GITHUB: statePath, DESKTOP_RELEASE_GH_TOKEN: token, DESKTOP_RELEASE_GH_APP_PRIVATE_KEY: 'must-not-reach-child', GITHUB_TOKEN: 'unrelated' } }); },
    update(patch) { writeFileSync(statePath, JSON.stringify({ ...this.state(), ...patch })); },
    state() { return JSON.parse(readFileSync(statePath, 'utf8')); },
    close() { rmSync(root, { recursive: true, force: true }); },
  };
}
test('an uncertain dispatch can be discovered but never POSTed a second time', () => {
  const fx = effectsFixture();
  try {
    const first = fx.call('dispatch', { input, plan, phase: 'prepare' });
    assert.equal(first.status, 0, first.stderr);
    // Simulate an admitted dispatch whose worker is not yet visible.
    const second = fx.call('dispatch', { input, plan, phase: 'prepare' });
    assert.equal(second.status, 0, second.stderr);
    assert.deepEqual(JSON.parse(second.stdout), JSON.parse(first.stdout));
    assert.equal(fx.state().calls.filter(c => c.path.endsWith('/dispatches')).length, 1);
  } finally { fx.close(); }
});
test('a moved source ref is refused before reservation or dispatch', () => {
  const fx = effectsFixture({ sourceSha: 'c'.repeat(40) });
  try {
    const result = fx.call('dispatch', { input, plan, phase: 'prepare' });
    assert.equal(result.status, 1); assert.match(result.stderr, /source ref moved/);
    assert.ok(!fx.state().calls.some(c => c.body));
  } finally { fx.close(); }
});
test('a conflicting released tag is a hard stop and is never updated', () => {
  const fx = effectsFixture({ responses: promotion() });
  try {
    const result = fx.call('tag', { input: { ...input, operation: 'publish' }, plan, runId: 789 });
    assert.equal(result.status, 1); assert.match(result.stderr, /refusing to move/);
    assert.ok(!fx.state().calls.some(c => c.body));
  } finally { fx.close(); }
});

test('an inherited general GitHub token cannot replace the dedicated Cloud binding', () => {
  const fx = effectsFixture();
  try {
    const result = fx.call('dispatch', { input, plan, phase: 'prepare' }, '');
    assert.equal(result.status, 1);
    assert.match(result.stderr, /DESKTOP_RELEASE_GH_TOKEN is not configured/);
    assert.equal(fx.state().calls.length, 0);
  } finally { fx.close(); }
});

const endpoint = path => `repos/${REPO}/${path}`;
test('resolve leaves the gate unset after a quiet week, and selects a fresh discovered run', () => {
  const stale = { id: 81, created_at: new Date(Date.now() - 8 * 86400_000).toISOString() };
  const fresh = { id: 82, created_at: new Date().toISOString() };
  for (const [runs, expected] of [[[stale], undefined], [[stale, fresh], 82]]) {
    const fx = effectsFixture({ runs });
    try {
      const result = fx.call('resolve', { input });
      assert.equal(result.status, 0, result.stderr);
      assert.equal(JSON.parse(result.stdout).gateRunId, expected);
      assert.ok(!fx.state().calls.some(c => c.body));
    } finally { fx.close(); }
  }
});
test('missing shipped tag creates the exact annotated tag and ref; existing tags are only read', () => {
  const tagRef = endpoint(`git/ref/tags/released-v${plan.version}`);
  const tagObject = 'e'.repeat(40);
  for (const kind of ['missing', 'lightweight', 'annotated']) {
    const fx = effectsFixture({ responses: { ...promotion(),
      [tagRef]: kind === 'missing' ? { error: 'HTTP 404' } : { object: { type: kind === 'annotated' ? 'tag' : 'commit', sha: kind === 'annotated' ? tagObject : plan.sourceSha } },
      [endpoint(`git/tags/${tagObject}`)]: { object: { type: 'commit', sha: plan.sourceSha } },
      [endpoint('git/tags')]: { sha: tagObject },
    } });
    try {
      const result = fx.call('tag', { input: { ...input, operation: 'publish' }, plan, runId: 789 });
      assert.equal(result.status, 0, result.stderr);
      const { calls } = fx.state();
      const writes = calls.filter(c => c.body);
      for (const write of writes) assert.equal(calls[calls.indexOf(write) - 1].path, policyPath);
      assert.deepEqual(writes, kind === 'missing' ? [
        { path: endpoint('git/tags'), body: { tag: `released-v${plan.version}`, message: `relay-app v${plan.version}; candidate 456, promote 789`, object: plan.sourceSha, type: 'commit' } },
        { path: endpoint('git/refs'), body: { ref: `refs/tags/released-v${plan.version}`, sha: tagObject } },
      ] : []);
    } finally { fx.close(); }
  }
});
test('the real retry effect reruns only first-attempt allowlisted failures', () => {
  const known = 'test probe_copy::tests::a_missing_or_older_copy_is_replaced_and_an_identical_one_kept ... FAILED';
  for (const [name, conclusion, attempt, log, expected] of [
    ['allowlisted', 'failure', 1, known, true], ['mixed', 'failure', 1, known + '\ntest real::bug ... FAILED', false],
    ['cancelled', 'cancelled', 1, known, false], ['attempt-two', 'failure', 2, known, false],
  ]) {
    const fx = effectsFixture({ responses: {
      [endpoint('actions/runs/9')]: { ...gate, status: 'completed', conclusion, run_attempt: attempt },
      [policyPath]: [],
      [endpoint('actions/runs/9/jobs?filter=latest&per_page=100&page=1')]: { jobs: [{ id: 91, conclusion: 'failure' }] },
      [endpoint('actions/jobs/91/logs')]: log,
    } });
    try {
      const result = fx.call('retry', { phase: 'gate', plan: { ...plan, gateRunId: 9 }, runId: 9 });
      assert.equal(result.status, 0, `${name}: ${result.stderr}`);
      assert.equal(JSON.parse(result.stdout).retried, expected, name);
      const writes = fx.state().calls.filter(c => c.body);
      assert.deepEqual(writes, expected ? [{ path: endpoint('actions/runs/9/rerun-failed-jobs'), body: {} }] : []);
    } finally { fx.close(); }
  }
});
test('tick and inventory use candidate Source identity from real worker API data', () => {
  const producer = { id: 20, repository: { full_name: REPO }, head_repository: { full_name: REPO }, path: '.github/workflows/desktop-release.yml', event: 'workflow_run', head_sha: 'd'.repeat(40), status: 'completed', conclusion: 'success' };
  const fx = effectsFixture({ responses: {
    [policyPath]: ['19'],
    [endpoint('actions/workflows/desktop-release.yml/runs?per_page=100')]: { workflow_runs: [{ ...producer, id: 19 }, producer] },
    [endpoint('actions/runs/20')]: producer,
    [endpoint('actions/runs/20/jobs?filter=latest&per_page=100&page=1')]: { jobs: [{ id: 90, name: 'Resolve version', conclusion: 'success' }] },
    [endpoint('actions/jobs/90/logs')]: `Releasing v${plan.version}\nSource ${plan.sourceSha}\nCI run 123\n`,
  } });
  try {
    const tick = fx.call('resolve', { input: { ...input, operation: 'tick' } });
    assert.equal(tick.status, 0, tick.stderr);
    assert.equal(JSON.parse(tick.stdout).current, true);
    assert.equal(JSON.parse(tick.stdout).sourceSha, plan.sourceSha);
    const inventory = fx.call('inventory', { input: { ...input, operation: 'inventory' } });
    assert.equal(inventory.status, 0, inventory.stderr);
    assert.deepEqual(JSON.parse(inventory.stdout).map(row => row.candidateRunId), [20]);
    assert.ok(!fx.state().calls.some(c => c.path.endsWith('runs/19')));
    const otherChannel = fx.call('inventory', { input: { ...input, operation: 'inventory', channel: 'beta' } });
    assert.deepEqual(JSON.parse(otherChannel.stdout), []);
    assert.ok(!fx.state().calls.some(c => c.body));
  } finally { fx.close(); }
});

const policyPath = endpoint('contents/agent/candidate-exclusions.json?ref=refs/heads/main');
test('unknown policy endpoint, malformed lists and explicit exclusions stop before reservation or dispatch', () => {
  for (const list of [{ error: 'HTTP 503' }, '\u00a0[]', '[]\ufeff', [456], ['456'], ['123', '123'], ['9007199254740992']]) {
    const fx = effectsFixture({ responses: { [policyPath]: list } });
    try {
      const payload = { input: { ...input, operation: 'publish', candidateRunId: plan.candidateRunId }, plan, phase: 'promote' };
      for (const action of ['resolve', 'check-candidate', 'dispatch']) {
        const result = fx.call(action, payload);
        assert.equal(result.status, 1);
        assert.match(result.stderr, list.error ? /Command failed/ : list[0] === '456' ? /excluded from promotion/ : /invalid candidate exclusions|JSON/);
      }
      assert.deepEqual(fx.state().calls.map(c => c.path), Array(3).fill(policyPath));
    } finally { fx.close(); }
  }
});

test('automatic stable selection checks the replacement source against the latest stable tag', () => {
  const producer = { id: 20, repository: { full_name: REPO }, head_repository: { full_name: REPO }, path: '.github/workflows/desktop-release.yml', event: 'workflow_run', status: 'completed', conclusion: 'success' };
  const fx = effectsFixture({ responses: {
    [policyPath]: ['19'],
    [endpoint('actions/workflows/desktop-release.yml/runs?per_page=100')]: { workflow_runs: [{ ...producer, id: 19 }, producer] },
    [endpoint('actions/runs/20')]: producer,
    [endpoint('actions/runs/20/jobs?filter=latest&per_page=100&page=1')]: { jobs: [{ id: 90, name: 'Resolve version', conclusion: 'success' }] },
    [endpoint('actions/jobs/90/logs')]: `Releasing v${plan.version}\nSource ${plan.sourceSha}\nCI run 123\n`,
    [endpoint('git/matching-refs/tags/released-v?per_page=100&page=1')]: [{ ref: 'refs/tags/released-v2026.11.4' }],
    [endpoint(`compare/released-v2026.11.4...${plan.sourceSha}?per_page=100&page=1`)]: {
      status: 'ahead', total_commits: 1, commits: [{ sha: plan.sourceSha, commit: { message: 'Change\n\nBeta-only: hidden' } }],
    },
  } });
  try {
    const readiness = { sourceTree: plan.sourceTree, reviewRunId: 'review-1', reviewReported: true, openBlockers: 0, blockerFixesReviewed: true, localCiPassed: true };
    const result = fx.call('resolve', { input: { ...input, operation: 'publish', readiness } });
    assert.equal(result.status, 1);
    assert.match(result.stderr, /refusing stable.*released-v2026.11.4.*hidden/);
    assert.ok(!fx.state().calls.some(c => c.body || c.path.endsWith('runs/19')));
  } finally { fx.close(); }
});

const repo = { repository: { full_name: REPO }, head_repository: { full_name: REPO } };
const gate = { ...repo, id: 9, path: '.github/workflows/desktop-ci.yml', event: 'push', head_sha: plan.sourceSha };
const publish = { ...input, operation: 'publish' };
const attemptJobs = endpoint('actions/runs/789/attempts/1/jobs?per_page=100&page=1');
function promotion(destination = 'github') {
  const step = (name, target) => ({ name, conclusion: target === destination ? 'success' : 'skipped' });
  return {
    [policyPath]: [],
    [endpoint('actions/runs/789')]: {
      ...repo, id: 789, event: 'workflow_dispatch', head_branch: 'main', path: '.github/workflows/desktop-promote.yml',
      status: 'completed', conclusion: 'success', run_attempt: 1,
      display_title: `cloud-release/${dispatchInputs('promote', publish, plan)['request-id']}`,
    },
    [attemptJobs]: { jobs: [
      { name: 'Verify and publish prepared candidate', conclusion: 'success', steps: [
        step('Publish prepared assets', 'github'), step('Prepare the pull feed request', 'pull'),
        step('Publish prepared assets to the cloud feed', 'feed'), step('Keep the published envelope', 'feed'),
        step('Confirm published envelope retention', 'feed'), step('Publish the pull bundle', 'pull'),
      ] },
      { name: 'Publish the candidate to the bridge repository', conclusion: 'skipped' },
    ] },
  };
}

test('a completed preparation cannot become ready after exclusion, identity mismatch or policy outage', () => {
  const runId = '9007199254740991';
  const producer = { ...repo, path: '.github/workflows/desktop-release.yml', event: 'workflow_dispatch',
    head_sha: plan.sourceSha, status: 'completed', conclusion: 'success' };
  for (const [policy, actual, error] of [[[], runId], [[runId], runId, /excluded/], [{ error: 'HTTP 503' }, runId, /Command failed/], [[], '2', /mismatch/]]) {
    const fx = effectsFixture({ responses: {
      [policyPath]: policy,
      [endpoint(`actions/runs/${runId}`)]: { ...producer, id: Number(actual) },
      [endpoint(`actions/runs/${runId}/jobs?filter=latest&per_page=100&page=1`)]: { jobs: [{ id: 90, name: 'Resolve version', conclusion: 'success' }] },
      [endpoint('actions/jobs/90/logs')]: `Releasing v${plan.version}\nSource ${plan.sourceSha}\nCI run 123\n`,
    } });
    try {
      const result = fx.call('candidate', { runId, input, plan });
      if (error) { assert.equal(result.status, 1); assert.match(result.stderr, error); }
      else { assert.equal(result.status, 0, result.stderr); assert.equal(JSON.parse(result.stdout).candidateRunId, Number(runId)); }
      assert.ok(!fx.state().calls.some(c => c.body));
    } finally { fx.close(); }
  }
  for (const candidateRunId of ['9007199254740992', 9007199254740992, [123], '000123']) {
    assert.throws(() => validate({ ...input, candidateRunId }), /invalid/);
  }
});

test('allowlisted failures never rerun a producer, promotion, unrelated workflow or a gate for an excluded candidate', () => {
  for (const [phase, actual, policy] of [['prepare', gate, []], ['promote', gate, []], ['gate', { ...gate, path: '.github/workflows/desktop-promote.yml' }, []], ['gate', gate, ['456']], ['gate', gate, { error: 'HTTP 503' }]]) {
    const fx = effectsFixture({ responses: {
      [endpoint('actions/runs/9')]: { ...actual, status: 'completed', conclusion: 'failure', run_attempt: 1 },
      [endpoint('actions/runs/9/jobs?filter=latest&per_page=100&page=1')]: { jobs: [{ id: 91, conclusion: 'failure' }] },
      [endpoint('actions/jobs/91/logs')]: 'test probe_copy::tests::a_missing_or_older_copy_is_replaced_and_an_identical_one_kept ... FAILED',
      [policyPath]: policy,
    } });
    try {
      const result = fx.call('retry', { phase, plan: { ...plan, gateRunId: 9 }, runId: 9 });
      if (policy.error || policy.length) assert.equal(result.status, 1);
      else assert.deepEqual(JSON.parse(result.stdout), { retried: false });
      assert.ok(!fx.state().calls.some(c => c.body));
    } finally { fx.close(); }
  }
});

test('a known excluded tick with the same gate gets one replacement reservation, even after lost responses', () => {
  const tick = { ...input, operation: 'tick' };
  const base = { ...plan, candidateRunId: undefined };
  const request = dispatchInputs('prepare', tick, base)['request-id'];
  const original = { id: 19, head_sha: base.sourceSha, display_title: `cloud-release/${request}`, event: 'workflow_dispatch' };
  const lock = `refs/heads/release-requests/${request}`;
  const fx = effectsFixture({ runs: [original], refs: { [lock]: base.sourceSha }, responses: { [policyPath]: ['19'] } });
  const dispatch = () => fx.call('dispatch', { phase: 'prepare', input: tick, plan: base });
  try {
    const first = dispatch();
    assert.equal(first.status, 0, first.stderr);
    const { title } = JSON.parse(first.stdout);
    assert.notEqual(title, original.display_title);
    assert.equal(dispatch().stdout, first.stdout);
    fx.update({ runs: [original, { ...original, id: 20, display_title: title }] });
    assert.deepEqual(JSON.parse(dispatch().stdout), { runId: 20 });
    fx.update({ responses: { [policyPath]: ['19', '20'] } });
    assert.match(dispatch().stderr, /excluded/);
    assert.match(fx.call('find', { dispatch: JSON.parse(first.stdout) }).stderr, /excluded/);
    assert.equal(fx.state().refs[lock], base.sourceSha);
    assert.equal(Object.keys(fx.state().refs).length, 2);
    assert.equal(fx.state().calls.filter(c => c.path.endsWith('/dispatches')).length, 1);
  } finally { fx.close(); }
});

test('promotion destinations distinguish pull-only from live feed and retain successful primary after bridge failure', () => {
  for (const target of ['github', 'feed', 'pull']) {
    const { jobs } = promotion(target)[attemptJobs];
    const receipt = promotionReceipt(jobs);
    assert.equal(receipt.complete, true);
    assert.equal(receipt.destinations[target], 'published');
    jobs[1] = { ...jobs[1], conclusion: 'failure', steps: [{ name: 'Publish prepared assets', conclusion: 'failure' }] };
    const partial = promotionReceipt(jobs);
    assert.equal(partial.complete, false);
    assert.equal(partial.destinations[target], 'published');
    assert.equal(partial.destinations.bridge, 'unknown');
  }
});
test('no shipped tag from aggregate success with missing, stale, ambiguous, failed or policy-blocked receipts', () => {
  for (const kind of ['missing', 'stale', 'duplicate', 'failed', 'excluded', 'unavailable', 'old-worker', 'rerun', 'wrong-title']) {
    const responses = promotion();
    const run = responses[endpoint('actions/runs/789')];
    const [primary, bridge] = responses[attemptJobs].jobs;
    if (kind === 'missing') responses[attemptJobs] = { error: 'HTTP 503' };
    if (kind === 'stale') primary.steps[0].conclusion = 'skipped';
    if (kind === 'duplicate') primary.steps.push(primary.steps[0]);
    if (kind === 'old-worker') primary.steps.splice(1, 1);
    if (kind === 'failed') { run.conclusion = 'failure'; bridge.conclusion = 'failure'; }
    if (kind === 'excluded') responses[policyPath] = ['456'];
    if (kind === 'unavailable') responses[policyPath] = { error: 'HTTP 503' };
    if (kind === 'rerun') run.run_attempt++;
    if (kind === 'wrong-title') run.display_title += '-other';
    const fx = effectsFixture({ responses });
    try {
      const result = fx.call('tag', { input: publish, plan, runId: 789 });
      assert.equal(result.status, 0, result.stderr);
      const receipt = JSON.parse(result.stdout);
      assert.ok(receipt.reconcile, kind);
      if (kind === 'failed' || kind === 'excluded') assert.equal(receipt.destinations.github, 'published');
      assert.ok(!fx.state().calls.some(c => c.body));
    } finally { fx.close(); }
  }
});

test('a unique in-range Stable prefix must also resolve to the same repository commit', () => {
  const note = { sha: plan.sourceSha, message: 'new note', ruled: true, addsNote: true };
  const prefix = note.sha.slice(0, 12);
  const commits = [{ sha: plan.sourceTree, message: `declaration\n\nStable: ${prefix}` }, note];
  assert.deepEqual(undeclaredNoteCommits(commits, value => { assert.equal(value, prefix); return plan.sourceSha; }), []);
  assert.equal(undeclaredNoteCommits(commits, () => plan.sourceTree).length, 1);
  assert.throws(() => undeclaredNoteCommits(commits, () => { throw Error('ambiguous prefix'); }), /ambiguous/);
});

test('dispatch refreshes main after the earlier stable confirmation check', () => {
  const fx = effectsFixture({ responses: { [policyPath]: [] } });
  try {
    const payload = { input: publish, plan, phase: 'promote' };
    assert.equal(fx.call('check-candidate', payload).status, 0);
    fx.update({ responses: { [policyPath]: ['456'] } });
    const result = fx.call('dispatch', payload);
    assert.equal(result.status, 1);
    assert.match(result.stderr, /excluded/);
    assert.deepEqual(fx.state().calls.map(c => c.path), [policyPath, policyPath]);
  } finally { fx.close(); }
});

test('receipt fixture matches the reviewed worker job and step names', async () => {
  const { parse } = await import('yaml');
  const { jobs } = parse(readFileSync(new URL('../../.github/workflows/desktop-promote.yml', import.meta.url), 'utf8'));
  const [primary, bridge] = promotion()[attemptJobs].jobs;
  assert.equal(jobs.promote.name, primary.name);
  assert.equal(jobs.bridge.name, bridge.name);
  for (const { name } of primary.steps) assert.equal(jobs.promote.steps.filter(s => s.name === name).length, 1, name);
  assert.equal(jobs.bridge.steps.filter(s => s.name === 'Publish prepared assets').length, 1);
});

test('a policy change after lookup or annotation stops the next tag write and preserves publication evidence', () => {
  const lookup = endpoint(`git/ref/tags/released-v${plan.version}`);
  const annotation = endpoint('git/tags');
  for (const boundary of [lookup, annotation]) {
    for (const policy of [['456'], { error: 'HTTP 503' }]) {
      const fx = effectsFixture({
        responses: { ...promotion(), [lookup]: { error: 'HTTP 404' }, [annotation]: { sha: 'e'.repeat(40) } },
        after: { [boundary]: { [policyPath]: policy } },
      });
      try {
        const result = fx.call('tag', { input: publish, plan, runId: 789 });
        assert.equal(result.status, 0, result.stderr);
        const receipt = JSON.parse(result.stdout);
        assert.equal(receipt.tagged, false);
        assert.match(receipt.reconcile, /excluded or policy unavailable/);
        assert.equal(receipt.destinations.github, 'published');
        const calls = fx.state().calls;
        assert.deepEqual(calls.filter(c => c.body).map(c => c.path), boundary === lookup ? [] : [annotation]);
        assert.deepEqual(calls.slice(-2).map(c => c.path), [boundary, policyPath]);
      } finally { fx.close(); }
    }
  }
});

test('feed collisions and ambiguous envelope evidence grant neither publication nor bridge credit', () => {
  for (const name of ['Keep the published envelope', 'Confirm published envelope retention']) {
    for (const state of ['missing', 'duplicate', 'skipped', 'failure', 'cancelled']) {
      const { jobs } = promotion('feed')[attemptJobs];
      const { steps } = jobs[0];
      const envelope = steps.find(step => step.name === name);
      if (state === 'missing') steps.splice(steps.indexOf(envelope), 1);
      else if (state === 'duplicate') steps.push(envelope);
      else envelope.conclusion = state;
      jobs[1] = { ...jobs[1], conclusion: 'success', steps: [{ name: 'Publish prepared assets', conclusion: 'success' }] };
      const receipt = promotionReceipt(jobs);
      assert.equal(receipt.destinations.feed, 'unknown', state);
      assert.equal(receipt.destinations.bridge, 'unknown', state);
      assert.equal(receipt.complete, false);
    }
  }
});

test('aggregate success and a feed publish step without its signed envelope require reconciliation before tagging', () => {
  const responses = promotion('feed');
  responses[attemptJobs].jobs[0].steps.find(step => step.name === 'Keep the published envelope').conclusion = 'skipped';
  const fx = effectsFixture({ responses });
  try {
    const result = fx.call('tag', { input: publish, plan, runId: 789 });
    assert.equal(result.status, 0, result.stderr);
    const receipt = JSON.parse(result.stdout);
    assert.equal(receipt.tagged, false);
    assert.equal(receipt.destinations.feed, 'unknown');
    assert.equal(receipt.reconcile, 'incomplete promotion');
    assert.ok(!fx.state().calls.some(c => c.body));
  } finally { fx.close(); }
});
