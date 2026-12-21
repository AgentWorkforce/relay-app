//! Every route against a mock Control server that keeps the directory in
//! memory and can be told to refuse, go stale or fail.

use super::*;
use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};

const WS: &str = "ws-1";
const ADMIN: &str = "user-admin";
const MEMBER: &str = "user-member";
const THIRD: &str = "user-third";
const G1: &str = "6f1c2a7e-0b8d-4c35-9a51-3e2f7d9b4c10";
const G2: &str = "a3d9e2f1-7c4b-4e8a-b6d5-0f1e2c3b4a59";
const NEW: &str = "0e8f1d2c-3b4a-4596-8778-695a4b3c2d1e";
const THIRD_GROUP: &str = "1a2b3c4d-5e6f-4a7b-8c9d-0e1f2a3b4c5d";

#[derive(Default)]
struct Server {
    /// id → (display_name, state)
    groups: BTreeMap<String, (String, String)>,
    members: BTreeMap<String, Vec<String>>,
    /// (user id, name, role)
    roster: Vec<(String, String, String)>,
    /// Answers sent instead of the server's own, for the first request
    /// whose `METHOD path` ends with the key.
    forced: Vec<(String, VecDeque<Result<Answer, Unreachable>>)>,
    asked: Vec<(String, String, Option<Value>)>,
    counts_in_list: bool,
}

fn reply(status: u16, body: Value) -> Result<Answer, Unreachable> {
    Ok(Answer { status, body })
}

fn unreachable() -> Result<Answer, Unreachable> {
    Err(Unreachable::default())
}

impl Server {
    fn new() -> RefCell<Self> {
        let mut server = Server::default();
        server
            .groups
            .insert(G1.into(), ("Research".into(), "active".into()));
        server
            .groups
            .insert(G2.into(), ("Old team".into(), "tombstoned".into()));
        server.members.insert(G1.into(), vec![MEMBER.into()]);
        server.roster = vec![
            (ADMIN.into(), "Ada Admin".into(), "admin".into()),
            (MEMBER.into(), "Mo Member".into(), "member".into()),
            (THIRD.into(), "Bea Third".into(), "member".into()),
        ];
        RefCell::new(server)
    }

    fn force(&mut self, route: &str, answers: Vec<Result<Answer, Unreachable>>) {
        self.forced.push((route.into(), answers.into()));
    }

