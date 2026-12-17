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
/// Its arguments are `copilot-mcp --site <s> --workspace <w> --account <a>`,
/// then `--socket <path>` exactly when this build is a site profile build
/// (`socket`), and optionally `--dev`, in that order. A build installed beside
/// another (a co-brand profile and the public app) shares Copilot's files, so
/// an entry naming another build's socket is that other build's and is never
/// replaced or removed here. An entry naming no socket is the public app's,
/// except where a profile build's own helper wrote it before profile builds
/// named their socket: its command is exactly this build's helper, at a
/// location the public app's never takes ([`own_helper`]), so the upgrade
/// rewrites it with `--socket` and removal removes it.
pub(super) fn managed_stdio(
    entry: &Value,
    endpoint: Option<&str>,
    helper: Option<&Path>,
    socket: Option<&Path>,
) -> bool {
    let Some(command) = entry["command"].as_str().map(Path::new) else {
        return false;
    };
    if entry["agentRelayManagedBy"] != OWNER
        || entry["type"] != "stdio"
        || entry.get("headers").is_some()
        || !known_helper(command, helper)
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
        || args[0] != "copilot-mcp"
        || args[1] != "--site"
        || args[3] != "--workspace"
        || args[5] != "--account"
    {
        return false;
    }
    let rest = match (&args[7..], socket) {
        (["--socket", named, rest @ ..], Some(own))
            if own.is_absolute() && own.to_str() == Some(*named) =>
        {
            rest
        }
        (rest, None) => rest,
        // A rest starting with another build's `--socket` fails below.
        (rest, Some(own)) if own.is_absolute() && own_helper(command, helper) => rest,
        _ => return false,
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
        && (current_helper(path, current)
            || current
                .is_some_and(|current| crate::install::versions::same_install_core(path, current))
            || public_helper(path))
}

/// `path` is `current`, this build's helper, by name or as the same file.
fn current_helper(path: &Path, current: Option<&Path>) -> bool {
    current == Some(path)
        || current.is_some_and(|current| same_file::is_same_file(path, current).unwrap_or(false))
}

/// Where Agent Relay's own builds keep their helper. A site profile build
/// named "Agent Relay" has its Mac helper at the public app's path too.
fn public_helper(path: &Path) -> bool {
    [
        ".local/bin/agent-relay-probe",
        ".local/bin/agent-relay-probe.exe",
        ".agentworkforce/desktop/bin/agent-relay-probe",
        ".agentworkforce/desktop/bin/agent-relay-probe.exe",
        "Agent Relay.app/Contents/Helpers/Agent Relay Helper",
        "Agent Relay Dev.app/Contents/Helpers/Agent Relay Helper",
    ]
    .iter()
    .any(|suffix| path.ends_with(suffix))
}

/// `path` is exactly this build's helper, and neither is at a location the
/// public app's helper takes, where the two builds could not be told apart.
/// Only a Mac site profile build with its own product name passes: one named
/// "Agent Relay" never adopts. Linux and Windows builds run every profile's
/// core on the default socket, so they never have a session socket to adopt
/// an entry for.
fn own_helper(path: &Path, current: Option<&Path>) -> bool {
    current.is_some_and(|current| {
        path.is_absolute()
            && current.is_absolute()
            && !public_helper(path)
            && !public_helper(current)
            && current_helper(path, Some(current))
    })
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
                self.file.socket(),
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
