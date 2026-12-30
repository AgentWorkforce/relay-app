//! What the collector asks Cloud when the History it uploads to stops
//! taking uploads: a new session, and whether the workspace's History moved.
//!
//! Cloud is asked only when the History refused the session or the uploads, or
//! has taken nothing for `SUSTAINED_FAILURE_MS`. A missing route never asks the
//! person to sign in: it is an old address or a deploy, and Cloud knows which.
//! The install moves only to an origin Cloud itself names for the same
//! organization, workspace and Cloud user.
//! An outage, of the History or of Cloud, names no other origin and moves
//! nothing.

use super::super::bridge;
use super::*;
use crate::history::cloud::StoredAuth;
use crate::history::delivery_status::retry_failure_is_sustained;

/// Renews the job's session, or records a move to the History Cloud names
/// now. `true` when a move was recorded: this run stops, since the install's
/// recovery applies the move with no collector running, and `cancelled` is set
/// so that no other pass or lane sends to the old History meanwhile. A pass that
/// runs `before_exit` belongs to setup, which has just asked Cloud, so it
/// never moves.
///
/// Refuses a stored session for another destination. Without a readable one
/// nothing can be sent, so the job never fails in a way that would ask Cloud:
/// it is renewed as a refused session is, and the pass goes on only with one.
pub(super) fn renew_or_move(
    conn: &Connection,
    directory: &Path,
    config: &Config,
    job: &delivery::JobCheck,
    before_exit: bool,
    cancelled: &AtomicBool,
) -> Result<bool> {
    let stored = || destination::selected_account(Some(&config.history_url));
    let account = stored();
    let without_session = account.is_err().then(|| delivery::JobCheck {
        state: "blocked".into(),
        failure: Some("authentication_required".into()),
        config: job.config.clone(),
    });
    if let Ok(account) = account {
        ensure!(account == config.delivery_account, "wrong destination");
    }
    let job = without_session.as_ref().unwrap_or(job);
    let moved =
        match recover_authentication_of(conn, directory, config, job, || renew_session(config))? {
            Some(session) => Some(session),
            None => moved_after_failures(conn, config, job, now(), || ask_for_move(config))?,
        };
    let recorded = match moved {
        Some(session) if !before_exit => record_move(conn, directory, config, &session)?,
        _ => false,
    };
    if recorded {
        cancelled.store(true, Ordering::Relaxed);
    } else if without_session.is_some() {
        ensure!(stored()? == config.delivery_account, "wrong destination");
    }
    Ok(recorded)
}

/// Applies a move this run recorded, once its threads have ended and while it
/// still owns the collector lock, so the install is not left waiting for its
/// next start, then hands over to a collector that uploads there: one started
/// from a terminal has no supervisor to start it. A run asked to stop stays
/// stopped, and a collector someone else starts first wins the handover.
pub(super) fn finish_move(directory: &Path, startup_id: &str) {
    if !bridge::change_pending(directory) {
        return;
    }
    apply_move(directory);
    if !stop_requested(directory, startup_id)
        && detached::spawn_replacement_handoff(directory, startup_id).is_err()
    {
        let _ = writeln!(
            std::io::stderr(),
            "Uploads could not restart by themselves. Start them again."
        );
    }
}

/// Another control action holding the install, or a failure here, leaves the
/// durable plan for the next start.
fn apply_move(directory: &Path) {
    let applied = bridge::control_lock(directory).and_then(|_control| bridge::recover(directory));
    if applied.is_err() {
        let _ = writeln!(
            std::io::stderr(),
            "The move to the workspace's current history server will finish at the next start."
        );
    }
}

/// The session of the History the workspace moved to, when `ask` finds one for
/// a job whose uploads have failed for long enough, or were refused as nothing
/// this History takes. A History that answers 404 for its upload route, or
/// nothing at all, never refuses the session, so the job stays active on
/// `transient`; one that answers it 405, 410 or 501 blocks the job on
/// `unsupported_evidence`, now or under an earlier build.
fn moved_after_failures(
    conn: &Connection,
    config: &Config,
    job: &delivery::JobCheck,
    now_ms: i64,
    ask: impl FnOnce() -> Result<Renewal>,
) -> Result<Option<StoredAuth>> {
    let failing = match (job.state.as_str(), job.failure.as_deref()) {
        ("blocked", Some("unsupported_evidence")) => true,
        ("active", Some("transient")) => {
            let status = delivery::status(conn, &config.job_id)?;
            retry_failure_is_sustained(
                status.attempts,
                status.last_acknowledged_ms,
                status.oldest_pending_ms,
                now_ms,
            )
        }
        _ => false,
    };
    if !failing {
        return Ok(None);
    }
    // Everything but a move leaves the job to its own retries.
    Ok(match ask() {
        Ok(Renewal::Moved(session)) => Some(session),
        _ => None,
    })
}

/// Records the move under the install's control lock: the new session first,
/// then the plan. `false` when another control action holds the install or
/// changed it since this run read it; Cloud is asked again later.
fn record_move(
    conn: &Connection,
    directory: &Path,
    config: &Config,
    session: &StoredAuth,
) -> Result<bool> {
    let Ok(_control) = bridge::control_lock(directory) else {
        return Ok(false);
    };
    let current = read_config(directory)?;
    if current.job_id != config.job_id
        || current.history_url != config.history_url
        || bridge::change_pending(directory)
    {
        return Ok(false);
    }
    cloud::save_auth(session)?;
    bridge::plan_move(conn, directory, current, &session.base_url)?;
    record_renewal_failure(directory, None);
    let _ = writeln!(
        std::io::stderr(),
        "The workspace's history server changed; uploads are moving to it."
    );
    Ok(true)
}

