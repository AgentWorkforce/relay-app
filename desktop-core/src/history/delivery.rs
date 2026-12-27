//! Probe-owned upload jobs and durable delivery state.
//!
//! Records come from `ai-hist`'s change feed. A job's position is a feed
//! revision: an all-sources job drains every change of its kinds from the
//! feed's start, which is its bootstrap, and then follows the feed from where
//! it stopped. A selected-sessions job follows the feed for its members only,
//! and each member added to it is backfilled with a drain of that session from
//! the feed's start to the head at the time it was added. Nothing is copied
//! out of the evidence tables until a batch is prepared from them.
//!
//! A job's unresolved batches are immutable; their records and optional
//! destination bodies survive crashes. A worker delivering one batch at a time
//! keeps at most one; a pipelined worker keeps up to its window, each covering
//! the next stretch of the feed, and claims them oldest first under one job
//! lease. The job's acknowledged position only moves through a contiguous run
//! of acknowledged batches, so a batch that failed holds it back while later
//! ones that were acknowledged stay delivered. Batches are claimed by their
//! feed end (`journal_end`), then by preparation order; a session job's backfill batches share one
//! end, and the position passes an end only once every batch ending there has
//! resolved. Acknowledgment requires every revision
//! and a durable remote acceptance level. Delivery is at least once; receiver
//! idempotency and stale-revision rejection are necessary to prevent duplicate
//! effects after uncertain outcomes. Consent — the job's kinds, its members
//! and `delivery_exclusions` — is checked when a batch is prepared and again
//! when it is claimed and dispatched. Deletes are sent as tombstones. Pausing
//! preserves the job's position; cancellation is an explicit discard.
//!
//! A record's revision is the feed revision plus this origin's
//! `revision_base`, which keeps every revision above the highest this origin
//! has sent, including across a replaced database.

mod batch;
mod claim;
mod jobs;
mod payload;
mod protocol;
mod settlement;

pub use batch::{prepare_batch, PreparationFailed};
#[cfg(test)]
pub(crate) use batch::prepare_batch_from;
use batch::{
    bootstrap_complete, cut_leaves, cut_text, cuttable, insert_batch, mark_truncated, prepare,
    push_record, serialized_len, without_whitespace, Admitted,
};
pub use claim::{claim_batch, renew_lease};
pub(crate) use claim::{claim_next, renew_window, NextClaim};
use claim::{
    batch_progress, check_lease, end_claim, release_stopped_claim, take_claim_place, BatchProgress,
    LeaseCheck, CLAIM_SEQ, UNRESOLVED,
};
pub use jobs::{
    cancel_job, create_job, job_check, job_state, list_jobs, pause_job, resume_job, JobCheck,
};
pub(crate) use jobs::{job_ids, schedule};
use jobs::{create_job_inner, identifier, job, stored_config, Job};
pub use payload::{store_prepared_payload, validate_dispatch, PreparedPayload, THIS_BUILD};
pub(crate) use payload::{store_payload, RetainedPayload};
use payload::{pending_scope, RecordScope, StoredBatch, StoredRecord};
pub use protocol::{
    ClaimedBatch, ConflictRecord, ConflictRecovery, DeliveryAcknowledgment, DeliveryFailure,
    DeliveryJobConfig, DeliveryLease, ExportSelection, HistoryExportBatch, HistoryExportRecord,
    IsolationTask, PrepareResult, SessionIdentity, EXPORT_SCHEMA_VERSION, RETIRED_KINDS,
    SUPPORTED_KINDS,
};
pub(crate) use protocol::ConflictRecoveryError;
pub use settlement::acknowledge;
pub(crate) use settlement::{settle, Settled};
use settlement::apply_failure;

mod census;
mod counters;
pub use census::{
    catalog_changed, counts as session_counts, refresh as refresh_session_census,
    selectable as is_selectable, selectable_session_identities, CensusRefresh, SessionCounts,
};
mod consent;
mod database;
use consent::Consent;
mod exclusions;
pub(crate) mod sidecar;
pub use counters::reconcile as reconcile_status_counters;
pub(crate) use database::DatabaseIdentity;
#[cfg(test)]
use database::DATABASE_OPENS;
use database::{create_parent, open_connection};
pub use database::{
    ensure_current, is_upgrade_pending, open_control_db, open_db, open_db_readonly,
    open_for_capture, upload_queue_path, UpgradePending,
};
pub use exclusions::{
    is_explicitly_excluded, is_shareable, set_policy_excluded, set_session_excluded,
    user_exclusions,
};
pub use pending::read as pending_sessions;
mod feed;
mod limits;
#[cfg(test)]
use limits::*;
pub use limits::{
    DeliveryLimits, PublishedLimits, BOOTSTRAP_BATCH_BYTES, BOOTSTRAP_BATCH_RECORDS,
    DEFAULT_BATCH_RECORDS, MAX_PUBLISHED_BATCH_RECORDS,
};
mod acceptance;
pub use acceptance::AcceptanceLevel;
mod held;
mod hold;
pub mod live_lane;
mod unresolved;
pub(crate) use held::hold_sessions;
pub use held::{held_sessions, origin_id, relabel_held, release_held};
pub use hold::{held_for_session, waiting_until, window_ended};
pub(crate) use hold::{prepare_batch_scrubbed, prepare_batch_with, Intake};
mod pending;
mod policy;
pub use policy::revision as policy_revision;
mod schema;
mod sessions;
mod status;
pub use crate::history::acquisition::HeldSession;
use feed::record_from_change;
pub use feed::{SessionStates, StatusCache, UploadPositions};
pub use sessions::{
    adopt_session_job, create_session_job, delegating_session, include_job_session, is_session_job,
    job_delegated_sessions, job_selected_sessions, job_session_included, job_sessions,
    native_grok_subagent, set_job_session, sync_delegated_members,
};
pub use status::{delete_waiting, progress_status, status, DeliveryStatus};

mod filling;
mod retry;
pub mod worker;
use crate::history::scrub::ScrubEngine;
use anyhow::{ensure, Context, Result};
use filling::{Filling, Offered};
pub use retry::{
    clamp_retry_wait, record_failure, retry_job, retry_job_for_build, retry_requested,
    StoredUpload, RATE_LIMITED_BACKOFF_CEILING_MS, TRANSIENT_BACKOFF_CEILING_MS,
};
pub(crate) use retry::{record_failure_after, FailureWait};
use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};

// The stall rules are pure and the relay core reads them without the
// history feature; they live in `crate::history::delivery_status`.
pub use crate::history::delivery_status::{
    delivery_is_stalled, retry_failure_is_sustained, SUSTAINED_FAILURE_ATTEMPTS,
    SUSTAINED_FAILURE_MS,
};
fn write_transaction(conn: &Connection) -> Result<Transaction<'_>> {
    ensure!(
        conn.is_autocommit(),
        "delivery operations require their own short transaction"
    );
    Ok(Transaction::new_unchecked(
        conn,
        TransactionBehavior::Immediate,
    )?)
}
fn hash(value: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(value.as_ref()))
}
fn excluded(
    conn: &Connection,
    selection: &ExportSelection,
    source: &str,
    session: Option<&str>,
) -> Result<bool> {
    let Some(session_id) = session else {
        return Ok(!selection.sessionless);
    };
    if selection
        .excluded_sessions
        .iter()
        .any(|id| id.source == source && id.session_id == session_id)
    {
        return Ok(true);
    }
    Ok(!is_shareable(
        conn,
        &SessionIdentity {
            source: source.into(),
            session_id: session_id.into(),
        },
    )?)
}

/// A Claude session whose transcript is in a Claude Code config folder the
/// person stopped sharing (`relay::claude_dirs`) is never uploaded, whatever
/// the upload policy or selection says.
fn in_unshared_folder(conn: &Connection, source: &str, session_id: &str) -> Result<bool> {
    // A claude.ai cloud session has no folder: it follows its login's.
    if source != "claude" || agent_relay_node::relay::claude_dirs::is_cloud_session(session_id) {
        return Ok(source == "claude"
            && !agent_relay_node::relay::claude_dirs::cloud_sessions_shared_here());
    }
    let folders = agent_relay_node::relay::claude_dirs::unshared_folders();
    if folders.is_empty() {
        return Ok(false);
    }
    let raw_path: Option<String> = conn
        .prepare_cached("SELECT raw_path FROM sessions WHERE source = 'claude' AND session_id = ?")?
        .query_row([session_id], |row| row.get(0))
        .optional()?
        .flatten();
    // Fails closed: while any folder is unshared, a Claude session whose
    // transcript the catalog cannot place is not uploaded either.
    Ok(raw_path.is_none_or(|path| {
        agent_relay_node::relay::claude_dirs::in_folders(std::path::Path::new(&path), &folders)
    }))
}
fn selected(selection: &ExportSelection, kind: &str, source: &str, session: Option<&str>) -> bool {
    selection.kinds.iter().any(|value| value == kind)
        && (selection.all_sources
            || selection.sources.iter().any(|value| value == source)
            || selection
                .sessions
                .iter()
                .any(|id| id.source == source && Some(id.session_id.as_str()) == session))
}

fn set_session_excluded_in_transaction(
    conn: &Connection,
    session: &SessionIdentity,
    value: bool,
    fresh_session_job: Option<&str>,
) -> Result<()> {
    let current: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM delivery_exclusions WHERE source=? AND session_id=?)",
        params![session.source, session.session_id],
        |r| r.get(0),
    )?;
    if current == value {
        return Ok(());
    }
    if value {
        exclusions::exclude(conn, session)?;
        // Conflict archives retain exact submitted content for repair. Once a
        // session is excluded, drop any archive that could disclose it; the
        // active child is independently narrowed by the normal claim check.
        let mut statement =
            conn.prepare("SELECT parent_batch_id,job_id,payload FROM delivery_conflict_attempts")?;
        let archives = statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        drop(statement);
        for (parent_id, job_id, payload) in archives {
            let batch: StoredBatch = serde_json::from_str(&payload)?;
            let config = job(conn, &job_id)?.config;
            if !Consent::new(conn, &job_id, &config.selection)?.admits_all(&batch.records)? {
                conn.execute(
                    "DELETE FROM delivery_conflict_attempts WHERE parent_batch_id=?",
                    [&parent_id],
                )?;
                conn.execute(
                    "DELETE FROM delivery_quarantine WHERE parent_batch_id=?",
                    [&parent_id],
                )?;
            }
        }
    } else {
        if conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM delivery_exclusions WHERE source=? AND session_id=?)",
            params![session.source, session.session_id],
            |row| row.get::<_, bool>(0),
        )? {
            let mut statement = conn
                .prepare("SELECT id,config_json FROM delivery_jobs WHERE state <> 'cancelled'")?;
            let configs = statement.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?;
            for config in configs {
                let (id, config) = config?;
                // The caller establishes a fresh member cutoff in this same
                // transaction. Every other affected job must still be guarded.
                if fresh_session_job == Some(id.as_str()) {
                    continue;
                }
                let config = stored_config(&config)?;
                if is_session_job(conn,&id)? && !conn.query_row("SELECT EXISTS(SELECT 1 FROM delivery_session_members WHERE job_id=? AND source=? AND (session_id=? OR ?))",params![id,session.source,session.session_id,config.selection.kinds.iter().any(|k|k=="relationship")],|r|r.get::<_,bool>(0))? { continue; }
                let selection = &config.selection;
                // A child exclusion also suppresses relationship records selected
                // through a parent. Conservatively include same-source parent
                // selections even if that relationship has since been deleted.
                let affected = !selection.excluded_sessions.contains(session)
                    && (selection.all_sources
                        || selection.sources.contains(&session.source)
                        || selection.sessions.contains(session)
                        || (selection.kinds.iter().any(|kind| kind == "relationship")
                            && selection
                                .sessions
                                .iter()
                                .any(|parent| parent.source == session.source)));
                ensure!(!affected, "DELIVERY_GENERATION_REQUIRED: cancel affected delivery jobs before removing an exclusion, then create new jobs to backfill skipped history");
            }
        }
        conn.execute(
            "DELETE FROM delivery_exclusions WHERE source=? AND session_id=?",
            params![session.source, session.session_id],
        )?;
    }
    // Fence all active claims. A worker must re-claim and recheck before dispatch.
    conn.execute("UPDATE delivery_jobs SET fence=fence+1,worker_id=NULL,lease_until_ms=NULL WHERE state <> 'cancelled'", [])?;
    conn.execute(
        "UPDATE delivery_batches SET state='pending' WHERE state='leased'",
        [],
    )?;
    Ok(())
}

