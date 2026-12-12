//! Person-authorized, account/workspace-scoped setup state. The bridge method
//! must apply person_guard before invoking this module. Provider grants and
//! all existing messaging/full-access/capture/upload choices stay elsewhere.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::Path,
};
const MAX_CONFIG: u64 = 2 * 1024 * 1024;
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scope {
    pub site: String,
    pub workspace: String,
    pub account: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Choice {
    version: u8,
    pub enabled: bool,
    /// None follows the connected-provider default (on). An explicit off is
    /// retained across repair, disconnect/reconnect, and workspace changes.
    #[serde(default)]
    pub preference: Option<bool>,
    pub scope: Scope,
    pub generation: String,
    pub entry: Value,
    /// Exact predecessor entries retained until a registry transaction completes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    owned_entries: Vec<Value>,
}
impl Choice {
    pub fn new(scope: Scope, generation: &str, entry: Value) -> io::Result<Self> {
        if generation.is_empty()
            || generation.len() > 128
            || !generation
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
            || entry["id"]
                .as_str()
                .is_none_or(|id| !id.starts_with("agent-relay-devin-"))
        {
            return Err(invalid("Invalid managed Devin choice"));
        }
        Ok(Self {
            version: 2,
            enabled: false,
            preference: None,
            scope,
            generation: generation.into(),
            entry,
            owned_entries: Vec::new(),
        })
    }
    fn valid(&self) -> bool {
        self.version == 2
            && self.owned_entries.len() <= 16
            && self
                .owned_entries
                .iter()
                .all(|entry| entry["id"] == self.entry["id"])
            && !self.generation.is_empty()
            && self.generation.len() <= 128
            && self
                .generation
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
            && self.entry["id"].as_str().is_some_and(|id| {
                id.starts_with("agent-relay-devin-") && id.len() > 18 && id.len() <= 128
            })
            && [&self.scope.site, &self.scope.workspace, &self.scope.account]
                .iter()
                .all(|s| !s.is_empty() && s.len() <= 1024)
    }
    pub fn admits(&self, scope: &Scope, generation: &str) -> bool {
        self.valid()
            && self.enabled
            && self.preference != Some(false)
            && self.scope == *scope
            && self.generation == generation
    }
}
fn invalid(s: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, s)
}
pub fn entry(id: &str, command: &Path, args: &[String]) -> Value {
    let binary = json!({"archive":"","cmd":command,"args":args});
    json!({"id":id,"name":"Relay-enabled Devin","version":"1.0.0","description":"Incoming Relay messages can start work while this chat, Devin and Agent Relay remain open.","authors":["Agent Relay"],"license":"FSL-1.1-ALv2","distribution":{"binary":{"darwin-aarch64":binary,"darwin-x86_64":binary}}})
}
/// `previous` is the exact entry retained by this installation, not an ID
/// prefix or another agent's claim of ownership. Team/built-in entries are
/// never candidates for replacement, even when their command looks similar.
fn registry(
    current: Option<&[u8]>,
    desired: &Choice,
    previous: Option<&Choice>,
    enabled: bool,
) -> io::Result<Vec<u8>> {
    let mut root: Value = match current {
        None => json!({"version":"1.0.0","agents":[],"extensions":[]}),
        Some(bytes) => serde_json::from_slice(bytes)
            .map_err(|_| invalid("Devin registry is not valid JSON"))?,
    };
    if root["version"] != "1.0.0" {
        return Err(invalid("Unsupported Devin registry version"));
    }
    let agents = root["agents"]
        .as_array_mut()
        .ok_or_else(|| invalid("Devin registry has no agents list"))?;
    let id = desired.entry["id"]
        .as_str()
        .ok_or_else(|| invalid("Invalid managed Devin entry"))?;
    let matching: Vec<_> = agents
        .iter()
        .enumerate()
        .filter(|(_, v)| v["id"].as_str() == Some(id))
        .map(|(i, _)| i)
        .collect();
    if matching.len() > 1 {
        return Err(invalid("Devin registry has duplicate managed IDs"));
    }
    if let Some(index) = matching.first().copied() {
        let ours = previous.is_some_and(|old| {
            old.valid()
                && (old.entry == agents[index] || old.owned_entries.contains(&agents[index]))
        });
        if !ours && agents[index] != desired.entry {
            return Err(invalid(
                "This Devin registry entry was changed outside Agent Relay",
            ));
        }
        if enabled {
            agents[index] = desired.entry.clone();
        } else {
            agents.remove(index);
        }
    } else if enabled {
        agents.push(desired.entry.clone());
    }
    serde_json::to_vec_pretty(&root).map_err(io::Error::other)
}
fn owned_file(path: &Path) -> io::Result<Option<File>> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
        if !meta.is_file()
            || meta.uid() != agent_relay_node::relay::peer::current_uid()
            || meta.mode() & 0o022 != 0
            || meta.len() > MAX_CONFIG
        {
            return Err(invalid("Devin setup file is not privately owned"));
        }
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW)
            .open(path)?;
        let opened = file.metadata()?;
        if opened.dev() != meta.dev() || opened.ino() != meta.ino() {
            return Err(invalid("Devin setup file changed"));
        }
        Ok(Some(file))
    }
    #[cfg(windows)]
    {
        let _ = (meta, path);
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Devin automatic wake-up is unavailable on Windows",
        ))
    }
}
fn read(path: &Path) -> io::Result<Option<Vec<u8>>> {
    let Some(file) = owned_file(path)? else {
        return Ok(None);
    };
    let mut bytes = Vec::new();
    file.take(MAX_CONFIG + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_CONFIG {
        return Err(invalid("Devin setup file exceeds limit"));
    }
    Ok(Some(bytes))
}
fn sync(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        File::open(path)?.sync_all()
    }
    #[cfg(windows)]
    {
        let _ = path;
        Ok(())
    }
}
fn directory(path: &Path) -> io::Result<()> {
    // Callers supply an installation-owned settings directory or the explicit
    // local ACP registry directory, never the team registry location.
    let created = match fs::symlink_metadata(path) {
        Ok(_) => false,
        Err(e) if e.kind() == io::ErrorKind::NotFound => true,
        Err(e) => return Err(e),
    };
    fs::create_dir_all(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let m = fs::symlink_metadata(path)?;
        if !m.is_dir()
            || m.uid() != agent_relay_node::relay::peer::current_uid()
            || m.mode() & 0o022 != 0
        {
            return Err(invalid("Devin setup directory is not privately owned"));
        }
        if created {
            fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
        }
    }
    Ok(())
}
fn replace(
    path: &Path,
    original: Option<&[u8]>,
    replacement: &[u8],
    backup: bool,
) -> io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| invalid("Invalid Devin setup path"))?;
    directory(parent)?;
    if read(path)?.as_deref() != original {
        return Err(io::Error::new(
            io::ErrorKind::WouldBlock,
            "Devin configuration changed; retry setup",
        ));
    }
    if backup {
        if let Some(bytes) = original {
            let mut saved = tempfile::Builder::new()
                .prefix("registry.agent-relay-backup-")
                .suffix(".json")
                .tempfile_in(parent)?;
            private_mode(saved.path())?;
            saved.write_all(bytes)?;
            saved.as_file().sync_all()?;
            saved.keep().map_err(|e| e.error)?;
            sync(parent)?;
        }
    }
    let mut temporary = tempfile::NamedTempFile::new_in(parent)?;
    private_mode(temporary.path())?;
    temporary.write_all(replacement)?;
    temporary.as_file().sync_all()?;
    if read(path)?.as_deref() != original {
        return Err(io::Error::new(
            io::ErrorKind::WouldBlock,
            "Devin configuration changed; retry setup",
        ));
    }
    temporary.persist(path).map_err(|e| e.error)?;
    sync(parent)
}
fn private_mode(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))
    }
    #[cfg(windows)]
    {
        let _ = path;
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Devin automatic wake-up is unavailable on Windows",
        ))
    }
}
pub fn load(path: &Path) -> io::Result<Option<Choice>> {
    read(path)?
        .map(|bytes| {
            let choice = serde_json::from_slice::<Choice>(&bytes)
                .map_err(|_| invalid("Devin wake-up choice is unreadable"))?;
            choice
                .valid()
                .then_some(choice)
                .ok_or_else(|| invalid("Devin wake-up choice is invalid"))
        })
        .transpose()
}
pub fn registry_matches(path: &Path, entry: &Value) -> io::Result<bool> {
    let Some(bytes) = read(path)? else {
        return Ok(false);
    };
    let root: Value =
        serde_json::from_slice(&bytes).map_err(|_| invalid("Devin registry is not valid JSON"))?;
    Ok(root["version"] == "1.0.0"
        && root["agents"].as_array().is_some_and(|agents| {
            agents.iter().filter(|v| v["id"] == entry["id"]).count() == 1
                && agents.iter().any(|v| v == entry)
        }))
}
/// A connected provider defaults to wake on once its managed registry entry
/// is prepared. An explicit preference remains in force through later repair
/// or reconnection. Pause/Stop and provider permission choices are independent.
/// Off is persisted before any registry change; interrupted setup fails closed.
/// Changing an explicit preference requires the normal person-control guard;
/// provider installation follows the existing connection authorization.
#[cfg(test)]
pub fn configure(
    state: &Path,
    local_registry: &Path,
    desired: Choice,
    installed: bool,
    preference: Option<bool>,
) -> io::Result<Choice> {
    configure_with(state, Some(local_registry), installed, preference, |_| {
        Ok(desired)
    })
}

