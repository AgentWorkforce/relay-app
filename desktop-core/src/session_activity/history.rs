//! Sessions the core does not list as running here, which their harness's
//! own store still reports on. They are keyed as session history keys them
//! and as the Sessions list keys its rows: `SOURCE:SESSION_ID`.
//!
//! Antigravity keeps, under each of its state folders
//! (`~/.gemini/antigravity`, `antigravity-cli`, `antigravity-ide`):
//!
//! - `conversation_summaries.db`, one row per conversation with its run
//!   status (`CASCADE_RUN_STATUS_IDLE`, `_RUNNING`, `_CANCELING`, `_BUSY`).
//!   The row trails the conversation by up to about a minute.
//! - `conversations/<id>.db`, whose `steps` table is written as each step
//!   runs: `status` is Antigravity's `CortexStepStatus` (2 running, 8
//!   generating, 9 waiting for the person, 3 done) and `step_type` its
//!   `CortexStepType` (15 the model's reply, 138 a question; a tool call is
//!   any other). A tool step's `metadata` names its tool.
//! - `daemon/hub_<port>.json`, naming the language server's pid. A status
//!   left by a server that is gone says nothing about now, so a
//!   conversation is only running while one lives.

use super::{cache, clip, copy_facts, sqlite_files, sqlite_open, sqlite_rows};
use super::{Cache, Seen, SessionActivityState, SessionLifecycle};
use agent_relay_node::relay::process::ProcessTable;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// One session's activity, by its history key. The fields are
/// `SessionLiveActivity`'s.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SessionHistoryActivity {
    /// The history source, such as `antigravity` or `cursor`.
    pub source: String,
    /// The session's id as session history records it.
    pub session_id: String,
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

impl Seen {
    pub(super) fn into_history(self, source: &str, session_id: String) -> SessionHistoryActivity {
        SessionHistoryActivity {
            source: source.to_string(),
            session_id,
            state: self.state,
            detail: self.detail,
            as_of_ms: self.as_of_ms,
            lifecycle: (!self.lifecycle.is_empty()).then_some(self.lifecycle),
            facts: (!self.facts.is_empty()).then(|| Value::Object(self.facts)),
        }
    }
}

/// How far back a history-keyed session is still reported: one idle longer
/// than this says nothing a list needs every two seconds.
pub const WINDOW_MS: i64 = 7 * 24 * 60 * 60 * 1000;

/// The most history-keyed sessions one store reports.
pub const STORE_ROWS: usize = 200;

/// The most conversations whose own database one call opens.
const OPEN_CONVERSATIONS: usize = 12;

/// How long after its last write a conversation's own database is still
/// read although its summary says idle: the summary trails a turn that
/// just started.
const SUMMARY_LAG_MS: i64 = 120_000;

/// Antigravity's state folders under the home folder, as relayhistory
/// resolves them (`ai_hist::providers::antigravity::roots`): the same on
/// macOS, Linux and Windows.
pub const ANTIGRAVITY_ROOTS: [&str; 3] = [
    ".gemini/antigravity",
    ".gemini/antigravity-cli",
    ".gemini/antigravity-ide",
];

/// The id session history gives a conversation: its state folder's `brain`
/// path under the home folder, hashed, then the conversation's own id.
pub fn antigravity_session_id(root: &str, conversation: &str) -> String {
    let digest = Sha256::digest(format!("{root}/brain").as_bytes());
    let hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("root:{hex}:{conversation}")
}

/// Whether `text` can be a conversation's id, and so a file's name.
fn plain_id(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 128
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Antigravity's `last_modified_time`, such as
/// `2026-11-28 17:02:39.979319+00:00`, in milliseconds.
fn antigravity_time(text: &str) -> Option<i64> {
    chrono::DateTime::parse_from_str(text, "%Y-%m-%d %H:%M:%S%.f%:z")
        .or_else(|_| chrono::DateTime::parse_from_rfc3339(text))
        .ok()
        .map(|at| at.timestamp_millis())
        .filter(|at| *at > 0)
}

/// What a conversation's summary row says. `RUNNING` and `CANCELING` are a
/// turn under way; what `BUSY` is, this build has not established.
pub fn antigravity_summary(row: &Map<String, Value>) -> Seen {
    use SessionActivityState::*;
    let state = match row.get("status").and_then(Value::as_str) {
        Some("CASCADE_RUN_STATUS_IDLE") => Idle,
        Some("CASCADE_RUN_STATUS_RUNNING" | "CASCADE_RUN_STATUS_CANCELING") => Thinking,
        _ => Unknown,
    };
    let at = row
        .get("last_modified_time")
        .and_then(Value::as_str)
        .and_then(antigravity_time);
    let mut seen = Seen::of(state, None).at(at);
    copy_facts(
        &mut seen.facts,
        "",
        &Value::Object(row.clone()),
        &[
            "status", "not_fully_idle", "killed", "step_count", "nesting_depth",
            "last_modified_time", "last_user_input_time",
        ],
    );
    let parent = row
        .get("parent_conversation_id")
        .and_then(Value::as_str)
        .is_some_and(|parent| !parent.is_empty());
    seen.fact("has_parent", json!(parent))
}

/// One row of a conversation's `steps`, newest first in a slice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AntigravityStep {
    pub index: i64,
    pub kind: i64,
    pub status: i64,
    pub tool: Option<String>,
}

