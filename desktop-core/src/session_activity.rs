//! What each session on this computer is doing right now, read from what its
//! harness records anyway and normalized across harnesses: thinking, running
//! a tool, waiting for the person, idle after its turn, or ended.
//!
//! Capture comes first: each reader collects every state-bearing fact its
//! harness records into `facts`, a small harness-specific bag of scalars
//! (phase, tool, model, effort, tokens, timestamps, plan mode, aborts,
//! compactions), and the normalized `state` and `lifecycle` are derived from
//! it. A client that wants more than the normalized words reads the bag.
//!
//! Nothing here is inferred from silence. A session the core lists runs, so
//! one whose harness records nothing about a turn reports `running`, never a
//! guess at what it does; a harness that cannot tell two states apart
//! reports the one its records prove (see each reader). A session with no
//! entry in the result has ended: the result is every session that has not.
//!
//! - Claude Code: the session registry's `status` and `waitingFor`
//!   (`<config>/sessions/<pid>.json`), and for a busy session the transcript's
//!   tool calls still without a result.
//! - Codex: the rollout's running turn and its calls still without an output.
//!   Codex records no approval prompt in the rollout, so a call waiting for
//!   approval reads as a running tool.
//! - Grok: the session's `events.jsonl` turn events, which name tool calls
//!   and permission prompts, with `summary.json`, `signals.json` and
//!   `plan_mode.json` beside it.
//! - OpenCode: its database's `session_v2` row: a turn runs from
//!   `session.execution.started` (`time_busy`) until it succeeds, fails or is
//!   interrupted (`time_idle`, `idle_outcome`). Its permission and question
//!   prompts are never written to the database.
//! - Cursor: the turn Agent Relay's own hooks record for a conversation, and
//!   the editor's `composerHeaders` row (`cursor`).
//! - Copilot, Pi, Omp and Muse: the end of the session's own event log
//!   (`tails`).
//! - Antigravity and Cursor conversations the core does not list as running
//!   sessions are reported by history key, `SOURCE:SESSION_ID` (`history`).
//!
//! Reading is bounded: every reading is kept until the files it came from
//! change, and one call reads at most `cache::FRESH_READS` changed sessions
//! (`cache`).
use agent_relay_node::relay::claude::{self, TerminalSession};
use agent_relay_node::relay::codex::rollout;
use agent_relay_node::relay::contract::{answer, Availability, Method, MethodSpec, NoParams};
use agent_relay_node::relay::daemon::{CallContext, Core, MethodExtension};
use agent_relay_node::relay::local::LocalConfig;
use agent_relay_node::relay::local_methods::discovered_sessions;
use agent_relay_node::relay::process::ProcessTable;
use agent_relay_node::relay::protocol::{ErrorKind, RpcError};
use agent_relay_node::relay::sessions::DiscoveredSession;
use agent_relay_node::relay::store::{SessionKind, Target};
use futures_util::future::BoxFuture;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub mod cache;
pub mod codex_turn;
pub mod coverage;
pub mod cursor;
pub mod history;
pub mod status;
pub mod tails;

pub use cache::Cache;
pub use history::SessionHistoryActivity;

/// What a session is doing, in the words every harness shares.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(extend("x-fallback" = "unknown"))]
pub enum SessionActivityState {
    /// A turn is running and the model is reasoning or writing.
    Thinking,
    /// A turn is running a tool call.
    Tool,
    /// A turn is stopped until the person answers: a permission or approval
    /// prompt, a question, a plan to approve.
    WaitingForYou,
    /// No turn is running; the session waits at its prompt.
    Idle,
    /// The session's process has ended.
    Ended,
    /// The session runs, and its harness records nothing this build can
    /// read about a turn: whether one is under way is not known.
    Running,
    /// Not read. `sessions.activity` reports it only for a session whose
    /// reading was put off to a later call (`facts.reader: "deferred"`):
    /// every session it lists runs, so one whose harness has no turn record
    /// is `running`. It is also what a client reads a state it does not
    /// know as.
    #[default]
    Unknown,
}

/// How recently a Devin Cloud session must have been active to count as
/// running. Its row is listed for as long as the org's catalog remembers
/// it, because a message is how a quiet cloud session resumes, so being
/// listed alone would call a weeks-old session running.
pub const DEVIN_CLOUD_ACTIVE_WINDOW_MS: i64 = 24 * 60 * 60 * 1000;

/// The host the core names a Devin Cloud session by.
const DEVIN_CLOUD_HOST: &str = "Devin Cloud";

/// The state of a listed session whose harness recorded none: it runs.
/// A Devin Cloud session is listed from the org's catalog and not from a
/// process, so it runs only while it was active within the window; a time
/// up to one window ahead (a local clock running slow) still counts.
fn without_a_record(session: &DiscoveredSession, now_ms: i64) -> SessionActivityState {
    let cloud = session.target.kind == SessionKind::Devin
        && session.host.as_deref() == Some(DEVIN_CLOUD_HOST);
    if !cloud {
        return SessionActivityState::Running;
    }
    let window = DEVIN_CLOUD_ACTIVE_WINDOW_MS;
    match session.updated_at_ms {
        Some(at) if (-window..=window).contains(&now_ms.wrapping_sub(at)) => {
            SessionActivityState::Running
        }
        _ => SessionActivityState::Idle,
    }
}

/// What a thread is, apart from what it is doing: a thread can be archived
/// and idle at once. Every field is absent when its harness does not record
/// it; absent never means "no".
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SessionLifecycle {
    /// The harness's own archive flag.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archived: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned: Option<bool>,
    /// The thread that spawned this one (a subagent's or attached thread's parent).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<String>,
    /// The thread this one was forked from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forked_from_id: Option<String>,
    /// Whether the harness holds a share link for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared: Option<bool>,
    /// The git branch the harness records for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// How many times its context was compacted, where the harness counts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compactions: Option<u32>,
}

impl SessionLifecycle {
    fn is_empty(&self) -> bool {
        *self == SessionLifecycle::default()
    }
}

