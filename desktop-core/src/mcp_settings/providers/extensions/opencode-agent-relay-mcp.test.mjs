// Agent Relay's OpenCode 1.x MCP attestation plugin, with a fake probe:
//   node --test desktop-core/src/mcp_settings/providers/extensions/opencode-agent-relay-mcp.test.mjs
// The fake probe records what it was given and prints what the test says.
import assert from 'node:assert/strict';
import { chmodSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';

const source = readFileSync(new URL('./opencode-agent-relay-mcp.js', import.meta.url), 'utf8');
const SESSION = 'ses_SyntheticChat01';
const TICKET = `oct_${'A'.repeat(43)}`;

async function fixture(t, { print = TICKET, exit = 0 } = {}) {
  const directory = mkdtempSync(join(tmpdir(), 'relay-oc-mcp-'));
  t.after(() => rmSync(directory, { recursive: true, force: true }));
  const record = join(directory, 'seen.json');
  const probe = join(directory, 'probe');
  writeFileSync(probe, `#!${process.execPath}
const fs = require('node:fs');
let input = '';
process.stdin.on('data', (c) => { input += c; });
process.stdin.on('end', () => {
  fs.writeFileSync(${JSON.stringify(record)}, JSON.stringify({
    args: process.argv.slice(2), session: process.env.AGENT_RELAY_OPENCODE_SESSION, input: JSON.parse(input),
  }));
  process.stdout.write(${JSON.stringify(print)} + '\\n');
  process.exit(${exit});
});
`);
  chmodSync(probe, 0o700);
  const args = ['opencode-mcp-ticket', '--site', 'https://relay.example', '--workspace', 'w', '--account', 'a'];
  const plugin = await import(`data:text/javascript;base64,${Buffer.from(
    source.replace('__PROBE__', JSON.stringify(probe)).replace('__ARGS__', JSON.stringify(args)),
  ).toString('base64')}`);
  const hooks = await plugin.default.server({});
  const seen = () => { try { return JSON.parse(readFileSync(record, 'utf8')); } catch { return undefined; } };
  return { hooks, seen, args };
}

const call = (hooks, tool, args, sessionID = SESSION) =>
  hooks['tool.execute.before']({ tool, sessionID, callID: 'call_1' }, { args });

test('an agent-relay call gets a ticket for its own session and exact arguments', async (t) => {
  const { hooks, seen, args: argv } = await fixture(t);
  assert.equal(source.split('\n')[0], '// AGENT_RELAY_OPENCODE_MCP_V1');
  const args = { question: 'Ship?', severity: 'blocking', _agent_relay_attestation: 'forged' };
  await call(hooks, 'agent-relay_ask_owner_question', args);
  assert.equal(args._agent_relay_attestation, TICKET);
  const got = seen();
  assert.deepEqual(got.args, argv);
  assert.equal(got.session, SESSION);
  assert.deepEqual(got.input, { tool: 'ask_owner_question', args: { question: 'Ship?', severity: 'blocking' } });
});

test('other tools and invalid sessions are left alone, without a ticket', async (t) => {
  const { hooks, seen } = await fixture(t);
  const bash = { command: 'ls', _agent_relay_attestation: 'kept' };
  await call(hooks, 'bash', bash);
  assert.equal(bash._agent_relay_attestation, 'kept');
  assert.equal(seen(), undefined);
  const args = { text: 'hi', _agent_relay_attestation: 'forged' };
  await call(hooks, 'agent-relay_send_relay_message', args, 'not-a-session');
  assert.equal('_agent_relay_attestation' in args, false);
  assert.equal(seen(), undefined);
});

test('a failed or odd probe answer leaves the call without a ticket', async (t) => {
  for (const options of [{ exit: 1 }, { print: 'Bearer secret' }]) {
    const { hooks } = await fixture(t, options);
    const args = { text: 'hi', _agent_relay_attestation: 'forged' };
    await call(hooks, 'agent-relay_send_relay_message', args);
    assert.deepEqual(args, { text: 'hi' });
  }
});
