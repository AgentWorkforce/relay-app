use super::create::{create_timeout_if_ready, with_upload_inclusion, CREATE_CALL_WAIT};
use super::*;
#[test]
fn calling_session_reads_the_wrapped_whoami_answer() {
    assert_eq!(
        session_from_whoami(&json!({"ok":true,"data":{"session_id":"fixture-session"}})),
        Some("fixture-session".into())
    );
}
#[test]
fn signed_in_status_without_a_verified_user_id_fails_closed() {
    let status = json!({
        "state":"signed_in",
        "needs_sign_in":false,
        "site_url":"https://relay.example",
        "workspace_id":"workspace",
        "person":{"id":null}
    });
    let error = binding_from_status(&status).unwrap_err();
    assert_eq!(error.code, "account_identity_unavailable");
    assert!(!error.message.contains("Sign in with"));
}
#[test]
fn explicit_source_keeps_colons_in_the_session_id() {
    assert_eq!(
        session_parts("a:b".into(), Some("codex".into())).unwrap(),
        (Some("codex".into()), "a:b".into())
    );
    assert_eq!(
        session_parts("codex:abc".into(), Some("codex".into()))
            .unwrap_err()
            .code,
        "invalid_request"
    );
    assert_eq!(
        session_parts("codex:abc".into(), None).unwrap(),
        (Some("codex".into()), "abc".into())
    );
    let (source, id) = session_parts("codex:a:b".into(), None).unwrap();
    assert_eq!(
        session_parts(id.clone(), source.clone()).unwrap(),
        (source, id)
    );
}
#[test]
fn lookup_and_poll_calls_share_one_absolute_deadline() {
    let deadline = Instant::now() + Duration::from_millis(80);
    assert!(
        time_left(Some(deadline), Duration::from_secs(40)).unwrap() <= Duration::from_millis(80)
    );
    std::thread::sleep(Duration::from_millis(85));
    assert_eq!(
        time_left(Some(deadline), Duration::from_secs(40))
            .unwrap_err()
            .code,
        "upload_timeout"
    );
    assert_eq!(
        time_left(None, Duration::from_secs(40)).unwrap(),
        Duration::from_secs(40)
    );
}
#[test]
fn ready_one_second_before_upload_deadline_gets_the_full_create_timeout() {
    let deadline = Instant::now() + Duration::from_secs(120);
    assert_eq!(
        create_timeout_if_ready(
            Some(deadline),
            deadline - Duration::from_secs(1),
            "uploaded"
        ),
        Some(CREATE_CALL_WAIT)
    );
    assert_eq!(
        create_timeout_if_ready(Some(deadline), deadline, "uploaded"),
        None
    );
    assert_eq!(
        create_timeout_if_ready(Some(deadline), deadline, "shared"),
        None
    );
    assert_eq!(
        create_timeout_if_ready(None, Instant::now(), "uploaded"),
        Some(CREATE_CALL_WAIT)
    );
}
#[cfg(unix)]
#[test]
fn upload_polling_at_the_deadline_reports_upload_timeout() {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixListener;

    let root = tempfile::tempdir().unwrap();
    let socket = root.path().join("core.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let server = std::thread::spawn(move || {
        for expected in ["uploader.sessions.query", "share.call"] {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            for method in ["hello", expected] {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let request: Value = serde_json::from_str(&line).unwrap();
                assert_eq!(request["method"], method);
                let result = if method == "hello" {
                    json!({})
                } else if method == "uploader.sessions.query" {
                    json!({"sessions":[{"session_id":"abc","source":"codex","status":"pending"}],"next_cursor":null})
                } else {
                    assert_eq!(request["params"]["action"], "include");
                    json!({"ok":true,"data":{}})
                };
                writeln!(
                    stream,
                    "{}",
                    json!({"jsonrpc":"2.0","id":request["id"],"result":result})
                )
                .unwrap();
            }
        }
    });
    let binding = (
        "https://relay.example".into(),
        "workspace".into(),
        "person".into(),
    );
    let error = create::create(
        Some(&socket),
        &binding,
        &Some("codex:abc".into()),
        &None,
        7,
        true,
        Some(Instant::now() + Duration::from_secs(1)),
    )
    .unwrap_err();
    server.join().unwrap();
    assert_eq!(error.code, "upload_timeout");
}
#[test]
fn every_error_after_include_discloses_the_persistent_upload() {
    for code in [
        "too_large",
        "rate_limited",
        "share_unsupported",
        "unavailable",
    ] {
        let error = with_upload_inclusion(fail(code), true);
        assert!(error.message.contains("remains included"));
        assert!(
            safe_json_output(&json!({"error":{"code":error.code,"message":error.message}}))
                .contains("remains included")
        );
    }
    assert!(!with_upload_inclusion(fail("too_large"), false)
        .message
        .contains("remains included"));
}
#[test]
fn saved_transcript_refusal_has_a_permanent_exit_code() {
    let error = fail("share_not_available");
    assert_eq!(error.code, "share_not_available");
    assert_eq!(error.exit, 5);
    assert!(!error.message.contains("retry"));
    assert_eq!(fail("share_unsupported").exit, 5);
    assert_eq!(fail("session_shares_unavailable").exit, 7);
}
#[test]
fn create_not_found_is_not_reported_as_an_expired_link() {
    let failure = request_failure("create", &json!({"ok":false,"code":"not_found"}));
    assert_eq!(failure.code, "access_refused");
    assert_eq!(failure.exit, 5);
    assert_eq!(
        request_failure("claim", &json!({"ok":false,"code":"rate_limited"})).code,
        "rate_limited"
    );
}
#[test]
fn plain_output_removes_terminal_and_bidirectional_controls() {
    assert_eq!(safe_plain_text("a\u{1b}[31m\u{202e}b\n"), "ab\n");
    assert_eq!(
        safe_plain_value(&json!({"title":"a\u{202e}b"}))["title"],
        "ab"
    );
    assert_eq!(
        plain_event(&json!({"role":"assistant","toolName":"shell\u{1b}[31m","toolStatus":"done","content":"ok\n"})).as_deref(),
        Some("assistant: tool call shell (done): ok\n")
    );
    assert_eq!(
        plain_event(&json!({"actorName":"Person\u{1b}[31m","actorRole":"user","content":"hello"}))
            .as_deref(),
        Some("Person: hello")
    );
}
#[test]
fn json_escapes_bidirectional_controls_without_changing_parsed_text() {
    let value = json!({"content":"a\u{202e}b\u{1b}\u{009b}\u{2028}\u{2029}\u{200b}\u{2060}\u{2064}\u{feff}"});
    let output = safe_json_output(&value);
    assert!(output.contains("\\u202e"));
    assert!(output.contains("\\u009b"));
    for escaped in [
        "\\u2028", "\\u2029", "\\u200b", "\\u2060", "\\u2064", "\\ufeff",
    ] {
        assert!(output.contains(escaped));
    }
    assert!(!output.contains('\u{202e}'));
    assert!(!output.contains('\u{009b}'));
    assert_eq!(serde_json::from_str::<Value>(&output).unwrap(), value);
}
#[test]
fn refuses_foreign_site_before_token_is_used() {
    let error = link_token(
        &format!("https://elsewhere.example/cloud/shared/{}", "a".repeat(43)),
        &["https://own.example".into()],
        "https://own.example",
    )
    .unwrap_err();
    assert_eq!(error.code, "wrong_site");
    assert!(!error.message.contains(&"a".repeat(43)));
}

