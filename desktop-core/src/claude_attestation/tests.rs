use super::*;
use ring::signature::{UnparsedPublicKey, ED25519};

const SID: &str = "0c6b1f0e-2f2a-4b7e-9d3c-5a1e8f7b6c4d";
const SOURCE: &str = "6f1d2c3b-4a59-4e8f-9b7a-1c2d3e4f5a6b";

fn key() -> (tempfile::TempDir, Key) {
    let dir = tempfile::tempdir().unwrap();
    let key = Key::load_or_create(&dir.path().join(KEY_FILE)).unwrap();
    (dir, key)
}

fn decode(part: &str) -> Value {
    serde_json::from_slice(&URL_SAFE_NO_PAD.decode(part).unwrap()).unwrap()
}

#[test]
fn the_proof_is_a_compact_eddsa_jws_the_registered_key_verifies() {
    let (_dir, key) = key();
    let registration = key.registration();
    assert_eq!(registration["alg"], "Ed25519");
    assert_eq!(registration["kid"], key.kid());
    let public = URL_SAFE_NO_PAD
        .decode(registration["public_key"].as_str().unwrap())
        .unwrap();
    assert_eq!(public.len(), 32);
    assert_eq!(
        key.kid(),
        URL_SAFE_NO_PAD.encode(&Sha256::digest(&public)[..16])
    );
    assert_eq!(key.kid().len(), 22, "16 bytes, base64url without padding");

    let claims = Claims::new(SID, SOURCE, "toolu_01ABC", "send_message", 1_800_000_000);
    let proof = key.sign(&claims).unwrap();
    let parts: Vec<&str> = proof.split('.').collect();
    assert_eq!(parts.len(), 3);
    assert!(parts.iter().all(|part| !part.contains('=')));
    assert_eq!(
        decode(parts[0]),
        json!({"alg":"EdDSA","kid":key.kid(),"typ":"agent-relay-attest+jws"})
    );
    assert_eq!(
        decode(parts[1]),
        json!({
            "v":1, "kind":"claude", "sid":SID, "src":SOURCE, "tuid":"toolu_01ABC",
            "tool":"send_message", "iat":1_800_000_000u64, "exp":1_800_000_060u64,
        })
    );
    let signature = URL_SAFE_NO_PAD.decode(parts[2]).unwrap();
    let signed = format!("{}.{}", parts[0], parts[1]);
    UnparsedPublicKey::new(&ED25519, &public)
        .verify(signed.as_bytes(), &signature)
        .expect("the registered public key verifies the proof");
    // Any change to the payload breaks the signature.
    let forged = format!(
        "{}.{}",
        parts[0],
        URL_SAFE_NO_PAD.encode(br#"{"v":1,"kind":"claude","sid":"other"}"#)
    );
    assert!(UnparsedPublicKey::new(&ED25519, &public)
        .verify(forged.as_bytes(), &signature)
        .is_err());
}

#[test]
fn one_private_key_per_installation_is_kept_and_reloaded() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app-data").join(KEY_FILE);
    let first = Key::load_or_create(&path).unwrap();
    let again = Key::load_or_create(&path).unwrap();
    assert_eq!(first.kid(), again.kid());
    assert_eq!(first.public_key(), again.public_key());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }
    let other = tempfile::tempdir().unwrap();
    let elsewhere = Key::load_or_create(&other.path().join(KEY_FILE)).unwrap();
    assert_ne!(first.kid(), elsewhere.kid(), "another installation");
}

#[test]
fn an_unreadable_key_is_an_error_and_is_left_in_place() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(KEY_FILE);
    std::fs::write(&path, b"{\"version\":1,\"key\":\"not base64!\"}").unwrap();
    let error = Key::load_or_create(&path).err().unwrap();
    assert_eq!(error, "The Claude attestation key is unreadable.");
    assert_eq!(
        std::fs::read(&path).unwrap(),
        b"{\"version\":1,\"key\":\"not base64!\"}"
    );
    let slot = KeySlot::default();
    assert!(slot.get(dir.path()).is_none());
    std::fs::remove_file(&path).unwrap();
    let loaded = slot.get(dir.path()).expect("retried after a failure");
    assert_eq!(slot.get(dir.path()).unwrap().kid(), loaded.kid());
}

