//! Drawing Home's conversation, and Skip's switch in Settings › Messages.

use super::{busy, heading, suggestion, turn_row, MARK_ICON};
use crate::models::{
    skip_visible_text, SkipPageThread, HOME_OFF, HOME_SUGGESTIONS, HOME_SUGGESTIONS_TITLE,
    SKIP_CALL, SKIP_ENVIRONMENT_OFF, SKIP_ENVIRONMENT_ON, SKIP_SETTING_DETAIL, SKIP_SETTING_TITLE,
    SKIP_THINKING,
};
use crate::ui::app::App;
use crate::ui::settings_page::{switch_accessory, toggle_switch};
use crate::ui::widgets::{self, clear, settings_divider, settings_row, text, vbox, LabelStyle};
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
        let (enabled, thread, off, can_turn_on) = self.with_state(|state| {
            let skip = &state.skip;
            let thread = skip.thread().filter(|_| skip.enabled()).cloned();
            let by_environment = skip.state.as_ref().is_some_and(|loaded| loaded.enabled_by_environment);
            (
                skip.enabled(),
                thread,
                skip.error.clone().unwrap_or_else(|| HOME_OFF.to_string()),
                !skip.setting_pending && !by_environment,
            )
        });
        let asking = thread.as_ref().is_some_and(|thread| thread.asking);
        panel
            .heading
            .set_visible(thread.as_ref().is_none_or(|thread| thread.turns.is_empty()));
        panel.entry.set_sensitive(enabled);
        panel.scope.set_visible(enabled);
        panel.off.set_visible(!enabled);
        panel.off_text.set_text(&off);
        panel.turn_on.set_sensitive(can_turn_on);
        // This app has no voice connection: the button says why, from the core.
        let reason = self.with_state(|state| state.skip.voice.as_ref().and_then(|v| v.reason.clone()));
        let words = reason.as_deref().unwrap_or(SKIP_CALL);
        panel.call.set_tooltip_text(Some(words));
        widgets::name(&panel.call, words);
        self.render_skip_composer();
        let signature = format!("{enabled}|{thread:?}");
        if *panel.drawn.borrow() == signature {
            return;
        }
        *panel.drawn.borrow_mut() = signature;
        clear(&panel.content);
        self.render_skip_thread(&panel.content, thread.as_ref());
        clear(&panel.suggestions);
        if enabled && !asking {
            let shown: Vec<String> = match &thread {
                Some(thread) if !(thread.suggestions.is_empty() && thread.turns.is_empty()) => {
                    thread.suggestions.clone()
                }
                _ => HOME_SUGGESTIONS.iter().map(|question| question.to_string()).collect(),
            };
            if !shown.is_empty() {
                panel.suggestions.append(&heading(HOME_SUGGESTIONS_TITLE));
                for question in &shown {
                    panel.suggestions.append(&suggestion(self, question));
                }
            }
        }
    }

    /// Skip's summary of Home, the questions and answers, whether Skip is
    /// thinking, and what went wrong.
    fn render_skip_thread(&self, content: &gtk::Box, thread: Option<&SkipPageThread>) {
        let Some(thread) = thread else {
            return;
        };
        if let Some(summary) = &thread.summary {
            let card = vbox(8, &["skip-card"]);
            card.append(&crate::ui::transcript::markdown_box(&skip_visible_text(summary)));
            content.append(&card);
        }
        for turn in &thread.turns {
            content.append(&turn_row(turn));
        }
        if thread.asking {
            content.append(&busy(SKIP_THINKING));
        }
        if let Some(error) = &thread.error {
            content.append(&text(error, &["skip-small", "warn"]).wrapped().copyable());
        }
    }

    /// Ask is offered for a typed question while Skip is not answering.
    pub(super) fn render_skip_composer(&self) {
        let Some(shell) = self.shell() else {
            return;
        };
        let can = self.with_state(|state| {
            state.skip.enabled() && state.skip.page.is_some() && !state.skip.asking()
        })
            && !shell.skip.entry.text().trim().is_empty();
        shell.skip.send.set_sensitive(can);
    }

    // Settings › Messages.

    /// The switch that turns the panel on, once the core reports it.
    pub(in crate::ui) fn append_skip_panel_row(&self, group: &gtk::Box) {
        let Some((enabled, by_environment, pending, error)) = self.with_state(|state| {
            let skip = &state.skip;
            let loaded = skip.state.as_ref()?;
            Some((loaded.enabled, loaded.enabled_by_environment, skip.setting_pending, skip.error.clone()))
        }) else {
            return;
        };
        let notice: Vec<gtk::Widget> = if by_environment {
            let words = if enabled { SKIP_ENVIRONMENT_ON } else { SKIP_ENVIRONMENT_OFF };
            vec![text(words, &["secondary", "caption"]).wrapped().upcast()]
        } else {
            error
                .map(|error| widgets::notice(&error, widgets::Tone::Error))
                .into_iter()
                .collect()
        };
        let weak = self.downgrade();
        let switch = toggle_switch(SKIP_SETTING_TITLE, enabled, !pending && !by_environment, move |enabled| {
            if let Some(app) = weak.upgrade().filter(|app| !app.inner.updating.get()) {
                app.change_skip_panel(enabled);
            }
        });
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
        let started = self.update_state(|state| {
            if state.skip.setting_pending {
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
        self.call::<method::SkipPanelSetEnabled>(SkipEnabledParams { enabled }, move |app, result| {
            app.update_state(|state| {
                state.skip.setting_pending = false;
                match result {
                    Ok(saved) => state.skip.state = Some(saved),
                    Err(error) => state.skip.error = Some(error.message),
                }
            });
            app.settings_changed();
            app.skip_page_changed();
            if enabled {
                app.schedule_skip_summary();
            }
        });
    }
}