/// Cut the longest column of `payload` that can still be cut by at least
/// `excess` bytes, or as far as it goes, and mark the row truncated. A column
/// holding a JSON object or array stays valid JSON: its longest strings are
/// cut instead. Removing a character saves at least its UTF-8 length once
/// serialized, so cutting `excess` bytes of text saves at least `excess`
/// bytes of batch. Returns whether anything was cut; the caller measures the
/// batch again.
fn shorten(payload: &mut serde_json::Value, identity: &[serde_json::Value], excess: usize) -> bool {
    let Some(columns) = payload.as_object_mut() else {
        return false;
    };
    let mut candidates: Vec<(String, usize)> = columns
        .iter()
        .filter(|(name, value)| cuttable(name, value, identity))
        // Ranked by what the column costs in the batch, escaped as text, so
        // a field of quotes is cut before a slightly longer plain one.
        .map(|(name, value)| (name.clone(), value.to_string().len()))
        .collect();
    candidates.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    for (name, _) in candidates {
        let text = columns[&name].as_str().expect("a text column");
        let parsed = serde_json::from_str::<serde_json::Value>(text).ok();
        // A document first loses its insignificant whitespace, which changes
        // nothing it says: the batch is measured again before any content is
        // cut. The text no longer matches the stored bytes and hash, so the
        // row is still marked.
        if parsed.is_some() {
            let compact = without_whitespace(text);
            if compact.len() < text.len() {
                columns.insert(name, compact.into());
                mark_truncated(columns);
                return true;
            }
        }
        let shortened = match parsed {
            // A document stays valid JSON: its strings are cut, including a
            // top-level string, and it is serialized again.
            Some(mut document)
                if document.is_object() || document.is_array() || document.is_string() =>
            {
                cut_leaves(&mut document, excess).then(|| document.to_string())
            }
            // Anything else in a JSON column (a number, boolean or null, or
            // text this parser cannot read) cannot be cut and stay valid JSON,
            // so it is left whole.
            _ if name.ends_with("_json") => continue,
            _ => cut_text(text, excess, 1),
        };
        // Kept only when the column costs less in the batch. Its decoded text
        // can grow: a few escaped quotes swapped for the plain marker.
        let carried = |text: &str| serde_json::Value::String(text.into()).to_string().len();
        let Some(shortened) = shortened.filter(|shortened| carried(shortened) < carried(text))
        else {
            continue;
        };
        columns.insert(name, shortened.into());
        mark_truncated(columns);
        return true;
    }
    false
}

/// Whether a batch of the job waits out a retry or is blocked: a failure
/// recorded in the current window that a sibling's acknowledgment must not
/// clear.
const FAILED_IN_WINDOW: &str =
    "EXISTS(SELECT 1 FROM delivery_batches WHERE job_id=?1 AND state IN ('retry_wait','blocked'))";
/// Whether an acknowledgment must leave the job's retry state alone: a
/// failure is recorded in the window, or a batch claimed before the
/// acknowledged one is still unresolved. Later batches are routinely
/// acknowledged while the oldest is still in flight; clearing `attempts`
/// then would let that oldest batch fail again and again from a backoff
/// that never grows. The comparison is claim order (see [`CLAIM_SEQ`]), and
/// the acknowledged batch's place in it is `(end, place, seq)`: a session
/// job's backfill batches share a feed end.
fn backoff_stands(end: &str, batch: &str) -> String {
    format!("({FAILED_IN_WINDOW} OR EXISTS(SELECT 1 FROM delivery_batches u, delivery_batches a WHERE a.id={batch} AND u.job_id=?1 AND u.state IN {UNRESOLVED} AND u.held_source IS NULL AND (u.journal_end,COALESCE(u.claim_seq,u.seq),u.seq)<({end},COALESCE(a.claim_seq,a.seq),a.seq)))")
}

/// Commit a typed receiver conflict as one fenced queue transition. The
/// prepared request and quarantined records remain inspectable after receipt
/// compaction. A child retains the exact submitted semantic records and gets
/// a deterministic ID, so a crash or a lost response cannot create a new
/// identity for the same recovery attempt.
pub fn recover_conflict(
    conn: &Connection,
    lease: &DeliveryLease,
    recovery: &ConflictRecovery,
    clock: &dyn Fn() -> i64,
) -> Result<DeliveryStatus> {
    recover_conflict_classified(conn, lease, recovery, clock).map_err(anyhow::Error::new)?;
    status(conn, &lease.job_id)
}

pub(crate) fn recover_conflict_classified(
    conn: &Connection,
    lease: &DeliveryLease,
    recovery: &ConflictRecovery,
    clock: &dyn Fn() -> i64,
) -> std::result::Result<(), ConflictRecoveryError> {
    let storage = ConflictRecoveryError::Storage;
    let rejected = ConflictRecoveryError::Rejected;
    let tx = write_transaction(conn).map_err(|error| storage(error.into()))?;
    let now_ms = clock();
    let owned: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM delivery_jobs j JOIN delivery_batches b ON b.job_id=j.id WHERE j.id=? AND j.state IN ('active','blocked') AND j.worker_id=? AND j.fence=? AND b.id=? AND b.state='leased')",
            params![lease.job_id, lease.worker_id, lease.fence, lease.batch_id],
            |row| row.get(0),
        )
        .map_err(|error| storage(error.into()))?;
    if !owned {
        return Err(ConflictRecoveryError::Fenced);
    }
    let (payload, retained, end, created_ms): (String, String, i64, i64) = tx.query_row(
        "SELECT payload,prepared,journal_end,created_ms FROM delivery_batches WHERE id=? AND job_id=? AND state='leased'",
        params![lease.batch_id, lease.job_id],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
    ).map_err(|error| storage(error.into()))?;
    let parent: HistoryExportBatch =
        serde_json::from_str(&payload).map_err(|error| rejected(error.into()))?;
    let prepared: PreparedPayload =
        serde_json::from_str(&retained).map_err(|error| rejected(error.into()))?;
    let (child, child_prepared, submitted_records) =
        crate::history::destination::conflict::verify(&prepared, &parent, recovery)
            .map_err(rejected)?;
    let kind = if recovery.quarantined.is_empty() {
        "batch_id"
    } else {
        "record_revision"
    };
    tx.execute(
        "INSERT INTO delivery_conflict_attempts(parent_batch_id,job_id,child_batch_id,kind,submitted_digest,payload,prepared,created_ms) VALUES (?,?,?,?,?,?,?,?)",
        params![lease.batch_id,lease.job_id,(!child.records.is_empty()).then_some(&child.batch_id),kind,recovery.submitted_digest,payload,retained,now_ms],
    ).map_err(|error| storage(error.into()))?;
    for item in &recovery.quarantined {
        let record = submitted_records
            .iter()
            .find(|record| record.revision_id == item.revision_id)
            .ok_or_else(|| {
                rejected(anyhow::anyhow!(
                    "conflicting revision missing from prepared request"
                ))
            })?;
        let record_json = serde_json::to_string(record).map_err(|error| rejected(error.into()))?;
        tx.execute(
            "INSERT INTO delivery_quarantine(job_id,parent_batch_id,revision_id,record_id,record_json,submitted_digest,current_digest,created_ms) VALUES (?,?,?,?,?,?,?,?)",
            params![lease.job_id,lease.batch_id,item.revision_id,item.record_id,record_json,item.submitted_digest,item.current_digest,now_ms],
        ).map_err(|error| storage(error.into()))?;
    }
    if !child.records.is_empty() {
        insert_batch(&tx, &child, end, created_ms).map_err(|error| storage(error.into()))?;
        take_claim_place(&tx, &child.batch_id, &lease.batch_id).map_err(storage)?;
        let child_prepared =
            serde_json::to_string(&child_prepared).map_err(|error| rejected(error.into()))?;
        tx.execute(
            "UPDATE delivery_batches SET prepared=? WHERE id=?",
            params![child_prepared, child.batch_id],
        )
        .map_err(|error| storage(error.into()))?;
    }
    tx.execute(
        "UPDATE delivery_batches SET state=?,payload=NULL,prepared=NULL WHERE id=?",
        params![
            if child.records.is_empty() {
                "acknowledged"
            } else {
                "suppressed"
            },
            lease.batch_id
        ],
    )
    .map_err(|error| storage(error.into()))?;
    let stands = backoff_stands("?4", "?5");
    tx.execute(&format!("UPDATE delivery_jobs SET suppressed_records=suppressed_records+?2,acknowledged_cursor=CASE WHEN ?3 THEN MAX(acknowledged_cursor,COALESCE((SELECT MAX(journal_end) FROM delivery_batches WHERE job_id=?1 AND state='acknowledged' AND journal_end<COALESCE((SELECT MIN(journal_end) FROM delivery_batches WHERE job_id=?1 AND state IN {UNRESOLVED}),9223372036854775807)),0)) ELSE acknowledged_cursor END,attempts=CASE WHEN {stands} THEN attempts ELSE 0 END,attempt_outcome=CASE WHEN {stands} THEN attempt_outcome ELSE 1 END,next_attempt_ms=CASE WHEN {stands} THEN next_attempt_ms ELSE 0 END,receiver_retry_after_ms=CASE WHEN {stands} THEN receiver_retry_after_ms ELSE 0 END,failure=CASE WHEN {stands} THEN failure ELSE NULL END WHERE id=?1"),
        params![lease.job_id,recovery.quarantined.len() as i64,child.records.is_empty(),end,&lease.batch_id]).map_err(|error| storage(error.into()))?;
    end_claim(&tx, lease).map_err(|error| storage(error.into()))?;
    tx.commit().map_err(|error| storage(error.into()))?;
    Ok(())
}
/// Release settled batch receipts, at most `limit` per call. Pending batches,
/// aggregate job counters and generation identities remain intact, and so
/// does an acknowledged batch beyond one of its job's unresolved batches,
/// which the job's acknowledged position still has to move through.
pub fn compact_receipts(conn: &Connection, limit: usize) -> Result<usize> {
    ensure!(
        (1..=10_000).contains(&limit),
        "invalid receipt compaction limit"
    );
    let tx = write_transaction(conn)?;
    // An acknowledged batch beyond one of its job's unresolved batches still
    // decides where the job's acknowledged position moves once that batch
    // resolves, so it stays until then.
    let removed=tx.execute(&format!("DELETE FROM delivery_batches WHERE seq IN (SELECT seq FROM delivery_batches b WHERE state IN ('acknowledged','suppressed','cancelled') AND NOT (state='acknowledged' AND journal_end>COALESCE((SELECT MIN(u.journal_end) FROM delivery_batches u WHERE u.job_id=b.job_id AND u.state IN {UNRESOLVED}),9223372036854775807)) ORDER BY seq LIMIT ?)"),[limit as i64])?;
    tx.commit()?;
    Ok(removed)
}

/// Release every upload row once no job can consume it: with every job
/// cancelled, nothing dispatches a batch, advances a member's backfill or
/// matches a receipt, so batches, members and session scopes are dead weight.
/// Returns whether the install had no live job and was released.
///
/// Job rows, the origin and the exclusions stay. The origin keeps a reconnect
/// numbering revisions above everything this origin sent, and exclusions are
/// the person's consent, which outlives any one job.
pub fn release_decommissioned(conn: &Connection) -> Result<bool> {
    let tx = write_transaction(conn)?;
    let live: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM delivery_jobs WHERE state<>'cancelled')",
        [],
        |r| r.get(0),
    )?;
    if live {
        return Ok(false);
    }
    tx.execute("DELETE FROM delivery_batches", [])?;
    tx.execute("DELETE FROM delivery_conflict_attempts", [])?;
    tx.execute("DELETE FROM delivery_quarantine", [])?;
    tx.execute("DELETE FROM delivery_session_members", [])?;
    tx.execute("DELETE FROM delivery_session_jobs", [])?;
    tx.commit()?;
    Ok(true)
}

