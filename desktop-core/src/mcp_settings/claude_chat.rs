//! Claude Desktop's separately selected, credential-free native MCP helper.
use super::*;

pub(super) const ID: &str = "claude-chat";

impl Installer {
    pub(super) fn claude_chat_path(&self) -> Option<PathBuf> {
        #[cfg(target_os = "macos")]
        {
            Some(
                self.home
                    .join("Library/Application Support/Claude/claude_desktop_config.json"),
            )
        }
        #[cfg(windows)]
        {
            if self.helper.development_scope() {
                return None;
            }
            crate::claude_desktop::native_config_path(&self.home)
        }
        #[cfg(not(any(target_os = "macos", windows)))]
        {
            None
        }
    }

    pub(super) fn claude_chat_server(&self) -> String {
        format!("{}-native-chat", self.server())
    }

    pub(crate) fn claude_chat_arguments(&self, binding: &Binding) -> Vec<String> {
        let mut arguments = crate::claude_chat_identity::helper_arguments(
            &binding.site_url,
            &binding.workspace_id,
            &binding.account_id,
            self.copilot_development(),
        );
        // A site profile never borrows the default installation's pointer.
        if let Some(socket) = self.helper.session_socket() {
            arguments.push("--socket".into());
            arguments.push(socket.to_string_lossy().into_owned());
        }
        arguments
    }

    fn claude_chat_entry(&self, binding: &Binding) -> Value {
        json!({
            "command": self.copilot_helper(),
            "args": self.claude_chat_arguments(binding),
        })
    }

    pub(crate) fn claude_chat_selected(&self, binding: &Binding) -> bool {
        self.selection()
            .ok()
            .flatten()
            .is_some_and(|ids| ids.iter().any(|id| id == ID))
            && self.claude_chat_proof(Some(binding)).1
    }

    pub(super) fn install_claude_chat(&self, binding: &Binding) -> Result<(), String> {
        if self.helper.development_scope() {
            return Err(
                "Native Claude Chat setup is unavailable in private development profiles.".into(),
            );
        }
        let path = self.claude_chat_path().ok_or(configuration_unavailable())?;
        if !self.helper.ensure() || !self.helper.usable() {
            return Err(
                "Agent Relay's native helper is unavailable. Repair Agent Relay, then try again."
                    .into(),
            );
        }
        let name = self.claude_chat_server();
        let entry = self.claude_chat_entry(binding);
        let helper = self.copilot_helper();
        files::update(&path, |text| render(text, &name, Some(&entry), &helper))
            .map_err(|_| "Claude Desktop configuration could not be saved.".to_string())?;
        if self.claude_chat_proof(Some(binding)).1 {
            Ok(())
        } else {
            Err("Claude Desktop has a conflicting or invalid MCP entry. Existing configuration was preserved.".into())
        }
    }

    pub(super) fn remove_claude_chat(&self) -> Result<(), String> {
        let path = self.claude_chat_path().ok_or(configuration_unavailable())?;
        if !path.exists() {
            return Ok(());
        }
        files::update(&path, |text| {
            render(
                text,
                &self.claude_chat_server(),
                None,
                &self.copilot_helper(),
            )
        })
        .map_err(|_| "Claude Desktop configuration could not be saved.".to_string())?;
        if self.claude_chat_proof(None).0 {
            Err("The native Claude Chat entry could not be removed.".into())
        } else {
            Ok(())
        }
    }

    pub(super) fn claude_chat_proof(&self, binding: Option<&Binding>) -> (bool, bool) {
        let Some(path) = self.claude_chat_path() else {
            return (false, false);
        };
        let Some(root) = fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        else {
            return (false, false);
        };
        let entry = &root["mcpServers"][self.claude_chat_server()];
        let present = owned(entry, &self.copilot_helper());
        let configured =
            binding.is_some_and(|binding| present && *entry == self.claude_chat_entry(binding));
        (present, configured)
    }
}

fn configuration_unavailable() -> &'static str {
    if cfg!(any(target_os = "macos", windows)) {
        "Claude Desktop's configuration is unavailable or ambiguous. No configuration was changed. Check your Claude Desktop profiles, then try again."
    } else {
        "Native Claude Chat is unavailable on this platform."
    }
}

fn owned(entry: &Value, helper: &Path) -> bool {
    entry["command"].as_str() == helper.to_str() && entry["args"][0] == "claude-chat-mcp"
}

fn render(text: &str, name: &str, entry: Option<&Value>, helper: &Path) -> Option<String> {
    let mut root = if text.trim().is_empty() {
        json!({})
    } else {
        serde_json::from_str::<Value>(text).ok()?
    };
    let servers = root
        .as_object_mut()?
        .entry("mcpServers")
        .or_insert_with(|| json!({}))
        .as_object_mut()?;
    if servers.get(name).is_some_and(|old| !owned(old, helper)) {
        return None;
    }
    let before = servers.clone();
    match entry {
        Some(entry) => {
            servers.insert(name.into(), entry.clone());
        }
        None => {
            servers.remove(name);
        }
    }
    if before == *servers {
        return None;
    }
    Some(format!("{}\n", serde_json::to_string_pretty(&root).ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preserves_preferences_and_other_servers_and_refuses_foreign_entry() {
        let helper = Path::new("/fixture/Agent Relay Helper");
        let entry =
            json!({"command":helper,"args":["claude-chat-mcp","--site","https://relay.example"]});
        let text = r#"{"preferences":{"theme":"dark"},"mcpServers":{"other":{"command":"other"}}}"#;
        let installed = render(text, "relay-native-chat", Some(&entry), helper).unwrap();
        let value: Value = serde_json::from_str(&installed).unwrap();
        assert_eq!(value["preferences"]["theme"], "dark");
        assert_eq!(value["mcpServers"]["other"]["command"], "other");
        assert!(render(&installed, "relay-native-chat", Some(&entry), helper).is_none());
        let removed = render(&installed, "relay-native-chat", None, helper).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&removed).unwrap(),
            serde_json::from_str::<Value>(text).unwrap()
        );
        assert!(render(
            r#"{"mcpServers":{"relay-native-chat":{"command":"foreign"}}}"#,
            "relay-native-chat",
            Some(&entry),
            helper
        )
        .is_none());
        assert!(render("invalid", "relay-native-chat", Some(&entry), helper).is_none());
    }
}
