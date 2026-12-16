use super::*;
#[test]
fn calling_session_reads_the_wrapped_whoami_answer() {
    assert_eq!(
        session_from_whoami(&json!({"ok":true,"data":{"session_id":"fixture-session"}})),
        Some("fixture-session".into())
    );
}
#[test]
fn conflicting_session_source_forms_are_refused() {
    assert_eq!(
        session_parts("codex:abc".into(), Some("claude".into()))
            .unwrap_err()
            .code,
        "session_required"
    );
    assert_eq!(
        session_parts("codex:abc".into(), None).unwrap(),
        (Some("codex".into()), "abc".into())
    );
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
    let value = json!({"content":"a\u{202e}b\u{1b}"});
    let output = safe_json_output(&value);
    assert!(output.contains("\\u202e"));
    assert!(!output.contains('\u{202e}'));
    assert_eq!(serde_json::from_str::<Value>(&output).unwrap(), value);
}
#[test]
fn refuses_foreign_site_before_token_is_used() {
    let error = link_token(
        &format!("https://elsewhere.example/cloud/shared/{}", "a".repeat(43)),
        &["https://own.example".into()],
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
            &["https://relay.example".into()]
        )
        .unwrap(),
        token
    );
}

#[test]
fn accepts_a_dashboard_alias_advertised_by_the_signed_in_site() {
    let token = "b".repeat(43);
    let link = format!("https://dashboard.example/cloud/shared/{token}");
    let origins = vec![
        "https://api.example".into(),
        "https://dashboard.example".into(),
    ];
    assert_eq!(link_token(&link, &origins).unwrap(), token);
    assert_eq!(
        link_token(&link, &["https://api.example".into()])
            .unwrap_err()
            .code,
        "wrong_site"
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