#[test]
fn accepts_a_created_link_from_the_signed_in_site() {
    let token = "a".repeat(43);
    let created = json!({"url": format!("https://relay.example/cloud/shared/{token}")});
    assert_eq!(
        link_token(
            created["url"].as_str().unwrap(),
            &["https://relay.example".into()],
            "https://relay.example",
        )
        .unwrap(),
        token
    );
}

#[test]
fn accepts_an_origin_advertised_by_the_signed_in_site() {
    let token = "b".repeat(43);
    let link = format!("https://dashboard.example/cloud/shared/{token}");
    let origins = vec![
        "https://api.example".into(),
        "https://dashboard.example".into(),
    ];
    assert_eq!(
        link_token(&link, &origins, "https://api.example").unwrap(),
        token
    );
    assert_eq!(
        link_token(
            &link,
            &["https://api.example".into()],
            "https://api.example"
        )
        .unwrap_err()
        .code,
        "wrong_site"
    );
    assert_eq!(
        link_token(&link, &origins, "https://dashboard.example").unwrap(),
        token
    );
}

#[test]
fn changed_page_restarts_without_mixing_transcripts() {
    let mut calls = 0;
    let result = transcript_pages(|cursor| {
        calls += 1;
        match (calls, cursor.as_deref()) {
            (1, None) => Ok(json!({"events":[{"content":"old"}],"nextCursor":"next"})),
            (2, Some("next")) => Err(fail("session_changing")),
            (3, None) => Ok(json!({"events":[{"content":"new"}],"nextCursor":null})),
            _ => panic!("unexpected page"),
        }
    })
    .unwrap();
    assert_eq!(result["events"], json!([{"content":"new"}]));
    assert_eq!(calls, 3);
}

#[test]
fn incomplete_reason_is_retained_across_pages() {
    let mut calls = 0;
    let result = transcript_pages(|cursor| {
        calls += 1;
        Ok(match (calls, cursor.as_deref()) {
            (1, None) => {
                json!({"events":[{"content":"first"}],"nextCursor":"next","uploadState":"unknown","incomplete":{"reason":"session_partial"}})
            }
            (2, Some("next")) => {
                json!({"events":[{"content":"second"}],"nextCursor":null,"uploadState":"unknown"})
            }
            _ => panic!("unexpected page"),
        })
    })
    .unwrap();
    assert_eq!(
        result["events"],
        json!([{"content":"first"},{"content":"second"}])
    );
    assert_eq!(result["incomplete"]["reason"], "session_partial");
    assert!(incomplete_notice("session_partial").contains("incomplete"));
}

#[test]
fn null_incomplete_does_not_hide_a_later_page_reason() {
    let mut calls = 0;
    let result = transcript_pages(|cursor| {
        calls += 1;
        Ok(match (calls, cursor.as_deref()) {
            (1, None) => json!({"events":[],"nextCursor":"next","uploadState":"unknown","incomplete":null}),
            (2, Some("next")) => json!({"events":[],"nextCursor":null,"uploadState":"unknown","incomplete":{"reason":"session_partial"}}),
            _ => panic!("unexpected page"),
        })
    }).unwrap();
    assert_eq!(result["incomplete"]["reason"], "session_partial");
}

#[test]
fn complete_transcript_omits_incomplete_and_generation_is_not_required() {
    let result = transcript_pages(|cursor| {
        assert!(cursor.is_none());
        Ok(json!({"events":[{"content":"complete"}],"nextCursor":null,"uploadState":"unknown"}))
    })
    .unwrap();
    assert!(result.get("incomplete").is_none());
    assert_eq!(result["events"][0]["content"], "complete");
}
