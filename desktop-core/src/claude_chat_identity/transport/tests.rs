use super::*;
use crate::claude_chat_identity::evidence::{inspect, Expected};
use sha2::{Digest, Sha256};

#[derive(Default)]
struct FakeHost {
    scope: Mutex<Option<Scope>>,
    pending: Mutex<Vec<Pending>>,
    retired: Mutex<Vec<[u8; 32]>>,
}
impl Host for FakeHost {
    fn scope(&self) -> Option<Scope> {
        self.scope.lock().unwrap().clone()
    }
    fn server(&self) -> String {
        "agent-relay-native".into()
    }
    fn pending(&self, pending: Pending) {
        self.pending.lock().unwrap().push(pending);
    }
    fn retired(&self, digest: [u8; 32]) {
        self.retired.lock().unwrap().push(digest);
    }
}

fn scope() -> Scope {
    Scope {
        site: "https://relay.example".into(),
        user: "owner".into(),
        workspace: "workspace".into(),
        generation: 1,
        provider_account: "claude-account".into(),
        provider_generation: 1,
    }
}

fn peer(pid: i32) -> Incarnation {
    Incarnation {
        helper: (pid, 3),
        launcher: Some((pid - 1, 2)),
        runtime: (1000, 1),
    }
}

fn setup() -> (Transport, Arc<FakeHost>, Arc<Registry>) {
    let host = Arc::new(FakeHost::default());
    *host.scope.lock().unwrap() = Some(scope());
    let registry = Arc::new(Registry::default());
    (
        Transport::new(registry.clone(), host.clone()),
        host,
        registry,
    )
}

fn post(t: &Transport, p: Incarnation, request: Value) -> Option<Value> {
    let body = serde_json::to_vec(&json!({"binding":{"x":1},"request":request})).unwrap();
    t.handle(p, &body, Instant::now()).unwrap()
}

fn init(t: &Transport, p: Incarnation) {
    let r = post(
        t,
        p,
        json!({"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"claude-ai","version":"0"}}}),
    )
    .unwrap();
    assert_eq!(r["result"]["protocolVersion"], "2025-06-18");
    assert!(post(
        t,
        p,
        json!({"jsonrpc":"2.0","method":"notifications/initialized"})
    )
    .is_none());
}

fn send(id: i64, arguments: Value) -> Value {
    json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":TOOL,"arguments":arguments}})
}

#[test]
fn lists_exactly_one_send_tool_without_identity_fields() {
    let (t, _, _) = setup();
    let p = peer(10);
    assert_eq!(
        post(&t, p, json!({"jsonrpc":"2.0","id":1,"method":"tools/list"})).unwrap()["error"]
            ["code"],
        -32002
    );
    init(&t, p);
    let r = post(&t, p, json!({"jsonrpc":"2.0","id":1,"method":"tools/list"})).unwrap();
    let tools = r["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0]["name"], TOOL);
    let props = tools[0]["inputSchema"]["properties"].as_object().unwrap();
    let mut keys: Vec<_> = props.keys().cloned().collect();
    keys.sort();
    assert_eq!(keys, ["reply_to", "text", "to"]);
    assert_eq!(tools[0]["inputSchema"]["additionalProperties"], false);
}

#[test]
fn a_call_only_returns_pending_and_queues_the_exact_arguments() {
    let (t, host, registry) = setup();
    let p = peer(10);
    init(&t, p);
    let arguments = json!({"to":"peer","text":"hello"});
    let r = post(&t, p, send(7, arguments.clone())).unwrap();
    assert_eq!(r["id"], 7);
    let native = &r["result"]["structuredContent"]["agent_relay_native_call"];
    assert_eq!(native["v"], 1);
    assert_eq!(native["state"], "pending");
    let receipt = native["receipt"].as_str().unwrap();
    assert!(receipt.len() >= 43);
    let pending = host.pending.lock().unwrap().pop().unwrap();
    assert_eq!(
        pending.native_tool,
        "agent-relay-native__send_relay_message"
    );
    assert_eq!(pending.peer, p);
    let digest: [u8; 32] = Sha256::digest(receipt.as_bytes()).into();
    assert_eq!(pending.digest, digest);
    // The text result never contains the receipt or claims success.
    let text = r["result"]["content"][0]["text"].as_str().unwrap();
    assert!(!text.contains(receipt));
    assert!(text.contains("No action has run"));
    // The verifier gets exactly the queued call back, once.
    let taken = registry
        .take_for_verification(
            &digest,
            pending.connection.clone(),
            &scope(),
            Instant::now(),
        )
        .unwrap();
    assert_eq!(taken.call.arguments, arguments);
    assert!(registry
        .take_for_verification(&digest, pending.connection, &scope(), Instant::now())
        .is_err());
}

#[test]
fn the_pending_result_is_what_the_evidence_parser_recognizes() {
    let (t, host, _) = setup();
    let p = peer(10);
    init(&t, p);
    let arguments = json!({"to":"peer","text":"hello"});
    let r = post(&t, p, send(1, arguments.clone())).unwrap();
    let pending = host.pending.lock().unwrap().pop().unwrap();
    let structured = serde_json::to_string(&r["result"]["structuredContent"]).unwrap();
    let session = "cse_01synthetic";
    let page = json!({"data":[
        {"payload":{"type":"control_request","request_id":"req_1","request":{
            "subtype":"remote_tool_call","name":pending.native_tool,"input":arguments,
            "tool_use_id":"toolu_1","device_call":{"session_id":session},
            "envelope":{"call_id":"call_1","caller":{"kind":"ccr_container"}}}}},
        {"payload":{"type":"control_response","response":{"subtype":"success","request_id":"req_1",
            "response":{"result":{"isError":false,"structuredContent":{"anthropic/remoteToolExecution":{
                "v":1,"outcome":"completed","disposition":"ran","is_error":false,"call_id":"call_1",
                "output":{"mcp_structured_content":structured}}}}}}}}
    ]});
    let witness = inspect(
        &serde_json::to_vec(&page).unwrap(),
        &Expected {
            session,
            native_tool: &pending.native_tool,
            arguments: &arguments,
            receipt_digest: pending.digest,
        },
    )
    .unwrap()
    .unwrap();
    assert_eq!(witness.session, session);
}

#[test]
fn model_supplied_identity_or_unknown_fields_are_refused_before_any_receipt() {
    let (t, host, _) = setup();
    let p = peer(10);
    init(&t, p);
    for arguments in [
        json!({"to":"peer","text":"x","from":"someone-else"}),
        json!({"to":"peer","text":"x","session_id":"cse_other"}),
        json!({"to":"peer","text":"x","agent_relay_native_call":{"receipt":"r"}}),
        json!({"to":"peer","text":"x","address":"desktop:other"}),
        json!({"to":"peer"}),
        json!({"to":"","text":"x"}),
        json!({"to":"peer","text":"x".repeat(MAX_TEXT + 1)}),
        json!({"to":"peer","text":7}),
        json!("to peer"),
    ] {
        let r = post(&t, p, send(2, arguments.clone())).unwrap();
        assert_eq!(r["error"]["code"], -32602, "{arguments}");
    }
    let r = post(
        &t,
        p,
        json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"join_relay","arguments":{}}}),
    )
    .unwrap();
    assert_eq!(r["error"]["code"], -32602);
    // `_meta` carries no authority and changes nothing.
    let r = post(
        &t,
        p,
        json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":TOOL,"arguments":{"to":"peer","text":"x"},"_meta":{"thread":"cse_forged"}}}),
    )
    .unwrap();
    assert_eq!(
        r["result"]["structuredContent"]["agent_relay_native_call"]["state"],
        "pending"
    );
    assert_eq!(host.pending.lock().unwrap().len(), 1);
}

