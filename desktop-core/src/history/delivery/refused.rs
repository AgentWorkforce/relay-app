//! Sessions the receiver refused. A 400 or 422 that isolation narrows to a
//! session sets that session's records aside, each session in its own held
//! batch, while every other session keeps uploading. Nothing is dropped: the
//! held batches stay unresolved, so the acknowledged cursor never passes
//! them, and they are tried again on their own.
//!
//! `delivery_refused_sessions` keeps each refused session's schedule, so a
//! restart neither forgets nor hurries it. Each pass releases, for every
//! session whose wait is over, only its oldest held batch: one attempt per
//! session per wait. The wait starts at an hour, doubles with each refusal
//! up to a day, and is spread by up to a tenth so refused sessions do not
//! retry together. A batch of the session the receiver then acknowledges
//! ends the refusal and lets the session's other held batches go. While a
//! session waits, its newer records are set aside before they are sent, so
//! nothing else asks the receiver about it in the meantime.
//!
//! A receiver that refuses every session is refused as a whole instead of
//! session by session: once two or more sessions are refused for the same
//! reason with nothing accepted since the first, the job waits on the same
//! schedule, asks about one refused session per wait and sends nothing new.
//! The first session the receiver accepts again ends every refusal of that
//! reason, and the job sends everything it holds.

use super::held::{split_sessions, Settled};
use super::*;

/// The prefix of a held batch's `held_reason` that marks a refusal; the
/// receiver's code follows it.
pub const REFUSED: &str = "refused:";
const FIRST_WAIT_MS: i64 = 60 * 60 * 1000;
const LONGEST_WAIT_MS: i64 = 24 * 60 * 60 * 1000;

type Recovery<T> = std::result::Result<T, ConflictRecoveryError>;

fn storage(error: impl Into<anyhow::Error>) -> ConflictRecoveryError {
    ConflictRecoveryError::Storage(error.into())
}

/// The `held_reason` of a session refused with the receiver's `code`, or as
/// `receiver_rejected` when it gave none.
pub fn refusal_reason(code: Option<&str>) -> String {
    format!(
        "{REFUSED}{}",
        code.unwrap_or(DeliveryFailure::ReceiverRejected.code())
    )
}

/// Whether a `held_reason` is a refusal rather than an acquisition hold.
pub fn is_refusal(reason: &str) -> bool {
    reason.starts_with(REFUSED)
}

/// How long a session refused `attempts` times waits before the next one:
/// an hour, doubling up to a day, up to a tenth sooner by the session.
pub(crate) fn refusal_wait_ms(attempts: i64, source: &str, session_id: &str) -> i64 {
    let doublings = (attempts - 1).clamp(0, 5) as u32;
    let wait = FIRST_WAIT_MS
        .saturating_mul(1 << doublings)
        .min(LONGEST_WAIT_MS);
    let spread = source
        .bytes()
        .chain([0])
        .chain(session_id.bytes())
        .chain(attempts.to_le_bytes())
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
    wait - (spread % (wait as u64 / 10 + 1)) as i64
}

/// One refused session as status reports it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RefusedSession {
    pub source: String,
    /// Empty for the source's records that carry no session.
    pub session_id: String,
    /// The receiver's code, or `receiver_rejected`.
    pub reason: String,
    pub records: i64,
    pub attempts: i64,
    pub next_attempt_ms: i64,
}

/// The sessions of the claimed batch's records the receiver has not settled,
/// before this send or with its refusal (`accepted`), each held as refused
/// with `reason`.
pub(crate) fn unsettled_sessions(
    claim: &ClaimedBatch,
    accepted: &[String],
    reason: &str,
) -> Vec<HeldSession> {
    let settled: HashSet<&str> = claim
        .accepted_revision_ids
        .iter()
        .chain(&claim.suppressed_revision_ids)
        .chain(accepted)
        .map(String::as_str)
        .collect();
    sessions_of(
        claim
            .batch
            .records
            .iter()
            .filter(|record| !settled.contains(record.revision_id.as_str())),
        reason,
    )
}

