//! Settings wording for adding another provider account.

use super::settings::claude_folder_display_path;
use agent_relay_desktop_core::contract::account::AccountsUsage;
use agent_relay_node::relay::contract::agents::SettingsValues;
use std::collections::HashMap;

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

/// A Claude Code folder or Codex home added in Settings is awaited until
/// the core lists it in `claude_config_dirs` or `codex_homes`: the core
/// finds it on its own, without saying its settings changed, so the app
/// reads them again this often, for this long. The Mac's `AddedAccounts`
/// matches this.
pub const ADDED_ACCOUNT_POLL: std::time::Duration = std::time::Duration::from_secs(3);
pub const ADDED_ACCOUNT_LIMIT: std::time::Duration = std::time::Duration::from_secs(600);

/// The line under the section once the added account is listed.
pub fn added_account(path: &str, home: &str) -> String {
    format!(
        "Added {} for this account.",
        claude_folder_display_path(path, home)
    )
}

/// `path` as listings are compared: without a trailing slash.
pub fn account_path_key(path: &str) -> String {
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() {
        path.to_string()
    } else {
        trimmed.to_string()
    }
}

/// Whether `settings` lists `path` as a Claude Code folder or Codex home.
pub fn added_account_listed(path: &str, settings: Option<&SettingsValues>) -> bool {
    let key = account_path_key(path);
    let Some(settings) = settings else {
        return false;
    };
    let claude = settings
        .claude_config_dirs
        .iter()
        .flatten()
        .map(|dir| &dir.path);
    let codex = settings.codex_homes.iter().flatten().map(|home| &home.path);
    claude
        .chain(codex)
        .any(|listed| account_path_key(listed) == key)
}

/// The line under Sharing for the folder Add Claude Account… made: the
/// sign-in until the core lists the folder, then that it was added.
pub fn claude_account_note(path: &str, settings: Option<&SettingsValues>, home: &str) -> String {
    if added_account_listed(path, settings) {
        added_account(path, home)
    } else {
        claude_account_sign_in_opened(path, home)
    }
}

/// The line under Codex › Accounts for the home Add Codex Account… made.
pub fn codex_account_note(path: &str, settings: Option<&SettingsValues>, home: &str) -> String {
    if added_account_listed(path, settings) {
        added_account(path, home)
    } else {
        codex_account_sign_in_opened(path, home)
    }
}

/// An account row's title: the email it is signed in with, then its
/// folder; just the folder without an email (not signed in, or an API key).
/// The Mac's `AccountTitle` matches this.
pub fn account_title(path: &str, email: Option<&str>, home: &str) -> String {
    let folder = claude_folder_display_path(path, home);
    match email.map(str::trim).filter(|email| !email.is_empty()) {
        Some(email) => format!("{email} · {folder}"),
        None => folder,
    }
}

/// Each account's email by its path key, from `accounts.usage`.
pub fn account_emails(usage: Option<&AccountsUsage>) -> HashMap<String, String> {
    usage
        .into_iter()
        .flat_map(|usage| &usage.accounts)
        .filter_map(|account| {
            let email = account.email.as_deref().filter(|email| !email.is_empty())?;
            Some((account_path_key(&account.path), email.to_string()))
        })
        .collect()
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

/// Each account's subscription usage (`accounts.usage`), in Settings ›
/// Providers › Claude Code and Codex. The Mac's `AccountUsageCopy` matches
/// this word for word.
pub const ACCOUNT_USAGE_SECTION: &str = "Usage";
pub const ACCOUNT_USAGE_DETAIL: &str =
    "How much of each account's plan is used, read with that account's own sign-in.";
pub const ACCOUNT_USAGE_REFRESH: &str = "Refresh";
pub const ACCOUNT_USAGE_READING: &str = "Reading usage…";
pub const ACCOUNT_USAGE_SIGNED_OUT: &str = "Not signed in";
pub const ACCOUNT_USAGE_NEEDS_KEYCHAIN_ACCESS: &str = "Turn on Claude Code cloud sessions under Sharing to let Agent Relay read this account's usage with its sign-in in your Keychain";
pub const ACCOUNT_USAGE_UNAVAILABLE: &str = "Usage could not be read";

/// One account's line: its plan and each window, or why there is none.
pub fn account_usage_line(
    account: &agent_relay_desktop_core::contract::account::AccountUsage,
    now_ms: i64,
) -> String {
    use agent_relay_desktop_core::contract::account::AccountUsageState;
    match account.state {
        AccountUsageState::SignedOut => ACCOUNT_USAGE_SIGNED_OUT.into(),
        AccountUsageState::NeedsKeychainAccess => ACCOUNT_USAGE_NEEDS_KEYCHAIN_ACCESS.into(),
        AccountUsageState::Unavailable => ACCOUNT_USAGE_UNAVAILABLE.into(),
        AccountUsageState::Read => {
            let plan = account
                .plan
                .as_deref()
                .filter(|plan| !plan.is_empty())
                .map(capitalized);
            plan.into_iter()
                .chain(
                    account
                        .windows
                        .iter()
                        .map(|window| account_usage_window(window, now_ms)),
                )
                .collect::<Vec<_>>()
                .join(" · ")
        }
    }
}

/// `5-hour 34%, resets in 3 h`.
pub fn account_usage_window(
    window: &agent_relay_desktop_core::contract::account::AccountUsageWindow,
    now_ms: i64,
) -> String {
    let mut text = format!(
        "{} {}%",
        account_usage_window_name(&window.window),
        window.used_percent.round() as i64
    );
    if let Some(wait) = window
        .resets_at_ms
        .and_then(|resets| resets_in(resets - now_ms))
    {
        text.push_str(&format!(", resets in {wait}"));
    }
    text
}

pub fn account_usage_window_name(id: &str) -> String {
    match id {
        "five_hour" => "5-hour".into(),
        "weekly" => "Weekly".into(),
        "limit" => "Limit".into(),
        _ => {
            if let Some(model) = id.strip_prefix("weekly_") {
                return format!("Weekly {}", capitalized(model));
            }
            if let Some(minutes) = id
                .strip_suffix("_minutes")
                .and_then(|minutes| minutes.parse::<u64>().ok())
            {
                return format!("{minutes}-minute");
            }
            id.into()
        }
    }
}

fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// `12 min`, `3 h` or `5 d`; `None` once passed.
fn resets_in(milliseconds: i64) -> Option<String> {
    if milliseconds <= 0 {
        return None;
    }
    let minutes = (milliseconds + 59_999) / 60_000;
    Some(if minutes < 60 {
        format!("{minutes} min")
    } else if minutes < 48 * 60 {
        format!("{} h", (minutes + 59) / 60)
    } else {
        format!("{} d", (minutes + 1439) / 1440)
    })
}
