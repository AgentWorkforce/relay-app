//! A sharing change Cloud has not confirmed yet (customer-success #12).
//!
//! A change that needs Cloud (deleting a chat's uploads, or restoring a
//! deleted one) is journaled to `sharing-change.json` and replayed until it
//! completes. Nothing local is committed before Cloud confirms it, so the
//! files beside such a plan are the last confirmed sharing state. Capture
//! and upload stay stopped while it waits. Three things keep a Cloud outage
//! from holding the install hostage:
//!
//! - replay backs off (1, 2, 4 … up to 60 minutes) instead of retrying on
//!   every supervisor tick;
//! - `sharing cancel` discards a change Cloud never confirmed, leaving the
//!   last confirmed state exactly as it was. A change Cloud did confirm, and
//!   a change that never needed Cloud (which may already be partly applied
//!   locally), are finished locally instead, without asking Cloud again;
//! - pause and resume apply to the current job and to the pending plan, so
//!   the person can stop uploads while the change waits.
use super::*;

pub(in crate::history::probe) const PLAN: &str = "sharing-change.json";
/// Where a cancelled plan is kept for diagnostics; nothing replays it.
pub(super) const CANCELLED: &str = "sharing-change.cancelled.json";

fn unreadable() -> anyhow::Error {
    user_error("A sharing update cannot be read by this version of Agent Relay. Run `agent-relay-probe sharing cancel --account <account> --workspace <workspace>` to discard it (`agent-relay-probe installs` lists both IDs).")
}

const FIRST_RETRY_MS: i64 = 60_000;
const MAX_RETRY_MS: i64 = 60 * 60_000;

/// How long replay waits after the `attempts`th failure in a row.
pub(super) fn retry_delay_ms(attempts: u32) -> i64 {
    let doublings = attempts.saturating_sub(1).min(6);
    (FIRST_RETRY_MS << doublings).min(MAX_RETRY_MS)
}

