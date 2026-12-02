use super::*;
use crate::contract::account::SharingMode;

const KEY: &str = "sh_ek_unit-test-key-0123456789";
const SITE: &str = "https://agentrelay.com";

fn request(flow: Option<Flow>, file: Option<&str>) -> SignInRequest {
    SignInRequest {
        workspace: None,
        sharing: SharingMode::Selected,
        acknowledge_uninspected_schedules: false,
        flow,
        provider: None,
        enrollment_key_file: file.map(PathBuf::from),
        web_session_id: None,
    }
}

fn reply(status: u16, body: Value, retry_after: Option<u64>) -> Reply {
    Reply {
        status,
        body,
        retry_after,
    }
}

fn failure(outcome: Outcome) -> LoginError {
    match outcome {
        Outcome::Failed(error) => error,
        _ => panic!("expected a failure"),
    }
}

#[test]
fn the_flow_and_the_key_file_go_together() {
    let keyed = Some(Flow::EnrollmentKey);
    assert!(check_request(&request(keyed, Some("/tmp/key"))).is_ok());
    assert!(check_request(&request(Some(Flow::Device), None)).is_ok());
    assert!(check_request(&request(None, None)).is_ok());
    assert!(check_request(&request(keyed, None)).is_err());
    for flow in [None, Some(Flow::Device), Some(Flow::Browser)] {
        assert!(check_request(&request(flow, Some("/tmp/key"))).is_err());
    }
}

#[test]
fn the_flow_is_spelled_enrollment_key_on_the_wire() {
    let parsed: SignInRequest = serde_json::from_value(json!({
        "workspace": null, "sharing": "selected", "flow": "enrollment_key",
        "enrollment_key_file": "/tmp/key"
    }))
    .unwrap();
    assert_eq!(parsed.flow, Some(Flow::EnrollmentKey));
    assert_eq!(parsed.enrollment_key_file, Some(PathBuf::from("/tmp/key")));
    let device = serde_json::to_value(request(Some(Flow::Device), None)).unwrap();
    assert!(device.get("enrollment_key_file").is_none());
}

/// Writes `text` to a new file at `path` only its owner can read.
fn private_file(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
}

#[test]
fn a_key_is_read_from_an_absolute_file_and_never_echoed() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("key");
    private_file(&file, &format!("  {KEY}\n"));
    assert_eq!(read_key(&file).unwrap().0.expose(), KEY);
    assert!(read_key(Path::new("key")).is_err());
    assert!(read_key(&dir.path().join("missing")).is_err());
    assert!(read_key(dir.path()).is_err());
    for bad in [
        "".to_string(),
        " \n".into(),
        format!("{KEY} extra"),
        "x".repeat(5000),
    ] {
        std::fs::write(&file, &bad).unwrap();
        let Err(error) = read_key(&file) else {
            panic!("refused")
        };
        assert!(!error.message.contains(KEY));
    }
    std::fs::write(&file, format!("{KEY}\u{7}")).unwrap();
    let Err(error) = read_key(&file) else {
        panic!("refused")
    };
    assert!(!error.message.contains(KEY));
}

#[cfg(unix)]
#[test]
fn a_key_is_read_only_from_a_private_file_owned_by_this_user() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("key");
    private_file(&file, KEY);
    assert_eq!(read_key(&file).unwrap().0.expose(), KEY);
    for mode in [0o640, 0o604, 0o644] {
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(mode)).unwrap();
        let Err(error) = read_key(&file) else {
            panic!("a key readable by others is refused")
        };
        assert_eq!(
            error.message,
            "The enrollment key file must be owned by you and readable by nobody else (mode 0600)."
        );
    }
}

#[cfg(unix)]
#[test]
fn a_key_is_not_read_through_a_symlink() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("key");
    private_file(&target, KEY);
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    let Err(error) = read_key(&link) else {
        panic!("a link is refused")
    };
    assert!(!error.message.contains(KEY));
}

#[test]
fn a_spent_key_file_is_deleted_when_it_is_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("key");
    private_file(&file, KEY);
    let (_, read) = read_key(&file).unwrap();
    assert_eq!(delete_spent(&file, &read), Ok(()));
    assert!(!file.exists());
    assert_eq!(delete_spent(&file, &read), Ok(()), "a file already gone");
}