/// Each distinct session of `records` once, in order.
fn sessions_of<'a>(
    records: impl Iterator<Item = &'a HistoryExportRecord>,
    reason: &str,
) -> Vec<HeldSession> {
    let mut sessions: Vec<HeldSession> = Vec::new();
    for record in records {
        let session_id = record.session_id.as_deref().unwrap_or("");
        if sessions
            .iter()
            .any(|held| held.source == record.source && held.session_id == session_id)
        {
            continue;
        }
        sessions.push(HeldSession {
            source: record.source.clone(),
            session_id: session_id.to_string(),
            reason: reason.to_string(),
        });
    }
    sessions
}

/// Set the refused sessions' records of the leased batch aside, one held
/// batch per session, and send the rest again under a new batch id. With
/// `attempted` the receiver refused them just now: each session's schedule
/// counts the refusal and waits longer. Without it they were set aside
/// unsent, because their sessions still wait, and the schedule stands.
/// Sessions `held` for acquisition, not refused, are held as such and keep
/// no refusal schedule. `accepted` are what the receiver accepted on the
/// way: they stand.
pub(crate) fn refuse_sessions(
    conn: &Connection,
    lease: &DeliveryLease,
    held: &[HeldSession],
    accepted: &[String],
    attempted: bool,
    clock: &dyn Fn() -> i64,
) -> Recovery<()> {
    let tx = write_transaction(conn).map_err(storage)?;
    let now_ms = clock();
    split_sessions(&tx, lease, held, Settled::WithoutRejected, accepted, now_ms)?;
    if attempted {
        for session in held.iter().filter(|session| is_refusal(&session.reason)) {
            schedule(&tx, &lease.job_id, session, now_ms).map_err(storage)?;
        }
        if trip(&tx, &lease.job_id).map_err(storage)? {
            pause_until_due(&tx, &lease.job_id).map_err(storage)?;
        }
    }
    tx.commit().map_err(storage)?;
    Ok(())
}

