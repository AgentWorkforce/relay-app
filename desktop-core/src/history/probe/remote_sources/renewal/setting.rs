//! The person's choice whether Claude Code is asked to renew its own expired
//! login. On until they turn it off, and only ever in force while Claude
//! Code cloud sessions are on. Kept beside that choice, in the relay home,
//! where the core writes it and the probe reads it.
use agent_relay_node::platform::fs as private_fs;
use agent_relay_node::relay::{paths, workspace};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const FILE: &str = "claude-sign-in-renewal.json";
const NOT_SAVED: &str = "Agent Relay could not save this setting";

#[derive(Serialize, Deserialize)]
struct Choice {
    enabled: bool,
}

type Env<'a> = &'a dyn Fn(&str) -> Option<String>;

fn file(env: Env, home: &Path) -> PathBuf {
    workspace::relay_home(env, home).join(FILE)
}

/// Whether it is on: no choice is yes, one that cannot be read is no.
pub(crate) fn on(env: Env, home: &Path) -> bool {
    match std::fs::read(file(env, home)) {
        Ok(bytes) => {
            serde_json::from_slice::<Choice>(&bytes).is_ok_and(|choice| choice.enabled)
        }
        Err(error) => error.kind() == std::io::ErrorKind::NotFound,
    }
}

/// [`on`] for this process's environment.
pub(crate) fn on_here() -> bool {
    paths::home().is_ok_and(|home| on(&|key| std::env::var(key).ok(), &home))
}

pub(super) fn set(env: Env, home: &Path, enabled: bool) -> Result<(), String> {
    let bytes = serde_json::to_vec(&Choice { enabled }).map_err(|_| NOT_SAVED.to_string())?;
    private_fs::write_private(&file(env, home), &bytes).map_err(|_| NOT_SAVED.to_string())
}

/// [`set`] for this process's environment.
pub(crate) fn set_here(enabled: bool) -> Result<(), String> {
    let home = paths::home().map_err(|_| NOT_SAVED.to_string())?;
    set(&|key| std::env::var(key).ok(), &home, enabled)
}
