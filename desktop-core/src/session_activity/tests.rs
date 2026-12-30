use super::*;
use serde_json::json;

fn jsonl(values: &[Value]) -> Vec<u8> {
    values
        .iter()
        .map(|value| format!("{value}\n"))
        .collect::<String>()
        .into_bytes()
}

#[test]
fn claude_registry_statuses_map_and_anything_else_is_unknown() {
    use SessionActivityState::*;
    let seen = claude_registry(&json!({"status": "busy", "statusUpdatedAt": 7, "updatedAt": 9}));
    assert_eq!((seen.state, seen.as_of_ms), (Thinking, Some(7)));
    assert_eq!(claude_registry(&json!({"status": "idle", "updatedAt": 9})).as_of_ms, Some(9));
    assert_eq!(claude_registry(&json!({"status": "idle"})).state, Idle);
    // Idle with a background shell still running.
    assert_eq!(claude_registry(&json!({"status": "shell"})).state, Idle);
    let waiting = claude_registry(&json!({"status": "waiting", "waitingFor": "approve  Bash\n"}));
    assert_eq!(waiting.state, WaitingForYou);
    assert_eq!(waiting.detail.as_deref(), Some("approve Bash"));
    assert_eq!(claude_registry(&json!({"status": "waiting"})).detail, None);
    assert_eq!(claude_registry(&json!({"status": "dancing"})).state, Unknown);
    assert_eq!(claude_registry(&json!({})).state, Unknown);
}

#[test]
fn a_claude_tool_runs_until_its_result_is_recorded() {
    let call = |id: &str, name: &str| json!({"type":"assistant","message":{"content":[{"type":"text","text":"x"},{"type":"tool_use","id":id,"name":name,"input":{}}]}});
    let result = |id: &str| json!({"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":id}]}});
    assert_eq!(claude_open_tool(&jsonl(&[call("a", "Bash")])).as_deref(), Some("Bash"));
    assert_eq!(claude_open_tool(&jsonl(&[call("a", "Bash"), result("a")])), None);
    assert_eq!(
        claude_open_tool(&jsonl(&[call("a", "Bash"), call("b", "Read"), result("a")])).as_deref(),
        Some("Read")
    );
    // A subagent's calls are not the session's.
    let mut side = call("s", "Grep");
    side["isSidechain"] = json!(true);
    assert_eq!(claude_open_tool(&jsonl(&[side])), None);
    // A line still being written, or not JSON, is passed over.
    assert_eq!(claude_open_tool(b"{\"tool_use\"\nnot json\n"), None);
    assert_eq!(claude_open_tool(b""), None);
}

#[test]
fn a_codex_turn_thinks_until_a_call_is_open_and_is_idle_without_a_turn() {
    use SessionActivityState::*;
    let call = |kind: &str, id: &str, name: &str| json!({"type":"response_item","payload":{"type":kind,"call_id":id,"name":name}});
    let output = |kind: &str, id: &str| json!({"type":"response_item","payload":{"type":kind,"call_id":id}});
    let open = jsonl(&[
        call("function_call", "1", "shell"),
        output("function_call_output", "1"),
        call("custom_tool_call", "2", "exec"),
    ]);
    let running = codex_state(true, &open);
    assert_eq!((running.state, running.detail.as_deref()), (Tool, Some("exec")));
    let closed = jsonl(&[call("custom_tool_call", "2", "exec"), output("custom_tool_call_output", "2")]);
    assert_eq!(codex_state(true, &closed), Seen::of(Thinking, None));
    // No turn running: an unanswered call in the tail belongs to an aborted turn.
    assert_eq!(codex_state(false, &open), Seen::of(Idle, None));
}

