//! Synthetic native peers, fixture-owned configuration and an injected HTTP
//! boundary. No installed application, account, network or live chat is used.
use super::*;
use crate::attestation_route::tests::{
    copilot::{hook_request, registered_copilot},
    Fixture, IN_REGISTERED, REGISTERED, WORKSPACE,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use std::collections::BTreeMap;
use std::io::Write;
use std::sync::atomic::{AtomicUsize, Ordering};
mod rename;

#[test]
fn rejected_request_diagnostics_expose_only_protocol_shape() {
    let request = json!({
        "jsonrpc": "SECRET_VERSION", "id": "SECRET_ID", "method": "tools/call",
        "SECRET_TOP_KEY": "SECRET_TOP_VALUE",
        "params": {"name": "SECRET_TOOL", "arguments": {"token": "SECRET_TOKEN"},
            "task": null, "SECRET_PARAM_KEY": "SECRET_PARAM_VALUE"}
    });
    assert!(!request_valid(&request));
    let shape = request_shape(&request);
    assert_eq!(shape["method"], "tools/call");
    assert_eq!(shape["id_type"], "string");
    assert_eq!(shape["task_type"], "null");
    assert_eq!(shape["keys"]["other_count"], 1);
    assert_eq!(shape["params_keys"]["other_count"], 1);
    assert!(!shape.to_string().contains("SECRET"));
    assert_eq!(
        request_shape(&json!({"method":"SECRET_METHOD"}))["method"],
        "other"
    );
    assert_eq!(request_shape(&Value::Null)["type"], "null");
}

async fn fixture() -> Fixture {
    let f = registered_copilot().await.unwrap();
    let binding = binding();
    f.installer
        .select(vec!["copilot".into()], Some(&binding), None)
        .unwrap();
    f.installer.set_provider_credentials(
        &binding,
        BTreeMap::from([("copilot".into(), "synthetic-child-grant".into())]),
    );
    assert!(f.installer.refresh(Some(&binding)).is_empty());
    assert!(f.installer.copilot_dispatch_hosted(&binding).is_some());
    f
}
fn binding() -> Binding {
    Binding {
        site_url: "https://agentrelay.com".into(),
        workspace_id: WORKSPACE.into(),
        account_id: "user-1".into(),
    }
}
fn account(f: &Fixture) -> Arc<Account> {
    f.core
        .plugins
        .account
        .as_ref()
        .unwrap()
        .clone()
        .as_any()
        .downcast::<Account>()
        .unwrap()
}
async fn pending(f: &Fixture) -> (String, Call) {
    let uid = agent_relay_node::relay::peer::current_uid();
    let request = hook_request(
        "agentrelay-send_relay_message",
        json!({"to":"synthetic-peer","text":"synthetic-message"}),
    )
    .unwrap();
    let answer = f
        .outbound
        .handle(IN_REGISTERED, uid, &request)
        .await
        .unwrap();
    let original = answer["modifiedArgs"][FIELD].as_str().unwrap();
    let call = f.dispatch.call(original, Instant::now()).unwrap();
    // Exercise a real issued capability older than the old Cloud proof TTL.
    f.dispatch
        .issue(call, Instant::now() - Duration::from_secs(185))
        .unwrap()
}
fn control(f: &Fixture, ticket: &str, call: &Call, approved: bool) {
    let mut args = call.args.clone();
    args[FIELD] = json!(ticket);
    let path = peer::journal(&f.installer, &call.sid);
    let mut file = std::fs::OpenOptions::new().append(true).open(path).unwrap();
    let records = [
        json!({"type":"hook.start","data":{"hookType":"preMcpToolCall","input":{"sessionId":call.sid,"serverName":"agentrelay","toolName":call.tool,"toolCallId":"synthetic-call","arguments":args}}}),
        json!({"type":"permission.requested","data":{"requestId":"synthetic-permission","permissionRequest":{"kind":"mcp","toolCallId":"synthetic-call","serverName":"agentrelay","toolName":format!("agentrelay-{}",call.tool),"args":args}}}),
        json!({"type":"permission.completed","timestamp":chrono::Utc::now().to_rfc3339(),"data":{"requestId":"synthetic-permission","toolCallId":"synthetic-call","result":{"kind":if approved{"approved"}else{"denied"}}}}),
    ];
    for record in records {
        writeln!(file, "{record}").unwrap();
    }
}
fn dispatch(f: &Fixture, ticket: String, call: Call) -> Dispatch {
    let binding = binding();
    let uid = agent_relay_node::relay::peer::current_uid();
    let runtime = f
        .dispatch
        .verifier
        .runtime(&f.installer, &binding, IN_REGISTERED + 10, uid)
        .unwrap();
    let mut args = call.args.clone();
    args[FIELD] = json!(ticket);
    Dispatch {
        account: account(f),
        core: f.core.clone(),
        installer: f.installer.clone(),
        caller: (IN_REGISTERED + 10, uid),
        runtime,
        envelope: Envelope {
            binding,
            request: json!({"jsonrpc":"2.0","id":"synthetic-rpc","method":"tools/call","params":{"name":call.tool,"arguments":args}}),
        },
        pending: Some((ticket, call)),
        deadline: Instant::now() + Duration::from_secs(40),
        generation: f.cloud.generation.load(Ordering::SeqCst),
        authority: f.installer.copilot_epoch(),
        _permit: f.dispatch.http_permit().unwrap(),
    }
}

#[tokio::test]
async fn initialize_dispatch_removes_unavailable_stream_capabilities_and_keeps_other_results() {
    let f = fixture().await;
    let (ticket, call) = pending(&f).await;
    let mut d = dispatch(&f, ticket.clone(), call);
    d.pending = None;
    d.envelope.request = json!({"jsonrpc":"2.0","id":17,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"fixture-copilot","version":"1"}}});
    let reply = d.run_with(|_, grant, request, _| {
        assert_eq!(grant, "synthetic-child-grant");
        assert_eq!(request["method"], "initialize");
        Ok(json!({"jsonrpc":"2.0","id":999,"result":{
            "protocolVersion":"2025-11-25", "serverInfo":{"name":"fixture","version":"1"},
            "capabilities":{"tools":{"listChanged":true,"extra":"kept"},
                "resources":{"listChanged":true,"subscribe":true},"prompts":{"listChanged":true},
                "experimental":{"fixture":true}}
        }}))
    });
    assert_eq!(reply["id"], 17);
    assert_eq!(reply["result"]["protocolVersion"], "2025-11-25");
    assert_eq!(reply["result"]["serverInfo"], json!({"name":"fixture","version":"1"}));
    assert_eq!(reply["result"]["capabilities"], json!({"tools":{"extra":"kept"},"resources":{},"prompts":{},"experimental":{"fixture":true}}));
    assert_eq!(reply["result"]["instructions"], protocol::JOIN_GUIDANCE);
    assert!(f.dispatch.call(&ticket, Instant::now()).is_ok());
}

