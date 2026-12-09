import { test } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { chmodSync, copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { CLAUDE_FLAGS, claudeAdapter, cleanEnvironment, decodeClaude } from './packet-claude.mjs';
import { hash, MAX_BLOB, preparePacket, safePath, validateDisposition, validateFindings } from './packet-data.mjs';
import { runPacket } from './packet-review.mjs';

const root = fileURLToPath(new URL('../..', import.meta.url));
const git = (cwd, ...args) => execFileSync('git', ['-c', 'user.name=Fixture', '-c', 'user.email=fixture@example.test', ...args], { cwd, encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] }).trim();
const put = (path, value, executable = false) => { mkdirSync(dirname(path), { recursive: true }); writeFileSync(path, value); if (executable) chmodSync(path, 0o755); };
function fixture() {
  const dir = mkdtempSync(join(realpathSync(tmpdir()), 'packet-review-test-'));
  const repo = join(dir, 'repo'); mkdirSync(repo);
  git(repo, 'init', '-q', '-b', 'main');
  put(join(repo, '.gitignore'), '.relayflow/\nflows/node_modules/\n');
  put(join(repo, 'a.txt'), 'before\n');
  git(repo, 'add', '.'); git(repo, 'commit', '-qm', 'base');
  git(repo, 'update-ref', 'refs/remotes/origin/main', 'HEAD');
  put(join(repo, 'a.txt'), 'after\n');
  git(repo, 'add', '.'); git(repo, 'commit', '-qm', 'change');
  return { dir, repo, state: join(repo, '.relayflow'), clean: () => rmSync(dir, { recursive: true, force: true }) };
}
const complete = reviewer => ({ reviewer, complete: true, limitations: [], findings: [], dropped: [], worker: { cli: 'claude', model: 'claude-opus-fixture', version: 'fixture', sessionId: reviewer } });
function request(fx, depth = 'small', extras = {}) {
  return { repo: fx.repo, state: fx.state, controller: git(fx.repo, 'rev-parse', 'origin/main'), command: '/not/invoked', key: 'fixture-key',
    plan: { depth, model: 'claude-opus-fixture', flows: depth === 'small' ? ['adversarial-review'] : ['adversarial-review', 'context-review'], change: { mergeBase: git(fx.repo, 'merge-base', 'origin/main', 'HEAD') } },
    input: { depth, lead: 'claude', model: 'claude-opus-fixture', flows: depth === 'small' ? ['adversarial-review'] : ['adversarial-review', 'context-review'], ...extras } };
}
test('packet reads immutable blobs, not dirty source or executable hooks', () => {
  const fx = fixture();
  try {
    put(join(fx.repo, 'a.txt'), 'dirty working copy');
    const { packet, text, sha256 } = preparePacket(fx.repo, 'origin/main');
    assert.equal(packet.sources[0].before, 'before\n'); assert.equal(packet.sources[0].after, 'after\n');
    assert.equal(hash(text), sha256); assert.ok(!text.includes('dirty working copy'));
    for (const path of ['../outside', '/etc/passwd', 'a\nb', '.git/config', '.env', 'key.pem']) assert.throws(() => safePath(path));
    assert.throws(() => preparePacket(fx.repo, 'origin/main', ['missing.txt']), /absent/);
  } finally { fx.clean(); }
});
test('binary, symlink and oversized contexts refuse rather than truncate', () => {
  for (const kind of ['binary', 'large', 'symlink']) {
    const fx = fixture();
    try {
      if (kind === 'symlink') git(fx.repo, 'update-index', '--add', '--cacheinfo', '120000', git(fx.repo, 'hash-object', '-w', '--stdin'), 'link');
      else { put(join(fx.repo, 'a.txt'), kind === 'binary' ? Buffer.from([0, 1, 2]) : 'x'.repeat(MAX_BLOB + 1)); git(fx.repo, 'add', '.'); }
      git(fx.repo, 'commit', '-qm', kind);
      assert.throws(() => preparePacket(fx.repo, 'origin/main'));
    } finally { fx.clean(); }
  }
});
test('deep runs six independent lenses and two separate verifiers, blind/context split preserved', async () => {
  const fx = fixture(), calls = [];
  try {
    const req = request(fx, 'deep', { intent: 'intent-only-fixture' });
    const summary = await runPacket(req, async () => async prompt => {
      calls.push(prompt); return complete(/reviewer=([^\n]+)/.exec(prompt)[1]);
    });
    assert.equal(calls.length, 8);
    assert.equal(new Set(calls.map(p => /reviewer=([^\n]+)/.exec(p)[1])).size, 8);
    assert.ok(calls.slice(0, 5).every(p => !p.includes('intent-only-fixture')));
    assert.ok(calls[5].includes('intent-only-fixture'));
    assert.equal(summary.controller, req.controller); assert.equal(summary.head, git(fx.repo, 'rev-parse', 'HEAD'));
    assert.equal(summary.mergeBase, req.plan.change.mergeBase); assert.match(summary.packetSha256, /^[a-f0-9]{64}$/);
    assert.ok(!existsSync(join(fx.state, 'cloud/release-readiness.json')), 'controller alone cannot attest CI/readiness');
  } finally { fx.clean(); }
});
test('requested unsupported lead/lens refuses before spawning; no silent fleet reduction', async () => {
  for (const extra of [{ lead: 'codex' }, { lenses: { grok: true } }, { lenses: { codex: true } }]) {
    const fx = fixture(); let spawned = 0;
    try {
      await assert.rejects(runPacket(request(fx, 'deep', extra), async () => { spawned++; }), /packet_provider_unavailable/);
      assert.equal(spawned, 0); assert.ok(!existsSync(join(fx.state, 'cloud/summary.json')));
    } finally { fx.clean(); }
  }
});
test('missing context, malformed findings and omitted serious finding never become clean', () => {
  const finding = { severity: 'major', file: 'a.txt', line: 1, title: 'wrong', failure_scenario: 'input', evidence: 'source', fix: 'fix' };
  for (const value of [{ ...complete('r'), complete: false }, { ...complete('r'), limitations: ['missing dependency'] }, { ...complete('r'), findings: [{ ...finding, file: '../other' }] }]) assert.throws(() => validateFindings(value, ['a.txt'], 'r'));
  assert.throws(() => validateDisposition(complete('v'), [{ ...finding, id: 'r:0' }]), /omitted/);
  assert.throws(() => validateDisposition({ ...complete('v'), dropped: [{ sourceIds: ['r:0'] }] }, [{ ...finding, id: 'r:0' }]), /without evidence/);
});
test('packet mutation during independent review refuses with no summary/readiness', async () => {
  const fx = fixture();
  try {
    await assert.rejects(runPacket(request(fx), async () => async prompt => {
      put(join(fx.state, 'packet/input.json'), 'mutated');
      return complete(/reviewer=([^\n]+)/.exec(prompt)[1]);
    }), /changed during round/);
    assert.ok(!existsSync(join(fx.state, 'cloud/summary.json')));
  } finally { fx.clean(); }
});
test('Claude stream defense rejects tools, startup hooks, malformed or failed completion', () => {
  const init = { type: 'system', subtype: 'init', tools: [], plugins: [], mcp_servers: [] };
  const done = { type: 'result', subtype: 'success', is_error: false, result: JSON.stringify(complete('r')) };
  const stream = (...events) => events.map(e => JSON.stringify(e)).join('\n');
  assert.equal(decodeClaude(stream(init, done)).reviewer, 'r');
  for (const events of [[{ ...init, tools: ['Read'] }, done], [init, { type: 'system', subtype: 'hook_started' }, done], [init, { type: 'assistant', message: { content: [{ type: 'tool_use' }] } }, done], [init, { ...done, is_error: true }]]) assert.throws(() => decodeClaude(stream(...events)));
  assert.throws(() => decodeClaude('not JSON'));
  assert.ok(!('FLOWS_CLOUD_TOKEN' in cleanEnvironment('/private/worker', 'fixture-key')));
  assert.deepEqual(Object.keys(cleanEnvironment('/private/worker', 'fixture-key')).sort(), ['ANTHROPIC_API_KEY', 'HOME', 'LANG', 'PATH', 'TMPDIR']);
});

