//! Whether a Codex rollout has a turn running, read without reading the
//! rollout.
//!
//! A rollout grows to hundreds of megabytes, and all this needs from it is
//! its last turn event: `task_started` (a turn runs) or `task_complete` /
//! `turn_aborted` (none does). So the first reading of a rollout looks for
//! that event from the end backwards, a chunk at a time, and stops at it;
//! Codex only appends, so each later reading reads the bytes written since
//! and nothing before them. Only lines that name a turn event are parsed.

use super::contains;
use serde_json::Value;
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

/// How much of a rollout one backward step reads.
const CHUNK: u64 = 1 << 20;

/// How many rollouts' positions are kept.
const KEPT: usize = 512;

/// Where a rollout was read to, and what its turn events said by then.
#[derive(Clone, Copy)]
struct Position {
    identity: u64,
    /// The end of the last complete line read.
    offset: u64,
    running: bool,
}

fn kept() -> std::sync::MutexGuard<'static, HashMap<PathBuf, Position>> {
    static KEPT_READS: OnceLock<Mutex<HashMap<PathBuf, Position>>> = OnceLock::new();
    KEPT_READS
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// What tells one file at a path from the file that replaces it.
fn identity(metadata: &std::fs::Metadata) -> u64 {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        metadata.ino()
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        metadata.creation_time()
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = metadata;
        0
    }
}

/// What a line says of a turn: `Some(true)` when it starts one,
/// `Some(false)` when it ends one, `None` for every other line. The words
/// also occur in what a model writes, so a line that has them is parsed.
pub fn turn_event(line: &[u8]) -> Option<bool> {
    const MARKERS: [&[u8]; 3] = [b"\"task_started\"", b"\"task_complete\"", b"\"turn_aborted\""];
    if !MARKERS.iter().any(|marker| contains(line, marker)) {
        return None;
    }
    let row: Value = serde_json::from_slice(line).ok()?;
    if row["type"] != "event_msg" {
        return None;
    }
    let payload = &row["payload"];
    payload["turn_id"].as_str()?;
    match payload["type"].as_str()? {
        "task_started" => Some(true),
        "task_complete" | "turn_aborted" => Some(false),
        _ => None,
    }
}

/// The last turn event among the complete lines of `file` before `end`,
/// looked for from the end backwards. `None` when there is none.
fn last_event(file: &mut File, end: u64) -> std::io::Result<Option<bool>> {
    // The start of a line whose end was in the chunk read before.
    let mut carry: Vec<u8> = Vec::new();
    let mut end = end;
    while end > 0 {
        let start = end.saturating_sub(CHUNK);
        let mut chunk = vec![0; (end - start) as usize];
        file.seek(SeekFrom::Start(start))?;
        file.read_exact(&mut chunk)?;
        chunk.extend_from_slice(&carry);
        // The first piece starts mid-line unless the chunk starts the file.
        let first = chunk.iter().position(|b| *b == b'\n').map_or(chunk.len(), |at| at + 1);
        let whole = if start == 0 { 0 } else { first };
        if let Some(event) = chunk[whole..].rsplit(|b| *b == b'\n').find_map(turn_event) {
            return Ok(Some(event));
        }
        chunk.truncate(whole);
        carry = chunk;
        end = start;
    }
    Ok(None)
}

