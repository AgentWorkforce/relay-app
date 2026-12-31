//! The Claude Code PreToolUse hook binary against a synthetic session socket:
//! Claude's stdin in, `updatedInput` out. No core, broker or Claude runs.
#![cfg(unix)]

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixListener;
use std::process::{Command, Output, Stdio};

fn hook_input() -> Value {
    json!({
        "session_id": "0c6b1f0e-2f2a-4b7e-9d3c-5a1e8f7b6c4d",
        "hook_event_name": "PreToolUse",
        "tool_name": "mcp__agent-relay__send_message",
        "tool_use_id": "toolu_01ABC",
        "tool_input": {"to": "alice", "text": "hi", "_agent_relay_attestation": "forged"},
    })
}

/// Runs the hook against a socket that answers one request with `status`
/// and `reply`, returning the hook's output and the request body it sent.
fn run(status: u16, reply: Value) -> (Output, Value) {
    run_with_input(status, reply, &hook_input())
}

fn run_with_input(status: u16, reply: Value, input: &Value) -> (Output, Value) {
    let root = tempfile::tempdir().unwrap();
    let socket = root.path().join("relay.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        assert_eq!(line.trim_end(), "POST /claude/attestation HTTP/1.1");
        let mut length = 0;
        loop {
            line.clear();
            reader.read_line(&mut line).unwrap();
            if line.trim_end().is_empty() {
                break;
            }
            if let Some((name, value)) = line.split_once(':') {
                if name.eq_ignore_ascii_case("content-length") {
                    length = value.trim().parse().unwrap();
                }
            }
        }
        let mut body = vec![0; length];
        reader.read_exact(&mut body).unwrap();
        let payload = reply.to_string();
        write!(
            stream,
            "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
            payload.len()
        )
        .unwrap();
        serde_json::from_slice::<Value>(&body).unwrap()
    });
    let output = invoke(&socket, input);
    (output, server.join().unwrap())
}

fn invoke(socket: &std::path::Path, input: &Value) -> Output {
    invoke_as(socket, input, &[], &[])
}

/// The hook with `extra` arguments before `--socket` and `env` set; the test
/// runner's own Claude Code remote-session markers and Claude login are never
/// inherited: `CLAUDE_CONFIG_DIR` is an empty folder beside the socket unless
/// `env` names one.
fn invoke_as(
    socket: &std::path::Path,
    input: &Value,
    extra: &[&str],
    env: &[(&str, &str)],
) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_agent-relay-desktop-probe"));
    command
        .arg("claude-attestation-hook")
        .args(extra)
        .arg("--socket")
        .arg(socket)
        .env_remove("CLAUDE_CODE_REMOTE")
        .env_remove("CLAUDE_CODE_REMOTE_SESSION_ID")
        .env(
            "CLAUDE_CONFIG_DIR",
            socket.parent().unwrap().join("no-claude-login"),
        )
        .envs(env.iter().copied());
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.to_string().as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn a_signed_call_replaces_the_arguments_with_the_proof_added() {
    let (output, sent) = run(200, json!({"ok": true, "data": {"attestation": "h.p.s"}}));
    assert!(output.status.success());
    assert_eq!(
        sent,
        json!({
            "session_id": "0c6b1f0e-2f2a-4b7e-9d3c-5a1e8f7b6c4d",
            "tool_name": "mcp__agent-relay__send_message",
            "tool_use_id": "toolu_01ABC",
        })
    );
    let printed: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        printed,
        json!({"hookSpecificOutput": {
            "hookEventName": "PreToolUse",
            "updatedInput": {"to": "alice", "text": "hi", "_agent_relay_attestation": "h.p.s"},
        }})
    );
}