/// A job blocked because its `rth_*` session died resumes by itself when Agent
/// Relay's own sign-in can issue a new session, so an unattended machine does
/// not need anyone to log in again. Otherwise the job stays blocked on
/// `authentication_required`, and why renewal failed is kept in
/// `renewal.json` for `status --json` to report.
#[cfg(test)]
pub(super) fn recover_authentication(
    conn: &Connection,
    directory: &Path,
    config: &Config,
    renew: impl FnOnce() -> Result<Renewal>,
) -> Result<Option<StoredAuth>> {
    let job = delivery::job_check(conn, &config.job_id)?;
    recover_authentication_of(conn, directory, config, &job, renew)
}
/// Renews for the job the pass already read. The session it returns is for
/// the History the workspace moved to; the job stays blocked until the move.
fn recover_authentication_of(
    conn: &Connection,
    directory: &Path,
    config: &Config,
    job: &delivery::JobCheck,
    renew: impl FnOnce() -> Result<Renewal>,
) -> Result<Option<StoredAuth>> {
    if job.state != "blocked" || job.failure.as_deref() != Some("authentication_required") {
        return Ok(None);
    }
    match renew() {
        Ok(Renewal::Renewed(_)) => {
            // The receiver kept the dead session between passes.
            receiver_state().forget_session();
            record_renewal_failure(directory, None);
            delivery::retry_job(conn, &config.job_id)?;
        }
        Ok(Renewal::Moved(session)) => return Ok(Some(session)),
        Ok(Renewal::Busy | Renewal::Unmoved) => {}
        Ok(Renewal::Failed(failure)) => {
            // Logged once per cause, not on every pass that finds it.
            if record_renewal_failure(directory, Some(failure)) {
                let _ = writeln!(std::io::stderr(), "{}", renewal_failure_message(failure));
            }
        }
        // Keep diagnostics free of URLs, credentials and response bodies.
        Err(_) => {
            let _ = writeln!(
                std::io::stderr(),
                "Upload sign-in could not be renewed from Agent Relay. Sign in again to resume uploads."
            );
        }
    }
    Ok(None)
}
/// Records `failure` (`None` clears it); `true` when it changed.
fn record_renewal_failure(directory: &Path, failure: Option<RenewalFailure>) -> bool {
    if renewal_failure(directory) == failure {
        return false;
    }
    match failure {
        Some(failure) => {
            let _ = save_json(
                &directory.join(RENEWAL_REPORT),
                &json!({"failure": failure.code(), "at_ms": now()}),
            );
        }
        None => {
            let _ = fs::remove_file(directory.join(RENEWAL_REPORT));
        }
    }
    true
}
/// Least gap between asking Cloud to renew, so a Cloud that keeps refusing
/// is not asked on every pass. Finding no sign-in, or another process
/// rotating the session, asks nothing, so neither starts the gap: a session
/// the core has just refreshed renews on the next pass.
const RENEWAL_INTERVAL: Duration = Duration::from_secs(5 * 60);
type LastAsked = std::sync::Mutex<Option<Instant>>;
fn renew_session(config: &Config) -> Result<Renewal> {
    static LAST_ASKED: LastAsked = LastAsked::new(None);
    ask_cloud(config, &LAST_ASKED, |api_url, bearer| {
        renew_from(config, api_url, bearer, false)
    })
}
/// Asks Cloud which History the workspace uses now, and for a session only
/// when it is another one: a History outage asks one read per interval of
/// Cloud, and issues nothing. While a refresh holds the rotation lock nothing
/// is asked, so the next pass tries again.
fn ask_for_move(config: &Config) -> Result<Renewal> {
    static LAST_ASKED: LastAsked = LastAsked::new(None);
    ask_cloud(config, &LAST_ASKED, |api_url, bearer| {
        renew_from(config, api_url, bearer, true)
    })
}
fn renew_from(
    config: &Config,
    api_url: &str,
    bearer: &str,
    only_if_moved: bool,
) -> Result<Renewal> {
    cloud::renew_workspace_session(
        api_url,
        bearer,
        &config.workspace_id,
        &config.history_url,
        &config.org_id,
        &config.account_id,
        only_if_moved,
    )
}
fn ask_cloud(
    config: &Config,
    last_asked: &LastAsked,
    ask: impl FnOnce(&str, &str) -> Result<Renewal>,
) -> Result<Renewal> {
    let api_url = cloud::cloud_api_url(Some(&format!("{}/cloud", config.site_url)))?;
    let Some(bearer) = cloud::renewal_bearer(&api_url) else {
        return Ok(Renewal::Failed(RenewalFailure::NoCloudSession));
    };
    ask_at_most_every(last_asked, RENEWAL_INTERVAL, || ask(&api_url, &bearer))
}
/// Runs `ask` unless Cloud was last asked within `interval`; a `Busy`
/// answer asked nothing, so it leaves the last time as it was.
pub(super) fn ask_at_most_every(
    last_asked: &LastAsked,
    interval: Duration,
    ask: impl FnOnce() -> Result<Renewal>,
) -> Result<Renewal> {
    let mut last = last_asked.lock().unwrap_or_else(|e| e.into_inner());
    if last.is_some_and(|at| at.elapsed() < interval) {
        return Ok(Renewal::Busy);
    }
    let renewal = ask()?;
    if !matches!(renewal, Renewal::Busy) {
        *last = Some(Instant::now());
    }
    Ok(renewal)
}

#[cfg(test)]
mod tests;
