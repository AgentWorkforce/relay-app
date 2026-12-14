use super::*;
use std::cell::RefCell;
use std::collections::VecDeque;

const GROUP: &str = "6f1c2a7e-0b8d-4c35-9a51-3e2f7d9b4c10";
const OTHER: &str = "a3d9e2f1-7c4b-4e8a-b6d5-0f1e2c3b4a59";

fn reply(status: u16, body: Value) -> Result<Answer, Unreachable> {
    Ok(Answer { status, body })
}

fn listed(groups: Value) -> Result<Answer, Unreachable> {
    reply(200, json!({ "access": { "version": 7 }, "groups": groups }))
}

fn row(group_id: &str, gid: u64, state: &str) -> Value {
    json!({ "groupId": group_id, "gid": gid, "perm": "r", "state": state })
}

/// Answers in order, recording each request's method and body.
type Asked = Vec<(&'static str, Option<Value>)>;

fn transport(
    answers: Vec<Result<Answer, Unreachable>>,
) -> (
    RefCell<VecDeque<Result<Answer, Unreachable>>>,
    RefCell<Asked>,
) {
    (
        RefCell::new(VecDeque::from(answers)),
        RefCell::new(Vec::new()),
    )
}

async fn run_list(answers: Vec<Result<Answer, Unreachable>>) -> (SessionAccessGroupsAnswer, Asked) {
    let (answers, asked) = transport(answers);
    let result = list(|method, body| {
        asked.borrow_mut().push((method, body));
        let next = answers
            .borrow_mut()
            .pop_front()
            .expect("an answer for each request");
        async move { next }
    })
    .await;
    assert!(answers.borrow().is_empty(), "every answer was asked for");
    (result, asked.into_inner())
}

async fn run_remove(
    answers: Vec<Result<Answer, Unreachable>>,
) -> (SessionAccessGroupsAnswer, Asked) {
    let (answers, asked) = transport(answers);
    let result = remove(
        |method, body| {
            asked.borrow_mut().push((method, body));
            let next = answers
                .borrow_mut()
                .pop_front()
                .expect("an answer for each request");
            async move { next }
        },
        GROUP,
    )
    .await;
    assert!(answers.borrow().is_empty(), "every answer was asked for");
    (result, asked.into_inner())
}

fn ids(answer: &SessionAccessGroupsAnswer) -> Vec<&str> {
    answer
        .groups
        .iter()
        .map(|group| group.group_id.as_str())
        .collect()
}

#[tokio::test]
async fn a_list_reads_every_row_ignoring_unknown_fields() {
    let (answer, asked) = run_list(vec![listed(json!([
        { "groupId": GROUP, "gid": 41, "perm": "rw", "state": "active", "addedBy": "someone", "extra": { "x": 1 } },
        row(OTHER, 42, "tombstoned"),
    ]))])
    .await;
    assert_eq!(asked, vec![("GET", None)]);
    assert_eq!(answer.outcome, SessionAccessGroupsOutcome::Ok);
    assert_eq!(answer.message, None);
    assert_eq!(
        answer.groups,
        vec![
            SessionAccessGroup {
                group_id: GROUP.into(),
                perm: "rw".into(),
                state: "active".into(),
            },
            // Tombstoned rows are still on the access list, so still listed.
            SessionAccessGroup {
                group_id: OTHER.into(),
                perm: "r".into(),
                state: "tombstoned".into(),
            },
        ]
    );
}

#[tokio::test]
async fn rows_without_a_uuid_group_id_are_skipped() {
    let (answer, _) = run_list(vec![listed(json!([
        { "gid": 1, "perm": "r", "state": "active" },
        { "groupId": 12, "gid": 2 },
        { "groupId": "not-a-uuid", "gid": 3 },
        { "groupId": GROUP },
        "junk",
    ]))])
    .await;
    assert_eq!(answer.outcome, SessionAccessGroupsOutcome::Ok);
    assert_eq!(ids(&answer), vec![GROUP]);
    assert_eq!(answer.groups[0].perm, "");
    assert_eq!(answer.groups[0].state, "active");
}

#[tokio::test]
async fn an_enveloped_answer_is_read_and_a_missing_list_is_unavailable() {
    let (answer, _) = run_list(vec![reply(
        200,
        json!({ "data": { "access": {}, "groups": [row(GROUP, 1, "active")] } }),
    )])
    .await;
    assert_eq!(ids(&answer), vec![GROUP]);
    let (answer, _) = run_list(vec![reply(200, json!({ "access": {} }))]).await;
    assert_eq!(answer.outcome, SessionAccessGroupsOutcome::Unavailable);
}

#[tokio::test]
async fn the_gid_is_never_serialized() {
    let (answer, _) = run_list(vec![listed(json!([row(GROUP, 987654, "active")]))]).await;
    let wire = serde_json::to_string(&answer).unwrap();
    assert!(!wire.contains("gid"), "{wire}");
    assert!(!wire.contains("987654"), "{wire}");
    assert_eq!(
        serde_json::to_value(&answer).unwrap(),
        json!({
            "outcome": "ok",
            "groups": [{ "group_id": GROUP, "perm": "r", "state": "active" }],
            "message": null,
        })
    );
}

#[tokio::test]
async fn every_list_refusal_or_outage_shows_no_chips_and_says_nothing() {
    for (status, code) in [
        (404, "group_directory_unavailable"),
        (403, "not_access_admin"),
        (404, "session_access_not_configured"),
        (403, "forbidden"),
        (403, "handoff_not_exchanged"),
        (503, "directory_unavailable"),
        (503, "session_access_unavailable"),
        (401, "unauthorized"),
        (500, "internal"),
    ] {
        let (answer, asked) = run_list(vec![reply(status, json!({ "error": code }))]).await;
        assert_eq!(asked.len(), 1, "{status} {code} is not retried");
        assert_eq!(
            answer,
            SessionAccessGroupsAnswer {
                outcome: SessionAccessGroupsOutcome::Unavailable,
                groups: Vec::new(),
                message: None,
            },
            "{status} {code}"
        );
    }
    let (answer, _) = run_list(vec![Err(Unreachable)]).await;
    assert_eq!(answer.outcome, SessionAccessGroupsOutcome::Unavailable);
    assert_eq!(answer.message, None);
}

#[test]
fn the_remove_body_is_exactly_the_group_id() {
    assert_eq!(
        serde_json::to_string(&remove_body(GROUP)).unwrap(),
        format!(r#"{{"groupId":"{GROUP}"}}"#)
    );
}

#[tokio::test]
async fn a_remove_sends_one_delete_and_shows_what_it_answered() {
    let (answer, asked) = run_remove(vec![listed(json!([row(OTHER, 2, "active")]))]).await;
    assert_eq!(asked, vec![("DELETE", Some(json!({ "groupId": GROUP })))]);
    assert_eq!(answer.outcome, SessionAccessGroupsOutcome::Ok);
    assert_eq!(answer.message, None);
    assert_eq!(ids(&answer), vec![OTHER]);
}

#[tokio::test]
async fn removing_an_absent_group_again_is_a_success() {
    let (answer, asked) = run_remove(vec![listed(json!([]))]).await;
    assert_eq!(asked.len(), 1);
    assert_eq!(answer.outcome, SessionAccessGroupsOutcome::Ok);
    assert!(answer.groups.is_empty());
}

#[tokio::test]
async fn refused_removes_keep_the_chips_with_a_short_message() {
    for (status, body, message) in [
        (
            400,
            json!({ "error": "invalid_request" }),
            "Couldn't remove that group.",
        ),
        (
            404,
            json!({ "error": "unknown_group" }),
            "That group no longer exists.",
        ),
        (
            404,
            json!({ "error": { "code": "not_found" } }),
            "This session isn't on Agent Relay Cloud.",
        ),
        (
            409,
            json!({ "code": "directory_stale" }),
            "Groups are being updated. Try again shortly.",
        ),
        (
            403,
            json!({ "error": "not_access_admin" }),
            "You can't change who this session is shared with.",
        ),
        (
            403,
            json!({ "error": "forbidden" }),
            "You can't change who this session is shared with.",
        ),
        (
            403,
            json!({ "error": "handoff_not_exchanged" }),
            "You can't change who this session is shared with.",
        ),
        (
            503,
            json!({ "error": "directory_unavailable" }),
            "Sharing can't be changed right now. Try again later.",
        ),
        (
            401,
            Value::Null,
            "Sign in to Agent Relay again to change sharing.",
        ),
        (500, Value::Null, "Couldn't remove that group. Try again."),
    ] {
        let (answer, asked) = run_remove(vec![reply(status, body.clone())]).await;
        assert_eq!(asked.len(), 1, "{status} {body} sends nothing more");
        assert_eq!(
            answer.outcome,
            SessionAccessGroupsOutcome::Failed,
            "{status} {body}"
        );
        assert!(answer.groups.is_empty());
        assert_eq!(answer.message.as_deref(), Some(message), "{status} {body}");
    }
}

#[tokio::test]
async fn a_conflict_reads_the_list_again_and_never_resends_the_delete() {
    let (answer, asked) = run_remove(vec![
        reply(409, json!({ "error": "conflict", "currentVersion": 9 })),
        listed(json!([row(GROUP, 1, "active"), row(OTHER, 2, "active")])),
    ])
    .await;
    assert_eq!(
        asked,
        vec![("DELETE", Some(json!({ "groupId": GROUP }))), ("GET", None)]
    );
    assert_eq!(answer.outcome, SessionAccessGroupsOutcome::Ok);
    assert_eq!(ids(&answer), vec![GROUP, OTHER]);
    assert_eq!(
        answer.message.as_deref(),
        Some("Sharing changed elsewhere. Showing it as it is now.")
    );
}

#[tokio::test]
async fn an_unknown_outcome_reads_the_list_again_and_never_resends_the_delete() {
    for first in [
        reply(504, json!({ "error": "session_access_outcome_unknown" })),
        Err(Unreachable),
    ] {
        let (answer, asked) = run_remove(vec![first, listed(json!([]))]).await;
        assert_eq!(
            asked,
            vec![("DELETE", Some(json!({ "groupId": GROUP }))), ("GET", None)]
        );
        assert_eq!(answer.outcome, SessionAccessGroupsOutcome::Ok);
        assert!(answer.groups.is_empty());
        assert_eq!(
            answer.message.as_deref(),
            Some("Couldn't confirm the change. Showing sharing as it is now.")
        );
    }
}

#[tokio::test]
async fn a_reread_that_fails_keeps_the_chips() {
    let (answer, asked) = run_remove(vec![
        reply(504, json!({ "error": "session_access_outcome_unknown" })),
        reply(503, json!({ "error": "session_access_unavailable" })),
    ])
    .await;
    assert_eq!(
        asked.iter().map(|(method, _)| *method).collect::<Vec<_>>(),
        vec!["DELETE", "GET"]
    );
    assert_eq!(answer.outcome, SessionAccessGroupsOutcome::Failed);
    assert!(answer.groups.is_empty());
    assert_eq!(
        answer.message.as_deref(),
        Some("Couldn't confirm the change. Try again later.")
    );
}

#[tokio::test]
async fn an_unreadable_success_reads_the_list_again() {
    let (answer, asked) = run_remove(vec![reply(200, Value::Null), listed(json!([]))]).await;
    assert_eq!(
        asked.iter().map(|(method, _)| *method).collect::<Vec<_>>(),
        vec!["DELETE", "GET"]
    );
    assert_eq!(answer.outcome, SessionAccessGroupsOutcome::Ok);
}

#[test]
fn the_route_encodes_both_ids() {
    assert_eq!(
        path("work space", "session/one"),
        "/workspaces/work%20space/sessions/session%2Fone/access/groups"
    );
}

#[test]
fn codes_are_read_from_each_error_shape() {
    assert_eq!(code(&json!({ "error": "a" })).as_deref(), Some("a"));
    assert_eq!(
        code(&json!({ "error": { "code": "b", "message": "m" } })).as_deref(),
        Some("b")
    );
    assert_eq!(code(&json!({ "code": "c" })).as_deref(), Some("c"));
    assert_eq!(code(&Value::Null), None);
}

#[test]
fn uuids_are_checked() {
    assert!(is_uuid(GROUP));
    assert!(is_uuid(&GROUP.to_uppercase()));
    assert!(!is_uuid(""));
    assert!(!is_uuid("6f1c2a7e0b8d4c359a513e2f7d9b4c10"));
    assert!(!is_uuid("6f1c2a7e-0b8d-4c35-9a51-3e2f7d9b4c1g"));
}
