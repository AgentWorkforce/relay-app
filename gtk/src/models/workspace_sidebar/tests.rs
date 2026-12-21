//! The Mac's `WorkspaceSidebarTests` pin the same rows; its sources pin
//! the same words.

use super::*;
use serde_json::json;

const MAC_SIDEBAR: &str =
    include_str!("../../../../macos/Sources/RelayDesktopCore/WorkspaceSidebar.swift");
const MAC_HOME: &str = include_str!("../../../../macos/Sources/RelayDesktop/HomePage.swift");
const MAC_CHATS: &str =
    include_str!("../../../../macos/Sources/RelayDesktop/AgentChatsPanel.swift");
const MAC_NAVIGATION: &str =
    include_str!("../../../../macos/Sources/RelayDesktop/WorkspaceNavigation.swift");
const MAC_PAGES: &str = include_str!("../../../../macos/Sources/RelayDesktop/Navigation.swift");
const MAC_SESSIONS: &str =
    include_str!("../../../../macos/Sources/RelayDesktop/LocalSessionsView.swift");

fn agent(name: &str, address: Option<&str>, host: Option<&str>, place: &str) -> RosterAgent {
    serde_json::from_value(json!({
        "name": name,
        "address": address,
        "kind": "agent",
        "where": place,
        "status": "active",
        "liveness": "live",
        "last_seen_ms": null,
        "description": "",
        "host": host,
        "owner_hash": null,
        "session_id": null,
        "is_self": false,
    }))
    .unwrap()
}

#[test]
fn one_machine_is_one_row_whatever_its_spelling() {
    let roster = [
        agent("a", Some("a@ada-mac-mini-desktop"), None, "other_desktop"),
        agent(
            "b",
            Some("b@ada-mac-mini-229221621257396224"),
            None,
            "other_desktop",
        ),
        agent("c", None, Some("Ada-Mac-Mini"), "other_desktop"),
        agent(
            "d",
            Some("d@cloud-246859805091516416"),
            None,
            "other_desktop",
        ),
        agent("e", Some("e@lab-mini-desktop"), None, "other_desktop"),
        agent(
            "h",
            Some("h@ada-mac-mini-desktop-8735"),
            None,
            "other_desktop",
        ),
        agent(
            "f",
            Some("f@build-macbook-pro-254860309853634560"),
            None,
            "other_desktop",
        ),
        agent("g", None, None, "other_desktop"),
        agent("mine", Some("mine@here"), None, "this_computer"),
    ];
    let machines = WorkspaceMachine::list(
        "Agent’s MacBook Pro",
        &["Build-MacBook-Pro".into()],
        202,
        &roster,
    );
    let names: Vec<&str> = machines.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "Agent’s MacBook Pro",
            "Ada Mac Mini",
            "Another computer",
            "Cloud",
            "lab-mini"
        ]
    );
    let counts: Vec<usize> = machines.iter().map(|m| m.count).collect();
    assert_eq!(counts, [202, 4, 1, 1, 1]);
    assert_eq!(machines[0].kind, MachineKind::ThisComputer);
    assert_eq!(machines[3].kind, MachineKind::Cloud);
    let ada = machines.iter().find(|m| m.name == "Ada Mac Mini").unwrap();
    let agents: Vec<&str> = ada
        .agents(&roster)
        .iter()
        .map(|a| a.name.as_str())
        .collect();
    assert_eq!(agents, ["a", "b", "c", "h"]);
}

#[test]
fn machine_keys_ignore_case_ids_and_desktop_suffixes() {
    assert_eq!(machine_key("Ada-Mac-Mini"), "adamacmini");
    assert_eq!(machine_key("ada-mac-mini-desktop"), "adamacmini");
    assert_eq!(
        machine_key("bobs-macbook-pro-desktop-8735"),
        "bobsmacbookpro"
    );
    assert_eq!(machine_key("Bobs MacBook Pro"), "bobsmacbookpro");
    assert_eq!(machine_key("Studio.local"), "studio");
    assert_eq!(machine_key("box-10-0-0-4"), "box10004");
    assert_eq!(
        address_host(Some("x@box-10-0-0-27-desktop")).as_deref(),
        Some("box-10-0-0-27-desktop")
    );
    assert_eq!(address_host(Some("no-at-sign")), None);
}

