//! What a person is told before choosing what to share (desktop-core's
//! `sharing_disclosure`), and the upload policy it names in Settings.
//! Matches the Mac's `SharingDisclosureCopy` word for word.

use super::SharingModeText;
use agent_relay_desktop_core::contract::account::SharingMode;
pub use agent_relay_desktop_core::sharing_disclosure as copy;

/// The disclosure's upload policy in Settings: the one in effect, the
/// organization's when it sets one, else the person's `chosen` one (the one
/// asked for while it saves, else the uploader's). The Mac's
/// `GlobalSessionSharingSettings.disclosurePolicy`.
pub fn settings_disclosure_policy(
    enforced: Option<SharingMode>,
    chosen: SharingMode,
    independent: bool,
) -> String {
    let policy = copy::policy_line(enforced.unwrap_or(chosen).title(), enforced.is_some());
    let relay = if independent {
        copy::RELAY_NOT_UPLOADED
    } else {
        "On this background service, connecting a session to Relay can also upload its history."
    };
    format!("{policy} {relay}")
}

/// The disclosure's upload policy in sign-in, which shares only chosen
/// sessions.
pub fn sign_in_disclosure_policy() -> String {
    format!(
        "{} {}",
        copy::policy_line(SharingMode::Selected.title(), false),
        copy::SIGN_IN_POLICY_NOTE
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The Mac's copy, read from its source so the two cannot drift.
    const MAC_COPY: &str =
        include_str!("../../../macos/Sources/RelayDesktopCore/SharingDisclosureCopy.swift");

    #[test]
    fn the_copy_matches_the_mac_word_for_word() {
        for (key, value) in [
            ("title", copy::TITLE),
            ("cliSessionsTitle", copy::CLI_SESSIONS_TITLE),
            ("cliSessionsDetail", copy::CLI_SESSIONS_DETAIL),
            ("policyTitle", copy::POLICY_TITLE),
            ("signInPolicyNote", copy::SIGN_IN_POLICY_NOTE),
            ("relayNotUploaded", copy::RELAY_NOT_UPLOADED),
            ("antigravityTitle", copy::ANTIGRAVITY_TITLE),
            ("antigravityDetail", copy::ANTIGRAVITY_DETAIL),
            ("selectionsTitle", copy::SELECTIONS_TITLE),
            ("selectionsDetail", copy::SELECTIONS_DETAIL),
            ("relayMetadataTitle", copy::RELAY_METADATA_TITLE),
            ("relayMetadataDetail", copy::RELAY_METADATA_DETAIL),
            ("hideDeleteTitle", copy::HIDE_DELETE_TITLE),
            ("hideDeleteDetail", copy::HIDE_DELETE_DETAIL),
            ("sessionRelay", copy::SESSION_RELAY),
            ("sessionRelayLegacy", copy::SESSION_RELAY_LEGACY),
            ("sessionRelayIndependent", copy::SESSION_RELAY_INDEPENDENT),
            ("sessionUploadLegacy", copy::SESSION_UPLOAD_LEGACY),
            (
                "sessionUploadFollowsPolicy",
                copy::SESSION_UPLOAD_FOLLOWS_POLICY,
            ),
            ("sessionUploadIndependent", copy::SESSION_UPLOAD_INDEPENDENT),
            (
                "managed",
                agent_relay_desktop_core::history::operator_policy::MANAGED,
            ),
        ] {
            assert!(
                MAC_COPY.contains(&format!("public static let {key} = \"{value}\"\n")),
                "the Mac's {key} differs"
            );
        }
        // The Mac builds the policy line the same way.
        assert!(MAC_COPY.contains("let line = \"Your upload policy is “\\(mode.title)”.\""));
    }

    #[test]
    fn older_core_disclosure_preserves_the_upload_warning() {
        assert_eq!(settings_disclosure_policy(None, SharingMode::Selected, false),
            "Your upload policy is “Only sessions I choose”. On this background service, connecting a session to Relay can also upload its history.");
    }

    /// The disclosure names the Unhide action hidden chats offer.
    #[test]
    fn the_hidden_chats_point_names_unhide() {
        assert!(copy::HIDE_DELETE_DETAIL.contains(crate::models::AGENT_CHATS_UNHIDE));
        assert!(copy::HIDE_DELETE_DETAIL.contains("Delete from Cloud"));
    }

    #[test]
    fn settings_names_the_policy_in_effect() {
        assert_eq!(
            settings_disclosure_policy(None, SharingMode::Selected, true),
            "Your upload policy is “Only sessions I choose”. Putting a session on the relay doesn't upload it: your upload policy and each session's Upload session switch decide that."
        );
        assert_eq!(
            settings_disclosure_policy(None, SharingMode::New, true),
            "Your upload policy is “Automatically upload new sessions”. Putting a session on the relay doesn't upload it: your upload policy and each session's Upload session switch decide that."
        );
        assert_eq!(
            settings_disclosure_policy(Some(SharingMode::All), SharingMode::New, true),
            "Your upload policy is “Automatically upload all sessions, past and future”. Managed by your organization. Putting a session on the relay doesn't upload it: your upload policy and each session's Upload session switch decide that."
        );
        assert_eq!(
            sign_in_disclosure_policy(),
            "Your upload policy is “Only sessions I choose”. Nothing uploads until you turn on Upload session for a session, unless your organization's policy sets another."
        );
    }
}
