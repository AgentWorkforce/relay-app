//! In-memory rollback for the two Copilot JSON files. No credential backup is
//! written to disk, and concurrent foreign configuration is never overwritten.
use super::*;

// Copilot's per-server timeout is milliseconds. Leave room for the bridge's
// bounded 140-second socket response, including live signature verification.
pub(super) const TIMEOUT_MS: u64 = 180_000;

/// Shipped HTTP entries carry this owner header. A service URL or alias alone
/// is not permission to migrate a person's hand-written VS Code server.
pub(super) fn managed_legacy(entry: &Value) -> bool {
    owned_http(entry) || (entry.get("url").is_none() && recognized::json(entry, None, None))
}

/// A legacy managed command remains removable after a normal app update.
/// A marker alone never makes an arbitrary command an owned configuration.
pub(super) fn managed_stdio(entry: &Value, endpoint: Option<&str>, helper: Option<&Path>) -> bool {
    if entry["agentRelayManagedBy"] != OWNER
        || entry["type"] != "stdio"
        || entry.get("headers").is_some()
        || !entry["command"]
            .as_str()
            .is_some_and(|p| known_helper(Path::new(p), helper))
    {
        return false;
    }
    let Some(args) = entry["args"]
        .as_array()
        .and_then(|a| a.iter().map(Value::as_str).collect::<Option<Vec<_>>>())
    else {
        return false;
    };
    if !matches!(args.len(), 7 | 8)
        || args[0] != "copilot-mcp"
        || args[1] != "--site"
        || args[3] != "--workspace"
        || args[5] != "--account"
        || (args.len() == 8 && args[7] != "--dev")
    {
        return false;
    }
    let binding = super::super::Binding {
        site_url: args[2].into(),
        workspace_id: args[4].into(),
        account_id: args[6].into(),
    };
    binding
        .endpoint()
        .is_some_and(|url| endpoint.is_none_or(|expected| expected == url))
}

/// Cursor's `cursor-mcp` entry: exactly a known helper and its arguments,
/// `cursor-mcp --site <s> --workspace <w> --account <a>`, then optionally
/// `--socket <path>` (a site profile build's) and `--dev`, in that order.
pub(super) fn managed_cursor_stdio(
    entry: &Value,
    endpoint: Option<&str>,
    helper: Option<&Path>,
) -> bool {
    if entry.as_object().is_none_or(|object| {
        object.len() != 2 || !object.contains_key("command") || !object.contains_key("args")
    }) || !entry["command"]
        .as_str()
        .is_some_and(|p| known_helper(Path::new(p), helper))
    {
        return false;
    }
    let Some(args) = entry["args"]
        .as_array()
        .and_then(|a| a.iter().map(Value::as_str).collect::<Option<Vec<_>>>())
    else {
        return false;
    };
    if args.len() < 7
        || args[0] != "cursor-mcp"
        || args[1] != "--site"
        || args[3] != "--workspace"
        || args[5] != "--account"
    {
        return false;
    }
    let rest = &args[7..];
    let rest = match rest {
        ["--socket", socket, rest @ ..] if Path::new(socket).is_absolute() => rest,
        _ => rest,
    };
    if !matches!(rest, [] | ["--dev"]) {
        return false;
    }
    let binding = super::super::Binding {
        site_url: args[2].into(),
        workspace_id: args[4].into(),
        account_id: args[6].into(),
    };
    binding
        .endpoint()
        .is_some_and(|url| endpoint.is_none_or(|expected| expected == url))
}

/// OpenCode's per-request timeout for its `opencode-mcp` entry, in
/// milliseconds: longer than the helper's 75-second wait for Core, which
/// covers putting a new chat on the relay. OpenCode's default is 5 seconds.
pub(super) const OPENCODE_TIMEOUT_MS: u64 = 80_000;

/// OpenCode 1.x's `opencode-mcp` entry: `{"type":"local","command":[…],
/// "enabled":true,"timeout":…}`, its command exactly a known helper and
/// `opencode-mcp --site <s> --workspace <w> --account <a>`, then optionally
/// `--socket <path>` and `--dev`, in that order. It carries no credential.
pub(super) fn managed_opencode_stdio(
    entry: &Value,
    endpoint: Option<&str>,
    helper: Option<&Path>,
) -> bool {
    let Some(object) = entry.as_object() else {
        return false;
    };
    // Only the timeout Agent Relay has ever written (since d55dc05f) is
    // its own: an entry with any other timeout was written by a person.
    // Also the same entry in OpenCode 2's words (`disabled: false` and
    // `timeout: {"execution": …}`), as an unreleased build of this repair
    // could leave it, so removal and repair still take it out.
    let v1_words = entry["enabled"] == true && entry["timeout"] == OPENCODE_TIMEOUT_MS;
    let v2_words = entry["disabled"] == false
        && entry["timeout"] == serde_json::json!({ "execution": OPENCODE_TIMEOUT_MS });
    if object.len() != 4 || entry["type"] != "local" || !(v1_words || v2_words) {
        return false;
    }
    let Some(command) = entry["command"]
        .as_array()
        .and_then(|a| a.iter().map(Value::as_str).collect::<Option<Vec<_>>>())
    else {
        return false;
    };
    let [program, args @ ..] = command.as_slice() else {
        return false;
    };
    if !known_helper(Path::new(program), helper)
        || args.len() < 7
        || args[0] != crate::opencode_dispatch::SUBCOMMAND
        || args[1] != "--site"
        || args[3] != "--workspace"
        || args[5] != "--account"
    {
        return false;
    }
    let rest = match &args[7..] {
        ["--socket", socket, rest @ ..] if Path::new(socket).is_absolute() => rest,
        rest => rest,
    };
    if !matches!(rest, [] | ["--dev"]) {
        return false;
    }
    let binding = super::super::Binding {
        site_url: args[2].into(),
        workspace_id: args[4].into(),
        account_id: args[6].into(),
    };
    binding
        .endpoint()
        .is_some_and(|url| endpoint.is_none_or(|expected| expected == url))
}

