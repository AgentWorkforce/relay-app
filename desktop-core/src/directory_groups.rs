//! Settings › Account › Groups: the workspace's directory groups, managed as
//! the signed-in person, matching the Cloud admin page's Directory groups.
//!
//! Every route is under `/workspaces/{workspaceId}/directory/groups`:
//! `GET` lists the groups and `POST {"display_name"}` creates one;
//! `PATCH /{groupId} {"display_name"}` renames and `DELETE /{groupId}`
//! retires one; `GET /{groupId}/members` lists its members,
//! `POST /{groupId}/members {"user_id"}` adds one and
//! `DELETE /{groupId}/members/{userId}` removes one. The workspace members
//! offered for adding, and the person's own role, come from `GET /members`,
//! the roster `people.list` reads.
//!
//! Requests go exactly as `session_access_groups` sends them: to the site and
//! workspace of the attached history install, with the person's own bearer
//! (renewed once), never to another site. While no workspace is attached
//! nothing is asked.
//!
//! Control lists active groups only: a retired group is no longer listed.
//!
//! Refusals as not an admin (401/403) are not errors: the groups are shown
//! read-only, and a group whose members may not be read keeps its count and
//! says its members are visible to admins only. A target that is gone or changed (404, 409, 410,
//! `directory_stale`) reads the groups again and says so. Anything else is
//! an outage: what is shown stays, with a short message. A change whose
//! outcome is unknown is never sent again; the groups are read again instead.

use crate::contract::directory_groups::{
    DirectoryGroup, DirectoryGroupMember, DirectoryGroupMembersAnswer, DirectoryGroupsAnswer,
    DirectoryGroupsOutcome,
};
use crate::contract::method;
use crate::history::uploader::Uploader;
use crate::session_access_groups::{as_person, code, directory_path, is_uuid};
use agent_relay_node::relay::cloud_http::{Answer, Unreachable};
use agent_relay_node::relay::cloud_session::segment;
use agent_relay_node::relay::contract::answer;
use agent_relay_node::relay::daemon::Core;
use agent_relay_node::relay::people::{self, Member};
use agent_relay_node::relay::protocol::RpcError;
use futures_util::StreamExt;
use serde_json::{json, Value};
use std::future::Future;
use std::time::Duration;

/// The longest group name, in characters, after trimming.
pub const NAME_LIMIT: usize = 80;
/// At most this many groups and members are read from one answer.
pub const MAX_GROUPS: usize = 500;
pub const MAX_MEMBERS: usize = 2000;
/// Member counts are read for at most this many groups, a few at a time
/// and for at most `COUNT_BUDGET`, when the list does not carry them; a
/// count not read in time is shown as unknown.
const MAX_COUNTED: usize = 60;
const COUNT_CONCURRENCY: usize = 6;
const COUNT_BUDGET: Duration = Duration::from_secs(8);

pub const STALE_RETRY: Duration = crate::session_access_groups::STALE_RETRY;

pub const LOAD_FAILED: &str = "Couldn't load groups. Try again.";
pub const MEMBERS_FAILED: &str = "Couldn't load members. Try again.";
pub const ADMIN_ONLY: &str = "Only workspace admins can change groups.";
pub const MEMBERS_ADMIN_ONLY: &str = "Only workspace admins can see this group's members.";
pub const CHANGED: &str = "Groups changed elsewhere. Showing them as they are now.";
pub const STALE: &str =
    "Groups are being updated. Showing them as they are now; try again shortly.";
pub const GONE: &str = "That group no longer exists. Showing groups as they are now.";
pub const NAME_IN_USE: &str =
    "Choose a different group name. Names must be unique regardless of case.";
pub const PUBLISH_FAILED: &str =
    "Change saved, but the directory could not be published. Do not repeat the change.";
pub const OUTAGE: &str = "Couldn't reach Agent Relay. Check the refreshed groups before retrying.";
pub const NOT_SAVED: &str = "Couldn't save that change. Check the groups and try again.";
pub const UNAVAILABLE: &str = "Groups aren't available for this workspace.";

/// A group name as it is sent: trimmed, 1 to 80 characters, no control
/// characters.
pub fn valid_name(name: &str) -> Result<String, RpcError> {
    let name = name.trim();
    let count = name.chars().count();
    if count == 0 || count > NAME_LIMIT || name.chars().any(char::is_control) {
        return Err(RpcError::invalid_params(
            "Name the group in 1 to 80 characters.",
        ));
    }
    Ok(name.to_owned())
}

