//! The same goldens and cases as the Mac's `WorkGroupsTests.swift`.

use super::*;
use agent_relay_desktop_core::contract::work_groups::{WorkGroupsAnswer, WorkGroupsOutcome};

fn page(name: &str) -> WorkGroupsPage {
    let text = match name {
        "page-one" => include_str!("../../../../shared/work-groups/page-one.json"),
        "page-two" => include_str!("../../../../shared/work-groups/page-two.json"),
        "after-revocation" => include_str!("../../../../shared/work-groups/after-revocation.json"),
        "hierarchy-cases" => include_str!("../../../../shared/work-groups/hierarchy-cases.json"),
        other => panic!("no fixture {other}"),
    };
    serde_json::from_str(text).unwrap()
}

fn at(text: &str) -> DateTime<Utc> {
    parse_time(text).unwrap()
}

fn ids(nodes: &[WorkGroupNode]) -> Vec<&str> {
    nodes
        .iter()
        .map(|n| n.session.session_id.as_str())
        .collect()
}

fn hierarchy() -> (WorkGroupsPage, WorkGroupTopic) {
    let page = page("hierarchy-cases");
    let group = page
        .groups
        .iter()
        .find(|g| g.id == "explicit.hierarchy-cases")
        .unwrap()
        .clone();
    (page, WorkGroupTopic::new(&group))
}

#[test]
fn page_one_is_a_topic_with_its_summary_state_pull_requests_and_open_request() {
    let groups = work_groups_traversal(&[page("page-one")], "example-workspace").unwrap();
    let topic = &WorkGroupTopic::list(&groups)[0];
    assert_eq!(topic.id, "explicit.example-task");
    assert_eq!(topic.label, "Review the export changes");
    assert!(!topic.suggested);
    assert_eq!(topic.state, WorkGroupState::Open);
    let pulls: Vec<_> = topic
        .pull_requests
        .iter()
        .map(WorkGroupPullRequest::text)
        .collect();
    assert_eq!(pulls, ["example/demo#7", "example/demo#11"]);
    assert_eq!(topic.open_requests, 1);
    assert_eq!(
        work_group_open_requests(topic.open_requests),
        "1 open request"
    );
    assert_eq!(work_group_sessions(topic.member_count), "3 sessions");
}

#[test]
fn page_one_nests_only_the_spawn_and_leaves_the_other_sessions_as_roots() {
    let topic = WorkGroupTopic::new(&page("page-one").groups[0]);
    assert_eq!(ids(&topic.members), ["example-a", "example-b"]);
    assert_eq!(ids(&topic.members[0].children), ["example-child"]);
    assert!(topic.members[1].children.is_empty());
    let all: usize = topic.members.iter().map(|n| n.flattened().len()).sum();
    assert_eq!(all, 3);
}

#[test]
fn presence_shows_only_until_it_expires() {
    let topic = WorkGroupTopic::new(&page("page-one").groups[0]);
    let b = &topic.members[1];
    assert!(b.is_present(at("2000-01-01T00:01:00Z")));
    assert!(!b.is_present(at("2000-01-01T00:02:00Z")));
    assert!(!b.is_present(at("1999-12-31T23:59:59Z")));
    assert!(!topic.members[0].is_present(at("2000-01-01T00:01:00Z")));
    assert_eq!(topic.present(at("2000-01-01T00:01:00Z")), 1);
    assert_eq!(topic.present(at("2000-01-01T00:02:00Z")), 0);
}

#[test]
fn both_pages_are_one_traversal_and_finished_work_sorts_last() {
    let groups =
        work_groups_traversal(&[page("page-one"), page("page-two")], "example-workspace").unwrap();
    let topics = WorkGroupTopic::list(&groups);
    let order: Vec<_> = topics.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(order, ["explicit.example-task", "suggested.example-anchor"]);
    let suggested = &topics[1];
    assert!(suggested.suggested);
    assert_eq!(suggested.label, "Document export behavior");
    assert_eq!(suggested.state, WorkGroupState::Completed);
    assert_eq!(suggested.open_requests, 1);
    assert!(suggested.pull_requests.is_empty());
}

#[test]
fn after_revocation_the_hidden_sessions_and_their_links_are_gone() {
    let groups = work_groups_traversal(&[page("after-revocation")], "example-workspace").unwrap();
    let topic = WorkGroupTopic::new(&groups[0]);
    assert_eq!(topic.id, "explicit.example-task");
    let all: Vec<_> = topic
        .members
        .iter()
        .flat_map(WorkGroupNode::flattened)
        .map(|n| n.session.session_id.as_str())
        .collect();
    assert_eq!(all, ["example-a"]);
    let pulls: Vec<_> = topic
        .pull_requests
        .iter()
        .map(WorkGroupPullRequest::text)
        .collect();
    assert_eq!(pulls, ["example/demo#7"]);
    assert_eq!(work_group_sessions(topic.member_count), "1 session");
}

