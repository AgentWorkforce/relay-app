//! Batch claims, lease fencing and window renewal.
use super::*;

/// What a lease check has to prove before a write may proceed.
///
/// `claim_batch` bumps `fence` and rewrites `worker_id` on every claim, so a
/// takeover is always visible as a fence or worker mismatch; the job state and
/// the batch's `leased` state close the rest. That is *ownership*, and it is
/// all a write made **after** transport needs: `acknowledge` and
/// `record_failure` report an outcome that already happened, and refusing
/// them because the deadline passed while the receiver ran does not undo the
/// send. It only loses the record of it — before this distinction, "the claim
/// is gone" meant a drain whose 100 ms lease lapsed while its receiver
/// panicked could not even record the resulting transient failure: the write
/// was refused with "lease expired or was fenced" when nothing had been
/// fenced, the retry backoff was never applied, and a clean retryable outcome
/// was escalated into a job-level state error.
///
/// A write made **before** transport is different. The fence proves nobody
/// else held the batch when the check ran, but that proof expires with the
/// transaction: `validate_dispatch` commits and only then does the receiver
/// send, and an expired lease that was still unclaimed at validation is
/// claimable by another worker in that gap, so both would send. The
/// pre-transport gates therefore also require the lease to be live —
/// `lease_until_ms > now` — which is the promise that no other worker can
/// claim until the send is past the point of `claim_batch` letting them.
///
/// Renewal is [`Owned`](LeaseCheck::Owned) on purpose: a keepalive that was
/// blocked past the deadline finds its lease expired but, by the fence,
/// unclaimed, and renewing it inside one write transaction makes it live
/// again before any other worker can act on the expiry. Refusing that would
/// turn a slow lock into a lost batch. Every caller runs the check inside the
/// same write transaction as the write it guards, which is what makes either
/// form a proof rather than a race.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LeaseCheck {
    /// Ownership only: the fence and worker still match. Enough for a write
    /// that reports an outcome already produced, and for renewal.
    Owned,
    /// Ownership and a deadline still in the future. Required before any
    /// step that commits and then hands the batch to transport.
    Live,
}

pub(super) fn check_lease(
    conn: &Connection,
    lease: &DeliveryLease,
    now_ms: i64,
    check: LeaseCheck,
) -> Result<()> {
    // A job blocked under this very lease is still this worker's to report
    // on: only a sibling batch of its own window can have blocked it, since
    // blocking a job releases its lease once no other batch is in flight. The
    // outcomes of the other batches it already sent are still recorded.
    let owned: bool = conn.query_row("SELECT EXISTS(SELECT 1 FROM delivery_jobs j JOIN delivery_batches b ON b.job_id=j.id WHERE j.id=? AND j.state IN ('active','blocked') AND j.worker_id=? AND j.fence=? AND b.id=? AND b.state='leased')",params![lease.job_id,lease.worker_id,lease.fence,lease.batch_id],|row| row.get(0))?;
    ensure!(owned, retry::LeaseFenced);
    if check == LeaseCheck::Live {
        let live: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM delivery_jobs WHERE id=? AND state='active' AND lease_until_ms>?)",
            params![lease.job_id, now_ms],
            |row| row.get(0),
        )?;
        ensure!(
            live,
            "delivery lease expired before dispatch; another worker may claim the batch"
        );
    }
    Ok(())
}
/// The job's oldest unresolved batch in `states`: the one covering the
/// earliest stretch of the feed.
fn pending_batch(
    conn: &Connection,
    id: &str,
    states: &str,
) -> Result<Option<(HistoryExportBatch, Option<PreparedPayload>, i64)>> {
    let value = conn.query_row(&format!("SELECT payload,prepared,journal_end FROM delivery_batches WHERE job_id=? AND state IN {states} AND held_source IS NULL ORDER BY journal_end,{CLAIM_SEQ},seq LIMIT 1"),[id],|row| Ok((row.get::<_,String>(0)?,row.get::<_,Option<String>>(1)?,row.get(2)?))).optional()?;
    value
        .map(|(payload, prepared, end)| {
            Ok((
                serde_json::from_str(&payload)?,
                prepared
                    .map(|value| serde_json::from_str(&value))
                    .transpose()?,
                end,
            ))
        })
        .transpose()
}

