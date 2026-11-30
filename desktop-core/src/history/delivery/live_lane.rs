//! Redundant hot-capture delivery, independent of the historical job's lease.
//!
//! The parent continues to own EVERY feed change. A hot range is an extra,
//! durable attempt with the same origin/revision numbering, never evidence
//! that the parent's cursor can advance. The receiver must be idempotent and
//! revision-fenced, exactly as for an ordinary uncertain-outcome retry.
use super::*;
mod window;
pub(super) use window::{scoped, Window};
#[cfg(test)]
mod benchmark;

/// Activation requires a qualified admission backend. Legacy receivers retain
/// their existing one-request path; a typo cannot enable speculative uploads.
pub(crate) fn enabled() -> bool {
    std::env::var("AGENT_RELAY_PROBE_LIVE_DELIVERY").as_deref() == Ok("1")
}

pub(super) fn child(conn: &Connection, parent: &str) -> Result<Option<String>> {
    if !schema::table_exists(conn, "delivery_live_lanes")? {
        return Ok(None);
    }
    Ok(conn.query_row("SELECT l.job_id FROM delivery_live_lanes l JOIN delivery_jobs j ON j.id=l.job_id WHERE l.parent_id=? AND j.state<>'cancelled'",[parent],|r|r.get(0)).optional()?)
}
pub(super) fn parent(conn: &Connection, id: &str) -> Result<Option<String>> {
    if !schema::table_exists(conn, "delivery_live_lanes")? {
        return Ok(None);
    }
    let parent_id: Option<String> = conn
        .query_row(
            "SELECT parent_id FROM delivery_live_lanes WHERE job_id=?",
            [id],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(parent_id) = parent_id.as_deref() {
        let parent = job(conn, parent_id)?;
        let child = job(conn, id)?;
        ensure!(
            parent.config == child.config && parent.generation == child.generation,
            "live upload parent configuration changed"
        );
        ensure!(
            parent.state != "cancelled" || child.state == "cancelled",
            "live upload parent proof unavailable"
        );
    }
    Ok(parent_id)
}

pub(super) fn init(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS delivery_live_lanes (
           parent_id TEXT PRIMARY KEY, job_id TEXT NOT NULL UNIQUE, suspended_state TEXT);
         CREATE TABLE IF NOT EXISTS delivery_live_ranges (
           id INTEGER PRIMARY KEY AUTOINCREMENT, job_id TEXT NOT NULL,
           feed_epoch INTEGER NOT NULL, start INTEGER NOT NULL, end INTEGER NOT NULL,
           cursor INTEGER NOT NULL, capture_owner TEXT NOT NULL DEFAULT '');
         CREATE INDEX IF NOT EXISTS delivery_live_range_job ON delivery_live_ranges(job_id,id);
         CREATE TRIGGER IF NOT EXISTS delivery_live_sparse_receipt AFTER UPDATE OF acknowledged_cursor ON delivery_jobs
         WHEN NEW.acknowledged_cursor<>0 AND EXISTS(SELECT 1 FROM delivery_live_lanes WHERE job_id=NEW.id)
         BEGIN
           UPDATE delivery_jobs SET acknowledged_cursor=0 WHERE id=NEW.id;
         END;
         CREATE TRIGGER IF NOT EXISTS delivery_live_parent_state AFTER UPDATE OF state ON delivery_jobs
         WHEN OLD.state<>NEW.state BEGIN
           UPDATE delivery_live_lanes SET suspended_state=(SELECT state FROM delivery_jobs WHERE id=job_id)
           WHERE parent_id=NEW.id AND NEW.state<>'active' AND suspended_state IS NULL;
           UPDATE delivery_jobs SET state=CASE WHEN NEW.state='active' THEN
             COALESCE((SELECT suspended_state FROM delivery_live_lanes WHERE job_id=delivery_jobs.id),state)
             ELSE NEW.state END,fence=fence+1,worker_id=NULL,lease_until_ms=NULL
           WHERE id IN (SELECT job_id FROM delivery_live_lanes WHERE parent_id=NEW.id)
             AND state<>'cancelled';
           UPDATE delivery_live_lanes SET suspended_state=NULL WHERE parent_id=NEW.id AND NEW.state='active';
           UPDATE delivery_batches SET state='cancelled',payload=NULL,prepared=NULL
           WHERE NEW.state='cancelled' AND job_id IN
             (SELECT job_id FROM delivery_live_lanes WHERE parent_id=NEW.id)
             AND state IN ('pending','leased','retry_wait','blocked');
           DELETE FROM delivery_held_records WHERE NEW.state='cancelled' AND job_id IN
             (SELECT job_id FROM delivery_live_lanes WHERE parent_id=NEW.id);
           DELETE FROM delivery_live_ranges WHERE NEW.state='cancelled' AND job_id IN
             (SELECT job_id FROM delivery_live_lanes WHERE parent_id=NEW.id);
           DELETE FROM delivery_conflict_attempts WHERE NEW.state='cancelled' AND job_id IN
             (SELECT job_id FROM delivery_live_lanes WHERE parent_id=NEW.id);
           DELETE FROM delivery_quarantine WHERE NEW.state='cancelled' AND job_id IN
             (SELECT job_id FROM delivery_live_lanes WHERE parent_id=NEW.id);
         END;
         CREATE TRIGGER IF NOT EXISTS delivery_live_child_admission BEFORE UPDATE OF state ON delivery_jobs
         WHEN NEW.state='active' AND EXISTS(
           SELECT 1 FROM delivery_live_lanes l JOIN delivery_jobs p ON p.id=l.parent_id
           WHERE l.job_id=NEW.id AND p.state<>'active') BEGIN
           SELECT RAISE(ABORT,'live upload parent is not active');
         END;
         CREATE TRIGGER IF NOT EXISTS delivery_live_selected AFTER INSERT ON delivery_session_jobs BEGIN
           INSERT OR IGNORE INTO delivery_session_jobs(job_id)
           SELECT job_id FROM delivery_live_lanes WHERE parent_id=NEW.job_id;
         END;
         CREATE TRIGGER IF NOT EXISTS delivery_live_member_insert AFTER INSERT ON delivery_session_members BEGIN
           INSERT OR IGNORE INTO delivery_session_members(id,job_id,source,session_id,cutoff,cursor,bootstrap_done,phase,delegated)
           SELECT NEW.id||':live:'||job_id,job_id,NEW.source,NEW.session_id,NEW.cutoff,0,0,0,NEW.delegated
           FROM delivery_live_lanes WHERE parent_id=NEW.job_id;
         END;
         CREATE TRIGGER IF NOT EXISTS delivery_live_member_update AFTER UPDATE OF cutoff,delegated ON delivery_session_members BEGIN
           UPDATE delivery_session_members SET cutoff=NEW.cutoff,cursor=0,bootstrap_done=0,phase=0,delegated=NEW.delegated
           WHERE job_id IN (SELECT job_id FROM delivery_live_lanes WHERE parent_id=NEW.job_id)
             AND source=NEW.source AND session_id=NEW.session_id;
         END;
         CREATE TRIGGER IF NOT EXISTS delivery_live_member_delete AFTER DELETE ON delivery_session_members BEGIN
           DELETE FROM delivery_session_members WHERE job_id IN
             (SELECT job_id FROM delivery_live_lanes WHERE parent_id=OLD.job_id)
             AND source=OLD.source AND session_id=OLD.session_id;
         END;
         CREATE TRIGGER IF NOT EXISTS delivery_live_member_scope_insert BEFORE INSERT ON delivery_session_members
         WHEN EXISTS(SELECT 1 FROM delivery_live_lanes WHERE job_id=NEW.job_id)
           AND NOT EXISTS(SELECT 1 FROM delivery_live_lanes l JOIN delivery_session_members m ON m.job_id=l.parent_id
             WHERE l.job_id=NEW.job_id AND m.source=NEW.source AND m.session_id=NEW.session_id)
         BEGIN SELECT RAISE(ABORT,'live membership must be authorized by parent'); END;
         CREATE TRIGGER IF NOT EXISTS delivery_live_member_scope_update BEFORE UPDATE OF source,session_id,cutoff,delegated ON delivery_session_members
         WHEN EXISTS(SELECT 1 FROM delivery_live_lanes WHERE job_id=NEW.job_id)
           AND NOT EXISTS(SELECT 1 FROM delivery_live_lanes l JOIN delivery_session_members m ON m.job_id=l.parent_id
             WHERE l.job_id=NEW.job_id AND m.source=NEW.source AND m.session_id=NEW.session_id)
         BEGIN SELECT RAISE(ABORT,'live membership must be authorized by parent');
         END;",
    )?;
    Ok(())
}

