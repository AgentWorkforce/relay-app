use super::super::tests::fixture;
use super::*;

/// The independent cs#12 review reproduced this with a temporary permission
/// denial. A directory in place of the plan produces a read failure on Windows
/// and Unix, including when tests run as root, without changing the saved plan.
#[test]
fn pause_survives_a_temporarily_unreadable_pending_mode_change() {
    let (dir, config) = fixture(SharingMode::Selected);
    let directory = dir.path();
    let conn = db(directory).unwrap();
    let plan = make_plan(
        &conn,
        directory,
        config.clone(),
        Some(SharingMode::All),
        &[],
        true,
    )
    .unwrap();
    assert!(!plan.paused);
    let path = directory.join(PLAN);
    save_json(&path, &plan).unwrap();
    let saved = fs::read(&path).unwrap();
    let held = directory.join("temporarily-unreadable-plan.json");
    fs::rename(&path, &held).unwrap();
    fs::create_dir(&path).unwrap();
    assert!(fs::read(&path).is_err());

    let pause = crate::history::probe::control::pause(directory, true);
    fs::remove_dir(&path).unwrap();
    fs::rename(&held, &path).unwrap();
    let error = pause.expect_err("do not acknowledge a pause the plan cannot retain");
    assert!(error.downcast_ref::<std::io::Error>().is_some());
    assert_eq!(fs::read(&path).unwrap(), saved);
    assert_eq!(
        delivery::status(&conn, &config.job_id).unwrap().state,
        "active"
    );

    // Retrying after the read failure clears persists the choice before it is
    // acknowledged. Replay must retain it in the replacement job.
    let pause = crate::history::probe::control::pause(directory, true).unwrap();
    assert_eq!(pause["paused"], true);
    assert!(read_plan(directory).unwrap().unwrap().paused);
    assert_eq!(
        delivery::status(&conn, &config.job_id).unwrap().state,
        "paused"
    );
    recover_with(directory, |_, _, _| panic!("no Cloud step")).unwrap();
    let after = read_config(directory).unwrap();
    assert_ne!(after.job_id, config.job_id);
    assert_eq!(
        delivery::status(&conn, &after.job_id).unwrap().state,
        "paused",
        "replay must preserve the successfully acknowledged pause"
    );
}

#[test]
fn a_malformed_plan_still_allows_pause_and_resume_of_the_current_job() {
    // Syntax, missing required fields, and an incomplete JSON document all
    // prevent this build from replaying a replacement job.
    for bytes in [b"{not json".as_slice(), b"{}", b""] {
        let (dir, config) = fixture(SharingMode::Selected);
        let directory = dir.path();
        let conn = db(directory).unwrap();
        let path = directory.join(PLAN);
        fs::write(&path, bytes).unwrap();

        for paused in [true, false] {
            let result = crate::history::probe::control::pause(directory, paused).unwrap();
            assert_eq!(result["paused"], paused);
            assert_eq!(result["change_pending"], true);
            assert_eq!(fs::read(&path).unwrap(), bytes);
            assert!(recover_with(directory, |_, _, _| panic!("no readable plan")).is_err());
            assert_eq!(read_config(directory).unwrap().job_id, config.job_id);
            assert_eq!(
                delivery::status(&conn, &config.job_id).unwrap().state,
                if paused { "paused" } else { "active" }
            );
        }
    }
}
