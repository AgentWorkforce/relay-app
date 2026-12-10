//! The systemd user unit a per-user install points at its own tree: where
//! it lives and how it is written from the tree's template. Updates write it
//! when they install a version; the service repairs it at start.

#[cfg(unix)]
use super::write_atomically;
#[cfg(unix)]
use std::fs;
use std::io;
use std::path::Path;
#[cfg(unix)]
use std::path::PathBuf;

/// `~/.config/systemd/user/agent-relay.service`, the unit a per-user install
/// points at its tree.
#[cfg(unix)]
pub fn default_unit_path(home: &Path) -> PathBuf {
    home.join(".config/systemd/user/agent-relay.service")
}

/// Writes the systemd user unit at `unit_path` from `template`, the unit in
/// `tree`, with `ExecStart` pointed at `tree`. Only writes the file: the
/// caller reloads systemd.
#[cfg(unix)]
pub fn write_unit(template: &Path, tree: &Path, unit_path: &Path) -> io::Result<()> {
    let unit = fs::read_to_string(template)?
        .split_inclusive('\n')
        .map(|line| match line.strip_prefix("ExecStart=/usr/") {
            Some(rest) => format!("ExecStart={}/usr/{rest}", tree.display()),
            None => line.to_owned(),
        })
        .collect::<String>();
    write_atomically(unit_path, unit.as_bytes())
}

/// Windows has the logon task instead of a systemd unit.
#[cfg(not(unix))]
pub fn write_unit(_template: &Path, _tree: &Path, _unit_path: &Path) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}