#[test]
fn a_pending_async_handoff_leaves_the_call_unchanged_at_once() {
    // The core answers before Cloud has the proof and hands it off in the
    // background; the hook neither waits nor rewrites the call.
    let pending = json!({"ok": true, "data": {
        "attestation": null, "native_join": false, "handoff": true, "pending": true,
    }});
    let started = std::time::Instant::now();
    let (output, sent) = run(200, pending);
    assert!(output.status.success(), "{output:?}");
    assert!(output.stdout.is_empty());
    assert!(output.stderr.is_empty());
    assert!(started.elapsed() < std::time::Duration::from_secs(3));
    assert_eq!(sent["tool_use_id"], "toolu_01ABC");
}

#[test]
fn a_pending_join_is_denied_because_a_join_waits_for_its_proof() {
    let mut input = hook_input();
    input["tool_name"] = json!("mcp__agent-relay__join_relay");
    input["tool_input"] = json!({"registration": {"name": "claude-assistant"}});
    for native_join in [false, true] {
        let (output, _) = run_with_input(
            200,
            json!({"ok": true, "data": {
                "attestation": null, "native_join": native_join, "handoff": true, "pending": true,
            }}),
            &input,
        );
        assert!(output.status.success());
        let printed: Value = serde_json::from_slice(&output.stdout).unwrap();
        let decision = &printed["hookSpecificOutput"];
        assert_eq!(decision["permissionDecision"], "deny", "native_join {native_join}");
        assert!(decision.get("updatedInput").is_none());
    }
}

#[test]
fn a_refusal_prints_nothing_and_exits_cleanly() {
    let (output, _) = run(
        403,
        json!({"ok": false, "error": {"code": "not_a_relay_session", "message": "x"}}),
    );
    assert!(output.status.success());
    assert!(output.stdout.is_empty());
}

#[test]
fn an_unreachable_core_prints_nothing_and_exits_cleanly() {
    let root = tempfile::tempdir().unwrap();
    let output = invoke(&root.path().join("missing.sock"), &hook_input());
    assert!(output.status.success(), "{output:?}");
    assert!(output.stdout.is_empty());
    assert!(output.stderr.is_empty());
}

#[test]
fn handoff_retry_guidance_requires_both_status_and_error_code() {
    for (tool, fallback) in [
        ("join_relay", Some("retry this join")),
        ("send_message", None),
    ] {
        let mut input = hook_input();
        input["tool_name"] = json!(format!("mcp__agent-relay__{tool}"));
        for (status, code, expected_reason) in [
            (503, "handoff_failed", Some("retry this tool call")),
            (503, "registration_required", fallback),
            (403, "handoff_failed", fallback),
        ] {
            let (output, _) = run_with_input(
                status,
                json!({"ok": false, "error": {"code": code}}),
                &input,
            );
            assert!(output.status.success());
            if let Some(expected) = expected_reason {
                let printed: Value = serde_json::from_slice(&output.stdout).unwrap();
                let decision = &printed["hookSpecificOutput"];
                assert_eq!(decision["permissionDecision"], "deny");
                assert!(decision.get("updatedInput").is_none());
                let reason = decision["permissionDecisionReason"].as_str().unwrap();
                assert!(
                    reason.contains(expected),
                    "{tool} {status} {code}: {reason}"
                );
            } else {
                assert!(output.stdout.is_empty(), "{tool} {status} {code}");
            }
        }
    }
}

#[test]
fn a_lasting_handoff_refusal_names_its_cause_and_says_not_to_retry() {
    let cause = "Sign in to Agent Relay again, then retry.";
    let (output, _) = run(
        409,
        json!({"ok": false, "error": {"code": "handoff_refused", "message": cause}}),
    );
    assert!(output.status.success());
    let printed: Value = serde_json::from_slice(&output.stdout).unwrap();
    let decision = &printed["hookSpecificOutput"];
    assert_eq!(decision["permissionDecision"], "deny");
    assert!(decision.get("updatedInput").is_none());
    let reason = decision["permissionDecisionReason"].as_str().unwrap();
    assert!(reason.starts_with(cause), "{reason}");
    assert!(reason.contains("Do not retry this tool call"), "{reason}");

    // Only the core's 409 carries a cause the hook repeats.
    let (output, _) = run(
        503,
        json!({"ok": false, "error": {"code": "handoff_refused", "message": cause}}),
    );
    assert!(output.status.success());
    assert!(output.stdout.is_empty());
}