fn valid_group(group_id: &str) -> Result<&str, RpcError> {
    let group_id = group_id.trim();
    is_uuid(group_id)
        .then_some(group_id)
        .ok_or_else(|| RpcError::invalid_params("Give the group's id."))
}

fn valid_user(user_id: &str) -> Result<&str, RpcError> {
    let user_id = user_id.trim();
    (!user_id.is_empty() && user_id.len() <= 256 && !user_id.chars().any(char::is_control))
        .then_some(user_id)
        .ok_or_else(|| RpcError::invalid_params("Give the member's user id."))
}

/// The routes, relative to the API base.
pub fn group_path(workspace_id: &str, group_id: &str) -> String {
    format!("{}/{}", directory_path(workspace_id), segment(group_id))
}

pub fn members_path(workspace_id: &str, group_id: &str) -> String {
    format!("{}/members", group_path(workspace_id, group_id))
}

pub fn member_path(workspace_id: &str, group_id: &str, user_id: &str) -> String {
    format!(
        "{}/{}",
        members_path(workspace_id, group_id),
        segment(user_id)
    )
}

/// The workspace roster route `people.list` reads.
pub const ROSTER_PATH: &str = "/members";

/// The directory group API for one workspace, through `send`, which makes
/// one request (`method`, path relative to the API base, body).
pub struct Directory<F> {
    send: F,
    workspace_id: String,
    self_user_id: Option<String>,
    stale_retry: Duration,
}

