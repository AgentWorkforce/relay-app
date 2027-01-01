use super::*;
fn scope(label: &str) -> Scope {
    Scope {
        consumer: String::new(),
        site: "http://127.0.0.1:3100".into(),
        person: label.into(),
        workspace: "w".into(),
        directory: PathBuf::from("selected"),
        epoch: 1,
        incarnation: String::new(),
    }
}
pub(super) fn snapshot(scope: &Scope, at: i64) -> Snapshot {
    Snapshot {
        poll: "poll-a".into(),
        scope: scope.clone(),
        collector: "collector-a".into(),
        credential_generation: "login-a".into(),
        organization: "org-a".into(),
        validated_ms: at,
        sessions: BTreeSet::from(["cse_01AbCdEfGhIjKlMn".into()]),
    }
}
#[test]
fn dto_roundtrip_is_display_metadata_and_rejects_unknown_fields() {
    let value = snapshot(&scope("a"), 1);
    let bytes = serde_json::to_vec(&value).unwrap();
    assert!(serde_json::from_slice::<Snapshot>(&bytes).unwrap() == value);
    let mut forged = serde_json::to_value(value).unwrap();
    forged["native_authority"] = serde_json::json!(true);
    assert!(serde_json::from_value::<Snapshot>(forged).is_err());
}
#[test]
fn scope_roundtrip_cannot_adopt_late_publishers() {
    let cache = Cache::default();
    let a = cache.scoped(scope("a"));
    let old = snapshot(&a, 100);
    let _b = cache.scoped(scope("b"));
    let fresh = cache.scoped(scope("a"));
    assert_ne!(a.incarnation, fresh.incarnation);
    cache.accept(&a, Some(old), Some("collector-a"), Some("login-a"), 100);
    assert!(cache.state.lock().unwrap().accepted.is_none());
}
#[test]
fn collector_login_and_catalog_root_changes_refuse_old_receipts() {
    for change in ["collector", "login", "root", "epoch", "organization"] {
        let cache = Cache::default();
        let current = cache.scoped(scope("a"));
        let mut value = snapshot(&current, 100);
        match change {
            "root" => value.scope.directory = PathBuf::from("other"),
            "epoch" => value.scope.epoch += 1,
            "organization" => value.organization.clear(),
            _ => {}
        }
        cache.accept(
            &current,
            Some(value),
            Some(if change == "collector" {
                "collector-b"
            } else {
                "collector-a"
            }),
            Some(if change == "login" {
                "login-b"
            } else {
                "login-a"
            }),
            100,
        );
        assert!(cache.state.lock().unwrap().accepted.is_none(), "{change}");
    }
}
#[test]
fn readback_does_not_extend_validation_expiry() {
    let cache = Cache::default();
    let current = cache.scoped(scope("a"));
    let value = snapshot(&current, 100);
    cache.accept(
        &current,
        Some(value.clone()),
        Some("collector-a"),
        Some("login-a"),
        101,
    );
    let original = cache.state.lock().unwrap().accepted.as_ref().unwrap().1;
    cache.accept(
        &current,
        Some(value.clone()),
        Some("collector-a"),
        Some("login-a"),
        102,
    );
    assert!(cache.state.lock().unwrap().accepted.as_ref().unwrap().1 <= original);
    cache.accept(
        &current,
        Some(value),
        Some("collector-a"),
        Some("login-a"),
        100 + TTL_MS,
    );
    assert!(cache.state.lock().unwrap().accepted.is_none());
}
#[test]
fn revocation_and_failed_poll_clear_without_late_republication() {
    let cache = Cache::default();
    let current = cache.scoped(scope("a"));
    let value = snapshot(&current, 100);
    cache.accept(
        &current,
        Some(value.clone()),
        Some("collector-a"),
        Some("login-a"),
        100,
    );
    assert!(cache.state.lock().unwrap().accepted.is_some());
    cache.accept(&current, None, Some("collector-a"), Some("login-a"), 101);
    assert!(cache.state.lock().unwrap().accepted.is_none());
    cache.clear();
    cache.accept(
        &current,
        Some(value),
        Some("collector-a"),
        Some("login-a"),
        102,
    );
    assert!(cache.state.lock().unwrap().accepted.is_none());
}

