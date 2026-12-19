//! Grok, Copilot CLI and Pi › Accounts: another account in a folder of its
//! own with the provider's own sign-in (`provider_account.add`), as on the
//! Mac.

use super::app::App;
use super::widgets::{
    self, button, hbox, notice, settings_divider, settings_row, settings_section, Tone,
};
use gtk::prelude::*;
use gtk4 as gtk;

impl App {
    /// The Accounts section of Settings › `id`: **Add <Provider> Account…**,
    /// with what it last opened or why it failed underneath.
    pub(super) fn provider_accounts_section(&self, id: &str) -> gtk::Box {
        use crate::models::{
            provider_account_add, provider_account_add_help, provider_account_detail,
            provider_account_title, PROVIDER_ACCOUNTS_SECTION,
        };
        let (note, error) = self.with_state(|state| {
            let mine = |line: &Option<(String, String)>| {
                line.as_ref()
                    .filter(|(provider, _)| provider == id)
                    .map(|(_, line)| line.clone())
            };
            (
                mine(&state.provider_account_note),
                mine(&state.provider_account_error),
            )
        });
        let (section, group) = settings_section(PROVIDER_ACCOUNTS_SECTION, None);
        let provider = id.to_string();
        let add = button(
            &provider_account_add(id),
            &[],
            self.on(move |app| app.add_provider_account(&provider)),
        );
        add.set_tooltip_text(Some(&provider_account_add_help(id)));
        add.set_valign(gtk::Align::Start);
        group.append(
            &settings_row(
                &provider_account_title(id),
                &provider_account_detail(id),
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

    /// Adds another account for `id` (`provider_account.add`). A refusal,
    /// Linux's "run this" included, shows under the section as the core
    /// worded it.
    pub fn add_provider_account(&self, id: &str) {
        use agent_relay_desktop_core::contract::account::ProviderAccountParams;
        let provider = id.to_string();
        self.call::<agent_relay_desktop_core::contract::method::ProviderAccountAdd>(
            ProviderAccountParams {
                provider: provider.clone(),
            },
            move |app, result| {
                app.update_state(|state| match result {
                    Ok(added) => {
                        state.provider_account_error = None;
                        state.provider_account_note = Some((
                            provider.clone(),
                            crate::models::provider_account_sign_in_opened(&provider, &added.run),
                        ));
                    }
                    Err(error) => {
                        state.provider_account_note = None;
                        state.provider_account_error = Some((provider.clone(), error.message));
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

    #[test]
    fn adding_a_provider_account_is_worded_as_on_the_mac() {
        assert!(provider_account_supported("grok"));
        assert!(provider_account_supported("copilot"));
        assert!(provider_account_supported("pi"));
        for id in [
            "cursor",
            "muse",
            "antigravity",
            "opencode",
            "devin",
            "droid",
        ] {
            assert!(!provider_account_supported(id), "{id}");
        }
        assert_eq!(PROVIDER_ACCOUNTS_SECTION, "Accounts");
        assert_eq!(provider_account_title("grok"), "Grok accounts");
        assert_eq!(
            provider_account_detail("grok"),
            "Sign in to another Grok account. Agent Relay makes a Grok folder for it (GROK_HOME) and shares your config.toml, AGENTS.md, hooks, plugins and skills with it. Each account keeps its own login."
        );
        assert_eq!(
            provider_account_detail("copilot"),
            "Sign in to another Copilot CLI account. Agent Relay makes a Copilot CLI folder for it (COPILOT_HOME) and shares your settings, MCP servers, instructions, hooks, skills, agents and extensions with it. Each account keeps its own login."
        );
        assert_eq!(
            provider_account_detail("pi"),
            "Sign in to another Pi account. Agent Relay makes a Pi folder for it (PI_CODING_AGENT_DIR) and shares your settings, AGENTS.md, MCP servers, extensions, skills, prompts and themes with it. Each account keeps its own login."
        );
        assert_eq!(provider_account_add("pi"), "Add Pi Account…");
        assert_eq!(
            provider_account_add_help("copilot"),
            "Sign in to another Copilot CLI account in a Copilot CLI folder of its own"
        );
        assert_eq!(
            provider_account_sign_in_opened("grok", "GROK_HOME=/home/m/.grok-2 grok"),
            "Finish signing in to Grok in the window that opened. Then run GROK_HOME=/home/m/.grok-2 grok to use this account."
        );
    }
}
