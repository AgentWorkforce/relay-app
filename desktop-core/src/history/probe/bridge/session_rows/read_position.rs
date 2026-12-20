//! Whether capture has read all of a session's file. The upload proofs cover
//! only what capture stored, so on their own they call a session uploaded
//! while its newest activity is still unread.
use super::*;
use rusqlite::OptionalExtension;

/// `Some(true)` when every member of `family` was read to the end of its file,
/// `Some(false)` when one has unread activity, `None` when that is not known:
/// a provider that keeps no transcript file, a file that cannot be read, or a
/// session with no recorded position. The positions are the history library's
/// own tables, so failing to read them is also unknown: it must not cost the
/// listing its rows.
pub(super) fn read_to_end(conn: &Connection, family: &[SessionIdentity]) -> Option<bool> {
    let mut all = Some(true);
    for member in family {
        match member_read_to_end(conn, member).unwrap_or(None) {
            Some(true) => {}
            Some(false) => return Some(false),
            None => all = None,
        }
    }
    all
}

fn member_read_to_end(conn: &Connection, member: &SessionIdentity) -> Result<Option<bool>> {
    if !matches!(member.source.as_str(), "claude" | "codex") {
        return Ok(None);
    }
    let Some((path, stamp, hydrated, walked)) = conn
        .prepare_cached(
            "SELECT s.raw_path, c.source_stamp, c.committed_offset, t.committed_offset
             FROM sessions s
             LEFT JOIN session_hydration_checkpoints c
               ON c.source=s.source AND c.session_id=s.session_id AND c.location='local'
             LEFT JOIN transcript_cursors t ON t.source=s.source AND t.locator=s.raw_path
             WHERE s.source=? AND s.session_id=? AND s.raw_path IS NOT NULL",
        )?
        .query_row([&member.source, &member.session_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, Option<i64>>(2)?,
                row.get::<_, Option<i64>>(3)?,
            ))
        })
        .optional()?
    else {
        return Ok(None);
    };
    if stamp.is_none() && hydrated.is_none() && walked.is_none() {
        return Ok(None);
    }
    let Ok(file) = fs::metadata(&path) else {
        return Ok(None);
    };
    let length = file.len();
    let modified = file
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|time| time.as_nanos());
    // Capture stamps a file as `{modified}:{length}`. Codex keeps its offset at
    // the start of an unfinished turn although it stored that turn, so a short
    // offset alone does not mean unread.
    let stamped = modified.is_some_and(|at| stamp == Some(format!("{at}:{length}")));
    let reached = [hydrated, walked]
        .into_iter()
        .flatten()
        .any(|offset| u64::try_from(offset).is_ok_and(|offset| offset == length));
    Ok(Some(stamped || reached))
}

#[cfg(test)]
mod tests;
