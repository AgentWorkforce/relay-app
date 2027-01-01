use super::*;

#[test]
fn first_send_after_validated_rotation_queues_once_on_the_same_connection() {
    let (transport, host, registry) = setup();
    let peer = peer(10);
    init(&transport, peer);
    let now = Instant::now();
    let old_connection = Connection::new();
    let old = registry
        .issue(
            old_connection.clone(),
            Call {
                native_tool: "native__send_relay_message".into(),
                arguments: json!({"to":"peer","text":"synthetic old"}),
                scope: scope(),
            },
            now,
        )
        .unwrap();
    let request = send(2, json!({"to":"peer","text":"synthetic current"}));
    let admission = transport.reserve_call(peer, &request, now).unwrap();
    assert!(registry.rotate_provider(Some(&admission.guard())));
    host.scope
        .lock()
        .unwrap()
        .as_mut()
        .unwrap()
        .provider_account = "rotated-login".into();
    let body = serde_json::to_vec(&json!({"binding":{},"request":request})).unwrap();
    let reply = transport
        .handle_reserved(peer, &body, now, admission)
        .unwrap()
        .unwrap();
    assert_eq!(
        reply["result"]["structuredContent"]["agent_relay_native_call"]["state"],
        "pending"
    );
    assert_eq!(host.pending.lock().unwrap().len(), 1);
    assert!(registry
        .take_for_verification(&old.digest, old_connection, &scope(), now)
        .is_err());
    assert!(transport.reserve_call(peer, &request, now).is_err());
    assert_eq!(host.pending.lock().unwrap().len(), 1);
    // The helper is still initialized; a distinct request needs no restart.
    assert!(transport
        .reserve_call(peer, &send(3, json!({"to":"peer","text":"next"})), now)
        .is_ok());
}

#[test]
fn invalidation_during_profile_keeps_the_reserved_send_refused() {
    let (transport, host, registry) = setup();
    let peer = peer(10);
    init(&transport, peer);
    let now = Instant::now();
    let request = send(2, json!({"to":"peer","text":"synthetic"}));
    let admission = transport.reserve_call(peer, &request, now).unwrap();
    registry.invalidate();
    assert!(!registry.rotate_provider(Some(&admission.guard())));
    let body = serde_json::to_vec(&json!({"binding":{},"request":request})).unwrap();
    let reply = transport
        .handle_reserved(peer, &body, now, admission)
        .unwrap()
        .unwrap();
    assert_eq!(reply["error"]["code"], -32000);
    assert!(host.pending.lock().unwrap().is_empty());
}
