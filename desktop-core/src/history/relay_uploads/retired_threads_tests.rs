//! A Codex thread taken off the relay does not join it again
//! by itself (AgentWorkforce/relay-app#31): not on the next pass, not after
//! a restart, and only on activity well after it was retired.

use super::retired_threads::{self, RetiredThreads, Seen, FILE, KEEP_MS, SETTLE_MS};
use super::*;
use agent_relay_node::relay::daemon::{Config, SessionPolicy};
use agent_relay_node::relay::paths::CorePaths;
use agent_relay_node::relay::store::{iso8601_from_seconds, Registration, SessionKind};
use agent_relay_node::relay::workspace::Secret;
use std::collections::{BTreeMap, HashMap};

const OLD: &str = "019b0000-0000-7000-8000-00000000000a";
const FRESH: &str = "019b0000-0000-7000-8000-00000000000b";
const OTHER: &str = "019b0000-0000-7000-8000-00000000000c";
const NOW: i64 = 1_800_000_000_000;

fn codex(id: &str) -> SessionTarget {
    SessionTarget::new(SessionKind::Codex, id)
}

fn registration(name: &str, id: &str) -> Registration {
    serde_json::from_value(serde_json::json!({
        "name": name, "agentID": format!("agent-{name}"), "target": codex(id),
        "title": name, "baseURL": "https://cast.agentrelay.com",
        "workspaceKey": "rk_live_test", "registeredAt": iso8601_from_seconds(0.0),
        "machinePrefix": "test-desk",
    }))
    .unwrap()
}

fn seen(registrations: &[Registration]) -> Vec<Seen> {
    Seen::of(registrations)
}

/// Unregistering a Codex thread retires it; the next pass admits
/// every other session but not that one.
#[test]
fn an_unregistered_thread_is_retired() {
    let retired = RetiredThreads::default();
    let old = registration("codex-repo-delegated-task", OLD);
    retired.observe(seen(&[old]), NOW);
    retired.observe(seen(&[]), NOW + 10);
    let targets = [codex(OLD), codex(OTHER)];
    assert_eq!(retired.retired(&targets), [codex(OLD)]);
    let held = retired.still_retired(retired.retired(&targets), &HashMap::new());
    assert_eq!(
        retired_threads::without(Admission::All, &targets, &held),
        Admission::Only([codex(OTHER)].into_iter().collect())
    );
    assert_eq!(
        retired_threads::without(
            Admission::Only(targets.iter().cloned().collect()),
            &targets,
            &held
        ),
        Admission::Only([codex(OTHER)].into_iter().collect())
    );
    assert_eq!(
        retired_threads::without(Admission::Unknown(None), &targets, &held),
        Admission::Unknown(None)
    );
}

/// An archived registration that leaves went with its archived session:
/// nothing is retired. Neither is anything on the first observation, nor
/// any other provider.
#[test]
fn only_an_unarchived_codex_registration_leaving_retires_its_thread() {
    let retired = RetiredThreads::default();
    let mut archived = registration("archived", FRESH);
    archived.archived_at = Some(iso8601_from_seconds(1.0));
    let mut claude = registration("claude", OTHER);
    claude.target = SessionTarget::new(SessionKind::ClaudeTerminal, OTHER);
    retired.observe(seen(&[archived, claude]), NOW);
    retired.observe(seen(&[]), NOW + 10);
    let targets = [
        codex(FRESH),
        SessionTarget::new(SessionKind::ClaudeTerminal, OTHER),
    ];
    assert!(retired.retired(&targets).is_empty());

    // The first observation of a process only remembers (see `observe`).
    let first = RetiredThreads::default();
    first.observe(seen(&[]), NOW);
    assert!(first.retired(&[codex(OLD)]).is_empty());
}

/// The kit stops the old Codex app-server before it unregisters the lead
/// row, and the core may mark that row ended (`missing_since`) in between.
/// Its unregister still retires the thread, and it stays off.
#[test]
fn a_row_marked_ended_before_its_unregister_is_still_held_off() {
    let retired = RetiredThreads::default();
    let mut lead = registration("layered-repo", OLD);
    retired.observe(seen(std::slice::from_ref(&lead)), NOW);
    lead.missing_since = Some(iso8601_from_seconds(1.0));
    retired.observe(seen(std::slice::from_ref(&lead)), NOW + 5);
    retired.observe(seen(&[]), NOW + 10);
    let targets = [codex(OLD), codex(FRESH)];
    let held = retired.still_retired(retired.retired(&targets), &HashMap::new());
    assert_eq!(held, [codex(OLD)].into_iter().collect());
    assert_eq!(
        retired_threads::without(Admission::All, &targets, &held),
        Admission::Only([codex(FRESH)].into_iter().collect())
    );
}

