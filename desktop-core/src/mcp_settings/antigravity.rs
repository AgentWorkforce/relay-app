//! Antigravity's managed MCP bridge and incoming delivery hooks. The bridge
//! keeps its provider grant inside Core; the hooks in
//! `~/.gemini/config/hooks.json` wake conversations for incoming messages.
use super::*;
use crate::contract::tool_integrations::ToolIntegration;
use agent_relay_node::relay::antigravity::{proof, AntigravityConfig, AntigravitySettings};

pub(super) const ID: &str = "antigravity";

/// Where the core has no Antigravity hooks (`proof::UNSUPPORTED`), such as
/// Linux on arm64.
pub(super) const SUPPORTED: bool = proof::SUPPORTED;
pub(super) const NEVER_RUN: &str =
    "Antigravity has never run on this computer. Open Antigravity once, then add it again.";

/// An add or removal of the hooks that failed: what it asked the hooks to
/// be, and why it failed. Once the hooks are that way, turned on or off
/// from the provider's settings say, it no longer shows.
pub(super) struct HookFailure {
    wanted: bool,
    error: String,
}

/// Delivery-hook state before combining it with the MCP entry's state.
pub(super) struct Row {
    pub state: &'static str,
    pub label: &'static str,
    pub detail: String,
    pub detected: bool,
    pub selected: bool,
}

impl Installer {
    pub fn set_antigravity_attestation_source(&self, verified: super::claude_hook::Verified) {
        *self
            .antigravity_attestation
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(verified);
    }

    pub fn antigravity_attestation(&self) -> bool {
        self.antigravity_attestation
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_some_and(|verified| verified())
    }
    /// The selected managed transport, whose provider grant stays in Core.
    pub(crate) fn antigravity_dispatch_hosted(
        &self,
        binding: Option<&Binding>,
    ) -> Option<providers::HostedConfig> {
        if !self.selection().ok().flatten()?.iter().any(|id| id == ID) {
            return None;
        }
        let config = self.hosted(ID, binding)?;
        self.native_files(ID)
            .ok()?
            .into_iter()
            .next()?
            .inspect(Some(&config))
            .ok()?
            .configured
            .then_some(config)
    }
    /// The hooks run the running core, as the core's own
    /// `AntigravitySettings` does: a development build's probe copy is
    /// not the executable the core accepts a hook caller from.
    fn antigravity_settings(&self) -> AntigravitySettings {
        let config = AntigravityConfig::from_env(&|_| None, &self.home);
        config.set_build(self.antigravity_build.clone());
        AntigravitySettings::new(
            &config,
            std::env::current_exe().unwrap_or_default(),
        )
    }

    /// Antigravity has run here (its data folder exists) on a platform the
    /// core's hooks support.
    pub(super) fn antigravity_detected(&self) -> bool {
        SUPPORTED && self.antigravity_settings().installed()
    }

    /// Agent Relay's Antigravity hooks are in place for this build.
    pub(super) fn antigravity_delivery_on(&self) -> bool {
        SUPPORTED && self.antigravity_settings().enabled()
    }

    /// Turns the hooks on for `enable` and off for `disable`. The failure
    /// is what the provider row shows.
    pub(super) fn set_antigravity_delivery(&self, enabled: bool) -> Result<(), String> {
        if !SUPPORTED {
            return if enabled {
                Err(proof::UNSUPPORTED.into())
            } else {
                Ok(())
            };
        }
        let settings = self.antigravity_settings();
        if enabled && !settings.installed() {
            return Err(NEVER_RUN.into());
        }
        settings.set_enabled(enabled)
    }

    /// Adds (`enabled`) or removes the hooks for a provider choice, and
    /// keeps a failure for the row. A failed add is not a choice: the
    /// caller leaves the saved choices as they were.
    pub(super) fn choose_antigravity(&self, enabled: bool) -> bool {
        let result = self.set_antigravity_delivery(enabled);
        *self
            .antigravity_failure
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            result.as_ref().err().map(|error| HookFailure {
                wanted: enabled,
                error: error.clone(),
            });
        result.is_ok()
    }

