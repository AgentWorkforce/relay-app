//! What a Cursor conversation is doing, from two records.
//!
//! **The editor's own.** Cursor keeps one row per agent conversation in the
//! `composerHeaders` table of its `state.vscdb`, with the conversation's id
//! (`composerId`, which is also the name of its transcript folder and so
//! its session history id) and a JSON `value`. Cursor never writes "the
//! model is generating" there; what it does write:
//!
//! - `unfinishedRunAt`, the moment a run started, written at once when one
//!   starts and cleared at the editor's next save (up to a minute) after it
//!   ends. A run cut off by the editor quitting keeps it, so the marker
//!   counts only while the conversation was written within `RUN_MARKER_MS`;
//!   an older one reads `unknown` with `run_marker: "stale"`.
//! - `hasBlockingPendingActions`: a tool call, command, edit or question
//!   waits for the person's decision (the conversation's own or a
//!   subagent's). `hasPendingPlan`: a plan waits to be built or dismissed.
//!   Both follow the editor's saves, so they trail by up to a minute.
//! - A running tool is the conversation's last bubble
//!   (`bubbleId:<composer>:<bubble>` in `cursorDiskKV`) with
//!   `toolFormerData.status` still `loading`, saved at most every 30 s.
//!
//! These were read from the code Cursor ships. No conversation with a turn
//! under way was on the computer this was written on.
//!
//! **Agent Relay's own.** Its Cursor hooks record each conversation's
//! current turn in `<inbox>/waiting/<id>.turn` (`cursor_cli::wait`), with
//! `ended` once the turn's `stop` hook ran. That is read only for a
//! conversation the core finds running (`SessionKind::CursorCli`): a turn
//! whose process died records no end.

use super::history::{SessionHistoryActivity, STORE_ROWS, WINDOW_MS};
use super::{cache, clip, copy_facts, read_json, sqlite_files, sqlite_open, sqlite_query};
use super::{Cache, Seen, SessionActivityState};
use agent_relay_node::relay::cursor_cli::CursorConfig;
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

/// How long after the conversation's last write its run marker still says
/// a run is under way.
pub const RUN_MARKER_MS: i64 = 10 * 60 * 1000;

/// The most conversations whose last bubble one reading of the store looks up.
const BUBBLE_LOOKUPS: usize = 8;

/// The editor's state database: `Cursor/User/globalStorage/state.vscdb`
/// under the platform's application-data folder.
pub fn state_database(home: &Path) -> PathBuf {
    application_data(home)
        .join("Cursor")
        .join("User")
        .join("globalStorage")
        .join("state.vscdb")
}

#[cfg(target_os = "macos")]
fn application_data(home: &Path) -> PathBuf {
    home.join("Library").join("Application Support")
}

#[cfg(windows)]
fn application_data(home: &Path) -> PathBuf {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| home.join("AppData").join("Roaming"))
}

#[cfg(not(any(target_os = "macos", windows)))]
fn application_data(home: &Path) -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| home.join(".config"))
}

