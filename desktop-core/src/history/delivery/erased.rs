//! Sessions Agent Relay told us it erased. After a person deletes a session
//! in Agent Relay, the receiver still acknowledges that session's records
//! (a 200, so older builds do not retry) but stores none of them, and names
//! the session in the receipt's `deletedSessions`. Settling that receipt
//! records the session here and turns its upload off with an explicit deny,
//! in the same transaction: its waiting records are dropped, and every later
//! claim narrows its records out, so nothing more of it leaves the computer.
//!
//! Only the person's explicit decision lifts the mark: turning the session's
//! upload on again (set_session_excluded, or including it in a job in its
//! own right) removes the deny and the mark together. An implicit change,
//! such as a selected parent delegating its subagents, never lifts either.
//! If Agent Relay still holds the session erased, the next receipt names it
//! again.
//!
//! The deny is the store's one session exclusion, so it holds for every
//! destination and account this computer uploads to, as a person's Upload
//! Off does: a session deleted in Agent Relay is not sent anywhere else
//! either, until the person turns it on again.
use super::*;

/// Create the table. Safe beside a collector of another build: it only adds
/// a table that build ignores. An earlier draft lifted the mark with any
/// exclusion removal through a trigger; drop it wherever it was created.
pub(super) fn init(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS delivery_erased_sessions (
            source TEXT NOT NULL, session_id TEXT NOT NULL, erased_ms INTEGER NOT NULL,
            PRIMARY KEY(source,session_id)
        );
        DROP TRIGGER IF EXISTS delivery_erased_sessions_lift;",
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

/// Settle's lease check. A sent batch that cannot settle (its lease fenced,
/// as any exclusion fences every active job) still carries a receipt whose
/// erasures hold: record them in this transaction, so the retry does not
/// send those sessions again, and return the lease error itself.
pub(super) fn owned<'c>(
    tx: Transaction<'c>,
    lease: &DeliveryLease,
    ack: &DeliveryAcknowledgment,
    now_ms: i64,
) -> Result<Transaction<'c>> {
    let Err(error) = check_lease(&tx, lease, now_ms, LeaseCheck::Owned) else {
        return Ok(tx);
    };
    record(tx, lease, ack, now_ms);
    Err(error)
}

/// The worker lost the lease of a batch it sent: record its receipt's
/// erasures as [`owned`] does; the send itself is retried as transient.
pub(super) fn unsettled(
    conn: &Connection,
    lease: &DeliveryLease,
    ack: &DeliveryAcknowledgment,
    now_ms: i64,
) -> DeliveryFailure {
    match write_transaction(conn) {
        Ok(tx) => record(tx, lease, ack, now_ms),
        Err(error) => eprintln!("delivery erasure not recorded for an unsettled batch: {error:#}"),
    }
    DeliveryFailure::Transient
}

/// Mark the receipt's erasures for a batch that cannot settle. It only turns
/// sessions off and acknowledges no record; the batch must still be held
/// with its payload, so only sessions it carried are touched. A failure is
/// logged: the lease verdict stays what the caller reports.
fn record(tx: Transaction<'_>, lease: &DeliveryLease, ack: &DeliveryAcknowledgment, now_ms: i64) {
    let recorded = (move || -> Result<()> {
        if ack.erased_sessions.is_empty() || ack.batch_id != lease.batch_id {
            return Ok(());
        }
        let payload: Option<String> = tx
            .query_row(
                "SELECT payload FROM delivery_batches WHERE id=? AND job_id=? AND payload IS NOT NULL",
                params![lease.batch_id, lease.job_id],
                |row| row.get(0),
            )
            .optional()?;
        let Some(payload) = payload else {
            return Ok(());
        };
        commit(tx, &serde_json::from_str(&payload)?, &ack.erased_sessions, now_ms)
    })();
    if let Err(error) = recorded {
        eprintln!("delivery erasure not recorded for an unsettled batch: {error:#}");
    }
}

/// A selected session's subagent joins the job as part of it, its exclusion
/// lifted as an inclusion lifts one (sessions::Delegation::apply). One Agent
/// Relay erased stays out: only the person's own decision about it may lift
/// that, never its parent's selection. Returns whether it joined.
pub(super) fn delegate(tx: &Connection, job_id: &str, identity: &SessionIdentity, head: u64) -> Result<bool> {
    if is_erased(tx, identity)? {
        return Ok(false);
    }
    set_session_excluded_in_transaction(tx, identity, false, Some(job_id))?;
    sessions::set_job_session_in_transaction(tx, job_id, identity, true, head)?;
    tx.execute(
        "UPDATE delivery_session_members SET delegated=1 WHERE job_id=? AND source=? AND session_id=?",
        params![job_id, identity.source, identity.session_id],
    )?;
    Ok(true)
}

/// The person turned `identity`'s upload on again: forget the mark. Call it
/// only from an explicit decision about this very session.
pub(super) fn lift(conn: &Connection, identity: &SessionIdentity) -> Result<()> {
    if schema::table_exists(conn, "delivery_erased_sessions")? {
        conn.execute(
            "DELETE FROM delivery_erased_sessions WHERE source=? AND session_id=?",
            params![identity.source, identity.session_id],
        )?;
    }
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