/// The mark is saved beside the core's store: a restart keeps the thread
/// off the relay, and the file says which thread and when.
#[test]
fn the_retired_mark_survives_a_restart() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("app-data");
    let before = RetiredThreads::open(&dir);
    before.observe(seen(&[registration("lead", &OLD.to_uppercase())]), NOW);
    before.observe(seen(&[]), NOW + 10);
    drop(before);

    let saved: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.join(FILE)).unwrap()).unwrap();
    assert_eq!(saved, serde_json::json!({"threads": {OLD: NOW + 10}}));

    let after = RetiredThreads::open(&dir);
    // The first pass after a restart only remembers what it sees.
    after.observe(seen(&[]), NOW + 20);
    assert_eq!(
        after.still_retired(vec![codex(OLD)], &HashMap::new()),
        [codex(OLD)].into_iter().collect()
    );
    // A file that cannot be read keeps nothing off.
    std::fs::write(dir.join(FILE), "not json").unwrap();
    assert!(RetiredThreads::open(&dir).retired(&[codex(OLD)]).is_empty());
}

/// The stopped turn's own last writes are no new activity; an update
/// `SETTLE_MS` after retirement is, and ends the mark for good. Joining by
/// hand (the thread registered again) ends it too. Marks are forgotten after
/// `KEEP_MS`.
#[test]
fn new_activity_or_joining_by_hand_ends_the_mark() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("app-data");
    let retired = RetiredThreads::open(&dir);
    let old = registration("lead", OLD);
    retired.observe(seen(std::slice::from_ref(&old)), NOW);
    retired.observe(seen(&[]), NOW);

    let stopping = HashMap::from([(codex(OLD), NOW + SETTLE_MS - 1)]);
    assert_eq!(
        retired.still_retired(vec![codex(OLD)], &stopping),
        [codex(OLD)].into_iter().collect()
    );
    let active = HashMap::from([(codex(OLD), NOW + SETTLE_MS)]);
    assert!(retired.still_retired(vec![codex(OLD)], &active).is_empty());
    assert!(retired.retired(&[codex(OLD)]).is_empty());
    assert!(RetiredThreads::open(&dir).retired(&[codex(OLD)]).is_empty());

    retired.observe(seen(std::slice::from_ref(&old)), NOW);
    retired.observe(seen(&[]), NOW);
    assert_eq!(retired.retired(&[codex(OLD)]), [codex(OLD)]);
    retired.observe(seen(&[old]), NOW + 1);
    assert!(retired.retired(&[codex(OLD)]).is_empty());

    retired.observe(seen(&[registration("other", OTHER)]), NOW);
    retired.observe(seen(&[]), NOW);
    retired.observe(seen(&[]), NOW + KEEP_MS);
    assert!(retired.retired(&[codex(OTHER)]).is_empty());
}

#[test]
fn a_workspace_key_rotation_keeps_the_retirement_on_the_original_thread() {
    let root = tempfile::tempdir().unwrap();
    let mut old = registration("lead", OLD);
    old.workspace_key = Some(Secret::new("previous-workspace-key-fixture"));
    let mut fresh = registration("lead", FRESH);
    fresh.workspace_key = Some(Secret::new("current-workspace-key-fixture"));
    fresh.agent_id = "fresh-agent".into();

    let journal = RetiredThreads::open(root.path());
    journal.observe(seen(&[old]), NOW);
    journal.observe(seen(std::slice::from_ref(&fresh)), NOW + 10);
    drop(journal);

    let journal = RetiredThreads::open(root.path());
    journal.observe(seen(&[fresh]), NOW + 20);
    let targets = [codex(OLD), codex(FRESH)];
    assert_eq!(journal.retired(&targets), [codex(OLD)]);
    let fresh_activity = HashMap::from([(codex(FRESH), NOW + 10 + SETTLE_MS)]);
    let held = journal.still_retired(journal.retired(&targets), &fresh_activity);
    assert_eq!(held, [codex(OLD)].into_iter().collect());
}

