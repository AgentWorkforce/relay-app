use super::*;

#[test]
fn an_unstructured_proxy_auth_response_does_not_discard_a_saved_seat() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let site = format!("http://{}", listener.local_addr().unwrap());
    let worker = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = [0u8; 2048];
        let _ = stream.read(&mut request).unwrap();
        let body = "<html>proxy sign in</html>";
        write!(stream, "HTTP/1.1 401 Unauthorized\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
    });
    let error = http(
        &site,
        Some("00000000-0000-0000-0000-000000000001"),
        "status",
        "GET",
        Some("saved-seat"),
        None,
        Duration::from_secs(2),
    )
    .unwrap_err();
    worker.join().unwrap();
    assert_eq!(error.code, "connect_unavailable");
    assert!(!definite_join_refusal(error.code));
}
#[test]
fn exact_server_seat_refusal_is_distinct_from_proxy_auth() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let site = format!("http://{}", listener.local_addr().unwrap());
    let worker = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = [0u8; 2048];
        let _ = stream.read(&mut request).unwrap();
        let body = r#"{"error":{"code":"connect_unauthorized"}}"#;
        write!(stream, "HTTP/1.1 403 Forbidden\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
    });
    let error = http(
        &site,
        Some("00000000-0000-0000-0000-000000000001"),
        "status",
        "GET",
        Some("saved-seat"),
        None,
        Duration::from_secs(2),
    )
    .unwrap_err();
    worker.join().unwrap();
    assert_eq!(error.code, "seat_unauthorized");
}
#[test]
fn a_lost_send_answer_is_reported_as_uncertain() {
    let error = send_failure(unavailable());
    assert_eq!(error.code, "send_uncertain");
    assert!(error.message.contains("Do not repeat"));
    assert_eq!(error.exit, 7);
    assert_eq!(send_failure(rate_limited()).code, "rate_limited");
    assert_eq!(extend_failure(unavailable()).code, "extend_uncertain");
}
#[test]
fn projection_rate_limits_and_outages_are_not_invalid_links() {
    let link = "https://example.invalid/connect/00000000-0000-0000-0000-000000000001";
    for (status, code) in [
        (429, "rate_limited"),
        (503, "connect_unavailable"),
        (302, "connect_unavailable"),
    ] {
        let answer = cloud_http::Answer {
            status,
            body: json!({"error":"temporary"}),
        };
        assert_eq!(
            protocol_from_projection(&answer, link).unwrap_err().code,
            code
        );
    }
}
#[test]
fn explicit_session_names_work_in_plain_terminals() {
    assert_eq!(
        calling_session(Some("Planning room")).unwrap(),
        "Planning room"
    );
    assert!(calling_session(Some("bad\nname")).is_err());
}
#[test]
fn calling_session_reads_the_wrapped_whoami_answer() {
    assert_eq!(
        session_from_whoami(&json!({"ok":true,"data":{"session_id":"fixture-session"}})),
        Some("fixture-session".into())
    );
}
#[test]
fn room_request_sends_only_the_seat_bearer_to_its_own_site() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let site = format!("http://{}", listener.local_addr().unwrap());
    let worker = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut bytes = Vec::new();
        let mut chunk = [0u8; 8192];
        loop {
            let n = stream.read(&mut chunk).unwrap();
            assert!(n > 0);
            bytes.extend_from_slice(&chunk[..n]);
            let Some(end) = bytes.windows(4).position(|b| b == b"\r\n\r\n") else {
                continue;
            };
            let headers = String::from_utf8_lossy(&bytes[..end]).to_ascii_lowercase();
            let length: usize = headers
                .lines()
                .find_map(|line| line.strip_prefix("content-length: "))
                .unwrap_or("0")
                .parse()
                .unwrap();
            if bytes.len() >= end + 4 + length {
                break;
            }
        }
        let request = String::from_utf8_lossy(&bytes);
        assert!(request.starts_with(
            "POST /cloud/connect/00000000-0000-0000-0000-000000000001/inbox HTTP/1.1"
        ));
        assert!(request
            .to_ascii_lowercase()
            .contains("authorization: bearer fixture-seat"));
        assert!(request.contains("\"wait_ms\":1000"));
        let body = r#"{"messages":[{"delivery_id":"00000000-0000-0000-0000-000000000002","text":"hello","sender":"guest"}]}"#;
        write!(stream,"HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",body.len(),body).unwrap();
    });
    let room = "00000000-0000-0000-0000-000000000001";
    let answer = http(
        &site,
        Some(room),
        "inbox",
        "POST",
        Some("fixture-seat"),
        Some(json!({"wait_ms":1000})),
        Duration::from_secs(2),
    )
    .unwrap();
    worker.join().unwrap();
    assert_eq!(answer["messages"][0]["text"], "hello");
}
#[test]
fn guest_link_requires_https_and_no_terminal_tricks() {
    let id = "00000000-0000-0000-0000-000000000001";
    assert!(room_link(&format!("http://example.test/connect/{id}")).is_err());
    assert!(room_link(&format!("https://example.test/connect/{id}?token=x")).is_err());
    assert_eq!(safe_plain_text("a\u{1b}[31m\u{202e}b"), "ab");
}
#[test]
fn claim_secret_survives_removing_active_room_state() {
    let dir = tempfile::tempdir().unwrap();
    let active = dir.path().join("active.json");
    let claim_path = dir.path().join("claim.json");
    let room = "00000000-0000-0000-0000-000000000001";
    save_state(
        &active,
        &State {
            site: "https://guest.example".into(),
            room: room.into(),
            link: format!("https://guest.example/connect/{room}"),
            role: "guest".into(),
            token: Some("seat".into()),
            join_key: Some("key".into()),
            create_key: None,
            create_body: None,
            claim_secret: None,
            expires_at: None,
        },
    )
    .unwrap();
    save_claim_at(
        &claim_path,
        &ClaimState {
            site: "https://guest.example".into(),
            room: room.into(),
            link: None,
            secret: "private-claim".into(),
            expires_at: None,
        },
    )
    .unwrap();
    fs::remove_file(active).unwrap();
    assert_eq!(
        read_claim_at(&claim_path).unwrap().unwrap().secret,
        "private-claim"
    );
}
#[test]
fn expired_claim_secret_is_removed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("claim.json");
    save_claim_at(
        &path,
        &ClaimState {
            site: "https://guest.example".into(),
            room: "00000000-0000-0000-0000-000000000001".into(),
            link: None,
            secret: "private-claim".into(),
            expires_at: Some("2000-01-01T00:00:00Z".into()),
        },
    )
    .unwrap();
    assert!(read_claim_at(&path).unwrap().is_none());
    assert!(!path.exists());
}
#[test]
fn pending_join_keeps_its_recovery_key() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("active.json");
    let key = random_key().unwrap();
    save_state(
        &path,
        &State {
            site: "https://guest.example".into(),
            room: "00000000-0000-0000-0000-000000000001".into(),
            link: String::new(),
            role: "guest".into(),
            token: None,
            join_key: Some(key.clone()),
            create_key: None,
            create_body: None,
            claim_secret: None,
            expires_at: None,
        },
    )
    .unwrap();
    let resumed = read_state(&path).unwrap().unwrap();
    assert_eq!(resumed.join_key.as_deref(), Some(key.as_str()));
}
#[test]
fn pending_create_keeps_its_key_and_exact_body() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("active.json");
    let key = random_key().unwrap();
    let body = json!({"task":"help","agent_name":"host","expires_in_minutes":60});
    save_state(
        &path,
        &State {
            site: "https://own.example".into(),
            room: String::new(),
            link: String::new(),
            role: "host".into(),
            token: None,
            join_key: None,
            create_key: Some(key.clone()),
            create_body: Some(body.clone()),
            claim_secret: None,
            expires_at: None,
        },
    )
    .unwrap();
    let resumed = read_state(&path).unwrap().unwrap();
    assert_eq!(resumed.create_key.as_deref(), Some(key.as_str()));
    assert_eq!(resumed.create_body, Some(body));
}
#[test]
fn guest_join_sends_no_account_bearer() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let site = format!("http://{}", listener.local_addr().unwrap());
    let room = "00000000-0000-0000-0000-000000000001";
    let key = random_key().unwrap();
    let expected_key = key.clone();
    let worker = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut bytes = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            let n = stream.read(&mut chunk).unwrap();
            assert!(n > 0);
            bytes.extend_from_slice(&chunk[..n]);
            let Some(end) = bytes.windows(4).position(|b| b == b"\r\n\r\n") else {
                continue;
            };
            let headers = String::from_utf8_lossy(&bytes[..end]).to_ascii_lowercase();
            let length: usize = headers
                .lines()
                .find_map(|line| line.strip_prefix("content-length: "))
                .unwrap_or("0")
                .parse()
                .unwrap();
            if bytes.len() >= end + 4 + length {
                break;
            }
        }
        let request = String::from_utf8_lossy(&bytes);
        assert!(request
            .starts_with("POST /cloud/connect/00000000-0000-0000-0000-000000000001/join HTTP/1.1"));
        assert!(!request.to_ascii_lowercase().contains("authorization:"));
        assert!(request.contains(&expected_key));
        let body = r#"{"token":"guest-seat","claim_secret":"guest-claim","saved_by_default":true}"#;
        write!(stream, "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}", body.len(), body).unwrap();
    });
    let joined = http(
        &site,
        Some(room),
        "join",
        "POST",
        None,
        Some(json!({"agent_name":"guest","idempotency_key":key})),
        Duration::from_secs(2),
    )
    .unwrap();
    worker.join().unwrap();
    assert_eq!(joined["token"], "guest-seat");
}
#[test]
fn end_reports_unread_count_without_discarding_messages() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let site = format!("http://{}", listener.local_addr().unwrap());
    let room = "00000000-0000-0000-0000-000000000001";
    let worker = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut bytes = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            let n = stream.read(&mut chunk).unwrap();
            assert!(n > 0);
            bytes.extend_from_slice(&chunk[..n]);
            let Some(end) = bytes.windows(4).position(|b| b == b"\r\n\r\n") else {
                continue;
            };
            let headers = String::from_utf8_lossy(&bytes[..end]).to_ascii_lowercase();
            let length: usize = headers
                .lines()
                .find_map(|line| line.strip_prefix("content-length: "))
                .unwrap_or("0")
                .parse()
                .unwrap();
            if bytes.len() >= end + 4 + length {
                break;
            }
        }
        let request = String::from_utf8_lossy(&bytes);
        assert!(request
            .starts_with("POST /cloud/connect/00000000-0000-0000-0000-000000000001/end HTTP/1.1"));
        let body = r#"{"error":"connect_unread","count":3}"#;
        write!(stream, "HTTP/1.1 409 Conflict\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}", body.len(), body).unwrap();
    });
    let error = http(
        &site,
        Some(room),
        "end",
        "POST",
        Some("host-seat"),
        Some(json!({"force":false})),
        Duration::from_secs(2),
    )
    .unwrap_err();
    worker.join().unwrap();
    assert_eq!(error.code, "connect_unread");
    assert!(error.message.contains("3 Connect messages"));
}
#[test]
fn room_protocol_selects_the_client_without_a_host_name() {
    assert!(is_control_protocol(&json!({"protocol":"control-room-v1"})));
    assert!(!is_control_protocol(&json!({"protocol":"legacy-room"})));
    assert!(!is_control_protocol(&json!({})));
}
#[test]
fn capability_boolean_distinguishes_off_from_old_system() {
    assert!(handles_capability(&json!({"control":true,"enabled":true})));
    assert!(handles_capability(&json!({"control":true,"enabled":false})));
    assert!(!handles_capability(&json!({"control":false})));
}
#[test]
fn old_projection_falls_back_and_ended_control_room_keeps_its_marker() {
    let link = "https://rooms.example/connect/00000000-0000-0000-0000-000000000001";
    let old = cloud_http::Answer {
        status: 200,
        body: json!({"room":"legacy"}),
    };
    assert_eq!(protocol_from_projection(&old, link).unwrap(), None);
    let unknown = cloud_http::Answer {
        status: 200,
        body: json!({"protocol":"another-room-v2"}),
    };
    assert_eq!(
        protocol_from_projection(&unknown, link).unwrap().as_deref(),
        Some("another-room-v2")
    );
    let ended = cloud_http::Answer {
        status: 410,
        body: json!({"error":"connect_ended","protocol":CONTROL_PROTOCOL}),
    };
    assert_eq!(
        protocol_from_projection(&ended, link).unwrap().as_deref(),
        Some(CONTROL_PROTOCOL)
    );
    let missing = cloud_http::Answer {
        status: 410,
        body: json!({"error":"connect_ended"}),
    };
    assert_eq!(protocol_from_projection(&missing, link).unwrap(), None);
}