#[test]
fn initialize_join_guidance_follows_the_servers_own_instructions() {
    let mut reply = json!({"result":{"instructions":"Hosted server guidance."}});
    protocol::normalize_reply("initialize", &mut reply);
    let text = reply["result"]["instructions"].as_str().unwrap();
    assert!(text.starts_with("Hosted server guidance.\n\n"));
    assert!(text.ends_with(protocol::JOIN_GUIDANCE));
    assert!(text.contains("call join_relay"));
    assert!(text.contains("Do not use socket commands, skills"));

    // Only initialize carries it, and an error reply stays as it was.
    for (method, original) in [
        ("tools/list", json!({"result":{"tools":[]}})),
        (
            "initialize",
            json!({"error":{"code":-32000,"message":"Refused"}}),
        ),
    ] {
        let mut reply = original.clone();
        protocol::normalize_reply(method, &mut reply);
        assert_eq!(reply, original);
    }
}

#[tokio::test]
async fn discovery_probe_uses_standard_legacy_fallback_without_network_or_intent_consumption() {
    let f = fixture().await;
    let (ticket, call) = pending(&f).await;
    let mut d = dispatch(&f, ticket.clone(), call);
    d.pending = None;
    d.envelope.request = json!({"jsonrpc":"2.0","id":7,"method":"server/discover","params":{"_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28"}}});
    assert!(request_valid(&d.envelope.request));
    let response = d.run_with(|_, _, _, _| panic!("discovery must not reach the hosted server"));
    assert_eq!(response["id"], 7);
    assert_eq!(response["error"]["code"], -32601);
    assert!(response.get("result").is_none());
    assert!(f.dispatch.call(&ticket, Instant::now()).is_ok());
}

