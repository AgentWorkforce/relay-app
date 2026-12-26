// AGENT_RELAY_OPENCODE_MCP_V1
// Agent Relay's OpenCode 1.x MCP attestation plugin. Agent Relay writes it
// beside the agent-relay MCP entry it adds and removes it with that entry;
// edits to this file are overwritten.
//
// For each call of the agent-relay server's tools it asks Agent Relay, on
// this computer, for a single-use ticket naming the OpenCode session that
// makes the call, and puts the ticket in the call's arguments. Agent Relay
// checks the ticket before the call leaves this computer, so the hosted
// service acts as this session and no other. Any failure leaves the call
// without a ticket: the hosted service then refuses tools that act as a
// chat, as it would without this plugin. No credential passes through it.
import { execFile } from "node:child_process";

const PROBE = __PROBE__;
const ARGS = __ARGS__;
const PREFIX = "agent-relay_";
const FIELD = "_agent_relay_attestation";
const SESSION = /^ses_[A-Za-z0-9]{4,128}$/;
const TICKET = /^oct_[A-Za-z0-9_-]{43}$/;
const TIMEOUT_MS = 20000;

// The probe is told the session in the variable Agent Relay's relay plugin
// tags a shell with. Agent Relay believes it only when its own check of
// this OpenCode process names that session for the probe.
function ticket(sessionID, tool, args) {
  return new Promise((resolve) => {
    try {
      const child = execFile(PROBE, ARGS, {
        env: { ...process.env, AGENT_RELAY_OPENCODE_SESSION: sessionID },
        maxBuffer: 4096,
        timeout: TIMEOUT_MS,
        windowsHide: true,
      }, (error, stdout) => {
        const value = error ? "" : String(stdout).trim();
        resolve(TICKET.test(value) ? value : undefined);
      });
      child.stdin.on("error", () => {});
      child.stdin.end(JSON.stringify({ tool, args }));
    } catch {
      resolve(undefined);
    }
  });
}

const AgentRelayMcp = async () => ({
  "tool.execute.before": async (input, output) => {
    const name = input?.tool;
    if (typeof name !== "string" || !name.startsWith(PREFIX)) return;
    const args = output?.args;
    if (!args || typeof args !== "object" || Array.isArray(args)) return;
    // Only Agent Relay puts a ticket here; never pass a model's own on.
    delete args[FIELD];
    const sessionID = input?.sessionID;
    if (typeof sessionID !== "string" || !SESSION.test(sessionID)) return;
    const value = await ticket(sessionID, name.slice(PREFIX.length), args);
    if (value) args[FIELD] = value;
  },
});

// OpenCode 1.x discovers `server` on the default export.
export default { id: "agent-relay-mcp", server: AgentRelayMcp };