impl<F, Fut> Directory<F>
where
    F: Fn(&'static str, String, Option<Value>) -> Fut,
    Fut: Future<Output = Result<Answer, Unreachable>>,
{
    pub fn new(
        send: F,
        workspace_id: &str,
        self_user_id: Option<String>,
        stale_retry: Duration,
    ) -> Self {
        Self {
            send,
            workspace_id: workspace_id.trim().to_owned(),
            self_user_id,
            stale_retry,
        }
    }

    /// Sends once, and once more after a pause if Cloud answered
    /// `409 directory_stale`, which wrote nothing. Only reads use this.
    async fn read(&self, path: String) -> Result<Answer, Unreachable> {
        let answer = (self.send)("GET", path.clone(), None).await?;
        if !is_stale(&answer) {
            return Ok(answer);
        }
        if !self.stale_retry.is_zero() {
            tokio::time::sleep(self.stale_retry).await;
        }
        (self.send)("GET", path, None).await
    }

    /// The workspace's members, or `None` when they could not be read.
    async fn roster(&self) -> Option<Vec<Member>> {
        let answer = (self.send)("GET", ROSTER_PATH.into(), None).await.ok()?;
        if !answer.ok() || !answer.inner()["members"].is_array() {
            return None;
        }
        let mut members = people::decode_member_list(answer.inner(), self.self_user_id.as_deref());
        members.truncate(MAX_MEMBERS);
        Some(members)
    }

    /// Whether the person is a workspace owner or admin, as the roster
    /// says. Unknown is `false`: the groups are shown read-only.
    fn manages(&self, roster: Option<&[Member]>) -> bool {
        let Some(me) = self.self_user_id.as_deref() else {
            return false;
        };
        roster
            .into_iter()
            .flatten()
            .find(|member| member.user_id == me)
            .is_some_and(|member| matches!(member.role.as_str(), "owner" | "admin"))
    }

    /// The groups, with their member counts.
    pub async fn list(&self) -> DirectoryGroupsAnswer {
        let (roster, answer) = futures_util::future::join(
            self.roster(),
            self.read(directory_path(&self.workspace_id)),
        )
        .await;
        let can_manage = self.manages(roster.as_deref());
        match answer {
            Ok(answer) if answer.ok() => match groups(&answer) {
                Some(mut groups) => {
                    self.count(&mut groups).await;
                    groups_answer(DirectoryGroupsOutcome::Ok, can_manage, Some(groups), None)
                }
                None => groups_answer(
                    DirectoryGroupsOutcome::Outage,
                    can_manage,
                    None,
                    Some(LOAD_FAILED),
                ),
            },
            Ok(answer) if is_stale(&answer) => groups_answer(
                DirectoryGroupsOutcome::Refreshed,
                can_manage,
                None,
                Some(STALE),
            ),
            Ok(answer) if matches!(answer.status, 401 | 403) => groups_answer(
                DirectoryGroupsOutcome::AdminOnly,
                false,
                Some(Vec::new()),
                None,
            ),
            Ok(answer) if answer.status == 404 => groups_answer(
                DirectoryGroupsOutcome::Unavailable,
                false,
                Some(Vec::new()),
                Some(UNAVAILABLE),
            ),
            _ => groups_answer(
                DirectoryGroupsOutcome::Outage,
                can_manage,
                None,
                Some(LOAD_FAILED),
            ),
        }
    }

    /// Reads the member count of each group that came without one.
    async fn count(&self, groups: &mut [DirectoryGroup]) {
        let wanted: Vec<usize> = groups
            .iter()
            .enumerate()
            .filter(|(_, group)| group.member_count.is_none())
            .map(|(index, _)| index)
            .take(MAX_COUNTED)
            .collect();
        let counts: Vec<(usize, Option<u32>)> = futures_util::stream::iter(wanted)
            .map(|index| {
                let path = members_path(&self.workspace_id, &groups[index].group_id);
                async move {
                    let count = match (self.send)("GET", path, None).await {
                        Ok(answer) if answer.ok() => {
                            member_ids(&answer).map(|ids| ids.len() as u32)
                        }
                        _ => None,
                    };
                    (index, count)
                }
            })
            .buffered(COUNT_CONCURRENCY)
            .take_until(tokio::time::sleep(COUNT_BUDGET))
            .collect()
            .await;
        for (index, count) in counts {
            groups[index].member_count = count;
        }
    }

    pub async fn create(&self, name: &str) -> DirectoryGroupsAnswer {
        let body = json!({ "display_name": name });
        self.change("POST", directory_path(&self.workspace_id), Some(body))
            .await
    }

    pub async fn rename(&self, group_id: &str, name: &str) -> DirectoryGroupsAnswer {
        let body = json!({ "display_name": name });
        self.change(
            "PATCH",
            group_path(&self.workspace_id, group_id),
            Some(body),
        )
        .await
    }

    pub async fn retire(&self, group_id: &str) -> DirectoryGroupsAnswer {
        self.change("DELETE", group_path(&self.workspace_id, group_id), None)
            .await
    }

    /// One group change, then the groups read again.
    async fn change(
        &self,
        method: &'static str,
        path: String,
        body: Option<Value>,
    ) -> DirectoryGroupsAnswer {
        let sent = (self.send)(method, path, body).await;
        let (outcome, message) = judge(&sent);
        let mut now = self.list().await;
        if now.groups.is_none() {
            // The change may have happened, but the groups can't be read.
            now.outcome = DirectoryGroupsOutcome::Outage;
            now.message = Some(match outcome {
                DirectoryGroupsOutcome::Ok => {
                    "Saved, but couldn't load groups again. Try again.".into()
                }
                _ => message.unwrap_or(OUTAGE).into(),
            });
            return now;
        }
        if outcome == DirectoryGroupsOutcome::AdminOnly {
            now.can_manage = false;
        }
        if now.outcome == DirectoryGroupsOutcome::Ok {
            now.outcome = outcome;
            now.message = message.map(str::to_owned);
        } else if now.message.is_none() {
            now.message = message.map(str::to_owned);
        }
        now
    }

    /// One group's members, named from the workspace roster, and who could
    /// be added.
    pub async fn members(&self, group_id: &str) -> DirectoryGroupMembersAnswer {
        let (roster, answer) = futures_util::future::join(
            self.roster(),
            self.read(members_path(&self.workspace_id, group_id)),
        )
        .await;
        let can_manage = self.manages(roster.as_deref());
        let roster = roster.unwrap_or_default();
        let answer = match answer {
            Ok(answer) => answer,
            Err(_) => {
                return members_answer(
                    DirectoryGroupsOutcome::Outage,
                    can_manage,
                    None,
                    &roster,
                    Some(MEMBERS_FAILED),
                )
            }
        };
        if answer.ok() {
            return match member_ids(&answer) {
                Some(ids) => members_answer(
                    DirectoryGroupsOutcome::Ok,
                    can_manage,
                    Some(named(&ids, &roster)),
                    &roster,
                    None,
                ),
                None => members_answer(
                    DirectoryGroupsOutcome::Outage,
                    can_manage,
                    None,
                    &roster,
                    Some(MEMBERS_FAILED),
                ),
            };
        }
        if is_stale(&answer) {
            return members_answer(
                DirectoryGroupsOutcome::Refreshed,
                can_manage,
                None,
                &roster,
                Some(STALE),
            );
        }
        match answer.status {
            // Not known to be empty: the members stay unknown, so the count
            // shown is kept, with a note.
            401 | 403 => members_answer(
                DirectoryGroupsOutcome::AdminOnly,
                false,
                None,
                &[],
                Some(MEMBERS_ADMIN_ONLY),
            ),
            404 | 410 => members_answer(
                DirectoryGroupsOutcome::Refreshed,
                can_manage,
                Some(Vec::new()),
                &[],
                Some(GONE),
            ),
            _ => members_answer(
                DirectoryGroupsOutcome::Outage,
                can_manage,
                None,
                &roster,
                Some(MEMBERS_FAILED),
            ),
        }
    }

    pub async fn add_member(&self, group_id: &str, user_id: &str) -> DirectoryGroupMembersAnswer {
        let body = json!({ "user_id": user_id });
        self.change_member(
            group_id,
            "POST",
            members_path(&self.workspace_id, group_id),
            Some(body),
        )
        .await
    }

    pub async fn remove_member(
        &self,
        group_id: &str,
        user_id: &str,
    ) -> DirectoryGroupMembersAnswer {
        self.change_member(
            group_id,
            "DELETE",
            member_path(&self.workspace_id, group_id, user_id),
            None,
        )
        .await
    }

    async fn change_member(
        &self,
        group_id: &str,
        method: &'static str,
        path: String,
        body: Option<Value>,
    ) -> DirectoryGroupMembersAnswer {
        let sent = (self.send)(method, path, body).await;
        let (outcome, message) = judge(&sent);
        let mut now = self.members(group_id).await;
        if now.members.is_none() && now.outcome != DirectoryGroupsOutcome::AdminOnly {
            now.outcome = DirectoryGroupsOutcome::Outage;
            now.message = Some(match outcome {
                DirectoryGroupsOutcome::Ok => {
                    "Saved, but couldn't load members again. Try again.".into()
                }
                _ => message.unwrap_or(OUTAGE).into(),
            });
            return now;
        }
        if outcome == DirectoryGroupsOutcome::AdminOnly {
            now.can_manage = false;
            now.candidates.clear();
        }
        if now.outcome == DirectoryGroupsOutcome::Ok {
            now.outcome = outcome;
            now.message = message.map(str::to_owned);
        } else if now.message.is_none() {
            now.message = message.map(str::to_owned);
        }
        now
    }
}

/// What a change's answer means, before the groups are read again.
fn judge(sent: &Result<Answer, Unreachable>) -> (DirectoryGroupsOutcome, Option<&'static str>) {
    use DirectoryGroupsOutcome::{AdminOnly, Outage, Refreshed};
    let Ok(answer) = sent else {
        return (Outage, Some(OUTAGE));
    };
    if answer.ok() {
        return (DirectoryGroupsOutcome::Ok, None);
    }
    let code = code(&answer.body);
    match (answer.status, code.as_deref()) {
        (401 | 403, _) => (AdminOnly, Some(ADMIN_ONLY)),
        (409, Some("directory_stale")) => (Refreshed, Some(STALE)),
        (409, Some("name_in_use")) => (Refreshed, Some(NAME_IN_USE)),
        (404 | 410, _) => (Refreshed, Some(GONE)),
        (409, _) => (Refreshed, Some(CHANGED)),
        (503, Some("directory_publish_failed")) => (Refreshed, Some(PUBLISH_FAILED)),
        (400 | 422, _) => (Outage, Some(NOT_SAVED)),
        _ => (Outage, Some(OUTAGE)),
    }
}

fn is_stale(answer: &Answer) -> bool {
    answer.status == 409 && code(&answer.body).as_deref() == Some("directory_stale")
}

fn groups_answer(
    outcome: DirectoryGroupsOutcome,
    can_manage: bool,
    groups: Option<Vec<DirectoryGroup>>,
    message: Option<&str>,
) -> DirectoryGroupsAnswer {
    DirectoryGroupsAnswer {
        outcome,
        can_manage,
        groups,
        message: message.map(str::to_owned),
    }
}

fn members_answer(
    outcome: DirectoryGroupsOutcome,
    can_manage: bool,
    members: Option<Vec<DirectoryGroupMember>>,
    roster: &[Member],
    message: Option<&str>,
) -> DirectoryGroupMembersAnswer {
    let candidates = match (&members, can_manage) {
        (Some(members), true) => candidates(roster, members),
        _ => Vec::new(),
    };
    DirectoryGroupMembersAnswer {
        outcome,
        can_manage,
        members,
        candidates,
        message: message.map(str::to_owned),
    }
}

fn person(member: &Member) -> DirectoryGroupMember {
    DirectoryGroupMember {
        user_id: member.user_id.clone(),
        name: member.person.name.clone(),
    }
}

/// Group members named from the roster; someone not on it by their id.
fn named(ids: &[String], roster: &[Member]) -> Vec<DirectoryGroupMember> {
    let mut members: Vec<_> = ids
        .iter()
        .map(|id| {
            roster
                .iter()
                .find(|member| &member.user_id == id)
                .map(person)
                .unwrap_or_else(|| DirectoryGroupMember {
                    user_id: id.clone(),
                    name: id.clone(),
                })
        })
        .collect();
    sort_people(&mut members);
    members
}

/// Workspace members who are not in the group, sorted by name.
fn candidates(roster: &[Member], members: &[DirectoryGroupMember]) -> Vec<DirectoryGroupMember> {
    let mut people: Vec<_> = roster
        .iter()
        .filter(|member| !members.iter().any(|row| row.user_id == member.user_id))
        .map(person)
        .collect();
    sort_people(&mut people);
    people
}

fn sort_people(people: &mut [DirectoryGroupMember]) {
    people.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.user_id.cmp(&b.user_id))
    });
}

