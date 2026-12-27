//! Recording receiver acknowledgments and retryable or permanent failures.
use super::*;

fn isolation_frontier_ids(
    frontier: &[IsolationTask],
    expected: &HashSet<String>,
) -> Result<HashSet<String>> {
    let mut ids = HashSet::new();
    for task in frontier {
        ensure!(!task.revision_ids.is_empty(), "empty isolation task");
        for revision in &task.revision_ids {
            ensure!(
                expected.contains(revision) && ids.insert(revision.clone()),
                "invalid isolation task revision"
            );
        }
    }
    Ok(ids)
}

struct AcknowledgedRevisions {
    accepted: HashSet<String>,
    unsupported: HashSet<String>,
    suppressed: HashSet<String>,
    rejected: HashSet<String>,
    frontier: HashSet<String>,
}

impl AcknowledgedRevisions {
    fn validate(ack: &DeliveryAcknowledgment, expected: &HashSet<String>) -> Result<Self> {
        let accepted: HashSet<String> = ack.accepted_revision_ids.iter().cloned().collect();
        let unsupported: HashSet<String> = ack.unsupported_revision_ids.iter().cloned().collect();
        let suppressed: HashSet<String> = ack.suppressed_revision_ids.iter().cloned().collect();
        let rejected: HashSet<String> = ack.rejected_revision_ids.iter().cloned().collect();
        let frontier = isolation_frontier_ids(&ack.isolation_frontier, expected)?;
        ensure!(
            accepted.len() == ack.accepted_revision_ids.len()
                && unsupported.len() == ack.unsupported_revision_ids.len()
                && suppressed.len() == ack.suppressed_revision_ids.len()
                && rejected.len() == ack.rejected_revision_ids.len(),
            "duplicate acknowledgment revision"
        );
        ensure!(
            accepted.is_subset(expected)
                && unsupported.is_subset(expected)
                && suppressed.is_subset(expected)
                && rejected.is_subset(expected)
                && accepted.is_disjoint(&unsupported),
            "invalid acknowledgment revision"
        );
        ensure!(
            accepted.is_disjoint(&suppressed)
                && unsupported.is_disjoint(&suppressed)
                && accepted.is_disjoint(&rejected)
                && unsupported.is_disjoint(&rejected)
                && suppressed.is_disjoint(&rejected),
            "invalid acknowledgment revision"
        );
        ensure!(
            frontier.is_disjoint(&accepted)
                && frontier.is_disjoint(&unsupported)
                && frontier.is_disjoint(&suppressed)
                && frontier.is_disjoint(&rejected),
            "isolation task overlaps acknowledged revision"
        );
        Ok(Self {
            accepted,
            unsupported,
            suppressed,
            rejected,
            frontier,
        })
    }
}

/// Validate an acknowledgment against every exact revision in this batch.
/// Partial acceptance keeps the entire immutable batch retryable; the receiver
/// must deduplicate accepted revisions. Unsupported records block the job.
/// Only records independently isolated by the adapter may be suppressed.
/// Async receipt-only acceptance must be polled by the adapter until durable;
/// it is intentionally not representable as a successful acknowledgment here.
pub fn acknowledge(
    conn: &Connection,
    lease: &DeliveryLease,
    ack: &DeliveryAcknowledgment,
    clock: &dyn Fn() -> i64,
) -> Result<DeliveryStatus> {
    settle(conn, lease, ack, clock)?;
    status(conn, &lease.job_id)
}

/// What recording an acknowledgment did to its batch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Settled {
    /// Every revision of the batch is accounted for: it left the queue.
    pub complete: bool,
    /// Revisions the receiver has accepted from this batch, over all attempts.
    pub accepted: usize,
    /// When the batch was prepared, in epoch milliseconds.
    pub created_ms: i64,
}

