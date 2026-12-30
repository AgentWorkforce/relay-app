use super::cursor;
use super::history::*;
use super::tails::*;
use super::*;
use agent_relay_node::relay::process::{CommandLine, ProcessInfo, StartClock};
use serde_json::json;

fn jsonl(values: &[Value]) -> Vec<u8> {
    values
        .iter()
        .map(|value| format!("{value}\n"))
        .collect::<String>()
        .into_bytes()
}

/// A process table in which exactly `0` run.
struct Alive(Vec<i32>);

impl ProcessTable for Alive {
    fn process(&self, pid: i32) -> Option<ProcessInfo> {
        self.0.contains(&pid).then_some(ProcessInfo {
            pid,
            parent: 1,
            uid: 501,
            start: 1,
        })
    }
    fn all_pids(&self) -> Vec<i32> {
        self.0.clone()
    }
    fn executable(&self, _: i32) -> Option<PathBuf> {
        None
    }
    fn is_trusted_codex(&self, _: &Path) -> bool {
        false
    }
    fn command_line(&self, _: i32) -> CommandLine {
        CommandLine::default()
    }
    fn open_files(&self, _: i32) -> Vec<PathBuf> {
        Vec::new()
    }
    fn cwd(&self, _: i32) -> Option<PathBuf> {
        None
    }
    fn start_clock(&self) -> StartClock {
        StartClock::Micros
    }
}

/// A protobuf length-delimited field.
fn field(number: u8, bytes: &[u8]) -> Vec<u8> {
    let mut out = vec![number << 3 | 2, bytes.len() as u8];
    out.extend_from_slice(bytes);
    out
}

fn step_metadata(tool: &str) -> Vec<u8> {
    let mut call = field(1, b"call_1");
    call.extend(field(2, tool.as_bytes()));
    call.extend(field(3, b"{\"CommandLine\":\"secret command\"}"));
    let mut metadata = vec![3 << 3, 2];
    metadata.extend(field(4, &call));
    metadata
}

const RUNNING: &str = "CASCADE_RUN_STATUS_RUNNING";
const IDLE: &str = "CASCADE_RUN_STATUS_IDLE";

/// An Antigravity state folder under `home` with one conversation per
/// `(id, status, steps)`; a step is `(type, status, tool)`.
fn antigravity_store(home: &Path, pid: i32, conversations: &[(&str, &str, &[(i64, i64, &str)])]) {
    let root = home.join(".gemini/antigravity");
    std::fs::create_dir_all(root.join("conversations")).unwrap();
    std::fs::create_dir_all(root.join("daemon")).unwrap();
    std::fs::write(
        root.join("daemon/hub_1.json"),
        json!({"pid": pid, "csrfToken": "secret token", "httpPort": 1}).to_string(),
    )
    .unwrap();
    let db = rusqlite::Connection::open(root.join("conversation_summaries.db")).unwrap();
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS conversation_summaries (conversation_id TEXT PRIMARY KEY, title TEXT,
            preview TEXT, step_count INTEGER, last_modified_time DATETIME, workspace_uris TEXT, status TEXT,
            parent_conversation_id TEXT, nesting_depth INTEGER, not_fully_idle BOOL, killed BOOL, raw_summary BLOB);
         DELETE FROM conversation_summaries;",
    )
    .unwrap();
    for (id, status, steps) in conversations {
        db.execute(
            "INSERT INTO conversation_summaries VALUES (?1, 'secret title', 'secret preview', 3,
                strftime('%Y-%m-%d %H:%M:%f+00:00', 'now'), 'file:///secret', ?2, '', 0, 0, 0, x'0a02')",
            rusqlite::params![id, status],
        )
        .unwrap();
        let own = rusqlite::Connection::open(root.join("conversations").join(format!("{id}.db"))).unwrap();
        own.execute_batch(
            "CREATE TABLE IF NOT EXISTS steps (idx INTEGER PRIMARY KEY, step_type INTEGER, status INTEGER,
                metadata BLOB, step_payload BLOB); DELETE FROM steps;",
        )
        .unwrap();
        for (index, (kind, status, tool)) in steps.iter().enumerate() {
            own.execute(
                "INSERT INTO steps VALUES (?1, ?2, ?3, ?4, x'736563726574')",
                rusqlite::params![index as i64, kind, status, step_metadata(tool)],
            )
            .unwrap();
        }
    }
}

fn by_id<'a>(found: &'a [SessionHistoryActivity], conversation: &str) -> &'a SessionHistoryActivity {
    let id = antigravity_session_id(".gemini/antigravity", conversation);
    found.iter().find(|activity| activity.session_id == id).unwrap()
}

#[test]
fn an_antigravity_conversation_has_session_historys_id() {
    // The id session history gave this folder's conversations on the
    // computer this was written on.
    assert_eq!(
        antigravity_session_id(".gemini/antigravity", "09522ee9-772e-4cda-9ae7-955603ea70e3"),
        "root:bb2c383dd535e7659654a45cd540d72ebaaadabe793fdb50cce7f588bc92040b:09522ee9-772e-4cda-9ae7-955603ea70e3"
    );
    assert_ne!(
        antigravity_session_id(".gemini/antigravity-ide", "a"),
        antigravity_session_id(".gemini/antigravity", "a")
    );
}