    /// The last failed add or removal. Once the hooks have become what it
    /// asked for, it is over for good: turning them back later is not that
    /// failure again.
    pub(super) fn antigravity_failure(&self, delivery: bool) -> Option<String> {
        let mut failure = self
            .antigravity_failure
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if failure
            .as_ref()
            .is_some_and(|failure| failure.wanted == delivery)
        {
            *failure = None;
        }
        failure.as_ref().map(|failure| failure.error.clone())
    }

    /// A provider row for Antigravity. Delivery that is on counts as
    /// selected, so hooks turned on in Settings or by an earlier build keep
    /// the row in the sidebar.
    pub(super) fn antigravity_row(&self, selected: bool) -> Row {
        let detected = self.antigravity_detected();
        let delivery = self.antigravity_delivery_on();
        let wake = delivery && self.antigravity_settings().wake_enabled();
        let failure = self.antigravity_failure(delivery);
        let selected = selected || delivery;
        let (state, label, detail) = if !SUPPORTED {
            (
                "unavailable",
                "Not available on this platform",
                unavailable(),
            )
        } else if let Some(failure) = failure {
            ("action_required", "Action needed", failure)
        } else if delivery && !wake {
            ("action_required", "Wakeup off", "Agent Relay's Antigravity hooks are on, but its idle-wake sidecar is missing or turned off. Repair Antigravity in Providers, then quit and reopen Antigravity to receive messages while idle.".to_string())
        } else if delivery {
            ("configured", "Messaging on", "Agent Relay's hooks and wake sidecar are installed. An open Antigravity App 2.39+ chat wakes for new messages after its turn; CLI and standalone IDE chats receive them at their next step.".to_string())
        } else if selected {
            ("action_required", "Messaging off", "Agent Relay's Antigravity hooks are off, so messages to Antigravity conversations wait unheard. Turn messaging on to add them back.".to_string())
        } else {
            ("not_installed", "Not added", "Add Antigravity to put Agent Relay's tools in its ~/.gemini/config/mcp_config.json and its hooks in ~/.gemini/config/hooks.json, so Antigravity chats can go on the relay and be messaged.".to_string())
        };
        Row {
            state,
            label,
            detail,
            detected,
            selected,
        }
    }
}

/// The row once the MCP entry is ready and the hooks are on.
pub(super) const READY: &str = "Agent Relay's tools, hooks and wake sidecar are installed. After adding or repairing Antigravity, quit and reopen it, then start a new chat and ask it to ‘go on the relay’. That chat must call the join_relay tool; file setup alone does not verify that a running chat loaded the tools. If the tool is missing, repair Antigravity in Providers and reopen it. Open Antigravity App 2.39+ chats wake for new messages after their turn finishes; CLI and standalone IDE chats receive messages at their next step.";
/// Messaging is on, from Settings or an earlier build, without the tools.
pub(super) const NO_TOOLS: &str = "Agent Relay's hooks are in Antigravity's ~/.gemini/config/hooks.json, but its tools are not in ~/.gemini/config/mcp_config.json, so Antigravity chats cannot go on the relay. Add Antigravity to put them there.";
/// A config file the entry cannot be written into safely.
pub(super) const UNREADABLE: &str = "Antigravity's ~/.gemini/config/mcp_config.json is not a JSON object, so Agent Relay left it unchanged. Fix the file or empty it, then repair Antigravity.";

/// The row's state, label and detail from the hooks' row and the MCP
/// entry's: what needs action first, the hooks before the entry, then the
/// entry's own state with what both together give a chat.
pub(super) fn merge(hooks: &Row, mcp: &ToolIntegration) -> (String, String, String) {
    let own = |state: &str, label: &str, detail: &str| (state.into(), label.into(), detail.into());
    let entry = || {
        let unreadable = mcp.detail.starts_with("Malformed provider JSON")
            || mcp
                .detail
                .starts_with("Provider configuration must be an object");
        let detail = if unreadable { UNREADABLE } else { &mcp.detail };
        own(&mcp.state, &mcp.status_label, detail)
    };
    match hooks.state {
        "unavailable" | "action_required" => own(hooks.state, hooks.label, &hooks.detail),
        _ if mcp.state == "action_required" || (mcp.state == "signed_out" && hooks.selected) => {
            entry()
        }
        "not_installed" => own(hooks.state, hooks.label, &hooks.detail),
        _ if !mcp.selected => own("action_required", "Tools not added", NO_TOOLS),
        _ if matches!(mcp.state.as_str(), "configured" | "installed") => {
            own("installed", "Tools installed", READY)
        }
        _ => entry(),
    }
}

