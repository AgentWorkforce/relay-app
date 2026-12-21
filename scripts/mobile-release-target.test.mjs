import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { test } from 'node:test';

const script = fileURLToPath(new URL('./mobile-release-target.sh', import.meta.url));
const workflowFile = fileURLToPath(new URL('../.github/workflows/ios-testflight.yml', import.meta.url));
const select = (...args) => Object.fromEntries(execFileSync('bash', [script, ...args], { encoding: 'utf8' })
  .trim().split('\n').map(line => line.split('=')));

test('default production selection is preserved for both existing distribution modes', () => {
  assert.deepEqual(select(), { scheme: 'AgentRelayiPad', configuration: 'Release',
    bundle_id: 'com.agentworkforce.relayipad', tester_group: 'Internal Devices' });
  assert.equal(select('AgentRelayiPad', 'Release', 'app-store').bundle_id, 'com.agentworkforce.relayipad');
});

test('Alpha has an exact paired staging configuration and internal tester group', () => {
  assert.deepEqual(select('AgentRelayiPadStagingAlpha', 'Staging Release', 'internal'), {
    scheme: 'AgentRelayiPadStagingAlpha', configuration: 'Staging Release',
    bundle_id: 'com.agentworkforce.relayipad.alpha', tester_group: 'Agent Relay Team' });
});

test('mismatched, unknown and API-supplied inputs fail before producing any selection', () => {
  for (const args of [
    ['AgentRelayiPadStagingAlpha', 'Release', 'internal'],
    ['AgentRelayiPad', 'Staging Release', 'internal'],
    ['AgentRelayiPadStagingAlpha', 'Staging Release', 'app-store'],
    ['AgentRelayiPad', 'Debug', 'internal'],
    ['AgentRelayiPad', 'Release', 'invalid'],
    ['$(echo must-not-execute)', 'Release', 'internal'],
    ['AgentRelayiPad\ninjected=value', 'Release', 'internal'],
  ]) {
    const result = spawnSync('bash', [script, ...args], { encoding: 'utf8' });
    assert.equal(result.status, 1);
    assert.equal(result.stdout, '');
    assert.ok(!result.stderr.includes('must-not-execute'));
  }
});

test('workflow uses validated outputs for archive and inventory and checks archive identity', () => {
  // Ruby's standard YAML parser avoids installing a dependency for this local check.
  const workflow = JSON.parse(execFileSync('ruby', ['-ryaml', '-rjson', '-e',
    'puts JSON.generate(YAML.load_file(ARGV.fetch(0)))', workflowFile], { encoding: 'utf8' }));
  const inputs = (workflow.on ?? workflow.true).workflow_dispatch.inputs;
  assert.equal(inputs.scheme.default, 'AgentRelayiPad');
  assert.equal(inputs.configuration.default, 'Release');
  assert.deepEqual(inputs.scheme.options, ['AgentRelayiPad', 'AgentRelayiPadStagingAlpha']);
  for (const job of [workflow.jobs.inventory, workflow.jobs.upload]) {
    const selector = job.steps.find(step => step.id === 'target');
    assert.match(selector.run, /mobile-release-target.sh/);
    assert.ok(job.steps.indexOf(selector) < job.steps.findIndex(step => /Apple|App Store Connect authentication/.test(step.name ?? '')) || job === workflow.jobs.inventory);
  }
  const steps = workflow.jobs.upload.steps;
  const archive = steps.find(step => step.name === 'Archive iPhone and iPad app');
  assert.equal(archive.env.MOBILE_SCHEME, '${{ steps.target.outputs.scheme }}');
  assert.equal(archive.env.MOBILE_CONFIGURATION, '${{ steps.target.outputs.configuration }}');
  assert.match(archive.run, /-scheme "\$MOBILE_SCHEME"/);
  assert.match(archive.run, /-configuration "\$MOBILE_CONFIGURATION"/);
  const identity = steps.find(step => step.name === 'Check the archive ships voice calls');
  assert.equal(identity.env.EXPECTED_BUNDLE_ID, '${{ steps.target.outputs.bundle_id }}');
  assert.match(identity.run, /actual_bundle.*EXPECTED_BUNDLE_ID/s);
  const inventory = workflow.jobs.inventory.steps.find(step => step.name === 'Read inventory without changing distribution');
  assert.equal(inventory.env.MOBILE_BUNDLE_ID, '${{ steps.target.outputs.bundle_id }}');
});

test('internal uploads, and assign-only dispatches, add the build to the selected tester group', () => {
  const workflow = JSON.parse(execFileSync('ruby', ['-ryaml', '-rjson', '-e',
    'puts JSON.generate(YAML.load_file(ARGV.fetch(0)))', workflowFile], { encoding: 'utf8' }));
  const inputs = (workflow.on ?? workflow.true).workflow_dispatch.inputs;
  assert.equal(inputs.assign_build.type, 'string');
  assert.equal(inputs.assign_build.default, '');
  assert.match(workflow.jobs.upload.if, /inputs\.assign_build == ''/);
  const version = workflow.jobs.upload.steps.find(step => step.id === 'archive_version');
  assert.ok(workflow.jobs.upload.steps.indexOf(version) < workflow.jobs.upload.steps.findIndex(step => step.name === 'Upload to App Store Connect'));
  assert.equal(workflow.jobs.upload.outputs.build_number, '${{ steps.archive_version.outputs.build_number }}');
  const assign = workflow.jobs.assign;
  assert.equal(assign.needs, 'upload');
  for (const clause of [/!cancelled\(\)/, /!inputs\.inventory_only/, /inputs\.distribution == 'internal'/,
    /inputs\.assign_build == '' && needs\.upload\.result == 'success'/, /inputs\.assign_build != '' && needs\.upload\.result == 'skipped'/]) {
    assert.match(assign.if, clause);
  }
  const selector = assign.steps.find(step => step.id === 'target');
  assert.match(selector.run, /mobile-release-target.sh/);
  const run = assign.steps.find(step => /mobile-testflight-assign\.mjs$/.test(step.run ?? ''));
  assert.ok(assign.steps.indexOf(selector) < assign.steps.indexOf(run));
  assert.equal(run.env.MOBILE_BUNDLE_ID, '${{ steps.target.outputs.bundle_id }}');
  assert.equal(run.env.MOBILE_BUILD_NUMBER, '${{ inputs.assign_build || needs.upload.outputs.build_number }}');
  // Dispatch inputs reach the script only through the environment, never the shell text.
  assert.ok(!/\$\{\{/.test(run.run));
});
