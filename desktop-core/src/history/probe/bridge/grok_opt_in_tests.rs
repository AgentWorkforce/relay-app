//! Grok Bot sessions upload only once the person turns each one on, in every
//! mode that shares sessions automatically (`delivery::opt_in`).
use super::consent_tests::sent;
use super::tests::{apply, fixture};
use super::*;

fn capture(conn: &Connection, key: &str) {
    let id = parse_key(key).unwrap();
    delivery::test_evidence(conn)
        .execute(
            "INSERT INTO sessions(source,session_id,first_prompt,last_activity_ms) VALUES (?,?,'Synthetic chat',30)",
            rusqlite::params![id.source, id.session_id],
        )
        .unwrap();
}

fn grok(id: &str) -> SessionIdentity {
    parse_key(&format!("grok-bot:{id}")).unwrap()
}

fn set(values: &[&str]) -> HashSet<String> {
    values.iter().map(|value| (*value).to_string()).collect()
}

/// A listed row's `included`, `status` and opt-in reason.
fn row(dir: &Path, config: &Config, id: &str) -> (bool, String, bool) {
    let rows = session_rows(dir, config, 100).unwrap();
    let row = rows
        .iter()
        .find(|row| row["session_id"] == id)
        .unwrap_or_else(|| panic!("{id} not listed: {rows:?}"));
    (
        row["included"].as_bool().unwrap(),
        row["status"].as_str().unwrap().to_string(),
        row.get("upload_needs_opt_in")
            .is_some_and(|value| value == &json!(true)),
    )
}

/// Census counts (total, shared) for the install's job.
fn counts(conn: &Connection, config: &Config) -> (i64, i64) {
    delivery::refresh_session_census(conn).unwrap();
    let counts = delivery::session_counts(conn, &config.job_id)
        .unwrap()
        .unwrap();
    (counts.total, counts.shared)
}

#[test]
fn all_never_sends_a_grok_bot_session_from_before_or_after_setup() {
    let (dir, config) = fixture(SharingMode::Selected);
    let conn = db(dir.path()).unwrap();
    capture(&conn, "grok-bot:bot-old");
    drop(conn);
    let config = apply(dir.path(), config, Some(SharingMode::All), &[], true);
    let conn = db(dir.path()).unwrap();
    // The mode change writes an automatic withhold an older build honours
    // too; it is not the person's denial.
    assert!(delivery::is_explicitly_excluded(&conn, &grok("bot-old")).unwrap());
    assert!(delivery::user_exclusions(&conn).unwrap().is_empty());
    // Captured after setup: no exclusion row exists for it.
    capture(&conn, "grok-bot:bot-new");
    capture(&conn, "codex:future");
    assert!(!delivery::is_explicitly_excluded(&conn, &grok("bot-new")).unwrap());
    assert_eq!(
        sent(&conn, &config.job_id),
        set(&["old", "recent", "future"])
    );
    for id in ["bot-old", "bot-new"] {
        assert!(!delivery::is_shareable(&conn, &grok(id)).unwrap(), "{id}");
        assert_eq!(
            row(dir.path(), &config, id),
            (false, "not_shared".into(), true),
            "{id}"
        );
    }
    assert_eq!(
        row(dir.path(), &config, "future"),
        (true, "uploaded".into(), false)
    );
    assert_eq!(counts(&conn, &config), (5, 3));
    let (_, read) = crate::history::delivery_status::inclusion(
        dir.path(),
        &[grok("bot-new"), parse_key("codex:future").unwrap()],
    )
    .unwrap();
    // Joining the relay never turns a withheld Grok Bot session's upload on.
    assert!(!read[0].included && read[0].explicitly_excluded);
    assert!(read[1].included && !read[1].explicitly_excluded);
}

