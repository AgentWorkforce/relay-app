//! Per-call proof that a hosted Agent Relay MCP tool call comes from one
//! Claude Code chat registered on this installation.
//!
//! Claude Code caches `headersHelper` output per MCP connection, so the
//! hosted server cannot tell which chat makes a call from its headers. Agent
//! Relay's PreToolUse hook (`claude-attestation-hook`) runs for every
//! hosted Agent Relay tool call. For a tool that acts as the chat
//! ([`needs_proof`]) it asks the core for a proof over the session socket.
//!
//! When Cloud advertises `claude_attestation_handoff`, the core hands the
//! proof to Cloud before the hook returns, keyed by Claude's `tool_use_id`
//! ([`HANDOFF_PATH`]), and the hook leaves the call exactly as Claude made
//! it. Cloud matches the proof to the call by
//! `params._meta["claudecode/toolUseId"]`, which Claude Code sets and the
//! model cannot. Claude Code's auto mode refuses any call whose input a hook
//! changed, so the hook must not rewrite one.
//!
//! An older Cloud without the handoff gets the proof in the call's arguments
//! as `_agent_relay_attestation` instead, overwriting any value already
//! there. Either way Cloud verifies it against the key this installation
//! registered through the desktop identity sync.
//!
//! The proof is a compact JWS (`alg: EdDSA`) signed with one Ed25519 key per
//! installation, kept private in the app data directory and never logged:
//!
//! ```text
//! header  {"alg":"EdDSA","kid":"<kid>","typ":"agent-relay-attest+jws"}
//! payload {"v":1,"kind":"claude","sid","src","tuid","tool","iat","exp"}
//! ```
//!
//! `kid` is base64url (no padding) of the first 16 bytes of SHA-256 over the
//! raw 32-byte public key. A call the core does not sign carries no proof,
//! and Cloud then refuses actor-dependent tools for it.

use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine;
use ring::signature::{Ed25519KeyPair, KeyPair};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::Path;
use std::sync::{Arc, Mutex};

/// The proof version that binds the actor credential at hosted dispatch.
pub(crate) const BOUND_PROOF_VERSION: u8 = 2;

/// The private key's file in the app data directory.
pub const KEY_FILE: &str = "claude-attestation-key.json";
/// The tool argument that carries the proof.
pub const FIELD: &str = "_agent_relay_attestation";
/// The protected header's `typ`.
pub const TYPE: &str = "agent-relay-attest+jws";
/// How long a proof is valid, in seconds.
pub const LIFETIME_SECS: u64 = 60;
/// The hook's subcommand; also how the hook is recognized as Agent Relay's.
pub const SUBCOMMAND: &str = "claude-attestation-hook";
/// The hosted MCP server name Agent Relay writes into Claude's config.
pub const SERVER: &str = "agent-relay";
/// A tool's own name as the hook's parser takes it ([`valid_tool_name`]).
macro_rules! tool_pattern {
    () => {
        "[A-Za-z0-9_-]+"
    };
}

/// The cloud Agent Relay connector and web-plugin alternatives, exactly the
/// names [`cloud_connector_tool`] takes. Claude Code compiles a matcher as a
/// case-sensitive regular expression, so each letter of the connector's
/// name lists both cases, as the parser's case-insensitive comparison does.
/// The server is everything before the first `__`: a connector suffix and a
/// plugin name hold no `__`, and a plugin name neither starts nor ends with
/// `_`.
macro_rules! cloud_connector_pattern {
    () => {
        concat!(
            "mcp__agent-relay-sessions__",
            tool_pattern!(),
            "|mcp__plugin_[^_]([^_]|_[^_])*_agent-relay-sessions__",
            tool_pattern!(),
            "|mcp__claude_ai_[Aa][Gg][Ee][Nn][Tt][_-]?[Rr][Ee][Ll][Aa][Yy](-([^_]|_[^_])+|_[^_]([^_]|_[^_])*)?__",
            tool_pattern!()
        )
    };
}

