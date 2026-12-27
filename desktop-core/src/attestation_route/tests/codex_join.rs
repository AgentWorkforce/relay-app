use super::*;

async fn registered_codex() -> Fixture {
    let f = fixture_with(|_| Arc::new(CodexJoinDirectory));
    f.core
        .store
        .update(|store| {
            store.registrations.clear();
            store.tokens.clear();
            assert!(store.add(
                registration(
                    "canonical-chat",
                    Target::new(SessionKind::Codex, FIRST_CODEX_JOIN)
                ),
                Secret::new("canonical-token")
            ));
        })
        .unwrap();
    f.negotiate(json!({"native_session_identity":1})).await;
    f
}

async fn hook(f: &Fixture) -> Value {
    f.outbound
        .handle(
            IN_REGISTERED,
            agent_relay_node::relay::peer::current_uid(),
            &Request {
                method: "POST".into(),
                path: "/codex/stop-hook".into(),
                body: serde_json::to_vec(
                    &json!({"session_id":FIRST_CODEX_JOIN,"turn_id":"turn-first",
            "hook_event_name":"PreToolUse","tool_name":"mcp__agent-relay__join_relay"}),
                )
                .unwrap(),
                ..Request::default()
            },
        )
        .await
        .unwrap()
}

#[tokio::test(start_paused = true)]
async fn a_public_codex_join_hook_denies_a_skipped_canonical_until_an_accepted_retry() {
    let f = registered_codex().await;
    let status = f
        .outbound
        .handle(
            IN_REGISTERED,
            agent_relay_node::relay::peer::current_uid(),
            &Request {
                method: "GET".into(),
                path: "/setup/status".into(),
                ..Request::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(
        status["session"]["address"],
        status["session"]["link_address"]
    );
    *f.cloud.put_response.lock().unwrap() = Some(json!({"synced":0,
        "skipped":[{"agent_id":"agent-canonical-chat","reason":"unverified"}]}));
    let denied = hook(&f).await;
    assert_eq!(denied["hookSpecificOutput"]["permissionDecision"], "deny");
    assert_eq!(
        f.last_put()["identities"][0]["agent_id"],
        "agent-canonical-chat"
    );
    *f.cloud.put_response.lock().unwrap() = None;
    assert_eq!(
        hook(&f).await["hookSpecificOutput"]["permissionDecision"],
        "deny",
        "receipt backoff is not admission"
    );
    tokio::time::advance(Duration::from_secs(61)).await;
    let allowed = hook(&f).await;
    assert_eq!(allowed, json!({}));
    assert_eq!(
        f.cloud
            .calls
            .lock()
            .unwrap()
            .iter()
            .filter(|(method, _, _)| method == "PUT")
            .count(),
        2
    );
    let canonical = &f.last_put()["identities"][0];
    assert_eq!(canonical["agent_id"], "agent-canonical-chat");
    assert_eq!(canonical["address"], status["session"]["link_address"]);
    assert_eq!(
        canonical["native_session"],
        json!({"kind":"codex","id":FIRST_CODEX_JOIN})
    );
}

#[tokio::test]
async fn a_public_codex_join_hook_refuses_missing_or_malformed_acceptance_receipts() {
    for response in [
        json!({}),
        json!({"synced":true}),
        json!({"synced":2}),
        json!({"synced":0}),
    ] {
        let f = registered_codex().await;
        *f.cloud.put_response.lock().unwrap() = Some(response.clone());
        assert_eq!(
            hook(&f).await["hookSpecificOutput"]["permissionDecision"],
            "deny",
            "{response}"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn a_public_codex_join_hook_checks_the_original_independently_of_its_dm_sender() {
    let f = registered_codex().await;
    f.core
        .store
        .update(|store| {
            let mut chat = store
                .registration_for(&Target::new(SessionKind::Codex, FIRST_CODEX_JOIN))
                .unwrap()
                .clone();
            chat.alias = Some(agent_relay_node::relay::store::AgentAlias {
                name: "sender-chat".into(),
                agent_id: "sender-id".into(),
                token: Secret::new("sender-token"),
                registered_at: iso8601_from_seconds(1.0),
                owner_input_generation: None,
                gate: None,
            });
            store.update(chat);
        })
        .unwrap();
    f.negotiate(json!({"native_session_identity":1,"codex_active_sender":1}))
        .await;
    *f.cloud.put_response.lock().unwrap() = Some(json!({
        "synced":1, "accepted_agents":["sender-id"],
        "skipped":[{"agent_id":"agent-canonical-chat","reason":"unverified"}]
    }));
    assert_eq!(
        hook(&f).await["hookSpecificOutput"]["permissionDecision"],
        "deny"
    );

    tokio::time::advance(Duration::from_secs(61)).await;
    *f.cloud.put_response.lock().unwrap() = Some(json!({
        "synced":1, "accepted_agents":["agent-canonical-chat"],
        "skipped":[{"agent_id":"sender-id","reason":"unverified"}]
    }));
    assert_eq!(hook(&f).await, json!({}));
    assert_eq!(f.last_put()["identities"].as_array().unwrap().len(), 2);
}
