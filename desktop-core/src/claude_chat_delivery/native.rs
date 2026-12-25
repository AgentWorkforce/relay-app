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
                return InjectOutcome::Retry(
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
                    return InjectOutcome::Retry(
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

fn claim_retry_deadline(
    report: &PollReport,
    now_ms: i64,
    now: tokio::time::Instant,
) -> Option<tokio::time::Instant> {
    report
        .retry_at_ms
        .map(|at| now + Duration::from_millis((at - now_ms).clamp(0, 60_000) as u64 + 100))
        .or_else(|| {
            report
                .destination_unavailable
                .then(|| now + Duration::from_secs(30))
        })
}

pub(crate) async fn watch(core: Arc<Core>) {
    use agent_relay_node::relay::protocol::Topic;
    use tokio::time::Instant;
    let source = core
        .store
        .read(|store| store.desktop_sync_source_id.clone());
    let Some(source) = source else {
        return;
    };
    let mut shutdown = core.shutdown_requested();
    let mut local = core.hub().subscribe();
    let (send, mut pushed) = tokio::sync::mpsc::channel(64);
    let mut streams = std::collections::HashMap::<String, super::push::Connection>::new();
    let mut cursors = Cursors::default();
    let mut binding = None;
    let mut retry = None::<Instant>;
    let mut claim_retries = std::collections::HashMap::<String, Instant>::new();
    let mut reconcile = true;
    loop {
        if *shutdown.borrow() {
            return;
        }
        if reconcile {
            reconcile = false;
            let account = core.plugins.cloud.account();
            let generation = core.plugins.cloud.identity_sync_generation();
            let current = account.clone().map(|account| (account, generation));
            if current != binding {
                streams.clear();
                claim_retries.clear();
                cursors = Cursors::default();
                binding = current;
            }
            let checking = core.clone();
            let available = tokio::task::spawn_blocking(move || runtime(&checking).is_some())
                .await
                .unwrap_or(false);
            if let Some(account) = account.filter(|_| available) {
                let base = format!(
                    "/workspaces/{}/messaging/claude-chat-routes",
                    segment(&account.workspace_id)
                );
                match core.plugins.cloud.request("GET", base, None).await {
                    Ok(raw) => {
                        let routes = serde_json::from_value::<Vec<Route>>(
                            raw.get("routes").cloned().unwrap_or(Value::Null),
                        );
                        if let Ok(routes) = routes {
                            if routes.len() > 1_000 {
                                continue;
                            }
                            streams.retain(|id, _| routes.iter().any(|route| &route.id == id));
                            for route in routes {
                                if streams.contains_key(&route.id)
                                    || !route.belongs_to(&account)
                                    || !ready(&core, &account, generation, &route).await
                                {
                                    continue;
                                }
                                match super::push::connect(
                                    core.plugins.cloud.clone(),
                                    account.clone(),
                                    generation,
                                    route.clone(),
                                    send.clone(),
                                )
                                .await
                                {
                                    Ok(connection) => {
                                        streams.insert(route.id, connection);
                                    }
                                    Err(_) => {
                                        retry = Some(Instant::now() + Duration::from_secs(60));
                                    }
                                }
                            }
                        }
                    }
                    Err(_) => {
                        retry = Some(Instant::now() + Duration::from_secs(60));
                    }
                }
            } else {
                streams.clear();
            }
        }
        let retry_at = retry.unwrap_or_else(|| Instant::now() + Duration::from_secs(24 * 60 * 60));
        let claim_due = claim_retries.values().copied().min();
        let claim_at = claim_due.unwrap_or(retry_at);
        let event = tokio::select! {
            _ = shutdown.changed() => return,
            _ = tokio::time::sleep_until(retry_at), if retry.is_some() => { retry = None; reconcile = true; None },
            _ = tokio::time::sleep_until(claim_at), if claim_due.is_some() => {
                let id = claim_retries.iter().min_by_key(|(_,at)| **at).map(|(id,_)| id.clone()).unwrap();
                claim_retries.remove(&id);
                // Retain a catch-up already requested by ready/inbox_changed
                // or a known receipt deadline. While locally unready the pass
                // reads routing metadata only, never an idle inbox.
                Some(super::push::Event::Retry(id, core.plugins.cloud.identity_sync_generation()))
            },
            event = local.recv() => {
                match event {
                    Ok(event) if event.topic == Topic::Shutdown => return,
                    Ok(event) => {
                        let current = core.plugins.cloud.account().map(|account| (account, core.plugins.cloud.identity_sync_generation()));
                        let settings = event.topic == Topic::Invalidated && event.data.get("what").and_then(Value::as_str) == Some("settings");
                        let sessions = event.topic == Topic::Invalidated && event.data.get("what").and_then(Value::as_str) == Some("sessions");
                        if current != binding || settings || (sessions && streams.is_empty()) {
                            if settings { streams.clear(); claim_retries.clear(); }
                            reconcile = true;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => { streams.clear(); reconcile = true; },
                    Err(_) => return,
                }
                None
            },
            event = pushed.recv() => event,
        };
        let Some(event) = event else {
            continue;
        };
        match event {
            super::push::Event::Ready(id, generation)
            | super::push::Event::Changed(id, generation)
            | super::push::Event::Retry(id, generation) => {
                if !streams.contains_key(&id)
                    || generation != core.plugins.cloud.identity_sync_generation()
                {
                    continue;
                }
                let Some(account) = core.plugins.cloud.account() else {
                    continue;
                };
                let destination = NativeDestination(core.clone(), account, generation);
                // A reactivated delivery can retain an older upstream sequence.
                // Every pushed reconciliation starts at zero; durable message-ID
                // receipts, rather than a saved sequence prefix, prevent repeats.
                cursors.routes.insert(id.clone(), 0);
                claim_retries.remove(&id);
                // A finite catch-up after ready or a push; no idle inbox reads.
                for _ in 0..1_000 {
                    let report = match drain_with_cursors(
                        core.plugins.cloud.as_ref(),
                        &destination,
                        &source,
                        &mut cursors,
                        Some(&id),
                    )
                    .await
                    {
                        Ok(report) => report,
                        Err(_) => {
                            streams.remove(&id);
                            retry = Some(Instant::now() + Duration::from_secs(60));
                            break;
                        }
                    };
                    let now_ms = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_millis() as i64;
                    if let Some(due) = claim_retry_deadline(&report, now_ms, Instant::now()) {
                        claim_retries
                            .entry(id.clone())
                            .and_modify(|old| *old = (*old).min(due))
                            .or_insert(due);
                    }
                    if cursors.routes.get(&id).copied().unwrap_or(0) == 0 {
                        break;
                    }
                }
            }
            super::push::Event::Closed(id, generation, status) => {
                if generation != core.plugins.cloud.identity_sync_generation() {
                    continue;
                }
                if let Some(connection) = streams.remove(&id) {
                    if status == Some(401) {
                        let _ = core
                            .plugins
                            .cloud
                            .credential(Some(connection.bearer.clone()))
                            .await;
                    }
                }
                claim_retries.remove(&id);
                // This retries a failed transport; it does not read an idle mailbox.
                retry = Some(Instant::now() + Duration::from_secs(60));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pending_push_catchup_survives_unavailability_and_ends_after_an_empty_pass() {
        let now = tokio::time::Instant::now();
        let blocked = PollReport {
            destination_unavailable: true,
            ..Default::default()
        };
        assert_eq!(
            claim_retry_deadline(&blocked, 1_000, now),
            Some(now + Duration::from_secs(30))
        );
        assert!(
            claim_retry_deadline(&PollReport::default(), 1_000, now).is_none(),
            "a completed/empty catch-up ends retry"
        );
        let receipt = PollReport {
            retry_at_ms: Some(31_000),
            ..Default::default()
        };
        assert_eq!(
            claim_retry_deadline(&receipt, 1_000, now),
            Some(now + Duration::from_millis(30_100))
        );
    }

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