/// The PreToolUse matcher: the user-scope server, the same server bundled in a
/// plugin (`mcp__plugin_<plugin>_agent-relay__<tool>`), and cloud Agent Relay
/// connectors/web-plugin servers (`mcp__claude_ai_Agent_Relay__<tool>` in any
/// letter case and spelling the hook takes, `mcp__agent-relay-sessions__<tool>`,
/// and `mcp__plugin_<plugin>_agent-relay-sessions__<tool>`) so local chats
/// cannot register or act on the relay through a cloud connector instead of
/// the local desktop MCP. Every alternative takes exactly the names the hook
/// parses, except that a plugin whose own name holds `_agent-relay__` may run
/// the hook for a call it then leaves alone.
pub const MATCHER: &str = concat!(
    "^(mcp__agent-relay__",
    tool_pattern!(),
    "|mcp__plugin_.+_agent-relay__",
    tool_pattern!(),
    "|",
    cloud_connector_pattern!(),
    ")$"
);
/// The cloud Agent Relay connector and web-plugin alternatives of
/// [`MATCHER`], which a site profile build's matcher covers too.
const CLOUD_CONNECTOR_MATCHER: &str = cloud_connector_pattern!();
/// The web-plugin server name, never a profile build's own.
const CLOUD_SESSIONS_SERVER: &str = "agent-relay-sessions";
/// Set in a Claude Code on the web (remote) session; either one is enough.
const REMOTE_ENV: &str = "CLAUDE_CODE_REMOTE";
const REMOTE_SESSION_ENV: &str = "CLAUDE_CODE_REMOTE_SESSION_ID";
/// Longest profile id kept readable in a server name. Claude tool names are
/// at most 64 characters, and `mcp__agent-relay-<id>__list_relay_spawn_targets`
/// stays within that.
const PROFILE_ID_MAX: usize = 20;
/// The session-socket route the hook asks.
pub const ROUTE: &str = "/claude/attestation";
/// Longest `tool_use_id` signed.
const TOOL_USE_ID_MAX: usize = 256;
/// Cloud's handoff route under the account workspace's messaging API:
/// `POST {"attestation": "<compact JWS>"}`, 204 once stored.
pub const HANDOFF_PATH: &str = "messaging/desktop-identities/attestations";

/// Hosted tools that never act as the chat: Cloud answers them the same
/// with or without a proof (its `RELAY_IDENTITY_FREE_TOOLS`, shared-session
/// reads, team activity and screens in `tool-catalog.ts`). They are not
/// signed, so they cost no round trip. Any tool not named here is signed,
/// so a tool Cloud adds later keeps its chat identity.
const IDENTITY_FREE_TOOLS: &[&str] = &[
    "list_relay_agents",
    "get_relay_agent_card",
    "open_shared_sessions",
    "search_shared_sessions",
    "get_shared_session",
    "get_shared_session_context",
    "list_session_timings",
    "list_session_summaries",
    "get_session_summary",
    "list_team_activity",
    "show_ui",
    "show_ui_guide",
];

/// Whether a hosted tool acts as the chat, and so is signed.
pub fn needs_proof(tool: &str) -> bool {
    !IDENTITY_FREE_TOOLS.contains(&tool)
}

pub mod hook;

#[derive(Serialize, Deserialize)]
struct StoredKey {
    version: u32,
    /// PKCS#8 v2, base64.
    key: String,
}

/// This installation's attestation key. Deliberately not `Debug`.
pub struct Key {
    pair: Ed25519KeyPair,
    kid: String,
}

