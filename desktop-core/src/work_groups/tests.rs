use super::*;
use std::cell::RefCell;
use std::collections::VecDeque;

#[tokio::test]
async fn v2_requires_explicit_local_opt_in_and_a_server_v2_traversal() {
    for flag in [None, Some("0"), Some("true"), Some("")] {
        let result = read_configured(flag, |version, _| {
            assert_eq!(version, 1);
            async { Ok(page("page-two")) }
        })
        .await
        .unwrap();
        assert_eq!(result.negotiated_contract, None);
    }
    let result = read_configured(Some("1"), |version, _| {
        assert_eq!(version, 2);
        async {
            Ok(serde_json::json!({"contract":"session-intel-work-groups/2","nextCursor":null}))
        }
    })
    .await
    .unwrap();
    assert_eq!(result.negotiated_contract, Some(2));
    let refused = read_configured(None, |_, _| async {
        Ok(serde_json::json!({"contract":"session-intel-work-groups/2","nextCursor":null}))
    })
    .await
    .unwrap();
    assert_eq!(refused.outcome, WorkGroupsOutcome::Unavailable);
    assert_eq!(refused.negotiated_contract, None);
}

#[test]
fn an_older_answer_does_not_enable_generated_labels() {
    let answer: WorkGroupsAnswer = serde_json::from_value(serde_json::json!({
        "outcome":"ok", "pages":[], "reason":null
    }))
    .unwrap();
    assert_eq!(answer.negotiated_contract, None);
    assert!(serde_json::to_value(answer)
        .unwrap()
        .get("negotiated_contract")
        .is_none());
}

