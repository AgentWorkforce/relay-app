//! Desktop applies Core's retirement marks to automatic admission.

use super::{retired_threads::without_held_threads, *};
use agent_relay_node::relay::daemon::{Config, Plugins, SessionPolicy};
use agent_relay_node::relay::paths::CorePaths;
use agent_relay_node::relay::sessions::{DiscoveredSession, SessionDirectory};
use agent_relay_node::relay::state::now_ms;
use agent_relay_node::relay::store::{
    iso8601_from_seconds, CloudWorkspace, Registration, SessionKind, Store, RETIRED_KEEP_MS,
    RETIRED_SETTLE_MS,
};
use agent_relay_node::relay::workspace::Secret;
use std::collections::HashMap;
use std::path::Path;

const OLD: &str = "019b0000-0000-7000-8000-00000000000a";
const FRESH: &str = "019b0000-0000-7000-8000-00000000000b";
const RETIRED: i64 = 1_800_000_000_000;

fn codex(id: &str) -> SessionTarget {
    SessionTarget::new(SessionKind::Codex, id)
}

fn registration(name: &str, id: &str) -> Registration {
    serde_json::from_value(serde_json::json!({
        "name": name, "agentID": format!("agent-{name}"), "target": codex(id),
        "title": name, "baseURL": "https://cast.agentrelay.com",
        "workspaceKey": "workspace-key-fixture", "registeredAt": iso8601_from_seconds(0.0),
        "machinePrefix": "test-desk",
    }))
    .unwrap()
}

fn core(root: &Path, plugins: Plugins) -> Arc<Core> {
    Core::with_plugins(
        Config {
            paths: CorePaths::for_socket(root.join("core.sock")).unwrap(),
            home: root.into(),
            app_data_dir: root.join("app-data"),
            env: BTreeMap::new(),
            version: "test".into(),
            host_name: "Test Desk".into(),
            rediscover_every: std::time::Duration::from_secs(3600),
            push_timing: Default::default(),
            delivery_timing: Default::default(),
        },
        plugins,
    )
    .0
}

fn account_workspace(store: &mut Store) {
    store.cloud = Some(CloudWorkspace {
        key: Secret::new("workspace-key-fixture"),
        base_url: "https://cast.agentrelay.com".into(),
        account_workspace_id: Some("workspace".into()),
        ..Default::default()
    });
}

fn policy(root: &Path) -> UploaderPolicy {
    // A different workspace's upload policy leaves admission to this relay.
    let uploader = Arc::new(Uploader::new(Arc::new(
        crate::history::uploader::ProcessRunner::new(root.join("must-not-run"))
            .with_env("HOME", root),
    )));
    uploader.attach(crate::history::uploader::Install::from_json(
        &serde_json::json!({
            "site_url": "https://example.test",
            "workspace_id": "another-workspace",
            "directory": root.join("install").to_str().unwrap(),
        }),
    ));
    let uploads = Arc::new(RelayUploads::new(&root.join("app-data")));
    uploads.looked_for_install();
    UploaderPolicy { uploader, uploads }
}

#[tokio::test]
async fn normal_lifecycle_cleanup_does_not_hold_an_ended_codex_thread() {
    let root = tempfile::tempdir().unwrap();
    let core = core(root.path(), Plugins::default());
    let admission = policy(root.path());
    let mut ended = registration("ended", OLD);
    ended.auto_activated = Some(true);
    ended.missing_since = Some(iso8601_from_seconds(1.0));
    core.store
        .update(|store| {
            account_workspace(store);
            assert!(store.add(ended.clone(), Secret::new("ended-fixture")));
        })
        .unwrap();
    assert_eq!(
        admission.admitted(&core, vec![codex(FRESH)]).await,
        Admission::All
    );

    // Model Core's lifecycle cleanup: drop the ended row without a mark.
    core.store
        .update(|store| store.remove(&ended.name))
        .unwrap();
    assert_eq!(
        admission.admitted(&core, vec![codex(OLD)]).await,
        Admission::All
    );
}

#[test]
fn a_delayed_observation_uses_the_actual_core_retirement_time() {
    let mut store = Store::default();
    let target = codex(OLD);
    store.retire_codex_thread(&target, RETIRED);
    for (update, expected) in [
        (
            RETIRED + RETIRED_SETTLE_MS - 1,
            Admission::Only(Default::default()),
        ),
        (RETIRED + RETIRED_SETTLE_MS, Admission::All),
        (RETIRED + RETIRED_SETTLE_MS + 10_000, Admission::All),
    ] {
        assert_eq!(
            without_held_threads(
                &store,
                Admission::All,
                std::slice::from_ref(&target),
                &HashMap::from([(target.clone(), update)]),
                RETIRED + RETIRED_SETTLE_MS + 30_000,
            ),
            expected
        );
    }
    assert_eq!(store.codex_thread_retired_at(&target), Some(RETIRED));
}

#[tokio::test]
async fn the_first_policy_call_after_restart_uses_the_persisted_core_mark() {
    let root = tempfile::tempdir().unwrap();
    let old = registration("old", OLD);
    {
        let before = core(root.path(), Plugins::default());
        before
            .store
            .update(|store| {
                account_workspace(store);
                assert!(store.add(old.clone(), Secret::new("old-fixture")));
            })
            .unwrap();
        // Model an explicit removal while no Desktop session-policy pass is running.
        before
            .store
            .update(|store| {
                store.remove(&old.name);
                store.retire_codex_thread(&old.target, now_ms());
            })
            .unwrap();
    }
    let restarted = core(root.path(), Plugins::default());
    let admission = policy(root.path());
    let upper = codex(&OLD.to_uppercase());
    assert_eq!(
        admission
            .admitted(&restarted, vec![upper, codex(FRESH)])
            .await,
        Admission::Only([codex(FRESH)].into_iter().collect())
    );
}