fn session(id: &str, source: &str, state: &str) -> serde_json::Value {
    json!({
        "key": id, "session_id": id, "source": source, "title": id, "state": state,
        "reason": "", "nudge": null, "last_active_at": null, "push_key": null, "receipt": null,
    })
}

fn project(id: &str, at: &str, state: &str, sessions: Vec<serde_json::Value>) -> serde_json::Value {
    json!({
        "id": id, "name": id, "summary": "", "state": state, "next": null,
        "repositories": [], "last_active_at": at, "sessions": sessions,
    })
}

#[test]
fn topics_put_what_needs_the_person_first_then_the_newest() {
    let report: ProjectsReport = serde_json::from_value(json!({
        "generated_at": "2026-12-04T10:00:00Z",
        "briefing": { "headline": "", "stuck": [], "moving": [], "ready": [] },
        "projects": [
            project("old", "2026-12-04T08:00:00Z", "working", vec![session("1", "codex", "working")]),
            project("new", "2026-12-04T09:59:00.500Z", "idle", vec![session("2", "claude", "idle")]),
            project("stuck", "2026-12-03T08:00:00Z", "needs_you", vec![
                session("3", "codex", "needs_you"),
                session("4", "codex", "working"),
                session("5", "claude", "needs_you"),
            ]),
        ],
    }))
    .unwrap();
    let topics = WorkTopic::list(Some(&report));
    let ids: Vec<&str> = topics.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, ["stuck", "new", "old"]);
    assert_eq!(topics[0].needs_you, 2);
    assert_eq!(topics[0].sources, ["codex", "claude"]);
    assert_eq!(topics[0].chats_text(), "3 chats");
    assert!(topics[1].updated_at.is_some());
    let now = topic_date("2026-12-04T10:00:00Z").unwrap();
    assert_eq!(topic_age(topics[2].updated_at, now), "2h");
    assert_eq!(
        topic_age(Some(now - chrono::Duration::seconds(30)), now),
        "now"
    );
    assert_eq!(topic_age(None, now), "");
}

/// Every word Linux and Windows show is the Mac's.
#[test]
fn cloud_servers_are_one_row_listed_server_by_server() {
    let roster = [
        agent(
            "lead",
            Some("lead@ip-192-0-2-8-desktop"),
            None,
            "other_desktop",
        ),
        agent(
            "worker",
            Some("worker@ip-192-0-2-22-100000000000000001"),
            None,
            "other_desktop",
        ),
        agent(
            "helper",
            Some("helper@ip-192-0-2-8-100000000000000002"),
            None,
            "other_desktop",
        ),
        agent(
            "named",
            None,
            Some("ip-192-0-2-4.ec2.internal"),
            "other_desktop",
        ),
        agent(
            "ada",
            Some("ada@ada-mac-mini-desktop"),
            None,
            "other_desktop",
        ),
        agent(
            "skip",
            Some("skip@cloud-100000000000000003"),
            None,
            "other_desktop",
        ),
    ];
    let machines = WorkspaceMachine::list("Agent’s MacBook Pro", &[], 3, &roster);
    let names: Vec<&str> = machines
        .iter()
        .map(|machine| machine.name.as_str())
        .collect();
    assert_eq!(
        names,
        [
            "Agent’s MacBook Pro",
            "ada-mac-mini",
            "Cloud",
            "Cloud servers"
        ]
    );
    let servers = machines
        .iter()
        .find(|machine| machine.kind == MachineKind::Servers)
        .unwrap();
    assert_eq!(servers.id, WorkspaceMachine::CLOUD_SERVERS);
    assert_eq!(servers.count, 4);
    let groups = servers.agent_groups(&roster);
    let titles: Vec<Option<&str>> = groups.iter().map(|(title, _)| title.as_deref()).collect();
    assert_eq!(
        titles,
        [
            Some("Server 192.0.2.4"),
            Some("Server 192.0.2.8"),
            Some("Server 192.0.2.22")
        ]
    );
    let agents: Vec<Vec<&str>> = groups
        .iter()
        .map(|(_, agents)| agents.iter().map(|agent| agent.name.as_str()).collect())
        .collect();
    assert_eq!(
        agents,
        [vec!["named"], vec!["helper", "lead"], vec!["worker"]]
    );
    assert_eq!(servers.agents(&roster).len(), 4);
    assert_eq!(server_address("ip-192-0-2-999"), None);
    assert_eq!(server_address("ipad-mini"), None);
    assert_eq!(server_address("IP-192-0-2-4").as_deref(), Some("192.0.2.4"));
    assert_eq!(machine_server_text("192.0.2.4"), "Server 192.0.2.4");
    assert!(MAC_SIDEBAR.contains("\"Server \\(address)\""));
}

