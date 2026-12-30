//! [`Account`] as the core's account plugin.

use super::*;
use crate::contract::method;
use crate::contract::platform::LoginItemState;
use crate::coordination_advisories::{self, Advisories, Preference};
use agent_relay_node::relay::client::WorkspaceInfo;
use agent_relay_node::relay::contract::{answer, Done, MethodSpec};
use agent_relay_node::relay::daemon::{AccountPlugin, CallContext, MethodExtension};
use agent_relay_node::relay::outbound::{Outbound, OutboundError, Request};
use agent_relay_node::relay::protocol::RpcError;
use agent_relay_node::relay::workspace::Workspace;
use futures_util::future::BoxFuture;
use serde_json::Value;

mod connect_seats;
mod sign_in_calls;
mod usage_calls;
use sign_in_calls::claude_sign_in_call;

/// The account as the core's Cloud access, and as the claim for the Relay
/// Connect seats chats hold through the remote MCP tools.
pub(super) fn cloud_access(
    plugins: &mut agent_relay_node::relay::daemon::Plugins,
    account: &Arc<Account>,
) {
    plugins.cloud = account.clone();
    plugins.connect_seats = Arc::new(connect_seats::AccountConnectSeats(account.clone()));
}

/// This computer's MCP setup, with a development build's private profiles,
/// and the reclaim pass that takes the retired teammate-context hook out of
/// the Claude logins it wrote to.
pub(super) fn mcp_installer(
    config: &agent_relay_node::relay::daemon::Config,
    plugins: &mut agent_relay_node::relay::daemon::Plugins,
) -> Arc<crate::mcp_settings::Installer> {
    let installer = provider_installer(config, &plugins.sessions);
    plugins
        .settings
        .push(Arc::new(crate::teammate_context::LegacyCleanup::new(
            installer.clone(),
        )));
    installer
}

impl Account {
    /// The core's turn-end advisories: always registered (plugins are fixed at
    /// startup), handing out nothing while the setting is off. The account
    /// starts their poller with its other watchers.
    pub fn register_coordination_advisories(
        self: &Arc<Self>,
        config: &agent_relay_node::relay::daemon::Config,
        plugins: &mut agent_relay_node::relay::daemon::Plugins,
    ) {
        let cloud: std::sync::Weak<dyn agent_relay_node::relay::cloud_session::CloudAccess> =
            Arc::downgrade(self) as _;
        let advisories = crate::coordination_advisories::for_account(config, cloud);
        plugins.turn_end_advisories = Some(advisories.clone());
        let _ = self.coordination_advisories.set(advisories);
    }
}

/// The claims folder every Agent Relay build on this computer shares, in
/// the person's own home on every platform, whichever build's data folder
/// it runs from.
fn claims_dir(home: &std::path::Path) -> PathBuf {
    home.join(".agentworkforce")
        .join("desktop")
        .join("auto-activation-claims")
}

fn provider_installer(
    config: &agent_relay_node::relay::daemon::Config,
    sessions: &Arc<dyn agent_relay_node::relay::sessions::SessionDirectory>,
) -> Arc<crate::mcp_settings::Installer> {
    use agent_relay_node::relay::local::{is_development, local_config};
    let development = is_development(config);
    let clients = development.then(|| crate::mcp_settings::development::Clients::new(config));
    let client_home = clients
        .as_ref()
        .map_or(&config.home, |clients| &clients.home);
    let client_env = clients.as_ref().map_or(&config.env, |clients| &clients.env);
    let env = |key: &str| client_env.get(key).cloned();
    let local = local_config(config, client_home, &env);
    let installer = crate::mcp_settings::Installer::new(
        client_home.clone(),
        local.codex.clone(),
        local.claude.clone(),
        local.opencode.clone(),
    )
    .with_codex_homes(local.codex_homes.clone())
    .with_environment(&env)
    .with_choices_path(config.app_data_dir.join("tool-integrations.json"))
    .with_live_reload();
    let installer = Arc::new(if development {
        installer.with_development(
            &config.app_data_dir,
            &config.paths.socket,
            &std::env::current_exe().unwrap_or_default(),
        )
    } else {
        let executable = std::env::current_exe().ok();
        installer
            .with_copilot_executable(executable.clone())
            .with_core_sockets(
                config,
                own_copy(
                    executable.as_deref(),
                    crate::executable_identity::built_to_coexist(),
                ),
            )
    });
    sessions.configure_copilot_helper(installer.copilot_helper());
    installer
}

