//! Device-local opt-in. Only a person control may change this setting.
//! Neither Claude Code preferences nor the standalone CLI environment grant access.
use agent_relay_node::relay::workspace::relay_home;
use std::path::{Path, PathBuf};

pub(crate) const FILE: &str = "claude-cowork.json";

fn file(home: &Path) -> PathBuf {
    relay_home(&|key| std::env::var(key).ok(), home).join(FILE)
}

pub(crate) fn enabled(home: &Path) -> bool {
    home.is_absolute() && std::fs::read(file(home)).is_ok_and(|bytes| bytes == b"true")
}

pub(crate) fn enabled_here() -> bool {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .is_some_and(|home| enabled(Path::new(&home)))
}

pub(crate) fn set(home: &Path, enabled: bool) -> std::io::Result<()> {
    let path = file(home);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    agent_relay_node::platform::fs::write_atomic(&path, if enabled { b"true" } else { b"false" })
}
