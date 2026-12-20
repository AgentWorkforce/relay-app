//! Where each tool keeps its sessions, and writing a new one there.

use super::Tool;
use agent_relay_node::relay::protocol::{ErrorKind, RpcError};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};

/// Claude Code shortens a longer project folder name with a hash of its own.
const MAX_CLAUDE_FOLDER: usize = 200;

pub(crate) struct Homes {
    claude: PathBuf,
    codex: PathBuf,
    claude_set: bool,
    codex_set: bool,
}

impl Homes {
    /// The person's own folders, or the ones their environment names.
    pub(super) fn from_environment() -> Result<Self, RpcError> {
        let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
            .filter(|home| !home.is_empty())
            .ok_or_else(|| {
                RpcError::new(ErrorKind::Internal, "Your home folder could not be found.")
            })?;
        Ok(Self::for_home(Path::new(&home)))
    }

    pub(crate) fn for_home(home: &Path) -> Self {
        let named = |name| std::env::var_os(name).filter(|value| !value.is_empty());
        Self::new(
            home,
            named("CLAUDE_CONFIG_DIR").map(PathBuf::from),
            named("CODEX_HOME").map(PathBuf::from),
        )
    }

    /// The ids of every session either tool has a file for.
    pub(crate) fn session_ids(&self) -> HashSet<String> {
        let mut ids = HashSet::new();
        for (folder, depth) in [
            (self.claude.join("projects"), 1),
            (self.codex.join("sessions"), 3),
            (self.codex.join("archived_sessions"), 0),
        ] {
            collect_ids(&folder, depth, &mut ids);
        }
        ids
    }

    pub(super) fn new(home: &Path, claude: Option<PathBuf>, codex: Option<PathBuf>) -> Self {
        Self {
            claude_set: claude.is_some(),
            codex_set: codex.is_some(),
            claude: claude.unwrap_or_else(|| home.join(".claude")),
            codex: codex.unwrap_or_else(|| home.join(".codex")),
        }
    }

    /// What the tool must run with to find the copy.
    pub(super) fn environment(&self, tool: Tool) -> BTreeMap<String, String> {
        let (set, name, path) = match tool {
            Tool::Claude => (self.claude_set, "CLAUDE_CONFIG_DIR", &self.claude),
            Tool::Codex => (self.codex_set, "CODEX_HOME", &self.codex),
        };
        set.then(|| (name.to_string(), path.to_string_lossy().into_owned()))
            .into_iter()
            .collect()
    }

    pub(super) fn claude_session(&self, cwd: &str, id: &str) -> Result<PathBuf, RpcError> {
        // Claude Code replaces each UTF-16 unit that is not a letter or digit.
        let folder: String = cwd
            .encode_utf16()
            .map(|unit| match u8::try_from(unit) {
                Ok(byte) if byte.is_ascii_alphanumeric() => byte as char,
                _ => '-',
            })
            .collect();
        if folder.len() > MAX_CLAUDE_FOLDER {
            return Err(RpcError::invalid_params(
                "The project folder's path is too long. Continue this session in a folder with a shorter path.",
            ));
        }
        Ok(self
            .claude
            .join("projects")
            .join(folder)
            .join(format!("{id}.jsonl")))
    }

    pub(super) fn codex_session(&self, id: &str, now_ms: i64) -> PathBuf {
        let now = chrono::DateTime::from_timestamp_millis(now_ms)
            .unwrap_or_default()
            .with_timezone(&chrono::Local);
        self.codex
            .join("sessions")
            .join(now.format("%Y").to_string())
            .join(now.format("%m").to_string())
            .join(now.format("%d").to_string())
            .join(format!(
                "rollout-{}-{id}.jsonl",
                now.format("%Y-%m-%dT%H-%M-%S")
            ))
    }
}

/// Claude Code names a file `<id>.jsonl`, Codex `rollout-<time>-<id>.jsonl`
/// with a UUID at the end.
fn collect_ids(folder: &Path, depth: usize, ids: &mut HashSet<String>) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        if depth > 0 {
            collect_ids(&path, depth - 1, ids);
        } else if path
            .extension()
            .is_some_and(|extension| extension == "jsonl")
        {
            let Some(name) = path.file_stem().and_then(|name| name.to_str()) else {
                continue;
            };
            let id = name
                .strip_prefix("rollout-")
                .and_then(|rest| rest.len().checked_sub(36).and_then(|at| rest.get(at..)))
                .unwrap_or(name);
            ids.insert(id.to_string());
        }
    }
}

/// The folder as the tool will see it, with links followed.
pub(super) fn project_folder(directory: &str) -> Result<PathBuf, RpcError> {
    let path = Path::new(directory.trim());
    let folder = path
        .is_absolute()
        .then(|| std::fs::canonicalize(path).ok())
        .flatten()
        .filter(|path| path.is_dir())
        .ok_or_else(|| RpcError::invalid_params("Choose the project's folder on this computer."))?;
    // Windows answers with a verbatim path, which the tools do not use.
    #[cfg(windows)]
    if let Some(plain) = folder.to_str().and_then(|path| path.strip_prefix(r"\\?\")) {
        if !plain.starts_with("UNC\\") {
            return Ok(PathBuf::from(plain));
        }
    }
    Ok(folder)
}

pub(super) fn iso_ms(at: i64) -> String {
    chrono::DateTime::from_timestamp_millis(at)
        .unwrap_or_default()
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

/// Writes a whole new file only its owner can read, or nothing. It appears
/// under its name complete, and never replaces another.
pub(super) fn write_new(path: &Path, lines: &[Value]) -> anyhow::Result<()> {
    let folder = path
        .parent()
        .ok_or_else(|| anyhow::anyhow!("the session file has no folder"))?;
    std::fs::create_dir_all(folder)?;
    // tempfile creates it readable by its owner only.
    let mut file = tempfile::Builder::new()
        .prefix(".agent-relay-")
        .suffix(".tmp")
        .tempfile_in(folder)?;
    {
        let mut out = std::io::BufWriter::new(file.as_file_mut());
        for line in lines {
            serde_json::to_writer(&mut out, line)?;
            out.write_all(b"\n")?;
        }
        out.flush()?;
    }
    file.as_file().sync_all()?;
    file.persist_noclobber(path)?;
    Ok(())
}