#[tokio::test]
async fn discovery_probe_still_requires_current_provider_authority() {
    let f = fixture().await;
    let (ticket, call) = pending(&f).await;
    let mut d = dispatch(&f, ticket, call);
    d.pending = None;
    d.envelope.request = json!({"jsonrpc":"2.0","id":8,"method":"server/discover","params":{"_meta":{}}});
    f.installer.select(vec![], Some(&binding()), None).unwrap();
    let response = d.run_with(|_, _, _, _| panic!("revoked discovery must not reach the network"));
    assert_eq!(response["error"]["code"], -32000);
    assert_ne!(response["error"]["code"], -32601);
}

#[tokio::test]
async fn delayed_manual_approval_dispatches_fresh_proof_once_and_caches_the_result() {
    let f = fixture().await;
    let (ticket, call) = pending(&f).await;
    control(&f, &ticket, &call, true);
    let count = AtomicUsize::new(0);
    let reply = dispatch(&f, ticket.clone(), call.clone()).run_with(|_, grant, request, _| {
        count.fetch_add(1, Ordering::SeqCst);
        assert_eq!(grant, "synthetic-child-grant");
        let proof = request["params"]["arguments"][FIELD].as_str().unwrap();
        assert!(!proof.starts_with("copilot-intent-v1."));
        let claims: Value = serde_json::from_slice(
            &URL_SAFE_NO_PAD
                .decode(proof.split('.').nth(1).unwrap())
                .unwrap(),
        )
        .unwrap();
        assert_eq!(claims["sid"], REGISTERED.to_ascii_lowercase());
        let iat = claims["iat"].as_i64().unwrap();
        assert!((chrono::Utc::now().timestamp() - iat).abs() <= 2);
        assert_eq!(claims["exp"].as_i64().unwrap() - iat, 60);
        assert_eq!(
            request["params"]["arguments"]["idempotency_key"],
            call.args["idempotency_key"]
        );
        Ok(json!({"jsonrpc":"2.0","id":"synthetic-rpc","result":{"accepted":true}}))
    });
    assert_eq!(reply["result"]["accepted"], true);
    let again = dispatch(&f, ticket, call).run_with(|_, _, _, _| {
        count.fetch_add(1, Ordering::SeqCst);
        panic!("a consumed capability must never POST twice")
    });
    assert_eq!(again, reply);
    assert_eq!(count.load(Ordering::SeqCst), 1);
}

/// The core's rediscover tick refreshes provider setup every 30 s. A refresh
/// that changes nothing must not cancel a call waiting for "Allow Once".
#[tokio::test]
async fn unchanged_background_refreshes_keep_a_call_waiting_for_approval() {
    let f = fixture().await;
    let (ticket, call) = pending(&f).await;
    let epoch = f.installer.copilot_epoch();
    for _ in 0..2 {
        assert!(f.installer.refresh(Some(&binding())).is_empty());
    }
    assert_eq!(f.installer.copilot_epoch(), epoch);
    control(&f, &ticket, &call, true);
    let count = AtomicUsize::new(0);
    let reply = dispatch(&f, ticket, call).run_with(|_, _, _, _| {
        count.fetch_add(1, Ordering::SeqCst);
        Ok(json!({"jsonrpc":"2.0","id":"synthetic-rpc","result":{"accepted":true}}))
    });
    assert_eq!(reply["result"]["accepted"], true, "{reply}");
    assert_eq!(count.load(Ordering::SeqCst), 1);
}