#[test]
fn new_never_sends_a_grok_bot_session_started_after_setup() {
    let (dir, config) = fixture(SharingMode::New);
    let conn = db(dir.path()).unwrap();
    capture(&conn, "grok-bot:bot-new");
    capture(&conn, "codex:future");
    assert_eq!(sent(&conn, &config.job_id), set(&["future"]));
    assert_eq!(
        row(dir.path(), &config, "bot-new"),
        (false, "not_shared".into(), true)
    );
    assert_eq!(counts(&conn, &config), (4, 1));
    let (_, read) =
        crate::history::delivery_status::inclusion(dir.path(), &[grok("bot-new")]).unwrap();
    // `new` would otherwise auto-include a session that joins the relay.
    assert!(read[0].explicitly_excluded);
    assert!(crate::history::relay_uploads::pending(
        &["grok-bot:bot-new".to_string()].into(),
        SharingMode::New,
        &[("grok-bot:bot-new".to_string(), read[0])].into(),
        &mut Default::default(),
    )
    .is_empty());
}

#[test]
fn upload_on_opts_a_grok_bot_session_in_and_upload_off_withdraws_it_durably() {
    let (dir, config) = fixture(SharingMode::New);
    let conn = db(dir.path()).unwrap();
    capture(&conn, "grok-bot:bot");
    assert!(sent(&conn, &config.job_id).is_empty());
    drop(conn);

    // Upload on.
    let config = apply(dir.path(), config, None, &["grok-bot:bot"], true);
    let conn = db(dir.path()).unwrap();
    assert!(delivery::is_opted_in(&conn, &grok("bot")).unwrap());
    assert_eq!(sent(&conn, &config.job_id), set(&["bot"]));
    assert_eq!(
        row(dir.path(), &config, "bot"),
        (true, "uploaded".into(), false)
    );
    drop(conn);

    // The opt-in survives a restart and every mode change.
    let conn = db(dir.path()).unwrap();
    assert!(delivery::is_opted_in(&conn, &grok("bot")).unwrap());
    drop(conn);
    let config = apply(dir.path(), config, Some(SharingMode::All), &[], true);
    let conn = db(dir.path()).unwrap();
    assert_eq!(sent(&conn, &config.job_id), set(&["old", "recent", "bot"]));
    drop(conn);
    let config = apply(dir.path(), config, Some(SharingMode::Selected), &[], true);
    let config = apply(dir.path(), config, Some(SharingMode::New), &[], true);
    let conn = db(dir.path()).unwrap();
    assert!(delivery::is_opted_in(&conn, &grok("bot")).unwrap());
    assert_eq!(sent(&conn, &config.job_id), set(&["bot"]));
    drop(conn);

    // Upload off withdraws it, and it stays off across a mode change.
    let config = apply(dir.path(), config, None, &["grok-bot:bot"], false);
    let conn = db(dir.path()).unwrap();
    assert!(!delivery::is_opted_in(&conn, &grok("bot")).unwrap());
    assert_eq!(delivery::user_exclusions(&conn).unwrap(), vec![grok("bot")]);
    assert!(sent(&conn, &config.job_id).is_empty());
    // A person's own Upload off reads as any other, not as the floor.
    assert_eq!(
        row(dir.path(), &config, "bot"),
        (false, "not_shared".into(), false)
    );
    drop(conn);
    let config = apply(dir.path(), config, Some(SharingMode::All), &[], true);
    let conn = db(dir.path()).unwrap();
    assert_eq!(sent(&conn, &config.job_id), set(&["old", "recent"]));
}

#[test]
fn upload_on_in_all_sends_the_session_and_a_replayed_plan_converges() {
    let (dir, config) = fixture(SharingMode::All);
    let conn = db(dir.path()).unwrap();
    capture(&conn, "grok-bot:bot");
    assert_eq!(sent(&conn, &config.job_id), set(&["old", "recent"]));
    let plan = make_plan(&conn, dir.path(), config, None, &[grok("bot")], true).unwrap();
    // A crash after the plan was saved replays it, more than once.
    for _ in 0..2 {
        save_json(&dir.path().join("sharing-change.json"), &plan).unwrap();
        recover(dir.path()).unwrap();
    }
    let config = read_config(dir.path()).unwrap();
    assert!(delivery::is_opted_in(&conn, &grok("bot")).unwrap());
    assert_eq!(sent(&conn, &config.job_id), set(&["old", "recent", "bot"]));
}

