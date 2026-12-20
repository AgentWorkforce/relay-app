use super::conversation::*;
use super::*;
use serde_json::json;

const ORIGINAL: &str = "01a2930b-01cc-71e2-a623-1fd34090db2a";

fn record(kind: &str, id: &str, revision: &str, payload: Value) -> Value {
    json!({"machineId": "m-1", "kind": kind, "originId": "o-1", "recordId": id,
           "revision": revision, "operation": "upsert", "payload": payload})
}
fn said(id: &str, role: &str, at: i64, text: &str) -> Value {
    record(
        "session_event",
        id,
        "1",
        json!({"event_uid": id, "message_id": id, "ts_ms": at, "role": role, "kind": "text",
               "text": text, "cwd": "/far/project", "agent_version": "9.9.9"}),
    )
}
fn call(id: &str, at: i64, name: &str, arguments: &str) -> Value {
    record(
        "tool_call",
        &format!("c-{id}"),
        "1",
        json!({"tool_use_id": id, "name": name, "args_json": arguments, "ts_ms": at}),
    )
}
fn result(id: &str, at: i64, text: &str) -> Value {
    record(
        "session_event",
        &format!("r-{id}"),
        "1",
        json!({"event_uid": format!("r-{id}"), "ts_ms": at, "role": "tool_result",
               "kind": "tool_result", "tool_use_id": id, "text": text, "result_status": "completed"}),
    )
}
fn with(mut record: Value, fields: Value) -> Value {
    for (name, value) in fields.as_object().unwrap() {
        record["payload"][name] = value.clone();
    }
    record
}
fn conversation(pages: &[&[Value]]) -> Conversation {
    let mut records = Records::default();
    pages.iter().for_each(|page| records.add(page));
    Conversation::from_records(records)
}
/// Each item in short: `>` a person, `<` the agent, `name=result` a call.
fn short(conversation: &Conversation) -> Vec<String> {
    conversation
        .items
        .iter()
        .map(|item| match item {
            Item::Person { text, .. } => format!(">{text}"),
            Item::Agent { text, .. } => format!("<{text}"),
            Item::Calls(calls) => calls
                .iter()
                .map(|call| format!("{}={}", call.name, call.result))
                .collect::<Vec<_>>()
                .join("+"),
        })
        .collect()
}
fn folder() -> (tempfile::TempDir, files::Homes, PathBuf) {
    let root = tempfile::tempdir().unwrap();
    let project = root.path().join("my project");
    std::fs::create_dir(&project).unwrap();
    let homes = files::Homes::new(root.path(), None, None);
    (
        root,
        homes,
        files::project_folder(project.to_str().unwrap()).unwrap(),
    )
}
fn restored(tool: Tool, page: &[Value]) -> (tempfile::TempDir, SessionContinued, Vec<Value>) {
    let (root, homes, project) = folder();
    let mut records = Records::default();
    records.add(page);
    let done = restore(tool, ORIGINAL, records, &project, &homes).unwrap();
    let file = walk(root.path())
        .into_iter()
        .find(|path| path.to_string_lossy().contains(&done.session_id))
        .unwrap();
    let lines = std::fs::read_to_string(file)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    (root, done, lines)
}
fn walk(folder: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(folder)
        .unwrap()
        .flat_map(|entry| {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(&path)
            } else {
                vec![path]
            }
        })
        .collect()
}

#[test]
fn the_newest_revision_wins_across_pages_and_a_delete_removes_it() {
    let newer = |id: &str, revision: &str, text: &str| {
        let mut record = said(id, "user", 1, text);
        record["revision"] = json!(revision);
        record
    };
    let mut gone = said("b", "user", 2, "");
    gone["revision"] = json!(3);
    gone["operation"] = json!("delete");
    let done = conversation(&[
        &[newer("a", "10", "new"), said("b", "user", 2, "secret")],
        // Compared as numbers: "9" is older than "10".
        &[newer("a", "9", "old"), gone, said("b", "user", 2, "secret")],
    ]);
    assert_eq!(short(&done), [">new"]);
}

#[test]
fn the_tools_own_messages_subagents_and_second_copies_are_left_out() {
    let mut twice = said("u", "user", 1, "hello");
    twice["machineId"] = json!("m-2");
    let done = conversation(&[&[
        said("u", "user", 1, "hello"),
        twice,
        with(
            said("a", "user", 2, "setup"),
            json!({"message_id": "s:sha256:5585"}),
        ),
        with(
            said("b", "user", 2, "reminder"),
            json!({"control_kind": "system_reminder"}),
        ),
        with(said("c", "user", 2, "meta"), json!({"is_meta": 1})),
        with(
            said("d", "assistant", 2, "from a subagent"),
            json!({"is_sidechain": 1}),
        ),
        with(
            said("e", "assistant", 2, "reasoning"),
            json!({"kind": "thinking"}),
        ),
        with(call("t", 2, "Bash", "{}"), json!({"message_id": "d"})),
        with(
            said("f", "assistant", 3, "hi"),
            json!({"is_meta": 0, "is_sidechain": 0, "control_kind": null}),
        ),
    ]]);
    assert_eq!(short(&done), [">hello", "<hi"]);
    assert_eq!(done.unfinished_calls, 0);
}

