//! Reading Control's directory answers, tolerantly, and naming members
//! from the workspace roster.

use super::*;

fn person(member: &Member) -> DirectoryGroupMember {
    DirectoryGroupMember {
        user_id: member.user_id.clone(),
        name: member.person.name.clone(),
    }
}

/// Group members named from the roster; someone not on it by their id.
pub(super) fn named(ids: &[String], roster: &[Member]) -> Vec<DirectoryGroupMember> {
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
pub(super) fn candidates(
    roster: &[Member],
    members: &[DirectoryGroupMember],
) -> Vec<DirectoryGroupMember> {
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
