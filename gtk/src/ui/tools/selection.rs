//! Match health refreshes to the exact provider row rendered in Settings.
use super::{visible_providers, ToolsUi};

/// The provider row the settings pane actually renders, including its fallback.
pub(in crate::ui) fn chosen_provider(
    ui: &ToolsUi,
) -> Option<&agent_relay_desktop_core::contract::tool_integrations::ToolIntegration> {
    if ui.provider_overview {
        return None;
    }
    let visible = visible_providers(ui.report.as_ref()?);
    visible
        .iter()
        .copied()
        .find(|tool| Some(&tool.id) == ui.provider_id.as_ref())
        .or_else(|| visible.first().copied())
}

/// Whether the rendered provider has a Claude health widget, and its Chat variant.
pub(in crate::ui) fn claude_health_provider(ui: &ToolsUi) -> Option<bool> {
    match chosen_provider(ui)? {
        tool if tool.id == "claude-chat" && tool.supported => Some(true),
        tool if tool.id == "claude" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_relay_desktop_core::contract::tool_integrations::{ToolIntegration, ToolsReport};

    fn tool(id: &str, detected: bool, supported: bool, selected: bool) -> ToolIntegration {
        ToolIntegration {
            id: id.into(),
            name: id.into(),
            detected,
            onboarding_available: None,
            supported,
            selected,
            state: "not_installed".into(),
            status_label: "Not installed".into(),
            detail: String::new(),
            can_install: false,
            can_repair: false,
            can_uninstall: false,
        }
    }

    #[test]
    fn claude_health_tracks_the_actual_supported_rendered_row() {
        let report = |tools| ToolsReport {
            onboarding_complete: true,
            account_health: None,
            tools,
            workspace_error: None,
        };
        let mut ui = ToolsUi {
            provider_id: Some("claude-chat".into()),
            report: Some(report(vec![tool("claude-chat", true, true, true)])),
            ..Default::default()
        };
        assert_eq!(claude_health_provider(&ui), Some(true));
        ui.report.as_mut().unwrap().tools[0].supported = false;
        assert_eq!(chosen_provider(&ui).unwrap().id, "claude-chat");
        assert_eq!(
            claude_health_provider(&ui),
            None,
            "unsupported selected row has no widget"
        );
        ui.report = Some(report(vec![tool("codex", true, true, true)]));
        assert_eq!(chosen_provider(&ui).unwrap().id, "codex");
        assert_eq!(
            claude_health_provider(&ui),
            None,
            "missing Chat falls back to the actual row"
        );
        ui.report = Some(report(vec![tool("claude", true, true, true)]));
        assert_eq!(
            claude_health_provider(&ui),
            Some(false),
            "Code fallback uses Code widget"
        );
        ui.provider_overview = true;
        assert_eq!(claude_health_provider(&ui), None);
        ui.provider_overview = false;
        ui.report = None;
        assert_eq!(claude_health_provider(&ui), None);
    }
}