/// Antigravity's managed stdio entry carries no bearer, and must name this
/// helper and its exact account binding before it can be replaced or removed.
pub(super) fn managed_antigravity_stdio(
    entry: &Value,
    endpoint: Option<&str>,
    helper: Option<&Path>,
) -> bool {
    if entry.as_object().is_none_or(|object| {
        let has_eager_tools =
            object.get("tools") == Some(&serde_json::json!({"join_relay":{"eager":true}}));
        (object.len() != 2 && !(object.len() == 3 && has_eager_tools))
            || !object.contains_key("command")
            || !object.contains_key("args")
    }) || !entry["command"]
        .as_str()
        .is_some_and(|p| known_helper(Path::new(p), helper))
    {
        return false;
    }
    let Some(args) = entry["args"]
        .as_array()
        .and_then(|a| a.iter().map(Value::as_str).collect::<Option<Vec<_>>>())
    else {
        return false;
    };
    if args.len() < 7
        || args[0] != "antigravity-mcp"
        || args[1] != "--site"
        || args[3] != "--workspace"
        || args[5] != "--account"
    {
        return false;
    }
    let rest = match &args[7..] {
        ["--socket", socket, rest @ ..] if Path::new(socket).is_absolute() => rest,
        rest => rest,
    };
    if !matches!(rest, [] | ["--dev"]) {
        return false;
    }
    let binding = super::super::Binding {
        site_url: args[2].into(),
        workspace_id: args[4].into(),
        account_id: args[6].into(),
    };
    binding
        .endpoint()
        .is_some_and(|url| endpoint.is_none_or(|expected| expected == url))
}

fn known_helper(path: &Path, current: Option<&Path>) -> bool {
    path.is_absolute()
        && (current == Some(path)
            || current
                .is_some_and(|current| same_file::is_same_file(path, current).unwrap_or(false))
            || [
                ".local/bin/agent-relay-probe",
                ".local/bin/agent-relay-probe.exe",
                ".agentworkforce/desktop/bin/agent-relay-probe",
                ".agentworkforce/desktop/bin/agent-relay-probe.exe",
                "Agent Relay.app/Contents/Helpers/Agent Relay Helper",
                "Agent Relay Dev.app/Contents/Helpers/Agent Relay Helper",
            ]
            .iter()
            .any(|suffix| path.ends_with(suffix)))
}

/// Only the executable spelling may vary; all other managed entry fields
/// still have to match, including the binding and every argument. Copilot's
/// helper entry and Cursor's (which has no `type`) both compare this way.
pub(super) fn entry_matches(actual: &Value, expected: &Value) -> bool {
    if actual == expected {
        return true;
    }
    let (Some(actual_path), Some(expected_path)) =
        (actual["command"].as_str(), expected["command"].as_str())
    else {
        return false;
    };
    if !Path::new(actual_path).is_absolute()
        || !Path::new(expected_path).is_absolute()
        || !same_file::is_same_file(actual_path, expected_path).unwrap_or(false)
    {
        return false;
    }
    let mut normalized = actual.clone();
    normalized["command"] = expected["command"].clone();
    &normalized == expected
}

pub(crate) struct CopilotBackup {
    file: ProviderFile,
    original: String,
}
impl ProviderFile {
    pub(crate) fn copilot_backup(&self, hosted: &HostedConfig) -> Result<CopilotBackup> {
        if !matches!(self.provider, Provider::Copilot | Provider::CopilotHarness) {
            return Err("Expected a Copilot configuration file".into());
        }
        if !hosted.valid() {
            return Err("Invalid hosted MCP authentication configuration".into());
        }
        let original = self.read()?;
        self.render(&original, Some(hosted), Some(&hosted.endpoint))?;
        Ok(CopilotBackup {
            file: self.clone(),
            original,
        })
    }
}
impl CopilotBackup {
    pub(crate) fn restore(&self, hosted: &HostedConfig) -> Result<()> {
        let current = self.file.read()?;
        let replacement = if current
            == self
                .file
                .render(&self.original, Some(hosted), Some(&hosted.endpoint))?
        {
            self.original.clone()
        } else {
            json_document::restore_copilot(
                self.file.provider,
                &current,
                &self.original,
                hosted,
                self.file.helper_for(Some(hosted)),
            )?
        };
        if replacement == current {
            return Ok(());
        }
        files::update(&self.file.path, |observed| {
            (observed == current).then_some(replacement.clone())
        })
        .map_err(|_| "Cannot roll back Copilot configuration".to_string())?;
        if self.file.read()? != replacement {
            return Err("Copilot configuration changed during rollback; repair is required".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