/// Every session identity the store holds evidence for — catalog rows,
/// prompts, events and every other evidence table, including sessions not yet
/// catalogued — so a consent baseline cannot miss partially read data.
pub fn session_identities(conn: &Connection) -> Result<Vec<SessionIdentity>> {
    let store = feed::store(conn)?;
    let mut identities = Vec::new();
    let mut query = ai_hist::IdentityQuery::default().limit(10_000);
    loop {
        let page = store.session_identities(query.clone())?;
        let Some(last) = page.last().cloned() else {
            break;
        };
        identities.extend(page.into_iter().map(|identity| SessionIdentity {
            source: identity.source_name,
            session_id: identity.session_id,
        }));
        query = query.after(last);
    }
    Ok(identities)
}
/// Whether the store holds evidence for `identity`, by the same rule as
/// [`session_identities`], so every session it counts is one a user can
/// select.
pub fn has_session(conn: &Connection, identity: &SessionIdentity) -> Result<bool> {
    Ok(
        feed::store(conn)?.has_session(&ai_hist::SessionIdentity::new(
            identity.source.as_str(),
            identity.session_id.as_str(),
        ))?,
    )
}
/// Where a job stands, read before a session listing reads its pending
/// batches; see [`feed::UploadPositions`].
pub fn upload_positions(conn: &Connection, job_id: &str) -> Result<UploadPositions> {
    feed::upload_positions(conn, job_id)
}
/// Which of `sessions` the job may still send something for, as of
/// `positions`; see [`feed::unsent_sessions`]. A session outside this set,
/// and in no batch pending since `positions` was read, has had everything the
/// job sends acknowledged.
pub fn unsent_sessions(
    conn: &Connection,
    positions: &UploadPositions,
    sessions: &[SessionIdentity],
) -> Result<HashSet<SessionIdentity>> {
    feed::unsent_sessions(conn, positions, sessions)
}
/// The upload state of `sessions`, none in a batch pending since `positions`
/// was read, reusing `cache`'s proofs; see [`feed::session_states`].
pub fn session_states(
    conn: &Connection,
    positions: &UploadPositions,
    sessions: &[SessionIdentity],
    cache: StatusCache,
) -> Result<SessionStates> {
    feed::session_states(conn, positions, sessions, cache)
}
/// [`session_states`] within `budget`, for a caller that must bound it more
/// tightly than a listing does.
pub fn session_states_within(
    conn: &Connection,
    positions: &UploadPositions,
    sessions: &[SessionIdentity],
    cache: StatusCache,
    budget: std::time::Duration,
) -> Result<SessionStates> {
    feed::session_states_within(conn, positions, sessions, cache, budget)
}
/// How long a session listing may spend deciding upload states.
pub const SESSION_STATUS_BUDGET: std::time::Duration = feed::UNSENT_BUDGET;
/// How long a delivery write waits for another writer before failing: long
/// enough to outlast a capture transaction, as every writer of the store does.
const BUSY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

#[cfg(test)]
#[path = "delivery/fixture.rs"]
mod fixture;
#[cfg(test)]
pub(crate) use fixture::test_evidence;
#[cfg(test)]
#[path = "delivery/scrub_tests.rs"]
mod scrub_tests;

#[cfg(test)]
mod tests {
    use super::retry::retry_backoff_ms;
    use super::*;