/// One session's activity. `detail` is the tool's name, or what the session
/// waits for, in the harness's own words; `as_of_ms` is when the harness
/// last recorded it. `facts` is what was captured, keyed in the harness's
/// own terms and shaped per harness: scalars only, never message text or
/// tool input. `lifecycle` is absent when nothing about it is recorded.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SessionLiveActivity {
    pub target: Target,
    pub state: SessionActivityState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub as_of_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lifecycle: Option<SessionLifecycle>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub facts: Option<Value>,
}

/// `sessions.activity`'s result: every session discovery finds now, and
/// the sessions only their harness's own store knows, by history key.
/// Every session here has a state; `unknown` is one not read yet, for a
/// call or two after the core starts. A session in neither list has ended.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SessionActivities {
    pub sessions: Vec<SessionLiveActivity>,
    /// Sessions the core does not list as running here, which their
    /// harness's store still reports on: keyed as the Sessions list keys
    /// its rows, `SOURCE:SESSION_ID`. Only recently active ones.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub history: Vec<SessionHistoryActivity>,
}

/// What this computer's sessions are doing right now.
pub struct SessionsActivity;

impl Method for SessionsActivity {
    const NAME: &'static str = "sessions.activity";
    type Params = NoParams;
    type Result = SessionActivities;
}

/// A state with its detail and time, before it is tied to a session.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    pub state: SessionActivityState,
    pub detail: Option<String>,
    pub as_of_ms: Option<i64>,
    pub lifecycle: SessionLifecycle,
    pub facts: Map<String, Value>,
}

impl Seen {
    fn of(state: SessionActivityState, detail: Option<&str>) -> Seen {
        Seen {
            state,
            detail: detail.map(clip).filter(|detail| !detail.is_empty()),
            as_of_ms: None,
            ..Seen::default()
        }
    }

    /// The same state, without what was captured beside it.
    #[cfg(test)]
    fn bare(&self) -> Seen {
        Seen::of(self.state, self.detail.as_deref())
    }

    fn into_activity(self, target: Target) -> SessionLiveActivity {
        SessionLiveActivity {
            target,
            state: self.state,
            detail: self.detail,
            as_of_ms: self.as_of_ms,
            lifecycle: (!self.lifecycle.is_empty()).then_some(self.lifecycle),
            facts: (!self.facts.is_empty()).then(|| Value::Object(self.facts)),
        }
    }

    fn at(mut self, as_of_ms: Option<i64>) -> Seen {
        self.as_of_ms = as_of_ms;
        self
    }

    /// `unknown`, saying in `facts` why nothing was read: `none` for a
    /// harness with no reader, `deferred` for a reading put off to a later
    /// call, `missing` when the harness's record was not found.
    fn unread(reader: &str) -> Seen {
        let mut seen = Seen::default();
        seen.facts.insert("reader".into(), json!(reader));
        seen
    }

    fn fact(mut self, key: &str, value: Value) -> Seen {
        self.facts.insert(key.into(), value);
        self
    }
}

/// The longest detail.
const DETAIL_CHARACTERS: usize = 80;

/// One line of single spaces, at most `DETAIL_CHARACTERS` characters.
fn clip(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= DETAIL_CHARACTERS {
        return line;
    }
    let mut cut: String = line.chars().take(DETAIL_CHARACTERS - 1).collect();
    cut.truncate(cut.trim_end().len());
    cut.push('…');
    cut
}

/// How much of a transcript's end is read for its open tool calls.
const TAIL_BYTES: u64 = 256 * 1024;

/// The complete lines at the end of `path`, at most `TAIL_BYTES`, and when
/// the file was last written.
fn tail(path: &Path) -> Option<(Vec<u8>, Option<i64>)> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = std::fs::File::open(path).ok()?;
    let metadata = file.metadata().ok()?;
    let start = metadata.len().saturating_sub(TAIL_BYTES);
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut bytes = Vec::new();
    file.take(TAIL_BYTES).read_to_end(&mut bytes).ok()?;
    // A read from the middle starts inside a line; a line still being
    // written ends without a newline.
    let end = bytes.iter().rposition(|b| *b == b'\n').map_or(0, |at| at + 1);
    let skip = if start > 0 {
        bytes.iter().position(|b| *b == b'\n').map_or(end, |at| at + 1)
    } else {
        0
    };
    let modified = metadata
        .modified()
        .ok()
        .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
        .and_then(|since| i64::try_from(since.as_millis()).ok());
    Some((bytes[skip.min(end)..end].to_vec(), modified))
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|window| window == needle)
}

/// Copies the scalar `keys` of `from` into `facts`, under `prefix`. Text is
/// clipped; objects and arrays are never copied.
fn copy_facts(facts: &mut Map<String, Value>, prefix: &str, from: &Value, keys: &[&str]) {
    for key in keys {
        let value = match &from[*key] {
            Value::String(text) => Value::String(clip(text)),
            value @ (Value::Bool(_) | Value::Number(_)) => value.clone(),
            _ => continue,
        };
        facts.insert(format!("{prefix}{key}"), value);
    }
}