#[test]
fn the_words_are_the_macs() {
    let mac = [
        MAC_SIDEBAR,
        MAC_HOME,
        MAC_CHATS,
        MAC_NAVIGATION,
        MAC_PAGES,
        MAC_SESSIONS,
    ]
    .concat();
    for words in [
        SIDEBAR_HOME,
        SIDEBAR_SESSIONS,
        SIDEBAR_MACHINES,
        SIDEBAR_SAVED_VIEWS,
        SIDEBAR_NO_SAVED_VIEWS,
        SIDEBAR_THIS_COMPUTER,
        SIDEBAR_CLOUD_SERVERS,
        MACHINE_SUBTITLE,
        HOME_HEADING,
        HOME_PLACEHOLDER,
        HOME_SCOPE,
        HOME_DICTATE,
        HOME_SEND,
        HOME_TURN_ON,
        HOME_OFF,
        HOME_LOADING,
        HOME_SENDING,
        HOME_AWAITING_REPLY,
        HOME_UNCONFIRMED,
        HOME_SEND_AGAIN,
        HOME_DISMISS,
        HOME_SUGGESTIONS_TITLE,
        HOME_CURRENT_WORK,
        HOME_REFRESH,
        HOME_READING,
        HOME_EMPTY,
        HOME_TRY_AGAIN,
        HOME_NOT_ON_THIS_COMPUTER,
        AGENT_CHATS_CHATS,
        AGENT_CHATS_TOPICS,
        AGENT_CHATS_SEARCH_TOPICS,
        AGENT_CHATS_ALL,
        AGENT_CHATS_NEEDS_YOU,
        AGENT_CHATS_ACTIVE,
        AGENT_CHATS_SHOW_HIDDEN,
        AGENT_CHATS_HIDDEN,
        AGENT_CHATS_UNHIDE,
        TOPICS_GROUPING,
        TOPICS_EMPTY,
        TOPICS_GROUP,
        SAVED_VIEW_DEFAULT,
        SAVED_VIEW_OPEN_BY_DEFAULT,
        SAVED_VIEW_NOT_BY_DEFAULT,
        SAVED_VIEW_DELETE,
        SAVED_VIEW_ON_THE_RELAY,
        SAVED_VIEW_NOT_UPLOADED,
        SESSIONS_EMPTY,
        SESSIONS_EMPTY_DETAIL,
        SESSIONS_NO_MATCHES,
        SESSIONS_CLEAR_SEARCH,
        SIDEBAR_SETTINGS,
        SIDEBAR_BACK_TO_APP,
        MACHINE_EMPTY,
        MACHINE_MESSAGE,
        MACHINE_OPEN_SESSION,
        REMOTE_BACK,
        REMOTE_EARLIER,
        REMOTE_READING,
        REMOTE_LOADING,
        REMOTE_NO_SESSION,
        REMOTE_EMPTY,
        "1 agent on the relay",
        "agents on the relay",
    ] {
        assert!(
            mac.contains(&format!("\"{words}")) || mac.contains(words),
            "{words}"
        );
    }
    for suggestion in HOME_SUGGESTIONS {
        assert!(
            MAC_HOME.contains(&format!("\"{suggestion}\"")),
            "{suggestion}"
        );
    }
    assert_eq!(machine_agents_text(1), "1 agent on the relay");
    assert_eq!(machine_agents_text(3), "3 agents on the relay");
}