#[test]
fn switching_to_all_withholds_a_grok_bot_session_chosen_only_under_selected() {
    let (dir, config) = fixture(SharingMode::Selected);
    let conn = db(dir.path()).unwrap();
    capture(&conn, "grok-bot:bot");
    capture(&conn, "grok-bot:other");
    drop(conn);
    // `selected` is unchanged: a chosen Grok Bot session uploads, and
    // choosing it there records no opt-in.
    let config = apply(dir.path(), config, None, &["grok-bot:bot"], true);
    let conn = db(dir.path()).unwrap();
    assert_eq!(sent(&conn, &config.job_id), set(&["bot"]));
    assert!(!delivery::is_opted_in(&conn, &grok("bot")).unwrap());
    assert_eq!(
        row(dir.path(), &config, "bot"),
        (true, "uploaded".into(), false)
    );
    assert_eq!(
        row(dir.path(), &config, "other"),
        (false, "not_shared".into(), false)
    );
    drop(conn);
    let config = apply(dir.path(), config, Some(SharingMode::All), &[], true);
    let conn = db(dir.path()).unwrap();
    assert_eq!(sent(&conn, &config.job_id), set(&["old", "recent"]));
    for id in ["bot", "other"] {
        assert!(delivery::is_explicitly_excluded(&conn, &grok(id)).unwrap());
    }
    assert!(delivery::user_exclusions(&conn).unwrap().is_empty());
}

#[test]
fn an_enforced_all_keeps_the_grok_bot_floor() {
    let (dir, config) = fixture(SharingMode::New);
    let conn = db(dir.path()).unwrap();
    capture(&conn, "grok-bot:bot");
    capture(&conn, "grok-bot:chosen");
    drop(conn);
    let _ = apply(dir.path(), config, None, &["grok-bot:chosen"], true);
    // The organization enforcing `all` runs the same `sharing set` command.
    change(dir.path(), Some(SharingMode::All), &[], true).unwrap();
    let config = read_config(dir.path()).unwrap();
    assert_eq!(mode(&config), SharingMode::All);
    let conn = db(dir.path()).unwrap();
    assert_eq!(
        sent(&conn, &config.job_id),
        set(&["old", "recent", "chosen"])
    );
    // Applying it again leaves the job, and the floor, in place.
    change(dir.path(), Some(SharingMode::All), &[], true).unwrap();
    let config = read_config(dir.path()).unwrap();
    assert!(sent(&conn, &config.job_id).is_empty());
    assert!(!delivery::is_shareable(&conn, &grok("bot")).unwrap());
}

#[test]
fn every_other_source_is_unchanged_by_the_floor() {
    let (dir, config) = fixture(SharingMode::All);
    let conn = db(dir.path()).unwrap();
    for key in ["grok:cli", "codex:later", "claude:later"] {
        capture(&conn, key);
    }
    assert_eq!(
        sent(&conn, &config.job_id),
        set(&["old", "recent", "cli", "later"])
    );
    assert!(delivery::awaiting_opt_in(&conn).unwrap().is_empty());
    let mut keys = vec![];
    for key in ["grok:cli", "codex:later", "claude:later", "codex:recent"] {
        let id = parse_key(key).unwrap();
        assert!(!delivery::awaits_opt_in(&conn, &id).unwrap(), "{key}");
        keys.push(id);
    }
    // Upload on records no opt-in for them.
    drop(conn);
    let _ = apply(dir.path(), config, None, &["codex:later"], true);
    let conn = db(dir.path()).unwrap();
    for id in keys {
        assert!(!delivery::is_opted_in(&conn, &id).unwrap());
    }
}