fn read_json(path: &Path) -> Option<Value> {
    if std::fs::metadata(path).ok()?.len() > 1 << 20 {
        return None;
    }
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

fn lines(tail: &[u8]) -> impl Iterator<Item = &[u8]> {
    tail.split(|b| *b == b'\n').filter(|line| !line.is_empty())
}

// MARK: Claude Code

/// What a Claude Code registry record says. `status` is `busy`, `idle`,
/// `shell` (idle with a background shell) or `waiting`; a waiting session
/// names what it waits for in `waitingFor`, in Claude Code's own words:
/// `permission prompt`, `input needed` (a question), `dialog open`,
/// `sandbox request`, `worker request` or `goal proposal`. Any other status
/// is unknown. Claude Code writes the record when either changes, and the
/// Claude desktop app's sessions are Claude Code processes that write it too
/// (`entrypoint: claude-desktop`).
pub fn claude_registry(record: &Value) -> Seen {
    let at = record["statusUpdatedAt"]
        .as_i64()
        .or_else(|| record["updatedAt"].as_i64());
    let seen = match record["status"].as_str() {
        Some("busy") => Seen::of(SessionActivityState::Thinking, None),
        Some("idle" | "shell") => Seen::of(SessionActivityState::Idle, None),
        Some("waiting") => Seen::of(
            SessionActivityState::WaitingForYou,
            record["waitingFor"].as_str(),
        ),
        _ => Seen::default(),
    };
    let mut seen = seen.at(at);
    copy_facts(
        &mut seen.facts,
        "",
        record,
        &[
            "status", "waitingFor", "statusUpdatedAt", "updatedAt", "startedAt", "kind",
            "entrypoint", "version", "state", "detail", "tempo", "agent",
        ],
    );
    seen
}

/// What the end of a Claude Code transcript records about its main thread:
/// the permission mode (`plan` is plan mode), branch, model, effort, the
/// last reply's stop reason and token usage, when the person and the model
/// last wrote, messages queued and not yet taken, and compactions.
pub fn claude_transcript_facts(tail: &[u8]) -> Map<String, Value> {
    let mut facts = Map::new();
    let (mut queued, mut compactions) = (0i64, 0i64);
    for line in lines(tail) {
        let Ok(value) = serde_json::from_slice::<Value>(line) else {
            continue;
        };
        if value["isSidechain"] == true {
            continue;
        }
        match value["type"].as_str() {
            Some("user") => {
                copy_facts(&mut facts, "", &value, &["permissionMode", "gitBranch"]);
                // A tool's result is recorded as a user line; only a prompt is the person's.
                if value["toolUseResult"].is_null() && value["sourceToolAssistantUUID"].is_null() {
                    if let Some(at) = value["timestamp"].as_str() {
                        facts.insert("lastUserAt".into(), json!(at));
                    }
                }
            }
            Some("assistant") => {
                copy_facts(&mut facts, "", &value, &["gitBranch", "effort", "requestedModel"]);
                copy_facts(&mut facts, "", &value["message"], &["model", "stop_reason"]);
                copy_facts(
                    &mut facts,
                    "usage.",
                    &value["message"]["usage"],
                    &[
                        "input_tokens", "output_tokens", "cache_read_input_tokens",
                        "cache_creation_input_tokens",
                    ],
                );
                if let Some(at) = value["timestamp"].as_str() {
                    facts.insert("lastAssistantAt".into(), json!(at));
                }
            }
            Some("permission-mode") => copy_facts(&mut facts, "", &value, &["permissionMode"]),
            Some("queue-operation") => match value["operation"].as_str() {
                Some("enqueue") => queued += 1,
                Some("dequeue" | "remove") => queued = (queued - 1).max(0),
                _ => {}
            },
            Some("system") if value["subtype"] == "compact_boundary" => compactions += 1,
            _ => {}
        }
    }
    facts.insert("queuedInTail".into(), json!(queued));
    facts.insert("compactionsInTail".into(), json!(compactions));
    facts
}

/// The tool a Claude Code transcript's end still runs: the latest
/// `tool_use` block with no `tool_result` after it. `None` when every call
/// in the tail has its result.
pub fn claude_open_tool(tail: &[u8]) -> Option<String> {
    let mut open: Vec<(String, String)> = Vec::new();
    for line in lines(tail) {
        if !contains(line, b"\"tool_use\"") && !contains(line, b"\"tool_result\"") {
            continue;
        }
        if !claude_message_line(line) {
            continue;
        }
        let Ok(value) = serde_json::from_slice::<Value>(line) else {
            continue;
        };
        // A subagent's calls are its own; the session's state is its main thread's.
        if value["isSidechain"] == true || !matches!(value["type"].as_str(), Some("assistant" | "user")) {
            continue;
        }
        for block in value["message"]["content"].as_array().into_iter().flatten() {
            match block["type"].as_str() {
                Some("tool_use") => {
                    if let (Some(id), Some(name)) = (block["id"].as_str(), block["name"].as_str()) {
                        if !open.iter().any(|(known, _)| known == id) {
                            open.push((id.to_string(), name.to_string()));
                        }
                    }
                }
                Some("tool_result") => {
                    if let Some(id) = block["tool_use_id"].as_str() {
                        open.retain(|(known, _)| known != id);
                    }
                }
                _ => {}
            }
        }
    }
    open.pop().map(|(_, name)| name)
}

/// Whether a transcript line may record a call or its result. The Claude
/// app's sessions also log every request body (`api-request-blob` lines,
/// which start with their `type`); those repeat earlier calls and are large.
fn claude_message_line(line: &[u8]) -> bool {
    !line.starts_with(b"{\"type\":\"api-request")
}

/// The first JSON value in a registry file; Claude Code can leave bytes
/// after it.
fn first_value(bytes: &[u8]) -> Option<Value> {
    serde_json::Deserializer::from_slice(bytes)
        .into_iter::<Value>()
        .next()?
        .ok()
}

fn claude(
    config: &LocalConfig,
    table: &dyn ProcessTable,
    cache: &Cache,
    live: &HashMap<String, TerminalSession>,
    session_id: &str,
) -> Seen {
    let Some(session) = live.get(session_id) else {
        return Seen::unread("missing");
    };
    let registry = session
        .registry
        .clone()
        .unwrap_or_else(|| config.claude.registry());
    let record = registry.join(format!("{}.json", session.pid));
    let transcript = cache.path(&format!("claude-transcript:{session_id}"), || {
        claude::transcript::path(&config.claude, table, session_id).map(|(path, _)| path)
    });
    let mut files = vec![record.as_path()];
    files.extend(transcript.as_deref());
    cache.seen(&format!("claude:{session_id}"), &files, || {
        claude_read(&record, transcript.as_deref(), session_id)
    })
}

fn claude_read(record: &Path, transcript: Option<&Path>, session_id: &str) -> Seen {
    let Some(record) = std::fs::read(record)
        .ok()
        .and_then(|bytes| first_value(&bytes))
        .filter(|record| record["sessionId"] == session_id)
    else {
        return Seen::unread("missing");
    };
    let mut seen = claude_registry(&record);
    let transcript = transcript.and_then(tail);
    if let Some((bytes, _)) = transcript {
        let tool = claude_open_tool(&bytes);
        seen.facts.extend(claude_transcript_facts(&bytes));
        if let Some(tool) = &tool {
            seen.facts.insert("openTool".into(), json!(clip(tool)));
        }
        seen.lifecycle.branch = seen.facts["gitBranch"].as_str().map(str::to_string);
        if let (SessionActivityState::Thinking, Some(tool)) = (seen.state, tool) {
            seen.state = SessionActivityState::Tool;
            seen.detail = Some(clip(&tool)).filter(|tool| !tool.is_empty());
        }
    }
    seen
}

// MARK: Codex

/// The call a Codex rollout's end still runs: the latest `function_call` or
/// `custom_tool_call` with no output after it.
pub fn codex_open_call(tail: &[u8]) -> Option<String> {
    let mut open: Vec<(String, String)> = Vec::new();
    for line in lines(tail) {
        if !contains(line, b"_call") {
            continue;
        }
        let Ok(value) = serde_json::from_slice::<Value>(line) else {
            continue;
        };
        let payload = &value["payload"];
        let Some(call) = payload["call_id"].as_str() else {
            continue;
        };
        match payload["type"].as_str() {
            Some("function_call" | "custom_tool_call") => {
                let name = payload["name"].as_str().unwrap_or_default();
                if !open.iter().any(|(known, _)| known == call) {
                    open.push((call.to_string(), name.to_string()));
                }
            }
            Some("function_call_output" | "custom_tool_call_output") => {
                open.retain(|(known, _)| known != call);
            }
            _ => {}
        }
    }
    open.pop().map(|(_, name)| name)
}

/// A Codex thread from whether its rollout has a turn running and the
/// rollout's end.
pub fn codex_state(turn_running: bool, tail: &[u8]) -> Seen {
    if !turn_running {
        return Seen::of(SessionActivityState::Idle, None);
    }
    match codex_open_call(tail) {
        Some(name) => Seen::of(SessionActivityState::Tool, Some(&name)),
        None => Seen::of(SessionActivityState::Thinking, None),
    }
}

/// What the end of a Codex rollout records: the turn's model, effort,
/// approval policy and collaboration mode (`turn_context`), token use and
/// the context window (`token_count`), why the last aborted turn stopped,
/// how the last turn ended, compactions, and when the last line was written.
pub fn codex_rollout_facts(tail: &[u8]) -> Map<String, Value> {
    let mut facts = Map::new();
    let mut compactions = 0i64;
    for line in lines(tail) {
        let relevant = [
            &b"\"turn_context\""[..], b"\"token_count\"", b"\"turn_aborted\"",
            b"\"task_started\"", b"\"task_complete\"", b"\"compacted\"",
        ];
        if !relevant.iter().any(|marker| contains(line, marker)) {
            continue;
        }
        let Ok(value) = serde_json::from_slice::<Value>(line) else {
            continue;
        };
        let payload = &value["payload"];
        let at = value["timestamp"].as_str();
        match (value["type"].as_str(), payload["type"].as_str()) {
            (Some("turn_context"), _) => {
                copy_facts(&mut facts, "", payload, &["model", "effort", "approval_policy"]);
                copy_facts(&mut facts, "collaboration_", &payload["collaboration_mode"], &["mode"]);
            }
            (Some("compacted"), _) => compactions += 1,
            (Some("event_msg"), Some("token_count")) => {
                copy_facts(&mut facts, "", &payload["info"], &["model_context_window"]);
                copy_facts(&mut facts, "total_", &payload["info"]["total_token_usage"], &["total_tokens"]);
                copy_facts(&mut facts, "last_", &payload["info"]["last_token_usage"], &["total_tokens"]);
            }
            (Some("event_msg"), Some(kind @ ("task_started" | "task_complete" | "turn_aborted"))) => {
                facts.insert("lastTurnEvent".into(), json!(kind));
                if let Some(at) = at {
                    facts.insert("lastTurnEventAt".into(), json!(at));
                }
                if kind == "turn_aborted" {
                    copy_facts(&mut facts, "abort_", payload, &["reason"]);
                }
            }
            _ => {}
        }
    }
    facts.insert("compactionsInTail".into(), json!(compactions));
    facts
}

/// What Codex's own thread table says about a thread: whether it is
/// archived or pinned, the thread it is attached to, its branch, and the
/// model, effort, approval mode and token count Codex keeps there. A
/// column this Codex does not have is left out.
pub fn codex_thread_row(database: &Path, thread: &str) -> Option<(SessionLifecycle, Map<String, Value>)> {
    let row = sqlite_row(database, "SELECT * FROM threads WHERE id = ?1", thread)?;
    Some(codex_thread_facts(row))
}

/// The same, from a row already read.
fn codex_thread_facts(row: Map<String, Value>) -> (SessionLifecycle, Map<String, Value>) {
    let flag = |key: &str| row.get(key).and_then(Value::as_i64).map(|value| value != 0);
    let text = |key: &str| {
        row.get(key)
            .and_then(Value::as_str)
            .filter(|text| !text.is_empty())
            .map(str::to_string)
    };
    // A subagent's `source` is JSON naming the thread that spawned it; any
    // other thread's is a plain word such as `vscode` or `cli`.
    let source = text("source");
    let spawned: Option<Value> = source.as_deref().and_then(|s| serde_json::from_str(s).ok());
    let spawner = spawned
        .as_ref()
        .and_then(|s| s["subagent"]["thread_spawn"]["parent_thread_id"].as_str())
        .map(str::to_string);
    let lifecycle = SessionLifecycle {
        archived: flag("archived"),
        pinned: flag("is_pinned"),
        parent_id: text("attached_thread_parent_id").or(spawner),
        branch: text("git_branch"),
        ..SessionLifecycle::default()
    };
    let mut facts = Map::new();
    copy_facts(
        &mut facts,
        "thread.",
        &Value::Object(row),
        &[
            "archived", "archived_at", "is_pinned", "model", "reasoning_effort", "approval_mode",
            "tokens_used", "history_mode", "updated_at_ms", "cli_version",
        ],
    );
    let kind = match &spawned {
        Some(spawned) if spawned["subagent"].is_object() || spawned["subagent"].is_string() => Some("subagent".to_string()),
        Some(_) => None,
        None => source,
    };
    if let Some(kind) = kind {
        facts.insert("thread.source".into(), json!(clip(&kind)));
    }
    (lifecycle, facts)
}

/// The most threads read from Codex's table.
const CODEX_THREADS: usize = 5000;

/// Where a thread's row says its rollout is. Kept beside the row's facts
/// until the rollout is found, and never sent: it is a path.
const ROLLOUT_PATH: &str = "rollout_path";

/// Every thread's row, by thread: one query, kept until Codex's database
/// changes. Codex writes that database for every thread it runs, so a
/// reading of one thread that waited on it would be read again whenever any
/// other thread moved.
fn codex_threads(config: &LocalConfig, cache: &Cache) -> Arc<HashMap<String, Seen>> {
    let database = config.codex.sqlite_home.join("state_5.sqlite");
    let files = sqlite_files(&database);
    let files: Vec<&Path> = files.iter().map(PathBuf::as_path).collect();
    cache.map("codex-threads", &files, || {
            sqlite_rows(&database, "SELECT * FROM threads", &[], CODEX_THREADS)
                .unwrap_or_default()
                .into_iter()
                .filter_map(|row| {
                    let id = row.get("id")?.as_str()?.to_string();
                    let rollout = row.get(ROLLOUT_PATH).cloned();
                    let (lifecycle, mut facts) = codex_thread_facts(row);
                    facts.extend(rollout.map(|path| (ROLLOUT_PATH.to_string(), path)));
                    let seen = Seen {
                        lifecycle,
                        facts,
                        ..Seen::default()
                    };
                    Some((id, seen))
                })
                .collect()
    })
}

/// One row of a harness's SQLite database, opened read-only, as its scalar
/// columns by name. `None` when the database, table or row is not there.
fn sqlite_row(database: &Path, query: &str, id: &str) -> Option<Map<String, Value>> {
    sqlite_rows(database, query, &[&id], 1)?.into_iter().next()
}

/// A harness's database, opened read-only. Another program's database is
/// never written, locked for writing or checkpointed from here. A database
/// in WAL mode whose writer has gone leaves no `-shm` file, and a read-only
/// connection cannot make one; such a database has no `-wal` either, so it
/// is opened as the unchanging file it is.
fn sqlite_open(database: &Path) -> Option<rusqlite::Connection> {
    use rusqlite::OpenFlags;
    if !database.is_file() {
        return None;
    }
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let usable = |connection: rusqlite::Connection| {
        connection
            .busy_timeout(std::time::Duration::from_millis(100))
            .ok()?;
        connection
            .query_row("SELECT count(*) FROM sqlite_master", [], |row| row.get::<_, i64>(0))
            .ok()?;
        Some(connection)
    };
    if let Some(connection) = rusqlite::Connection::open_with_flags(database, flags)
        .ok()
        .and_then(usable)
    {
        return Some(connection);
    }
    let mut wal = database.as_os_str().to_owned();
    wal.push("-wal");
    if Path::new(&wal).exists() {
        return None;
    }
    rusqlite::Connection::open_with_flags(
        sqlite_immutable_uri(database)?,
        flags | OpenFlags::SQLITE_OPEN_URI,
    )
    .ok()
    .and_then(usable)
}

/// `database` as a `file:` URI SQLite reads without locks or a WAL index.
fn sqlite_immutable_uri(database: &Path) -> Option<String> {
    let path = database.to_str()?.replace('\\', "/");
    let mut uri = String::from("file:");
    // A Windows drive path is `/C:/…` in a URI.
    if !path.starts_with('/') {
        uri.push('/');
    }
    for character in path.chars() {
        match character {
            '%' => uri.push_str("%25"),
            '?' => uri.push_str("%3f"),
            '#' => uri.push_str("%23"),
            other => uri.push(other),
        }
    }
    uri.push_str("?mode=ro&immutable=1");
    Some(uri)
}

/// At most `limit` rows of `query`, each as its scalar columns by name.
/// Blobs are left out.
fn sqlite_rows(
    database: &Path,
    query: &str,
    params: &[&dyn rusqlite::ToSql],
    limit: usize,
) -> Option<Vec<Map<String, Value>>> {
    sqlite_query(&sqlite_open(database)?, query, params, limit)
}

fn sqlite_query(
    connection: &rusqlite::Connection,
    query: &str,
    params: &[&dyn rusqlite::ToSql],
    limit: usize,
) -> Option<Vec<Map<String, Value>>> {
    use rusqlite::types::ValueRef;
    let mut statement = connection.prepare(query).ok()?;
    let names: Vec<String> = statement.column_names().iter().map(|n| n.to_string()).collect();
    let mut rows = statement.query(params).ok()?;
    let mut found = Vec::new();
    while found.len() < limit {
        let Some(row) = rows.next().ok()? else {
            break;
        };
        let mut columns = Map::new();
        for (index, name) in names.iter().enumerate() {
            let value = match row.get_ref(index).ok()? {
                ValueRef::Integer(number) => json!(number),
                ValueRef::Real(number) => json!(number),
                ValueRef::Text(text) => json!(String::from_utf8_lossy(text)),
                ValueRef::Null | ValueRef::Blob(_) => continue,
            };
            columns.insert(name.clone(), value);
        }
        found.push(columns);
    }
    Some(found)
}

/// A database's file and its write-ahead log: what changes when it does.
fn sqlite_files(database: &Path) -> [PathBuf; 2] {
    let mut wal = database.as_os_str().to_owned();
    wal.push("-wal");
    [database.to_path_buf(), PathBuf::from(wal)]
}

fn codex(
    config: &LocalConfig,
    cache: &Cache,
    threads: &HashMap<String, Seen>,
    thread: &str,
) -> Seen {
    let row = threads.get(thread);
    let rollout = cache.path(&format!("codex-rollout:{thread}"), || {
        match row.and_then(|row| row.facts.get(ROLLOUT_PATH)).and_then(Value::as_str) {
            // The row names it: it is there or it is not, and the sessions
            // folder is not walked for it.
            Some(path) if !path.is_empty() => Some(PathBuf::from(path)).filter(|path| path.is_file()),
            _ => rollout::rollout_path(&config.codex, thread),
        }
    });
    // The rollout alone: what Codex's database says is `threads`.
    let mut seen = match rollout.as_deref() {
        Some(path) => cache.seen(&format!("codex:{thread}"), &[path], || codex_read(path)),
        None => codex_compressed(row).unwrap_or_else(|| Seen::unread("missing")),
    };
    if let Some(row) = row {
        seen.lifecycle = row.lifecycle.clone();
        seen.facts.extend(
            row.facts
                .iter()
                .filter(|(key, _)| key.as_str() != ROLLOUT_PATH)
                .map(|(key, value)| (key.clone(), value.clone())),
        );
    }
    seen
}

/// A thread whose rollout Codex has compressed (`<rollout>.zst` where the
/// row says the rollout is): Codex compresses a rollout it has stopped
/// appending to, so no turn runs in it. What the turn's end recorded is
/// inside the compressed file and is not read.
fn codex_compressed(row: Option<&Seen>) -> Option<Seen> {
    let path = row?.facts.get(ROLLOUT_PATH)?.as_str()?;
    let compressed = PathBuf::from(format!("{path}.zst"));
    let modified = cache::modified_ms(&compressed)?;
    Some(
        Seen::of(SessionActivityState::Idle, None)
            .at(Some(modified))
            .fact("rollout", json!("compressed")),
    )
}

/// What a rollout says: whether a turn runs (`codex_turn`), and from its
/// end the open call and the turn's facts.
fn codex_read(rollout: &Path) -> Seen {
    (|| {
        let running = codex_turn::running(rollout)?;
        let (bytes, modified) = tail(rollout)?;
        let mut seen = codex_state(running, &bytes).at(modified);
        seen.facts = codex_rollout_facts(&bytes);
        seen.facts.insert("turnRunning".into(), json!(running));
        if let Some(call) = codex_open_call(&bytes) {
            seen.facts.insert("openCall".into(), json!(clip(&call)));
        }
        Some(seen)
    })()
    .unwrap_or_else(|| Seen::unread("missing"))
}

// MARK: Grok

/// What the end of a Grok session's `events.jsonl` says: the last turn
/// event decides, as in the core's own reading of it for the agents it
/// spawns. An auto-allowed permission is requested and resolved in one
/// write, so a permission still unresolved at the end is one a person must
/// answer. Session events between turns (MCP servers starting) say nothing.
pub fn grok_state(tail: &[u8]) -> Seen {
    use SessionActivityState::*;
    let mut seen = Seen::default();
    let mut facts = Map::new();
    let mut tool: Option<String> = None;
    for line in lines(tail) {
        let Ok(event) = serde_json::from_slice::<Value>(line) else {
            continue;
        };
        let name = event["tool_name"].as_str();
        match event["type"].as_str() {
            Some("turn_started") => {
                copy_facts(&mut facts, "", &event, &["turn_number", "model_id", "yolo_mode", "session_relationship"]);
                copy_facts(&mut facts, "turn_started_", &event, &["ts"]);
            }
            Some("phase_changed") => copy_facts(&mut facts, "", &event, &["phase"]),
            Some("turn_ended") => {
                copy_facts(&mut facts, "turn_", &event, &["outcome"]);
                copy_facts(&mut facts, "turn_ended_", &event, &["ts"]);
            }
            Some("permission_resolved") => copy_facts(&mut facts, "permission_", &event, &["decision", "wait_ms", "tool_name"]),
            Some("tool_completed") => copy_facts(&mut facts, "tool_", &event, &["outcome", "tool_name", "duration_ms"]),
            Some("yolo_toggled") => {
                facts.insert("yolo_mode".into(), event["enabled"].clone());
            }
            _ => {}
        }
        let state = match event["type"].as_str() {
            Some("turn_ended") => {
                tool = None;
                Idle
            }
            Some("permission_requested") => {
                tool = name.map(str::to_string).or(tool);
                WaitingForYou
            }
            Some("phase_changed") => match event["phase"].as_str() {
                Some("permission_prompt") => WaitingForYou,
                Some("tool_execution") => Tool,
                _ => {
                    tool = None;
                    Thinking
                }
            },
            Some("tool_started" | "mcp_tool_call_started" | "tool_call_started") => {
                tool = name.map(str::to_string).or(tool);
                Tool
            }
            Some("permission_resolved") => Tool,
            Some(
                "tool_completed" | "mcp_tool_call_completed" | "tool_call_completed"
                | "turn_started" | "loop_started" | "first_token",
            ) => {
                tool = None;
                Thinking
            }
            _ => continue,
        };
        seen = Seen::of(state, None);
        copy_facts(&mut facts, "last_event_", &event, &["type", "ts"]);
    }
    if matches!(seen.state, Tool | WaitingForYou) {
        seen.detail = tool.as_deref().map(clip).filter(|tool| !tool.is_empty());
    }
    seen.facts = facts;
    seen
}

/// Adds what the files beside a Grok session's events say: the model,
/// effort and branch (`summary.json`), compactions, errors, cancellations
/// and context use (`signals.json`), and plan mode (`plan_mode.json`). A
/// plan awaiting approval is the person's to answer whatever the events
/// last said, unless a turn is running.
pub fn grok_files(mut seen: Seen, summary: Option<&Value>, signals: Option<&Value>, plan: Option<&Value>) -> Seen {
    if let Some(summary) = summary {
        copy_facts(&mut seen.facts, "summary.", summary, &["current_model_id", "reasoning_effort", "head_branch", "last_active_at", "num_messages", "agent_name"]);
        seen.lifecycle.branch = summary["head_branch"].as_str().filter(|b| !b.is_empty()).map(str::to_string);
    }
    if let Some(signals) = signals {
        copy_facts(&mut seen.facts, "signals.", signals, &["turnCount", "compactionCount", "errorCount", "toolFailureCount", "cancellationCount", "contextTokensUsed", "contextWindowTokens", "contextWindowUsage", "hasReverted"]);
        seen.lifecycle.compactions = signals["compactionCount"].as_u64().and_then(|count| u32::try_from(count).ok());
    }
    if let Some(plan) = plan {
        copy_facts(&mut seen.facts, "plan_mode.", plan, &["state", "awaiting_plan_approval"]);
        if plan["awaiting_plan_approval"] == true
            && matches!(seen.state, SessionActivityState::Idle | SessionActivityState::Unknown)
        {
            seen.state = SessionActivityState::WaitingForYou;
            seen.detail = Some("plan approval".into());
        }
    }
    seen
}

/// A Grok session's event log: under its working directory's folder when
/// that is known, else whichever folder holds the session.
fn grok_events(config: &LocalConfig, session: &DiscoveredSession) -> Option<PathBuf> {
    let id = &session.target.id;
    // The id names a folder; only a plain one may.
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
        return None;
    }
    let direct = session
        .directory
        .as_deref()
        .filter(|directory| !directory.is_empty())
        .map(|directory| config.grok.session_dir(directory, id).join("events.jsonl"))
        .filter(|path| path.is_file());
    direct.or_else(|| {
        std::fs::read_dir(config.grok.home.join("sessions"))
            .ok()?
            .flatten()
            .take(2000)
            .map(|folder| folder.path().join(id).join("events.jsonl"))
            .find(|path| path.is_file())
    })
}