    #[test]
    fn control_opens_leave_historical_derived_initialization_to_the_collector() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("history.db");
        let control = open_control_db(&path).unwrap();
        control.execute("INSERT INTO delivery_batches(id,job_id,state,payload,records,bytes,journal_end,created_ms) VALUES('batch','job','pending',?,3,80,1,10)", [r#"{"records":[{"source":"codex","session_id":"candidate"}]}"#]).unwrap();
        control.execute_batch("INSERT INTO delivery_quarantine VALUES('job','parent','revision','record','payload','submitted','current',1);").unwrap();
        drop(control);
        let control = open_control_db(&path).unwrap();
        reconcile_status_counters(&control).unwrap();
        for name in [
            "delivery_status_counters",
            "delivery_pending_sessions",
            "delivery_quarantine_job",
        ] {
            let exists: bool = control
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name=?)",
                    [name],
                    |r| r.get(0),
                )
                .unwrap();
            assert!(!exists, "control helper must not build historical {name}");
        }
        assert_eq!(
            counters::read(&control, "job").unwrap(),
            (3, 80, 1),
            "legacy status remains readable"
        );
        assert!(pending_sessions(&control, "job", &[])
            .unwrap_err()
            .is::<UpgradePending>());
        drop(control);
        let owner = open_db(&path).unwrap();
        assert_eq!(counters::read(&owner, "job").unwrap(), (3, 80, 1));
        let candidate = SessionIdentity {
            source: "codex".into(),
            session_id: "candidate".into(),
        };
        assert_eq!(
            pending_sessions(&owner, "job", &[candidate.clone()])
                .unwrap()
                .get(&candidate),
            Some(&false)
        );
        owner
            .execute("DELETE FROM delivery_batches WHERE id='batch'", [])
            .unwrap();
        assert_eq!(counters::read(&owner, "job").unwrap(), (0, 0, 1));
    }

    /// A claude.ai cloud session has no folder of its own: its consent is
    /// its login's (`claude_dirs::cloud_sessions_shared`), never a place in
    /// the catalog. This connection has no catalog to read.
    #[test]
    fn a_claude_cloud_session_follows_its_login_not_the_catalog() {
        let conn = Connection::open_in_memory().unwrap();
        let shared = agent_relay_node::relay::claude_dirs::cloud_sessions_shared_here();
        for id in ["cse_01abc", "session_01abc"] {
            assert_eq!(in_unshared_folder(&conn, "claude", id).unwrap(), !shared);
        }
        assert!(!in_unshared_folder(&conn, "devin", "cse_01abc").unwrap());
    }

    fn template() -> HistoryExportBatch {
        HistoryExportBatch {
            schema_version: EXPORT_SCHEMA_VERSION,
            origin_id: "origin".into(),
            batch_id: "batch".into(),
            job_id: "job".into(),
            generation: 1,
            destination_id: "relayhistory".into(),
            instance_id: "teams-probe".into(),
            account_id: "relayhistory:account".into(),
            mapping_version: "relayhistory-delivery-v1".into(),
            records: vec![],
        }
    }
    fn record(n: usize, text: &str) -> HistoryExportRecord {
        HistoryExportRecord {
            schema_version: 1,
            origin_id: "origin".into(),
            record_id: format!("record-{n}"),
            revision_id: format!("revision-{n}"),
            revision: n as i64 + 1,
            kind: "session_event".into(),
            source: "claude".into(),
            session_id: Some("session".into()),
            operation: "upsert".into(),
            payload: serde_json::json!({"event_uid": format!("event-{n}"), "text": text}),
        }
    }

    /// The running size is the batch's serialized length after every
    /// admission, including a full batch and a record shortened to fit.
    #[test]
    fn a_filling_batch_knows_its_serialized_length() {
        let limits = DeliveryLimits {
            max_batch_bytes: 4_096,
            ..DeliveryLimits::default()
        };
        let mut filling = Filling::new(template(), ScrubEngine::default_engine()).unwrap();
        assert_eq!(
            filling.bytes,
            serde_json::to_vec(&filling.batch).unwrap().len()
        );
        let mut outcomes = Vec::new();
        for n in 0..40 {
            let text = "quote\" and \\ unicode \u{e9} ".repeat(n % 7);
            let identity = [serde_json::json!(format!("event-{n}"))];
            outcomes.push(push_record(&mut filling, record(n, &text), &identity, &limits).unwrap());
            assert_eq!(
                filling.bytes,
                serde_json::to_vec(&filling.batch).unwrap().len()
            );
            assert!(filling.bytes <= limits.max_batch_bytes);
        }
        assert!(outcomes.contains(&Admitted::Full));

        let mut alone = Filling::new(template(), ScrubEngine::default_engine()).unwrap();
        let identity = [serde_json::json!("event-0")];
        let admitted = push_record(
            &mut alone,
            record(0, &"x".repeat(10_000)),
            &identity,
            &limits,
        )
        .unwrap();
        assert_eq!(admitted, Admitted::Added);
        assert_eq!(alone.bytes, serde_json::to_vec(&alone.batch).unwrap().len());
        assert!(alone.bytes <= limits.max_batch_bytes);
    }

    /// A stored record's consent scope reads the same child session as the
    /// full record does, whatever its payload holds.
    #[test]
    fn a_stored_record_reads_the_child_session_as_the_full_record_does() {
        for payload in [
            serde_json::json!({"child_session_id": "child", "text": "x"}),
            serde_json::json!({"nested": {"child_session_id": "deep"}, "child_session_id": 7}),
            serde_json::json!({"parent": "p"}),
            serde_json::json!(null),
            serde_json::json!([{"child_session_id": "in-array"}]),
            serde_json::json!("child"),
        ] {
            let mut full = record(0, "");
            full.kind = "relationship".into();
            full.payload = payload.clone();
            let stored: StoredBatch = serde_json::from_str(
                &serde_json::to_string(&serde_json::json!({ "records": [full] })).unwrap(),
            )
            .unwrap();
            assert_eq!(
                stored.records[0].scope().child_session_id,
                RecordScope::of(&full).child_session_id,
                "{payload}"
            );
        }
        // A repeated key keeps the last value, as a parsed payload does.
        let text = r#"{"records":[{"revision_id":"r","kind":"relationship","source":"s","session_id":"p","payload":{"child_session_id":"first","child_session_id":"last"}}]}"#;
        let stored: StoredBatch = serde_json::from_str(text).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(text).unwrap();
        assert_eq!(
            stored.records[0].scope().child_session_id,
            parsed["records"][0]["payload"]["child_session_id"].as_str()
        );
    }

    /// A generation created with a former build's default limits runs with
    /// the current defaults; limits set explicitly are kept.
    #[test]
    fn former_default_limits_run_as_the_current_defaults() {
        assert_eq!(
            DeliveryLimits::FORMER_DEFAULT.effective(),
            DeliveryLimits::default()
        );
        let explicit = DeliveryLimits {
            max_batch_bytes: 4_096,
            ..DeliveryLimits::FORMER_DEFAULT
        };
        assert_eq!(explicit.clone().effective(), explicit);
        // The current defaults fit the receiver: a full batch, wrapped in the
        // request envelope, stays under its 2 MiB request cap, and the
        // retained form of any such body fits the prepared cap.
        let limits = DeliveryLimits::default();
        assert!(limits.max_batch_bytes + 1_024 <= crate::history::destination::MAX_BODY_BYTES);
        assert!(
            2 * crate::history::destination::MAX_BODY_BYTES + 1_024 <= limits.max_prepared_bytes
        );
        assert_eq!(
            limits.max_batch_records,
            crate::history::destination::MAX_BATCH_RECORDS
        );
    }

    /// The records and bytes of a prepared batch, as stored.
    fn batch_size(conn: &Connection, batch_id: &str) -> (usize, usize) {
        conn.query_row(
            "SELECT records,bytes FROM delivery_batches WHERE id=?",
            [batch_id],
            |r| Ok((r.get::<_, i64>(0)? as usize, r.get::<_, i64>(1)? as usize)),
        )
        .unwrap()
    }
    /// `count` session events of about 4 KiB each, from `first` on.
    fn large_events(conn: &Connection, first: usize, count: usize) {
        for n in first..first + count {
            test_evidence(conn).execute(
                "INSERT INTO session_events(source,session_id,event_uid,ts_ms,role,kind,text) VALUES ('claude','session',?1,42,'user','text',?2)",
                params![format!("event-{n}"), "x".repeat(4_096)],
            )
            .unwrap();
        }
    }

    /// While bootstrap is incomplete a batch is cut at the bootstrap byte
    /// cap, even when that leaves it well under the bootstrap record cap.
    #[test]
    fn a_bootstrap_batch_is_cut_at_the_byte_cap_before_the_record_cap() {
        let (_dir, conn, job) = job_with(0, DeliveryLimits::default());
        // 100 records of 4 KiB: about 400 KiB, past the byte cap.
        large_events(&conn, 0, BOOTSTRAP_BATCH_RECORDS);
        let prepared = prepare_batch(&conn, &job, 0).unwrap();
        assert!(!prepared.bootstrap_complete);
        let (records, bytes) = batch_size(&conn, &prepared.batch_id.unwrap());
        assert!(bytes <= BOOTSTRAP_BATCH_BYTES, "{bytes}");
        assert!(bytes > BOOTSTRAP_BATCH_BYTES - 8_192, "{bytes}");
        assert!(records < BOOTSTRAP_BATCH_RECORDS, "{records}");
        // A raised published record cap does not lift the bootstrap caps.
        assert_eq!(
            DeliveryLimits::default()
                .with_published(PublishedLimits {
                    max_records: Some(MAX_PUBLISHED_BATCH_RECORDS),
                    max_request_bytes: None,
                })
                .for_bootstrap(),
            DeliveryLimits {
                max_batch_records: BOOTSTRAP_BATCH_RECORDS,
                max_scan_records: MAX_PUBLISHED_BATCH_RECORDS * SCAN_PER_RECORD,
                bootstrap_batch_bytes: Some(BOOTSTRAP_BATCH_BYTES),
                ..DeliveryLimits::default()
            }
        );
    }

    /// The bootstrap byte cap paces batches; it does not cut content. A
    /// record larger than it goes alone, whole, as it would after bootstrap.
    #[test]
    fn a_bootstrap_record_larger_than_the_byte_cap_goes_alone_and_whole() {
        let (_dir, conn, job) = job_with(0, DeliveryLimits::default());
        let text = "y".repeat(BOOTSTRAP_BATCH_BYTES + 100_000);
        for n in 0..2 {
            test_evidence(&conn).execute(
                "INSERT INTO session_events(source,session_id,event_uid,ts_ms,role,kind,text) VALUES ('claude','session',?1,42,'user','text',?2)",
                params![format!("big-{n}"), text],
            )
            .unwrap();
        }
        let prepared = prepare_batch(&conn, &job, 0).unwrap();
        assert!(!prepared.bootstrap_complete);
        let (records, bytes) = batch_size(&conn, &prepared.batch_id.unwrap());
        assert_eq!(records, 1);
        assert!(bytes > text.len(), "{bytes}");
    }

    /// Once bootstrap is complete a batch runs with the job's own limits, so
    /// it is not held to the bootstrap byte cap.
    #[test]
    fn a_batch_after_bootstrap_is_not_limited_to_the_bootstrap_byte_cap() {
        let (_dir, conn, job) = job_with(0, DeliveryLimits::default());
        let prepared = prepare_batch(&conn, &job, 0).unwrap();
        assert!(prepared.bootstrap_complete && prepared.batch_id.is_none());
        large_events(&conn, 0, DEFAULT_BATCH_RECORDS);
        let prepared = prepare_batch(&conn, &job, 0).unwrap();
        assert!(prepared.bootstrap_complete);
        let (records, bytes) = batch_size(&conn, &prepared.batch_id.unwrap());
        assert_eq!(records, DEFAULT_BATCH_RECORDS);
        assert!(bytes > BOOTSTRAP_BATCH_BYTES + REQUEST_ROOM, "{bytes}");
    }

    /// A session job, the probe's kind, takes its bootstrap state from its
    /// members' backfill: until every member is backfilled each batch stays
    /// within the bootstrap caps, even under a raised published record cap,
    /// and once they are the job's own limits apply again.
    #[test]
    fn a_session_job_keeps_bootstrap_caps_until_its_members_are_backfilled() {
        let directory = tempfile::tempdir().unwrap();
        let conn = open_db(&directory.path().join("history.db")).unwrap();
        let small_events = |first: usize, count: usize| {
            for n in first..first + count {
                test_evidence(&conn).execute("INSERT INTO session_events(source,session_id,event_uid,ts_ms,role,kind,text) VALUES ('claude','session',?1,42,'user','text','window')", [format!("small-{n}")]).unwrap();
            }
        };
        // 150 small records, past the record cap, and 100 of 4 KiB, past
        // the byte cap.
        small_events(0, 150);
        large_events(&conn, 0, BOOTSTRAP_BATCH_RECORDS);
        let config = DeliveryJobConfig {
            destination_id: "fixture".into(),
            instance_id: "bootstrap".into(),
            account_id: "fixture-account".into(),
            mapping_version: "1".into(),
            selection: ExportSelection {
                all_sources: true,
                kinds: vec!["session_event".into()],
                ..ExportSelection::default()
            },
            limits: DeliveryLimits::default(),
        };
        let job = create_session_job(&conn, &config, 0).unwrap().job_id;
        set_job_session(&conn, &job, &member("session"), true).unwrap();
        assert!(!sessions::backfilled(&conn, &job).unwrap());
        let published = PublishedLimits {
            max_records: Some(MAX_PUBLISHED_BATCH_RECORDS),
            max_request_bytes: None,
        };
        let prepare = || {
            let store = feed::store(&conn).unwrap();
            prepare_batch_from(&conn, &store, &job, 0, 64, published).unwrap()
        };

        let mut sizes = Vec::new();
        let mut seen = HashSet::new();
        while !sessions::backfilled(&conn, &job).unwrap() {
            // `bootstrap_complete` on the result is the feed cursor's; a
            // session job's caps follow its members' backfill instead.
            let batch_id = prepare().batch_id.expect("a backfill batch");
            assert!(seen.insert(batch_id.clone()), "{batch_id} prepared twice");
            sizes.push(batch_size(&conn, &batch_id));
        }
        assert_eq!(sizes.iter().map(|(records, _)| records).sum::<usize>(), 250);
        for (records, bytes) in &sizes {
            assert!(*records <= BOOTSTRAP_BATCH_RECORDS, "{sizes:?}");
            assert!(*bytes <= BOOTSTRAP_BATCH_BYTES, "{sizes:?}");
        }
        // Each cap is what ended some batch.
        assert!(
            sizes
                .iter()
                .any(|(records, _)| *records == BOOTSTRAP_BATCH_RECORDS),
            "{sizes:?}"
        );
        assert!(
            sizes
                .iter()
                .any(|(_, bytes)| *bytes > BOOTSTRAP_BATCH_BYTES - 8_192),
            "{sizes:?}"
        );

        // Backfilled: the same mix goes in one batch under the job's limits.
        small_events(150, 150);
        large_events(&conn, BOOTSTRAP_BATCH_RECORDS, BOOTSTRAP_BATCH_RECORDS);
        assert!(sessions::backfilled(&conn, &job).unwrap());
        let prepared = prepare();
        let (records, bytes) = batch_size(&conn, &prepared.batch_id.unwrap());
        assert_eq!(records, 250);
        assert!(bytes > BOOTSTRAP_BATCH_BYTES + REQUEST_ROOM, "{bytes}");
    }

    /// A job with `events` session events and batches of two records, in a
    /// fresh store.
    fn windowed_job(events: usize) -> (tempfile::TempDir, Connection, String) {
        job_with(
            events,
            DeliveryLimits {
                max_batch_records: 2,
                ..DeliveryLimits::default()
            },
        )
    }
    /// A job with `events` session events under `limits`, in a fresh store.
    fn job_with(events: usize, limits: DeliveryLimits) -> (tempfile::TempDir, Connection, String) {
        let directory = tempfile::tempdir().unwrap();
        let conn = open_db(&directory.path().join("history.db")).unwrap();
        for n in 0..events {
            crate::history::delivery::test_evidence(&conn).execute("INSERT INTO session_events(source,session_id,event_uid,ts_ms,role,kind,text) VALUES ('claude','session',?1,42,'user','text','window')", [format!("event-{n}")]).unwrap();
        }
        let config = DeliveryJobConfig {
            destination_id: "fixture".into(),
            instance_id: "window".into(),
            account_id: "fixture-account".into(),
            mapping_version: "1".into(),
            selection: ExportSelection {
                all_sources: true,
                kinds: vec!["session_event".into()],
                ..ExportSelection::default()
            },
            limits,
        };
        let job = create_job(&conn, &config, 0).unwrap().job_id;
        (directory, conn, job)
    }
    fn persisted(conn: &Connection, claim: &ClaimedBatch, clock: &dyn Fn() -> i64) {
        store_prepared_payload(conn, &claim.lease, "1", "application/json", "{}", clock).unwrap();
    }
    fn accepted(claim: &ClaimedBatch) -> DeliveryAcknowledgment {
        DeliveryAcknowledgment {
            batch_id: claim.batch.batch_id.clone(),
            accepted_revision_ids: claim
                .batch
                .records
                .iter()
                .map(|record| record.revision_id.clone())
                .collect(),
            unsupported_revision_ids: vec![],
            suppressed_revision_ids: vec![],
            rejected_revision_ids: vec![],
            isolation_frontier: vec![],
            acceptance_level: AcceptanceLevel::Durable,
        }
    }
    fn claimed(next: NextClaim) -> ClaimedBatch {
        match next {
            NextClaim::Claimed(claim) => *claim,
            other => panic!("expected a claim, found {other:?}"),
        }
    }
    fn end_of(conn: &Connection, batch_id: &str) -> i64 {
        conn.query_row(
            "SELECT journal_end FROM delivery_batches WHERE id=?",
            [batch_id],
            |r| r.get(0),
        )
        .unwrap()
    }
    fn holder(conn: &Connection, job_id: &str) -> Option<String> {
        conn.query_row(
            "SELECT worker_id FROM delivery_jobs WHERE id=?",
            [job_id],
            |r| r.get(0),
        )
        .unwrap()
    }

    /// A window prepares batches over consecutive stretches of the feed and
    /// claims them oldest first under one lease. The acknowledged position
    /// moves only through acknowledged batches with nothing unresolved before
    /// them: batches acknowledged beyond one that failed stay delivered, are
    /// not compacted away, and count once the failed one is retried.
    #[test]
    fn a_window_acknowledges_through_a_failed_batch_only_once_it_is_retried() {
        let (_directory, conn, job_id) = windowed_job(6);
        let store = feed::store(&conn).unwrap();
        let none = PublishedLimits::default();
        let ids: Vec<String> = (0..3)
            .map(|_| {
                prepare_batch_from(&conn, &store, &job_id, 0, 3, none)
                    .unwrap()
                    .batch_id
                    .unwrap()
            })
            .collect();
        assert_eq!(ids.iter().collect::<HashSet<_>>().len(), 3);
        assert!(end_of(&conn, &ids[0]) < end_of(&conn, &ids[1]));
        assert!(end_of(&conn, &ids[1]) < end_of(&conn, &ids[2]));
        // A full window prepares nothing more; one batch at a time neither.
        let full = prepare_batch_from(&conn, &store, &job_id, 0, 3, none).unwrap();
        assert_eq!(full.batch_id.as_ref(), Some(&ids[0]));
        assert_eq!(full.scanned_records, 0);
        assert_eq!(
            prepare_batch(&conn, &job_id, 0).unwrap().batch_id.as_ref(),
            Some(&ids[0])
        );

        let clock = || 1_000;
        let first = claim_batch(&conn, &job_id, "worker", 30_000, &clock)
            .unwrap()
            .unwrap();
        let second = claimed(claim_next(&conn, &first.lease, &clock).unwrap());
        let third = claimed(claim_next(&conn, &first.lease, &clock).unwrap());
        assert_eq!(
            [&first, &second, &third].map(|claim| claim.batch.batch_id.clone()),
            [ids[0].clone(), ids[1].clone(), ids[2].clone()]
        );
        assert_eq!(second.lease.fence, first.lease.fence);
        assert!(matches!(
            claim_next(&conn, &first.lease, &clock).unwrap(),
            NextClaim::Empty
        ));
        for claim in [&first, &second, &third] {
            persisted(&conn, claim, &clock);
        }

        // The later batches are acknowledged first.
        assert!(
            settle(&conn, &third.lease, &accepted(&third), &clock)
                .unwrap()
                .complete
        );
        assert!(
            settle(&conn, &second.lease, &accepted(&second), &clock)
                .unwrap()
                .complete
        );
        assert_eq!(status(&conn, &job_id).unwrap().acknowledged_cursor, 0);
        assert_eq!(holder(&conn, &job_id).as_deref(), Some("worker"));
        // The oldest fails: its failure releases the lease, as the last of
        // the window, and holds the acknowledged position back.
        record_failure(
            &conn,
            &first.lease,
            DeliveryFailure::Transient,
            None,
            &clock,
        )
        .unwrap();
        let failed = status(&conn, &job_id).unwrap();
        assert_eq!(failed.state, "active");
        assert_eq!(failed.failure.as_deref(), Some("transient"));
        assert!(failed.next_attempt_ms > 1_000);
        assert_eq!(failed.acknowledged_cursor, 0);
        assert_eq!(failed.acknowledged_records, 4);
        assert_eq!(failed.pending_records, 2);
        assert_eq!(holder(&conn, &job_id), None);
        // Compaction keeps the receipts the position still has to pass.
        while compact_receipts(&conn, 10).unwrap() == 10 {}
        let kept: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM delivery_batches WHERE job_id=? AND state='acknowledged'",
                [&job_id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(kept, 2);

        // Only the failed batch is attempted again, once its deadline passed.
        let later = move || failed.next_attempt_ms;
        let retried = claim_batch(&conn, &job_id, "worker", 30_000, &later)
            .unwrap()
            .unwrap();
        assert_eq!(retried.batch.batch_id, ids[0]);
        assert!(retried.prepared.is_some());
        assert!(matches!(
            claim_next(&conn, &retried.lease, &later).unwrap(),
            NextClaim::Empty
        ));
        assert!(
            settle(&conn, &retried.lease, &accepted(&retried), &later)
                .unwrap()
                .complete
        );
        let caught_up = status(&conn, &job_id).unwrap();
        assert_eq!(caught_up.acknowledged_cursor, end_of(&conn, &ids[2]));
        assert_eq!(caught_up.acknowledged_records, 6);
        assert_eq!(caught_up.failure, None);
        assert_eq!(caught_up.next_attempt_ms, 0);
        while compact_receipts(&conn, 10).unwrap() == 10 {}
        let left: i64 = conn
            .query_row("SELECT COUNT(*) FROM delivery_batches", [], |r| r.get(0))
            .unwrap();
        assert_eq!(left, 0);
    }

    #[test]
    fn a_retry_after_longer_than_backoff_stands_in_full() {
        let (_directory, conn, job_id) = windowed_job(1);
        let store = feed::store(&conn).unwrap();
        prepare_batch_from(&conn, &store, &job_id, 0, 3, PublishedLimits::default()).unwrap();
        let clock = || 1_000;
        let claim = claim_batch(&conn, &job_id, "worker", 30_000, &clock)
            .unwrap()
            .unwrap();
        persisted(&conn, &claim, &clock);
        record_failure(
            &conn,
            &claim.lease,
            DeliveryFailure::RateLimited,
            Some(301_000),
            &clock,
        )
        .unwrap();
        assert_eq!(status(&conn, &job_id).unwrap().next_attempt_ms, 301_000);
        assert!(!retry_requested(&conn, &job_id, 100_000).unwrap());
        assert!(!clamp_retry_wait(&conn, &job_id, 100_000).unwrap());
        assert_eq!(status(&conn, &job_id).unwrap().next_attempt_ms, 301_000);
    }

    /// A receiver minimum cannot shorten a long client backoff. The combined
    /// deadline remains durable and cannot be bypassed by Retry.
    #[test]
    fn a_retry_after_preserves_a_longer_backoff() {
        let (_directory, conn, job_id) = windowed_job(1);
        let store = feed::store(&conn).unwrap();
        prepare_batch_from(&conn, &store, &job_id, 0, 3, PublishedLimits::default()).unwrap();
        conn.execute("UPDATE delivery_jobs SET attempts=9 WHERE id=?", [&job_id])
            .unwrap();
        let clock = || 1_000;
        let claim = claim_batch(&conn, &job_id, "worker", 30_000, &clock)
            .unwrap()
            .unwrap();
        persisted(&conn, &claim, &clock);
        record_failure(
            &conn,
            &claim.lease,
            DeliveryFailure::RateLimited,
            Some(601_000),
            &clock,
        )
        .unwrap();
        let next = status(&conn, &job_id).unwrap().next_attempt_ms;
        assert!(
            next > 601_000,
            "the shorter receiver minimum must not shorten backoff"
        );
        assert_eq!(
            conn.query_row(
                "SELECT receiver_retry_after_ms FROM delivery_jobs WHERE id=?",
                [&job_id],
                |row| row.get::<_, i64>(0),
            )
            .unwrap(),
            next
        );
        assert!(!clamp_retry_wait(&conn, &job_id, 60_000).unwrap());
        assert!(!retry_requested(&conn, &job_id, 60_000).unwrap());
        let clock = || next;
        let claim = claim_batch(&conn, &job_id, "worker", 30_000, &clock)
            .unwrap()
            .unwrap();
        persisted(&conn, &claim, &clock);
        record_failure(
            &conn,
            &claim.lease,
            DeliveryFailure::RateLimited,
            None,
            &clock,
        )
        .unwrap();
        assert!(status(&conn, &job_id).unwrap().next_attempt_ms > next + 60_000);
        assert_eq!(
            conn.query_row(
                "SELECT receiver_retry_after_ms FROM delivery_jobs WHERE id=?",
                [&job_id],
                |row| row.get::<_, i64>(0),
            )
            .unwrap(),
            0
        );
    }

    /// A failure inside a window stops further claims until its retry
    /// deadline, and a sibling's acknowledgment keeps that failure's backoff;
    /// a sibling that blocks the job leaves the others' outcomes recordable
    /// and the block standing.
    #[test]
    fn a_failure_in_a_window_stops_claims_and_survives_its_siblings() {
        let (_directory, conn, job_id) = windowed_job(6);
        let store = feed::store(&conn).unwrap();
        for _ in 0..3 {
            prepare_batch_from(&conn, &store, &job_id, 0, 3, PublishedLimits::default()).unwrap();
        }
        let clock = || 1_000;
        let first = claim_batch(&conn, &job_id, "worker", 30_000, &clock)
            .unwrap()
            .unwrap();
        let second = claimed(claim_next(&conn, &first.lease, &clock).unwrap());
        for claim in [&first, &second] {
            persisted(&conn, claim, &clock);
        }
        record_failure(
            &conn,
            &first.lease,
            DeliveryFailure::RateLimited,
            Some(90_000),
            &clock,
        )
        .unwrap();
        assert!(matches!(
            claim_next(&conn, &first.lease, &clock).unwrap(),
            NextClaim::Lost
        ));
        assert!(
            settle(&conn, &second.lease, &accepted(&second), &clock)
                .unwrap()
                .complete
        );
        let waiting = status(&conn, &job_id).unwrap();
        assert_eq!(waiting.failure.as_deref(), Some("rate_limited"));
        assert_eq!(waiting.next_attempt_ms, 90_000);
        assert_eq!(waiting.acknowledged_cursor, 0);
        assert_eq!(holder(&conn, &job_id), None);

        // A blocking verdict: the sibling sent alongside it is still
        // acknowledged, and the job stays blocked under that verdict.
        let later = || 90_000;
        let retried = claim_batch(&conn, &job_id, "worker", 30_000, &later)
            .unwrap()
            .unwrap();
        let sibling = claimed(claim_next(&conn, &retried.lease, &later).unwrap());
        persisted(&conn, &sibling, &later);
        record_failure(
            &conn,
            &retried.lease,
            DeliveryFailure::PermissionDenied,
            None,
            &later,
        )
        .unwrap();
        record_failure(
            &conn,
            &sibling.lease,
            DeliveryFailure::Transient,
            None,
            &later,
        )
        .unwrap();
        let blocked = status(&conn, &job_id).unwrap();
        assert_eq!(blocked.state, "blocked");
        assert_eq!(blocked.failure.as_deref(), Some("permission_denied"));
        assert_eq!(holder(&conn, &job_id), None);

        retry_job(&conn, &job_id).unwrap();
        let again = || 200_000;
        let first = claim_batch(&conn, &job_id, "worker", 30_000, &again)
            .unwrap()
            .unwrap();
        let second = claimed(claim_next(&conn, &first.lease, &again).unwrap());
        persisted(&conn, &second, &again);
        record_failure(
            &conn,
            &first.lease,
            DeliveryFailure::PermissionDenied,
            None,
            &again,
        )
        .unwrap();
        assert!(
            settle(&conn, &second.lease, &accepted(&second), &again)
                .unwrap()
                .complete
        );
        let blocked = status(&conn, &job_id).unwrap();
        assert_eq!(blocked.state, "blocked");
        assert_eq!(blocked.failure.as_deref(), Some("permission_denied"));
        assert_eq!(blocked.acknowledged_records, 4);
        assert_eq!(holder(&conn, &job_id), None);
    }

    /// An active older ai-hist uploader holds delivery without blocking the
    /// job: it waits out a backoff, is claimed again, and once the uploader
    /// is gone the same batch is acknowledged with no explicit retry. It
    /// used to block the job as `permission_denied` for good.
    #[test]
    fn an_active_legacy_uploader_backs_off_and_recovers_without_a_retry() {
        let (_directory, conn, job_id) = windowed_job(2);
        let store = feed::store(&conn).unwrap();
        prepare_batch_from(&conn, &store, &job_id, 0, 2, PublishedLimits::default()).unwrap();
        let clock = || 1_000;
        let held = claim_batch(&conn, &job_id, "worker", 30_000, &clock)
            .unwrap()
            .unwrap();
        persisted(&conn, &held, &clock);
        record_failure(
            &conn,
            &held.lease,
            DeliveryFailure::LegacyUploaderActive,
            None,
            &clock,
        )
        .unwrap();
        let waiting = status(&conn, &job_id).unwrap();
        assert_eq!(waiting.state, "active");
        assert_eq!(waiting.failure.as_deref(), Some("legacy_uploader_active"));
        assert!(waiting.next_attempt_ms > 1_000);
        assert!(waiting.next_attempt_ms <= 1_000 + retry::TRANSIENT_BACKOFF_CEILING_MS * 6 / 5);
        // Not claimable before its backoff ends.
        assert!(claim_batch(&conn, &job_id, "worker", 30_000, &clock)
            .unwrap()
            .is_none());
        // After it, the batch is claimed again and, the uploader removed,
        // acknowledged.
        let later = || 1_000 + retry::TRANSIENT_BACKOFF_CEILING_MS * 2;
        let again = claim_batch(&conn, &job_id, "worker", 30_000, &later)
            .unwrap()
            .unwrap();
        persisted(&conn, &again, &later);
        assert!(
            settle(&conn, &again.lease, &accepted(&again), &later)
                .unwrap()
                .complete
        );
        let delivered = status(&conn, &job_id).unwrap();
        assert_eq!(delivered.state, "active");
        assert_eq!(delivered.failure, None);
        assert_eq!(delivered.acknowledged_records, 2);
    }

    /// Both retried holds of the older-uploader check, an active uploader
    /// (`legacy_uploader_active`) and a check that could not finish
    /// (`transient`), leave a job the person can pause, resume and retry.
    #[test]
    fn a_job_held_by_the_older_uploader_check_pauses_resumes_and_retries() {
        for failure in [
            DeliveryFailure::LegacyUploaderActive,
            DeliveryFailure::Transient,
        ] {
            let (_directory, conn, job_id) = windowed_job(2);
            let store = feed::store(&conn).unwrap();
            prepare_batch_from(&conn, &store, &job_id, 0, 2, PublishedLimits::default()).unwrap();
            let clock = || 1_000;
            let held = claim_batch(&conn, &job_id, "worker", 30_000, &clock)
                .unwrap()
                .unwrap();
            record_failure(&conn, &held.lease, failure, None, &clock).unwrap();
            let paused = pause_job(&conn, &job_id).unwrap();
            assert_eq!(paused.state, "paused", "{failure:?}");
            // A paused job is not claimed, whatever the backoff says.
            let later = || 1_000 + retry::TRANSIENT_BACKOFF_CEILING_MS * 2;
            assert!(claim_batch(&conn, &job_id, "worker", 30_000, &later)
                .unwrap()
                .is_none());
            assert_eq!(resume_job(&conn, &job_id).unwrap().state, "active");
            // Retry ends the backoff at once.
            assert!(
                retry_requested(&conn, &job_id, 1_001).unwrap(),
                "{failure:?}"
            );
            let woken = status(&conn, &job_id).unwrap();
            assert_eq!(woken.next_attempt_ms, 0);
            assert_eq!(woken.failure, None);
        }
    }

    /// A stop releases each claim of a window; the last one releases the
    /// lease and undoes the window's attempt, so the job resumes at once.
    #[test]
    fn a_stopped_window_releases_its_lease_with_its_last_claim() {
        let (_directory, conn, job_id) = windowed_job(4);
        let store = feed::store(&conn).unwrap();
        for _ in 0..2 {
            prepare_batch_from(&conn, &store, &job_id, 0, 2, PublishedLimits::default()).unwrap();
        }
        let clock = || 1_000;
        let first = claim_batch(&conn, &job_id, "worker", 30_000, &clock)
            .unwrap()
            .unwrap();
        let second = claimed(claim_next(&conn, &first.lease, &clock).unwrap());
        release_stopped_claim(&conn, &first.lease, &clock).unwrap();
        assert_eq!(holder(&conn, &job_id).as_deref(), Some("worker"));
        release_stopped_claim(&conn, &second.lease, &clock).unwrap();
        assert_eq!(holder(&conn, &job_id), None);
        let attempts: i64 = conn
            .query_row(
                "SELECT attempts FROM delivery_jobs WHERE id=?",
                [&job_id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(attempts, 0);
        // Both are pending again and the next window claims them in order.
        let resumed = claim_batch(&conn, &job_id, "worker", 30_000, &clock)
            .unwrap()
            .unwrap();
        assert_eq!(resumed.batch.batch_id, first.batch.batch_id);
    }

    /// Batches a crashed window left leased are pending again when the next
    /// window opens, oldest first.
    #[test]
    fn a_new_window_reclaims_batches_an_ended_one_left_leased() {
        let (_directory, conn, job_id) = windowed_job(6);
        let store = feed::store(&conn).unwrap();
        for _ in 0..3 {
            prepare_batch_from(&conn, &store, &job_id, 0, 3, PublishedLimits::default()).unwrap();
        }
        let clock = || 1_000;
        let first = claim_batch(&conn, &job_id, "crashed", 30_000, &clock)
            .unwrap()
            .unwrap();
        let second = claimed(claim_next(&conn, &first.lease, &clock).unwrap());
        // The lease runs out with both still leased.
        let expired = || 40_000;
        let reopened = claim_batch(&conn, &job_id, "worker", 30_000, &expired)
            .unwrap()
            .unwrap();
        assert_eq!(reopened.batch.batch_id, first.batch.batch_id);
        let next = claimed(claim_next(&conn, &reopened.lease, &expired).unwrap());
        assert_eq!(next.batch.batch_id, second.batch.batch_id);
        // The ended window's leases are fenced.
        assert!(settle(&conn, &second.lease, &accepted(&second), &expired).is_err());
    }

    /// Published limits replace the protocol's record cap up to the local
    /// ceiling, never raise a cap a job chose itself, and only ever lower
    /// the byte cap; with nothing published the limits stand.
    #[test]
    fn published_limits_adjust_only_what_they_may() {
        let defaults = DeliveryLimits::default();
        assert_eq!(
            defaults.clone().with_published(PublishedLimits::default()),
            defaults
        );
        let records = |max_records| {
            defaults
                .clone()
                .with_published(PublishedLimits {
                    max_records: Some(max_records),
                    max_request_bytes: None,
                })
                .max_batch_records
        };
        assert_eq!(records(500), 500);
        // The scan budget grows with a raised cap, so the cap can be filled,
        // and never shrinks below the configured one.
        let scan = |max_records| {
            defaults
                .clone()
                .with_published(PublishedLimits {
                    max_records: Some(max_records),
                    max_request_bytes: None,
                })
                .max_scan_records
        };
        assert_eq!(scan(500), 2_000);
        assert_eq!(scan(250), 1_000);
        assert_eq!(scan(50), defaults.max_scan_records);
        assert_eq!(records(250), 250);
        assert_eq!(records(10_000), MAX_PUBLISHED_BATCH_RECORDS);
        assert_eq!(records(50), 50);
        assert_eq!(records(0), 1);
        let chosen = DeliveryLimits {
            max_batch_records: 20,
            ..defaults.clone()
        };
        let published = PublishedLimits {
            max_records: Some(500),
            max_request_bytes: Some(4 * 2_097_152),
        };
        assert_eq!(
            chosen.clone().with_published(published).max_batch_records,
            20
        );
        assert_eq!(
            chosen.with_published(published).max_batch_bytes,
            defaults.max_batch_bytes
        );
        let smaller = defaults.clone().with_published(PublishedLimits {
            max_records: None,
            max_request_bytes: Some(1_048_576),
        });
        assert_eq!(smaller.max_batch_bytes, 1_048_576 - 65_536);
        assert_eq!(smaller.max_batch_records, defaults.max_batch_records);
    }

    /// The oldest batch of a window fails window after window while its
    /// siblings are acknowledged: their acknowledgments, which arrive while
    /// it is still in flight, leave its attempts alone, so each failure backs
    /// off further. Its own acknowledgment then clears the backoff.
    #[test]
    fn a_failing_oldest_batch_backs_off_further_while_its_siblings_are_acknowledged() {
        let (_directory, conn, job_id) = windowed_job(10);
        let store = feed::store(&conn).unwrap();
        let attempts = || -> i64 {
            conn.query_row(
                "SELECT attempts FROM delivery_jobs WHERE id=?",
                [&job_id],
                |r| r.get(0),
            )
            .unwrap()
        };
        let mut now = 1_000;
        let mut delays = Vec::new();
        for round in 1..=2 {
            while prepare_batch_from(&conn, &store, &job_id, now, 3, PublishedLimits::default())
                .unwrap()
                .scanned_records
                > 0
            {}
            let clock = move || now;
            let oldest = claim_batch(&conn, &job_id, "worker", 30_000, &clock)
                .unwrap()
                .unwrap();
            let first = claimed(claim_next(&conn, &oldest.lease, &clock).unwrap());
            let second = claimed(claim_next(&conn, &oldest.lease, &clock).unwrap());
            for claim in [&oldest, &first, &second] {
                if claim.prepared.is_none() {
                    persisted(&conn, claim, &clock);
                }
            }
            assert!(
                settle(&conn, &first.lease, &accepted(&first), &clock)
                    .unwrap()
                    .complete
            );
            assert!(
                settle(&conn, &second.lease, &accepted(&second), &clock)
                    .unwrap()
                    .complete
            );
            assert_eq!(attempts(), round);
            record_failure(
                &conn,
                &oldest.lease,
                DeliveryFailure::Transient,
                None,
                &clock,
            )
            .unwrap();
            assert_eq!(attempts(), round);
            let waiting = status(&conn, &job_id).unwrap();
            assert_eq!(waiting.failure.as_deref(), Some("transient"));
            delays.push(waiting.next_attempt_ms - now);
            now = waiting.next_attempt_ms;
        }
        // 1 s doubled per attempt, plus up to a fifth of jitter.
        assert!((2_000..=2_400).contains(&delays[0]), "{delays:?}");
        assert!((4_000..=4_800).contains(&delays[1]), "{delays:?}");

        let clock = move || now;
        let oldest = claim_batch(&conn, &job_id, "worker", 30_000, &clock)
            .unwrap()
            .unwrap();
        assert_eq!(attempts(), 3);
        assert!(
            settle(&conn, &oldest.lease, &accepted(&oldest), &clock)
                .unwrap()
                .complete
        );
        let recovered = status(&conn, &job_id).unwrap();
        assert_eq!(attempts(), 0);
        assert_eq!(recovered.failure, None);
        assert_eq!(recovered.next_attempt_ms, 0);
        assert_eq!(recovered.acknowledged_records, 10);
        assert_eq!(recovered.acknowledged_cursor, recovered.journal_cursor);
    }

    /// A transient failure's backoff doubles from 1 s and stops at five
    /// minutes plus jitter, so a receiver that recovers after an outage of
    /// hours is tried again within six minutes. A rate limit keeps growing to
    /// an hour.
    #[test]
    fn transient_backoff_stops_at_five_minutes_and_rate_limits_keep_growing() {
        for attempts in 0..=20 {
            let exact = 1_000_i64 << attempts.min(12);
            let transient = retry_backoff_ms(DeliveryFailure::Transient, attempts, "batch");
            let floor = exact.min(TRANSIENT_BACKOFF_CEILING_MS);
            assert!(
                (floor..=floor + floor / 5).contains(&transient),
                "attempts {attempts}: {transient}"
            );
            let limited = retry_backoff_ms(DeliveryFailure::RateLimited, attempts, "batch");
            let floor = exact.min(RATE_LIMITED_BACKOFF_CEILING_MS);
            assert!(
                (floor..=floor + floor / 5).contains(&limited),
                "attempts {attempts}: {limited}"
            );
        }
        // The incident: fifteen failures used to schedule the next attempt
        // about twenty minutes out (2^10 s plus jitter, before the hour cap).
        assert!(retry_backoff_ms(DeliveryFailure::Transient, 15, "batch") <= 360_000);
        assert!(retry_backoff_ms(DeliveryFailure::RateLimited, 15, "batch") >= 3_600_000);
        // Not every computer retries in the same instant.
        let spread: HashSet<i64> = (0..8)
            .map(|n| retry_backoff_ms(DeliveryFailure::Transient, 15, &format!("batch-{n}")))
            .collect();
        assert!(spread.len() > 1, "{spread:?}");
    }

    /// An explicit retry wakes an active job waiting out a transient backoff,
    /// or a rate-limited one longer than the transient ceiling: its batch is
    /// claimable at once and its attempts are kept. A live lease, a short
    /// rate-limited wait, a paused job and a cancelled one are left alone.
    #[test]
    fn an_explicit_retry_wakes_a_transient_backoff_and_nothing_else() {
        let (_directory, conn, job_id) = windowed_job(4);
        let store = feed::store(&conn).unwrap();
        prepare_batch_from(&conn, &store, &job_id, 0, 3, PublishedLimits::default()).unwrap();
        let clock = || 1_000;
        let first = claim_batch(&conn, &job_id, "worker", 30_000, &clock)
            .unwrap()
            .unwrap();
        persisted(&conn, &first, &clock);
        record_failure(
            &conn,
            &first.lease,
            DeliveryFailure::Transient,
            None,
            &clock,
        )
        .unwrap();
        let waiting = status(&conn, &job_id).unwrap();
        assert!(waiting.next_attempt_ms > 1_000);
        assert!(claim_batch(&conn, &job_id, "worker", 30_000, &clock)
            .unwrap()
            .is_none());

        assert!(retry_requested(&conn, &job_id, 1_000).unwrap());
        let woken = status(&conn, &job_id).unwrap();
        assert_eq!(woken.state, "active");
        assert_eq!(woken.failure, None);
        assert_eq!(woken.next_attempt_ms, 0);
        assert_eq!(woken.attempts, waiting.attempts);
        // Nothing is waiting any more, so a second retry changes nothing.
        assert!(!retry_requested(&conn, &job_id, 1_000).unwrap());
        let again = claim_batch(&conn, &job_id, "worker", 30_000, &clock)
            .unwrap()
            .unwrap();
        assert_eq!(again.batch.batch_id, first.batch.batch_id);

        // A batch in flight keeps its lease, whatever the job's failure says.
        conn.execute(
            "UPDATE delivery_jobs SET failure='transient',next_attempt_ms=999999 WHERE id=?",
            [&job_id],
        )
        .unwrap();
        assert!(!retry_requested(&conn, &job_id, 1_000).unwrap());
        assert_eq!(holder(&conn, &job_id).as_deref(), Some("worker"));
        conn.execute(
            "UPDATE delivery_jobs SET failure=NULL,next_attempt_ms=0 WHERE id=?",
            [&job_id],
        )
        .unwrap();

        // A rate-limited wait stands.
        record_failure(
            &conn,
            &again.lease,
            DeliveryFailure::RateLimited,
            Some(90_000),
            &clock,
        )
        .unwrap();
        assert!(!retry_requested(&conn, &job_id, 1_000).unwrap());
        let limited = status(&conn, &job_id).unwrap();
        assert_eq!(limited.failure.as_deref(), Some("rate_limited"));
        assert_eq!(limited.next_attempt_ms, 90_000);
        // A rate-limited wait longer than the transient ceiling is a backoff
        // an older build grew, not the receiver's Retry-After: it is woken.
        conn.execute(
            "UPDATE delivery_jobs SET next_attempt_ms=? WHERE id=?",
            params![1_000 + TRANSIENT_BACKOFF_CEILING_MS + 1, &job_id],
        )
        .unwrap();
        assert!(retry_requested(&conn, &job_id, 1_000).unwrap());
        let woken = status(&conn, &job_id).unwrap();
        assert_eq!((woken.failure, woken.next_attempt_ms), (None, 0));
        conn.execute(
            "UPDATE delivery_jobs SET failure='rate_limited',next_attempt_ms=90000 WHERE id=?",
            [&job_id],
        )
        .unwrap();

        // A paused job waiting out a transient failure stays paused.
        conn.execute(
            "UPDATE delivery_jobs SET failure='transient' WHERE id=?",
            [&job_id],
        )
        .unwrap();
        pause_job(&conn, &job_id).unwrap();
        assert!(!retry_requested(&conn, &job_id, 1_000).unwrap());
        let paused = status(&conn, &job_id).unwrap();
        assert_eq!(paused.state, "paused");
        assert_eq!(paused.next_attempt_ms, 90_000);

        cancel_job(&conn, &job_id).unwrap();
        assert!(!retry_requested(&conn, &job_id, 1_000).unwrap());
        assert_eq!(status(&conn, &job_id).unwrap().state, "cancelled");
    }

    /// A batch of a window blocks the job while a sibling is still in flight:
    /// Retry leaves the job until the sibling's outcome ends the lease, or the
    /// lease runs out, so it never fences a send that is still running.
    #[test]
    fn an_explicit_retry_waits_for_the_blocked_window_in_flight() {
        for outcome_lands in [true, false] {
            let (_directory, conn, job_id) = windowed_job(4);
            let store = feed::store(&conn).unwrap();
            for _ in 0..2 {
                prepare_batch_from(&conn, &store, &job_id, 0, 3, PublishedLimits::default())
                    .unwrap();
            }
            let clock = || 1_000;
            let first = claim_batch(&conn, &job_id, "worker", 30_000, &clock)
                .unwrap()
                .unwrap();
            let second = claimed(claim_next(&conn, &first.lease, &clock).unwrap());
            for claim in [&first, &second] {
                persisted(&conn, claim, &clock);
            }
            record_failure(
                &conn,
                &first.lease,
                DeliveryFailure::PermissionDenied,
                None,
                &clock,
            )
            .unwrap();
            assert_eq!(status(&conn, &job_id).unwrap().state, "blocked");
            assert!(!retry_requested(&conn, &job_id, 1_000).unwrap());
            assert_eq!(holder(&conn, &job_id).as_deref(), Some("worker"));

            let now = if outcome_lands {
                // The sibling's acknowledgment is still recorded, and ends
                // the lease.
                acknowledge(&conn, &second.lease, &accepted(&second), &clock).unwrap();
                assert_eq!(holder(&conn, &job_id), None);
                1_000
            } else {
                // A worker that stopped leaves a lease that runs out.
                31_001
            };
            assert!(retry_requested(&conn, &job_id, now).unwrap());
            let retried = status(&conn, &job_id).unwrap();
            assert_eq!((retried.state.as_str(), retried.failure), ("active", None));
        }
    }

    /// Three batches fail: two receiver waits and one client backoff. In any
    /// order, the later receiver deadline stands and Retry cannot end it.
    #[test]
    fn a_rate_limit_in_the_window_is_not_ended_by_an_explicit_retry() {
        for rate_limited_first in [true, false] {
            let (_directory, conn, job_id) = windowed_job(6);
            let store = feed::store(&conn).unwrap();
            for _ in 0..3 {
                prepare_batch_from(&conn, &store, &job_id, 0, 3, PublishedLimits::default())
                    .unwrap();
            }
            conn.execute("UPDATE delivery_jobs SET attempts=9 WHERE id=?", [&job_id])
                .unwrap();
            let clock = || 1_000;
            let first = claim_batch(&conn, &job_id, "worker", 30_000, &clock)
                .unwrap()
                .unwrap();
            let second = claimed(claim_next(&conn, &first.lease, &clock).unwrap());
            let third = claimed(claim_next(&conn, &first.lease, &clock).unwrap());
            for claim in [&first, &second, &third] {
                persisted(&conn, claim, &clock);
            }
            let outcomes = if rate_limited_first {
                [
                    (&first, DeliveryFailure::RateLimited, Some(120_000)),
                    (&second, DeliveryFailure::RateLimited, Some(10_000)),
                    (&third, DeliveryFailure::Transient, None),
                ]
            } else {
                [
                    (&first, DeliveryFailure::Transient, None),
                    (&second, DeliveryFailure::RateLimited, Some(120_000)),
                    (&third, DeliveryFailure::RateLimited, Some(10_000)),
                ]
            };
            for (claim, failure, retry_after) in outcomes {
                record_failure(&conn, &claim.lease, failure, retry_after, &clock).unwrap();
            }
            let waiting = status(&conn, &job_id).unwrap();
            assert_eq!(
                waiting.failure.as_deref(),
                Some("rate_limited"),
                "rate limited first: {rate_limited_first}"
            );
            assert!(waiting.next_attempt_ms > 120_000);
            assert_eq!(holder(&conn, &job_id), None);
            assert!(!retry_requested(&conn, &job_id, 1_000).unwrap());
            assert_eq!(
                status(&conn, &job_id).unwrap().next_attempt_ms,
                waiting.next_attempt_ms
            );

            // Once that wait is over, a transient failure is reported as such.
            let later = || waiting.next_attempt_ms;
            let retried = claim_batch(&conn, &job_id, "worker", 30_000, &later)
                .unwrap()
                .unwrap();
            record_failure(
                &conn,
                &retried.lease,
                DeliveryFailure::Transient,
                None,
                &later,
            )
            .unwrap();
            assert_eq!(
                status(&conn, &job_id).unwrap().failure.as_deref(),
                Some("transient")
            );
        }
    }

    /// An older build's rate limit is shortened as the collector starts, but
    /// a 429 without Retry-After then backs off on the full rate-limit
    /// schedule again, from the attempts the job kept: the clamp costs one
    /// early request per start.
    #[test]
    fn a_clamped_old_rate_limit_backs_off_fully_on_the_next_429() {
        let (_directory, conn, job_id) = windowed_job(2);
        let store = feed::store(&conn).unwrap();
        prepare_batch_from(&conn, &store, &job_id, 0, 3, PublishedLimits::default()).unwrap();
        // As an older build left it: ten attempts, an hour's wait, labeled
        // transient.
        conn.execute(
            "UPDATE delivery_jobs SET failure='transient',attempts=10,next_attempt_ms=3600000 WHERE id=?",
            [&job_id],
        )
        .unwrap();
        assert!(clamp_retry_wait(&conn, &job_id, 0).unwrap());
        let clock = || TRANSIENT_BACKOFF_CEILING_MS;
        let claim = claim_batch(&conn, &job_id, "worker", 30_000, &clock)
            .unwrap()
            .unwrap();
        persisted(&conn, &claim, &clock);
        record_failure(
            &conn,
            &claim.lease,
            DeliveryFailure::RateLimited,
            None,
            &clock,
        )
        .unwrap();
        let limited = status(&conn, &job_id).unwrap();
        assert_eq!(limited.failure.as_deref(), Some("rate_limited"));
        assert_eq!(limited.attempts, 11);
        // 2^11 s, past the transient ceiling, until the next start clamps it.
        assert!(limited.next_attempt_ms - TRANSIENT_BACKOFF_CEILING_MS >= 2_048_000);
        assert!(clamp_retry_wait(&conn, &job_id, TRANSIENT_BACKOFF_CEILING_MS).unwrap());
        assert_eq!(
            status(&conn, &job_id).unwrap().next_attempt_ms,
            2 * TRANSIENT_BACKOFF_CEILING_MS
        );
    }

    /// A transient or rate-limited wait an older build stored, out to an
    /// hour, is brought within the transient ceiling when the collector
    /// starts; a short wait and a paused job are left alone.
    #[test]
    fn a_long_stored_transient_wait_is_clamped_to_the_ceiling() {
        let (_directory, conn, job_id) = windowed_job(2);
        let set = |failure: &str, next: i64| {
            conn.execute(
                "UPDATE delivery_jobs SET failure=?1,next_attempt_ms=?2 WHERE id=?3",
                params![failure, next, &job_id],
            )
            .unwrap();
        };
        let now = 10_000;
        set("transient", now + 3_600_000);
        assert!(clamp_retry_wait(&conn, &job_id, now).unwrap());
        assert_eq!(
            status(&conn, &job_id).unwrap().next_attempt_ms,
            now + TRANSIENT_BACKOFF_CEILING_MS
        );
        // Already within the ceiling.
        assert!(!clamp_retry_wait(&conn, &job_id, now).unwrap());
        set("transient", now + 60_000);
        assert!(!clamp_retry_wait(&conn, &job_id, now).unwrap());
        assert_eq!(
            status(&conn, &job_id).unwrap().next_attempt_ms,
            now + 60_000
        );

        set("rate_limited", now + 3_600_000);
        assert!(clamp_retry_wait(&conn, &job_id, now).unwrap());
        assert_eq!(
            status(&conn, &job_id).unwrap().next_attempt_ms,
            now + TRANSIENT_BACKOFF_CEILING_MS
        );
        set("rate_limited", now + 10_000);
        assert!(!clamp_retry_wait(&conn, &job_id, now).unwrap());

        set("transient", now + 3_600_000);
        pause_job(&conn, &job_id).unwrap();
        assert!(!clamp_retry_wait(&conn, &job_id, now).unwrap());
        assert_eq!(
            status(&conn, &job_id).unwrap().next_attempt_ms,
            now + 3_600_000
        );
    }

    /// With a published limit of 500 records and enough eligible changes, a
    /// default job prepares a full 500-record batch: the scan budget does not
    /// stop it at the default 400 changes.
    #[test]
    fn a_published_record_limit_fills_a_full_batch() {
        // Bootstrap caps its batches lower; the published limit is the one
        // a caught-up job fills.
        let (_directory, conn, job_id) = job_with(0, DeliveryLimits::default());
        let store = feed::store(&conn).unwrap();
        let published = PublishedLimits {
            max_records: Some(500),
            max_request_bytes: None,
        };
        let bootstrap = prepare_batch_from(&conn, &store, &job_id, 0, 1, published).unwrap();
        assert!(bootstrap.bootstrap_complete && bootstrap.batch_id.is_none());
        for n in 0..600 {
            test_evidence(&conn).execute("INSERT INTO session_events(source,session_id,event_uid,ts_ms,role,kind,text) VALUES ('claude','session',?1,42,'user','text','window')", [format!("event-{n}")]).unwrap();
        }
        let store = feed::store(&conn).unwrap();
        let batch_id = prepare_batch_from(&conn, &store, &job_id, 0, 1, published)
            .unwrap()
            .batch_id
            .unwrap();
        let records: i64 = conn
            .query_row(
                "SELECT records FROM delivery_batches WHERE id=?",
                [&batch_id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(records, 500);
    }

    /// A session job over `sessions`, each a member with `events` session
    /// events of its own, selecting `kinds`, with batches of two records.
    fn windowed_session_job(
        sessions: &[&str],
        events: usize,
        kinds: &[&str],
    ) -> (tempfile::TempDir, Connection, String) {
        let directory = tempfile::tempdir().unwrap();
        let conn = open_db(&directory.path().join("history.db")).unwrap();
        for session in sessions {
            for n in 0..events {
                crate::history::delivery::test_evidence(&conn).execute("INSERT INTO session_events(source,session_id,event_uid,ts_ms,role,kind,text) VALUES ('claude',?1,?2,42,'user','text','window')", params![session, format!("{session}-{n}")]).unwrap();
            }
        }
        let config = DeliveryJobConfig {
            destination_id: "fixture".into(),
            instance_id: "window".into(),
            account_id: "fixture-account".into(),
            mapping_version: "1".into(),
            selection: ExportSelection {
                all_sources: true,
                kinds: kinds.iter().map(|kind| (*kind).into()).collect(),
                ..ExportSelection::default()
            },
            limits: DeliveryLimits {
                max_batch_records: 2,
                ..DeliveryLimits::default()
            },
        };
        let job = create_session_job(&conn, &config, 0).unwrap().job_id;
        for session in sessions {
            set_job_session(&conn, &job, &member(session), true).unwrap();
        }
        (directory, conn, job)
    }
    fn member(session: &str) -> SessionIdentity {
        SessionIdentity {
            source: "claude".into(),
            session_id: session.into(),
        }
    }
    /// The records of every batch the job holds unresolved.
    fn unresolved_records(conn: &Connection, job_id: &str) -> Vec<HistoryExportRecord> {
        conn.prepare(&format!("SELECT payload FROM delivery_batches WHERE job_id=? AND state IN {UNRESOLVED} ORDER BY journal_end,seq"))
            .unwrap()
            .query_map([job_id], |r| r.get::<_, String>(0))
            .unwrap()
            .flat_map(|payload| {
                serde_json::from_str::<HistoryExportBatch>(&payload.unwrap())
                    .unwrap()
                    .records
            })
            .collect()
    }

    /// A session job's backfill fills a window of batches that all end at the
    /// job's feed position. They are claimed in preparation order; the
    /// acknowledged position passes their shared end only once every one of
    /// them resolved, and an acknowledgment while an earlier one is still in
    /// flight keeps the job's retry count.
    #[test]
    fn a_session_window_shares_its_feed_end_and_resolves_in_claim_order() {
        let (_directory, conn, job_id) = windowed_session_job(&["session"], 6, &["session_event"]);
        let store = feed::store(&conn).unwrap();
        let none = PublishedLimits::default();
        let ids: Vec<String> = (0..3)
            .map(|_| {
                prepare_batch_from(&conn, &store, &job_id, 0, 3, none)
                    .unwrap()
                    .batch_id
                    .unwrap()
            })
            .collect();
        assert_eq!(ids.iter().collect::<HashSet<_>>().len(), 3);
        let end = end_of(&conn, &ids[0]);
        assert!(ids.iter().all(|id| end_of(&conn, id) == end));
        // A full window prepares nothing more and names its oldest batch.
        let full = prepare_batch_from(&conn, &store, &job_id, 0, 3, none).unwrap();
        assert_eq!(full.batch_id.as_ref(), Some(&ids[0]));
        assert_eq!(full.scanned_records, 0);

        let clock = || 1_000;
        let first = claim_batch(&conn, &job_id, "worker", 30_000, &clock)
            .unwrap()
            .unwrap();
        let second = claimed(claim_next(&conn, &first.lease, &clock).unwrap());
        let third = claimed(claim_next(&conn, &first.lease, &clock).unwrap());
        let order: Vec<&String> = [&first, &second, &third]
            .iter()
            .map(|claim| &claim.batch.batch_id)
            .collect();
        assert_eq!(order, ids.iter().collect::<Vec<_>>());
        for claim in [&first, &second, &third] {
            persisted(&conn, claim, &clock);
        }
        // The second is acknowledged while the first is in flight: the
        // first may still fail, so the window's attempt stands, and the
        // position stays before the end they share.
        assert!(
            settle(&conn, &second.lease, &accepted(&second), &clock)
                .unwrap()
                .complete
        );
        let waiting = status(&conn, &job_id).unwrap();
        assert_eq!(waiting.attempts, 1);
        assert_eq!(waiting.acknowledged_cursor, 0);
        record_failure(
            &conn,
            &first.lease,
            DeliveryFailure::Transient,
            None,
            &clock,
        )
        .unwrap();
        assert!(
            settle(&conn, &third.lease, &accepted(&third), &clock)
                .unwrap()
                .complete
        );
        let failed = status(&conn, &job_id).unwrap();
        assert_eq!(failed.failure.as_deref(), Some("transient"));
        assert_eq!(failed.attempts, 1);
        assert_eq!(failed.acknowledged_cursor, 0);
        // Receipts ending where the failed batch ends may go: it carries
        // that end itself.
        compact_receipts(&conn, 100).unwrap();

        // The retry claims the failed batch alone; once it is acknowledged
        // the position reaches the shared end.
        let later = || failed.next_attempt_ms;
        let retried = claim_batch(&conn, &job_id, "worker", 30_000, &later)
            .unwrap()
            .unwrap();
        assert_eq!(retried.batch.batch_id, ids[0]);
        assert!(matches!(
            claim_next(&conn, &retried.lease, &later).unwrap(),
            NextClaim::Empty
        ));
        assert!(
            settle(&conn, &retried.lease, &accepted(&retried), &later)
                .unwrap()
                .complete
        );
        let caught_up = status(&conn, &job_id).unwrap();
        assert_eq!(caught_up.failure, None);
        assert_eq!(caught_up.attempts, 0);
        assert_eq!(caught_up.acknowledged_cursor, end);
        assert_eq!(caught_up.acknowledged_records, 6);
    }

    /// Under one membership each change has one path that sends it, so a
    /// window of backfill batches never repeats a change: an edge between
    /// two members, which both their backfills reach, is in exactly one
    /// batch.
    #[test]
    fn a_session_window_holds_each_change_once() {
        let (_directory, conn, job_id) =
            windowed_session_job(&["parent", "child"], 5, &["session_event", "relationship"]);
        // Edges written before both members were added: the child's
        // backfill owns them.
        conn.execute("DELETE FROM delivery_session_members", [])
            .unwrap();
        let evidence = test_evidence(&conn);
        let tx = evidence.unchecked_transaction().unwrap();
        for n in 0..5 {
            tx.execute("INSERT INTO session_relationships(source,parent_session_id,relationship_uid,child_session_id,relationship,identity_status,evidence_kind,created_ms,updated_ms) VALUES('claude','parent',?1,'child','delegation','observed','fixture',1,1)", [format!("edge-{n}")]).unwrap();
        }
        tx.commit().unwrap();
        set_job_session(&conn, &job_id, &member("parent"), true).unwrap();
        set_job_session(&conn, &job_id, &member("child"), true).unwrap();
        let store = feed::store(&conn).unwrap();
        loop {
            let prepared = prepare_batch_from(
                &conn,
                &store,
                &job_id,
                0,
                worker::MAX_IN_FLIGHT,
                PublishedLimits::default(),
            )
            .unwrap();
            if prepared.batch_id.is_none() && prepared.bootstrap_complete {
                break;
            }
        }
        let records = unresolved_records(&conn, &job_id);
        let revisions: HashSet<&String> =
            records.iter().map(|record| &record.revision_id).collect();
        assert_eq!(revisions.len(), records.len());
        assert_eq!(
            records
                .iter()
                .filter(|record| record.kind == "relationship")
                .count(),
            5
        );
        assert_eq!(records.len(), 15);
        let batches: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM delivery_batches WHERE job_id=?",
                [&job_id],
                |r| r.get(0),
            )
            .unwrap();
        assert!(batches >= 8, "{batches}");
    }

    /// A membership change while batches are unresolved restarts a
    /// member's backfill under the new membership. Until the batches
    /// prepared before the change resolve, the new backfill skips every
    /// revision they hold; batches prepared since are never read, and the
    /// change is forgotten once the earlier batches resolve, whatever is
    /// still unresolved after them.
    #[test]
    fn a_membership_change_skips_what_unresolved_batches_hold() {
        let (_directory, conn, job_id) = windowed_session_job(&["session"], 6, &["session_event"]);
        let store = feed::store(&conn).unwrap();
        let none = PublishedLimits::default();
        let first = prepare_batch_from(&conn, &store, &job_id, 0, 4, none)
            .unwrap()
            .batch_id
            .unwrap();
        let changed = |conn: &Connection| -> i64 {
            conn.query_row(
                "SELECT membership_seq FROM delivery_session_jobs WHERE job_id=?",
                [&job_id],
                |r| r.get(0),
            )
            .unwrap()
        };
        let seq_of = |id: &str| -> i64 {
            conn.query_row("SELECT seq FROM delivery_batches WHERE id=?", [id], |r| {
                r.get(0)
            })
            .unwrap()
        };
        assert_eq!(changed(&conn), 0);
        set_job_session(&conn, &job_id, &member("session"), false).unwrap();
        set_job_session(&conn, &job_id, &member("session"), true).unwrap();
        assert_eq!(changed(&conn), seq_of(&first));
        for _ in 0..2 {
            prepare_batch_from(&conn, &store, &job_id, 0, 4, none)
                .unwrap()
                .batch_id
                .unwrap();
        }
        let records = unresolved_records(&conn, &job_id);
        let events: Vec<&str> = records
            .iter()
            .map(|record| record.payload["event_uid"].as_str().unwrap())
            .collect();
        assert_eq!(
            events,
            [
                "session-0",
                "session-1",
                "session-2",
                "session-3",
                "session-4",
                "session-5"
            ]
        );
        assert!(prepare_batch_from(&conn, &store, &job_id, 0, 4, none)
            .unwrap()
            .batch_id
            .is_none());

        // The batch prepared before the change resolves: the change is
        // forgotten while the two prepared after it are still unresolved.
        let clock = || 1_000;
        let claim = claim_batch(&conn, &job_id, "worker", 30_000, &clock)
            .unwrap()
            .unwrap();
        assert_eq!(claim.batch.batch_id, first);
        persisted(&conn, &claim, &clock);
        settle(&conn, &claim.lease, &accepted(&claim), &clock).unwrap();
        prepare_batch_from(&conn, &store, &job_id, 0, 4, none).unwrap();
        assert_eq!(changed(&conn), 0);
        assert_eq!(unresolved_records(&conn, &job_id).len(), 4);
    }

    /// A batch narrowed at claim takes the place in claim order of the batch
    /// it replaces, so acknowledging a sibling claimed after it keeps the
    /// job's backoff while the narrowed batch is still in flight.
    #[test]
    fn a_narrowed_batch_keeps_its_place_in_claim_order() {
        let sessions = ["s0", "s1", "s2", "s3", "s4", "s5"];
        let (_directory, conn, job_id) = windowed_session_job(&sessions, 1, &["session_event"]);
        let store = feed::store(&conn).unwrap();
        let none = PublishedLimits::default();
        for _ in 0..3 {
            prepare_batch_from(&conn, &store, &job_id, 0, 3, none)
                .unwrap()
                .batch_id
                .unwrap();
        }
        let clock = || 1_000;
        let first = claim_batch(&conn, &job_id, "worker", 30_000, &clock)
            .unwrap()
            .unwrap();
        assert_eq!(first.batch.records.len(), 2);
        persisted(&conn, &first, &clock);
        record_failure(
            &conn,
            &first.lease,
            DeliveryFailure::Transient,
            None,
            &clock,
        )
        .unwrap();
        let failed = status(&conn, &job_id).unwrap();
        assert_eq!(failed.attempts, 1);
        // One of the failed batch's members leaves, so its retry is narrowed.
        let leaving = first.batch.records[0].session_id.clone().unwrap();
        set_job_session(&conn, &job_id, &member(&leaving), false).unwrap();

        let later = || failed.next_attempt_ms;
        let narrowed = claim_batch(&conn, &job_id, "worker", 30_000, &later)
            .unwrap()
            .unwrap();
        assert_ne!(narrowed.batch.batch_id, first.batch.batch_id);
        assert_eq!(narrowed.batch.records.len(), 1);
        let sibling = claimed(claim_next(&conn, &narrowed.lease, &later).unwrap());
        for claim in [&narrowed, &sibling] {
            persisted(&conn, claim, &later);
        }
        assert!(
            settle(&conn, &sibling.lease, &accepted(&sibling), &later)
                .unwrap()
                .complete
        );
        let waiting = status(&conn, &job_id).unwrap();
        assert_eq!(waiting.attempts, 2);
        assert_eq!(waiting.failure.as_deref(), Some("transient"));
        assert!(
            settle(&conn, &narrowed.lease, &accepted(&narrowed), &later)
                .unwrap()
                .complete
        );
        let recovered = status(&conn, &job_id).unwrap();
        assert_eq!(recovered.attempts, 0);
        assert_eq!(recovered.failure, None);
    }
}