#[test]
fn antigravity_steps_say_what_is_open() {
    use SessionActivityState::*;
    let step = |index, kind, status, tool: &str| AntigravityStep {
        index,
        kind,
        status,
        tool: (!tool.is_empty()).then(|| tool.to_string()),
    };
    // Newest first. A finished turn has nothing open.
    assert_eq!(antigravity_steps(&[step(2, 15, 3, ""), step(1, 132, 3, "read_file")]), None);
    let generating = antigravity_steps(&[step(3, 15, 8, ""), step(2, 132, 3, "read_file")]).unwrap();
    assert_eq!(generating.bare(), Seen::of(Thinking, None));
    let tool = antigravity_steps(&[step(5, 132, 1, "edit_file"), step(4, 132, 2, "run_command")]).unwrap();
    assert_eq!(tool.bare(), Seen::of(Tool, Some("run_command")));
    assert_eq!(tool.facts["step_status"], 2);
    // A step waiting for the person outranks everything beside it.
    let waiting = antigravity_steps(&[step(6, 132, 1, "x"), step(5, 132, 9, "run_command"), step(4, 132, 2, "y")]).unwrap();
    assert_eq!(waiting.bare(), Seen::of(WaitingForYou, Some("run_command")));
    let question = antigravity_steps(&[step(7, 138, 9, "")]).unwrap();
    assert_eq!(question.bare(), Seen::of(WaitingForYou, Some("question")));
    // Only a queued step: the turn runs, no tool does yet.
    assert_eq!(antigravity_steps(&[step(8, 132, 11, "x")]).unwrap().bare(), Seen::of(Thinking, None));
    // A tool's name comes from its metadata; anything else there does not.
    assert_eq!(antigravity_tool(&step_metadata("run_command")).as_deref(), Some("run_command"));
    assert_eq!(antigravity_tool(&step_metadata("not a tool name")), None);
    assert_eq!(antigravity_tool(b"\xff\xff\xff"), None);
    assert_eq!(antigravity_tool(b""), None);
}

#[test]
fn antigravity_conversations_are_read_by_history_key_while_their_server_lives() {
    use SessionActivityState::*;
    let home = tempfile::tempdir().unwrap();
    antigravity_store(
        home.path(),
        77,
        &[
            ("idle", IDLE, &[(15, 3, "")]),
            ("thinking", RUNNING, &[(132, 3, "read_file"), (15, 8, "")]),
            ("tool", RUNNING, &[(15, 3, ""), (132, 2, "run_command")]),
            ("waiting", RUNNING, &[(132, 9, "run_command")]),
            ("between", RUNNING, &[(132, 3, "read_file")]),
            // The summary trails a turn that just started.
            ("started", IDLE, &[(15, 8, "")]),
            ("busy", "CASCADE_RUN_STATUS_BUSY", &[(15, 3, "")]),
        ],
    );
    let cache = Cache::default();
    cache.begin();
    let found = antigravity(home.path(), &Alive(vec![77]), &cache, cache::now_ms());
    cache.end();
    let state = |id: &str| (by_id(&found, id).state, by_id(&found, id).detail.clone());
    assert_eq!(found.len(), 7);
    assert!(found.iter().all(|activity| activity.source == "antigravity"));
    assert_eq!(state("idle"), (Idle, None));
    assert_eq!(state("thinking"), (Thinking, None));
    assert_eq!(state("tool"), (Tool, Some("run_command".into())));
    assert_eq!(state("waiting"), (WaitingForYou, Some("run_command".into())));
    assert_eq!(state("between"), (Thinking, None));
    assert_eq!(state("started"), (Thinking, None));
    assert_eq!(state("busy"), (Unknown, None));
    let facts = by_id(&found, "tool").facts.clone().unwrap();
    assert_eq!((&facts["status"], &facts["openTool"], &facts["serving"]), (&json!(RUNNING), &json!("run_command"), &json!(true)));
    assert!(by_id(&found, "idle").as_of_ms.is_some());
    // Nothing of the conversation's text, title, folders or the server's token.
    assert!(!serde_json::to_string(&found).unwrap().contains("secret"));

    // A status a dead server left says nothing about now; idle is still idle.
    let cache = Cache::default();
    cache.begin();
    let stale = antigravity(home.path(), &Alive(vec![]), &cache, cache::now_ms());
    assert_eq!(by_id(&stale, "tool").state, Unknown);
    assert_eq!(by_id(&stale, "started").state, Idle);
    assert_eq!(by_id(&stale, "idle").state, Idle);
    assert_eq!(by_id(&stale, "tool").facts.as_ref().unwrap()["serving"], false);
    // No Antigravity at all reports nothing.
    assert!(antigravity(tempfile::tempdir().unwrap().path(), &Alive(vec![]), &cache, 0).is_empty());
}

#[test]
fn an_antigravity_conversation_is_reread_only_when_its_database_changes() {
    let home = tempfile::tempdir().unwrap();
    antigravity_store(home.path(), 77, &[("a", RUNNING, &[(132, 2, "run_command")])]);
    let cache = Cache::default();
    let table = Alive(vec![77]);
    let poll = || {
        cache.begin();
        let found = antigravity(home.path(), &table, &cache, cache::now_ms());
        let stats = cache.stats();
        cache.end();
        (found, stats)
    };
    let (first, stats) = poll();
    assert_eq!((stats.read, stats.kept), (2, 0));
    let (second, stats) = poll();
    assert_eq!((stats.read, stats.kept), (0, 2));
    assert_eq!(first, second);
    // The step finishes and the summary follows: both are read again.
    std::thread::sleep(std::time::Duration::from_millis(20));
    antigravity_store(home.path(), 77, &[("a", IDLE, &[(132, 3, "run_command")])]);
    let (third, stats) = poll();
    assert_eq!(stats.kept, 0);
    assert_eq!(by_id(&third, "a").state, SessionActivityState::Idle);
}

fn cursor_row(id: &str, value: Value) -> Map<String, Value> {
    json!({"composerId": id, "isSubagent": 0, "value": value.to_string()})
        .as_object()
        .unwrap()
        .clone()
}

