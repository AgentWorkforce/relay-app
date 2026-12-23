//! A messaging enrollment choice beside the independent upload policy.
use super::app::App;
use super::settings_organization::organization_toggle_row;
use super::settings_page::SettingRow;
use super::widgets::{settings_divider, settings_section};
use crate::models::{aside_open_row, ASIDE_OPEN_TITLE};
use agent_relay_node::relay::aside::Platform;
use agent_relay_node::relay::contract::agents::SettingsChange;
use gtk::prelude::*;
use gtk4 as gtk;

impl App {
    pub(in crate::ui) fn auto_connect_section(
        &self,
        column: &gtk::Box,
        follows_upload_policy: Option<bool>,
    ) {
        let (section, group) = settings_section("Relay messaging", None);
        let detail = match follows_upload_policy {
            Some(false) => "Let supported coding sessions connect automatically so other agents can message them. Upload policy separately controls history sharing. Existing connections stay as they are.",
            Some(true) => "Currently only sessions included by Upload policy connect automatically. Changing this setting makes automatic connections independent of Upload policy. Existing connections stay as they are.",
            None => "Let supported coding sessions connect automatically so other agents can message them. This core connects only sessions included by Upload policy. Existing connections stay as they are.",
        };
        let (active, pending, loaded) = self.with_state(|state| {
            (
                state
                    .settings
                    .as_ref()
                    .is_some_and(|settings| settings.auto_activate),
                state.setting_pending("auto_activate"),
                state.settings.is_some(),
            )
        });
        let (note, locked) = self.organization("auto_activate");
        let weak = self.downgrade();
        group.append(&organization_toggle_row(
            "Automatically connect sessions to Relay",
            detail,
            "network-transmit-receive-symbolic",
            active,
            pending,
            (note, locked || !loaded),
            move |enabled| {
                if let Some(app) = weak.upgrade() {
                    app.set_setting(
                        SettingsChange {
                            auto_activate: Some(enabled),
                            ..Default::default()
                        },
                        SettingRow::Pane,
                    );
                }
            },
        ));
        self.append_aside_open_row(&group);
        column.append(&section);
    }

    /// Whether a waiting message may open Aside on this computer. On Linux,
    /// where Aside has no browser, the row says so.
    fn append_aside_open_row(&self, group: &gtk::Box) {
        let unsupported = Platform::HERE.unsupported();
        let (row, pending) = self.with_state(|state| {
            (
                aside_open_row(state.settings.as_ref(), unsupported),
                state.setting_pending("aside_open_to_deliver"),
            )
        });
        let Some(row) = row else {
            return;
        };
        let weak = self.downgrade();
        settings_divider(group, 62);
        group.append(&organization_toggle_row(
            ASIDE_OPEN_TITLE,
            row.detail,
            "window-new-symbolic",
            row.on,
            pending,
            (None, row.unavailable),
            move |enabled| {
                if let Some(app) = weak.upgrade() {
                    app.set_setting(
                        SettingsChange {
                            aside_open_to_deliver: Some(enabled),
                            ..Default::default()
                        },
                        SettingRow::Pane,
                    );
                }
            },
        ));
    }
}