fn grok(config: &LocalConfig, cache: &Cache, session: &DiscoveredSession) -> Seen {
    let Some(events) = cache.path(&format!("grok-events:{}", session.target.id), || {
        grok_events(config, session)
    }) else {
        return Seen::unread("missing");
    };
    let beside = |name: &str| events.with_file_name(name);
    let files = [
        events.clone(),
        beside("summary.json"),
        beside("signals.json"),
        beside("plan_mode.json"),
    ];
    let files: Vec<&Path> = files.iter().map(PathBuf::as_path).collect();
    cache.seen(&format!("grok:{}", session.target.id), &files, || grok_read(&events))
}

fn grok_read(events: &Path) -> Seen {
    let Some((bytes, modified)) = tail(events) else {
        return Seen::unread("missing");
    };
    let seen = grok_state(&bytes);
    let at = (seen.state != SessionActivityState::Unknown)
        .then_some(modified)
        .flatten();
    let beside = |name: &str| events.parent().and_then(|folder| read_json(&folder.join(name)));
    grok_files(
        seen.at(at),
        beside("summary.json").as_ref(),
        beside("signals.json").as_ref(),
        beside("plan_mode.json").as_ref(),
    )
}

// MARK: OpenCode

/// What OpenCode's `session_v2` row says. OpenCode stamps `time_busy` when
/// a turn starts (`session.execution.started`) and `time_idle`, never
/// earlier than that, with `idle_outcome` when it succeeds, fails or is
/// interrupted: so a row busy later than idle, or never idle, has a turn
/// running, and one idle no earlier than busy with an outcome is idle. A
/// turn cut off by OpenCode shutting down records no end; this reads only
/// sessions whose OpenCode still runs. Which tool a turn runs, and a
/// permission or question prompt, are not in the row. Archive, parent, fork
/// and share state are the row's own columns.
pub fn opencode_row(row: &Map<String, Value>) -> Seen {
    let number = |key: &str| row.get(key).and_then(Value::as_i64);
    let text = |key: &str| {
        row.get(key)
            .and_then(Value::as_str)
            .filter(|text| !text.is_empty())
            .map(str::to_string)
    };
    let mut seen = match (number("time_busy"), number("time_idle")) {
        (Some(busy), Some(idle)) if idle >= busy && text("idle_outcome").is_some() => {
            Seen::of(SessionActivityState::Idle, None).at(Some(idle))
        }
        (Some(busy), idle) if idle.is_none_or(|idle| busy > idle) => {
            Seen::of(SessionActivityState::Thinking, None).at(Some(busy))
        }
        _ => Seen::default(),
    };
    seen.lifecycle = SessionLifecycle {
        archived: Some(number("time_archived").is_some()),
        parent_id: text("parent_id"),
        forked_from_id: text("fork_session_id"),
        shared: Some(text("share_url").is_some()),
        ..SessionLifecycle::default()
    };
    copy_facts(
        &mut seen.facts,
        "",
        &Value::Object(row.clone()),
        &[
            "time_busy", "time_idle", "idle_outcome", "time_compacting", "time_suspended",
            "time_archived", "time_updated", "resume_attempts", "agent", "version", "cost",
            "tokens_input", "tokens_output", "tokens_reasoning", "tokens_cache_read",
            "tokens_cache_write",
        ],
    );
    if let Some(model) = text("model").and_then(|model| serde_json::from_str::<Value>(&model).ok()) {
        copy_facts(&mut seen.facts, "model.", &model, &["id", "providerID", "variant"]);
    }
    seen
}