    fn handle(
        &mut self,
        method: &str,
        path: &str,
        body: Option<Value>,
    ) -> Result<Answer, Unreachable> {
        self.asked.push((method.into(), path.into(), body.clone()));
        let route = format!("{method} {path}");
        if let Some((_, queue)) = self
            .forced
            .iter_mut()
            .find(|(key, queue)| route.ends_with(key.as_str()) && !queue.is_empty())
        {
            return queue.pop_front().unwrap();
        }
        let base = directory_path(WS);
        if path == ROSTER_PATH && method == "GET" {
            let members: Vec<Value> = self
                .roster
                .iter()
                .map(|(id, name, role)| json!({ "userId": id, "name": name, "role": role, "email": format!("{id}@example.com") }))
                .collect();
            return reply(200, json!({ "members": members }));
        }
        let Some(rest) = path.strip_prefix(&base) else {
            return reply(404, json!({ "error": "not_found" }));
        };
        let parts: Vec<&str> = rest.split('/').filter(|p| !p.is_empty()).collect();
        match (method, parts.as_slice()) {
            ("GET", []) => {
                // As Control (relay-control group-directory store): active
                // groups only, as `{id, display_name}`; a retired group is
                // not listed.
                let groups: Vec<Value> = self
                    .groups
                    .iter()
                    .filter(|(_, (_, state))| state == "active")
                    .map(|(id, (name, _))| {
                        let mut row = json!({ "id": id, "display_name": name });
                        if self.counts_in_list {
                            row["member_count"] = json!(self.members.get(id).map_or(0, Vec::len));
                        }
                        row
                    })
                    .collect();
                reply(200, json!({ "groups": groups }))
            }
            ("POST", []) => {
                let name = body.unwrap()["display_name"].as_str().unwrap().to_owned();
                if self
                    .groups
                    .values()
                    .any(|(n, _)| n.eq_ignore_ascii_case(&name))
                {
                    return reply(409, json!({ "code": "name_in_use" }));
                }
                self.groups.insert(NEW.into(), (name, "active".into()));
                reply(201, json!({ "id": NEW }))
            }
            ("PATCH", [id]) => match self.groups.get_mut(*id) {
                Some(group) => {
                    group.0 = body.unwrap()["display_name"].as_str().unwrap().into();
                    reply(200, json!({}))
                }
                None => reply(404, json!({ "error": "unknown_group" })),
            },
            ("DELETE", [id]) => match self.groups.get_mut(*id) {
                Some(group) => {
                    group.1 = "tombstoned".into();
                    reply(204, Value::Null)
                }
                None => reply(404, json!({ "error": "unknown_group" })),
            },
            ("GET", [id, "members"]) => match self.members.get(*id) {
                Some(members) => reply(
                    200,
                    json!({ "members": members.iter().map(|m| json!({ "user_id": m })).collect::<Vec<_>>() }),
                ),
                None if self.groups.contains_key(*id) => reply(200, json!({ "members": [] })),
                None => reply(404, json!({ "error": "unknown_group" })),
            },
            ("POST", [id, "members"]) => {
                let user = body.unwrap()["user_id"].as_str().unwrap().to_owned();
                let list = self.members.entry((*id).into()).or_default();
                if !list.contains(&user) {
                    list.push(user);
                }
                reply(201, json!({}))
            }
            ("DELETE", [id, "members", user]) => {
                if let Some(list) = self.members.get_mut(*id) {
                    list.retain(|m| m != user);
                }
                reply(204, Value::Null)
            }
            _ => reply(405, Value::Null),
        }
    }
}

fn with<R>(
    server: &RefCell<Server>,
    me: &str,
    run: impl FnOnce(
        &Directory<
            Box<
                dyn Fn(
                        &'static str,
                        String,
                        Option<Value>,
                    ) -> std::future::Ready<Result<Answer, Unreachable>>
                    + '_,
            >,
        >,
    ) -> R,
) -> R {
    let send: Box<
        dyn Fn(
                &'static str,
                String,
                Option<Value>,
            ) -> std::future::Ready<Result<Answer, Unreachable>>
            + '_,
    > = Box::new(move |method, path, body| {
        std::future::ready(server.borrow_mut().handle(method, &path, body))
    });
    let directory = Directory::new(send, WS, Some(me.into()), Duration::ZERO);
    run(&directory)
}

fn ids(groups: &[DirectoryGroup]) -> Vec<&str> {
    groups.iter().map(|g| g.group_id.as_str()).collect()
}

fn asked(server: &RefCell<Server>) -> Vec<(String, String)> {
    server
        .borrow()
        .asked
        .iter()
        .filter(|(_, path, _)| path != ROSTER_PATH)
        .map(|(m, p, _)| (m.clone(), p.clone()))
        .collect()
}

#[test]
fn routes_match_the_cloud_admin_page() {
    assert_eq!(directory_path(WS), "/workspaces/ws-1/directory/groups");
    assert_eq!(
        group_path(WS, G1),
        format!("/workspaces/ws-1/directory/groups/{G1}")
    );
    assert_eq!(
        members_path(WS, G1),
        format!("/workspaces/ws-1/directory/groups/{G1}/members")
    );
    assert_eq!(
        member_path(WS, G1, "a/b c"),
        format!("/workspaces/ws-1/directory/groups/{G1}/members/a%2Fb%20c")
    );
}