#[test]
fn hierarchy_allows_several_roots_and_suppresses_cycles_and_repeats() {
    fn shape(node: &WorkGroupNode) -> String {
        if node.children.is_empty() {
            node.session.session_id.clone()
        } else {
            let kids: Vec<_> = node.children.iter().map(shape).collect();
            format!("{}({})", node.session.session_id, kids.join(","))
        }
    }
    let (_, topic) = hierarchy();
    let shapes: Vec<_> = topic.members.iter().map(shape).collect();
    assert_eq!(shapes, ["r1(c1,c2)", "r2", "x(y)"]);
    let all: usize = topic.members.iter().map(|n| n.flattened().len()).sum();
    assert_eq!(all, 6);
    assert_eq!(topic.members[2].name, "synthetic session");
    assert_eq!(topic.members[0].name, "Session r1");
}

#[test]
fn the_outline_indents_each_session_under_its_spawner() {
    let (_, topic) = hierarchy();
    let rows: Vec<_> = topic
        .outline()
        .iter()
        .map(|(depth, node)| format!("{depth}:{}", node.session.session_id))
        .collect();
    assert_eq!(rows, ["0:r1", "1:c1", "1:c2", "0:r2", "0:x", "1:y"]);
}

#[test]
fn a_topics_search_reads_the_label_and_pull_requests() {
    let topic = WorkGroupTopic::new(&page("page-one").groups[0]);
    assert!(topic.matches(""));
    assert!(topic.matches("  export "));
    assert!(topic.matches("DEMO#11"));
    assert!(!topic.matches("demo#12"));
    assert!(!topic.matches("example-a"));
    assert_eq!(work_group_active(1), "1 active");
    assert_eq!(work_group_active(2), "2 active");
}

#[test]
fn hierarchy_counts_distinct_open_requests_and_pull_requests() {
    let (_, topic) = hierarchy();
    assert_eq!(topic.label, WORK_GROUP_UNTITLED);
    assert_eq!(topic.state, WorkGroupState::Unknown);
    assert_eq!(topic.open_requests, 2);
    let pulls: Vec<_> = topic
        .pull_requests
        .iter()
        .map(WorkGroupPullRequest::text)
        .collect();
    assert_eq!(pulls, ["Example/Demo#3", "example/demo#4"]);
}

#[test]
fn hierarchy_presence_is_half_open() {
    let (page, topic) = hierarchy();
    let as_of = at(&page.as_of);
    let nodes: HashMap<_, _> = topic
        .members
        .iter()
        .flat_map(WorkGroupNode::flattened)
        .map(|n| (n.session.session_id.as_str(), n))
        .collect();
    assert!(!nodes["r1"].is_present(as_of), "expires at asOf");
    assert!(!nodes["c1"].is_present(as_of), "observed after asOf");
    assert!(nodes["r2"].is_present(as_of));
    assert_eq!(topic.present(as_of), 1);
}

#[test]
fn open_requests_first_then_open_then_finished() {
    let topics = WorkGroupTopic::list(&page("hierarchy-cases").groups);
    let order: Vec<_> = topics.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(
        order,
        [
            "explicit.hierarchy-cases",
            "suggested.b-open",
            "explicit.a-completed"
        ]
    );
}

#[test]
fn a_traversal_that_breaks_the_contract_is_refused_whole() {
    let one = page("page-one");
    let two = page("page-two");
    let reduced = page("after-revocation");
    let ws = "example-workspace";
    assert_eq!(
        work_groups_traversal(std::slice::from_ref(&one), "other"),
        Err(WorkGroupsInvalid::Workspace)
    );
    assert_eq!(
        work_groups_traversal(&[one.clone(), reduced], ws),
        Err(WorkGroupsInvalid::Snapshot)
    );
    assert_eq!(
        work_groups_traversal(&[one.clone(), one.clone()], ws),
        Err(WorkGroupsInvalid::RepeatedGroup)
    );
    assert_eq!(
        work_groups_traversal(&[], ws),
        Err(WorkGroupsInvalid::Empty)
    );
    assert!(work_groups_traversal(&[one, two], ws).is_ok());
}

