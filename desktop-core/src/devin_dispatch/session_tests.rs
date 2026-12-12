use super::*;

fn human(id: Value, text: &str, key: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"method":"session/prompt","params":{"sessionId":"native","prompt":[{"type":"text","text":text}],"idempotencyKey":key}})
}
fn child_prompt(effects: &[Effect]) -> Value {
    effects
        .iter()
        .find_map(|e| match e {
            Effect::Child(f) if f["method"] == "session/prompt" => Some(f.clone()),
            _ => None,
        })
        .expect("owned child prompt")
}
fn finished(frame: &Value, reason: &str) -> Value {
    json!({"jsonrpc":"2.0","id":frame["id"],"result":{"stopReason":reason}})
}
fn has_state(effects: &[Effect], state: &str) -> bool {
    effects.iter().any(|e|matches!(e,Effect::Client(f) if f["params"]["update"]["sessionUpdate"]=="state_update" && f["params"]["update"]["state"]==state))
}
fn receipt(effects: &[Effect], expected: Delivery) -> bool {
    effects
        .iter()
        .any(|e| matches!(e,Effect::Receipt {outcome,..} if outcome==&expected))
}

#[test]
fn repeated_peer_turns_wake_idle_and_settle_only_the_correlated_child_response() {
    let mut session = Session::new("native").unwrap();
    for n in 0..3 {
        assert_eq!(session.foreground(), Foreground::Idle);
        let effects = session
            .relay(
                &format!("ticket-{n}"),
                &format!("message-{n}"),
                "[via Agent Relay] peer text",
            )
            .unwrap();
        assert!(has_state(&effects, "running"));
        assert!(!receipt(&effects, Delivery::Inserted));
        let frame = child_prompt(&effects);
        assert_eq!(
            session.completed(&json!({"id":"other","result":{"stopReason":"end_turn"}})),
            Err(Invalid::Unmatched)
        );
        let done = session.completed(&finished(&frame, "end_turn")).unwrap();
        assert!(receipt(&done, Delivery::Inserted));
        assert!(has_state(&done, "idle"));
    }
}

#[test]
fn a_retry_of_the_same_core_ticket_never_starts_or_cancels_another_turn() {
    let mut session = Session::new("native").unwrap();
    let effects = session.relay("ticket", "message", "peer").unwrap();
    let frame = child_prompt(&effects);
    assert!(session
        .relay("ticket", "message", "peer")
        .unwrap()
        .is_empty());
    assert_eq!(
        session.relay("ticket", "message", "changed"),
        Err(Invalid::Frame)
    );
    assert_eq!(session.foreground(), Foreground::Running);
    session.completed(&finished(&frame, "end_turn")).unwrap();
    let retry = session.relay("ticket", "message", "peer").unwrap();
    assert_eq!(
        retry,
        vec![Effect::Receipt {
            ticket: "ticket".into(),
            outcome: Delivery::Inserted
        }]
    );
    assert_eq!(session.foreground(), Foreground::Idle);
}

#[test]
fn human_work_keeps_order_during_a_peer_turn_and_busy_peer_admission_does_not_submit() {
    let mut session = Session::new("native").unwrap();
    let peer = child_prompt(&session.relay("ticket", "message", "peer").unwrap());
    let queued = session
        .prompt(&human(json!(1), "first human", "one"))
        .unwrap();
    assert!(!queued.iter().any(|e| matches!(e, Effect::Child(_))));
    session
        .prompt(&human(json!(2), "second human", "two"))
        .unwrap();
    assert!(receipt(
        &session.relay("busy", "other", "other peer").unwrap(),
        Delivery::NotSubmitted
    ));
    let first = child_prompt(&session.completed(&finished(&peer, "end_turn")).unwrap());
    assert_eq!(first["params"]["prompt"][0]["text"], "first human");
    let second = child_prompt(&session.completed(&finished(&first, "end_turn")).unwrap());
    assert_eq!(second["params"]["prompt"][0]["text"], "second human");
    session.completed(&finished(&second, "end_turn")).unwrap();
    assert_eq!(
        session.relay("busy", "other", "other peer").unwrap(),
        vec![Effect::Receipt {
            ticket: "busy".into(),
            outcome: Delivery::NotSubmitted
        }]
    );
}

