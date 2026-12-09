//! What a person is told before choosing what to share: in sign-in, in
//! Settings › Session sharing, and before the interactive command line asks
//! for an upload policy. GTK and the command line read it from here; the
//! Mac's `SharingDisclosureCopy` says the same word for word (GTK's
//! `sharing_disclosure` tests read that file).

/// The heading over the points.
pub const TITLE: &str = "Before you choose what to share";

pub const CLI_SESSIONS_TITLE: &str = "Interactive CLI sessions";
pub const CLI_SESSIONS_DETAIL: &str = "Agent Relay reads the sessions you run in coding CLIs on this computer, such as Claude Code and Codex, from their local transcripts: your prompts, the agent's replies and its tool activity. Sharing a session uploads that content to your workspace.";

pub const POLICY_TITLE: &str = "Your upload policy";
/// After the policy line in sign-in, which always starts with "Only
/// sessions I choose".
pub const SIGN_IN_POLICY_NOTE: &str = "Nothing uploads until you turn on Upload session for a session, unless your organization's policy sets another.";
/// After the policy line, always.
pub const RELAY_NOT_UPLOADED: &str = "Putting a session on the relay doesn't upload it: your upload policy and each session's Upload session switch decide that.";

pub const ANTIGRAVITY_TITLE: &str = "Antigravity";
pub const ANTIGRAVITY_DETAIL: &str = "Antigravity conversations include your requests, Antigravity's replies and the step records it saves with them, such as tool calls and reasoning, along with conversation titles and the subagent conversations it started.";

pub const SELECTIONS_TITLE: &str = "Your choices are kept";
pub const SELECTIONS_DETAIL: &str = "Sessions you turned Upload session on or off for keep that choice when the upload policy changes. Changing the policy never deletes anything already uploaded.";

/// Joining the relay is not an upload, but the workspace sees who joined.
pub const RELAY_METADATA_TITLE: &str = "Sessions on the relay";
pub const RELAY_METADATA_DETAIL: &str = "With Automatically connect sessions to Relay on, sessions you run on this computer join your workspace's relay by themselves so its agents can message them. Your workspace sees each one's name, title, repository and computer. That is not an upload: a session's conversation uploads only as your upload policy says. Hide a chat, or turn the setting off in Settings, to keep sessions off the relay.";

pub const HIDE_DELETE_TITLE: &str = "Hidden chats and Delete from Cloud";
pub const HIDE_DELETE_DETAIL: &str = "A chat you hid has stopped sharing and keeps any copy already in Cloud; Unhide shows it again without turning its sharing back on. Delete from Cloud removes a session's cloud copies and stops future uploads; your local history stays on this computer.";

pub const SESSION_RELAY: &str = "Put on the relay to message it by name";
pub const SESSION_RELAY_LEGACY: &str =
    "Put on the relay to message it by name. Sessions on the relay are uploaded.";
pub const SESSION_RELAY_INDEPENDENT: &str = "Put on the relay to message it by name. Your upload policy and Upload session switch separately decide what uploads.";
pub const SESSION_UPLOAD_LEGACY: &str = "Upload this session and future changes to Cloud. While it uploads, it can join the relay by itself.";
pub const SESSION_UPLOAD_FOLLOWS_POLICY: &str = "Upload this session and future changes to Cloud. Automatic relay connections currently follow Upload policy; connecting a session yourself doesn't upload it.";
pub const SESSION_UPLOAD_INDEPENDENT: &str = "Upload this session and future changes to Cloud. Connecting to the relay is controlled separately.";

/// No marker means an older core where joining can also upload. Either
/// marker value means a manual connection no longer uploads.
pub fn session_relay_help(
    has_upload_history: bool,
    follows_upload_policy: Option<bool>,
) -> &'static str {
    if !has_upload_history {
        SESSION_RELAY
    } else if follows_upload_policy.is_none() {
        SESSION_RELAY_LEGACY
    } else {
        SESSION_RELAY_INDEPENDENT
    }
}

pub fn session_upload_help(follows_upload_policy: Option<bool>) -> &'static str {
    match follows_upload_policy {
        None => SESSION_UPLOAD_LEGACY,
        Some(true) => SESSION_UPLOAD_FOLLOWS_POLICY,
        Some(false) => SESSION_UPLOAD_INDEPENDENT,
    }
}

/// The policy line: the policy in effect, by its title, and whether the
/// organization sets it.
pub fn policy_line(title: &str, managed: bool) -> String {
    if managed {
        format!(
            "Your upload policy is “{title}”. {}",
            crate::history::operator_policy::MANAGED
        )
    } else {
        format!("Your upload policy is “{title}”.")
    }
}

