use super::relay::{Action, Call, CallError, Relay};
use super::*;
use std::cell::RefCell;

/// Records what reaches the core and gives one answer to all of it.
struct Fake {
    calls: RefCell<Vec<Call>>,
    answer: Result<Value, CallError>,
}

impl Fake {
    fn new(answer: Result<Value, CallError>) -> Self {
        Self {
            calls: RefCell::default(),
            answer,
        }
    }
}

impl Relay for Fake {
    fn call(&self, call: &Call) -> Result<Value, CallError> {
        self.calls.borrow_mut().push(call.clone());
        self.answer.clone()
    }
}

fn run(input: &str, relay: &Fake) -> Vec<Value> {
    let mut output = Vec::new();
    serve(input.as_bytes(), &mut output, relay).unwrap();
    String::from_utf8(output)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn use_tool(name: &str, arguments: Value, relay: &Fake) -> Value {
    let request = json!({"jsonrpc": "2.0", "id": 7, "method": "tools/call",
        "params": {"name": name, "arguments": arguments}});
    let replies = run(&format!("{request}\n"), relay);
    assert_eq!(replies.len(), 1);
    assert_eq!(replies[0]["id"], 7);
    replies[0]["result"].clone()
}

fn text(result: &Value) -> &str {
    result["content"][0]["text"].as_str().unwrap()
}

#[test]
fn asides_handshake_lists_the_tools() {
    let relay = Fake::new(Ok(json!({})));
    let replies = run(
        concat!(
            r#"{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"aside-browser","version":"1"}}}"#,
            "\n",
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":"p","method":"ping"}"#,
            "\n",
        ),
        &relay,
    );
    assert_eq!(replies.len(), 3);
    assert_eq!(replies[0]["result"]["protocolVersion"], "2025-11-25");
    assert_eq!(replies[0]["result"]["serverInfo"]["name"], "agent-relay");
    assert_eq!(replies[2], json!({"jsonrpc":"2.0","id":"p","result":{}}));
    let tools = replies[1]["result"]["tools"].as_array().unwrap();
    let names: Vec<_> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(
        names,
        [
            "send_relay_message",
            "post_relay_channel",
            "list_relay_agents",
            "whoami"
        ]
    );
    for tool in tools {
        let schema = &tool["inputSchema"];
        assert_eq!(schema["required"][0], "session_id", "{tool}");
        assert_eq!(schema["additionalProperties"], false);
        let session = schema["properties"]["session_id"]["description"]
            .as_str()
            .unwrap();
        assert!(session.contains("current Aside session ID") && session.contains("verifies"));
    }
    assert!(relay.calls.borrow().is_empty());
}

#[test]
fn an_unknown_protocol_gets_the_newest_one() {
    let result = initialize(&json!({"protocolVersion": "2099-01-01"}));
    assert_eq!(result["protocolVersion"], "2025-11-25");
    let result = initialize(&json!({"protocolVersion": "2025-06-18"}));
    assert_eq!(result["protocolVersion"], "2025-06-18");
}

#[test]
fn bad_messages_are_answered_and_the_server_goes_on() {
    let relay = Fake::new(Ok(json!({})));
    let replies = run(
        concat!(
            "not json\n",
            "[]\n",
            r#"{"jsonrpc":"2.0","id":1,"method":"resources/list"}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"shell"}}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":null,"method":"ping"}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":3,"result":{}}"#,
            "\n",
            r#"{"jsonrpc":"2.0","id":4,"method":"ping"}"#,
            "\n",
        ),
        &relay,
    );
    let codes: Vec<_> = replies
        .iter()
        .map(|r| r["error"]["code"].as_i64())
        .collect();
    assert_eq!(
        codes,
        [
            Some(-32700),
            Some(-32600),
            Some(-32601),
            Some(-32602),
            Some(-32600),
            None
        ]
    );
    assert_eq!(replies[5]["id"], 4);
}

#[test]
fn a_call_carries_the_claimed_session_and_the_cores_answer() {
    let relay = Fake::new(Ok(json!({"message_id": "m1"})));
    let result = use_tool(
        "send_relay_message",
        json!({"session_id": " s-1 ", "to": "release-bot", "text": " hi\n"}),
        &relay,
    );
    assert_eq!(result["isError"], false);
    assert_eq!(text(&result), r#"{"message_id":"m1"}"#);
    let calls = relay.calls.borrow();
    assert_eq!(calls[0].action, Action::Direct);
    assert_eq!(calls[0].session_id, "s-1");
    assert_eq!(calls[0].fields["to"], "release-bot");
    assert_eq!(calls[0].fields["text"], " hi\n");
    assert!(!calls[0].fields.contains_key("reply_to"));
}

#[test]
fn a_call_that_is_not_complete_never_reaches_the_core() {
    let relay = Fake::new(Ok(json!({})));
    for (tool, arguments, expected) in [
        (
            "send_relay_message",
            json!({"to": "a", "text": "hi"}),
            "session_id must be text",
        ),
        ("whoami", Value::Null, "session_id must be text"),
        (
            "whoami",
            json!({"session_id": "two words"}),
            "not an Aside session ID",
        ),
        (
            "send_relay_message",
            json!({"session_id": "s", "to": "a", "text": "  "}),
            "text must be text",
        ),
        (
            "send_relay_message",
            json!({"session_id": "s", "to": "a\nb", "text": "hi"}),
            "to is not valid",
        ),
        (
            "send_relay_message",
            json!({"session_id": "s", "to": "a", "text": "hi", "from": "b"}),
            "does not take \"from\"",
        ),
        ("post_relay_channel", json!([]), "must be an object"),
    ] {
        let result = use_tool(tool, arguments, &relay);
        assert_eq!(result["isError"], true);
        assert!(text(&result).contains(expected), "{result}");
    }
    assert!(relay.calls.borrow().is_empty());
}

#[test]
fn every_failure_is_a_tool_error_that_says_what_happened() {
    let arguments = json!({"session_id": "s", "channel": "ops", "text": "hi"});
    for (failure, expected) in [
        (CallError::Unreachable, "cannot be reached"),
        (CallError::Unknown { sends: true }, "do not send it again"),
        (
            CallError::Refused {
                code: "not_a_relay_session".into(),
                message: "Not on the relay.".into(),
            },
            "turn on Receive messages for this chat",
        ),
    ] {
        let result = use_tool(
            "post_relay_channel",
            arguments.clone(),
            &Fake::new(Err(failure)),
        );
        assert_eq!(result["isError"], true);
        assert!(text(&result).contains(expected), "{result}");
    }
}

#[test]
fn only_known_options_are_accepted() {
    let words = |text: &str| text.split(' ').map(String::from).collect::<Vec<_>>();
    assert_eq!(options(&[]), Some((None, false)));
    assert_eq!(
        options(&words("--socket /run/relay.sock --dev")),
        Some((Some("/run/relay.sock".into()), true))
    );
    assert_eq!(options(&words("--socket")), None);
    assert_eq!(options(&words("--as release-bot")), None);
}

#[test]
fn the_entry_for_aside_starts_this_command() {
    let entry = server_entry(Path::new("/opt/agent-relay-probe"), None);
    assert_eq!(
        entry,
        json!({"enabled": true, "transport": "stdio", "command": "/opt/agent-relay-probe",
               "args": ["aside-mcp"], "env": {}})
    );
    let entry = server_entry(Path::new("/opt/probe"), Some(Path::new("/run/relay.sock")));
    let arguments: Vec<String> = serde_json::from_value(entry["args"].clone()).unwrap();
    assert_eq!(arguments[0], SUBCOMMAND);
    assert_eq!(
        options(&arguments[1..]),
        Some((Some(PathBuf::from("/run/relay.sock")), false))
    );
}