#[test]
fn only_hosted_agent_relay_tools_are_named() {
    assert_eq!(tool("mcp__agent-relay__send_message"), Some("send_message"));
    assert_eq!(
        tool("mcp__plugin_relay_agent-relay__join_relay"),
        Some("join_relay")
    );
    assert_eq!(
        tool("mcp__plugin_my_plugin_agent-relay__list-agents"),
        Some("list-agents")
    );
    for name in [
        "mcp__github__create_issue",
        "mcp__agent-relay-sessions__send_relay_message",
        "mcp__agent-relay__",
        "mcp__plugin__agent-relay__send",
        "mcp__agent-relay__send message",
        "agent-relay__send_message",
        "Bash",
    ] {
        assert_eq!(tool(name), None, "{name}");
    }
}

#[test]
fn tool_use_ids_are_bounded_printable_ascii() {
    assert!(valid_tool_use_id("toolu_01ABCdef"));
    assert!(!valid_tool_use_id(""));
    assert!(!valid_tool_use_id("toolu with space"));
    assert!(!valid_tool_use_id("toolu\n"));
    assert!(!valid_tool_use_id(&"a".repeat(TOOL_USE_ID_MAX + 1)));
}

fn pre_tool_use(input: Value) -> Value {
    json!({
        "session_id": SID,
        "transcript_path": "/tmp/t.jsonl",
        "cwd": "/tmp",
        "permission_mode": "default",
        "hook_event_name": "PreToolUse",
        "tool_name": "mcp__agent-relay__send_message",
        "tool_use_id": "toolu_01ABC",
        "tool_input": input,
    })
}

