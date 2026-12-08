//! Drawing Home's conversation with Skip, and Skip's switch in Settings ›
//! Messages. A beta build draws the direct messages, a stable build the
//! questions and answers about Home (`docs/beta-features.md`).

use super::{busy, heading, line_row, suggestion, turn_row, SkipPanel, MARK_ICON};
use crate::beta_features;
use crate::models::{
    skip_visible_text, SkipPageThread, HOME_AWAITING_REPLY, HOME_LOADING, HOME_OFF,
    HOME_SUGGESTIONS, HOME_SUGGESTIONS_TITLE, HOME_TRY_AGAIN, SKIP_CALL, SKIP_ENVIRONMENT_OFF,
    SKIP_ENVIRONMENT_ON, SKIP_SETTING_DETAIL, SKIP_SETTING_DETAIL_STABLE, SKIP_SETTING_TITLE,
    SKIP_THINKING,
};
use crate::ui::app::App;
use crate::ui::settings_page::{switch_accessory, toggle_switch};
use crate::ui::widgets::{
    self, clear, hbox, settings_divider, settings_row, text, vbox, LabelStyle,
};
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
        let (enabled, off, can_turn_on) = self.with_state(|state| {
            let skip = &state.skip;
            let by_environment = skip.state.as_ref().is_some_and(|loaded| loaded.enabled_by_environment);
            (
                skip.enabled(),
                skip.error.clone().unwrap_or_else(|| HOME_OFF.to_string()),
                !skip.setting_pending && !by_environment,
            )
        });
        panel.entry.set_sensitive(enabled);
        panel.scope.set_visible(enabled);
        panel.off.set_visible(!enabled);
        panel.off_text.set_text(&off);
        panel.turn_on.set_sensitive(can_turn_on);
        // This app has no voice connection: the button says why, from the core.
        if let Some(call) = &panel.call {
            let reason = self.with_state(|state| state.skip.voice.as_ref().and_then(|v| v.reason.clone()));
            let words = reason.as_deref().unwrap_or(SKIP_CALL);
            call.set_tooltip_text(Some(words));
            widgets::name(call, words);
        }
        self.render_skip_composer();
        if beta_features::enabled() {
            self.render_skip_direct(panel, enabled);
        } else {
            self.render_skip_page(panel, enabled);
        }
    }

    /// The direct messages with Skip, in a beta build.
    fn render_skip_direct(&self, panel: &SkipPanel, enabled: bool) {
        let direct = self.with_state(|state| state.skip_direct.clone());
        let lines = if enabled { direct.lines() } else { Vec::new() };
        panel.heading.set_visible(lines.is_empty());
        let signature = format!(
            "{enabled}|{lines:?}|{:?}|{:?}|{}|{}",
            direct.read_error,
            direct.send_error,
            direct.messages.is_some(),
            direct.awaiting_reply() && !direct.sending()
        );
        if *panel.drawn.borrow() == signature {
            return;
        }
        *panel.drawn.borrow_mut() = signature;
        let content = &panel.content;
        clear(content);
        clear(&panel.suggestions);
        if !enabled {
            return;
        }
        for line in &lines {
            content.append(&line_row(self, line));
        }
        if direct.messages.is_none() && direct.read_error.is_none() {
            content.append(&busy(HOME_LOADING));
        } else if direct.awaiting_reply() && !direct.sending() {
            content.append(&text(HOME_AWAITING_REPLY, &["skip-small", "secondary"]).wrapped());
        }
        if let Some(error) = &direct.read_error {
            let row = hbox(10, &[]);
            row.append(&text(error, &["skip-small", "warn"]).wrapped().copyable());
            row.append(&widgets::button(HOME_TRY_AGAIN, &["flat"], {
                let again = self.on(App::read_skip_direct);
                move || again()
            }));
            content.append(&row);
        }
        if let Some(error) = &direct.send_error {
            content.append(&text(error, &["skip-small", "warn"]).wrapped().copyable());
        }
        // Questions to start with, before the conversation has any.
        if direct.messages.as_ref().is_some_and(Vec::is_empty) && direct.outgoing.is_empty() {
            panel.suggestions.append(&heading(HOME_SUGGESTIONS_TITLE));
            for question in HOME_SUGGESTIONS {
                panel.suggestions.append(&suggestion(self, question));
            }
        }
    }

    /// Skip's summary of Home and the questions and answers about it, in a
    /// stable build, with Skip's suggestions under them.
    fn render_skip_page(&self, panel: &SkipPanel, enabled: bool) {
        let thread = self.with_state(|state| {
            let skip = &state.skip;
            skip.thread().filter(|_| skip.enabled()).cloned()
        });
        let asking = thread.as_ref().is_some_and(|thread| thread.asking);
        panel
            .heading
            .set_visible(thread.as_ref().is_none_or(|thread| thread.turns.is_empty()));
        let signature = format!("{enabled}|{thread:?}");
        if *panel.drawn.borrow() == signature {
            return;
        }
        *panel.drawn.borrow_mut() = signature;
        clear(&panel.content);
        if let Some(thread) = &thread {
            render_skip_thread(&panel.content, thread);
        }
        clear(&panel.suggestions);
        if !enabled || asking {
            return;
        }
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

    /// Send is offered for a typed message once the conversation has been
    /// read, while no send is on its way; in a stable build, while Skip is
    /// not answering about Home.
    pub(super) fn render_skip_composer(&self) {
        let Some(shell) = self.shell() else {
            return;
        };
        let can = self.with_state(|state| {
            let ready = if beta_features::enabled() {
                state.skip_direct.messages.is_some() && !state.skip_direct.sending()
            } else {
                state.skip.page.is_some() && !state.skip.asking()
            };
            state.skip.enabled() && ready
        }) && !shell.skip.entry.text().trim().is_empty();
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
                if beta_features::enabled() { SKIP_SETTING_DETAIL } else { SKIP_SETTING_DETAIL_STABLE },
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
            app.skip_switched(enabled);
        });
    }
}

/// Skip's summary of Home, the questions and answers, whether Skip is
/// thinking, and what went wrong.
fn render_skip_thread(content: &gtk::Box, thread: &SkipPageThread) {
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
