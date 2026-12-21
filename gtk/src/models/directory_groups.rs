//! Settings › Account › Groups (`directory_groups.*`), worded as the macOS
//! app words them (`macos/Sources/RelayDesktopCore/DirectoryGroups.swift`).

use agent_relay_desktop_core::contract::directory_groups::{
    DirectoryGroup, DirectoryGroupMember, DirectoryGroupMembersAnswer, DirectoryGroupsAnswer,
    DirectoryGroupsOutcome,
};

pub const DIRECTORY_GROUPS_TITLE: &str = "Groups";
pub const DIRECTORY_GROUPS_DESCRIPTION: &str = "Members can read sessions shared with their group. Share a session with a group from its details. Removing a member ends access through that group.";
/// Shown in the view, always. Tags never grant access.
pub const DIRECTORY_GROUPS_POLICY: [&str; 3] = [
    "Only the core group sees all sessions.",
    "New members start private.",
    "Tags grant no access.",
];
pub const DIRECTORY_GROUPS_READ_ONLY: &str = "Only workspace admins can change groups.";
pub const DIRECTORY_GROUPS_LOADING: &str = "Loading groups…";
pub const DIRECTORY_GROUPS_EMPTY: &str = "No directory groups yet.";
pub const DIRECTORY_GROUPS_LOAD_FAILED: &str = "Couldn't load groups. Try again.";
pub const DIRECTORY_GROUPS_MEMBERS_FAILED: &str = "Couldn't load members. Try again.";
/// Shown, with the group's count kept, when this person may not read a
/// group's members.
pub const DIRECTORY_GROUPS_MEMBERS_ADMIN_ONLY: &str =
    "Only workspace admins can see this group's members.";
pub const DIRECTORY_GROUPS_UNAVAILABLE: &str = "Groups aren't available for this workspace.";
pub const DIRECTORY_GROUPS_NEW_NAME: &str = "New group name";
pub const DIRECTORY_GROUPS_CREATE: &str = "Create group";
pub const DIRECTORY_GROUPS_GROUP_NAME: &str = "Group name";
pub const DIRECTORY_GROUPS_RENAME: &str = "Rename";
pub const DIRECTORY_GROUPS_RETIRE: &str = "Retire group…";
pub const DIRECTORY_GROUPS_CONFIRM_RETIRE: &str = "Retire group";
pub const DIRECTORY_GROUPS_CANCEL: &str = "Cancel";
pub const DIRECTORY_GROUPS_MEMBERS_LOADING: &str = "Loading members…";
pub const DIRECTORY_GROUPS_NO_MEMBERS: &str = "No members yet.";
pub const DIRECTORY_GROUPS_CHOOSE_MEMBER: &str = "Choose a member";
pub const DIRECTORY_GROUPS_ADD_MEMBER: &str = "Add member";
pub const DIRECTORY_GROUPS_REMOVE: &str = "Remove";
pub const DIRECTORY_GROUPS_RETRY: &str = "Retry";
pub const DIRECTORY_GROUP_NAME_LIMIT: usize = 80;

pub fn directory_group_name(group: &DirectoryGroup) -> &str {
    group
        .display_name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or(&group.group_id)
}

/// The row's title. Control lists active groups only, so a retired group
/// is no longer listed here.
pub fn directory_group_label(group: &DirectoryGroup) -> String {
    directory_group_name(group).to_owned()
}

pub fn directory_group_count(group: &DirectoryGroup) -> String {
    match group.member_count {
        None => String::new(),
        Some(1) => "1 member".into(),
        Some(count) => format!("{count} members"),
    }
}

pub fn directory_group_retire_question(group: &DirectoryGroup) -> String {
    format!(
        "Retire {}? Members will lose access through this group.",
        directory_group_name(group)
    )
}

pub fn directory_group_remove_label(member: &DirectoryGroupMember) -> String {
    format!("Remove {} from group", member.name)
}

/// The name to send, or `None` while it is not 1 to 80 characters.
pub fn directory_group_valid_name(text: &str) -> Option<String> {
    let name = text.trim();
    let count = name.chars().count();
    (count > 0 && count <= DIRECTORY_GROUP_NAME_LIMIT && !name.chars().any(char::is_control))
        .then(|| name.to_owned())
}

/// Whether Rename applies: a valid name that differs from the current one.
pub fn directory_group_can_rename(text: &str, group: &DirectoryGroup) -> bool {
    directory_group_valid_name(text)
        .is_some_and(|name| Some(name.as_str()) != group.display_name.as_deref())
}

/// Whether the group's members may be read by admins only: the count shown
/// is kept (it is not known to be zero) and no retry is offered.
pub fn directory_group_members_hidden(answer: &DirectoryGroupMembersAnswer) -> bool {
    answer.outcome == DirectoryGroupsOutcome::AdminOnly && answer.members.is_none()
}

