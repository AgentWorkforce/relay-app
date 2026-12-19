//! Settings wording for adding another provider account.

use super::settings::claude_folder_display_path;

/// Another Claude account (`claude_account.add`): a new `.claude-<n>` folder
/// and Claude Code's own sign-in for it. On Linux the core makes the folder
/// and its refusal says what to run there.
pub const CLAUDE_ACCOUNT_ADD: &str = "Add Claude Account…";
pub const CLAUDE_ACCOUNT_ADD_HELP: &str = "Sign in to another Claude account. Agent Relay makes a Claude Code folder for it, shares your settings and skills with it, and puts its sessions on the relay";

/// The line shown once the account's sign-in opens.
pub fn claude_account_sign_in_opened(path: &str, home: &str) -> String {
    format!(
        "Finish signing in to Claude Code in the window that opened. Agent Relay uses {} for this account once you have signed in.",
        claude_folder_display_path(path, home)
    )
}
