use super::*;
use agent_relay_node::relay::claude::{CommandRunner, RunOutcome, SystemRunner};
use agent_relay_node::relay::claude_settings::ClaudeSettings;
use agent_relay_node::relay::daemon::Core;
use agent_relay_node::relay::store::{SessionKind, Target};
use std::sync::Arc;
use std::time::Duration;

struct NativeDestination(Arc<Core>, CloudAccount, u64);

fn runtime(core: &Core) -> Option<(crate::claude_sign_in::Command, SystemRunner)> {
    // Unit fixtures never inspect this machine's real Claude login or CLI.
    if cfg!(test) {
        return None;
    }
    // Hosted inbox metadata does not prove an organizational admin sender.
    // Keep the existing hold in force instead of bypassing its approval path.
    if core.claude_delivery_status().organization_hold {
        return None;
    }
    let config = core.config();
    let profile = crate::account::client_profile(config);
    let (home, env, environment) = match profile {
        Some(profile) if profile.safe => {
            (profile.home, profile.env, Some(profile.agent_environment))
        }
        Some(_) => return None,
        None => (config.home.clone(), config.env.clone(), None),
    };
    if !agent_relay_node::relay::claude_dirs::cloud_sessions_shared(
        &|key| env.get(key).cloned(),
        &home,
    ) {
        return None;
    }
    let local =
        agent_relay_node::relay::local::local_config(config, &home, &|key| env.get(key).cloned());
    // A user's explicit hold/refuse remains in force. Binding a route never
    // changes Claude's permission settings.
    if !ClaudeSettings::new(&local.claude).delivers_directly() {
        return None;
    }
    let command = crate::claude_sign_in::locate(&home, &|key| env.get(key).cloned())?;
    if let crate::claude_sign_in::Origin::DesktopApp { bundle } = &command.origin {
        if !crate::claude_sign_in::signed_by_anthropic(bundle) {
            return None;
        }
    }
    Some((command, SystemRunner { environment }))
}

fn organization_matches(stdout: &[u8], expected: &str) -> bool {
    let Ok(status) = serde_json::from_slice::<Value>(stdout) else {
        return false;
    };
    status.get("loggedIn").and_then(Value::as_bool) == Some(true)
        && status.get("orgId").and_then(Value::as_str) == Some(expected)
}

/// The organization comes from Claude's authenticated runtime, never a picker
/// parameter or a value supplied by a hosted model.
pub(super) async fn organization(core: &Arc<Core>) -> Option<String> {
    let core = core.clone();
    tokio::task::spawn_blocking(move || {
        let (command, runner) = runtime(&core)?;
        let args = ["auth", "status", "--json"].map(String::from);
        let RunOutcome::Exited {
            code: 0, stdout, ..
        } = runner.run(&command.executable, &args, &[], Duration::from_secs(15))
        else {
            return None;
        };
        let status: Value = serde_json::from_slice(&stdout).ok()?;
        let org = status.get("orgId")?.as_str()?;
        (organization_matches(&stdout, org) && is_uuid(org)).then(|| org.to_owned())
    })
    .await
    .unwrap_or(None)
}

pub(super) async fn ready(
    core: &Arc<Core>,
    account: &CloudAccount,
    generation: u64,
    route: &Route,
) -> bool {
    NativeDestination(core.clone(), account.clone(), generation)
        .ready(route)
        .await
}

async fn local_consent(core: &Arc<Core>, route: &Route) -> bool {
    if !core.plugins.cloud.may_sync_identities() {
        return false;
    }
    let target = Target::new(SessionKind::ClaudeCloud, &route.native_session_id);
    let Some(workspace) = core.workspace() else {
        return false;
    };
    let registered = core.store.read(|store| {
        store.cloud.as_ref().is_some_and(|cloud| {
            cloud.account_workspace_id.as_deref() == Some(route.workspace_id.as_str())
                && cloud.base_url == workspace.base_url
                && cloud.key == workspace.key
        }) && store.registrations.iter().any(|r| {
            r.target == target
                && r.base_url == workspace.base_url
                && r.workspace_key.as_ref() == Some(&workspace.key)
        })
    });
    if !registered {
        return false;
    }
    let Some(policy) = &core.plugins.session_policy else {
        return false;
    };
    if !policy
        .admitted(core, vec![target.clone()])
        .await
        .admits(&target)
    {
        return false;
    }
    let directory = core.plugins.sessions.clone();
    tokio::task::spawn_blocking(move || {
        directory
            .find_session(&target)
            .is_some_and(|session| session.live)
    })
    .await
    .unwrap_or(false)
}

