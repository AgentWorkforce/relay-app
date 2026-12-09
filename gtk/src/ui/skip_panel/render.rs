//! Drawing Home's conversation with Skip, and Skip's switch in Settings ›
//! Messages.

use super::{busy, turn_row, MARK_ICON};
use crate::models::{
    SKIP_ENVIRONMENT_OFF, SKIP_ENVIRONMENT_ON, SKIP_SETTING_DETAIL, SKIP_SETTING_TITLE,
};
use crate::ui::app::App;
use crate::ui::settings_page::{switch_accessory, toggle_switch};
use crate::ui::widgets::{self, clear, hbox, settings_divider, settings_row, text, LabelStyle};
use agent_relay_desktop_core::contract::method;
use agent_relay_desktop_core::contract::skip_panel::SkipEnabledParams;
use gtk::{glib, prelude::*};
use gtk4 as gtk;

impl App {
    /// Draws Home's conversation from what was last read, for whoever is
    /// signed in now.
    pub(in crate::ui) fn render_skip_panel(&self) {
        let Some(shell) = self.shell() else {
            return;
        };
        self.follow_skip_identity();
        let panel = &shell.skip;
        let enabled = self.skip_enabled();
        panel.root.set_visible(enabled);
        panel.entry.set_sensitive(enabled);
        panel.scope.set_visible(enabled);
        let provider = self.with_state(|state| {
            state
                .skip
                .state
                .as_ref()
                .and_then(|state| state.provider.clone())
        });
        let name = if provider.as_deref() == Some("claude") {
            "Claude"
        } else {
            "Codex"
        };
        panel
            .scope
            .set_text(&format!("Using {name} on this computer"));
        panel.call.set_tooltip_text(Some(
            "On-device speech recognition and synthesis are not implemented in this app on Linux or Windows. Local text assistance remains available.",
        ));
        widgets::name(&panel.call, "Voice conversation unavailable");
        self.render_skip_composer();
        let (thread, partial) =
            self.with_state(|state| (state.skip.thread().cloned(), state.skip.partial.clone()));
        let signature = format!("{enabled}|{thread:?}|{partial}");
        if *panel.drawn.borrow() == signature {
            return;
        }
        *panel.drawn.borrow_mut() = signature;
        clear(&panel.content);
        clear(&panel.suggestions);
        panel.suggestions.set_visible(false);
        panel.content.set_visible(
            enabled
                && thread.as_ref().is_some_and(|thread| {
                    !thread.turns.is_empty() || thread.asking || thread.error.is_some()
                }),
        );
        if !enabled {
            return;
        }
        let turns = thread
            .as_ref()
            .map(|thread| thread.turns.as_slice())
            .unwrap_or_default();
        panel.heading.set_visible(turns.is_empty());
        for turn in turns {
            panel.content.append(&turn_row(turn));
        }
        if let Some(thread) = &thread {
            if thread.asking {
                if partial.is_empty() {
                    panel.content.append(&busy(&format!("{name} is thinking…")));
                } else {
                    panel
                        .content
                        .append(&super::super::transcript::markdown_box(&partial));
                }
            }
            if let Some(error) = &thread.error {
                panel
                    .content
                    .append(&text(error, &["skip-small", "warn"]).wrapped().copyable());
            }
        }
    }

    /// Send is offered for a typed message once the conversation has been
    /// read, while no send is on its way.
    pub(super) fn render_skip_composer(&self) {
        let Some(shell) = self.shell() else {
            return;
        };
        clear(&shell.skip.context_chips);
        let scopes = shell.skip.scopes.borrow().clone();
        shell.skip.context_chips.set_visible(!scopes.is_empty());
        for scope in scopes {
            let chip = hbox(6, &[]);
            chip.add_css_class("orchestrator-chip");
            chip.append(&text(&scope.title, &["caption"]));
            let app = self.clone();
            let reference = scope.reference;
            chip.append(&widgets::button("×", &["flat"], move || {
                if let Some(shell) = app.shell() {
                    shell
                        .skip
                        .scopes
                        .borrow_mut()
                        .retain(|scope| scope.reference != reference);
                }
                app.render_skip_composer();
            }));
            shell.skip.context_chips.append(&chip);
        }
        let can = self.skip_enabled()
            && !self.with_state(|state| state.skip.asking())
            && !shell.skip.entry.text().trim().is_empty();
        shell.skip.send.set_sensitive(can);
    }

    // Settings › Messages.

    /// The switch that turns the panel on, once the core reports it.
    pub(in crate::ui) fn append_skip_panel_row(&self, group: &gtk::Box) {
        let Some((enabled, by_environment, pending, error)) = self.with_state(|state| {
            let skip = &state.skip;
            if !skip.available() {
                return None;
            }
            let loaded = skip.state.as_ref()?;
            Some((
                loaded.enabled,
                loaded.enabled_by_environment,
                skip.setting_pending,
                skip.error.clone(),
            ))
        }) else {
            return;
        };
        let notice: Vec<gtk::Widget> = if by_environment {
            let words = if enabled {
                SKIP_ENVIRONMENT_ON
            } else {
                SKIP_ENVIRONMENT_OFF
            };
            vec![text(words, &["secondary", "caption"]).wrapped().upcast()]
        } else {
            error
                .map(|error| widgets::notice(&error, widgets::Tone::Error))
                .into_iter()
                .collect()
        };
        let weak = self.downgrade();
        let switch = toggle_switch(
            SKIP_SETTING_TITLE,
            enabled,
            !pending && !by_environment,
            move |enabled| {
                if let Some(app) = weak.upgrade().filter(|app| !app.inner.updating.get()) {
                    app.change_skip_panel(enabled);
                }
            },
        );
        settings_divider(group, 62);
        group.append(
            &settings_row(
                SKIP_SETTING_TITLE,
                SKIP_SETTING_DETAIL,
                MARK_ICON,
                Some(&switch_accessory(&switch, pending)),
                &notice,
            )
            .0,
        );
    }

    pub(super) fn change_skip_panel(&self, enabled: bool) {
        let owner = self.follow_skip_identity();
        let generation = self.with_state(|state| state.generation);
        let started = self.update_state(|state| {
            if !state.skip.available() || state.skip.setting_pending {
                return false;
            }
            state.skip.setting_pending = true;
            state.skip.error = None;
            true
        });
        if !started {
            return;
        }
        glib::idle_add_local_once(self.on(|app| app.settings_changed()));
        self.call::<method::SkipPanelSetEnabled>(
            SkipEnabledParams { enabled },
            move |app, result| {
                if app.projects_identity() != owner
                    || app.with_state(|state| state.generation) != generation
                {
                    return;
                }
                app.update_state(|state| {
                    state.skip.setting_pending = false;
                    match result {
                        Ok(saved) => state.skip.state = Some(saved),
                        Err(error) => state.skip.error = Some(error.message),
                    }
                });
                app.settings_changed();
                app.render_skip_panel();
                if !app.skip_enabled() {
                    app.cancel_local_assistant(true);
                }
                app.render_sidebar();
                app.render_agent_chats();
                app.render_chat();
                if !app.skip_enabled() && app.page() == crate::ui::state::Page::Home {
                    app.go(crate::ui::state::Page::Sessions);
                }
            },
        );
    }
}
