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
        "relay" => PersonalWorkChat::Relay {
            address: text(&value["address"]),
        },
        "none" => PersonalWorkChat::None(match value["reason"].as_str().unwrap() {
            "not_on_this_computer" => PersonalWorkNoChat::NotOnThisComputer,
            "unconfirmed" => PersonalWorkNoChat::Unconfirmed,
            other => panic!("no reason {other}"),
        }),
        other => panic!("no chat {other}"),
    }
}

/// The view one case gives, with its scope overridden by `scope`.
fn run(case: &Value, scope: Option<Option<WorkGroupsScope>>) -> PersonalWorkView {
    let outcome: WorkGroupsOutcome =
        serde_json::from_value(case["answer"]["outcome"].clone()).unwrap();
    let pages = case["answer"]["pages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| page(n.as_str().unwrap()))
        .collect();
    let answer = WorkGroupsAnswer {
        outcome,
        pages,
        reason: None,
    };
    let attested = scope.unwrap_or(match case["answer"]["scope"].as_str() {
        Some("person") => Some(WorkGroupsScope::Person),
        Some("workspace") => Some(WorkGroupsScope::Workspace),
        _ => None,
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
    personal_work_view(&PersonalWorkInputs {
        answer: Some(&answer),
        scope: attested,
        workspace: "example-workspace",
        identity: case["identity"].as_str().unwrap(),
        work_groups_identity: case["workGroupsIdentity"].as_str().unwrap(),
        local: &local,
        roster: &roster,
        roster_identity: case["rosterIdentity"].as_str().unwrap(),
    })
}

#[test]
fn every_shared_case() {
    let cases = cases();
    assert!(cases.len() >= 20);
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

/// Without an attested person scope the view shows nothing, whatever else
/// could be bound.
#[test]
fn no_scope_shows_nothing_even_with_verified_chats() {
    let case = cases()
        .into_iter()
        .find(|c| c["name"] == "local-and-verified-relay")
        .unwrap();
    assert_eq!(run(&case, Some(None)), PersonalWorkView::UnavailableScope);
}

/// The words match the Mac's, character for character.
#[test]
fn copy_matches_the_mac() {
    let mac = include_str!("../../../../macos/Sources/RelayDesktopCore/PersonalWork.swift");
    for text in [
        PERSONAL_WORK_TITLE,
        PERSONAL_WORK_UNAVAILABLE_SCOPE,
        PERSONAL_WORK_UNAVAILABLE_READ,
        PERSONAL_WORK_NOT_ON_THIS_COMPUTER,
        PERSONAL_WORK_UNCONFIRMED,
    ] {
        assert!(
            mac.contains(&format!("\"{text}\"")),
            "the Mac does not say {text:?}"
        );
    }
}
