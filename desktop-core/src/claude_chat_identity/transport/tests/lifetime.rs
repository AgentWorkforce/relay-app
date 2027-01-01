use super::*;

#[test]
fn initialization_reclaims_exited_helpers_without_any_tool_call() {
    let (transport, host, _) = setup();
    // Each real initialize/close envelope leaves a tombstone until its helper
    // exits. No tools/call exists to perform the old request-only sweep.
    for number in 0..MAX_CONNECTIONS * 3 {
        let current = peer(100 + number as i32);
        init(&transport, current);
        assert_eq!(transport.connections.lock().unwrap().len(), 1);
        let closed = serde_json::to_vec(&json!({"binding":{},"closed":true})).unwrap();
        assert_eq!(transport.handle(current, &closed, Instant::now()), Ok(None));
        host.dead.lock().unwrap().insert(current);
    }
    let current = peer(1000);
    init(&transport, current);
    assert!(post(
        &transport,
        current,
        json!({"jsonrpc":"2.0","id":1,"method":"tools/list"})
    )
    .unwrap()["result"]["tools"]
        .is_array());
    assert!(host.pending.lock().unwrap().is_empty());
    assert!(host.retired.lock().unwrap().is_empty());
}

#[test]
fn initialization_sweeps_never_forget_a_live_helpers_cancelled_request() {
    let (transport, host, _) = setup();
    let live = peer(10);
    init(&transport, live);
    post(
        &transport,
        live,
        json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":7}}),
    );
    for number in 0..MAX_CONNECTIONS * 2 {
        let other = peer(100 + number as i32);
        init(&transport, other);
        transport.close(other);
        host.dead.lock().unwrap().insert(other);
    }
    init(&transport, live);
    assert_eq!(transport.connections.lock().unwrap().len(), 1);
    assert_eq!(
        post(
            &transport,
            live,
            send(7, json!({"to":"peer","text":"synthetic"}))
        )
        .unwrap()["error"]["code"],
        -32000
    );
    assert!(host.pending.lock().unwrap().is_empty());
}

#[test]
fn a_full_map_of_still_live_closed_helpers_stays_fenced() {
    let (transport, host, _) = setup();
    for number in 0..MAX_CONNECTIONS {
        let current = peer(100 + number as i32);
        init(&transport, current);
        transport.close(current);
    }
    for current in [peer(100), peer(1000)] {
        assert!(matches!(
            transport.initialize(current, &json!(0), &json!({})),
            Err(Refusal::Capacity)
        ));
    }
    assert_eq!(transport.connections.lock().unwrap().len(), MAX_CONNECTIONS);
    assert!(host.pending.lock().unwrap().is_empty());
}