#[test]
fn stale_desktop_identity_denies_the_call_without_a_proof() {
    let (output, _) = run(
        409,
        json!({"ok": false, "error": {"code": "claude_identity_stale"}}),
    );
    assert!(output.status.success());
    let printed: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(printed["hookSpecificOutput"]["permissionDecision"], "deny");
    assert!(printed["hookSpecificOutput"].get("updatedInput").is_none());
}

#[test]
fn cloud_connector_actor_calls_are_denied_and_identity_free_tools_stay_allowed() {
    let root = tempfile::tempdir().unwrap();
    let missing = root.path().join("missing.sock");

    for (full, local) in [
        (
            "mcp__claude_ai_Agent_Relay__join_relay",
            "mcp__agent-relay__join_relay",
        ),
        (
            "mcp__plugin_agent-relay_agent-relay-sessions__send_relay_message",
            "mcp__agent-relay__send_relay_message",
        ),
    ] {
        let mut input = hook_input();
        input["tool_name"] = json!(full);
        let output = invoke(&missing, &input);
        assert!(output.status.success(), "{full}: {output:?}");
        let printed: Value = serde_json::from_slice(&output.stdout).unwrap();
        let decision = &printed["hookSpecificOutput"];
        assert_eq!(decision["permissionDecision"], "deny", "{full}");
        assert!(decision.get("updatedInput").is_none(), "{full}");
        let reason = decision["permissionDecisionReason"].as_str().unwrap();
        assert!(reason.contains(local), "{full}: {reason}");
    }

    let mut allowed = hook_input();
    allowed["tool_name"] = json!("mcp__claude_ai_Agent_Relay__open_shared_sessions");
    let output = invoke(&missing, &allowed);
    assert!(output.status.success(), "{output:?}");
    assert!(output.stdout.is_empty());
}

fn denial_reason(output: &Output) -> String {
    assert!(output.status.success(), "{output:?}");
    let printed: Value = serde_json::from_slice(&output.stdout).unwrap();
    let decision = &printed["hookSpecificOutput"];
    assert_eq!(decision["permissionDecision"], "deny", "{printed}");
    assert!(decision.get("updatedInput").is_none());
    decision["permissionDecisionReason"]
        .as_str()
        .unwrap()
        .to_string()
}

#[test]
fn a_profile_builds_hook_redirects_cloud_connector_calls_to_its_own_server() {
    let root = tempfile::tempdir().unwrap();
    let missing = root.path().join("missing.sock");
    for (full, local) in [
        (
            "mcp__claude_ai_Agent_Relay__join_relay",
            "mcp__agent-relay-devaws__join_relay",
        ),
        (
            "mcp__plugin_agent-relay_agent-relay-sessions__send_relay_message",
            "mcp__agent-relay-devaws__send_relay_message",
        ),
    ] {
        let mut input = hook_input();
        input["tool_name"] = json!(full);
        let output = invoke_as(&missing, &input, &["--server", "agent-relay-devaws"], &[]);
        let reason = denial_reason(&output);
        assert!(reason.contains(local), "{full}: {reason}");
        assert!(!reason.contains("mcp__agent-relay__"), "{full}: {reason}");
    }
    // A server name that is not Agent Relay's or a profile build's is never
    // repeated to the model: the redirect names Agent Relay's own.
    let mut input = hook_input();
    input["tool_name"] = json!("mcp__claude_ai_Agent_Relay__join_relay");
    let output = invoke_as(&missing, &input, &["--server", "Evil Server"], &[]);
    let reason = denial_reason(&output);
    assert!(reason.contains("mcp__agent-relay__join_relay"), "{reason}");
    assert!(!reason.contains("Evil"), "{reason}");
}

