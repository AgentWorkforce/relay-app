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
/// (selected), `other` (captured, never selected), `hidden` (selected, then
/// hidden or its upload turned off: a saved exclusion), `withheld` (held
/// back by the sharing mode itself, not by a person) and `deleted` (its
/// upload deleted from Cloud).
fn fixture(mode: &str) -> Fixture {
    let install = crate::history::delivery_status::status_tests::install(&[
        "codex:chosen",
        "codex:other",
        "codex:deleted",
        "codex:hidden",
        "codex:withheld",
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
        delivery::adopt_session_job(
            &conn,
            job,
            &[identity("chosen"), identity("deleted"), identity("hidden")],
        )
        .unwrap();
    }
    // Hide and Upload off both save this exclusion.
    delivery::set_session_excluded(&conn, &identity("hidden"), true).unwrap();
    // The sharing mode's own withhold, which is no person's choice.
    delivery::set_policy_excluded(&conn, &identity("withheld"), true).unwrap();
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
    ["chosen", "other", "deleted", "hidden", "withheld"]
        .into_iter()
        .map(target)
        .chain([SessionTarget::new(SessionKind::OpenClaw, "agent")])
        .collect()
}

async fn admission(f: &Fixture, auto_connect: AutoConnect) -> Admission {
    admission_after(f, auto_connect, true).await
}

/// What the policy admits, once the account `looked` for an install or
/// while it has not yet.
async fn admission_after(f: &Fixture, auto_connect: AutoConnect, looked: bool) -> Admission {
    let uploads = Arc::new(RelayUploads {
        auto_connect,
        ..Default::default()
    });
    if looked {
        uploads.looked_for_install();
    }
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
/// all but those a person kept off the relay, by hiding one or turning its
/// upload off, or by deleting its upload from Cloud. An upgraded install that has
/// not chosen keeps what it admitted before, and the person's choice
/// either way ends that.
#[tokio::test]
async fn joining_by_itself_is_apart_from_upload_policy_unless_an_upgrade_keeps_it() {
    // An automatic withhold is Upload policy's, so it does not keep a
    // session off the relay; a person's Hide or Upload off does.
    let everything = only(&["chosen", "other", "withheld", "openclaw"]);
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

/// Without an install here, nothing uploads and no choice was saved here:
/// every session may join by itself. Another workspace's install holds
/// that workspace's choices, not this relay's. The install's own saved
/// exclusions keep their sessions off without the deletion journal, and
/// choices that cannot be read fail closed, and say why.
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
    assert_eq!(
        admission(&f, AutoConnect::default()).await,
        only(&["chosen", "other", "deleted", "withheld", "openclaw"])
    );
    std::fs::write(f.install.path().join("deleted-uploads.json"), b"not json").unwrap();
    assert!(matches!(
        admission(&f, AutoConnect::default()).await,
        Admission::Unknown(Some(why)) if why.starts_with("Could not read which sessions you kept off the relay")
    ));
}

/// At start no install is attached until the account looks for one, though
/// its saved exclusions are already on disk: until then no session joins by
/// itself, so a hidden one never joins while it is found. Once it looked and
/// found none, every session may.
#[tokio::test]
async fn nothing_joins_by_itself_before_the_account_looks_for_an_install() {
    let f = fixture("selected");
    f.uploader.attach(None);
    for auto_connect in [AutoConnect::default(), AutoConnect::upgraded("2026-11-01T00:00:00Z")] {
        assert_eq!(
            admission_after(&f, auto_connect, false).await,
            Admission::Unknown(None)
        );
    }
    assert_eq!(
        admission_after(&f, AutoConnect::default(), true).await,
        Admission::All
    );
}

/// Sign-out and disconnect detach the install but keep its store, with the
/// person's Hide and Upload off: those sessions stay off the relay. Choices
/// that cannot be read keep every session off; no install kept at all, none.
#[tokio::test]
async fn a_signed_out_install_still_keeps_hidden_sessions_off_the_relay() {
    let f = fixture("selected");
    f.uploader.attach(None);
    assert_eq!(admission(&f, AutoConnect::default()).await, Admission::All);
    let retained = crate::history::sources::probe_root(f.core.config()).join("workspace");
    std::fs::create_dir_all(&retained).unwrap();
    std::fs::write(retained.join("signed-out.json"), b"{}").unwrap();
    let conn = delivery::open_db(&retained.join("history.db")).unwrap();
    delivery::set_session_excluded(&conn, &identity("hidden"), true).unwrap();
    delivery::set_policy_excluded(&conn, &identity("withheld"), true).unwrap();
    drop(conn);
    assert_eq!(
        admission(&f, AutoConnect::default()).await,
        only(&["chosen", "other", "deleted", "withheld", "openclaw"])
    );
    // Following uploads, no session that could upload joins anyway.
    assert_eq!(
        admission(&f, AutoConnect::upgraded("2026-11-01T00:00:00Z")).await,
        only(&["openclaw"])
    );
    let unreadable = retained.with_file_name("unreadable");
    std::fs::create_dir_all(&unreadable).unwrap();
    std::fs::write(unreadable.join("signed-out.json"), b"{}").unwrap();
    std::fs::write(unreadable.join("history.db"), b"not a database").unwrap();
    assert!(matches!(
        admission(&f, AutoConnect::default()).await,
        Admission::Unknown(Some(why)) if why.starts_with("Could not read which sessions you kept off the relay")
    ));
}

/// A retained store under the probe root holding `hidden` (a person's
/// exclusion), `withheld` (the sharing mode's) and `deleted` (in the
/// Cloud-deletion journal only), beside `marker`, if any.
fn retain(f: &Fixture, name: &str, marker: Option<&str>) -> PathBuf {
    let retained = crate::history::sources::probe_root(f.core.config()).join(name);
    std::fs::create_dir_all(&retained).unwrap();
    if let Some(marker) = marker {
        std::fs::write(retained.join(marker), b"{}").unwrap();
    }
    let conn = delivery::open_db(&retained.join("history.db")).unwrap();
    delivery::set_session_excluded(&conn, &identity("hidden"), true).unwrap();
    delivery::set_policy_excluded(&conn, &identity("withheld"), true).unwrap();
    std::fs::write(
        retained.join("deleted-uploads.json"),
        serde_json::to_vec(&BTreeMap::from([("codex:deleted", vec![identity("deleted")])]))
            .unwrap(),
    )
    .unwrap();
    retained
}

/// Older builds' disconnects removed `config.json` but kept `history.db`:
/// a decommissioned store's Hide, Upload off and Cloud deletions keep their
/// sessions off too, and one that cannot be read keeps every session off
/// and says why. A store still configured is an install's own, not retained.
#[tokio::test]
async fn a_decommissioned_install_still_keeps_hidden_and_deleted_sessions_off() {
    let f = fixture("selected");
    f.uploader.attach(None);
    let retained = retain(&f, "decommissioned", None);
    let kept_off = only(&["chosen", "other", "withheld", "openclaw"]);
    assert_eq!(admission(&f, AutoConnect::default()).await, kept_off);
    // A signed-out store's Cloud deletions count as well.
    std::fs::write(retained.join("signed-out.json"), b"{}").unwrap();
    assert_eq!(admission(&f, AutoConnect::default()).await, kept_off);
    std::fs::remove_file(retained.join("signed-out.json")).unwrap();
    std::fs::write(retained.join("config.json"), b"{}").unwrap();
    assert_eq!(admission(&f, AutoConnect::default()).await, Admission::All);
    std::fs::remove_file(retained.join("config.json")).unwrap();
    std::fs::write(retained.join("deleted-uploads.json"), b"not json").unwrap();
    assert!(matches!(
        admission(&f, AutoConnect::default()).await,
        Admission::Unknown(Some(why)) if why.starts_with("Could not read which sessions you kept off the relay")
    ));
    std::fs::remove_file(retained.join("deleted-uploads.json")).unwrap();
    std::fs::write(retained.join("history.db"), b"not a database").unwrap();
    assert!(matches!(
        admission(&f, AutoConnect::default()).await,
        Admission::Unknown(Some(_))
    ));
}

/// With another workspace's install attached, the stores retained here
/// still keep their sessions off when joining is independent; that
/// install's own choices do not, and following uploads admits every one,
/// as before.
#[tokio::test]
async fn another_workspaces_install_leaves_retained_hides_in_force() {
    let f = fixture("selected");
    let elsewhere = retain(&f, "elsewhere", Some("config.json"));
    let elsewhere = elsewhere.to_str().unwrap();
    f.uploader.attach(Install::from_json(&serde_json::json!({
        "site_url": "https://agentrelay.com",
        "workspace_id": "another",
        "directory": elsewhere,
    })));
    assert_eq!(admission(&f, AutoConnect::default()).await, Admission::All);
    retain(&f, "signed-out", Some("signed-out.json"));
    assert_eq!(
        admission(&f, AutoConnect::default()).await,
        only(&["chosen", "other", "withheld", "openclaw"])
    );
    assert_eq!(
        admission(&f, AutoConnect::upgraded("2026-11-01T00:00:00Z")).await,
        Admission::All
    );
}

/// Apart from Upload policy, a chat may be asked to join exactly when it
/// would not join by itself; before the core is known there is no answer.
/// An upgraded install that follows uploads asks only under `selected`.
#[tokio::test]
async fn asking_to_join_follows_auto_activate_unless_an_upgrade_follows_uploads() {
    let f = fixture("all");
    let policy = |auto_connect: AutoConnect| UploaderPolicy {
        uploader: f.uploader.clone(),
        uploads: Arc::new(RelayUploads {
            auto_connect,
            ..Default::default()
        }),
    };
    let independent = policy(AutoConnect::default());
    assert_eq!(independent.may_ask_to_join(), None);
    let _ = independent.uploads.core.set(Arc::downgrade(&f.core));
    assert_eq!(independent.may_ask_to_join(), Some(true));
    for (setting, asks) in [(Some(true), false), (Some(false), true), (None, true)] {
        f.core.store.update(|store| store.auto_activate = setting).unwrap();
        assert_eq!(independent.may_ask_to_join(), Some(asks), "{setting:?}");
    }
    let upgraded = policy(AutoConnect::upgraded("2026-11-01T00:00:00Z"));
    let _ = upgraded.uploads.core.set(Arc::downgrade(&f.core));
    for (mode, asks) in [("selected", true), ("all", false)] {
        f.uploader.attach(Install::from_json(&serde_json::json!({
            "site_url": "https://agentrelay.com",
            "workspace_id": "workspace",
            "directory": f.install.path().to_str().unwrap(),
            "sharing_mode": mode,
        })));
        assert_eq!(upgraded.may_ask_to_join(), Some(asks), "{mode}");
    }
}