/// What a production build copies into its app data to run as its own
/// probe: its executable, only when it is built to coexist with Agent Relay.
fn own_copy(executable: Option<&std::path::Path>, coexists: bool) -> Option<&std::path::Path> {
    executable.filter(|_| coexists)
}

/// The session locations discovery reads, as a method extension and on the
/// account, which starts their watcher.
pub(super) fn session_locations(
    config: &agent_relay_node::relay::daemon::Config,
    plugins: &mut agent_relay_node::relay::daemon::Plugins,
    account: &mut Account,
) {
    let locations = Arc::new(crate::session_locations::SessionLocations::new(
        session_location_config(config),
    ));
    plugins.extensions.push(locations.clone());
    account.session_locations = Some(locations);
}

/// Where this computer's agents keep what proves a session's owner, as
/// discovery reads it; `None` where a development build's client profiles are
/// not private, and nothing reads them.
pub(super) fn session_location_config(
    config: &agent_relay_node::relay::daemon::Config,
) -> Option<(agent_relay_node::relay::local::LocalConfig, PathBuf)> {
    let profile = client_profile(config);
    if profile.as_ref().is_some_and(|profile| !profile.safe) {
        return None;
    }
    let client_home = profile
        .as_ref()
        .map_or(&config.home, |profile| &profile.home);
    let client_env = profile.as_ref().map_or(&config.env, |profile| &profile.env);
    let env = |key: &str| client_env.get(key).cloned();
    let local = agent_relay_node::relay::local::local_config(config, client_home, &env);
    Some((local, crate::history::sources::probe_root(config)))
}

struct Plugin(Arc<Account>);

impl Account {
    /// Cloud's answer to an identity sync changed what it supports.
    pub(crate) fn native_capability_changed(&self, core: &Arc<Core>) {
        if let Some(installer) = self.mcp_config.get() {
            let core = Arc::downgrade(core);
            let copilot = core.clone();
            installer.set_copilot_attestation_source(Arc::new(move || {
                copilot.upgrade().is_some_and(|core| {
                    crate::desktop_identity::Identities::new(core).copilot_attestation_verified()
                })
            }));
            let cursor = core.clone();
            installer.set_cursor_attestation_source(Arc::new(move || {
                cursor.upgrade().is_some_and(|core| {
                    crate::desktop_identity::Identities::new(core).cursor_attestation_verified()
                })
            }));
            let antigravity = core.clone();
            installer.set_antigravity_attestation_source(Arc::new(move || {
                antigravity.upgrade().is_some_and(|core| {
                    crate::desktop_identity::Identities::new(core).antigravity_identity_verified()
                })
            }));
            installer.set_claude_attestation_source(Arc::new(move || {
                core.upgrade().is_some_and(|core| {
                    crate::desktop_identity::Identities::new(core).claude_attestation_verified()
                })
            }));
        }
    }

    /// This account as the core carries it.
    pub fn into_plugin(self: Arc<Self>) -> Arc<dyn AccountPlugin> {
        Arc::new(Plugin(self))
    }
}

/// The methods this account answers, as a build registers them.
pub struct AccountMethods(pub Arc<Account>);

impl MethodExtension for AccountMethods {
    fn specs(&self) -> Vec<MethodSpec> {
        crate::contract::account_specs()
    }

    fn call<'a>(
        &'a self,
        core: &'a Arc<Core>,
        // The bridge admits only this user's processes; the service-caller
        // methods also check who the peer is (`docs/service-callers.md` section 6).
        context: &'a CallContext,
        method: &'a str,
        raw: Value,
    ) -> BoxFuture<'a, Option<Result<Value, RpcError>>> {
        Box::pin(async move {
            if method.starts_with("spawn_callers.") {
                return self
                    .0
                    .service_callers
                    .callers
                    .call(context, method, raw)
                    .await;
            }
            if let Some(answer) = crate::provider_methods::call(core, method, &raw).await {
                return Some(answer);
            }
            if let Some(answer) = crate::cloud_chat::call(core, method, raw.clone()).await {
                return Some(answer);
            }
            if let Some(answer) = crate::work_groups::call(core, method, raw.clone()).await {
                return Some(answer);
            }
            if let Some(answer) = crate::task_tree::call(core, method, raw.clone()).await {
                return Some(answer);
            }
            if method.starts_with("skip_panel.") {
                let panel = crate::skip_panel::for_core(core);
                if let Some(answer) =
                    crate::skip_panel::call(core, &panel, method, raw.clone()).await
                {
                    return Some(answer);
                }
            }
            let contractors = self.0.contractors(core);
            let contractor_answer =
                crate::contractor_access::call(core, &contractors, method, raw.clone()).await;
            if let Some(answer) = contractor_answer {
                return Some(answer);
            }
            if let Some(answer) = crate::claude_chat_delivery::call(core, context, method, raw.clone()).await {
                return Some(answer);
            }
            if let Some(answer) = claude_sign_in_call(core, context, method, raw.clone()).await {
                return Some(answer);
            }
            if let Some(answer) = login_item_call(core, method, raw.clone()).await {
                return Some(answer);
            }
            if let Some(answer) = coordination_advisories::call(&self.0, method, raw.clone()).await
            {
                return Some(answer);
            }
            crate::account_methods::account_call(core, &self.0, method, raw).await
        })
    }

    /// A bridge connection ended: the service callers release what it held
    /// (`docs/service-callers-auth.md`, `connection_closed`).
    fn connection_closed(&self, context: &CallContext) {
        self.0.service_callers.callers.connection_closed(context);
    }
}

