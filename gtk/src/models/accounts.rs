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

/// Another Codex account (`codex_account.add`), in Settings › Providers ›
/// Codex: a new `.codex-<n>` home and Codex's own sign-in for it. On Linux
/// the core makes the home and its refusal says what to run there. The Mac's
/// `CodexAccounts` matches this word for word.
pub const CODEX_ACCOUNTS_SECTION: &str = "Accounts";
pub const CODEX_ACCOUNTS_TITLE: &str = "Codex accounts";
pub const CODEX_ACCOUNTS_DETAIL: &str = "Sign in to another Codex account. Agent Relay makes a Codex home for it (CODEX_HOME), shares your AGENTS.md, prompts and skills with it and starts it with your config.toml. Each account keeps its own login.";
pub const CODEX_ACCOUNT_ADD: &str = "Add Codex Account…";
pub const CODEX_ACCOUNT_ADD_HELP: &str =
    "Sign in to another Codex account in a Codex home of its own";

/// The line shown once the Codex account's sign-in opens.
pub fn codex_account_sign_in_opened(path: &str, home: &str) -> String {
    format!(
        "Finish signing in to Codex in the window that opened. Agent Relay uses {} for this account once you have signed in.",
        claude_folder_display_path(path, home)
    )
}