#[cfg(unix)]
#[test]
fn a_spent_key_file_replaced_after_the_read_is_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("key");
    private_file(&file, KEY);
    let (_, read) = read_key(&file).unwrap();
    let other = dir.path().join("other");
    private_file(&other, "someone else's file");
    std::fs::rename(&other, &file).unwrap();
    let warning = delete_spent(&file, &read).unwrap_err();
    assert_eq!(
        warning,
        format!(
            "The enrollment key was used, but its file changed since it was read and was left alone. Delete {}.",
            file.display()
        )
    );
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "someone else's file"
    );

    // Nor is a link put in its place, even to the file that was read.
    let kept = dir.path().join("kept");
    private_file(&kept, KEY);
    let (_, read) = read_key(&kept).unwrap();
    std::fs::remove_file(&file).unwrap();
    std::os::unix::fs::symlink(&kept, &file).unwrap();
    assert!(delete_spent(&file, &read).is_err());
    assert!(file.symlink_metadata().is_ok() && kept.exists());
}

#[test]
fn the_host_name_is_trimmed_cleaned_and_cut_to_eighty_units() {
    assert_eq!(
        host_name("  Test Desk.local \n").as_deref(),
        Some("Test Desk.local")
    );
    assert_eq!(host_name("desk\u{0}top").as_deref(), Some("desktop"));
    assert_eq!(host_name(&"a".repeat(200)).unwrap().len(), 80);
    assert_eq!(
        host_name(&"é".repeat(100)).unwrap().encode_utf16().count(),
        80
    );
    assert_eq!(
        host_name(&"😀".repeat(50)).unwrap().encode_utf16().count(),
        80
    );
    assert_eq!(host_name(" \t "), None);
}

#[test]
fn a_200_builds_the_device_sign_ins_session() {
    let body = json!({"data": {"access_token": "access-1", "refresh_token": "refresh-1",
        "access_token_expires_at": "2099-01-01T00:00:00Z", "api_url": format!("{SITE}/cloud/")}});
    let Outcome::Session(session, enrolled) = outcome(&reply(200, body, None), SITE) else {
        panic!("expected a session");
    };
    // A key without the organization's consent: not managed, nothing seeded.
    assert_eq!(enrolled, Enrolled::default());
    assert_eq!(session.access_token.expose(), "access-1");
    assert_eq!(
        session.refresh_token.as_ref().map(Secret::expose),
        Some("refresh-1")
    );
    assert_eq!(
        session.access_token_expires_at.as_deref(),
        Some("2099-01-01T00:00:00Z")
    );
    assert_eq!(session.site_url, SITE);
    let moved = json!({"access_token": "a", "api_url": "https://elsewhere.example/cloud"});
    assert_eq!(
        failure(outcome(&reply(200, moved, None), SITE)).state,
        "error"
    );
    assert_eq!(
        failure(outcome(&reply(200, json!({}), None), SITE)).state,
        "error"
    );
}

#[test]
fn every_rejection_reads_the_same() {
    let rejected =
        |status, code: &str| failure(outcome(&reply(status, json!({"error": code}), None), SITE));
    let first = rejected(400, "invalid_grant");
    assert_eq!(first.state, REJECTED);
    assert_eq!(rejected(400, "invalid_request"), first);
    assert_eq!(ended_phase(first.state).as_deref(), Some(REJECTED));
    assert!(!first.message.contains("expired") && !first.message.contains("revoked"));
}

#[test]
fn slow_down_waits_as_long_as_cloud_asks_within_bounds() {
    let wait = |status, retry_after| match outcome(
        &reply(status, json!({"error": "slow_down"}), retry_after),
        SITE,
    ) {
        Outcome::Wait(seconds) => seconds,
        _ => panic!("expected a wait"),
    };
    assert_eq!(wait(429, Some(7)), 7);
    assert_eq!(wait(429, None), DEFAULT_RETRY_AFTER);
    assert_eq!(wait(429, Some(3600)), MAX_RETRY_AFTER);
    assert_eq!(wait(400, Some(2)), 2);
}

#[test]
fn an_old_server_is_told_apart_from_other_failures() {
    let old = failure(outcome(
        &reply(404, json!({"error": "not_found"}), None),
        SITE,
    ));
    assert_eq!(old.state, UNSUPPORTED);
    assert_eq!(ended_phase(old.state).as_deref(), Some(UNSUPPORTED));
    let broken = failure(outcome(&reply(500, Value::Null, None), SITE));
    assert_eq!(broken.state, "error");
    assert_eq!(ended_phase(broken.state), None);
    assert_eq!(ended_phase(BUSY).as_deref(), Some(BUSY));
}