#[test]
fn a_cursor_header_says_waiting_running_or_idle() {
    use SessionActivityState::*;
    let read = |value: Value| cursor::header(&cursor_row("c1", value), None).unwrap().1;
    let idle = read(json!({"lastUpdatedAt": 50, "createdAt": 10, "name": "secret title", "unifiedMode": "agent"}));
    assert_eq!((idle.state, idle.as_of_ms), (Idle, Some(50)));
    assert_eq!(idle.facts["unifiedMode"], "agent");
    assert!(!idle.facts.contains_key("name"));
    let running = read(json!({"unfinishedRunAt": 100, "lastUpdatedAt": 120}));
    assert_eq!(running.bare(), Seen::of(Thinking, None));
    // A pending decision or plan is the person's, whatever the run marker says.
    let blocked = read(json!({"unfinishedRunAt": 100, "hasBlockingPendingActions": true}));
    assert_eq!(blocked.bare(), Seen::of(WaitingForYou, Some("approval or question")));
    let plan = read(json!({"hasPendingPlan": true, "hasBlockingPendingActions": false}));
    assert_eq!(plan.bare(), Seen::of(WaitingForYou, Some("plan approval")));
    let tool = cursor::header(&cursor_row("c1", json!({"unfinishedRunAt": 100})), Some("run_terminal_cmd")).unwrap().1;
    assert_eq!(tool.bare(), Seen::of(Tool, Some("run_terminal_cmd")));
    // A draft is no conversation; an id that could not name a file is none.
    assert!(cursor::header(&cursor_row("c1", json!({"isDraft": true})), None).is_none());
    assert!(cursor::header(&cursor_row("../x", json!({})), None).is_none());
    assert!(cursor::header(&json!({"composerId": "c1", "value": "not json"}).as_object().unwrap().clone(), None).is_none());
}

#[test]
fn a_cursor_run_marker_counts_only_while_the_conversation_is_written() {
    use SessionActivityState::*;
    let running = cursor::header(&cursor_row("c1", json!({"unfinishedRunAt": 1_000, "lastUpdatedAt": 2_000})), None).unwrap().1;
    assert_eq!(cursor::settle(running.clone(), 2_000 + cursor::RUN_MARKER_MS).state, Thinking);
    let stale = cursor::settle(running, 2_001 + cursor::RUN_MARKER_MS);
    assert_eq!((stale.state, &stale.facts["run_marker"]), (Unknown, &json!("stale")));
    // Waiting and idle are not a run marker's to withdraw.
    let waiting = cursor::header(&cursor_row("c1", json!({"hasPendingPlan": true, "lastUpdatedAt": 1})), None).unwrap().1;
    assert_eq!(cursor::settle(waiting, i64::MAX / 2).state, WaitingForYou);
    let idle = cursor::header(&cursor_row("c1", json!({"lastUpdatedAt": 1})), None).unwrap().1;
    assert_eq!(cursor::settle(idle, i64::MAX / 2).state, Idle);
}

#[test]
fn a_cursor_turn_record_and_the_editors_row_make_one_reading() {
    use SessionActivityState::*;
    assert_eq!(cursor::turn(&json!({"version": 1, "generation": "g"})).state, Thinking);
    assert_eq!(cursor::turn(&json!({"version": 1, "generation": "g", "ended": true})).state, Idle);
    // Another version, or no turn named, says nothing.
    assert_eq!(cursor::turn(&json!({"version": 2, "generation": "g"})).state, Unknown);
    assert_eq!(cursor::turn(&json!(["g"])).state, Unknown);
    let hooked = |ended: bool| cursor::turn(&json!({"version": 1, "generation": "g", "ended": ended}));
    let editor = |value: Value, tool: Option<&str>| cursor::header(&cursor_row("c1", value), tool).map(|(_, seen)| seen);
    // The editor's pending decision outranks the hooks' running turn.
    assert_eq!(cursor::combine(hooked(false), editor(json!({"hasBlockingPendingActions": true}), None)).state, WaitingForYou);
    // The hooks saw the turn end; the editor's marker trails.
    assert_eq!(cursor::combine(hooked(true), editor(json!({"unfinishedRunAt": 5}), None)).state, Idle);
    // The editor names the tool of a turn the hooks saw start.
    let tool = cursor::combine(hooked(false), editor(json!({"unfinishedRunAt": 5}), Some("grep")));
    assert_eq!((tool.state, tool.detail.as_deref(), &tool.facts["turn_ended"]), (Tool, Some("grep"), &json!(false)));
    assert_eq!(cursor::combine(hooked(false), editor(json!({}), None)).state, Thinking);
    // No hook record: the editor's row alone; neither: nothing was read.
    assert_eq!(cursor::combine(Seen::default(), editor(json!({}), None)).state, Idle);
    assert_eq!(cursor::combine(Seen::default(), None).facts["reader"], "missing");
    assert_eq!(cursor::combine(hooked(true), None).state, Idle);
}

/// A Cursor `state.vscdb` under `home` with `headers`, each `(id, subagent, value)`.
fn cursor_store(home: &Path, headers: &[(&str, i64, Value)]) -> rusqlite::Connection {
    let database = cursor::state_database(home);
    std::fs::create_dir_all(database.parent().unwrap()).unwrap();
    let db = rusqlite::Connection::open(&database).unwrap();
    db.execute_batch(
        "CREATE TABLE cursorDiskKV (key TEXT UNIQUE ON CONFLICT REPLACE, value BLOB);
         CREATE TABLE composerHeaders (composerId TEXT PRIMARY KEY, workspaceId TEXT, createdAt INTEGER,
            lastUpdatedAt INTEGER, isArchived INTEGER, isSubagent INTEGER, recency INTEGER, value TEXT);",
    )
    .unwrap();
    for (id, subagent, value) in headers {
        db.execute(
            "INSERT INTO composerHeaders VALUES (?1, 'w', 1, ?2, 0, ?3, ?2, ?4)",
            rusqlite::params![id, value["lastUpdatedAt"].as_i64(), subagent, value.to_string()],
        )
        .unwrap();
    }
    db
}