async fn login_item_call(
    core: &Arc<Core>,
    method: &str,
    raw: Value,
) -> Option<Result<Value, RpcError>> {
    let config = core.config();
    match method {
        method::LoginItemSet::NAME => Some(
            answer::<method::LoginItemSet, _>(raw, |request| async move {
                crate::login_item::set(&config.home, &config.env, request.enabled).map(|_| Done {})
            })
            .await,
        ),
        method::LoginItemStatus::NAME => Some(
            answer::<method::LoginItemStatus, _>(raw, |_| async {
                crate::login_item::status(&config.home, &config.env)
                    .map(|enabled| LoginItemState { enabled })
            })
            .await,
        ),
        _ => None,
    }
}

struct CoordinationPrincipal {
    account: Option<CloudAccount>,
    // Signed-out callers can also edit these device settings. Pin their
    // generation so an intervening sign-in and sign-out invalidates a write.
    attempt_id: u64,
}

impl CoordinationPrincipal {
    fn capture(account: &Account) -> Self {
        let attempt = account.attempt.lock().unwrap_or_else(|p| p.into_inner());
        Self {
            account: account.account(),
            attempt_id: attempt.id,
        }
    }

    fn commit_guard<'a>(
        &self,
        account: &'a Account,
    ) -> Result<std::sync::MutexGuard<'a, Attempt>, String> {
        // Sign-in, cancellation and the start of sign-out advance the
        // attempt under this lock. Keep it through the settings file write.
        let attempt = account.attempt.lock().unwrap_or_else(|p| p.into_inner());
        if attempt.id != self.attempt_id || account.account() != self.account {
            return Err(
                "The Agent Relay account changed before this setting could be saved.".into(),
            );
        }
        Ok(attempt)
    }
}

impl Account {
    pub(crate) async fn write_coordination_preference(
        self: &Arc<Self>,
        advisories: Arc<Advisories>,
        preference: Preference,
    ) -> Result<crate::contract::coordination::CoordinationAdvisoriesState, RpcError> {
        let expected = CoordinationPrincipal::capture(self);
        let account = self.clone();
        tokio::task::spawn_blocking(move || {
            advisories.set_preference(preference, || expected.commit_guard(&account))?;
            Ok::<_, String>(advisories.report())
        })
        .await
        .unwrap_or_else(|_| Err(preference.save_failed().into()))
        .map_err(|message| RpcError::new(ErrorKind::StoreFailed, message))
    }
}

impl AccountPlugin for Plugin {
    fn attach(&self, core: &Arc<Core>) {
        Account::attach(&self.0, core);
    }