fn read_plan(directory: &Path) -> Result<Option<ChangePlan>> {
    match fs::read(directory.join(PLAN)) {
        Ok(bytes) => Ok(Some(serde_json::from_slice(&bytes)?)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

/// Record a failed replay so the next one waits. The message saved is the
/// failure's user-facing text (`cloud_selection_error`), never a response
/// body. A plan another process already finished is left alone.
pub(super) fn record_failure(directory: &Path, error: &anyhow::Error, now_ms: i64) -> Result<()> {
    let Some(mut plan) = read_plan(directory)? else {
        return Ok(());
    };
    plan.attempts = plan.attempts.saturating_add(1);
    plan.not_before_ms = now_ms.saturating_add(retry_delay_ms(plan.attempts));
    plan.last_error = error
        .downcast_ref::<super::super::UserError>()
        .map(|message| message.0.to_owned());
    save_json(&directory.join(PLAN), &plan)
}

/// Refuse a supervised replay until the pending change's backoff has passed.
/// A change the person makes, `retry` and `sharing cancel` do not wait.
/// A wait longer than the longest backoff can only come from a clock that
/// was wrong when the failure was recorded; it is treated as due, so a clock
/// fault cannot stop uploads for longer than one backoff.
pub(super) fn ensure_due(directory: &Path, now_ms: i64) -> Result<()> {
    if let Some(plan) = read_plan(directory).map_err(|_| unreadable())? {
        ensure!(
            plan.not_before_ms <= now_ms
                || plan.not_before_ms > now_ms.saturating_add(MAX_RETRY_MS),
            user_error(
                "A sharing update is waiting for Agent Relay Cloud; uploads stay stopped until it is confirmed or cancelled, and it retries automatically. Run `agent-relay-probe retry --account <account> --workspace <workspace>` to replay it at the desktop's next check, or `agent-relay-probe sharing cancel --account <account> --workspace <workspace>` to discard it (`agent-relay-probe installs` lists both IDs)."
            )
        );
    }
    Ok(())
}

/// `retry` with a change pending: the next start replays it at once.
pub(in crate::history::probe) fn retry_now(directory: &Path) -> Result<bool> {
    let mut plan = match read_plan(directory) {
        Ok(Some(plan)) => plan,
        Ok(None) => return Ok(false),
        // Retrying cannot help a plan this build cannot read.
        Err(_) => return Err(unreadable()),
    };
    plan.not_before_ms = 0;
    save_json(&directory.join(PLAN), &plan)?;
    Ok(true)
}

/// Pause or resume what the pending change will create. A plan that
/// regenerates the job creates it paused or active from `plan.paused`; a
/// delta plan keeps the current job, which the caller pauses itself.
pub(in crate::history::probe) fn set_paused(directory: &Path, paused: bool) -> Result<bool> {
    let mut plan = match read_plan(directory) {
        Ok(Some(plan)) => plan,
        Ok(None) => return Ok(false),
        // Malformed plan bytes cannot replay in this build, so only the
        // current job needs pausing. An I/O failure can clear later: refuse
        // the request unless its choice can be saved for that replay.
        Err(error)
            if error
                .downcast_ref::<serde_json::Error>()
                .is_some_and(|error| !error.is_io()) =>
        {
            return Ok(true);
        }
        Err(error) => return Err(error),
    };
    plan.paused = paused;
    save_json(&directory.join(PLAN), &plan)?;
    Ok(true)
}

/// What `sharing status` reports about a pending change.
pub(super) fn status_fields(directory: &Path) -> Value {
    match read_plan(directory) {
        Ok(Some(plan)) => json!({
            "change_attempts": plan.attempts,
            "change_retry_at_ms": (plan.not_before_ms > 0).then_some(plan.not_before_ms),
            "change_error": plan.last_error,
            "change_cloud_confirmed": plan.cloud_confirmed,
        }),
        _ => json!({}),
    }
}

/// Whether a change is pending, without reading it.
pub(super) fn pending(directory: &Path) -> bool {
    directory.join(PLAN).exists()
}

/// `sharing cancel`. The caller holds desktop.lock and collector.lock.
///
/// - No pending change: nothing to do.
/// - A Cloud step Cloud never confirmed: the plan is set aside unreplayed.
///   Nothing local was committed for it, so selection, denials, deleted
///   uploads and the job's paused state stay exactly as last confirmed. A
///   chat it would have turned off keeps uploading; `still_uploading` names
///   it.
/// - Cloud confirmed it, or it never needed Cloud: its local half may have
///   been partly applied (a membership committed, a job replaced) before a
///   write failed or the process stopped, so setting it aside could leave a
///   half-applied state. It is finished locally, without contacting Cloud,
///   so local matches what was confirmed.
/// - A plan this build cannot read can never replay; it is set aside too.
pub(super) fn cancel_locked(directory: &Path) -> Result<Value> {
    let path = directory.join(PLAN);
    if !path.exists() {
        return Ok(json!({"cancelled": false, "change_pending": false}));
    }
    match read_plan(directory) {
        Ok(None) => Ok(json!({"cancelled": false, "change_pending": false})),
        Ok(Some(plan)) if plan.cloud_selection.is_some() && !plan.cloud_confirmed => {
            let still_uploading = still_uploading(directory, &plan);
            fs::rename(&path, directory.join(CANCELLED))?;
            Ok(
                json!({"cancelled": true, "change_pending": false, "still_uploading": still_uploading}),
            )
        }
        Ok(Some(plan)) => {
            apply_plan_with_cloud(directory, plan, |_, _, _| {
                anyhow::bail!("a plan finished by cancel is not sent to Cloud")
            })?;
            Ok(json!({"cancelled": false, "completed": true, "change_pending": false}))
        }
        Err(_) => {
            fs::rename(&path, directory.join(CANCELLED))?;
            Ok(json!({"cancelled": true, "change_pending": false}))
        }
    }
}

/// The chats a cancelled turn-off would have stopped: the ones its Cloud step
/// newly marks deleted. They stay shared as last confirmed.
fn still_uploading(directory: &Path, plan: &ChangePlan) -> Vec<String> {
    let Some(selection) = plan.cloud_selection.as_ref().filter(|s| !s.enabled) else {
        return Vec::new();
    };
    let confirmed = deleted_uploads(directory).unwrap_or_default();
    let mut keys: Vec<String> = selection
        .deleted
        .keys()
        .filter(|key| !confirmed.contains_key(*key))
        .cloned()
        .collect();
    keys.sort();
    keys
}

/// `sharing cancel`: under both locks, set aside or finish the pending
/// change (see [`cancel_locked`]), then start the collector
/// the pending change was fencing. With nothing pending it does nothing, and
/// so needs neither lock's owner to stop. Its result is reported even when
/// the start that follows fails; that failure is then returned too.
pub(super) fn cancel_change(directory: &Path) -> Result<()> {
    let _control = wait_for_control_lock(directory)?;
    if !pending(directory) {
        emit(json!({"cancelled": false, "change_pending": false}));
        return Ok(());
    }
    let guard = lock(directory)?;
    let mut value = cancel_locked(directory)?;
    drop(guard);
    let started = (|| -> Result<bool> {
        if read_config(directory).is_err() || collector::running(directory)? {
            return Ok(false);
        }
        // As `start`: never start this build over a store a live newer
        // build claims.
        collector::ensure_no_live_newer_claim(directory)?;
        start_stopped(directory)?;
        Ok(true)
    })();
    value["started"] = json!(matches!(started, Ok(true)));
    emit(value);
    started.map(|_| ())
}

/// [`recover`] with the Cloud step given. A failed replay is recorded so the
/// next supervised one backs off.
pub(super) fn recover_with(
    directory: &Path,
    send: impl Fn(&Config, &str, &CloudSelection) -> Result<()>,
) -> Result<()> {
    super::super::session_reset::recover(directory)?;
    let path = directory.join(PLAN);
    if path.exists() {
        let replayed = serde_json::from_slice(&fs::read(path)?)
            .map_err(anyhow::Error::from)
            .and_then(|plan| apply_plan_with_cloud(directory, plan, send));
        if let Err(error) = replayed {
            let _ = record_failure(directory, &error, collector::now());
            return Err(error);
        }
    }
    Ok(())
}

/// The Cloud step: set which of the plan's chats upload.
pub(super) fn send_to_cloud(
    config: &Config,
    origin: &str,
    selection: &CloudSelection,
) -> Result<()> {
    crate::history::destination::set_session_uploads(
        &config.history_url,
        &config.delivery_account,
        &config.account_id,
        origin,
        &selection.sessions,
        selection.enabled,
    )
    .map_err(cloud_selection_error)
}

/// Ask Cloud to confirm the plan's Cloud step, if it has one, and record the
/// confirmation before the local half, so a replay after a local failure
/// does not ask Cloud again and `sharing cancel` knows this change is part
/// of the confirmed state.
pub(super) fn confirm_with_cloud(
    directory: &Path,
    conn: &Connection,
    plan: &mut ChangePlan,
    send: impl Fn(&Config, &str, &CloudSelection) -> Result<()>,
) -> Result<()> {
    let Some(selection) = plan.cloud_selection.as_ref() else {
        return Ok(());
    };
    let origin: String = conn.query_row(
        "SELECT origin_id FROM delivery_origin WHERE singleton=1",
        [],
        |row| row.get(0),
    )?;
    send(&plan.config, &origin, selection)?;
    plan.cloud_confirmed = true;
    save_json(&directory.join(PLAN), plan)
}

/// The config a new change starts from. When an earlier pending change
/// blocks it, say so, with the earlier change's own reason, rather than let
/// it look like this change failed on its own and later "come back"
/// (customer-success #12).
pub(super) fn recovered_config(directory: &Path, requested: Option<SharingMode>) -> Result<Config> {
    let earlier_pending = pending(directory);
    new_baseline::recovered_config(directory, requested).map_err(|error| {
        if earlier_pending && pending(directory) {
            earlier_change_error(error)
        } else {
            error
        }
    })
}

#[cfg(test)]
mod pause_tests;

#[cfg(test)]
mod tests {
    use super::super::tests::fixture;
    use super::*;

    #[test]
    fn replay_backs_off_to_an_hour() {
        assert_eq!(retry_delay_ms(1), 60_000);
        assert_eq!(retry_delay_ms(2), 120_000);
        assert_eq!(retry_delay_ms(3), 240_000);
        assert_eq!(retry_delay_ms(7), MAX_RETRY_MS);
        assert_eq!(retry_delay_ms(u32::MAX), MAX_RETRY_MS);
    }

    /// The customer-success #12 sequence. A chat is turned off (Cloud
    /// confirms). Restoring another chat's uploads then hits a Cloud 503 and
    /// stays pending. Turning a third chat off while it waits is refused and
    /// reported as refused, never as done. Pause works meanwhile. Cancelling
    /// leaves exactly the last confirmed state: the chat turned off stays
    /// off, the restore never happened, nothing is re-selected.
    #[test]
    fn cancelling_a_stuck_change_restores_the_last_confirmed_state() {
        let (dir, _) = fixture(SharingMode::Selected);
        let directory = dir.path();
        let conn = db(directory).unwrap();
        let old = parse_key("claude:old").unwrap();
        let recent = parse_key("codex:recent").unwrap();

        // Both chats selected and confirmed.
        for identity in [&old, &recent] {
            let plan = make_plan(
                &conn,
                directory,
                read_config(directory).unwrap(),
                None,
                &[identity.clone()],
                true,
            )
            .unwrap();
            save_json(&directory.join(PLAN), &plan).unwrap();
            apply_plan_with_cloud(directory, plan, |_, _, _| Ok(())).unwrap();
        }
        // The person turns `old` off; Cloud confirms the deletion.
        let keys = vec!["claude:old".to_string()];
        let mut plan = make_plan(
            &conn,
            directory,
            read_config(directory).unwrap(),
            None,
            &[old.clone()],
            false,
        )
        .unwrap();
        plan.cloud_selection = cloud_selection(directory, &keys, false, true).unwrap();
        save_json(&directory.join(PLAN), &plan).unwrap();
        apply_plan_with_cloud(directory, plan, |_, _, _| Ok(())).unwrap();
        let confirmed = read_config(directory).unwrap();
        let confirmed_selected = selected(directory).unwrap();
        assert!(!delivery::job_session_included(&conn, &confirmed.job_id, &old).unwrap());
        assert!(delivery::is_explicitly_excluded(&conn, &old).unwrap());
        assert!(deleted_uploads(directory)
            .unwrap()
            .contains_key("claude:old"));

        // Restoring `old`'s uploads hits a 503 and stays pending.
        let mut plan = make_plan(
            &conn,
            directory,
            confirmed.clone(),
            None,
            &[old.clone()],
            true,
        )
        .unwrap();
        plan.cloud_selection = cloud_selection(directory, &keys, true, false).unwrap();
        save_json(&directory.join(PLAN), &plan).unwrap();
        let unavailable = || {
            user_error(
                "Could not confirm the Cloud upload change. Check your connection and try again.",
            )
        };
        assert!(recover_with(directory, |_, _, _| Err(unavailable())).is_err());
        let pending = read_plan(directory).unwrap().unwrap();
        assert_eq!(pending.attempts, 1);
        assert!(pending.not_before_ms > collector::now());
        assert!(!pending.cloud_confirmed);
        assert!(pending
            .last_error
            .as_deref()
            .unwrap()
            .contains("Could not confirm"));
        // Supervised replay waits instead of retrying every minute.
        assert!(ensure_due(directory, collector::now()).is_err());

        // Pause works while the change waits.
        let paused = crate::history::probe::control::pause(directory, true).unwrap();
        assert_eq!(paused["paused"], true);
        assert!(read_plan(directory).unwrap().unwrap().paused);
        assert_eq!(
            delivery::status(&conn, &confirmed.job_id).unwrap().state,
            "paused"
        );
        crate::history::probe::control::pause(directory, false).unwrap();

        // Cancel: the last confirmed state, exactly.
        let cancelled = cancel_locked(directory).unwrap();
        assert_eq!(cancelled["cancelled"], true);
        assert!(!directory.join(PLAN).exists());
        assert!(directory.join(CANCELLED).exists());
        let after = read_config(directory).unwrap();
        assert_eq!(after.job_id, confirmed.job_id);
        assert_eq!(selected(directory).unwrap(), confirmed_selected);
        assert!(
            !delivery::job_session_included(&conn, &after.job_id, &old).unwrap(),
            "the chat turned off stays off"
        );
        assert!(delivery::is_explicitly_excluded(&conn, &old).unwrap());
        assert!(deleted_uploads(directory)
            .unwrap()
            .contains_key("claude:old"));
        assert!(delivery::job_session_included(&conn, &after.job_id, &recent).unwrap());
        assert_eq!(
            delivery::status(&conn, &after.job_id).unwrap().state,
            "active"
        );
        // Nothing is left to replay.
        recover_with(directory, |_, _, _| panic!("nothing to replay")).unwrap();
    }

    /// Cloud accepted the change but the local half did not finish: cancel
    /// finishes it locally, without sending it again, so local matches Cloud.
    #[test]
    fn cancelling_a_cloud_confirmed_change_finishes_it_without_cloud() {
        let (dir, _) = fixture(SharingMode::Selected);
        let directory = dir.path();
        let conn = db(directory).unwrap();
        let recent = parse_key("codex:recent").unwrap();
        let plan = make_plan(
            &conn,
            directory,
            read_config(directory).unwrap(),
            None,
            &[recent.clone()],
            true,
        )
        .unwrap();
        save_json(&directory.join(PLAN), &plan).unwrap();
        apply_plan_with_cloud(directory, plan, |_, _, _| Ok(())).unwrap();
        let keys = vec!["codex:recent".to_string()];
        let mut plan = make_plan(
            &conn,
            directory,
            read_config(directory).unwrap(),
            None,
            &[recent.clone()],
            false,
        )
        .unwrap();
        plan.cloud_selection = cloud_selection(directory, &keys, false, true).unwrap();
        plan.cloud_confirmed = true;
        save_json(&directory.join(PLAN), &plan).unwrap();

        let result = cancel_locked(directory).unwrap();
        assert_eq!(result["completed"], true);
        assert!(!directory.join(PLAN).exists());
        let config = read_config(directory).unwrap();
        assert!(!delivery::job_session_included(&conn, &config.job_id, &recent).unwrap());
        assert!(deleted_uploads(directory)
            .unwrap()
            .contains_key("codex:recent"));
    }

    /// Cloud confirms, then the local half fails: the replay does not ask
    /// Cloud a second time.
    #[test]
    fn a_confirmed_cloud_step_is_not_repeated_on_replay() {
        let (dir, _) = fixture(SharingMode::Selected);
        let directory = dir.path();
        let conn = db(directory).unwrap();
        let recent = parse_key("codex:recent").unwrap();
        let plan = make_plan(
            &conn,
            directory,
            read_config(directory).unwrap(),
            None,
            &[recent.clone()],
            true,
        )
        .unwrap();
        save_json(&directory.join(PLAN), &plan).unwrap();
        apply_plan_with_cloud(directory, plan, |_, _, _| Ok(())).unwrap();
        let keys = vec!["codex:recent".to_string()];
        let mut plan = make_plan(
            &conn,
            directory,
            read_config(directory).unwrap(),
            None,
            &[recent.clone()],
            false,
        )
        .unwrap();
        plan.cloud_selection = cloud_selection(directory, &keys, false, true).unwrap();
        save_json(&directory.join(PLAN), &plan).unwrap();
        // Make the local half fail after Cloud confirmed: a directory where
        // deleted-uploads.json would be written.
        fs::create_dir(directory.join("deleted-uploads.json")).unwrap();
        let sends = std::cell::Cell::new(0);
        assert!(recover_with(directory, |_, _, _| {
            sends.set(sends.get() + 1);
            Ok(())
        })
        .is_err());
        assert!(read_plan(directory).unwrap().unwrap().cloud_confirmed);
        fs::remove_dir(directory.join("deleted-uploads.json")).unwrap();
        recover_with(directory, |_, _, _| {
            sends.set(sends.get() + 1);
            Ok(())
        })
        .unwrap();
        assert_eq!(sends.get(), 1, "Cloud was asked once");
        assert!(!directory.join(PLAN).exists());
    }

    /// Include `identities` (or exclude them) and commit it, as a confirmed
    /// earlier change.
    fn commit(directory: &Path, identities: &[SessionIdentity], include: bool) {
        let conn = db(directory).unwrap();
        let plan = make_plan(
            &conn,
            directory,
            read_config(directory).unwrap(),
            None,
            identities,
            include,
        )
        .unwrap();
        save_json(&directory.join(PLAN), &plan).unwrap();
        apply_plan_with_cloud(directory, plan, |_, _, _| Ok(())).unwrap();
    }

    /// Apply `plan` with config.json unwritable, as a full disk or a kill
    /// between the database commit and the file write would leave it, then
    /// put the old config.json back.
    fn apply_with_config_write_failing(directory: &Path, plan: ChangePlan) {
        save_json(&directory.join(PLAN), &plan).unwrap();
        let config = fs::read(directory.join("config.json")).unwrap();
        fs::remove_file(directory.join("config.json")).unwrap();
        fs::create_dir(directory.join("config.json")).unwrap();
        fs::write(directory.join("config.json").join("occupied"), b"").unwrap();
        assert!(apply_plan_with_cloud(directory, plan, |_, _, _| {
            panic!("a local-only change does not ask Cloud")
        })
        .is_err());
        fs::remove_dir_all(directory.join("config.json")).unwrap();
        fs::write(directory.join("config.json"), config).unwrap();
        assert!(directory.join(PLAN).exists());
    }

    /// Review relay-3115726f A1 (a). A chat turned off is included again, and
    /// the membership commits before config.json fails to save. The include
    /// never needed Cloud, so cancel finishes it rather than set it aside
    /// half applied: it reports `completed`, never `cancelled`, and leaves
    /// one consistent state, the include the person asked for.
    #[test]
    fn cancel_finishes_a_half_applied_local_include_instead_of_discarding_it() {
        let (dir, _) = fixture(SharingMode::Selected);
        let directory = dir.path();
        let conn = db(directory).unwrap();
        let old = parse_key("claude:old").unwrap();
        commit(directory, &[old.clone()], true);
        commit(directory, &[old.clone()], false);
        let before = read_config(directory).unwrap();
        assert!(delivery::is_explicitly_excluded(&conn, &old).unwrap());

        let plan = make_plan(&conn, directory, before.clone(), None, &[old.clone()], true).unwrap();
        assert!(plan.cloud_selection.is_none());
        apply_with_config_write_failing(directory, plan);
        // Half applied: the membership committed, the plan is still pending.
        assert!(delivery::job_session_included(&conn, &before.job_id, &old).unwrap());

        let result = cancel_locked(directory).unwrap();
        assert_eq!(result["cancelled"], false, "never reported as discarded");
        assert_eq!(result["completed"], true);
        assert!(!directory.join(PLAN).exists());
        assert!(!directory.join(CANCELLED).exists());
        let after = read_config(directory).unwrap();
        assert_eq!(after.job_id, before.job_id);
        assert!(selected(directory).unwrap().contains(&old));
        assert!(delivery::job_session_included(&conn, &after.job_id, &old).unwrap());
        assert!(!delivery::is_explicitly_excluded(&conn, &old).unwrap());
        assert_eq!(
            delivery::status(&conn, &after.job_id).unwrap().state,
            "active"
        );
    }

    /// Review relay-3115726f A1 (b). Selected -> All cancels the old job and
    /// creates the new one, then config.json fails to save, so it still names
    /// the cancelled job. Cancel finishes the switch: config.json names a live
    /// job and pause works.
    #[test]
    fn cancel_finishes_a_half_applied_mode_switch_so_config_names_a_live_job() {
        let (dir, _) = fixture(SharingMode::Selected);
        let directory = dir.path();
        let conn = db(directory).unwrap();
        commit(directory, &[parse_key("codex:recent").unwrap()], true);
        let before = read_config(directory).unwrap();
        let plan = make_plan(
            &conn,
            directory,
            before.clone(),
            Some(SharingMode::All),
            &[],
            true,
        )
        .unwrap();
        assert!(plan.cloud_selection.is_none());
        apply_with_config_write_failing(directory, plan);
        assert_eq!(
            delivery::status(&conn, &before.job_id).unwrap().state,
            "cancelled"
        );

        let result = cancel_locked(directory).unwrap();
        assert_eq!(result["cancelled"], false);
        assert_eq!(result["completed"], true);
        assert!(!directory.join(PLAN).exists());
        let after = read_config(directory).unwrap();
        assert_ne!(after.job_id, before.job_id);
        assert_eq!(mode(&after), SharingMode::All);
        assert_eq!(
            delivery::status(&conn, &after.job_id).unwrap().state,
            "active"
        );
        let paused = crate::history::probe::control::pause(directory, true).unwrap();
        assert_eq!(paused["paused"], true);
        assert_eq!(
            delivery::status(&conn, &after.job_id).unwrap().state,
            "paused"
        );
    }

    /// Review relay-3115726f A3: cancelling a pending turn-off names the chat
    /// that keeps uploading.
    #[test]
    fn cancelling_a_pending_turn_off_names_the_chat_that_keeps_uploading() {
        let (dir, _) = fixture(SharingMode::Selected);
        let directory = dir.path();
        let conn = db(directory).unwrap();
        let old = parse_key("claude:old").unwrap();
        commit(directory, &[old.clone()], true);
        let config = read_config(directory).unwrap();
        let mut plan = make_plan(
            &conn,
            directory,
            config.clone(),
            None,
            &[old.clone()],
            false,
        )
        .unwrap();
        plan.cloud_selection =
            cloud_selection(directory, &["claude:old".to_string()], false, true).unwrap();
        save_json(&directory.join(PLAN), &plan).unwrap();
        assert!(recover_with(directory, |_, _, _| Err(user_error("unavailable"))).is_err());

        let result = cancel_locked(directory).unwrap();
        assert_eq!(result["cancelled"], true);
        assert_eq!(result["still_uploading"], json!(["claude:old"]));
        assert!(delivery::job_session_included(&conn, &config.job_id, &old).unwrap());
    }

    /// Review relay-3115726f A4: a failure recorded with the clock far ahead
    /// cannot hold replay back for longer than one maximum backoff.
    #[test]
    fn a_wait_beyond_the_longest_backoff_is_due() {
        let (dir, config) = fixture(SharingMode::Selected);
        let directory = dir.path();
        let conn = db(directory).unwrap();
        let now = collector::now();
        let mut plan =
            make_plan(&conn, directory, config, Some(SharingMode::All), &[], true).unwrap();
        plan.attempts = 1;
        plan.not_before_ms = now + MAX_RETRY_MS / 2;
        save_json(&directory.join(PLAN), &plan).unwrap();
        assert!(
            ensure_due(directory, now).is_err(),
            "a real backoff is kept"
        );
        // Recorded a year ahead, then the clock was corrected.
        plan.not_before_ms = now + 365 * 24 * MAX_RETRY_MS;
        save_json(&directory.join(PLAN), &plan).unwrap();
        ensure_due(directory, now).unwrap();
        plan.not_before_ms = i64::MAX;
        save_json(&directory.join(PLAN), &plan).unwrap();
        ensure_due(directory, now).unwrap();
    }

    /// Review relay-3115726f A6: a new change blocked by an earlier one keeps
    /// the earlier one's reason.
    #[test]
    fn a_change_blocked_by_an_earlier_one_keeps_its_reason() {
        let reason = |message| super::super::earlier_change_error(user_error(message)).to_string();
        let sign_in = reason("Sign in to Agent Relay again to finish the Cloud upload change.");
        assert!(sign_in.contains("earlier sharing update needs you to sign in"));
        assert!(!sign_in.contains("still waiting"));
        assert!(reason("This computer is signed in to a different account than the one uploading here, so the Cloud upload change was not made.").contains("different account"));
        assert!(reason("Agent Relay Cloud could not apply this upload change. Try again later; if it continues, contact support.").contains("could not apply an earlier"));
        assert!(reason(
            "Could not confirm the Cloud upload change. Check your connection and try again."
        )
        .contains("still waiting for Agent Relay Cloud"));
        assert_eq!(reason("Something else."), "Something else.");
    }

    /// Review relay-3115726f A7: cancel with nothing pending is a no-op, even
    /// while the collector holds its lock.
    #[test]
    fn cancel_with_nothing_pending_succeeds_while_the_collector_runs() {
        let (dir, _) = fixture(SharingMode::Selected);
        let _collector = lock(dir.path()).unwrap();
        cancel_change(dir.path()).unwrap();
    }

    /// Review relay-3115726f A11: start names an unreadable plan and how to
    /// discard it.
    #[test]
    fn an_unreadable_plan_is_named_when_replay_is_checked() {
        let (dir, _) = fixture(SharingMode::Selected);
        fs::write(dir.path().join(PLAN), b"{not json").unwrap();
        let error = ensure_due(dir.path(), collector::now()).unwrap_err();
        assert!(error.to_string().contains("sharing cancel"));
    }

    #[test]
    fn an_unreadable_plan_is_set_aside_by_cancel() {
        let (dir, _) = fixture(SharingMode::Selected);
        fs::write(dir.path().join(PLAN), b"{not json").unwrap();
        assert_eq!(cancel_locked(dir.path()).unwrap()["cancelled"], true);
        assert!(!dir.path().join(PLAN).exists());
        assert!(cancel_locked(dir.path()).unwrap()["change_pending"] == false);
    }
}
