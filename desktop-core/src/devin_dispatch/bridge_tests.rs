fn cwd() -> &'static str {
    if cfg!(windows) {
        r"C:\relay-proof"
    } else {
        "/tmp"
    }
}
use super::*;
fn request(id: u64, method: &str, params: Value) -> Value {
    json!({"jsonrpc":"2.0","id":id,"method":method,"params":params})
}
fn to_child(out: &[Effect]) -> Value {
    out.iter()
        .find_map(|e| {
            if let Effect::Child(v) = e {
                Some(v.clone())
            } else {
                None
            }
        })
        .unwrap()
}
fn done(f: &Value, result: Value) -> Value {
    json!({"jsonrpc":"2.0","id":f["id"],"result":result})
}
fn ready() -> Bridge {
    let mut b = Bridge::default();
    let f = to_child(
        &b.frontend(&request(
            1,
            "initialize",
            json!({"protocolVersion":2,"info":{"name":"native"}}),
        ))
        .unwrap(),
    );
    b.child(&done(
        &f,
        json!({"protocolVersion":1,"agentInfo":{"name":"Devin"},"agentCapabilities":{}}),
    ))
    .unwrap();
    b
}
fn new(b: &mut Bridge) -> Value {
    to_child(
        &b.frontend(&request(
            2,
            "session/new",
            json!({"cwd":cwd(),"mcpServers":[]}),
        ))
        .unwrap(),
    )
}
fn live() -> Bridge {
    let mut b = ready();
    let f = new(&mut b);
    b.child(&done(&f,json!({"sessionId":"native-test","modes":{"currentModeId":"normal","availableModes":[{"id":"normal","name":"Normal"},{"id":"edit","name":"Edit"}]}}))).unwrap();
    b
}
fn reply_has(out: &[Effect], key: &str) -> bool {
    out.iter()
        .any(|e| matches!(e,Effect::Client(f) if f.get(key).is_some()))
}
#[test]
fn initialization_is_correlated_and_does_not_advertise_client_filesystem() {
    let mut b = Bridge::default();
    let f = to_child(
        &b.frontend(&request(1, "initialize", json!({"protocolVersion":2})))
            .unwrap(),
    );
    assert_eq!(
        f["params"]["clientCapabilities"]["fs"]["writeTextFile"],
        false
    );
    assert_eq!(
        b.child(
            &json!({"jsonrpc":"2.0","id":"unmatched","result":{"protocolVersion":1,"agentInfo":{}}})
        ),
        Err(Invalid::Unmatched)
    );
    assert!(reply_has(
        &b.frontend(&request(2, "session/new", json!({"cwd":cwd()})))
            .unwrap(),
        "error"
    ));
    let out = b
        .child(&done(
            &f,
            json!({"protocolVersion":1,"agentInfo":{"name":"Devin"},"agentCapabilities":{}}),
        ))
        .unwrap();
    assert!(matches!(&out[0],Effect::Client(f) if f["id"]==1&&f["result"]["protocolVersion"]==2));
}
#[test]
fn pre_new_notifications_wait_for_the_owned_session_response() {
    let mut b = ready();
    let f = new(&mut b);
    let mode = json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"native-test","update":{"sessionUpdate":"current_mode_update","currentModeId":"normal"}}});
    assert!(b.child(&mode).unwrap().is_empty());
    let out = b
        .child(&done(&f, json!({"sessionId":"native-test"})))
        .unwrap();
    assert!(matches!(&out[0],Effect::Client(f) if f["result"]["sessionId"]=="native-test"));
    assert!(out
        .iter()
        .any(|e| matches!(e,Effect::Client(f) if f["method"]=="session/update")));
    assert!(b.sessions.contains_key("native-test"));
}
#[test]
fn idle_peer_wake_has_visible_foreground_and_only_correlated_receipt() {
    let mut b = live();
    let out = b.relay("native-test", "ticket", "message", "peer").unwrap();
    let work = to_child(&out);
    assert!(out
        .iter()
        .any(|e| matches!(e,Effect::Client(f) if f["params"]["update"]["state"]=="running")));
    assert_eq!(
        b.relay("other", "ticket", "message", "peer"),
        Err(Invalid::Session)
    );
    let out = b
        .child(&done(&work, json!({"stopReason":"end_turn"})))
        .unwrap();
    assert!(out.iter().any(|e| matches!(
        e,
        Effect::Receipt {
            outcome: super::super::session::Delivery::Inserted,
            ..
        }
    )));
}
#[test]
fn invocation_local_resume_validates_configuration_and_replay_cursor() {
    let mut b = live();
    let out = b.relay("native-test", "ticket", "message", "peer").unwrap();
    let work = to_child(&out);
    b.child(&done(&work, json!({"stopReason":"end_turn"})))
        .unwrap();
    let good = json!({"sessionId":"native-test","cwd":cwd(),"mcpServers":[],"replayFrom":{"type":"start"}});
    let out = b
        .frontend(&request(3, "session/resume", good.clone()))
        .unwrap();
    assert!(out.iter().any(|e|matches!(e,Effect::Client(f) if f["params"]["update"]["sessionUpdate"]=="replay_complete")));
    for (key, val) in [
        ("cwd", json!("/other")),
        ("mcpServers", json!([{"name":"new"}])),
        ("replayFrom", json!({"type":"future"})),
    ] {
        let mut bad = good.clone();
        bad[key] = val;
        let out = b.frontend(&request(4, "session/resume", bad)).unwrap();
        assert_eq!(out.len(), 1);
        assert!(reply_has(&out, "error"));
    }
}
#[test]
fn config_mode_is_forwarded_without_changing_permission_policy() {
    let mut b = live();
    let f = to_child(
        &b.frontend(&request(
            3,
            "session/set_config_option",
            json!({"sessionId":"native-test","configId":"mode","type":"id","value":"edit"}),
        ))
        .unwrap(),
    );
    assert_eq!(f["method"], "session/set_mode");
    assert_eq!(f["params"]["modeId"], "edit");
    b.child(&done(&f, json!({}))).unwrap();
    assert_eq!(b.sessions["native-test"].options[0]["currentValue"], "edit");
    assert!(reply_has(&b.frontend(&request(4,"session/set_config_option",json!({"sessionId":"native-test","configId":"mode","type":"id","value":"dangerously-unknown"}))).unwrap(),"error"));
}
#[test]
fn close_cancels_then_awaits_owned_child_exit_before_responding() {
    let mut b = live();
    let work = to_child(&b.relay("native-test", "ticket", "message", "peer").unwrap());
    let out = b
        .frontend(&request(
            3,
            "session/close",
            json!({"sessionId":"native-test"}),
        ))
        .unwrap();
    assert!(out
        .iter()
        .any(|e| matches!(e,Effect::Child(f) if f["method"]=="session/cancel")));
    assert!(!reply_has(&out, "result"));
    assert_eq!(
        b.relay("native-test", "new", "new", "peer"),
        Err(Invalid::Session)
    );
    let out = b
        .child(&done(&work, json!({"stopReason":"cancelled"})))
        .unwrap();
    assert!(out.contains(&Effect::TerminateChild));
    assert!(!reply_has(&out, "result"));
    let out = b.disconnected();
    assert!(matches!(out.last(),Some(Effect::Client(f)) if f["id"]==3&&f["result"]==json!({})));
    assert_eq!(
        b.frontend(&request(4, "session/list", json!({}))),
        Err(Invalid::Closed)
    );
}
#[test]
fn child_eof_fails_setup_and_never_claims_delivery() {
    let mut b = ready();
    let _ = new(&mut b);
    let out = b.disconnected();
    assert!(reply_has(&out, "error"));
    assert!(!out.iter().any(|e| matches!(e, Effect::Receipt { .. })));
}

