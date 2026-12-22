//! The Grok and OpenCode sessions rows: each needs a change to that tool's
//! own config before its sessions can be listed and messaged.

use super::SettingRow;
use crate::ui::app::App;
use crate::ui::desktop::Confirmation;
use crate::ui::widgets::{button, notice, settings_row, Tone};
use agent_relay_node::relay::contract::agents::SettingsChange;
use gtk::{glib, prelude::*};
use gtk4 as gtk;

impl App {
    /// Grok's `[cli] use_leader`. A plain Grok session opens no route in;
    /// one on the shared leader can be listed and messaged like a Claude
    /// Code or Codex session.
    pub(in crate::ui) fn grok_leader_row(&self) -> gtk::Box {
        let (enabled, error) = self.with_state(|state| {
            (
                state
                    .settings
                    .as_ref()
                    .and_then(|settings| settings.grok_leader)
                    == Some(true),
                state.grok_leader_error.clone(),
            )
        });
        let (detail, accessory) = if enabled {
            let off = button(
                "Turn Off",
                &[],
                self.on(|app| {
                    app.set_setting(
                        SettingsChange {
                            grok_leader: Some(false),
                            ..SettingsChange::default()
                        },
                        SettingRow::GrokLeader,
                    )
                }),
            );
            off.set_tooltip_text(Some("Set use_leader = false in your Grok config"));
            ("Grok runs its sessions on a shared leader: use_leader is true in your Grok config. Sessions you open in Grok appear here and can be messaged.", off)
        } else {
            ("A plain Grok session has no way in. Turn on leader mode so sessions you open in Grok appear here and can be messaged, the way Claude Code and Codex sessions are.",
             button("Turn On Leader Mode…", &[], self.on(App::confirm_grok_leader)))
        };
        let extra: Vec<gtk::Widget> = error
            .iter()
            .map(|error| notice(error, Tone::Error))
            .collect();
        settings_row(
            "Grok sessions",
            detail,
            if enabled {
                "emblem-ok-symbolic"
            } else {
                "network-transmit-receive-symbolic"
            },
            Some(accessory.upcast_ref()),
            &extra,
        )
        .0
    }

    /// Agent Relay's OpenCode plugin. A plain OpenCode session opens no
    /// port; with the plugin, each OpenCode window can be listed and
    /// messaged like a Claude Code or Codex session.
    pub(in crate::ui) fn opencode_plugin_row(&self) -> gtk::Box {
        let (enabled, error) = self.with_state(|state| {
            (
                state
                    .settings
                    .as_ref()
                    .and_then(|settings| settings.opencode_plugin)
                    == Some(true),
                state.opencode_plugin_error.clone(),
            )
        });
        let set = |enabled: bool| {
            self.on(move |app| {
                app.set_setting(
                    SettingsChange {
                        opencode_plugin: Some(enabled),
                        ..SettingsChange::default()
                    },
                    SettingRow::OpenCodePlugin,
                )
            })
        };
        let (detail, accessory) = if enabled {
            let off = button("Turn Off", &[], set(false));
            off.set_tooltip_text(Some("Remove Agent Relay's plugin from OpenCode"));
            ("Agent Relay's plugin is in ~/.config/opencode/plugins/agent-relay.js. OpenCode sessions you open appear here and can be messaged. Restart OpenCode windows that were open before it was on.", off)
        } else {
            let on = button("Turn On", &[], set(true));
            on.set_tooltip_text(Some("Add Agent Relay's plugin to OpenCode"));
            ("A plain OpenCode session has no way in. Turn this on to add Agent Relay's plugin, so sessions you open in OpenCode appear here and can be messaged, the way Claude Code and Codex sessions are.", on)
        };
        let extra: Vec<gtk::Widget> = error
            .iter()
            .map(|error| notice(error, Tone::Error))
            .collect();
        settings_row(
            "OpenCode sessions",
            detail,
            if enabled {
                "emblem-ok-symbolic"
            } else {
                "network-transmit-receive-symbolic"
            },
            Some(accessory.upcast_ref()),
            &extra,
        )
        .0
    }

    pub fn confirm_grok_leader(&self) {
        let answer = self.confirm(Confirmation::new(
            "Run Grok sessions on a shared leader?",
            "This sets use_leader = true under [cli] in ~/.grok/config.toml. Grok sessions you open afterwards run on a shared grok agent leader process, which stays running after you close Grok and is what Agent Relay delivers through. Sessions already open are not affected until you restart them. Grok refuses leader mode when a sandbox profile is on. Your current file is kept as config.toml.relay-desktop-backup.",
            "Turn on leader mode",
        ));
        let weak = self.downgrade();
        glib::spawn_future_local(async move {
            if let (true, Some(app)) = (answer.await, weak.upgrade()) {
                app.set_setting(
                    SettingsChange {
                        grok_leader: Some(true),
                        ..SettingsChange::default()
                    },
                    SettingRow::GrokLeader,
                );
            }
        });
    }
}
