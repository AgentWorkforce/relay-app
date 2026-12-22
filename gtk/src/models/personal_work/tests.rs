//! Every case in `shared/personal-work/cases.json`, over the pinned
//! `session-intel-work-groups/1` goldens, as the Mac's
//! `PersonalWorkTests.swift` runs them.

use super::*;
use agent_relay_desktop_core::contract::work_groups::WorkGroupsOutcome;
use serde_json::Value;

const CASES: &str = include_str!("../../../../shared/personal-work/cases.json");

fn page(name: &str) -> Value {
    let text = match name {
        "page-one" => include_str!("../../../../shared/work-groups/page-one.json"),
        "page-two" => include_str!("../../../../shared/work-groups/page-two.json"),
        "after-revocation" => include_str!("../../../../shared/work-groups/after-revocation.json"),
        other => panic!("no fixture {other}"),
    };
    serde_json::from_str(text).unwrap()
}

fn cases() -> Vec<Value> {
    let doc: Value = serde_json::from_str(CASES).unwrap();
    doc["cases"].as_array().unwrap().clone()
}

fn text(value: &Value) -> String {
    value.as_str().unwrap().to_string()
}

fn chat(value: &Value) -> PersonalWorkChat {
    match value["kind"].as_str().unwrap() {
        "local" => PersonalWorkChat::Local {
            row: text(&value["row"]),
        },
        "none" => PersonalWorkChat::None(match value["reason"].as_str().unwrap() {
            "owner_not_attested" => PersonalWorkNoChat::OwnerNotAttested,
            other => panic!("no reason {other}"),
        }),
        other => panic!("no chat {other}"),
    }
}

fn scope(value: &Value) -> Option<WorkGroupsScope> {
    match value.as_str() {
        Some("person") => Some(WorkGroupsScope::Person),
        Some("workspace") => Some(WorkGroupsScope::Workspace),
        _ => None,
    }
}

/// A page a case names (a verbatim golden) or gives inline (synthetic).
fn case_page(page_value: &Value) -> Value {
    match page_value.as_str() {
        Some(name) => page(name),
        None => page_value.clone(),
    }
}

/// The view one case gives, with its scope replaced by `scope` when given.
fn run(case: &Value, replaced: Option<Option<WorkGroupsScope>>) -> PersonalWorkView {
    let answer = (!case["answer"].is_null()).then(|| {
        let outcome: WorkGroupsOutcome =
            serde_json::from_value(case["answer"]["outcome"].clone()).unwrap();
        let pages = case["answer"]["pages"]
            .as_array()
            .unwrap()
            .iter()
            .map(case_page)
            .collect();
        WorkGroupsAnswer {
            outcome,
            pages,
            reason: None,
        }
    });
    let local: Vec<_> = case["local"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| PersonalWorkLocalSession {
            source: text(&l["source"]),
            session_id: text(&l["sessionId"]),
            row: text(&l["row"]),
        })
        .collect();
    let roster: Vec<RosterAgent> = serde_json::from_value(case["roster"].clone()).unwrap();
    let read = PersonalWorkRead {
        scope: replaced.unwrap_or_else(|| scope(&case["scope"])),
        answer: answer.as_ref(),
        failed: case["readFailed"].as_bool().unwrap(),
        work_groups_identity: case["workGroupsIdentity"].as_str().unwrap(),
        identity: case["identity"].as_str().unwrap(),
        workspace: case["workspace"].as_str().unwrap(),
    };
    personal_work_view(&read, || PersonalWorkChats::new(&local, &roster))
}

#[test]
fn every_shared_case() {
    let cases = cases();
    assert!(cases.len() >= 23);
    for case in &cases {
        let name = case["name"].as_str().unwrap();
        let why = case["why"].as_str().unwrap();
        let view = run(case, None);
        match (case["expect"]["view"].as_str().unwrap(), &view) {
            ("reading", PersonalWorkView::Reading)
            | ("unavailable_scope", PersonalWorkView::UnavailableScope)
            | ("unavailable_read", PersonalWorkView::UnavailableRead) => {}
            ("ok", PersonalWorkView::Ok(topics)) => {
                let expected = case["expect"]["topics"].as_array().unwrap();
                let ids: Vec<_> = topics.iter().map(|t| t.topic.id.clone()).collect();
                let want: Vec<_> = expected.iter().map(|t| text(&t["topic"])).collect();
                assert_eq!(ids, want, "{name}: {why}");
                for (topic, want) in topics.iter().zip(expected) {
                    let rows: Vec<_> = topic
                        .sessions
                        .iter()
                        .map(|s| (s.node.session.key(), s.depth, s.chat.clone()))
                        .collect();
                    let want: Vec<_> = want["sessions"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|s| {
                            (
                                text(&s["key"]),
                                s["depth"].as_u64().unwrap() as usize,
                                chat(&s["chat"]),
                            )
                        })
                        .collect();
                    assert_eq!(rows, want, "{name}: {why}");
                }
            }
            (want, got) => panic!("{name}: expected {want}, got {got:?}. {why}"),
        }
    }
}

/// Authorized work is never dropped: every member of every group stays.
#[test]
fn no_member_is_dropped_whatever_the_chat() {
    for case in cases().iter().filter(|c| c["expect"]["view"] == "ok") {
        let PersonalWorkView::Ok(topics) = run(case, None) else {
            panic!("{}: no view", case["name"]);
        };
        for topic in topics {
            assert_eq!(
                topic.sessions.len(),
                topic.topic.member_count,
                "{}",
                case["name"]
            );
        }
    }
}

/// Without an attested person scope the view shows nothing, whatever could
/// be opened.
#[test]
fn no_scope_shows_nothing_even_with_a_local_session() {
    let case = cases()
        .into_iter()
        .find(|c| c["name"] == "local-session")
        .unwrap();
    assert_eq!(run(&case, Some(None)), PersonalWorkView::UnavailableScope);
    assert_eq!(
        run(&case, Some(Some(WorkGroupsScope::Workspace))),
        PersonalWorkView::UnavailableScope
    );
}

/// The words match the Mac's, character for character.
#[test]
fn copy_matches_the_mac() {
    let mac = include_str!("../../../../macos/Sources/RelayDesktopCore/PersonalWork.swift");
    for text in [
        PERSONAL_WORK_TITLE,
        PERSONAL_WORK_READING,
        PERSONAL_WORK_EMPTY,
        PERSONAL_WORK_UNAVAILABLE_SCOPE,
        PERSONAL_WORK_UNAVAILABLE_READ,
        PERSONAL_WORK_OWNER_NOT_ATTESTED,
    ] {
        assert!(
            mac.contains(&format!("\"{text}\"")),
            "the Mac does not say {text:?}"
        );
    }
}