/// [`acknowledge`] without reading the job's status afterwards, which scans
/// the change feed: the worker records every batch through this.
pub(crate) fn settle(
    conn: &Connection,
    lease: &DeliveryLease,
    ack: &DeliveryAcknowledgment,
    clock: &dyn Fn() -> i64,
) -> Result<Settled> {
    let tx = write_transaction(conn)?;
    let now_ms = clock();
    check_lease(&tx, lease, now_ms, LeaseCheck::Owned)?;
    ensure!(
        ack.batch_id == lease.batch_id,
        "acknowledgment batch mismatch"
    );
    let (batch, created_ms, end) = read_batch(&tx, lease)?;
    let expected: HashSet<String> = batch
        .records
        .iter()
        .map(|r| r.revision_id.clone())
        .collect();
    let AcknowledgedRevisions {
        accepted,
        unsupported,
        suppressed,
        rejected,
        frontier,
    } = AcknowledgedRevisions::validate(ack, &expected)?;
    let stored = batch_progress(&tx, &lease.batch_id)?;
    let mut all_accepted: HashSet<String> = stored.accepted.into_iter().collect();
    let mut all_suppressed: HashSet<String> = stored.suppressed.into_iter().collect();
    let mut all_rejected: HashSet<String> = stored.rejected.into_iter().collect();
    let stored_frontier_ids = isolation_frontier_ids(&stored.isolation_frontier, &expected)?;
    ensure!(
        all_accepted.is_subset(&expected)
            && all_suppressed.is_subset(&expected)
            && all_rejected.is_subset(&expected)
            && all_accepted.is_disjoint(&all_suppressed)
            && all_accepted.is_disjoint(&all_rejected)
            && all_suppressed.is_disjoint(&all_rejected)
            && stored_frontier_ids.is_disjoint(&all_accepted)
            && stored_frontier_ids.is_disjoint(&all_suppressed)
            && stored_frontier_ids.is_disjoint(&all_rejected)
            && accepted.is_disjoint(&all_suppressed)
            && suppressed.is_disjoint(&all_accepted),
        "invalid stored acknowledgment revision"
    );
    all_accepted.extend(accepted.iter().cloned());
    all_suppressed.extend(suppressed.iter().cloned());
    // Once an accepted sibling exists, the adapter promotes its provisional
    // singleton rejections to suppressions. Permit that one-way transition.
    all_rejected.retain(|revision| !all_suppressed.contains(revision));
    all_rejected.extend(rejected.iter().cloned());
    ensure!(
        all_accepted.is_disjoint(&all_rejected) && all_suppressed.is_disjoint(&all_rejected),
        "invalid stored acknowledgment revision"
    );
    let resolved: HashSet<String> = accepted
        .iter()
        .chain(&unsupported)
        .chain(&suppressed)
        .chain(&rejected)
        .cloned()
        .collect();
    let retained_or_resolved: HashSet<String> = frontier.union(&resolved).cloned().collect();
    ensure!(
        stored_frontier_ids.is_subset(&retained_or_resolved),
        "isolation progress was discarded"
    );
    let accounted: HashSet<String> = all_accepted.union(&all_suppressed).cloned().collect();
    let ordered_accepted = batch
        .records
        .iter()
        .filter(|record| all_accepted.contains(&record.revision_id))
        .map(|record| record.revision_id.clone())
        .collect::<Vec<_>>();
    let ordered_suppressed = batch
        .records
        .iter()
        .filter(|record| all_suppressed.contains(&record.revision_id))
        .map(|record| record.revision_id.clone())
        .collect::<Vec<_>>();
    let ordered_rejected = batch
        .records
        .iter()
        .filter(|record| all_rejected.contains(&record.revision_id))
        .map(|record| record.revision_id.clone())
        .collect::<Vec<_>>();
    if !unsupported.is_empty() {
        apply_failure(
            &tx,
            lease,
            DeliveryFailure::UnsupportedEvidence,
            FailureWait::Backoff,
            now_ms,
        )?;
    } else if accounted != expected {
        tx.execute(
            "UPDATE delivery_batches SET accepted_revision_ids=?,suppressed_revision_ids=?,rejected_revision_ids=?,isolation_frontier=?,accepted_records=? WHERE id=?",
            params![serde_json::to_string(&ordered_accepted)?,serde_json::to_string(&ordered_suppressed)?,serde_json::to_string(&ordered_rejected)?,serde_json::to_string(&ack.isolation_frontier)?,ordered_accepted.len() as i64,&lease.batch_id],
        )?;
        apply_failure(
            &tx,
            lease,
            DeliveryFailure::Transient,
            FailureWait::Backoff,
            now_ms,
        )?;
    } else {
        ensure!(
            frontier.is_empty(),
            "completed batch retains isolation work"
        );
        record_complete(
            &tx,
            lease,
            ack.acceptance_level,
            ordered_accepted.len(),
            ordered_suppressed.len(),
            end,
            now_ms,
        )?;
    }
    let complete = unsupported.is_empty() && accounted == expected;
    if !complete {
        tx.execute(
            "UPDATE delivery_batches SET accepted_records=MAX(accepted_records,?) WHERE id=?",
            params![ordered_accepted.len() as i64, lease.batch_id],
        )?;
    }
    tx.commit()?;
    Ok(Settled {
        complete,
        accepted: ordered_accepted.len(),
        created_ms,
    })
}