const STEP_PENDING: i64 = 1;
const STEP_RUNNING: i64 = 2;
const STEP_GENERATING: i64 = 8;
const STEP_WAITING: i64 = 9;
const STEP_QUEUED: i64 = 11;
const STEP_PLANNER_RESPONSE: i64 = 15;
const STEP_ASK_QUESTION: i64 = 138;

/// What a conversation's latest steps (newest first) say is open: a step
/// waiting for the person, else a tool step running, else the model
/// generating or a step queued. `None` when every one of them has finished.
pub fn antigravity_steps(steps: &[AntigravityStep]) -> Option<Seen> {
    use SessionActivityState::*;
    let named = |step: &AntigravityStep, state| {
        let mut seen = Seen::of(state, step.tool.as_deref());
        seen.facts.insert("step_index".into(), json!(step.index));
        seen.facts.insert("step_type".into(), json!(step.kind));
        seen.facts.insert("step_status".into(), json!(step.status));
        if let Some(tool) = &step.tool {
            seen.facts.insert("openTool".into(), json!(clip(tool)));
        }
        seen
    };
    if let Some(step) = steps.iter().find(|step| step.status == STEP_WAITING) {
        let mut seen = named(step, WaitingForYou);
        if step.kind == STEP_ASK_QUESTION {
            seen.detail = Some("question".into());
        }
        return Some(seen);
    }
    if let Some(step) = steps
        .iter()
        .find(|step| step.status == STEP_RUNNING && step.kind != STEP_PLANNER_RESPONSE)
    {
        return Some(named(step, Tool));
    }
    steps
        .iter()
        .find(|step| {
            matches!(step.status, STEP_GENERATING | STEP_RUNNING | STEP_PENDING | STEP_QUEUED)
        })
        .map(|step| {
            let mut seen = named(step, Thinking);
            seen.detail = None;
            seen
        })
}

/// The tool a step's `metadata` names: protobuf field 4 (the tool call),
/// field 2 (its name). Only a short plain name is one.
pub fn antigravity_tool(metadata: &[u8]) -> Option<String> {
    let call = protobuf_bytes(metadata, 4)?;
    let name = std::str::from_utf8(protobuf_bytes(call, 2)?).ok()?;
    (!name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b':' | b'/')))
    .then(|| name.to_string())
}

/// The first length-delimited `field` of a protobuf message.
fn protobuf_bytes(message: &[u8], field: u64) -> Option<&[u8]> {
    fn varint(bytes: &[u8], at: &mut usize) -> Option<u64> {
        let mut value = 0u64;
        for shift in (0..64).step_by(7) {
            let byte = *bytes.get(*at)?;
            *at += 1;
            value |= u64::from(byte & 0x7f) << shift;
            if byte < 0x80 {
                return Some(value);
            }
        }
        None
    }
    let mut at = 0;
    while at < message.len() {
        let key = varint(message, &mut at)?;
        match key & 7 {
            0 => {
                varint(message, &mut at)?;
            }
            1 => at = at.checked_add(8)?,
            5 => at = at.checked_add(4)?,
            2 => {
                let length = usize::try_from(varint(message, &mut at)?).ok()?;
                let end = at.checked_add(length)?;
                let bytes = message.get(at..end)?;
                if key >> 3 == field {
                    return Some(bytes);
                }
                at = end;
            }
            _ => return None,
        }
    }
    None
}