impl Key {
    /// The key at `path`, created on first use. A file that exists but
    /// cannot be read is an error and is left in place.
    pub fn load_or_create(path: &Path) -> Result<Key, String> {
        const UNREADABLE: &str = "The Claude attestation key is unreadable.";
        match std::fs::read(path) {
            Ok(bytes) => {
                let stored: StoredKey = serde_json::from_slice(&bytes).map_err(|_| UNREADABLE)?;
                let pkcs8 = STANDARD.decode(&stored.key).map_err(|_| UNREADABLE)?;
                Key::from_pkcs8(&pkcs8).ok_or_else(|| UNREADABLE.into())
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                const CREATE: &str = "Could not create the Claude attestation key.";
                let rng = ring::rand::SystemRandom::new();
                let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).map_err(|_| CREATE)?;
                let key = Key::from_pkcs8(pkcs8.as_ref()).ok_or(CREATE)?;
                let stored = StoredKey {
                    version: 1,
                    key: STANDARD.encode(pkcs8.as_ref()),
                };
                let bytes = serde_json::to_vec(&stored).map_err(|_| CREATE)?;
                agent_relay_node::platform::fs::write_private(path, &bytes).map_err(|_| CREATE)?;
                Ok(key)
            }
            Err(_) => Err(UNREADABLE.into()),
        }
    }

    fn from_pkcs8(pkcs8: &[u8]) -> Option<Key> {
        let pair = Ed25519KeyPair::from_pkcs8(pkcs8).ok()?;
        let kid = kid(pair.public_key().as_ref());
        Some(Key { pair, kid })
    }

    pub fn kid(&self) -> &str {
        &self.kid
    }

    /// The raw 32-byte public key.
    pub fn public_key(&self) -> &[u8] {
        self.pair.public_key().as_ref()
    }

    /// The identity sync's `attestation_key` field.
    pub fn registration(&self) -> Value {
        json!({
            "kid": self.kid,
            "alg": "Ed25519",
            "public_key": URL_SAFE_NO_PAD.encode(self.public_key()),
        })
    }

    /// The compact JWS over `claims`.
    pub fn sign(&self, claims: &Claims<'_>) -> Option<String> {
        self.sign_payload(claims)
    }

    /// A Cloud that opts into active aliases checks the selected credential
    /// again at dispatch. The proof carries a per-call digest, never the token.
    pub(crate) fn sign_for_sender(
        &self,
        mut claims: Claims<'_>,
        sender: ProofSender<'_>,
    ) -> Option<String> {
        claims.v = BOUND_PROOF_VERSION;
        let mut digest = Sha256::new();
        digest.update(claims.tuid.as_bytes());
        digest.update([0]);
        digest.update(sender.token.as_bytes());
        self.sign_payload(&BoundClaims {
            claims,
            agent_id: sender.agent_id,
            link_address: sender.link_address,
            workspace_id: sender.workspace_id,
            user_id: sender.user_id,
            credential_sha256: URL_SAFE_NO_PAD.encode(digest.finalize()),
        })
    }

    /// Signs another native provider's versioned payload with this installation key.
    pub(crate) fn sign_payload(&self, claims: &impl Serialize) -> Option<String> {
        let header = json!({"alg": "EdDSA", "kid": self.kid, "typ": TYPE});
        let signing_input = format!(
            "{}.{}",
            URL_SAFE_NO_PAD.encode(serde_json::to_vec(&header).ok()?),
            URL_SAFE_NO_PAD.encode(serde_json::to_vec(claims).ok()?)
        );
        let signature = self.pair.sign(signing_input.as_bytes());
        Some(format!(
            "{signing_input}.{}",
            URL_SAFE_NO_PAD.encode(signature.as_ref())
        ))
    }
}

/// `kid` for a raw public key.
pub fn kid(public_key: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(&Sha256::digest(public_key)[..16])
}

/// A proof's payload, in the contract's field order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Claims<'a> {
    pub v: u8,
    pub kind: &'a str,
    pub sid: &'a str,
    pub src: &'a str,
    pub tuid: &'a str,
    pub tool: &'a str,
    pub iat: u64,
    pub exp: u64,
}

