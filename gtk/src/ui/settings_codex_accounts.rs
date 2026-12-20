//! Codex › Accounts: another Codex account, in a `.codex-<n>` home of its
//! own with Codex's own sign-in (`codex_account.add`), as on the Mac.

use super::app::App;
use super::widgets::{
    self, button, hbox, notice, settings_divider, settings_row, settings_section, Tone,
};
use crate::models::{
    codex_account_note, CODEX_ACCOUNTS_DETAIL, CODEX_ACCOUNTS_SECTION, CODEX_ACCOUNTS_TITLE,
    CODEX_ACCOUNT_ADD, CODEX_ACCOUNT_ADD_HELP,
};
use agent_relay_node::relay::contract::NoParams;
use gtk::prelude::*;
use gtk4 as gtk;

impl App {
    /// The Accounts section of Settings › Codex: **Add Codex Account…**,
    /// with what it last opened or why it failed underneath.
    pub(super) fn codex_accounts_section(&self) -> gtk::Box {
        let home = std::env::var("HOME").unwrap_or_default();
        let (note, error) = self.with_state(|state| {
            (
                state
                    .codex_account_added
                    .as_deref()
                    .map(|path| codex_account_note(path, state.settings.as_ref(), &home)),
                state.codex_account_error.clone(),
            )
        });
        let (section, group) = settings_section(CODEX_ACCOUNTS_SECTION, None);
        let add = button(
            CODEX_ACCOUNT_ADD,
            &[],
            self.on(|app| app.add_codex_account()),
        );
        add.set_tooltip_text(Some(CODEX_ACCOUNT_ADD_HELP));
        add.set_valign(gtk::Align::Start);
        group.append(
            &settings_row(
                CODEX_ACCOUNTS_TITLE,
                CODEX_ACCOUNTS_DETAIL,
                "system-users-symbolic",
                Some(add.upcast_ref()),
                &[],
            )
            .0,
        );
        for (line, tone) in [(note, Tone::Neutral), (error, Tone::Error)] {
            if let Some(line) = line {
                settings_divider(&group, 62);
                let footer = hbox(8, &[]);
                widgets::pad(&footer, 12, Some(16), None);
                footer.append(&notice(&line, tone));
                group.append(&footer);
            }
        }
        section
    }

    /// Adds another Codex account (`codex_account.add`): opens Codex's
    /// sign-in for a new `.codex-<n>` home. A refusal, Linux's "run this"
    /// included, shows under the section as the core worded it.
    pub fn add_codex_account(&self) {
        self.call::<agent_relay_desktop_core::contract::method::CodexAccountAdd>(
            NoParams {},
            |app, result| {
                let added = result.as_ref().ok().map(|added| added.path.clone());
                app.update_state(|state| match result {
                    Ok(added) => {
                        state.codex_account_error = None;
                        state.codex_account_added = Some(added.path);
                    }
                    Err(error) => {
                        state.codex_account_added = None;
                        state.codex_account_error = Some(error.message);
                    }
                });
                app.render_settings();
                if let Some(path) = added {
                    app.await_added_account(&path);
                }
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use crate::models::*;

    #[test]
    fn adding_a_codex_account_is_worded_as_on_the_mac() {
        assert_eq!(CODEX_ACCOUNTS_SECTION, "Accounts");
        assert_eq!(CODEX_ACCOUNTS_TITLE, "Codex accounts");
        assert_eq!(
            CODEX_ACCOUNTS_DETAIL,
            "Sign in to another Codex account. Agent Relay makes a Codex home for it (CODEX_HOME), shares your AGENTS.md, prompts and skills with it and starts it with your config.toml. Each account keeps its own login."
        );
        assert_eq!(CODEX_ACCOUNT_ADD, "Add Codex Account…");
        assert_eq!(
            CODEX_ACCOUNT_ADD_HELP,
            "Sign in to another Codex account in a Codex home of its own"
        );
        assert_eq!(
            codex_account_sign_in_opened("/home/m/.codex-2", "/home/m"),
            "Finish signing in to Codex in the window that opened. Agent Relay uses ~/.codex-2 for this account once you have signed in."
        );
    }
}
