//! Moving an install to the History Cloud names now, as a replayable change.
//!
//! The plan is written before the old generation is cancelled, so whichever
//! step a move stops at, recovery finishes it with the same sharing choice,
//! selected sessions and pause.
use super::*;
use crate::history::probe::history_destination::{cloud_named_origin, job_config};

/// Whether the install has a recorded change recovery has yet to apply.
pub(in crate::history::probe) fn change_pending(directory: &Path) -> bool {
    directory.join("sharing-change.json").exists()
}

/// The file that holds the install's configuration. A replayed change writes
/// here, so whatever it changes, a signed-out install stays signed out.
pub(in crate::history::probe) fn saved_config_path(directory: &Path) -> std::path::PathBuf {
    let [connected, signed_out] =
        ["config.json", "signed-out.json"].map(|name| directory.join(name));
    if !connected.exists() && signed_out.exists() {
        signed_out
    } else {
        connected
    }
}

/// Records the move of the install `config` describes to `history_url`. The
/// caller owns collector.lock and desktop.lock, and has saved the session for
/// `history_url`.
pub(in crate::history::probe) fn plan_move(
    conn: &Connection,
    directory: &Path,
    mut config: Config,
    history_url: &str,
) -> Result<()> {
    let old = delivery::list_jobs(conn)?
        .into_iter()
        .find(|job| job.job_id == config.job_id && job.state != "cancelled");
    // The job's own members are what it was allowed to upload. A job an older
    // build cancelled in a move it did not finish has none left; the install's
    // selection survives it.
    let selected = match &old {
        Some(job) if delivery::is_session_job(conn, &job.job_id)? => {
            delivery::job_selected_sessions(conn, &job.job_id)?
        }
        _ => selected(directory)?,
    };
    let moved_from = std::mem::replace(&mut config.history_url, history_url.to_owned());
    config.cloud_history_origin = cloud_named_origin(history_url, &config.site_url);
    let config = crate::history::delivery_status::validate_config(config)?;
    let plan = ChangePlan {
        job: job_config(&config.delivery_account, mode(&config) == SharingMode::All),
        selected: sharing_plan::without_subagents(conn, selected)?,
        excluded: excluded(conn)?.into_iter().collect(),
        user_excluded: Some(delivery::user_exclusions(conn)?),
        paused: old.is_some_and(|job| job.state == "paused"),
        delta: None,
        cloud_selection: None,
        moved_from: Some(moved_from),
        config,
    };
    save_json(&directory.join("sharing-change.json"), &plan)
}

/// Moves the install at once, for a sign-in, which owns both locks and has
/// authenticated: a signed-out install is connected again by the last step.
/// Returns the configuration it now has.
pub(in crate::history::probe) fn move_now(
    conn: &Connection,
    directory: &Path,
    config: Config,
    history_url: &str,
) -> Result<Config> {
    plan_move(conn, directory, config, history_url)?;
    recover(directory)?;
    let (saved, connected) = (saved_config_path(directory), directory.join("config.json"));
    if saved != connected {
        fs::rename(saved, connected)?;
    }
    read_config(directory)
}

/// Recovery for a start, which a signed-out install refuses: its plan waits
/// for the next sign-in. The credentials of a sign-out that stopped after its
/// fence are removed first.
pub(super) fn recover_connected(directory: &Path) -> Result<()> {
    if saved_config_path(directory) != directory.join("config.json") {
        retain_signed_out_install(directory)?;
    }
    read_config(directory)?;
    recover(directory)?;
    read_config(directory).map(|_| ())
}

/// Finishes a move the collector recorded and could not apply because this
/// sign-out held the install, so signing out leaves no plan behind. A failure
/// never keeps a person signed in: a plan that is left connects nothing
/// (`save_config`), and the History it names is returned, whose session the
/// sign-out revokes too. A pending session reset is not replayed here.
pub(super) fn finish_before_sign_out(directory: &Path) -> Option<String> {
    let plan = fs::read(directory.join("sharing-change.json")).ok()?;
    let plan: Value = serde_json::from_slice(&plan).ok()?;
    plan["moved_from"].as_str()?;
    if recover_change(directory).is_ok() {
        return None;
    }
    eprintln!(
        "The move to the workspace's current history server will finish at the next sign-in."
    );
    plan["config"]["history_url"].as_str().map(str::to_owned)
}

/// Revokes the session stored for `history_url`, if there is one: best effort,
/// since a History that does not answer never keeps a person signed in.
pub(super) fn revoke_session(history_url: &str) {
    if let Ok(Some(auth)) = crate::history::cloud::load_auth(Some(history_url)) {
        let token = auth.refresh_token.as_deref().unwrap_or(&auth.access_token);
        let _ = crate::history::cloud::history_agent()
            .timeout(Duration::from_secs(5))
            .redirects(0)
            .build()
            .post(&format!("{history_url}/v1/auth/token/revoke"))
            .send_json(json!({"token":token}));
    }
}

/// Saves the configuration `plan` leaves, where the install keeps it: a
/// signed-out one stays signed out. Once it names another History, the old
/// one's session and what its last renewal reported are not used again.
pub(super) fn save_config(directory: &Path, plan: &ChangePlan) -> Result<()> {
    save_json(&saved_config_path(directory), &plan.config)?;
    if let Some(moved_from) = &plan.moved_from {
        std::env::set_var("RELAYHISTORY_HOME", directory);
        crate::history::cloud::remove_auth(moved_from)?;
        let _ = fs::remove_file(directory.join(crate::history::delivery_status::RENEWAL_REPORT));
    }
    Ok(())
}
