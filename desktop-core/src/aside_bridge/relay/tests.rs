//! The socket client against a synthetic core.
use super::*;
use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};

fn call(action: Action, fields: Value) -> Call {
    Call {
        action,
        session_id: "yowN_0123-abcdeF".into(),
        fields: fields.as_object().cloned().unwrap(),
    }
}

/// The request's head, and its body as JSON.
fn request(stream: &mut UnixStream) -> (String, Value) {
    // The client writes its request in pieces.
    let (mut text, mut piece) = (String::new(), [0; 1024]);
    loop {
        if let Some((head, body)) = text.split_once("\r\n\r\n") {
            let length: usize = head
                .lines()
                .find_map(|line| line.strip_prefix("Content-Length: "))
                .unwrap()
                .parse()
                .unwrap();
            if body.len() == length {
                let body = serde_json::from_str(body).unwrap_or_default();
                return (head.into(), body);
            }
        }
        let read = stream.read(&mut piece).unwrap();
        assert_ne!(read, 0, "the request ended early");
        text.push_str(std::str::from_utf8(&piece[..read]).unwrap());
    }
}

/// One call to a core that answers with `reply` and closes: the answer and
/// what the core was sent.
fn exchange(call: &Call, reply: String) -> (Result<Value, CallError>, String, Value) {
    let root = tempfile::Builder::new()
        .prefix("ar")
        .tempdir_in("/tmp")
        .unwrap();
    let path = root.path().join("relay.sock");
    let listener = UnixListener::bind(&path).unwrap();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let sent = request(&mut stream);
        stream.write_all(reply.as_bytes()).unwrap();
        sent
    });
    let answer = Socket::new(Some(path), false).call(call);
    let (head, body) = server.join().unwrap();
    (answer, head, body)
}

fn reply(status: u16, body: Value) -> String {
    let body = body.to_string();
    format!(
        "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

fn refusal(status: u16, code: &str) -> String {
    reply(
        status,
        json!({"ok": false, "error": {"code": code, "message": "Why."}}),
    )
}

#[test]
fn every_tool_reaches_its_route_and_names_its_chat() {
    let direct = json!({"to": "alice", "text": "hi"});
    for (call, line, body) in [
        (call(Action::Whoami, json!({})), "GET /whoami", Value::Null),
        (call(Action::Agents, json!({})), "GET /agents", Value::Null),
        (call(Action::Direct, direct.clone()), "POST /send", direct),
        (
            call(
                Action::Direct,
                json!({"to": "@alice", "text": "hi", "reply_to": "m1"}),
            ),
            "POST /send",
            json!({"to": "alice", "text": "hi", "reply_to": "m1"}),
        ),
        (
            call(Action::Direct, json!({"to": "alice@laptop", "text": "hi"})),
            "POST /send",
            json!({"address": "alice@laptop", "text": "hi"}),
        ),
        (
            call(
                Action::Channel,
                json!({"channel": "ops", "text": "hi", "thread_id": "77"}),
            ),
            "POST /send",
            json!({"channel": "ops", "text": "hi", "thread_id": "77"}),
        ),
    ] {
        let (answer, head, sent) =
            exchange(&call, reply(200, json!({"ok": true, "data": {"n": 1}})));
        assert_eq!(answer, Ok(json!({"n": 1})));
        assert!(head.starts_with(&format!("{line} HTTP/1.1\r\n")), "{head}");
        assert!(
            head.to_lowercase()
                .contains("\r\nx-relay-aside-session: yown_0123-abcdef"),
            "{head}"
        );
        assert_eq!(sent, body);
    }
}

#[test]
fn a_refusal_tells_the_chat_what_to_do() {
    let send = call(Action::Direct, json!({"to": "alice", "text": "hi"}));
    for (status, code, expected) in [
        (
            403,
            "not_a_relay_session",
            "Ask the person to turn on Receive messages",
        ),
        (
            403,
            "aside_session_not_verified",
            "this chat's own current Aside session ID",
        ),
        (403, "aside_not_supported", "Why. Do not try again"),
        (429, "rate_limited", "Wait a minute"),
        (
            403,
            "reply_target_not_allowed",
            "No message with that ID was delivered",
        ),
        (
            403,
            "aside_route_not_allowed",
            "(aside_route_not_allowed): Why.",
        ),
        (403, "not_this_user", "(not_this_user): Why."),
        (
            409,
            "reply_target_mismatch",
            "(reply_target_mismatch): Why.",
        ),
    ] {
        let error = exchange(&send, refusal(status, code)).0.unwrap_err();
        let text = error.to_string();
        assert!(text.contains(expected) && text.contains(code), "{text}");
        assert!(text.contains("nothing"), "{text}");
    }
}

#[test]
fn an_unclear_answer_to_a_send_is_not_reported_as_unsent() {
    let send = call(Action::Channel, json!({"channel": "ops", "text": "hi"}));
    for reply in [
        String::new(),
        reply(200, json!({})),
        reply(200, json!({"ok": false})),
        reply(403, json!("no")),
        // Relaycast may have taken the message before the failure.
        refusal(502, "relaycast_error"),
    ] {
        let answer = exchange(&send, reply).0;
        assert_eq!(answer, Err(CallError::Unknown { sends: true }));
    }
    let read = call(Action::Agents, json!({}));
    assert_eq!(
        exchange(&read, refusal(502, "relaycast_error")).0,
        Err(CallError::Refused {
            code: "relaycast_error".into(),
            message: "Why.".into()
        })
    );
}

#[test]
fn no_core_is_unreachable() {
    let root = tempfile::tempdir().unwrap();
    let socket = Socket::new(Some(root.path().join("none.sock")), false);
    let send = call(Action::Direct, json!({"to": "alice", "text": "hi"}));
    assert_eq!(socket.call(&send), Err(CallError::Unreachable));
}
