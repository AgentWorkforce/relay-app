//! The queue's registration fence through the production selection helpers.
use super::*;
use agent_relay_node::relay::{
    daemon::{Config, Plugins},
    paths::CorePaths,
    sessions::SessionDirectory,
    store::{AgentAlias, Registration},
    workspace::Secret,
};
use std::sync::atomic::{AtomicUsize, Ordering};

const CAST: &str = "https://cast.example.invalid";
const KEY: &str = "rk_live_nativefixture";
const NAME: &str = "native-chat-fixture";

#[derive(Default)]
struct NoDiscovery(AtomicUsize);

impl SessionDirectory for NoDiscovery {
    fn sessions(&self) -> Vec<DiscoveredSession> {
        self.0.fetch_add(1, Ordering::SeqCst);
        panic!("registration snapshot/admission must not discover provider sessions")
    }
}

struct Harness {
    _home: tempfile::TempDir,
    core: Arc<Core>,
    discovery: Arc<NoDiscovery>,
}

impl Harness {
    fn new() -> Self {
        let home = tempfile::tempdir().unwrap();
        let discovery = Arc::new(NoDiscovery::default());
        let config = Config {
            paths: CorePaths::for_socket(home.path().join("core.sock")).unwrap(),
            home: home.path().into(),
            app_data_dir: home.path().join("app-data"),
            env: Default::default(),
            version: "native-fence-test".into(),
            host_name: "Native Test Desk.local".into(),
            rediscover_every: Duration::from_secs(3600),
            push_timing: Default::default(),
            delivery_timing: Default::default(),
        };
        let (core, _) = Core::with_plugins(
            config,
            Plugins {
                sessions: discovery.clone(),
                ..Plugins::default()
            },
        );
        core.store
            .update(|store| {
                store.cloud = Some(
                    serde_json::from_value(json!({
                        "key": KEY, "baseURL": CAST,
                        "workspaceID": "rw_native_fixture"
                    }))
                    .unwrap(),
                );
                store
                    .registrations
                    .push(registration(NAME, "cse_01NativeFixture"));
                store
                    .tokens
                    .insert(NAME.into(), Secret::new("fixture-owner-token"));
            })
            .unwrap();
        // This is only Core's local workspace discovery, without verification,
        // provider reads or the daemon. No runtime exists to start background work.
        core.rediscover_workspace();
        assert_eq!(core.workspace().unwrap().base_url, CAST);
        Self {
            _home: home,
            core,
            discovery,
        }
    }

    fn candidate(&self) -> Candidate {
        let mut selected = candidates(&self.core);
        assert_eq!(selected.len(), 1);
        selected.pop().unwrap()
    }

    fn mutate(&self, change: impl FnOnce(&mut Registration)) {
        self.core
            .store
            .update(|store| change(&mut store.registrations[0]))
            .unwrap();
    }
}

fn registration(name: &str, session: &str) -> Registration {
    serde_json::from_value(json!({
        "name": name, "agentID": format!("agent-{name}"),
        "target": { "kind": "claude-cloud", "id": session },
        "owner_input_generation": "registration-v1",
        "title": "Native Chat fixture", "baseURL": CAST,
        "registeredAt": "2026-12-30T12:00:00Z",
        "workspaceKey": KEY, "machinePrefix": "native-test-desk"
    }))
    .unwrap()
}

fn alias() -> AgentAlias {
    serde_json::from_value(json!({
        "name": "native-alias", "agentID": "alias-agent",
        "token": "fixture-alias-token", "owner_input_generation": "alias-v1",
        "registeredAt": "2026-12-30T12:01:00Z"
    }))
    .unwrap()
}

