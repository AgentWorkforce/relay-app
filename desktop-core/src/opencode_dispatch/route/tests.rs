//! Synthetic OpenCode processes in a fake process table. No installed
//! application, account, network or live chat is used.
use super::*;
use agent_relay_node::relay::process::{FakeProcess, FakeProcesses};

const OPENCODE_PID: i32 = 4200;
const PROBE_PID: i32 = 4300;
const HELPER_PID: i32 = 4301;
const SESSION: &str = "ses_SyntheticChat01";
const OTHER: &str = "ses_SyntheticChat02";

fn uid() -> u32 {
    agent_relay_node::relay::peer::current_uid()
}

fn binding() -> Binding {
    Binding {
        site_url: "https://agentrelay.example".into(),
        workspace_id: "workspace-1".into(),
        account_id: "user-1".into(),
    }
}

struct World {
    _dir: tempfile::TempDir,
    probe: std::path::PathBuf,
    helper_args: Vec<String>,
    table: FakeProcesses,
}

fn process(parent: i32, start: u64, executable: &Path, arguments: Vec<String>) -> FakeProcess {
    FakeProcess {
        parent,
        uid: uid(),
        start,
        executable: Some(executable.to_path_buf()),
        arguments,
        ..Default::default()
    }
}

/// An OpenCode process with this build's helper and ticket command under it.
fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let probe = dir.path().join("agent-relay-probe");
    std::fs::write(&probe, "").unwrap();
    let helper_args = super::super::arguments(&binding(), false, None);
    let table = FakeProcesses::default();
    table.insert(
        OPENCODE_PID,
        process(
            1,
            11,
            Path::new("/opt/homebrew/lib/node_modules/opencode-ai/bin/opencode.exe"),
            vec!["opencode".into()],
        ),
    );
    let with = |args: Vec<String>| [vec!["agent-relay-probe".to_string()], args].concat();
    table.insert(
        PROBE_PID,
        process(
            OPENCODE_PID,
            12,
            &probe,
            with(super::super::ticket_arguments(&helper_args)),
        ),
    );
    table.insert(
        HELPER_PID,
        process(OPENCODE_PID, 13, &probe, with(helper_args.clone())),
    );
    World {
        _dir: dir,
        probe,
        helper_args,
        table,
    }
}

fn target(id: &str) -> Target {
    Target::new(SessionKind::OpenCode, id)
}

fn attribute(
    w: &World,
    session: &str,
    caller: &dyn Fn(i32) -> Option<Target>,
) -> Result<(ProcessInfo, Target), &'static str> {
    attributed(
        &w.table,
        uid(),
        PROBE_PID,
        &w.probe,
        &super::super::ticket_arguments(&w.helper_args),
        session,
        caller,
    )
}

#[test]
fn a_ticket_names_only_the_session_the_relay_attributes_to_the_probe() {
    let w = world();
    let attributes = |pid: i32| (pid == PROBE_PID).then(|| target(SESSION));
    let (holder, found) = attribute(&w, SESSION, &attributes).unwrap();
    assert_eq!(holder.pid, OPENCODE_PID);
    assert_eq!(found, target(SESSION));
    // Another session of the same process, claimed by the plugin's tag, is
    // refused while the relay names this one.
    assert_eq!(
        attribute(&w, OTHER, &attributes),
        Err("opencode_chat_unverified")
    );
    // A process holding several sessions names none.
    assert_eq!(
        attribute(&w, SESSION, &|_| None),
        Err("opencode_chat_unverified")
    );
    // A session of another provider is never an OpenCode chat.
    let claude = |_| Some(Target::new(SessionKind::ClaudeTerminal, SESSION));
    assert_eq!(
        attribute(&w, SESSION, &claude),
        Err("opencode_chat_unverified")
    );
    // Already-open sessions count as OpenCode chats too.
    let open = |_| Some(Target::new(SessionKind::OpenCodeOpen, SESSION));
    assert!(attribute(&w, SESSION, &open).is_ok());
}

