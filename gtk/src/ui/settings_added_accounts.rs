//! A Claude Code folder or Codex home added in Settings (`claude_account.add`,
//! `codex_account.add`) is awaited until the core lists it. The core finds
//! such a folder on its own, without saying its settings changed, so the
//! app reads them now and every few seconds until it shows, for up to ten
//! minutes, and again when the window comes to the front on Settings. As on
//! the Mac (`AppModel.awaitAddedAccount`).

use super::app::App;
use super::state::Page;
use crate::models::{added_account_listed, ADDED_ACCOUNT_LIMIT, ADDED_ACCOUNT_POLL};
use gtk::glib;
use gtk::prelude::*;
use gtk4 as gtk;
use std::time::Instant;

/// The accounts added here and the reading that awaits them.
#[derive(Default)]
pub struct AddedAccountsView {
    /// Paths the core does not list yet.
    pub awaited: Vec<String>,
    /// Every account added here, with when it was asked for.
    added: Vec<(String, Instant)>,
    /// When the current reading began; `None` while none runs.
    watching: Option<Instant>,
}

impl AddedAccountsView {
    /// Whether an account was added within the reading's limit.
    fn added_lately(&self) -> bool {
        self.added
            .iter()
            .any(|(_, at)| at.elapsed() < ADDED_ACCOUNT_LIMIT)
    }
}

impl App {
    /// `path` was just added: read settings now and every few seconds until
    /// the core lists it.
    pub(super) fn await_added_account(&self, path: &str) {
        let start = self.update_state(|state| {
            let view = &mut state.added_accounts;
            if !view.awaited.iter().any(|awaited| awaited == path) {
                view.awaited.push(path.to_string());
            }
            view.added.push((path.to_string(), Instant::now()));
            // A new add restarts the limit; a reading already running
            // keeps its timer.
            view.watching.replace(Instant::now()).is_none()
        });
        self.load_core_settings();
        if start {
            let weak = self.downgrade();
            glib::timeout_add_local(ADDED_ACCOUNT_POLL, move || {
                let Some(app) = weak.upgrade() else {
                    return glib::ControlFlow::Break;
                };
                let keep = app.update_state(|state| {
                    let view = &mut state.added_accounts;
                    let keep = !view.awaited.is_empty()
                        && view
                            .watching
                            .is_some_and(|began| began.elapsed() < ADDED_ACCOUNT_LIMIT);
                    if !keep {
                        view.watching = None;
                    }
                    keep
                });
                if !keep {
                    return glib::ControlFlow::Break;
                }
                app.load_core_settings();
                glib::ControlFlow::Continue
            });
        }
    }

    /// The settings were read: an awaited account they now list is no
    /// longer awaited, and every account's usage and email are read again.
    pub(super) fn note_listed_accounts(&self) {
        let appeared = self.update_state(|state| {
            let settings = state.settings.clone();
            let view = &mut state.added_accounts;
            let before = view.awaited.len();
            view.awaited
                .retain(|path| !added_account_listed(path, settings.as_ref()));
            view.awaited.len() != before
        });
        if appeared {
            self.read_accounts_usage(true);
        }
    }

    /// The window came to the front, as after a sign-in in a terminal or
    /// the browser: Settings reads the core's settings again, and an
    /// account added lately has its usage and email read again.
    pub(in crate::ui) fn read_accounts_when_active(&self) {
        let refresh = self.on(|app| {
            if !matches!(app.page(), Page::Settings(_))
                || !app.with_state(|state| state.connected())
            {
                return;
            }
            app.load_core_settings();
            if app.with_state(|state| state.added_accounts.added_lately()) {
                app.read_accounts_usage(true);
            }
        });
        self.window().connect_is_active_notify(move |window| {
            if window.is_active() {
                refresh();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use crate::models::*;
    use agent_relay_desktop_core::contract::account::{AccountUsageState, AccountsUsage};
    use agent_relay_node::relay::contract::agents::SettingsValues;

    fn settings(json: serde_json::Value) -> SettingsValues {
        let mut values =
            serde_json::json!({"allow_self_registration": true, "auto_activate": false});
        values
            .as_object_mut()
            .unwrap()
            .extend(json.as_object().unwrap().clone());
        serde_json::from_value(values).unwrap()
    }

    #[test]
    fn the_sign_in_note_turns_into_added_once_the_core_lists_the_folder_as_on_the_mac() {
        let before = settings(serde_json::json!({"claude_config_dirs": [
            {"path": "/home/m/.claude", "origin": "default", "shared": true},
            {"path": "/home/m/.claude-test", "origin": "sibling", "shared": true},
        ]}));
        assert_eq!(
            claude_account_note("/home/m/.claude-2", Some(&before), "/home/m"),
            "Finish signing in to Claude Code in the window that opened. Agent Relay uses ~/.claude-2 for this account once you have signed in."
        );
        let after = settings(serde_json::json!({"claude_config_dirs": [
            {"path": "/home/m/.claude", "origin": "default", "shared": true},
            {"path": "/home/m/.claude-2/", "origin": "sibling", "shared": true},
        ]}));
        assert_eq!(
            claude_account_note("/home/m/.claude-2", Some(&after), "/home/m"),
            "Added ~/.claude-2 for this account."
        );
        assert!(!added_account_listed("/home/m/.claude-2", None));
        assert_eq!(ADDED_ACCOUNT_POLL.as_secs(), 3);
        assert_eq!(ADDED_ACCOUNT_LIMIT.as_secs(), 600);
    }

    #[test]
    fn a_codex_home_is_added_once_the_core_lists_it_as_on_the_mac() {
        let listed = settings(serde_json::json!({"codex_homes": [
            {"path": "/home/m/.codex-2", "origin": "sibling", "shared": true},
        ]}));
        assert_eq!(
            codex_account_note("/home/m/.codex-2", Some(&listed), "/home/m"),
            "Added ~/.codex-2 for this account."
        );
        assert_eq!(
            codex_account_note("/home/m/.codex-3", Some(&listed), "/home/m"),
            "Finish signing in to Codex in the window that opened. Agent Relay uses ~/.codex-3 for this account once you have signed in."
        );
    }

    #[test]
    fn an_account_is_titled_with_its_email_then_its_folder_as_on_the_mac() {
        assert_eq!(
            account_title("/home/m/.claude-2", Some("person@example.com"), "/home/m"),
            "person@example.com · ~/.claude-2"
        );
        assert_eq!(
            account_title("/home/m/.claude-2", None, "/home/m"),
            "~/.claude-2"
        );
        assert_eq!(
            account_title("/home/m/.claude-2", Some(" "), "/home/m"),
            "~/.claude-2"
        );
        let usage: AccountsUsage = serde_json::from_value(serde_json::json!({"accounts": [
            {"provider": "claude", "path": "/home/m/.claude-2/", "email": "person@example.com", "state": "read"},
            {"provider": "codex", "path": "/home/m/.codex", "state": "signed_out"},
        ]}))
        .unwrap();
        assert_eq!(usage.accounts[1].state, AccountUsageState::SignedOut);
        assert_eq!(usage.accounts[1].email, None);
        let emails = account_emails(Some(&usage));
        assert_eq!(emails.len(), 1);
        assert_eq!(
            emails.get("/home/m/.claude-2").map(String::as_str),
            Some("person@example.com")
        );
    }
}