/// Select the generation and entry under the same lock used to publish them.
/// A pending transaction retains both sides of an interrupted registry repair.
pub fn configure_with(
    state: &Path,
    local_registry: Option<&Path>,
    installed: bool,
    preference: Option<bool>,
    select: impl FnOnce(Option<&Choice>) -> io::Result<Choice>,
) -> io::Result<Choice> {
    let _lock = setup_lock(state)?;
    let original = read(state)?;
    let previous = load(state)?;
    let mut desired = select(previous.as_ref())?;
    if !desired.valid() {
        return Err(invalid("Invalid managed Devin choice"));
    }
    desired.preference = preference.or_else(|| previous.as_ref().and_then(|old| old.preference));
    if let Some(old) = previous
        .as_ref()
        .filter(|old| completed(old, &desired, local_registry, installed))
    {
        return Ok(old.clone());
    }
    retain_predecessors(&mut desired, previous.as_ref())?;
    // Publish the successor and ownership proof BEFORE mutating the registry.
    // A restart can now recognize either the old entry or its owned successor.
    let stopped = serde_json::to_vec(&desired).map_err(io::Error::other)?;
    replace(state, original.as_deref(), &stopped, false)?;
    if let Some(path) = local_registry {
        update_registry(path, &desired, installed)?;
    }
    desired.enabled = installed && desired.preference != Some(false);
    if local_registry.is_some() {
        desired.owned_entries.clear();
    }
    replace(
        state,
        Some(&stopped),
        &serde_json::to_vec(&desired).map_err(io::Error::other)?,
        false,
    )?;
    Ok(desired)
}
fn setup_lock(state: &Path) -> io::Result<File> {
    if cfg!(windows) {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Devin automatic wake-up is unavailable on Windows",
        ));
    }
    let parent = state
        .parent()
        .ok_or_else(|| invalid("Invalid Devin choice path"))?;
    directory(parent)?;
    let lock_path = state.with_extension("lock");
    let _ = owned_file(&lock_path)?;
    let mut options = OpenOptions::new();
    options.create(true).truncate(false).read(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW).mode(0o600);
    }
    let lock = options.open(&lock_path)?;
    fs2::FileExt::lock_exclusive(&lock)?;
    // Validate the opened lock as well as the name checked before opening it.
    let opened = lock.metadata()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if !opened.is_file()
            || opened.uid() != agent_relay_node::relay::peer::current_uid()
            || opened.mode() & 0o077 != 0
        {
            return Err(invalid("Devin setup lock is not privately owned"));
        }
    }
    Ok(lock)
}