#[test]
fn a_ticket_comes_only_from_this_builds_command_directly_under_opencode() {
    let w = world();
    let attributes = |_| Some(target(SESSION));
    // Another program asking under the same OpenCode.
    let other = w._dir.path().join("other");
    std::fs::write(&other, "").unwrap();
    let mut forged = process(OPENCODE_PID, 12, &other, w.table.arguments(PROBE_PID));
    w.table.insert(PROBE_PID, forged.clone());
    assert_eq!(
        attribute(&w, SESSION, &attributes),
        Err("opencode_helper_unverified")
    );
    // This build's probe with other arguments.
    forged.executable = Some(w.probe.clone());
    forged.arguments.push("--dev".into());
    w.table.insert(PROBE_PID, forged.clone());
    assert_eq!(
        attribute(&w, SESSION, &attributes),
        Err("opencode_helper_unverified")
    );
    // The right command, under a shell rather than OpenCode itself.
    forged.arguments.pop();
    forged.parent = 1;
    w.table.insert(PROBE_PID, forged);
    assert_eq!(
        attribute(&w, SESSION, &attributes),
        Err("opencode_chat_unverified")
    );
}

fn call(tool: &str, arguments: Value) -> Value {
    json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":tool,"arguments":arguments}})
}

fn holder(w: &World) -> ProcessInfo {
    w.table.process(OPENCODE_PID).unwrap()
}

fn issue(w: &World, tickets: &Tickets, tool: &str, arguments: &Value) -> String {
    let (_, _, text) = super::arguments(arguments).unwrap();
    tickets
        .issue(
            Ticket {
                holder: holder(w),
                target: target(SESSION),
                tool: tool.into(),
                args: tickets::digest(&text),
                generation: 4,
            },
            Instant::now(),
        )
        .unwrap()
}

#[test]
fn a_redeemed_ticket_names_its_session_in_meta_and_leaves_the_arguments() {
    let w = world();
    let tickets = Tickets::default();
    let arguments = json!({"question":"Ship?","severity":"blocking","idempotency_key":"k"});
    let id = issue(&w, &tickets, "ask_owner_question", &arguments);
    let mut sent = arguments.clone();
    sent[FIELD] = json!(id);
    let mut request = call("ask_owner_question", sent);
    // A helper-supplied session is never believed.
    request["params"]["_meta"] = json!({META: OTHER, "progressToken": 3});
    let redeemed = redeem(&mut request, &holder(&w), &tickets, 4, Instant::now()).unwrap();
    assert_eq!(redeemed, Some(target(SESSION)));
    assert_eq!(request["params"]["arguments"], arguments);
    assert_eq!(
        request["params"]["_meta"],
        json!({META: SESSION, "progressToken": 3})
    );
    // Single use.
    let mut again = call("ask_owner_question", json!({FIELD: id}));
    assert_eq!(
        redeem(&mut again, &holder(&w), &tickets, 4, Instant::now()),
        Err("opencode_ticket_invalid")
    );
}

#[test]
fn a_call_without_a_ticket_goes_out_without_any_session() {
    let w = world();
    let tickets = Tickets::default();
    let mut request = call("list_relay_agents", Value::Null);
    request["params"]["_meta"] = json!({META: SESSION});
    assert_eq!(
        redeem(&mut request, &holder(&w), &tickets, 4, Instant::now()),
        Ok(None)
    );
    assert_eq!(request["params"]["_meta"], json!({}));
    assert_eq!(request["params"]["arguments"], json!({}));
    let mut list = json!({"jsonrpc":"2.0","id":1,"method":"tools/list"});
    let before = list.clone();
    assert_eq!(
        redeem(&mut list, &holder(&w), &tickets, 4, Instant::now()),
        Ok(None)
    );
    assert_eq!(list, before);
}