#[test]
fn the_hook_sends_only_the_call_identity_and_overwrites_a_forged_proof() {
    let input = pre_tool_use(json!({
        "to": "alice", "text": "hi", "nested": {"keep": [1, 2]},
        FIELD: "forged.by.model",
    }));
    let mut sent = None;
    let output = hook::output(&input, |body| {
        sent = Some(serde_json::from_slice::<Value>(body).unwrap());
        Some(br#"{"ok":true,"data":{"attestation":"h.p.s"}}"#.to_vec())
    })
    .unwrap();
    assert_eq!(
        sent.unwrap(),
        json!({"session_id":SID, "tool_name":"mcp__agent-relay__send_message", "tool_use_id":"toolu_01ABC"})
    );
    assert_eq!(
        output,
        json!({"hookSpecificOutput":{
            "hookEventName":"PreToolUse",
            "updatedInput":{"to":"alice","text":"hi","nested":{"keep":[1,2]},FIELD:"h.p.s"},
        }})
    );
    assert!(output["hookSpecificOutput"]
        .get("permissionDecision")
        .is_none());
}

#[test]
fn a_named_join_is_applied_locally_before_hosted_arguments_are_rewritten() {
    let mut input = pre_tool_use(json!({"name":"claude-assistant", "description":"My chat"}));
    input["tool_name"] = json!("mcp__agent-relay__join_relay");
    let output = hook::output(&input, |body| {
        let request: Value = serde_json::from_slice(body).unwrap();
        assert_eq!(request["registration"], json!({"name":"claude-assistant", "description":"My chat"}));
        Some(br#"{"ok":true,"data":{"attestation":"h.p.s","native_join":true}}"#.to_vec())
    }).unwrap();
    let arguments = &output["hookSpecificOutput"]["updatedInput"];
    assert_eq!(arguments, &json!({FIELD:"h.p.s"}));

    // A proof alone does not confirm that this name is the local identity.
    let output = hook::output(&input, |_| Some(br#"{"ok":true,"data":{"attestation":"h.p.s"}}"#.to_vec())).unwrap();
    assert_eq!(output["hookSpecificOutput"]["permissionDecision"], "deny");
    assert!(output["hookSpecificOutput"].get("updatedInput").is_none());
    input["tool_input"] = json!({"desktop_address":"claude@desktop", "name":"must-not-register"});
    let request = hook_request(&input).unwrap();
    assert_eq!(request["desktop_address"], "claude@desktop");
    assert!(request.get("registration").is_none());
    input["tool_input"] = json!({});
    assert!(hook_request(&input).unwrap().get("registration").is_none());
}

#[test]
fn an_unnamed_unregistered_join_explains_the_local_registration_step() {
    let mut input = pre_tool_use(json!({}));
    input["tool_name"] = json!("mcp__agent-relay__join_relay");
    let output = hook::output(&input, |_| Some(br#"{"ok":false,"error":{"code":"not_a_relay_session"}}"#.to_vec())).unwrap();
    assert_eq!(output["hookSpecificOutput"]["permissionDecision"], "deny");
    assert!(output["hookSpecificOutput"]["permissionDecisionReason"].as_str().unwrap().contains("call join_relay with that name"));
    assert!(output["hookSpecificOutput"].get("updatedInput").is_none());
}

#[test]
fn the_hook_is_silent_without_a_proof() {
    let input = pre_tool_use(json!({"text":"hi"}));
    // The core is unreachable or refuses (an unregistered chat, say).
    assert!(hook::output(&input, |_| None).is_none());
    for body in [
        &br#"{"ok":false,"error":{"code":"not_registered"}}"#[..],
        br#"{"ok":true,"data":{}}"#,
        br#"{"ok":true,"data":{"attestation":7}}"#,
        b"not json",
    ] {
        assert!(hook::output(&input, |_| Some(body.to_vec())).is_none());
    }
    // Not a PreToolUse call with object arguments: the core is not asked.
    for input in [
        json!({"hook_event_name":"PostToolUse","session_id":SID,"tool_name":"mcp__agent-relay__x","tool_use_id":"t","tool_input":{}}),
        pre_tool_use(json!("text")),
        json!({"hook_event_name":"PreToolUse","tool_name":"mcp__agent-relay__x","tool_use_id":"t","tool_input":{}}),
    ] {
        let output = hook::output(&input, |_| panic!("the core is not asked"));
        assert!(output.is_none());
    }
}

#[test]
fn a_named_join_gives_a_quoted_local_command_without_running_it() {
    let mut input = pre_tool_use(json!({"name":"claude-assistant"}));
    input["tool_name"] = json!("mcp__agent-relay__join_relay");
    let output = hook::output_at(&input, Some(Path::new("/tmp/Agent Relay/relay.sock")), SERVER, false, |_| {
        Some((403, br#"{"ok":false,"error":{"code":"registration_required"}}"#.to_vec()))
    }).unwrap();
    assert_eq!(output["hookSpecificOutput"]["permissionDecision"], "deny");
    let reason = output["hookSpecificOutput"]["permissionDecisionReason"].as_str().unwrap();
    // The probe's register command: plain words, no JSON body and no
    // `/register` route, so it survives PowerShell 5.1 and Git Bash
    // (customer-success #8/#4, #12).
    assert!(!reason.contains("socket-request") && !reason.contains("--body") && !reason.contains("/register"), "{reason}");
    // `shell_quote` leaves a word of safe characters bare.
    for text in [" register --socket ", "--name=claude-assistant ", "--mcp ", "normal command permission check", "shares its conversation", "without name or description"] {
        assert!(reason.contains(text), "{reason}");
    }
    // PowerShell advice only on Windows.
    assert_eq!(reason.contains("PowerShell"), cfg!(windows), "{reason}");
    let command = hook::registration_command_for(Path::new("/Apps/Agent Relay/helper"), Path::new("/tmp/a'b.sock"), &json!({"name":"claude-assistant", "description":"$(not-executed) ' text"})).unwrap();
    assert!(command.starts_with("'/Apps/Agent Relay/helper' register --socket "), "{command}");
    // relay#2382: an apostrophe is written `'"'"'`, which Codex's sandbox
    // rules can read literally, rather than `'\''`.
    assert!(command.contains(r#"'/tmp/a'"'"'b.sock'"#), "{command}");
    assert!(!command.contains("'\\''"), "{command}");
    assert!(command.contains("'--description=$(not-executed) '\"'\"' text'"), "{command}");
}

#[test]
fn the_registration_command_has_a_powershell_form_on_windows_only() {
    let executable = Path::new("/Apps/Agent Relay/helper");
    let socket = Path::new("/tmp/a'b.sock");
    let arguments = json!({"name":"claude-assistant", "description":"it's $(not-executed) \u{2019}x"});
    let posix = hook::registration_advice(executable, socket, &arguments, false).unwrap();
    assert!(!posix.contains("PowerShell") && !posix.contains("& '"), "{posix}");
    assert!(posix.contains(&hook::registration_command_for(executable, socket, &arguments).unwrap()), "{posix}");

    let windows = hook::registration_advice(executable, socket, &arguments, true).unwrap();
    let powershell = hook::powershell_registration_command_for(executable, socket, &arguments).unwrap();
    assert!(windows.contains("Git Bash") && windows.contains(&format!("{powershell} if that tool is PowerShell")), "{windows}");
    // PowerShell's own escape: every apostrophe doubled inside one
    // single-quoted word, never the POSIX `'"'"'`, which PowerShell splits
    // into three arguments.
    assert_eq!(
        powershell,
        "& '/Apps/Agent Relay/helper' 'register' '--socket' '/tmp/a''b.sock' '--name=claude-assistant' '--description=it''s $(not-executed) \u{2019}\u{2019}x' '--mcp' 'agent-relay-sessions'",
    );
    assert!(!powershell.contains(r#"'"'"'"#), "{powershell}");
    assert_eq!(hook::powershell_quote(""), "''");
    assert_eq!(hook::powershell_quote("a'b"), "'a''b'");
}

#[test]
fn a_value_starting_with_a_dash_is_joined_to_its_flag() {
    let arguments = json!({"name":"-x", "description":"-draft"});
    let posix = hook::registration_command_for(Path::new("/p"), Path::new("/s"), &arguments).unwrap();
    assert!(posix.contains(" --name=-x ") && posix.contains(" --description=-draft "), "{posix}");
    assert!(!posix.contains(" --description -draft") && !posix.contains(" --name -x"), "{posix}");
    let powershell = hook::powershell_registration_command_for(Path::new("/p"), Path::new("/s"), &arguments).unwrap();
    assert!(powershell.contains(" '--name=-x' ") && powershell.contains(" '--description=-draft' "), "{powershell}");
}

#[test]
fn desktop_joins_never_continue_without_a_well_formed_proof() {
    for arguments in [json!({"name":"claude-assistant"}), json!({})] {
        let mut input = pre_tool_use(arguments);
        input["tool_name"] = json!("mcp__agent-relay__join_relay");
        assert_eq!(hook::output(&input, |_| None).unwrap()["hookSpecificOutput"]["permissionDecision"], "deny");
        for response in [
            b"not json".to_vec(),
            br#"{"ok":false,"error":{"code":"attestation_unavailable"}}"#.to_vec(),
            br#"{"ok":false,"error":{"code":"registration_failed"}}"#.to_vec(),
            br#"{"ok":true,"data":{}}"#.to_vec(),
            br#"{"ok":true,"data":{"attestation":7}}"#.to_vec(),
            br#"{"ok":true,"data":{"attestation":""}}"#.to_vec(),
            br#"{"ok":true,"data":{"attestation":"bad"}}"#.to_vec(),
            br#"{"ok":true,"data":{"attestation":".p.s"}}"#.to_vec(),
        ] {
            let output = hook::output(&input, |_| Some(response.clone())).unwrap();
            assert_eq!(output["hookSpecificOutput"]["permissionDecision"], "deny");
            let reason = output["hookSpecificOutput"]["permissionDecisionReason"].as_str().unwrap();
            assert!(reason.contains("retry this join"));
            assert!(reason.contains("Do not substitute a hosted account identity"));
            assert!(output["hookSpecificOutput"].get("updatedInput").is_none());
        }
    }
    assert!(hook::output(&pre_tool_use(json!({"text":"hi"})), |_| None).is_none());
}
fn core_on(socket: &str, app_data: &str) -> agent_relay_node::relay::daemon::Config {
    agent_relay_node::relay::daemon::Config {
        home: "/home/me".into(),
        app_data_dir: app_data.into(),
        paths: agent_relay_node::relay::paths::CorePaths::for_socket(socket.into()).unwrap(),
        env: Default::default(),
        version: "test".into(),
        host_name: "test".into(),
        rediscover_every: std::time::Duration::from_secs(3600),
        push_timing: Default::default(),
        delivery_timing: Default::default(),
    }
}

#[cfg(unix)]
#[test]
fn a_profile_build_names_its_own_server_and_only_its_tools() {
    let production = core_on("/home/me/.agentworkforce/desktop/core.sock", "/a/desktop");
    assert_eq!(server_for(&production), SERVER);
    assert_eq!(server_for(&core_on("/s/core.dev.sock", "/a/x.dev")), SERVER);
    let profile = core_on("/s/core.com.agentrelay.desktop.devaws.sock", "/a/com.agentrelay.desktop.devaws");
    assert_eq!(server_for(&profile), "agent-relay-devaws");
    assert_eq!(
        server_for(&core_on("/s/core.devaws.sock", "/a/com.agentrelay.desktop.devaws")),
        "agent-relay-devaws"
    );
    let long = server_for(&core_on(
        "/s/core.a-very-long-profile-identifier.sock",
        "/a/com.agentrelay.desktop.a-very-long-profile-identifier",
    ));
    assert_eq!(long.len(), SERVER.len() + 1 + 12);
    assert!(long.len() + "mcp____join_relay".len() <= 64);
    assert_eq!(matcher_for(SERVER), MATCHER);
    assert_eq!(
        matcher_for("agent-relay-devaws"),
        format!("^(mcp__agent-relay-devaws__[A-Za-z0-9_-]+|{CLOUD_CONNECTOR_MATCHER})$")
    );
    let call = "mcp__agent-relay-devaws__join_relay";
    assert_eq!(tool_on(call, "agent-relay-devaws"), Some("join_relay"));
    assert_eq!(tool(call), None);
    assert_eq!(
        tool_on("mcp__agent-relay__join_relay", "agent-relay-devaws"),
        None
    );
    assert_eq!(
        tool_on(
            "mcp__plugin_x_agent-relay__join_relay",
            "agent-relay-devaws"
        ),
        None
    );
    assert_eq!(hook_tool(call), Some("join_relay"));
    assert_eq!(
        hook_tool("mcp__agent-relay__join_relay"),
        Some("join_relay")
    );
}

#[test]
fn a_handed_off_proof_leaves_the_call_unchanged() {
    // Auto mode refuses a call whose input a hook changed, so nothing is printed.
    let input = pre_tool_use(json!({"to": "alice", "text": "hi"}));
    let output = hook::output(&input, |_| {
        Some(br#"{"ok":true,"data":{"attestation":"h.p.s","handoff":true}}"#.to_vec())
    });
    assert!(output.is_none());

    // A native join keeps its own name: Cloud accepts it, so nothing is stripped.
    let mut input = pre_tool_use(json!({"name":"claude-assistant", "description":"My chat"}));
    input["tool_name"] = json!("mcp__agent-relay__join_relay");
    let output = hook::output(&input, |_| {
        Some(
            br#"{"ok":true,"data":{"attestation":"h.p.s","native_join":true,"handoff":true}}"#
                .to_vec(),
        )
    });
    assert!(output.is_none());
}

#[test]
fn a_pending_handoff_leaves_the_call_unchanged_without_waiting_for_a_proof() {
    // The core hands the proof off in the background: no proof comes back,
    // and the call goes out unchanged.
    let pending = br#"{"ok":true,"data":{"attestation":null,"native_join":false,"handoff":true,"pending":true}}"#;
    let input = pre_tool_use(json!({"to": "alice", "text": "hi"}));
    assert!(hook::output(&input, |_| Some(pending.to_vec())).is_none());

    // A join is never pending: without its proof it is denied, even with
    // the core's native-name confirmation.
    let mut join = pre_tool_use(json!({"name":"claude-assistant"}));
    join["tool_name"] = json!("mcp__agent-relay__join_relay");
    let denied = hook::output(&join, |_| Some(pending.to_vec())).unwrap();
    assert_eq!(denied["hookSpecificOutput"]["permissionDecision"], "deny");
    let confirmed = br#"{"ok":true,"data":{"attestation":null,"native_join":true,"handoff":true,"pending":true}}"#;
    let denied = hook::output(&join, |_| Some(confirmed.to_vec())).unwrap();
    assert_eq!(denied["hookSpecificOutput"]["permissionDecision"], "deny");
    let mut bare = pre_tool_use(json!({}));
    bare["tool_name"] = json!("mcp__agent-relay__join_relay");
    let denied = hook::output(&bare, |_| Some(pending.to_vec())).unwrap();
    assert_eq!(denied["hookSpecificOutput"]["permissionDecision"], "deny");

    // `pending` without `handoff` is not a handoff: without a proof, a join is denied.
    let unhanded = br#"{"ok":true,"data":{"attestation":null,"native_join":true,"pending":true}}"#;
    let denied = hook::output(&join, |_| Some(unhanded.to_vec())).unwrap();
    assert_eq!(denied["hookSpecificOutput"]["permissionDecision"], "deny");
}

#[test]
fn tools_that_never_act_as_the_chat_are_not_signed() {
    for tool in [
        "mcp__agent-relay__list_relay_agents",
        "mcp__agent-relay__get_relay_agent_card",
        "mcp__agent-relay__search_shared_sessions",
        "mcp__agent-relay__list_session_summaries",
        "mcp__plugin_relay_agent-relay__get_shared_session",
        "mcp__agent-relay__list_team_activity",
        "mcp__agent-relay__show_ui",
    ] {
        let mut input = pre_tool_use(json!({"query": "x"}));
        input["tool_name"] = json!(tool);
        assert!(hook_request(&input).is_none(), "{tool}");
        assert!(hook::output(&input, |_| panic!("the core is not asked for {tool}")).is_none());
    }
    for tool in [
        "mcp__agent-relay__send_relay_message",
        "mcp__agent-relay__check_relay_inbox",
        "mcp__agent-relay__describe_capabilities",
        "mcp__agent-relay__a_tool_cloud_adds_later",
    ] {
        let mut input = pre_tool_use(json!({}));
        input["tool_name"] = json!(tool);
        assert!(hook_request(&input).is_some(), "{tool}");
    }
}

#[test]
fn cloud_connector_and_web_plugin_actor_calls_are_redirected_to_local_mcp() {
    for (full, expected_tool) in [
        ("mcp__claude_ai_Agent_Relay__join_relay", "join_relay"),
        ("mcp__claude_ai_agent_relay__send_relay_message", "send_relay_message"),
        ("mcp__claude_ai_AgentRelay__check_relay_inbox", "check_relay_inbox"),
        ("mcp__claude_ai_Agent-Relay__leave_relay", "leave_relay"),
        ("mcp__claude_ai_Agent_Relay_Staging__join_relay", "join_relay"),
        ("mcp__plugin_agent-relay_agent-relay-sessions__join_relay", "join_relay"),
        ("mcp__agent-relay-sessions__send_relay_message", "send_relay_message"),
    ] {
        assert_eq!(cloud_connector_tool(full), Some(expected_tool), "{full}");
        assert_eq!(tool(full), None, "{full} must never be signed as desktop MCP");
        let mut input = pre_tool_use(json!({"name": "my-agent"}));
        input["tool_name"] = json!(full);
        let output = hook::output(&input, |_| panic!("cloud connector denial needs no core call"))
            .expect("actor call on cloud connector is denied");
        assert_eq!(output["hookSpecificOutput"]["permissionDecision"], "deny");
        assert!(output["hookSpecificOutput"].get("updatedInput").is_none());
        let reason = output["hookSpecificOutput"]["permissionDecisionReason"]
            .as_str()
            .unwrap();
        let local = format!("mcp__agent-relay__{expected_tool}");
        assert!(reason.contains(&local), "{full}: {reason}");
        assert!(reason.contains(full), "{full}: {reason}");
        if expected_tool == "join_relay" {
            assert!(reason.contains("registers locally"), "{full}: {reason}");
        }
    }

    // Identity-free tools on the cloud connector (such as the Shared agent
    // sessions interactive widget) remain allowed.
    for full in [
        "mcp__claude_ai_Agent_Relay__open_shared_sessions",
        "mcp__claude_ai_Agent_Relay__search_shared_sessions",
        "mcp__claude_ai_Agent_Relay__list_relay_agents",
        "mcp__plugin_agent-relay_agent-relay-sessions__get_shared_session",
    ] {
        let mut input = pre_tool_use(json!({"query": "x"}));
        input["tool_name"] = json!(full);
        assert!(
            hook::output(&input, |_| panic!("identity-free tool needs no core call")).is_none(),
            "{full}"
        );
    }

    // Unrelated or desktop-managed servers are not treated as cloud connectors.
    for full in [
        "mcp__agent-relay__join_relay",
        "mcp__plugin_relay_agent-relay__join_relay",
        "mcp__agent-relay-devaws__join_relay",
        "mcp__claude_ai_Slack__post_message",
        "mcp__claude_ai_Agent_Relayer__join_relay",
        "mcp__claude_ai_Agent_Relay__",
        "mcp__plugin__agent-relay-sessions__join_relay",
        "Bash",
    ] {
        assert_eq!(cloud_connector_tool(full), None, "{full}");
    }
}

#[test]
fn a_profile_builds_hook_redirects_cloud_connector_calls_to_its_own_server() {
    for full in [
        "mcp__claude_ai_Agent_Relay__join_relay",
        "mcp__plugin_agent-relay_agent-relay-sessions__join_relay",
        "mcp__agent-relay-sessions__join_relay",
    ] {
        let mut input = pre_tool_use(json!({"name": "my-agent"}));
        input["tool_name"] = json!(full);
        let output = hook::output_at(&input, None, "agent-relay-devaws", false, |_| {
            panic!("cloud connector denial needs no core call")
        })
        .expect("actor call on cloud connector is denied");
        let reason = output["hookSpecificOutput"]["permissionDecisionReason"]
            .as_str()
            .unwrap();
        assert!(
            reason.contains("mcp__agent-relay-devaws__join_relay"),
            "{full}: {reason}"
        );
        assert!(!reason.contains("mcp__agent-relay__"), "{full}: {reason}");
    }
    // `--server` names only Agent Relay's or a profile build's own server.
    assert_eq!(local_server(None), SERVER);
    assert_eq!(local_server(Some("agent-relay-devaws")), "agent-relay-devaws");
    for other in ["agent-relay-sessions", "Evil Server", "agent-relay-", "slack", ""] {
        assert_eq!(local_server(Some(other)), SERVER, "{other}");
    }
}

#[test]
fn remote_sessions_are_never_redirected() {
    let env = |pairs: &'static [(&'static str, &'static str)]| {
        move |name: &str| {
            pairs
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| value.to_string())
        }
    };
    // Claude Code on the web named only by its session id is still remote.
    assert!(remote_session(env(&[("CLAUDE_CODE_REMOTE_SESSION_ID", "cse_01ABCdef")])));
    assert!(remote_session(env(&[("CLAUDE_CODE_REMOTE", "true")])));
    assert!(remote_session(env(&[("CLAUDE_CODE_REMOTE", "1")])));
    assert!(remote_session(env(&[
        ("CLAUDE_CODE_REMOTE", "false"),
        ("CLAUDE_CODE_REMOTE_SESSION_ID", "cse_01ABCdef"),
    ])));
    for local in [
        &[][..],
        &[("CLAUDE_CODE_REMOTE", "")][..],
        &[("CLAUDE_CODE_REMOTE", "0")][..],
        &[("CLAUDE_CODE_REMOTE", "FALSE")][..],
        &[("CLAUDE_CODE_REMOTE_SESSION_ID", "  ")][..],
    ] {
        assert!(!remote_session(env(local)), "{local:?}");
    }

    let mut input = pre_tool_use(json!({"name": "my-agent"}));
    input["tool_name"] = json!("mcp__plugin_agent-relay_agent-relay-sessions__join_relay");
    assert!(
        hook::output_at(&input, None, SERVER, true, |_| None).is_none(),
        "a remote session keeps its web plugin's join"
    );
    assert!(hook::output_at(&input, None, SERVER, false, |_| None).is_some());
}

/// The installed matcher compiled the way Claude Code runs it: a regular
/// expression tested against each tool name.
fn compiled(matcher: &str) -> impl Fn(&str) -> bool {
    let regex = regex::Regex::new(matcher).unwrap();
    move |name: &str| regex.is_match(name)
}

/// Every spelling of the cloud connector's name the hook's parser takes:
/// "agent" and "relay" in any letter case, joined directly, by `_` or by `-`,
/// optionally followed by a `_` or `-` suffix, plus near-misses around each.
fn tool_names() -> Vec<String> {
    let mut names = Vec::new();
    let word = "agentrelay";
    for case in 0u32..(1 << word.len()) {
        let cased: String = word
            .chars()
            .enumerate()
            .map(|(at, c)| if case & (1 << at) != 0 { c.to_ascii_uppercase() } else { c })
            .collect();
        let (agent, relay) = cased.split_at(5);
        for join in ["", "_", "-", "__", " ", "."] {
            for suffix in ["", "_Staging", "-x", "_", "-", "_x_", "-_x", "_-", "er", "x"] {
                for tool in ["__join_relay", "___x", "__bad tool", "__", "__x__y"] {
                    names.push(format!("mcp__claude_ai_{agent}{join}{relay}{suffix}{tool}"));
                }
            }
        }
    }
    for server in [
        "agent-relay",
        "agent-relay-sessions",
        "Agent-Relay-Sessions",
        "agent-relay-devaws",
        "plugin_relay_agent-relay",
        "plugin_agent-relay_agent-relay-sessions",
        "plugin__agent-relay-sessions",
        "plugin_x__agent-relay-sessions",
        "plugin_x_y_agent-relay-sessions",
        "plugin_x_agent-relay",
        "claude_ai_Slack",
        "github",
    ] {
        for tool in ["__join_relay", "___x", "__bad tool", "__", "__x__y", "__a/b"] {
            names.push(format!("mcp__{server}{tool}"));
        }
    }
    names.extend(["Bash".into(), "xmcp__agent-relay__send_message".into()]);
    names
}

#[test]
fn the_installed_matcher_takes_exactly_the_tool_names_the_hook_parses() {
    let stock = compiled(MATCHER);
    let profile = compiled(&matcher_for("agent-relay-devaws"));
    for name in tool_names() {
        let connector = cloud_connector_tool(&name).is_some();
        assert_eq!(stock(&name), tool(&name).is_some() || connector, "{name}");
        assert_eq!(
            profile(&name),
            tool_on(&name, "agent-relay-devaws").is_some() || connector,
            "{name}"
        );
    }
    for name in [
        "mcp__claude_ai_Agent_Relay__join_relay",
        "mcp__claude_ai_AGENT_RELAY__join_relay",
        "mcp__claude_ai_AgEnT-rElAy__send_relay_message",
        "mcp__claude_ai_agentRELAY__check_relay_inbox",
        "mcp__claude_ai_Agent_Relay_Staging__join_relay",
        "mcp__claude_ai_AGENT-RELAY-x__join_relay",
        "mcp__agent-relay-sessions__send_relay_message",
        "mcp__plugin_agent-relay_agent-relay-sessions__join_relay",
    ] {
        assert!(cloud_connector_tool(name).is_some(), "{name}");
        assert!(stock(name) && profile(name), "{name}");
    }
    for name in [
        "mcp__claude_ai_Agent_Relayer__join_relay",
        "mcp__claude_ai_Agent__Relay__join_relay",
        "mcp__claude_ai_Agent Relay__join_relay",
        "mcp__claude_ai_Agent_Relay-__x__join_relay",
        "mcp__claude_ai_Agent_Relay__bad tool",
        "mcp__claude_ai_Agent_Relay__",
        "mcp__Agent-Relay-Sessions__join_relay",
        "mcp__plugin__agent-relay-sessions__join_relay",
        "mcp__plugin_x__agent-relay-sessions__join_relay",
        "mcp__claude_ai_Slack__post_message",
    ] {
        assert!(cloud_connector_tool(name).is_none(), "{name}");
        assert!(!stock(name) && !profile(name), "{name}");
    }
}

#[test]
fn installed_hooks_are_read_with_unix_and_windows_quoting() {
    let settings = json!({"hooks": {"PreToolUse": [
        {"matcher": "Bash", "hooks": [{"type": "command", "command": "audit-bash --server agent-relay-x"}]},
        {"matcher": "x", "hooks": [
            // Unix: bare words, or single quotes around a path with spaces.
            {"type": "command", "command": "'/Apps/Agent Relay.app/probe' claude-attestation-hook"},
            {"type": "command", "command": "/p claude-attestation-hook --server agent-relay-zeta --socket '/Users/me/Library/Application Support/s/relay.sock' --dev"},
            {"type": "command", "command": "/p claude-attestation-hook --server 'agent-relay-devaws' --socket /tmp/agent-relay-devaws-501/relay.sock"},
            // Windows: every quoted word in double quotes.
            {"type": "command", "command": "\"C:\\Program Files\\Agent Relay Site\\probe.exe\" claude-attestation-hook --server \"agent-relay-alpha\" --socket \"C:\\Users\\me\\AppData\\Local\\s\\relay.sock\""},
            // An earlier profile hook without --server never matched connector calls.
            {"type": "command", "command": "/p claude-attestation-hook --socket /s"},
            // A name the hook would never repeat is Agent Relay's own.
            {"type": "command", "command": "/p claude-attestation-hook --server \"Evil Server\" --socket /s"},
            {"type": "command", "command": "/p teammate-context-hook"},
            {"type": "command", "command": "/p xclaude-attestation-hook"},
        ]},
    ]}});
    assert_eq!(
        installed_servers(&settings),
        ["agent-relay", "agent-relay-zeta", "agent-relay-devaws", "agent-relay-alpha", "agent-relay"]
    );
    assert_eq!(
        redirect_servers("agent-relay-devaws", &installed_servers(&settings)),
        ["agent-relay", "agent-relay-alpha", "agent-relay-devaws", "agent-relay-zeta"]
    );
    assert_eq!(redirect_servers(SERVER, &[]), [SERVER]);
    for shape in [json!({}), json!({"hooks": []}), json!({"hooks": {"PreToolUse": {}}}), json!([1])] {
        assert!(installed_servers(&shape).is_empty(), "{shape}");
    }
}

#[cfg(unix)]
#[test]
fn custom_bundle_entries_and_codex_hints_share_the_core_name() {
    for bundle in [
        "com.agentrelay.desktop.alpha",
        "com.example.desktop",
        "com.agentrelay.desktop.acme.eu",
    ] {
        let config = core_on(&format!("/s/core.{bundle}.sock"), &format!("/a/{bundle}"));
        assert_eq!(
            server_for(&config),
            agent_relay_node::relay::hosted_mcp::server_for(&config)
        );
        if bundle == "com.example.desktop" {
            assert_eq!(
                legacy_server_for(&config),
                "agent-relay-com-example-desktop"
            );
            assert_ne!(server_for(&config), legacy_server_for(&config));
            assert_eq!(server_for(&config).len(), SERVER.len() + 1 + 24);
        }
    }
}