fn text(row: &Value, key: &str) -> Option<String> {
    row.get(key)?
        .as_str()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

fn count_of(row: &Value) -> Option<u32> {
    ["member_count", "memberCount", "members_count"]
        .iter()
        .find_map(|key| row.get(*key)?.as_u64())
        .or_else(|| row.get("members")?.as_array().map(|rows| rows.len() as u64))
        .map(|count| count.min(u32::MAX as u64) as u32)
}

/// The groups of a directory answer, read tolerantly: `{groups:[…]}`, an
/// enveloped one, or a bare list; rows without a UUID id are skipped, and
/// each id is listed once, sorted by name. Control lists active groups
/// only; a row that says otherwise (`state` other than `active`, or a
/// `retired_at`/`deleted_at`) is skipped. `None` when there is no list.
pub fn groups(answer: &Answer) -> Option<Vec<DirectoryGroup>> {
    let inner = answer.inner();
    let rows = inner.get("groups").unwrap_or(inner).as_array()?;
    let mut groups: Vec<DirectoryGroup> = Vec::new();
    for row in rows.iter().take(MAX_GROUPS) {
        let Some(id) = ["id", "group_id", "groupId"]
            .iter()
            .find_map(|key| row.get(*key)?.as_str())
            .map(str::trim)
        else {
            continue;
        };
        if !is_uuid(id) || groups.iter().any(|group| group.group_id == id) {
            continue;
        }
        let retired = row.get("retired_at").is_some_and(|value| !value.is_null())
            || row.get("deleted_at").is_some_and(|value| !value.is_null())
            || text(row, "state").is_some_and(|state| state != "active");
        if retired {
            continue;
        }
        groups.push(DirectoryGroup {
            group_id: id.to_owned(),
            display_name: text(row, "display_name").or_else(|| text(row, "displayName")),
            member_count: count_of(row),
        });
    }
    let name = |group: &DirectoryGroup| {
        group
            .display_name
            .clone()
            .unwrap_or_else(|| group.group_id.clone())
            .to_lowercase()
    };
    groups.sort_by(|a, b| {
        name(a)
            .cmp(&name(b))
            .then_with(|| a.group_id.cmp(&b.group_id))
    });
    Some(groups)
}

/// The user ids of a members answer: `{members:[{user_id}]}` (or `userId`,
/// or bare ids), enveloped or not, each once. `None` when there is no list.
pub fn member_ids(answer: &Answer) -> Option<Vec<String>> {
    let inner = answer.inner();
    let rows = inner.get("members").unwrap_or(inner).as_array()?;
    let mut ids: Vec<String> = Vec::new();
    for row in rows.iter().take(MAX_MEMBERS) {
        let id = row
            .as_str()
            .or_else(|| row.get("user_id").and_then(Value::as_str))
            .or_else(|| row.get("userId").and_then(Value::as_str))
            .map(str::trim);
        if let Some(id) = id.filter(|id| !id.is_empty() && id.len() <= 256) {
            if !ids.iter().any(|seen| seen == id) {
                ids.push(id.to_owned());
            }
        }
    }
    Some(ids)
}

fn unavailable() -> DirectoryGroupsAnswer {
    groups_answer(
        DirectoryGroupsOutcome::Unavailable,
        false,
        Some(Vec::new()),
        None,
    )
}

fn members_unavailable() -> DirectoryGroupMembersAnswer {
    members_answer(
        DirectoryGroupsOutcome::Unavailable,
        false,
        Some(Vec::new()),
        &[],
        None,
    )
}

/// Answers `method`, or `None` when this module has no such method. The
/// workspace and site are the attached history install's, as for a
/// session's shared groups.
pub async fn call(
    core: &Core,
    uploader: &Uploader,
    method: &str,
    raw: Value,
) -> Option<Result<Value, RpcError>> {
    if !method.starts_with("directory_groups.") {
        return None;
    }
    let cloud = &*core.plugins.cloud;
    let target = uploader.target();
    let place = target.as_ref().and_then(|target| {
        let workspace = target.workspace_id.as_deref()?.trim();
        (!workspace.is_empty() && !target.site_url.is_empty())
            .then(|| (target.site_url.clone(), workspace.to_owned()))
    });
    let self_user_id = cloud.account().and_then(|account| account.user_id);
    let directory = place.as_ref().map(|(site, workspace)| {
        Directory::new(
            move |method, path: String, body| async move {
                as_person(cloud, site, method, &path, body).await
            },
            workspace,
            self_user_id,
            STALE_RETRY,
        )
    });
    let directory = directory.as_ref();
    Some(match method {
        method::DirectoryGroupsList::NAME => {
            answer::<method::DirectoryGroupsList, _>(raw, |_| async move {
                Ok(match directory {
                    Some(directory) => directory.list().await,
                    None => unavailable(),
                })
            })
            .await
        }
        method::DirectoryGroupsCreate::NAME => {
            answer::<method::DirectoryGroupsCreate, _>(raw, |params| async move {
                let name = valid_name(&params.display_name)?;
                Ok(match directory {
                    Some(directory) => directory.create(&name).await,
                    None => unavailable(),
                })
            })
            .await
        }
        method::DirectoryGroupsRename::NAME => {
            answer::<method::DirectoryGroupsRename, _>(raw, |params| async move {
                let group_id = valid_group(&params.group_id)?;
                let name = valid_name(&params.display_name)?;
                Ok(match directory {
                    Some(directory) => directory.rename(group_id, &name).await,
                    None => unavailable(),
                })
            })
            .await
        }
        method::DirectoryGroupsRetire::NAME => {
            answer::<method::DirectoryGroupsRetire, _>(raw, |params| async move {
                let group_id = valid_group(&params.group_id)?;
                Ok(match directory {
                    Some(directory) => directory.retire(group_id).await,
                    None => unavailable(),
                })
            })
            .await
        }
        method::DirectoryGroupsMembers::NAME => {
            answer::<method::DirectoryGroupsMembers, _>(raw, |params| async move {
                let group_id = valid_group(&params.group_id)?;
                Ok(match directory {
                    Some(directory) => directory.members(group_id).await,
                    None => members_unavailable(),
                })
            })
            .await
        }
        method::DirectoryGroupsMembersAdd::NAME => {
            answer::<method::DirectoryGroupsMembersAdd, _>(raw, |params| async move {
                let group_id = valid_group(&params.group_id)?;
                let user_id = valid_user(&params.user_id)?;
                Ok(match directory {
                    Some(directory) => directory.add_member(group_id, user_id).await,
                    None => members_unavailable(),
                })
            })
            .await
        }
        method::DirectoryGroupsMembersRemove::NAME => {
            answer::<method::DirectoryGroupsMembersRemove, _>(raw, |params| async move {
                let group_id = valid_group(&params.group_id)?;
                let user_id = valid_user(&params.user_id)?;
                Ok(match directory {
                    Some(directory) => directory.remove_member(group_id, user_id).await,
                    None => members_unavailable(),
                })
            })
            .await
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests;
