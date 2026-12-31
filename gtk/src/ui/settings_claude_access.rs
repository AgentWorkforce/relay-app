//! The existing Claude cloud opt-in, also shown directly in native Chat setup.
use super::app::App;
use super::widgets::{
    self, button, notice, settings_row, settings_section, text, LabelStyle, Tone,
};
use crate::models::{
    claude_chat_access_presentation, ClaudeChatAccessTone, claude_cloud_health_detail, claude_cloud_health_label,
    claude_code_sign_in_offered, CLAUDE_CHAT_ACCESS_ALLOW, CLAUDE_CHAT_ACCESS_CHECK,
    CLAUDE_CHAT_ACCESS_DETAIL, CLAUDE_CHAT_ACCESS_DISCOVERY, CLAUDE_CHAT_ACCESS_SHARING,
    CLAUDE_CHAT_ACCESS_SIGN_IN, CLAUDE_CHAT_ACCESS_SIGN_IN_HELP, CLAUDE_CHAT_ACCESS_TITLE,
    CLAUDE_CLOUD_SESSIONS_DETAIL, CLAUDE_CLOUD_SESSIONS_TITLE, CLAUDE_CODE_SIGN_IN,
    CLAUDE_CODE_SIGN_IN_HELP,
};
use agent_relay_desktop_core::contract::account::ClaudeCloudHealth;
use gtk::prelude::*;
use gtk4 as gtk;

pub(super) const CLAUDE_CLOUD_HEALTH_NAME: &str = "claude-cloud-health";
pub(super) const CLAUDE_CODE_SIGN_IN_NAME: &str = "claude-code-sign-in";
pub(super) const CLAUDE_CHAT_HEALTH_NAME: &str = "claude-chat-access-health";
pub(super) const CLAUDE_CHAT_SIGN_IN_NAME: &str = "claude-chat-access-sign-in";

pub(super) fn claude_cloud_health_line(
    cloud: bool,
    health: Option<&ClaudeCloudHealth>,
    chat: bool,
) -> String {
    if chat {
        let shown = claude_chat_access_presentation(cloud, health);
        format!("{} · {}", shown.status, shown.detail)
    } else {
        format!(
            "{} · {}",
            claude_cloud_health_label(health),
            claude_cloud_health_detail(health, &chrono::Local)
        )
    }
}

impl App {
    pub(in crate::ui) fn claude_chat_access_section(&self) -> gtk::Box {
        let (cloud, health, error) = self.with_state(|state| {
            (
                state
                    .settings
                    .as_ref()
                    .and_then(|settings| settings.claude_cloud_sessions),
                state
                    .status
                    .as_ref()
                    .and_then(|status| status.claude_cloud.clone()),
                state.claude_folders_error.clone(),
            )
        });
        let (section, group) = settings_section(CLAUDE_CHAT_ACCESS_TITLE, None);
        if let Some(cloud) = cloud {
            group.append(&self.claude_cloud_access_row(cloud, health.as_ref(), true));
            if let Some(preferences) = self.claude_chat_sharing_preferences() {
                group.append(&self.claude_chat_sharing_disclosure(&preferences));
            }
        } else {
            group
                .append(&text("Loading chat access settings…", &["settings-row-detail"]).wrapped());
            group.append(&button(
                "Try again",
                &[],
                self.on(|app| app.load_settings()),
            ));
        }
        if let Some(error) = error {
            group.append(&notice(&error, Tone::Warn));
        }
        section
    }

    fn claude_chat_sharing_disclosure(&self, preferences: &gtk::Box) -> gtk::Expander {
        const KEY: &str = "provider.claude-chat.sharing";
        let disclosure = gtk::Expander::new(Some(CLAUDE_CHAT_ACCESS_SHARING));
        disclosure.set_child(Some(preferences));
        widgets::pad(&disclosure, 12, Some(16), None);
        disclosure.set_expanded(self.with_state(|state| state.settings_details_open.contains(KEY)));
        let weak = self.downgrade();
        disclosure.connect_expanded_notify(move |disclosure| {
            if let Some(app) = weak.upgrade() {
                app.update_state(|state| {
                    if disclosure.is_expanded() {
                        state.settings_details_open.insert(KEY.into());
                    } else {
                        state.settings_details_open.remove(KEY);
                    }
                });
            }
        });
        disclosure
    }

    pub(super) fn claude_cloud_row(
        &self,
        cloud: bool,
        health: Option<&ClaudeCloudHealth>,
    ) -> gtk::Box {
        self.claude_cloud_access_row(cloud, health, false)
    }

