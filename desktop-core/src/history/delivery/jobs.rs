//! Stored job configuration, lifecycle and scheduling reads.
use super::*;

/// `selection` without the [`RETIRED_KINDS`] an older build selected.
fn drop_retired_kinds(selection: &mut ExportSelection) {
    selection
        .kinds
        .retain(|kind| !RETIRED_KINDS.contains(&kind.as_str()));
}

/// A stored job configuration, with the limits it runs under.
pub(super) fn stored_config(text: &str) -> Result<DeliveryJobConfig> {
    let mut config: DeliveryJobConfig = serde_json::from_str(text)?;
    config.limits = config.limits.effective();
    drop_retired_kinds(&mut config.selection);
    Ok(config)
}

#[derive(Debug)]
pub(super) struct Job {
    pub(super) id: String,
    pub(super) config: DeliveryJobConfig,
    pub(super) generation: i64,
    pub(super) state: String,
    /// The feed revision this job has accounted for: every change at or below
    /// it is in a batch or was not eligible.
    pub(super) cursor: i64,
    /// An all-sources job has drained the feed to its head at least once.
    pub(super) caught_up: bool,
}
pub(super) fn job(conn: &Connection, id: &str) -> Result<Job> {
    let value = conn
        .query_row(
            "SELECT config_json,generation,state,journal_cursor,bootstrap_done FROM delivery_jobs WHERE id=?",
            [id],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get::<_, bool>(4)?,
                ))
            },
        )
        .optional()?
        .context("delivery job not found")?;
    Ok(Job {
        id: id.into(),
        config: stored_config(&value.0)?,
        generation: value.1,
        state: value.2,
        cursor: value.3,
        caught_up: value.4,
    })
}
pub(super) fn identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 200
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.:/@".contains(&b))
}
fn validate(config: &DeliveryJobConfig) -> Result<()> {
    for value in [
        &config.destination_id,
        &config.instance_id,
        &config.account_id,
        &config.mapping_version,
    ] {
        ensure!(
            identifier(value),
            "delivery identifiers must be nonempty non-secret labels (maximum 200 characters)"
        );
    }
    let selection = &config.selection;
    ensure!(
        selection.all_sources || !selection.sources.is_empty() || !selection.sessions.is_empty(),
        "explicit export source/session selection required"
    );
    ensure!(
        !selection.kinds.is_empty()
            && selection
                .kinds
                .iter()
                .all(|kind| SUPPORTED_KINDS.contains(&kind.as_str())),
        "unsupported or empty export evidence selection"
    );
    ensure!(
        serde_json::to_vec(config)?.len() <= 65_536,
        "delivery configuration too large"
    );
    let limits = &config.limits;
    ensure!(
        (1..=10_000).contains(&limits.max_batch_records),
        "invalid batch record limit"
    );
    ensure!(
        (512..=16_777_216).contains(&limits.max_batch_bytes),
        "invalid batch byte limit"
    );
    ensure!(
        (1..=10_000).contains(&limits.max_scan_records),
        "invalid scan record limit"
    );
    ensure!(
        (1..=33_554_432).contains(&limits.max_prepared_bytes),
        "invalid prepared payload limit"
    );
    Ok(())
}

/// Explicitly enables delivery. Repeating an identical configuration is
/// idempotent. Existing credentials or plugin installation never create jobs.
pub fn create_job(
    conn: &Connection,
    config: &DeliveryJobConfig,
    now_ms: i64,
) -> Result<DeliveryStatus> {
    create_job_inner(conn, config, now_ms, false)
}