/// A refresh that does repair or replace authority still cancels the call.
#[tokio::test]
async fn an_authoritative_refresh_still_cancels_a_call_waiting_for_approval() {
    for change in ["binding", "credential", "repair"] {
        let f = fixture().await;
        let (ticket, call) = pending(&f).await;
        let epoch = f.installer.copilot_epoch();
        match change {
            "binding" => {
                let other = Binding {
                    account_id: "user-2".into(),
                    ..binding()
                };
                f.installer.refresh(Some(&other));
                f.installer.set_provider_credentials(
                    &binding(),
                    BTreeMap::from([("copilot".into(), "synthetic-child-grant".into())]),
                );
            }
            "credential" => f.installer.set_provider_credentials(
                &binding(),
                BTreeMap::from([("copilot".into(), "rotated-synthetic-grant".into())]),
            ),
            _ => {
                let path = f
                    .installer
                    .copilot_native_config()
                    .data_dir
                    .join("mcp-config.json");
                std::fs::write(path, "{\"mcpServers\":{}}").unwrap();
            }
        }
        f.installer.refresh(Some(&binding()));
        assert_ne!(f.installer.copilot_epoch(), epoch, "{change}");
        control(&f, &ticket, &call, true);
        let reply = dispatch(&f, ticket, call)
            .run_with(|_, _, _, _| panic!("{change}: a revoked intent must not POST"));
        assert_eq!(
            reply["error"]["data"],
            json!({"class":"authority_changed"}),
            "{change}"
        );
    }
}

/// An outdated helper is told to restart, with no class, before anything is consumed.
#[tokio::test]
async fn an_outdated_helper_is_told_to_restart_before_any_intent_or_post() {
    use crate::attestation_route::tests::copilot::OUTDATED_HELPER;
    let f = fixture().await;
    let uid = agent_relay_node::relay::peer::current_uid();
    let (ticket, call) = pending(&f).await;
    control(&f, &ticket, &call, true);
    let mut args = call.args.clone();
    args[FIELD] = json!(ticket);
    let envelope = json!({"binding":binding(),"request":{"jsonrpc":"2.0","id":"synthetic-rpc","method":"tools/call","params":{"name":call.tool,"arguments":args}}});
    let request = Request {
        method: "POST".into(),
        body: serde_json::to_vec(&envelope).unwrap(),
        ..Default::default()
    };
    // No HTTP permit may be taken and the ticket stays as it was: the reply
    // comes before the intent is read, so nothing is posted or consumed.
    let reply = route(account(&f), &f.outbound, OUTDATED_HELPER, uid, &request)
        .await
        .unwrap();
    assert_eq!(
        reply,
        crate::copilot_dispatch::helper_outdated(
            &json!("synthetic-rpc"),
            crate::copilot_dispatch::COPILOT_RESTART
        )
    );
    let message = reply["error"]["message"].as_str().unwrap();
    assert_eq!(
        message,
        "This chat's Agent Relay MCP server is not the one this version of Agent Relay \
         installed, most likely one left running from before an update. Nothing was sent. \
         Restart the Agent Relay MCP server (in VS Code: MCP: List Servers → Agent Relay → \
         Restart; in the GitHub Copilot app: restart the app), then retry. If this keeps \
         happening, use Fix in Agent Relay."
    );
    assert_eq!(reply["error"]["code"], -32000);
    assert!(reply["error"].get("data").is_none(), "{reply}");
    assert!(!reply.to_string().contains(&ticket));
    assert!(f.dispatch.call(&ticket, Instant::now()).is_ok());
    // A helper that is not ours is refused as before.
    let other = route(account(&f), &f.outbound, IN_REGISTERED + 12, uid, &request)
        .await
        .unwrap_err();
    assert_eq!((other.status, other.code.as_str()), (409, "refused"));
    assert!(f.dispatch.call(&ticket, Instant::now()).is_ok());
}

