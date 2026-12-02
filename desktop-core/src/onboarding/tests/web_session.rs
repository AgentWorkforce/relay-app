//! `setup --web-session-id` / `CLAUDE_CODE_REMOTE_SESSION_ID`: the device
//! sign-in names the Claude Code on the web session, and the JSON says
//! whether it is bound, never printing the id.
use super::*;
use agent_relay_node::relay::cloud_login::web_session_hash;

const WEB_SESSION: &str = "cse_01ABCDEFghijkl";
const WORKSPACE: &str = "6f1c2a3b-4d5e-4f60-8a7b-9c0d1e2f3a4b";

fn no_env(_: &str) -> Option<String> {
    None
}
fn web_env(name: &str) -> Option<String> {
    (name == "CLAUDE_CODE_REMOTE_SESSION_ID").then(|| WEB_SESSION.to_string())
}
fn pending_bound_to(session: &str) -> Value {
    let mut account = pending_account();
    account["web_session"] = json!(web_session_hash(session));
    account
}
fn bound_pending() -> Value {
    pending_bound_to(WEB_SESSION)
}
fn fake(sign_in: Value) -> Fake {
    Fake {
        account: signed_out(),
        sign_in,
        ..Fake::default()
    }
}
fn approval_event(ui: &Console) -> &Value {
    ui.events
        .iter()
        .find(|event| event["event"] == "approval_required")
        .unwrap()
}

#[test]
fn the_flag_comes_before_the_environment() {
    let other = "cse_ZZZZZZZZ9999";
    let flagged = options(&["--web-session-id", other]).with_web_session(web_env);
    assert_eq!(flagged.web_session_id.as_deref(), Some(other));
    let from_env = options(&[]).with_web_session(web_env);
    assert_eq!(from_env.web_session_id.as_deref(), Some(WEB_SESSION));
    assert_eq!(options(&[]).with_web_session(no_env).web_session_id, None);
    // An explicit flag that is not a session id is not replaced by the
    // environment's: the sign-in is simply not bound.
    let bad_flag = options(&["--web-session-id", "not-a-session"]).with_web_session(web_env);
    assert_eq!(bad_flag.web_session_id, None);
}

#[test]
fn a_malformed_id_is_dropped_not_sent() {
    for bad in ["session_01ABCDEFghijkl", "cse_short", "cse_01ABCDEF-ghijkl", ""] {
        let dropped = options(&["--web-session-id", bad]).with_web_session(no_env);
        assert_eq!(dropped.web_session_id, None, "{bad:?}");
    }
    let mut core = fake(pending_account());
    let mut ui = Console::default();
    let opts = options(&["--json", "--web-session-id", "not-a-session"]).with_web_session(no_env);
    assert_eq!(setup(&mut core, &mut ui, &opts).unwrap(), 2);
    assert!(sign_in_requests(&core)[0]["web_session_id"].is_null());
    assert_eq!(ui.result()["web_session_bound"], false);
}

#[test]
fn a_bound_start_is_reported_without_the_id() {
    let mut core = fake(bound_pending());
    let mut ui = Console::default();
    let opts = options(&["--json", "--workspace", WORKSPACE]).with_web_session(web_env);
    assert_eq!(setup(&mut core, &mut ui, &opts).unwrap(), 2);
    let request = sign_in_requests(&core)[0];
    assert_eq!(request["web_session_id"], WEB_SESSION);
    assert_eq!(request["workspace"], WORKSPACE);
    for event in [approval_event(&ui), ui.result()] {
        assert_eq!(event["user_code"], "ABCD-EFGH");
        assert_eq!(
            event["verification_url_complete"],
            "https://agentrelay.com/device?code=ABCD-EFGH"
        );
        assert_eq!(event["web_session_bound"], true);
        assert_eq!(event["web_session"], web_session_hash(WEB_SESSION));
    }
    assert_eq!(ui.result()["code"], "device_approval_required");
    assert!(!serde_json::to_string(&ui.events)
        .unwrap()
        .contains(WEB_SESSION));
    ui.assert_private();
}