/// The newest steps of one conversation's own database.
fn antigravity_read_steps(database: &Path) -> Option<Vec<AntigravityStep>> {
    let connection = sqlite_open(database)?;
    let mut statement = connection
        .prepare("SELECT idx, step_type, status, metadata FROM steps ORDER BY idx DESC LIMIT 8")
        .ok()?;
    let rows = statement
        .query_map([], |row| {
            let metadata: Option<Vec<u8>> = row.get(3).unwrap_or(None);
            Ok(AntigravityStep {
                index: row.get(0)?,
                kind: row.get(1)?,
                status: row.get(2)?,
                tool: metadata.as_deref().and_then(antigravity_tool),
            })
        })
        .ok()?;
    Some(rows.flatten().collect())
}

/// Whether a language server one of `root`'s `daemon/hub_*.json` names
/// still runs.
fn antigravity_serving(root: &Path, table: &dyn ProcessTable) -> bool {
    let Ok(entries) = std::fs::read_dir(root.join("daemon")) else {
        return false;
    };
    entries
        .flatten()
        .take(64)
        .filter(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            name.starts_with("hub_") && name.ends_with(".json")
        })
        .filter_map(|entry| super::read_json(&entry.path()))
        .filter_map(|hub| hub["pid"].as_i64().and_then(|pid| i32::try_from(pid).ok()))
        .any(|pid| pid > 0 && table.process(pid).is_some())
}

/// A conversation's reading from its summary and, when its own steps were
/// read, what they show open. Without a living language server a turn its
/// records still show under way is not known to be: `unknown`, with
/// `serving: false`.
pub fn antigravity_conversation(summary: Seen, open: Option<Seen>, serving: bool) -> Seen {
    let mut seen = summary;
    seen.facts.insert("serving".into(), json!(serving));
    if !serving {
        if open.is_some() || seen.state == SessionActivityState::Thinking {
            seen.state = SessionActivityState::Unknown;
            seen.detail = None;
        }
        return seen;
    }
    if let Some(open) = open {
        seen.state = open.state;
        seen.detail = open.detail;
        seen.facts.extend(open.facts);
    }
    seen
}

/// Every recent Antigravity conversation under `home`.
pub fn antigravity(
    home: &Path,
    table: &dyn ProcessTable,
    cache: &Cache,
    now_ms: i64,
) -> Vec<SessionHistoryActivity> {
    let mut found = Vec::new();
    let mut opened = 0;
    for root_name in ANTIGRAVITY_ROOTS {
        let root: PathBuf = root_name.split('/').fold(home.to_path_buf(), |path, part| path.join(part));
        let database = root.join("conversation_summaries.db");
        if !database.is_file() {
            continue;
        }
        let files = sqlite_files(&database);
        let files: Vec<&Path> = files.iter().map(PathBuf::as_path).collect();
        let summaries = cache.list(&format!("antigravity:{root_name}"), &files, || {
            sqlite_rows(
                &database,
                "SELECT * FROM conversation_summaries ORDER BY last_modified_time DESC LIMIT ?1",
                &[&(STORE_ROWS as i64)],
                STORE_ROWS,
            )
            .unwrap_or_default()
            .iter()
            .filter_map(|row| {
                let id = row.get("conversation_id")?.as_str()?;
                plain_id(id).then(|| (id.to_string(), antigravity_summary(row)))
            })
            .collect()
        });
        let serving = antigravity_serving(&root, table);
        for (id, summary) in summaries {
            let own = root.join("conversations").join(format!("{id}.db"));
            let [own_file, own_wal] = sqlite_files(&own);
            let written = cache::modified_ms(&own_wal).or_else(|| cache::modified_ms(&own_file));
            let recent = written.is_some_and(|at| now_ms - at <= SUMMARY_LAG_MS);
            let idle = summary.state == SessionActivityState::Idle
                && summary.facts.get("not_fully_idle") != Some(&json!(1));
            if idle && !recent && summary.as_of_ms.is_some_and(|at| now_ms - at > WINDOW_MS) {
                continue;
            }
            let seen = if serving && (!idle || recent) && opened < OPEN_CONVERSATIONS {
                opened += 1;
                let key = format!("antigravity-steps:{root_name}:{id}");
                // Kept apart from the summary, which changes without the
                // conversation's own database changing.
                let open = cache.seen(&key, &[own_file.as_path(), own_wal.as_path()], || {
                    antigravity_read_steps(&own)
                        .and_then(|steps| antigravity_steps(&steps))
                        .unwrap_or_default()
                });
                let open = (open.state != SessionActivityState::Unknown).then_some(open);
                antigravity_conversation(summary, open, true)
            } else {
                antigravity_conversation(summary, None, serving)
            };
            found.push(seen.into_history("antigravity", antigravity_session_id(root_name, &id)));
        }
    }
    found
}