/// Whether the rollout at `path` has a turn running; `None` when it cannot
/// be read. A rollout with no turn event has none running.
pub fn running(path: &Path) -> Option<bool> {
    let mut file = File::open(path).ok()?;
    let metadata = file.metadata().ok()?;
    let (identity, length) = (identity(&metadata), metadata.len());
    let known = kept()
        .get(path)
        .copied()
        .filter(|read| read.identity == identity && read.offset <= length);
    let read = match known {
        Some(mut read) => {
            let mut added = Vec::new();
            file.seek(SeekFrom::Start(read.offset)).ok()?;
            file.take(length - read.offset).read_to_end(&mut added).ok()?;
            // A line still being written is read again next time.
            let complete = added.iter().rposition(|b| *b == b'\n').map_or(0, |at| at + 1);
            if let Some(event) = added[..complete].rsplit(|b| *b == b'\n').find_map(turn_event) {
                read.running = event;
            }
            read.offset += complete as u64;
            read
        }
        None => {
            // The end of the last complete line: what follows is still
            // being written.
            let tail_start = length.saturating_sub(CHUNK);
            let mut tail = Vec::new();
            file.seek(SeekFrom::Start(tail_start)).ok()?;
            (&mut file).take(length - tail_start).read_to_end(&mut tail).ok()?;
            let offset = match tail.iter().rposition(|b| *b == b'\n') {
                Some(at) => tail_start + at as u64 + 1,
                // One line longer than a chunk, or no line at all.
                None => 0,
            };
            Position {
                identity,
                offset,
                running: last_event(&mut file, offset).ok()?.unwrap_or(false),
            }
        }
    };
    let mut kept = kept();
    if kept.len() >= KEPT {
        kept.clear();
    }
    kept.insert(path.to_path_buf(), read);
    Some(read.running)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn event(kind: &str, turn: &str) -> String {
        serde_json::json!({"type": "event_msg", "payload": {"type": kind, "turn_id": turn}}).to_string()
    }

    #[test]
    fn only_a_turn_event_of_its_own_line_counts() {
        assert_eq!(turn_event(event("task_started", "t1").as_bytes()), Some(true));
        assert_eq!(turn_event(event("task_complete", "t1").as_bytes()), Some(false));
        assert_eq!(turn_event(event("turn_aborted", "t1").as_bytes()), Some(false));
        assert_eq!(turn_event(event("token_count", "t1").as_bytes()), None);
        // The words in what a model wrote, and an event with no turn.
        let quoted = serde_json::json!({"type": "response_item", "payload": {"text": "\"task_started\""}});
        assert_eq!(turn_event(quoted.to_string().as_bytes()), None);
        assert_eq!(turn_event(br#"{"type":"event_msg","payload":{"type":"task_started"}}"#), None);
        assert_eq!(turn_event(b"\"task_started\" not json"), None);
    }

    #[test]
    fn the_last_turn_event_decides_however_far_back_it_is() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("rollout.jsonl");
        let filler = |lines: usize| format!("{}\n", serde_json::json!({"type": "response_item", "pad": "x".repeat(900)})).repeat(lines);

        // No event at all: no turn runs.
        std::fs::write(&path, filler(10)).unwrap();
        assert_eq!(running(&path), Some(false));

        // A turn started several chunks before the end, found cold.
        let cold = folder.path().join("cold.jsonl");
        std::fs::write(&cold, format!("{}{}\n{}", filler(50), event("task_started", "t1"), filler(4000))).unwrap();
        assert!(std::fs::metadata(&cold).unwrap().len() > 3 * CHUNK);
        assert_eq!(running(&cold), Some(true));

        // What is appended is read from where the last reading stopped.
        let mut file = std::fs::OpenOptions::new().append(true).open(&cold).unwrap();
        write!(file, "{}", filler(3)).unwrap();
        assert_eq!(running(&cold), Some(true));
        // A line still being written says nothing until it is whole.
        let ending = event("task_complete", "t1");
        write!(file, "{}", &ending[..20]).unwrap();
        assert_eq!(running(&cold), Some(true));
        writeln!(file, "{}", &ending[20..]).unwrap();
        assert_eq!(running(&cold), Some(false));
        writeln!(file, "{}", event("task_started", "t2")).unwrap();
        assert_eq!(running(&cold), Some(true));

        // A rollout replaced by a shorter one is read from its end again.
        std::fs::write(&cold, format!("{}\n", event("turn_aborted", "t2"))).unwrap();
        assert_eq!(running(&cold), Some(false));
        assert_eq!(running(&folder.path().join("gone.jsonl")), None);
    }

    #[test]
    fn a_line_longer_than_a_chunk_is_read_whole() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("long.jsonl");
        let long = serde_json::json!({"type": "response_item", "pad": "y".repeat(3 * CHUNK as usize)});
        std::fs::write(&path, format!("{}\n{long}\n", event("task_started", "t1"))).unwrap();
        assert_eq!(running(&path), Some(true));
        let ended = folder.path().join("ended.jsonl");
        std::fs::write(&ended, format!("{long}\n{}\n{long}\n", event("task_complete", "t1"))).unwrap();
        assert_eq!(running(&ended), Some(false));
    }
}