pub(super) struct BatchProgress {
    pub(super) accepted: Vec<String>,
    pub(super) suppressed: Vec<String>,
    pub(super) rejected: Vec<String>,
    pub(super) isolation_frontier: Vec<IsolationTask>,
}
impl BatchProgress {
    /// A build predating `isolation_frontier` can advance one of its revisions
    /// without updating the frontier. Preserve that confirmed outcome, remove
    /// the stale overlap, and re-test any remainder whose rejected-subset proof
    /// no longer describes the exact same records.
    fn reconcile_legacy_writer(&mut self) -> bool {
        let resolved: HashSet<_> = self
            .accepted
            .iter()
            .chain(&self.suppressed)
            .chain(&self.rejected)
            .map(String::as_str)
            .collect();
        let mut changed = false;
        self.isolation_frontier.retain_mut(|task| {
            let before = task.revision_ids.len();
            task.revision_ids
                .retain(|revision| !resolved.contains(revision.as_str()));
            if task.revision_ids.len() != before {
                task.rejected = false;
                changed = true;
            }
            !task.revision_ids.is_empty()
        });
        changed
    }
}

pub(super) fn batch_progress(conn: &Connection, batch_id: &str) -> Result<BatchProgress> {
    let (accepted, suppressed, rejected, frontier): (String, String, String, String) = conn.query_row(
        "SELECT accepted_revision_ids,suppressed_revision_ids,rejected_revision_ids,isolation_frontier FROM delivery_batches WHERE id=?",
        [batch_id],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
    )?;
    Ok(BatchProgress {
        accepted: serde_json::from_str(&accepted)?,
        suppressed: serde_json::from_str(&suppressed)?,
        rejected: serde_json::from_str(&rejected)?,
        isolation_frontier: serde_json::from_str(&frontier)?,
    })
}

/// Claims an already persisted batch. Lease expiry permits redelivery with the
/// same batch ID and body. No database transaction remains open during I/O.
/// Claim the pending batch, dating the lease from *inside* the write
/// transaction.
///
/// `clock` is read after the lock is acquired. A claim can wait in the native
/// boundary's blocking queue, on opening the database, or on SQLite's write
/// lock, and a deadline computed from a timestamp taken before that wait is
/// short by exactly the wait: for any wait longer than the lease it is
/// already in the past when it commits. The claim then reports success, the
/// pre-transport liveness checks refuse the lease, and another worker
/// reclaims the batch at once — a lease that was never usable, handed out as
/// though it were.
pub fn claim_batch(
    conn: &Connection,
    job_id: &str,
    worker_id: &str,
    lease_ms: i64,
    clock: &dyn Fn() -> i64,
) -> Result<Option<ClaimedBatch>> {
    ensure!(identifier(worker_id), "invalid delivery worker id");
    ensure!(
        (1..=86_400_000).contains(&lease_ms),
        "invalid delivery lease duration"
    );
    let tx = write_transaction(conn)?;
    let now_ms = clock();
    ensure!(now_ms >= 0, "invalid delivery clock");
    let expires_at_ms = now_ms
        .checked_add(lease_ms)
        .context("delivery clock overflow")?;
    let job = job(&tx, job_id)?;
    if job.state != "active" {
        return Ok(None);
    }
    let unavailable: bool = tx.query_row(
        "SELECT next_attempt_ms>? OR COALESCE(lease_until_ms>?,0) FROM delivery_jobs WHERE id=?",
        params![now_ms, now_ms, job_id],
        |row| row.get(0),
    )?;
    if unavailable {
        return Ok(None);
    }
    let Some((batch, prepared, end)) = pending_batch(&tx, job_id, UNRESOLVED)? else {
        return Ok(None);
    };
    // Nobody holds the job, so a batch still marked leased was left by an
    // attempt that ended without recording it: it is pending again.
    tx.execute(
        "UPDATE delivery_batches SET state='pending' WHERE job_id=? AND state='leased' AND id<>?",
        params![job_id, batch.batch_id],
    )?;
    let (batch, prepared) = match consented(&tx, &job, batch, prepared, end, now_ms)? {
        Consented::Unchanged(batch, prepared) => (batch, prepared),
        consented => {
            tx.execute("UPDATE delivery_jobs SET fence=fence+1,worker_id=NULL,lease_until_ms=NULL WHERE id=?",[job_id])?;
            match consented {
                Consented::Narrowed(batch) => (batch, None),
                _ => {
                    tx.commit()?;
                    return Ok(None);
                }
            }
        }
    };
    tx.execute("UPDATE delivery_jobs SET fence=fence+1,worker_id=?,lease_until_ms=?,last_attempt_ms=?,attempts=attempts+1,attempt_outcome=0 WHERE id=?",params![worker_id,expires_at_ms,now_ms,job_id])?;
    let fence = tx.query_row(
        "SELECT fence FROM delivery_jobs WHERE id=?",
        [job_id],
        |row| row.get(0),
    )?;
    let lease = DeliveryLease {
        job_id: job_id.into(),
        batch_id: batch.batch_id.clone(),
        worker_id: worker_id.into(),
        fence,
        expires_at_ms,
    };
    let claimed = lease_claimed(&tx, lease, batch, prepared)?;
    tx.commit()?;
    Ok(Some(claimed))
}

