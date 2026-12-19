//! Claude Code and Codex › Usage: each account's subscription usage
//! (`accounts.usage`), one row per account, read when the page first shows
//! and again on Refresh, as on the Mac.

use super::app::App;
use super::widgets::{
    self, button, hbox, settings_divider, settings_row, settings_section, text, LabelStyle,
};
use crate::models::{
    account_usage_line, claude_folder_display_path, ACCOUNT_USAGE_DETAIL, ACCOUNT_USAGE_READING,
    ACCOUNT_USAGE_REFRESH, ACCOUNT_USAGE_SECTION,
};
use agent_relay_desktop_core::contract::account::AccountsUsageParams;
use gtk::prelude::*;
use gtk4 as gtk;

impl App {
    /// The Usage section for `provider` (`claude`, `codex`). The first time
    /// it shows, it asks the core for every account's usage.
    pub(super) fn account_usage_section(&self, provider: &str) -> gtk::Box {
        let (usage, reading) =
            self.with_state(|state| (state.accounts_usage.clone(), state.accounts_usage_reading));
        if usage.is_none() && !reading {
            self.read_accounts_usage(false);
        }
        let (section, group) = settings_section(ACCOUNT_USAGE_SECTION, Some(ACCOUNT_USAGE_DETAIL));
        let home = std::env::var("HOME").unwrap_or_default();
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_millis() as i64);
        if usage.is_none() {
            let line = text(ACCOUNT_USAGE_READING, &["settings-row-detail"]).wrapped();
            widgets::pad(&line, 16, None, None);
            group.append(&line);
        }
        let accounts = usage
            .map(|usage| usage.accounts)
            .unwrap_or_default()
            .into_iter()
            .filter(|account| account.provider == provider);
        for (index, account) in accounts.enumerate() {
            if index > 0 {
                settings_divider(&group, 62);
            }
            let (row, _) = settings_row(
                &claude_folder_display_path(&account.path, &home),
                &account_usage_line(&account, now_ms),
                "power-profile-performance-symbolic",
                None,
                &[],
            );
            row.set_tooltip_text(Some(&account.path));
            group.append(&row);
        }
        settings_divider(&group, 62);
        let refresh = button(
            if reading {
                ACCOUNT_USAGE_READING
            } else {
                ACCOUNT_USAGE_REFRESH
            },
            &[],
            self.on(|app| app.read_accounts_usage(true)),
        );
        refresh.set_sensitive(!reading);
        let footer = hbox(8, &[]);
        footer.append(&refresh);
        footer.set_halign(gtk::Align::End);
        widgets::pad(&footer, 10, Some(16), None);
        group.append(&footer);
        section
    }

    /// `accounts.usage`; `refresh` asks for a new reading.
    pub fn read_accounts_usage(&self, refresh: bool) {
        self.update_state(|state| state.accounts_usage_reading = true);
        self.call::<agent_relay_desktop_core::contract::method::AccountsUsageRead>(
            AccountsUsageParams { refresh },
            |app, result| {
                app.update_state(|state| {
                    state.accounts_usage_reading = false;
                    if let Ok(usage) = result {
                        state.accounts_usage = Some(usage);
                    }
                });
                app.render_settings();
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use crate::models::*;
    use agent_relay_desktop_core::contract::account::{
        AccountUsage, AccountUsageState, AccountUsageWindow,
    };

    const NOW: i64 = 1_800_000_000_000;

    fn account(state: AccountUsageState) -> AccountUsage {
        AccountUsage {
            provider: "claude".into(),
            path: "/p".into(),
            state,
            plan: None,
            windows: Vec::new(),
        }
    }

    #[test]
    fn a_read_account_shows_its_plan_and_each_window_as_on_the_mac() {
        let window = |window: &str, used: f64, resets: Option<i64>| AccountUsageWindow {
            window: window.into(),
            used_percent: used,
            resets_at_ms: resets,
            window_minutes: None,
        };
        let read = AccountUsage {
            plan: Some("max".into()),
            windows: vec![
                window("five_hour", 34.4, Some(NOW + 3 * 3_600_000)),
                window("weekly", 12.0, Some(NOW + 5 * 86_400_000)),
                window("weekly_opus", 99.6, Some(NOW - 1)),
            ],
            ..account(AccountUsageState::Read)
        };
        assert_eq!(
            account_usage_line(&read, NOW),
            "Max · 5-hour 34%, resets in 3 h · Weekly 12%, resets in 5 d · Weekly Opus 100%"
        );
        assert_eq!(
            account_usage_window(&window("limit", 5.0, Some(NOW + 12 * 60_000)), NOW),
            "Limit 5%, resets in 12 min"
        );
        assert_eq!(account_usage_window_name("90_minutes"), "90-minute");
    }

    #[test]
    fn other_states_are_worded_as_on_the_mac() {
        assert_eq!(ACCOUNT_USAGE_SECTION, "Usage");
        assert_eq!(
            ACCOUNT_USAGE_DETAIL,
            "How much of each account's plan is used, read with that account's own sign-in."
        );
        assert_eq!(
            account_usage_line(&account(AccountUsageState::SignedOut), NOW),
            "Not signed in"
        );
        assert_eq!(
            account_usage_line(&account(AccountUsageState::NeedsKeychainAccess), NOW),
            "Turn on Claude Code cloud sessions under Sharing to let Agent Relay read this account's usage with its sign-in in your Keychain"
        );
        assert_eq!(
            account_usage_line(&account(AccountUsageState::Unavailable), NOW),
            "Usage could not be read"
        );
    }
}