#[test]
fn no_scope_or_uninitialized_sessions_queue_nothing() {
    let (t, host, _) = setup();
    let p = peer(10);
    let r = post(&t, p, send(1, json!({"to":"peer","text":"x"}))).unwrap();
    assert_eq!(r["error"]["code"], -32002);
    init(&t, p);
    *host.scope.lock().unwrap() = None;
    let r = post(&t, p, send(2, json!({"to":"peer","text":"x"}))).unwrap();
    assert_eq!(r["error"]["code"], -32000);
    assert!(host.pending.lock().unwrap().is_empty());
}

#[test]
fn two_threads_share_one_connection_and_get_distinct_receipts() {
    let (t, host, _) = setup();
    let p = peer(10);
    init(&t, p);
    let a = post(&t, p, send(1, json!({"to":"peer","text":"a"}))).unwrap();
    let b = post(&t, p, send(2, json!({"to":"peer","text":"a"}))).unwrap();
    let ra = &a["result"]["structuredContent"]["agent_relay_native_call"]["receipt"];
    let rb = &b["result"]["structuredContent"]["agent_relay_native_call"]["receipt"];
    assert_ne!(ra, rb);
    let pending = host.pending.lock().unwrap();
    assert!(pending[0].connection == pending[1].connection);
    // A duplicate in-flight request id is refused, not re-issued.
    drop(pending);
    let dup = post(&t, p, send(1, json!({"to":"peer","text":"a"}))).unwrap();
    assert_eq!(dup["error"]["code"], -32000);
}

#[test]
fn cancellation_retires_the_queued_call() {
    let (t, host, registry) = setup();
    let p = peer(10);
    init(&t, p);
    post(&t, p, send(5, json!({"to":"peer","text":"x"})));
    let pending = host.pending.lock().unwrap().pop().unwrap();
    assert!(post(
        &t,
        p,
        json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":5}})
    )
    .is_none());
    assert_eq!(host.retired.lock().unwrap().as_slice(), &[pending.digest]);
    assert!(registry
        .take_for_verification(
            &pending.digest,
            pending.connection,
            &scope(),
            Instant::now()
        )
        .is_err());
    // Another connection cannot cancel this one's calls.
    post(&t, p, send(6, json!({"to":"peer","text":"x"})));
    let pending = host.pending.lock().unwrap().pop().unwrap();
    let other = peer(20);
    init(&t, other);
    post(
        &t,
        other,
        json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":6}}),
    );
    assert!(registry
        .take_for_verification(
            &pending.digest,
            pending.connection,
            &scope(),
            Instant::now()
        )
        .is_ok());
}