pub(super) fn create_job_inner(
    conn: &Connection,
    config: &DeliveryJobConfig,
    now_ms: i64,
    scoped: bool,
) -> Result<DeliveryStatus> {
    let mut config = config.clone();
    drop_retired_kinds(&mut config.selection);
    let config = &config;
    validate(config)?;
    ensure!(now_ms >= 0, "invalid clock");
    let tx = write_transaction(conn)?;
    // A session job follows the feed from its head: its members' history
    // arrives through their own backfills.
    let head = if scoped {
        feed::head(conn)?.revision
    } else {
        0
    };
    let existing: Option<String> = tx.query_row("SELECT id FROM delivery_jobs WHERE destination_id=? AND instance_id=? AND account_id=? AND state <> 'cancelled'", params![config.destination_id,config.instance_id,config.account_id], |row| row.get(0)).optional()?;
    if let Some(id) = existing {
        ensure!(
            is_session_job(&tx, &id)? == scoped,
            "delivery selection mode changed; cancel the old generation first"
        );
        ensure!(job(&tx,&id)?.config == *config, "delivery configuration changed; explicitly cancel the old generation before creating a new one");
        tx.commit()?;
        return status(conn, &id);
    }
    let count: i64 = tx.query_row(
        "SELECT COUNT(*) FROM delivery_jobs WHERE state <> 'cancelled' AND id NOT IN (SELECT job_id FROM delivery_live_lanes)",
        [],
        |row| row.get(0),
    )?;
    ensure!(count < 32, "maximum active delivery jobs reached");
    let id: String = tx.query_row("SELECT lower(hex(randomblob(16)))", [], |row| row.get(0))?;
    let generation: i64 = tx.query_row("SELECT COALESCE(MAX(generation),0)+1 FROM delivery_jobs WHERE destination_id=? AND instance_id=? AND account_id=?", params![config.destination_id,config.instance_id,config.account_id], |row| row.get(0))?;
    tx.execute("INSERT INTO delivery_jobs(id,destination_id,instance_id,account_id,generation,config_json,state,created_ms,journal_cursor,bootstrap_done) VALUES (?,?,?,?,?,?,'active',?,?,?)", params![id,config.destination_id,config.instance_id,config.account_id,generation,serde_json::to_string(config)?,now_ms,head,scoped])?;
    if scoped {
        tx.execute(
            "INSERT INTO delivery_session_jobs(job_id) VALUES (?)",
            [&id],
        )?;
    }
    tx.commit()?;
    status(conn, &id)
}

