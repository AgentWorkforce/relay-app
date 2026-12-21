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
    let result = list(
        |method, body| {
            asked.borrow_mut().push((method, body));
            let next = answers
                .borrow_mut()
                .pop_front()
                .expect("an answer for each request");
            async move { next }
        },
        Duration::ZERO,
    )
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
        Duration::ZERO,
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
                display_name: None,
                perm: "rw".into(),
                state: "active".into(),
            },
            // Tombstoned rows are still on the access list, so still listed.
            SessionAccessGroup {
                group_id: OTHER.into(),
                display_name: None,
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
async fn list_distinguishes_outages_from_refusals() {
    for (status, code) in [
        (404, "not_found"),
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
        if status >= 500 {
            assert_eq!(answer.outcome, SessionAccessGroupsOutcome::Failed);
            assert!(answer.message.is_some());
            continue;
        }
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
    let (answer, _) = run_list(vec![Err(Unreachable::default())]).await;
    assert_eq!(answer.outcome, SessionAccessGroupsOutcome::Failed);
    assert!(answer.message.is_some());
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
        Err(Unreachable::default()),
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

fn stale() -> Result<Answer, Unreachable> {
    reply(409, json!({ "error": "directory_stale" }))
}

#[tokio::test]
async fn a_stale_list_is_read_once_more_and_then_shown() {
    let (answer, asked) = run_list(vec![stale(), listed(json!([row(GROUP, 1, "active")]))]).await;
    assert_eq!(asked, vec![("GET", None), ("GET", None)]);
    assert_eq!(answer.outcome, SessionAccessGroupsOutcome::Ok);
    assert_eq!(ids(&answer), vec![GROUP]);
    assert_eq!(answer.message, None);
}

#[tokio::test]
async fn a_list_still_stale_keeps_the_chips_with_a_note() {
    // The code may come in any of Cloud's error shapes.
    for second in [
        stale(),
        reply(409, json!({ "error": { "code": "directory_stale" } })),
        reply(409, json!({ "code": "directory_stale" })),
    ] {
        let (answer, asked) = run_list(vec![stale(), second]).await;
        assert_eq!(
            asked,
            vec![("GET", None), ("GET", None)],
            "retried once only"
        );
        // Failed, not Unavailable: the apps keep the chips they show.
        assert_eq!(answer.outcome, SessionAccessGroupsOutcome::Failed);
        assert!(answer.groups.is_empty());
        assert_eq!(answer.message.as_deref(), Some(STALE_MESSAGE));
    }
    assert_eq!(
        STALE_MESSAGE,
        "Groups are being updated. Try again shortly."
    );
}

#[tokio::test]
async fn a_list_not_found_or_not_an_access_admin_says_nothing_about_sharing() {
    for (status, code) in [(404, "not_found"), (403, "not_access_admin")] {
        let (answer, asked) = run_list(vec![reply(status, json!({ "error": code }))]).await;
        assert_eq!(asked.len(), 1, "{status} {code} is not retried");
        assert_eq!(answer.outcome, SessionAccessGroupsOutcome::Unavailable);
        assert!(answer.groups.is_empty());
        // No wording at all, so none claims the session is unshared.
        assert_eq!(answer.message, None);
    }
}

#[tokio::test]
async fn only_the_top_level_groups_are_shown() {
    let (answer, _) = run_list(vec![reply(
        200,
        json!({ "access": { "version": 3, "groups": [row(OTHER, 2, "active")] },
                "groups": [row(GROUP, 1, "active")] }),
    )])
    .await;
    assert_eq!(ids(&answer), vec![GROUP]);
    // `access.groups` alone is not a list of the session's groups.
    let (answer, _) = run_list(vec![reply(
        200,
        json!({ "access": { "groups": [row(OTHER, 2, "active")] } }),
    )])
    .await;
    assert_eq!(answer.outcome, SessionAccessGroupsOutcome::Unavailable);
    assert!(answer.groups.is_empty());
}

#[tokio::test]
async fn a_stale_remove_sends_the_same_delete_once_more_without_reading() {
    let (answer, asked) = run_remove(vec![stale(), listed(json!([row(OTHER, 2, "active")]))]).await;
    let delete = ("DELETE", Some(json!({ "groupId": GROUP })));
    assert_eq!(asked, vec![delete.clone(), delete]);
    assert_eq!(answer.outcome, SessionAccessGroupsOutcome::Ok);
    assert_eq!(ids(&answer), vec![OTHER]);
    assert_eq!(answer.message, None);
}

#[tokio::test]
async fn a_remove_still_stale_keeps_the_chips_with_a_note() {
    let (answer, asked) = run_remove(vec![stale(), stale()]).await;
    let delete = ("DELETE", Some(json!({ "groupId": GROUP })));
    assert_eq!(
        asked,
        vec![delete.clone(), delete],
        "no third send, no read"
    );
    assert_eq!(answer.outcome, SessionAccessGroupsOutcome::Failed);
    assert!(answer.groups.is_empty());
    assert_eq!(answer.message.as_deref(), Some(STALE_MESSAGE));
}

#[tokio::test]
async fn a_retried_remove_that_then_conflicts_or_times_out_reads_and_never_resends() {
    for (second, message) in [
        (
            reply(409, json!({ "error": "conflict" })),
            "Sharing changed elsewhere. Showing it as it is now.",
        ),
        (
            reply(504, json!({ "error": "session_access_outcome_unknown" })),
            "Couldn't confirm the change. Showing sharing as it is now.",
        ),
    ] {
        let (answer, asked) = run_remove(vec![
            stale(),
            second,
            listed(json!([row(GROUP, 1, "active")])),
        ])
        .await;
        assert_eq!(
            asked.iter().map(|(method, _)| *method).collect::<Vec<_>>(),
            vec!["DELETE", "DELETE", "GET"]
        );
        assert_eq!(answer.outcome, SessionAccessGroupsOutcome::Ok);
        assert_eq!(ids(&answer), vec![GROUP]);
        assert_eq!(answer.message.as_deref(), Some(message));
    }
}

#[tokio::test]
async fn a_reread_that_is_stale_is_retried_then_keeps_the_chips() {
    let (answer, asked) = run_remove(vec![
        reply(504, json!({ "error": "session_access_outcome_unknown" })),
        stale(),
        listed(json!([])),
    ])
    .await;
    assert_eq!(
        asked.iter().map(|(method, _)| *method).collect::<Vec<_>>(),
        vec!["DELETE", "GET", "GET"]
    );
    assert_eq!(answer.outcome, SessionAccessGroupsOutcome::Ok);
    let (answer, asked) = run_remove(vec![
        reply(409, json!({ "error": "conflict" })),
        stale(),
        stale(),
    ])
    .await;
    assert_eq!(
        asked.iter().map(|(method, _)| *method).collect::<Vec<_>>(),
        vec!["DELETE", "GET", "GET"]
    );
    assert_eq!(answer.outcome, SessionAccessGroupsOutcome::Failed);
    assert_eq!(
        answer.message.as_deref(),
        Some("Couldn't confirm the change. Try again later.")
    );
}

#[tokio::test(start_paused = true)]
async fn the_stale_retry_waits_first() {
    let (answers, asked) = transport(vec![stale(), listed(json!([]))]);
    let started = tokio::time::Instant::now();
    let sent_at = RefCell::new(Vec::new());
    let answer = list(
        |method, body| {
            sent_at.borrow_mut().push(started.elapsed());
            asked.borrow_mut().push((method, body));
            let next = answers.borrow_mut().pop_front().unwrap();
            async move { next }
        },
        STALE_RETRY,
    )
    .await;
    assert_eq!(answer.outcome, SessionAccessGroupsOutcome::Ok);
    assert_eq!(STALE_RETRY, Duration::from_millis(1500));
    let sent_at = sent_at.into_inner();
    assert_eq!(sent_at.len(), 2);
    assert!(sent_at[1] - sent_at[0] >= STALE_RETRY, "{sent_at:?}");
}

fn target(site: &str, workspace: Option<&str>) -> Target {
    Target {
        site_url: site.into(),
        account_id: Some("account".into()),
        workspace_id: workspace.map(str::to_owned),
    }
}

#[test]
fn the_route_is_in_the_upload_workspace() {
    let upload = target("https://agentrelay.com", Some("upload-ws"));
    assert_eq!(
        route(Some(&upload), " session-1 "),
        Some((
            "https://agentrelay.com".to_string(),
            "/workspaces/upload-ws/sessions/session-1/access/groups".to_string()
        ))
    );
}

#[test]
fn without_the_upload_workspace_there_is_no_route() {
    // No install attached, or one that names no workspace: nothing is read,
    // and no other workspace stands in for it.
    assert_eq!(route(None, "session-1"), None);
    assert_eq!(
        route(Some(&target("https://agentrelay.com", None)), "session-1"),
        None
    );
    assert_eq!(
        route(
            Some(&target("https://agentrelay.com", Some(" "))),
            "session-1"
        ),
        None
    );
    let upload = target("https://agentrelay.com", Some("upload-ws"));
    assert_eq!(route(Some(&upload), "  "), None);
    assert_eq!(route(Some(&upload), &"x".repeat(513)), None);
}

#[test]
fn sites_compare_without_a_trailing_slash() {
    assert!(same_site(
        "https://agentrelay.com/",
        "https://agentrelay.com"
    ));
    assert!(!same_site(
        "https://agentrelay.com",
        "https://staging.agentrelay.com"
    ));
}

#[tokio::test]
async fn names_are_tolerant_and_do_not_replace_group_ids() {
    let (answer, _) = run_list(vec![listed(json!([
        {"groupId": GROUP, "display_name": " Research ", "state": "active"},
        {"group_id": OTHER, "displayName": "Engineering"},
    ]))])
    .await;
    assert_eq!(ids(&answer), vec![GROUP, OTHER]);
    assert_eq!(answer.groups[0].display_name.as_deref(), Some("Research"));
    assert_eq!(
        answer.groups[1].display_name.as_deref(),
        Some("Engineering")
    );
    let (answer, _) = run_list(vec![listed(json!([
        {"groupId": GROUP, "display_name": "  "},
        {"groupId": OTHER, "display_name": 42},
    ]))])
    .await;
    assert!(answer
        .groups
        .iter()
        .all(|group| group.display_name.is_none()));
}

#[test]
fn directory_decoding_accepts_envelopes_and_skips_invalid_or_inactive_rows() {
    for envelope in [false, true] {
        let raw = json!({"groups": [
            {"id": GROUP, "display_name": "Research", "unknown": true},
            {"id": GROUP, "display_name": "Duplicate"},
            {"id": OTHER, "displayName": "Engineering"},
            {"id": "not-a-uuid", "display_name": "Bad"},
            {"id": "12345678-1234-1234-1234-123456789012", "state": "tombstoned"},
            {"id": 42}, null
        ]});
        let body = if envelope { json!({"data": raw}) } else { raw };
        let groups = directory_groups(&Answer { status: 200, body }).unwrap();
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].group_id, GROUP);
        assert_eq!(groups[0].display_name.as_deref(), Some("Research"));
        assert_eq!(groups[1].display_name.as_deref(), Some("Engineering"));
    }
    assert!(directory_groups(&Answer {
        status: 200,
        body: json!({"groups": null})
    })
    .is_none());
    assert_eq!(
        directory_path("work space"),
        "/workspaces/work%20space/directory/groups"
    );
}

async fn run_add(answers: Vec<Result<Answer, Unreachable>>) -> (SessionAccessGroupsAnswer, Asked) {
    let (answers, asked) = transport(answers);
    let result = add(
        |method, body| {
            asked.borrow_mut().push((method, body));
            let next = answers
                .borrow_mut()
                .pop_front()
                .expect("one answer per call");
            async move { next }
        },
        GROUP,
        Duration::ZERO,
    )
    .await;
    assert!(answers.borrow().is_empty());
    (result, asked.into_inner())
}

#[tokio::test]
async fn a_grant_posts_only_the_group_id_and_shows_current_groups() {
    let (answer, asked) = run_add(vec![listed(
        json!([{"groupId": GROUP, "display_name": "Research", "perm": "r"}]),
    )])
    .await;
    assert_eq!(asked, vec![("POST", Some(json!({"groupId": GROUP})))]);
    assert_eq!(answer.outcome, SessionAccessGroupsOutcome::Ok);
    assert_eq!(answer.groups[0].display_name.as_deref(), Some("Research"));
}

#[tokio::test]
async fn only_a_stale_grant_is_retried_and_uncertain_grants_are_reconciled() {
    let post = ("POST", Some(json!({"groupId": GROUP})));
    let (answer, asked) = run_add(vec![stale(), listed(json!([]))]).await;
    assert_eq!(asked, vec![post.clone(), post.clone()]);
    assert_eq!(answer.outcome, SessionAccessGroupsOutcome::Ok);
    let (answer, asked) = run_add(vec![stale(), stale()]).await;
    assert_eq!(asked, vec![post.clone(), post.clone()]);
    assert_eq!(answer.outcome, SessionAccessGroupsOutcome::Failed);
    assert_eq!(answer.message.as_deref(), Some(STALE_MESSAGE));
    for first in [
        reply(409, json!({"error": "conflict"})),
        reply(504, Value::Null),
        Err(Unreachable::default()),
        reply(200, Value::Null),
    ] {
        let (answer, asked) = run_add(vec![first, listed(json!([row(GROUP, 2, "active")]))]).await;
        assert_eq!(asked, vec![post.clone(), ("GET", None)]);
        assert_eq!(ids(&answer), vec![GROUP]);
    }
}

#[tokio::test]
async fn a_refused_grant_keeps_the_current_chips() {
    for (status, code, expected) in [
        (
            403,
            "not_access_admin",
            "You can't change who this session is shared with.",
        ),
        (404, "unknown_group", "That group no longer exists."),
        (400, "invalid_request", "Couldn't add that group."),
        (
            503,
            "directory_unavailable",
            "Sharing can't be changed right now. Try again later.",
        ),
    ] {
        let (answer, asked) = run_add(vec![reply(status, json!({"error": code}))]).await;
        assert_eq!(asked.len(), 1);
        assert_eq!(answer.outcome, SessionAccessGroupsOutcome::Failed);
        assert_eq!(answer.message.as_deref(), Some(expected));
    }
}

async fn run_directory(answers: Vec<Result<Answer, Unreachable>>) -> SessionAccessGroupsAnswer {
    let (answers, _asked) = transport(answers);
    directory(
        |_, _| {
            let next = answers.borrow_mut().pop_front().expect("an answer");
            async move { next }
        },
        Duration::ZERO,
    )
    .await
}

#[tokio::test]
async fn a_directory_outage_says_so_and_a_refusal_hides_the_picker() {
    for outage in [
        Err(Unreachable::default()),
        reply(500, Value::Null),
        reply(503, json!({ "error": "unavailable" })),
        reply(200, json!({ "nope": 1 })),
    ] {
        let answer = run_directory(vec![outage]).await;
        assert_eq!(answer.outcome, SessionAccessGroupsOutcome::Failed);
        assert_eq!(answer.message.as_deref(), Some(DIRECTORY_FAILED));
        assert!(answer.groups.is_empty());
    }
    for refusal in [401, 403, 404] {
        let answer = run_directory(vec![reply(refusal, Value::Null)]).await;
        assert_eq!(answer.outcome, SessionAccessGroupsOutcome::Unavailable, "{refusal}");
        assert_eq!(answer.message, None);
    }
    let answer = run_directory(vec![reply(200, json!({ "groups": [{ "id": GROUP, "display_name": "Research" }] }))]).await;
    assert_eq!(answer.outcome, SessionAccessGroupsOutcome::Ok);
    assert_eq!(ids(&answer), vec![GROUP]);
}
