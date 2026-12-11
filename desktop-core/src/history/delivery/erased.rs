//! Sessions Agent Relay told us it erased. After a person deletes a session
//! in Agent Relay, the receiver still acknowledges that session's records
//! (a 200, so older builds do not retry) but stores none of them, and names
//! the session in the receipt's `deletedSessions`. Settling that receipt
//! records the session here and turns its upload off with an explicit deny,
//! in the same transaction: its waiting records are dropped, and every later
//! claim narrows its records out, so nothing more of it leaves the computer.
//!
//! Turning the session's upload on again removes the deny, and the trigger
//! below removes this mark with it. If Agent Relay still holds the session
//! erased, the next receipt names it again.
use super::*;

/// Create the table and the trigger that lifts a mark with its exclusion.
/// Safe beside a collector of another build: it only adds objects that
/// build ignores.
pub(super) fn init(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS delivery_erased_sessions (
            source TEXT NOT NULL, session_id TEXT NOT NULL, erased_ms INTEGER NOT NULL,
            PRIMARY KEY(source,session_id)
        );
        CREATE TRIGGER IF NOT EXISTS delivery_erased_sessions_lift AFTER DELETE ON delivery_exclusions
        BEGIN DELETE FROM delivery_erased_sessions WHERE source=OLD.source AND session_id=OLD.session_id; END;",
    )?;
    Ok(())
}

/// The receipt's erased sessions that this batch's records name: a receipt
/// can never turn off a session the batch did not carry.
fn named(batch: &StoredBatch, erased: &[SessionIdentity]) -> Vec<SessionIdentity> {
    let carried: HashSet<(&str, &str)> = batch
        .records
        .iter()
        .filter_map(|record| Some((record.source.as_str(), record.session_id.as_deref()?)))
        .collect();
    let mut seen = HashSet::new();
    erased
        .iter()
        .filter(|id| carried.contains(&(id.source.as_str(), id.session_id.as_str())))
        .filter(|id| seen.insert((*id).clone()))
        .cloned()
        .collect()
}

/// Finish settling a batch: mark each erased session the batch carried and
/// turn its upload off as a person's explicit deny would, then commit, so the
/// acknowledgment and the erasure land together or not at all.
pub(super) fn commit(
    tx: Transaction<'_>,
    batch: &StoredBatch,
    erased: &[SessionIdentity],
    now_ms: i64,
) -> Result<()> {
    for id in named(batch, erased) {
        set_session_excluded_in_transaction(&tx, &id, true, None)?;
        tx.execute(
            "UPDATE delivery_exclusions SET explicit_deny=1 WHERE source=? AND session_id=?",
            params![id.source, id.session_id],
        )?;
        tx.execute(
            "INSERT INTO delivery_erased_sessions(source,session_id,erased_ms) VALUES (?,?,?)
             ON CONFLICT(source,session_id) DO NOTHING",
            params![id.source, id.session_id, now_ms],
        )?;
    }
    tx.commit()?;
    Ok(())
}

/// Every session marked erased. A store a build without this table last
/// opened has none; a read-only listing must not fail on it.
pub fn erased_sessions(conn: &Connection) -> Result<HashSet<SessionIdentity>> {
    if !schema::table_exists(conn, "delivery_erased_sessions")? {
        return Ok(HashSet::new());
    }
    let mut statement = conn.prepare("SELECT source,session_id FROM delivery_erased_sessions")?;
    let rows = statement.query_map([], |row| {
        Ok(SessionIdentity {
            source: row.get(0)?,
            session_id: row.get(1)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Whether Agent Relay reported `identity` erased; see [`erased_sessions`].
pub fn is_erased(conn: &Connection, identity: &SessionIdentity) -> Result<bool> {
    if !schema::table_exists(conn, "delivery_erased_sessions")? {
        return Ok(false);
    }
    Ok(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM delivery_erased_sessions WHERE source=? AND session_id=?)",
        params![identity.source, identity.session_id],
        |row| row.get(0),
    )?)
}

#[cfg(test)]
#[path = "erased/tests.rs"]
mod tests;
