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
//! session by session. That takes receiver-wide evidence: sends that took
//! nothing refused sessions for one reason in three or more distinct batches,
//! nothing was taken since, and the last of them reached the job's newest
//! work, with nothing left to send behind it. Old sessions at the head of a
//! journal, refused one by one while newer sessions wait behind them, are
//! no such evidence, whatever the code: the newer sessions go and are
//! taken, which clears it. A code the receiver gives only for one session,
//! such as `capture_policy_session_predates_policy`, is never evidence; an
//! unknown code, or none, is. Since a trip needs every unsent batch
//! refused, any work that comes after it is newer than every refused
//! session, and it is the next attempt. Refused as a whole, the job sends
//! nothing new and makes one attempt per flat wait of about an hour, which
//! never grows:
//! work no refusal holds when there is any, else the oldest held batch of a
//! refused session. Refused sessions keep their own schedules meanwhile.
//! The first batch the receiver accepts again ends the whole refusal; a
//! refused session's batch accepted ends every refusal of that reason, and
//! the job sends everything it holds.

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
        // A send that took anything shows the receiver takes the job: the
        // evidence it refuses the job as a whole goes.
        let barren = accepted.is_empty().then_some(lease.batch_id.as_str());
        if barren.is_none() {
            tx.execute(
                "UPDATE delivery_refused_sessions SET barren_batch=NULL,whole=0 WHERE job_id=?",
                [&lease.job_id],
            )
            .map_err(storage)?;
        }
        for session in held.iter().filter(|session| is_refusal(&session.reason)) {
            let evidence = barren.filter(|_| !session_scoped(&session.reason));
            schedule(&tx, &lease.job_id, session, evidence, now_ms).map_err(storage)?;
        }
        // Old sessions at the head of a journal are no evidence while newer
        // work waits behind them: only a refusal of the newest work, or one
        // while the job is already refused whole, decides.
        let decides = (barren.is_some() && refused_newest(&tx, &lease.job_id))
            || refusing_all_in(&tx, &lease.job_id)
                .map_err(storage)?
                .is_some();
        if decides && trip(&tx, &lease.job_id).map_err(storage)? {
            pause_until_due(&tx, &lease.job_id, now_ms).map_err(storage)?;
        }
    }
    tx.commit().map_err(storage)?;
    Ok(())
}

/// Whether the refusal just recorded reached the job's newest work: nothing
/// it has not set aside is left to send, unqueued feed changes included.
fn refused_newest(tx: &Transaction<'_>, job_id: &str) -> bool {
    status(tx, job_id).is_ok_and(|status| !status.unsent())
}

/// Codes the receiver gives for one session, never for itself: such a
/// refusal is no evidence it refuses the job as a whole.
const SESSION_SCOPED: &[&str] = &["capture_policy_session_predates_policy"];

fn session_scoped(reason: &str) -> bool {
    reason
        .strip_prefix(REFUSED)
        .is_some_and(|code| SESSION_SCOPED.contains(&code))
}