#[tokio::test]
async fn an_admin_lists_active_groups_with_counts() {
    let server = Server::new();
    let answer = with(&server, ADMIN, |d| {
        futures_util::FutureExt::now_or_never(d.list())
    })
    .unwrap();
    assert_eq!(answer.outcome, DirectoryGroupsOutcome::Ok);
    assert!(answer.can_manage);
    let groups = answer.groups.unwrap();
    // The retired group is not listed by Control, so it is not shown.
    assert_eq!(ids(&groups), vec![G1]);
    assert_eq!(groups[0].display_name.as_deref(), Some("Research"));
    assert_eq!(groups[0].member_count, Some(1));
    assert_eq!(
        asked(&server),
        vec![
            ("GET".into(), directory_path(WS)),
            ("GET".into(), members_path(WS, G1)),
        ]
    );
}

#[tokio::test]
async fn counts_in_the_list_are_used_as_is() {
    let server = Server::new();
    server.borrow_mut().counts_in_list = true;
    let answer = with(&server, ADMIN, |d| {
        futures_util::FutureExt::now_or_never(d.list())
    })
    .unwrap();
    assert_eq!(answer.groups.unwrap()[0].member_count, Some(1));
    assert_eq!(asked(&server), vec![("GET".into(), directory_path(WS))]);
}

#[tokio::test]
async fn a_member_sees_groups_read_only() {
    let server = Server::new();
    let answer = with(&server, MEMBER, |d| {
        futures_util::FutureExt::now_or_never(d.list())
    })
    .unwrap();
    assert_eq!(answer.outcome, DirectoryGroupsOutcome::Ok);
    assert!(!answer.can_manage);
    assert_eq!(answer.groups.unwrap().len(), 1);
}

#[tokio::test]
async fn a_refused_list_is_admin_only_not_an_error() {
    for status in [401, 403] {
        let server = Server::new();
        server.borrow_mut().force(
            "GET /workspaces/ws-1/directory/groups",
            vec![reply(status, json!({ "error": "forbidden" }))],
        );
        let answer = with(&server, ADMIN, |d| {
            futures_util::FutureExt::now_or_never(d.list())
        })
        .unwrap();
        assert_eq!(answer.outcome, DirectoryGroupsOutcome::AdminOnly);
        assert!(!answer.can_manage);
        assert_eq!(answer.groups, Some(vec![]));
        assert_eq!(answer.message, None);
    }
}

#[tokio::test]
async fn a_stale_list_is_read_once_more() {
    let server = Server::new();
    server.borrow_mut().force(
        "GET /workspaces/ws-1/directory/groups",
        vec![reply(409, json!({ "error": "directory_stale" }))],
    );
    let answer = with(&server, ADMIN, |d| {
        futures_util::FutureExt::now_or_never(d.list())
    })
    .unwrap();
    assert_eq!(answer.outcome, DirectoryGroupsOutcome::Ok);
    assert_eq!(answer.groups.unwrap().len(), 1);

    let server = Server::new();
    let stale = || reply(409, json!({ "error": { "code": "directory_stale" } }));
    server.borrow_mut().force(
        "GET /workspaces/ws-1/directory/groups",
        vec![stale(), stale()],
    );
    let answer = with(&server, ADMIN, |d| {
        futures_util::FutureExt::now_or_never(d.list())
    })
    .unwrap();
    assert_eq!(answer.outcome, DirectoryGroupsOutcome::Refreshed);
    assert_eq!(answer.groups, None, "what is shown stays");
    assert_eq!(answer.message.as_deref(), Some(STALE));
}

#[tokio::test]
async fn a_list_outage_keeps_what_is_shown() {
    for failure in [
        unreachable(),
        reply(500, Value::Null),
        reply(502, json!("bad gateway")),
        reply(200, json!({ "nope": 1 })),
    ] {
        let server = Server::new();
        server
            .borrow_mut()
            .force("GET /workspaces/ws-1/directory/groups", vec![failure]);
        let answer = with(&server, ADMIN, |d| {
            futures_util::FutureExt::now_or_never(d.list())
        })
        .unwrap();
        assert_eq!(answer.outcome, DirectoryGroupsOutcome::Outage);
        assert_eq!(answer.groups, None);
        assert_eq!(answer.message.as_deref(), Some(LOAD_FAILED));
    }
    let server = Server::new();
    server.borrow_mut().force(
        "GET /workspaces/ws-1/directory/groups",
        vec![reply(404, Value::Null)],
    );
    let answer = with(&server, ADMIN, |d| {
        futures_util::FutureExt::now_or_never(d.list())
    })
    .unwrap();
    assert_eq!(answer.outcome, DirectoryGroupsOutcome::Unavailable);
}

