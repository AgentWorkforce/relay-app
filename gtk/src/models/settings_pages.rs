//! The words of Settings' Sharing & privacy, Account and Diagnostics pages,
//! laid out as the design draws them. The Mac's `SettingsPageCopy.swift`
//! says the same, with "this Mac" where these say "this computer".

use agent_relay_desktop_core::contract::account::SharingMode;

/// The collapsed row at the bottom of a page.
pub const SETTINGS_MORE: &str = "More";

pub const UPLOAD_SESSIONS_SECTION: &str = "Upload sessions";
/// A core where joining the relay can also upload a session.
pub const UPLOAD_SESSIONS_LEGACY: &str =
    "Uploaded sessions can be read by your workspace. Sessions on the relay always upload.";
/// A core where putting a session on the relay never uploads it.
pub const UPLOAD_SESSIONS_INDEPENDENT: &str = "Uploaded sessions can be read by your workspace. Putting a session on the relay doesn't upload it.";
/// The explainer and upload progress, under More.
pub const UPLOAD_DETAILS_SECTION: &str = "How uploads work";
pub const UPLOAD_DETAILS: &str = "Upload details";

pub fn upload_sessions_description(independent: bool) -> &'static str {
    if independent {
        UPLOAD_SESSIONS_INDEPENDENT
    } else {
        UPLOAD_SESSIONS_LEGACY
    }
}

/// An upload mode's row title in Settings.
pub fn sharing_row_title(mode: SharingMode) -> &'static str {
    match mode {
        SharingMode::Selected => "Only sessions I choose",
        SharingMode::New => "New sessions",
        SharingMode::All => "All sessions, old and new",
    }
}

/// The note under an upload mode's row in Settings.
pub fn sharing_row_note(mode: SharingMode) -> &'static str {
    match mode {
        SharingMode::Selected => {
            "New sessions stay on this computer until you turn on Upload for them."
        }
        SharingMode::New => "Every new session uploads. Older ones stay on this computer.",
        SharingMode::All => "Sessions you turned off stay off.",
    }
}

pub const REPORTS_SECTION: &str = "Reports";
pub const REPORTS_TITLE: &str = "Share usage and error reports";
pub const REPORTS_DETAIL: &str =
    "Which features you use and kinds of errors – never message text, paths or credentials.";
/// The row's tooltip: what the design keeps behind "How it works".
pub const REPORTS_MORE: &str = "Linked to your Agent Relay account after sign-in. Searches, URLs and raw errors are never sent. Turning this off stops all of it.";

pub const ACCOUNT_WORKSPACE_SECTION: &str = "Workspace";
pub const ACCOUNT_WORKSPACE_NOTE: &str =
    "Shared sessions belong here. To switch, log out and sign in to another workspace.";
pub const ACCOUNT_HEALTH_NOTE: &str =
    "Your sign-in and workspace access are checked automatically.";
pub const ACCOUNT_CHECK_NOW: &str = "Check now";
pub const ACCOUNT_CHECKING: &str = "Checking…";
pub const ACCOUNT_LOG_OUT_NOTE: &str =
    "Logging out stops uploads and disconnects this app. Local sessions stay where they are.";

pub const DIAGNOSTICS_REPORT_TITLE: &str = "Copy a report for support";
pub const DIAGNOSTICS_REPORT_NOTE: &str =
    "App version, connection and workspace details – no message text.";
pub const DIAGNOSTICS_COPY_REPORT: &str = "Copy report";
pub const DIAGNOSTICS_REQUESTS: &str = "Recent requests";
pub const DIAGNOSTICS_FAILURES_ONLY: &str = "Failures only";
/// What the report holds, as its tooltip and under the report's sections.
pub const DIAGNOSTICS_REPORT_FOOTNOTE: &str =
    "Includes workspace and account IDs. No credentials, session content, or logs are copied.";

#[cfg(test)]
mod tests {
    use super::*;

    /// The Mac's words, with "this computer" for "this Mac".
    #[test]
    fn the_copy_matches_the_mac() {
        const MAC: &str =
            include_str!("../../../macos/Sources/RelayDesktopCore/SettingsPageCopy.swift");
        for words in [
            SETTINGS_MORE,
            UPLOAD_SESSIONS_SECTION,
            UPLOAD_SESSIONS_LEGACY,
            UPLOAD_SESSIONS_INDEPENDENT,
            UPLOAD_DETAILS_SECTION,
            UPLOAD_DETAILS,
            REPORTS_SECTION,
            REPORTS_TITLE,
            REPORTS_DETAIL,
            REPORTS_MORE,
            ACCOUNT_WORKSPACE_NOTE,
            ACCOUNT_HEALTH_NOTE,
            ACCOUNT_CHECK_NOW,
            ACCOUNT_LOG_OUT_NOTE,
            DIAGNOSTICS_REPORT_TITLE,
            DIAGNOSTICS_REPORT_NOTE,
            DIAGNOSTICS_COPY_REPORT,
            DIAGNOSTICS_REQUESTS,
            DIAGNOSTICS_FAILURES_ONLY,
        ] {
            assert!(MAC.contains(&format!("\"{words}\"")), "{words}");
        }
        for mode in [SharingMode::Selected, SharingMode::New, SharingMode::All] {
            assert!(MAC.contains(&format!("\"{}\"", sharing_row_title(mode))));
            let mac = sharing_row_note(mode).replace("this computer", "this Mac");
            assert!(MAC.contains(&format!("\"{mac}\"")), "{mac}");
        }
    }
}
