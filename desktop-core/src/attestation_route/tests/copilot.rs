use super::*;
mod presence;
pub(crate) mod rename;

pub(super) struct NativeFixture;
impl crate::copilot_dispatch::peer::Verifier for NativeFixture {
    fn runtime(
        &self,
        _: &crate::mcp_settings::Installer,
        _: &crate::mcp_settings::Binding,
        pid: i32,
        uid: u32,
    ) -> Result<agent_relay_node::relay::process::ProcessInfo, &'static str> {
        if pid != IN_REGISTERED + 10 {
            return Err("fixture_peer");
        }
        Ok(agent_relay_node::relay::process::ProcessInfo {
            pid: 103,
            parent: 1,
            uid,
            start: 5,
        })
    }
    fn held(
        &self,
        _: &crate::mcp_settings::Installer,
        runtime: agent_relay_node::relay::process::ProcessInfo,
        sid: &str,
    ) -> Result<crate::copilot_dispatch::intent::Peer, &'static str> {
        if sid != REGISTERED.to_ascii_lowercase() {
            return Err("fixture_sid");
        }
        Ok(crate::copilot_dispatch::intent::Peer {
            runtime,
            hold: crate::copilot_dispatch::intent::FileIdentity {
                device: 1,
                inode: 2,
                birth_ns: 3,
            },
        })
    }
    fn hook(
        &self,
        i: &crate::mcp_settings::Installer,
        pid: i32,
        uid: u32,
        sid: &str,
    ) -> Result<crate::copilot_dispatch::intent::Peer, &'static str> {
        if pid != IN_REGISTERED {
            return Err("fixture_hook");
        }
        self.held(
            i,
            agent_relay_node::relay::process::ProcessInfo {
                pid: 103,
                parent: 1,
                uid,
                start: 5,
            },
            sid,
        )
    }
}

struct CopilotDirectory;
impl SessionDirectory for CopilotDirectory {
    fn sessions(&self) -> Vec<DiscoveredSession> {
        vec![DiscoveredSession {
            target: Target::new(SessionKind::Copilot, REGISTERED.to_ascii_lowercase()),
            title: "Copilot chat".into(),
            directory: None,
            updated_at_ms: None,
            host: None,
            live: true,
            holder: None,
        }]
    }
    fn copilot_hook(&self, pid: i32, input: &Value) -> Option<Value> {
        let sid = match pid {
            IN_REGISTERED => REGISTERED.to_ascii_lowercase(),
            IN_UNREGISTERED => UNREGISTERED.into(),
            _ => return None,
        };
        (input["sessionId"] == sid && input["relayEvent"] == "before").then(|| json!({}))
    }
}

#[tokio::test]
async fn copilot_route_issues_only_verified_registered_hook_intents_for_the_current_account_generation(
) {
    let f = fixture_with(|_| Arc::new(CopilotDirectory));
    let target = Target::new(SessionKind::Copilot, REGISTERED.to_ascii_lowercase());
    f.core
        .store
        .update(|store| {
            assert!(store.add(
                registration("copilot-chat", target.clone()),
                Secret::new("t3")
            ));
        })
        .unwrap();
    f.core.rediscover_workspace();
    assert!(f.core.workspace().is_some());
    f.negotiate(json!({"native_session_identity":1,"copilot_session_attestation":1}))
        .await;
    assert!(f.installer.copilot_attestation());
    let input = json!({"sessionId":target.id,"relayEvent":"before","toolName":"agentrelay-send_relay_message",
        "toolArgs":{"to":"peer","text":"hello","_agent_relay_attestation":"forged"}});
    let request = Request {
        method: "POST".into(),
        path: "/copilot/hook".into(),
        body: serde_json::to_vec(&input).unwrap(),
        ..Default::default()
    };
    let uid = agent_relay_node::relay::peer::current_uid();
    let answer = f
        .outbound
        .handle(IN_REGISTERED, uid, &request)
        .await
        .unwrap();
    assert!(answer.get("permissionDecision").is_none());
    let ticket = answer["modifiedArgs"][attestation::FIELD].as_str().unwrap();
    assert!(ticket.starts_with("copilot-intent-v1."));
    let call = f.dispatch.call(ticket, std::time::Instant::now()).unwrap();
    assert_eq!(call.owner.workspace, WORKSPACE);
    assert_eq!(call.owner.user, "user-1");
    assert_eq!(call.sid, target.id);
    assert_eq!(call.args["to"], "peer");
    assert_eq!(call.args["text"], "hello");
    assert!(call.args["idempotency_key"].is_string());
    assert!(call.args.get(attestation::FIELD).is_none());
    assert_eq!(
        f.outbound
            .handle(9999, uid, &request)
            .await
            .unwrap_err()
            .status,
        403
    );
    assert_eq!(
        f.outbound
            .handle(IN_REGISTERED, uid + 1, &request)
            .await
            .unwrap_err()
            .status,
        403
    );
    let mut borrowed = request.clone();
    let mut bad = input.clone();
    bad["sessionId"] = json!(UNREGISTERED);
    borrowed.body = serde_json::to_vec(&bad).unwrap();
    assert_eq!(
        f.outbound
            .handle(IN_REGISTERED, uid, &borrowed)
            .await
            .unwrap_err()
            .status,
        403
    );
    f.cloud
        .generation
        .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    assert!(!f.installer.copilot_attestation());
    assert_eq!(
        f.outbound
            .handle(IN_REGISTERED, uid, &request)
            .await
            .unwrap_err()
            .status,
        409
    );
}