    fn run(&self) -> BoxFuture<'static, ()> {
        Box::pin(Account::run(self.0.clone()))
    }

    fn shutdown(&self) -> BoxFuture<'_, ()> {
        Box::pin(Account::shutdown(&self.0))
    }

    fn report(&self) -> Value {
        serde_json::to_value(Account::report(&self.0)).unwrap_or_default()
    }

    fn maintain(&self) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            if let Some(core) = self.0.core() {
                let identities = crate::desktop_identity::Identities::new(core);
                identities.refresh_mcp_links().await;
                identities.maintain_async_handoff().await;
            }
            self.0.refresh_provider_credentials(Vec::new(), false).await;
            // At startup (the first pass) and whenever an install attaches,
            // the registered names reach session history without waiting
            // for the agents to change. Unchanged names write nothing.
            if let Some(core) = self.0.core() {
                let uploader = self.0.uploader.clone();
                tokio::spawn(async move {
                    crate::history::registered_names::publish(&core, &uploader).await
                });
            }
        })
    }

    fn recover_workspace_key<'a>(
        &'a self,
        refused: &'a Workspace,
        workspace_id: &'a str,
    ) -> BoxFuture<'a, Option<(Workspace, WorkspaceInfo)>> {
        Box::pin(Account::recover_workspace_key(
            &self.0,
            refused,
            workspace_id,
        ))
    }

    fn agents_changed(&self, core: &Arc<Core>) {
        let identities = crate::desktop_identity::Identities::new(core.clone());
        tokio::spawn(async move { identities.sync_desktop_identities().await });
        // The registered names reach session history, for "@agent" search.
        let (core, uploader) = (core.clone(), self.0.uploader.clone());
        tokio::spawn(
            async move { crate::history::registered_names::publish(&core, &uploader).await },
        );
    }

    fn mcp_linked_at(&self, agent_id: &str) -> Option<String> {
        crate::desktop_identity::Identities::new(self.0.core()?).mcp_linked_at(agent_id)
    }

    fn cloud_identity_sync(&self, core: &Core) -> Value {
        serde_json::to_value(super::cloud_identity_sync(core)).unwrap_or_default()
    }

    fn refresh_tools(&self, core: &Core) -> Vec<String> {
        let Some(installer) = self.0.mcp_config.get() else {
            return Vec::new();
        };
        let status = core.status().account;
        let binding = (|| {
            if status.state != agent_relay_node::relay::state::SignInState::SignedIn {
                return None;
            }
            Some(crate::mcp_settings::Binding {
                site_url: status.site_url.clone()?,
                workspace_id: status.workspace_id.clone()?,
                account_id: status.person.as_ref()?.id.clone()?,
            })
        })();
        installer.refresh(binding.as_ref())
    }

    fn session_route<'a>(
        &'a self,
        outbound: &'a Outbound,
        pid: i32,
        uid: u32,
        request: &'a Request,
    ) -> Option<BoxFuture<'a, Result<Value, OutboundError>>> {
        let server = agent_relay_node::relay::hosted_mcp::server_for(outbound.core.config());
        if let Some(fields) = codex_join_request(&server, request) {
            return Some(Box::pin(crate::codex_join::route(
                outbound, pid, uid, fields,
            )));
        }
        if crate::antigravity_dispatch::which(request) {
            return Some(Box::pin(crate::antigravity_dispatch::route(
                self.0.clone(),
                outbound,
                pid,
                uid,
                request,
            )));
        }
        if let Some(cursor) = crate::cursor_dispatch::which(request) {
            use crate::cursor_dispatch::Route;
            let account = self.0.clone();
            return Some(match cursor {
                Route::Status => Box::pin(crate::cursor_dispatch::status(account, outbound, uid)),
                Route::Intent => Box::pin(crate::cursor_dispatch::intent(
                    account, outbound, pid, uid, request,
                )),
                Route::Mcp => Box::pin(crate::cursor_dispatch::route(
                    account, outbound, pid, uid, request,
                )),
            });
        }
        if request.path == "/copilot/hook" {
            let input: serde_json::Value = serde_json::from_slice(&request.body).ok()?;
            // The core answers Copilot's own question tool: it proves the
            // caller itself, and no question carries a chat proof.
            if input["relayEvent"] == "before"
                && input["toolName"] != agent_relay_node::relay::copilot::QUESTION_TOOL
            {
                return Some(Box::pin(crate::copilot_attestation::route(
                    outbound,
                    self.0.clone(),
                    pid,
                    uid,
                    input,
                )));
            }
        }
        if request.path == crate::copilot_dispatch::ROUTE && request.method == "POST" {
            return Some(Box::pin(crate::copilot_dispatch::route(
                self.0.clone(),
                outbound,
                pid,
                uid,
                request,
            )));
        }
        if request.path != crate::claude_attestation::ROUTE {
            return None;
        }
        let key = self
            .0
            .attestation_key
            .get(&outbound.core.config.app_data_dir);
        // The hook this build installed names its own server's tools.
        let server = self.0.mcp_config.get().map_or_else(
            || crate::claude_attestation::SERVER.to_string(),
            |installer| installer.server().to_string(),
        );
        Some(Box::pin(crate::attestation_route::route(
            outbound, key, server, pid, uid, request,
        )))
    }

    fn site_url(&self) -> String {
        Account::site_url(&self.0).to_string()
    }

    fn cursor_calls_attested(&self) -> bool {
        self.0
            .mcp_config
            .get()
            .is_some_and(|installer| installer.cursor_calls_attested())
    }

    /// Turning Claude cloud sessions on here, beside the text that
    /// explains macOS's prompt, is the one moment the app asks for Keychain
    /// access. Choosing `auto_activate` ends an upgrade's Auto-connect that
    /// follows Upload policy (`history::auto_connect`).
    fn person_changed_settings(&self, changes: &serde_json::Map<String, Value>) {
        use agent_relay_node::relay::claude_dirs::{cloud_sessions_on_here, CLOUD_SETTING};
        self.0.relay_uploads.auto_connect.person_changed(changes);
        if changes.get(CLOUD_SETTING) == Some(&Value::Bool(true)) {
            crate::claude_keychain::ask_access(cloud_sessions_on_here);
        }
    }

    fn record_usage(&self, event: agent_relay_node::relay::usage::UsageEvent) {
        if let Some(telemetry) = &self.0.telemetry {
            telemetry.record(event.into());
        }
    }

    /// The desktop's sessions join the relay by themselves until the person
    /// turns that off (`auto_activate`), as the desktop's own core always
    /// treated an unset setting. Pi, Oh My Pi and OpenCode still need their
    /// own opt-in, which the desktop's core never gave them either.
    fn auto_activate_by_default(&self) -> bool {
        true
    }

    /// The app and its site profile builds (Skip, Panel) each discover the
    /// same chats. They share one claims folder beside the helpers they
    /// already share, so only the first build to claim a chat puts it on the
    /// relay and one chat never joins as an agent of each build.
    fn auto_activation_claims_dir(&self, home: &std::path::Path) -> Option<PathBuf> {
        Some(claims_dir(home))
    }

    fn as_any(self: Arc<Self>) -> Arc<dyn std::any::Any + Send + Sync> {
        self.0.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The app and its profile builds, each with its own data folder, name
    /// one claims folder, so they agree which of them puts a chat on the relay.
    #[test]
    fn every_build_shares_one_auto_activation_claims_folder() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().join("person");
        let claims = |build: &str| {
            let account = Arc::new(Account::new(
                &Default::default(),
                &root.path().join(build),
                Arc::new(crate::history::uploader::Uploader::new(Arc::new(
                    crate::history::uploader::ProcessRunner::new(root.path().join("no-probe")),
                ))),
            ));
            account.into_plugin().auto_activation_claims_dir(&home)
        };
        let shared = home
            .join(".agentworkforce")
            .join("desktop")
            .join("auto-activation-claims");
        assert_eq!(claims("com.agentrelay.desktop"), Some(shared.clone()));
        assert_eq!(claims("com.agentrelay.desktop.skip"), Some(shared));
    }
    use agent_relay_node::relay::{daemon::Config, paths::CorePaths, sessions::NoSessions};

    #[test]
    fn queued_coordination_writes_cannot_replace_the_next_accounts_choices() {
        use std::future::{poll_fn, Future};
        use std::task::Poll;
        use tokio::sync::oneshot;

        // Keep both RPC writes queued until the next account has saved.
        let runtime = tokio::runtime::Builder::new_current_thread()
            .max_blocking_threads(1)
            .build()
            .unwrap();
        runtime.block_on(async {
            let root = tempfile::tempdir().unwrap();
            let home = root.path().to_path_buf();
            let app_data_dir = home.join("app-data");
            let config = Config {
                paths: CorePaths::for_socket(home.join("core.sock")).unwrap(),
                home: home.clone(),
                app_data_dir: app_data_dir.clone(),
                env: Default::default(),
                version: "test".into(),
                host_name: "test".into(),
                rediscover_every: Duration::from_secs(3600),
                push_timing: Default::default(),
                delivery_timing: Default::default(),
            };
            let account = Arc::new(Account::new(
                &config.env,
                &app_data_dir,
                Arc::new(Uploader::new(Arc::new(
                    crate::history::uploader::ProcessRunner::new(home.join("no-probe")),
                ))),
            ));
            account.register_coordination_advisories(&config, &mut Default::default());
            let advisories = account.coordination_advisories.get().unwrap();
            let attach = |user: &str| {
                let mut attempt = account.attempt.lock().unwrap();
                attempt.id += 1;
                account.uploader.attach(Install::from_json(&json!({
                    "site_url": "https://relay.example", "workspace_id": "workspace", "account_id": user,
                })));
            };
            attach("alice");

            let (ready, started) = oneshot::channel();
            let (release, wait) = oneshot::channel();
            let worker = tokio::task::spawn_blocking(move || {
                ready.send(()).unwrap();
                let _ = wait.blocking_recv();
            });
            started.await.unwrap();
            let mut notes = std::pin::pin!(coordination_advisories::call(
                &account,
                method::CoordinationAdvisoriesSet::NAME,
                json!({"enabled": false}),
            ));
            let mut notifications = std::pin::pin!(coordination_advisories::call(
                &account,
                method::CoordinationNotificationsSet::NAME,
                json!({"enabled": false}),
            ));
            poll_fn(|cx| {
                assert!(notes.as_mut().poll(cx).is_pending());
                assert!(notifications.as_mut().poll(cx).is_pending());
                Poll::Ready(())
            })
            .await;

            attach("bob");
            let bob = CoordinationPrincipal::capture(&account);
            for preference in [Preference::Notes(true), Preference::Notifications(true)] {
                advisories
                    .set_preference(preference, || bob.commit_guard(&account))
                    .unwrap();
            }
            let path = app_data_dir.join("coordination-advisories.json");
            let saved = std::fs::read(&path).unwrap();
            release.send(()).unwrap();
            worker.await.unwrap();

            for response in [notes.await, notifications.await] {
                let error = response.unwrap().unwrap_err();
                assert_eq!(error.data.kind, ErrorKind::StoreFailed);
                assert!(error.message.contains("account changed"));
            }
            assert_eq!(std::fs::read(path).unwrap(), saved);
            assert!(advisories.enabled());
            assert!(advisories.notifications_enabled());
        });
    }

    /// The wiring the core runs: a site profile build's helper and hook both
    /// name its own sockets, under its own entry name.
    #[test]
    fn a_profile_builds_installer_names_its_own_sockets() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().join("person");
        let short = if cfg!(windows) {
            std::env::temp_dir()
        } else {
            PathBuf::from("/tmp")
        };
        let socket = short
            .join(format!("ar-p0-plugin-{}", std::process::id()))
            .join("core.devaws.sock");
        let config = Config {
            home: home.clone(),
            app_data_dir: home.join("com.agentrelay.desktop.devaws"),
            paths: CorePaths::for_socket(socket.clone()).unwrap(),
            env: [("XDG_RUNTIME_DIR".to_string(), "/run/user/4242".to_string())].into(),
            version: "test".into(),
            host_name: "test".into(),
            rediscover_every: std::time::Duration::from_secs(3600),
            push_timing: Default::default(),
            delivery_timing: Default::default(),
        };
        let sessions: Arc<dyn agent_relay_node::relay::sessions::SessionDirectory> =
            Arc::new(NoSessions);
        let installer = provider_installer(&config, &sessions);
        let binding = crate::mcp_settings::Binding {
            site_url: "https://agentrelay.com".into(),
            workspace_id: "workspace".into(),
            account_id: "account".into(),
        };
        let (helper, hook, server) = installer.commands(&binding);
        let helper = helper.unwrap();
        assert!(helper.contains(" --socket "), "{helper}");
        assert!(helper.ends_with("core.devaws.sock") || helper.ends_with("core.devaws.sock'"));
        let hook = hook.unwrap();
        assert!(
            hook.contains(" claude-attestation-hook --server agent-relay-devaws "),
            "{hook}"
        );
        // Its own session socket, where the core computes it on this
        // platform (under XDG_RUNTIME_DIR on Linux, elsewhere beside the
        // profile's app data or in the temp dir), the profile's own.
        let session = agent_relay_node::relay::outbound::default_socket(
            &|key: &str| config.env.get(key).cloned(),
            &config.app_data_dir,
            agent_relay_node::relay::peer::current_uid(),
        );
        let (_, named) = hook.rsplit_once(" --socket ").expect(&hook);
        assert_eq!(
            named.trim_matches(|c| c == '\'' || c == '"'),
            session.to_str().unwrap(),
            "{hook}"
        );
        assert!(session.to_str().unwrap().contains("devaws"), "{hook}");
        assert_eq!(server, "agent-relay-devaws");
    }

    /// A process the session directory cannot rule out as an agent
    /// session's.
    struct AgentCaller;

    impl agent_relay_node::relay::sessions::SessionDirectory for AgentCaller {
        fn sessions(&self) -> Vec<agent_relay_node::relay::sessions::DiscoveredSession> {
            Vec::new()
        }

        fn caller(
            &self,
            _pid: i32,
        ) -> Result<
            agent_relay_node::relay::sessions::DiscoveredSession,
            agent_relay_node::relay::sessions::CallerMiss,
        > {
            Err(agent_relay_node::relay::sessions::CallerMiss::Unattributed)
        }
    }

    /// `claude_cloud.sign_in` from inside an agent session is refused by the
    /// person guard before anything is located or opened: the person asks
    /// for it in Settings.
    #[tokio::test]
    async fn an_agent_session_cannot_open_claude_code_sign_in() {
        use agent_relay_node::relay::daemon::Plugins;
        use agent_relay_node::relay::protocol::ErrorKind;
        let root = tempfile::tempdir().unwrap();
        let home = root.path().to_path_buf();
        let config = Config {
            paths: CorePaths::for_socket(home.join("core.sock")).unwrap(),
            home: home.clone(),
            app_data_dir: home.join("app-data"),
            env: Default::default(),
            version: "test".into(),
            host_name: "test".into(),
            rediscover_every: std::time::Duration::from_secs(3600),
            push_timing: Default::default(),
            delivery_timing: Default::default(),
        };
        let plugins = Plugins {
            sessions: Arc::new(AgentCaller),
            ..Plugins::default()
        };
        let (core, _signals) = agent_relay_node::relay::daemon::Core::with_plugins(config, plugins);
        let context = CallContext {
            peer_pid: Some(4105),
            connection_id: Some(1),
        };
        let refused = claude_sign_in_call(
            &core,
            &context,
            method::ClaudeCloudSignIn::NAME,
            serde_json::json!({}),
        )
        .await
        .expect("claude_cloud.sign_in is answered")
        .unwrap_err();
        assert_eq!(refused.data.kind, ErrorKind::Refused);
        assert!(refused.message.contains("inside an agent session"));
        // Adding a Claude account is the person's too: nothing is made.
        let refused = claude_sign_in_call(
            &core,
            &context,
            method::ClaudeAccountAdd::NAME,
            serde_json::json!({}),
        )
        .await
        .expect("claude_account.add is answered")
        .unwrap_err();
        assert_eq!(refused.data.kind, ErrorKind::Refused);
        assert!(!home.join(".claude-2").exists());
        // So is adding a Codex account.
        let refused = claude_sign_in_call(
            &core,
            &context,
            method::CodexAccountAdd::NAME,
            serde_json::json!({}),
        )
        .await
        .expect("codex_account.add is answered")
        .unwrap_err();
        assert_eq!(refused.data.kind, ErrorKind::Refused);
        assert!(!home.join(".codex-2").exists());
        // And adding an account for another provider.
        let refused = claude_sign_in_call(
            &core,
            &context,
            method::ProviderAccountAdd::NAME,
            serde_json::json!({"provider": "grok"}),
        )
        .await
        .expect("provider_account.add is answered")
        .unwrap_err();
        assert_eq!(refused.data.kind, ErrorKind::Refused);
        assert!(!home.join(".grok-2").exists());
        // Each account's usage is the person's too.
        let refused = claude_sign_in_call(
            &core,
            &context,
            method::AccountsUsageRead::NAME,
            serde_json::json!({}),
        )
        .await
        .expect("accounts.usage is answered")
        .unwrap_err();
        assert_eq!(refused.data.kind, ErrorKind::Refused);
        assert!(
            claude_sign_in_call(&core, &context, "uploader.status", serde_json::json!({}))
                .await
                .is_none()
        );
        // The same refusals through the dispatch an agent's call takes:
        // nothing ahead of the guard answers these methods first.
        let account = Arc::new(Account::new(
            &Default::default(),
            &home.join("app-data"),
            Arc::new(crate::history::uploader::Uploader::new(Arc::new(
                crate::history::uploader::ProcessRunner::new(home.join("unused-probe")),
            ))),
        ));
        let methods = AccountMethods(account);
        for (name, folder) in [
            (method::ClaudeCloudSignIn::NAME, None),
            (method::ClaudeAccountAdd::NAME, Some(".claude-2")),
            (method::CodexAccountAdd::NAME, Some(".codex-2")),
        ] {
            let refused = methods
                .call(&core, &context, name, serde_json::json!({}))
                .await
                .unwrap_or_else(|| panic!("{name} is answered"))
                .unwrap_err();
            assert_eq!(refused.data.kind, ErrorKind::Refused, "{name}");
            assert!(
                refused.message.contains("inside an agent session"),
                "{name}"
            );
            if let Some(folder) = folder {
                assert!(!home.join(folder).exists(), "{name}");
            }
        }
    }

    /// Only a build built to coexist copies its executable to run as its
    /// own probe; any other runs the shared copy, and no executable gives
    /// nothing to copy.
    #[test]
    fn only_a_build_built_to_coexist_gets_its_own_copy() {
        let executable = std::path::Path::new("/Applications/Site.app/Contents/Helpers/core");
        assert_eq!(own_copy(Some(executable), true), Some(executable));
        assert_eq!(own_copy(Some(executable), false), None);
        assert_eq!(own_copy(None, true), None);
        assert_eq!(own_copy(None, false), None);
    }
}

