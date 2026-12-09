// Trusted controller plumbing. Reviewed git objects are data, never modules,
// commands, configuration or filesystem paths to follow.
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';

export const MAX_PACKET = 2 * 1024 * 1024;
export const MAX_BLOB = 512 * 1024;
export const hash = value => createHash('sha256').update(value).digest('hex');
const fail = message => { throw Error(message); };
export function git(repo, ...args) {
  return execFileSync('git', ['-c', 'core.fsmonitor=false', '-c', 'core.hooksPath=/dev/null', ...args], {
    cwd: repo, encoding: 'utf8', timeout: 20_000, maxBuffer: MAX_PACKET + 1,
    env: { PATH: process.env.PATH, HOME: process.env.HOME, GIT_CONFIG_NOSYSTEM: '1', GIT_CONFIG_GLOBAL: '/dev/null', GIT_TERMINAL_PROMPT: '0' },
    stdio: ['ignore', 'pipe', 'pipe'],
  });
}
export function safePath(path) {
  if (typeof path !== 'string' || !path || /[\x00-\x1f\x7f\\]/.test(path) || path.startsWith('/') || path.split('/').some(p => !p || p === '.' || p === '..')) fail('unsafe packet path');
  if (path.split('/').some(p => p === '.git' || /^\.env(?:\.|$)/.test(p) || /^(?:credentials|auth)\.json$|\.(?:pem|p12|key)$/.test(p))) fail('credential-shaped packet path');
  return path;
}
function blob(repo, ref, path) {
  const entry = git(repo, 'ls-tree', '-z', ref, '--', path).split('\0').filter(Boolean);
  if (!entry.length) return null;
  if (entry.length !== 1 || !/^100(?:644|755) blob [a-f0-9]+\t/.test(entry[0])) fail('packet context must be a regular tracked blob');
  const value = git(repo, 'show', `${ref}:${path}`);
  if (Buffer.byteLength(value) > MAX_BLOB || value.includes('\0') || value.includes('\ufffd')) fail('binary, invalid UTF-8 or oversized packet context');
  return value;
}
export function preparePacket(repo, base, context = []) {
  const head = git(repo, 'rev-parse', 'HEAD').trim();
  const tree = git(repo, 'rev-parse', 'HEAD^{tree}').trim();
  const mergeBase = git(repo, 'merge-base', base, head).trim();
  const files = git(repo, 'diff', '--name-only', '-z', '--no-renames', mergeBase, head).split('\0').filter(Boolean).map(safePath);
  if (!files.length) fail('nothing to review');
  const patch = git(repo, 'diff', '--no-ext-diff', '--no-textconv', '--no-renames', '--unified=3', mergeBase, head, '--');
  const sources = [...new Set([...files, ...context.map(safePath)])].map(path => {
    const before = blob(repo, mergeBase, path), after = blob(repo, head, path);
    if (before === null && after === null) fail('requested context is absent from both git trees');
    return { path, before, after };
  });
  const packet = { version: 1, head, tree, mergeBase, files, patch, sources };
  const text = JSON.stringify(packet);
  if (Buffer.byteLength(text) > MAX_PACKET) fail('packet exceeds 2 MiB; split the change or choose the isolated Cloud backend');
  return { packet, text, sha256: hash(text) };
}
export function validateFindings(value, files, reviewer) {
  if (value?.reviewer !== reviewer || value?.complete !== true || !Array.isArray(value?.limitations) || value.limitations.length || !Array.isArray(value?.findings)) fail('incomplete review or unavailable context');
  if (value.findings.length > 200) fail('too many findings');
  for (const f of value.findings) {
    if (!['blocker', 'major', 'minor', 'nit'].includes(f?.severity) || !Number.isInteger(f?.line) || f.line < 1 || !files.includes(f.file)) fail('finding outside scope or invalid severity/line');
    for (const key of ['title', 'failure_scenario', 'evidence', 'fix']) if (typeof f[key] !== 'string' || !f[key].trim() || f[key].length > 12_000) fail('missing or oversized finding evidence');
  }
  return value;
}
export function validateDisposition(report, originals) {
  if (!Array.isArray(report.dropped)) fail('verifier must account for every original finding');
  const ids = new Set(originals.map(f => f.id)), seen = new Set();
  for (const item of [...report.findings, ...report.dropped]) {
    if (!Array.isArray(item.sourceIds) || !item.sourceIds.length) fail('verifier omitted source IDs');
    for (const id of item.sourceIds) {
      if (!ids.has(id) || seen.has(id)) fail('verifier invented or duplicated a source ID');
      seen.add(id);
    }
    if (report.dropped.includes(item) && (typeof item.reason !== 'string' || !item.reason.trim())) fail('verifier dropped a finding without evidence');
  }
  if (seen.size !== ids.size) fail('verifier silently omitted a finding');
}