#[tokio::test]
async fn create_posts_only_the_display_name_and_reads_again() {
    let server = Server::new();
    let answer = with(&server, ADMIN, |d| {
        futures_util::FutureExt::now_or_never(d.create("Platform"))
    })
    .unwrap();
    assert_eq!(answer.outcome, DirectoryGroupsOutcome::Ok);
    assert_eq!(answer.message, None);
    let groups = answer.groups.unwrap();
    assert_eq!(ids(&groups), vec![NEW, G1]);
    let first = server
        .borrow()
        .asked
        .iter()
        .find(|(m, _, _)| m == "POST")
        .cloned()
        .unwrap();
    assert_eq!(
        first,
        (
            "POST".into(),
            directory_path(WS),
            Some(json!({ "display_name": "Platform" }))
        )
    );
}

#[tokio::test]
async fn a_name_in_use_refreshes_with_the_reason() {
    let server = Server::new();
    let answer = with(&server, ADMIN, |d| {
        futures_util::FutureExt::now_or_never(d.create("research"))
    })
    .unwrap();
    assert_eq!(answer.outcome, DirectoryGroupsOutcome::Refreshed);
    assert_eq!(answer.message.as_deref(), Some(NAME_IN_USE));
    assert_eq!(answer.groups.unwrap().len(), 1);
}

#[tokio::test]
async fn rename_patches_the_display_name() {
    let server = Server::new();
    let answer = with(&server, ADMIN, |d| {
        futures_util::FutureExt::now_or_never(d.rename(G1, "Science"))
    })
    .unwrap();
    assert_eq!(answer.outcome, DirectoryGroupsOutcome::Ok);
    assert_eq!(
        answer.groups.unwrap()[0].display_name.as_deref(),
        Some("Science")
    );
    assert!(server.borrow().asked.contains(&(
        "PATCH".into(),
        group_path(WS, G1),
        Some(json!({ "display_name": "Science" }))
    )));
}

#[tokio::test]
async fn retire_deletes_and_the_group_is_no_longer_listed() {
    let server = Server::new();
    let answer = with(&server, ADMIN, |d| {
        futures_util::FutureExt::now_or_never(d.retire(G1))
    })
    .unwrap();
    assert_eq!(answer.outcome, DirectoryGroupsOutcome::Ok);
    let groups = answer.groups.unwrap();
    assert!(groups.is_empty(), "Control no longer lists a retired group");
    assert!(server
        .borrow()
        .asked
        .contains(&("DELETE".into(), group_path(WS, G1), None)));
}

#[tokio::test]
async fn a_refused_change_turns_the_view_read_only() {
    for status in [401, 403] {
        let server = Server::new();
        server.borrow_mut().force(
            &format!("PATCH {}", group_path(WS, G1)),
            vec![reply(status, Value::Null)],
        );
        let answer = with(&server, ADMIN, |d| {
            futures_util::FutureExt::now_or_never(d.rename(G1, "X"))
        })
        .unwrap();
        assert_eq!(answer.outcome, DirectoryGroupsOutcome::AdminOnly);
        assert!(!answer.can_manage);
        assert_eq!(answer.message.as_deref(), Some(ADMIN_ONLY));
        assert_eq!(
            answer.groups.unwrap()[0].display_name.as_deref(),
            Some("Research")
        );
    }
}

