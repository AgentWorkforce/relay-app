//! Harnesses whose only record of a turn is the end of the session's own
//! event log. Each is read only for a session the core finds running, so a
//! log that stops mid-turn is a turn under way and not a process that died.
//! None of these logs records a prompt waiting for the person.
//!
//! - Copilot CLI (`<data>/session-state/<id>/events.jsonl`): a turn ends at
//!   an `assistant.turn_end` after a reply that asked for no tool, at
//!   `abort` or at `session.error`; a tool runs from `tool.execution_start`
//!   to its `tool.execution_complete`.
//! - Pi and Omp (`<agent dir>/sessions/**/*.jsonl`, found by the session's
//!   header id): a turn ends with an assistant message whose `stopReason`
//!   is not `toolUse`; a `toolCall` block runs until its `toolResult`.
//! - Muse (`session.jsonl`): a run ends at its `terminal` event; tools run
//!   from `assistant_tool_calls_committed` to
//!   `tool_result_batch_committed`.
//!
//! Copilot's, Pi's and Omp's formats are as relayhistory's parsers and the
//! core's own delivery code read them; none of the three had a session on
//! the computer this was written on. Muse's is as its one session there
//! recorded it.

use super::{clip, copy_facts, lines, tail, Cache, Seen, SessionActivityState};
use agent_relay_node::relay::copilot::CopilotConfig;
use agent_relay_node::relay::muse::{self, MuseConfig};
use agent_relay_node::relay::pi::PiConfig;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// Whether `text` can be a session's id, and so a folder's or file's name.
fn plain_id(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 128
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// A tail's reading, timed by the file's last write when it says anything.
fn timed(path: &Path, read: impl FnOnce(&[u8]) -> Seen) -> Seen {
    let Some((bytes, modified)) = tail(path) else {
        return Seen::unread("missing");
    };
    let seen = read(&bytes);
    let at = (seen.state != SessionActivityState::Unknown)
        .then_some(modified)
        .flatten();
    seen.at(at)
}

/// The latest of `open`, as a running tool, else `otherwise`.
fn with_open(open: &[(String, String)], otherwise: SessionActivityState) -> Seen {
    match open.last() {
        Some((_, name)) => {
            let seen = Seen::of(SessionActivityState::Tool, Some(name));
            if name.is_empty() {
                seen
            } else {
                seen.fact("openTool", json!(clip(name)))
            }
        }
        None => Seen::of(otherwise, None),
    }
}

// MARK: Copilot

/// What the end of a Copilot CLI session's `events.jsonl` says.
pub fn copilot_state(tail: &[u8]) -> Seen {
    use SessionActivityState::*;
    let mut state = Unknown;
    let mut open: Vec<(String, String)> = Vec::new();
    // Whether the last reply asked for a tool: its `turn_end` then ends a
    // round of the turn, not the turn.
    let mut asked_for_tool = false;
    let mut facts = serde_json::Map::new();
    for line in lines(tail) {
        let Ok(event) = serde_json::from_slice::<Value>(line) else {
            continue;
        };
        let data = &event["data"];
        let Some(kind) = event["type"].as_str() else {
            continue;
        };
        match kind {
            "user.message" => {
                state = Thinking;
                asked_for_tool = false;
                open.clear();
            }
            "assistant.message" => {
                state = Thinking;
                asked_for_tool = data["toolRequests"].as_array().is_some_and(|asks| !asks.is_empty());
                copy_facts(&mut facts, "", data, &["phase"]);
            }
            "tool.execution_start" => {
                state = Thinking;
                if let Some(call) = data["toolCallId"].as_str() {
                    let name = data["toolName"].as_str().unwrap_or_default();
                    open.retain(|(known, _)| known != call);
                    open.push((call.to_string(), name.to_string()));
                }
            }
            "tool.execution_complete" => {
                state = Thinking;
                if let Some(call) = data["toolCallId"].as_str() {
                    open.retain(|(known, _)| known != call);
                }
            }
            "assistant.turn_end" if !asked_for_tool && open.is_empty() => state = Idle,
            "abort" | "session.error" => {
                state = Idle;
                open.clear();
            }
            "session.model_change" => copy_facts(&mut facts, "", data, &["newModel"]),
            _ => continue,
        }
        facts.insert("last_event_type".into(), json!(kind));
        copy_facts(&mut facts, "last_event_", &event, &["timestamp"]);
    }
    let mut seen = match state {
        Thinking => with_open(&open, Thinking),
        other => Seen::of(other, None),
    };
    seen.facts.extend(facts);
    seen
}

pub fn copilot(config: &CopilotConfig, cache: &Cache, id: &str) -> Seen {
    if !plain_id(id) {
        return Seen::unread("missing");
    }
    let events = config.sessions().join(id).join("events.jsonl");
    cache.seen(&format!("copilot:{id}"), &[events.as_path()], || {
        timed(&events, copilot_state)
    })
}

// MARK: Pi and Omp

/// What the end of a Pi or Omp session file says.
pub fn pi_state(tail: &[u8]) -> Seen {
    use SessionActivityState::*;
    let mut state = Unknown;
    let mut open: Vec<(String, String)> = Vec::new();
    let mut facts = serde_json::Map::new();
    for line in lines(tail) {
        let Ok(entry) = serde_json::from_slice::<Value>(line) else {
            continue;
        };
        if entry["type"] != "message" {
            continue;
        }
        let message = &entry["message"];
        match message["role"].as_str() {
            Some("user") => {
                state = Thinking;
                open.clear();
            }
            Some("toolResult") => {
                state = Thinking;
                if let Some(call) = message["toolCallId"].as_str() {
                    open.retain(|(known, _)| known != call);
                }
            }
            Some("assistant") => {
                for block in message["content"].as_array().into_iter().flatten() {
                    if block["type"] == "toolCall" {
                        if let Some(call) = block["id"].as_str() {
                            let name = block["name"].as_str().unwrap_or_default();
                            open.retain(|(known, _)| known != call);
                            open.push((call.to_string(), name.to_string()));
                        }
                    }
                }
                copy_facts(&mut facts, "", message, &["stopReason", "model", "provider"]);
                // A reply that stopped to call tools goes on; any other
                // stop (`stop`, `length`, `error`, `aborted`) ends the turn.
                state = match message["stopReason"].as_str() {
                    Some("toolUse") => Thinking,
                    Some(_) => {
                        open.clear();
                        Idle
                    }
                    None => Thinking,
                };
            }
            _ => continue,
        }
        copy_facts(&mut facts, "last_", &entry, &["timestamp"]);
    }
    let mut seen = match state {
        Thinking => with_open(&open, Thinking),
        other => Seen::of(other, None),
    };
    seen.facts.extend(facts);
    seen
}

/// The most project folders and files looked through for a session's file.
const PI_FOLDERS: usize = 500;
const PI_FILES: usize = 2000;

/// The session file whose header names `id`. Pi names a file after its
/// session's id, so only files whose name holds the id are opened.
fn pi_file(config: &PiConfig, id: &str) -> Option<PathBuf> {
    use std::io::{BufRead, BufReader, Read};
    let folders = std::fs::read_dir(config.agent_dir.join("sessions")).ok()?;
    folders
        .flatten()
        .take(PI_FOLDERS)
        .filter_map(|folder| std::fs::read_dir(folder.path()).ok())
        .flat_map(|files| files.flatten().take(PI_FILES))
        .map(|file| file.path())
        .filter(|path| {
            path.extension().is_some_and(|extension| extension == "jsonl")
                && path
                    .file_name()
                    .is_some_and(|name| name.to_string_lossy().contains(id))
        })
        .find(|path| {
            let Ok(file) = std::fs::File::open(path) else {
                return false;
            };
            let mut header = String::new();
            let read = BufReader::new(file.take(64 * 1024)).read_line(&mut header);
            read.is_ok()
                && serde_json::from_str::<Value>(&header)
                    .is_ok_and(|header| header["type"] == "session" && header["id"] == id)
        })
}

pub fn pi(config: &PiConfig, cache: &Cache, id: &str) -> Seen {
    if !plain_id(id) {
        return Seen::unread("missing");
    }
    let key = format!("{}:{id}", config.flavor.name());
    let Some(file) = cache.path(&format!("file:{key}"), || pi_file(config, id)) else {
        return Seen::unread("missing");
    };
    cache.seen(&key, &[file.as_path()], || timed(&file, pi_state))
}

// MARK: Muse

/// What the end of a Muse session's `session.jsonl` says: its run events,
/// the last of which decides.
pub fn muse_state(tail: &[u8]) -> Seen {
    use SessionActivityState::*;
    let mut seen = Seen::default();
    let mut facts = serde_json::Map::new();
    let mut tool: Option<String> = None;
    let mut ended_run: Option<String> = None;
    for line in lines(tail) {
        if !super::contains(line, b"\"runtime.session\"") {
            continue;
        }
        let Ok(record) = serde_json::from_slice::<Value>(line) else {
            continue;
        };
        let payload = &record["payload"];
        if record["payload_type"] != "runtime.session" || payload["kind"] != "run" {
            continue;
        }
        let event = &payload["event"];
        let Some(kind) = event["kind"].as_str() else {
            continue;
        };
        // A run's bookkeeping written after its end starts nothing.
        let run = payload["run_id"].as_str();
        if kind != "terminal" && run.is_some() && run == ended_run.as_deref() {
            continue;
        }
        let state = match kind {
            "terminal" => {
                ended_run = run.map(str::to_string);
                tool = None;
                copy_facts(&mut facts, "", event, &["terminal", "turn_duration_ms", "failure_retryable"]);
                Idle
            }
            "assistant_tool_calls_committed" => {
                tool = event["tool_calls"]
                    .as_array()
                    .and_then(|calls| calls.last())
                    .and_then(|call| call["name"].as_str())
                    .map(str::to_string);
                Tool
            }
            // What a tool did, recorded while its batch still runs.
            "tool_batch_effect" => Tool,
            _ => {
                tool = None;
                Thinking
            }
        };
        seen = Seen::of(state, None);
        facts.insert("last_run_event".into(), json!(kind));
        copy_facts(&mut facts, "last_run_event_", &record, &["recorded_at", "sequence"]);
    }
    if seen.state == Tool {
        if let Some(tool) = tool.as_deref().map(clip).filter(|tool| !tool.is_empty()) {
            facts.insert("openTool".into(), json!(tool));
            seen.detail = Some(tool);
        }
    }
    seen.facts = facts;
    seen
}

pub fn muse(config: &MuseConfig, cache: &Cache, id: &str) -> Seen {
    let Some(log) = cache.path(&format!("muse-log:{id}"), || muse::session_log(config, id)) else {
        return Seen::unread("missing");
    };
    cache.seen(&format!("muse:{id}"), &[log.as_path()], || timed(&log, muse_state))
}