#[test]
fn two_addresses_on_one_host_keep_separate_retired_threads() {
    let journal = RetiredThreads::default();
    let first = registration("first", OLD);
    let second = registration("second", FRESH);
    assert_eq!(first.machine_prefix, second.machine_prefix);
    assert_ne!(
        first.direct_address("test-desk"),
        second.direct_address("test-desk")
    );
    journal.observe(seen(&[first.clone(), second.clone()]), NOW);
    journal.observe(seen(&[second]), NOW + 10);
    journal.observe(seen(&[first]), NOW + 20);

    let targets = [codex(OLD), codex(FRESH)];
    assert_eq!(journal.retired(&targets), [codex(FRESH)]);
    let first_activity = HashMap::from([(codex(OLD), NOW + 20 + SETTLE_MS)]);
    let held = journal.still_retired(journal.retired(&targets), &first_activity);
    assert_eq!(held, [codex(FRESH)].into_iter().collect());
    assert_eq!(
        retired_threads::without(Admission::All, &targets, &held),
        Admission::Only([codex(OLD)].into_iter().collect())
    );
}

/// Through the session policy the core asks: the rotation's unregister is
/// seen even before its `agents` event reaches the watcher, and the old
/// thread stays off while the fresh one is admitted.
#[tokio::test]
async fn the_session_policy_does_not_admit_an_unregistered_thread_again() {
    let root = tempfile::tempdir().unwrap();
    let (core, _) = Core::new(Config {
        paths: CorePaths::for_socket(root.path().join("core.sock")).unwrap(),
        home: root.path().into(),
        app_data_dir: root.path().join("app-data"),
        env: BTreeMap::new(),
        version: "test".into(),
        host_name: "Test Desk".into(),
        rediscover_every: std::time::Duration::from_secs(3600),
        push_timing: Default::default(),
        delivery_timing: Default::default(),
    });
    let uploader = Arc::new(Uploader::new(Arc::new(
        crate::history::uploader::ProcessRunner::new(root.path().join("must-not-run"))
            .with_env("HOME", root.path()),
    )));
    // Another workspace's install leaves this relay's admission to its
    // setting: every session, but for those retired here.
    core.store
        .update(|store| {
            store.cloud = Some(agent_relay_node::relay::store::CloudWorkspace {
                key: Secret::new("rk_live_test"),
                base_url: "https://cast.agentrelay.com".into(),
                account_workspace_id: Some("workspace".into()),
                ..Default::default()
            })
        })
        .unwrap();
    uploader.attach(crate::history::uploader::Install::from_json(
        &serde_json::json!({
            "site_url": "https://agentrelay.com",
            "workspace_id": "another-workspace",
            "directory": root.path().join("install").to_str().unwrap(),
        }),
    ));
    let policy = |uploads: RelayUploads| {
        uploads.looked_for_install();
        UploaderPolicy {
            uploader: uploader.clone(),
            uploads: Arc::new(uploads),
        }
    };
    let running = policy(RelayUploads::new(&root.path().join("app-data")));
    let old = registration("codex-repo-delegated-task", OLD);
    core.store
        .update(|store| assert!(store.add(old.clone(), Secret::new("old"))))
        .unwrap();
    let candidates = vec![codex(FRESH)];
    assert_eq!(
        running.admitted(&core, candidates.clone()).await,
        Admission::All
    );

    core.store.update(|store| store.remove(&old.name)).unwrap();
    let candidates = vec![codex(OLD), codex(FRESH)];
    assert_eq!(
        running.admitted(&core, candidates.clone()).await,
        Admission::Only([codex(FRESH)].into_iter().collect())
    );
    // Still off on the next pass, and after a restart.
    assert_eq!(
        running.admitted(&core, candidates.clone()).await,
        Admission::Only([codex(FRESH)].into_iter().collect())
    );
    let restarted = policy(RelayUploads::new(&root.path().join("app-data")));
    assert_eq!(
        restarted.admitted(&core, candidates).await,
        Admission::Only([codex(FRESH)].into_iter().collect())
    );
}

