//! Setup routes for hosted apps and cloud providers, without local MCP installation.
use super::*;
use crate::models::CloudProviderSetup;
use agent_relay_desktop_core::contract::tool_integrations::ToolIntegration;
use agent_relay_desktop_core::mcp_settings::claude_plugin;
use crate::ui::widgets::{self, button, hbox, icon, settings_divider, settings_section, text, vbox, LabelStyle};
use gtk::prelude::*;
use gtk4 as gtk;

pub(super) fn is_external(id: &str) -> bool {
    matches!(
        id,
        "conductor" | "paseo" | "capy" | "grok-bot" | "dot" | "muse-assistant" | "replicas" | "claude-cloud" | "amp" | "factory"
    )
}

/// Amp and Factory use Cloud settings; their API keys are never stored here.
pub(super) const AMP_ACTION: &str = "Open Cloud connections";
/// Amp's connection is claimed only when Agent Relay Cloud reports it
/// configured; otherwise the status says how Amp connects.
pub(super) const AMP_CONNECTED: &str = "Connected in Agent Relay Cloud";
pub(super) const AMP_CONNECTS: &str = "Connects through Agent Relay Cloud";

/// The signed-in site's Cloud connections page, or the built-in site's.
pub(super) fn amp_connections(site: Option<&str>) -> Option<String> {
    agent_relay_desktop_core::mcp_settings::amp_connections_url(
        site.unwrap_or(agent_relay_node::relay::links::built_in_site_url()),
    )
}

/// The Claude plugin for the signed-in site, or the built-in site's. Unknown
/// sites get none rather than a guess.
pub(super) fn claude_chat_plugin(site: Option<&str>) -> Option<claude_plugin::ClaudeChatPlugin> {
    claude_plugin::claude_chat_plugin(site.unwrap_or(agent_relay_node::relay::links::built_in_site_url()))
}

/// Shown once Claude Desktop Chat is chosen and the account is signed in.
pub(super) fn claude_chat_handoff_shown(tool: &ToolIntegration) -> bool {
    tool.id == "claude-chat" && tool.supported && tool.selected && tool.state != "signed_out"
}

pub(super) fn agent_providers(id: &str) -> &'static [(&'static str, &'static str)] {
    match id {
        "paseo" => &[
            ("Codex settings", "codex"),
            ("Claude Code settings", "claude"),
            ("Grok settings", "grok"),
            ("Muse Code settings", "muse"),
        ],
        "claude-cloud" => &[("Claude Code settings", "claude")],
        "conductor" => &[
            ("Codex settings", "codex"),
            ("Claude Code settings", "claude"),
        ],
        _ => &[],
    }
}

impl App {
    pub(in crate::ui) fn external_provider_setup(&self, column: &gtk::Box, id: &str) {
        let providers = agent_providers(id);
        if providers.is_empty() {
            return;
        }
        let (section, group) = settings_section("Agent settings", None);
        for (index, &(label, target)) in providers.iter().enumerate() {
            if index > 0 {
                settings_divider(&group, 50);
            }
            let link = button(
                label,
                &["flat"],
                self.on(move |app| app.open_provider(target)),
            );
            let row = hbox(12, &[]);
            widgets::pad(&row, 6, Some(4), None);
            row.append(&widgets::agent_badge(target, 22));
            let title = text(label, &["settings-row-title"]);
            title.set_hexpand(true);
            title.set_halign(gtk::Align::Start);
            row.append(&title);
            row.append(&icon("go-next-symbolic", 14));
            link.set_child(Some(&row));
            group.append(&link);
        }
        column.append(&section);
    }

    pub(super) fn cloud_setup_skill_link(&self, id: &str) -> Option<gtk::Button> {
        let url = CloudProviderSetup::for_id(id)?.skill_url()?;
        Some(button("Read setup skill", &["flat"], self.on(move |app| {
            app.inner.desktop.open_uri(url);
        })))
    }

    pub(super) fn cloud_setup_snippet(&self, id: &str) -> Option<gtk::Box> {
        let setup = CloudProviderSetup::for_id(id)?;
        if !setup.copy_only() { return None; }
        let column = vbox(10, &[]);
        let block = vbox(0, &["transcript-code-block"]);
        block.append(&text(setup.prompt()?, &["mono"]).wrapped().copyable());
        column.append(&block);
        let actions = hbox(12, &[]);
        actions.append(&button("Open Muse", &["flat"], self.on(move |app| app.open_cloud_provider_app(setup))));
        if let Some(link) = self.cloud_setup_skill_link(id) { actions.append(&link); }
        column.append(&actions);
        Some(column)
    }

    fn open_cloud_provider_app(&self, setup: CloudProviderSetup) {
        if let Some(url) = setup.app_url().filter(|url| self.inner.desktop.has_uri_handler(url.scheme())) {
            self.inner.desktop.open_app_uri(url.as_str(), setup.web_url());
        } else {
            self.inner.desktop.open_uri(setup.web_url());
        }
    }

    /// After Claude Desktop Chat is chosen, the short handoff for the Agent
    /// Relay plugin the person adds to their Claude account. The package
    /// comes from the signed-in site; only a click opens Claude's page.
    pub(super) fn claude_chat_plugin_handoff(&self, tool: &ToolIntegration) -> Option<gtk::Box> {
        claude_chat_handoff_shown(tool).then(|| self.claude_chat_plugin_steps())
    }