    fn claude_cloud_switch(&self, cloud: bool, chat: bool) -> gtk::Switch {
        let switch = gtk::Switch::new();
        switch.set_active(cloud);
        switch.set_valign(gtk::Align::Center);
        widgets::name(
            &switch,
            if chat {
                CLAUDE_CHAT_ACCESS_ALLOW
            } else {
                CLAUDE_CLOUD_SESSIONS_TITLE
            },
        );
        let weak = self.downgrade();
        switch.connect_active_notify(move |switch| {
            if let Some(app) = weak.upgrade().filter(|app| !app.inner.updating.get()) {
                app.set_claude_cloud_sessions(switch.is_active());
            }
        });
        switch
    }

    fn claude_cloud_access_row(
        &self,
        cloud: bool,
        health: Option<&ClaudeCloudHealth>,
        chat: bool,
    ) -> gtk::Box {
        let switch = self.claude_cloud_switch(cloud, chat);
        let extra = self.claude_cloud_access_actions(cloud, health, chat);
        settings_row(
            if chat {
                CLAUDE_CHAT_ACCESS_ALLOW
            } else {
                CLAUDE_CLOUD_SESSIONS_TITLE
            },
            if chat {
                CLAUDE_CHAT_ACCESS_DETAIL
            } else {
                CLAUDE_CLOUD_SESSIONS_DETAIL
            },
            "weather-overcast-symbolic",
            Some(switch.upcast_ref()),
            &extra,
        )
        .0
    }

    fn claude_cloud_health_actions(
        &self,
        cloud: bool,
        health: Option<&ClaudeCloudHealth>,
        chat: bool,
    ) -> Vec<gtk::Widget> {
        let mut extra: Vec<gtk::Widget> = Vec::new();
        if !cloud && !chat {
            return extra;
        }
        let line = claude_cloud_health_line(cloud, health, chat);
        let tone = if chat {
            match claude_chat_access_presentation(cloud, health).tone {
                ClaudeChatAccessTone::Working => Tone::Ok,
                ClaudeChatAccessTone::Attention => Tone::Warn,
                ClaudeChatAccessTone::Neutral => Tone::Neutral,
            }
        } else { match (cloud, claude_cloud_health_label(health)) {
            (true, "Working") => Tone::Ok,
            (false, _) | (_, "Checking") => Tone::Neutral,
            _ => Tone::Warn,
        }};
        let shown = notice(&line, tone);
        shown.set_widget_name(if chat {
            CLAUDE_CHAT_HEALTH_NAME
        } else {
            CLAUDE_CLOUD_HEALTH_NAME
        });
        shown.set_tooltip_text(Some(&line));
        extra.push(shown.upcast());
        if cloud && claude_code_sign_in_offered(health) {
            let sign_in = button(
                if chat {
                    CLAUDE_CHAT_ACCESS_SIGN_IN
                } else {
                    CLAUDE_CODE_SIGN_IN
                },
                &[],
                self.on(|app| app.sign_in_to_claude_code()),
            );
            sign_in.set_widget_name(if chat {
                CLAUDE_CHAT_SIGN_IN_NAME
            } else {
                CLAUDE_CODE_SIGN_IN_NAME
            });
            sign_in.set_tooltip_text(Some(if chat {
                CLAUDE_CHAT_ACCESS_SIGN_IN_HELP
            } else {
                CLAUDE_CODE_SIGN_IN_HELP
            }));
            sign_in.set_halign(gtk::Align::Start);
            extra.push(sign_in.upcast());
        }
        extra
    }

    fn claude_cloud_access_actions(
        &self,
        cloud: bool,
        health: Option<&ClaudeCloudHealth>,
        chat: bool,
    ) -> Vec<gtk::Widget> {
        let mut extra = self.claude_cloud_health_actions(cloud, health, chat);
        if chat {
            // Off macOS the existing access-request hook is a no-op.
            if cloud && cfg!(target_os = "macos") {
                extra.push(
                    button(
                        CLAUDE_CHAT_ACCESS_CHECK,
                        &[],
                        self.on(|app| app.set_claude_cloud_sessions(true)),
                    )
                    .upcast(),
                );
            }
            extra.push(
                text(CLAUDE_CHAT_ACCESS_DISCOVERY, &["settings-row-detail"])
                    .wrapped()
                    .upcast(),
            );
        } else {
            let inboxes = button(
                "Claude Chat inboxes…",
                &[],
                self.on(|app| app.open_claude_inboxes()),
            );
            inboxes.set_halign(gtk::Align::Start);
            extra.push(inboxes.upcast());
        }
        extra
    }
}
