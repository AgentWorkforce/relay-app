//! OpenCode 1.x's attested MCP transport (`crate::opencode_dispatch`): the
//! `opencode-mcp` entry, whose provider grant stays in Core, and the plugin
//! beside it that asks Core for each call's ticket. OpenCode 2.x keeps its
//! remote entry, since it names its chat in each call itself. Windows keeps
//! the remote entry too: the relay's OpenCode caller attribution, which a
//! ticket rests on, is unavailable there.
use super::*;
use providers::{opencode_plugin, CopilotStdio, HostedConfig, Provider, ProviderFile};

pub(super) const ID: &str = "opencode";

/// What OpenCode's row adds where its attested transport is unavailable.
pub(super) const WINDOWS_NOTE: &str = "On Windows, OpenCode 1.x chats cannot use Agent Relay tools that act as the chat, such as ask_owner_question or send_relay_message; OpenCode 2.x can.";

impl Installer {
    /// `detail` for provider `id`, with the Windows note for OpenCode.
    pub(super) fn opencode_detail(id: &str, detail: String) -> String {
        if id == ID && cfg!(windows) {
            format!("{detail} {WINDOWS_NOTE}")
        } else {
            detail
        }
    }

    /// The `opencode-mcp` helper OpenCode 1.x runs for `binding`, where
    /// the transport is available.
    pub(super) fn opencode_stdio(&self, binding: &Binding) -> Option<CopilotStdio> {
        (!cfg!(windows)).then(|| CopilotStdio {
            command: self.cursor_helper(),
            args: crate::opencode_dispatch::arguments(
                binding,
                self.cursor_development(),
                self.cursor_session_socket().as_deref(),
            ),
        })
    }

    /// Where Agent Relay's OpenCode plugin goes: the `plugins` folder of
    /// OpenCode's global configuration folder.
    fn opencode_plugin_path(&self) -> Option<PathBuf> {
        Some(
            self.native
                .locations
                .opencode
                .first()?
                .parent()?
                .join("plugins")
                .join(opencode_plugin::FILE),
        )
    }

    /// The helper `files`' primary entry runs, when it runs one: an
    /// OpenCode 1.x file and a transport `config` carries.
    fn opencode_helper<'a>(
        files: &[ProviderFile],
        config: Option<&'a HostedConfig>,
    ) -> Option<&'a CopilotStdio> {
        files
            .first()
            .filter(|file| file.provider == Provider::OpenCodeV1)?;
        config?.opencode_stdio.as_ref()
    }

    /// Writes the plugin when `files`' primary entry runs the helper, and
    /// removes it otherwise.
    pub(super) fn write_opencode_plugin(
        &self,
        files: &[ProviderFile],
        config: &HostedConfig,
    ) -> Result<(), String> {
        let path = self
            .opencode_plugin_path()
            .ok_or("Missing OpenCode configuration location")?;
        match Self::opencode_helper(files, Some(config)) {
            Some(stdio) => opencode_plugin::install(&path, stdio),
            None => opencode_plugin::remove(&path),
        }
    }

    pub(super) fn remove_opencode_plugin(&self) -> Result<(), String> {
        match self.opencode_plugin_path() {
            Some(path) => opencode_plugin::remove(&path),
            None => Ok(()),
        }
    }

    /// The plugin is in place wherever `files`' primary entry runs the
    /// helper; a remote entry needs none.
    pub(super) fn opencode_plugin_ready(
        &self,
        files: &[ProviderFile],
        config: Option<&HostedConfig>,
    ) -> bool {
        match (
            Self::opencode_helper(files, config),
            self.opencode_plugin_path(),
        ) {
            (Some(stdio), Some(path)) => opencode_plugin::ready(&path, stdio),
            (Some(_), None) => false,
            (None, _) => true,
        }
    }

    /// The selected `opencode-mcp` transport for `binding`, while OpenCode's
    /// primary configuration runs it; its provider grant stays in Core.
    pub(crate) fn opencode_dispatch_hosted(
        &self,
        binding: Option<&Binding>,
    ) -> Option<HostedConfig> {
        if !self.selection().ok().flatten()?.iter().any(|id| id == ID) {
            return None;
        }
        let config = self.hosted(ID, binding)?;
        let files = self.native_files(ID).ok()?;
        Self::opencode_helper(&files, Some(&config))?;
        files
            .first()?
            .inspect(Some(&config))
            .ok()?
            .configured
            .then_some(config)
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn binding() -> Binding {
        Binding {
            site_url: "https://agentrelay.com".into(),
            workspace_id: "workspace".into(),
            account_id: "account".into(),
        }
    }

    #[test]
    fn selected_opencode_1_gets_the_token_free_helper_and_its_plugin_until_removed() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path();
        let app = Installer::new(
            home.into(),
            CodexConfig::from_env(&|_| None, home),
            ClaudeConfig::resolve(&|_| None, home, &[]),
            OpenCodeConfig::from_env(&|_| None, home),
        );
        let files = app.native_files(ID).unwrap();
        if files[0].provider != Provider::OpenCodeV1 {
            // This machine's OpenCode is 2.x, which keeps the remote entry.
            return;
        }
        let config = files[0].path.clone();
        fs::create_dir_all(config.parent().unwrap()).unwrap();
        fs::write(&config, "{}").unwrap();
        let binding = binding();
        app.set_provider_credentials(
            &binding,
            std::collections::BTreeMap::from([(ID.into(), "fixture-only-grant".into())]),
        );
        app.select(vec![ID.into()], Some(&binding), None).unwrap();
        assert!(app.refresh(Some(&binding)).is_empty());
        let text = fs::read_to_string(&config).unwrap();
        assert!(!text.contains("fixture-only-grant"), "{text}");
        let written: Value = json5::from_str(&text).unwrap();
        assert_eq!(written["mcp"][NAME]["type"], "local");
        assert_eq!(
            written["mcp"][NAME]["command"][1],
            crate::opencode_dispatch::SUBCOMMAND
        );
        let plugin = app.opencode_plugin_path().unwrap();
        assert_eq!(
            plugin,
            config.parent().unwrap().join("plugins/agent-relay-mcp.js")
        );
        let source = fs::read_to_string(&plugin).unwrap();
        assert!(source.contains(crate::opencode_dispatch::TICKET_SUBCOMMAND));
        assert!(!source.contains("fixture-only-grant"));
        assert!(
            app.native_proof(ID, Some(&binding.endpoint().unwrap()))
                .unwrap()
                .configured
        );
        let hosted = app.opencode_dispatch_hosted(Some(&binding)).unwrap();
        assert_eq!(hosted.headers["Authorization"], "Bearer fixture-only-grant");
        // A missing plugin needs repair, and repair writes it again.
        fs::remove_file(&plugin).unwrap();
        assert!(
            !app.native_proof(ID, Some(&binding.endpoint().unwrap()))
                .unwrap()
                .configured
        );
        assert!(app.refresh(Some(&binding)).is_empty());
        assert!(plugin.exists());
        // Removing OpenCode takes the plugin out with its entry.
        app.remove_native(ID, Some(&binding.endpoint().unwrap()))
            .unwrap();
        assert!(!plugin.exists());
        assert!(app.opencode_dispatch_hosted(Some(&binding)).is_none());
    }
}
