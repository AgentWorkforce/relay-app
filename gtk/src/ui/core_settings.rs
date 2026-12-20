//! Reading and changing the core's settings, for every page that shows
//! them: Settings, and the Sessions page's setup cards; and the reads a
//! fresh connection makes.

use super::app::App;
use super::settings_page::SettingRow;
use super::state::{Page, State};
use agent_relay_node::relay::contract::agents::SettingsChange;
use agent_relay_node::relay::contract::{method, NoParams};
use gtk::glib;
use gtk4 as gtk;

impl App {
    /// Everything a fresh connection reads.
    pub(super) fn refresh_all(&self) {
        self.refresh_request_log();
        self.refresh_uploader(true);
        self.refresh_relay();
        self.load_settings();
        self.refresh_claude_delivery();
    }

    /// Each read reruns only itself when asked again mid-read; a rerun that
    /// asked for the other too would keep the two reading each other.
    pub fn load_settings(&self) {
        self.load_core_settings();
        self.load_login_item();
        self.load_coordination_advisories();
        self.load_openclaw_tools();
        self.load_skip_panel();
    }

    fn load_core_settings(&self) {
        self.once::<method::SettingsGet>(
            "settings",
            NoParams {},
            App::load_core_settings,
            |app, result| {
                if let Ok(settings) = result {
                    app.update_state(|state| state.settings_read(settings));
                    app.settings_changed();
                    if app.view() == Some(super::state::View::SignIn) {
                        app.draw_sign_in();
                    }
                }
            },
        );
    }

    fn load_login_item(&self) {
        self.once::<agent_relay_desktop_core::contract::method::LoginItemStatus>(
            "login_item",
            NoParams {},
            App::load_login_item,
            |app, result| {
                if let Ok(login_item) = result {
                    app.update_state(|state| state.login_item = Some(login_item.enabled));
                    app.reconcile_startup();
                    app.settings_changed();
                }
            },
        );
    }

    pub(super) fn settings_changed(&self) {
        if !self.with_state(|state| state.connected()) || self.inner.updating.get() {
            return;
        }
        match self.page() {
            Page::Settings(_) => self.render_settings(),
            _ => {}
        }
    }

    /// Changes the core's settings. The change shows at once, with a spinner
    /// beside its row until the core answers; a failure reverts it and shows
    /// under `row`.
    pub fn set_setting(&self, change: SettingsChange, row: SettingRow) {
        let auto_connect_changed = change.auto_activate.is_some();
        let submitted = SubmittedDrafts::of(self, &change);
        let token = self.update_state(|state| state.begin_setting(change.clone()));
        // The switch that asked is drawn again with its spinner once its
        // signal has run, not from inside it.
        glib::idle_add_local_once(self.on(|app| app.settings_changed()));
        self.call::<method::SettingsSet>(change, move |app, result| {
            let error = result.as_ref().err().map(|error| error.message.clone());
            app.update_state(|state| {
                state.finish_setting(token, result.as_ref().ok().cloned());
                submitted.settle(state, &error);
                show_setting_error(state, row, error.clone());
            });
            // Antigravity's hooks are also its provider row's state.
            if row == SettingRow::AntigravityDelivery && error.is_none() {
                app.refresh_tools();
            }
            // Choosing Auto-connect can end an upgrade's following of
            // Upload policy, which `uploader.status` reports.
            if auto_connect_changed && error.is_none() {
                app.refresh_uploader(false);
            }
            app.settings_changed();
        });
    }
}

/// Shows a setting's failure under the row that changed it.
fn show_setting_error(state: &mut State, row: SettingRow, error: Option<String>) {
    match row {
        SettingRow::DirectDelivery => state.inbound_error = error,
        SettingRow::GrokLeader => state.grok_leader_error = error,
        SettingRow::OpenCodePlugin => state.opencode_plugin_error = error,
        SettingRow::OpenClaw => state.openclaw.error = error,
        SettingRow::TrustedSenders => state.trusted_senders_error = error,
        SettingRow::Hermes => state.hermes_error = error,
        SettingRow::DevinDelivery => state.hook_errors.devin = error,
        SettingRow::CommandCodeDelivery => state.hook_errors.command_code = error,
        SettingRow::CursorDelivery => state.hook_errors.cursor = error,
        SettingRow::AntigravityDelivery => state.hook_errors.antigravity = error,
        SettingRow::ClaudeFolders => state.claude_folders_error = error,
        SettingRow::ClaudeSessionHook => state.hook_errors.claude_session = error,
        SettingRow::CodexHook => state.hook_errors.codex = error,
        SettingRow::QuestionEscalation => state.hook_errors.question_escalation = error,
        SettingRow::Pane if error.is_some() => state.settings_error = error,
        // A row's own setting reports under it; its success says nothing
        // about an earlier error of another setting.
        SettingRow::Pane => state.settings_error = None,
    }
}

/// The drafts a save sends: a reply clears only those, never an edit made
/// while the save was on its way.
struct SubmittedDrafts {
    senders: Option<Option<String>>,
    cap: Option<Option<String>>,
    name: Option<Option<String>>,
}

impl SubmittedDrafts {
    fn of(app: &App, change: &SettingsChange) -> Self {
        Self {
            senders: change
                .trusted_relay_senders
                .as_ref()
                .map(|_| app.with_state(|state| state.trusted_senders_draft.clone())),
            cap: change
                .spawn_max_agents
                .is_some()
                .then(|| app.with_state(|state| state.spawn_cap.draft.clone())),
            name: change
                .spawn_node_name
                .is_some()
                .then(|| app.with_state(|state| state.spawn_node_name.draft.clone())),
        }
    }

    fn settle(&self, state: &mut State, error: &Option<String>) {
        if let Some(submitted) = &self.name {
            state.spawn_node_name.saving = false;
            state.spawn_node_name.error = error.clone();
            if error.is_some() || *submitted == state.spawn_node_name.draft {
                state.spawn_node_name.draft = None;
            }
        }
        if let Some(submitted) = &self.cap {
            state.spawn_cap.saving = false;
            if *submitted == state.spawn_cap.draft {
                state.spawn_cap.draft = None;
            }
        }
        if let Some(submitted) = &self.senders {
            if error.is_none() && *submitted == state.trusted_senders_draft {
                state.trusted_senders_draft = None;
            }
        }
    }
}