/// Count one refusal of `session` and set when it is tried next. A session
/// refused for the first time by a send that took nothing (`barren`) is
/// evidence the receiver refuses the job as a whole; a retry is not.
fn schedule(
    tx: &Transaction<'_>,
    job_id: &str,
    session: &HeldSession,
    barren: Option<&str>,
    now_ms: i64,
) -> Result<()> {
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
        "INSERT INTO delivery_refused_sessions(job_id,source,session_id,reason,attempts,first_refused_ms,next_attempt_ms,inflight_batch,barren_batch) VALUES (?1,?2,?3,?4,?5,?6,?7,NULL,?8)
         ON CONFLICT(job_id,source,session_id) DO UPDATE SET reason=?4,attempts=?5,next_attempt_ms=?7,inflight_batch=NULL",
        params![job_id, session.source, session.session_id, reason, attempts, now_ms, next_ms, barren],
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
/// with nothing left to try is forgotten. While the receiver refuses the job
/// as a whole there is one attempt per wait for the job instead (see
/// [`release_whole`]). Returns how many batches were released.
pub fn release_due(conn: &Connection, job_id: &str, now_ms: i64) -> Result<usize> {
    let tx = write_transaction(conn)?;
    let released = match refusing_all_in(&tx, job_id)? {
        Some(_) => release_whole(&tx, job_id, now_ms)?,
        None => release_sessions(&tx, job_id, now_ms)?,
    };
    tx.commit()?;
    Ok(released)
}

fn release_sessions(tx: &Transaction<'_>, job_id: &str, now_ms: i64) -> Result<usize> {
    let mut released = 0;
    for (source, session_id, attempts, inflight) in due_rows(tx, job_id, now_ms, "")? {
        let key = params![job_id, source, session_id];
        let next_ms = now_ms + refusal_wait_ms(attempts, &source, &session_id);
        // At most one unresolved attempt per session: a later batch never
        // replaces one still waiting on a transient failure.
        if still_trying(tx, key, &inflight, false, next_ms)? {
            continue;
        }
        let Some(batch_id) = oldest_held(tx, job_id, &source, &session_id)? else {
            tx.execute(
                "DELETE FROM delivery_refused_sessions WHERE job_id=? AND source=? AND session_id=?",
                key,
            )?;
            continue;
        };
        // Until the attempt is answered, the next one waits a whole wait.
        release(tx, key, &batch_id, next_ms)?;
        released += 1;
    }
    Ok(released)
}

/// The receiver refuses the job as a whole: once per wait, and never while
/// an earlier attempt is unanswered, one attempt for the job. Work no
/// refusal holds is that attempt when there is any, so a receiver that takes
/// new sessions is found at once; otherwise the oldest held batch of a
/// session it refused for that reason. A flat wait of about an hour.
fn release_whole(tx: &Transaction<'_>, job_id: &str, now_ms: i64) -> Result<usize> {
    let due = due_rows(tx, job_id, now_ms, " AND whole=1")?;
    if due.is_empty() {
        return Ok(0);
    }
    let next_ms = now_ms + whole_wait_ms(job_id, now_ms);
    let probing: bool = tx.query_row(
        &format!("SELECT EXISTS(SELECT 1 FROM delivery_refused_sessions r JOIN delivery_batches b ON b.id=r.inflight_batch WHERE r.job_id=? AND b.state IN {UNRESOLVED})"),
        [job_id],
        |row| row.get(0),
    )?;
    let fresh = status(tx, job_id).is_ok_and(|status| status.unsent());
    let mut released = 0;
    if !probing && !fresh {
        for (source, session_id, _, _) in due {
            if let Some(batch_id) = oldest_held(tx, job_id, &source, &session_id)? {
                release(tx, params![job_id, source, session_id], &batch_id, next_ms)?;
                released = 1;
                break;
            }
        }
    }
    if released == 0 && !probing && !fresh {
        // Nothing left to try: those refusals are over.
        tx.execute(
            &format!("DELETE FROM delivery_refused_sessions WHERE job_id=?1 AND whole=1 AND NOT EXISTS(SELECT 1 FROM delivery_batches b WHERE b.job_id=?1 AND b.held_source=delivery_refused_sessions.source AND b.held_session=delivery_refused_sessions.session_id AND b.held_reason LIKE '{REFUSED}%' AND b.state IN {UNRESOLVED})"),
            [job_id],
        )?;
    }
    if released > 0 {
        // The next attempt waits; this one's answer decides. Fresh work, or
        // an attempt still unanswered, leaves the refusal due: the fresh
        // work is prepared and sent as the attempt instead. The job stays
        // due so this pass claims the attempt; a refusal pauses it again.
        tx.execute(
            "UPDATE delivery_refused_sessions SET next_attempt_ms=?2 WHERE job_id=?1 AND whole=1",
            params![job_id, next_ms],
        )?;
    }
    Ok(released)
}

/// The job's refused sessions due at `now_ms`, with `filter` on their rows.
fn due_rows(
    tx: &Transaction<'_>,
    job_id: &str,
    now_ms: i64,
    filter: &str,
) -> Result<Vec<(String, String, i64, Option<String>)>> {
    let mut statement = tx.prepare(&format!(
        "SELECT source,session_id,attempts,inflight_batch FROM delivery_refused_sessions WHERE job_id=? AND next_attempt_ms<=?{filter} ORDER BY next_attempt_ms"
    ))?;
    let rows = statement.query_map(params![job_id, now_ms], |row| {
        Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The session's oldest batch held for its refusal.
fn oldest_held(
    tx: &Transaction<'_>,
    job_id: &str,
    source: &str,
    session_id: &str,
) -> Result<Option<String>> {
    Ok(tx
        .query_row(
            &format!("SELECT id FROM delivery_batches WHERE job_id=? AND held_source=? AND held_session=? AND held_reason LIKE '{REFUSED}%' AND state IN {UNRESOLVED} ORDER BY journal_end,{CLAIM_SEQ},seq LIMIT 1"),
            params![job_id, source, session_id],
            |row| row.get(0),
        )
        .optional()?)
}

/// Claim `batch_id` again as the attempt of the session keyed `key`, whose
/// next attempt waits until `next_ms`.
fn release(
    tx: &Transaction<'_>,
    key: &[&dyn rusqlite::ToSql],
    batch_id: &str,
    next_ms: i64,
) -> Result<()> {
    tx.execute(
        "UPDATE delivery_batches SET held_source=NULL,held_session=NULL,held_reason=NULL WHERE id=?",
        [batch_id],
    )?;
    tx.execute(
        "UPDATE delivery_refused_sessions SET inflight_batch=?4,next_attempt_ms=?5 WHERE job_id=?1 AND source=?2 AND session_id=?3",
        params![key[0], key[1], key[2], batch_id, next_ms],
    )?;
    Ok(())
}

/// The flat wait, about an hour, between attempts while the receiver
/// refuses the job as a whole: a repaired receiver is found within it.
fn whole_wait_ms(job_id: &str, now_ms: i64) -> i64 {
    refusal_wait_ms(1, job_id, &now_ms.to_string())
}

/// Whether the session keyed `key` must wait: its scheduled attempt,
/// `inflight`, is still unanswered, or `busy` (another session's attempt
/// stands for the whole job). Its next attempt then waits until `next_ms`.
fn still_trying(
    tx: &Transaction<'_>,
    key: &[&dyn rusqlite::ToSql],
    inflight: &Option<String>,
    busy: bool,
    next_ms: i64,
) -> Result<bool> {
    let trying = busy
        || tx.query_row(
            &format!(
            "SELECT EXISTS(SELECT 1 FROM delivery_batches WHERE id IS ? AND state IN {UNRESOLVED})"
        ),
            [inflight],
            |row| row.get(0),
        )?;
    if trying {
        tx.execute(
            "UPDATE delivery_refused_sessions SET next_attempt_ms=?4 WHERE job_id=?1 AND source=?2 AND session_id=?3",
            params![key[0], key[1], key[2], next_ms],
        )?;
    }
    Ok(trying)
}

/// The reason the receiver refuses the job as a whole, if it does: sessions
/// refused for it by three sends that took nothing, the last reaching the
/// newest work, with nothing taken since.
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

/// Mark the job refused as a whole when it is: sessions refused for one
/// reason, for the first time, by three distinct sends that took nothing, and
/// nothing taken since (any taking clears the evidence). The caller asks
/// only once a refusal reached the newest work, so old sessions a receiver
/// refuses while it takes the rest never trip it. A session refused for
/// that reason later is part of it. Returns whether it is.
fn trip(tx: &Transaction<'_>, job_id: &str) -> Result<bool> {
    let reason: Option<String> = tx
        .query_row(
            "SELECT r.reason FROM delivery_refused_sessions r
             WHERE r.job_id=?1 GROUP BY r.reason
             HAVING MAX(r.whole)=1 OR COUNT(DISTINCT r.barren_batch)>=3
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

/// A job refused as a whole sends nothing, new sessions included, until
/// its next attempt about an hour from now: a flat wait that never grows.
fn pause_until_due(tx: &Transaction<'_>, job_id: &str, now_ms: i64) -> Result<()> {
    let next_ms = now_ms + whole_wait_ms(job_id, now_ms);
    tx.execute(
        "UPDATE delivery_refused_sessions SET next_attempt_ms=?2 WHERE job_id=?1 AND whole=1",
        params![job_id, next_ms],
    )?;
    tx.execute(
        "UPDATE delivery_jobs SET next_attempt_ms=MAX(next_attempt_ms,?2) WHERE id=?1",
        params![job_id, next_ms],
    )?;
    Ok(())
}

/// The receiver acknowledged the claimed batch whole: a refused session it
/// carried is refused no longer, and that session's other held batches go.
pub(crate) fn recovered_sessions(conn: &Connection, claim: &ClaimedBatch) -> Result<()> {
    let tx = write_transaction(conn)?;
    let job_id = &claim.lease.job_id;
    tx.execute(
        "UPDATE delivery_refused_sessions SET barren_batch=NULL WHERE job_id=?",
        [job_id],
    )?;
    if let Some(reason) = refusing_all_in(&tx, job_id)? {
        recovered_whole(&tx, claim, &reason)?;
    }
    // Only the session's scheduled attempt ends its refusal: a batch claimed
    // before the refusal, or split from it, may carry records the receiver
    // takes while it still refuses the rest.
    for session in sessions_of(claim.batch.records.iter(), "") {
        let key = params![claim.lease.job_id, session.source, session.session_id];
        if tx.execute(
            "DELETE FROM delivery_refused_sessions WHERE job_id=?1 AND source=?2 AND session_id=?3 AND inflight_batch IS ?4",
            params![claim.lease.job_id, session.source, session.session_id, claim.lease.batch_id],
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

/// The receiver refused the job as a whole and accepts again. When it took
/// the attempt of a session it refused, every session it refused for that
/// reason goes now; when it took other work, the sessions it refused keep
/// their own schedules. Either way the job goes on at once.
fn recovered_whole(tx: &Transaction<'_>, claim: &ClaimedBatch, reason: &str) -> Result<()> {
    let job_id = &claim.lease.job_id;
    let refused_attempt: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM delivery_refused_sessions WHERE job_id=? AND reason=? AND inflight_batch=?)",
        params![job_id, reason, claim.lease.batch_id],
        |row| row.get(0),
    )?;
    if refused_attempt {
        tx.execute(
            &format!("UPDATE delivery_batches SET held_source=NULL,held_session=NULL,held_reason=NULL WHERE job_id=?1 AND held_reason=?2 AND state IN {UNRESOLVED}"),
            params![job_id, reason],
        )?;
        tx.execute(
            "DELETE FROM delivery_refused_sessions WHERE job_id=? AND reason=?",
            params![job_id, reason],
        )?;
    } else {
        tx.execute(
            "UPDATE delivery_refused_sessions SET whole=0 WHERE job_id=? AND reason=?",
            params![job_id, reason],
        )?;
    }
    tx.execute(
        "UPDATE delivery_jobs SET next_attempt_ms=0 WHERE id=? AND failure IS NULL",
        [job_id],
    )?;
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
