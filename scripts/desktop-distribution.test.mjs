import test from 'node:test';
import assert from 'node:assert/strict';
import { distribute, request } from './desktop-distribution.mjs';
import { REPO, dispatchInputs, assertReadiness } from '../flows/lib/release-worker.mjs';

const main = 'a'.repeat(40);
const tree = 'b'.repeat(40);
const env = { GITHUB_REPOSITORY: REPO, GITHUB_REPOSITORY_ID: '1455893451', GITHUB_EVENT_NAME: 'workflow_dispatch',
  GITHUB_ACTOR_ID: '957608', GITHUB_REF: 'refs/heads/main', GITHUB_RUN_ID: '54321', GITHUB_RUN_ATTEMPT: '1', GITHUB_SHA: main };
const prepare = { target: 'staging', channel: 'beta', source: 'main', operation: 'prepare' };
const receipt = { sourceTree: tree, reviewRunId: 'review-1234', reviewReported: true,
  openBlockers: 0, blockerFixesReviewed: true, localCiPassed: true };
const publish = { ...prepare, operation: 'publish', version: '2026.12.1-beta.2', candidate: '73',
  source: main, readiness: JSON.stringify(receipt) };

// Exercise the coordinator with no network, credential, tag or artifact writes.
function fixture(fields, options = {}) {
  const calls = [], refs = [], states = {};
  const sha = fields.source === 'main' ? main : fields.source;
  const plan = { sourceSha: sha, sourceTree: tree, gateRunId: options.noGate ? undefined : 25 };
  const version = fields.channel === 'beta' ? '2026.12.1-beta.2' : '2026.12.1';
  const prepared = request(env, { ...prepare, target: fields.target, channel: fields.channel });
  function worker(phase, input, selected) {
    return { display_title: 'cloud-release/' + dispatchInputs(phase, input, selected)['request-id'],
      event: 'workflow_dispatch', status: 'completed', conclusion: 'success', run_attempt: 1,
      head_sha: phase === 'promote' ? main : sha, created_at: new Date().toISOString() };
  }
  if (fields.operation === 'publish') {
    states[73] = { ...worker('prepare', prepared, plan), ...options.producer };
    Object.assign(plan, { candidateRunId: 73, version });
  }
  const adapters = {
    verifySource: source => assert.equal(source, sha),
    github(path, body) {
      if (path === 'commits/main') return { sha: options.moved ? tree : main };
      if (path === 'git/refs') return refs.push(body);
      if (path.includes('/artifacts?')) {
        const name = new URLSearchParams(path.split('?')[1]).get('name');
        return { artifacts: options.missing === name ? [] : [{ name, id: 41, size_in_bytes: 100 }] };
      }
      return states[path.split('/').pop()];
    },
    effect(action, { input, phase, plan: selected }) {
      if (action === 'resolve') {
        if (input.operation === 'publish') assertReadiness(input.readiness, tree);
        return { ...plan, ...options.plan };
      }
      if (action === 'dispatch') {
        const id = { gate: 25, prepare: 73, promote: 81 }[phase];
        calls.push(dispatchInputs(phase, input, selected));
        states[id] = { ...worker(phase, input, selected), ...options.worker };
        return options.lost ? {} : { runId: id };
      }
      if (action === 'find') return {};
      if (action === 'candidate') return { version, gateRunId: 25 };
      assert.equal(action, 'verify-gate');
      assert.equal(selected.gateRunId, 25);
      if (options.red) throw Error('red gate');
    },
    report() {}, wait: async () => {},
  };
  return { calls, refs, execute: () => distribute(env, fields, adapters) };
}

for (const [target, profile] of [['staging', 's7g4alpha'], ['production', 'oh8394ljw']]) {
  for (const channel of ['stable', 'beta']) {
    test(`${target} ${channel} prepares only and publishes the same candidate`, async () => {
      const first = fixture({ ...prepare, target, channel });
      await first.execute();
      assert.equal(first.calls.length, 1);
      const [build] = first.calls;
      assert.equal(build['prepare-only'], 'true');
      assert.equal(build['expected-source-sha'], main);
      assert.equal(build.profile, profile);
      assert.equal(build.channel, channel);
      const version = channel === 'beta' ? publish.version : '2026.12.1';
      const second = fixture({ ...publish, target, channel, version });
      await second.execute();
      assert.equal(second.calls.length, 1);
      const [promotion] = second.calls;
      assert.equal(promotion['candidate-run-id'], '73');
      assert.equal(promotion.version, version);
      assert.equal(promotion.profile, profile);
      assert.equal(promotion.channel, channel);
    });
  }
}
test('only a fresh main dispatch from either maintainer is accepted', () => {
  assert.doesNotThrow(() => request({ ...env, GITHUB_ACTOR_ID: '1724137' }, publish));
  for (const change of [{ GITHUB_ACTOR_ID: '1' }, { GITHUB_RUN_ATTEMPT: '2' }, { GITHUB_REF: 'refs/heads/dev' },
    { GITHUB_REPOSITORY_ID: '2' }, { GITHUB_REPOSITORY: 'other/repo' }, { GITHUB_EVENT_NAME: 'push' }]) {
    assert.throws(() => request({ ...env, ...change }, publish));
  }
  for (const change of [{ candidate: '' }, { source: 'main' }, { target: 'default' }, { channel: 'stable' },
    { source: 'bad' }, { readiness: 'invalid' }, { version: '' }, { operation: 'prepare' }]) {
    assert.throws(() => request(env, { ...publish, ...change }));
  }
});
test('historic SHA gets a pinned ref and missing CI causes a full gate first', async () => {
  const source = 'c'.repeat(40);
  const f = fixture({ ...prepare, source }, { noGate: true });
  await f.execute();
  assert.deepEqual(f.refs, [{ ref: 'refs/heads/release-requests/matrix-staging-54321-source', sha: source }]);
  assert.equal(f.calls[0]['full-matrix'], 'true');
  assert.equal(f.calls[1]['ci-run-id'], '25');
  assert.equal(f.calls[1]['expected-source-sha'], source);
});
test('wrong target, run, source, CI, readiness or version cannot reach promotion', async () => {
  for (const options of [{ moved: true }, { plan: { gateRunId: 26 } }, { missing: 'release-candidate' }, { red: true }, { noGate: true }, { plan: { sourceSha: tree } },
    { plan: { version: '2026.12.2' } }, { plan: { candidateRunId: 2 } }, { producer: { display_title: 'Desktop Release' } },
    { producer: { head_sha: tree } }, { producer: { run_attempt: 2 } }, { producer: { created_at: '2000-01-01' } },
    { producer: { display_title: 'cloud-release/matrix-production-12-prepare-' + '0'.repeat(16) } }]) {
    const f = fixture(publish, options);
    await assert.rejects(f.execute);
    assert.equal(f.calls.length, 0);
  }
  await assert.rejects(fixture({ ...publish, readiness: '{}' }).execute);
});
test('lost response, identity drift or failed worker never causes a second dispatch', async () => {
  for (const options of [{ lost: true }, { missing: 'feed-envelope-s7g4alpha-v2026.12.1-beta.2' }, { worker: { display_title: 'other' } }, { worker: { conclusion: 'failure' } }]) {
    const f = fixture(publish, options);
    await assert.rejects(f.execute);
    assert.equal(f.calls.length, 1);
  }
});