/// Unresolved batch states.
pub(super) const UNRESOLVED: &str = "('pending','leased','retry_wait','blocked')";
/// A batch's place in claim order within its feed end: its `seq`, or for a
/// batch that replaces another (a consent-narrowed remainder or a conflict
/// recovery child) the place of the batch it replaces. Batches are claimed
/// in `(journal_end, CLAIM_SEQ, seq)` order.
pub(super) const CLAIM_SEQ: &str = "COALESCE(claim_seq,seq)";

/// Give batch `id`, which replaces `parent` and holds what is left of its
/// records, `parent`'s place in claim order.
pub(super) fn take_claim_place(conn: &Connection, id: &str, parent: &str) -> Result<()> {
    conn.execute(
        &format!("UPDATE delivery_batches SET claim_seq=(SELECT {CLAIM_SEQ} FROM delivery_batches WHERE id=?2) WHERE id=?1"),
        params![id, parent],
    )?;
    Ok(())
}

/// What consent left of a batch about to be claimed.
enum Consented {
    /// Every record is still admitted.
    Unchanged(HistoryExportBatch, Option<PreparedPayload>),
    /// Some records were withdrawn: the rest goes out as a new batch.
    Narrowed(HistoryExportBatch),
    /// No record is admitted any more.
    Withdrawn,
}

/// Recheck consent for a batch about to be claimed. A payload never changes
/// beneath an idempotency key that may have been used, so a batch that lost
/// records is suppressed and what remains is persisted as a new batch with
/// the same feed end.
fn consented(
    tx: &Connection,
    job: &Job,
    mut batch: HistoryExportBatch,
    prepared: Option<PreparedPayload>,
    end: i64,
    now_ms: i64,
) -> Result<Consented> {
    let mut allowed = Vec::new();
    let mut consent = Consent::new(tx, &job.id, &job.config.selection)?;
    for record in &batch.records {
        if consent.admits(&RecordScope::of(record))? {
            allowed.push(record.clone());
        }
    }
    drop(consent);
    let removed = batch.records.len() - allowed.len();
    if removed == 0 {
        return Ok(Consented::Unchanged(batch, prepared));
    }
    tx.execute(
        "UPDATE delivery_batches SET state='suppressed',payload=NULL,prepared=NULL WHERE id=?",
        [&batch.batch_id],
    )?;
    tx.execute(
        "UPDATE delivery_jobs SET suppressed_records=suppressed_records+? WHERE id=?",
        params![removed as i64, job.id],
    )?;
    if allowed.is_empty() {
        return Ok(Consented::Withdrawn);
    }
    let parent = std::mem::replace(
        &mut batch.batch_id,
        tx.query_row("SELECT lower(hex(randomblob(16)))", [], |row| row.get(0))?,
    );
    batch.records = allowed;
    insert_batch(tx, &batch, end, now_ms)?;
    take_claim_place(tx, &batch.batch_id, &parent)?;
    Ok(Consented::Narrowed(batch))
}