pub(crate) struct ProofSender<'a> {
    pub(crate) agent_id: &'a str,
    pub(crate) token: &'a str,
    pub(crate) link_address: &'a str,
    pub(crate) workspace_id: &'a str,
    pub(crate) user_id: &'a str,
}

#[derive(Serialize)]
struct BoundClaims<'a> {
    #[serde(flatten)]
    claims: Claims<'a>,
    agent_id: &'a str,
    link_address: &'a str,
    workspace_id: &'a str,
    user_id: &'a str,
    credential_sha256: String,
}

impl<'a> Claims<'a> {
    pub fn new(sid: &'a str, src: &'a str, tuid: &'a str, tool: &'a str, iat: u64) -> Self {
        Claims {
            v: 1,
            kind: "claude",
            sid,
            src,
            tuid,
            tool,
            iat,
            exp: iat + LIFETIME_SECS,
        }
    }
}

/// The hosted MCP server name this core's build writes into Claude Code and
/// Codex: [`SERVER`] for the core on the default socket and for the
/// development build, whose clients are private. A site profile build's core
/// runs on `core.<bundle id>.sock` beside Agent Relay's, so its entry is
/// `agent-relay-<profile id>`: the bundle id from that socket name, without
/// Agent Relay's own `com.agentrelay.desktop.` prefix, in letters, digits and
/// `-`. An id too long for Claude's tool names is a digest of it instead.
pub fn server_for(config: &agent_relay_node::relay::daemon::Config) -> String {
    use agent_relay_node::relay::{local::is_development, paths};
    if is_development(config) || config.paths.socket == paths::default_socket(&config.home) {
        return SERVER.into();
    }
    let name = config
        .paths
        .socket
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let name = name.strip_prefix("core.").unwrap_or(&name);
    let name = name.strip_suffix(".sock").unwrap_or(name);
    let bundle = name.strip_prefix("com.agentrelay.desktop.").unwrap_or(name);
    let id: String = bundle
        .chars()
        .map(|c| match c {
            'a'..='z' | '0'..='9' | '-' => c,
            'A'..='Z' => c.to_ascii_lowercase(),
            _ => '-',
        })
        .collect();
    let id = if id.is_empty() || id.len() > PROFILE_ID_MAX {
        format!("{:x}", Sha256::digest(bundle.as_bytes()))[..12].to_string()
    } else {
        id
    };
    format!("{SERVER}-{id}")
}

/// The PreToolUse matcher for `server`: [`MATCHER`] for Agent Relay's own;
/// for a profile build's, its user-scope server and the cloud Agent Relay
/// connectors and web-plugin servers, so its chats are redirected to it too.
pub fn matcher_for(server: &str) -> String {
    if server == SERVER {
        MATCHER.into()
    } else {
        format!(
            "^(mcp__{server}__{}|{CLOUD_CONNECTOR_MATCHER})$",
            tool_pattern!()
        )
    }
}

/// The local server a hook redirects cloud connector calls to: the profile
/// build's named with `--server`, else Agent Relay's [`SERVER`]. A name that
/// is neither is never repeated to the model.
pub fn local_server(server: Option<&str>) -> &str {
    match server {
        Some(server) if server != CLOUD_SESSIONS_SERVER && profile_server(server) => server,
        _ => SERVER,
    }
}

/// The local servers a cloud connector denial names: `own`, the hook's
/// [`local_server`], and every server `installed` beside it in the same
/// Claude login ([`installed_servers`]). Agent Relay's comes first, then the
/// profile builds' in name order, so the stock hook and every profile build's
/// hook, which all match a connector call, deny it with the same answer
/// whichever was installed first.
pub fn redirect_servers(own: &str, installed: &[String]) -> Vec<String> {
    let mut servers: Vec<String> = installed
        .iter()
        .map(|server| local_server(Some(server)).to_string())
        .chain(std::iter::once(own.to_string()))
        .collect();
    servers.sort_by(|a, b| (a != SERVER, a).cmp(&(b != SERVER, b)));
    servers.dedup();
    servers
}