fn opencode(config: &LocalConfig, cache: &Cache, session_id: &str) -> Seen {
    let database = config.opencode.data_dir.join("opencode.db");
    let files = sqlite_files(&database);
    let files: Vec<&Path> = files.iter().map(PathBuf::as_path).collect();
    cache.seen(&format!("opencode:{session_id}"), &files, || {
        sqlite_row(&database, "SELECT * FROM session_v2 WHERE id = ?1", session_id)
            .map(|row| opencode_row(&row))
            .unwrap_or_else(|| Seen::unread("missing"))
    })
}

// MARK: Every session

/// What each of `sessions` is doing, and what the stores of harnesses the
/// core does not discover say, all read now. Reads files; call it off the
/// runtime.
pub fn read(
    config: &LocalConfig,
    table: &dyn ProcessTable,
    sessions: &[DiscoveredSession],
) -> SessionActivities {
    read_with(config, table, sessions, &Cache::unbounded(), cache::now_ms())
}

/// `read`, keeping every reading in `cache` until its files change.
pub fn read_with(
    config: &LocalConfig,
    table: &dyn ProcessTable,
    sessions: &[DiscoveredSession],
    cache: &Cache,
    now_ms: i64,
) -> SessionActivities {
    cache.begin();
    let claude_live: HashMap<String, TerminalSession> = if sessions
        .iter()
        .any(|session| session.target.kind == SessionKind::ClaudeTerminal)
    {
        claude::terminal_sessions(&config.claude, table)
            .into_iter()
            .map(|session| (session.session_id.clone(), session))
            .collect()
    } else {
        HashMap::new()
    };
    let cursor_rows = cursor::rows(&config.cursor.home, cache);
    let codex_threads = if sessions.iter().any(|session| session.target.kind == SessionKind::Codex) {
        codex_threads(config, cache)
    } else {
        Arc::default()
    };
    let sessions = sessions
        .iter()
        .map(|session| {
            let id = &session.target.id;
            let seen = match session.target.kind {
                SessionKind::ClaudeTerminal => claude(config, table, cache, &claude_live, id),
                SessionKind::Codex => codex(config, cache, &codex_threads, id),
                SessionKind::Grok | SessionKind::GrokOpen => grok(config, cache, session),
                SessionKind::OpenCode | SessionKind::OpenCodeOpen => opencode(config, cache, id),
                SessionKind::CursorCli => cursor::session(&config.cursor, cache, &cursor_rows, id, now_ms),
                SessionKind::Copilot => tails::copilot(&config.copilot, cache, id),
                SessionKind::Pi => tails::pi(&config.pi, cache, id),
                SessionKind::Omp => tails::pi(&config.omp, cache, id),
                SessionKind::MuseOpen => tails::muse(&config.muse, cache, id),
                // Claude on the web, Devin, OpenClaw and Hermes keep no
                // local record of a turn this build can read (`coverage`).
                _ => Seen::unread("none"),
            };
            settled(seen, session, now_ms).into_activity(session.target.clone())
        })
        .collect();
    let mut history = history::antigravity(&config.cursor.home, table, cache, now_ms);
    history.extend(cursor::history(&cursor_rows, now_ms));
    for reading in &mut history {
        settle_history(reading);
    }
    cache.end();
    SessionActivities { sessions, history }
}