pub(crate) async fn registered_copilot() -> anyhow::Result<Fixture> {
    let f = fixture_with(|_| Arc::new(CopilotDirectory));
    let added = f.core.store.update(|store| {
        store.add(
            registration(
                "copilot-chat",
                Target::new(SessionKind::Copilot, REGISTERED.to_ascii_lowercase()),
            ),
            Secret::new("t3"),
        )
    })?;
    anyhow::ensure!(added, "fixture registration already exists");
    f.core.rediscover_workspace();
    anyhow::ensure!(f.core.workspace().is_some(), "fixture workspace missing");
    f.negotiate(json!({"native_session_identity":1,"copilot_session_attestation":1}))
        .await;
    Ok(f)
}

#[tokio::test]
async fn first_verified_join_does_not_issue_an_mcp_ticket_if_registration_fails() -> anyhow::Result<()> {
    let f = fixture_with(|_| Arc::new(CopilotDirectory));
    f.core.rediscover_workspace();
    f.negotiate(json!({"native_session_identity":1,"copilot_session_attestation":1})).await;
    let request = hook_request("agentrelay-join_relay", json!({}))?;
    let error = f.outbound.handle(IN_REGISTERED, agent_relay_node::relay::peer::current_uid(), &request).await.unwrap_err();
    assert_eq!(error.code, "attestation_unavailable");
    let target = Target::new(SessionKind::Copilot, REGISTERED.to_ascii_lowercase());
    assert!(f.core.store.read(|store| store.registration_for(&target).is_none()));
    Ok(())
}
/// The fixture with a Cursor chat registered under `REGISTERED` and Cloud
/// verifying Cursor proofs.
pub(crate) async fn registered_cursor() -> anyhow::Result<Fixture> {
    let f = fixture();
    let added = f.core.store.update(|store| {
        store.add(
            registration(
                "cursor-chat",
                Target::new(SessionKind::CursorCli, REGISTERED.to_ascii_lowercase()),
            ),
            Secret::new("t4"),
        )
    })?;
    anyhow::ensure!(added, "fixture registration already exists");
    f.core.rediscover_workspace();
    anyhow::ensure!(f.core.workspace().is_some(), "fixture workspace missing");
    f.negotiate(json!({"native_session_identity":1,"cursor_session_attestation":1}))
        .await;
    Ok(f)
}
#[tokio::test]
async fn cursor_chats_are_named_as_cursor_only_while_their_calls_are_attested() -> anyhow::Result<()>
{
    let f = registered_cursor().await?;
    let kind = |f: &Fixture| {
        f.last_put()["identities"]
            .as_array()
            .and_then(|identities| {
                identities
                    .iter()
                    .find(|i| i["name"] == "cursor-chat")
                    .cloned()
            })
            .map(|identity| identity["native_session"]["kind"].clone())
    };
    // Cloud verifies Cursor proofs, but Cursor runs no helper or hooks.
    crate::desktop_identity::Identities::new(f.core.clone())
        .sync_desktop_identities()
        .await;
    assert!(!f.installer.cursor_attested_transport());
    assert_eq!(kind(&f), Some(Value::Null));
    let binding = crate::mcp_settings::Binding {
        site_url: "https://agentrelay.com".into(),
        workspace_id: WORKSPACE.into(),
        account_id: "user-1".into(),
    };
    f.installer
        .select(vec!["cursor".into()], Some(&binding), None)
        .unwrap();
    f.installer.set_provider_credentials(
        &binding,
        std::collections::BTreeMap::from([("cursor".into(), "synthetic-cursor-grant".into())]),
    );
    f.installer.refresh(Some(&binding));
    crate::desktop_identity::Identities::new(f.core.clone())
        .sync_desktop_identities()
        .await;
    // Windows has no Cursor hooks, so its Cursor chats are never named.
    let attested = !cfg!(windows);
    assert_eq!(f.installer.cursor_attested_transport(), attested);
    let expected = if attested {
        json!("cursor")
    } else {
        Value::Null
    };
    assert_eq!(kind(&f), Some(expected));
    Ok(())
}
/// Copilot's `ask_user` reaches the core's own hook route: an owner-inbox
/// call is denied with the core's reason instead of opening the dialog, an
/// ordinary question with nowhere to go is left to Copilot, and a caller
/// that fails the native proof is refused, which the hook prints as `{}`.
#[tokio::test]
async fn ask_user_is_answered_by_the_cores_question_route() -> anyhow::Result<()> {
    let f = registered_copilot().await?;
    let uid = agent_relay_node::relay::peer::current_uid();
    let owner = hook_request("ask_user", json!({"question":
        "ask_owner_question {\"question\":\"Ship it?\",\"severity\":\"soon\",\"idempotency_key\":\"ship-1\"}"}))?;
    let answer = f.outbound.handle(IN_REGISTERED, uid, &owner).await.unwrap();
    assert_eq!(answer, json!({"permissionDecision":"deny",
        "permissionDecisionReason":"Set severity to blocking, urgent or normal."}));
    for (pid, uid) in [(9999, uid), (IN_UNREGISTERED, uid), (IN_REGISTERED, uid + 1)] {
        assert_eq!(f.outbound.handle(pid, uid, &owner).await.unwrap_err().status, 403);
    }
    // Any other name stays with Desktop, which answers `{}` before the
    // native proof: from this caller the core would answer 403.
    for name in [json!("Ask_User"), json!("ASK_USER"), json!("ask_user "), json!("ask_user_question"),
        json!("other-ask_user"), json!("bash"), json!(""), Value::Null, json!(3), json!(["ask_user"])] {
        let mut other = owner.clone();
        let mut body: Value = serde_json::from_slice(&owner.body)?;
        body["toolName"] = name.clone();
        other.body = serde_json::to_vec(&body)?;
        assert_eq!(f.outbound.handle(9999, uid, &other).await.unwrap(), json!({}), "{name}");
    }
    let mut unnamed = owner.clone();
    let mut body: Value = serde_json::from_slice(&owner.body)?;
    body.as_object_mut().unwrap().remove("toolName");
    unnamed.body = serde_json::to_vec(&body)?;
    assert_eq!(f.outbound.handle(9999, uid, &unnamed).await.unwrap(), json!({}));
    // Off the relay, so the core has no agent to ask as.
    f.core.store.update(|store| {
        store.registrations.retain(|r| r.target.kind != SessionKind::Copilot);
    })?;
    let ordinary = hook_request("ask_user", json!({"question":"Ship it?","choices":["Yes","No"]}))?;
    assert_eq!(f.outbound.handle(IN_REGISTERED, uid, &ordinary).await.unwrap(), json!({}));
    Ok(())
}
pub(crate) fn hook_request(tool: &str, args: Value) -> anyhow::Result<Request> {
    Ok(Request {
        method: "POST".into(),
        path: "/copilot/hook".into(),
        body: serde_json::to_vec(
            &json!({"sessionId":REGISTERED.to_ascii_lowercase(),"relayEvent":"before","toolName":tool,"toolArgs":args}),
        )?,
        ..Default::default()
    })
}
#[tokio::test]
async fn joins_refuse_another_name_and_sign_matching_or_absent_names_without_description(
) -> anyhow::Result<()> {
    let f = registered_copilot().await?;
    let uid = agent_relay_node::relay::peer::current_uid();
    let address = f.core.store.read(|store| store.registration_for(&Target::new(
        SessionKind::Copilot, REGISTERED.to_ascii_lowercase())).unwrap()
        .current_address(&f.core.machine_prefix));
    let refused = hook_request(
        "agentrelay-join_relay",
        json!({"name":"another-chat","description":"must not rename"}),
    )?;
    assert_eq!(
        f.outbound
            .handle(IN_REGISTERED, uid, &refused)
            .await
            .unwrap_err()
            .status,
        409
    );
    for mut args in [
        json!({"name":"copilot-chat","description":"do not forward","desktop_address":address}),
        json!({"description":"also removed","desktop_address":address}),
    ] {
        let request = hook_request("agentrelay-join_relay", args.clone())?;
        let answer = f
            .outbound
            .handle(IN_REGISTERED, uid, &request)
            .await
            .unwrap();
        args.as_object_mut().unwrap().remove("name");
        args.as_object_mut().unwrap().remove("description");
        assert!(answer["modifiedArgs"].get("name").is_none());
        assert!(answer["modifiedArgs"].get("description").is_none());
        let ticket = answer["modifiedArgs"][attestation::FIELD].as_str().unwrap();
        let call = f.dispatch.call(ticket, std::time::Instant::now()).unwrap();
        assert_eq!(call.args, args);
        assert_eq!(call.tool, "join_relay");
    }
    assert_eq!(
        f.core.store.read(|store| store
            .registration_for(&Target::new(
                SessionKind::Copilot,
                REGISTERED.to_ascii_lowercase()
            ))
            .unwrap()
            .display_name()
            .to_owned()),
        "copilot-chat"
    );
    Ok(())
}
#[tokio::test]
async fn non_relay_tools_get_no_proof_and_oversized_args_or_missing_registrations_cannot_sign(
) -> anyhow::Result<()> {
    let f = registered_copilot().await?;
    let uid = agent_relay_node::relay::peer::current_uid();
    for name in [
        "other-server-read",
        "agent-relay-send_relay_message",
        "agentrelay-relay-send_relay_message",
        "agentrelay-send_relay_message-extra",
        "agentrelay-unknown_tool",
    ] {
        let ordinary = hook_request(name, json!({"path":"fixture"}))?;
        assert_eq!(
            f.outbound
                .handle(IN_REGISTERED, uid, &ordinary)
                .await
                .unwrap(),
            json!({})
        );
    }
    let oversized = hook_request(
        "agentrelay-send_relay_message",
        json!({"text":"x".repeat(32*1024)}),
    )?;
    assert_eq!(
        f.outbound
            .handle(IN_REGISTERED, uid, &oversized)
            .await
            .unwrap_err()
            .status,
        409
    );
    let valid = hook_request(
        "agentrelay-send_relay_message",
        json!({"text":"small fixture"}),
    )?;
    assert!(
        f.outbound.handle(IN_REGISTERED, uid, &valid).await.unwrap()["modifiedArgs"]
            [attestation::FIELD]
            .is_string()
    );
    f.core.store.update(|store| {
        for registration in &mut store.registrations {
            if registration.target.kind == SessionKind::Copilot {
                registration.missing_since = Some("2026-11-06T00:00:00Z".into());
            }
        }
    })?;
    assert_eq!(
        before_with_budget(&f, &valid, Duration::ZERO)
            .await
            .unwrap_err()
            .code,
        OutboundError::not_registered().code
    );
    Ok(())
}

async fn before_with_budget(f: &Fixture, request: &Request, budget: Duration) -> Result<Value, OutboundError> {
    let account = f.core.plugins.account.as_ref().unwrap().clone().as_any()
        .downcast::<crate::account::Account>().unwrap();
    crate::copilot_attestation::route_with_presence_budget(
        &f.outbound, account, IN_REGISTERED,
        agent_relay_node::relay::peer::current_uid(),
        serde_json::from_slice(&request.body).unwrap(), budget,
    ).await
}