#[test]
fn cursor_conversations_are_read_from_the_editors_store_by_history_key() {
    use SessionActivityState::*;
    let home = tempfile::tempdir().unwrap();
    let now = cache::now_ms();
    let db = cursor_store(
        home.path(),
        &[
            ("idle", 0, json!({"lastUpdatedAt": now - 1_000, "name": "secret title"})),
            ("tool", 0, json!({"lastUpdatedAt": now - 1_000, "unfinishedRunAt": now - 5_000})),
            ("thinking", 0, json!({"lastUpdatedAt": now - 1_000, "unfinishedRunAt": now - 5_000})),
            ("cut-off", 0, json!({"lastUpdatedAt": now - 3_600_000, "unfinishedRunAt": now - 3_700_000})),
            ("asks", 0, json!({"lastUpdatedAt": now - 3_600_000, "hasBlockingPendingActions": true})),
            ("old", 0, json!({"lastUpdatedAt": now - WINDOW_MS - 1_000})),
            ("child", 1, json!({"lastUpdatedAt": now - 1_000})),
            ("draft", 0, json!({"lastUpdatedAt": now, "isDraft": true})),
        ],
    );
    for (composer, status) in [("tool", "loading"), ("thinking", "completed")] {
        db.execute(
            "INSERT INTO cursorDiskKV VALUES (?1, ?2)",
            rusqlite::params![
                format!("composerData:{composer}"),
                json!({"text": "secret draft", "fullConversationHeadersOnly": [{"bubbleId": "b1", "type": 1}, {"bubbleId": "b2", "type": 2}]}).to_string()
            ],
        )
        .unwrap();
        db.execute(
            "INSERT INTO cursorDiskKV VALUES (?1, ?2)",
            rusqlite::params![
                format!("bubbleId:{composer}:b2"),
                json!({"toolFormerData": {"status": status, "name": "run_terminal_cmd", "rawArgs": "secret command"}}).to_string()
            ],
        )
        .unwrap();
    }
    drop(db);
    let cache = Cache::default();
    cache.begin();
    let rows = cursor::rows(home.path(), &cache);
    let found = cursor::history(&rows, now);
    let state = |id: &str| {
        let activity = found.iter().find(|activity| activity.session_id == id).unwrap();
        (activity.state, activity.detail.clone())
    };
    assert!(found.iter().all(|activity| activity.source == "cursor"));
    assert_eq!(found.len(), 5);
    assert_eq!(state("idle"), (Idle, None));
    assert_eq!(state("tool"), (Tool, Some("run_terminal_cmd".into())));
    assert_eq!(state("thinking"), (Thinking, None));
    assert_eq!(state("cut-off"), (Unknown, None));
    assert_eq!(state("asks"), (WaitingForYou, Some("approval or question".into())));
    assert!(!serde_json::to_string(&found).unwrap().contains("secret"));
    // The store is one reading, kept until it changes.
    assert_eq!(cache.stats().read, 1);
    cursor::rows(home.path(), &cache);
    assert_eq!((cache.stats().read, cache.stats().kept), (1, 1));
    // An older Cursor without the table, or no Cursor, reports nothing.
    assert!(cursor::rows(tempfile::tempdir().unwrap().path(), &cache).is_empty());
}

#[test]
fn a_copilot_turn_ends_at_the_turn_end_of_a_reply_without_tools() {
    use SessionActivityState::*;
    let event = |kind: &str, data: Value| json!({"type": kind, "data": data, "timestamp": "t"});
    let mut events = vec![event("session.start", json!({"sessionId": "s"}))];
    assert_eq!(copilot_state(&jsonl(&events)).state, Unknown);
    events.push(event("user.message", json!({"content": "secret prompt"})));
    assert_eq!(copilot_state(&jsonl(&events)).bare(), Seen::of(Thinking, None));
    events.extend([
        event("assistant.message", json!({"toolRequests": [{"toolCallId": "a"}], "content": "secret"})),
        event("tool.execution_start", json!({"toolCallId": "a", "toolName": "bash", "arguments": {"command": "secret"}})),
    ]);
    let tool = copilot_state(&jsonl(&events));
    assert_eq!(tool.bare(), Seen::of(Tool, Some("bash")));
    // The round's end is not the turn's while its reply asked for a tool.
    events.push(event("assistant.turn_end", json!({"turnId": "1"})));
    assert_eq!(copilot_state(&jsonl(&events)).state, Tool);
    events.push(event("tool.execution_complete", json!({"toolCallId": "a", "success": true})));
    assert_eq!(copilot_state(&jsonl(&events)).bare(), Seen::of(Thinking, None));
    events.extend([
        event("assistant.message", json!({"phase": "final_answer", "toolRequests": [], "content": "secret answer"})),
        event("assistant.turn_end", json!({"turnId": "2"})),
    ]);
    let idle = copilot_state(&jsonl(&events));
    assert_eq!(idle.state, Idle);
    assert_eq!((&idle.facts["last_event_type"], &idle.facts["phase"]), (&json!("assistant.turn_end"), &json!("final_answer")));
    assert!(!Value::Object(idle.facts).to_string().contains("secret"));
    // A cancelled turn is over, whatever was open.
    let aborted = jsonl(&[
        event("user.message", json!({})),
        event("tool.execution_start", json!({"toolCallId": "a", "toolName": "bash"})),
        event("abort", json!({})),
    ]);
    assert_eq!(copilot_state(&aborted).bare(), Seen::of(Idle, None));
}