#[test]
fn grok_events_name_tools_and_permission_prompts() {
    use SessionActivityState::*;
    let event = |kind: &str| json!({"ts":"2026-11-20T04:24:14.966Z","type":kind});
    let named = |kind: &str, tool: &str| json!({"type":kind,"tool_name":tool});
    let phase = |phase: &str| json!({"type":"phase_changed","phase":phase});
    let mut events = vec![event("turn_started"), phase("waiting_for_model"), event("first_token")];
    assert_eq!(grok_state(&jsonl(&events)).bare(), Seen::of(Thinking, None));
    // An auto-allowed permission resolves in the same write: the tool runs.
    events.extend([
        phase("tool_execution"),
        named("tool_started", "list_dir"),
        phase("permission_prompt"),
        named("permission_requested", "list_dir"),
        named("permission_resolved", "list_dir"),
        phase("tool_execution"),
    ]);
    assert_eq!(grok_state(&jsonl(&events)).bare(), Seen::of(Tool, Some("list_dir")));
    events.extend([
        named("tool_started", "run_terminal_command"),
        phase("permission_prompt"),
        named("permission_requested", "run_terminal_command"),
    ]);
    assert_eq!(
        grok_state(&jsonl(&events)).bare(),
        Seen::of(WaitingForYou, Some("run_terminal_command"))
    );
    events.extend([named("permission_resolved", "run_terminal_command"), named("tool_completed", "run_terminal_command")]);
    assert_eq!(grok_state(&jsonl(&events)).bare(), Seen::of(Thinking, None));
    // Session events between turns say nothing.
    events.extend([event("turn_ended"), event("mcp_server_connected")]);
    let ended = grok_state(&jsonl(&events));
    assert_eq!(ended.bare(), Seen::of(Idle, None));
    assert_eq!(ended.facts["phase"], "permission_prompt");
    assert_eq!(ended.facts["last_event_type"], "turn_ended");
    assert_eq!(ended.facts["permission_tool_name"], "run_terminal_command");
    assert_eq!(grok_state(&jsonl(&[event("mcp_server_connected")])), Seen::default());
    assert_eq!(grok_state(b""), Seen::default());
}

#[test]
fn a_tail_holds_only_complete_lines() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("events.jsonl");
    std::fs::write(&path, "{\"type\":\"turn_started\"}\n{\"type\":\"turn_en").unwrap();
    let (bytes, modified) = tail(&path).unwrap();
    assert_eq!(bytes, b"{\"type\":\"turn_started\"}\n");
    assert!(modified.is_some());
    assert_eq!(grok_state(&bytes).state, SessionActivityState::Thinking);
    assert!(tail(&dir.path().join("missing")).is_none());
}

#[test]
fn details_are_one_short_line() {
    let seen = Seen::of(SessionActivityState::Tool, Some(&"word ".repeat(40)));
    let detail = seen.detail.unwrap();
    assert_eq!(detail.chars().count(), DETAIL_CHARACTERS);
    assert!(detail.ends_with('…'));
    assert_eq!(Seen::of(SessionActivityState::Tool, Some("  ")).detail, None);
}

#[test]
fn the_wire_names_are_snake_case_and_absent_fields_are_left_out() {
    let activity = Seen::of(SessionActivityState::WaitingForYou, None)
        .into_activity(Target::new(SessionKind::Codex, "t1"));
    assert_eq!(
        serde_json::to_value(&activity).unwrap(),
        json!({"target": {"kind": "codex", "id": "t1"}, "state": "waiting_for_you"})
    );
    for state in ["thinking", "tool", "waiting_for_you", "idle", "ended", "unknown"] {
        let decoded: SessionActivityState = serde_json::from_value(json!(state)).unwrap();
        assert_eq!(serde_json::to_value(decoded).unwrap(), json!(state));
    }
}

