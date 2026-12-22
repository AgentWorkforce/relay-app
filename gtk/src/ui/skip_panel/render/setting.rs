//! Skip's switch in Settings › Messages.

use super::super::MARK_ICON;
use crate::models::{SKIP_ENVIRONMENT_OFF, SKIP_ENVIRONMENT_ON, SKIP_SETTING_DETAIL, SKIP_SETTING_TITLE};
use crate::ui::app::App;
use crate::ui::settings_page::{switch_accessory, toggle_switch};
use crate::ui::widgets::{self, settings_divider, settings_row, text, LabelStyle};
use agent_relay_desktop_core::contract::method;
use agent_relay_desktop_core::contract::skip_panel::SkipEnabledParams;
use gtk::{glib, prelude::*};
use gtk4 as gtk;

impl App {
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

    fn change_skip_panel(&self, enabled: bool) {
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