pub(super) fn is_lane(conn: &Connection, id: &str) -> Result<bool> {
    if !schema::table_exists(conn, "delivery_live_lanes")? {
        return Ok(false);
    }
    Ok(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM delivery_live_lanes WHERE job_id=?)",
        [id],
        |r| r.get(0),
    )?)
}
pub(crate) fn is_redundant(conn: &Connection, id: &str) -> Result<bool> {
    Ok(parent(conn, id)?.is_some())
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LiveStatus {
    pub state: String,
    pub pending_records: i64,
    pub acknowledged_records: i64,
    pub queued_ranges: i64,
    pub next_attempt_ms: i64,
    pub failure: Option<String>,
}

pub(super) fn summary(conn: &Connection, parent: &str) -> Result<Option<LiveStatus>> {
    if !schema::table_exists(conn, "delivery_live_lanes")? {
        return Ok(None);
    }
    let row = conn
        .query_row(
            "SELECT j.id,j.state,j.acknowledged_records,j.next_attempt_ms,j.failure,
        (SELECT COUNT(*) FROM delivery_live_ranges r WHERE r.job_id=j.id AND (r.end<0 OR r.cursor<r.end))
        FROM delivery_live_lanes l JOIN delivery_jobs j ON j.id=l.job_id WHERE l.parent_id=?",
            [parent],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    LiveStatus {
                        state: r.get(1)?,
                        acknowledged_records: r.get(2)?,
                        next_attempt_ms: r.get(3)?,
                        failure: r.get(4)?,
                        queued_ranges: r.get(5)?,
                        pending_records: 0,
                    },
                ))
            },
        )
        .optional()?;
    row.map(|(id, mut status)| {
        status.pending_records = counters::read(conn, &id)?.0;
        Ok(status)
    })
    .transpose()
}