/// The unsupported platform's row: the core's reason, and what still works.
pub(super) fn unavailable() -> String {
    format!(
        "{} Antigravity sessions are still listed and uploaded.",
        proof::UNSUPPORTED
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(home: &Path) -> Installer {
        Installer::new(
            home.into(),
            CodexConfig::from_env(&|_| None, home),
            ClaudeConfig::resolve(&|_| None, home, &[]),
            OpenCodeConfig::from_env(&|_| None, home),
        )
    }

    fn row(app: &Installer) -> crate::contract::tool_integrations::ToolIntegration {
        app.report(None, None)
            .tools
            .into_iter()
            .find(|tool| tool.id == ID)
            .unwrap()
    }

    /// Where the core has hooks, Antigravity gets MCP setup like other
    /// credential providers; elsewhere it gets none.
    #[test]
    fn antigravity_is_listed_with_mcp_setup_where_the_core_has_hooks() {
        let root = tempfile::tempdir().unwrap();
        let app = fixture(root.path());
        let row = row(&app);
        assert_eq!(row.name, "Antigravity");
        assert_eq!(row.supported, SUPPORTED);
        assert!(!row.selected && !row.detected);
        assert!(!row.can_install && !row.can_repair && !row.can_uninstall);
    }

    #[test]
    fn selected_antigravity_installs_token_free_mcp_beside_delivery_hooks() {
        if !SUPPORTED {
            return;
        }
        let root = tempfile::tempdir().unwrap();
        let home = root.path();
        fs::create_dir_all(home.join(".gemini/antigravity")).unwrap();
        fs::create_dir_all(home.join(".gemini/config")).unwrap();
        fs::write(home.join(".gemini/config/mcp_config.json"), "").unwrap();
        let app = fixture(home);
        let binding = Binding {
            site_url: "https://agentrelay.com".into(),
            workspace_id: "workspace".into(),
            account_id: "account".into(),
        };
        app.set_provider_credentials(
            &binding,
            std::collections::BTreeMap::from([(ID.into(), "fixture-only-grant".into())]),
        );
        app.select(vec![ID.into()], Some(&binding), None).unwrap();
        let config = fs::read_to_string(home.join(".gemini/config/mcp_config.json")).unwrap();
        let mcp: Value = serde_json::from_str(&config).unwrap();
        assert!(!config.contains("fixture-only-grant"));
        assert_eq!(mcp["mcpServers"][NAME]["args"][0], "antigravity-mcp");
        assert!(app.antigravity_delivery_on());
        assert!(app.antigravity_settings().wake_enabled());
        assert!(app.antigravity_dispatch_hosted(Some(&binding)).is_some());
        assert!(app.refresh(Some(&binding)).is_empty());
        let before = app
            .report(Some(&binding), None)
            .tools
            .into_iter()
            .find(|tool| tool.id == ID)
            .unwrap();
        assert_eq!(before.status_label, "Messaging unavailable");
        app.set_antigravity_attestation_source(std::sync::Arc::new(|| true));
        let ready = app
            .report(Some(&binding), None)
            .tools
            .into_iter()
            .find(|tool| tool.id == ID)
            .unwrap();
        assert_eq!(
            (ready.state.as_str(), ready.status_label.as_str()),
            ("installed", "Tools installed")
        );
        assert_eq!(ready.detail, READY);

        fs::write(
            home.join(".gemini/config/config.json"),
            r#"{"sidecars":{"agent-relay-wake":{"enabled":false}}}"#,
        )
        .unwrap();
        assert!(!app.antigravity_settings().wake_enabled());
        let disabled = row(&app);
        assert_eq!(disabled.state, "action_required");
        assert_eq!(disabled.status_label, "Wakeup off");
    }

    /// A choice that turned the hooks on but could not be saved puts them
    /// back off and leaves the saved choices as they were.
    #[cfg(unix)]
    #[test]
    fn an_unsaved_choice_puts_the_hooks_back() {
        use std::os::unix::fs::PermissionsExt;
        if !SUPPORTED {
            return;
        }
        let root = tempfile::tempdir().unwrap();
        let home = root.path();
        fs::create_dir_all(home.join(".gemini/antigravity")).unwrap();
        let app = fixture(home);
        // A choices file others can write is never written to.
        let choices = home.join(".agent-relay/tool-integrations.json");
        fs::create_dir_all(choices.parent().unwrap()).unwrap();
        fs::write(&choices, "[]").unwrap();
        fs::set_permissions(&choices, fs::Permissions::from_mode(0o666)).unwrap();

        let error = app.select(vec![ID.into()], None, None).unwrap_err();
        assert!(
            error.message.contains("could not be saved"),
            "{}",
            error.message
        );
        assert!(!error.message.contains("put back"), "{}", error.message);
        assert!(!app.antigravity_delivery_on());
        assert_eq!(fs::read_to_string(&choices).unwrap(), "[]");
    }

    #[test]
    fn adding_antigravity_installs_its_mcp_entry_before_returning() {
        if !SUPPORTED {
            return;
        }
        let root = tempfile::tempdir().unwrap();
        let home = root.path();
        fs::create_dir_all(home.join(".gemini/antigravity")).unwrap();
        assert!(!home.join(".gemini/config/mcp_config.json").exists());
        assert!(!home.join(".gemini/config/hooks.json").exists());
        let app = fixture(home);
        let binding = Binding {
            site_url: "https://agentrelay.com".into(),
            workspace_id: "workspace".into(),
            account_id: "account".into(),
        };
        app.set_provider_credentials(
            &binding,
            std::collections::BTreeMap::from([(ID.into(), "fixture-only-grant".into())]),
        );

        let report = app.manage(ID, "enable", Some(&binding), None).unwrap();
        let tool = report.tools.iter().find(|tool| tool.id == ID).unwrap();
        assert!(tool.selected);
        let config: Value =
            serde_json::from_slice(&fs::read(home.join(".gemini/config/mcp_config.json")).unwrap())
                .unwrap();
        assert_eq!(config["mcpServers"][NAME]["args"][0], "antigravity-mcp");
        assert!(app.antigravity_delivery_on());
        assert!(app.antigravity_settings().wake_enabled());
        let hooks: Value =
            serde_json::from_slice(&fs::read(home.join(".gemini/config/hooks.json")).unwrap())
                .unwrap();
        assert_eq!(hooks["agent-relay"]["Stop"][0]["timeout"], 10);
        assert!(hooks["agent-relay"]["Stop"][0]["command"]
            .as_str()
            .unwrap()
            .contains("antigravity-hook --event stop"));
        let sidecar: Value = serde_json::from_slice(
            &fs::read(home.join(".gemini/config/sidecars/agent-relay-wake/sidecar.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(sidecar["args"], serde_json::json!(["antigravity-sidecar"]));
        let global: Value =
            serde_json::from_slice(&fs::read(home.join(".gemini/config/config.json")).unwrap())
                .unwrap();
        assert_eq!(global["sidecars"]["agent-relay-wake"]["enabled"], true);
    }

    #[test]
    fn fresh_add_finishes_when_the_provider_grant_arrives_later() {
        if !SUPPORTED {
            return;
        }
        let root = tempfile::tempdir().unwrap();
        let home = root.path();
        fs::create_dir_all(home.join(".gemini/antigravity")).unwrap();
        let app = fixture(home);
        let binding = Binding {
            site_url: "https://agentrelay.com".into(),
            workspace_id: "workspace".into(),
            account_id: "account".into(),
        };

        app.manage(ID, "enable", Some(&binding), None).unwrap();
        assert!(app.antigravity_delivery_on());
        assert!(!home.join(".gemini/config/mcp_config.json").exists());

        app.set_provider_credentials(
            &binding,
            std::collections::BTreeMap::from([(ID.into(), "fixture-only-grant".into())]),
        );
        assert!(app.refresh(Some(&binding)).is_empty());
        let config: Value =
            serde_json::from_slice(&fs::read(home.join(".gemini/config/mcp_config.json")).unwrap())
                .unwrap();
        assert_eq!(config["mcpServers"][NAME]["args"][0], "antigravity-mcp");
    }

    #[test]
    fn adding_antigravity_turns_its_hooks_on_and_deselecting_takes_them_out() {
        if !SUPPORTED {
            return;
        }
        let root = tempfile::tempdir().unwrap();
        let home = root.path();
        let app = fixture(home);
        let report = app.manage(ID, "enable", None, None).unwrap();
        let tool = report.tools.iter().find(|tool| tool.id == ID).unwrap();
        assert_eq!(tool.state, "action_required");
        assert_eq!(tool.detail, NEVER_RUN);
        assert!(!home.join(".gemini/config/hooks.json").exists());
        // Not added: it stays with Add, and the choices are untouched.
        assert!(!tool.selected);
        assert_eq!(app.selection().unwrap(), None);

        fs::create_dir_all(home.join(".gemini/antigravity")).unwrap();
        let report = app.manage(ID, "enable", None, None).unwrap();
        let tool = report.tools.iter().find(|tool| tool.id == ID).unwrap();
        // Added while signed out: the hooks are on, and the tools wait for
        // sign-in.
        assert_eq!(
            (tool.state.as_str(), tool.selected, tool.detected),
            ("signed_out", true, true)
        );
        let hooks: Value =
            serde_json::from_slice(&fs::read(home.join(".gemini/config/hooks.json")).unwrap())
                .unwrap();
        assert!(hooks["agent-relay"]["Stop"][0]["command"]
            .as_str()
            .unwrap()
            .contains("antigravity-hook --event stop"));

        assert!(app.manage(ID, "disable", None, None).is_err());
        let report = app.manage(ID, "uninstall", None, None).unwrap();
        let tool = report.tools.iter().find(|tool| tool.id == ID).unwrap();
        assert_eq!(
            (tool.state.as_str(), tool.selected),
            ("not_installed", false)
        );
        let hooks: Value =
            serde_json::from_slice(&fs::read(home.join(".gemini/config/hooks.json")).unwrap())
                .unwrap();
        assert!(hooks.get("agent-relay").is_none());
    }

    /// A failed add leaves every earlier choice as it was.
    #[test]
    fn a_failed_add_keeps_the_previous_choices() {
        if !SUPPORTED {
            return;
        }
        let root = tempfile::tempdir().unwrap();
        let app = fixture(root.path());
        app.manage("amp", "enable", None, None).unwrap();
        let report = app.manage(ID, "enable", None, None).unwrap();
        let tool = report.tools.iter().find(|tool| tool.id == ID).unwrap();
        assert_eq!(
            (tool.state.as_str(), tool.selected),
            ("action_required", false)
        );
        assert_eq!(app.selection().unwrap(), Some(vec!["amp".to_string()]));
    }

    /// A failed add stops showing once the hooks are on some other way,
    /// such as the provider's messaging setting.
    #[test]
    fn hooks_turned_on_later_clear_a_failed_add() {
        if !SUPPORTED {
            return;
        }
        let root = tempfile::tempdir().unwrap();
        let home = root.path();
        let app = fixture(home);
        app.manage(ID, "enable", None, None).unwrap();
        assert_eq!(row(&app).detail, NEVER_RUN);

        fs::create_dir_all(home.join(".gemini/antigravity")).unwrap();
        app.antigravity_settings().set_enabled(true).unwrap();
        let tool = row(&app);
        assert_eq!(
            (tool.state.as_str(), tool.selected),
            ("action_required", true)
        );
        assert_eq!(tool.detail, NO_TOOLS);

        // Turned off again later, the old failure does not come back.
        app.antigravity_settings().set_enabled(false).unwrap();
        let tool = row(&app);
        assert_eq!(
            (tool.state.as_str(), tool.selected),
            ("not_installed", false)
        );
        assert_ne!(tool.detail, NEVER_RUN);
    }

    #[test]
    fn hooks_turned_on_elsewhere_keep_antigravity_selected() {
        if !SUPPORTED {
            return;
        }
        let root = tempfile::tempdir().unwrap();
        let home = root.path();
        fs::create_dir_all(home.join(".gemini/antigravity")).unwrap();
        let app = fixture(home);
        app.set_antigravity_delivery(true).unwrap();
        // Hooks alone are not the whole provider: the row asks for the tools.
        let tool = row(&app);
        assert_eq!(
            (tool.state.as_str(), tool.selected),
            ("action_required", true)
        );
        assert_eq!(
            (tool.status_label.as_str(), tool.detail.as_str()),
            ("Tools not added", NO_TOOLS)
        );
    }

    /// A reopened provider chooser submits the providers it retains, and
    /// both apps retain an added Antigravity: saving that choice keeps it.
    #[test]
    fn choosing_providers_again_keeps_an_added_antigravity() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path();
        fs::create_dir_all(home.join(".gemini/antigravity")).unwrap();
        let app = fixture(home);
        app.manage(ID, "enable", None, None).unwrap();
        let report = app
            .select(vec![ID.into()], None, None)
            .expect("an added Antigravity is kept");
        let tool = report.tools.iter().find(|tool| tool.id == ID).unwrap();
        assert!(tool.selected);
        assert_eq!(tool.supported, SUPPORTED);
        assert_eq!(app.selection().unwrap(), Some(vec![ID.to_string()]));
    }

    /// Hooks already on (from Settings, or an earlier build) report
    /// Antigravity selected, so a chooser retains it before any save.
    #[test]
    fn choosing_providers_keeps_antigravity_whose_hooks_are_on() {
        if !SUPPORTED {
            return;
        }
        let root = tempfile::tempdir().unwrap();
        let home = root.path();
        fs::create_dir_all(home.join(".gemini/antigravity")).unwrap();
        let app = fixture(home);
        app.set_antigravity_delivery(true).unwrap();
        assert!(app.select(vec![ID.into()], None, None).is_ok());
        assert!(app.antigravity_delivery_on());
    }

    /// A chooser can add a detected Antigravity by installing its hooks, and
    /// clearing that choice removes them again.
    #[test]
    fn choosing_providers_adds_and_removes_antigravity_hooks() {
        if !SUPPORTED {
            return;
        }
        let root = tempfile::tempdir().unwrap();
        let home = root.path();
        fs::create_dir_all(home.join(".gemini/antigravity")).unwrap();
        let app = fixture(home);
        let report = app.select(vec![ID.into()], None, None).unwrap();
        assert!(report
            .tools
            .iter()
            .any(|tool| tool.id == ID && tool.selected));
        assert!(app.antigravity_delivery_on());
        assert_eq!(app.selection().unwrap(), Some(vec![ID.into()]));
        app.select(vec![], None, None).unwrap();
        assert!(!app.antigravity_delivery_on());
        assert_eq!(app.selection().unwrap(), Some(vec![]));
    }

    #[test]
    fn choosing_absent_antigravity_cannot_install_hooks() {
        let root = tempfile::tempdir().unwrap();
        let app = fixture(root.path());
        assert!(app.select(vec![ID.into()], None, None).is_err());
        assert!(!root.path().join(".gemini/config/hooks.json").exists());
    }

    #[test]
    fn choosing_saved_antigravity_restores_turned_off_hooks() {
        if !SUPPORTED {
            return;
        }
        let root = tempfile::tempdir().unwrap();
        fs::create_dir_all(root.path().join(".gemini/antigravity")).unwrap();
        let app = fixture(root.path());
        app.manage(ID, "enable", None, None).unwrap();
        app.set_antigravity_delivery(false).unwrap();
        assert!(!app.antigravity_delivery_on());
        app.select(vec![ID.into()], None, None).unwrap();
        assert!(app.antigravity_delivery_on());
    }

    #[test]
    fn a_chooser_hook_failure_does_not_save_the_choice() {
        if !SUPPORTED {
            return;
        }
        let root = tempfile::tempdir().unwrap();
        fs::create_dir_all(root.path().join(".gemini/antigravity")).unwrap();
        fs::create_dir_all(root.path().join(".gemini/config/hooks.json")).unwrap();
        let app = fixture(root.path());
        assert!(app.select(vec![ID.into()], None, None).is_err());
        assert_eq!(app.selection().unwrap(), None);
    }

    #[test]
    fn antigravity_follows_the_cores_platform_support() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path();
        fs::create_dir_all(home.join(".gemini/antigravity")).unwrap();
        let app = fixture(home);
        let tool = row(&app);
        assert_eq!(tool.detected, SUPPORTED);
        if !SUPPORTED {
            let report = app.manage(ID, "enable", None, None).unwrap();
            let tool = report.tools.iter().find(|tool| tool.id == ID).unwrap();
            assert_eq!(tool.state, "unavailable");
            assert_eq!(tool.detail, unavailable());
            assert!(!home.join(".gemini/config/hooks.json").exists());
        }
    }
}
