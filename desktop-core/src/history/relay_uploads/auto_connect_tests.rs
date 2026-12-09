//! Auto-connect against every Upload policy, for a fresh install and for an
//! upgraded one that still follows Upload policy. `auto_activate` Off never
//! reaches the policy: the core puts no session on the relay by itself then
//! (`agents::auto_activation`), whatever any policy admits.

use super::*;
use crate::history::auto_connect::AutoConnect;
use crate::history::delivery::{self, SessionIdentity};
use crate::history::uploader::{Install, ProcessRunner};
use agent_relay_node::relay::daemon::{Config, SessionPolicy};
use agent_relay_node::relay::paths::CorePaths;
use agent_relay_node::relay::store::{CloudWorkspace, SessionKind};
use agent_relay_node::relay::workspace::Secret;
use std::collections::HashSet;

struct Fixture {
    _root: tempfile::TempDir,
    install: tempfile::TempDir,
    core: Arc<Core>,
    uploader: Arc<Uploader>,
}

fn identity(id: &str) -> SessionIdentity {
    SessionIdentity {
        source: "codex".into(),
        session_id: id.into(),
    }
}

fn target(id: &str) -> SessionTarget {
    SessionTarget::new(SessionKind::Codex, id)
}

/// An install of the relay's workspace sharing `mode`, holding `chosen`
/// (selected), `other` (captured, never selected) and `deleted` (its upload
/// deleted from Cloud).
fn fixture(mode: &str) -> Fixture {
    let install = crate::history::delivery_status::status_tests::install(&[
        "codex:chosen",
        "codex:other",
        "codex:deleted",
    ]);
    let config_path = install.path().join("config.json");
    let mut config: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&config_path).unwrap()).unwrap();
    config["sharing_mode"] = mode.into();
    std::fs::write(&config_path, serde_json::to_vec(&config).unwrap()).unwrap();
    let conn = delivery::open_db(&install.path().join("history.db")).unwrap();
    let job = config["job_id"].as_str().unwrap();
    // Sharing `all` keeps the all-sources job; the others choose members.
    if mode != "all" {
        delivery::adopt_session_job(&conn, job, &[identity("chosen"), identity("deleted")])
            .unwrap();
    }
    std::fs::write(
        install.path().join("deleted-uploads.json"),
        serde_json::to_vec(&BTreeMap::from([(
            "codex:deleted",
            vec![identity("deleted")],
        )]))
        .unwrap(),
    )
    .unwrap();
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
    core.store
        .update(|store| {
            store.cloud = Some(CloudWorkspace {
                key: Secret::new("rk_live_test"),
                base_url: "https://cast.agentrelay.com".into(),
                account_workspace_id: Some("workspace".into()),
                ..Default::default()
            })
        })
        .unwrap();
    let uploader = Arc::new(Uploader::new(Arc::new(
        ProcessRunner::new(root.path().join("must-not-run")).with_env("HOME", root.path()),
    )));
    uploader.attach(Install::from_json(&serde_json::json!({
        "site_url": "https://agentrelay.com",
        "workspace_id": "workspace",
        "directory": install.path().to_str().unwrap(),
    })));
    Fixture {
        _root: root,
        install,
        core,
        uploader,
    }
}

fn targets() -> Vec<SessionTarget> {
    ["chosen", "other", "deleted"]
        .into_iter()
        .map(target)
        .chain([SessionTarget::new(SessionKind::OpenClaw, "agent")])
        .collect()
}

async fn admission(f: &Fixture, auto_connect: AutoConnect) -> Admission {
    let uploads = Arc::new(RelayUploads {
        auto_connect,
        ..Default::default()
    });
    uploads.looked_for_install();
    let policy = UploaderPolicy {
        uploader: f.uploader.clone(),
        uploads,
    };
    policy.admitted(&f.core, targets()).await
}

fn only(ids: &[&str]) -> Admission {
    Admission::Only(
        ids.iter()
            .map(|id| match *id {
                "openclaw" => SessionTarget::new(SessionKind::OpenClaw, "agent"),
                id => target(id),
            })
            .collect::<HashSet<_>>(),
    )
}

/// Every Upload policy admits the same sessions to join by themselves:
/// all but the one whose upload was deleted. An upgraded install that has
/// not chosen keeps what it admitted before, and the person's choice
/// either way ends that.
#[tokio::test]
async fn joining_by_itself_is_apart_from_upload_policy_unless_an_upgrade_keeps_it() {
    let everything = only(&["chosen", "other", "openclaw"]);
    let before = [
        ("selected", only(&["chosen", "openclaw"])),
        ("new", only(&["chosen", "openclaw"])),
        ("all", only(&["chosen", "other", "openclaw"])),
    ];
    for (mode, upgraded) in before {
        let f = fixture(mode);
        assert_eq!(
            admission(&f, AutoConnect::default()).await,
            everything,
            "{mode}"
        );
        let since = "2026-11-01T00:00:00Z";
        assert_eq!(
            admission(&f, AutoConnect::upgraded(since)).await,
            upgraded,
            "{mode}"
        );
        for choice in [true, false] {
            let chosen = AutoConnect::upgraded(since);
            chosen.person_changed(&serde_json::Map::from_iter([(
                "auto_activate".into(),
                serde_json::Value::Bool(choice),
            )]));
            assert_eq!(admission(&f, chosen).await, everything, "{mode} {choice}");
        }
    }
}

/// Without an install of the relay's workspace here, nothing uploads and
/// nothing was deleted from here: every session may join by itself. A
/// deletion journal that cannot be read fails closed, and says why.
#[tokio::test]
async fn nothing_uploading_does_not_keep_sessions_off_the_relay() {
    let f = fixture("selected");
    f.uploader.attach(None);
    assert_eq!(admission(&f, AutoConnect::default()).await, Admission::All);
    f.uploader.attach(Install::from_json(&serde_json::json!({
        "site_url": "https://agentrelay.com",
        "workspace_id": "another",
        "directory": f.install.path().to_str().unwrap(),
    })));
    assert_eq!(admission(&f, AutoConnect::default()).await, Admission::All);
    f.uploader.attach(Install::from_json(&serde_json::json!({
        "site_url": "https://agentrelay.com",
        "workspace_id": "workspace",
        "directory": f.install.path().to_str().unwrap(),
    })));
    std::fs::remove_file(f.install.path().join("deleted-uploads.json")).unwrap();
    assert_eq!(admission(&f, AutoConnect::default()).await, Admission::All);
    std::fs::write(f.install.path().join("deleted-uploads.json"), b"not json").unwrap();
    assert!(matches!(
        admission(&f, AutoConnect::default()).await,
        Admission::Unknown(Some(why)) if why.starts_with("Could not read which uploads were deleted")
    ));
}
