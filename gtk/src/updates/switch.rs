//! Moving the systemd user unit to a version unpacked beside the running
//! one, and back to the running version when the restart fails, so a failed
//! update never leaves the service pointed at a version that did not start.

use super::{install_launcher, write_atomically, write_unit, Host, UpdateError, SYSTEMCTL_TIMEOUT};
use agent_relay_desktop_core::install;
use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{fs, io};

const IS_ACTIVE: &[&str] = &["systemctl", "--user", "is-active", "--quiet", "agent-relay.service"];
const RELOAD: &[&str] = &["systemctl", "--user", "daemon-reload"];
/// Only a running unit restarts: one the person never enabled or stopped
/// stays stopped.
const TRY_RESTART: &[&str] = &["systemctl", "--user", "try-restart", "agent-relay.service"];
const RESTART: &[&str] = &["systemctl", "--user", "restart", "agent-relay.service"];

/// How long a restarted service runs before it counts as started: a core
/// that exits at once is restarted by systemd (`Restart=always`) and is not
/// active meanwhile.
#[cfg(not(test))]
const SETTLE: Duration = Duration::from_secs(3);
#[cfg(test)]
const SETTLE: Duration = Duration::ZERO;

/// What running one `systemctl` command gave.
enum Ran {
    Done,
    /// No systemd here, so no unit runs any version.
    NoSystemd,
    /// Failed, with systemctl's own words.
    Failed(String),
}

fn run(host: &Host<'_>, command: &[&str]) -> Ran {
    match (host.run)(command, SYSTEMCTL_TIMEOUT) {
        Ok(done) if done.code == Some(0) => Ran::Done,
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ran::NoSystemd,
        Ok(done) => Ran::Failed(
            [done.stderr, done.stdout]
                .into_iter()
                .map(|text| text.trim().to_owned())
                .find(|text| !text.is_empty())
                .unwrap_or_default(),
        ),
        Err(error) => Ran::Failed(error.to_string()),
    }
}

/// Points the launcher and the systemd user unit at `unit_path` to `tree`,
/// the verified `version` unpacked beside the running one, and restarts a
/// running service on it. When reloading, restarting or the restarted
/// service fails, the previous unit is put back and the service restarted
/// on it. Returns the new version's app.
pub fn switch_tarball(
    version: &str,
    tree: &Path,
    unit_path: &Path,
    host: &Host<'_>,
) -> Result<PathBuf, UpdateError> {
    // The launcher entry is a convenience; the update itself stands.
    let _ = install_launcher(tree, host);
    let template = tree.join(install::UNIT);
    if !template.exists() {
        return Ok(tree.join(install::APP));
    }
    let was_active = matches!(run(host, IS_ACTIVE), Ran::Done);
    let previous = fs::read(unit_path).ok();
    write_unit(&template, tree, unit_path).map_err(UpdateError::io(unit_path))?;
    for command in [RELOAD, TRY_RESTART] {
        match run(host, command) {
            Ran::Done => {}
            Ran::NoSystemd => return Ok(tree.join(install::APP)),
            Ran::Failed(detail) => {
                return Err(failed(version, command, &detail, restore(previous.as_deref(), unit_path, host, command == TRY_RESTART)))
            }
        }
    }
    if was_active {
        std::thread::sleep(SETTLE);
        if !matches!(run(host, IS_ACTIVE), Ran::Done) {
            let restored = restore(previous.as_deref(), unit_path, host, true);
            return Err(UpdateError(format!(
                "Version {version} is installed, but Agent Relay did not keep running on it. {restored}"
            )));
        }
    }
    Ok(tree.join(install::APP))
}

fn failed(version: &str, command: &[&str], detail: &str, restored: String) -> UpdateError {
    let detail = match detail.trim_end_matches('.') {
        "" => ".".to_owned(),
        detail => format!(": {detail}."),
    };
    UpdateError(format!(
        "Version {version} is installed, but `{}` failed{detail} {restored}",
        command.join(" ")
    ))
}

/// Puts `previous` (none: no unit) back at `unit_path`, reloads systemd and,
/// when `restart`, restarts the service on it. Says what it did.
fn restore(previous: Option<&[u8]>, unit_path: &Path, host: &Host<'_>, restart: bool) -> String {
    let put_back = match previous {
        Some(unit) => write_atomically(unit_path, unit),
        None => fs::remove_file(unit_path).or_else(|error| match error.kind() {
            io::ErrorKind::NotFound => Ok(()),
            _ => Err(error),
        }),
    };
    if let Err(error) = put_back {
        return format!(
            "The previous version's service could not be put back ({error}); Agent Relay was not restarted."
        );
    }
    let commands: &[&[&str]] = if restart { &[RELOAD, RESTART] } else { &[RELOAD] };
    for command in commands {
        if let Ran::Failed(detail) = run(host, command) {
            let detail = detail.trim_end_matches('.');
            return format!(
                "The previous version's service was put back, but `{}` failed ({detail}); Agent Relay may not be running.",
                command.join(" ")
            );
        }
    }
    match restart {
        true => "The previous version's service was put back and restarted.".to_owned(),
        false => "The previous version's service was put back; Agent Relay was not restarted.".to_owned(),
    }
}