#[test]
fn consumer_paths_are_separate_inside_one_scoped_install() {
    let mut a = scope("a");
    a.consumer = "a".repeat(64);
    let mut b = a.clone();
    b.consumer = "b".repeat(64);
    assert_ne!(request_path(&a), request_path(&b));
    assert_ne!(result_path(&a), result_path(&b));
    assert_eq!(request_path(&a).parent(), Some(a.directory.as_path()));
    assert_eq!(request_path(&b).parent(), Some(a.directory.as_path()));
}
#[test]
fn current_namespace_is_derived_from_all_three_relay_identifiers() {
    let root = Path::new("test-home");
    let a = scope("a");
    let mut b = a.clone();
    b.workspace = "another-workspace".into();
    assert_ne!(expected_directory(root, &a), expected_directory(root, &b));
    b = a.clone();
    b.site = "http://127.0.0.1:3101".into();
    assert_ne!(expected_directory(root, &a), expected_directory(root, &b));
    b = a.clone();
    b.person = "another-person".into();
    assert_ne!(expected_directory(root, &a), expected_directory(root, &b));
}

pub(super) fn receipt_fixture() -> (tempfile::TempDir, Scope, std::ffi::OsString) {
    let home = tempfile::tempdir().unwrap();
    let login = home.path().join("synthetic-credentials.json");
    std::fs::write(&login,serde_json::to_vec(&serde_json::json!({"claudeAiOauth":{"accessToken":"synthetic-token","expiresAt":4102444800000i64}})).unwrap()).unwrap();
    let previous =
        std::env::var_os(crate::history::probe::remote_sources::claude_cloud::CREDENTIALS_ENV)
            .unwrap_or_default();
    std::env::set_var(
        crate::history::probe::remote_sources::claude_cloud::CREDENTIALS_ENV,
        &login,
    );
    let mut current = scope("user");
    current.workspace = "workspace".into();
    current.consumer = "ab".repeat(32);
    current.incarnation = "core-a".into();
    current.directory = expected_directory(home.path(), &current).unwrap();
    std::fs::create_dir_all(&current.directory).unwrap();
    let config = serde_json::json!({"version":1,"site_url":current.site,"account_id":"user","org_id":"org","workspace_id":"workspace","history_url":"http://127.0.0.1:3101","delivery_account":crate::history::destination::account_id("org",Some("workspace")),"job_id":"job","include_existing":false});
    super::super::probe::save_json(&current.directory.join("config.json"), &config).unwrap();
    write_request(&current).unwrap();
    super::super::probe::save_json(
        &current.directory.join("runtime.json"),
        &serde_json::json!({"startup_id":"collector-a","ready":true}),
    )
    .unwrap();
    (home, current, previous)
}
pub(super) struct Restore(pub(super) std::ffi::OsString);
impl Drop for Restore {
    fn drop(&mut self) {
        let key = crate::history::probe::remote_sources::claude_cloud::CREDENTIALS_ENV;
        if self.0.is_empty() {
            std::env::remove_var(key)
        } else {
            std::env::set_var(key, &self.0)
        }
    }
}
#[test]
fn cross_process_ticket_refuses_superseded_poll_and_publishes_only_when_finished() {
    let _lock = crate::history::TEST_ENV_LOCK.lock().unwrap();
    let (home, scope, old) = receipt_fixture();
    let _restore = Restore(old);
    let first = begin(&scope.directory, home.path()).unwrap();
    let second = begin(&scope.directory, home.path()).unwrap();
    assert!(!result_path(&scope).exists());
    finish(Some(first), home.path(), None).unwrap();
    assert!(
        !result_path(&scope).exists(),
        "older network result must not win"
    );
    let validated = second.validated_ms;
    finish(Some(second), home.path(), None).unwrap();
    let value: Snapshot = read(&result_path(&scope)).unwrap();
    assert_eq!(value.scope, scope);
    assert_eq!(
        value.validated_ms, validated,
        "catalog/publication delay cannot renew validation time"
    );
    assert!(value.sessions.is_empty());
}
#[test]
fn cross_process_ticket_refuses_credential_collector_and_request_replacement() {
    let _lock = crate::history::TEST_ENV_LOCK.lock().unwrap();
    for cause in ["credential", "collector", "request"] {
        let (home, scope, old) = receipt_fixture();
        let _restore = Restore(old);
        let ticket = begin(&scope.directory, home.path()).unwrap();
        match cause {
            "credential" => {
                let key = crate::history::probe::remote_sources::claude_cloud::CREDENTIALS_ENV;
                std::fs::write(
                    std::env::var_os(key).unwrap(),
                    br#"{"claudeAiOauth":{"accessToken":"rotated","expiresAt":4102444800000}}"#,
                )
                .unwrap();
            }
            "collector" => {
                super::super::probe::save_json(
                    &scope.directory.join("runtime.json"),
                    &serde_json::json!({"startup_id":"collector-b"}),
                )
                .unwrap();
            }
            _ => {
                let mut changed = scope.clone();
                changed.epoch += 1;
                write_request(&changed).unwrap();
            }
        }
        finish(Some(ticket), home.path(), None).unwrap();
        assert!(
            !result_path(&scope).exists(),
            "late {cause} result was accepted"
        );
    }
}