#[test]
fn an_unbound_start_reports_false() {
    // An older core, or one whose Cloud refused the binding, names no
    // session for the attempt; a core naming another session is not bound to
    // this one either.
    for account in [pending_account(), pending_bound_to("cse_ZZZZZZZZ9999")] {
        let mut core = fake(account);
        let mut ui = Console::default();
        let opts = options(&["--json"]).with_web_session(web_env);
        assert_eq!(setup(&mut core, &mut ui, &opts).unwrap(), 2);
        assert_eq!(sign_in_requests(&core)[0]["web_session_id"], WEB_SESSION);
        assert_eq!(ui.result()["web_session_bound"], false);
        assert!(ui.result().get("web_session").is_none());
        assert_eq!(ui.result()["user_code"], "ABCD-EFGH");
    }
}

#[test]
fn without_a_web_session_nothing_is_sent_or_claimed() {
    // A core bound for another caller's attempt is not this setup's binding.
    let mut core = fake(bound_pending());
    let mut ui = Console::default();
    let opts = options(&["--json"]).with_web_session(no_env);
    assert_eq!(setup(&mut core, &mut ui, &opts).unwrap(), 2);
    assert!(sign_in_requests(&core)[0]["web_session_id"].is_null());
    assert_eq!(ui.result()["web_session_bound"], false);
}

#[test]
fn a_resumed_wait_reports_the_pending_attempts_binding() {
    let mut core = Fake {
        account: bound_pending(),
        statuses: VecDeque::from([bound_pending(), bound_pending()]),
        ..Fake::default()
    };
    let mut ui = Console::default();
    let opts = options(&["--json", "--wait", "--timeout", "1"]).with_web_session(web_env);
    assert_eq!(setup(&mut core, &mut ui, &opts).unwrap(), 2);
    assert!(sign_in_requests(&core).is_empty());
    assert_eq!(approval_event(&ui)["web_session_bound"], true);
    // The wait ends with the binding in its result too.
    assert_eq!(ui.result()["code"], "setup_timeout");
    assert_eq!(ui.result()["web_session_bound"], true);
    assert_eq!(ui.result()["web_session"], web_session_hash(WEB_SESSION));
}

#[test]
fn resuming_another_sessions_attempt_is_not_bound_to_this_one() {
    // Another setup started the pending attempt for another web session:
    // this setup must not claim it, nor print its own session's hash.
    let other = "cse_ZZZZZZZZ9999";
    for wait in [false, true] {
        let mut core = Fake {
            account: pending_bound_to(other),
            statuses: VecDeque::from([pending_bound_to(other), pending_bound_to(other)]),
            ..Fake::default()
        };
        let mut ui = Console::default();
        let args: &[&str] = if wait {
            &["--json", "--wait", "--timeout", "1"]
        } else {
            &["--json"]
        };
        let opts = options(args).with_web_session(web_env);
        assert_eq!(setup(&mut core, &mut ui, &opts).unwrap(), 2);
        assert!(sign_in_requests(&core).is_empty());
        for event in [approval_event(&ui), ui.result()] {
            assert_eq!(event["web_session_bound"], false, "wait {wait}");
            assert!(event.get("web_session").is_none(), "wait {wait}");
        }
        let printed = serde_json::to_string(&ui.events).unwrap();
        assert!(!printed.contains(&web_session_hash(other)));
    }
}

#[test]
fn a_setup_still_running_says_whether_it_is_bound() {
    let preparing = |session: Option<&str>| {
        let mut account = json!({"state":"preparing", "phase":"connecting_workspace", "site_url":"https://agentrelay.com"});
        if let Some(session) = session {
            account["web_session"] = json!(web_session_hash(session));
        }
        account
    };
    // Unbound, bound to another session, and bound to this setup's session.
    for (account, bound) in [
        (preparing(None), false),
        (preparing(Some("cse_ZZZZZZZZ9999")), false),
        (preparing(Some(WEB_SESSION)), true),
    ] {
        let mut core = Fake {
            account,
            ..Fake::default()
        };
        let mut ui = Console::default();
        let opts = options(&["--json"]).with_web_session(web_env);
        assert_eq!(setup(&mut core, &mut ui, &opts).unwrap(), 2);
        assert_eq!(ui.result()["code"], "setup_in_progress");
        assert_eq!(ui.result()["web_session_bound"], bound);
        if bound {
            assert_eq!(ui.result()["web_session"], web_session_hash(WEB_SESSION));
        } else {
            assert!(ui.result().get("web_session").is_none());
        }
    }
}