#[test]
fn native_startup_mcp_extensions_wait_for_initialization_without_granting_authority() {
    let mut b = Bridge::default();
    let f = to_child(
        &b.frontend(&request(1, "initialize", json!({"protocolVersion":2})))
            .unwrap(),
    );
    let event = json!({"jsonrpc":"2.0","method":"_cognition.ai/mcp/serversChanged","params":{"servers":[]}});
    assert!(b.child(&event).unwrap().is_empty());
    let out = b
        .child(&done(
            &f,
            json!({"protocolVersion":1,"agentInfo":{"name":"Devin"}}),
        ))
        .unwrap();
    assert_eq!(out.len(), 2);
    assert!(matches!(&out[0],Effect::Client(f) if f["id"]==1));
    assert_eq!(out[1], Effect::Client(event));
    assert!(!b.can_relay("native-test"));
    assert_eq!(
        b.relay("native-test", "ticket", "message", "text"),
        Err(Invalid::Session)
    );
    let denied = b
        .child(&request(
            9,
            "fs/read_text_file",
            json!({"path":"/not-read"}),
        ))
        .unwrap();
    assert!(matches!(&denied[0],Effect::Child(f) if f["error"]["code"]==-32601));
}

#[test]
fn grouped_config_choices_are_accepted_and_fence_relay_until_reply() {
    let mut b = ready();
    let f = new(&mut b);
    b.child(&done(&f, json!({"sessionId":"native-test","configOptions":[{"id":"model","name":"Model","type":"select","options":[{"group":"provider","name":"Provider","options":[{"value":"model-a","name":"A"}]}]}]}))).unwrap();
    let f = to_child(
        &b.frontend(&request(
            3,
            "session/set_config_option",
            json!({"sessionId":"native-test","configId":"model","type":"id","value":"model-a"}),
        ))
        .unwrap(),
    );
    assert_eq!(f["params"]["value"], "model-a");
    assert!(!b.can_relay("native-test"));
    b.child(&done(&f, json!({}))).unwrap();
    assert!(b.can_relay("native-test"));
}

#[test]
fn idle_stop_blocks_an_already_queued_offer_before_authorization() {
    let mut b = live();
    b.frontend(
        &json!({"jsonrpc":"2.0","method":"session/cancel","params":{"sessionId":"native-test"}}),
    )
    .unwrap();
    assert_eq!(b.relay_state(), Some(("native-test".into(), false)));
    let out = b.relay("native-test", "ticket", "message", "peer").unwrap();
    assert!(!out.iter().any(|effect| matches!(effect, Effect::Child(_))));
}