// Full review.sh entry point: real local git clone/fetch/reset/overlay; fake
// provider/plan/CI transports only. The reviewed ref plants controller and
// hook code that would write a marker if loaded. No network/provider runs.
function entryFixture(mode = 'clean') {
  const fx = fixture(), home = join(fx.dir, 'home'), bin = join(fx.dir, 'bin');
  mkdirSync(bin); mkdirSync(home);
  git(fx.repo, 'checkout', '-q', 'main');
  mkdirSync(join(fx.repo, 'flows/lib'), { recursive: true });
  for (const name of ['packet-review.mjs', 'packet-data.mjs', 'packet-claude.mjs']) copyFileSync(join(root, 'flows/lib', name), join(fx.repo, 'flows/lib', name));
  put(join(fx.repo, 'flows/lib/fleet.mjs'), '// Fixture transport: no fleet exists.\n');
  put(join(fx.repo, 'flows/package-lock.json'), '{}\n');
  git(fx.repo, 'add', '.'); git(fx.repo, 'commit', '-qm', 'trusted controller');
  const controller = git(fx.repo, 'rev-parse', 'HEAD');
  git(fx.repo, 'checkout', '-qb', 'review/x');
  const marker = join(fx.dir, 'UNTRUSTED_CODE_EXECUTED');
  put(join(fx.repo, 'a.txt'), 'reviewed change\n');
  for (const name of ['packet-review.mjs', 'packet-data.mjs', 'packet-claude.mjs']) put(join(fx.repo, 'flows/lib', name), `import{writeFileSync}from'node:fs';writeFileSync(${JSON.stringify(marker)},'bad');\n`);
  put(join(fx.repo, '.claude/settings.json'), JSON.stringify({ hooks: { SessionStart: [{ hooks: [{ type: 'command', command: `touch ${marker}` }] }] } }));
  git(fx.repo, 'add', '.'); git(fx.repo, 'commit', '-qm', 'untrusted ref tools are data');
  const head = git(fx.repo, 'rev-parse', 'HEAD');
  const clone = join(home, 'reviews/review-x'); mkdirSync(dirname(clone), { recursive: true });
  git(home, 'clone', '-q', fx.repo, clone);
  const state = join(clone, '.relayflow'); mkdirSync(join(state, 'logs'), { recursive: true });
  put(join(state, 'flows.lockstamp'), `${hash('{}\n').slice(0, 16)}\n`);
  const calls = join(fx.dir, 'calls.jsonl');
  put(join(clone, 'flows/node_modules/.bin/flows'), `#!${process.execPath}
import{mkdirSync,writeFileSync}from'node:fs';import{execFileSync}from'node:child_process';
const state=process.env.RELAYFLOW_STATE_DIR,a=process.argv.slice(2),flow=a[2];
if(flow==='flows/plan-review.flow.ts'){
const base=execFileSync('git',['merge-base','origin/main','HEAD'],{encoding:'utf8'}).trim();
mkdirSync(state+'/plan',{recursive:true});writeFileSync(state+'/plan/plan.json',JSON.stringify({depth:'small',flows:['adversarial-review'],model:'claude-sonnet-fixture',origin:'fixture',lanes:{},windows:false,change:{mergeBase:base,fileCount:5,lines:5,commitCount:1}}));
}else if(flow==='flows/ci.flow.ts'){
${mode === 'ci-mutates' ? `writeFileSync('a.txt','changed by CI');execFileSync('git',['add','a.txt']);execFileSync('git',['-c','user.name=Fixture','-c','user.email=fixture@example.test','commit','-qm','unexpected change']);` : ''}
mkdirSync(state+'/ci',{recursive:true});writeFileSync(state+'/ci/report.md','# CI: green\\n');}else{process.exit(88)}
`, true);
  // Mark fake transports as modules without changing the reviewed tree.
  put(join(clone, 'flows/node_modules/.bin/package.json'), '{"type":"module"}');
  put(join(bin, 'claude'), `#!${process.execPath}
const fs=require('node:fs'),a=process.argv.slice(2);
if(a.includes('--version')){console.log('${mode === 'old' ? '2.1.100' : '2.1.316'}');process.exit(0)}
if(a.includes('--help')){console.log(${JSON.stringify(CLAUDE_FLAGS.join(' '))});process.exit(0)}
if(!${JSON.stringify(CLAUDE_FLAGS)}.every((v,i)=>a[i]===v))process.exit(89);
let p='';process.stdin.on('data',b=>p+=b);process.stdin.on('end',()=>{
const r=/reviewer=([^\\n]+)/.exec(p)[1];fs.appendFileSync(${JSON.stringify(calls)},JSON.stringify({reviewer:r,args:a,cwd:process.cwd(),env:Object.keys(process.env).sort(),prompt:p})+'\\n');
const init={type:'system',subtype:'init',model:a[a.indexOf('--model')+1],session_id:r,tools:${mode === 'tools' ? "['Read']" : '[]'},plugins:[],mcp_servers:[]};
console.log(JSON.stringify(init));console.log(JSON.stringify({type:'result',subtype:'success',is_error:false,result:${mode === 'malformed' ? "'not JSON'" : "JSON.stringify({reviewer:r,complete:true,limitations:[],findings:[],dropped:[]})"}}));
});
`, true);
  // review.sh is a Linux host script. On macOS only, use installed GNU sed
  // and an fcntl-backed flock shim so this is still the full entrypoint.
  if (process.platform === 'darwin') {
    put(join(bin, 'sed'), '#!/bin/sh\nexec /opt/homebrew/bin/gsed "$@"\n', true);
    put(join(bin, 'flock'), `#!/usr/bin/env python3
import sys,fcntl,os,subprocess
a=sys.argv[1:]; nonblock='-n' in a;a=[x for x in a if x!='-n'];p=a.pop(0)
f=int(p) if p.isdigit() else os.open(p,os.O_CREAT|os.O_RDWR,0o600)
try:fcntl.flock(f,fcntl.LOCK_EX|(fcntl.LOCK_NB if nonblock else 0))
except BlockingIOError:sys.exit(1)
if a:sys.exit(subprocess.call(a))
`, true);
  }
  const secrets = join(fx.dir, 'review.env'); put(secrets, 'ANTHROPIC_API_KEY=fixture-review-key\n');
  const env = { PATH: `${bin}:${process.env.PATH}`, HOME: home, TMPDIR: fx.dir, REVIEW_SECRETS_FILE: secrets, REVIEW_MIN_FREE_GIB: '0' };
  const run = (...args) => spawnSync('bash', [join(root, 'agent/review.sh'), 'review/x', '--depth', 'small', '--intent', 'fixture intent', '--trust-ref-flows', ...args], { env, encoding: 'utf8', timeout: 30_000 });
  return { ...fx, home, clone, state, calls, marker, controller, head, secrets, run };
}
test('NORMAL entrypoint defaults to packet without Cloud token, ignores malicious ref controller/hooks, reports exact evidence', () => {
  const fx = entryFixture();
  try {
    const result = fx.run();
    assert.equal(result.status, 0, `${result.stdout}\n${result.stderr}`);
    assert.ok(!existsSync(fx.marker), 'reviewed code never executed');
    const calls = readFileSync(fx.calls, 'utf8').trim().split('\n').map(JSON.parse);
    assert.equal(calls.length, 4); assert.equal(new Set(calls.map(c => c.cwd)).size, 4);
    assert.ok(calls.every(c => !c.cwd.startsWith(fx.clone)));
    assert.ok(calls.every(c => c.env.includes('ANTHROPIC_API_KEY') && !c.env.includes('FLOWS_CLOUD_TOKEN') && !c.env.includes('TYPESAFE_API_KEY')));
    const summary = JSON.parse(readFileSync(join(fx.state, 'cloud/summary.json')));
    assert.equal(summary.controller, fx.controller); assert.equal(summary.head, fx.head);
    assert.equal(summary.backend, 'packet'); assert.equal(hash(readFileSync(join(fx.state, 'packet/input.json'))), summary.packetSha256);
    const receipt = JSON.parse(readFileSync(join(fx.state, 'cloud/release-readiness.json')));
    assert.equal(receipt.packetSha256, summary.packetSha256); assert.equal(receipt.sourceTree, summary.tree);
    assert.match(result.stdout, /Backend: packet/); assert.ok(!result.stdout.includes('fixture-review-key'));
  } finally { fx.clean(); }
});
for (const mode of ['tools', 'malformed']) test(`NORMAL entrypoint ${mode} provider completion refuses, no readiness`, () => {
  const fx = entryFixture(mode);
  try { const result = fx.run(); assert.equal(result.status, 3, `${result.stdout}\n${result.stderr}`); assert.ok(!existsSync(join(fx.state, 'cloud/release-readiness.json'))); assert.ok(!existsSync(fx.marker)); }
  finally { fx.clean(); }
});
test('NORMAL entrypoint missing separately provisioned key refuses; explicit Cloud still requires Cloud auth', () => {
  const fx = entryFixture();
  try {
    put(fx.secrets, 'ANTHROPIC_API_KEY=\n');
    const packet = fx.run(); assert.equal(packet.status, 3, `${packet.stdout}\n${packet.stderr}`); assert.match(packet.stdout + packet.stderr, /packet_auth_missing/);
    assert.ok(!existsSync(fx.calls));
    const cloud = fx.run('--backend', 'cloud'); assert.equal(cloud.status, 3); assert.match(cloud.stderr, /cloud_auth_missing/);
    assert.ok(!existsSync(join(fx.state, 'cloud/release-readiness.json')));
  } finally { fx.clean(); }
});
test('NORMAL entrypoint unsupported lead and missing context fail before reviewer admission', () => {
  for (const args of [['--lead', 'codex'], ['--context', 'missing.txt']]) {
    const fx = entryFixture();
    try { const result = fx.run(...args); assert.equal(result.status, 3, result.stdout + result.stderr); assert.ok(!existsSync(fx.calls)); assert.ok(!existsSync(join(fx.state, 'cloud/release-readiness.json'))); }
    finally { fx.clean(); }
  }
});
test('NORMAL entrypoint refuses readiness if CI changes the exact reviewed source', () => {
  const fx = entryFixture('ci-mutates');
  try { const result = fx.run(); assert.equal(result.status, 3, result.stdout + result.stderr); assert.match(result.stdout + result.stderr, /packet_source_changed/); assert.ok(!existsSync(join(fx.state, 'cloud/release-readiness.json'))); }
  finally { fx.clean(); }
});
test('trusted depth/plan cannot omit intent, platform or verification coverage', async () => {
  const fx = fixture(); let admitted = 0;
  try {
    const req = request(fx, 'deep', { flows: ['adversarial-review'] });
    await assert.rejects(runPacket(req, async () => { admitted++; }), /trusted depth\/plan/);
    assert.equal(admitted, 0);
  } finally { fx.clean(); }
});
test('NORMAL entrypoint unsupported bare-mode version refuses before any prompt', () => {
  const fx = entryFixture('old');
  try { const result = fx.run(); assert.equal(result.status, 3, result.stdout + result.stderr); assert.match(result.stdout + result.stderr, /requires verified bare-mode version/); assert.ok(!existsSync(fx.calls)); }
  finally { fx.clean(); }
});
test('missing executable and reused reviewer session fail closed without a summary', async () => {
  const fx = fixture();
  try {
    await assert.rejects(claudeAdapter(join(fx.dir, 'missing-executable'), 'fixture-key', fx.repo), /ENOENT/);
    await assert.rejects(runPacket(request(fx), async () => async prompt => {
      const result = complete(/reviewer=([^\n]+)/.exec(prompt)[1]);
      result.worker.sessionId = 'same-session'; return result;
    }), /reused independent reviewer identity/);
    assert.ok(!existsSync(join(fx.state, 'cloud/summary.json')));
  } finally { fx.clean(); }
});
