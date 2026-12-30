//! A move to the History Cloud names now keeps what the install shares.
use super::super::*;
use super::{acknowledge_everything, apply, fixture};

const MOVED: &str = "https://history.moved.example";

fn members(conn: &Connection, job: &str) -> Vec<SessionIdentity> {
    delivery::job_selected_sessions(conn, job).unwrap()
}

/// What an install shares must be the same after `config` moved to `MOVED`:
/// `check` sees the store and the configuration the move left.
fn moved(dir: &Path, config: &Config) -> Config {
    let conn = db(dir).unwrap();
    let excluded_before = excluded(&conn).unwrap();
    let denied_before = delivery::user_exclusions(&conn).unwrap();
    let after = move_now(&conn, dir, config.clone(), MOVED).unwrap();
    assert_eq!(after.history_url, MOVED);
    assert_eq!(after.cloud_history_origin.as_deref(), Some(MOVED));
    assert_eq!(mode(&after), mode(config));
    assert_ne!(after.job_id, config.job_id);
    let old = delivery::status(&conn, &config.job_id).unwrap();
    assert_eq!(old.state, "cancelled");
    assert_eq!(old.pending_records, 0);
    assert_eq!(excluded(&conn).unwrap(), excluded_before);
    assert_eq!(delivery::user_exclusions(&conn).unwrap(), denied_before);
    assert!(!change_pending(dir));
    after
}

#[test]
fn all_and_new_sharing_move_with_their_exclusions_and_upload_again() {
    let _home = super::super::super::cloud::tests::ENV_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    for sharing in [SharingMode::All, SharingMode::New] {
        let (dir, config) = fixture(sharing);
        let config = apply(dir.path(), config, None, &["codex:recent"], false);
        let conn = db(dir.path()).unwrap();
        delivery::test_evidence(&conn)
            .execute(
                "INSERT INTO sessions(source,session_id,first_prompt,last_activity_ms) VALUES ('codex','later','Ship it',30)",
                [],
            )
            .unwrap();
        acknowledge_everything(&conn, &config.job_id);
        let uploaded = delivery::status(&conn, &config.job_id).unwrap();
        assert!(uploaded.acknowledged_records > 0);

        let after = moved(dir.path(), &config);
        let status = delivery::status(&conn, &after.job_id).unwrap();
        assert_eq!(
            (status.state.as_str(), status.acknowledged_records),
            ("active", 0)
        );
        assert!(!delivery::is_session_job(&conn, &after.job_id).unwrap());
        // The new History holds none of it yet, so all of it uploads again.
        acknowledge_everything(&conn, &after.job_id);
        assert_eq!(
            delivery::status(&conn, &after.job_id)
                .unwrap()
                .acknowledged_records,
            uploaded.acknowledged_records
        );
    }
}

#[test]
fn selected_sessions_and_a_pause_move_with_the_install() {
    let _home = super::super::super::cloud::tests::ENV_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    for paused in [false, true] {
        let (dir, config) = fixture(SharingMode::Selected);
        let config = apply(dir.path(), config, None, &["claude:old"], true);
        let conn = db(dir.path()).unwrap();
        if paused {
            delivery::pause_job(&conn, &config.job_id).unwrap();
        }
        let after = moved(dir.path(), &config);
        let old = parse_key("claude:old").unwrap();
        assert_eq!(members(&conn, &after.job_id), [old.clone()]);
        assert_eq!(selected(dir.path()).unwrap(), [old]);
        assert_eq!(
            delivery::job_state(&conn, &after.job_id).unwrap(),
            if paused { "paused" } else { "active" }
        );
    }
}