/// A Cloud on loopback answering each device start with `statuses` in turn;
/// it hands back the start bodies it read.
fn cloud(statuses: Vec<u16>) -> (String, std::thread::JoinHandle<Vec<Value>>) {
    use std::io::{BufRead, Read, Write as _};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let site = format!("http://{}", listener.local_addr().unwrap());
    let link = format!("{site}/cloud/device");
    let server = std::thread::spawn(move || {
        let mut bodies = Vec::new();
        for status in statuses {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = std::io::BufReader::new(&mut stream);
            let (mut line, mut length) = (String::new(), 0);
            reader.read_line(&mut line).unwrap();
            assert!(line.starts_with("POST /cloud/api/v1/auth/device/start "), "{line}");
            loop {
                line.clear();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" {
                    break;
                }
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            bodies.push(serde_json::from_slice::<Value>(&body).unwrap());
            let reply = if status == 201 {
                json!({"device_code":"SECRET_DEVICE_CODE", "user_code":"ABCD-EFGH",
                       "verification_uri":link, "verification_uri_complete":format!("{link}?user_code=ABCD-EFGH"),
                       "expires_in":600, "interval":5})
            } else {
                json!({"error":"invalid_request"})
            }
            .to_string();
            write!(
                stream,
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                reply.len()
            )
            .unwrap();
        }
        bodies
    });
    (site, server)
}

/// Setup through the running core to a local Cloud: what Cloud is sent and
/// what setup prints, for a Cloud answering the starts with `statuses`.
fn through_the_core(statuses: Vec<u16>) -> (Vec<Value>, Console) {
    let (site, server) = cloud(statuses);
    let mut core = Running(crate::account::login_start::tests::test_account_at(site));
    let mut ui = Console::default();
    let opts = options(&["--json", "--workspace", WORKSPACE]).with_web_session(web_env);
    assert_eq!(setup(&mut core, &mut ui, &opts).unwrap(), 2);
    (server.join().unwrap(), ui)
}

#[test]
fn the_core_sends_the_binding_in_the_device_start() {
    let (bodies, ui) = through_the_core(vec![201]);
    assert_eq!(bodies.len(), 1);
    assert_eq!(bodies[0]["web_session_id"], WEB_SESSION);
    assert_eq!(bodies[0]["workspace_id"], WORKSPACE);
    assert_eq!(bodies[0]["desktop_host_name"], "Test Desk.local");
    assert_eq!(ui.result()["code"], "device_approval_required");
    assert_eq!(ui.result()["user_code"], "ABCD-EFGH");
    assert_eq!(ui.result()["web_session_bound"], true);
    assert_eq!(ui.result()["web_session"], web_session_hash(WEB_SESSION));
    ui.assert_private();
}

#[test]
fn a_renewal_names_no_web_session_or_workspace() {
    // Cloud does not let a session approve again while the person's earlier
    // approval for it stands, so a renewal starts unbound.
    let (site, server) = cloud(vec![201]);
    let mut core = Running(crate::account::login_start::tests::test_account_at(site));
    core.0.needing_renewal();
    let mut ui = Console::default();
    let opts = options(&["--json", "--workspace", WORKSPACE]).with_web_session(web_env);
    setup(&mut core, &mut ui, &opts).unwrap();
    let bodies = server.join().unwrap();
    assert_eq!(bodies.len(), 1);
    assert!(bodies[0].get("web_session_id").is_none());
    assert!(bodies[0].get("workspace_id").is_none());
    assert_eq!(approval_event(&ui)["web_session_bound"], false);
}

#[test]
fn a_cloud_that_refuses_the_binding_still_signs_in_unbound() {
    let (bodies, ui) = through_the_core(vec![400, 201]);
    assert_eq!(bodies.len(), 2);
    assert_eq!(bodies[0]["web_session_id"], WEB_SESSION);
    assert!(bodies[1].get("web_session_id").is_none());
    assert!(bodies[1].get("workspace_id").is_none());
    assert_eq!(ui.result()["user_code"], "ABCD-EFGH");
    assert_eq!(ui.result()["web_session_bound"], false);
    assert!(ui.result().get("web_session").is_none());
}