struct Discovery {
    session: DiscoveredSession,
    during_read: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl SessionDirectory for Discovery {
    fn sessions(&self) -> Vec<DiscoveredSession> {
        let callback = self.during_read.lock().unwrap().take();
        if let Some(callback) = callback {
            callback();
        }
        vec![self.session.clone()]
    }
}

#[tokio::test]
async fn stale_activity_cannot_erase_a_newer_retirement_during_discovery() {
    let root = tempfile::tempdir().unwrap();
    let first_removal = now_ms() - RETIRED_SETTLE_MS - 10_000;
    let newer_removal = first_removal + 30_000;
    let discovery = Arc::new(Discovery {
        session: DiscoveredSession {
            target: codex(OLD),
            title: "Earlier discovery".into(),
            directory: None,
            updated_at_ms: Some(first_removal + RETIRED_SETTLE_MS),
            host: None,
            live: true,
            holder: None,
        },
        during_read: Mutex::new(None),
    });
    let core = core(
        root.path(),
        Plugins {
            sessions: discovery.clone(),
            ..Plugins::default()
        },
    );
    core.store
        .update(|store| {
            account_workspace(store);
            store.retire_codex_thread(&codex(OLD), first_removal);
        })
        .unwrap();
    let weak_core = Arc::downgrade(&core);
    *discovery.during_read.lock().unwrap() = Some(Box::new(move || {
        weak_core
            .upgrade()
            .unwrap()
            .store
            .update(|store| {
                store.retire_codex_thread(&codex(OLD), newer_removal);
            })
            .unwrap();
    }));

    let admission = policy(root.path());
    assert_eq!(
        admission
            .admitted(&core, vec![codex(OLD), codex(FRESH)])
            .await,
        Admission::Only([codex(FRESH)].into_iter().collect())
    );
    assert_eq!(
        core.store
            .read(|store| store.codex_thread_retired_at(&codex(OLD))),
        Some(newer_removal)
    );
}

#[test]
fn the_retirement_filter_preserves_other_admission_decisions_and_expires() {
    let mut store = Store::default();
    let targets = [codex(OLD), codex(FRESH)];
    store.retire_codex_thread(&targets[0], RETIRED);
    let no_activity = HashMap::new();
    assert_eq!(
        without_held_threads(
            &store,
            Admission::Only(Default::default()),
            &targets,
            &no_activity,
            RETIRED
        ),
        Admission::Only(Default::default())
    );
    assert_eq!(
        without_held_threads(
            &store,
            Admission::Unknown(None),
            &targets,
            &no_activity,
            RETIRED
        ),
        Admission::Unknown(None)
    );
    assert_eq!(
        without_held_threads(
            &store,
            Admission::All,
            &targets,
            &no_activity,
            RETIRED + RETIRED_KEEP_MS
        ),
        Admission::All
    );
}

#[test]
fn a_workspace_key_rotation_keeps_the_retirement_on_the_original_thread() {
    let mut old = registration("lead", OLD);
    old.workspace_key = Some(Secret::new("previous-workspace-key-fixture"));
    let mut fresh = registration("lead", FRESH);
    fresh.workspace_key = Some(Secret::new("current-workspace-key-fixture"));
    fresh.agent_id = "fresh-agent".into();
    let mut store = Store::default();
    assert!(store.add(old.clone(), Secret::new("old-fixture")));
    store.remove(&old.name);
    store.retire_codex_thread(&old.target, RETIRED);
    assert!(store.add(fresh.clone(), Secret::new("fresh-fixture")));
    let updated = HashMap::from([(fresh.target.clone(), RETIRED + RETIRED_SETTLE_MS)]);
    assert_eq!(
        without_held_threads(
            &store,
            Admission::All,
            &[old.target, fresh.target.clone()],
            &updated,
            RETIRED
        ),
        Admission::Only([fresh.target].into_iter().collect())
    );
}

#[test]
fn two_addresses_on_one_host_keep_separate_retired_threads() {
    let first = registration("first", OLD);
    let second = registration("second", FRESH);
    assert_eq!(first.machine_prefix, second.machine_prefix);
    assert_ne!(
        first.direct_address("test-desk"),
        second.direct_address("test-desk")
    );
    let mut store = Store::default();
    store.retire_codex_thread(&first.target, RETIRED);
    store.retire_codex_thread(&second.target, RETIRED + 10);
    // Store::add models committing the first thread's registration again.
    assert!(store.add(first.clone(), Secret::new("first-fixture")));
    assert!(store.codex_thread_retired_at(&first.target).is_none());
    let updated = HashMap::from([(first.target.clone(), RETIRED + RETIRED_SETTLE_MS + 20)]);
    assert_eq!(
        without_held_threads(
            &store,
            Admission::All,
            &[first.target.clone(), second.target],
            &updated,
            RETIRED + 20
        ),
        Admission::Only([first.target].into_iter().collect())
    );
}