/// The local servers whose identity hooks redirect cloud connector calls in
/// Claude's `settings` (one login's `settings.json`), in file order: each
/// `claude-attestation-hook` command's `--server`, or Agent Relay's
/// [`SERVER`] for a hook without one. An earlier profile build's hook, which
/// names its `--socket` but no `--server`, does not match connector calls
/// and is left out. Both Unix and Windows quoting are read.
pub fn installed_servers(settings: &Value) -> Vec<String> {
    settings["hooks"]["PreToolUse"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|group| group["hooks"].as_array().into_iter().flatten())
        .filter_map(|hook| hook_server(&hook_command_text(hook)?))
        .collect()
}

/// One Claude hook entry's command as a single line in the form
/// `mcp_settings` writes it, whichever form the entry is in. A Windows entry
/// in exec form (`command` is the program, `args` its words; see
/// [`exec_form`]) reads back as `"<program>" <words>`, with each value after
/// `--server` or `--socket` quoted as `command_for` quotes it, so an older
/// one-string entry and a newer exec-form entry for the same hook compare
/// alike.
pub fn hook_command_text(hook: &Value) -> Option<String> {
    let command = hook["command"].as_str()?;
    let Some(args) = hook["args"].as_array() else {
        return Some(command.to_string());
    };
    let mut text = format!("\"{command}\"");
    let mut previous: Option<&str> = None;
    for arg in args {
        let arg = arg.as_str()?;
        text.push(' ');
        if matches!(previous, Some("--server" | "--socket")) {
            text.push('"');
            text.push_str(arg);
            text.push('"');
        } else {
            text.push_str(arg);
        }
        previous = Some(arg);
    }
    Some(text)
}

/// A one-line hook command in Windows quoting (`"<program>" <word> "<value>"`,
/// as `mcp_settings::quote` writes it) split into its program and words, for
/// an exec-form entry that runs without a shell. Claude Code runs a one-line
/// hook in PowerShell when it finds no Git Bash, and PowerShell cannot parse
/// a quoted program followed by arguments, so on Windows the hooks
/// `mcp_settings` writes (the identity PreToolUse hook) are written this way
/// (customer-success #8/#4). The core's own SessionStart and AskUserQuestion
/// hooks are still one-line commands. `None` for anything else, such as Unix
/// single quotes or a stray quote, which then keeps the one-line form.
pub fn exec_form(command: &str) -> Option<(String, Vec<String>)> {
    let mut words = Vec::new();
    let mut chars = command.trim().chars().peekable();
    while let Some(&c) = chars.peek() {
        match c {
            ' ' => {
                chars.next();
            }
            '"' => {
                chars.next();
                let mut word = String::new();
                loop {
                    match chars.next()? {
                        '"' => break,
                        ch => word.push(ch),
                    }
                }
                words.push(word);
            }
            '\'' => return None,
            _ => {
                let mut word = String::new();
                while let Some(&ch) = chars.peek() {
                    match ch {
                        ' ' => break,
                        '"' | '\'' => return None,
                        _ => word.push(ch),
                    }
                    chars.next();
                }
                words.push(word);
            }
        }
    }
    let mut words = words.into_iter();
    let program = words.next().filter(|program| !program.is_empty())?;
    Some((program, words.collect()))
}

/// The server one identity hook command redirects to, in the form
/// `<executable> claude-attestation-hook [--server <name>] [--socket <path>] [--dev]`.
fn hook_server(command: &str) -> Option<String> {
    let body = command.trim();
    let body = body.strip_suffix(" --dev").unwrap_or(body).trim_end();
    let (body, socket) = match body.rsplit_once(" --socket ") {
        Some((body, socket)) => (body.trim_end(), Some(socket)),
        None => (body, None),
    };
    let (body, server) = match body.rsplit_once(" --server ") {
        Some((body, server)) => (body.trim_end(), Some(unquote(server.trim()))),
        None => (body, None),
    };
    if !body.ends_with(&format!(" {SUBCOMMAND}")) {
        return None;
    }
    match (server, socket) {
        (Some(server), _) => Some(local_server(Some(server)).to_string()),
        (None, Some(_)) => None,
        (None, None) => Some(SERVER.into()),
    }
}