#[test]
fn a_pi_turn_ends_with_a_reply_that_did_not_stop_for_tools() {
    use SessionActivityState::*;
    let message = |value: Value| json!({"type": "message", "timestamp": "t", "message": value});
    let header = json!({"type": "session", "version": 3, "id": "s1", "cwd": "/secret"});
    assert_eq!(pi_state(&jsonl(&[header.clone()])).state, Unknown);
    let mut entries = vec![header, message(json!({"role": "user", "content": "secret prompt"}))];
    assert_eq!(pi_state(&jsonl(&entries)).bare(), Seen::of(Thinking, None));
    entries.push(message(json!({"role": "assistant", "stopReason": "toolUse", "model": "m",
        "content": [{"type": "text", "text": "secret"}, {"type": "toolCall", "id": "c1", "name": "bash", "arguments": {"command": "secret"}}]})));
    let tool = pi_state(&jsonl(&entries));
    assert_eq!(tool.bare(), Seen::of(Tool, Some("bash")));
    entries.push(message(json!({"role": "toolResult", "toolCallId": "c1", "isError": false, "content": "secret output"})));
    assert_eq!(pi_state(&jsonl(&entries)).bare(), Seen::of(Thinking, None));
    entries.push(message(json!({"role": "assistant", "stopReason": "stop", "content": [{"type": "text", "text": "secret"}]})));
    let idle = pi_state(&jsonl(&entries));
    assert_eq!((idle.state, &idle.facts["stopReason"], &idle.facts["model"]), (Idle, &json!("stop"), &json!("m")));
    assert!(!Value::Object(idle.facts).to_string().contains("secret"));
    // A reply cut short ends the turn too, with its call never answered.
    let aborted = jsonl(&[message(json!({"role": "assistant", "stopReason": "aborted",
        "content": [{"type": "toolCall", "id": "c9", "name": "bash"}]}))]);
    assert_eq!(pi_state(&aborted).bare(), Seen::of(Idle, None));
}

#[test]
fn a_pi_session_is_found_by_its_header_id() {
    let home = tempfile::tempdir().unwrap();
    let config = agent_relay_node::relay::pi::PiConfig::from_env(&|_| None, home.path());
    let folder = config.agent_dir.join("sessions/--work--");
    std::fs::create_dir_all(&folder).unwrap();
    let session = |id: &str, reply: &str| {
        format!(
            "{}\n{}\n",
            json!({"type": "session", "version": 3, "id": id}),
            json!({"type": "message", "message": {"role": "assistant", "stopReason": reply, "content": []}})
        )
    };
    std::fs::write(folder.join("2026-11-01_s1.jsonl"), session("s1", "stop")).unwrap();
    // A file named after the session whose header names another is not it.
    std::fs::write(folder.join("2026-11-02_s2.jsonl"), session("other", "stop")).unwrap();
    let cache = Cache::default();
    cache.begin();
    let found = pi(&config, &cache, "s1");
    assert_eq!(found.state, SessionActivityState::Idle);
    assert!(found.as_of_ms.is_some());
    assert_eq!(pi(&config, &cache, "s2").facts["reader"], "missing");
    assert_eq!(pi(&config, &cache, "../s1").facts["reader"], "missing");
}

#[test]
fn a_muse_run_ends_at_its_terminal_event() {
    use SessionActivityState::*;
    let run = |run_id: &str, event: Value| {
        json!({"record_type": "event", "payload_type": "runtime.session", "sequence": 1, "recorded_at": "t",
            "payload": {"kind": "run", "run_id": run_id, "event": event}})
    };
    let mut records = vec![
        json!({"payload_type": "runtime.session.metadata", "payload": {"kind": "run"}}),
        run("r1", json!({"kind": "started", "prompt": "secret prompt"})),
    ];
    assert_eq!(muse_state(&jsonl(&records)).bare(), Seen::of(Thinking, None));
    records.push(run("r1", json!({"kind": "assistant_tool_calls_committed",
        "tool_calls": [{"call_id": "c1", "name": "write_file", "args": "{\"body\":\"secret\"}"}]})));
    assert_eq!(muse_state(&jsonl(&records)).bare(), Seen::of(Tool, Some("write_file")));
    records.push(run("r1", json!({"kind": "tool_batch_effect", "record": {"call_id": "c1", "outcome": {"kind": "completed"}}})));
    assert_eq!(muse_state(&jsonl(&records)).bare(), Seen::of(Tool, Some("write_file")));
    records.push(run("r1", json!({"kind": "tool_result_batch_committed"})));
    assert_eq!(muse_state(&jsonl(&records)).bare(), Seen::of(Thinking, None));
    records.push(run("r1", json!({"kind": "terminal", "terminal": "failed", "reason": "secret reason", "turn_duration_ms": 9})));
    // The ended run's own bookkeeping, and another kind of record, start nothing.
    records.push(run("r1", json!({"kind": "resource_usage_sampled"})));
    records.push(json!({"payload_type": "runtime.session", "payload": {"kind": "task", "run_id": "r1", "event": {"kind": "started"}}}));
    let idle = muse_state(&jsonl(&records));
    assert_eq!((idle.state, &idle.facts["terminal"], &idle.facts["last_run_event"]), (Idle, &json!("failed"), &json!("terminal")));
    assert!(!Value::Object(idle.facts).to_string().contains("secret"));
    records.push(run("r2", json!({"kind": "started"})));
    assert_eq!(muse_state(&jsonl(&records)).state, Thinking);
    assert_eq!(muse_state(b""), Seen::default());
}

