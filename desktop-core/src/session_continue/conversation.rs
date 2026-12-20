//! Stored records as the conversation a model saw: what people and the agent
//! wrote, and each tool call with its result right after it.

use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};

/// The most text a copy starts with. A model that cannot take the history in
/// cannot continue it, and both tools need room left to work.
pub(super) const MAX_HISTORY_BYTES: usize = 400 * 1024;

/// How Claude Code opens the message that replaces a compacted history.
const CLAUDE_SUMMARY: &str = "This session is being continued from a previous conversation";

const NO_RESULT: &str =
    "[No result was uploaded for this call. It may or may not have finished on the other computer.]";

struct Stored {
    revision: u128,
    /// `None` once deleted.
    row: Option<(String, Map<String, Value>)>,
    /// Upload order of the record's first revision, for rows of one instant.
    order: usize,
}

/// The session's records, folded to the newest revision of each.
#[derive(Default)]
pub(super) struct Records {
    rows: HashMap<(String, String, String), Stored>,
}

impl Records {
    pub(super) fn add(&mut self, page: &[Value]) {
        for record in page {
            let text = |name: &str| record[name].as_str().unwrap_or_default().to_string();
            let revision = match &record["revision"] {
                Value::String(digits) => digits.parse().unwrap_or(0),
                number => number.as_u64().unwrap_or(0).into(),
            };
            let deleted = matches!(record["operation"].as_str(), Some("delete" | "tombstone"));
            let row = match &record["payload"] {
                Value::Object(payload) if !deleted => Some((text("kind"), payload.clone())),
                _ => None,
            };
            let order = self.rows.len();
            let stored = self
                .rows
                .entry((text("machineId"), text("originId"), text("recordId")))
                .or_insert(Stored {
                    revision,
                    row: None,
                    order,
                });
            if revision >= stored.revision {
                stored.revision = revision;
                stored.row = row;
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Call {
    pub id: String,
    pub name: String,
    /// The arguments as the tool call recorded them, JSON text.
    pub arguments: String,
    pub result: String,
    pub failed: bool,
    pub at: i64,
    pub result_at: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Item {
    Person {
        at: i64,
        text: String,
    },
    Agent {
        at: i64,
        text: String,
    },
    /// Calls made together, before any of their results.
    Calls(Vec<Call>),
}

impl Item {
    fn bytes(&self) -> usize {
        match self {
            Self::Person { text, .. } | Self::Agent { text, .. } => text.len(),
            Self::Calls(calls) => calls
                .iter()
                .map(|call| call.name.len() + call.arguments.len() + call.result.len())
                .sum(),
        }
    }
    fn count(&self) -> u32 {
        match self {
            Self::Calls(calls) => 2 * calls.len() as u32,
            _ => 1,
        }
    }
}

#[derive(Debug, Default)]
pub(super) struct Conversation {
    pub items: Vec<Item>,
    /// The folder the session ran in, and the tool's version there.
    pub original_cwd: Option<String>,
    pub tool_version: Option<String>,
    pub restored: u32,
    pub omitted: u32,
    pub unfinished_calls: u32,
}

fn text<'a>(row: &'a Map<String, Value>, name: &str) -> Option<&'a str> {
    row.get(name)
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
}

/// SQLite's 0 and 1, or a JSON boolean.
fn flag(row: &Map<String, Value>, name: &str) -> bool {
    row.get(name)
        .is_some_and(|value| value.as_bool().unwrap_or(value.as_i64().unwrap_or(0) != 0))
}

fn at(row: &Map<String, Value>) -> i64 {
    row.get("ts_ms").and_then(Value::as_i64).unwrap_or(0)
}

/// Whether a message is the tool's own: setup text, a reminder, or a copy of
/// an API request, which Claude's capture stores under
/// `<session id>:sha256:<digest>`. The tool adds its own again on resume.
fn from_the_tool(row: &Map<String, Value>) -> bool {
    text(row, "control_kind").is_some()
        || flag(row, "is_meta")
        || text(row, "message_id").is_some_and(|id| id.contains(":sha256:"))
}

impl Conversation {
    pub(super) fn from_records(records: Records) -> Self {
        let mut rows: Vec<(usize, String, Map<String, Value>)> = records
            .rows
            .into_values()
            .filter_map(|stored| {
                let (kind, row) = stored.row?;
                Some((stored.order, kind, row))
            })
            .collect();
        rows.sort_by_key(|(order, _, row)| (at(row), *order));

        let mut conversation = Self::default();
        let mut results: HashMap<String, (i64, String, bool)> = HashMap::new();
        let mut sidechain: HashSet<String> = HashSet::new();
        // A session captured on two computers has each event twice.
        let mut seen: HashSet<(bool, String)> = HashSet::new();
        for (_, kind, row) in &rows {
            if let Some(cwd) = text(row, "cwd") {
                conversation.original_cwd = Some(cwd.into());
            }
            if let Some(version) = text(row, "agent_version") {
                conversation.tool_version = Some(version.into());
            }
            if kind != "session_event" {
                continue;
            }
            if flag(row, "is_sidechain") {
                sidechain.extend(text(row, "tool_use_id").map(str::to_string));
                sidechain.extend(text(row, "message_id").map(str::to_string));
            } else if let (Some("tool_result"), Some(id)) =
                (text(row, "kind"), text(row, "tool_use_id"))
            {
                results.insert(
                    id.into(),
                    (
                        at(row),
                        text(row, "text").unwrap_or_default().into(),
                        text(row, "result_status") == Some("errored"),
                    ),
                );
            }
        }

        let mut timeline: Vec<Item> = Vec::new();
        for (_, kind, row) in &rows {
            if kind == "tool_call" {
                let (Some(id), Some(name)) = (text(row, "tool_use_id"), text(row, "name")) else {
                    continue;
                };
                if sidechain.contains(id)
                    || text(row, "message_id").is_some_and(|message| sidechain.contains(message))
                    || !seen.insert((true, id.into()))
                {
                    continue;
                }
                let called = at(row);
                let (result_at, result, failed) = results.remove(id).unwrap_or_else(|| {
                    conversation.unfinished_calls += 1;
                    (called, NO_RESULT.into(), true)
                });
                timeline.push(Item::Calls(vec![Call {
                    id: id.into(),
                    name: name.into(),
                    arguments: text(row, "args_json").unwrap_or("{}").into(),
                    result,
                    failed,
                    at: called,
                    result_at: result_at.max(called),
                }]));
            } else if kind == "session_event"
                && text(row, "kind") == Some("text")
                && !flag(row, "is_sidechain")
                && !from_the_tool(row)
            {
                let Some(body) = text(row, "text") else {
                    continue;
                };
                if let Some(event) = text(row, "event_uid") {
                    if !seen.insert((false, event.into())) {
                        continue;
                    }
                }
                let (at, text) = (at(row), body.to_string());
                match row.get("role").and_then(Value::as_str) {
                    Some("user") => timeline.push(Item::Person { at, text }),
                    Some("assistant") => timeline.push(Item::Agent { at, text }),
                    _ => {}
                }
            }
        }
        conversation.items = together(without_nested(timeline));
        conversation.shorten(MAX_HISTORY_BYTES);
        conversation
    }

    /// Starts at the last compaction's summary, then keeps the newest part
    /// that fits. Calls stay with their results.
    fn shorten(&mut self, limit: usize) {
        let summary = self.items.iter().rposition(
            |item| matches!(item, Item::Person { text, .. } if text.starts_with(CLAUDE_SUMMARY)),
        );
        let mut start = summary.unwrap_or(0);
        let mut room = limit;
        let newest = (start..self.items.len()).rev().find(|&index| {
            let bytes = self.items[index].bytes();
            let last = index + 1 == self.items.len();
            let full = bytes > room && !last;
            room = room.saturating_sub(bytes);
            full
        });
        if let Some(full) = newest {
            start = full + 1;
            // Prefer to open on something a person asked.
            if let Some(person) = (start..self.items.len())
                .find(|&index| matches!(self.items[index], Item::Person { .. }))
            {
                start = person;
            }
        }
        let dropped: Vec<Item> = self.items.drain(..start).collect();
        self.omitted = dropped.iter().map(Item::count).sum();
        self.restored = self.items.iter().map(Item::count).sum();
    }

    /// What the agent is told about the move, in the tool's own voice.
    pub(super) fn notice(&self, cwd: &str) -> String {
        let mut notice = String::from(
            "This session was started on another computer and continues here from its uploaded history.",
        );
        if let Some(original) = self.original_cwd.as_deref().filter(|path| *path != cwd) {
            notice.push_str(&format!(
                " It ran in {original} there and runs in {cwd} here, so paths in earlier messages may differ."
            ));
        }
        notice.push_str(" Files, uncommitted changes and running processes did not move with it: check them before relying on them.");
        if self.omitted > 0 {
            notice.push_str(&format!(
                " {} earlier messages and tool steps are not included.",
                self.omitted
            ));
        }
        notice
    }
}

/// Codex records the commands a script ran inside its `exec` call as calls of
/// their own. The model saw only the outer one.
fn without_nested(items: Vec<Item>) -> Vec<Item> {
    let outer: Vec<(i64, i64)> = items
        .iter()
        .filter_map(|item| match item {
            Item::Calls(calls) if !calls[0].id.starts_with("exec-") && calls[0].name == "exec" => {
                Some((calls[0].at, calls[0].result_at))
            }
            _ => None,
        })
        .collect();
    items
        .into_iter()
        .filter(|item| match item {
            Item::Calls(calls) if calls[0].id.starts_with("exec-") => !outer
                .iter()
                .any(|(from, to)| (*from..=*to).contains(&calls[0].at)),
            _ => true,
        })
        .collect()
}

/// Joins calls made before the first of their results came back, which is one
/// message to the model.
fn together(items: Vec<Item>) -> Vec<Item> {
    let mut joined: Vec<Item> = Vec::new();
    for item in items {
        if let (Some(Item::Calls(open)), Item::Calls(next)) = (joined.last_mut(), &item) {
            if open
                .iter()
                .all(|call| next[0].at < call.result_at || next[0].at == call.at)
            {
                open.extend(next.iter().cloned());
                continue;
            }
        }
        joined.push(item);
    }
    joined
}