#[test]
fn replacement_between_snapshot_and_initial_admission_is_not_adopted() {
    let h = Harness::new();
    let queued = h.candidate();
    h.mutate(|registration| {
        registration.owner_input_generation = Some("registration-v2".into());
        registration.agent_id = "replacement-agent".into();
        registration.registered_at = "2026-12-30T12:00:01Z".into();
    });
    assert!(!registration_current(&h.core, &queued));
    // A subsequent call may capture the new instance; the queued call cannot.
    let replacement = h.candidate();
    assert_eq!(queued.target, replacement.target);
    assert!(registration_current(&h.core, &replacement));
}

#[test]
fn registration_replacement_after_witness_admission_fails_the_next_check() {
    let h = Harness::new();
    let queued = h.candidate();
    assert!(registration_current(&h.core, &queued));
    // Models the external witness read finishing before the second admission.
    h.mutate(|registration| {
        registration.owner_input_generation = Some("registration-v2".into());
    });
    assert!(!registration_current(&h.core, &queued));
}

#[test]
fn alias_replacement_at_either_admission_cannot_rebind_the_sender() {
    let h = Harness::new();
    h.mutate(|registration| registration.alias = Some(alias()));
    let before_witness = h.candidate();
    assert!(registration_current(&h.core, &before_witness));
    h.mutate(|registration| {
        let alias = registration.alias.as_mut().unwrap();
        alias.name = "replacement-alias".into();
        alias.agent_id = "replacement-alias-agent".into();
        alias.token = Secret::new("replacement-alias-token");
        alias.owner_input_generation = Some("alias-v2".into());
    });
    assert!(!registration_current(&h.core, &before_witness));

    let after_witness = h.candidate();
    assert!(registration_current(&h.core, &after_witness));
    h.mutate(|registration| {
        registration.alias.as_mut().unwrap().token = Secret::new("alias-token-rotated");
    });
    assert!(!registration_current(&h.core, &after_witness));
}

#[test]
fn owner_token_rotation_and_workspace_switch_invalidate_the_captured_call() {
    let h = Harness::new();
    let queued = h.candidate();
    h.core
        .store
        .update(|store| {
            store
                .tokens
                .insert(NAME.into(), Secret::new("owner-token-rotated"));
        })
        .unwrap();
    assert!(!registration_current(&h.core, &queued));

    let with_rotated_token = h.candidate();
    assert!(registration_current(&h.core, &with_rotated_token));
    h.core
        .store
        .update(|store| {
            store.cloud.as_mut().unwrap().key = Secret::new("rk_live_otherworkspace");
        })
        .unwrap();
    h.core.rediscover_workspace();
    assert!(!registration_current(&h.core, &with_rotated_token));
}

#[test]
fn snapshot_and_admission_are_source_free_and_display_refresh_stays_current() {
    let h = Harness::new();
    h.mutate(|registration| registration.alias = Some(alias()));
    let queued = h.candidate();
    assert!(registration_current(&h.core, &queued));
    h.mutate(|registration| {
        registration.title = "A refreshed display title".into();
        registration.missing_since = Some("2026-12-30T12:02:00Z".into());
        registration.retired_aliases = None;
    });
    assert!(registration_current(&h.core, &queued));
    assert_eq!(h.discovery.0.load(Ordering::SeqCst), 0);
}

#[test]
fn selection_bounds_registrations_before_any_provider_lookup() {
    let h = Harness::new();
    h.core
        .store
        .update(|store| {
            for i in 0..MAX_CANDIDATES + 10 {
                let name = format!("native-{i}");
                store
                    .registrations
                    .push(registration(&name, &format!("cse_01NativeFixture{i}")));
                store
                    .tokens
                    .insert(name, Secret::new("fixture-owner-token"));
            }
        })
        .unwrap();
    // One overflow sentinel lets orchestration refuse over-capacity instead
    // of selecting an arbitrary subset and scanning the provider anyway.
    assert_eq!(candidates(&h.core).len(), MAX_CANDIDATES + 1);
    assert_eq!(h.discovery.0.load(Ordering::SeqCst), 0);
}