#[tokio::test]
async fn gone_conflicting_or_stale_changes_refresh() {
    for (forced, message) in [
        (reply(404, json!({ "error": "unknown_group" })), GONE),
        (reply(410, Value::Null), GONE),
        (reply(409, json!({ "code": "version_conflict" })), CHANGED),
        (reply(409, json!({ "error": "directory_stale" })), STALE),
        (
            reply(503, json!({ "code": "directory_publish_failed" })),
            PUBLISH_FAILED,
        ),
    ] {
        let server = Server::new();
        server
            .borrow_mut()
            .force(&format!("DELETE {}", group_path(WS, G1)), vec![forced]);
        let answer = with(&server, ADMIN, |d| {
            futures_util::FutureExt::now_or_never(d.retire(G1))
        })
        .unwrap();
        assert_eq!(
            answer.outcome,
            DirectoryGroupsOutcome::Refreshed,
            "{message}"
        );
        assert_eq!(answer.message.as_deref(), Some(message));
        assert!(answer.groups.is_some(), "read again");
        // A change is never sent twice.
        let deletes = server
            .borrow()
            .asked
            .iter()
            .filter(|(m, _, _)| m == "DELETE")
            .count();
        assert_eq!(deletes, 1);
    }
}

#[tokio::test]
async fn an_outage_on_a_change_is_visible_and_never_resent() {
    for forced in [
        unreachable(),
        reply(500, Value::Null),
        reply(504, Value::Null),
    ] {
        let server = Server::new();
        server
            .borrow_mut()
            .force("POST /workspaces/ws-1/directory/groups", vec![forced]);
        let answer = with(&server, ADMIN, |d| {
            futures_util::FutureExt::now_or_never(d.create("Platform"))
        })
        .unwrap();
        assert_eq!(answer.outcome, DirectoryGroupsOutcome::Outage);
        assert_eq!(answer.message.as_deref(), Some(OUTAGE));
        assert!(answer.groups.is_some(), "the groups were read again");
        assert_eq!(
            server
                .borrow()
                .asked
                .iter()
                .filter(|(m, _, _)| m == "POST")
                .count(),
            1
        );
    }
    // A bad request is an outage too, with its own line.
    let server = Server::new();
    server.borrow_mut().force(
        "POST /workspaces/ws-1/directory/groups",
        vec![reply(400, Value::Null)],
    );
    let answer = with(&server, ADMIN, |d| {
        futures_util::FutureExt::now_or_never(d.create("Platform"))
    })
    .unwrap();
    assert_eq!(answer.message.as_deref(), Some(NOT_SAVED));
    // Saved, but the groups could not be read again: keep what is shown.
    let server = Server::new();
    server
        .borrow_mut()
        .force("GET /workspaces/ws-1/directory/groups", vec![unreachable()]);
    let answer = with(&server, ADMIN, |d| {
        futures_util::FutureExt::now_or_never(d.create("Platform"))
    })
    .unwrap();
    assert_eq!(answer.outcome, DirectoryGroupsOutcome::Outage);
    assert_eq!(answer.groups, None);
}

#[tokio::test]
async fn members_are_named_from_the_roster_with_candidates() {
    let server = Server::new();
    let answer = with(&server, ADMIN, |d| {
        futures_util::FutureExt::now_or_never(d.members(G1))
    })
    .unwrap();
    assert_eq!(answer.outcome, DirectoryGroupsOutcome::Ok);
    assert!(answer.can_manage);
    let members = answer.members.unwrap();
    assert_eq!(
        members,
        vec![DirectoryGroupMember {
            user_id: MEMBER.into(),
            name: "Mo Member".into()
        }]
    );
    let names: Vec<_> = answer.candidates.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, vec!["Ada Admin", "Bea Third"]);
    // Someone not on the roster is shown by id; a member gets no candidates.
    server
        .borrow_mut()
        .members
        .get_mut(G1)
        .unwrap()
        .push("ghost".into());
    let answer = with(&server, MEMBER, |d| {
        futures_util::FutureExt::now_or_never(d.members(G1))
    })
    .unwrap();
    assert!(!answer.can_manage);
    assert!(answer.candidates.is_empty());
    assert!(answer
        .members
        .unwrap()
        .iter()
        .any(|m| m.user_id == "ghost" && m.name == "ghost"));
}

