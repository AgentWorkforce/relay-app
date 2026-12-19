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

/// Another account for a provider whose login lives in a folder one
/// variable moves (`provider_account.add`): Grok, Copilot CLI and Pi. The
/// Mac's `ProviderAccounts` matches this word for word.
const PROVIDER_ACCOUNTS: &[(&str, &str, &str, &str)] = &[
    (
        "grok",
        "Grok",
        "GROK_HOME",
        "config.toml, AGENTS.md, hooks, plugins and skills",
    ),
    (
        "copilot",
        "Copilot CLI",
        "COPILOT_HOME",
        "settings, MCP servers, instructions, hooks, skills, agents and extensions",
    ),
    (
        "pi",
        "Pi",
        "PI_CODING_AGENT_DIR",
        "settings, AGENTS.md, MCP servers, extensions, skills, prompts and themes",
    ),
];
pub const PROVIDER_ACCOUNTS_SECTION: &str = "Accounts";

fn provider_account(
    id: &str,
) -> Option<&'static (&'static str, &'static str, &'static str, &'static str)> {
    PROVIDER_ACCOUNTS.iter().find(|provider| provider.0 == id)
}

/// Whether Settings offers another account for `id`.
pub fn provider_account_supported(id: &str) -> bool {
    provider_account(id).is_some()
}

fn provider_account_name(id: &str) -> &str {
    provider_account(id).map_or(id, |provider| provider.1)
}

pub fn provider_account_title(id: &str) -> String {
    format!("{} accounts", provider_account_name(id))
}

pub fn provider_account_detail(id: &str) -> String {
    provider_account(id).map_or_else(String::new, |(_, name, variable, shares)| {
        format!("Sign in to another {name} account. Agent Relay makes a {name} folder for it ({variable}) and shares your {shares} with it. Each account keeps its own login.")
    })
}

pub fn provider_account_add(id: &str) -> String {
    format!("Add {} Account…", provider_account_name(id))
}

pub fn provider_account_add_help(id: &str) -> String {
    let name = provider_account_name(id);
    format!("Sign in to another {name} account in a {name} folder of its own")
}

/// The line shown once the account's sign-in opens: `run` is the command
/// that uses it, as the core worded it.
pub fn provider_account_sign_in_opened(id: &str, run: &str) -> String {
    format!(
        "Finish signing in to {} in the window that opened. Then run {run} to use this account.",
        provider_account_name(id)
    )
}