/// Select the first-join path for this exact build's MCP entry. The core
/// owns both the entry name and Codex's hyphen/underscore tool spelling.
fn codex_join_request(server: &str, request: &Request) -> Option<Value> {
    if request.path != "/codex/stop-hook" || request.method != "POST" {
        return None;
    }
    let fields: Value = serde_json::from_slice(&request.body).ok()?;
    (fields["hook_event_name"] == "PreToolUse"
        && fields["tool_name"].as_str().is_some_and(|tool| {
            agent_relay_node::relay::codex::stop_hook::is_join_tool(server, tool)
        }))
    .then_some(fields)
}

#[cfg(test)]
mod join_dispatch_tests {
    use super::*;
    #[test]
    fn dispatches_only_this_builds_first_join_in_both_codex_spellings() {
        for server in [
            "agent-relay",
            "agent-relay-alpha",
            "agent-relay-0123456789abcdef01234567",
        ] {
            for name in [server.to_string(), server.replace('-', "_")] {
                let mut request = Request {
                    method: "POST".into(), path: "/codex/stop-hook".into(),
                    body: serde_json::to_vec(&json!({"hook_event_name":"PreToolUse", "tool_name":format!("mcp__{name}__join_relay")})).unwrap(),
                    ..Default::default()
                };
                assert!(codex_join_request(server, &request).is_some());
                assert!(codex_join_request("agent-relay-other", &request).is_none());
                request.method = "GET".into();
                assert!(codex_join_request(server, &request).is_none());
            }
        }
        for fields in [
            json!({"hook_event_name":"Stop", "tool_name":"mcp__agent-relay-alpha__join_relay"}),
            json!({"hook_event_name":"PreToolUse", "tool_name":"mcp__agent-relay-alpha__send_relay_message"}),
        ] {
            let request = Request {
                method: "POST".into(),
                path: "/codex/stop-hook".into(),
                body: serde_json::to_vec(&fields).unwrap(),
                ..Default::default()
            };
            assert!(codex_join_request("agent-relay-alpha", &request).is_none());
        }
    }
    struct NoDirect;
    impl agent_relay_node::relay::setup::DirectDelivery for NoDirect {
        fn delivers_directly(&self) -> bool {
            false
        }
        fn managed_value(&self) -> Option<String> {
            None
        }
        fn user_choice(&self) -> Option<String> {
            None
        }
        fn set_direct_delivery(&self, _: bool) -> Result<(), String> {
            Ok(())
        }
    }

