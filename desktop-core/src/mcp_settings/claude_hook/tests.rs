use super::*;

const OURS: &str = "'/Apps/Agent Relay.app/probe' claude-attestation-hook";

fn others() -> Value {
    json!({
        "model": "opus",
        "hooks": {
            "PreToolUse": [
                {"matcher": "Bash", "hooks": [{"type": "command", "command": "audit-bash"}]},
            ],
            "Stop": [{"hooks": [{"type": "command", "command": "echo done"}]}],
        },
    })
}

fn parse(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

#[test]
fn the_hook_matches_both_server_forms_and_keeps_other_hooks() {
    let installed = parse(&render(&others().to_string(), Some(OURS)).unwrap());
    let mut expected = others();
    expected["hooks"]["PreToolUse"]
        .as_array_mut()
        .unwrap()
        .push(json!({
            "matcher": MATCHER,
            "hooks": [{"type": "command", "command": OURS, "timeout": 5}],
        }));
    assert_eq!(installed, expected);
    assert!(current(&installed, OURS));
    // Installing again changes nothing.
    assert!(render(&installed.to_string(), Some(OURS)).is_none());

    let matcher = regex_lite(MATCHER);
    for name in [
        "mcp__agent-relay__send_message",
        "mcp__plugin_relay_agent-relay__join_relay",
        "mcp__agent-relay-sessions__send_relay_message",
        "mcp__plugin_agent-relay_agent-relay-sessions__join_relay",
        "mcp__claude_ai_Agent_Relay__join_relay",
        "mcp__claude_ai_agent_relay__send_relay_message",
        "mcp__claude_ai_AgentRelay__join_relay",
        "mcp__claude_ai_Agent_Relay_Staging__join_relay",
    ] {
        assert!(matcher(name), "{name}");
    }
    for name in [
        "Bash",
        "mcp__github__create_issue",
        "mcp__agent-relay-devaws__join_relay",
        "mcp__claude_ai_Slack__post_message",
        "mcp__claude_ai_Agent_Relayer__join_relay",
        "xmcp__agent-relay__send_message",
    ] {
        assert!(!matcher(name), "{name}");
    }
}

#[test]
fn a_profile_builds_hook_matches_its_own_server_and_the_cloud_connectors() {
    let matcher = profile_regex_lite("agent-relay-devaws");
    for name in [
        "mcp__agent-relay-devaws__join_relay",
        "mcp__agent-relay-sessions__send_relay_message",
        "mcp__plugin_agent-relay_agent-relay-sessions__join_relay",
        "mcp__claude_ai_Agent_Relay__join_relay",
        "mcp__claude_ai_AgentRelay__join_relay",
        "mcp__claude_ai_Agent_Relay_Staging__join_relay",
    ] {
        assert!(matcher(name), "{name}");
    }
    for name in [
        "Bash",
        // Agent Relay's own server is the stock app's hook's, never this one's.
        "mcp__agent-relay__join_relay",
        "mcp__plugin_relay_agent-relay__join_relay",
        "mcp__agent-relay-other__join_relay",
        "mcp__claude_ai_Slack__post_message",
        "xmcp__agent-relay-devaws__join_relay",
    ] {
        assert!(!matcher(name), "{name}");
    }
}

/// A profile build's matcher, compiled as Claude Code runs it.
fn profile_regex_lite(server: &'static str) -> impl Fn(&str) -> bool {
    let regex = regex::Regex::new(&crate::claude_attestation::matcher_for(server)).unwrap();
    move |name: &str| {
        let parsed = crate::claude_attestation::tool_on(name, server).is_some()
            || crate::claude_attestation::cloud_connector_tool(name).is_some();
        assert_eq!(regex.is_match(name), parsed, "{name}");
        parsed
    }
}

/// The matcher compiled as Claude Code runs it, checked against the parser.
fn regex_lite(matcher: &str) -> impl Fn(&str) -> bool {
    assert_eq!(matcher, MATCHER);
    let regex = regex::Regex::new(matcher).unwrap();
    move |name: &str| {
        let parsed = crate::claude_attestation::tool(name).is_some()
            || crate::claude_attestation::cloud_connector_tool(name).is_some();
        assert_eq!(regex.is_match(name), parsed, "{name}");
        parsed
    }
}

#[test]
fn an_older_copy_is_replaced_and_one_sharing_a_group_leaves_its_neighbor() {
    let old = json!({"hooks": {"PreToolUse": [
        {"matcher": "mcp__agent-relay__.*", "hooks": [
            {"type": "command", "command": "/old/probe relay claude-attestation-hook --dev"},
            {"type": "command", "command": "keep-me"},
        ]},
    ]}});
    let repaired = parse(&render(&old.to_string(), Some(OURS)).unwrap());
    assert_eq!(
        repaired["hooks"]["PreToolUse"],
        json!([
            {"matcher": "mcp__agent-relay__.*", "hooks": [{"type": "command", "command": "keep-me"}]},
            {"matcher": MATCHER, "hooks": [{"type": "command", "command": OURS, "timeout": 5}]},
        ])
    );
    assert!(current(&repaired, OURS));
    assert!(!current(&old, OURS));
    assert!(present(&old));
}

#[test]
fn removal_takes_out_only_agent_relay_hooks() {
    let installed = render(&others().to_string(), Some(OURS)).unwrap();
    let removed = parse(&render(&installed, None).unwrap());
    assert_eq!(removed, others());
    assert!(!present(&removed));
    // Nothing of ours: nothing to write.
    assert!(render(&others().to_string(), None).is_none());
    assert!(render("", None).is_none());

    let only = render("{}", Some(OURS)).unwrap();
    assert_eq!(parse(&render(&only, None).unwrap()), json!({}));
}

#[test]
fn unknown_shapes_are_left_unchanged() {
    for text in [
        "[1]",
        "not json",
        r#"{"hooks": []}"#,
        r#"{"hooks": {"PreToolUse": {"matcher": "x"}}}"#,
    ] {
        assert!(render(text, Some(OURS)).is_none(), "{text}");
        assert!(render(text, None).is_none(), "{text}");
    }
    assert!(render("", Some(OURS)).is_some(), "a new file starts empty");
}

#[test]
fn the_command_names_the_build_and_quotes_the_executable() {
    let production = command(Path::new("/Apps/Agent Relay.app/probe"), false, None, crate::claude_attestation::SERVER).unwrap();
    let development = command(Path::new("/dev/probe"), true, None, crate::claude_attestation::SERVER).unwrap();
    #[cfg(unix)]
    {
        assert_eq!(production, OURS);
        assert_eq!(development, "/dev/probe claude-attestation-hook --dev");
    }
    for command in [production, development] {
        assert!(ours(&json!({ "command": command })));
    }
    // The earlier form setup repair replaces.
    assert!(ours(
        &json!({"command": "/old/probe relay claude-attestation-hook --dev"})
    ));
    assert!(!ours(&json!({"command": "probe claude-session-hook"})));
}

#[test]
fn a_profile_builds_hook_sits_beside_agent_relays_and_each_keeps_its_own() {
    let socket = Path::new(
        "/Users/me/Library/Application Support/com.agentrelay.desktop.devaws/run/relay.sock",
    );
    let profile = command(
        Path::new("/Apps/Agent Relay.app/probe"),
        false,
        Some(socket),
        "agent-relay-devaws",
    )
    .unwrap();
    #[cfg(unix)]
    assert_eq!(
        profile,
        format!("{OURS} --server agent-relay-devaws --socket '/Users/me/Library/Application Support/com.agentrelay.desktop.devaws/run/relay.sock'")
    );
    let build = Build::new(Some(socket), "agent-relay-devaws").unwrap();
    // Agent Relay's own never claims a hook naming a session socket.
    assert!(!ours(&json!({ "command": profile })));
    assert!(!ours(
        &json!({"command": "/p claude-attestation-hook --socket /s --dev"})
    ));
    assert!(ours_for(&json!({ "command": profile }), &build, Kind::Attestation));
    // The earlier profile form, without `--server`, is still this build's and
    // is replaced by the current one.
    let earlier = profile.replace(" --server agent-relay-devaws", "");
    assert!(ours_for(&json!({ "command": earlier }), &build, Kind::Attestation));
    let upgraded = parse(
        &render_for(
            &json!({"hooks": {"PreToolUse": [{"matcher": "^mcp__agent-relay-devaws__.+$", "hooks": [
                {"type": "command", "command": earlier, "timeout": 5}
            ]}]}})
            .to_string(),
            Some(&profile),
            &build,
        )
        .unwrap(),
    );
    assert!(current_for(&upgraded, &profile, &build), "{upgraded}");
    assert!(!ours_for(&json!({ "command": OURS }), &build, Kind::Attestation));
    assert!(!ours_for(
        &json!({"command": "/p claude-attestation-hook --socket /other"}),
        &build,
        Kind::Attestation
    ));
    // Each build writes its own group and leaves the other's in place.
    let default = parse(&render(&others().to_string(), Some(OURS)).unwrap());
    let both = parse(&render_for(&default.to_string(), Some(&profile), &build).unwrap());
    assert!(current(&both, OURS), "{both}");
    assert!(current_for(&both, &profile, &build), "{both}");
    assert!(groups(&both, Kind::Attestation).any(|group| group["matcher"]
        == crate::claude_attestation::matcher_for("agent-relay-devaws")));
    assert_eq!(render(&both.to_string(), Some(OURS)), None);
    // Removing the profile build's hook restores Agent Relay's file exactly.
    let back = parse(&render_for(&both.to_string(), None, &build).unwrap());
    assert_eq!(back, default);
}

#[test]
fn the_teammate_context_hook_and_the_identity_hook_never_touch_each_other() {
    const TEAM: &str = "'/Apps/Agent Relay.app/probe' teammate-context-hook";
    const PROFILE: &str = "'/Apps/Agent Relay.app/probe' teammate-context-hook --socket /tmp/p.sock";
    let build = Build::production();
    let mut start = others();
    start["hooks"]["SessionStart"] = json!([
        {"hooks": [{"type": "command", "command": "probe claude-session-hook"}]},
        {"hooks": [{"type": "command", "command": PROFILE, "timeout": 5}]},
    ]);
    let identity = parse(&render(&start.to_string(), Some(OURS)).unwrap());
    let both = parse(
        &render_kind(&identity.to_string(), Some(TEAM), &build, Kind::TeammateContext).unwrap(),
    );
    assert!(current(&both, OURS));
    assert!(current_kind(&both, TEAM, &build, Kind::TeammateContext));
    let starts = both["hooks"]["SessionStart"].as_array().unwrap();
    assert_eq!(starts.len(), 3, "{both}");
    assert_eq!(starts[..2], start["hooks"]["SessionStart"].as_array().unwrap()[..]);
    assert_eq!(
        starts[2],
        json!({"hooks": [{"type": "command", "command": TEAM, "timeout": 5}]})
    );
    // Again: nothing to write.
    assert!(render_kind(&both.to_string(), Some(TEAM), &build, Kind::TeammateContext).is_none());

    // Removing the teammate hook leaves the identity hook, relay-node's
    // SessionStart hook and the profile build's teammate hook.
    let without = parse(
        &render_kind(&both.to_string(), None, &build, Kind::TeammateContext).unwrap(),
    );
    assert_eq!(without, identity);
    // Removing the identity hook leaves the teammate hook.
    let only_team = parse(&render(&both.to_string(), None).unwrap());
    assert!(current_kind(&only_team, TEAM, &build, Kind::TeammateContext));
    assert!(!present(&only_team));
}

/// The redirect each installed hook gives a cloud connector call, as the
/// hook would read `settings` from its Claude login.
fn redirect(settings: &Value, server: &str) -> String {
    let input = json!({
        "session_id": "s", "hook_event_name": "PreToolUse", "tool_use_id": "t",
        "tool_name": "mcp__claude_ai_Agent_Relay__join_relay", "tool_input": {"name": "me"},
    });
    let installed = crate::claude_attestation::installed_servers(settings);
    let output = crate::claude_attestation::hook::output_among(
        &input,
        None,
        server,
        || installed,
        false,
        |_| panic!("a connector denial asks no core"),
    )
    .unwrap();
    output["hookSpecificOutput"]["permissionDecisionReason"]
        .as_str()
        .unwrap()
        .to_string()
}

#[test]
fn stock_and_profile_hooks_installed_together_give_one_redirect_in_either_order() {
    const PROFILE: &str = "agent-relay-devaws";
    let socket = Path::new(
        "/Users/me/Library/Application Support/com.agentrelay.desktop.devaws/run/relay.sock",
    );
    let stock = command(Path::new("/Apps/Agent Relay.app/probe"), false, None, crate::claude_attestation::SERVER).unwrap();
    let profile = command(Path::new("/Apps/Agent Relay Site.app/probe"), false, Some(socket), PROFILE).unwrap();
    let build = Build::new(Some(socket), PROFILE).unwrap();
    let stock_first = parse(&render(&others().to_string(), Some(&stock)).unwrap());
    let stock_first = parse(&render_for(&stock_first.to_string(), Some(&profile), &build).unwrap());
    let profile_first = parse(&render_for(&others().to_string(), Some(&profile), &build).unwrap());
    let profile_first = parse(&render(&profile_first.to_string(), Some(&stock)).unwrap());
    let both = vec![crate::claude_attestation::SERVER.to_string(), PROFILE.to_string()];
    for settings in [&stock_first, &profile_first] {
        let mut installed = crate::claude_attestation::installed_servers(settings);
        installed.sort();
        assert_eq!(installed, both);
        // Both hooks match the call; each denies it with the same answer,
        // naming both local servers.
        let from_stock = redirect(settings, crate::claude_attestation::SERVER);
        assert_eq!(from_stock, redirect(settings, PROFILE));
        assert!(from_stock.contains("Call one of mcp__agent-relay__join_relay or mcp__agent-relay-devaws__join_relay with the same arguments"), "{from_stock}");
        assert!(from_stock.contains("If none of them is available"), "{from_stock}");
    }
    assert_eq!(redirect(&stock_first, PROFILE), redirect(&profile_first, crate::claude_attestation::SERVER));

    // Uninstalling either build leaves the other naming only its own.
    let stock_only = parse(&render_for(&stock_first.to_string(), None, &build).unwrap());
    assert_eq!(crate::claude_attestation::installed_servers(&stock_only), ["agent-relay"]);
    let reason = redirect(&stock_only, crate::claude_attestation::SERVER);
    assert!(reason.contains("Call mcp__agent-relay__join_relay with"), "{reason}");
    assert!(!reason.contains(PROFILE), "{reason}");
    let profile_only = parse(&render(&profile_first.to_string(), None).unwrap());
    assert_eq!(crate::claude_attestation::installed_servers(&profile_only), [PROFILE]);
    let reason = redirect(&profile_only, PROFILE);
    assert!(reason.contains("Call mcp__agent-relay-devaws__join_relay with"), "{reason}");
    assert!(!reason.contains("mcp__agent-relay__"), "{reason}");
}

/// customer-success #8/#4: Claude Code runs a one-line hook in PowerShell
/// when it finds no Git Bash, and PowerShell cannot parse a quoted program
/// followed by arguments. Windows hooks are therefore written in exec form,
/// and both forms are recognized as ours.
const WINDOWS: &str = r#""C:\Users\A B\.local\bin\agent-relay-probe.exe" claude-attestation-hook --server "agent-relay-p1" --socket "C:\Users\A B\run\relay.sock" --dev"#;

#[test]
fn windows_hooks_are_written_in_exec_form_and_read_back_in_either_form() {
    let exec = hook(WINDOWS, Kind::Attestation, true);
    assert_eq!(exec["command"], r"C:\Users\A B\.local\bin\agent-relay-probe.exe");
    assert_eq!(
        exec["args"],
        json!([
            "claude-attestation-hook",
            "--server",
            "agent-relay-p1",
            "--socket",
            r"C:\Users\A B\run\relay.sock",
            "--dev"
        ])
    );
    // The identity hook still fails closed without a shell's exit code.
    assert_eq!(exec["onFailure"], "block");
    assert_eq!(exec["timeout"], 5);
    // Read back, the exec form is the same one-line command.
    assert_eq!(
        crate::claude_attestation::hook_command_text(&exec).unwrap(),
        WINDOWS
    );
    // The retired teammate-context hook is never told to block.
    assert!(hook(WINDOWS, Kind::TeammateContext, true)
        .get("onFailure")
        .is_none());
    // Without exec, or for Unix quoting, the one-line form is kept.
    assert_eq!(hook(WINDOWS, Kind::Attestation, false)["command"], WINDOWS);
    assert_eq!(hook(OURS, Kind::Attestation, true)["command"], OURS);
    assert!(hook(OURS, Kind::Attestation, true).get("args").is_none());
}

#[test]
fn an_older_one_line_windows_hook_is_ours_and_is_replaced_by_the_exec_form() {
    let build = Build {
        socket: Some(r#""C:\Users\A B\run\relay.sock""#.into()),
        matcher: crate::claude_attestation::matcher_for("agent-relay-p1"),
    };
    let one_line = json!({"type": "command", "command": WINDOWS, "timeout": 5});
    let exec = hook(WINDOWS, Kind::Attestation, true);
    assert!(ours_for(&one_line, &build, Kind::Attestation));
    assert!(ours_for(&exec, &build, Kind::Attestation));
    // Another build's exec-form hook (another socket) is never ours.
    let mut other = exec.clone();
    other["args"][4] = json!(r"C:\other.sock");
    assert!(!ours_for(&other, &build, Kind::Attestation));

    // A file holding the older one-line hook beside someone else's: the
    // refresh swaps ours for exactly one exec-form hook and keeps theirs.
    let mut settings = others();
    settings["hooks"]["PreToolUse"]
        .as_array_mut()
        .unwrap()
        .push(json!({"matcher": build.matcher, "hooks": [one_line]}));
    let mut root = match settings {
        Value::Object(root) => root,
        _ => unreachable!(),
    };
    let groups = root["hooks"]["PreToolUse"].as_array_mut().unwrap();
    take_out(groups, &build, Kind::Attestation);
    groups.push(entry_in(WINDOWS, &build, Kind::Attestation, true));
    let root = Value::Object(root);
    let hooks: Vec<_> = root["hooks"]["PreToolUse"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|group| group["hooks"].as_array().unwrap().iter())
        .collect();
    assert_eq!(hooks.len(), 2, "{root}");
    assert_eq!(hooks[0]["command"], "audit-bash");
    assert_eq!(hooks[1]["args"][0], "claude-attestation-hook");
    assert_eq!(
        crate::claude_attestation::installed_servers(&root),
        vec!["agent-relay-p1".to_string()]
    );
}

#[test]
fn exec_form_refuses_anything_it_cannot_split_exactly() {
    for command in ["", "  ", "'/p' claude-attestation-hook", r#""C:\p.exe claude-attestation-hook"#, r#"C:\p"x.exe hook"#] {
        assert!(crate::claude_attestation::exec_form(command).is_none(), "{command}");
    }
    let (program, args) = crate::claude_attestation::exec_form(r"C:\p.exe claude-attestation-hook").unwrap();
    assert_eq!(program, r"C:\p.exe");
    assert_eq!(args, vec!["claude-attestation-hook"]);
}