#[test]
fn human_duplicate_is_acknowledged_once_without_repeating_a_provider_prompt() {
    let mut session = Session::new("native").unwrap();
    let first = session.prompt(&human(json!(1), "hello", "stable")).unwrap();
    let retry = session.prompt(&human(json!(2), "hello", "stable")).unwrap();
    assert_eq!(retry.len(), 1);
    assert!(matches!(&retry[0],Effect::Client(f) if f["result"]["messageId"]=="relay-message-1"));
    assert!(
        matches!(&session.prompt(&human(json!(3),"different","stable")).unwrap()[0],Effect::Client(f) if f.get("error").is_some())
    );
    session
        .completed(&finished(&child_prompt(&first), "end_turn"))
        .unwrap();
    assert_eq!(
        session
            .prompt(&human(json!(4), "hello", "stable"))
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn native_stop_dismisses_permissions_without_granting_them_and_keeps_unknown_delivery_visible() {
    let mut session = Session::new("native").unwrap();
    let work = child_prompt(&session.relay("ticket", "message", "peer").unwrap());
    let question = json!({"jsonrpc":"2.0","id":1,"method":"session/request_permission","params":{"sessionId":"native","toolCall":{"toolCallId":"tool","title":"Write file"},"options":[{"optionId":"allow","kind":"allow_once","name":"Allow"},{"optionId":"deny","kind":"reject_once","name":"Reject"}]}});
    let ask = session.child_request(&question).unwrap();
    assert!(has_state(&ask, "requires_action"));
    let mapped = ask
        .iter()
        .find_map(|e| match e {
            Effect::Client(f) if f["method"] == "session/request_permission" => {
                Some(f["id"].clone())
            }
            _ => None,
        })
        .unwrap();
    let cancelled = session.cancel();
    assert!(cancelled
        .iter()
        .any(|e| matches!(e,Effect::Child(f)if f["method"]=="session/cancel")));
    assert!(cancelled.iter().any(|e|matches!(e,Effect::Client(f)if f["method"]=="$/cancel_request"&&f["params"]["requestId"]==mapped)));
    assert!(!cancelled
        .iter()
        .any(|e| matches!(e,Effect::Child(f)if f.get("result").is_some())));
    assert!(session.answer(&json!({"jsonrpc":"2.0","id":mapped,"result":{"outcome":{"outcome":"selected","optionId":"allow"}}})).unwrap().is_empty());
    let done = session.completed(&finished(&work, "cancelled")).unwrap();
    assert!(receipt(&done, Delivery::InDoubt));
    assert!(has_state(&done, "idle"));
}

#[test]
fn permission_denial_is_forwarded_unchanged_on_the_owned_child_request_id() {
    let mut session = Session::new("native").unwrap();
    session.prompt(&human(json!(1), "human", "h")).unwrap();
    let ask=session.child_request(&json!({"jsonrpc":"2.0","id":1,"method":"session/request_permission","params":{"sessionId":"native","toolCall":{"toolCallId":"tool","title":"Action"},"options":[{"optionId":"deny","kind":"reject_once","name":"Reject"}]}})).unwrap();
    let mapped = ask
        .iter()
        .find_map(|e| match e {
            Effect::Client(f) if f["method"] == "session/request_permission" => {
                Some(f["id"].clone())
            }
            _ => None,
        })
        .unwrap();
    let result = json!({"outcome":{"outcome":"selected","optionId":"deny"}});
    let answered = session
        .answer(&json!({"jsonrpc":"2.0","id":mapped,"result":result}))
        .unwrap();
    assert!(answered
        .iter()
        .any(|e| matches!(e,Effect::Child(f)if f["id"]==1&&f["result"]==result)));
    assert!(has_state(&answered, "running"));
}

#[test]
fn disconnect_and_provider_errors_never_manufacture_a_delivery_receipt() {
    let mut session = Session::new("native").unwrap();
    session.relay("ticket", "message", "peer").unwrap();
    assert!(receipt(&session.disconnected(), Delivery::InDoubt));
    assert_eq!(session.foreground(), Foreground::Closed);
    assert!(receipt(
        &session.relay("new", "new", "new peer").unwrap(),
        Delivery::NotSubmitted
    ));
    let mut session = Session::new("native").unwrap();
    let work = child_prompt(&session.relay("ticket", "message", "peer").unwrap());
    let error=session.completed(&json!({"jsonrpc":"2.0","id":work["id"],"error":{"code":-32000,"message":"provider unavailable"}})).unwrap();
    assert!(receipt(&error, Delivery::InDoubt));
    assert!(!receipt(&error, Delivery::Inserted));
}

#[test]
fn wrong_session_and_malformed_keys_cannot_insert_native_work() {
    let mut session = Session::new("native").unwrap();
    let mut frame = human(json!(1), "hello", "key");
    frame["params"]["sessionId"] = json!("other");
    assert_eq!(session.prompt(&frame), Err(Invalid::Session));
    let mut frame = human(json!(1), "hello", "key");
    frame["params"]["idempotencyKey"] = json!(4);
    assert!(
        matches!(&session.prompt(&frame).unwrap()[0],Effect::Client(f)if f.get("error").is_some())
    );
    assert_eq!(
        session.prompt(&human(json!(1.5), "hello", "key")),
        Err(Invalid::Frame)
    );
    assert_eq!(session.foreground(), Foreground::Idle);
}

#[test]
fn stop_remains_paused_through_invalid_rejected_and_duplicate_prompts() {
    let mut s = Session::new("native").unwrap();
    let prompt = child_prompt(&s.prompt(&human(json!(1), "hello", "key")).unwrap());
    s.completed(&finished(&prompt, "end_turn")).unwrap();
    s.cancel();
    assert!(!s.can_relay());
    let accepted = s.accepted_prompts();
    let mut invalid = human(json!(2), "new", "new");
    invalid["params"]["prompt"] = json!([]);
    s.prompt(&invalid).unwrap();
    s.prompt(&human(json!(3), "changed", "key")).unwrap();
    s.prompt(&human(json!(4), "hello", "key")).unwrap();
    assert!(!s.can_relay());
    assert_eq!(s.accepted_prompts(), accepted);
    let p = child_prompt(&s.prompt(&human(json!(5), "accepted", "new")).unwrap());
    s.completed(&finished(&p, "end_turn")).unwrap();
    assert!(s.can_relay());
    assert_eq!(s.accepted_prompts(), accepted + 1);
}

#[test]
fn late_permission_during_stop_is_cancelled_on_original_request_id() {
    let mut s = Session::new("native").unwrap();
    s.relay("ticket", "message", "peer").unwrap();
    s.cancel();
    let out = s.child_request(&json!({"jsonrpc":"2.0","id":97,"method":"session/request_permission","params":{"sessionId":"native","toolCall":{},"options":[]}})).unwrap();
    assert!(
        matches!(&out[..], [Effect::Child(f)] if f["id"] == 97 && f["error"]["code"] == -32800)
    );
}

#[test]
fn future_display_updates_and_late_chunks_do_not_retire_connection() {
    let mut s = Session::new("native").unwrap();
    for update in [
        json!({"sessionUpdate":"future_display_snapshot","value":{}}),
        json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"late"}}),
    ] {
        assert!(s
            .child_update(
                &json!({"method":"session/update","params":{"sessionId":"native","update":update}})
            )
            .unwrap()
            .is_empty());
    }
    assert!(s.can_relay());
}