/// A rotation as the layered kit runs it: the Desktop put the fresh lead
/// session on by itself, the kit renamed that row to the lead's name and
/// unregistered the old one. The rename keeps the fresh thread's row, so it
/// is never retired; the old thread is, by its thread id: a pass that would
/// bring it back under any name (`codex-repo-delegated-task-2`, say) is
/// refused it, whatever case the id is given in.
#[tokio::test]
async fn a_rotation_retires_the_old_thread_by_id_and_never_the_fresh_one() {
    let root = tempfile::tempdir().unwrap();
    let (core, _) = Core::new(Config {
        paths: CorePaths::for_socket(root.path().join("core.sock")).unwrap(),
        home: root.path().into(),
        app_data_dir: root.path().join("app-data"),
        env: BTreeMap::new(),
        version: "test".into(),
        host_name: "Test Desk".into(),
        rediscover_every: std::time::Duration::from_secs(3600),
        push_timing: Default::default(),
        delivery_timing: Default::default(),
    });
    let retired = RetiredThreads::open(&root.path().join("app-data"));
    let mut old = registration("codex-repo-delegated-task", OLD);
    old.auto_activated = Some(true);
    old.alias = Some(agent_relay_node::relay::store::AgentAlias {
        name: "layered-repo".into(),
        agent_id: "agent-lead-old".into(),
        token: Secret::new("old-lead"),
        registered_at: iso8601_from_seconds(1.0),
        gate: None,
        owner_input_generation: None,
    });
    let mut fresh = registration("codex-repo-session", FRESH);
    fresh.auto_activated = Some(true);
    core.store
        .update(|store| {
            assert!(store.add(old.clone(), Secret::new("old")));
            assert!(store.add(fresh.clone(), Secret::new("fresh")));
        })
        .unwrap();
    retired.observe_core(&core);
    // The kit unregisters the old row, then renames the fresh one in place.
    core.store.update(|store| store.remove(&old.name)).unwrap();
    retired.observe_core(&core);
    let mut renamed = fresh.clone();
    renamed.alias = old.alias.clone();
    core.store.update(|store| store.update(renamed)).unwrap();
    retired.observe_core(&core);

    let upper = SessionTarget::new(SessionKind::Codex, OLD.to_uppercase());
    assert!(retired.retired(&[codex(FRESH)]).is_empty());
    assert_eq!(retired.retired(&[codex(OLD)]), [codex(OLD)]);
    assert_eq!(retired.retired(std::slice::from_ref(&upper)), [upper]);
    assert_eq!(
        retired_threads::without(Admission::All, &[codex(OLD), codex(FRESH)], &{
            retired.still_retired(vec![codex(OLD)], &HashMap::new())
        }),
        Admission::Only([codex(FRESH)].into_iter().collect())
    );
    // The fresh lead later rotates out too: its own id is what is retired.
    core.store
        .update(|store| store.remove("codex-repo-session"))
        .unwrap();
    retired.observe_core(&core);
    assert_eq!(retired.retired(&[codex(FRESH)]), [codex(FRESH)]);
}

/// After a failed rotation the kit resumes the same old thread within
/// seconds and registers it by hand, well inside `SETTLE_MS`. An explicit
/// register never asks the session policy (the core's `register_target` and
/// `register_session` admit no candidate), so the mark cannot refuse it;
/// the next pass sees it registered and ends the mark, and the thread is
/// admitted again when it later leaves the relay and comes back by itself.
#[tokio::test]
async fn a_retired_thread_registered_by_hand_within_the_settle_window_is_unmarked() {
    let root = tempfile::tempdir().unwrap();
    let (core, _) = Core::new(Config {
        paths: CorePaths::for_socket(root.path().join("core.sock")).unwrap(),
        home: root.path().into(),
        app_data_dir: root.path().join("app-data"),
        env: BTreeMap::new(),
        version: "test".into(),
        host_name: "Test Desk".into(),
        rediscover_every: std::time::Duration::from_secs(3600),
        push_timing: Default::default(),
        delivery_timing: Default::default(),
    });
    let dir = root.path().join("app-data");
    let retired = RetiredThreads::open(&dir);
    let lead = registration("layered-repo", OLD);
    core.store
        .update(|store| assert!(store.add(lead.clone(), Secret::new("lead"))))
        .unwrap();
    retired.observe_core(&core);
    core.store.update(|store| store.remove(&lead.name)).unwrap();
    retired.observe_core(&core);
    assert_eq!(retired.retired(&[codex(OLD)]), [codex(OLD)]);

    // Seconds later, nowhere near SETTLE_MS: the kit registers it by hand.
    core.store
        .update(|store| assert!(store.add(lead.clone(), Secret::new("lead"))))
        .unwrap();
    retired.observe_core(&core);
    assert!(retired.retired(&[codex(OLD)]).is_empty());
    assert!(RetiredThreads::open(&dir).retired(&[codex(OLD)]).is_empty());
    let held = retired.still_retired(vec![codex(OLD)], &HashMap::new());
    assert!(held.is_empty());
    assert_eq!(
        retired_threads::without(Admission::All, &[codex(OLD)], &held),
        Admission::All
    );
}
