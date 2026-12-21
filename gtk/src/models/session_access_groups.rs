//! The "shared with <group>" chips in an uploaded session's details
//! (`sessions.access_groups.*`), worded as the macOS app words them
//! (`macos/Sources/RelayDesktopCore/SessionAccessGroups.swift`).

use agent_relay_desktop_core::contract::account::{UploadSession, UploadShareStatus};
use agent_relay_desktop_core::contract::session_access_groups::{
    SessionAccessGroup, SessionAccessGroupsAnswer, SessionAccessGroupsOutcome,
};

/// Prefer the directory display name, falling back to the UUID.
pub fn access_group_name<'a>(
    group: &'a SessionAccessGroup,
    directory: &'a [SessionAccessGroup],
) -> &'a str {
    group
        .display_name
        .as_deref()
        .into_iter()
        .chain(
            directory
                .iter()
                .find(|row| row.group_id == group.group_id)
                .and_then(|row| row.display_name.as_deref()),
        )
        .map(str::trim)
        .find(|name| !name.is_empty())
        .unwrap_or(&group.group_id)
}

pub fn access_group_display(
    group: &SessionAccessGroup,
    directory: &[SessionAccessGroup],
) -> String {
    let name = access_group_name(group, directory);
    if group.state == "tombstoned" {
        format!("{name} (retired)")
    } else {
        name.to_owned()
    }
}

pub fn available_access_groups(
    directory: &[SessionAccessGroup],
    shared: &[SessionAccessGroup],
) -> Vec<SessionAccessGroup> {
    let mut groups: Vec<_> = directory
        .iter()
        .filter(|group| {
            group.state == "active" && !shared.iter().any(|row| row.group_id == group.group_id)
        })
        .cloned()
        .collect();
    groups.sort_by_key(|group| {
        (
            access_group_name(group, &[]).to_lowercase(),
            group.group_id.clone(),
        )
    });
    groups
}

pub fn access_group_picker_label(
    group: &SessionAccessGroup,
    directory: &[SessionAccessGroup],
) -> String {
    let label = access_group_name(group, &[]);
    if directory
        .iter()
        .filter(|row| access_group_name(row, &[]) == label)
        .count()
        > 1
    {
        format!("{label} ({})", group.group_id)
    } else {
        label.into()
    }
}

/// Chip text, shared with macOS.
pub fn access_group_chip(group_id: &str) -> String {
    format!("shared with {group_id}")
}

/// The chip's remove button, as read aloud and on hover.
pub fn access_group_remove_label(group_id: &str) -> String {
    format!("Remove {}", access_group_chip(group_id))
}

/// Shown when the core could not be asked to change a group grant.
pub const ACCESS_GROUP_ADD_FAILED: &str = "Couldn't add that group. Try again.";

pub const ACCESS_GROUP_REMOVE_FAILED: &str = "Couldn't remove that group. Try again.";

pub const ACCESS_GROUP_DIRECTORY_FAILED: &str = "Couldn't load groups to add. Try again.";
pub const ACCESS_GROUP_RETRY: &str = "Retry";

/// Why the picker's directory is missing after an outage (shown with
/// Retry), or `None`: it was read, or it was refused (403/404), which hides
/// the picker silently. Worded as on macOS.
pub fn access_group_directory_failure(answer: Option<&SessionAccessGroupsAnswer>) -> Option<String> {
    match answer {
        None => Some(ACCESS_GROUP_DIRECTORY_FAILED.into()),
        Some(answer) if answer.outcome == SessionAccessGroupsOutcome::Failed => Some(
            answer
                .message
                .clone()
                .unwrap_or_else(|| ACCESS_GROUP_DIRECTORY_FAILED.into()),
        ),
        Some(_) => None,
    }
}

/// Whether Cloud knows the session, so it can have groups: only an
/// uploaded session does; a local-only one shows no chips.
pub fn shows_access_groups(upload: Option<&UploadSession>) -> bool {
    upload.is_some_and(|upload| upload.status == UploadShareStatus::Uploaded)
}