/// Mark a batch leased under `lease` and read back its isolation progress.
fn lease_claimed(
    tx: &Connection,
    lease: DeliveryLease,
    batch: HistoryExportBatch,
    prepared: Option<PreparedPayload>,
) -> Result<ClaimedBatch> {
    tx.execute(
        "UPDATE delivery_batches SET state='leased' WHERE id=?",
        [&batch.batch_id],
    )?;
    let mut progress = batch_progress(tx, &batch.batch_id)?;
    let upload_key = retry::upload_key(tx, &batch.batch_id)?;
    if progress.reconcile_legacy_writer() {
        tx.execute(
            "UPDATE delivery_batches SET isolation_frontier=? WHERE id=?",
            params![
                serde_json::to_string(&progress.isolation_frontier)?,
                &batch.batch_id
            ],
        )?;
    }
    Ok(ClaimedBatch {
        lease,
        batch,
        prepared,
        accepted_revision_ids: progress.accepted,
        suppressed_revision_ids: progress.suppressed,
        rejected_revision_ids: progress.rejected,
        isolation_frontier: progress.isolation_frontier,
        upload_key,
    })
}

/// What [`claim_next`] found.
#[derive(Debug)]
pub(crate) enum NextClaim {
    /// The next batch, leased under the same job lease.
    Claimed(Box<ClaimedBatch>),
    /// The lease is still held and current, but no batch waits to be claimed.
    Empty,
    /// The worker no longer holds the job, or the job may not be attempted
    /// now: it was fenced, paused, blocked or set to wait out a retry.
    Lost,
}

/// Claim the job's next pending batch under a job lease the worker already
/// holds, which `held` names (its batch is any one claimed under it), without
/// taking the lease again: the batches of one window share a fence. The lease
/// must be live and the job due, so a failure recorded in the window, which
/// sets a retry deadline, stops further claims until that deadline. A batch
/// waiting out a retry is claimed only once that deadline has passed.
pub(crate) fn claim_next(
    conn: &Connection,
    held: &DeliveryLease,
    clock: &dyn Fn() -> i64,
) -> Result<NextClaim> {
    let tx = write_transaction(conn)?;
    let now_ms = clock();
    let expires_at_ms: Option<i64> = tx
        .query_row(
            "SELECT lease_until_ms FROM delivery_jobs WHERE id=? AND state='active' AND worker_id=? AND fence=? AND lease_until_ms>? AND next_attempt_ms<=?",
            params![held.job_id, held.worker_id, held.fence, now_ms, now_ms],
            |row| row.get(0),
        )
        .optional()?;
    let Some(expires_at_ms) = expires_at_ms else {
        return Ok(NextClaim::Lost);
    };
    let job = job(&tx, &held.job_id)?;
    loop {
        let Some((batch, prepared, end)) =
            pending_batch(&tx, &held.job_id, "('pending','retry_wait')")?
        else {
            tx.commit()?;
            return Ok(NextClaim::Empty);
        };
        let (batch, prepared) = match consented(&tx, &job, batch, prepared, end, now_ms)? {
            Consented::Unchanged(batch, prepared) => (batch, prepared),
            Consented::Narrowed(batch) => (batch, None),
            Consented::Withdrawn => continue,
        };
        tx.execute(
            "UPDATE delivery_jobs SET last_attempt_ms=? WHERE id=?",
            params![now_ms, held.job_id],
        )?;
        let lease = DeliveryLease {
            batch_id: batch.batch_id.clone(),
            expires_at_ms,
            ..held.clone()
        };
        let claimed = lease_claimed(&tx, lease, batch, prepared)?;
        tx.commit()?;
        return Ok(NextClaim::Claimed(Box::new(claimed)));
    }
}

