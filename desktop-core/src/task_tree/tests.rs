use super::*;
use std::cell::RefCell;
use std::collections::VecDeque;

/// The pinned goldens in `shared/task-tree/`, as the apps test them.
fn page(name: &str) -> Value {
    let text = match name {
        "page-one" => include_str!("../../../shared/task-tree/page-one.json"),
        "page-two" => include_str!("../../../shared/task-tree/page-two.json"),
        _ => unreachable!(),
    };
    serde_json::from_str(text).unwrap()
}

fn status(status: u16, message: &str) -> CloudError {
    CloudError::Status {
        status,
        message: Some(message.into()),
        code: None,
    }
}

/// Answers in order, recording the cursor each request asked after.
async fn run(
    answers: Vec<Result<Value, CloudError>>,
) -> (Result<TaskTreeAnswer, RpcError>, Vec<Option<String>>) {
    let answers = RefCell::new(VecDeque::from(answers));
    let asked = RefCell::new(Vec::new());
    let result = read(|cursor| {
        asked.borrow_mut().push(cursor);
        let next = answers
            .borrow_mut()
            .pop_front()
            .expect("an answer for each request");
        async move { next }
    })
    .await;
    (result, asked.into_inner())
}

#[tokio::test]
async fn both_pages_merge_into_one_tree_following_the_cursor() {
    let (result, asked) = run(vec![Ok(page("page-one")), Ok(page("page-two"))]).await;
    let tree = result.unwrap();
    assert_eq!(asked, vec![None, Some("synthetic-continuation".into())]);
    assert_eq!(tree.outcome, TaskTreeOutcome::Ok);
    assert_eq!(tree.visibility.as_deref(), Some("checked"));
    let names: Vec<_> = tree
        .managers
        .iter()
        .map(|m| m.agent_name.as_str())
        .collect();
    assert_eq!(names, ["relay-madre", "kjgrok"]);
    let madre = &tree.managers[0];
    assert_eq!(madre.online, Some(true));
    assert_eq!(madre.tasks.len(), 3);
    assert_eq!(madre.tasks[0].title, "Guidance no-hold sync");
    assert_eq!(
        madre.tasks[0].owner_address.as_deref(),
        Some("guidance-sync@desk")
    );
    assert_eq!(madre.tasks[1].pr_state.as_deref(), Some("open"));
    // Children keep their nesting, and their own addresses.
    let child = &madre.tasks[1].children[0];
    assert_eq!(child.owner_agent_name.as_deref(), Some("docs-reviewer"));
    assert_eq!(child.owner_address.as_deref(), Some("docs-reviewer@desk"));
    assert_eq!(madre.tasks[2].owner_agent_name, None);
    assert_eq!(tree.unmanaged.len(), 1);
    assert_eq!(tree.settled[0].status, "settled");
}

#[tokio::test]
async fn a_stale_cursor_restarts_once_from_the_first_page() {
    let (result, asked) = run(vec![
        Ok(page("page-one")),
        Err(status(409, "stale_cursor")),
        Ok(page("page-one")),
        Ok(page("page-two")),
    ])
    .await;
    let tree = result.unwrap();
    assert_eq!(
        tree.managers.len(),
        2,
        "pages before the restart are dropped"
    );
    assert_eq!(asked.len(), 4);
    assert_eq!(asked[2], None);
}

#[tokio::test]
async fn one_unchecked_page_marks_the_whole_answer_unchecked() {
    let mut first = page("page-one");
    first["visibility"] = "unavailable".into();
    let (result, _) = run(vec![Ok(first), Ok(page("page-two"))]).await;
    assert_eq!(result.unwrap().visibility.as_deref(), Some("unavailable"));
}

#[tokio::test]
async fn an_older_server_without_the_route_is_unavailable_not_an_error() {
    let (result, _) = run(vec![Err(status(404, "Not found"))]).await;
    let tree = result.unwrap();
    assert_eq!(tree.outcome, TaskTreeOutcome::Unavailable);
    assert!(tree.managers.is_empty());
}

#[tokio::test]
async fn another_contract_is_unavailable() {
    let mut other = page("page-one");
    other["contract"] = "relay-tasks-tree/2".into();
    let (result, _) = run(vec![Ok(other)]).await;
    assert_eq!(result.unwrap().outcome, TaskTreeOutcome::Unavailable);
}

#[tokio::test]
async fn a_refusal_is_denied_and_shows_nothing() {
    let (result, _) = run(vec![Err(status(403, "Not a member"))]).await;
    let tree = result.unwrap();
    assert_eq!(tree.outcome, TaskTreeOutcome::Denied);
    assert_eq!(tree.reason.as_deref(), Some("Not a member"));
}

#[tokio::test]
async fn an_outage_stays_an_error() {
    let (result, _) = run(vec![Err(status(503, "down"))]).await;
    assert!(result.is_err());
}

#[tokio::test]
async fn a_malformed_page_is_an_error_not_a_partial_tree() {
    let mut broken = page("page-one");
    broken["managers"] = "nope".into();
    let (result, _) = run(vec![Ok(broken)]).await;
    assert!(result.is_err());
}

#[test]
fn the_route_asks_for_active_and_settled_work_and_encodes_the_cursor() {
    assert_eq!(
        path("ws_1", None),
        "/workspaces/ws_1/tasks/tree?include=active,settled"
    );
    assert_eq!(
        path("ws_1", Some("a b&c")),
        "/workspaces/ws_1/tasks/tree?include=active,settled&cursor=a+b%26c"
    );
}

