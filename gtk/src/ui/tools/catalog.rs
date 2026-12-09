//! Real provider setup groups; choosing a row never invents a connection.
use super::presentation::Presentation;
use super::provider_status::ProviderStatus;
use super::*;
use crate::ui::widgets::{self, LabelStyle, button, hbox, text, vbox};
use agent_relay_desktop_core::contract::tool_integrations::ToolIntegration;
use gtk4::{self as gtk, prelude::*};

impl App {
    pub(super) fn provider_catalog(&self, column: &gtk::Box, ui: &ToolsUi) {
        let Some(report) = &ui.report else {
            column.append(&text(if ui.loading { "Loading providers…" } else { "Provider setup is unavailable. Update or restart Agent Relay and try again." }, &["secondary"]).wrapped());
            return;
        };
        let health = report.account_health.as_deref();
        let set_up = |tool: &&ToolIntegration| {
            is_visible(tool) && ProviderStatus::for_tool(tool, health) != ProviderStatus::Off
        };
        let mut all: Vec<_> = report.tools.iter().collect();
        all.sort_by(|a, b| {
            a.name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then_with(|| a.id.cmp(&b.id))
        });
        for (title, tools) in [
            (
                "Set up",
                all.iter().copied().filter(set_up).collect::<Vec<_>>(),
            ),
            (
                "Found on this computer",
                all.iter()
                    .copied()
                    .filter(|t| !set_up(t) && t.detected)
                    .collect(),
            ),
            (
                "Also works with",
                all.iter()
                    .copied()
                    .filter(|t| !set_up(t) && !t.detected)
                    .collect(),
            ),
        ] {
            if tools.is_empty() && title != "Set up" {
                continue;
            }
            let (section, group) = widgets::settings_section(title, None);
            if tools.is_empty() {
                group.append(
                    &widgets::settings_row(
                        "No agent is set up yet",
                        "Connect one below to see its sessions and message it.",
                        "",
                        None,
                        &[],
                    )
                    .0,
                );
            }
            for (index, tool) in tools.into_iter().enumerate() {
                if index > 0 {
                    widgets::settings_divider(&group, 0);
                }
                group.append(&self.provider_catalog_row(tool, ui, set_up(&tool)));
            }
            column.append(&section);
        }
    }

    fn provider_catalog_row(&self, tool: &ToolIntegration, ui: &ToolsUi, set_up: bool) -> gtk::Box {
        let presentation = Presentation::with_workspace_error(
            tool,
            ui.report.as_ref().and_then(|r| r.account_health.as_deref()),
            ui.report
                .as_ref()
                .and_then(|r| r.workspace_error.as_deref()),
        );
        let row = hbox(16, &[]);
        widgets::pad(&row, 12, Some(16), None);
        let words = vbox(2, &[]);
        words.set_hexpand(true);
        let heading = hbox(8, &[]);
        heading.append(&widgets::agent_badge(&tool.id, 22));
        heading.append(&text(&tool.name, &["settings-row-title"]));
        words.append(&heading);
        let note = ui
            .add_failures
            .get(&tool.id)
            .map(String::as_str)
            .unwrap_or(if set_up {
                &presentation.status
            } else if tool.detected {
                "Installed on this computer"
            } else {
                "Not installed on this computer"
            });
        let detail = text(note, &["settings-row-detail"]).wrapped();
        detail.set_margin_start(30);
        words.append(&detail);
        let accessory = self.provider_catalog_accessory(tool, ui, set_up, &presentation.status);
        row.append(&widgets::Reflow::new(
            &words,
            &accessory,
            16,
            10,
            widgets::ROW_TEXT_WIDTH,
        ));
        if set_up {
            let open = self.on({
                let id = tool.id.clone();
                move |app| app.open_provider(&id)
            });
            crate::ui::rows::on_press(&row, move |button, _, _| {
                if button == 1 {
                    open();
                }
            });
        }
        row
    }
    fn provider_catalog_accessory(
        &self,
        tool: &ToolIntegration,
        ui: &ToolsUi,
        set_up: bool,
        status: &str,
    ) -> gtk::Widget {
        if ui.managing.as_deref() == Some(&tool.id) {
            let spinner = gtk::Spinner::new();
            spinner.start();
            widgets::name(&spinner, &format!("Connecting {}", tool.name));
            let progress = hbox(6, &[]);
            progress.append(&spinner);
            progress.append(&text("Connecting…", &["settings-row-detail"]));
            return progress.upcast();
        } else {
            let id = tool.id.clone();
            let action = catalog_action(tool);
            let label = if set_up {
                status
            } else if tool.detected {
                "Connect"
            } else {
                "Set up"
            };
            let open = button(
                label,
                if set_up { &["flat", "secondary"] } else { &[] },
                self.on(move |app| {
                    if !set_up {
                        if let Some(action) = action {
                            app.manage_tool(&id, action);
                            return;
                        }
                    }
                    app.open_provider(&id);
                }),
            );
            open.set_widget_name(&format!("provider-catalog-{}", tool.id));
            widgets::name(
                &open,
                &format!("{} {}", if set_up { "Open" } else { "Set up" }, tool.name),
            );
            open.set_sensitive(
                !ui.busy
                    && (set_up
                        || action.is_none()
                        || self
                            .bridge()
                            .offers(agent_relay_desktop_core::contract::method::ToolsManage::NAME)),
            );
            open.upcast()
        }
    }
}

fn catalog_action(tool: &ToolIntegration) -> Option<&'static str> {
    if tool.can_install {
        return Some("install");
    }
    if tool.can_repair {
        return Some("repair");
    }
    if !tool.selected
        && (!tool.detected
            || ADDED_EXPLICITLY.contains(&tool.id.as_str())
            || matches!(tool.id.as_str(), "conductor" | "paseo"))
    {
        return Some("enable");
    }
    None
}