    /// The handoff's words and its one button; onboarding shows it beside a
    /// ticked Claude Desktop Chat, Settings once it is chosen.
    pub(super) fn claude_chat_plugin_steps(&self) -> gtk::Box {
        let site = self.with_state(|state| state.account().site_url);
        let column = vbox(8, &[]);
        column.append(&text(claude_plugin::HEADING, &["settings-row-title"]));
        let Some(plugin) = claude_chat_plugin(site.as_deref()) else {
            column.append(&text(claude_plugin::UNAVAILABLE, &["settings-row-detail"]).wrapped());
            return column;
        };
        column.append(&text(claude_plugin::INTRO, &["settings-row-detail"]).wrapped());
        column.append(&text(plugin.destination, &["caption", "secondary"]).wrapped());
        column.append(&text(&plugin.steps()[0], &["settings-row-detail"]).wrapped());
        let open = button(claude_plugin::ACTION, &["flat"], self.on(|app| {
            app.open_url(claude_plugin::CLAUDE_PLUGINS_URL);
        }));
        open.set_halign(gtk::Align::Start);
        column.append(&open);
        let fallback = gtk::Expander::new(Some(claude_plugin::FALLBACK));
        let instructions = vbox(8, &[]);
        let copy = gtk::Button::with_label(claude_plugin::COPY);
        copy.add_css_class("flat");
        copy.set_halign(gtk::Align::Start);
        copy.connect_clicked(|button| {
            widgets::copy_to_clipboard(claude_plugin::CLAUDE_PLUGIN_MARKETPLACE);
            button.set_label("Copied");
        });
        instructions.append(&copy);
        for (index, step) in plugin.steps().iter().skip(1).enumerate() {
            instructions.append(&text(&format!("{}. {step}", index + 1), &["settings-row-detail"]).wrapped().copyable());
        }
        fallback.set_child(Some(&instructions));
        column.append(&fallback);
        column.append(&text(claude_plugin::ORGANIZATION_NOTE, &["caption", "secondary"]).wrapped());
        column
    }

    /// Open the signed-in workspace's Cloud connections for Amp or Factory.
    pub(super) fn amp_connections_button(&self, id: &str) -> Option<gtk::Button> {
        matches!(id, "amp" | "factory").then(|| {
            button(AMP_ACTION, &["primary"], self.on(|app| {
                let site = app.with_state(|state| state.account().site_url);
                if let Some(url) = amp_connections(site.as_deref()) {
                    app.open_url(&url);
                }
            }))
        })
    }

    /// Copy a manual setup snippet or open a supported handoff; the person sends it.
    pub(super) fn cloud_setup_button(&self, id: &str) -> Option<gtk::Button> {
        let setup = CloudProviderSetup::for_id(id)?;
        let id = id.to_string();
        Some(button(
            setup.action(),
            &["primary"],
            self.on(move |app| {
                if let Some(prompt) = setup.prompt() { widgets::copy_to_clipboard(prompt); }
                if !setup.copy_only() { app.open_cloud_provider_app(setup); }
                app.update_state(|state| {
                    state.tools.setup_started.insert(id.clone());
                    if setup == CloudProviderSetup::Capy { state.capy_prompt_copied = true; }
                });
                if !app.render_tools_onboarding() { app.render_settings(); }
            }),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amp_opens_the_cloud_connections_tab_on_the_signed_in_site() {
        assert!(is_external("amp"));
        assert!(is_external("factory"));
        assert!(!is_external("droid"));
        assert_eq!(amp_connections(Some("https://staging.example.com")).as_deref(), Some("https://staging.example.com/cloud/dashboard/settings#connections"));
        assert_eq!(AMP_ACTION, "Open Cloud connections");
        assert_eq!(
            amp_connections(Some("https://agentrelay.com")).as_deref(),
            Some("https://agentrelay.com/cloud/dashboard/settings#connections")
        );
        assert_eq!(
            amp_connections(None),
            amp_connections(Some(agent_relay_node::relay::links::built_in_site_url()))
        );
        assert_eq!(amp_connections(Some("file:///tmp")), None);
    }

    #[test]
    fn claude_chat_handoff_names_the_signed_in_sites_plugin_only() {
        assert_eq!(claude_chat_plugin(Some("https://agentrelay.com")).map(|p| p.name), Some("agent-relay-sessions"));
        assert_eq!(claude_chat_plugin(Some("https://app.agentrelay.com")).map(|p| p.name), Some("agent-relay-sessions-aws"));
        assert_eq!(claude_chat_plugin(Some("https://staging.example.com")), None);
        let mut tool: ToolIntegration = serde_json::from_value(serde_json::json!({"id":"claude-chat","name":"Claude Desktop Chat","detected":true,"selected":true,"supported":true,"state":"installed","status_label":"Native helper installed","detail":"","can_install":false,"can_repair":true,"can_uninstall":true})).unwrap();
        assert!(claude_chat_handoff_shown(&tool));
        tool.state = "signed_out".into();
        assert!(!claude_chat_handoff_shown(&tool));
        tool.state = "installed".into();
        tool.selected = false;
        assert!(!claude_chat_handoff_shown(&tool));
        tool.selected = true;
        tool.id = "claude".into();
        assert!(!claude_chat_handoff_shown(&tool));
    }
}