    #[tokio::test]
    async fn profile_join_is_dispatched_to_desktop_instead_of_falling_through_to_core() {
        use crate::history::uploader::{ProcessRunner, Uploader};
        use agent_relay_node::relay::{
            daemon::{Config, Core, Plugins},
            paths::CorePaths,
        };
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().to_path_buf();
        let bundle = "com.agentrelay.desktop.alpha";
        let config = Config {
            home: home.clone(),
            app_data_dir: home.join(bundle),
            paths: CorePaths::for_socket(home.join(format!("core.{bundle}.sock"))).unwrap(),
            env: Default::default(),
            version: "test".into(),
            host_name: "test".into(),
            rediscover_every: Duration::from_secs(3600),
            push_timing: Default::default(),
            delivery_timing: Default::default(),
        };
        let account = Arc::new(Account::new(
            &config.env,
            &config.app_data_dir,
            Arc::new(Uploader::new(Arc::new(ProcessRunner::new(
                home.join("unused-probe"),
            )))),
        ));
        let plugin = Plugin(account);
        let (core, _) = Core::with_plugins(config, Plugins::default());
        let outbound = Outbound::new(core, Arc::new(NoDirect));
        for tool in [
            "mcp__agent-relay-alpha__join_relay",
            "mcp__agent_relay_alpha__join_relay",
        ] {
            let request = Request {
                method: "POST".into(),
                path: "/codex/stop-hook".into(),
                body: serde_json::to_vec(
                    &json!({"hook_event_name":"PreToolUse", "tool_name":tool}),
                )
                .unwrap(),
                ..Default::default()
            };
            let answer = plugin
                .session_route(
                    &outbound,
                    0,
                    agent_relay_node::relay::peer::current_uid(),
                    &request,
                )
                .expect("profile join must reach Desktop")
                .await
                .unwrap();
            // The malformed session is refused by Desktop's first-join proof,
            // rather than falling through and bypassing native registration.
            assert_eq!(answer["hookSpecificOutput"]["permissionDecision"], "deny");
        }
    }
}