/// A refused call names its reason by a static class, in the route's error
/// code (which stdio forwards as `error.data.class`) and in the dispatch reply.
#[tokio::test]
async fn a_refused_call_carries_a_secret_free_class() {
    let f = fixture().await;
    let uid = agent_relay_node::relay::peer::current_uid();
    let (ticket, call) = pending(&f).await;
    control(&f, &ticket, &call, true);
    let mut args = call.args.clone();
    args[FIELD] = json!(ticket);
    let envelope = json!({"binding":binding(),"request":{"jsonrpc":"2.0","id":"synthetic-rpc","method":"tools/call","params":{"name":call.tool,"arguments":args}}});
    let request = |envelope: &Value| Request {
        method: "POST".into(),
        body: serde_json::to_vec(envelope).unwrap(),
        ..Default::default()
    };
    f.installer.set_provider_credentials(
        &binding(),
        BTreeMap::from([("copilot".into(), "rotated-synthetic-grant".into())]),
    );
    let refused = route(
        account(&f),
        &f.outbound,
        IN_REGISTERED + 10,
        uid,
        &request(&envelope),
    )
    .await
    .unwrap_err();
    let mut missing = envelope.clone();
    missing["request"]["params"]["arguments"]
        .as_object_mut()
        .unwrap()
        .remove(FIELD);
    let no_ticket = route(
        account(&f),
        &f.outbound,
        IN_REGISTERED + 10,
        uid,
        &request(&missing),
    )
    .await
    .unwrap_err();
    let foreign = route(
        account(&f),
        &f.outbound,
        IN_REGISTERED + 10,
        uid + 1,
        &request(&envelope),
    )
    .await
    .unwrap_err();
    for (error, class) in [
        (&refused, "authority_changed"),
        (&no_ticket, "ticket_missing"),
        (&foreign, "caller_unverified"),
    ] {
        assert_eq!((error.status, error.code.as_str()), (409, class));
        assert!(error.message.ends_with("Do not repeat an ambiguous send."));
        assert!(!error.message.contains(&ticket) && !error.code.contains(&ticket));
    }
}

#[tokio::test]
async fn normal_provider_revocation_after_grant_resolution_prevents_network_dispatch() {
    for change in ["deselect", "remove", "replace", "rotate"] {
        let f = fixture().await;
        let (ticket, call) = pending(&f).await;
        control(&f, &ticket, &call, true);
        let result = dispatch(&f, ticket, call).run_after_resolve(
            |_, _, _, _| panic!("revoked provider must not POST"),
            |d| match change {
                "deselect" => {
                    f.installer
                        .select(Vec::new(), Some(&d.envelope.binding), None)
                        .unwrap();
                }
                "remove" => {
                    let path = f
                        .installer
                        .copilot_native_config()
                        .data_dir
                        .join("mcp-config.json");
                    std::fs::remove_file(path).unwrap();
                }
                "replace" => {
                    let path = f
                        .installer
                        .copilot_native_config()
                        .data_dir
                        .join("mcp-config.json");
                    std::fs::write(
                        path,
                        "{\"mcpServers\":{\"agentrelay\":{\"command\":\"foreign\"}}}",
                    )
                    .unwrap();
                }
                _ => f.installer.set_provider_credentials(
                    &d.envelope.binding,
                    BTreeMap::from([("copilot".into(), "rotated-synthetic-grant".into())]),
                ),
            },
        );
        assert!(result.get("error").is_some(), "{change}");
    }
}

#[tokio::test]
async fn changed_account_later_abort_and_expired_queue_never_post_or_make_unknown_calls_retryable()
{
    for change in [
        "generation",
        "abort",
        "queue",
        "invalid_control",
        "invalid_permission",
    ] {
        let f = fixture().await;
        let (ticket, call) = pending(&f).await;
        control(&f, &ticket, &call, true);
        let mut d = dispatch(&f, ticket.clone(), call.clone());
        if change == "queue" {
            d.deadline = Instant::now() - Duration::from_secs(1);
        }
        let reply = d.run_after_resolve(
            |_, _, _, _| panic!("invalid queued call must not POST"),
            |_| {
                if change == "generation" {
                    f.cloud.generation.fetch_add(1, Ordering::SeqCst);
                }
                if change == "abort" {
                    let mut file = std::fs::OpenOptions::new()
                        .append(true)
                        .open(peer::journal(&f.installer, &call.sid))
                        .unwrap();
                    writeln!(file, "{}", json!({"type":"abort"})).unwrap();
                }
                if change == "invalid_control" {
                    let mut file = std::fs::OpenOptions::new()
                        .append(true)
                        .open(peer::journal(&f.installer, &call.sid))
                        .unwrap();
                    writeln!(file, "null").unwrap();
                }
                if change == "invalid_permission" {
                    let mut file = std::fs::OpenOptions::new()
                        .append(true)
                        .open(peer::journal(&f.installer, &call.sid))
                        .unwrap();
                    writeln!(
                        file,
                        "{}",
                        json!({"type":"permission.requested","data":null})
                    )
                    .unwrap();
                }
            },
        );
        assert!(reply.get("error").is_some());
    }
    let f = fixture().await;
    let (ticket, call) = pending(&f).await;
    control(&f, &ticket, &call, true);
    let first = dispatch(&f, ticket.clone(), call.clone())
        .run_with(|_, _, _, _| Err("synthetic_connection_lost"));
    assert!(first.get("error").is_some());
    let again = dispatch(&f, ticket, call)
        .run_with(|_, _, _, _| panic!("unknown send must not POST again"));
    assert!(again.get("error").is_some());
}