/// Whichever step a move stopped at, recovery finishes it with the same
/// selection and pause, and only one generation is left.
#[test]
fn an_interrupted_move_finishes_with_the_same_selection_and_pause() {
    let _home = super::super::super::cloud::tests::ENV_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    // After the plan; after the old job was cancelled; after a new job without
    // members or pause existed; after config.json named the new History.
    for step in 0..4 {
        let (dir, config) = fixture(SharingMode::Selected);
        let config = apply(dir.path(), config, None, &["claude:old"], true);
        let conn = db(dir.path()).unwrap();
        delivery::pause_job(&conn, &config.job_id).unwrap();
        plan_move(&conn, dir.path(), config.clone(), MOVED).unwrap();
        let plan = fs::read(dir.path().join("sharing-change.json")).unwrap();
        if step == 1 || step == 2 {
            delivery::cancel_job(&conn, &config.job_id).unwrap();
        }
        if step == 2 {
            let job = history_job(&config);
            delivery::create_session_job(&conn, &job, collector::now()).unwrap();
        }
        if step == 3 {
            recover(dir.path()).unwrap();
            fs::write(dir.path().join("sharing-change.json"), &plan).unwrap();
        }
        recover(dir.path()).unwrap();

        let after = read_config(dir.path()).unwrap();
        assert_eq!(after.history_url, MOVED, "step {step}");
        assert_eq!(
            members(&conn, &after.job_id),
            [parse_key("claude:old").unwrap()],
            "step {step}"
        );
        assert_eq!(delivery::job_state(&conn, &after.job_id).unwrap(), "paused");
        let live = delivery::list_jobs(&conn)
            .unwrap()
            .into_iter()
            .filter(|job| job.state != "cancelled")
            .count();
        assert_eq!(live, 1, "step {step}");
        assert!(!change_pending(dir.path()));
    }
}

fn history_job(config: &Config) -> DeliveryJobConfig {
    crate::history::probe::history_destination::job_config(&config.delivery_account, false)
}

/// An older build cancelled the job of a move it did not finish. The
/// selection it kept beside the store still moves.
#[test]
fn a_move_an_older_build_left_half_done_keeps_the_selection() {
    let _home = super::super::super::cloud::tests::ENV_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let (dir, config) = fixture(SharingMode::Selected);
    let config = apply(dir.path(), config, None, &["claude:old"], true);
    let conn = db(dir.path()).unwrap();
    delivery::cancel_job(&conn, &config.job_id).unwrap();
    let after = move_now(&conn, dir.path(), config, MOVED).unwrap();
    assert_eq!(
        members(&conn, &after.job_id),
        [parse_key("claude:old").unwrap()]
    );
}

/// Back to the default History, the Cloud-named record goes with it; an
/// origin this build would refuse to read back is never written.
#[test]
fn a_move_records_only_an_origin_this_build_trusts() {
    let _home = super::super::super::cloud::tests::ENV_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let (dir, config) = fixture(SharingMode::All);
    let default = config.history_url.clone();
    let there = moved(dir.path(), &config);
    let conn = db(dir.path()).unwrap();
    let back = move_now(&conn, dir.path(), there, &default).unwrap();
    assert_eq!(back.history_url, default);
    assert_eq!(back.cloud_history_origin, None);

    for untrusted in ["http://history.moved.example", "https://10.0.0.5"] {
        assert!(plan_move(&conn, dir.path(), back.clone(), untrusted).is_err());
        assert!(!change_pending(dir.path()));
        assert_eq!(read_config(dir.path()).unwrap().job_id, back.job_id);
    }
}

/// Signing out while the collector recorded a move leaves nothing that a later
/// start could bring the signed-out install back with.
#[test]
fn signing_out_during_a_move_stays_signed_out() {
    let _home = super::super::super::cloud::tests::ENV_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let (dir, config) = fixture(SharingMode::Selected);
    let config = apply(dir.path(), config, None, &["claude:old"], true);
    let conn = db(dir.path()).unwrap();
    plan_move(&conn, dir.path(), config, MOVED).unwrap();
    disconnect(dir.path()).unwrap();
    assert!(!change_pending(dir.path()));
    assert!(start_stopped(dir.path()).is_err());
    assert!(!dir.path().join("config.json").exists());
    // The next sign-in finds the moved install, with its selection.
    let kept = crate::history::probe::saved_config(dir.path())
        .unwrap()
        .unwrap();
    assert_eq!(kept.history_url, MOVED);
    assert_eq!(
        members(&conn, &kept.job_id),
        [parse_key("claude:old").unwrap()]
    );
}

/// The session a recorded move saved for the History it moves to.
fn save_session(dir: &Path, history_url: &str) {
    std::env::set_var("RELAYHISTORY_HOME", dir);
    let auth = crate::history::cloud::StoredAuth {
        base_url: history_url.into(),
        access_token: "rth_at_moved".into(),
        refresh_token: Some("rth_rt_moved".into()),
        ..Default::default()
    };
    crate::history::cloud::save_auth(&auth).unwrap();
}

