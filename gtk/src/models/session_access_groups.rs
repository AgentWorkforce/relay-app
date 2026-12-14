//! The "shared with <group>" chips in an uploaded session's details
//! (`sessions.access_groups.*`), worded as the macOS app words them
//! (`macos/Sources/RelayDesktopCore/SessionAccessGroups.swift`).

use agent_relay_desktop_core::contract::account::{UploadSession, UploadShareStatus};
use agent_relay_desktop_core::contract::session_access_groups::{
    SessionAccessGroupsAnswer, SessionAccessGroupsOutcome,
};

/// A chip's text: the group's id, as the server names it. A tombstoned
/// group is still on the session's access list and reads the same.
pub fn access_group_chip(group_id: &str) -> String {
    format!("shared with {group_id}")
}

/// The chip's remove button, as read aloud and on hover.
pub fn access_group_remove_label(group_id: &str) -> String {
    format!("Remove {}", access_group_chip(group_id))
}

/// Shown when the core could not be asked to remove a group at all.
pub const ACCESS_GROUP_REMOVE_FAILED: &str = "Couldn't remove that group. Try again.";

/// Whether Cloud knows the session, so it can have groups: only an
/// uploaded session does; a local-only one shows no chips.
pub fn shows_access_groups(upload: Option<&UploadSession>) -> bool {
    upload.is_some_and(|upload| upload.status == UploadShareStatus::Uploaded)
}

/// The group ids to show after `answer`, or `None` to keep the chips shown.
/// A list that is not available shows none; a failed answer (a remove that
/// failed, or groups still being updated) keeps what was shown.
pub fn access_groups_after(
    answer: &SessionAccessGroupsAnswer,
    removing: bool,
) -> Option<Vec<String>> {
    match answer.outcome {
        SessionAccessGroupsOutcome::Ok => Some(
            answer
                .groups
                .iter()
                .map(|group| group.group_id.clone())
                .collect(),
        ),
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
                    perm: "r".into(),
                    state: "tombstoned".into(),
                })
                .collect(),
            message: None,
        }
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
            Some(vec![GROUP.to_string()])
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
}