#[tokio::test]
async fn adding_and_removing_members_post_and_delete_the_user() {
    let server = Server::new();
    let answer = with(&server, ADMIN, |d| {
        futures_util::FutureExt::now_or_never(d.add_member(G1, THIRD))
    })
    .unwrap();
    assert_eq!(answer.outcome, DirectoryGroupsOutcome::Ok);
    assert_eq!(answer.members.unwrap().len(), 2);
    assert!(server.borrow().asked.contains(&(
        "POST".into(),
        members_path(WS, G1),
        Some(json!({ "user_id": THIRD }))
    )));
    let answer = with(&server, ADMIN, |d| {
        futures_util::FutureExt::now_or_never(d.remove_member(G1, MEMBER))
    })
    .unwrap();
    assert_eq!(answer.outcome, DirectoryGroupsOutcome::Ok);
    let members = answer.members.unwrap();
    assert_eq!(members.len(), 1);
    assert_eq!(members[0].user_id, THIRD);
    assert!(server
        .borrow()
        .asked
        .contains(&("DELETE".into(), member_path(WS, G1, MEMBER), None)));
}

#[tokio::test]
async fn member_changes_map_refusals_staleness_and_outages() {
    let server = Server::new();
    server.borrow_mut().force(
        &format!("POST {}", members_path(WS, G1)),
        vec![reply(403, Value::Null)],
    );
    let answer = with(&server, ADMIN, |d| {
        futures_util::FutureExt::now_or_never(d.add_member(G1, THIRD))
    })
    .unwrap();
    assert_eq!(answer.outcome, DirectoryGroupsOutcome::AdminOnly);
    assert!(!answer.can_manage);
    assert!(answer.candidates.is_empty());

    let server = Server::new();
    server.borrow_mut().force(
        &format!("POST {}", members_path(WS, G1)),
        vec![reply(409, json!({ "error": "directory_stale" }))],
    );
    let answer = with(&server, ADMIN, |d| {
        futures_util::FutureExt::now_or_never(d.add_member(G1, THIRD))
    })
    .unwrap();
    assert_eq!(answer.outcome, DirectoryGroupsOutcome::Refreshed);
    assert_eq!(answer.message.as_deref(), Some(STALE));
    assert_eq!(answer.members.unwrap().len(), 1);

    let server = Server::new();
    server.borrow_mut().force(
        &format!("DELETE {}", member_path(WS, G1, MEMBER)),
        vec![unreachable()],
    );
    let answer = with(&server, ADMIN, |d| {
        futures_util::FutureExt::now_or_never(d.remove_member(G1, MEMBER))
    })
    .unwrap();
    assert_eq!(answer.outcome, DirectoryGroupsOutcome::Outage);
    assert_eq!(answer.message.as_deref(), Some(OUTAGE));
    assert_eq!(
        server
            .borrow()
            .asked
            .iter()
            .filter(|(m, _, _)| m == "DELETE")
            .count(),
        1
    );
}