#[test]
fn earlier_refresh_and_expiry_boundaries_are_distinct_and_deterministic() {
    let current = scope("a");
    let mut value = snapshot(&current, 1000);
    assert!(!projection_due(Some(&value), &current, 240_999));
    assert!(projection_due(Some(&value), &current, 241_000));
    value.organization.clear();
    assert!(!projection_due(Some(&value), &current, 300_999));
    assert!(projection_due(Some(&value), &current, 301_000));
    let mut replaced = current.clone();
    replaced.epoch += 1;
    assert!(projection_due(Some(&value), &replaced, 1001));
}
#[test]
fn request_lease_expires_without_a_live_receiver_renewing_it() {
    let directory = tempfile::tempdir().unwrap();
    let mut current = scope("a");
    current.directory = directory.path().into();
    current.consumer = "ab".repeat(32);
    write_request(&current).unwrap();
    assert!(request_scope(&request_path(&current)).is_some());
    super::super::probe::save_json(
        &request_path(&current),
        &Request {
            scope: current.clone(),
            expires_ms: now() - 1,
        },
    )
    .unwrap();
    assert!(request_scope(&request_path(&current)).is_none());
}

#[test]
fn disabled_private_profile_never_starts_a_receiver_or_reads_login() {
    let cache = Arc::new(Cache::default());
    let current = cache.scoped(scope("a"));
    cache.refresh(current, PathBuf::from("must-not-read"));
    assert!(!cache.busy.load(Ordering::SeqCst));
    assert!(cache.state.lock().unwrap().scope.is_none());
}

#[test]
fn stale_consumers_do_not_hide_the_live_request_and_publication_lock_is_bounded() {
    let _lock = crate::history::TEST_ENV_LOCK.lock().unwrap();
    let (home, current, old) = receipt_fixture();
    let _restore = Restore(old);
    for number in 0..40 {
        let mut expired = current.clone();
        expired.consumer = format!("{number:064x}");
        super::super::probe::save_json(
            &request_path(&expired),
            &Request {
                scope: expired,
                expires_ms: now() - 1,
            },
        )
        .unwrap();
    }
    assert!(refresh_due(&current.directory, now()));
    let ticket = begin(&current.directory, home.path()).unwrap();
    assert_eq!(ticket.scopes, vec![current.clone()]);
    let held = publication_lock(&current.directory).unwrap();
    assert!(begin(&current.directory, home.path()).is_none());
    drop(held);
    assert!(begin(&current.directory, home.path()).is_some());
}

#[test]
fn late_catalog_commit_cannot_restore_an_already_expired_validation() {
    let _lock = crate::history::TEST_ENV_LOCK.lock().unwrap();
    let (home, current, old) = receipt_fixture();
    let _restore = Restore(old);
    let mut ticket = begin(&current.directory, home.path()).unwrap();
    let completed = now() - TTL_MS;
    ticket.validated(completed);
    finish(Some(ticket), home.path(), None).unwrap();
    let mut result: Snapshot = read(&result_path(&current)).unwrap();
    assert_eq!(result.validated_ms, completed);
    result.organization = "org-a".into();
    let cache = Cache::default();
    let active = cache.scoped(current);
    result.scope = active.clone();
    cache.accept(
        &active,
        Some(result.clone()),
        Some(&result.collector),
        Some(&result.credential_generation),
        now(),
    );
    assert!(cache.state.lock().unwrap().accepted.is_none());
}