#[test]
fn escaped_core_maximum_text_fits_serialized_provider_frame() {
    let mut s = Session::new("native").unwrap();
    let text = "\u{0001}".repeat(512 * 1024);
    assert!(s.relay_fits(&text));
    let out = s.relay("ticket", "message", &text).unwrap();
    let prompt = child_prompt(&out);
    assert_eq!(prompt["params"]["prompt"][0]["text"], text);
}

#[test]
fn automatic_turns_continue_beyond_recent_receipt_cache() {
    let mut s = Session::new("native").unwrap();
    for n in 0..1024 {
        let p = child_prompt(
            &s.relay(&format!("t-{n}"), &format!("m-{n}"), "peer")
                .unwrap(),
        );
        assert!(receipt(
            &s.completed(&finished(&p, "end_turn")).unwrap(),
            Delivery::Inserted
        ));
    }
    assert!(s.can_relay());
    assert!(s.tickets.len() <= MAX_TICKETS);
}

#[test]
fn known_correlated_positive_completion_reasons_confirm_insertion() {
    for reason in ["end_turn", "refusal", "max_tokens", "max_turn_requests"] {
        let mut s = Session::new("native").unwrap();
        let p = child_prompt(&s.relay("ticket", "message", "peer").unwrap());
        assert!(receipt(
            &s.completed(&finished(&p, reason)).unwrap(),
            Delivery::Inserted
        ));
    }
}