/// The points, in order, as (title, detail), with `policy` as the upload
/// policy's detail.
pub fn points(policy: &str) -> [(&'static str, String); 6] {
    [
        (CLI_SESSIONS_TITLE, CLI_SESSIONS_DETAIL.to_owned()),
        (POLICY_TITLE, policy.to_owned()),
        (ANTIGRAVITY_TITLE, ANTIGRAVITY_DETAIL.to_owned()),
        (SELECTIONS_TITLE, SELECTIONS_DETAIL.to_owned()),
        (HIDE_DELETE_TITLE, HIDE_DELETE_DETAIL.to_owned()),
        (RELAY_METADATA_TITLE, RELAY_METADATA_DETAIL.to_owned()),
    ]
}

/// The upload policy's detail in Settings: the policy in effect, then
/// that putting a session on the relay does not upload it.
pub fn settings_policy(title: &str, managed: bool) -> String {
    format!("{} {RELAY_NOT_UPLOADED}", policy_line(title, managed))
}

/// The upload policy's detail in sign-in, which always shares only chosen
/// sessions.
pub fn sign_in_policy(selected_title: &str) -> String {
    format!(
        "{} {SIGN_IN_POLICY_NOTE} {RELAY_NOT_UPLOADED}",
        policy_line(selected_title, false)
    )
}

/// The disclosure as plain text for a terminal: the heading, then one
/// `- Title: detail` line per point.
pub fn terminal_text(policy: &str) -> String {
    let mut text = format!("{TITLE}:");
    for (title, detail) in points(policy) {
        text.push_str(&format!("\n  - {title}: {detail}"));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_hints_distinguish_older_migrated_and_independent_cores() {
        for (marker, upload_help) in [
            (None, SESSION_UPLOAD_LEGACY),
            (Some(true), SESSION_UPLOAD_FOLLOWS_POLICY),
            (Some(false), SESSION_UPLOAD_INDEPENDENT),
        ] {
            assert_eq!(session_upload_help(marker), upload_help);
            assert_eq!(session_relay_help(false, marker), SESSION_RELAY);
            assert_eq!(
                session_relay_help(true, marker),
                if marker.is_none() {
                    SESSION_RELAY_LEGACY
                } else {
                    SESSION_RELAY_INDEPENDENT
                }
            );
        }
        assert!(SESSION_UPLOAD_FOLLOWS_POLICY
            .contains("connecting a session yourself doesn't upload it"));
        assert!(SESSION_UPLOAD_INDEPENDENT.contains("controlled separately"));
    }

    #[test]
    fn every_point_is_covered_in_order() {
        let points = points("POLICY");
        let titles: Vec<_> = points.iter().map(|(title, _)| *title).collect();
        assert_eq!(
            titles,
            [
                "Interactive CLI sessions",
                "Your upload policy",
                "Antigravity",
                "Your choices are kept",
                "Hidden chats and Delete from Cloud",
                "Sessions on the relay",
            ]
        );
        assert_eq!(points[1].1, "POLICY");
        assert!(points[4].1.contains("Unhide") && points[4].1.contains("Delete from Cloud"));
    }

    #[test]
    fn the_policy_line_names_the_effective_policy_and_who_sets_it() {
        assert_eq!(
            settings_policy("Automatically upload new sessions", false),
            "Your upload policy is “Automatically upload new sessions”. Putting a session on the relay doesn't upload it: your upload policy and each session's Upload session switch decide that."
        );
        assert_eq!(
            settings_policy("Only sessions I choose", true),
            "Your upload policy is “Only sessions I choose”. Managed by your organization. Putting a session on the relay doesn't upload it: your upload policy and each session's Upload session switch decide that."
        );
        assert_eq!(
            sign_in_policy("Only sessions I choose"),
            "Your upload policy is “Only sessions I choose”. Nothing uploads until you turn on Upload session for a session, unless your organization's policy sets another. Putting a session on the relay doesn't upload it: your upload policy and each session's Upload session switch decide that."
        );
    }

    #[test]
    fn the_terminal_text_lists_every_point_under_the_heading() {
        let text = terminal_text("Your upload policy is “all”.");
        let lines: Vec<_> = text.lines().collect();
        assert_eq!(lines[0], "Before you choose what to share:");
        assert_eq!(lines.len(), 7);
        assert_eq!(
            lines[2],
            "  - Your upload policy: Your upload policy is “all”."
        );
        assert!(lines[3].starts_with("  - Antigravity: Antigravity conversations"));
    }
}