#[tokio::test]
async fn member_reads_map_refusals_gone_and_outages() {
    let server = Server::new();
    server.borrow_mut().force(
        &format!("GET {}", members_path(WS, G1)),
        vec![reply(403, Value::Null)],
    );
    let answer = with(&server, ADMIN, |d| {
        futures_util::FutureExt::now_or_never(d.members(G1))
    })
    .unwrap();
    assert_eq!(answer.outcome, DirectoryGroupsOutcome::AdminOnly);
    // Not known to be empty: the count shown is kept, with a note.
    assert_eq!(answer.members, None);
    assert_eq!(answer.message.as_deref(), Some(MEMBERS_ADMIN_ONLY));
    assert!(answer.candidates.is_empty());

    // A change refused, then members unreadable: still admin-only, not an outage.
    let server = Server::new();
    server.borrow_mut().force(
        &format!("POST {}", members_path(WS, G1)),
        vec![reply(403, Value::Null)],
    );
    server.borrow_mut().force(
        &format!("GET {}", members_path(WS, G1)),
        vec![reply(403, Value::Null)],
    );
    let answer = with(&server, ADMIN, |d| {
        futures_util::FutureExt::now_or_never(d.add_member(G1, THIRD))
    })
    .unwrap();
    assert_eq!(answer.outcome, DirectoryGroupsOutcome::AdminOnly);
    assert_eq!(answer.members, None);
    assert_eq!(answer.message.as_deref(), Some(MEMBERS_ADMIN_ONLY));

    let server = Server::new();
    let answer = with(&server, ADMIN, |d| {
        futures_util::FutureExt::now_or_never(d.members(NEW))
    })
    .unwrap();
    assert_eq!(answer.outcome, DirectoryGroupsOutcome::Refreshed);
    assert_eq!(answer.message.as_deref(), Some(GONE));

    let server = Server::new();
    server.borrow_mut().force(
        &format!("GET {}", members_path(WS, G1)),
        vec![reply(500, Value::Null)],
    );
    let answer = with(&server, ADMIN, |d| {
        futures_util::FutureExt::now_or_never(d.members(G1))
    })
    .unwrap();
    assert_eq!(answer.outcome, DirectoryGroupsOutcome::Outage);
    assert_eq!(answer.members, None);
    assert_eq!(answer.message.as_deref(), Some(MEMBERS_FAILED));
}

#[tokio::test]
async fn an_unreadable_roster_is_read_only() {
    let server = Server::new();
    server
        .borrow_mut()
        .force("GET /members", vec![reply(500, Value::Null)]);
    let answer = with(&server, ADMIN, |d| {
        futures_util::FutureExt::now_or_never(d.list())
    })
    .unwrap();
    assert_eq!(answer.outcome, DirectoryGroupsOutcome::Ok);
    assert!(!answer.can_manage);
}

#[test]
fn names_are_trimmed_and_1_to_80_characters() {
    assert_eq!(valid_name("  Research  ").unwrap(), "Research");
    assert_eq!(valid_name(&"é".repeat(80)).unwrap().chars().count(), 80);
    for bad in ["", "   ", "a\nb", "tab\there"] {
        assert!(valid_name(bad).is_err(), "{bad:?}");
    }
    assert!(valid_name(&"x".repeat(81)).is_err());
    assert!(valid_group("not-a-uuid").is_err());
    assert_eq!(valid_group(&format!(" {G1} ")).unwrap(), G1);
    assert!(valid_user("").is_err());
    assert!(valid_user("a\u{0}").is_err());
    assert_eq!(valid_user(" u1 ").unwrap(), "u1");
}

#[test]
fn group_rows_are_read_tolerantly() {
    let answer = Answer {
        status: 200,
        body: json!({ "data": { "groups": [
            { "id": G2, "display_name": "Old", "retired_at": "2026-01-01" },
            { "id": NEW, "display_name": "Gone", "state": "tombstoned" },
            { "groupId": G1, "displayName": "Research", "memberCount": 3 },
            { "id": THIRD_GROUP, "display_name": "  " },
            { "id": G1, "display_name": "duplicate" },
            { "id": "nope" },
            7,
        ] } }),
    };
    let groups = groups(&answer).unwrap();
    // Anything not active is skipped; a blank name falls back to the id.
    assert_eq!(ids(&groups), vec![THIRD_GROUP, G1]);
    assert_eq!(groups[0].display_name, None);
    assert_eq!(groups[1].member_count, Some(3));
    let bare = Answer {
        status: 200,
        body: json!([{ "id": G1 }]),
    };
    assert_eq!(super::groups(&bare).unwrap().len(), 1);
    let members = Answer {
        status: 200,
        body: json!({ "members": ["a", { "userId": "b" }, { "user_id": "a" }, { "x": 1 }] }),
    };
    assert_eq!(member_ids(&members).unwrap(), vec!["a", "b"]);
}