/// What a worker needs to decide whether to step a job: its state, when it
/// may next be attempted, and its configuration. Unlike [`status`], it reads
/// no feed.
pub(crate) struct Schedule {
    pub state: String,
    pub next_attempt_ms: i64,
    pub config: DeliveryJobConfig,
}
pub(crate) fn schedule(conn: &Connection, job_id: &str) -> Result<Schedule> {
    let (state, next_attempt_ms, config): (String, i64, String) = conn.query_row(
        "SELECT state,next_attempt_ms,config_json FROM delivery_jobs WHERE id=?",
        [job_id],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    Ok(Schedule {
        state,
        next_attempt_ms,
        config: stored_config(&config)?,
    })
}

pub fn list_jobs(conn: &Connection) -> Result<Vec<DeliveryStatus>> {
    job_ids(conn)?
        .iter()
        .filter_map(|id| match live_lane::is_lane(conn, id) {
            Ok(true) => None,
            Ok(false) => Some(status(conn, id)),
            Err(error) => Some(Err(error)),
        })
        .collect()
}
/// Every job's id, in [`list_jobs`] order, without reading its status.
pub(crate) fn job_ids(conn: &Connection) -> Result<Vec<String>> {
    Ok(conn
        .prepare("SELECT id FROM delivery_jobs ORDER BY created_ms,id")?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?)
}

enum JobTransition {
    Pause,
    Resume,
}
fn change_state(
    conn: &Connection,
    job_id: &str,
    transition: JobTransition,
) -> Result<DeliveryStatus> {
    let tx = write_transaction(conn)?;
    let existing = job(&tx, job_id)?;
    ensure!(existing.state != "cancelled", "delivery job is cancelled");
    // Older versions allowed blocked -> paused. Preserve that recorded failure
    // as well as the current state until an explicit retry clears it. The
    // retried failures (`DeliveryFailure::retryable`) leave the job active,
    // so it pauses and resumes like any other.
    let permanent_failure: bool = tx.query_row(
        "SELECT failure IS NOT NULL AND failure NOT IN ('transient','rate_limited','legacy_uploader_active') FROM delivery_jobs WHERE id=?",
        [job_id], |row| row.get(0),
    )?;
    ensure!(
        !permanent_failure,
        "delivery job is blocked; retry explicitly"
    );
    let state = match transition {
        JobTransition::Pause => {
            ensure!(
                matches!(existing.state.as_str(), "active" | "paused"),
                "only active or paused jobs can pause; retry blocked jobs explicitly"
            );
            "paused"
        }
        JobTransition::Resume => {
            ensure!(
                existing.state == "paused",
                "only a paused job can resume; retry blocked jobs explicitly"
            );
            "active"
        }
    };
    tx.execute("UPDATE delivery_jobs SET state=?,fence=fence+1,worker_id=NULL,lease_until_ms=NULL WHERE id=?",params![state,job_id])?;
    tx.execute(
        "UPDATE delivery_batches SET state='pending' WHERE job_id=? AND state='leased'",
        [job_id],
    )?;
    tx.commit()?;
    status(conn, job_id)
}
/// A job's state (`active`, `paused`, `blocked` or `cancelled`) and nothing
/// else: one indexed row, for a loop that checks it every second or so,
/// where [`status`] also counts the job's queue and unexamined changes.
pub fn job_state(conn: &Connection, job_id: &str) -> Result<String> {
    conn.query_row(
        "SELECT state FROM delivery_jobs WHERE id=?",
        [job_id],
        |row| row.get(0),
    )
    .optional()?
    .context("delivery job not found")
}
/// What a host checks before it drains a job: its state, failure and stored
/// configuration, from one indexed row. [`status`] also counts the job's
/// queue and scans the feed, which a check run before every pass does not
/// need; the drain reads the full status when it ends.
#[derive(Debug, Clone)]
pub struct JobCheck {
    pub state: String,
    pub failure: Option<String>,
    pub config: DeliveryJobConfig,
}
pub fn job_check(conn: &Connection, job_id: &str) -> Result<JobCheck> {
    let (state, failure, config): (String, Option<String>, String) = conn
        .query_row(
            "SELECT state,failure,config_json FROM delivery_jobs WHERE id=?",
            [job_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?
        .context("delivery job not found")?;
    Ok(JobCheck {
        state,
        failure,
        config: stored_config(&config)?,
    })
}
/// Pause an active job without clearing failures. Blocked jobs require explicit retry.
pub fn pause_job(conn: &Connection, job_id: &str) -> Result<DeliveryStatus> {
    change_state(conn, job_id, JobTransition::Pause)
}
/// Resume only a paused job. State and failure checks share the write transaction.
pub fn resume_job(conn: &Connection, job_id: &str) -> Result<DeliveryStatus> {
    change_state(conn, job_id, JobTransition::Resume)
}
/// Explicit discard, separate from pause. Already accepted remote data is not
/// deleted. A later create_job starts a new generation and historical backfill.
pub fn cancel_job(conn: &Connection, job_id: &str) -> Result<DeliveryStatus> {
    let tx = write_transaction(conn)?;
    job(&tx, job_id)?;
    tx.execute("UPDATE delivery_jobs SET state='cancelled',fence=fence+1,worker_id=NULL,lease_until_ms=NULL WHERE id=?",[job_id])?;
    tx.execute("UPDATE delivery_batches SET state='cancelled',payload=NULL,prepared=NULL WHERE job_id=? AND state IN ('pending','leased','retry_wait','blocked')",[job_id])?;
    tx.execute(
        "DELETE FROM delivery_conflict_attempts WHERE job_id=?",
        [job_id],
    )?;
    tx.execute("DELETE FROM delivery_quarantine WHERE job_id=?", [job_id])?;
    hold::drop_job(&tx, job_id)?;
    sessions::cancel(&tx, job_id)?;
    tx.commit()?;
    status(conn, job_id)
}