impl Destination for NativeDestination {
    fn ready<'a>(&'a self, route: &'a Route) -> BoxFuture<'a, bool> {
        Box::pin(async move {
            if !same_account(self.0.plugins.cloud.as_ref(), &self.1)
                || self.0.plugins.cloud.identity_sync_generation() != self.2
            {
                return false;
            }
            if !local_consent(&self.0, route).await {
                return false;
            }
            let (core, org) = (self.0.clone(), route.native_organization_id.clone());
            tokio::task::spawn_blocking(move || {
                let Some((command, runner)) = runtime(&core) else {
                    return false;
                };
                let args = ["auth", "status", "--json"].map(String::from);
                match runner.run(&command.executable, &args, &[], Duration::from_secs(15)) {
                    RunOutcome::Exited {
                        code: 0, stdout, ..
                    } => organization_matches(&stdout, &org),
                    _ => false,
                }
            })
            .await
            .unwrap_or(false)
                && same_account(self.0.plugins.cloud.as_ref(), &self.1)
                && self.0.plugins.cloud.identity_sync_generation() == self.2
                // The official auth command can take several seconds. Honor
                // a per-session opt-out made while that command was running.
                && local_consent(&self.0, route).await
        })
    }

    fn inject<'a>(
        &'a self,
        route: &'a Route,
        message: &'a Message,
    ) -> BoxFuture<'a, InjectOutcome> {
        Box::pin(async move {
            // Consent, runtime and organization are checked after begin, too.
            if !self.ready(route).await {
                return InjectOutcome::Refused(
                    "Claude Chat delivery consent or destination changed.".into(),
                );
            }
            let core = self.0.clone();
            let account = self.1.clone();
            let generation = self.2;
            let target = Target::new(SessionKind::ClaudeCloud, &route.native_session_id);
            let (id, text) = (message.message_id.clone(), message.envelope());
            tokio::task::spawn_blocking(move || {
                if !same_account(core.plugins.cloud.as_ref(), &account)
                    || core.plugins.cloud.identity_sync_generation() != generation
                    || runtime(&core).is_none()
                {
                    return InjectOutcome::Refused(
                        "Claude Chat delivery consent or account changed.".into(),
                    );
                }
                core.plugins.injector.inject(&target, &id, &text)
            })
            .await
            .unwrap_or_else(|_| {
                InjectOutcome::InDoubt("Claude Chat delivery did not confirm its outcome.".into())
            })
        })
    }
}

pub(crate) async fn watch(core: Arc<Core>) {
    let source = core
        .store
        .read(|store| store.desktop_sync_source_id.clone());
    let Some(source) = source else {
        return;
    };
    let mut shutdown = core.shutdown_requested();
    let mut cursors = Cursors::default();
    loop {
        if *shutdown.borrow() {
            return;
        }
        // Do not read hosted inboxes or provider credentials while local Claude
        // sharing/direct delivery is off. Check again inside every dispatch.
        let checking = core.clone();
        let available = tokio::task::spawn_blocking(move || runtime(&checking).is_some())
            .await
            .unwrap_or(false);
        let account = core.plugins.cloud.account();
        let delay = if let Some(account) = account.filter(|_| available) {
            let destination = NativeDestination(
                core.clone(),
                account,
                core.plugins.cloud.identity_sync_generation(),
            );
            match poll_with_cursors(
                core.plugins.cloud.as_ref(),
                &destination,
                &source,
                &mut cursors,
            )
            .await
            {
                Ok(_) => Duration::from_secs(5),
                Err(CloudError::Status { status: 404, .. }) => Duration::from_secs(15 * 60),
                Err(_) => Duration::from_secs(60),
            }
        } else {
            Duration::from_secs(15)
        };
        tokio::select! {
            _ = tokio::time::sleep(delay) => {},
            _ = shutdown.changed() => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn official_cli_status_must_report_the_exact_signed_in_organization() {
        assert!(organization_matches(
            br#"{"loggedIn":true,"orgId":"own-org"}"#,
            "own-org"
        ));
        for value in [
            br#"{"loggedIn":false,"orgId":"own-org"}"#.as_slice(),
            br#"{"loggedIn":true,"orgId":"other-org"}"#,
            br#"{"loggedIn":true}"#,
            b"not-json",
        ] {
            assert!(!organization_matches(value, "own-org"));
        }
    }
}