#[test]
fn an_opencode_row_busy_after_idle_has_a_turn_running() {
    use SessionActivityState::*;
    let row = |value: Value| opencode_row(value.as_object().unwrap());
    let busy = row(json!({"time_busy": 30, "time_idle": 20, "idle_outcome": "succeeded"}));
    assert_eq!((busy.state, busy.as_of_ms), (Thinking, Some(30)));
    assert_eq!(row(json!({"time_busy": 10})).state, Thinking);
    assert_eq!(row(json!({"time_busy": 10, "time_idle": 10, "idle_outcome": "interrupted"})).state, Idle);
    // Idle without an outcome, or a row that never ran, says nothing.
    assert_eq!(row(json!({"time_busy": 10, "time_idle": 20})).state, Unknown);
    assert_eq!(row(json!({})).state, Unknown);
}

#[test]
fn a_request_body_line_is_not_read_for_calls() {
    let blob = json!({"type": "api-request-blob", "message": {"role": "assistant", "content": [{"type": "tool_use", "id": "old", "name": "Bash"}]}});
    let call = json!({"type": "assistant", "message": {"content": [{"type": "tool_use", "id": "a", "name": "Read"}]}});
    let result = json!({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": "a"}]}});
    assert_eq!(claude_open_tool(&jsonl(&[call.clone(), blob.clone()])).as_deref(), Some("Read"));
    assert_eq!(claude_open_tool(&jsonl(&[call, result, blob])), None);
}

#[test]
fn one_call_reads_a_bounded_number_of_changed_sessions() {
    let dir = tempfile::tempdir().unwrap();
    let cache = Cache::default();
    let total = cache::FRESH_READS + 6;
    let files: Vec<PathBuf> = (0..total)
        .map(|index| {
            let path = dir.path().join(format!("{index}.json"));
            std::fs::write(&path, "1").unwrap();
            path
        })
        .collect();
    let poll = || {
        cache.begin();
        let seen: Vec<Seen> = files
            .iter()
            .enumerate()
            .map(|(index, path)| {
                cache.seen(&format!("k{index}"), &[path.as_path()], || Seen::of(SessionActivityState::Idle, None))
            })
            .collect();
        let stats = cache.stats();
        cache.end();
        (seen, stats)
    };
    // The first call reads its budget; the rest say they were put off.
    let (seen, stats) = poll();
    assert_eq!((stats.read, stats.deferred, stats.kept), (cache::FRESH_READS, 6, 0));
    assert_eq!(seen[total - 1].facts["reader"], "deferred");
    assert_eq!(seen[total - 1].state, SessionActivityState::Unknown);
    // The next reads them; after that nothing is read until a file changes.
    let (seen, stats) = poll();
    assert_eq!((stats.read, stats.deferred, stats.kept), (6, 0, cache::FRESH_READS));
    assert!(seen.iter().all(|seen| seen.state == SessionActivityState::Idle));
    assert_eq!(poll().1, cache::CallStats { kept: total, read: 0, deferred: 0 });
    std::thread::sleep(std::time::Duration::from_millis(20));
    std::fs::write(&files[3], "22").unwrap();
    assert_eq!(poll().1, cache::CallStats { kept: total - 1, read: 1, deferred: 0 });
    // A session no call asks for is forgotten.
    cache.begin();
    cache.end();
    assert_eq!(poll().1.read, cache::FRESH_READS);
}

#[test]
fn a_listed_session_with_no_turn_record_is_running_and_says_nothing_was_read() {
    let home = tempfile::tempdir().unwrap();
    let config = LocalConfig::from_env(&|_| None, home.path());
    let session = |kind, id: &str| DiscoveredSession {
        target: Target::new(kind, id),
        title: "secret title".into(),
        directory: None,
        updated_at_ms: None,
        host: None,
        live: true,
        holder: None,
    };
    let sessions = [
        session(SessionKind::Devin, "d1"),
        session(SessionKind::ClaudeCloud, "c1"),
        session(SessionKind::OpenClaw, "o1"),
        session(SessionKind::Hermes, "h1"),
        session(SessionKind::Copilot, "p1"),
        session(SessionKind::CursorCli, "u1"),
        session(SessionKind::MuseOpen, "m1"),
        session(SessionKind::Pi, "i1"),
    ];
    let read = read(&config, &Alive(vec![]), &sessions);
    assert_eq!(read.sessions.len(), sessions.len());
    assert!(read.history.is_empty());
    for (activity, reader) in read.sessions.iter().zip(["none", "none", "none", "none", "missing", "missing", "missing", "missing"]) {
        // Listed, so it runs; what its turn does is not recorded.
        assert_eq!(activity.state, SessionActivityState::Running, "{:?}", activity.target);
        let facts = activity.facts.as_ref().unwrap();
        assert_eq!(facts["reader"], reader, "{:?}", activity.target);
        assert_eq!(facts["state_from"], "listing");
    }
    assert!(!serde_json::to_string(&read).unwrap().contains("secret"));
}

/// Codex writes its database for every thread it runs. A reading of one
/// thread that waited on that file was read again whenever any other
/// thread moved, which with enough threads left none of them ever read.
#[test]
fn a_write_to_codexs_database_rereads_no_rollout() {
    let home = tempfile::tempdir().unwrap();
    let config = LocalConfig::from_env(&|_| None, home.path());
    std::fs::create_dir_all(&config.codex.sqlite_home).unwrap();
    let database = config.codex.sqlite_home.join("state_5.sqlite");
    let db = rusqlite::Connection::open(&database).unwrap();
    db.execute_batch("CREATE TABLE threads (id TEXT PRIMARY KEY, rollout_path TEXT, archived INTEGER, title TEXT)").unwrap();
    let threads: Vec<String> = (0..30).map(|n| format!("01a1ea7a-1612-7c03-8262-{n:012}")).collect();
    let mut sessions = Vec::new();
    for (index, thread) in threads.iter().enumerate() {
        let rollout = home.path().join(format!("rollout-{thread}.jsonl"));
        let kind = if index % 2 == 0 { "task_started" } else { "task_complete" };
        let event = json!({"type": "event_msg", "payload": {"type": kind, "turn_id": "t"}});
        std::fs::write(&rollout, format!("{event}\n")).unwrap();
        db.execute("INSERT INTO threads VALUES (?1, ?2, 0, 'x')", (thread, rollout.to_str().unwrap())).unwrap();
        sessions.push(DiscoveredSession {
            target: Target::new(SessionKind::Codex, thread.as_str()),
            title: String::new(),
            directory: None,
            updated_at_ms: None,
            host: None,
            live: true,
            holder: None,
        });
    }
    let cache = Cache::unbounded();
    let read = |cache: &Cache| read_with(&config, &Alive(vec![]), &sessions, cache, 0);
    let first = read(&cache);
    // The table once, then each rollout.
    assert_eq!(cache.stats().read, 1 + threads.len());
    let states = |read: &SessionActivities| read.sessions.iter().map(|s| s.state).collect::<Vec<_>>();
    use SessionActivityState::{Idle, Thinking};
    assert_eq!(states(&first)[..2], [Thinking, Idle]);
    assert!(!serde_json::to_string(&first).unwrap().contains("rollout_path"), "a path is never sent");

    // Another thread's row moves: the table is read again, no rollout is.
    db.execute("UPDATE threads SET archived = 1 WHERE id = ?1", [&threads[1]]).unwrap();
    let second = read(&cache);
    assert_eq!((cache.stats().read, cache.stats().kept), (1, threads.len()));
    assert_eq!(states(&second), states(&first));
    assert_eq!(second.sessions[1].lifecycle.as_ref().unwrap().archived, Some(true));

    // One rollout grows: that one is read.
    let ended = json!({"type": "event_msg", "payload": {"type": "task_complete", "turn_id": "t"}});
    let mut file = std::fs::OpenOptions::new().append(true).open(home.path().join(format!("rollout-{}.jsonl", threads[0]))).unwrap();
    std::io::Write::write_all(&mut file, format!("{ended}\n").as_bytes()).unwrap();
    drop(file);
    let third = read(&cache);
    assert_eq!(cache.stats().read, 1);
    assert_eq!(third.sessions[0].state, Idle);
}

#[test]
fn a_codex_thread_whose_rollout_is_compressed_is_idle() {
    let folder = tempfile::tempdir().unwrap();
    let rollout = folder.path().join("rollout-t1.jsonl");
    let row = |path: &Path| Seen::default().fact(ROLLOUT_PATH, json!(path.to_str().unwrap()));
    // Neither the rollout nor a compressed one: nothing is known.
    assert!(codex_compressed(Some(&row(&rollout))).is_none());
    assert!(codex_compressed(None).is_none());
    std::fs::write(folder.path().join("rollout-t1.jsonl.zst"), b"zstd").unwrap();
    let seen = codex_compressed(Some(&row(&rollout))).unwrap();
    assert_eq!(seen.state, SessionActivityState::Idle);
    assert_eq!(seen.facts["rollout"], "compressed");
    assert!(seen.as_of_ms.is_some());
}

#[test]
fn a_reading_put_off_is_not_read_rather_than_running() {
    let session = DiscoveredSession {
        target: Target::new(SessionKind::Codex, "c1"),
        title: String::new(),
        directory: None,
        updated_at_ms: None,
        host: None,
        live: true,
        holder: None,
    };
    let deferred = settled(Seen::unread("deferred"), &session, 0);
    assert_eq!(deferred.state, SessionActivityState::Unknown);
    assert!(!deferred.facts.contains_key("state_from"));
    assert_eq!(settled(Seen::unread("missing"), &session, 0).state, SessionActivityState::Running);
}

#[test]
fn a_devin_cloud_session_runs_only_while_recently_active() {
    let cloud = |updated_at_ms| DiscoveredSession {
        target: Target::new(SessionKind::Devin, "d1"),
        title: String::new(),
        directory: None,
        updated_at_ms,
        host: Some("Devin Cloud".into()),
        live: true,
        holder: None,
    };
    let now = 1_800_000_000_000;
    let window = DEVIN_CLOUD_ACTIVE_WINDOW_MS;
    use SessionActivityState::{Idle, Running};
    for (updated, state) in [
        (Some(now), Running),
        (Some(now - window), Running),
        (Some(now - window - 1), Idle),
        // A local clock running slow still counts; further ahead proves nothing.
        (Some(now + window), Running),
        (Some(now + window + 1), Idle),
        (None, Idle),
    ] {
        assert_eq!(without_a_record(&cloud(updated), now), state, "{updated:?}");
    }
    // A `devin` process on this computer is listed because it runs.
    let mut local = cloud(None);
    local.host = None;
    assert_eq!(without_a_record(&local, now), Running);
}

#[test]
fn a_history_reading_without_a_state_ends_unless_its_app_serves_it() {
    let mut served = Seen::default().fact("serving", json!(true)).into_history("antigravity", "a".into());
    settle_history(&mut served);
    assert_eq!(served.state, SessionActivityState::Running);
    let mut gone = Seen::default().fact("serving", json!(false)).into_history("antigravity", "b".into());
    settle_history(&mut gone);
    assert_eq!(gone.state, SessionActivityState::Ended);
    assert_eq!(gone.facts.unwrap()["state_from"], "listing");
    let mut bare = Seen::default().into_history("cursor", "c".into());
    settle_history(&mut bare);
    assert_eq!(bare.state, SessionActivityState::Ended);
    let mut known = Seen::of(SessionActivityState::Tool, Some("bash")).into_history("cursor", "d".into());
    settle_history(&mut known);
    assert_eq!((known.state, known.facts), (SessionActivityState::Tool, None));
}

#[test]
fn history_activity_and_coverage_have_their_wire_shapes() {
    let activity = Seen::of(SessionActivityState::Tool, Some("bash")).into_history("cursor", "c1".into());
    assert_eq!(
        serde_json::to_value(&activity).unwrap(),
        json!({"source": "cursor", "session_id": "c1", "state": "tool", "detail": "bash"})
    );
    // A result with no history-keyed session is the earlier result.
    assert_eq!(serde_json::to_value(SessionActivities::default()).unwrap(), json!({"sessions": []}));
    let earlier: SessionActivities = serde_json::from_value(json!({"sessions": []})).unwrap();
    assert!(earlier.history.is_empty());
    let coverage = coverage::all();
    let source = |name: &str| coverage.sources.iter().find(|source| source.source == name).unwrap();
    // Every source session history knows is accounted for, and the remote ones.
    for known in ai_hist::Source::ALL {
        source(known.as_str());
    }
    for remote in ["claude-web", "devin-cloud", "cursor-cloud"] {
        assert!(source(remote).states.is_empty());
    }
    assert_eq!(source("antigravity").keyed_by, ["history"]);
    assert_eq!(source("cursor").keyed_by, ["target", "history"]);
    assert!(source("devin").states.is_empty() && !source("devin").signal.is_empty());
    assert_eq!(serde_json::to_value(source("opencode")).unwrap()["states"], json!(["thinking", "idle"]));
}

/// Reads this computer's real stores, read-only, and prints what one call
/// costs cold and warm. Not a test of anything: run it by name.
#[test]
#[ignore = "reads this computer's real agent stores; run by name to measure"]
fn measure_on_this_computer() {
    use std::time::Instant;
    let home = PathBuf::from(std::env::var_os("HOME").unwrap());
    let config = LocalConfig::from_env(&|key| std::env::var(key).ok(), &home);
    let table = agent_relay_node::relay::process::SystemProcesses::default();
    let mut sessions: Vec<DiscoveredSession> = Vec::new();
    let mut add = |kind, id: String| {
        sessions.push(DiscoveredSession {
            target: Target::new(kind, id),
            title: String::new(),
            directory: None,
            updated_at_ms: None,
            host: None,
            live: true,
            holder: None,
        })
    };
    for session in claude::terminal_sessions(&config.claude, &table) {
        add(SessionKind::ClaudeTerminal, session.session_id);
    }
    let ids = |database: PathBuf, query: &str| -> Vec<String> {
        sqlite_rows(&database, query, &[], 500)
            .unwrap_or_default()
            .iter()
            .filter_map(|row| row.get("id")?.as_str().map(str::to_string))
            .collect()
    };
    let limit: usize = std::env::var("MEASURE_CODEX").ok().and_then(|n| n.parse().ok()).unwrap_or(40);
    for id in ids(
        config.codex.sqlite_home.join("state_5.sqlite"),
        &format!("SELECT id FROM threads ORDER BY updated_at DESC LIMIT {limit}"),
    ) {
        add(SessionKind::Codex, id);
    }
    for id in ids(config.opencode.data_dir.join("opencode.db"), "SELECT id FROM session_v2") {
        add(SessionKind::OpenCode, id);
    }
    if let Ok(folders) = std::fs::read_dir(config.grok.home.join("sessions")) {
        for folder in folders.flatten() {
            for session in std::fs::read_dir(folder.path()).into_iter().flatten().flatten() {
                if session.path().join("events.jsonl").is_file() {
                    add(SessionKind::Grok, session.file_name().to_string_lossy().into_owned());
                }
            }
        }
    }
    let cache = Cache::default();
    let mut timings = Vec::new();
    let mut last = SessionActivities::default();
    let calls = if std::env::var_os("MEASURE_UNCACHED").is_some() { 8 } else { 40 };
    for call in 0..calls {
        let started = Instant::now();
        // `MEASURE_UNCACHED=1`: every call reads everything, as before the cache.
        last = if std::env::var_os("MEASURE_UNCACHED").is_some() {
            read(&config, &table, &sessions)
        } else {
            read_with(&config, &table, &sessions, &cache, cache::now_ms())
        };
        let took = started.elapsed();
        if call < 4 {
            println!("call {call}: {:?} {:?}", took, cache.stats());
        }
        timings.push(took);
        if call >= 4 {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
    let mut warm: Vec<_> = timings[4..].to_vec();
    warm.sort();
    println!(
        "sessions {} history {} | warm median {:?} p90 {:?} max {:?}",
        last.sessions.len(),
        last.history.len(),
        warm[warm.len() / 2],
        warm[warm.len() * 9 / 10],
        warm[warm.len() - 1]
    );
    println!("bytes {}", serde_json::to_string(&last).unwrap().len());
    let mut states: std::collections::BTreeMap<String, usize> = Default::default();
    for activity in &last.sessions {
        *states.entry(format!("{:?} {:?}", activity.target.kind, activity.state)).or_default() += 1;
    }
    for activity in &last.history {
        *states.entry(format!("history:{} {:?}", activity.source, activity.state)).or_default() += 1;
    }
    println!("{states:#?}");
    for activity in last.history.iter().filter(|a| !matches!(a.state, SessionActivityState::Idle)) {
        println!("{} {:?} {:?}", activity.source, activity.state, activity.detail);
    }
    for activity in last.sessions.iter().filter(|a| matches!(a.state, SessionActivityState::Tool | SessionActivityState::WaitingForYou | SessionActivityState::Thinking)) {
        println!("{:?} {:?} {:?}", activity.target.kind, activity.state, activity.detail);
    }
}
