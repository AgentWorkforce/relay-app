// This is a tool-free *protocol*, not the advisory readonly permission preset.
// Bare mode (>=2.1.286) disables hooks, discovery and background execution
// before startup, including hooks supplied in settings. It requires an API key;
// we neither read/copy OAuth files nor run a credential helper.
// https://code.claude.com/docs/en/headless#start-faster-with-bare-mode
import { spawn } from 'node:child_process';
import { mkdtempSync, rmSync, realpathSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

export const CLAUDE_FLAGS = ['--bare', '--restricted', '-p', '--tools', '', '--disallowedTools', '*',
  '--strict-mcp-config', '--mcp-config', '{"mcpServers":{}}', '--setting-sources', '',
  '--settings', '{"disableAllHooks":true,"disableClaudeAiConnectors":true}',
  '--disable-slash-commands', '--no-session-persistence', '--permission-mode', 'plan'];
export function cleanEnvironment(home, key) {
  return { PATH: process.env.PATH, HOME: home, TMPDIR: home, LANG: 'en_US.UTF-8',
    ...(key ? { ANTHROPIC_API_KEY: key } : {}) };
}
// Bounded output and wallclock; only the process this controller started is
// signalled. No shell, branch executable, arbitrary adapter or retry is used.
export function invoke(command, args, { cwd, env, input = '', timeout = 20_000 }) {
  return new Promise((resolve, reject) => {
    const child = spawn(command, args, { cwd, env, stdio: ['pipe', 'pipe', 'pipe'] });
    let out = '', bytes = 0, problem;
    const stop = reason => { problem ??= reason; child.kill('SIGKILL'); };
    const timer = setTimeout(() => stop('reviewer timed out'), timeout);
    child.stdout.on('data', data => { bytes += data.length; if (bytes > 1024 * 1024) stop('reviewer output exceeded limit'); else out += data; });
    // Do not retain/log stderr: it can contain credentials or local paths.
    child.stderr.on('data', data => { bytes += data.length; if (bytes > 1024 * 1024) stop('reviewer output exceeded limit'); });
    child.on('error', () => { clearTimeout(timer); reject(Error('reviewer executable unavailable')); });
    child.on('close', code => { clearTimeout(timer); if (problem || code !== 0) reject(Error(problem || 'reviewer exited unsuccessfully')); else resolve(out); });
    child.stdin.on('error', () => {});
    child.stdin.end(input);
  });
}
export function decodeClaude(text) {
  let events;
  try { events = text.trim().split('\n').map(line => JSON.parse(line)); }
  catch { throw Error('malformed reviewer event stream'); }
  const init = events.filter(e => e.type === 'system' && e.subtype === 'init');
  if (init.length !== 1 || !['tools', 'mcp_servers', 'plugins'].every(k => Array.isArray(init[0][k]) && init[0][k].length === 0)) throw Error('reviewer did not attest an empty tool/MCP/plugin set');
  for (const e of events) {
    if (e.type === 'system' && /hook|plugin_install/.test(e.subtype ?? '')) throw Error('unexpected executable customization event');
    if (e.message?.content?.some(b => b.type === 'tool_use' || b.type === 'tool_result') || e.event?.content_block?.type === 'tool_use') throw Error('unexpected reviewer tool use');
  }
  const results = events.filter(e => e.type === 'result');
  if (results.length !== 1 || results[0].is_error !== false || results[0].subtype !== 'success') throw Error('no successful independent reviewer completion');
  try { return { ...JSON.parse(results[0].result), worker: { cli: 'claude', model: init[0].model, sessionId: init[0].session_id } }; }
  catch { throw Error('malformed reviewer findings JSON'); }
}
export async function claudeAdapter(command, key, repo) {
  if (!key) throw Error('packet_auth_missing: provisioned ANTHROPIC_API_KEY required; no OAuth/helper fallback');
  const executable = realpathSync(command);
  if (executable.startsWith(`${realpathSync(repo)}/`)) throw Error('reviewer executable must not come from the reviewed tree');
  const cwd = mkdtempSync(join(tmpdir(), 'relay-review-worker-'));
  let version;
  try {
    const env = cleanEnvironment(cwd);
    version = await invoke(executable, ['--bare', '--version'], { cwd, env });
    const match = /\b(\d+)\.(\d+)\.(\d+)\b/.exec(version);
    if (!match || Number(match[1]) !== 2 || Number(match[2]) < 1 || (Number(match[2]) === 1 && Number(match[3]) < 286)) throw Error('packet Claude requires verified bare-mode version >=2.1.286 (major 2)');
    // Help omits some supported flags. The documented minimum establishes
    // bare/restricted semantics; an unsupported launch combination must still
    // fail CLI parsing, and no completion is accepted without empty surfaces.
  } finally { rmSync(cwd, { recursive: true, force: true }); }
  return async (prompt, model, timeout) => {
    const work = mkdtempSync(join(tmpdir(), 'relay-review-worker-'));
    try {
      const result = decodeClaude(await invoke(executable, [...CLAUDE_FLAGS, '--output-format', 'stream-json', '--verbose', '--model', model],
        { cwd: work, env: cleanEnvironment(work, key), input: prompt, timeout }));
      if (result.worker.model !== model || typeof result.worker.sessionId !== 'string' || !result.worker.sessionId) throw Error('reviewer model/session identity missing or substituted');
      result.worker.version = version.trim();
      return result;
    } finally { rmSync(work, { recursive: true, force: true }); }
  };
}