/// The internal row owns a lease; its immutable wire configuration is identical.
/// A selected parent's membership is read by the shared Consent gate.
pub(crate) fn ensure(conn: &Connection, parent_id: &str, now_ms: i64) -> Result<Option<String>> {
    let tx = write_transaction(conn)?;
    let parent = job(&tx, parent_id)?;
    if is_lane(&tx, parent_id)? || !parent.config.selection.all_sources || parent.state != "active"
    {
        return Ok(None);
    }
    // Establish numbering before recording any urgency span. A first feed
    // alignment may restart cursors; it must not discard the first hot hint.
    let store = feed::store(&tx)?;
    feed::Origin::align(&tx, &store)?;
    let existing: Option<String> = tx
        .query_row(
            "SELECT job_id FROM delivery_live_lanes WHERE parent_id=?",
            [parent_id],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(id) = existing {
        let available = recover(&tx, &id)?;
        tx.commit()?;
        return Ok(available.then_some(id));
    }
    let id = hash(format!("live:{parent_id}"))
        .chars()
        .take(32)
        .collect::<String>();
    // The index key is private scheduling identity. The stored config keeps
    // the parent's destination/instance/account and the origin is shared.
    tx.execute("INSERT INTO delivery_jobs(id,destination_id,instance_id,account_id,generation,config_json,state,created_ms,journal_cursor,bootstrap_done)
        VALUES (?,?,?,?,?,?,'active',?,0,1)", params![id,parent.config.destination_id,format!("live:{parent_id}"),parent.config.account_id,parent.generation,serde_json::to_string(&parent.config)?,now_ms])?;
    tx.execute(
        "INSERT INTO delivery_live_lanes(parent_id,job_id) VALUES (?,?)",
        params![parent_id, id],
    )?;
    if is_session_job(&tx, parent_id)? {
        tx.execute(
            "INSERT INTO delivery_session_jobs(job_id) VALUES (?)",
            [&id],
        )?;
        tx.execute("INSERT INTO delivery_session_members(id,job_id,source,session_id,cutoff,cursor,bootstrap_done,phase,delegated)
            SELECT m.id||':live:'||?1,?1,m.source,m.session_id,m.cutoff,0,0,0,m.delegated
            FROM delivery_session_members m WHERE m.job_id=?2",params![id,parent_id])?;
    }
    tx.commit()?;
    Ok(Some(id))
}

fn recover(conn: &Connection, id: &str) -> Result<bool> {
    if job(conn, id)?.state == "cancelled" {
        return Ok(false);
    }
    let head = feed::head(conn)?;
    conn.execute("UPDATE delivery_live_ranges SET end=? WHERE job_id=? AND end<0 AND capture_owner<>? AND feed_epoch=?",
        params![revision(head.revision)?,id,run_id()?,head.epoch as i64])?;
    Ok(true)
}

/// Capture owns both watermarks. A range is only a redundant urgency hint;
/// a crash before this transaction leaves the parent's full feed intact.
#[cfg(test)]
fn offer(conn: &Connection, before: ai_hist::Watermark, after: ai_hist::Watermark) -> Result<()> {
    if before.epoch != after.epoch || before.revision >= after.revision {
        return Ok(());
    }
    let tx = write_transaction(conn)?;
    let jobs = tx.prepare("SELECT l.job_id FROM delivery_live_lanes l JOIN delivery_jobs p ON p.id=l.parent_id JOIN delivery_jobs c ON c.id=l.job_id WHERE p.state='active' AND c.state<>'cancelled'")?
        .query_map([], |r| r.get::<_,String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    for id in jobs {
        tx.execute("INSERT INTO delivery_live_ranges(job_id,feed_epoch,start,end,cursor) VALUES (?,?,?,?,?)",
            params![id,after.epoch as i64,revision(before.revision)?,revision(after.revision)?,revision(before.revision)?])?;
    }
    tx.commit()?;
    Ok(())
}

fn revision(value: u64) -> Result<i64> {
    feed::revision(value)
}

/// The next exact hot span. Pending immutable batches resolve before another
/// span is prepared. Jumping this redundant cursor never moves its parent.
pub(super) fn span(
    conn: &Connection,
    id: &str,
    origin: &feed::Origin,
) -> Result<Option<(i64, i64, i64)>> {
    // Retention may already have removed these redundantly scheduled rows.
    // Only the existing conservative full-coverage proof can retire a span;
    // immutable requests are never removed here.
    if let Some(floor) = crate::history::retention::upload_floor(conn)? {
        conn.execute(
            "DELETE FROM delivery_live_ranges WHERE job_id=? AND end>=0 AND end<=?",
            params![id, revision(floor)?],
        )?;
    }
    conn.execute("DELETE FROM delivery_live_ranges WHERE job_id=? AND (feed_epoch<>? OR (end>=0 AND cursor>=end))", params![id,origin.feed_epoch as i64])?;
    Ok(conn.query_row("SELECT id,cursor,end FROM delivery_live_ranges WHERE job_id=? AND end>=0 ORDER BY id DESC LIMIT 1", [id], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?)
}

pub(super) fn advance(conn: &Connection, range: i64, cursor: i64) -> Result<()> {
    conn.execute(
        "UPDATE delivery_live_ranges SET cursor=? WHERE id=?",
        params![cursor, range],
    )?;
    Ok(())
}

pub(super) fn restart(conn: &Connection) -> Result<()> {
    conn.execute("DELETE FROM delivery_live_ranges", [])?;
    Ok(())
}

#[cfg(test)]
mod tests;

/// Queue-only, bounded writes after a hot capture. Failure leaves full parent
/// coverage in place and is surfaced as a fixed diagnostic, never an ACK.
pub(crate) fn captured(
    path: &std::path::Path,
    ids: &[i64],
    after: ai_hist::Watermark,
) -> Result<()> {
    let conn = hint_connection(path)?;
    let tx = write_transaction(&conn)?;
    for id in ids {
        let changed = tx.execute(
            "UPDATE delivery_live_ranges SET end=? WHERE id=? AND capture_owner=? AND feed_epoch=?",
            params![revision(after.revision)?, id, run_id()?, after.epoch as i64],
        )?;
        ensure!(changed == 1, "live capture boundary changed");
    }
    tx.commit()?;
    Ok(())
}

fn run_id() -> Result<&'static str> {
    static RUN: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    if RUN.get().is_none() {
        let mut bytes = [0u8; 16];
        getrandom::getrandom(&mut bytes)
            .map_err(|_| anyhow::anyhow!("capture nonce unavailable"))?;
        let _ = RUN.set(hash(bytes));
    }
    Ok(RUN.get().context("capture nonce unavailable")?)
}

pub(crate) fn begin_hint(
    path: &std::path::Path,
    store: &ai_hist::SessionStore,
    destination: &str,
    instance: &str,
) -> Option<Vec<i64>> {
    if !enabled() {
        return None;
    }
    let begin =
        || -> Result<Vec<i64>> { capturing(path, store.head_revision()?, destination, instance) };
    match begin() {
        Ok(ids) => Some(ids),
        Err(_) => {
            eprintln!("live upload hint deferred: local queue unavailable; historical delivery retains coverage");
            None
        }
    }
}

pub(crate) fn complete_hint(
    path: &std::path::Path,
    store: &ai_hist::SessionStore,
    ids: Option<Vec<i64>>,
) {
    let Some(ids) = ids else {
        return;
    };
    let finish = || -> Result<()> { captured(path, &ids, store.head_revision()?) };
    if finish().is_err() {
        eprintln!("live upload hint deferred: capture boundary changed or queue unavailable");
    }
}

/// Preserve one durable boundary around selected-member acquisition.
pub(crate) fn capture<T, E>(
    path: &std::path::Path,
    store: &ai_hist::SessionStore,
    destination: &str,
    instance: &str,
    acquire: impl FnOnce() -> std::result::Result<T, E>,
) -> std::result::Result<T, E> {
    let ranges = begin_hint(path, store, destination, instance);
    let result = acquire();
    if result.is_ok() {
        complete_hint(path, store, ranges);
    }
    result
}

/// The obligation is durable BEFORE capture. A process replacement recovers
/// an unsealed range; the same process seals a prior failed report at its next
/// hot boundary. No priority notification is needed for parent coverage.
pub(crate) fn capturing(
    path: &std::path::Path,
    before: ai_hist::Watermark,
    destination: &str,
    instance: &str,
) -> Result<Vec<i64>> {
    let conn = hint_connection(path)?;
    let parents = conn.prepare("SELECT id FROM delivery_jobs WHERE destination_id=? AND instance_id=? AND state='active'")?
        .query_map(params![destination,instance], |r| r.get::<_,String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    for parent in parents {
        ensure(&conn, &parent, chrono::Utc::now().timestamp_millis())?;
    }
    let tx = write_transaction(&conn)?;
    let jobs = tx.prepare("SELECT l.job_id FROM delivery_live_lanes l JOIN delivery_jobs p ON p.id=l.parent_id JOIN delivery_jobs c ON c.id=l.job_id WHERE p.state='active' AND c.state<>'cancelled'")?
        .query_map([], |r| r.get::<_,String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    let mut ids = Vec::new();
    for id in jobs {
        tx.execute("UPDATE delivery_live_ranges SET end=? WHERE job_id=? AND end<0 AND capture_owner=? AND feed_epoch=?",
            params![revision(before.revision)?,id,run_id()?,before.epoch as i64])?;
        tx.execute("INSERT INTO delivery_live_ranges(job_id,feed_epoch,start,end,cursor,capture_owner) VALUES (?,?,?,-1,?,?)",
            params![id,before.epoch as i64,revision(before.revision)?,revision(before.revision)?,run_id()?])?;
        ids.push(tx.last_insert_rowid());
    }
    tx.commit()?;
    Ok(ids)
}

fn hint_connection(path: &std::path::Path) -> Result<Connection> {
    let conn = sidecar::open(path, false)?;
    conn.busy_timeout(std::time::Duration::from_millis(100))?;
    Ok(conn)
}