#[test]
fn a_member_count_that_does_not_match_is_refused() {
    let text = include_str!("../../../../shared/work-groups/page-one.json")
        .replace("\"memberCount\": 3", "\"memberCount\": 4");
    let page: WorkGroupsPage = serde_json::from_str(&text).unwrap();
    assert_eq!(
        work_groups_traversal(&[page], "example-workspace"),
        Err(WorkGroupsInvalid::MemberCount)
    );
}

#[test]
fn topics_come_from_work_groups_only_when_they_were_read() {
    let topics = WorkGroupTopic::list(&page("page-one").groups);
    let source = TopicsSource::new(Some(topics.clone()));
    assert_eq!(source, TopicsSource::WorkGroups(topics));
    assert_eq!(source.label(), "From your sessions");
    assert_eq!(TopicsSource::new(None), TopicsSource::SkipProjects);
    assert_eq!(TopicsSource::new(None).label(), "Skip's projects");
    // An empty traversal is an answer: no topics, not Skip's projects.
    assert_eq!(
        TopicsSource::new(Some(vec![])),
        TopicsSource::WorkGroups(vec![])
    );
}

/// The words match the Mac's, character for character.
#[test]
fn copy_matches_the_mac() {
    let mac = include_str!("../../../../macos/Sources/RelayDesktopCore/WorkGroups.swift");
    for text in [
        WORK_GROUP_UNTITLED,
        WORK_GROUP_SUGGESTED,
        TOPICS_FROM_PIPELINE,
        TOPICS_FROM_SKIP,
        WORK_GROUP_COMPLETED,
        TOPICS_FROM_PIPELINE_EMPTY,
        TOPICS_NO_MATCH,
        "1 open request",
        " active\"",
        "1 session",
        "open requests\"",
        "sessions\"",
        " session\"",
    ] {
        assert!(mac.contains(text), "the Mac does not say {text:?}");
    }
}

#[test]
fn a_core_answer_becomes_topics_only_when_it_is_one_traversal() {
    let raw = |text: &str| serde_json::from_str::<serde_json::Value>(text).unwrap();
    let one = raw(include_str!("../../../../shared/work-groups/page-one.json"));
    let two = raw(include_str!("../../../../shared/work-groups/page-two.json"));
    let reduced = raw(include_str!(
        "../../../../shared/work-groups/after-revocation.json"
    ));
    let answer = |outcome, pages: Vec<serde_json::Value>| WorkGroupsAnswer {
        negotiated_contract: None,
        outcome,
        pages,
        reason: None,
    };
    let both = answer(WorkGroupsOutcome::Ok, vec![one.clone(), two.clone()]);
    let ids: Vec<_> = WorkGroupTopic::from_answer(&both, "example-workspace")
        .unwrap()
        .into_iter()
        .map(|topic| topic.id)
        .collect();
    assert_eq!(ids, ["explicit.example-task", "suggested.example-anchor"]);
    assert!(WorkGroupTopic::from_answer(&both, "another-workspace").is_none());
    let mixed = answer(WorkGroupsOutcome::Ok, vec![one, reduced]);
    assert!(WorkGroupTopic::from_answer(&mixed, "example-workspace").is_none());
    let denied = answer(WorkGroupsOutcome::Denied, vec![two]);
    assert!(WorkGroupTopic::from_answer(&denied, "example-workspace").is_none());
    let unreadable = answer(WorkGroupsOutcome::Ok, vec![serde_json::json!("page")]);
    assert!(WorkGroupTopic::from_answer(&unreadable, "example-workspace").is_none());
}

#[test]
fn a_refused_traversal_is_an_error_that_says_why() {
    let error: Box<dyn std::error::Error> = Box::new(WorkGroupsInvalid::Snapshot);
    assert_eq!(error.to_string(), "the pages are from different snapshots");
}

fn v2_page(name: &str) -> WorkGroupsPage {
    let text = match name {
        "a" => include_str!("../../../../shared/work-groups/v2-a-exact-labelled.json"),
        "c" => include_str!("../../../../shared/work-groups/v2-c-revoked-member.json"),
        "shared" => include_str!("../../../../shared/work-groups/v2-d-semantic-shared.json"),
        "labelled" => include_str!("../../../../shared/work-groups/v2-d-semantic-labelled.json"),
        "reduced" => {
            include_str!("../../../../shared/work-groups/v2-e-semantic-reduced-visibility.json")
        }
        _ => unreachable!(),
    };
    serde_json::from_str(text).unwrap()
}

