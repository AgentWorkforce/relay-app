// GitHub is the human entry point. Use the same worker and verification
// code as Cloud, without a lead process or a second publishing implementation.
import { execFileSync } from 'node:child_process';
import { appendFileSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { setTimeout as sleep } from 'node:timers/promises';
import { REPO, perform, validate, dispatchInputs, freshCiRun } from '../flows/lib/release-worker.mjs';

const sha = /^[a-f0-9]{40}$/;
const numeric = /^[1-9][0-9]*$/;
function check(ok, reason) { if (!ok) throw Error(reason); }

export function request(env, fields) {
  check(env.GITHUB_REPOSITORY === REPO && env.GITHUB_REPOSITORY_ID === '1455893451' &&
    env.GITHUB_EVENT_NAME === 'workflow_dispatch' && env.GITHUB_REF === 'refs/heads/main' &&
    env.GITHUB_RUN_ATTEMPT === '1' && numeric.test(env.GITHUB_RUN_ID) &&
    ['1724137', '957608'].includes(env.GITHUB_ACTOR_ID), 'Requires a fresh maintainer dispatch on main');
  const { target, channel, source, operation, candidate, version, readiness } = fields;
  check(['staging', 'production'].includes(target), 'Unknown target');
  const profile = target === 'staging' ? 's7g4alpha' : 'oh8394ljw';
  check(operation === 'prepare' || operation === 'publish', 'Unknown operation');
  const publish = operation === 'publish';
  check(sha.test(source) || (!publish && source === 'main'), 'Expected the exact main commit');
  const input = { operation, channel, profile, ref: source === 'main' ? env.GITHUB_SHA : source,
    requestId: `matrix-${target}-${publish ? 'publish-' + candidate : env.GITHUB_RUN_ID}` };
  check(sha.test(input.ref), 'Invalid source');
  if (publish) {
    check(numeric.test(candidate) && Number.isSafeInteger(Number(candidate)), 'Candidate ID required');
    check(/^\d{4}\.\d{1,2}\.\d+(-beta\.[1-9]\d*)?$/.test(version) &&
      version.includes('-beta.') === (channel === 'beta'), 'Confirm the exact version and channel');
    input.candidateRunId = Number(candidate);
    try { input.readiness = JSON.parse(readiness); } catch { throw Error('Trusted readiness JSON required'); }
  } else {
    check(!candidate && !version && !readiness, 'Preparation cannot include publication inputs');
  }
  return validate(input);
}

function api(path, body) {
  const out = execFileSync('gh', ['api', `repos/${REPO}/${path}`, ...(body ? ['--input', '-'] : [])], {
    encoding: 'utf8', input: body && JSON.stringify(body),
    env: { ...process.env, GH_TOKEN: process.env.DESKTOP_RELEASE_GH_TOKEN },
  });
  return JSON.parse(out);
}

function sourceCheck(source, base) {
  // Only release from main history. A historical commit must contain the
  // same dispatch, verification and site-binding code as the trusted checkout.
  const git = (...args) => execFileSync('git', args, { encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 });
  check(git('rev-list', '--first-parent', base).split('\n').includes(source), 'Source is outside main history');
  git('diff', '--exit-code', '--quiet', base, source, '--', '.github/actions/site-profile',
    '.github/workflows/desktop-release.yml', '.github/workflows/desktop-ci.yml',
    'scripts/release-candidate.py', 'scripts/release-ci-evidence.py', 'scripts/site-origin.sh');
}

function summary(line) {
  console.log(line);
  appendFileSync(process.env.GITHUB_STEP_SUMMARY, line + '\n\n');
}

export async function distribute(env, fields, {
  effect = perform, github = api, verifySource = sourceCheck, report = summary, wait = sleep,
} = {}) {
  const input = request(env, fields);
  verifySource(input.ref, env.GITHUB_SHA);
  const publish = input.operation === 'publish';
  const run = id => github(`actions/runs/${id}`);
  function artifact(id, name) {
    const result = github(`actions/runs/${id}/artifacts?name=${encodeURIComponent(name)}&per_page=100`);
    const matches = result.artifacts.filter(a => a.name === name && !a.expired && a.size_in_bytes > 0);
    check(matches.length === 1, 'Missing or ambiguous artifact. Reconcile before any new request');
    report(`[Verified artifact record](https://github.com/${REPO}/actions/runs/${id}/artifacts/${matches[0].id})`);
  }
  const target = fields.target;
  const guardMain = () => check(github('commits/main').sha === env.GITHUB_SHA, 'main moved, reconcile before dispatch');
  guardMain();
  // Never infer the candidate from the latest success. The shared resolver
  // checks the producer, review receipt, channel, profile and stable trailers.
  const plan = effect('resolve', { input });
  check(plan.sourceSha === input.ref, 'Source mismatch');
  report(`**${target} / ${input.channel}** · source ${plan.sourceSha}`);
  async function worker(phase) {
    guardMain();
    const dispatch = effect('dispatch', { phase, input, plan });
    const title = 'cloud-release/' + dispatchInputs(phase, input, plan)['request-id'];
    let id = dispatch.runId;
    for (let n = 0; !id && n < 30; n++) {
      await wait(5000);
      id = effect('find', { dispatch }).runId;
    }
    check(id, 'Dispatch outcome unknown. Reconcile before any new request');
    report(`[${phase} run ${id}](https://github.com/${REPO}/actions/runs/${id})`);
    for (;;) {
      const state = run(id);
      check(state.display_title === title && state.event === 'workflow_dispatch' &&
        state.head_sha === (phase === 'promote' ? env.GITHUB_SHA : plan.sourceSha) &&
        state.run_attempt === 1, 'Unexpected or rerun worker');
      if (state.status === 'completed') {
        check(state.conclusion === 'success', `${phase} did not succeed, inspect its run`);
        return id;
      }
      await wait(30000);
    }
  }
  if (!publish) {
    plan.ref = 'main';
    if (plan.sourceSha !== env.GITHUB_SHA) {
      plan.ref = 'release-requests/' + input.requestId + '-source';
      github('git/refs', { ref: 'refs/heads/' + plan.ref, sha: plan.sourceSha });
    }
    if (!plan.gateRunId) plan.gateRunId = await worker('gate');
    effect('verify-gate', { plan });
    const candidateRunId = await worker('prepare');
    const row = effect('candidate', { input, plan, runId: candidateRunId });
    check(row.gateRunId === plan.gateRunId, 'Preparation selected a different CI run');
    artifact(candidateRunId, 'release-candidate');
    report(`Prepared **${row.version}**, candidate **${candidateRunId}**, CI **${row.gateRunId}**. Nothing published.`);
    return;
  }
  const producer = run(input.candidateRunId);
  const parent = new RegExp('^cloud-release/matrix-' + target + '-([1-9][0-9]*)-prepare-[a-f0-9]{16}$').exec(producer.display_title);
  const preparedTitle = parent && 'cloud-release/' + dispatchInputs('prepare',
    { ...input, operation: 'prepare', requestId: `matrix-${target}-${parent[1]}` },
    { sourceSha: input.ref, gateRunId: plan.gateRunId })['request-id'];
  check(plan.version === fields.version && plan.candidateRunId === input.candidateRunId &&
    producer.event === 'workflow_dispatch' && producer.run_attempt === 1 &&
    producer.head_sha === input.ref && freshCiRun(producer) &&
    parent && preparedTitle === producer.display_title,
    'Stale or mismatched prepared candidate');
  check(plan.gateRunId, 'Candidate has no gate');
  effect('verify-gate', { plan });
  artifact(input.candidateRunId, 'release-candidate');
  const promoted = await worker('promote');
  artifact(promoted, `feed-envelope-${input.profile}-v${plan.version}`);
  report(`Published **${plan.version}** from candidate **${plan.candidateRunId}** via **${promoted}**.`);
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  await distribute(process.env, JSON.parse(readFileSync(process.env.GITHUB_EVENT_PATH, 'utf8')).inputs);
}
