//! A sharing change Cloud has not confirmed yet (customer-success #12).
//!
//! A change that needs Cloud (deleting a chat's uploads, or restoring a
//! deleted one) is journaled to `sharing-change.json` and replayed until it
//! completes. Nothing local is committed before Cloud confirms it, so the
//! files beside the plan are the last confirmed sharing state. Three things
//! keep a Cloud outage from holding the install hostage:
//!
//! - replay backs off (1, 2, 4 … up to 60 minutes) instead of retrying on
//!   every supervisor tick;
//! - `sharing cancel` discards a change Cloud never confirmed, leaving the
//!   last confirmed state exactly as it was, and finishes one Cloud did
//!   confirm locally without asking Cloud again;
//! - pause and resume apply to the current job and to the pending plan, so
//!   the person can stop uploads while the change waits.
use super::*;

pub(in crate::history::probe) const PLAN: &str = "sharing-change.json";
/// Where a cancelled plan is kept for diagnostics; nothing replays it.
pub(super) const CANCELLED: &str = "sharing-change.cancelled.json";

fn unreadable() -> anyhow::Error {
    user_error("A sharing update cannot be read by this version of Agent Relay. Run `agent-relay-probe sharing cancel` to discard it.")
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
pub(super) fn ensure_due(directory: &Path, now_ms: i64) -> Result<()> {
    if let Some(plan) = read_plan(directory)? {
        ensure!(
            plan.not_before_ms <= now_ms,
            user_error(
                "A sharing update is waiting for Agent Relay Cloud and will retry automatically. Run `agent-relay-probe retry` to try now, or `agent-relay-probe sharing cancel` to discard it."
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
        // A plan this build cannot read never replays, so it creates no
        // job; pausing the current one is all there is to do.
        Err(_) => return Ok(true),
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

/// `sharing cancel`. The caller holds desktop.lock and collector.lock.
///
/// - No pending change: nothing to do.
/// - Cloud never confirmed it: the plan is set aside unreplayed. Nothing
///   local was committed for it, so selection, denials, deleted uploads and
///   the job's paused state stay exactly as last confirmed.
/// - Cloud confirmed it: Cloud already shares (or stopped sharing) what it
///   names, so the last confirmed state includes it. It is finished locally,
///   without contacting Cloud again, rather than leaving local and Cloud
///   disagreeing.
/// - A plan this build cannot read can never replay; it is set aside too.
pub(super) fn cancel_locked(directory: &Path) -> Result<Value> {
    let path = directory.join(PLAN);
    if !path.exists() {
        return Ok(json!({"cancelled": false, "change_pending": false}));
    }
    match read_plan(directory) {
        Ok(Some(plan)) if plan.cloud_confirmed => {
            apply_plan_with_cloud(directory, plan, |_, _, _| {
                unreachable!("a Cloud-confirmed plan is not sent again")
            })?;
            Ok(json!({"cancelled": false, "completed": true, "change_pending": false}))
        }
        Ok(None) => Ok(json!({"cancelled": false, "change_pending": false})),
        Ok(Some(_)) | Err(_) => {
            fs::rename(&path, directory.join(CANCELLED))?;
            Ok(json!({"cancelled": true, "change_pending": false}))
        }
    }
}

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

    #[test]
    fn an_unreadable_plan_is_set_aside_by_cancel() {
        let (dir, _) = fixture(SharingMode::Selected);
        fs::write(dir.path().join(PLAN), b"{not json").unwrap();
        assert_eq!(cancel_locked(dir.path()).unwrap()["cancelled"], true);
        assert!(!dir.path().join(PLAN).exists());
        assert!(cancel_locked(dir.path()).unwrap()["change_pending"] == false);
    }
}