#[test]
fn a_ticket_for_another_call_process_or_account_is_refused() {
    let w = world();
    let arguments = json!({"to":"peer","text":"hi"});
    let attempt = |tool: &str, sent: Value, holder: ProcessInfo, generation: u64| {
        let tickets = Tickets::default();
        let id = issue(&w, &tickets, "send_relay_message", &arguments);
        let mut sent = sent;
        sent[FIELD] = json!(id);
        let mut request = call(tool, sent);
        let out = redeem(&mut request, &holder, &tickets, generation, Instant::now());
        // A refused call never carries a session.
        assert_eq!(out.is_ok(), request["params"]["_meta"].get(META).is_some());
        out
    };
    let refused = Err("opencode_ticket_invalid");
    assert_eq!(
        attempt("send_relay_message", arguments.clone(), holder(&w), 4),
        Ok(Some(target(SESSION)))
    );
    assert_eq!(
        attempt("post_relay_channel", arguments.clone(), holder(&w), 4),
        refused
    );
    assert_eq!(
        attempt(
            "send_relay_message",
            json!({"to":"peer","text":"changed"}),
            holder(&w),
            4
        ),
        refused
    );
    // A helper under another OpenCode process, or the same pid restarted.
    let mut elsewhere = holder(&w);
    elsewhere.start += 1;
    assert_eq!(
        attempt("send_relay_message", arguments.clone(), elsewhere, 4),
        refused
    );
    assert_eq!(
        attempt("send_relay_message", arguments.clone(), holder(&w), 5),
        refused
    );
    // A guessed or malformed ticket.
    let tickets = Tickets::default();
    for forged in [
        json!("oct_guess"),
        json!(format!("oct_{}", "A".repeat(43))),
        json!(7),
    ] {
        let mut request = call(
            "send_relay_message",
            json!({"to":"peer","text":"hi", FIELD: forged}),
        );
        assert_eq!(
            redeem(&mut request, &holder(&w), &tickets, 4, Instant::now()),
            refused
        );
    }
}

#[test]
fn only_this_builds_helper_under_opencode_has_a_holder() {
    let w = world();
    let found = helper_holder(&w.table, uid(), HELPER_PID, &w.probe, &w.helper_args);
    assert_eq!(found, Some(holder(&w)));
    // The ticket command is not the helper.
    assert_eq!(
        helper_holder(&w.table, uid(), PROBE_PID, &w.probe, &w.helper_args),
        None
    );
    // Another user's helper.
    assert_eq!(
        helper_holder(&w.table, uid() + 1, HELPER_PID, &w.probe, &w.helper_args),
        None
    );
    // A helper whose parent is not OpenCode.
    let mut moved = process(1, 13, &w.probe, w.table.arguments(HELPER_PID));
    w.table.insert(HELPER_PID, moved.clone());
    assert_eq!(
        helper_holder(&w.table, uid(), HELPER_PID, &w.probe, &w.helper_args),
        None
    );
    moved.parent = OPENCODE_PID;
    w.table.insert(HELPER_PID, moved);
    assert!(helper_holder(&w.table, uid(), HELPER_PID, &w.probe, &w.helper_args).is_some());
}

#[test]
fn arguments_are_bounded_and_only_objects() {
    assert_eq!(
        super::arguments(&json!([1])).err(),
        Some("opencode_call_invalid")
    );
    let big = json!({"text": "x".repeat(MAX_ARGS)});
    assert_eq!(super::arguments(&big).err(), Some("opencode_call_invalid"));
    let (args, ticket, text) = super::arguments(&json!({"b":1,"a":2,FIELD:"t"})).unwrap();
    assert_eq!(text, r#"{"a":2,"b":1}"#);
    assert_eq!(ticket, Some(json!("t")));
    assert!(!args.contains_key(FIELD));
    assert!(valid_tool("ask_owner_question") && !valid_tool("a b") && !valid_tool(""));
}