/// Count one refusal of `session` and set when it is tried next.
fn schedule(tx: &Transaction<'_>, job_id: &str, session: &HeldSession, now_ms: i64) -> Result<()> {
    let known: Option<(i64, String)> = tx
        .query_row(
            "SELECT attempts,reason FROM delivery_refused_sessions WHERE job_id=? AND source=? AND session_id=?",
            params![job_id, session.source, session.session_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let attempts = known.as_ref().map_or(1, |(attempts, _)| attempts + 1);
    // A refusal without a code keeps the code an earlier one gave.
    let reason = match known {
        Some((_, reason)) if session.reason == refusal_reason(None) => reason,
        _ => session.reason.clone(),
    };
    let next_ms = now_ms + refusal_wait_ms(attempts, &session.source, &session.session_id);
    tx.execute(
        "INSERT INTO delivery_refused_sessions(job_id,source,session_id,reason,attempts,first_refused_ms,next_attempt_ms,inflight_batch) VALUES (?1,?2,?3,?4,?5,?6,?7,NULL)
         ON CONFLICT(job_id,source,session_id) DO UPDATE SET reason=?4,attempts=?5,next_attempt_ms=?7,inflight_batch=NULL",
        params![job_id, session.source, session.session_id, reason, attempts, now_ms, next_ms],
    )?;
    Ok(())
}

/// The sessions of the claimed batch that still wait out a refusal: their
/// records are set aside instead of sent. The one batch released for a
/// session's attempt is sent.
pub(crate) fn waiting_sessions(
    conn: &Connection,
    claim: &ClaimedBatch,
) -> Result<Vec<HeldSession>> {
    let mut statement = conn.prepare_cached(
        "SELECT reason FROM delivery_refused_sessions WHERE job_id=? AND source=? AND session_id=? AND inflight_batch IS NOT ?",
    )?;
    let mut waiting = Vec::new();
    for session in unsettled_sessions(claim, &[], "") {
        let reason: Option<String> = statement
            .query_row(
                params![
                    claim.lease.job_id,
                    session.source,
                    session.session_id,
                    claim.lease.batch_id
                ],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(reason) = reason {
            waiting.push(HeldSession { reason, ..session });
        }
    }
    Ok(waiting)
}

/// Release the next attempt of every refused session of the job whose wait
/// is over: its oldest held batch, claimed again in its place. A session
/// with nothing left to try is forgotten. Returns how many batches were
/// released.
pub fn release_due(conn: &Connection, job_id: &str, now_ms: i64) -> Result<usize> {
    let tx = write_transaction(conn)?;
    let whole = refusing_all_in(&tx, job_id)?.is_some();
    let due: Vec<(String, String, i64, Option<String>)> = {
        let mut statement = tx.prepare(
            "SELECT source,session_id,attempts,inflight_batch FROM delivery_refused_sessions WHERE job_id=? AND next_attempt_ms<=? ORDER BY next_attempt_ms",
        )?;
        let rows = statement.query_map(params![job_id, now_ms], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let mut released = 0;
    for (source, session_id, attempts, inflight) in due {
        let next: Option<String> = tx
            .query_row(
                &format!("SELECT id FROM delivery_batches WHERE job_id=? AND held_source=? AND held_session=? AND held_reason LIKE '{REFUSED}%' AND state IN {UNRESOLVED} ORDER BY journal_end,{CLAIM_SEQ},seq LIMIT 1"),
                params![job_id, source, session_id],
                |row| row.get(0),
            )
            .optional()?;
        let key = params![job_id, source, session_id];
        let Some(batch_id) = next else {
            let trying: bool = tx.query_row(
                &format!("SELECT EXISTS(SELECT 1 FROM delivery_batches WHERE id IS ? AND state IN {UNRESOLVED})"),
                [&inflight],
                |row| row.get(0),
            )?;
            if !trying {
                tx.execute(
                    "DELETE FROM delivery_refused_sessions WHERE job_id=? AND source=? AND session_id=?",
                    key,
                )?;
            }
            continue;
        };
        tx.execute(
            "UPDATE delivery_batches SET held_source=NULL,held_session=NULL,held_reason=NULL WHERE id=?",
            [&batch_id],
        )?;
        // Until the attempt is answered, the next one waits a whole wait.
        let next_ms = now_ms + refusal_wait_ms(attempts, &source, &session_id);
        tx.execute(
            "UPDATE delivery_refused_sessions SET inflight_batch=?4,next_attempt_ms=?5 WHERE job_id=?1 AND source=?2 AND session_id=?3",
            params![job_id, source, session_id, batch_id, next_ms],
        )?;
        released += 1;
        if whole {
            // Refused as a whole: this one session is the job's only
            // attempt until its wait is over; every other one waits too.
            tx.execute(
                "UPDATE delivery_refused_sessions SET next_attempt_ms=MAX(next_attempt_ms,?2) WHERE job_id=?1",
                params![job_id, next_ms],
            )?;
            break;
        }
    }
    tx.commit()?;
    Ok(released)
}

/// The reason the receiver refuses the job as a whole, if it does: two or
/// more sessions refused for it and nothing accepted since the first.
pub fn refusing_all(conn: &Connection, job_id: &str) -> Result<Option<String>> {
    if !schema::table_exists(conn, "delivery_refused_sessions")? {
        return Ok(None);
    }
    let reason = refusing_all_in(conn, job_id)?;
    Ok(reason.map(|reason| reason.strip_prefix(REFUSED).unwrap_or(&reason).to_string()))
}

fn refusing_all_in(conn: &Connection, job_id: &str) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT reason FROM delivery_refused_sessions WHERE job_id=? AND whole=1 ORDER BY reason LIMIT 1",
            [job_id],
            |row| row.get(0),
        )
        .optional()?)
}

/// Mark the job refused as a whole when it is: two or more sessions refused
/// for one reason with nothing accepted since the first of them. A session
/// refused for that reason later is part of it. Returns whether it is.
fn trip(tx: &Transaction<'_>, job_id: &str) -> Result<bool> {
    let reason: Option<String> = tx
        .query_row(
            "SELECT r.reason FROM delivery_refused_sessions r JOIN delivery_jobs j ON j.id=r.job_id
             WHERE r.job_id=?1 GROUP BY r.reason
             HAVING MAX(r.whole)=1 OR (COUNT(*)>=2 AND COALESCE(MAX(j.last_acknowledged_ms),-1)<MIN(r.first_refused_ms))
             ORDER BY MAX(r.whole) DESC,COUNT(*) DESC,r.reason LIMIT 1",
            [job_id],
            |row| row.get(0),
        )
        .optional()?;
    let Some(reason) = reason else {
        return Ok(false);
    };
    tx.execute(
        "UPDATE delivery_refused_sessions SET whole=1 WHERE job_id=? AND reason=?",
        params![job_id, reason],
    )?;
    Ok(true)
}

/// A job refused as a whole sends nothing until its next refused session
/// is due, new sessions included.
fn pause_until_due(tx: &Transaction<'_>, job_id: &str) -> Result<()> {
    tx.execute(
        "UPDATE delivery_jobs SET next_attempt_ms=MAX(next_attempt_ms,(SELECT MIN(next_attempt_ms) FROM delivery_refused_sessions WHERE job_id=?1)) WHERE id=?1",
        [job_id],
    )?;
    Ok(())
}

/// The receiver acknowledged the claimed batch whole: a refused session it
/// carried is refused no longer, and that session's other held batches go.
pub(crate) fn recovered_sessions(conn: &Connection, claim: &ClaimedBatch) -> Result<()> {
    let tx = write_transaction(conn)?;
    let job_id = &claim.lease.job_id;
    // The receiver refused the job as a whole and accepts again: every
    // session it refused for that reason goes now, and so does the job.
    if let Some(reason) = refusing_all_in(&tx, job_id)? {
        tx.execute(
            &format!("UPDATE delivery_batches SET held_source=NULL,held_session=NULL,held_reason=NULL WHERE job_id=?1 AND held_reason=?2 AND state IN {UNRESOLVED}"),
            params![job_id, reason],
        )?;
        tx.execute(
            "DELETE FROM delivery_refused_sessions WHERE job_id=? AND reason=?",
            params![job_id, reason],
        )?;
        tx.execute(
            "UPDATE delivery_jobs SET next_attempt_ms=0 WHERE id=? AND failure IS NULL",
            [job_id],
        )?;
    }
    for session in sessions_of(claim.batch.records.iter(), "") {
        let key = params![claim.lease.job_id, session.source, session.session_id];
        if tx.execute(
            "DELETE FROM delivery_refused_sessions WHERE job_id=? AND source=? AND session_id=?",
            key,
        )? == 0
        {
            continue;
        }
        tx.execute(
            &format!("UPDATE delivery_batches SET held_source=NULL,held_session=NULL,held_reason=NULL WHERE job_id=? AND held_source=? AND held_session=? AND held_reason LIKE '{REFUSED}%' AND state IN {UNRESOLVED}"),
            key,
        )?;
    }
    tx.commit()?;
    Ok(())
}

/// Every session the receiver refused, with the records it holds and when
/// it is tried next.
pub fn refused_sessions(conn: &Connection, job_id: &str) -> Result<Vec<RefusedSession>> {
    if !schema::table_exists(conn, "delivery_refused_sessions")? {
        return Ok(Vec::new());
    }
    let mut statement = conn.prepare(&format!(
        "SELECT r.source,r.session_id,r.reason,r.attempts,r.next_attempt_ms,
            (SELECT COALESCE(SUM(b.records),0) FROM delivery_batches b WHERE b.job_id=r.job_id AND b.held_source=r.source AND b.held_session=r.session_id AND b.held_reason LIKE '{REFUSED}%' AND b.state IN {UNRESOLVED})
         FROM delivery_refused_sessions r WHERE r.job_id=? ORDER BY r.source,r.session_id"
    ))?;
    let rows = statement.query_map([job_id], |row| {
        let reason: String = row.get(2)?;
        Ok(RefusedSession {
            source: row.get(0)?,
            session_id: row.get(1)?,
            reason: reason.strip_prefix(REFUSED).unwrap_or(&reason).to_string(),
            attempts: row.get(3)?,
            next_attempt_ms: row.get(4)?,
            records: row.get(5)?,
        })
    })?;
    rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
}