/// Nothing on this computer can bring uploads back: no start or replacement
/// connects the install, and no upload session is left.
fn assert_signed_out(dir: &Path) {
    assert!(start_stopped(dir).is_err());
    assert!(complete_replacement(dir, "first").is_err());
    assert!(!dir.join("config.json").exists());
    assert!(!dir.join("stages").exists());
}

/// A plan a sign-out could not finish waits for the next sign-in. No start
/// replays it, and replaying it, as a sign-in does before it authenticated
/// with the History, connects nothing.
#[test]
fn a_plan_left_beside_a_signed_out_install_never_connects_it() {
    let _home = super::super::super::cloud::tests::ENV_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let (dir, config) = fixture(SharingMode::All);
    let conn = db(dir.path()).unwrap();
    save_session(dir.path(), MOVED);
    plan_move(&conn, dir.path(), config, MOVED).unwrap();
    retain_signed_out_install(dir.path()).unwrap();
    assert_signed_out(dir.path());
    assert!(change_pending(dir.path()));

    recover(dir.path()).unwrap();
    assert!(!change_pending(dir.path()));
    assert_signed_out(dir.path());
    let kept = crate::history::probe::saved_config(dir.path())
        .unwrap()
        .unwrap();
    assert_eq!(kept.history_url, MOVED);
    // Only a completed sign-in connects it, also when Cloud moved it again.
    let again = "https://history.again.example";
    let after = move_now(&conn, dir.path(), kept, again).unwrap();
    assert_eq!(after.history_url, again);
    assert!(!dir.path().join("signed-out.json").exists());
}

/// A sign-out that cannot finish the recorded move still signs out: the new
/// History's session is revoked and removed, and signing out again finishes
/// the move without connecting the install.
#[test]
fn a_sign_out_that_cannot_finish_a_move_revokes_its_session() {
    let _home = super::super::super::cloud::tests::ENV_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let history = format!("http://{}", listener.local_addr().unwrap());
    let (dir, config) = fixture(SharingMode::All);
    let conn = db(dir.path()).unwrap();
    save_session(dir.path(), &history);
    plan_move(&conn, dir.path(), config, MOVED).unwrap();
    // A loopback History is not one a saved plan may name, so it is written in.
    let path = dir.path().join("sharing-change.json");
    let mut plan: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    plan["config"]["history_url"] = json!(history);
    save_json(&path, &plan).unwrap();
    // The move cannot finish while this name is taken by a directory.
    fs::create_dir_all(dir.path().join("selected.json/taken")).unwrap();
    let revoked = std::thread::spawn(move || {
        listener.set_nonblocking(true).unwrap();
        let started = std::time::Instant::now();
        while started.elapsed() < Duration::from_secs(20) {
            if let Ok((mut stream, _)) = listener.accept() {
                let (line, _, body) = crate::history::cloud::tests::read_http_request(&mut stream);
                crate::history::cloud::tests::write_http_response(&mut stream, "200 OK", "{}");
                return Some((line, body));
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        None
    });
    disconnect(dir.path()).unwrap();
    let (line, body) = revoked.join().unwrap().expect("the session is revoked");
    assert!(line.starts_with("POST /v1/auth/token/revoke "), "{line}");
    assert!(body.contains("rth_rt_moved"));
    assert!(change_pending(dir.path()));
    assert_signed_out(dir.path());

    fs::remove_dir_all(dir.path().join("selected.json")).unwrap();
    assert_eq!(destination_move::finish_before_sign_out(dir.path()), None);
    assert!(!change_pending(dir.path()));
    assert_signed_out(dir.path());
}

/// A sign-out that stopped between its fence and removing the credentials is
/// completed by whatever starts the install next, which it refuses.
#[test]
fn an_interrupted_credential_cleanup_is_finished_by_a_refused_start() {
    let _home = super::super::super::cloud::tests::ENV_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let (dir, config) = fixture(SharingMode::All);
    let conn = db(dir.path()).unwrap();
    save_session(dir.path(), MOVED);
    plan_move(&conn, dir.path(), config, MOVED).unwrap();
    fs::rename(
        dir.path().join("config.json"),
        dir.path().join("signed-out.json"),
    )
    .unwrap();
    assert!(dir.path().join("stages").exists());
    assert_signed_out(dir.path());
}