#[test]
fn calls_keep_their_results_beside_them() {
    let done = conversation(&[&[
        said("u", "user", 1, "go"),
        call("a", 2, "Read", "{}"),
        call("b", 3, "Grep", "{}"),
        said("u2", "user", 4, "also this"),
        result("b", 5, "B"),
        result("a", 6, "A"),
        call("c", 7, "Bash", "{}"),
    ]]);
    // Two at once are one message; the unfinished one says so.
    let shown = short(&done);
    assert_eq!(shown[..3], [">go", "Read=A+Grep=B", ">also this"]);
    assert!(shown[3].starts_with("Bash=[No result was uploaded"));
    assert_eq!(
        (done.unfinished_calls, done.restored, done.omitted),
        (1, 8, 0)
    );
}

#[test]
fn commands_inside_a_codex_exec_call_are_not_calls_of_their_own() {
    let outer = call("call_1", 10, "exec", r#"{"input":"text(1)"}"#);
    let done = conversation(&[&[
        outer,
        call("exec-9", 11, "exec_command", r#"{"cmd":"ls"}"#),
        result("exec-9", 11, "inner"),
        result("call_1", 12, "outer"),
        call("exec-8", 20, "exec_command", r#"{"cmd":"ls"}"#),
        result("exec-8", 21, "alone"),
    ]]);
    assert_eq!(short(&done), ["exec=outer", "exec_command=alone"]);
}

#[test]
fn a_long_session_starts_at_its_last_summary_or_the_newest_part_that_fits() {
    let summary = "This session is being continued from a previous conversation that ran out";
    let compacted = conversation(&[&[
        said("1", "user", 1, "old"),
        said("2", "user", 2, summary),
        said("3", "assistant", 3, "ok"),
        said("4", "user", 4, &format!("{summary}, again")),
        said("5", "assistant", 5, "done"),
    ]]);
    assert_eq!(
        short(&compacted),
        [format!(">{summary}, again"), "<done".into()]
    );
    assert_eq!((compacted.omitted, compacted.restored), (3, 2));

    let big = "x".repeat(MAX_HISTORY_BYTES / 4);
    let mut rows = Vec::new();
    for turn in 0..10 {
        rows.push(said(
            &format!("u{turn}"),
            "user",
            turn * 10,
            &format!("ask {turn}"),
        ));
        rows.push(call(&format!("t{turn}"), turn * 10 + 1, "Read", "{}"));
        rows.push(result(&format!("t{turn}"), turn * 10 + 2, &big));
    }
    let long = conversation(&[&rows]);
    let shown = short(&long);
    assert_eq!(shown[0], ">ask 7");
    assert!(shown[5].starts_with("Read=xxx"), "the newest step is kept");
    assert_eq!((long.restored, long.omitted), (9, 21));

    // One step larger than the whole allowance is still kept.
    let huge = conversation(&[&[
        said("u", "user", 1, "ask"),
        said("a", "assistant", 2, &"y".repeat(MAX_HISTORY_BYTES + 1)),
    ]]);
    assert_eq!((huge.items.len(), huge.omitted), (1, 1));
}

#[test]
fn a_claude_copy_is_a_new_session_linked_to_the_original() {
    let (root, done, lines) = restored(
        Tool::Claude,
        &[
            said("u", "user", 1000, "read it"),
            call("toolu_1", 2000, "Read", r#"{"file_path":"/far/project/a"}"#),
            call("toolu_2", 2000, "Bash", "cut off by scrubb"),
            result("toolu_1", 3000, "A"),
            result("toolu_2", 3000, "B"),
            said("a", "assistant", 4000, "done"),
        ],
    );
    assert_ne!(done.session_id, ORIGINAL);
    assert_eq!(done.command.args, ["--resume", &done.session_id]);
    assert_eq!(done.command.executable, "claude");
    assert_eq!(done.command.environment, Some(Default::default()));
    assert!(done.command.cwd.ends_with("my project"));
    assert_eq!(lines.len(), 7);
    assert_eq!(lines[0]["continuedFromSessionId"], ORIGINAL);
    assert_eq!(lines[0]["timestamp"], "1970-01-01T00:00:01.000Z");
    let mut parent = Value::Null;
    for line in &lines {
        assert_eq!(line["parentUuid"], parent);
        assert_eq!(line["sessionId"], json!(done.session_id));
        assert_eq!(line["cwd"], json!(done.command.cwd));
        assert_eq!(line["version"], "9.9.9");
        parent = line["uuid"].clone();
    }
    // Calls made together are one message, each with an object for input.
    assert_eq!(lines[1]["message"]["id"], lines[2]["message"]["id"]);
    assert_eq!(
        lines[1]["message"]["content"][0]["input"]["file_path"],
        "/far/project/a"
    );
    assert_eq!(
        lines[2]["message"]["content"][0]["input"]["arguments"],
        "cut off by scrubb"
    );
    assert_eq!(lines[3]["message"]["content"][0]["tool_use_id"], "toolu_1");
    assert_eq!(lines[6]["isMeta"], true);
    let notice = lines[6]["message"]["content"].as_str().unwrap();
    assert!(notice.contains("/far/project") && notice.contains("uncommitted changes"));

    let file = walk(root.path()).pop().unwrap();
    let folder = file
        .parent()
        .unwrap()
        .file_name()
        .unwrap()
        .to_str()
        .unwrap();
    assert!(folder.ends_with("-my-project") && !folder.contains(['/', ' ', '.']));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
}

#[test]
fn a_codex_copy_pairs_each_kind_of_call_with_its_own_kind_of_result() {
    let (_root, done, lines) = restored(
        Tool::Codex,
        &[
            said("u", "user", 1000, "go"),
            call("call_1", 2000, "exec", r#"{"input":"text(1)"}"#),
            result("call_1", 3000, "one"),
            call("call_2", 4000, "shell", r#"{"input":"x","cwd":"/"}"#),
            result("call_2", 5000, "two"),
        ],
    );
    assert_eq!(done.command.args, ["resume", &done.session_id]);
    assert!(crate::history::acquisition::valid_uuid(&done.session_id));
    assert_eq!(&done.session_id[14..15], "7");
    assert_eq!(lines[0]["type"], "session_meta");
    assert_eq!(lines[0]["payload"]["id"], json!(done.session_id));
    assert_eq!(lines[0]["payload"]["forked_from_id"], ORIGINAL);
    let target = Target {
        session_id: "new",
        cwd: "/p",
        now_ms: 0,
    };
    let unlinked = codex::lines(&Conversation::default(), "not-a-thread", &target);
    assert!(unlinked[0]["payload"].get("forked_from_id").is_none());
    let kinds: Vec<_> = lines[1..]
        .iter()
        .map(|line| line["payload"]["type"].as_str().unwrap())
        .collect();
    assert_eq!(
        kinds,
        [
            "message",
            "custom_tool_call",
            "custom_tool_call_output",
            "function_call",
            "function_call_output",
            "message"
        ]
    );
    assert_eq!(lines[2]["payload"]["input"], "text(1)");
    assert_eq!(lines[6]["payload"]["role"], "developer");
}

#[test]
fn nothing_is_written_for_a_session_with_nothing_to_continue() {
    let (root, homes, project) = folder();
    let refused = restore(Tool::Claude, "old", Records::default(), &project, &homes).unwrap_err();
    assert!(refused.message.contains("no uploaded messages"));
    assert!(walk(root.path()).is_empty());
}

#[test]
fn files_are_never_replaced_and_folders_are_checked() {
    let (root, homes, project) = folder();
    let path = root.path().join("s.jsonl");
    files::write_new(&path, &[json!(1)]).unwrap();
    assert!(files::write_new(&path, &[json!(2)]).is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "1\n");
    assert_eq!(walk(root.path()).len(), 1, "no temporary file is left");
    for wrong in [
        "",
        "relative/path",
        "/no/such/folder",
        path.to_str().unwrap(),
    ] {
        assert!(files::project_folder(wrong).is_err(), "{wrong}");
    }
    assert!(homes.claude_session(&"/a".repeat(101), "id").is_err());
    assert!(project.is_absolute());
    let set = files::Homes::new(root.path(), Some("/c".into()), None);
    assert_eq!(set.environment(Tool::Claude)["CLAUDE_CONFIG_DIR"], "/c");
    assert!(set.environment(Tool::Codex).is_empty());
}

/// Writes a copy from a file of downloaded records, to open in the real tool:
/// `CONTINUE_RECORDS` (NDJSON), `CONTINUE_SOURCE`, `CONTINUE_ORIGINAL` (its id)
/// and `CONTINUE_FOLDER`.
#[test]
#[ignore = "needs a file of records and writes into your own sessions"]
fn write_a_copy_from_a_file() {
    let env = |name: &str| std::env::var(name).unwrap();
    let rows: Vec<Value> = std::fs::read_to_string(env("CONTINUE_RECORDS"))
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let mut records = Records::default();
    records.add(&rows);
    let tool = if env("CONTINUE_SOURCE") == "claude" {
        Tool::Claude
    } else {
        Tool::Codex
    };
    let project = files::project_folder(&env("CONTINUE_FOLDER")).unwrap();
    let homes = files::Homes::from_environment().unwrap();
    let done = restore(tool, &env("CONTINUE_ORIGINAL"), records, &project, &homes).unwrap();
    println!("CONTINUED {}", serde_json::to_string(&done).unwrap());
}
