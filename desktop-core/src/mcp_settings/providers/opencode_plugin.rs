//! Agent Relay's OpenCode 1.x MCP attestation plugin
//! (`crate::opencode_dispatch`): written into OpenCode's `plugins` folder
//! beside the `opencode-mcp` entry, and removed with it. It names this
//! build's probe and the entry's binding, never a credential. A file of that
//! name without Agent Relay's marker is never replaced or removed.
use super::{files, private_fs, safe_parent, CopilotStdio, Result};
use std::{fs, path::Path};

const SOURCE: &str = include_str!("extensions/opencode-agent-relay-mcp.js");
/// The first line of every plugin Agent Relay writes.
const MARKER: &str = "// AGENT_RELAY_OPENCODE_MCP_V1\n";
/// The plugin's file in OpenCode's `plugins` folder.
pub(crate) const FILE: &str = "agent-relay-mcp.js";
const _: () = assert!(SOURCE.len() > MARKER.len());

/// The plugin for `stdio`, the helper OpenCode's entry runs.
pub(crate) fn rendered(stdio: &CopilotStdio) -> Result<String> {
    let probe = stdio
        .command
        .to_str()
        .filter(|_| stdio.command.is_absolute())
        .ok_or("Agent Relay's command-line helper path cannot be written into OpenCode")?;
    let args = crate::opencode_dispatch::ticket_arguments(&stdio.args);
    let probe = serde_json::to_string(probe).map_err(|_| "Invalid helper path")?;
    let args = serde_json::to_string(&args).map_err(|_| "Invalid helper arguments")?;
    Ok(SOURCE
        .replacen("__PROBE__", &probe, 1)
        .replacen("__ARGS__", &args, 1))
}

fn read(path: &Path) -> Result<Option<String>> {
    safe_parent(path)?;
    match fs::symlink_metadata(path) {
        Ok(meta)
            if meta.is_file()
                && private_fs::owned_by_current_user(&meta)
                && private_fs::private_to_owner(&meta, 0o022)
                && meta.len() <= 1 << 20 =>
        {
            fs::read_to_string(path)
                .map(Some)
                .map_err(|_| "Cannot read the OpenCode plugin".into())
        }
        Ok(_) => Err(
            "The OpenCode plugin must be a small owned regular file without shared write access"
                .into(),
        ),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err("Cannot inspect the OpenCode plugin".into()),
    }
}

fn ours(text: &str) -> bool {
    text.starts_with(MARKER)
}

/// Writes the plugin for `stdio` at `path`, unless a plugin of that name
/// that is not Agent Relay's is there.
pub(crate) fn install(path: &Path, stdio: &CopilotStdio) -> Result<()> {
    let next = rendered(stdio)?;
    let current = read(path)?;
    if current.as_deref().is_some_and(|text| !ours(text)) {
        return Err(format!("A different OpenCode plugin already uses {FILE}"));
    }
    if current.as_deref() == Some(next.as_str()) {
        return Ok(());
    }
    let previous = current.unwrap_or_default();
    files::update(path, |observed| {
        (observed == previous).then(|| next.clone())
    })
    .map_err(|_| "Cannot write the OpenCode plugin".to_string())?;
    if read(path)?.as_deref() != Some(next.as_str()) {
        return Err("The OpenCode plugin changed while installing; retry installation".into());
    }
    Ok(())
}

/// Removes Agent Relay's plugin at `path`; anything else stays.
pub(crate) fn remove(path: &Path) -> Result<()> {
    match read(path) {
        Ok(Some(text)) if ours(&text) => match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(_) => Err("Cannot remove the OpenCode plugin".into()),
        },
        Ok(_) => Ok(()),
        // Not a file Agent Relay wrote, so not one to remove.
        Err(_) => Ok(()),
    }
}

/// Whether Agent Relay's plugin for `stdio` is at `path`, as it writes it.
pub(crate) fn ready(path: &Path, stdio: &CopilotStdio) -> bool {
    matches!((read(path), rendered(stdio)), (Ok(Some(current)), Ok(next)) if current == next)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn stdio(probe: &str) -> CopilotStdio {
        CopilotStdio {
            command: PathBuf::from(probe),
            args: vec![
                crate::opencode_dispatch::SUBCOMMAND.into(),
                "--site".into(),
                "https://agentrelay.example".into(),
                "--workspace".into(),
                "w".into(),
                "--account".into(),
                "a".into(),
            ],
        }
    }

    #[test]
    fn the_plugin_names_the_probe_and_ticket_command_as_json_literals() {
        // An absolute path on every platform: `/Applications/…` is not one
        // on Windows, where `rendered` refuses it.
        #[cfg(windows)]
        let (probe, literal) = (
            r#"C:\Program Files\Agent Relay\Agent "Relay" Helper.exe"#,
            r#"const PROBE = "C:\\Program Files\\Agent Relay\\Agent \"Relay\" Helper.exe";"#,
        );
        #[cfg(not(windows))]
        let (probe, literal) = (
            r#"/Applications/Agent Relay.app/Contents/Helpers/Agent "Relay" Helper"#,
            r#"const PROBE = "/Applications/Agent Relay.app/Contents/Helpers/Agent \"Relay\" Helper";"#,
        );
        let text = rendered(&stdio(probe)).unwrap();
        assert!(text.starts_with(MARKER));
        assert!(!text.contains("__PROBE__") && !text.contains("__ARGS__"));
        assert!(text.contains(literal), "{text}");
        assert!(text.contains(r#"const ARGS = ["opencode-mcp-ticket","--site","https://agentrelay.example","--workspace","w","--account","a"];"#));
        assert!(rendered(&stdio("relative/probe")).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn install_replaces_only_its_own_plugin_and_remove_leaves_others() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("plugins").join(FILE);
        let helper = stdio("/opt/relay/agent-relay-probe");
        assert!(!ready(&path, &helper));
        install(&path, &helper).unwrap();
        assert!(ready(&path, &helper));
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o077, 0);
        // A new build's probe rewrites it.
        let moved = stdio("/opt/relay2/agent-relay-probe");
        assert!(!ready(&path, &moved));
        install(&path, &moved).unwrap();
        assert!(ready(&path, &moved));
        remove(&path).unwrap();
        assert!(!path.exists());
        remove(&path).unwrap();
        // Someone else's file of the same name is never touched.
        fs::write(&path, "export default {}\n").unwrap();
        assert!(install(&path, &helper).is_err());
        remove(&path).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "export default {}\n");
    }
}