/// One word as `mcp_settings::quote` wrote it: bare or `'…'` on Unix,
/// `"…"` on Windows.
fn unquote(word: &str) -> &str {
    ['\'', '"']
        .iter()
        .find_map(|quote| word.strip_prefix(*quote)?.strip_suffix(*quote))
        .unwrap_or(word)
}

/// Whether the hook runs in a Claude Code on the web (remote) session:
/// `CLAUDE_CODE_REMOTE` is set to anything but empty, `0` or `false`, or
/// `CLAUDE_CODE_REMOTE_SESSION_ID` names a session. Such a session reaches
/// the relay through the web plugin, so its calls are never redirected.
pub fn remote_session(env: impl Fn(&str) -> Option<String>) -> bool {
    let remote = env(REMOTE_ENV).is_some_and(|value| {
        let value = value.trim();
        !value.is_empty() && value != "0" && !value.eq_ignore_ascii_case("false")
    });
    remote || env(REMOTE_SESSION_ENV).is_some_and(|id| !id.trim().is_empty())
}

/// A profile build's server name as [`server_for`] writes it.
fn profile_server(server: &str) -> bool {
    server
        .strip_prefix(SERVER)
        .and_then(|rest| rest.strip_prefix('-'))
        .is_some_and(|id| {
            !id.is_empty()
                && id
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
}

/// The tool's own name from Claude's `mcp__agent-relay__<tool>` or
/// `mcp__plugin_<plugin>_agent-relay__<tool>`; `None` for any other server.
pub fn tool(full: &str) -> Option<&str> {
    tool_on(full, SERVER)
}

/// The tool's own name from a call the hook was run for, on Agent Relay's
/// server or any profile build's; the hook's matcher picked the server.
pub fn hook_tool(full: &str) -> Option<&str> {
    let server = full.strip_prefix("mcp__")?.split_once("__")?.0;
    if profile_server(server) {
        tool_on(full, server)
    } else {
        tool(full)
    }
}

fn valid_tool_name(tool: &str) -> bool {
    !tool.is_empty()
        && tool
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// The tool's own name from a call to `server`; only Agent Relay's own
/// server comes bundled in a plugin.
pub fn tool_on<'a>(full: &'a str, server: &str) -> Option<&'a str> {
    let rest = full.strip_prefix("mcp__")?;
    let tool = match rest
        .strip_prefix(server)
        .and_then(|rest| rest.strip_prefix("__"))
    {
        Some(tool) => tool,
        None => {
            if server != SERVER {
                return None;
            }
            let (plugin, tool) = rest.strip_prefix("plugin_")?.split_once("_agent-relay__")?;
            if plugin.is_empty() {
                return None;
            }
            tool
        }
    };
    valid_tool_name(tool).then_some(tool)
}

/// The tool's own name when `full` calls a cloud Agent Relay connector or
/// Claude Code on the web plugin (`mcp__claude_ai_Agent_Relay__<tool>`,
/// `mcp__agent-relay-sessions__<tool>`, or
/// `mcp__plugin_<plugin>_agent-relay-sessions__<tool>`).
///
/// Local Claude Code sessions must use the desktop-managed `agent-relay`
/// server (`mcp__agent-relay__<tool>`) so the chat registers locally and its
/// actor calls carry desktop attestation.
pub fn cloud_connector_tool(full: &str) -> Option<&str> {
    let rest = full.strip_prefix("mcp__")?;
    let (server, tool) = rest.split_once("__")?;
    if !valid_tool_name(tool) {
        return None;
    }
    is_cloud_connector_server(server).then_some(tool)
}

fn is_cloud_connector_server(server: &str) -> bool {
    if server == CLOUD_SESSIONS_SERVER {
        return true;
    }
    if let Some(plugin) = server
        .strip_prefix("plugin_")
        .and_then(|rest| rest.strip_suffix("_agent-relay-sessions"))
    {
        return !plugin.is_empty();
    }
    server
        .strip_prefix("claude_ai_")
        .is_some_and(is_agent_relay_connector_name)
}

fn is_agent_relay_connector_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let Some(rest) = lower.strip_prefix("agent") else {
        return false;
    };
    let rest = rest
        .strip_prefix('_')
        .or_else(|| rest.strip_prefix('-'))
        .unwrap_or(rest);
    let Some(suffix) = rest.strip_prefix("relay") else {
        return false;
    };
    suffix.is_empty()
        || ((suffix.starts_with('_') || suffix.starts_with('-')) && suffix.len() > 1)
}