#[test]
fn cancellation_after_a_verifier_took_the_call_retires_its_taken_fence() {
    let (t, host, registry) = setup();
    let p = peer(10);
    init(&t, p);
    post(&t, p, send(7, json!({"to":"peer","text":"x"})));
    let pending = host.pending.lock().unwrap().pop().unwrap();
    // The verifier consumed the call before reading native evidence.
    let taken = registry
        .take_for_verification(
            &pending.digest,
            pending.connection.clone(),
            &scope(),
            Instant::now(),
        )
        .unwrap();
    assert!(taken.is_current(&scope(), Instant::now()));
    // The native caller cancels while verification is in flight.
    assert!(post(
        &t,
        p,
        json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":7}})
    )
    .is_none());
    assert!(!taken.is_current(&scope(), Instant::now()));
    assert_eq!(host.retired.lock().unwrap().as_slice(), &[pending.digest]);
    // The connection itself stays usable for the other thread's calls.
    let r = post(&t, p, send(8, json!({"to":"peer","text":"y"}))).unwrap();
    assert_eq!(
        r["result"]["structuredContent"]["agent_relay_native_call"]["state"],
        "pending"
    );
    // A repeated cancel for the same id is ignored.
    post(
        &t,
        p,
        json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":7}}),
    );
    assert_eq!(host.retired.lock().unwrap().len(), 1);
}

#[test]
fn close_retires_every_call_and_the_connection_fence() {
    let (t, host, registry) = setup();
    let p = peer(10);
    init(&t, p);
    post(&t, p, send(1, json!({"to":"peer","text":"x"})));
    post(&t, p, send(2, json!({"to":"peer","text":"y"})));
    let body = serde_json::to_vec(&json!({"binding":{},"closed":true})).unwrap();
    assert_eq!(t.handle(p, &body, Instant::now()), Ok(None));
    let pending = std::mem::take(&mut *host.pending.lock().unwrap());
    assert_eq!(host.retired.lock().unwrap().len(), 2);
    for pending in pending {
        assert!(!pending.connection.is_open());
        assert!(registry
            .take_for_verification(
                &pending.digest,
                pending.connection,
                &scope(),
                Instant::now()
            )
            .is_err());
    }
    // A closed helper must initialize again; nothing from before survives.
    let r = post(&t, p, send(3, json!({"to":"peer","text":"x"}))).unwrap();
    assert_eq!(r["error"]["code"], -32002);
}

#[test]
fn dead_incarnations_and_invalidation_retire_work() {
    let (t, host, _) = setup();
    let (a, b) = (peer(10), peer(20));
    init(&t, a);
    init(&t, b);
    post(&t, a, send(1, json!({"to":"peer","text":"x"})));
    post(&t, b, send(1, json!({"to":"peer","text":"x"})));
    t.retain_live(|p| *p == b);
    let pending = host.pending.lock().unwrap();
    assert!(!pending[0].connection.is_open());
    assert!(pending[1].connection.is_open());
    drop(pending);
    t.invalidate();
    assert!(!host.pending.lock().unwrap()[1].connection.is_open());
}

#[test]
fn malformed_envelopes_are_refused() {
    let (t, _, _) = setup();
    let p = peer(10);
    for body in [
        b"not json".to_vec(),
        serde_json::to_vec(&json!({"request":{},"closed":true})).unwrap(),
        serde_json::to_vec(&json!({"request":[{"jsonrpc":"2.0"}]})).unwrap(),
        serde_json::to_vec(&json!({"request":{},"sender":"x"})).unwrap(),
        serde_json::to_vec(&json!({"closed":false})).unwrap(),
        vec![b' '; MAX_BODY + 1],
    ] {
        assert_eq!(
            t.handle(p, &body, Instant::now()),
            Err(Refusal::InvalidEnvelope)
        );
    }
}

#[test]
fn unknown_methods_and_bad_ids_get_protocol_errors() {
    let (t, _, _) = setup();
    let p = peer(10);
    init(&t, p);
    let r = post(
        &t,
        p,
        json!({"jsonrpc":"2.0","id":1,"method":"sampling/createMessage"}),
    )
    .unwrap();
    assert_eq!(r["error"]["code"], -32601);
    let r = post(&t, p, json!({"jsonrpc":"2.0","id":{"x":1},"method":"ping"})).unwrap();
    assert_eq!(r["error"]["code"], -32600);
    let r = post(&t, p, json!({"jsonrpc":"2.0","id":2,"method":"ping"})).unwrap();
    assert_eq!(r["result"], json!({}));
}