/// `seen` with a state: a listed session whose harness recorded none runs,
/// and `facts.state_from` says the state is the core's own observation.
///
/// A reading put off to a later call (`reader: "deferred"`) stays
/// `unknown`: its harness may well record a turn, and it has not been read.
fn settled(mut seen: Seen, session: &DiscoveredSession, now_ms: i64) -> Seen {
    let deferred = seen.facts.get("reader") == Some(&json!("deferred"));
    if seen.state == SessionActivityState::Unknown && !deferred {
        seen.state = without_a_record(session, now_ms);
        seen.facts.insert("state_from".into(), json!("listing"));
    }
    seen
}

/// A history reading with a state. The core lists no running session for
/// it, so one whose store records no state has ended, unless the app that
/// serves it is alive (`facts.serving`): then it runs.
fn settle_history(reading: &mut SessionHistoryActivity) {
    if reading.state != SessionActivityState::Unknown {
        return;
    }
    let serving = reading.facts.as_ref().and_then(|facts| facts.get("serving")) == Some(&json!(true));
    reading.state = if serving {
        SessionActivityState::Running
    } else {
        SessionActivityState::Ended
    };
    let facts = reading.facts.get_or_insert_with(|| json!({}));
    if let Some(facts) = facts.as_object_mut() {
        facts.insert("state_from".into(), json!("listing"));
    }
}

