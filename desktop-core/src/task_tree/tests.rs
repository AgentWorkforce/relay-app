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