/// Whether `text` can be a conversation's id, and so part of a file's name.
fn plain_id(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 128
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// What one `composerHeaders` row says, before its run marker's age is
/// judged (`settle`). `None` for a draft, which is no conversation yet.
/// `tool` is the conversation's last bubble's tool while it still loads.
pub fn header(row: &Map<String, Value>, tool: Option<&str>) -> Option<(String, Seen)> {
    use SessionActivityState::*;
    let id = row.get("composerId")?.as_str()?;
    let value: Value = serde_json::from_str(row.get("value")?.as_str()?).ok()?;
    if !plain_id(id) || value["isDraft"] == true {
        return None;
    }
    let number = |key: &str| value[key].as_i64().or_else(|| row.get(key).and_then(Value::as_i64));
    let mut seen = if value["hasBlockingPendingActions"] == true {
        Seen::of(WaitingForYou, Some("approval or question"))
    } else if value["hasPendingPlan"] == true {
        Seen::of(WaitingForYou, Some("plan approval"))
    } else if number("unfinishedRunAt").is_some() {
        match tool {
            Some(tool) => Seen::of(Tool, Some(tool)),
            None => Seen::of(Thinking, None),
        }
    } else {
        Seen::of(Idle, None)
    };
    seen.as_of_ms = number("lastUpdatedAt").or_else(|| number("createdAt"));
    copy_facts(
        &mut seen.facts,
        "",
        &value,
        &[
            "unfinishedRunAt", "lastUpdatedAt", "createdAt", "hasBlockingPendingActions",
            "hasPendingPlan", "hasUnreadMessages", "unifiedMode", "isArchived", "isEphemeral",
            "isWorktree", "numSubComposers",
        ],
    );
    copy_facts(&mut seen.facts, "", &Value::Object(row.clone()), &["isSubagent"]);
    if let Some(tool) = tool {
        seen.facts.insert("openTool".into(), json!(clip(tool)));
    }
    Some((id.to_string(), seen))
}

/// A header's reading at `now_ms`: a run marker older than `RUN_MARKER_MS`
/// may be one a quit editor left, so it no longer says a run is under way.
pub fn settle(mut seen: Seen, now_ms: i64) -> Seen {
    use SessionActivityState::*;
    if !matches!(seen.state, Thinking | Tool) {
        return seen;
    }
    let written = ["lastUpdatedAt", "unfinishedRunAt"]
        .iter()
        .filter_map(|key| seen.facts.get(*key).and_then(Value::as_i64))
        .max();
    if written.is_none_or(|at| now_ms - at > RUN_MARKER_MS) {
        seen.state = Unknown;
        seen.detail = None;
        seen.facts.insert("run_marker".into(), json!("stale"));
    }
    seen
}

/// What a `<id>.turn` record says: the turn Agent Relay's hooks last saw
/// start, and whether its `stop` hook ran.
pub fn turn(record: &Value) -> Seen {
    if record["version"] != 1 || !record["generation"].is_string() {
        return Seen::default();
    }
    let ended = record["ended"] == true;
    let state = if ended {
        SessionActivityState::Idle
    } else {
        SessionActivityState::Thinking
    };
    Seen::of(state, None).fact("turn_ended", json!(ended))
}

/// The tool the conversation's last bubble still loads.
fn loading_tool(connection: &rusqlite::Connection, composer: &str) -> Option<String> {
    let bubble = sqlite_query(
        connection,
        "SELECT json_extract(CAST(value AS TEXT), '$.fullConversationHeadersOnly[#-1].bubbleId') AS bubble \
         FROM cursorDiskKV WHERE key = ?1",
        &[&format!("composerData:{composer}")],
        1,
    )?
    .into_iter()
    .next()?;
    let bubble = bubble.get("bubble")?.as_str()?;
    if !plain_id(bubble) {
        return None;
    }
    let row = sqlite_query(
        connection,
        "SELECT json_extract(CAST(value AS TEXT), '$.toolFormerData.status') AS status, \
                json_extract(CAST(value AS TEXT), '$.toolFormerData.name') AS name \
         FROM cursorDiskKV WHERE key = ?1",
        &[&format!("bubbleId:{composer}:{bubble}")],
        1,
    )?
    .into_iter()
    .next()?;
    (row.get("status")?.as_str()? == "loading")
        .then(|| row.get("name")?.as_str().map(str::to_string))
        .flatten()
        .filter(|name| !name.is_empty())
}

fn read_rows(database: &Path) -> Vec<(String, Seen)> {
    let Some(connection) = sqlite_open(database) else {
        return Vec::new();
    };
    let rows = sqlite_query(
        &connection,
        "SELECT composerId, lastUpdatedAt, createdAt, isSubagent, value FROM composerHeaders \
         ORDER BY recency DESC LIMIT ?1",
        &[&(STORE_ROWS as i64)],
        STORE_ROWS,
    )
    .unwrap_or_default();
    let mut lookups = 0;
    rows.iter()
        .filter_map(|row| {
            let (id, seen) = header(row, None)?;
            if seen.state != SessionActivityState::Thinking || lookups >= BUBBLE_LOOKUPS {
                return Some((id, seen));
            }
            lookups += 1;
            match loading_tool(&connection, &id) {
                Some(tool) => header(row, Some(&tool)),
                None => Some((id, seen)),
            }
        })
        .collect()
}

/// Every recent conversation in the editor's store under `home`, each by
/// its id, read once per change of the store.
pub fn rows(home: &Path, cache: &Cache) -> Vec<(String, Seen)> {
    let database = state_database(home);
    if !database.is_file() {
        return Vec::new();
    }
    let files = sqlite_files(&database);
    let files: Vec<&Path> = files.iter().map(PathBuf::as_path).collect();
    cache.list("cursor:headers", &files, || read_rows(&database))
}

/// A conversation the core finds running: the editor's row says when it
/// waits for the person, Agent Relay's hooks say whether its turn ended,
/// and the editor's row says the rest.
pub fn session(
    config: &CursorConfig,
    cache: &Cache,
    rows: &[(String, Seen)],
    id: &str,
    now_ms: i64,
) -> Seen {
    if !plain_id(id) {
        return Seen::unread("missing");
    }
    let file = config.inbox().join("waiting").join(format!("{id}.turn"));
    let hooked = cache.seen(&format!("cursor-turn:{id}"), &[file.as_path()], || {
        read_json(&file)
            .map(|record| turn(&record).at(cache::modified_ms(&file)))
            .unwrap_or_default()
    });
    let editor = rows
        .iter()
        .find(|(known, _)| known == id)
        .map(|(_, seen)| settle(seen.clone(), now_ms));
    combine(hooked, editor)
}

/// One reading from the hooks' and the editor's.
pub fn combine(hooked: Seen, editor: Option<Seen>) -> Seen {
    use SessionActivityState::*;
    let Some(mut editor) = editor else {
        return if hooked.state == Unknown {
            Seen::unread("missing")
        } else {
            hooked
        };
    };
    editor.facts.extend(hooked.facts.clone());
    match (hooked.state, editor.state) {
        (_, WaitingForYou) | (Unknown, _) => editor,
        // The hooks saw the turn start and not end; the editor's row may
        // name the tool it runs.
        (Thinking, Tool) => editor,
        _ => {
            editor.state = hooked.state;
            editor.detail = hooked.detail;
            editor.as_of_ms = hooked.as_of_ms.or(editor.as_of_ms);
            editor
        }
    }
}

/// The editor's conversations by history key. A subagent's conversation is
/// left out: its history id is not known to be its composer id.
pub fn history(rows: &[(String, Seen)], now_ms: i64) -> Vec<SessionHistoryActivity> {
    rows.iter()
        .filter(|(_, seen)| seen.facts.get("isSubagent").and_then(Value::as_i64) != Some(1))
        .filter(|(_, seen)| {
            seen.state != SessionActivityState::Idle
                || seen.as_of_ms.is_none_or(|at| now_ms - at <= WINDOW_MS)
        })
        .map(|(id, seen)| settle(seen.clone(), now_ms).into_history("cursor", id.clone()))
        .collect()
}