#[test]
fn only_a_failure_before_connecting_means_the_key_was_not_sent() {
    for kind in [
        ureq::ErrorKind::Dns,
        ureq::ErrorKind::ConnectionFailed,
        ureq::ErrorKind::InvalidUrl,
    ] {
        assert_eq!(unanswered(kind), Unanswered::NotSent);
    }
    for kind in [
        ureq::ErrorKind::Io,
        ureq::ErrorKind::BadStatus,
        ureq::ErrorKind::BadHeader,
    ] {
        assert_eq!(unanswered(kind), Unanswered::Lost);
    }
    assert_eq!(
        Unanswered::NotSent.error().message,
        "Could not reach Agent Relay Cloud."
    );
    assert!(Unanswered::Lost
        .error()
        .message
        .contains("may have been used"));
}

/// A site nothing listens at is one attempt that sends nothing: the key
/// file is kept for another try.
#[tokio::test]
async fn an_unreachable_site_keeps_the_key_file() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("key");
    private_file(&file, KEY);
    let (key, read) = read_key(&file).unwrap();
    let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let site = format!("http://127.0.0.1:{}", closed.local_addr().unwrap().port());
    drop(closed);
    let login = EnrollmentKeyLogin {
        key,
        file: file.clone(),
        read,
        host_name: "Test Desk".into(),
    };
    let error = login.exchange(&site, None).await.unwrap_err();
    assert_eq!(error.message, "Could not reach Agent Relay Cloud.");
    assert!(!error.message.contains(KEY));
    assert!(file.exists());
}

fn policy_document(revision: i64) -> Value {
    json!({"version": 2, "revision": revision, "managed": false, "consent": ["accept_spawns"],
        "sections": {"spawn": {"locked": {"spawn_max_agents": 4}, "defaults": {}}}})
}

/// A key minted with the organization's consent answers `managed`, with the
/// workspace policy the new computer applies before its first read.
#[test]
fn a_managed_exchange_carries_the_workspace_policy() {
    let body = json!({"data": {"access_token": "access-1", "managed": true,
        "policy_revision": 9, "workspace_policy": policy_document(9)}});
    let Outcome::Session(_, enrolled) = outcome(&reply(200, body, None), SITE) else {
        panic!("expected a session");
    };
    let seed = enrolled.seed.expect("a seed");
    assert_eq!(seed.revision(), 9);
    // The answer's managed is the session's, whatever the document says.
    assert!(seed.managed());
    assert_eq!(
        seed.locked(crate::workspace_policy::Key::SpawnMaxAgents),
        Some(&json!(4))
    );
}

/// A document this build cannot read seeds nothing and the session still
/// signs in; the first read decides.
#[test]
fn an_unusable_policy_in_the_exchange_is_ignored() {
    for extra in [
        json!({"managed": true}),
        json!({"managed": true, "workspace_policy": null}),
        json!({"managed": true, "workspace_policy": {"version": 3}}),
        json!({"managed": "yes", "workspace_policy": "policy"}),
    ] {
        let mut body = json!({"access_token": "access-1"});
        body.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        let Outcome::Session(_, enrolled) = outcome(&reply(200, body, None), SITE) else {
            panic!("expected a session for {extra}");
        };
        assert!(enrolled.seed.is_none(), "{extra}");
    }
}

/// A document whose revision is not the answer's `policy_revision` is not
/// trusted; without `policy_revision` the document's own is taken.
#[test]
fn a_document_that_disagrees_with_policy_revision_is_ignored() {
    let answer = |extra: Value| {
        let mut body = json!({"access_token": "access-1"});
        body.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        let Outcome::Session(_, enrolled) = outcome(&reply(200, body, None), SITE) else {
            panic!("expected a session");
        };
        enrolled.seed
    };
    assert!(
        answer(json!({"policy_revision": 9, "workspace_policy": policy_document(7)})).is_none()
    );
    assert_eq!(
        answer(json!({"workspace_policy": policy_document(7)})).map(|seed| seed.revision()),
        Some(7)
    );
    // The answer's managed is the document's, managed or not.
    let unmanaged = answer(json!({"managed": false, "policy_revision": 7,
        "workspace_policy": policy_document(7)}));
    assert!(!unmanaged.unwrap().managed());
}