fn completed(
    old: &Choice,
    desired: &Choice,
    local_registry: Option<&Path>,
    installed: bool,
) -> bool {
    installed
        && old.scope == desired.scope
        && old.generation == desired.generation
        && old.entry == desired.entry
        && old.preference == desired.preference
        && old.enabled == (desired.preference != Some(false))
        && old.owned_entries.is_empty()
        && local_registry
            .is_some_and(|path| registry_matches(path, &desired.entry).unwrap_or(false))
}

fn retain_predecessors(desired: &mut Choice, previous: Option<&Choice>) -> io::Result<()> {
    desired.enabled = false;
    desired.owned_entries.clear();
    if let Some(old) = previous {
        for entry in std::iter::once(&old.entry).chain(old.owned_entries.iter()) {
            if *entry != desired.entry && !desired.owned_entries.contains(entry) {
                desired.owned_entries.push(entry.clone());
            }
        }
    }
    if !desired.valid() {
        return Err(invalid(
            "Too many interrupted Devin setup transactions; repair required",
        ));
    }
    Ok(())
}

fn update_registry(path: &Path, desired: &Choice, installed: bool) -> io::Result<()> {
    let before = read(path)?;
    if before.is_none() && !installed {
        return Ok(());
    }
    let patched = registry(before.as_deref(), desired, Some(desired), installed)?;
    if before.as_deref() != Some(patched.as_slice()) {
        replace(path, before.as_deref(), &patched, true)?;
    }
    Ok(())
}
#[cfg(test)]
#[path = "setup_tests.rs"]
mod tests;