/// `sessions.activity` on the core's bridge. Without the agents'
/// configuration no harness is read, and every session is `running`.
pub struct SessionActivityMethods {
    config: Option<Arc<LocalConfig>>,
    cache: Arc<Cache>,
}

impl SessionActivityMethods {
    pub fn new(config: Option<LocalConfig>) -> SessionActivityMethods {
        SessionActivityMethods {
            config: config.map(Arc::new),
            cache: Arc::new(Cache::default()),
        }
    }

    async fn activity(&self, core: &Core) -> Result<SessionActivities, RpcError> {
        let sessions = discovered_sessions(core);
        let Some(config) = self.config.clone() else {
            return Ok(SessionActivities {
                sessions: sessions
                    .into_iter()
                    .map(|session| {
                        settled(Seen::unread("none"), &session, cache::now_ms())
                            .into_activity(session.target)
                    })
                    .collect(),
                history: Vec::new(),
            });
        };
        let table = core.plugins.processes.clone();
        let cache = self.cache.clone();
        tokio::task::spawn_blocking(move || {
            read_with(&config, &*table, &sessions, &cache, cache::now_ms())
        })
            .await
            .map_err(|_| RpcError::new(ErrorKind::Internal, "Could not read session activity."))
    }
}

impl MethodExtension for SessionActivityMethods {
    fn specs(&self) -> Vec<MethodSpec> {
        vec![
            MethodSpec::of::<SessionsActivity>(Availability::Always),
            MethodSpec::of::<coverage::SessionsActivityCoverage>(Availability::Always),
        ]
    }

    fn call<'a>(
        &'a self,
        core: &'a Arc<Core>,
        _context: &'a CallContext,
        method: &'a str,
        raw: Value,
    ) -> BoxFuture<'a, Option<Result<Value, RpcError>>> {
        Box::pin(async move {
            match method {
                SessionsActivity::NAME => Some(
                    answer::<SessionsActivity, _>(raw, |_: NoParams| self.activity(core)).await,
                ),
                coverage::SessionsActivityCoverage::NAME => Some(
                    answer::<coverage::SessionsActivityCoverage, _>(raw, |_: NoParams| async {
                        Ok(coverage::all())
                    })
                    .await,
                ),
                _ => None,
            }
        })
    }
}

#[cfg(test)]
mod more_tests;
#[cfg(test)]
mod tests;