/// A `tool_use_id` the core signs: bounded, printable ASCII.
pub fn valid_tool_use_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= TOOL_USE_ID_MAX && id.bytes().all(|b| b.is_ascii_graphic())
}

/// What the hook sends the core for Claude's PreToolUse input, or `None`
/// when the input is not a PreToolUse call to an object of arguments, or
/// calls a tool that never acts as the chat ([`needs_proof`]).
pub fn hook_request(input: &Value) -> Option<Value> {
    if input["hook_event_name"] != "PreToolUse" || !input["tool_input"].is_object() {
        return None;
    }
    if !hook_tool(input["tool_name"].as_str()?).is_some_and(needs_proof) {
        return None;
    }
    let mut request = json!({
        "session_id": input["session_id"].as_str()?,
        "tool_name": input["tool_name"].as_str()?,
        "tool_use_id": input["tool_use_id"].as_str()?,
    });
    // A join's chosen name is checked against the already-registered local
    // identity. The hook never registers a chat; it only provides a command
    // that Claude runs through the normal permission policy when needed.
    if hook_tool(input["tool_name"].as_str()?) == Some("join_relay") {
        if let Some(address) = input["tool_input"].get("desktop_address") {
            request["desktop_address"] = address.clone();
        } else if input["tool_input"]["name"]
            .as_str()
            .is_some_and(|name| !name.trim().is_empty())
        {
            let mut registration = serde_json::Map::new();
            registration.insert("name".into(), input["tool_input"]["name"].clone());
            if let Some(description) = input["tool_input"].get("description") {
                registration.insert("description".into(), description.clone());
            }
            request["registration"] = Value::Object(registration);
        }
    }
    Some(request)
}

/// Claude's PreToolUse output for a Cloud without the handoff: the call's
/// own arguments with the proof added, replacing any value already there.
/// Permission is left to the person's own settings. Auto mode refuses a call
/// changed this way, which is why the handoff replaces it.
pub fn hook_output(input: &Value, attestation: &str) -> Option<Value> {
    let mut arguments = input["tool_input"].as_object()?.clone();
    arguments.insert(FIELD.into(), Value::String(attestation.into()));
    Some(json!({
        "hookSpecificOutput": {
            "hookEventName": "PreToolUse",
            "updatedInput": arguments,
        }
    }))
}

/// The key, loaded once and kept for the life of the core. A failed load is
/// tried again on the next use.
#[derive(Default)]
pub struct KeySlot(Mutex<Option<Arc<Key>>>);

impl KeySlot {
    pub fn get(&self, app_data_dir: &Path) -> Option<Arc<Key>> {
        let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if slot.is_none() {
            match Key::load_or_create(&app_data_dir.join(KEY_FILE)) {
                Ok(key) => *slot = Some(Arc::new(key)),
                Err(message) => {
                    agent_relay_node::relay::diagnostics::write(format_args!("relay: {message}"))
                }
            }
        }
        slot.clone()
    }
}

#[cfg(test)]
mod tests;
