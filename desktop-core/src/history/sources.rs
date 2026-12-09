//! What session history tells the core about sessions its discovery cannot
//! see (`agent_relay_node::relay::session_sources`): the Devin Cloud and
//! Claude Code on the web sessions the install catalogs list, delivery into
//! Devin Cloud, and Hermes's homes as relayhistory names them.

use agent_relay_node::relay::inject::InjectOutcome;
use agent_relay_node::relay::local::LocalConfig;
use agent_relay_node::relay::session_sources::{
    HermesRoots, RemoteSessions, RemoteSources, SessionSources,
};
use agent_relay_node::relay::sessions::DiscoveredSession;
use agent_relay_node::relay::store::{SessionKind, Target};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The sources a desktop build serves with.
pub fn session_sources(config: &agent_relay_node::relay::daemon::Config) -> SessionSources {
    SessionSources {
        remote: RemoteSources(vec![Arc::new(Catalogs {
            root: probe_root(config),
        })]),
        hermes: Some(Arc::new(ProviderRoots)),
    }
}

/// Where the install catalogs live: this build's [`collector_root`].
pub fn probe_root(config: &agent_relay_node::relay::daemon::Config) -> PathBuf {
    collector_root(
        &config.home,
        Some(&config.app_data_dir),
        agent_relay_node::VERSION,
    )
}

/// Whether this is a development build: a `-dev` version (every build not
/// made by a release script, whatever its data directory is called) or the
/// `.dev` data directory Agent Relay Dev runs with.
pub fn is_development_build(app_data_dir: Option<&Path>, version: &str) -> bool {
    crate::probe_copy::Release::parse(version).is_some_and(|release| release.is_development())
        || app_data_dir
            .is_some_and(|dir| agent_relay_node::relay::outbound::Build::of(dir).is_development())
}

/// The directory holding every history collector this build starts, one
/// per signed-in workspace. Under the real home, so Dev's private provider
/// profiles never move it, but a development build keeps its own root:
/// sharing the installed app's would let it find that app's sign-in, stop
/// its collector and write to its history. Production and profile builds
/// keep `~/.agentworkforce/probe`.
pub fn collector_root(home: &Path, app_data_dir: Option<&Path>, version: &str) -> PathBuf {
    if is_development_build(app_data_dir, version) {
        home.join(".agentworkforce/probe.dev")
    } else {
        home.join(".agentworkforce/probe")
    }
}

/// The remote sessions the install catalogs under `root` list.
pub struct Catalogs {
    root: PathBuf,
}

impl RemoteSessions for Catalogs {
    fn sessions(&self, config: &LocalConfig, kind: SessionKind) -> Vec<DiscoveredSession> {
        match kind {
            SessionKind::Devin => super::devin_cloud::discover(&config.devin, &self.root),
            SessionKind::ClaudeCloud => super::claude_web::discover(&config.claude, &self.root),
            _ => Vec::new(),
        }
    }

    /// Devin reviews: sessions an automation started, with nobody in them.
    fn hidden(&self, _config: &LocalConfig) -> HashSet<Target> {
        super::devin_cloud::automation_session_ids(&self.root)
            .into_iter()
            .map(|id| Target::new(SessionKind::Devin, id))
            .collect()
    }

    fn may_join(&self, session: &DiscoveredSession) -> Option<bool> {
        (session.target.kind == SessionKind::Devin
            && session.host.as_deref() == Some(agent_relay_node::relay::devin_cloud::CLOUD_HOST))
        .then(|| super::devin_cloud::recent_enough_to_join(session))
    }

    fn send(&self, config: &LocalConfig, target: &Target, text: &str) -> Option<InjectOutcome> {
        if target.kind != SessionKind::Devin {
            return None;
        }
        super::devin_cloud::send_cloud(&config.devin, Some(&self.root), &target.id, text)
    }
}

/// Hermes's homes as relayhistory's importer resolves them, so a catalog
/// session id names the same home the importer read it from.
pub struct ProviderRoots;

impl HermesRoots for ProviderRoots {
    fn roots(&self) -> Option<(Vec<PathBuf>, Option<PathBuf>)> {
        // Explicit HERMES_HOME roots have hash identities even when they
        // happen to name ~/.hermes; only a native default root gets the
        // portable default/profile namespaces.
        let home = PathBuf::from(std::env::var_os("HOME")?);
        let roots = serde_json::to_value(ai_hist::ProviderRoots::from_env(home)).ok()?;
        let paths: Vec<PathBuf> =
            serde_json::from_value(roots["provider_roots"]["hermes"].clone()).ok()?;
        let default: Option<PathBuf> =
            serde_json::from_value(roots["provider_default_roots"]["hermes"].clone()).ok();
        Some((paths, default))
    }
}

#[cfg(test)]
mod collector_root_tests {
    use super::*;

    const RELEASE: &str = "2026.12.6";
    const DEV: &str = "2026.12.6-dev+4c83259c";

    fn home() -> &'static Path {
        Path::new("/home/me")
    }

    #[test]
    fn production_and_profile_builds_keep_the_installed_root() {
        let shared = home().join(".agentworkforce/probe");
        for data in [
            None,
            Some(Path::new("/home/me/.local/share/com.agentrelay.desktop")),
            Some(Path::new(
                "/Users/me/Library/Application Support/com.agentrelay.desktop",
            )),
            Some(Path::new(
                "/home/me/.local/share/com.agentrelay.desktop.devaws",
            )),
        ] {
            for version in [RELEASE, "2026.12.7-beta.1", "agent-relay-probe 2026.12.6"] {
                assert!(!is_development_build(data, version), "{data:?} {version}");
                assert_eq!(collector_root(home(), data, version), shared);
            }
        }
    }

    #[test]
    fn a_development_build_never_shares_the_installed_root() {
        let dev = home().join(".agentworkforce/probe.dev");
        // A source build under its own XDG dirs: the data directory keeps the
        // production name and only the version says dev (the 2026-12-09 case).
        let xdg = Path::new("/tmp/dev-xdg/share/com.agentrelay.desktop");
        assert_eq!(collector_root(home(), Some(xdg), DEV), dev);
        assert_eq!(collector_root(home(), None, DEV), dev);
        // Agent Relay Dev on macOS: a release version, the `.dev` data dir.
        let mac = Path::new("/Users/me/Library/Application Support/com.agentrelay.desktop.dev");
        assert_eq!(collector_root(home(), Some(mac), RELEASE), dev);
        assert_ne!(dev, collector_root(home(), None, RELEASE));
    }
}