/// Extend a job lease for every batch claimed under it, as [`renew_lease`]
/// does for one: the batch named in `lease` may already have resolved while
/// its siblings are still in flight. Ownership is the job's fence and worker.
pub(crate) fn renew_window(
    conn: &Connection,
    lease: &DeliveryLease,
    lease_ms: i64,
    clock: &dyn Fn() -> i64,
) -> Result<DeliveryLease> {
    ensure!(
        (1..=86_400_000).contains(&lease_ms),
        "invalid lease duration"
    );
    let tx = write_transaction(conn)?;
    let now_ms = clock();
    let expires_at_ms = now_ms
        .checked_add(lease_ms)
        .context("delivery clock overflow")?;
    let renewed = tx.execute(
        "UPDATE delivery_jobs SET lease_until_ms=? WHERE id=? AND state IN ('active','blocked') AND worker_id=? AND fence=?",
        params![expires_at_ms, lease.job_id, lease.worker_id, lease.fence],
    )?;
    ensure!(renewed == 1, "delivery lease was fenced by another worker");
    tx.commit()?;
    Ok(DeliveryLease {
        expires_at_ms,
        ..lease.clone()
    })
}

/// End one claim of a job lease: the lease itself is released, and the job
/// fenced, once no other batch claimed under it is still in flight.
pub(super) fn end_claim(conn: &Connection, lease: &DeliveryLease) -> Result<bool> {
    let siblings: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM delivery_batches WHERE job_id=? AND id<>? AND state='leased')",
        params![lease.job_id, lease.batch_id],
        |row| row.get(0),
    )?;
    if !siblings {
        conn.execute(
            "UPDATE delivery_jobs SET fence=fence+1,worker_id=NULL,lease_until_ms=NULL WHERE id=?",
            [&lease.job_id],
        )?;
    }
    Ok(!siblings)
}

/// Return a host-interrupted attempt to pending without treating shutdown as a
/// receiver failure. Keep its immutable payload for idempotent redelivery and
/// undo only this claim's contribution to the retry counter. Ownership is
/// checked inside the write transaction so an old worker cannot release a new
/// worker's claim or reverse a concurrent pause/exclusion.
pub(super) fn release_stopped_claim(
    conn: &Connection,
    lease: &DeliveryLease,
    clock: &dyn Fn() -> i64,
) -> Result<()> {
    let tx = write_transaction(conn)?;
    check_lease(&tx, lease, clock(), LeaseCheck::Owned)?;
    tx.execute(
        "UPDATE delivery_batches SET state='pending' WHERE id=?",
        [&lease.batch_id],
    )?;
    // The last claim of a window to stop undoes the window's attempt, unless
    // a sibling failed in it and its backoff stands.
    if end_claim(&tx, lease)? {
        tx.execute(&format!("UPDATE delivery_jobs SET attempts=CASE WHEN {FAILED_IN_WINDOW} THEN attempts ELSE MAX(attempts-1,0) END,next_attempt_ms=CASE WHEN {FAILED_IN_WINDOW} THEN next_attempt_ms ELSE 0 END,receiver_retry_after_ms=CASE WHEN {FAILED_IN_WINDOW} THEN receiver_retry_after_ms ELSE 0 END WHERE id=?1"), [&lease.job_id])?;
    }
    tx.commit()?;
    Ok(())
}

/// Extend a claim, dating the extension from *inside* the write transaction.
///
/// `clock` is read after the lock is acquired, not before the call. Acquiring
/// the write lock can block for as long as the connection's busy policy
/// allows, and a timestamp taken beforehand is stale by exactly that much: the
/// renewal would then commit `stale_now + lease_ms`, which for any wait longer
/// than the lease is a deadline already in the past. The call returns `Ok`, the
/// keepalive records a renewed lease it does not have, and another worker is
/// free to reclaim and dispatch the same batch while this one is still
/// sending. Reading the clock after the lock makes the extension mean what it
/// says.
pub fn renew_lease(
    conn: &Connection,
    lease: &DeliveryLease,
    lease_ms: i64,
    clock: &dyn Fn() -> i64,
) -> Result<DeliveryLease> {
    ensure!(
        (1..=86_400_000).contains(&lease_ms),
        "invalid lease duration"
    );
    let tx = write_transaction(conn)?;
    let now_ms = clock();
    let expires_at_ms = now_ms
        .checked_add(lease_ms)
        .context("delivery clock overflow")?;
    check_lease(&tx, lease, now_ms, LeaseCheck::Owned)?;
    tx.execute(
        "UPDATE delivery_jobs SET lease_until_ms=? WHERE id=?",
        params![expires_at_ms, lease.job_id],
    )?;
    tx.commit()?;
    Ok(DeliveryLease {
        expires_at_ms,
        ..lease.clone()
    })
}
