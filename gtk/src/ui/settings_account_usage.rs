//! Claude Code and Codex › Usage: each account's subscription usage
//! (`accounts.usage`), one row per account, read once when a Usage section
//! first shows and again on Refresh. The read runs off the UI thread and its
//! answer refills only the Usage sections: no settings page is rebuilt.

use super::app::App;
use super::widgets::{
    self, button, hbox, settings_divider, settings_row, settings_section, text, vbox, LabelStyle,
};
use crate::models::{
    account_emails, account_title, account_usage_line, ACCOUNT_USAGE_DETAIL, ACCOUNT_USAGE_READING,
    ACCOUNT_USAGE_REFRESH, ACCOUNT_USAGE_SECTION, ACCOUNT_USAGE_UNAVAILABLE,
};
use agent_relay_desktop_core::contract::account::{AccountsUsage, AccountsUsageParams};
use agent_relay_desktop_core::contract::method::AccountsUsageRead;
use gtk::glib;
use gtk::prelude::*;
use gtk4 as gtk;

impl AccountUsageView {
    /// The last reading, for the rows that title an account with its email.
    pub fn usage(&self) -> Option<&AccountsUsage> {
        self.usage.as_ref()
    }
}

/// What the Usage sections show, and the sections themselves.
#[derive(Default)]
pub struct AccountUsageView {
    usage: Option<AccountsUsage>,
    /// The last read failed (an older core, say); Refresh asks again.
    failed: bool,
    reading: bool,
    /// A read was started this run: a section only asks the first time, so
    /// rebuilding a page never asks again.
    asked: bool,
    /// A read asked for while one ran, and whether it refreshes.
    wanted: Option<bool>,
    /// Each section's body, by provider, refilled when an answer arrives.
    bodies: Vec<(String, glib::WeakRef<gtk::Box>)>,
}

impl App {
    /// The Usage section for `provider` (`claude`, `codex`). The first one
    /// built asks the core for every account's usage; the answer fills this
    /// section in place, without rebuilding the page.
    pub(super) fn account_usage_section(&self, provider: &str) -> gtk::Box {
        let (section, group) = settings_section(ACCOUNT_USAGE_SECTION, Some(ACCOUNT_USAGE_DETAIL));
        let body = vbox(0, &[]);
        group.append(&body);
        let ask = self.update_state(|state| {
            let view = &mut state.accounts_usage;
            view.bodies.retain(|(_, body)| body.upgrade().is_some());
            view.bodies.push((provider.to_string(), body.downgrade()));
            !std::mem::replace(&mut view.asked, true)
        });
        self.fill_account_usage(provider, &body);
        if ask {
            self.read_accounts_usage(false);
        }
        section
    }

    /// `body`'s rows: each of `provider`'s accounts, or why there are none,
    /// and Refresh.
    fn fill_account_usage(&self, provider: &str, body: &gtk::Box) {
        widgets::clear(body);
        let (usage, failed, reading) = self.with_state(|state| {
            let view = &state.accounts_usage;
            (view.usage.clone(), view.failed, view.reading)
        });
        let home = std::env::var("HOME").unwrap_or_default();
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_millis() as i64);
        let status = match (&usage, failed) {
            (None, true) => Some(ACCOUNT_USAGE_UNAVAILABLE),
            (None, false) => Some(ACCOUNT_USAGE_READING),
            _ => None,
        };
        if let Some(status) = status {
            let line = text(status, &["settings-row-detail"]).wrapped();
            widgets::pad(&line, 16, None, None);
            body.append(&line);
        }
        let accounts = usage
            .map(|usage| usage.accounts)
            .unwrap_or_default()
            .into_iter()
            .filter(|account| account.provider == provider);
        for (index, account) in accounts.enumerate() {
            if index > 0 {
                settings_divider(body, 62);
            }
            let (row, _) = settings_row(
                &account_title(&account.path, account.email.as_deref(), &home),
                &account_usage_line(&account, now_ms),
                "power-profile-performance-symbolic",
                None,
                &[],
            );
            row.set_tooltip_text(Some(&account.path));
            body.append(&row);
        }
        settings_divider(body, 62);
        body.append(&self.account_usage_footer(reading));
    }

    fn account_usage_footer(&self, reading: bool) -> gtk::Box {
        let label = if reading {
            ACCOUNT_USAGE_READING
        } else {
            ACCOUNT_USAGE_REFRESH
        };
        let refresh = button(label, &[], self.on(|app| app.read_accounts_usage(true)));
        refresh.set_sensitive(!reading);
        let footer = hbox(8, &[]);
        footer.append(&refresh);
        footer.set_halign(gtk::Align::End);
        widgets::pad(&footer, 10, Some(16), None);
        footer
    }

    /// `accounts.usage`, off the UI thread (`refresh` asks for a new
    /// reading). Its answer refills only the Usage sections.
    pub fn read_accounts_usage(&self, refresh: bool) {
        let started = self.update_state(|state| {
            let view = &mut state.accounts_usage;
            if view.reading {
                // Asked again mid-read: read once more after, as the Mac does.
                view.wanted = Some(view.wanted.unwrap_or(false) || refresh);
            }
            !std::mem::replace(&mut view.reading, true)
        });
        if !started {
            return;
        }
        self.refill_account_usage();
        self.call::<AccountsUsageRead>(AccountsUsageParams { refresh }, |app, result| {
            let (emails_changed, again) = app.update_state(|state| {
                let before = account_emails(state.accounts_usage.usage.as_ref());
                let view = &mut state.accounts_usage;
                view.reading = false;
                view.failed = result.is_err();
                if let Ok(usage) = result {
                    view.usage = Some(usage);
                }
                let again = std::mem::take(&mut view.wanted);
                (account_emails(view.usage.as_ref()) != before, again)
            });
            app.refill_account_usage();
            // Sharing titles its folders with their emails.
            if emails_changed {
                app.settings_changed();
            }
            if let Some(refresh) = again {
                app.read_accounts_usage(refresh);
            }
        });
    }

    /// Refills every Usage section still shown.
    fn refill_account_usage(&self) {
        let bodies = self.update_state(|state| {
            let bodies = &mut state.accounts_usage.bodies;
            bodies.retain(|(_, body)| body.upgrade().is_some());
            bodies.clone()
        });
        for (provider, body) in bodies {
            if let Some(body) = body.upgrade() {
                self.fill_account_usage(&provider, &body);
            }
        }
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
            email: None,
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