#[test]
fn claude_registry_and_transcript_facts_are_captured_as_scalars() {
    let seen = claude_registry(&json!({"status": "waiting", "waitingFor": "dialog open", "kind": "interactive",
        "entrypoint": "claude-desktop", "version": "2.1.330", "peerFeatures": ["x"], "messagingSocketPath": "/s"}));
    assert_eq!(seen.facts["waitingFor"], "dialog open");
    assert_eq!(seen.facts["entrypoint"], "claude-desktop");
    assert!(!seen.facts.contains_key("peerFeatures") && !seen.facts.contains_key("messagingSocketPath"));
    let facts = claude_transcript_facts(&jsonl(&[
        json!({"type":"user","timestamp":"t1","permissionMode":"plan","gitBranch":"main","message":{"content":"secret prompt"}}),
        json!({"type":"queue-operation","operation":"enqueue","content":"queued text"}),
        json!({"type":"queue-operation","operation":"enqueue"}),
        json!({"type":"queue-operation","operation":"dequeue"}),
        json!({"type":"system","subtype":"compact_boundary"}),
        json!({"type":"assistant","timestamp":"t2","effort":"high","message":{"model":"m","stop_reason":"tool_use",
            "usage":{"input_tokens":5,"output_tokens":7,"cache_creation":{"x":1}},"content":[{"type":"text","text":"secret reply"}]}}),
        json!({"type":"user","timestamp":"t3","toolUseResult":{"ok":true},"message":{"content":[]}}),
        json!({"type":"assistant","timestamp":"t9","isSidechain":true,"message":{"model":"sub"}}),
    ]));
    assert_eq!(facts["permissionMode"], "plan");
    assert_eq!(facts["gitBranch"], "main");
    assert_eq!((&facts["model"], &facts["effort"], &facts["stop_reason"]), (&json!("m"), &json!("high"), &json!("tool_use")));
    assert_eq!(facts["usage.output_tokens"], 7);
    // A tool result is not the person writing; a subagent is not the session.
    assert_eq!((&facts["lastUserAt"], &facts["lastAssistantAt"]), (&json!("t1"), &json!("t2")));
    assert_eq!((&facts["queuedInTail"], &facts["compactionsInTail"]), (&json!(1), &json!(1)));
    assert!(!Value::Object(facts).to_string().contains("secret"));
}

#[test]
fn codex_rollout_facts_name_the_turn_settings_tokens_and_abort() {
    let facts = codex_rollout_facts(&jsonl(&[
        json!({"timestamp":"t1","type":"event_msg","payload":{"type":"task_started"}}),
        json!({"type":"turn_context","payload":{"model":"gpt","effort":"medium","approval_policy":"on-request",
            "cwd":"/w","collaboration_mode":{"mode":"plan","settings":{}}}}),
        json!({"type":"event_msg","payload":{"type":"token_count","info":{"model_context_window":258400,
            "total_token_usage":{"total_tokens":900},"last_token_usage":{"total_tokens":100}}}}),
        json!({"type":"compacted","payload":{}}),
        json!({"timestamp":"t2","type":"event_msg","payload":{"type":"turn_aborted","reason":"interrupted"}}),
    ]));
    assert_eq!((&facts["model"], &facts["effort"]), (&json!("gpt"), &json!("medium")));
    assert_eq!(facts["collaboration_mode"], "plan");
    assert_eq!((&facts["total_total_tokens"], &facts["last_total_tokens"]), (&json!(900), &json!(100)));
    assert_eq!((&facts["lastTurnEvent"], &facts["lastTurnEventAt"]), (&json!("turn_aborted"), &json!("t2")));
    assert_eq!((&facts["abort_reason"], &facts["compactionsInTail"]), (&json!("interrupted"), &json!(1)));
    assert!(!facts.contains_key("cwd"));
}

#[test]
fn codex_threads_report_their_archive_pin_parent_and_branch() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state_5.sqlite");
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch(
        r#"CREATE TABLE threads (id TEXT, archived INTEGER, is_pinned INTEGER, attached_thread_parent_id TEXT,
            git_branch TEXT, model TEXT, reasoning_effort TEXT, tokens_used INTEGER, first_user_message TEXT, source TEXT);
         INSERT INTO threads VALUES ('t1', 1, 0, 'p1', 'main', 'gpt', 'high', 42, 'secret prompt', 'vscode');
         INSERT INTO threads VALUES ('t2', 0, 1, NULL, NULL, NULL, NULL, NULL, NULL,
            '{"subagent":{"thread_spawn":{"parent_thread_id":"t1","depth":1}}}');
         CREATE TABLE old (id TEXT);"#,
    )
    .unwrap();
    drop(db);
    let (lifecycle, facts) = codex_thread_row(&path, "t1").unwrap();
    assert_eq!(
        lifecycle,
        SessionLifecycle {
            archived: Some(true),
            pinned: Some(false),
            parent_id: Some("p1".into()),
            branch: Some("main".into()),
            ..SessionLifecycle::default()
        }
    );
    assert_eq!((&facts["thread.reasoning_effort"], &facts["thread.tokens_used"]), (&json!("high"), &json!(42)));
    assert!(!facts.contains_key("thread.first_user_message"));
    assert_eq!(facts["thread.source"], "vscode");
    // A subagent names the thread that spawned it.
    let (child, facts) = codex_thread_row(&path, "t2").unwrap();
    assert_eq!((child.parent_id.as_deref(), child.pinned, child.branch), (Some("t1"), Some(true), None));
    assert_eq!(facts["thread.source"], "subagent");
    assert!(codex_thread_row(&path, "missing").is_none());
    assert!(codex_thread_row(&dir.path().join("none.sqlite"), "t1").is_none());
    // An older Codex without the columns says nothing about them.
    assert!(sqlite_row(&path, "SELECT * FROM old WHERE id = ?1", "t1").is_none());
}

