use super::*;

#[tokio::test]
async fn codex_join_rechecks_the_registration_scope_after_loading_the_snapshot() {
    for field in ["token", "source", "owner"] {
        let (_temp, identities, cloud) = core();
        let chat = registration("receipt-chat", "receipt-agent", KEY);
        identities
            .store
            .update(|store| {
                account_cloud(store);
                assert!(store.add(chat.clone(), Secret::new("original-token")));
            })
            .unwrap();
        *cloud.response.lock().unwrap() = Some(json!({
            "capabilities": {"native_session_identity": 1},
            "synced": 1
        }));
        identities.sync_desktop_identities().await;
        assert!(identities.codex_identity_accepted(&chat.target));

        let core = identities.core.clone();
        let calls = AtomicU64::new(0);
        *cloud.on_sync_check.lock().unwrap() = Some(Box::new(move || {
            if calls.fetch_add(1, Ordering::SeqCst) == 1 {
                core.store
                    .update(|store| match field {
                        "token" => {
                            store
                                .tokens
                                .insert("receipt-chat".into(), Secret::new("rotated-token"));
                        }
                        "source" => store.desktop_sync_source_id = Some("rotated-source".into()),
                        _ => {
                            store.agent_owners.insert(
                                "receipt-agent".into(),
                                AgentOwner {
                                    workspace_id: Some(WORKSPACE.into()),
                                    user_id: "another-user".into(),
                                },
                            );
                        }
                    })
                    .unwrap();
            }
            true
        }));
        assert!(!identities.codex_identity_accepted(&chat.target), "{field}");
    }
}

#[tokio::test(start_paused = true)]
async fn an_incomplete_snapshot_reports_sync_failed_until_accepted() {
    let (_temp, identities, cloud) = core_with_account();
    identities
        .store
        .update(|store| {
            account_cloud(store);
            assert!(store.add(
                registration("receipt-chat", "receipt-agent", KEY),
                Secret::new("receipt-token"),
            ));
        })
        .unwrap();
    crate::account::cloud_binding::note_ready_for_test(&identities);
    *cloud.response.lock().unwrap() = Some(json!({
        "synced": 0, "skipped": [{"agent_id": "receipt-agent", "reason": "unverified"}]
    }));
    identities.sync_desktop_identities().await;
    assert_eq!(
        crate::account::cloud_binding::report(&identities),
        Some("sync_failed")
    );

    *cloud.response.lock().unwrap() = Some(json!({"synced": 1}));
    tokio::time::advance(Duration::from_secs(61)).await;
    identities.sync_desktop_identities().await;
    assert_eq!(
        crate::account::cloud_binding::report(&identities),
        Some("ready")
    );
}

#[tokio::test(start_paused = true)]
async fn a_malformed_empty_receipt_retries_after_one_minute() {
    let (_temp, identities, cloud) = core();
    identities.store.update(account_cloud).unwrap();
    *cloud.response.lock().unwrap() = Some(json!({"synced": true}));
    identities.sync_desktop_identities().await;
    identities.sync_desktop_identities().await;
    assert_eq!(cloud.writes().len(), 1);

    tokio::time::advance(Duration::from_secs(61)).await;
    identities.sync_desktop_identities().await;
    assert_eq!(cloud.writes().len(), 2);
}

#[tokio::test(start_paused = true)]
async fn legacy_claude_receipts_preserve_readiness_without_admitting_codex() {
    let (_temp, identities, cloud) = core_with_account();
    let mut claude = registration("legacy-claude", "claude-id", KEY);
    claude.target.kind = SessionKind::ClaudeTerminal;
    identities
        .store
        .update(|store| {
            account_cloud(store);
            assert!(store.add(claude.clone(), Secret::new("claude-token")));
        })
        .unwrap();
    *cloud.response.lock().unwrap() = Some(json!({
        "capabilities": {"claude_session_attestation": 1, "native_session_identity": 1},
        "synced": true
    }));
    crate::account::cloud_binding::note_ready_for_test(&identities);
    identities.sync_desktop_identities().await;
    let account = cloud.account().unwrap();
    let claude_identity = identities
        .current_claude_identity(&account, 0, &claude.target)
        .unwrap();
    assert!(identities.claude_identity_accepted(&account, 0, &claude.target, &claude_identity));
    assert_eq!(
        crate::account::cloud_binding::report(&identities),
        Some("ready")
    );

    tokio::time::advance(Duration::from_secs(61)).await;
    identities.sync_desktop_identities().await;
    assert_eq!(cloud.writes().len(), 1);

    let codex = registration("mixed-codex", "codex-id", KEY);
    identities
        .store
        .update(|store| assert!(store.add(codex.clone(), Secret::new("codex-token"))))
        .unwrap();
    identities.sync_desktop_identities().await;
    assert!(identities.claude_identity_accepted(&account, 0, &claude.target, &claude_identity));
    assert!(!identities.codex_identity_accepted(&codex.target));
    assert_eq!(
        crate::account::cloud_binding::report(&identities),
        Some("sync_failed")
    );

    tokio::time::advance(Duration::from_secs(61)).await;
    identities.sync_desktop_identities().await;
    assert_eq!(cloud.writes().len(), 3);
}

#[tokio::test]
async fn codex_join_refuses_two_canonical_rows_for_one_thread() {
    let (_temp, identities, cloud) = core();
    let chat = registration("receipt-chat", "receipt-agent", KEY);
    let mut duplicate = registration("other-chat", "other-agent", KEY);
    duplicate.target = chat.target.clone();
    identities
        .store
        .update(|store| {
            account_cloud(store);
            assert!(store.add(chat.clone(), Secret::new("original-token")));
            store.registrations.push(duplicate);
            store
                .tokens
                .insert("other-chat".into(), Secret::new("other-token"));
        })
        .unwrap();
    *cloud.response.lock().unwrap() = Some(json!({
        "capabilities": {"native_session_identity": 1},
        "synced": 2
    }));
    identities.sync_desktop_identities().await;
    assert_eq!(
        cloud.writes()[0].2.as_ref().unwrap()["identities"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert!(!identities.codex_identity_accepted(&chat.target));
}