#[test]
fn malformed_requests_never_consume_an_intent_as_an_mcp_notification_or_task() {
    for request in [
        json!({"jsonrpc":"2.0","method":"tools/call","params":{"name":"send_relay_message"}}),
        json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"task":{}}}),
        json!([{ "jsonrpc":"2.0","id":1,"method":"ping"}]),
    ] {
        assert!(!request_valid(&request));
    }
    assert!(request_valid(
        &json!({"jsonrpc":"2.0","method":"notifications/initialized"})
    ));
}

#[test]
fn initialize_advertises_only_capabilities_this_transport_can_deliver() {
    let mut reply = json!({"jsonrpc":"2.0","id":1,"result":{
        "protocolVersion":"2025-11-25","serverInfo":{"name":"relay","version":"1"},
        "capabilities":{"tools":{"listChanged":true,"other":true},
            "resources":{"listChanged":true,"subscribe":true},
            "prompts":{"listChanged":true},"experimental":{"fixture":true}}
    }});
    transport_capabilities(&mut reply);
    assert_eq!(reply["result"]["capabilities"], json!({
        "tools":{"other":true},"resources":{},"prompts":{},
        "experimental":{"fixture":true}
    }));
    assert_eq!(reply["result"]["protocolVersion"], "2025-11-25");
    assert_eq!(reply["result"]["serverInfo"], json!({"name":"relay","version":"1"}));
    for original in [json!(null), json!({"result":{"content":[]}}), json!({"error":{"code":-32000}})] {
        let mut reply = original.clone();
        transport_capabilities(&mut reply);
        assert_eq!(reply, original);
    }
}

#[test]
fn catalog_preserves_tool_results_and_other_non_catalog_replies() {
    for original in [
        json!({"jsonrpc":"2.0","id":1,"result":{"content":[{"type":"text","text":"Inbox is empty"}],"isError":false}}),
        json!({"jsonrpc":"2.0","id":2,"error":{"code":-32000,"message":"Refused"}}),
        json!({"jsonrpc":"2.0","id":3,"result":{"capabilities":{},"serverInfo":{"name":"relay","version":"1"}}}),
        json!({"jsonrpc":"2.0","id":4,"result":{}}),
        json!(null),
    ] {
        let mut reply = original.clone();
        catalog(&mut reply);
        assert_eq!(
            reply, original,
            "catalog must not add fields to other replies"
        );
    }
}

#[test]
fn model_only_native_catalog_preserves_other_ui_metadata_and_tools() {
    let mut reply = json!({"result":{"tools":[{"name":"send_relay_message","_meta":{"other":true,"ui":{"resourceUri":"ui://fixture","visibility":["app"]}}},{"name":"get_shared_session","_meta":{"ui":{"visibility":["app"]}}}]}});
    catalog(&mut reply);
    assert_eq!(
        reply["result"]["tools"][0]["_meta"]["ui"]["visibility"],
        json!(["model"])
    );
    assert_eq!(
        reply["result"]["tools"][0]["_meta"]["ui"]["resourceUri"],
        "ui://fixture"
    );
    assert_eq!(
        reply["result"]["tools"][1]["_meta"]["ui"]["visibility"],
        json!(["app"])
    );
}
