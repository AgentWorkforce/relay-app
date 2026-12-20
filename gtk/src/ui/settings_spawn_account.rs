//! Settings › Claude Code and Codex › Spawned agents: whether a spawn that
//! names no account starts on the shared, signed-in account with the most
//! usage left (`spawn_account_most_usage_<provider>`).

use super::app::App;
use super::settings_organization::organization_toggle_row;
use super::settings_page::SettingRow;
use crate::models::{
    spawn_most_usage, spawn_most_usage_change, spawn_most_usage_key, SPAWN_MOST_USAGE_DETAIL,
    SPAWN_MOST_USAGE_TITLE,
};
use agent_relay_node::relay::contract::agents::SettingsValues;
use gtk4 as gtk;

impl App {
    /// Whether spawns of `provider` that name no account start on the
    /// shared, signed-in account with the most usage left (the Mac's
    /// `SpawnMostUsageRow`).
    pub(in crate::ui) fn spawn_most_usage_row(
        &self,
        settings: Option<&SettingsValues>,
        provider: &str,
    ) -> gtk::Box {
        let weak = self.downgrade();
        let id = provider.to_string();
        let key = spawn_most_usage_key(provider).unwrap_or_default();
        organization_toggle_row(
            SPAWN_MOST_USAGE_TITLE,
            SPAWN_MOST_USAGE_DETAIL,
            "power-profile-performance-symbolic",
            spawn_most_usage(settings, provider).unwrap_or(true),
            self.with_state(|state| state.setting_pending(&key)),
            (None, false),
            move |enabled| {
                if let Some(app) = weak.upgrade().filter(|app| !app.inner.updating.get()) {
                    app.set_setting(spawn_most_usage_change(&id, enabled), SettingRow::Pane);
                }
            },
        )
    }
}