fn read_batch(conn: &Connection, lease: &DeliveryLease) -> Result<(StoredBatch, i64, i64)> {
    let (payload, prepared, created_ms, end): (String, bool, i64, i64) = conn
        .query_row("SELECT payload,prepared IS NOT NULL,created_ms,journal_end FROM delivery_batches WHERE id=? AND job_id=? AND state IN ('pending','leased','retry_wait','blocked')", params![lease.batch_id, lease.job_id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))
        .optional()?
        .context("delivery batch missing")?;
    let batch: StoredBatch = serde_json::from_str(&payload)?;
    ensure!(
        prepared,
        "destination payload must be persisted before acknowledgment"
    );
    Ok((batch, created_ms, end))
}

fn record_complete(
    conn: &Connection,
    lease: &DeliveryLease,
    level: AcceptanceLevel,
    accepted: usize,
    suppressed: usize,
    end: i64,
    now_ms: i64,
) -> Result<()> {
    conn.execute("UPDATE delivery_batches SET state='acknowledged',accepted_records=?,payload=NULL,prepared=NULL,accepted_revision_ids='[]',suppressed_revision_ids='[]',rejected_revision_ids='[]',isolation_frontier='[]',upload_key=NULL WHERE id=?",params![accepted as i64,&lease.batch_id])?;
    // The acknowledged position follows acknowledged batches only as far
    // as the first one still unresolved: a batch acknowledged beyond a
    // failed one is kept as delivered, and counts once the gap before it
    // is acknowledged too. A sibling's failure in the same window keeps
    // its backoff and verdict, and so does an older batch still in
    // flight, which may yet fail.
    let stands = backoff_stands("?6", "?7");
    conn.execute(&format!("UPDATE delivery_jobs SET acknowledged_cursor=MAX(acknowledged_cursor,COALESCE((SELECT MAX(journal_end) FROM delivery_batches WHERE job_id=?1 AND state='acknowledged' AND journal_end<COALESCE((SELECT MIN(journal_end) FROM delivery_batches WHERE job_id=?1 AND state IN {UNRESOLVED}),9223372036854775807)),0)),last_acknowledged_ms=?2,acceptance_level=?3,acknowledged_records=acknowledged_records+?4,suppressed_records=suppressed_records+?5,skipped_records=skipped_records+?5,attempts=CASE WHEN {stands} THEN attempts ELSE 0 END,attempt_outcome=CASE WHEN {stands} THEN attempt_outcome ELSE 1 END,next_attempt_ms=CASE WHEN {stands} THEN next_attempt_ms ELSE 0 END,receiver_retry_after_ms=CASE WHEN {stands} THEN receiver_retry_after_ms ELSE 0 END,failure=CASE WHEN {stands} THEN failure ELSE NULL END WHERE id=?1"),params![lease.job_id,now_ms,level.name(),accepted as i64,suppressed as i64,end,&lease.batch_id])?;
    end_claim(conn, lease)?;
    Ok(())
}

pub(super) fn apply_failure(
    conn: &Connection,
    lease: &DeliveryLease,
    failure: DeliveryFailure,
    wait: FailureWait,
    now_ms: i64,
) -> Result<()> {
    let attempts = retry::attempts_for_outcome(conn, lease, wait)?;
    // Retry-After is the receiver's minimum delay, not permission to shorten
    // a longer client backoff after sustained failures.
    // A local wait is not marked as the receiver's, so Retry still wakes
    // it; like a client backoff it never shortens a standing deadline, so
    // a sibling's longer wait stays.
    let next = wait.deadline(failure, attempts, &lease.batch_id, now_ms);
    let retryable = failure.retryable();
    // Receiver waits include the client backoff; concurrent receiver waits keep
    // the later deadline. A sibling's client backoff can extend a receiver
    // minimum but cannot shorten it. Restarts and Retry preserve that deadline,
    // while a rolled-back older build changing the deadline invalidates it.
    conn.execute("UPDATE delivery_jobs SET state=CASE WHEN ?1 AND state<>'blocked' THEN 'active' ELSE 'blocked' END,failure=CASE WHEN state='blocked' AND failure IS NOT NULL THEN failure WHEN failure='rate_limited' AND ?2='transient' AND next_attempt_ms>?5 THEN failure ELSE ?2 END,next_attempt_ms=MAX(next_attempt_ms,?3),receiver_retry_after_ms=CASE WHEN ?6 OR (receiver_retry_after_ms=next_attempt_ms AND next_attempt_ms>?5) THEN MAX(next_attempt_ms,?3) ELSE 0 END WHERE id=?4",params![retryable,failure.code(),next,lease.job_id,now_ms,wait.receiver_directed()])?;
    conn.execute(
        "UPDATE delivery_batches SET state=? WHERE id=?",
        params![
            if retryable { "retry_wait" } else { "blocked" },
            lease.batch_id
        ],
    )?;
    end_claim(conn, lease)?;
    Ok(())
}
