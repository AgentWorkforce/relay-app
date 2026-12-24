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
use std::path::PathBuf;
use std::sync::Arc;

/// The sources a desktop build serves with.
pub fn session_sources(config: &agent_relay_node::relay::daemon::Config) -> SessionSources {
    let profile = crate::account::client_profile(config);
    let fallback = if let Some(profile) = profile {
        profile
            .safe
            .then_some((profile.home, profile.env, Some(profile.agent_environment)))
    } else {
        Some((config.home.clone(), config.env.clone(), None))
    };
    SessionSources {
        remote: RemoteSources(vec![Arc::new(Catalogs {
            root: probe_root(config),
            fallback,
        })]),
        hermes: Some(Arc::new(ProviderRoots)),
    }
}

/// Where the install catalogs live. Under the real home, so Dev's private
/// provider profiles never move it.
pub fn probe_root(config: &agent_relay_node::relay::daemon::Config) -> PathBuf {
    config.home.join(".agentworkforce/probe")
}

/// The remote sessions the install catalogs under `root` list.
pub struct Catalogs {
    root: PathBuf,
    fallback: Option<(
        PathBuf,
        std::collections::BTreeMap<String, String>,
        Option<agent_relay_node::relay::claude::AgentEnvironment>,
    )>,
}

impl RemoteSessions for Catalogs {
    fn sessions(&self, config: &LocalConfig, kind: SessionKind) -> Vec<DiscoveredSession> {
        match kind {
            SessionKind::Devin => super::devin_cloud::discover(&config.devin, &self.root),
            SessionKind::ClaudeCloud => super::claude_web::discover(
                &config.claude,
                &self.root,
                self.fallback
                    .as_ref()
                    .map(|(home, env, _)| (home.as_path(), env)),
            ),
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
        match session.target.kind {
            SessionKind::Devin
                if session.host.as_deref()
                    == Some(agent_relay_node::relay::devin_cloud::CLOUD_HOST) =>
            {
                Some(super::devin_cloud::recent_enough_to_join(session))
            }
            SessionKind::ClaudeCloud
                if session.host.as_deref() == Some(agent_relay_node::relay::claude_web::HOST) =>
            {
                Some(
                    session.live
                        && session.updated_at_ms.is_some_and(|at| {
                            chrono::Utc::now().timestamp_millis().saturating_sub(at)
                                <= super::claude_web::RECENT_MS
                        }),
                )
            }
            _ => None,
        }
    }

    fn send(&self, config: &LocalConfig, target: &Target, text: &str) -> Option<InjectOutcome> {
        if target.kind == SessionKind::ClaudeCloud && config.claude.executable.is_none() {
            let (home, env, environment) = self.fallback.as_ref()?;
            let command = match crate::claude_sign_in::locate(home, &|key| env.get(key).cloned()) {
                Some(command) => command,
                None => {
                    return Some(InjectOutcome::Retry(
                        crate::claude_sign_in::NOT_FOUND.into(),
                    ))
                }
            };
            if let crate::claude_sign_in::Origin::DesktopApp { bundle } = &command.origin {
                if !crate::claude_sign_in::signed_by_anthropic(bundle) {
                    return Some(InjectOutcome::Refused(
                        crate::claude_sign_in::NOT_VERIFIED.into(),
                    ));
                }
            }
            let mut claude = config.claude.clone();
            claude.executable = Some(command.executable);
            return Some(agent_relay_node::relay::claude::send_to_cloud(
                &claude,
                &agent_relay_node::relay::claude::SystemRunner {
                    environment: environment.clone(),
                },
                &target.id,
                text,
            ));
        }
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
mod tests {
    use super::*;
    #[test]
    fn claude_cloud_admission_requires_a_live_recent_provider_row() {
        let source = Catalogs {
            root: PathBuf::new(),
            fallback: None,
        };
        let mut row = DiscoveredSession {
            target: Target::new(SessionKind::ClaudeCloud, "cse_test"),
            title: "Chat".into(),
            directory: None,
            updated_at_ms: Some(chrono::Utc::now().timestamp_millis()),
            host: Some(agent_relay_node::relay::claude_web::HOST.into()),
            live: true,
            holder: None,
        };
        assert_eq!(source.may_join(&row), Some(true));
        row.live = false;
        assert_eq!(source.may_join(&row), Some(false));
        row.live = true;
        row.updated_at_ms = Some(0);
        assert_eq!(source.may_join(&row), Some(false));
        row.host = Some("another-provider.test".into());
        assert_eq!(source.may_join(&row), None);
    }
    #[test]
    fn an_unsafe_profile_cannot_use_the_real_users_cli_fallback() {
        let home = tempfile::tempdir().unwrap();
        let source = Catalogs {
            root: home.path().into(),
            fallback: None,
        };
        let mut config = LocalConfig::from_env(&|_| None, home.path());
        config.claude.executable = None;
        assert!(source
            .send(
                &config,
                &Target::new(SessionKind::ClaudeCloud, "cse_test"),
                "test"
            )
            .is_none());
    }
}