/// The pinned goldens in `shared/work-groups/`, as the apps test them.
fn page(name: &str) -> Value {
    let text = match name {
        "page-one" => include_str!("../../../shared/work-groups/page-one.json"),
        "page-two" => include_str!("../../../shared/work-groups/page-two.json"),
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
) -> (Result<WorkGroupsAnswer, RpcError>, Vec<Option<String>>) {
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
async fn both_pages_are_one_traversal_following_the_cursor() {
    let (result, asked) = run(vec![Ok(page("page-one")), Ok(page("page-two"))]).await;
    let answer = result.unwrap();
    assert_eq!(answer.outcome, WorkGroupsOutcome::Ok);
    assert_eq!(answer.pages, vec![page("page-one"), page("page-two")]);
    assert_eq!(answer.reason, None);
    assert_eq!(asked, vec![None, Some("synthetic-continuation".into())]);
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
    let answer = result.unwrap();
    assert_eq!(answer.outcome, WorkGroupsOutcome::Ok);
    // Only the restarted traversal's pages, never a mix of two snapshots.
    assert_eq!(answer.pages.len(), 2);
    assert_eq!(
        asked,
        vec![
            None,
            Some("synthetic-continuation".into()),
            None,
            Some("synthetic-continuation".into())
        ]
    );

    let (result, _) = run(vec![
        Ok(page("page-one")),
        Err(status(409, "stale_cursor")),
        Ok(page("page-one")),
        Err(status(409, "stale_cursor")),
    ])
    .await;
    let answer = result.unwrap();
    assert_eq!(answer.outcome, WorkGroupsOutcome::Unavailable);
    assert!(answer.pages.is_empty());
}

#[tokio::test]
async fn unserved_and_ungranted_read_as_unavailable_with_nothing_shown() {
    for code in [404, 405, 501] {
        let reason = "not served by this backend: work_group_viewer_scope_unavailable";
        let (result, _) = run(vec![Ok(page("page-one")), Err(status(code, reason))]).await;
        let answer = result.unwrap();
        assert_eq!(answer.outcome, WorkGroupsOutcome::Unavailable, "{code}");
        assert!(
            answer.pages.is_empty(),
            "a partial traversal is never handed back"
        );
        assert_eq!(answer.reason.as_deref(), Some(reason));
    }
    let (result, _) = run(vec![Err(CloudError::GateOnly {
        relaygate_url: None,
    })])
    .await;
    assert_eq!(result.unwrap().outcome, WorkGroupsOutcome::Unavailable);
}

#[tokio::test]
async fn a_refusal_reads_as_denied() {
    for code in [401, 403] {
        let (result, _) = run(vec![Err(status(
            code,
            "workspace does not match the token",
        ))])
        .await;
        let answer = result.unwrap();
        assert_eq!(answer.outcome, WorkGroupsOutcome::Denied, "{code}");
        assert!(answer.pages.is_empty());
    }
}

#[tokio::test]
async fn outages_and_sign_out_stay_errors() {
    let (result, _) = run(vec![Err(status(502, "bad gateway"))]).await;
    assert_eq!(result.unwrap_err().data.kind, ErrorKind::CloudFailed);
    let (result, _) = run(vec![Err(CloudError::Unreachable)]).await;
    assert_eq!(result.unwrap_err().data.kind, ErrorKind::CloudFailed);
    let (result, _) = run(vec![Err(CloudError::SignedOut)]).await;
    assert_eq!(result.unwrap_err().data.kind, ErrorKind::NotSignedIn);
    let (result, _) = run(vec![Ok(Value::String("not a page".into()))]).await;
    assert_eq!(result.unwrap_err().data.kind, ErrorKind::CloudFailed);
}

#[tokio::test]
async fn an_endless_traversal_is_abandoned() {
    let answers = (0..MAX_PAGES).map(|_| Ok(page("page-one"))).collect();
    let (result, asked) = run(answers).await;
    assert_eq!(result.unwrap().outcome, WorkGroupsOutcome::Unavailable);
    assert_eq!(asked.len(), MAX_PAGES);
}

#[test]
fn the_route_is_under_the_workspace_with_the_cursor_encoded() {
    assert_eq!(
        path("ws-1", None),
        "/workspaces/ws-1/session-intel/work-groups"
    );
    assert_eq!(
        path("ws-1", Some("a+b/c=")),
        "/workspaces/ws-1/session-intel/work-groups?cursor=a%2Bb%2Fc%3D"
    );
}

async fn negotiated(
    answers: Vec<Result<Value, CloudError>>,
) -> (
    Result<WorkGroupsAnswer, RpcError>,
    Vec<(u8, Option<String>)>,
) {
    let answers = RefCell::new(VecDeque::from(answers));
    let asked = RefCell::new(Vec::new());
    let result = read_negotiated(|version, cursor| {
        asked.borrow_mut().push((version, cursor));
        let answer = answers
            .borrow_mut()
            .pop_front()
            .expect("one answer per request");
        async move { answer }
    })
    .await;
    (result, asked.into_inner())
}

#[tokio::test]
async fn negotiation_downgrades_only_after_explicit_first_page_unsupported() {
    let (answer, asked) = negotiated(vec![
        Err(status(501, "param_contract")),
        Ok(page("page-one")),
        Ok(page("page-two")),
    ])
    .await;
    assert_eq!(answer.unwrap().outcome, WorkGroupsOutcome::Ok);
    assert_eq!(
        asked,
        [
            (2, None),
            (1, None),
            (1, Some("synthetic-continuation".into()))
        ]
    );
    for (code, message) in [
        (401, "param_contract"),
        (403, "param_contract"),
        (404, "param_contract"),
        (501, "unavailable"),
        (501, "not served by this backend: param_contract"),
    ] {
        let (answer, asked) = negotiated(vec![Err(status(code, message))]).await;
        assert!(answer.unwrap().pages.is_empty());
        assert_eq!(asked.len(), 1, "no downgrade for {code} {message}");
    }
    let (answer, asked) = negotiated(vec![Ok(page("page-one"))]).await;
    assert_eq!(answer.unwrap().outcome, WorkGroupsOutcome::Unavailable);
    assert_eq!(
        asked,
        [(2, None)],
        "a stripped negotiation is never a v1 fallback"
    );
}

#[tokio::test]
async fn continuation_never_crosses_contracts_or_downgrades() {
    let mut first: Value = serde_json::from_str(include_str!(
        "../../../shared/work-groups/v2-a-exact-labelled.json"
    ))
    .unwrap();
    first["nextCursor"] = serde_json::json!("v2-cursor");
    let (answer, asked) =
        negotiated(vec![Ok(first.clone()), Err(status(501, "param_contract"))]).await;
    assert!(answer.unwrap().pages.is_empty());
    assert_eq!(asked, [(2, None), (2, Some("v2-cursor".into()))]);
    let (answer, _) = negotiated(vec![Ok(first), Ok(page("page-two"))]).await;
    assert_eq!(answer.unwrap().outcome, WorkGroupsOutcome::Unavailable);
    assert_eq!(
        versioned_path("example", 2, Some("a+b/c=")),
        "/workspaces/example/session-intel/work-groups?cursor=a%2Bb%2Fc%3D&contract=2"
    );
}

#[tokio::test]
async fn canonical_v2_continuation_passes_opaque_cursor_unchanged_on_the_same_contract() {
    let first: Value = serde_json::from_str(include_str!(
        "../../../shared/work-groups/v2-i-continuation-page1.json"
    ))
    .unwrap();
    let second: Value = serde_json::from_str(include_str!(
        "../../../shared/work-groups/v2-i-continuation-page2.json"
    ))
    .unwrap();
    let request: Value = serde_json::from_str(include_str!(
        "../../../shared/work-groups/v2-i-continuation-request2.json"
    ))
    .unwrap();
    let cursor = first["nextCursor"].as_str().unwrap().to_owned();
    assert_eq!(request["query"]["cursor"], cursor);
    let (answer, asked) = negotiated(vec![Ok(first.clone()), Ok(second.clone())]).await;
    let answer = answer.unwrap();
    assert_eq!(answer.outcome, WorkGroupsOutcome::Ok);
    assert_eq!(asked, [(2, None), (2, Some(cursor))]);
    assert_eq!(answer.pages, [first, second]);
    assert_eq!(answer.pages[0]["groups"].as_array().unwrap().len(), 50);
    assert_eq!(answer.pages[1]["groups"].as_array().unwrap().len(), 2);
    assert!(answer.pages[1]["nextCursor"].is_null());
}

#[tokio::test]
async fn beta_read_refuses_unexpected_contract_two_without_negotiating() {
    let unexpected = serde_json::from_str(include_str!(
        "../../../shared/work-groups/v2-a-exact-labelled.json"
    ))
    .unwrap();
    let (answer, cursors) = run(vec![Ok(unexpected)]).await;
    assert_eq!(answer.unwrap().outcome, WorkGroupsOutcome::Unavailable);
    assert_eq!(cursors, [None]);
}