#[test]
fn v2_exact_title_and_generated_summary_are_distinct_and_expire() {
    let groups = work_groups_traversal(&[v2_page("a")], "example-workspace").unwrap();
    let topic = WorkGroupTopic::with_generated_labels(&groups[0], at("2000-01-01T00:15:00Z"), true);
    assert_eq!(topic.label, "Bucket and worker migration");
    assert!(topic
        .generated_summary
        .starts_with("Moving the pipeline buckets"));
    assert_eq!(topic.member_count, 3);
    let expired =
        WorkGroupTopic::with_generated_labels(&groups[0], at("2000-01-03T00:00:00Z"), true);
    assert_eq!(expired.label, WORK_GROUP_UNTITLED);
    assert!(expired.generated_summary.is_empty());
    let cached = topic.refreshed(at("2000-01-03T00:00:00Z"));
    assert_eq!(cached.label, expired.label);
    assert!(cached.generated_summary.is_empty());
    assert_eq!(cached.members, topic.members);
}

#[test]
fn v2_labels_never_change_semantic_membership_and_reduced_views_omit_it_whole() {
    let shared = work_groups_traversal(&[v2_page("shared")], "example-workspace").unwrap();
    let labelled = work_groups_traversal(&[v2_page("labelled")], "example-workspace").unwrap();
    let membership = |groups: &[WorkGroup]| {
        groups
            .iter()
            .map(|g| {
                (
                    g.id.clone(),
                    g.members
                        .iter()
                        .map(|m| m.session.key())
                        .collect::<HashSet<_>>(),
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(membership(&shared), membership(&labelled));
    let semantic = labelled.iter().find(|g| g.kind == "semantic").unwrap();
    let topic = WorkGroupTopic::with_generated_labels(semantic, at("2000-01-01T00:15:00Z"), true);
    assert!(!topic.generated_summary.is_empty());
    assert!(topic.expires_at.is_some());
    assert_eq!(ids(&topic.members), ["session-a", "session-b"]);
    let reduced = work_groups_traversal(&[v2_page("reduced")], "example-workspace").unwrap();
    assert!(!reduced.iter().any(|g| g.kind == "semantic"));
    let revoked = work_groups_traversal(&[v2_page("c")], "example-workspace").unwrap();
    let topic =
        WorkGroupTopic::with_generated_labels(&revoked[0], at("2000-01-01T00:15:00Z"), true);
    assert_eq!(topic.label, "Storage migration");
    assert!(topic.generated_summary.is_empty());
    assert_eq!(topic.member_count, 2);
}

#[test]
fn v2_inconsistent_metadata_and_mixed_contracts_are_refused_whole() {
    assert_eq!(
        work_groups_traversal(&[v2_page("a"), page("page-two")], "example-workspace"),
        Err(WorkGroupsInvalid::Contract)
    );
    let mut bad = v2_page("a");
    bad.groups[0].raw["generatedSummary"] =
        serde_json::json!({"text":"Bucket and worker migration repeats the title"});
    assert_eq!(
        work_groups_traversal(&[bad], "example-workspace"),
        Err(WorkGroupsInvalid::Metadata)
    );
    let mut bad = v2_page("shared");
    let group = bad
        .groups
        .iter_mut()
        .find(|g| g.kind == "semantic")
        .unwrap();
    group.raw["members"][0]["membershipEvidence"][0]["session"]["sessionId"] =
        serde_json::json!("outside-member");
    assert_eq!(
        work_groups_traversal(&[bad], "example-workspace"),
        Err(WorkGroupsInvalid::Metadata)
    );
}

#[test]
fn canonical_v2_continuation_is_one_snapshot_and_pending_labels_keep_task_titles() {
    let first: WorkGroupsPage = serde_json::from_str(include_str!(
        "../../../../shared/work-groups/v2-i-continuation-page1.json"
    ))
    .unwrap();
    let second: WorkGroupsPage = serde_json::from_str(include_str!(
        "../../../../shared/work-groups/v2-i-continuation-page2.json"
    ))
    .unwrap();
    let groups =
        work_groups_traversal(&[first.clone(), second.clone()], "example-workspace").unwrap();
    assert_eq!(groups.len(), 52);
    assert_eq!(groups.iter().filter(|g| g.kind == "explicit").count(), 51);
    let semantic = groups.iter().find(|g| g.kind == "semantic").unwrap();
    let topic = WorkGroupTopic::with_generated_labels(semantic, at("2026-12-09T00:00:00Z"), true);
    assert_eq!(ids(&topic.members), ["session-a", "session-b"]);
    assert!(
        topic.generated_summary.is_empty(),
        "labels off never manufactures an AI summary"
    );
    let mut stale = second;
    stale.snapshot_id.push_str("-replacement");
    assert!(work_groups_traversal(&[first, stale], "example-workspace").is_err());
    let pending = work_groups_traversal(&[v2_page("labelled")], "example-workspace").unwrap();
    let exact = pending.iter().find(|g| g.kind == "explicit").unwrap();
    let topic = WorkGroupTopic::with_generated_labels(exact, at("2000-01-01T00:15:00Z"), true);
    assert_eq!(topic.label, "Rotate CI tokens");
    assert!(
        topic.generated_summary.is_empty(),
        "missing own-audience output retains task-title fallback"
    );
}

#[test]
fn beta_rejects_unexpected_v2_and_ignores_generated_labels_and_semantic_groups() {
    let page = v2_page("a");
    let topic = WorkGroupTopic::at(&page.groups[0], at("2000-01-01T00:15:00Z"));
    assert_eq!(topic.label, WORK_GROUP_UNTITLED);
    assert!(topic.generated_summary.is_empty());
    let answer = WorkGroupsAnswer {
        negotiated_contract: None,
        outcome: WorkGroupsOutcome::Ok,
        pages: vec![serde_json::from_str(include_str!(
            "../../../../shared/work-groups/v2-a-exact-labelled.json"
        ))
        .unwrap()],
        reason: None,
    };
    assert!(WorkGroupTopic::from_answer(&answer, "example-workspace").is_none());
    let groups = work_groups_traversal(&[v2_page("labelled")], "example-workspace").unwrap();
    assert!(WorkGroupTopic::list(&groups)
        .iter()
        .all(|topic| !topic.id.starts_with("semantic")));
}

#[test]
fn admitted_v2_labels_expire_without_changing_membership() {
    let page = serde_json::from_str(include_str!(
        "../../../../shared/work-groups/v2-a-exact-labelled.json"
    ))
    .unwrap();
    let answer = WorkGroupsAnswer {
        negotiated_contract: Some(2),
        outcome: WorkGroupsOutcome::Ok,
        pages: vec![page],
        reason: None,
    };
    let shown =
        WorkGroupTopic::from_answer_at(&answer, "example-workspace", at("2000-01-01T00:15:00Z"))
            .unwrap();
    assert_eq!(shown[0].label, "Bucket and worker migration");
    assert!(shown[0]
        .generated_summary
        .starts_with("Moving the pipeline buckets"));
    let expired =
        WorkGroupTopic::from_answer_at(&answer, "example-workspace", at("2000-01-03T00:00:00Z"))
            .unwrap();
    assert_eq!(expired[0].label, WORK_GROUP_UNTITLED);
    assert!(expired[0].generated_summary.is_empty());
    assert_eq!(shown[0].members, expired[0].members);
    let mut disabled = answer.clone();
    disabled.pages[0]["labels"]["state"] = serde_json::json!("off");
    let plain =
        WorkGroupTopic::from_answer_at(&disabled, "example-workspace", at("2000-01-01T00:15:00Z"))
            .unwrap();
    assert_eq!(plain[0].label, WORK_GROUP_UNTITLED);
    assert!(plain[0].generated_summary.is_empty());
    assert_eq!(plain[0].members, shown[0].members);
    assert!(WorkGroupTopic::from_answer_at(
        &answer,
        "another-workspace",
        at("2000-01-01T00:15:00Z")
    )
    .is_none());
    let mut unmarked = answer.clone();
    unmarked.negotiated_contract = None;
    assert!(WorkGroupTopic::from_answer(&unmarked, "example-workspace").is_none());
    let mut unknown = answer;
    unknown.negotiated_contract = Some(3);
    assert!(WorkGroupTopic::from_answer(&unknown, "example-workspace").is_none());
}

#[test]
fn v2_admission_never_enables_semantic_groups_or_relabels_v1() {
    let mut answer = WorkGroupsAnswer {
        negotiated_contract: Some(2),
        outcome: WorkGroupsOutcome::Ok,
        pages: vec![serde_json::from_str(include_str!(
            "../../../../shared/work-groups/v2-d-semantic-labelled.json"
        ))
        .unwrap()],
        reason: None,
    };
    let shown =
        WorkGroupTopic::from_answer_at(&answer, "example-workspace", at("2000-01-01T00:15:00Z"))
            .unwrap();
    assert!(!shown.is_empty());
    assert!(shown
        .iter()
        .all(|topic| !topic.id.starts_with("wg_semantic_")));
    answer.pages =
        vec![
            serde_json::from_str(include_str!("../../../../shared/work-groups/page-one.json"))
                .unwrap(),
        ];
    assert!(WorkGroupTopic::from_answer(&answer, "example-workspace").is_none());
}
