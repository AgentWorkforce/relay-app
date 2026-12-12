//! Whose session history state a process uses: the installed app's
//! (production, beta and profile builds) or a development build's own.
//!
//! A development build keeps its collectors in `~/.agentworkforce/probe.dev`
//! and its reset and reader state (the reset baseline and locks, the session
//! reader and preview caches) in `~/.agentworkforce/dev`, so it never finds
//! the installed app's sign-in, stops its collector or rewrites its history.
//! Every other build keeps `~/.agentworkforce/probe` and `~/.agentworkforce`
//! exactly as before, so nothing migrates.

use std::path::{Path, PathBuf};

use agent_relay_node::relay::app_store;

const STATE: &str = ".agentworkforce";
const COLLECTORS: &str = "probe";
const DEV_COLLECTORS: &str = "probe.dev";
const DEV_STATE: &str = "dev";

/// The two history scopes a build can have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// The installed app's: production, beta and profile builds.
    Installed,
    /// A development build's own.
    Development,
}

impl Scope {
    /// This binary's scope, given the data directory the core runs with
    /// (none when a helper runs on its own).
    pub fn of(app_data_dir: Option<&Path>) -> Scope {
        Scope::for_build(
            app_data_dir,
            agent_relay_node::VERSION,
            agent_relay_node::relay::links::built_in_site_url(),
        )
    }

    /// This helper's scope: the data directory the core passed in
    /// `AGENT_RELAY_APP_DATA_DIR` (a relative value is ignored), else none.
    pub fn from_env() -> Scope {
        Scope::of(env_app_data_dir().as_deref())
    }

    /// A build is a development one when its version has a `dev`
    /// prerelease (every build a release script did not version), when it
    /// was built for a loopback site (Agent Relay Dev, `--dev-site-url`;
    /// built in, so a helper run on its own knows it too), or when its data
    /// directory is the `.dev` one Agent Relay Dev runs with.
    pub fn for_build(app_data_dir: Option<&Path>, version: &str, site: &str) -> Scope {
        let development = crate::probe_copy::Release::parse(version)
            .is_some_and(|release| release.is_development())
            || is_loopback_site(site)
            || app_data_dir.is_some_and(|dir| {
                agent_relay_node::relay::outbound::Build::of(dir).is_development()
            });
        if development {
            Scope::Development
        } else {
            Scope::Installed
        }
    }

    /// The directory holding every history collector this build starts, one
    /// per signed-in workspace. Under the real home, so Dev's private
    /// provider profiles never move it.
    pub fn collector_root(self, home: &Path) -> PathBuf {
        match self {
            Scope::Installed => home.join(STATE).join(COLLECTORS),
            Scope::Development => home.join(STATE).join(DEV_COLLECTORS),
        }
    }

    /// Where this build's reset baseline, reset locks and session reader
    /// and preview caches live.
    pub fn state_root(self, home: &Path) -> PathBuf {
        match self {
            Scope::Installed => home.join(STATE),
            Scope::Development => home.join(STATE).join(DEV_STATE),
        }
    }

    /// The app data directory a helper run on its own uses: Agent Relay
    /// Dev's for a development build, else the default.
    pub fn default_app_data_dir(
        self,
        env: &dyn Fn(&str) -> Option<String>,
        home: &Path,
    ) -> PathBuf {
        match self {
            Scope::Installed => app_store::default_data_dir(env, home),
            Scope::Development => {
                let dev = format!("{}.dev", app_store::APP_ID);
                app_store::resolve_data_dir(Some(Path::new(&dev)), env, home)
            }
        }
    }
}

/// Whether `site` is a loopback origin, which only Agent Relay Dev builds
/// for (`build-app.sh --dev-site-url`).
pub fn is_loopback_site(site: &str) -> bool {
    url::Url::parse(site).is_ok_and(|url| {
        url.scheme() == "http" && matches!(url.host_str(), Some("localhost" | "127.0.0.1"))
    })
}

/// The absolute data directory the core passed this helper, if any.
pub fn env_app_data_dir() -> Option<PathBuf> {
    child_app_data_dir(std::env::var_os(
        crate::history::cloud::APP_DATA_DIR_VARIABLE,
    ))
}

/// The data directory a helper takes from `AGENT_RELAY_APP_DATA_DIR`: the
/// core always passes its resolved, absolute one, so a relative value is
/// ignored rather than resolved against the working directory.
pub fn child_app_data_dir(value: Option<std::ffi::OsString>) -> Option<PathBuf> {
    value.map(PathBuf::from).filter(|dir| dir.is_absolute())
}

/// This helper's app data directory: the one the core passed, else its
/// scope's default.
pub fn app_data_dir(home: &Path) -> PathBuf {
    let env = |key: &str| std::env::var(key).ok();
    env_app_data_dir().unwrap_or_else(|| Scope::from_env().default_app_data_dir(&env, home))
}

/// The collector roots whose installs may keep their reset state in
/// `state`: `state/probe`, and for a development state root the
/// `probe.dev` beside it.
pub fn collector_roots_of_state(state: &Path) -> Vec<PathBuf> {
    let mut roots = vec![state.join(COLLECTORS)];
    if state.file_name() == Some(DEV_STATE.as_ref()) {
        if let Some(parent) = state.parent() {
            roots.push(parent.join(DEV_COLLECTORS));
        }
    }
    roots
}

/// The development state root of an install directory under `probe.dev`,
/// else `None` (the install keeps the installed app's state).
pub fn development_state_of_install(install: &Path) -> Option<PathBuf> {
    let collectors = install.parent()?;
    (collectors.file_name() == Some(DEV_COLLECTORS.as_ref()))
        .then(|| collectors.parent().map(|parent| parent.join(DEV_STATE)))
        .flatten()
}

/// The reset baseline the install whose database is `db` honours: its
/// development state root's for an install under `probe.dev`, else the
/// installed app's in `home`, as before.
pub fn reset_baseline_of_install_db(db: &Path, home: &Path) -> PathBuf {
    db.parent()
        .and_then(development_state_of_install)
        .unwrap_or_else(|| home.join(STATE))
        .join("session-reset-baseline.json")
}

#[cfg(test)]
#[path = "build_scope/tests.rs"]
mod tests;