/// Whether the controls that change groups are shown.
pub fn directory_groups_editable(answer: Option<&DirectoryGroupsAnswer>) -> bool {
    answer.is_some_and(|answer| {
        answer.can_manage
            && !matches!(
                answer.outcome,
                DirectoryGroupsOutcome::AdminOnly | DirectoryGroupsOutcome::Unavailable
            )
    })
}

/// The line shown above the groups after `answer`, if any.
pub fn directory_groups_notice(answer: &DirectoryGroupsAnswer) -> Option<String> {
    match answer.outcome {
        DirectoryGroupsOutcome::Unavailable => Some(
            answer
                .message
                .clone()
                .unwrap_or_else(|| DIRECTORY_GROUPS_UNAVAILABLE.into()),
        ),
        _ => answer.message.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "6f1c2a7e-0b8d-4c35-9a51-3e2f7d9b4c10";

    fn group(name: Option<&str>, _state: &str, count: Option<u32>) -> DirectoryGroup {
        DirectoryGroup {
            group_id: ID.into(),
            display_name: name.map(Into::into),
            member_count: count,
        }
    }

    #[test]
    fn groups_are_named_and_counts_worded() {
        let active = group(Some("Research"), "active", Some(1));
        assert_eq!(directory_group_label(&active), "Research");
        assert_eq!(directory_group_count(&active), "1 member");
        let unnamed = group(Some(" "), "active", Some(3));
        assert_eq!(directory_group_label(&unnamed), ID);
        assert!(!directory_group_label(&unnamed).contains("retired"));
        assert_eq!(directory_group_count(&unnamed), "3 members");
        assert_eq!(directory_group_count(&group(None, "active", None)), "");
        assert_eq!(
            directory_group_retire_question(&active),
            "Retire Research? Members will lose access through this group."
        );
        let member = DirectoryGroupMember {
            user_id: "u".into(),
            name: "Mo".into(),
        };
        assert_eq!(
            directory_group_remove_label(&member),
            "Remove Mo from group"
        );
    }

    #[test]
    fn names_are_trimmed_and_one_to_eighty_characters() {
        assert_eq!(
            directory_group_valid_name("  Research ").as_deref(),
            Some("Research")
        );
        assert_eq!(directory_group_valid_name("   "), None);
        assert_eq!(directory_group_valid_name(&"x".repeat(81)), None);
        assert_eq!(
            directory_group_valid_name(&"é".repeat(80))
                .unwrap()
                .chars()
                .count(),
            80
        );
        assert_eq!(directory_group_valid_name("a\nb"), None);
        let research = group(Some("Research"), "active", None);
        assert!(!directory_group_can_rename(" Research ", &research));
        assert!(directory_group_can_rename("Science", &research));
    }

    #[test]
    fn non_admins_see_groups_read_only_not_as_an_error() {
        let answer = |outcome, can_manage| DirectoryGroupsAnswer {
            outcome,
            can_manage,
            groups: Some(Vec::new()),
            message: None,
        };
        let refused = answer(DirectoryGroupsOutcome::AdminOnly, false);
        assert!(!directory_groups_editable(Some(&refused)));
        assert_eq!(directory_groups_notice(&refused), None);
        assert!(!directory_groups_editable(Some(&answer(
            DirectoryGroupsOutcome::Ok,
            false
        ))));
        assert!(directory_groups_editable(Some(&answer(
            DirectoryGroupsOutcome::Ok,
            true
        ))));
        assert!(!directory_groups_editable(None));
        assert_eq!(
            directory_groups_notice(&answer(DirectoryGroupsOutcome::Unavailable, false)).as_deref(),
            Some(DIRECTORY_GROUPS_UNAVAILABLE)
        );
    }

    #[test]
    fn the_policy_never_lets_tags_imply_access() {
        assert_eq!(
            DIRECTORY_GROUPS_POLICY,
            [
                "Only the core group sees all sessions.",
                "New members start private.",
                "Tags grant no access.",
            ]
        );
        for line in DIRECTORY_GROUPS_POLICY {
            if line.to_lowercase().contains("tag") {
                assert!(line.contains("no access"));
            }
        }
    }

    #[test]
    fn members_readable_by_admins_only_keep_the_count() {
        let answer =
            |outcome, members: Option<Vec<DirectoryGroupMember>>| DirectoryGroupMembersAnswer {
                outcome,
                can_manage: false,
                members,
                candidates: Vec::new(),
                message: None,
            };
        assert!(directory_group_members_hidden(&answer(
            DirectoryGroupsOutcome::AdminOnly,
            None
        )));
        assert!(!directory_group_members_hidden(&answer(
            DirectoryGroupsOutcome::Ok,
            Some(Vec::new())
        )));
        assert!(!directory_group_members_hidden(&answer(
            DirectoryGroupsOutcome::Outage,
            None
        )));
    }
}