/// The named groups to show after `answer`, or `None` to keep the chips shown.
/// A list that is not available shows none; a failed answer (a remove that
/// failed, or groups still being updated) keeps what was shown.
pub fn access_groups_after(
    answer: &SessionAccessGroupsAnswer,
    removing: bool,
) -> Option<Vec<SessionAccessGroup>> {
    match answer.outcome {
        SessionAccessGroupsOutcome::Ok => Some(answer.groups.clone()),
        SessionAccessGroupsOutcome::Failed => None,
        SessionAccessGroupsOutcome::Unavailable if removing => None,
        SessionAccessGroupsOutcome::Unavailable => Some(Vec::new()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_relay_desktop_core::contract::session_access_groups::SessionAccessGroup;

    const GROUP: &str = "6f1c2a7e-0b8d-4c35-9a51-3e2f7d9b4c10";

    fn answer(outcome: SessionAccessGroupsOutcome, groups: &[&str]) -> SessionAccessGroupsAnswer {
        SessionAccessGroupsAnswer {
            outcome,
            groups: groups
                .iter()
                .map(|id| SessionAccessGroup {
                    group_id: (*id).into(),
                    display_name: None,
                    perm: "r".into(),
                    state: "tombstoned".into(),
                })
                .collect(),
            message: None,
        }
    }

    #[test]
    fn directory_names_and_picker_filtering() {
        let mut group = answer(SessionAccessGroupsOutcome::Ok, &[GROUP])
            .groups
            .remove(0);
        assert_eq!(access_group_name(&group, &[]), GROUP);
        group.display_name = Some("Research".into());
        assert_eq!(
            access_group_chip(access_group_name(&group, &[])),
            "shared with Research"
        );
        assert_eq!(available_access_groups(&[group.clone()], &[]), vec![]); // tombstoned
        let retired = access_group_display(&group, &[]);
        assert_eq!(
            access_group_remove_label(&retired),
            "Remove shared with Research (retired)"
        );
        group.state = "active".into();
        assert_eq!(access_group_display(&group, &[]), "Research");
        assert_eq!(
            available_access_groups(&[group.clone()], &[]),
            vec![group.clone()]
        );
        assert!(available_access_groups(&[group.clone()], &[group.clone()]).is_empty());
        let mut other = group.clone();
        other.group_id = "other".into();
        assert_eq!(
            access_group_picker_label(&group, &[group.clone(), other]),
            format!("Research ({GROUP})")
        );
        let mut unnamed = group.clone();
        unnamed.display_name = None;
        assert_eq!(access_group_name(&unnamed, &[group]), "Research");
    }

    #[test]
    fn chips_name_the_group_id_exactly() {
        assert_eq!(access_group_chip(GROUP), format!("shared with {GROUP}"));
        assert_eq!(
            access_group_remove_label(GROUP),
            format!("Remove shared with {GROUP}")
        );
    }

    #[test]
    fn a_list_replaces_the_chips_and_a_failed_answer_keeps_them() {
        use SessionAccessGroupsOutcome::*;
        assert_eq!(
            access_groups_after(&answer(Ok, &[GROUP]), false),
            Some(answer(Ok, &[GROUP]).groups)
        );
        assert_eq!(access_groups_after(&answer(Ok, &[]), true), Some(vec![]));
        assert_eq!(
            access_groups_after(&answer(Unavailable, &[]), false),
            Some(vec![])
        );
        // A list still `directory_stale` after its retry is `failed`: the
        // chips shown stay, as after a failed remove.
        assert_eq!(access_groups_after(&answer(Failed, &[]), false), None);
        assert_eq!(access_groups_after(&answer(Failed, &[]), true), None);
        assert_eq!(access_groups_after(&answer(Unavailable, &[]), true), None);
    }

    #[test]
    fn a_directory_outage_says_so_and_a_refusal_hides_the_picker() {
        use SessionAccessGroupsOutcome::*;
        assert_eq!(
            access_group_directory_failure(None).as_deref(),
            Some(ACCESS_GROUP_DIRECTORY_FAILED)
        );
        let mut failed = answer(Failed, &[]);
        failed.message = Some("Couldn't load groups to add. Try again.".into());
        assert_eq!(
            access_group_directory_failure(Some(&failed)).as_deref(),
            Some("Couldn't load groups to add. Try again.")
        );
        assert_eq!(access_group_directory_failure(Some(&answer(Unavailable, &[]))), None);
        assert_eq!(access_group_directory_failure(Some(&answer(Ok, &[]))), None);
    }
}