#[test]
fn grok_files_add_the_model_counts_and_a_plan_awaiting_approval() {
    let idle = grok_state(&jsonl(&[json!({"type":"turn_ended","outcome":"completed"})]));
    let summary = json!({"current_model_id":"grok-4.7","reasoning_effort":"high","head_branch":"main","session_summary":"secret"});
    let signals = json!({"compactionCount":2,"errorCount":1,"contextTokensUsed":38297,"toolsUsed":["x"]});
    let plan = json!({"state":"Active","awaiting_plan_approval":true});
    let seen = grok_files(idle.clone(), Some(&summary), Some(&signals), Some(&plan));
    assert_eq!(seen.bare(), Seen::of(SessionActivityState::WaitingForYou, Some("plan approval")));
    assert_eq!(seen.lifecycle.branch.as_deref(), Some("main"));
    assert_eq!(seen.lifecycle.compactions, Some(2));
    assert_eq!(seen.facts["summary.reasoning_effort"], "high");
    assert_eq!(seen.facts["plan_mode.awaiting_plan_approval"], true);
    assert!(!seen.facts.contains_key("summary.session_summary") && !seen.facts.contains_key("signals.toolsUsed"));
    // A running turn is not waiting on the plan, and no plan file changes nothing.
    let running = grok_state(&jsonl(&[json!({"type":"turn_started"})]));
    assert_eq!(grok_files(running, None, None, Some(&plan)).state, SessionActivityState::Thinking);
    assert_eq!(grok_files(idle, None, None, Some(&json!({"awaiting_plan_approval":false}))).state, SessionActivityState::Idle);
}

#[test]
fn an_opencode_row_says_idle_or_busy_and_carries_its_lifecycle() {
    let row = |value: Value| value.as_object().unwrap().clone();
    let idle = opencode_row(&row(json!({"time_busy":10,"time_idle":20,"idle_outcome":"succeeded","parent_id":"p",
        "fork_session_id":"f","share_url":"https://x","title":"secret","model":"{\"id\":\"m\",\"providerID\":\"p\"}","tokens_input":3})));
    assert_eq!((idle.state, idle.as_of_ms), (SessionActivityState::Idle, Some(20)));
    assert_eq!(
        idle.lifecycle,
        SessionLifecycle {
            archived: Some(false),
            parent_id: Some("p".into()),
            forked_from_id: Some("f".into()),
            shared: Some(true),
            ..SessionLifecycle::default()
        }
    );
    assert_eq!((&idle.facts["model.id"], &idle.facts["tokens_input"]), (&json!("m"), &json!(3)));
    assert!(!idle.facts.contains_key("title") && !idle.facts.contains_key("share_url"));
    // Busy after idle: a turn runs (see `an_opencode_row_busy_after_idle_has_a_turn_running`).
    let busy = opencode_row(&row(json!({"time_busy":30,"time_idle":20,"idle_outcome":"succeeded","time_archived":40})));
    assert_eq!(busy.state, SessionActivityState::Thinking);
    assert_eq!(busy.lifecycle.archived, Some(true));
}