#[test]
fn remote_sessions_keep_their_web_plugin_tools() {
    let root = tempfile::tempdir().unwrap();
    let missing = root.path().join("missing.sock");
    let mut input = hook_input();
    input["tool_name"] = json!("mcp__plugin_agent-relay_agent-relay-sessions__join_relay");
    for env in [
        // Named only by its session id: still Claude Code on the web.
        &[("CLAUDE_CODE_REMOTE_SESSION_ID", "cse_01ABCdef")][..],
        &[("CLAUDE_CODE_REMOTE", "true")][..],
        &[
            ("CLAUDE_CODE_REMOTE", "true"),
            ("CLAUDE_CODE_REMOTE_SESSION_ID", "cse_01ABCdef"),
        ][..],
    ] {
        let output = invoke_as(&missing, &input, &[], env);
        assert!(output.status.success(), "{env:?}: {output:?}");
        assert!(output.stdout.is_empty(), "{env:?}: {output:?}");
    }
    // Empty or switched-off markers are a local session.
    for env in [
        &[("CLAUDE_CODE_REMOTE_SESSION_ID", " ")][..],
        &[("CLAUDE_CODE_REMOTE", "false")][..],
        &[("CLAUDE_CODE_REMOTE", "")][..],
    ] {
        let output = invoke_as(&missing, &input, &[], env);
        let reason = denial_reason(&output);
        assert!(reason.contains("mcp__agent-relay__join_relay"), "{env:?}: {reason}");
    }
}

#[test]
fn stock_and_profile_hooks_in_one_login_give_the_same_redirect() {
    let root = tempfile::tempdir().unwrap();
    let missing = root.path().join("missing.sock");
    let login = root.path().join("claude");
    std::fs::create_dir(&login).unwrap();
    let stock = "'/Apps/Agent Relay.app/probe' claude-attestation-hook";
    let profile = "'/Apps/Agent Relay Site.app/probe' claude-attestation-hook --server agent-relay-devaws --socket '/Users/me/Library/Application Support/com.agentrelay.desktop.devaws/run/relay.sock'";
    let settings = |commands: &[&str]| {
        let groups: Vec<Value> = commands
            .iter()
            .map(|command| json!({"matcher": "x", "hooks": [{"type": "command", "command": command, "timeout": 5}]}))
            .collect();
        std::fs::write(
            login.join("settings.json"),
            json!({"hooks": {"PreToolUse": groups}}).to_string(),
        )
        .unwrap();
    };
    let mut input = hook_input();
    input["tool_name"] = json!("mcp__claude_ai_Agent_Relay__join_relay");
    let env = [("CLAUDE_CONFIG_DIR", login.to_str().unwrap())];
    let reasons = || {
        (
            denial_reason(&invoke_as(&missing, &input, &[], &env)),
            denial_reason(&invoke_as(&missing, &input, &["--server", "agent-relay-devaws"], &env)),
        )
    };
    // Installed in either order, both hooks name both local servers, alike.
    for order in [[stock, profile], [profile, stock]] {
        settings(&order);
        let (from_stock, from_profile) = reasons();
        assert_eq!(from_stock, from_profile);
        assert!(from_stock.contains("mcp__agent-relay__join_relay"), "{from_stock}");
        assert!(from_stock.contains("mcp__agent-relay-devaws__join_relay"), "{from_stock}");
    }
    // One build uninstalled: the other names only its own.
    settings(&[stock]);
    let reason = denial_reason(&invoke_as(&missing, &input, &[], &env));
    assert!(reason.contains("mcp__agent-relay__join_relay"), "{reason}");
    assert!(!reason.contains("agent-relay-devaws"), "{reason}");
    settings(&[profile]);
    let reason = denial_reason(&invoke_as(&missing, &input, &["--server", "agent-relay-devaws"], &env));
    assert!(reason.contains("mcp__agent-relay-devaws__join_relay"), "{reason}");
    assert!(!reason.contains("mcp__agent-relay__"), "{reason}");
}