fn agent(name: &str, title: &str, spawn: Value) -> LocalAgent {
    serde_json::from_value(serde_json::json!({
        "added_by_session": false,
        "address": format!("{name}@desk"),
        "integrations": [],
        "name": name,
        "registered_at": "2026-12-20T17:00:00Z",
        "target": {"kind": "codex", "id": format!("s-{name}")},
        "title": title,
        "spawn": spawn,
    }))
    .unwrap()
}

fn spawned(orchestrator: Value, process: &str, holds_slot: bool) -> Value {
    serde_json::json!({
        "harness": "codex",
        "holds_slot": holds_slot,
        "node": {"state": "reachable", "at": null},
        "process": {"state": process, "at": "2026-12-20T17:40:00Z"},
        "work": {"state": "working", "at": "2026-12-20T17:50:00Z"},
        "unfinished": null,
        "orchestrator": orchestrator,
        "task_id": null,
    })
}

fn at(text: &str) -> chrono::DateTime<chrono::Utc> {
    chrono::DateTime::parse_from_rfc3339(text)
        .unwrap()
        .with_timezone(&chrono::Utc)
}

#[test]
fn local_agents_are_grouped_under_the_agent_that_spawned_them() {
    let kj = serde_json::json!({"name": "kjgrok", "agent_id": "agent_kj", "verified": true});
    let agents = vec![
        agent(
            "pr-triage",
            "PR triage",
            spawned(kj.clone(), "running", true),
        ),
        agent(
            "pr-reviewer",
            "PR reviewer",
            spawned(kj.clone(), "exited", false),
        ),
        agent("me", "My own chat", Value::Null),
        agent(
            "helper",
            "",
            spawned(
                serde_json::json!({"name": "lead", "agent_id": null, "verified": false}),
                "running",
                true,
            ),
        ),
    ];
    let tree = local_tree(&agents, at("2026-12-20T18:00:00Z"));
    assert_eq!(tree.source.as_deref(), Some("local"));
    let names: Vec<_> = tree
        .managers
        .iter()
        .map(|m| m.agent_name.as_str())
        .collect();
    assert_eq!(names, ["kjgrok"], "my own chat spawned nobody");
    let triage = &tree.managers[0].tasks[0];
    assert_eq!(triage.title, "PR triage");
    assert_eq!(triage.owner_agent_name.as_deref(), Some("pr-triage"));
    assert_eq!(triage.owner_address.as_deref(), Some("pr-triage@desk"));
    assert_eq!(triage.session_id.as_deref(), Some("s-pr-triage"));
    assert_eq!(triage.session_source.as_deref(), Some("codex"));
    assert_eq!(triage.status, "in_progress");
    assert_eq!(triage.elapsed_ms, Some(3_600_000));
    assert_eq!(triage.updated_at.as_deref(), Some("2026-12-20T17:50:00Z"));
    // An agent that has ended is done work; an untitled one shows its name.
    assert_eq!(
        tree.settled[0].owner_agent_name.as_deref(),
        Some("pr-reviewer")
    );
    // A spawner the node could not check is not a confirmed parent.
    assert_eq!(tree.unmanaged[0].title, "helper");
    assert_eq!(
        tree.unmanaged[0]
            .reports_to
            .as_ref()
            .and_then(|r| r.agent_name.as_deref()),
        Some("lead")
    );
}

#[tokio::test]
async fn the_workspace_tree_wins_when_it_can_say_who_spawned_whom() {
    let (workspace, _) = run(vec![Ok(page("page-one")), Ok(page("page-two"))]).await;
    let local = local_tree(
        &[agent(
            "w",
            "W",
            spawned(
                serde_json::json!({"name": "lead", "verified": false}),
                "running",
                true,
            ),
        )],
        at("2026-12-20T18:00:00Z"),
    );
    let chosen = choose(workspace, local).unwrap();
    assert_eq!(chosen.source.as_deref(), Some("workspace"));
    assert_eq!(chosen.managers[0].agent_name, "relay-madre");
}

#[tokio::test]
async fn local_spawns_stand_in_while_the_workspace_tree_cannot_show_them() {
    let local = || {
        local_tree(
            &[agent(
                "w",
                "W",
                spawned(
                    serde_json::json!({"name": "lead", "verified": false}),
                    "running",
                    true,
                ),
            )],
            at("2026-12-20T18:00:00Z"),
        )
    };
    // Not deployed yet.
    let (missing, _) = run(vec![Err(status(404, "Not found"))]).await;
    assert_eq!(
        choose(missing, local()).unwrap().source.as_deref(),
        Some("local")
    );
    // Deployed, but every orchestrator hidden until visibility can be checked.
    let mut unchecked = page("page-one");
    unchecked["visibility"] = "unavailable".into();
    unchecked["next_cursor"] = Value::Null;
    let (unchecked, _) = run(vec![Ok(unchecked)]).await;
    assert_eq!(
        choose(unchecked, local()).unwrap().source.as_deref(),
        Some("local")
    );
    // An outage with local spawns still shows them.
    let (down, _) = run(vec![Err(status(503, "down"))]).await;
    assert_eq!(
        choose(down, local()).unwrap().source.as_deref(),
        Some("local")
    );
    // With nothing spawned here, the workspace's answer stands.
    let (missing, _) = run(vec![Err(status(404, "Not found"))]).await;
    let empty = local_tree(&[], at("2026-12-20T18:00:00Z"));
    assert_eq!(
        choose(missing, empty).unwrap().outcome,
        TaskTreeOutcome::Unavailable
    );
}
