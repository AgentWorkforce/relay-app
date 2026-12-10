//! Signing in, the kept Cloud session, the account workspace, sign-out and
//! the uploader, end to end over the bridge socket, against an in-process
//! fake Cloud and a fake probe. No broker, PTY runtime or agent harness is
//! started, and nothing reaches a real Cloud, Relaycast or PostHog.

#[path = "support"]
mod support {
    pub mod bridge;
    pub mod fake_cloud;
}

use agent_relay_desktop_core::account::{Account, Flow};
use agent_relay_desktop_core::history::uploader::{
    InstallRun, ProbeRunner, Uploader, UploaderError,
};
use agent_relay_desktop_core::relay_node_token::{self as node_token, MemoryKeychain};
use agent_relay_desktop_core::telemetry::{
    PostHogProject, Telemetry, TelemetryConfig, TelemetrySender,
};
use agent_relay_node::relay::cloud_session::CloudAccess;
use agent_relay_node::relay::daemon::{self, BoundSocket, Config, Core, Plugins};
use agent_relay_node::relay::delivery::DeliveryTiming;
use agent_relay_node::relay::paths::{self, CorePaths};
use agent_relay_node::relay::push::PushTiming;
use agent_relay_node::relay::sessions::DiscoveredSession;
use agent_relay_node::relay::setup::{DirectDelivery, Setup};
use agent_relay_node::relay::state::AccountAction;
use agent_relay_node::relay::store::{SessionKind, Target};
use agent_relay_node::relay::workspace::Secret;
use futures_util::future::BoxFuture;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use support::bridge::{eventually, Client};
use support::fake_cloud::{CutShort, FakeCloud, ACCOUNT_KEY, ENROLLMENT_KEY, USER, WORKSPACE};
use tokio::sync::mpsc;

// Setup preferences stay in this test's temporary core; no user settings change.
struct SetupDirect;
impl DirectDelivery for SetupDirect {
    fn delivers_directly(&self) -> bool {
        true
    }
    fn managed_value(&self) -> Option<String> {
        None
    }
    fn user_choice(&self) -> Option<String> {
        Some("accept".into())
    }
    fn set_direct_delivery(&self, _: bool) -> Result<(), String> {
        Ok(())
    }
}

/// The probe's commands, answered from memory.
#[derive(Default)]
struct FakeProbe {
    state: Mutex<ProbeState>,
}

#[derive(Default)]
struct ProbeState {
    installs: Vec<Value>,
    status: Value,
    /// Every command: its arguments and the bearer it was given.
    calls: Vec<(Vec<String>, Option<String>)>,
    /// `cloud install` fails with this sentence.
    install_error: Option<String>,
    /// `disconnect` fails while set.
    disconnect_fails: bool,
    cancelled: u32,
    /// `cloud install` connects this computer, then runs until cancelled.
    hold_install: bool,
    hold_before_connection: bool,
    held_events: Vec<mpsc::UnboundedSender<Value>>,
    /// `cloud install` connects this computer, then fails with this.
    fail_after_connected: Option<String>,
    /// `status` fails, as on an install whose setup did not finish.
    status_fails: bool,
    /// Held installs' completions, never sent.
    held: Vec<tokio::sync::oneshot::Sender<Result<(), UploaderError>>>,
    /// `cloud install` keeps this saved mode, as setup does for an install
    /// already made (`--keep-saved-sharing`), whatever mode it is asked for.
    keep_saved_mode: Option<String>,
    /// `sharing set` fails with these words while set.
    sharing_fails: Option<String>,
}

impl FakeProbe {
    fn calls(&self, command: &str) -> Vec<(Vec<String>, Option<String>)> {
        let state = self.state.lock().unwrap();
        state
            .calls
            .iter()
            .filter(|(args, _)| args.first().map(String::as_str) == Some(command))
            .cloned()
            .collect()
    }

    fn connected(site: &str) -> Value {
        json!({"directory": "/tmp/x", "site_url": site, "account_id": USER, "workspace_id": WORKSPACE, "org_id": ORG,
               "account_email": "ada@example.com", "account_name": "Ada", "sharing_mode": "new",
               "running": true, "paused": false, "upgrade_required": false})
    }
}

impl ProbeRunner for FakeProbe {
    fn status(
        &self,
        _: Option<std::path::PathBuf>,
        _: agent_relay_desktop_core::history::uploader::HistoryReader,
    ) -> BoxFuture<'_, Result<Value, UploaderError>> {
        self.run(vec!["status".into()], None)
    }
    fn run(
        &self,
        args: Vec<String>,
        _: Option<Duration>,
    ) -> BoxFuture<'_, Result<Value, UploaderError>> {
        let mut state = self.state.lock().unwrap();
        state.calls.push((args.clone(), None));
        let answer = match args[0].as_str() {
            "installs" => Ok(json!({ "installs": state.installs })),
            "status" if state.status_fails => Err(UploaderError::new("No status yet.")),
            "status" => Ok(state.status.clone()),
            "start" => Ok(json!({"running": true, "started": true})),
            "disconnect" if state.disconnect_fails => {
                Err(UploaderError::new("This workspace’s uploader is busy."))
            }
            "disconnect" => {
                state.installs.clear();
                Ok(json!({"disconnected": true}))
            }
            "sharing" if state.sharing_fails.is_some() => {
                Err(UploaderError::new(state.sharing_fails.clone().unwrap()))
            }
            "sharing" => {
                let mode = &args[args.iter().position(|a| a == "--mode").unwrap() + 1];
                for install in &mut state.installs {
                    install["sharing_mode"] = json!(mode);
                    install["sharing_unchosen"] = json!(false);
                }
                Ok(json!({"sharing_mode": mode, "regenerated": false}))
            }
            "sessions" if args[1] == "list" => Ok(
                json!({"sharing_mode": "new", "sessions": [{"source": "codex", "session_id": "a", "title": "a",
                    "cwd": null, "git_branch": null, "first_activity_ms": null, "last_activity_ms": null,
                    "is_agent": false, "included": false, "status": "not_shared"}]}),
            ),
            "sessions" if args[1] == "read" => Ok(json!({"entries": [], "next_cursor": null})),
            "sessions" if args[1] == "preview" => {
                Ok(json!({"sharing_mode": "selected", "sessions": []}))
            }
            "sessions" => Ok(json!({"included": [], "regenerated": false})),
            "reclaim" => Ok(json!({})),
            "pause" | "resume" => Ok(json!({"paused": args[0] == "pause"})),
            _ => Err(UploaderError::new("unknown command")),
        };
        Box::pin(async move { answer })
    }

    fn install(
        &self,
        args: Vec<String>,
        bearer: Option<Secret>,
    ) -> Result<InstallRun, UploaderError> {
        let mut state = self.state.lock().unwrap();
        state.calls.push((
            args.clone(),
            bearer.as_ref().map(|b| b.expose().to_string()),
        ));
        let (events, receiver) = mpsc::unbounded_channel();
        let (done, finished) = tokio::sync::oneshot::channel();
        let site = args[args.iter().position(|a| a == "--site-url").unwrap() + 1].clone();
        // The install has the mode setup asked for, and the setup reports
        // uploads it withheld for the operator policy.
        let mode = [
            ("--include-existing", "all"),
            ("--new-sessions-only", "new"),
            ("--selected-sessions-only", "selected"),
        ]
        .into_iter()
        .find(|(flag, _)| args.iter().any(|arg| arg == flag))
        .map_or("new", |(_, mode)| mode)
        .to_string();
        let mode = state.keep_saved_mode.clone().unwrap_or(mode);
        let has = |flag: &str| args.iter().any(|arg| arg == flag);
        let unchosen = has("--sharing-is-app-default");
        let connected = |site: &str| {
            let mut install = FakeProbe::connected(site);
            install["sharing_mode"] = json!(mode);
            install["sharing_unchosen"] = json!(unchosen);
            install
        };
        if args.iter().any(|arg| arg == "--withhold-uploads") {
            events.send(json!({"event": "withheld"})).unwrap();
        }
        match state.install_error.clone() {
            Some(message) => {
                let _ = done.send(Err(UploaderError::new(message)));
            }
            None if state.fail_after_connected.is_some() => {
                for event in [
                    json!({"event": "authenticated", "account_id": USER, "workspace_id": WORKSPACE}),
                    json!({"event": "connected", "account_id": USER, "workspace_id": WORKSPACE}),
                ] {
                    events.send(event).unwrap();
                }
                state.installs.push(connected(&site));
                let message = state.fail_after_connected.clone().unwrap();
                let _ = done.send(Err(UploaderError::new(message)));
            }
            None if state.hold_before_connection => {
                events.send(json!({"event":"authenticated", "account_id":USER, "workspace_id":WORKSPACE})).unwrap();
                state.held_events.push(events);
                state.held.push(done);
            }
            None if state.hold_install => {
                for event in [
                    json!({"event": "authenticated", "account_id": USER, "workspace_id": WORKSPACE}),
                    json!({"event": "connected", "account_id": USER, "workspace_id": WORKSPACE}),
                ] {
                    events.send(event).unwrap();
                }
                state.installs.push(connected(&site));
                state.held.push(done);
            }
            None => {
                for event in [
                    json!({"event": "authenticated", "account_id": USER, "workspace_id": WORKSPACE, "account_email": "ada@example.com"}),
                    json!({"event": "connected", "account_id": USER, "workspace_id": WORKSPACE}),
                    json!({"event": "progress", "progress": {"phase": "scanning", "source": "codex", "processedFiles": 1, "totalFiles": 2, "sessionsCaptured": 1}}),
                    json!({"event": "ready"}),
                ] {
                    events.send(event).unwrap();
                }
                state.installs.push(connected(&site));
                let _ = done.send(Ok(()));
            }
        }
        Ok(InstallRun {
            events: receiver,
            finished,
            cancel: Box::new(|| {}),
        })
    }

    fn cancel_all(&self) -> BoxFuture<'_, Result<(), UploaderError>> {
        self.state.lock().unwrap().cancelled += 1;
        Box::pin(async { Ok(()) })
    }
}

const ORG: &str = "org-1";

/// PostHog in memory: every event, accepted.
#[derive(Default)]
struct FakeAnalytics {
    events: Mutex<Vec<Value>>,
    delay: Mutex<Option<Duration>>,
}

impl TelemetrySender for FakeAnalytics {
    fn send(&self, batch: Vec<Value>) -> Result<(), String> {
        if let Some(delay) = *self.delay.lock().unwrap() {
            std::thread::sleep(delay);
        }
        self.events.lock().unwrap().extend(batch);
        Ok(())
    }
}

struct Harness {
    cloud: FakeCloud,
    analytics: Arc<FakeAnalytics>,
    telemetry: Arc<Telemetry>,
    probe: Arc<FakeProbe>,
    account: Arc<Account>,
    core: Arc<Core>,
    /// The keychain the account keeps a relay-node token in: never the
    /// person's own.
    keychain: Arc<MemoryKeychain>,
    _temp: tempfile::TempDir,
    home: PathBuf,
    socket: PathBuf,
    task: tokio::task::JoinHandle<anyhow::Result<()>>,
}

impl Harness {
    async fn start() -> Harness {
        Harness::start_with(|_, _| {}).await
    }

    async fn start_with(prepare: impl FnOnce(&FakeCloud, &Harnessing)) -> Harness {
        let temp = tempfile::tempdir().unwrap();
        Self::start_in(temp, prepare).await
    }

    async fn start_in(
        temp: tempfile::TempDir,
        prepare: impl FnOnce(&FakeCloud, &Harnessing),
    ) -> Harness {
        let cloud = FakeCloud::start().await;
        let home = temp.path().to_path_buf();
        let probe = Arc::new(FakeProbe::default());
        let setup = Harnessing {
            home: home.clone(),
            probe: probe.clone(),
            supervise_every: Mutex::new(None),
            cloud_token: Mutex::new(None),
            env: Mutex::new(BTreeMap::new()),
            site_analytics: Mutex::new(false),
            build_site: Mutex::new(None),
        };
        prepare(&cloud, &setup);
        let socket = home.join("run/core.sock");
        let mut env = BTreeMap::new();
        // Any Relaycast verification fails fast on a closed local port.
        env.insert(
            "RELAYCAST_URL".to_string(),
            cloud
                .state
                .lock()
                .unwrap()
                .relaycast_url
                .clone()
                .unwrap_or_else(|| "http://127.0.0.1:9".to_string()),
        );
        if let Some(token) = setup.cloud_token.lock().unwrap().clone() {
            env.insert("CLOUD_API_ACCESS_TOKEN".into(), token);
        }
        env.extend(setup.env.lock().unwrap().clone());
        let app_data_dir = home.join("app-data");
        let config = Config {
            paths: CorePaths::for_socket(socket.clone()).unwrap(),
            home: home.clone(),
            app_data_dir: app_data_dir.clone(),
            env: env.clone(),
            version: "0.0.0-test".into(),
            host_name: "Test Desk.local".into(),
            rediscover_every: Duration::from_secs(3600),
            push_timing: PushTiming::default(),
            delivery_timing: DeliveryTiming::default(),
        };
        paths::socket_directory(config.paths.directory()).unwrap();
        let bound = BoundSocket::bind(&config.paths).unwrap();
        let build_site = setup.build_site.lock().unwrap().clone();
        let mut account = Account::new(&env, &app_data_dir, Arc::new(Uploader::new(probe.clone())))
            .with_site(build_site.as_deref().unwrap_or(&cloud.site_url))
            .unwrap();
        if let Some(every) = *setup.supervise_every.lock().unwrap() {
            account.supervise_every = every;
        }
        let keychain = Arc::new(MemoryKeychain::default());
        account.relay_node_keychain = keychain.clone();
        let analytics = Arc::new(FakeAnalytics::default());
        let telemetry = Telemetry::new(
            TelemetryConfig {
                app_data_dir: app_data_dir.clone(),
                home: home.clone(),
                env: env.clone(),
                version: "0.0.0-test".into(),
                project: if *setup.site_analytics.lock().unwrap() {
                    PostHogProject::site_collector("https://site.example")
                } else {
                    PostHogProject::new("phc_test", "https://analytics.example.com")
                },
                session: Default::default(),
                clock: Arc::new(std::time::SystemTime::now),
                ticks: Arc::new(std::time::Instant::now),
            },
            analytics.clone(),
        );
        account.telemetry = Some(telemetry.clone());
        let account = Arc::new(account);
        let local = agent_relay_node::relay::local::LocalConfig::from_env(
            &|key| env.get(key).cloned(),
            &home,
        );
        let installer = agent_relay_desktop_core::mcp_settings::Installer::new(
            home.clone(),
            local.codex,
            local.claude,
            local.opencode,
        )
        .with_choices_path(app_data_dir.join("tool-integrations.json"));
        let _ = account.mcp_config.set(Arc::new(installer));
        let mut plugins = Plugins {
            cloud: account.clone() as Arc<dyn CloudAccess>,
            extensions: vec![Arc::new(
                agent_relay_desktop_core::account::plugin::AccountMethods(account.clone()),
            )],
            account: Some(account.clone().into_plugin()),
            ..Plugins::default()
        };
        account.register_coordination_advisories(&config, &mut plugins);
        let (core, signals) = Core::with_plugins(config, plugins);
        let task = tokio::spawn(daemon::run(core.clone(), bound, signals));
        Harness {
            cloud,
            analytics,
            telemetry,
            probe,
            account,
            core,
            keychain,
            _temp: temp,
            home,
            socket,
            task,
        }
    }

    async fn client(&self) -> Client {
        Client::connect(&self.socket).await
    }

    async fn setup_sign_in(
        &self,
        params: Value,
    ) -> Result<Value, agent_relay_node::relay::outbound::OutboundError> {
        self.setup_request("POST /setup/sign-in", params).await
    }

    async fn setup_request(
        &self,
        method: &str,
        params: Value,
    ) -> Result<Value, agent_relay_node::relay::outbound::OutboundError> {
        Arc::new(Setup::new(self.core.clone(), Arc::new(SetupDirect)))
            .handle(
                &DiscoveredSession {
                    target: Target {
                        kind: SessionKind::ClaudeTerminal,
                        id: "setup-test".into(),
                    },
                    title: "Setup test".into(),
                    directory: None,
                    updated_at_ms: None,
                    host: None,
                    live: true,
                    holder: None,
                },
                method,
                params.as_object().unwrap().clone(),
            )
            .await
    }

    /// What reached PostHog, once everything queued is sent.
    fn analytics(&self) -> Vec<Value> {
        assert!(self.telemetry.flush(Duration::from_secs(5)));
        self.analytics.events.lock().unwrap().clone()
    }

    fn account_state(&self) -> String {
        self.core.status().account.state_name()
    }

    fn store(&self) -> Value {
        serde_json::from_slice(
            &std::fs::read(self.home.join("app-data/injectable-agents.json")).unwrap_or_default(),
        )
        .unwrap_or(Value::Null)
    }

    async fn stop(self) {
        self.core.request_shutdown();
        let _ = self.task.await;
    }

    /// Restart only this test's fake core, keeping its actual data directory.
    async fn restart(self) -> Harness {
        self.core.request_shutdown();
        self.task.await.unwrap().unwrap();
        Self::start_in(self._temp, |_, _| {}).await
    }
}

/// What a test can arrange before the daemon starts.
struct Harnessing {
    home: PathBuf,
    probe: Arc<FakeProbe>,
    supervise_every: Mutex<Option<Duration>>,
    cloud_token: Mutex<Option<String>>,
    /// More of the core's environment.
    env: Mutex<BTreeMap<String, String>>,
    /// Telemetry is a site build's, for its analytics gateway.
    site_analytics: Mutex<bool>,
    /// The site this build signs in to, when not the fake Cloud's.
    build_site: Mutex<Option<String>>,
}

trait StateName {
    fn state_name(&self) -> String;
}

impl StateName for agent_relay_node::relay::state::AccountStatus {
    fn state_name(&self) -> String {
        serde_json::to_value(self.state)
            .unwrap()
            .as_str()
            .unwrap()
            .to_string()
    }
}

#[tokio::test]
async fn a_device_sign_in_connects_the_workspace_and_the_uploader_with_one_approval() {
    let harness = Harness::start().await;
    let mut client = harness.client().await;
    client
        .ok("subscribe", json!({"topics": ["sign_in", "status"]}))
        .await;
    let started = client
        .ok(
            "account.sign_in",
            json!({"sharing": "new", "flow": "device"}),
        )
        .await;
    assert_eq!(started["state"], "pending_approval");
    assert_eq!(started["phase"], "waiting_for_device_approval");
    assert_eq!(started["user_code"], "ABCD-EFGH");
    assert_eq!(
        started["verification_url_complete"],
        format!("{}/device?code=ABCD-EFGH", harness.cloud.site_url)
    );
    assert!(started.get("device_code").is_none());
    assert!(!started.to_string().contains("secret-device-code"));

    eventually("signed in", || harness.account_state() == "signed_in").await;

    // The probe connected with the approved session: no second approval.
    let installs = harness.probe.calls("cloud");
    assert_eq!(installs.len(), 1);
    let (args, bearer) = &installs[0];
    assert!(args.contains(&"--new-sessions-only".to_string()));
    // A reconnect keeps the install's saved sharing choice.
    assert!(args.contains(&"--keep-saved-sharing".to_string()));
    assert!(args.windows(2).any(|w| w == ["--workspace", WORKSPACE]));
    assert_eq!(bearer.as_deref(), Some("access-1"));

    // The session is kept, renewable, in the store; the account's Relaycast
    // workspace is resolved into it and discovered.
    let store = harness.store();
    assert_eq!(store["cloudSession"]["accessToken"], "access-1");
    assert_eq!(store["cloudSession"]["refreshToken"], "refresh-1");
    assert_eq!(store["cloud"]["key"], ACCOUNT_KEY);
    assert_eq!(store["cloud"]["accountWorkspaceID"], WORKSPACE);
    let status = client.ok("status.get", json!({})).await;
    assert_eq!(status["workspace"]["state"], "found");
    assert_eq!(status["account"]["workspace_id"], WORKSPACE);
    assert_eq!(status["account"]["workspace_name"], "Acme");
    assert_eq!(status["account"]["person"]["id"], USER);
    assert_eq!(status["account"]["person"]["email"], "ada@example.com");
    assert!(!status.to_string().contains("access-1"));

    // The CloudAccess the rest of the core uses is this account.
    let account = harness.account.account().unwrap();
    assert_eq!(account.workspace_id, WORKSPACE);
    assert_eq!(account.user_id.as_deref(), Some(USER));

    // Progress and the approval link were published on `sign_in`.
    client.ok("status.get", json!({})).await;
    let sign_in: Vec<&Value> = client
        .events
        .iter()
        .filter(|e| e["params"]["topic"] == "sign_in")
        .map(|e| &e["params"]["data"])
        .collect();
    assert!(sign_in.iter().any(|d| d["user_code"] == "ABCD-EFGH"));
    assert!(sign_in
        .iter()
        .any(|d| d["progress"]["sessions_captured"] == 1));
    assert!(sign_in.iter().any(|d| d["state"] == "signed_in"));
    harness.stop().await;
}

/// The account signs in to its fake Cloud, not the production site this
/// test binary was built for, so the first production sign-in's launch at
/// login does not run: it would write a real autostart entry (on Windows,
/// a Run value on the developer's own account).
#[tokio::test]
async fn a_sign_in_against_a_fake_cloud_leaves_launch_at_login_alone() {
    let harness = Harness::start().await;
    assert!(harness.account.launch_at_login_after_sign_in);
    let mut client = harness.client().await;
    client
        .ok(
            "account.sign_in",
            json!({"sharing": "new", "flow": "device"}),
        )
        .await;
    eventually("signed in", || harness.account_state() == "signed_in").await;
    // The state turns signed-in before the attempt's remaining work, which
    // ends with the launch-at-login gate, so wait for all of it.
    eventually("sign-in finished", || harness.account.attempt_finished()).await;
    assert!(!harness
        .home
        .join("app-data/launch-at-login-configured")
        .exists());
    assert!(!harness
        .home
        .join(".config/autostart/agent-relay.desktop")
        .exists());
    harness.stop().await;
}

#[tokio::test]
async fn browser_continuation_preserves_the_requested_workspace() {
    for entry in ["default", "browser", "rejected_saved"] {
        let harness = Harness::start_with(move |cloud, setup| {
            if entry == "rejected_saved" {
                keep_live_session(cloud, setup);
                cloud.expire_access();
                cloud.state.lock().unwrap().refresh_tokens.clear();
            }
        })
        .await;
        let mut client = harness.client().await;
        let mut params = json!({"sharing": "selected", "workspace": WORKSPACE});
        if entry == "browser" {
            params["flow"] = json!("browser");
        }
        client.ok("account.sign_in", params).await;
        eventually("workspace browser link", || {
            harness.account_state() == "pending_approval"
        })
        .await;
        let report = client.ok("account.status", json!({})).await;
        let url = url::Url::parse(report["verification_url_complete"].as_str().unwrap()).unwrap();
        let login = if entry == "browser" {
            let next = url
                .query_pairs()
                .find(|(key, _)| key == "next")
                .unwrap()
                .1
                .into_owned();
            url.join(&next).unwrap()
        } else {
            url
        };
        assert_eq!(
            login
                .query_pairs()
                .find(|(key, _)| key == "workspace")
                .map(|(_, value)| value.into_owned()),
            Some(WORKSPACE.to_owned()),
            "{entry} must preserve the requested workspace through the browser handoff"
        );
        client.ok("account.sign_in.cancel", json!({})).await;
        harness.stop().await;
    }
}

#[tokio::test]
async fn a_browser_sign_in_returns_to_the_loopback_receiver_and_exchanges_with_pkce() {
    for entry in ["browser", "google", "microsoft", "default", "setup"] {
        let harness = Harness::start().await;
        let mut client = harness.client().await;
        let started =
            if entry == "setup" {
                let response = harness
                    .setup_sign_in(json!({"flow":"browser"}))
                    .await
                    .unwrap();
                assert!(["preparing", "pending_approval"]
                    .contains(&response["status"].as_str().unwrap()));
                eventually("browser link", || {
                    harness.account_state() == "pending_approval"
                })
                .await;
                harness
                    .setup_request("GET /setup/status", json!({}))
                    .await
                    .unwrap()
            } else {
                let params = if matches!(entry, "google" | "microsoft") {
                    json!({"sharing": "all", "flow": "browser", "provider": entry})
                } else if entry == "browser" {
                    json!({"sharing": "all", "flow": "browser"})
                } else {
                    json!({"sharing": "all"})
                };
                let response = client.ok("account.sign_in", params).await;
                assert!(["preparing", "pending_approval"]
                    .contains(&response["state"].as_str().unwrap()));
                eventually("browser link", || {
                    harness.account_state() == "pending_approval"
                })
                .await;
                let pending = client.ok("account.status", json!({})).await;
                assert_eq!(pending["phase"], "waiting_for_browser");
                pending
            };
        assert!(
            started["user_code"].is_null(),
            "{entry} must not request a device code"
        );
        assert!(harness
            .cloud
            .requests("/cloud/api/v1/auth/device/start")
            .is_empty());
        let link = started["verification_url_complete"]
            .as_str()
            .unwrap()
            .to_string();
        let path = if entry == "microsoft" {
            "/cloud/api/auth/microsoft/start?next="
        } else if matches!(entry, "browser" | "google") {
            "/cloud/api/auth/google/start?next="
        } else {
            "/cloud/api/v1/cli/login?"
        };
        assert!(link.starts_with(&format!("{}{path}", harness.cloud.site_url)));

        // What the browser does after Google: Cloud redirects to the receiver.
        let decoded = link.replace("%3D", "=").replace("%26", "&");
        let redirect = decoded
            .split("redirect_uri=")
            .nth(1)
            .unwrap()
            .split('&')
            .next()
            .unwrap()
            .to_string();
        let challenge = decoded
            .split("code_challenge=")
            .nth(1)
            .unwrap()
            .split('&')
            .next()
            .unwrap()
            .to_string();
        let (handoff, _) = harness.cloud.issue();
        let forged = reqwest_get(&format!(
            "{}?access_token=x&api_url=https://evil.example/cloud",
            redirect
        ))
        .await;
        assert!(forged.starts_with("HTTP/1.1 400"));
        let accepted = reqwest_get(&format!(
            "{redirect}?access_token={handoff}&api_url={}/cloud",
            harness.cloud.site_url
        ))
        .await;
        assert!(accepted.starts_with("HTTP/1.1 200"), "{accepted}");

        eventually("signed in", || harness.account_state() == "signed_in").await;
        let exchange = harness.cloud.requests("/cloud/api/v1/auth/desktop/session");
        assert_eq!(exchange.len(), 1);
        assert_eq!(exchange[0].bearer.as_deref(), Some(handoff.as_str()));
        let verifier = exchange[0].body["codeVerifier"].as_str().unwrap();
        let digest = base64_url(&Sha256::digest(verifier.as_bytes()));
        assert_eq!(digest, challenge);
        // The renewable session from the exchange is the one kept and used.
        let store = harness.store();
        assert_eq!(store["cloudSession"]["accessToken"], "access-2");
        assert_eq!(store["cloudSession"]["refreshToken"], "refresh-2");
        let (args, bearer) = &harness.probe.calls("cloud")[0];
        assert_eq!(
            args.contains(&"--include-existing".to_string()),
            entry != "setup"
        );
        assert_eq!(bearer.as_deref(), Some("access-2"));
        harness.stop().await;
    }
}

fn base64_url(bytes: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

/// One GET over a raw socket, the way a browser reaches the receiver.
async fn reqwest_get(url: &str) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let rest = url.strip_prefix("http://").unwrap();
    let (authority, path) = rest.split_at(rest.find('/').unwrap());
    let mut stream = tokio::net::TcpStream::connect(authority).await.unwrap();
    stream
        .write_all(format!("GET {path} HTTP/1.1\r\nHost: {authority}\r\n\r\n").as_bytes())
        .await
        .unwrap();
    let mut answer = String::new();
    let _ = stream.read_to_string(&mut answer).await;
    answer
}

#[tokio::test]
async fn choosing_another_account_bypasses_a_valid_saved_login() {
    let harness = Harness::start_with(|cloud, setup| {
        let (access, refresh) = cloud.issue();
        std::fs::create_dir_all(setup.home.join("app-data")).unwrap();
        std::fs::write(
            setup.home.join("app-data/cloud-session.json"),
            json!({"apiUrl": format!("{}/cloud", cloud.site_url), "accessToken": access,
                   "accessTokenExpiresAt": "2099-01-01T00:00:00Z", "refreshToken": refresh})
            .to_string(),
        )
        .unwrap();
    })
    .await;
    let mut client = harness.client().await;
    let started = client
        .ok(
            "account.sign_in",
            json!({"flow":"browser", "sharing":"selected"}),
        )
        .await;
    assert_eq!(started["state"], "pending_approval");
    assert!(started["verification_url_complete"]
        .as_str()
        .unwrap()
        .starts_with(&format!(
            "{}/cloud/api/auth/google/start?next=",
            harness.cloud.site_url
        )));
    assert!(harness.probe.calls("cloud").is_empty());
    client.ok("account.sign_in.cancel", json!({})).await;
    harness.stop().await;
}

#[tokio::test]
async fn revoked_saved_credentials_continue_to_browser_in_the_same_attempt() {
    let harness = Harness::start_with(|cloud, setup| {
        let (access, refresh) = cloud.issue();
        std::fs::create_dir_all(setup.home.join("app-data")).unwrap();
        std::fs::write(
            setup.home.join("app-data/cloud-session.json"),
            json!({"apiUrl":format!("{}/cloud",cloud.site_url),"accessToken":access,
                "accessTokenExpiresAt":"2099-01-01T00:00:00Z","refreshToken":refresh})
            .to_string(),
        )
        .unwrap();
        cloud.expire_access();
        cloud.state.lock().unwrap().refresh_tokens.clear();
    })
    .await;
    let mut client = harness.client().await;
    client
        .ok("account.sign_in", json!({"sharing":"selected"}))
        .await;
    eventually("browser after saved rejection", || {
        harness.account_state() == "pending_approval"
    })
    .await;
    let report = client.ok("account.status", json!({})).await;
    let link = report["verification_url_complete"].as_str().unwrap();
    assert!(link.starts_with(&format!(
        "{}/cloud/api/v1/cli/login?",
        harness.cloud.site_url
    )));
    let redirect = link
        .split("redirect_uri=")
        .nth(1)
        .unwrap()
        .split('&')
        .next()
        .unwrap();
    let (handoff, _) = harness.cloud.issue();
    assert!(reqwest_get(&format!(
        "{redirect}?access_token={handoff}&api_url={}/cloud",
        harness.cloud.site_url
    ))
    .await
    .starts_with("HTTP/1.1 200"));
    eventually("signed in", || harness.account_state() == "signed_in").await;
    assert_eq!(harness.store()["cloudSession"]["refreshToken"], "refresh-3");
    assert_eq!(
        harness
            .cloud
            .requests("/cloud/api/v1/auth/token/refresh")
            .len(),
        1
    );
    harness.stop().await;
}

#[tokio::test]
async fn setup_status_exposes_a_browser_link_that_arrives_after_a_saved_login_is_rejected() {
    let gate = Arc::new(tokio::sync::Notify::new());
    let response_gate = gate.clone();
    let harness = Harness::start_with(move |cloud, setup| {
        keep_live_session(cloud, setup);
        cloud.expire_access();
        cloud.state.lock().unwrap().refresh_tokens.clear();
        cloud.state.lock().unwrap().whoami_gate = Some(response_gate);
    })
    .await;
    let started = tokio::time::timeout(
        Duration::from_secs(1),
        harness.setup_sign_in(json!({"flow":"browser"})),
    )
    .await
    .expect("setup must return before Cloud answers")
    .unwrap();
    assert_eq!(started["status"], "preparing");
    gate.notify_one();
    eventually("browser continuation", || {
        harness.account_state() == "pending_approval"
    })
    .await;
    let status = harness
        .setup_request("GET /setup/status", json!({}))
        .await
        .unwrap();
    assert_eq!(status["sign_in"], "pending_approval");
    assert_eq!(status["sign_in_phase"], "waiting_for_browser");
    assert!(status["verification_url_complete"]
        .as_str()
        .unwrap()
        .starts_with(&format!(
            "{}/cloud/api/v1/cli/login?",
            harness.cloud.site_url
        )));
    assert!(status["user_code"].is_null());
    let mut client = harness.client().await;
    client.ok("account.sign_in.cancel", json!({})).await;
    harness.stop().await;
}

#[tokio::test]
async fn saved_session_refresh_does_not_block_sign_in_or_cancellation() {
    for (cancel, fresh) in [(false, false), (true, false), (true, true)] {
        let gate = Arc::new(tokio::sync::Notify::new());
        let response_gate = gate.clone();
        let harness = Harness::start_with(move |cloud, setup| {
            let (access, refresh) = cloud.issue();
            cloud.state.lock().unwrap().refresh_gate = Some(response_gate);
            if fresh { cloud.expire_access(); }
            std::fs::create_dir_all(setup.home.join("app-data")).unwrap();
            std::fs::write(
                setup.home.join("app-data/cloud-session.json"),
                json!({"apiUrl":format!("{}/cloud",cloud.site_url),"accessToken":access,
                    "accessTokenExpiresAt": if fresh { "2099-01-01T00:00:00Z" } else { "2000-01-01T00:00:00Z" },"refreshToken":refresh})
                .to_string(),
            )
            .unwrap();
        })
        .await;
        let mut client = harness.client().await;
        let started = tokio::time::timeout(
            Duration::from_secs(1),
            client.ok("account.sign_in", json!({"sharing":"selected"})),
        )
        .await
        .expect("sign-in must not wait for saved-session refresh");
        assert_eq!(started["state"], "preparing");
        eventually("refresh request", || {
            !harness
                .cloud
                .requests("/cloud/api/v1/auth/token/refresh")
                .is_empty()
        })
        .await;
        if cancel {
            client.ok("account.sign_in.cancel", json!({})).await;
            assert_eq!(harness.account_state(), "signed_out");
            assert_eq!(harness.store()["cloudSession"]["refreshToken"], "refresh-1");
        }
        gate.notify_one();
        eventually("rotated token retained", || {
            harness.store()["cloudSession"]["refreshToken"] == "refresh-2"
        })
        .await;
        if !cancel {
            eventually("signed in", || harness.account_state() == "signed_in").await;
        } else {
            assert_eq!(harness.account_state(), "signed_out");
            assert!(harness.probe.calls("cloud").is_empty());
        }
        harness.stop().await;
    }
}

#[tokio::test]
async fn cancelling_account_switch_restores_the_rotated_saved_session() {
    let gate = Arc::new(tokio::sync::Notify::new());
    let response_gate = gate.clone();
    let harness = Harness::start_with(move |cloud, setup| {
        let (access, refresh) = cloud.issue();
        cloud.state.lock().unwrap().refresh_gate = Some(response_gate);
        setup.probe.state.lock().unwrap().hold_install = true;
        std::fs::create_dir_all(setup.home.join("app-data")).unwrap();
        std::fs::write(
            setup.home.join("app-data/cloud-session.json"),
            json!({"apiUrl":format!("{}/cloud",cloud.site_url),"accessToken":access,
                "accessTokenExpiresAt":"2000-01-01T00:00:00Z","refreshToken":refresh})
            .to_string(),
        )
        .unwrap();
    })
    .await;
    let mut client = harness.client().await;
    client
        .ok("account.sign_in", json!({"sharing":"selected"}))
        .await;
    eventually("refresh rotated remotely", || {
        !harness
            .cloud
            .requests("/cloud/api/v1/auth/token/refresh")
            .is_empty()
    })
    .await;
    client.ok("account.sign_in.cancel", json!({})).await;
    let report = client
        .ok(
            "account.sign_in",
            json!({"sharing":"selected","flow":"browser"}),
        )
        .await;
    let link = report["verification_url_complete"]
        .as_str()
        .unwrap()
        .replace("%3D", "=")
        .replace("%26", "&");
    let redirect = link
        .split("redirect_uri=")
        .nth(1)
        .unwrap()
        .split('&')
        .next()
        .unwrap();
    let (handoff, _) = harness.cloud.issue();
    assert!(reqwest_get(&format!(
        "{redirect}?access_token={handoff}&api_url={}/cloud",
        harness.cloud.site_url
    ))
    .await
    .starts_with("HTTP/1.1 200"));
    eventually("new account validated", || {
        !harness
            .cloud
            .requests("/cloud/api/v1/auth/whoami")
            .is_empty()
    })
    .await;
    // The new attempt must not capture an undo snapshot until the old refresh
    // returns. Without synchronization this observation completes immediately.
    let replaced_early = tokio::time::timeout(Duration::from_millis(200), async {
        while harness.store()["cloudSession"]["refreshToken"] != "refresh-4" {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await;
    assert!(
        replaced_early.is_err(),
        "account switch raced the rotating saved credentials"
    );
    gate.notify_one();
    eventually("new account install", || {
        !harness.probe.calls("cloud").is_empty()
    })
    .await;
    assert_eq!(harness.store()["cloudSession"]["refreshToken"], "refresh-4");
    client.ok("account.sign_in.cancel", json!({})).await;
    assert_eq!(harness.store()["cloudSession"]["refreshToken"], "refresh-2");
    assert!(harness
        .cloud
        .state
        .lock()
        .unwrap()
        .refresh_tokens
        .contains_key("refresh-2"));
    harness.stop().await;
}

#[tokio::test]
async fn saved_login_validation_is_background_work_and_is_not_duplicated() {
    for status in [None, Some(503)] {
        let gate = Arc::new(tokio::sync::Notify::new());
        let response_gate = gate.clone();
        let harness = Harness::start_with(move |cloud, setup| {
            keep_live_session(cloud, setup);
            let mut state = cloud.state.lock().unwrap();
            state.whoami_gate = Some(response_gate);
            state.whoami_status = status;
        })
        .await;
        let mut client = harness.client().await;
        // Cloud cannot answer until we release the gate. The RPC must already
        // have returned, including when the eventual answer is a server error.
        let started = tokio::time::timeout(
            Duration::from_secs(1),
            client.ok("account.sign_in", json!({"sharing":"selected"})),
        )
        .await
        .expect("sign-in must not wait for Cloud's identity response");
        assert_eq!(started["state"], "preparing");
        eventually("identity request", || {
            !harness
                .cloud
                .requests("/cloud/api/v1/auth/whoami")
                .is_empty()
        })
        .await;
        gate.notify_one();
        let expected = if status.is_none() {
            "signed_in"
        } else {
            "error"
        };
        eventually(expected, || harness.account_state() == expected).await;
        assert_eq!(harness.cloud.requests("/cloud/api/v1/auth/whoami").len(), 1);
        if status.is_some() {
            assert!(
                client.ok("account.status", json!({})).await["verification_url_complete"].is_null()
            );
        }
        harness.stop().await;
    }
}

#[tokio::test]
async fn a_kept_session_is_reused_without_asking_the_person() {
    // The Linux app's former session file is imported into the store once.
    let issued = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    let seen = issued.clone();
    let harness = Harness::start_with(move |cloud, setup| {
        let (access, refresh) = cloud.issue();
        *seen.lock().unwrap() = access.clone();
        std::fs::create_dir_all(setup.home.join("app-data")).unwrap();
        std::fs::write(
            setup.home.join("app-data/cloud-session.json"),
            json!({"apiUrl": format!("{}/cloud", cloud.site_url), "accessToken": access,
                       "accessTokenExpiresAt": "2099-01-01T00:00:00Z", "refreshToken": refresh})
            .to_string(),
        )
        .unwrap();
    })
    .await;
    let access = issued.lock().unwrap().clone();
    assert!(!harness.home.join("app-data/cloud-session.json").exists());
    assert_eq!(harness.store()["cloudSession"]["accessToken"], access);
    let mut client = harness.client().await;
    let started = client
        .ok("account.sign_in", json!({"sharing": "selected"}))
        .await;
    assert_eq!(started["state"], "preparing");
    eventually("signed in", || harness.account_state() == "signed_in").await;
    assert_eq!(
        client.ok("account.status", json!({})).await["reused_login"],
        true
    );
    assert!(harness
        .cloud
        .requests("/cloud/api/v1/auth/device/start")
        .is_empty());
    assert_eq!(
        harness.probe.calls("cloud")[0].1.as_deref(),
        Some(access.as_str())
    );
    harness.stop().await;
}

#[tokio::test]
async fn cloud_calls_refresh_a_refused_session_once_and_keep_the_rotated_one() {
    let harness = Harness::start_with(|_, setup| {
        setup.probe.state.lock().unwrap().installs = vec![];
    })
    .await;
    let mut client = harness.client().await;
    client
        .ok(
            "account.sign_in",
            json!({"sharing": "new", "flow": "device"}),
        )
        .await;
    eventually("signed in", || harness.account_state() == "signed_in").await;
    // Cloud revokes every access token server-side; the session still
    // looks fresh here.
    harness.cloud.expire_access();
    let people = client.ok("people.list", json!({})).await;
    assert_eq!(people["people"], json!([]));
    let refreshes = harness.cloud.requests("/cloud/api/v1/auth/token/refresh");
    assert_eq!(refreshes.len(), 1);
    assert_eq!(refreshes[0].body["refreshToken"], "refresh-1");
    let members = harness.cloud.requests("/cloud/api/v1/members");
    assert_eq!(members.len(), 2);
    assert_eq!(members[1].bearer.as_deref(), Some("access-2"));
    let store = harness.store();
    assert_eq!(store["cloudSession"]["refreshToken"], "refresh-2");

    // A session Cloud refuses outright is dropped, and the person asked to
    // sign in again.
    harness.cloud.expire_access();
    harness.cloud.state.lock().unwrap().refresh_tokens.clear();
    let (kind, message) = client.error("people.list", json!({})).await;
    assert_eq!(kind, "not_signed_in");
    assert!(message.contains("sign in again"), "{message}");
    assert!(harness.store()["cloudSession"].is_null());
    harness.stop().await;
}

/// Polls `GET /setup/status` until `sign_in` reads `want`.
async fn sign_in_reads(harness: &Harness, want: &str) -> Value {
    let mut status = Value::Null;
    for _ in 0..300 {
        status = harness
            .setup_request("GET /setup/status", json!({}))
            .await
            .unwrap();
        if status["sign_in"] == want {
            return status;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("sign_in stayed {}, not {want}", status["sign_in"]);
}

#[tokio::test]
async fn a_session_another_process_rotated_is_adopted_not_refreshed_again() {
    let harness = Harness::start_with(|_, setup| {
        setup.probe.state.lock().unwrap().installs = vec![];
    })
    .await;
    let mut client = harness.client().await;
    client
        .ok(
            "account.sign_in",
            json!({"sharing": "new", "flow": "device"}),
        )
        .await;
    eventually("signed in", || harness.account_state() == "signed_in").await;
    // Another process keeping this store refreshes the session first: Cloud
    // retires this core's pair, and the new one is only on disk.
    let (access, refresh) = harness.cloud.issue();
    {
        let mut cloud = harness.cloud.state.lock().unwrap();
        cloud.refresh_tokens.remove("refresh-1");
        cloud.valid.retain(|token| *token == access);
    }
    let mut store = harness.store();
    store["cloudSession"]["accessToken"] = json!(access);
    store["cloudSession"]["refreshToken"] = json!(refresh);
    std::fs::write(
        harness.home.join("app-data/injectable-agents.json"),
        store.to_string(),
    )
    .unwrap();
    // Cloud refuses this core's stale access token: the renewal adopts the
    // rotated session instead of refreshing a retired token (which Cloud
    // would refuse, and which used to forget the session for good).
    let people = client.ok("people.list", json!({})).await;
    assert_eq!(people["people"], json!([]));
    assert!(harness
        .cloud
        .requests("/cloud/api/v1/auth/token/refresh")
        .is_empty());
    let members = harness.cloud.requests("/cloud/api/v1/members");
    assert_eq!(
        members.last().unwrap().bearer.as_deref(),
        Some(access.as_str())
    );
    assert_eq!(
        harness.store()["cloudSession"]["refreshToken"],
        json!(refresh)
    );
    let account = client.ok("account.status", json!({})).await;
    assert_ne!(account["needs_sign_in"], true);
    harness.stop().await;
}

#[tokio::test]
async fn concurrent_cloud_calls_refresh_an_expired_session_once() {
    let harness = Harness::start_with(|_, setup| {
        setup.probe.state.lock().unwrap().installs = vec![];
    })
    .await;
    let mut client = harness.client().await;
    client
        .ok(
            "account.sign_in",
            json!({"sharing": "new", "flow": "device"}),
        )
        .await;
    eventually("signed in", || harness.account_state() == "signed_in").await;
    harness.cloud.expire_access();
    let mut second = harness.client().await;
    let (first, other) = tokio::join!(
        client.ok("people.list", json!({})),
        second.ok("people.list", json!({}))
    );
    assert_eq!(first["people"], json!([]));
    assert_eq!(other["people"], json!([]));
    // One rotation: the second call used the pair the first one saved.
    assert_eq!(
        harness
            .cloud
            .requests("/cloud/api/v1/auth/token/refresh")
            .len(),
        1
    );
    assert_eq!(harness.store()["cloudSession"]["refreshToken"], "refresh-2");
    harness.stop().await;
}

#[tokio::test]
async fn only_a_fresh_request_can_clear_a_refusal_on_the_same_cloud_session() {
    const MEMBERS: &str = "/cloud/api/v1/members";
    const REFRESH: &str = "/cloud/api/v1/auth/token/refresh";
    const WORKSPACES: &str = "/cloud/api/v1/auth/desktop/workspaces";
    let harness = Harness::start_with(|_, setup| {
        setup.probe.state.lock().unwrap().installs = vec![];
    })
    .await;
    let mut client = harness.client().await;
    client
        .ok(
            "account.sign_in",
            json!({"sharing": "new", "flow": "device"}),
        )
        .await;
    eventually("signed in", || harness.account_state() == "signed_in").await;

    let refresh_gate = Arc::new(tokio::sync::Notify::new());
    let refusal_gate = Arc::new(tokio::sync::Notify::new());
    let success_gate = Arc::new(tokio::sync::Notify::new());
    let refreshes = harness.cloud.requests(REFRESH).len();
    let members = harness.cloud.requests(MEMBERS).len();
    {
        let mut cloud = harness.cloud.state.lock().unwrap();
        cloud.members_refused = true;
        cloud.refresh_gate = Some(refresh_gate.clone());
    }
    let refused = {
        let mut client = harness.client().await;
        tokio::spawn(async move { client.error("people.list", json!({})).await })
    };
    eventually("first refusal started a refresh", || {
        harness.cloud.requests(REFRESH).len() > refreshes
    })
    .await;
    {
        let mut cloud = harness.cloud.state.lock().unwrap();
        cloud
            .response_gates
            .insert(MEMBERS.into(), refusal_gate.clone());
        cloud
            .response_gates
            .insert(WORKSPACES.into(), success_gate.clone());
        cloud.desktop_workspaces = Some(json!([]));
    }
    refresh_gate.notify_one();
    eventually("the renewed request reached Cloud", || {
        harness.cloud.requests(MEMBERS).len() == members + 2
    })
    .await;
    let workspaces = harness.cloud.requests(WORKSPACES).len();
    let older = {
        let account = harness.account.clone();
        tokio::spawn(async move {
            account
                .request("GET", "/auth/desktop/workspaces".into(), None)
                .await
        })
    };
    eventually("the successful request used the renewed session", || {
        harness.cloud.requests(WORKSPACES).len() == workspaces + 1
    })
    .await;
    let renewed = harness.cloud.requests(MEMBERS).pop().unwrap().bearer;
    assert!(renewed.is_some());
    assert!(harness.cloud.requests(WORKSPACES).pop().unwrap().bearer == renewed);
    // Both per-path gates stay installed until their requests finish.
    refusal_gate.notify_one();
    assert_eq!(refused.await.unwrap().0, "not_signed_in");
    assert_eq!(
        client.ok("account.status", json!({})).await["needs_sign_in"],
        true
    );

    success_gate.notify_one();
    older.await.unwrap().unwrap();
    assert_eq!(
        client.ok("account.status", json!({})).await["needs_sign_in"],
        true
    );

    {
        let mut cloud = harness.cloud.state.lock().unwrap();
        cloud.response_gates.remove(MEMBERS);
        cloud.members_refused = false;
    }
    client.ok("people.list", json!({})).await;
    assert!(harness.cloud.requests(MEMBERS).pop().unwrap().bearer == renewed);
    assert_ne!(
        client.ok("account.status", json!({})).await["needs_sign_in"],
        true
    );
    assert_eq!(harness.cloud.requests(REFRESH).len(), refreshes + 1);
    harness.stop().await;
}

#[tokio::test]
async fn a_session_cloud_refuses_after_a_refresh_asks_to_sign_in_again() {
    let harness = Harness::start_with(|_, setup| {
        setup.probe.state.lock().unwrap().installs = vec![];
    })
    .await;
    let mut client = harness.client().await;
    client
        .ok(
            "account.sign_in",
            json!({"sharing": "new", "flow": "device"}),
        )
        .await;
    eventually("signed in", || harness.account_state() == "signed_in").await;
    let account = client.ok("account.status", json!({})).await;
    assert_ne!(account["needs_sign_in"], true);
    harness.cloud.expire_access();
    harness.cloud.state.lock().unwrap().refresh_tokens.clear();
    let (kind, _) = client.error("people.list", json!({})).await;
    assert_eq!(kind, "not_signed_in");
    // The account no longer claims to be plainly signed in.
    let account = client.ok("account.status", json!({})).await;
    assert_eq!(account["state"], "signed_in");
    assert_eq!(account["needs_sign_in"], true);
    let status = sign_in_reads(&harness, "needs_sign_in").await;
    assert_eq!(status["signed_in"], false);
    harness.stop().await;
}

#[tokio::test]
async fn a_call_cloud_refuses_even_renewed_asks_to_sign_in_again_until_one_works() {
    let harness = Harness::start_with(|_, setup| {
        setup.probe.state.lock().unwrap().installs = vec![];
    })
    .await;
    let mut client = harness.client().await;
    client
        .ok(
            "account.sign_in",
            json!({"sharing": "new", "flow": "device"}),
        )
        .await;
    eventually("signed in", || harness.account_state() == "signed_in").await;
    harness.cloud.state.lock().unwrap().members_refused = true;
    let (kind, _) = client.error("people.list", json!({})).await;
    assert_eq!(kind, "not_signed_in");
    // Renewed once, and the renewed session refused too: ask the person.
    assert_eq!(
        harness
            .cloud
            .requests("/cloud/api/v1/auth/token/refresh")
            .len(),
        1
    );
    let account = client.ok("account.status", json!({})).await;
    assert_eq!(account["needs_sign_in"], true);
    // A call Cloud answers again clears it.
    harness.cloud.state.lock().unwrap().members_refused = false;
    client.ok("people.list", json!({})).await;
    let account = client.ok("account.status", json!({})).await;
    assert_ne!(account["needs_sign_in"], true);
    harness.stop().await;
}

#[tokio::test]
async fn signing_in_again_after_cloud_refuses_a_renewed_session_asks_the_person() {
    let harness = Harness::start_with(|_, setup| {
        setup.probe.state.lock().unwrap().installs = vec![];
    })
    .await;
    let mut client = harness.client().await;
    client
        .ok(
            "account.sign_in",
            json!({"sharing": "new", "flow": "device"}),
        )
        .await;
    eventually("signed in", || harness.account_state() == "signed_in").await;
    harness.cloud.state.lock().unwrap().members_refused = true;
    let (kind, _) = client.error("people.list", json!({})).await;
    assert_eq!(kind, "not_signed_in");
    let account = client.ok("account.status", json!({})).await;
    assert_eq!(account["needs_sign_in"], true);
    // The renewed access token still looks fresh, yet Sign in again asks.
    let started = client
        .ok(
            "account.sign_in",
            json!({"sharing": "new", "flow": "device"}),
        )
        .await;
    assert_eq!(started["state"], "pending_approval");
    assert_eq!(started["phase"], "waiting_for_device_approval");
    harness.stop().await;
}

#[tokio::test]
async fn a_late_cloud_success_does_not_clear_a_refusal_after_renewal() {
    const MEMBERS: &str = "/cloud/api/v1/members";
    const REFRESH: &str = "/cloud/api/v1/auth/token/refresh";
    let harness = Harness::start_with(|_, setup| {
        setup.probe.state.lock().unwrap().installs = vec![];
    })
    .await;
    let mut client = harness.client().await;
    let sign_in = json!({"sharing": "new", "flow": "device"});
    client.ok("account.sign_in", sign_in.clone()).await;
    eventually("signed in", || harness.account_state() == "signed_in").await;

    let (parked, release) = harness.cloud.hold_next_response(MEMBERS);
    let older = {
        let account = harness.account.clone();
        tokio::spawn(async move { account.request("GET", "/members".into(), None).await })
    };
    tokio::time::timeout(support::bridge::WAIT, parked)
        .await
        .expect("the earlier Cloud answer parked")
        .unwrap();
    harness.cloud.state.lock().unwrap().members_refused = true;
    let refreshes = harness.cloud.requests(REFRESH).len();
    let (kind, _) = client.error("people.list", json!({})).await;
    assert_eq!(kind, "not_signed_in");
    assert_eq!(harness.cloud.requests(REFRESH).len(), refreshes + 1);
    let refused = client.ok("account.status", json!({})).await;
    assert_eq!(refused["needs_sign_in"], true);

    release.send(()).unwrap();
    older.await.unwrap().unwrap();
    let after = client.ok("account.status", json!({})).await;
    let started = client.ok("account.sign_in", sign_in).await;
    assert_eq!(after["needs_sign_in"], true);
    assert_eq!(started["phase"], "waiting_for_device_approval");
    harness.stop().await;
}

#[tokio::test]
async fn capy_spawn_without_a_model_is_refused_before_cloud() {
    // Capy has no default model: on 2026-10-28 a spawn without one was
    // accepted and bound, then failed inside Capy with model_not_selected.
    let harness = Harness::start_with(|_, setup| {
        setup.probe.state.lock().unwrap().installs = vec![];
    })
    .await;
    let mut client = harness.client().await;
    client
        .ok(
            "account.sign_in",
            json!({"sharing": "new", "flow": "device"}),
        )
        .await;
    eventually("signed in", || harness.account_state() == "signed_in").await;
    let spawns = format!("/cloud/api/v1/workspaces/{WORKSPACE}/capy/thread-spawns");
    let base = json!({"client_request_id": "relay-desktop-1", "project_id": "project_1",
                      "task": "Review pull request 455"});
    for model in [None, Some(json!(null)), Some(json!("")), Some(json!("  "))] {
        let mut params = base.clone();
        if let Some(model) = model {
            params["model"] = model;
        }
        let (kind, message) = client.error("capy.threads.spawn", params).await;
        assert_eq!(kind, "invalid_params");
        assert!(message.contains("\"model\""), "{message}");
        assert!(message.contains("anthropic/claude-sonnet-5-5"), "{message}");
    }
    assert!(harness.cloud.requests(&spawns).is_empty());

    let mut params = base.clone();
    params["model"] = json!("anthropic/claude-sonnet-5-5");
    let started = client.ok("capy.threads.spawn", params).await;
    assert_eq!(started["thread_id"], "jam_01THREAD");
    let sent = harness.cloud.requests(&spawns);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].body["model"], "anthropic/claude-sonnet-5-5");
    assert_eq!(sent[0].body["clientRequestId"], "relay-desktop-1");
    harness.stop().await;
}

#[tokio::test]
async fn sign_out_revokes_the_session_and_disconnects_the_uploader() {
    let harness = Harness::start().await;
    let mut client = harness.client().await;
    client
        .ok(
            "account.sign_in",
            json!({"sharing": "new", "flow": "device"}),
        )
        .await;
    eventually("signed in", || harness.account_state() == "signed_in").await;
    client.ok("account.sign_out", json!({})).await;
    assert_eq!(harness.account_state(), "signed_out");
    assert!(harness.store()["cloudSession"].is_null());
    assert!(harness.probe.state.lock().unwrap().cancelled >= 1);
    let disconnect = harness.probe.calls("disconnect");
    assert_eq!(disconnect.len(), 1);
    assert!(disconnect[0].0.windows(2).any(|w| w == ["--account", USER]));
    eventually("revoked", || {
        harness
            .cloud
            .requests("/cloud/api/v1/auth/token/revoke")
            .iter()
            .any(|r| r.body["token"] == "refresh-1")
    })
    .await;
    assert!(!harness
        .cloud
        .requests(&format!(
            "/cloud/api/v1/workspaces/{WORKSPACE}/messaging/desktop-identities"
        ))
        .is_empty());
    eventually("desktop identity clear committed", || {
        harness.store()["desktopIdentityClearsPending"].is_null()
    })
    .await;
    let (kind, _) = client.error("uploader.status", json!({})).await;
    assert_eq!(kind, "not_signed_in");
    assert!(harness.account.account().is_none());
    harness.stop().await;
}

#[tokio::test]
async fn a_setup_the_probe_refuses_reports_what_the_person_can_do() {
    let harness = Harness::start_with(|_, setup| {
        setup.probe.state.lock().unwrap().install_error = Some(
            "Could not inspect older upload schedules. Check them, then retry with --acknowledge-uninspected-schedules."
                .into(),
        );
    })
    .await;
    let mut client = harness.client().await;
    client
        .ok(
            "account.sign_in",
            json!({"sharing": "new", "flow": "device"}),
        )
        .await;
    eventually("failed", || harness.account_state() == "error").await;
    let account = client.ok("account.status", json!({})).await;
    assert_eq!(account["action"], "acknowledge_uninspected_schedules");
    assert!(account["error"]
        .as_str()
        .unwrap()
        .contains("older upload schedules"));

    harness.probe.state.lock().unwrap().install_error = None;
    client
        .ok(
            "account.sign_in",
            json!({"sharing": "new", "flow": "device", "acknowledge_uninspected_schedules": true}),
        )
        .await;
    eventually("signed in", || harness.account_state() == "signed_in").await;
    let calls = harness.probe.calls("cloud");
    assert!(calls[1]
        .0
        .contains(&"--acknowledge-uninspected-schedules".to_string()));
    harness.stop().await;
}

#[tokio::test]
async fn a_declined_or_cancelled_device_sign_in_stops() {
    let harness = Harness::start_with(|cloud, _| {
        let mut state = cloud.state.lock().unwrap();
        state.pending_polls = 0;
        state.device_error = Some("access_denied");
    })
    .await;
    let mut client = harness.client().await;
    client
        .ok(
            "account.sign_in",
            json!({"sharing": "new", "flow": "device"}),
        )
        .await;
    eventually("declined", || harness.account_state() == "denied").await;
    assert!(harness.probe.calls("cloud").is_empty());

    harness.cloud.state.lock().unwrap().pending_polls = 100;
    let started = client
        .ok(
            "account.sign_in",
            json!({"sharing": "new", "flow": "device"}),
        )
        .await;
    assert_eq!(started["state"], "pending_approval");
    client.ok("account.sign_in.cancel", json!({})).await;
    assert_eq!(harness.account_state(), "signed_out");
    let after = client.ok("account.status", json!({})).await;
    assert!(after["verification_url"].is_null());
    harness.stop().await;
}

/// A site that expired the approval, as a password reset does
/// (`expired_token`), asks to sign in again in the shared words, and signing
/// in again works.
#[tokio::test]
async fn an_expired_device_sign_in_asks_to_sign_in_again() {
    let harness = Harness::start_with(|cloud, _| {
        let mut state = cloud.state.lock().unwrap();
        state.pending_polls = 0;
        state.device_error = Some("expired_token");
    })
    .await;
    let mut client = harness.client().await;
    let device = json!({"sharing": "new", "flow": "device"});
    client.ok("account.sign_in", device.clone()).await;
    eventually("expired", || harness.account_state() == "expired").await;
    let account = client.ok("account.status", json!({})).await;
    assert_eq!(account["error"], "Your sign-in expired. Sign in again.");
    assert!(harness.probe.calls("cloud").is_empty());

    harness.cloud.state.lock().unwrap().device_error = None;
    client.ok("account.sign_in", device).await;
    eventually("signed in", || harness.account_state() == "signed_in").await;
    harness.stop().await;
}

/// The sign-in screen reads the site's login config; a site without one
/// answers unavailable and the screen stays as it was. A site that fails to
/// answer fails the call, so the screen asks again next time.
#[tokio::test]
async fn the_login_config_comes_from_the_site_or_is_unavailable() {
    let answer = |harness: &Harness, status: u16, body: Value| {
        let route = "/cloud/api/v1/auth/login-config";
        let mut state = harness.cloud.state.lock().unwrap();
        state
            .response_overrides
            .insert((route.into(), String::new(), "GET".into()), (status, body));
    };
    let harness = Harness::start().await;
    let mut client = harness.client().await;
    answer(&harness, 503, json!({"error": "unavailable"}));
    let (kind, _) = client.error("account.login_config", json!({})).await;
    assert_eq!(kind, "cloud_failed");

    answer(
        &harness,
        200,
        json!({"methods": ["email_link", "password"],
               "logo_url": "https://cdn.example.com/logo.png",
               "org_name": "Example Org"}),
    );
    let config = client.ok("account.login_config", json!({})).await;
    assert_eq!(config["available"], true);
    assert_eq!(config["logo_url"], "https://cdn.example.com/logo.png");
    assert_eq!(config["org_name"], "Example Org");
    assert_eq!(
        config["methods_line"],
        "Sign in with an email link or a password in your browser."
    );

    answer(&harness, 404, json!({"error": "not found"}));
    let config = client.ok("account.login_config", json!({})).await;
    assert_eq!(config["available"], false);
    assert!(config["methods_line"].is_null());
    harness.stop().await;
}

fn arrange_legacy_workspace(cloud: &FakeCloud, setup: &Harnessing) {
    let (access, refresh) = cloud.issue();
    std::fs::create_dir_all(setup.home.join("app-data")).unwrap();
    std::fs::write(
        setup.home.join("app-data/cloud-session.json"),
        json!({"apiUrl": format!("{}/cloud", cloud.site_url), "accessToken": access,
            "accessTokenExpiresAt": "2099-01-01T00:00:00Z", "refreshToken": refresh})
        .to_string(),
    )
    .unwrap();
    setup.probe.state.lock().unwrap().installs = vec![FakeProbe::connected(&cloud.site_url)];
    *setup.supervise_every.lock().unwrap() = Some(Duration::from_millis(20));
    cloud.state.lock().unwrap().resolve_status = 503;
}

#[tokio::test]
async fn legacy_workspace_name_loads_without_relaycast_and_is_not_refetched() {
    let harness = Harness::start_with(arrange_legacy_workspace).await;
    eventually("Cloud workspace name", || {
        harness.account.status().workspace_name.as_deref() == Some("Acme")
    })
    .await;
    assert_eq!(
        harness.account.status().workspace_id.as_deref(),
        Some(WORKSPACE)
    );
    assert!(harness.store()["cloud"].is_null());
    assert_eq!(harness.account.status().workspace_count, Some(1));
    assert_eq!(
        harness.account.status().workspace_avatar_url.as_deref(),
        Some("https://example.com/workspace.png")
    );
    let requests = harness.cloud.requests("/cloud/api/v1/auth/whoami").len();
    assert_eq!(requests, 1);
    // Let supervision run again: loading a label must not continually fetch it.
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(
        harness.cloud.requests("/cloud/api/v1/auth/whoami").len(),
        requests
    );
    assert!(harness.probe.calls("cloud").is_empty());
    harness.stop().await;
}

#[tokio::test]
async fn existing_install_requests_cloud_profile_repair_without_client_pii() {
    let harness = Harness::start_with(arrange_legacy_workspace).await;
    eventually("authenticated profile bootstrap", || {
        harness.account.status().workspace_count == Some(1)
    })
    .await;
    let requests = harness.cloud.requests("/cloud/api/v1/auth/whoami");
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].analytics.as_deref(), Some("enabled"));
    assert!(requests[0].bearer.is_some());
    assert_eq!(requests[0].body, Value::Null);
    for event in harness.analytics() {
        let properties = &event["properties"];
        assert!(properties.get("email").is_none());
        assert!(properties.get("name").is_none());
        assert!(properties.get("$set").is_none());
    }
    harness.stop().await;
}

#[tokio::test]
async fn opted_out_install_loads_account_without_profile_repair_or_events() {
    let harness = Harness::start_with(|cloud, setup| {
        arrange_legacy_workspace(cloud, setup);
        for directory in [
            setup.home.join("app-data"),
            setup.home.join(".config/com.agentrelay.desktop"),
        ] {
            std::fs::create_dir_all(&directory).unwrap();
            std::fs::write(
                directory.join("preferences.json"),
                r#"{"analytics_enabled":false}"#,
            )
            .unwrap();
        }
    })
    .await;
    eventually("ordinary account bootstrap", || {
        harness.account.status().workspace_count == Some(1)
    })
    .await;
    assert!(!harness.telemetry.enabled());
    assert!(harness
        .cloud
        .requests("/cloud/api/v1/auth/whoami")
        .iter()
        .all(|r| r.analytics.is_none()));
    assert!(harness.analytics().is_empty());
    harness.stop().await;
}

#[tokio::test]
async fn whoami_preserves_canonical_id_and_retries_eligible_profile_request() {
    use agent_relay_node::relay::cloud_session::{whoami, whoami_with_analytics};
    let cloud = FakeCloud::start().await;
    let (access, _) = cloud.issue();
    let bearer = Secret::new(access);
    cloud.state.lock().unwrap().whoami_user = "usr_cloud_canonical".into();
    cloud.state.lock().unwrap().whoami_status = Some(503);
    assert!(whoami_with_analytics(&cloud.site_url, &bearer, true)
        .await
        .is_err());
    cloud.state.lock().unwrap().whoami_status = None;
    let identity = whoami_with_analytics(&cloud.site_url, &bearer, true)
        .await
        .unwrap();
    assert_eq!(identity.user_id, "usr_cloud_canonical");
    whoami(&cloud.site_url, &bearer).await.unwrap();
    let requests = cloud.requests("/cloud/api/v1/auth/whoami");
    assert_eq!(
        requests
            .iter()
            .map(|r| r.analytics.as_deref())
            .collect::<Vec<_>>(),
        [Some("enabled"), Some("enabled"), None]
    );
    assert!(requests
        .iter()
        .all(|r| r.bearer.as_deref() == Some(bearer.expose())));
}

#[tokio::test]
async fn workspace_avatar_metadata_reports_multiple_memberships() {
    let harness = Harness::start_with(|cloud, setup| {
        arrange_legacy_workspace(cloud, setup);
        cloud.state.lock().unwrap().whoami_workspace_count = 2;
    })
    .await;
    eventually("workspace membership metadata", || {
        harness.account.status().workspace_count == Some(2)
    })
    .await;
    assert_eq!(
        harness.account.status().workspace_avatar_url.as_deref(),
        Some("https://example.com/workspace.png")
    );
    harness.stop().await;
}

#[tokio::test]
async fn legacy_workspace_name_rejects_another_workspace_or_person() {
    for wrong_person in [false, true] {
        let harness = Harness::start_with(move |cloud, setup| {
            arrange_legacy_workspace(cloud, setup);
            let mut state = cloud.state.lock().unwrap();
            if wrong_person {
                state.whoami_user = "another-person".into();
            } else {
                state.whoami_workspace = "another-workspace".into();
            }
        })
        .await;
        eventually("name lookup", || {
            !harness
                .cloud
                .requests("/cloud/api/v1/auth/whoami")
                .is_empty()
        })
        .await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(harness.account.status().workspace_name, None);
        assert_eq!(harness.account.status().workspace_count, None);
        assert_eq!(harness.account.status().workspace_avatar_url, None);
        assert_eq!(
            harness.account.status().workspace_id.as_deref(),
            Some(WORKSPACE)
        );
        harness.stop().await;
    }
}

#[tokio::test]
async fn an_existing_connection_is_found_at_start_and_the_uploader_answers() {
    let harness = Harness::start_with(|cloud, setup| {
        let mut state = setup.probe.state.lock().unwrap();
        state.installs = vec![FakeProbe::connected(&cloud.site_url)];
        state.status = json!({"running": false, "paused": false, "sharing_mode": "new",
            "delivery": {"bootstrap_complete": true, "pending_records": 0}, "sessions": {"shared": 0, "total": 0}});
    })
    .await;
    eventually("discovered", || harness.account_state() == "signed_in").await;
    let mut client = harness.client().await;
    let status = client.ok("uploader.status", json!({})).await;
    assert_eq!(status["stage"], "not_running");
    assert_eq!(status["needs_start"], true);
    // Where the install keeps its collector log.
    assert_eq!(status["directory"], "/tmp/x");
    // Supervision starts a stopped collector at launch, as the app did.
    eventually("supervised start", || {
        harness.probe.calls("start").len() == 1
    })
    .await;
    client.ok("uploader.start", json!({})).await;
    assert_eq!(harness.probe.calls("start").len(), 2);
    let sharing = client
        .ok("uploader.sharing.set", json!({"mode": "selected"}))
        .await;
    assert_eq!(
        sharing,
        json!({"sharing_mode": "selected", "replays_history": false})
    );
    let sessions = client.ok("uploader.sessions.list", json!({})).await;
    assert_eq!(sessions["sessions"].as_array().unwrap().len(), 1);
    let updated = client
        .ok(
            "uploader.sessions.include",
            json!({"session_keys": ["codex:a"]}),
        )
        .await;
    assert_eq!(updated, json!({"updated": 1}));
    let (kind, _) = client
        .error(
            "uploader.sessions.exclude",
            json!({"session_keys": ["no-colon"]}),
        )
        .await;
    assert_eq!(kind, "invalid_params");
    let (kind, _) = client
        .error("uploader.sharing.set", json!({"mode": "everything"}))
        .await;
    assert_eq!(kind, "invalid_params");
    harness.stop().await;
}

#[tokio::test]
async fn a_switch_that_re_sends_the_history_is_previewed_and_needs_confirming() {
    let harness = Harness::start_with(|cloud, setup| {
        let mut state = setup.probe.state.lock().unwrap();
        state.installs = vec![FakeProbe::connected(&cloud.site_url)];
        state.status = json!({"running": true, "paused": false, "sharing_mode": "new",
            "delivery": {"bootstrap_complete": true, "pending_records": 0}, "sessions": {"shared": 0, "total": 0}});
    })
    .await;
    eventually("discovered", || harness.account_state() == "signed_in").await;
    let mut client = harness.client().await;
    // The preview says what a switch would do and changes nothing.
    let preview = client
        .ok("uploader.sharing.preview", json!({"mode": "all"}))
        .await;
    assert_eq!(
        preview,
        json!({"sharing_mode": "all", "replays_history": true})
    );
    let preview = client
        .ok("uploader.sharing.preview", json!({"mode": "selected"}))
        .await;
    assert_eq!(
        preview,
        json!({"sharing_mode": "selected", "replays_history": false})
    );
    assert!(harness.probe.calls("sharing").is_empty());
    // Unconfirmed, the switch to All is refused before the probe runs.
    let (kind, message) = client
        .error("uploader.sharing.set", json!({"mode": "all"}))
        .await;
    assert_eq!(kind, "refused");
    assert_eq!(
        message,
        "Sharing all sessions re-sends your whole local history to Agent Relay Cloud. Confirm the change to go ahead."
    );
    assert!(harness.probe.calls("sharing").is_empty());
    // Confirmed, it is applied and says it re-sends the history.
    let sharing = client
        .ok(
            "uploader.sharing.set",
            json!({"mode": "all", "replay_confirmed": true}),
        )
        .await;
    assert_eq!(
        sharing,
        json!({"sharing_mode": "all", "replays_history": true})
    );
    assert_eq!(harness.probe.calls("sharing").len(), 1);
    harness.stop().await;
}

#[tokio::test]
async fn connect_workspace_resolves_with_the_kept_session() {
    let harness = Harness::start_with(|cloud, setup| {
        let (access, refresh) = cloud.issue();
        std::fs::create_dir_all(setup.home.join("app-data")).unwrap();
        std::fs::write(
            setup.home.join("app-data/injectable-agents.json"),
            json!({"registrations": [], "tokens": {}, "cloudSession": {
                    "accessToken": access, "refreshToken": refresh, "siteURL": cloud.site_url}})
            .to_string(),
        )
        .unwrap();
    })
    .await;
    let mut client = harness.client().await;
    let (kind, _) = client
        .error("account.connect_workspace", json!({"workspace_id": "acme"}))
        .await;
    assert_eq!(kind, "invalid_params");
    let workspace = client
        .ok(
            "account.connect_workspace",
            json!({"workspace_id": WORKSPACE}),
        )
        .await;
    assert_eq!(workspace["state"], "found");
    assert_eq!(harness.store()["cloud"]["key"], ACCOUNT_KEY);
    harness.stop().await;
}

#[tokio::test]
async fn the_bridge_lists_every_account_method_and_the_sign_in_topic() {
    let harness = Harness::start().await;
    let mut client = harness.client().await;
    let hello = client.ok("hello", json!({"bridge_version": 2})).await;
    let methods: Vec<&str> = hello["methods"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m.as_str().unwrap())
        .collect();
    for method in [
        "account.sign_in",
        "account.sign_in.cancel",
        "account.sign_out",
        "account.connect_workspace",
        "account.status",
        "uploader.status",
        "uploader.sessions.preview",
        "telemetry.record",
        "login_item.set",
        "login_item.status",
        "chat.send",
        "contractors.status",
        "coordination_advisories.status",
        "coordination_advisories.set",
        "coordination_advisories.notifications.set",
        "coordination_advisories.notifications.display",
    ] {
        assert!(methods.contains(&method), "{method}");
    }
    assert!(hello["topics"]
        .as_array()
        .unwrap()
        .contains(&json!("sign_in")));
    assert!(!methods.contains(&"credential_proxy.status"));
    let preview = client.ok("uploader.sessions.preview", json!({})).await;
    assert_eq!(preview, json!({"sessions": []}));
    harness.stop().await;
}

#[tokio::test]
async fn coordination_advisory_rpcs_report_saved_changes_and_survive_a_restart() {
    let harness = Harness::start().await;
    let mut client = harness.client().await;
    assert_eq!(
        client.ok("coordination_advisories.status", json!({})).await,
        json!({"enabled": false,"notifications_enabled":false,"notification_status":"Coordination notes are off."})
    );
    assert_eq!(
        client
            .ok("coordination_advisories.set", json!({"enabled": true}))
            .await,
        json!({"enabled": true,"notifications_enabled":false,"notification_status":"Urgent system notifications are off."})
    );
    assert_eq!(
        client.ok("coordination_advisories.status", json!({})).await,
        json!({"enabled": true,"notifications_enabled":false,"notification_status":"Urgent system notifications are off."})
    );
    // A failed save must be an RPC error, never an echo of the requested
    // setting, and must leave the live setting unchanged.
    let path = harness.home.join("app-data/coordination-advisories.json");
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();
    let (kind, _) = client
        .error("coordination_advisories.set", json!({"enabled": false}))
        .await;
    assert_eq!(kind, "store_failed");
    assert_eq!(
        client.ok("coordination_advisories.status", json!({})).await,
        json!({"enabled": true,"notifications_enabled":false,"notification_status":"Urgent system notifications are off."})
    );
    std::fs::remove_dir(&path).unwrap();
    client
        .ok("coordination_advisories.set", json!({"enabled": true}))
        .await;
    drop(client);
    let harness = harness.restart().await;
    let mut client = harness.client().await;
    assert_eq!(
        client.ok("coordination_advisories.status", json!({})).await,
        json!({"enabled": true,"notifications_enabled":false,"notification_status":"Urgent system notifications are off."})
    );
    assert_eq!(
        client
            .ok("coordination_advisories.set", json!({"enabled": false}))
            .await,
        json!({"enabled": false,"notifications_enabled":false,"notification_status":"Coordination notes are off."})
    );
    drop(client);
    let harness = harness.restart().await;
    let mut client = harness.client().await;
    assert_eq!(
        client.ok("coordination_advisories.status", json!({})).await,
        json!({"enabled": false,"notifications_enabled":false,"notification_status":"Coordination notes are off."})
    );
    harness.stop().await;
}

#[tokio::test]
async fn urgent_notification_preference_is_separate_durable_and_reports_failed_saves() {
    let harness = Harness::start().await;
    let mut client = harness.client().await;
    let (kind, _) = client
        .error(
            "coordination_advisories.notifications.set",
            json!({"enabled":true}),
        )
        .await;
    assert_eq!(kind, "store_failed");
    client
        .ok("coordination_advisories.set", json!({"enabled":true}))
        .await;
    let state = client
        .ok(
            "coordination_advisories.notifications.set",
            json!({"enabled":true}),
        )
        .await;
    assert_eq!(state["notifications_enabled"], true);
    assert_eq!(
        state["notification_status"],
        "Waiting for validated priority-one advisories."
    );
    // An app's report of the OS permission, through the account plugin.
    let state = client
        .ok(
            "coordination_advisories.notifications.display",
            json!({"permission":"denied"}),
        )
        .await;
    assert_eq!(
        state["notification_status"],
        "System notifications are not allowed for Agent Relay in your system settings."
    );
    let (kind, _) = client
        .error(
            "coordination_advisories.notifications.display",
            json!({"permission":"maybe"}),
        )
        .await;
    assert_eq!(kind, "invalid_params");
    drop(client);
    let harness = harness.restart().await;
    let mut client = harness.client().await;
    assert_eq!(
        client.ok("coordination_advisories.status", json!({})).await["notifications_enabled"],
        true
    );
    let path = harness.home.join("app-data/coordination-advisories.json");
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();
    let (kind, _) = client
        .error(
            "coordination_advisories.notifications.set",
            json!({"enabled":false}),
        )
        .await;
    assert_eq!(kind, "store_failed");
    assert_eq!(
        client.ok("coordination_advisories.status", json!({})).await["notifications_enabled"],
        true
    );
    std::fs::remove_dir(&path).unwrap();
    client
        .ok(
            "coordination_advisories.notifications.set",
            json!({"enabled":false}),
        )
        .await;
    drop(client);
    let harness = harness.restart().await;
    let mut client = harness.client().await;
    let state = client.ok("coordination_advisories.status", json!({})).await;
    assert_eq!(state["enabled"], true);
    assert_eq!(state["notifications_enabled"], false);
    harness.stop().await;
}

#[tokio::test]
async fn a_sign_out_whose_disconnect_fails_stays_signed_out_and_the_next_sign_in_retries_it() {
    let harness = Harness::start().await;
    let mut client = harness.client().await;
    client
        .ok(
            "account.sign_in",
            json!({"sharing": "new", "flow": "device"}),
        )
        .await;
    eventually("signed in", || harness.account_state() == "signed_in").await;
    harness.probe.state.lock().unwrap().disconnect_fails = true;
    let (kind, message) = client.error("account.sign_out", json!({})).await;
    assert_eq!(kind, "refused");
    assert!(
        message.contains("Could not finish disconnecting"),
        "{message}"
    );
    assert!(message.contains("busy"), "{message}");
    assert_eq!(harness.account_state(), "signed_out");
    assert!(harness.store()["cloudSession"].is_null());

    // Still failing: the next sign-in does not start over a live connection.
    let (kind, _) = client
        .error(
            "account.sign_in",
            json!({"sharing": "new", "flow": "device"}),
        )
        .await;
    assert_eq!(kind, "refused");
    assert_eq!(harness.probe.calls("cloud").len(), 1);

    harness.probe.state.lock().unwrap().disconnect_fails = false;
    client
        .ok(
            "account.sign_in",
            json!({"sharing": "new", "flow": "device"}),
        )
        .await;
    eventually("signed in again", || harness.account_state() == "signed_in").await;
    assert_eq!(harness.probe.calls("disconnect").len(), 3);
    assert_eq!(harness.probe.calls("cloud").len(), 2);
    harness.stop().await;
}

#[tokio::test]
async fn an_install_for_another_site_is_not_this_app_s_connection() {
    let harness = Harness::start_with(|_, setup| {
        setup.probe.state.lock().unwrap().installs =
            vec![FakeProbe::connected("https://agentrelay.com")];
    })
    .await;
    eventually("discovery ran", || {
        !harness.probe.calls("installs").is_empty()
    })
    .await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(harness.account_state(), "signed_out");
    assert!(harness.account.account().is_none());
    harness.stop().await;
}

#[tokio::test]
async fn a_browser_sign_in_whose_exchange_fails_keeps_the_handoff_session() {
    let harness = Harness::start().await;
    let mut client = harness.client().await;
    let started = client
        .ok(
            "account.sign_in",
            json!({"sharing": "new", "flow": "browser"}),
        )
        .await;
    let link = started["verification_url_complete"]
        .as_str()
        .unwrap()
        .replace("%3D", "=")
        .replace("%26", "&");
    let redirect = link
        .split("redirect_uri=")
        .nth(1)
        .unwrap()
        .split('&')
        .next()
        .unwrap()
        .to_string();
    harness.cloud.state.lock().unwrap().exchange_fails = true;
    let (handoff, _) = harness.cloud.issue();
    let answer = reqwest_get(&format!(
        "{redirect}?access_token={handoff}&api_url={}/cloud&access_token_expires_at=2099-01-01T00:00:00Z",
        harness.cloud.site_url
    ))
    .await;
    assert!(answer.starts_with("HTTP/1.1 200"));
    eventually("signed in", || harness.account_state() == "signed_in").await;
    let store = harness.store();
    assert_eq!(store["cloudSession"]["accessToken"], handoff_of(&harness));
    assert!(store["cloudSession"]["refreshToken"].is_null());
    assert_eq!(
        harness.probe.calls("cloud")[0].1.as_deref(),
        Some(handoff_of(&harness).as_str())
    );
    harness.stop().await;
}

/// The last access token the fake Cloud issued.
fn handoff_of(harness: &Harness) -> String {
    format!("access-{}", harness.cloud.state.lock().unwrap().minted)
}

#[tokio::test]
async fn messaging_uses_the_account_workspace_over_this_computers_relay() {
    let harness = Harness::start_with(|_, setup| {
        let relay = setup.home.join(".agentworkforce/relay");
        std::fs::create_dir_all(&relay).unwrap();
        std::fs::write(
            relay.join("workspace-key.json"),
            json!({"workspaceKey": "rk_live_node_key_0001", "workspaceId": "rw_node"}).to_string(),
        )
        .unwrap();
    })
    .await;
    let mut client = harness.client().await;
    client
        .ok(
            "account.sign_in",
            json!({"sharing": "new", "flow": "device"}),
        )
        .await;
    eventually("signed in", || harness.account_state() == "signed_in").await;
    eventually("the account workspace", || {
        harness.core.workspace().map(|w| w.key.expose().to_string()) == Some(ACCOUNT_KEY.into())
    })
    .await;
    let status = client.ok("status.get", json!({})).await;
    assert_eq!(status["workspace"]["workspace_id"], "rw_acme");
    assert!(status["workspace"].get("source").is_none());
    assert!(status["account"].get("workspace_mismatch").is_none());
    harness.stop().await;
}

#[tokio::test]
async fn a_rate_limited_refresh_keeps_the_session_for_a_later_try() {
    let harness = Harness::start().await;
    let mut client = harness.client().await;
    client
        .ok(
            "account.sign_in",
            json!({"sharing": "new", "flow": "device"}),
        )
        .await;
    eventually("signed in", || harness.account_state() == "signed_in").await;
    harness.cloud.expire_access();
    for status in [429, 408] {
        harness.cloud.state.lock().unwrap().refresh_status = Some(status);
        let (kind, _) = client.error("people.list", json!({})).await;
        assert_ne!(kind, "not_signed_in", "HTTP {status}");
        assert_eq!(
            harness.store()["cloudSession"]["refreshToken"],
            "refresh-1",
            "HTTP {status}"
        );
    }
    harness.cloud.state.lock().unwrap().refresh_status = None;
    client.ok("people.list", json!({})).await;
    assert_eq!(harness.store()["cloudSession"]["refreshToken"], "refresh-2");
    harness.stop().await;
}

/// A live Cloud session for `cloud` from the environment
/// (`CLOUD_API_ACCESS_TOKEN`), possibly another person's.
fn borrow_env_session(cloud: &FakeCloud, setup: &Harnessing) -> String {
    let (access, _) = cloud.issue();
    *setup.cloud_token.lock().unwrap() = Some(access.clone());
    access
}

/// A live session for `cloud` kept by this app, imported from the Linux
/// app's former session file.
fn keep_live_session(cloud: &FakeCloud, setup: &Harnessing) -> String {
    let (access, refresh) = cloud.issue();
    std::fs::create_dir_all(setup.home.join("app-data")).unwrap();
    std::fs::write(
        setup.home.join("app-data/cloud-session.json"),
        json!({"apiUrl": format!("{}/cloud", cloud.site_url), "accessToken": access,
               "accessTokenExpiresAt": "2099-01-01T00:00:00Z", "refreshToken": refresh})
        .to_string(),
    )
    .unwrap();
    access
}

#[tokio::test]
async fn a_sign_in_while_connected_with_no_usable_session_keeps_one_and_leaves_the_uploader() {
    // Connected by the uploader with no session kept: Cloud calls as the
    // person fail.
    let harness = Harness::start_with(|cloud, setup| {
        setup.probe.state.lock().unwrap().installs = vec![FakeProbe::connected(&cloud.site_url)];
    })
    .await;
    eventually("discovered", || harness.account_state() == "signed_in").await;
    let mut client = harness.client().await;
    let (kind, _) = client.error("people.list", json!({})).await;
    assert_eq!(kind, "not_signed_in");

    // Signing in again asks the person, keeping who is connected meanwhile.
    let started = client
        .ok(
            "account.sign_in",
            json!({"sharing": "new", "flow": "device"}),
        )
        .await;
    assert_eq!(started["state"], "pending_approval");
    assert_eq!(started["phase"], "waiting_for_device_approval");
    assert_eq!(started["user_code"], "ABCD-EFGH");
    assert_eq!(started["person"]["id"], USER);

    eventually("kept", || {
        harness.store()["cloudSession"]["accessToken"].is_string()
    })
    .await;
    eventually("signed in", || harness.account_state() == "signed_in").await;
    // The uploader's connection was left alone: no second install.
    assert!(harness.probe.calls("cloud").is_empty());
    let kept = harness.store()["cloudSession"]["accessToken"]
        .as_str()
        .unwrap()
        .to_string();
    client.ok("people.list", json!({})).await;
    let members = harness.cloud.requests("/cloud/api/v1/members");
    assert_eq!(
        members.last().unwrap().bearer.as_deref(),
        Some(kept.as_str())
    );

    // With a usable session, a sign-in while connected asks nothing.
    let again = client
        .ok(
            "account.sign_in",
            json!({"sharing": "new", "flow": "device"}),
        )
        .await;
    assert_eq!(again["state"], "signed_in");
    harness.stop().await;
}

#[tokio::test]
async fn a_kept_session_that_cannot_be_renewed_answers_not_signed_in() {
    let harness = Harness::start_with(|cloud, setup| {
        setup.probe.state.lock().unwrap().installs = vec![FakeProbe::connected(&cloud.site_url)];
        std::fs::create_dir_all(setup.home.join("app-data")).unwrap();
        std::fs::write(
            setup.home.join("app-data/cloud-session.json"),
            json!({"apiUrl": format!("{}/cloud", cloud.site_url), "accessToken": "access-old",
                   "accessTokenExpiresAt": "2000-01-01T00:00:00Z", "refreshToken": "refresh-unknown"})
            .to_string(),
        )
        .unwrap();
    })
    .await;
    eventually("discovered", || harness.account_state() == "signed_in").await;
    let mut client = harness.client().await;
    let (kind, _) = client.error("people.list", json!({})).await;
    assert_eq!(kind, "not_signed_in");
    assert!(harness.cloud.requests("/cloud/api/v1/members").is_empty());
    harness.stop().await;
}

fn operation<'a>(events: &'a [Value], operation: &str, outcome: &str) -> Option<&'a Value> {
    events.iter().rev().find(|event| {
        event["event"] == "desktop_operation"
            && event["properties"]["operation"] == operation
            && event["properties"]["outcome"] == outcome
    })
}

#[tokio::test]
async fn usage_actions_keep_properties_and_failures_without_content() {
    let harness = Harness::start_with(|cloud, setup| {
        setup.probe.state.lock().unwrap().installs = vec![FakeProbe::connected(&cloud.site_url)];
    })
    .await;
    eventually("discovered", || harness.account_state() == "signed_in").await;
    let mut client = harness.client().await;
    client
        .error(
            "agents.register",
            json!({"target":{"kind":"codex","id":"private-session"}, "name":"private-agent"}),
        )
        .await;
    client.error("messages.send", json!({"to":"private-agent", "address":"private@host", "text":"private-message", "reply_to":"private-reply"})).await;
    client
        .ok(
            "uploader.sessions.include",
            json!({"session_keys":["codex:private-session"]}),
        )
        .await;
    client
        .ok("uploader.sharing.set", json!({"mode":"selected"}))
        .await;
    client
        .ok(
            "uploader.sessions.delete",
            json!({"session_keys":["codex:private-session"]}),
        )
        .await;
    // A cursor-less background follow must not count as another open.
    for _ in 0..3 {
        client
            .ok(
                "sessions.transcript",
                json!({"source":"codex", "session_id":"private-session", "following":true}),
            )
            .await;
    }
    assert!(operation(&harness.analytics(), "transcript_open", "started").is_none());
    // Legacy initial opens and explicit refreshes retain their observations.
    for _ in 0..2 {
        client
            .ok(
                "sessions.transcript",
                json!({"source":"codex", "session_id":"private-session"}),
            )
            .await;
    }
    let events = harness.analytics();
    assert_eq!(
        events
            .iter()
            .filter(
                |event| event["properties"]["operation"] == "transcript_open"
                    && event["properties"]["outcome"] == "started"
            )
            .count(),
        2
    );
    assert!(operation(&events, "transcript_open", "succeeded").is_some());
    assert_eq!(
        operation(&events, "agent_register", "failed").unwrap()["properties"]["agent_kind"],
        "codex"
    );
    assert!(operation(&events, "agent_register", "started").is_some());
    assert_eq!(
        operation(&events, "message_send", "failed").unwrap()["properties"]["is_reply"],
        true
    );
    assert!(operation(&events, "message_send", "started").is_some());
    assert_eq!(
        operation(&events, "include_sessions", "succeeded").unwrap()["properties"]["session_count"],
        1
    );
    assert_eq!(
        operation(&events, "sharing_mode", "succeeded").unwrap()["properties"]["sharing_mode"],
        "selected"
    );
    assert_eq!(
        operation(&events, "delete_sessions", "succeeded").unwrap()["properties"]["session_count"],
        1
    );
    assert!(!serde_json::to_string(&events).unwrap().contains("private-"));
    harness.telemetry.set_enabled(false).unwrap();
    client
        .error(
            "messages.send",
            json!({"to":"private-agent", "address":"private@host", "text":"private-message"}),
        )
        .await;
    assert_eq!(harness.analytics().len(), events.len());
    harness.stop().await;
}

#[tokio::test]
async fn cancelling_sign_in_is_recorded_once_by_the_core() {
    let harness = Harness::start_with(|_, setup| {
        setup.probe.state.lock().unwrap().hold_install = true;
    })
    .await;
    let mut client = harness.client().await;
    client
        .ok("account.sign_in", json!({"sharing":"new", "flow":"device"}))
        .await;
    eventually("setup in flight", || {
        !harness.probe.calls("cloud").is_empty()
    })
    .await;
    client.ok("account.sign_in.cancel", json!({})).await;
    client.ok("account.sign_in.cancel", json!({})).await;
    let cancelled = harness
        .analytics()
        .into_iter()
        .filter(|event| {
            event["event"] == "desktop_operation"
                && event["properties"]["operation"] == "sign_in"
                && event["properties"]["outcome"] == "cancelled"
        })
        .count();
    assert_eq!(cancelled, 1);
    harness.stop().await;
}

#[tokio::test]
async fn disconnect_during_sign_in_renewal_does_not_record_sign_in_cancellation() {
    let harness = Harness::start_with(|cloud, setup| {
        // An existing uploader with no renewable desktop login.
        setup.probe.state.lock().unwrap().installs = vec![FakeProbe::connected(&cloud.site_url)];
    })
    .await;
    eventually("existing connection discovered", || {
        harness.account_state() == "signed_in"
    })
    .await;
    let mut client = harness.client().await;
    client
        .ok(
            "account.sign_in",
            json!({"sharing":"new", "flow":"browser"}),
        )
        .await;
    assert_eq!(harness.account_state(), "pending_approval");
    assert!(harness.account.uploader.target().is_some());
    client.ok("uploader.disconnect", json!({})).await;
    let events = harness.analytics();
    assert!(operation(&events, "disconnect", "succeeded").is_some());
    assert!(operation(&events, "sign_in", "cancelled").is_none());
    harness.stop().await;
}

#[tokio::test]
async fn update_success_reaches_the_sender_before_the_rpc_allows_core_release() {
    let harness = Harness::start().await;
    *harness.analytics.delay.lock().unwrap() = Some(Duration::from_millis(100));
    let mut client = harness.client().await;
    client
        .ok(
            "telemetry.record",
            json!({"operation":"update_install", "outcome":"succeeded"}),
        )
        .await;
    // Do not use analytics(): its flush would mask an early RPC response.
    let events = harness.analytics.events.lock().unwrap().clone();
    assert!(operation(&events, "update_install", "succeeded").is_some());
    harness.stop().await;
}

#[tokio::test]
async fn analytics_belong_to_the_user_once_the_install_attaches_until_sign_out() {
    let harness = Harness::start().await;
    let mut client = harness.client().await;
    client
        .ok(
            "telemetry.record",
            json!({"operation": "app_launch", "outcome": "started"}),
        )
        .await;
    let launch = harness.analytics()[0].clone();
    let anonymous = launch["distinct_id"].as_str().unwrap().to_string();
    assert!(anonymous.starts_with("desktop:"));
    assert_eq!(launch["properties"]["$process_person_profile"], false);

    client
        .ok(
            "account.sign_in",
            json!({"sharing": "new", "flow": "device"}),
        )
        .await;
    eventually("signed in", || harness.account_state() == "signed_in").await;
    let events = harness.analytics();
    let identifies: Vec<&Value> = events
        .iter()
        .filter(|e| e["event"] == "$identify")
        .collect();
    assert_eq!(identifies.len(), 1, "{events:?}");
    assert_eq!(identifies[0]["distinct_id"], USER);
    assert_eq!(identifies[0]["properties"]["$anon_distinct_id"], anonymous);
    let groups = json!({"organization": ORG, "workspace": WORKSPACE});
    assert_eq!(identifies[0]["properties"]["$groups"], groups);
    let ready = operation(&events, "history_setup", "succeeded").unwrap();
    assert_eq!(ready["distinct_id"], USER);
    assert_eq!(ready["properties"]["$groups"], groups);
    assert!(ready["properties"].get("$process_person_profile").is_none());

    client.ok("account.sign_out", json!({})).await;
    client
        .ok(
            "telemetry.record",
            json!({"operation": "sign_in", "outcome": "started"}),
        )
        .await;
    let events = harness.analytics();
    let after = operation(&events, "sign_in", "started").unwrap();
    let rotated = after["distinct_id"].as_str().unwrap();
    assert!(
        rotated.starts_with("desktop:") && rotated != anonymous,
        "{rotated}"
    );
    assert_eq!(after["properties"]["$process_person_profile"], false);
    harness.stop().await;
}

/// A harness whose telemetry is a site build's.
async fn site_build(prepare: impl FnOnce(&FakeCloud, &Harnessing)) -> Harness {
    Harness::start_with(|cloud, setup| {
        *setup.site_analytics.lock().unwrap() = true;
        prepare(cloud, setup);
    })
    .await
}

/// How many `kind` events reached the site's gateway.
fn site_events(harness: &Harness, kind: &str) -> usize {
    harness
        .analytics()
        .iter()
        .filter(|event| event["event"] == kind)
        .count()
}

#[tokio::test]
async fn a_site_build_records_a_sign_in_once_it_connects() {
    let harness = site_build(|_, _| {}).await;
    let mut client = harness.client().await;
    client
        .ok(
            "account.sign_in",
            json!({"sharing": "new", "flow": "device"}),
        )
        .await;
    eventually("signed in", || harness.account_state() == "signed_in").await;
    assert_eq!(site_events(&harness, "desktop.sign_in_completed"), 1);
    assert_eq!(site_events(&harness, "desktop.app_started"), 1);
    harness.stop().await;
}

#[tokio::test]
async fn a_site_build_records_a_renewed_sign_in() {
    let harness = site_build(|cloud, setup| {
        setup.probe.state.lock().unwrap().installs = vec![FakeProbe::connected(&cloud.site_url)];
    })
    .await;
    eventually("discovered", || harness.account_state() == "signed_in").await;
    let mut client = harness.client().await;
    let started = client
        .ok(
            "account.sign_in",
            json!({"sharing": "new", "flow": "device"}),
        )
        .await;
    assert_eq!(started["phase"], "waiting_for_device_approval");
    eventually("kept", || {
        harness.store()["cloudSession"]["accessToken"].is_string()
    })
    .await;
    eventually("signed in", || harness.account_state() == "signed_in").await;
    // Renewed, not reconnected.
    assert!(harness.probe.calls("cloud").is_empty());
    eventually("renewal recorded", || {
        site_events(&harness, "desktop.sign_in_completed") == 1
    })
    .await;
    harness.stop().await;
}

#[tokio::test]
async fn a_site_build_restart_that_restores_the_saved_session_records_no_sign_in() {
    let harness = site_build(|cloud, setup| {
        keep_live_session(cloud, setup);
        setup.probe.state.lock().unwrap().installs = vec![FakeProbe::connected(&cloud.site_url)];
    })
    .await;
    eventually("discovered", || harness.account_state() == "signed_in").await;
    eventually("started", || {
        site_events(&harness, "desktop.app_started") == 1
    })
    .await;
    assert_eq!(site_events(&harness, "desktop.sign_in_completed"), 0);
    harness.stop().await;
}

#[tokio::test]
async fn a_cancelled_setup_never_links_analytics() {
    let harness = Harness::start_with(|_, setup| {
        setup.probe.state.lock().unwrap().hold_install = true;
    })
    .await;
    let mut client = harness.client().await;
    client
        .ok(
            "account.sign_in",
            json!({"sharing": "new", "flow": "device"}),
        )
        .await;
    eventually("connected", || {
        harness.core.status().account.phase.as_deref() == Some("preparing_local_sessions")
    })
    .await;
    client.ok("account.sign_in.cancel", json!({})).await;
    let events = harness.analytics();
    assert!(!events.is_empty());
    assert!(
        events.iter().all(|e| e["event"] != "$identify"),
        "{events:?}"
    );
    assert!(events
        .iter()
        .all(|e| e["distinct_id"].as_str().unwrap().starts_with("desktop:")));
    harness.stop().await;
}

#[tokio::test]
async fn a_setup_cancelled_after_it_connected_disconnects_what_it_made() {
    let harness = Harness::start_with(|_, setup| {
        setup.probe.state.lock().unwrap().hold_install = true;
    })
    .await;
    let mut client = harness.client().await;
    client
        .ok(
            "account.sign_in",
            json!({"sharing": "new", "flow": "device"}),
        )
        .await;
    eventually("connected", || {
        harness.core.status().account.phase.as_deref() == Some("preparing_local_sessions")
    })
    .await;
    client.ok("account.sign_in.cancel", json!({})).await;
    assert_eq!(harness.account_state(), "signed_out");
    eventually("disconnected", || {
        harness
            .probe
            .calls("disconnect")
            .iter()
            .any(|(args, _)| args.windows(2).any(|w| w == ["--account", USER]))
    })
    .await;
    assert!(harness.probe.state.lock().unwrap().installs.is_empty());
    assert!(harness.account.uploader.install().is_none());
    assert_eq!(harness.account_state(), "signed_out");
    // Started signed out, so it ends signed out: the session and workspace
    // key this attempt kept are gone.
    assert!(harness.account.account().is_none());
    let store = harness.store();
    assert!(store["cloudSession"].is_null(), "{store}");
    assert!(store["cloud"].is_null(), "{store}");

    // Sign-out does the same for a setup still running.
    client
        .ok(
            "account.sign_in",
            json!({"sharing": "new", "flow": "device"}),
        )
        .await;
    eventually("connected again", || {
        harness.core.status().account.phase.as_deref() == Some("preparing_local_sessions")
    })
    .await;
    client.ok("account.sign_out", json!({})).await;
    assert_eq!(harness.probe.calls("disconnect").len(), 2);
    assert!(harness.probe.state.lock().unwrap().installs.is_empty());
    assert_eq!(harness.account_state(), "signed_out");
    harness.stop().await;
}

#[tokio::test]
async fn a_cancelled_setup_that_reused_a_kept_session_leaves_it_kept() {
    let harness = Harness::start().await;
    let mut client = harness.client().await;
    client
        .ok(
            "account.sign_in",
            json!({"sharing": "new", "flow": "device"}),
        )
        .await;
    eventually("signed in", || harness.account_state() == "signed_in").await;
    client.ok("uploader.disconnect", json!({})).await;
    let account = harness.account.account();
    assert!(account.is_some());
    let kept = harness.store();

    harness.probe.state.lock().unwrap().hold_install = true;
    let started = client
        .ok(
            "account.sign_in",
            json!({"sharing": "new", "flow": "device"}),
        )
        .await;
    assert_eq!(started["reused_login"], true);
    eventually("connected", || {
        harness.core.status().account.phase.as_deref() == Some("preparing_local_sessions")
    })
    .await;
    client.ok("account.sign_in.cancel", json!({})).await;
    eventually("disconnected", || {
        harness.probe.state.lock().unwrap().installs.is_empty()
    })
    .await;
    assert_eq!(harness.account.account(), account);
    let store = harness.store();
    assert_eq!(store["cloudSession"], kept["cloudSession"]);
    assert_eq!(store["cloud"], kept["cloud"]);
    harness.stop().await;
}

#[tokio::test]
async fn a_sign_in_that_fails_after_connecting_is_attached() {
    let harness = Harness::start_with(move |_, setup| {
        let mut probe = setup.probe.state.lock().unwrap();
        probe.fail_after_connected = Some("RelayHistory is unavailable.".into());
        probe.status_fails = true;
        drop(probe);
        *setup.supervise_every.lock().unwrap() = Some(Duration::from_millis(100));
    })
    .await;
    let mut client = harness.client().await;
    client
        .ok(
            "account.sign_in",
            json!({"sharing": "new", "flow": "device"}),
        )
        .await;
    eventually("the setup failed", || {
        harness.account_state() == "error" || harness.account_state() == "signed_in"
    })
    .await;
    eventually("attached", || harness.account_state() == "signed_in").await;
    harness.stop().await;
}

fn keep_session(setup: &Harnessing, site: &str, access: &str, refresh: &str) {
    std::fs::create_dir_all(setup.home.join("app-data")).unwrap();
    std::fs::write(
        setup.home.join("app-data/injectable-agents.json"),
        json!({"registrations": [], "tokens": {}, "cloudSession": {
                "accessToken": access, "refreshToken": refresh, "siteURL": site}})
        .to_string(),
    )
    .unwrap();
}

/// An uploader whose job is blocked on `authentication_required`, as the
/// probe's `status --json` reports it.
fn blocked_on_sign_in() -> Value {
    json!({"running": true, "paused": false, "sharing_mode": "new",
        "delivery": {"bootstrap_complete": true, "pending_records": 3,
            "failure": "Uploads need you to sign in to Agent Relay again.",
            "failure_code": "authentication_required"},
        "sessions": {"shared": 1, "total": 1}})
}

/// A kept session whose access token expired long ago, as the legacy file
/// the store imports at start.
fn keep_expired_session(cloud: &FakeCloud, setup: &Harnessing) {
    let (access, refresh) = cloud.issue();
    std::fs::create_dir_all(setup.home.join("app-data")).unwrap();
    std::fs::write(
        setup.home.join("app-data/cloud-session.json"),
        json!({"apiUrl": format!("{}/cloud", cloud.site_url), "accessToken": access,
               "accessTokenExpiresAt": "2000-01-01T00:00:00Z", "refreshToken": refresh})
        .to_string(),
    )
    .unwrap();
}

/// The collector renews its upload session from the app's kept Cloud
/// session, which it accepts only while live. Uploads blocked on sign-in
/// refresh that session themselves, with no desktop identity sync (there is
/// no workspace binding here) or other Cloud call to do it.
#[tokio::test]
async fn uploads_blocked_on_sign_in_refresh_an_expired_kept_session() {
    let harness = Harness::start_with(|cloud, setup| {
        keep_expired_session(cloud, setup);
        let mut state = setup.probe.state.lock().unwrap();
        let mut install = FakeProbe::connected(&cloud.site_url);
        // Already named: isolate upload-driven renewal from the legacy name lookup.
        install["workspace_name"] = json!("Acme");
        state.installs = vec![install];
        let mut healthy = blocked_on_sign_in();
        healthy["delivery"]["failure"] = Value::Null;
        healthy["delivery"]["failure_code"] = Value::Null;
        state.status = healthy;
        *setup.supervise_every.lock().unwrap() = Some(Duration::from_millis(100));
    })
    .await;
    let refreshes = || harness.cloud.requests("/cloud/api/v1/auth/token/refresh");
    // With no workspace binding, linking the agents renews the kept session
    // once.
    eventually("renewed to bind the workspace", || {
        harness.store()["cloudSession"]["refreshToken"] == "refresh-2"
            && harness.store()["cloud"]["accountWorkspaceID"] == WORKSPACE
    })
    .await;
    assert_eq!(refreshes().len(), 1);
    assert_eq!(
        harness.store()["cloudSession"]["accessTokenExpiresAt"],
        "2099-01-01T00:00:00Z"
    );

    // Uploads blocked on sign-in find the session already fresh.
    harness.probe.state.lock().unwrap().status = blocked_on_sign_in();
    // A fresh session is left alone while the collector renews from it.
    let calls = harness.probe.calls("status").len();
    eventually("supervised again", || {
        harness.probe.calls("status").len() >= calls + 3
    })
    .await;
    assert_eq!(refreshes().len(), 1);
    harness.stop().await;
}

/// A refresh Cloud keeps failing backs off from one supervision period,
/// doubling, rather than asking on every tick while uploads stay blocked.
#[tokio::test]
async fn a_refresh_for_blocked_uploads_backs_off_while_cloud_fails_it() {
    let harness = Harness::start_with(|cloud, setup| {
        keep_expired_session(cloud, setup);
        cloud.state.lock().unwrap().refresh_status = Some(503);
        let mut state = setup.probe.state.lock().unwrap();
        state.installs = vec![FakeProbe::connected(&cloud.site_url)];
        state.status = blocked_on_sign_in();
        *setup.supervise_every.lock().unwrap() = Some(Duration::from_millis(100));
    })
    .await;
    let refreshes = || harness.cloud.requests("/cloud/api/v1/auth/token/refresh");
    eventually("first refresh", || !refreshes().is_empty()).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    let ticks = harness.probe.calls("status").len();
    let asked = refreshes().len();
    // About 20 ticks; 0.2 + 0.4 + 0.8 s of backoff allows four asks.
    assert!(ticks >= 10, "{ticks} ticks");
    assert!(
        (2..=5).contains(&asked),
        "{asked} refreshes in {ticks} ticks"
    );
    // The kept session is kept for a later try.
    assert_eq!(harness.store()["cloudSession"]["refreshToken"], "refresh-1");
    harness.stop().await;
}

#[test]
fn desktop_default_is_google_browser_on_every_platform() {
    assert_eq!(Flow::platform(), Flow::Browser);
}

#[tokio::test]
async fn desktop_setup_preserves_device_approval_for_existing_clients() {
    let harness = Harness::start().await;
    for flow in [json!("unknown"), json!(true), Value::Null] {
        let error = harness
            .setup_sign_in(json!({"flow": flow}))
            .await
            .unwrap_err();
        assert_eq!(error.code, "invalid_request");
    }
    let started = harness.setup_sign_in(json!({})).await.unwrap();
    assert_eq!(started["status"], "pending_approval");
    assert_eq!(started["user_code"], "ABCD-EFGH");
    let mut client = harness.client().await;
    client.ok("account.sign_in.cancel", json!({})).await;
    harness.stop().await;
}

#[tokio::test]
async fn native_workspace_choice_waits_before_setup_and_can_be_cancelled() {
    let harness = Harness::start_with(|cloud, setup| {
        let (access, refresh) = cloud.issue();
        keep_session(setup, &cloud.site_url, &access, &refresh);
        cloud.state.lock().unwrap().desktop_workspaces = Some(json!([
            {"id": WORKSPACE, "name":"Acme", "organization_name":"Company"},
            {"id":"11111111-1111-4111-8111-111111111111", "name":"Other", "organization_name":null}
        ]));
    })
    .await;
    let mut client = harness.client().await;
    client
        .ok("account.sign_in", json!({"sharing":"selected"}))
        .await;
    eventually("native picker", || {
        harness.account.status().phase.as_deref() == Some("selecting_workspace")
    })
    .await;
    assert!(harness.probe.calls("cloud").is_empty());
    assert!(harness
        .cloud
        .requests(&format!("/cloud/api/v1/workspaces/{WORKSPACE}/resolve"))
        .is_empty());
    client
        .error(
            "account.select_workspace",
            json!({"workspace_id":"not-a-member"}),
        )
        .await;
    assert!(harness.probe.calls("cloud").is_empty());
    client.ok("account.sign_in.cancel", json!({})).await;
    eventually("cancelled picker", || {
        harness.account_state() == "signed_out"
    })
    .await;
    client
        .error(
            "account.select_workspace",
            json!({"workspace_id":WORKSPACE}),
        )
        .await;
    assert!(harness.probe.calls("cloud").is_empty());
    harness.stop().await;
}

#[tokio::test]
async fn native_workspace_choice_rebinds_the_session_before_setup() {
    let harness = Harness::start_with(|cloud, setup| {
        let (access, refresh) = cloud.issue();
        keep_session(setup, &cloud.site_url, &access, &refresh);
        let mut state = cloud.state.lock().unwrap();
        state.whoami_workspace = "11111111-1111-4111-8111-111111111111".into();
        state.desktop_workspaces = Some(json!([
            {"id": state.whoami_workspace, "name":"Other", "organization_name":null},
            {"id": WORKSPACE, "name":"Acme", "organization_name":"Company"}
        ]));
    })
    .await;
    let mut client = harness.client().await;
    client
        .ok("account.sign_in", json!({"sharing":"selected"}))
        .await;
    eventually("native picker", || {
        harness.account.status().phase.as_deref() == Some("selecting_workspace")
    })
    .await;
    client
        .ok(
            "account.select_workspace",
            json!({"workspace_id":WORKSPACE}),
        )
        .await;
    eventually("selected workspace connected", || {
        harness.account_state() == "signed_in"
    })
    .await;
    let selected = harness
        .cloud
        .requests("/cloud/api/v1/auth/desktop/workspaces");
    assert_eq!(
        selected.iter().find(|r| r.method == "POST").unwrap().body["workspaceId"],
        WORKSPACE
    );
    assert_eq!(
        harness.probe.calls("cloud")[0].1.as_deref(),
        Some("access-2")
    );
    assert_eq!(
        harness.account.status().workspace_id.as_deref(),
        Some(WORKSPACE)
    );
    harness.stop().await;
}

#[tokio::test]
async fn setup_uses_the_rotated_token_after_workspace_adoption() {
    let gate = Arc::new(tokio::sync::Notify::new());
    let harness = Harness::start_with(|cloud, setup| {
        let (access, refresh) = cloud.issue();
        keep_session(setup, &cloud.site_url, &access, &refresh);
        let path = setup.home.join("app-data/injectable-agents.json");
        let mut stored: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        stored["cloud"] = json!({"key":ACCOUNT_KEY,"baseURL":"http://127.0.0.1:9","accountWorkspaceID":WORKSPACE});
        std::fs::write(path, stored.to_string()).unwrap();
        cloud.state.lock().unwrap().resolve_gate = Some(gate.clone());
    }).await;
    let mut client = harness.client().await;
    client
        .ok("account.sign_in", json!({"sharing":"selected"}))
        .await;
    eventually("workspace resolution waiting", || {
        !harness
            .cloud
            .requests(&format!("/cloud/api/v1/workspaces/{WORKSPACE}/resolve"))
            .is_empty()
    })
    .await;
    // Force exactly the rotation that a background 401 triggers while the
    // sign-in task still holds its original local copy of the credential.
    harness.cloud.expire_access();
    harness
        .account
        .request("GET", "/members".into(), None)
        .await
        .unwrap();
    let renewed = harness.store()["cloudSession"]["accessToken"]
        .as_str()
        .unwrap()
        .to_string();
    gate.notify_one();
    eventually("signed in with latest token", || {
        harness.account_state() == "signed_in"
    })
    .await;
    assert_eq!(
        harness.probe.calls("cloud")[0].1.as_deref(),
        Some(renewed.as_str())
    );
    harness.stop().await;
}

#[tokio::test]
async fn logout_then_browser_login_uses_a_new_session_and_the_native_picker() {
    let harness = Harness::start().await;
    let mut client = harness.client().await;
    client
        .ok(
            "account.sign_in",
            json!({"sharing":"selected","flow":"device"}),
        )
        .await;
    eventually("first sign-in", || harness.account_state() == "signed_in").await;
    let old_token = harness.store()["cloudSession"]["accessToken"].clone();
    client.ok("account.sign_out", json!({})).await;
    assert_eq!(harness.account_state(), "signed_out");
    harness.cloud.state.lock().unwrap().desktop_workspaces = Some(json!([
        {"id":WORKSPACE,"name":"Acme","organization_name":null},
        {"id":"11111111-1111-4111-8111-111111111111","name":"Other","organization_name":null}
    ]));
    client
        .ok("account.sign_in", json!({"sharing":"selected"}))
        .await;
    eventually("browser return", || {
        harness.account_state() == "pending_approval"
    })
    .await;
    let report = client.ok("account.status", json!({})).await;
    let link = url::Url::parse(report["verification_url_complete"].as_str().unwrap()).unwrap();
    assert!(link
        .query_pairs()
        .any(|(key, value)| key == "workspace_selection" && value == "desktop"));
    let redirect = link
        .query_pairs()
        .find(|(key, _)| key == "redirect_uri")
        .unwrap()
        .1
        .to_string();
    let (handoff, _) = harness.cloud.issue();
    assert!(reqwest_get(&format!(
        "{redirect}?access_token={handoff}&api_url={}/cloud",
        harness.cloud.site_url
    ))
    .await
    .starts_with("HTTP/1.1 200"));
    eventually("picker after re-login", || {
        harness.account.status().phase.as_deref() == Some("selecting_workspace")
    })
    .await;
    assert_eq!(harness.probe.calls("cloud").len(), 1);
    // The newly exchanged browser session is not saved yet. It must also
    // renew if the picker remains open past its access-token lifetime.
    harness.cloud.expire_access();
    client
        .ok(
            "account.select_workspace",
            json!({"workspace_id":WORKSPACE}),
        )
        .await;
    eventually("reconnected", || harness.account_state() == "signed_in").await;
    assert_ne!(harness.store()["cloudSession"]["accessToken"], old_token);
    assert_eq!(harness.probe.calls("cloud").len(), 2);
    harness.stop().await;
}

#[tokio::test]
async fn one_workspace_continues_automatically_and_no_workspaces_starts_no_setup() {
    for count in [0, 1] {
        let harness = Harness::start_with(|cloud, setup| {
            let (access, refresh) = cloud.issue();
            keep_session(setup, &cloud.site_url, &access, &refresh);
            cloud.state.lock().unwrap().desktop_workspaces = Some(if count == 0 {
                json!([])
            } else {
                json!([{"id":WORKSPACE,"name":"Acme","organization_name":null}])
            });
        })
        .await;
        let mut client = harness.client().await;
        client
            .ok("account.sign_in", json!({"sharing":"selected"}))
            .await;
        eventually("single workspace outcome", || {
            if count == 0 {
                harness.account.status().action == Some(AccountAction::CreateWorkspace)
            } else {
                harness.account_state() == "signed_in"
            }
        })
        .await;
        assert_eq!(harness.probe.calls("cloud").len(), count);
        assert!(harness.account.status().workspace_choices.is_none());
        if count == 0 {
            assert!(harness
                .account
                .status()
                .error
                .unwrap()
                .contains("no workspace yet"));
            assert_eq!(harness.account_state(), "error");
        }
        harness.stop().await;
    }
}

#[tokio::test]
async fn setup_holds_rotation_until_history_connects_but_signout_can_cancel_it() {
    let harness = Harness::start_with(|cloud, setup| {
        let (access, refresh) = cloud.issue();
        keep_session(setup, &cloud.site_url, &access, &refresh);
        setup.probe.state.lock().unwrap().hold_before_connection = true;
    })
    .await;
    let mut client = harness.client().await;
    client
        .ok("account.sign_in", json!({"sharing":"selected"}))
        .await;
    eventually("history exchange waiting", || {
        harness.account.status().phase.as_deref() == Some("preparing_local_sessions")
    })
    .await;
    harness.cloud.expire_access();
    let account = harness.account.clone();
    let read = tokio::spawn(async move { account.request("GET", "/members".into(), None).await });
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(
        !read.is_finished(),
        "a Cloud read must wait for the setup credential lease"
    );
    assert!(harness
        .cloud
        .requests("/cloud/api/v1/auth/token/refresh")
        .is_empty());
    tokio::time::timeout(Duration::from_secs(2), harness.account.sign_out())
        .await
        .expect("sign-out cancels setup before waiting for its lease")
        .unwrap();
    assert_eq!(harness.account_state(), "signed_out");
    assert!(harness.store()["cloudSession"].is_null());
    let _ = read.await;
    harness.stop().await;
}

#[tokio::test]
async fn headless_device_setup_with_multiple_workspaces_uses_current_workspace() {
    let harness = Harness::start_with(|cloud, _| {
        cloud.state.lock().unwrap().desktop_workspaces = Some(json!([
            {"id":WORKSPACE,"name":"Acme","organization_name":null},
            {"id":"11111111-1111-4111-8111-111111111111","name":"Other","organization_name":null}
        ]));
    })
    .await;
    harness.setup_sign_in(json!({})).await.unwrap();
    eventually(
        "headless device setup connects without native picker",
        || harness.account_state() == "signed_in",
    )
    .await;
    assert_eq!(
        harness.account.status().workspace_id.as_deref(),
        Some(WORKSPACE)
    );
    assert!(harness.account.status().workspace_choices.is_none());
    harness.stop().await;
}

#[tokio::test]
async fn picker_uses_renewed_credentials_after_a_long_wait() {
    for rotate_in_background in [false, true] {
        let harness = Harness::start_with(|cloud, setup| {
            let (access, refresh) = cloud.issue();
            keep_session(setup, &cloud.site_url, &access, &refresh);
            let path = setup.home.join("app-data/injectable-agents.json");
            let mut stored: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            stored["cloud"] = json!({"key":ACCOUNT_KEY,"baseURL":"http://127.0.0.1:9","accountWorkspaceID":WORKSPACE});
            std::fs::write(path, stored.to_string()).unwrap();
            let mut state = cloud.state.lock().unwrap();
            state.whoami_workspace = "11111111-1111-4111-8111-111111111111".into();
            state.desktop_workspaces = Some(json!([
                {"id":state.whoami_workspace,"name":"Other","organization_name":null},
                {"id":WORKSPACE,"name":"Acme","organization_name":null}
            ]));
        })
        .await;
        let mut client = harness.client().await;
        client
            .ok("account.sign_in", json!({"sharing":"selected"}))
            .await;
        eventually("native picker", || {
            harness.account.status().phase.as_deref() == Some("selecting_workspace")
        })
        .await;
        harness.cloud.expire_access();
        if rotate_in_background {
            harness
                .account
                .request("GET", "/members".into(), None)
                .await
                .unwrap();
        }
        client
            .ok(
                "account.select_workspace",
                json!({"workspace_id":WORKSPACE}),
            )
            .await;
        eventually("picker refreshes before binding", || {
            harness.account_state() == "signed_in"
        })
        .await;
        let requests = harness
            .cloud
            .requests("/cloud/api/v1/auth/desktop/workspaces");
        let binding = requests.iter().rev().find(|r| r.method == "POST").unwrap();
        assert_eq!(binding.bearer.as_deref(), Some("access-2"));
        assert_eq!(
            harness.probe.calls("cloud")[0].1.as_deref(),
            Some("access-3")
        );
        harness.stop().await;
    }
}

#[tokio::test]
async fn an_attached_install_with_only_an_environment_session_adopts_the_workspace_binding() {
    // A headless core attached by setup never ran an interactive sign-in:
    // it binds the account workspace itself, so its agents reach Cloud.
    let harness = Harness::start_with(|cloud, setup| {
        setup.probe.state.lock().unwrap().installs = vec![FakeProbe::connected(&cloud.site_url)];
        borrow_env_session(cloud, setup);
    })
    .await;
    eventually("workspace binding adopted", || {
        harness.store()["cloud"]["accountWorkspaceID"] == WORKSPACE
    })
    .await;
    eventually("identity sync sent", || {
        harness
            .cloud
            .state
            .lock()
            .unwrap()
            .requests
            .iter()
            .any(|r| r.method == "PUT" && r.path.ends_with("/messaging/desktop-identities"))
    })
    .await;
    let status = harness
        .setup_request("GET /setup/status", json!({}))
        .await
        .unwrap();
    assert_eq!(status["cloud_identity_sync"], "ready");
    harness.stop().await;
}

#[tokio::test]
async fn an_attached_install_with_no_session_reports_it() {
    let harness = Harness::start_with(|cloud, setup| {
        setup.probe.state.lock().unwrap().installs = vec![FakeProbe::connected(&cloud.site_url)];
    })
    .await;
    eventually("discovered", || harness.account_state() == "signed_in").await;
    let mut reported = Value::Null;
    for _ in 0..200 {
        reported = harness
            .setup_request("GET /setup/status", json!({}))
            .await
            .unwrap()["cloud_identity_sync"]
            .clone();
        if !reported.is_null() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(reported, "no_session");
    harness.stop().await;
}

/// Polls `GET /setup/status` until `cloud_identity_sync` reads `want`.
async fn identity_sync_reads(harness: &Harness, want: &str) {
    let mut reported = Value::Null;
    for _ in 0..300 {
        reported = harness
            .setup_request("GET /setup/status", json!({}))
            .await
            .unwrap()["cloud_identity_sync"]
            .clone();
        if reported == want {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("cloud_identity_sync stayed {reported}, not {want}");
}

fn identity_puts(harness: &Harness) -> usize {
    harness
        .cloud
        .state
        .lock()
        .unwrap()
        .requests
        .iter()
        .filter(|r| r.method == "PUT" && r.path.ends_with("/messaging/desktop-identities"))
        .count()
}

#[tokio::test]
async fn another_person_s_environment_session_neither_binds_nor_syncs() {
    // The environment's session is someone else's: it must not carry this
    // computer's agent tokens to Cloud.
    let harness = Harness::start_with(|cloud, setup| {
        setup.probe.state.lock().unwrap().installs = vec![FakeProbe::connected(&cloud.site_url)];
        borrow_env_session(cloud, setup);
        cloud.state.lock().unwrap().whoami_user = "someone-else".into();
        *setup.supervise_every.lock().unwrap() = Some(Duration::from_millis(50));
    })
    .await;
    identity_sync_reads(&harness, "session_mismatch").await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(harness.store()["cloud"].is_null());
    assert!(
        harness
            .cloud
            .requests("/cloud/api/v1/workspaces/")
            .is_empty()
            || harness
                .cloud
                .state
                .lock()
                .unwrap()
                .requests
                .iter()
                .all(|r| !r.path.ends_with("/resolve"))
    );
    assert_eq!(identity_puts(&harness), 0);
    harness.stop().await;
}

#[tokio::test]
async fn an_expired_kept_session_is_renewed_to_bind_the_workspace() {
    // This app's own kept session may be renewed: an expired one with a
    // valid refresh token still links the agents.
    let harness = Harness::start_with(|cloud, setup| {
        keep_expired_session(cloud, setup);
        setup.probe.state.lock().unwrap().installs = vec![FakeProbe::connected(&cloud.site_url)];
        *setup.supervise_every.lock().unwrap() = Some(Duration::from_millis(50));
    })
    .await;
    eventually("workspace binding adopted", || {
        harness.store()["cloud"]["accountWorkspaceID"] == WORKSPACE
    })
    .await;
    assert!(!harness
        .cloud
        .requests("/cloud/api/v1/auth/token/refresh")
        .is_empty());
    identity_sync_reads(&harness, "ready").await;
    harness.stop().await;
}

#[tokio::test]
async fn a_binding_that_cloud_refused_is_retried_and_recovers() {
    let harness = Harness::start_with(|cloud, setup| {
        setup.probe.state.lock().unwrap().installs = vec![FakeProbe::connected(&cloud.site_url)];
        borrow_env_session(cloud, setup);
        cloud.state.lock().unwrap().resolve_status = 503;
        *setup.supervise_every.lock().unwrap() = Some(Duration::from_millis(20));
    })
    .await;
    identity_sync_reads(&harness, "no_binding").await;
    harness.cloud.state.lock().unwrap().resolve_status = 200;
    eventually("recovered", || {
        harness.store()["cloud"]["accountWorkspaceID"] == WORKSPACE
    })
    .await;
    identity_sync_reads(&harness, "ready").await;
    harness.stop().await;
}

#[tokio::test]
async fn a_binding_resolved_after_the_sign_in_changed_is_dropped() {
    // Cloud answers the resolve only after the person signed out: the answer
    // belongs to the earlier sign-in, so it is neither saved nor counted as a
    // failure.
    let gate = Arc::new(tokio::sync::Notify::new());
    let held = gate.clone();
    let harness = Harness::start_with(move |cloud, setup| {
        setup.probe.state.lock().unwrap().installs = vec![FakeProbe::connected(&cloud.site_url)];
        borrow_env_session(cloud, setup);
        cloud.state.lock().unwrap().resolve_gate = Some(held);
    })
    .await;
    eventually("resolve asked", || {
        harness
            .cloud
            .state
            .lock()
            .unwrap()
            .requests
            .iter()
            .any(|r| r.path.ends_with("/resolve"))
    })
    .await;
    harness.cloud.state.lock().unwrap().resolve_gate = None;
    let mut client = harness.client().await;
    client.ok("account.sign_out", json!({})).await;
    gate.notify_one();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(
        harness.store()["cloud"].is_null(),
        "the answer for the earlier sign-in was saved"
    );
    harness.stop().await;
}

#[tokio::test]
async fn a_bound_computer_sends_no_agent_tokens_with_another_person_s_environment_session() {
    // Already bound by an earlier sign-in, now given an environment session
    // that is someone else's: the identity sync must not run with it.
    let harness = Harness::start_with(|cloud, setup| {
        setup.probe.state.lock().unwrap().installs = vec![FakeProbe::connected(&cloud.site_url)];
        borrow_env_session(cloud, setup);
        cloud.state.lock().unwrap().whoami_user = "someone-else".into();
        std::fs::create_dir_all(setup.home.join("app-data")).unwrap();
        std::fs::write(
            setup.home.join("app-data/injectable-agents.json"),
            json!({"registrations": [], "tokens": {}, "cloud": {"key": ACCOUNT_KEY,
                   "baseURL": "http://127.0.0.1:9", "accountWorkspaceID": WORKSPACE}})
            .to_string(),
        )
        .unwrap();
        *setup.supervise_every.lock().unwrap() = Some(Duration::from_millis(50));
    })
    .await;
    identity_sync_reads(&harness, "session_mismatch").await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(identity_puts(&harness), 0);
    harness.stop().await;
}

#[tokio::test]
async fn a_whoami_that_fails_is_retried_with_backoff_and_not_called_a_mismatch() {
    let harness = Harness::start_with(|cloud, setup| {
        setup.probe.state.lock().unwrap().installs = vec![FakeProbe::connected(&cloud.site_url)];
        borrow_env_session(cloud, setup);
        // Cloud cannot say whose the environment's session is.
        cloud.state.lock().unwrap().whoami_status = Some(503);
        *setup.supervise_every.lock().unwrap() = Some(Duration::from_millis(20));
    })
    .await;
    identity_sync_reads(&harness, "no_binding").await;
    let before = harness.cloud.requests("/cloud/api/v1/auth/whoami").len();
    tokio::time::sleep(Duration::from_millis(600)).await;
    let asked = harness.cloud.requests("/cloud/api/v1/auth/whoami").len() - before;
    // About 30 passes; 20 + 40 + 80 + 160 + 320 ms of backoff allows ~5 asks.
    assert!(asked <= 7, "{asked} whoami calls without backing off");
    assert!(
        harness.store()["cloud"].is_null(),
        "bound on a whoami error"
    );
    harness.cloud.state.lock().unwrap().whoami_status = None;
    identity_sync_reads(&harness, "ready").await;
    harness.stop().await;
}

#[tokio::test]
async fn a_kept_session_that_cannot_be_renewed_settles_on_no_session() {
    let harness = Harness::start_with(|cloud, setup| {
        keep_expired_session(cloud, setup);
        cloud.state.lock().unwrap().refresh_status = Some(503);
        setup.probe.state.lock().unwrap().installs = vec![FakeProbe::connected(&cloud.site_url)];
        *setup.supervise_every.lock().unwrap() = Some(Duration::from_millis(20));
    })
    .await;
    identity_sync_reads(&harness, "no_session").await;
    for _ in 0..20 {
        let status = harness
            .setup_request("GET /setup/status", json!({}))
            .await
            .unwrap();
        assert_eq!(status["cloud_identity_sync"], "no_session");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    harness.stop().await;
}

#[tokio::test]
async fn a_renewal_the_uploads_already_failed_reports_no_session() {
    // Uploads blocked on sign-in tried to renew the kept session and Cloud
    // refused the refresh token: the person must sign in again.
    let harness = Harness::start_with(|cloud, setup| {
        keep_expired_session(cloud, setup);
        cloud.state.lock().unwrap().refresh_status = Some(401);
        let mut state = setup.probe.state.lock().unwrap();
        state.installs = vec![FakeProbe::connected(&cloud.site_url)];
        state.status = blocked_on_sign_in();
        *setup.supervise_every.lock().unwrap() = Some(Duration::from_millis(20));
    })
    .await;
    identity_sync_reads(&harness, "no_session").await;
    for _ in 0..20 {
        let status = harness
            .setup_request("GET /setup/status", json!({}))
            .await
            .unwrap();
        assert_eq!(status["cloud_identity_sync"], "no_session");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(harness.store()["cloud"].is_null());
    harness.stop().await;
}

#[tokio::test]
async fn auth_health_refreshes_revoked_access_and_reports_missing_or_unreachable_auth() {
    let harness = Harness::start_with(|cloud, _| {
        let mut state = cloud.state.lock().unwrap();
        state.relaycast_url = Some(cloud.site_url.clone());
        state.relaycast_status = 503;
    })
    .await;
    let mut client = harness.client().await;
    client
        .ok(
            "account.sign_in",
            json!({"sharing": "new", "flow": "device"}),
        )
        .await;
    eventually("signed in", || harness.account_state() == "signed_in").await;

    harness.cloud.expire_access();
    harness
        .core
        .hub()
        .update(|status| status.account.auth_checked_at = None);
    harness.account.check_auth_health().await;
    assert_eq!(harness.store()["cloudSession"]["refreshToken"], "refresh-2");
    // A valid Cloud login alone cannot make the connection ready: this
    // fixture intentionally has no reachable Relaycast service.
    assert_ne!(
        harness.core.status().account.auth_health.as_deref(),
        Some("ready")
    );

    harness.cloud.expire_access();
    harness.cloud.state.lock().unwrap().refresh_status = Some(503);
    harness
        .core
        .hub()
        .update(|status| status.account.auth_checked_at = None);
    harness.account.check_auth_health().await;
    assert_eq!(
        harness.core.status().account.auth_health.as_deref(),
        Some("offline")
    );
    assert_eq!(harness.store()["cloudSession"]["refreshToken"], "refresh-2");

    {
        let mut cloud = harness.cloud.state.lock().unwrap();
        cloud.refresh_status = None;
        cloud.refresh_tokens.clear();
    }
    harness
        .core
        .hub()
        .update(|status| status.account.auth_checked_at = None);
    harness.account.check_auth_health().await;
    assert_eq!(
        harness.core.status().account.auth_health.as_deref(),
        Some("sign_in_required")
    );
    assert_eq!(harness.store()["cloudSession"]["refreshToken"], "refresh-2");
    assert!(harness.core.status().account.auth_checked_at.is_some());
    harness.stop().await;
}

#[tokio::test]
async fn auth_health_names_a_workspace_this_computer_could_not_join() {
    // Cloud signs the person in but shares no workspace key: the network is
    // fine, so health names the workspace, not the connection.
    let harness = Harness::start_with(|cloud, _| {
        let mut state = cloud.state.lock().unwrap();
        state.relaycast_url = Some(cloud.site_url.clone());
        state.relaycast_key = String::new();
    })
    .await;
    let mut client = harness.client().await;
    client
        .ok(
            "account.sign_in",
            json!({"sharing": "new", "flow": "device"}),
        )
        .await;
    eventually("signed in", || harness.account_state() == "signed_in").await;
    assert!(harness.store()["cloud"].is_null());
    harness.account.recheck_auth_health().await;
    let account = harness.core.status().account;
    assert_eq!(
        account.auth_health.as_deref(),
        Some("workspace_unavailable")
    );
    assert_eq!(
        account.auth_error,
        Some(agent_relay_desktop_core::cloud_api::ResolveError::NoKey.to_string())
    );

    // A resolve that fails on the network is a connection failure again.
    harness.cloud.state.lock().unwrap().resolve_status = 503;
    client
        .error(
            "account.connect_workspace",
            json!({"workspace_id": WORKSPACE}),
        )
        .await;
    harness.account.recheck_auth_health().await;
    assert_eq!(
        harness.core.status().account.auth_health.as_deref(),
        Some("offline")
    );

    // Once the workspace shares its key, the connection is ready.
    {
        let mut cloud = harness.cloud.state.lock().unwrap();
        cloud.resolve_status = 200;
        cloud.relaycast_key = ACCOUNT_KEY.into();
    }
    client
        .ok(
            "account.connect_workspace",
            json!({"workspace_id": WORKSPACE}),
        )
        .await;
    harness.account.recheck_auth_health().await;
    assert_eq!(
        harness.core.status().account.auth_health.as_deref(),
        Some("ready")
    );
    harness.stop().await;
}

#[tokio::test]
async fn auth_health_repairs_a_rejected_account_key_but_preserves_it_on_transient_failure() {
    let harness = Harness::start_with(|cloud, _| {
        cloud.state.lock().unwrap().relaycast_url = Some(cloud.site_url.clone());
    })
    .await;
    let mut client = harness.client().await;
    client
        .ok(
            "account.sign_in",
            json!({"sharing": "new", "flow": "device"}),
        )
        .await;
    eventually("signed in", || harness.account_state() == "signed_in").await;
    harness.account.recheck_auth_health().await;
    assert_eq!(
        harness.core.status().account.auth_health.as_deref(),
        Some("ready")
    );

    let resolutions = harness
        .cloud
        .requests(&format!("/cloud/api/v1/workspaces/{WORKSPACE}/resolve"))
        .len();
    harness.cloud.state.lock().unwrap().relaycast_status = 503;
    harness.account.recheck_auth_health().await;
    assert_eq!(
        harness.core.status().account.auth_health.as_deref(),
        Some("offline")
    );
    assert_eq!(
        harness
            .cloud
            .requests(&format!("/cloud/api/v1/workspaces/{WORKSPACE}/resolve"))
            .len(),
        resolutions
    );
    assert_eq!(harness.core.workspace().unwrap().key.expose(), ACCOUNT_KEY);

    let rotated = "rk_live_rotated0000000000";
    {
        let mut cloud = harness.cloud.state.lock().unwrap();
        cloud.relaycast_status = 200;
        cloud.relaycast_key = rotated.into();
    }
    harness.account.recheck_auth_health().await;
    assert_eq!(
        harness.core.status().account.auth_health.as_deref(),
        Some("ready")
    );
    assert_eq!(harness.core.workspace().unwrap().key.expose(), rotated);
    assert!(
        harness
            .cloud
            .requests(&format!("/cloud/api/v1/workspaces/{WORKSPACE}/resolve"))
            .len()
            > resolutions
    );
    harness.stop().await;
}

#[tokio::test]
async fn slow_auth_checks_coalesce_without_delaying_uploader_supervision() {
    let harness = Harness::start_with(|cloud, setup| {
        cloud.state.lock().unwrap().relaycast_url = Some(cloud.site_url.clone());
        *setup.supervise_every.lock().unwrap() = Some(Duration::from_millis(20));
    })
    .await;
    let mut client = harness.client().await;
    client
        .ok("account.sign_in", json!({"sharing":"new", "flow":"device"}))
        .await;
    eventually("signed in", || harness.account_state() == "signed_in").await;
    harness.account.recheck_auth_health().await;
    let before = harness.cloud.requests("/cloud/api/v1/auth/whoami").len();
    let gate = Arc::new(tokio::sync::Notify::new());
    harness.cloud.state.lock().unwrap().whoami_gate = Some(gate.clone());
    let first = {
        let account = harness.account.clone();
        tokio::spawn(async move { account.recheck_auth_health().await })
    };
    eventually("check in flight", || {
        harness.cloud.requests("/cloud/api/v1/auth/whoami").len() > before
    })
    .await;
    let second = {
        let account = harness.account.clone();
        tokio::spawn(async move { account.recheck_auth_health().await })
    };
    let statuses = harness.probe.calls("status").len();
    eventually(
        "uploader stays supervised during slow authentication",
        || harness.probe.calls("status").len() >= statuses + 3,
    )
    .await;
    harness.cloud.state.lock().unwrap().whoami_gate = None;
    gate.notify_waiters();
    first.await.unwrap();
    second.await.unwrap();
    assert_eq!(
        harness.cloud.requests("/cloud/api/v1/auth/whoami").len(),
        before + 1
    );
    assert_eq!(
        harness.core.status().account.auth_health.as_deref(),
        Some("ready")
    );
    harness.stop().await;
}

#[tokio::test]
async fn hosted_mcp_health_checks_discovery_without_creating_a_participant() {
    let harness = Harness::start_with(|cloud, _| {
        cloud.state.lock().unwrap().relaycast_url = Some(cloud.site_url.clone());
    })
    .await;
    let mut client = harness.client().await;
    client
        .ok("account.sign_in", json!({"sharing":"new", "flow":"device"}))
        .await;
    eventually("signed in", || harness.account_state() == "signed_in").await;
    harness.account.recheck_auth_health().await;
    assert_eq!(
        harness.core.status().account.auth_health.as_deref(),
        Some("ready")
    );
    let probes = harness.cloud.requests("/cloud/api/v1/mcp/shared-sessions");
    assert!(probes.iter().any(|r| r.body["method"] == "initialize"));
    assert!(probes.iter().any(|r| r.body["method"] == "tools/list"));
    assert!(probes
        .iter()
        .all(|r| matches!(r.body["method"].as_str(), Some("initialize" | "tools/list"))));
    let session = harness.store()["cloudSession"].clone();
    assert!(probes
        .iter()
        .all(|r| r.bearer.as_deref() == session["accessToken"].as_str()));

    harness.cloud.state.lock().unwrap().mcp_status = 503;
    harness.account.recheck_auth_health().await;
    assert_eq!(
        harness.core.status().account.auth_health.as_deref(),
        Some("offline")
    );
    assert_eq!(harness.store()["cloudSession"], session);

    harness.cloud.state.lock().unwrap().mcp_status = 403;
    harness.account.recheck_auth_health().await;
    assert_eq!(
        harness.core.status().account.auth_health.as_deref(),
        Some("sign_in_required")
    );
    assert!(!harness.store()["cloudSession"].is_null());
    harness.stop().await;
}

#[tokio::test]
async fn hosted_mcp_missing_on_a_self_hosted_site_keeps_the_connection_ready_and_notices_once() {
    let harness = Harness::start_with(|cloud, _| {
        cloud.state.lock().unwrap().relaycast_url = Some(cloud.site_url.clone());
    })
    .await;
    let mut client = harness.client().await;
    client
        .ok("account.sign_in", json!({"sharing":"new", "flow":"device"}))
        .await;
    eventually("signed in", || harness.account_state() == "signed_in").await;
    let mut events = harness.core.hub().subscribe();
    let mut notices = move || {
        let mut count = 0;
        while let Ok(event) = events.try_recv() {
            if event.topic == agent_relay_node::relay::protocol::Topic::Activity
                && event.data["message"]
                    .as_str()
                    .is_some_and(|m| m.starts_with("Hosted Agent Relay MCP is not available on"))
            {
                count += 1;
            }
        }
        count
    };
    let health = || harness.core.status().account.auth_health;

    // The fake Cloud is not production, so a 404 from the hosted MCP route
    // means this site has none: the connection stays verified and Activity
    // says so once, not on every check.
    harness.cloud.state.lock().unwrap().mcp_status = 404;
    harness.account.recheck_auth_health().await;
    assert_eq!(health().as_deref(), Some("ready"));
    assert_eq!(notices(), 1);
    harness.account.recheck_auth_health().await;
    assert_eq!(health().as_deref(), Some("ready"));
    assert_eq!(notices(), 0);
    // A provider chat that needs the hosted MCP is refused with the same
    // words, not reported as a Cloud failure to retry.
    let (kind, message) = client
        .error("account.mcp_headers", pinned_mcp_request(&harness))
        .await;
    assert_eq!(kind, "refused");
    assert!(
        message.starts_with("Hosted Agent Relay MCP is not available on"),
        "{message}"
    );

    // An outage in between does not make the notice repeat.
    harness.cloud.state.lock().unwrap().mcp_status = 503;
    harness.account.recheck_auth_health().await;
    assert_eq!(health().as_deref(), Some("offline"));
    harness.cloud.state.lock().unwrap().mcp_status = 404;
    harness.account.recheck_auth_health().await;
    assert_eq!(health().as_deref(), Some("ready"));
    assert_eq!(notices(), 0);

    // Only the route answering again forgets the finding; losing it after
    // that is a new one.
    harness.cloud.state.lock().unwrap().mcp_status = 200;
    harness.account.recheck_auth_health().await;
    assert_eq!(health().as_deref(), Some("ready"));
    assert_eq!(notices(), 0);

    // A route that answers initialize but not tools/list is a broken hosted
    // MCP, not an absent one: the connection goes offline and nothing is
    // said about the site.
    let bearer = harness.store()["cloudSession"]["accessToken"]
        .as_str()
        .unwrap()
        .to_string();
    let tools_list = (
        "/cloud/api/v1/mcp/shared-sessions".to_string(),
        bearer,
        "tools/list".to_string(),
    );
    harness
        .cloud
        .state
        .lock()
        .unwrap()
        .response_overrides
        .insert(tools_list.clone(), (404, json!({"error":"no such route"})));
    harness.account.recheck_auth_health().await;
    assert_eq!(health().as_deref(), Some("offline"));
    assert_eq!(notices(), 0);
    harness
        .cloud
        .state
        .lock()
        .unwrap()
        .response_overrides
        .remove(&tools_list);
    harness.cloud.state.lock().unwrap().mcp_status = 404;
    harness.account.recheck_auth_health().await;
    assert_eq!(health().as_deref(), Some("ready"));
    assert_eq!(notices(), 1);
    harness.stop().await;
}

fn pinned_mcp_request(harness: &Harness) -> Value {
    json!({"site_url":harness.cloud.site_url,"workspace_id":WORKSPACE,"account_id":USER})
}

const INBOX_QUESTION: &str = "huq_question001";
const INBOX_APPROVAL: &str = "apq_approval001";
const WHOAMI_PATH: &str = "/cloud/api/v1/auth/whoami";

async fn signed_in_owner_inbox() -> (Harness, Client) {
    let harness = Harness::start_with(|cloud, _| {
        let mut state = cloud.state.lock().unwrap();
        state.relaycast_url = Some(cloud.site_url.clone());
        state.response_overrides.insert(
            (
                format!("/cloud/api/v1/workspaces/{WORKSPACE}/delegates/inbox"),
                "access-1".into(),
                "GET".into(),
            ),
            (
                200,
                json!({"items": [
                {"kind":"question", "request_id":INBOX_QUESTION, "status":"pending",
                 "question":"A test question"},
                {"kind":"approval", "request_id":INBOX_APPROVAL, "status":"pending"}
            ], "truncated":false}),
            ),
        );
    })
    .await;
    let mut client = harness.client().await;
    client
        .ok("account.sign_in", json!({"sharing":"new","flow":"device"}))
        .await;
    eventually("signed in", || harness.account_state() == "signed_in").await;
    client
        .ok(
            "coordination_advisories.notifications.display",
            json!({"permission":"denied"}),
        )
        .await;
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let state = client.ok("owner_inbox.status", json!({})).await;
            if state["count"] == 2 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the signed-in person's inbox is listed");
    (harness, client)
}

fn replace_inbox_session(harness: &Harness) {
    let (access, refresh) = harness.cloud.issue();
    harness
        .cloud
        .state
        .lock()
        .unwrap()
        .response_overrides
        .insert(
            (WHOAMI_PATH.into(), access.clone(), "GET".into()),
            (
                200,
                json!({"user":{"id":"user-2"}, "currentWorkspace":{"id":WORKSPACE}}),
            ),
        );
    // A separate process can replace the retained session before this
    // Desktop's uploader target or sign-in generation has caught up.
    harness
        .core
        .store
        .update_latest(|store| {
            let session = store.cloud_session.as_mut().unwrap();
            session.access_token = Secret::new(access);
            session.refresh_token = Some(Secret::new(refresh));
        })
        .unwrap();
}

#[tokio::test]
async fn owner_inbox_answer_refuses_a_replacement_during_credential_lookup() {
    let (harness, mut client) = signed_in_owner_inbox().await;
    let path =
        format!("/cloud/api/v1/workspaces/{WORKSPACE}/delegates/inbox/questions/{INBOX_QUESTION}");
    let (parked, release) = harness.cloud.hold_next_response(WHOAMI_PATH);
    let answer = tokio::spawn(async move {
        client
            .error(
                "owner_inbox.answer",
                json!({"request_id":INBOX_QUESTION,"answer":"Test answer"}),
            )
            .await
    });
    tokio::time::timeout(Duration::from_secs(5), parked)
        .await
        .unwrap()
        .unwrap();
    replace_inbox_session(&harness);
    release.send(()).unwrap();

    assert_eq!(answer.await.unwrap().0, "unauthorized");
    assert!(harness.cloud.requests(&path).is_empty());
    harness.stop().await;
}

#[tokio::test]
async fn owner_inbox_decide_never_retries_a_401_as_a_replacement_person() {
    let (harness, mut client) = signed_in_owner_inbox().await;
    let path = format!(
        "/cloud/api/v1/workspaces/{WORKSPACE}/delegates/approval-requests/{INBOX_APPROVAL}"
    );
    harness
        .cloud
        .state
        .lock()
        .unwrap()
        .response_overrides
        .insert(
            (path.clone(), "access-1".into(), "POST".into()),
            (401, json!({})),
        );
    let (parked, release) = harness.cloud.hold_next_response(&path);
    let decide = tokio::spawn(async move {
        client
            .error(
                "owner_inbox.decide",
                json!({"request_id":INBOX_APPROVAL,"decision":"approve"}),
            )
            .await
    });
    tokio::time::timeout(Duration::from_secs(5), parked)
        .await
        .unwrap()
        .unwrap();
    replace_inbox_session(&harness);
    release.send(()).unwrap();

    assert_eq!(decide.await.unwrap().0, "unauthorized");
    let writes = harness.cloud.requests(&path);
    assert_eq!(writes.len(), 1);
    assert_eq!(writes[0].bearer.as_deref(), Some("access-1"));
    harness.stop().await;
}

#[tokio::test]
async fn owner_inbox_decide_retries_a_401_once_as_the_same_person() {
    let (harness, mut client) = signed_in_owner_inbox().await;
    let path = format!(
        "/cloud/api/v1/workspaces/{WORKSPACE}/delegates/approval-requests/{INBOX_APPROVAL}"
    );
    {
        let mut state = harness.cloud.state.lock().unwrap();
        state.response_overrides.insert(
            (path.clone(), "access-1".into(), "POST".into()),
            (401, json!({})),
        );
        state.response_overrides.insert(
            (path.clone(), "access-2".into(), "POST".into()),
            (
                200,
                json!({"status":"approved","approval_id":"approval-synthetic"}),
            ),
        );
    }
    let decided = client
        .ok(
            "owner_inbox.decide",
            json!({"request_id":INBOX_APPROVAL,"decision":"approve"}),
        )
        .await;

    assert_eq!(decided["approval_id"], "approval-synthetic");
    let writes = harness.cloud.requests(&path);
    assert_eq!(writes.len(), 2);
    assert_eq!(writes[0].bearer.as_deref(), Some("access-1"));
    assert_eq!(writes[1].bearer.as_deref(), Some("access-2"));
    assert_eq!(writes[0].body, writes[1].body);
    harness.stop().await;
}

#[tokio::test]
async fn hosted_headers_use_only_the_pinned_desktop_login_and_follow_rotation() {
    let harness = Harness::start_with(|cloud, _| {
        cloud.state.lock().unwrap().relaycast_url = Some(cloud.site_url.clone());
    })
    .await;
    let mut client = harness.client().await;
    client
        .ok("account.sign_in", json!({"sharing":"new","flow":"device"}))
        .await;
    eventually("signed in", || harness.account_state() == "signed_in").await;
    let pins = pinned_mcp_request(&harness);
    let first = client.ok("account.mcp_headers", pins.clone()).await;
    assert_eq!(first["headers"]["Authorization"], "Bearer access-1");
    for (field, wrong) in [
        ("site_url", "https://another.example"),
        ("workspace_id", "other-workspace"),
        ("account_id", "other-person"),
    ] {
        let mut request = pins.clone();
        request[field] = json!(wrong);
        let (kind, message) = client.error("account.mcp_headers", request).await;
        assert_eq!(kind, "not_signed_in");
        assert!(!message.contains("access-"));
    }
    harness.cloud.expire_access();
    let rotated = client.ok("account.mcp_headers", pins.clone()).await;
    assert_eq!(rotated["headers"]["Authorization"], "Bearer access-2");
    let status = client.ok("status.get", json!({})).await.to_string();
    assert!(!status.contains("access-"));
    assert!(!status.contains("refresh-"));
    client.ok("account.sign_out", json!({})).await;
    let (kind, message) = client.error("account.mcp_headers", pins).await;
    assert_eq!(kind, "not_signed_in");
    assert!(!message.contains("access-"));
    harness.stop().await;
}

fn pinned_feed_request(harness: &Harness, profile: &str) -> Value {
    let mut request = pinned_mcp_request(harness);
    request["profile_id"] = json!(profile);
    request
}

#[tokio::test]
async fn feed_headers_carry_the_pinned_login_and_the_site_profile() {
    let harness = Harness::start().await;
    let mut client = harness.client().await;
    // Signed out: no headers, and a sentence to show.
    let (kind, message) = client
        .error(
            "account.feed_headers",
            pinned_feed_request(&harness, "x7k2q"),
        )
        .await;
    assert_eq!(kind, "not_signed_in");
    assert!(message.starts_with("Sign in"), "{message}");
    client
        .ok("account.sign_in", json!({"sharing":"new","flow":"device"}))
        .await;
    eventually("signed in", || harness.account_state() == "signed_in").await;
    // A site without the hosted MCP still serves its release feed.
    harness.cloud.state.lock().unwrap().mcp_status = 404;
    let pins = pinned_feed_request(&harness, "x7k2q");
    let first = client.ok("account.feed_headers", pins.clone()).await;
    assert_eq!(
        first["headers"],
        json!({
            "Authorization": "Bearer access-1",
            "X-Agent-Relay-Desktop": "1",
            "X-Agent-Relay-Profile": "x7k2q",
        })
    );
    for (field, wrong) in [
        ("site_url", "https://another.example"),
        ("workspace_id", "other-workspace"),
        ("account_id", "other-person"),
    ] {
        let mut request = pins.clone();
        request[field] = json!(wrong);
        let (kind, message) = client.error("account.feed_headers", request).await;
        assert_eq!(kind, "not_signed_in");
        assert!(!message.contains("access-"));
    }
    for profile in ["", "X7K2Q", "x7-k2", &"z".repeat(33)] {
        let (kind, message) = client
            .error(
                "account.feed_headers",
                pinned_feed_request(&harness, profile),
            )
            .await;
        assert_eq!(kind, "invalid_params", "{profile}");
        assert!(!message.contains("access-"));
    }
    // Asked again after Cloud rejects the token, the headers carry a renewed one.
    harness.cloud.expire_access();
    let rotated = client.ok("account.feed_headers", pins.clone()).await;
    assert_eq!(rotated["headers"]["Authorization"], "Bearer access-2");
    client.ok("account.sign_out", json!({})).await;
    let (kind, message) = client.error("account.feed_headers", pins).await;
    assert_eq!(kind, "not_signed_in");
    assert!(!message.contains("access-"));
    harness.stop().await;
}

#[tokio::test]
async fn hosted_headers_never_fall_back_to_environment_credentials() {
    for environment in [false, true] {
        let harness = Harness::start_with(|cloud, setup| {
            setup.probe.state.lock().unwrap().installs =
                vec![FakeProbe::connected(&cloud.site_url)];
            if environment {
                borrow_env_session(cloud, setup);
            }
        })
        .await;
        eventually("attached", || harness.account_state() == "signed_in").await;
        let mut client = harness.client().await;
        let (kind, message) = client
            .error("account.mcp_headers", pinned_mcp_request(&harness))
            .await;
        assert_eq!(kind, "not_signed_in");
        assert!(!message.contains("access-"));
        harness.account.recheck_auth_health().await;
        assert_eq!(
            harness.core.status().account.auth_health.as_deref(),
            Some("sign_in_required")
        );
        harness.stop().await;
    }
}

#[tokio::test]
async fn conflicting_environment_credentials_cannot_report_healthy_or_export_headers() {
    for conflicting in [false, true] {
        let harness = Harness::start_with(|cloud, setup| {
            cloud.state.lock().unwrap().relaycast_url = Some(cloud.site_url.clone());
            setup.probe.state.lock().unwrap().installs =
                vec![FakeProbe::connected(&cloud.site_url)];
            let (access, refresh) = cloud.issue();
            keep_session(setup, &cloud.site_url, &access, &refresh);
            *setup.cloud_token.lock().unwrap() =
                Some(if conflicting { cloud.issue().0 } else { access });
        })
        .await;
        eventually("attached", || harness.account_state() == "signed_in").await;
        // Binding adoption is independent maintenance; wait until it is present.
        eventually("workspace bound", || !harness.store()["cloud"].is_null()).await;
        harness.account.recheck_auth_health().await;
        let mut client = harness.client().await;
        if conflicting {
            assert_eq!(
                harness.core.status().account.auth_health.as_deref(),
                Some("sign_in_required")
            );
            assert!(harness
                .core
                .status()
                .account
                .auth_error
                .as_deref()
                .unwrap_or_default()
                .contains("CLOUD_API_ACCESS_TOKEN"));
            client
                .error("account.mcp_headers", pinned_mcp_request(&harness))
                .await;
        } else {
            assert_eq!(
                harness.core.status().account.auth_health.as_deref(),
                Some("ready")
            );
            let headers = client
                .ok("account.mcp_headers", pinned_mcp_request(&harness))
                .await;
            assert_eq!(headers["headers"]["Authorization"], "Bearer access-1");
        }
        harness.stop().await;
    }
}

#[tokio::test]
async fn hosted_headers_require_native_identity_support_without_signing_the_account_out() {
    let harness = Harness::start_with(|cloud, _| {
        let mut state = cloud.state.lock().unwrap();
        state.relaycast_url = Some(cloud.site_url.clone());
        state.mcp_native_identity = false;
    })
    .await;
    let mut client = harness.client().await;
    client
        .ok("account.sign_in", json!({"sharing":"new","flow":"device"}))
        .await;
    eventually("signed in", || harness.account_state() == "signed_in").await;
    harness.account.recheck_auth_health().await;
    let health = harness.core.status().account;
    assert_eq!(health.auth_health.as_deref(), Some("offline"));
    assert!(health
        .auth_error
        .as_deref()
        .unwrap_or_default()
        .contains("Hosted Agent Relay needs an update"));
    let (kind, message) = client
        .error("account.mcp_headers", pinned_mcp_request(&harness))
        .await;
    assert_eq!(kind, "cloud_failed");
    assert!(message.contains("needs an update"));
    assert!(!message.contains("access-"));
    assert_eq!(harness.account_state(), "signed_in");
    assert!(!harness.store()["cloudSession"].is_null());
    harness.cloud.state.lock().unwrap().mcp_native_identity = true;
    harness.account.recheck_auth_health().await;
    assert_eq!(
        harness.core.status().account.auth_health.as_deref(),
        Some("ready")
    );
    assert!(harness.core.status().account.auth_error.is_none());
    assert_eq!(
        client
            .ok("account.mcp_headers", pinned_mcp_request(&harness))
            .await["headers"]["Authorization"],
        "Bearer access-1"
    );
    let checks = harness
        .cloud
        .state
        .lock()
        .unwrap()
        .requests
        .iter()
        .filter(|r| r.body["params"]["clientInfo"]["name"] == "agent-relay-desktop-capability")
        .count();
    client
        .ok("account.mcp_headers", pinned_mcp_request(&harness))
        .await;
    assert_eq!(
        harness
            .cloud
            .state
            .lock()
            .unwrap()
            .requests
            .iter()
            .filter(|r| r.body["params"]["clientInfo"]["name"] == "agent-relay-desktop-capability")
            .count(),
        checks
    );
    harness.stop().await;
}

#[tokio::test]
async fn auth_health_refreshes_workspace_names_and_preserves_them_on_blank_answers() {
    let harness = Harness::start_with(|cloud, _| {
        cloud.state.lock().unwrap().relaycast_url = Some(cloud.site_url.clone());
    })
    .await;
    let mut client = harness.client().await;
    client
        .ok("account.sign_in", json!({"sharing":"new", "flow":"device"}))
        .await;
    eventually("signed in", || harness.account_state() == "signed_in").await;
    harness.account.recheck_auth_health().await;
    assert_eq!(
        harness.account.status().workspace_name.as_deref(),
        Some("Acme")
    );
    harness.cloud.state.lock().unwrap().whoami_workspace_name = "Renamed workspace".into();
    harness.account.recheck_auth_health().await;
    assert_eq!(
        harness.account.status().workspace_name.as_deref(),
        Some("Renamed workspace")
    );
    harness.cloud.state.lock().unwrap().whoami_workspace_name = "  ".into();
    harness.account.recheck_auth_health().await;
    assert_eq!(
        harness.account.status().workspace_name.as_deref(),
        Some("Renamed workspace")
    );
    harness.stop().await;
}

#[tokio::test]
async fn auth_health_retries_missing_workspace_binding_without_requesting_another_login() {
    let harness = Harness::start_with(|cloud, _| {
        let mut state = cloud.state.lock().unwrap();
        state.relaycast_url = Some(cloud.site_url.clone());
        state.resolve_status = 500;
    })
    .await;
    let mut client = harness.client().await;
    client
        .ok("account.sign_in", json!({"sharing":"new","flow":"device"}))
        .await;
    eventually("signed in", || harness.account_state() == "signed_in").await;
    assert!(harness.store()["cloud"].is_null());
    assert!(!harness.store()["cloudSession"].is_null());

    harness.account.recheck_auth_health().await;
    let health = harness.account.status();
    assert_eq!(health.auth_health.as_deref(), Some("offline"));
    assert_eq!(
        health.auth_error.as_deref(),
        Some("Agent Relay could not verify your connection. Retrying automatically.")
    );
    assert_eq!(harness.account_state(), "signed_in");
    harness.stop().await;
}

#[tokio::test]
async fn auth_health_offers_sign_in_when_workspace_rejection_cannot_be_recovered() {
    let harness = Harness::start_with(|cloud, _| {
        cloud.state.lock().unwrap().relaycast_url = Some(cloud.site_url.clone());
    })
    .await;
    let mut client = harness.client().await;
    client
        .ok("account.sign_in", json!({"sharing":"new", "flow":"device"}))
        .await;
    eventually("signed in", || harness.account_state() == "signed_in").await;
    harness.account.recheck_auth_health().await;
    assert_eq!(
        harness.account.status().auth_health.as_deref(),
        Some("ready")
    );
    harness.cloud.state.lock().unwrap().relaycast_status = 401;
    harness.account.recheck_auth_health().await;
    assert_eq!(
        harness.account.status().auth_health.as_deref(),
        Some("sign_in_required")
    );
    assert!(harness
        .account
        .status()
        .auth_error
        .unwrap()
        .contains("Sign in again"));
    assert_eq!(harness.account_state(), "signed_in");
    harness.stop().await;
}

#[path = "support/provider_credentials.rs"]
mod provider_credentials;

#[path = "support/provider_connections.rs"]
mod provider_connections;

// The workspace operator's upload policy (`history::operator_policy`),
// read from a file the test rewrites in place of Cloud's `access/me`.

const ENFORCED: &str = "This setting is set by your organization.";
const WITHHELD: &str = "Uploads wait until your organization's upload policy can be checked.";

/// Starts a core whose operator policy is read from `home/operator.json`,
/// written with `policy` first (`None` leaves it missing: a failed read).
async fn with_operator_policy(policy: Option<Value>) -> Harness {
    Harness::start_with(|_, setup| {
        let file = setup.home.join("operator.json");
        if let Some(policy) = &policy {
            std::fs::write(&file, policy.to_string()).unwrap();
        }
        setup.env.lock().unwrap().insert(
            "RELAY_DESKTOP_OPERATOR_POLICY".into(),
            file.to_str().unwrap().into(),
        );
    })
    .await
}

fn enforcing(mode: &str, revision: i64) -> Value {
    json!({"version": 1, "revision": revision, "settings": {"sharing_mode": mode}})
}

impl Harness {
    fn set_operator_policy(&self, policy: Value) {
        std::fs::write(self.home.join("operator.json"), policy.to_string()).unwrap();
    }

    /// The cached policy entry for the workspace.
    fn cached_policy(&self) -> Value {
        let saved: Value =
            serde_json::from_slice(&std::fs::read(self.home.join("app-data/policy.json")).unwrap())
                .unwrap();
        saved["workspaces"][WORKSPACE].clone()
    }

    /// Each `sharing set` run's mode.
    fn sharing_sets(&self) -> Vec<String> {
        self.probe
            .calls("sharing")
            .into_iter()
            .map(|(args, _)| args[args.iter().position(|a| a == "--mode").unwrap() + 1].clone())
            .collect()
    }
}

async fn sign_in_sharing(harness: &Harness, client: &mut Client, sharing: &str) {
    client
        .ok(
            "account.sign_in",
            json!({"sharing": sharing, "flow": "device"}),
        )
        .await;
    eventually("signed in", || harness.account_state() == "signed_in").await;
}

/// A capture policy enforcing nothing, with a workspace policy holding
/// `sharing_mode` in `tier` (`"defaults"` or `"locked"`).
fn sharing_policy(tier: &str, mode: &str, revision: i64) -> Value {
    let mut capture = json!({"locked": {}, "defaults": {}});
    capture[tier] = json!({"sharing_mode": mode});
    json!({"version": 1, "revision": revision, "settings": {},
        "workspace_policy": {"version": 2, "revision": revision, "sections": {"capture": capture}}})
}

/// A fresh sign-in on the app's default mode is told the organization's
/// default, which nothing applies; the person's own choice of the same mode
/// ends the suggestion.
#[tokio::test]
async fn a_fresh_install_is_suggested_the_organizations_default_and_never_given_it() {
    let harness = with_operator_policy(Some(sharing_policy("defaults", "all", 1))).await;
    let mut client = harness.client().await;
    sign_in_sharing(&harness, &mut client, "new").await;
    let (args, _) = &harness.probe.calls("cloud")[0];
    assert!(
        args.contains(&"--sharing-is-app-default".to_string()),
        "{args:?}"
    );
    assert!(
        args.contains(&"--new-sessions-only".to_string()),
        "{args:?}"
    );
    assert!(harness.sharing_sets().is_empty());
    let status = client.ok("uploader.status", json!({})).await;
    assert_eq!(status["suggested_sharing_mode"], "all");
    assert_eq!(status["enforced_settings"], Value::Null);

    client
        .ok("uploader.sharing.set", json!({"mode": "new"}))
        .await;
    let status = client.ok("uploader.status", json!({})).await;
    assert_eq!(status["suggested_sharing_mode"], Value::Null);
    assert_eq!(harness.sharing_sets(), ["new"]);
    harness.stop().await;
}

/// A lock that arrives later, even on the mode already applied, hides the
/// suggestion and makes the mode the organization's choice, so lifting it
/// brings back neither the suggestion nor any switch to the default.
#[tokio::test]
async fn a_later_lock_ends_the_suggestion_for_good() {
    let harness = with_operator_policy(Some(sharing_policy("defaults", "all", 1))).await;
    let mut client = harness.client().await;
    sign_in_sharing(&harness, &mut client, "new").await;
    let status = client.ok("uploader.status", json!({})).await;
    assert_eq!(status["suggested_sharing_mode"], "all");

    let mut locked = sharing_policy("locked", "new", 2);
    locked["settings"] = json!({"sharing_mode": "new"});
    harness.set_operator_policy(locked);
    let connect = json!({"workspace_id": WORKSPACE});
    client
        .ok("account.connect_workspace", connect.clone())
        .await;
    assert_eq!(harness.sharing_sets(), ["new"]);
    let status = client.ok("uploader.status", json!({})).await;
    assert_eq!(status["suggested_sharing_mode"], Value::Null);

    harness.set_operator_policy(sharing_policy("defaults", "all", 3));
    client.ok("account.connect_workspace", connect).await;
    assert_eq!(harness.sharing_sets(), ["new"]);
    let status = client.ok("uploader.status", json!({})).await;
    assert_eq!(status["suggested_sharing_mode"], Value::Null);
    harness.stop().await;
}

/// After signing in again, a workspace policy only cached from the earlier
/// session suggests nothing.
#[tokio::test]
async fn a_cached_workspace_policy_suggests_nothing_after_signing_in_again() {
    let harness = with_operator_policy(Some(sharing_policy("defaults", "all", 1))).await;
    let mut client = harness.client().await;
    sign_in_sharing(&harness, &mut client, "new").await;
    let status = client.ok("uploader.status", json!({})).await;
    assert_eq!(status["suggested_sharing_mode"], "all");
    client.ok("account.sign_out", json!({})).await;

    let mut unreadable = sharing_policy("defaults", "all", 2);
    unreadable["workspace_policy"]["revision"] = json!("two");
    harness.set_operator_policy(unreadable);
    sign_in_sharing(&harness, &mut client, "new").await;
    let (args, _) = harness.probe.calls("cloud").pop().unwrap();
    assert!(
        args.contains(&"--sharing-is-app-default".to_string()),
        "{args:?}"
    );
    let status = client.ok("uploader.status", json!({})).await;
    assert_eq!(status["uploads_withheld"], Value::Null);
    assert_eq!(status["suggested_sharing_mode"], Value::Null);
    harness.stop().await;
}

/// A sign-in while the operator enforces a mode sets up with that mode and
/// keeps the person's own; lifting the policy gives it back.
#[tokio::test]
async fn a_sign_in_under_an_enforced_mode_gives_the_persons_mode_back_when_lifted() {
    let harness = with_operator_policy(Some(enforcing("all", 1))).await;
    let mut client = harness.client().await;
    sign_in_sharing(&harness, &mut client, "new").await;

    let installs = harness.probe.calls("cloud");
    assert_eq!(installs.len(), 1);
    let (args, _) = &installs[0];
    assert!(args.contains(&"--include-existing".to_string()), "{args:?}");
    // Setup holds uploads until the enforced mode is applied, which the
    // sign-in does at once: the policy was read.
    assert!(args.contains(&"--withhold-uploads".to_string()), "{args:?}");
    let cached = harness.cached_policy();
    assert_eq!(cached["user_settings"], json!({"sharing_mode": "new"}));
    assert_eq!(cached["withheld"], Value::Null);
    assert_eq!(harness.probe.calls("resume").len(), 1);
    // The install already has the enforced mode: nothing to switch.
    assert!(harness.sharing_sets().is_empty());

    let status = client.ok("uploader.status", json!({})).await;
    assert_eq!(status["enforced_settings"], json!({"sharing_mode": "all"}));
    assert_eq!(status["uploads_withheld"], Value::Null);
    let (_, message) = client
        .error("uploader.sharing.set", json!({"mode": "new"}))
        .await;
    assert_eq!(message, ENFORCED);

    harness.set_operator_policy(Value::Null);
    client
        .ok(
            "account.connect_workspace",
            json!({"workspace_id": WORKSPACE}),
        )
        .await;
    assert_eq!(harness.sharing_sets(), ["new"]);
    assert_eq!(harness.cached_policy()["user_settings"], Value::Null);
    let status = client.ok("uploader.status", json!({})).await;
    assert_eq!(status["enforced_settings"], Value::Null);
    harness.stop().await;
}

/// The operator policy's read also caches the organization's workspace
/// policy (v2) in its own file, keeping only the keys this build allows;
/// a read without it clears it, and the capture policy is untouched.
#[tokio::test]
async fn a_sign_in_caches_the_workspace_policy_beside_the_capture_policy() {
    let mut policy = enforcing("all", 3);
    policy["workspace_policy"] = json!({
        "version": 2,
        "revision": 7,
        "managed": false,
        "consent": ["accept_spawns", "spawn_max_agents"],
        "sections": {
            "spawn": {
                "locked": { "spawn_max_agents": 4, "spawn_unknown": true },
                "defaults": { "accept_spawns": true }
            }
        }
    });
    let harness = with_operator_policy(Some(policy)).await;
    let mut client = harness.client().await;
    sign_in_sharing(&harness, &mut client, "new").await;

    let read = |harness: &Harness| -> Value {
        let saved: Value = serde_json::from_slice(
            &std::fs::read(harness.home.join("app-data/workspace-policy.json")).unwrap(),
        )
        .unwrap();
        saved["workspaces"][WORKSPACE].clone()
    };
    let cached = read(&harness);
    assert_eq!(cached["revision"], 7);
    assert_eq!(cached["policy"]["consent"], json!(["accept_spawns"]));
    assert_eq!(
        cached["policy"]["sections"]["spawn"],
        json!({ "locked": { "spawn_max_agents": 4 }, "defaults": { "accept_spawns": true } })
    );
    assert_eq!(cached["policy"]["sections"]["capture"]["locked"], json!({}));
    assert_eq!(harness.cached_policy()["revision"], 3);

    harness.set_operator_policy(enforcing("all", 3));
    client
        .ok(
            "account.connect_workspace",
            json!({"workspace_id": WORKSPACE}),
        )
        .await;
    let cached = read(&harness);
    assert_eq!(cached["revision"], 7);
    assert_eq!(cached["policy"]["revision"], 1);
    assert_eq!(cached["policy"]["sections"]["spawn"]["locked"], json!({}));
    let status = client.ok("uploader.status", json!({})).await;
    assert_eq!(status["enforced_settings"], json!({"sharing_mode": "all"}));
    harness.stop().await;
}

/// The organization's settings sections reach the core once read: a locked
/// spawn setting is written and labelled locked, a default is written and
/// labelled managed, and the capture section is left to the upload policy.
#[tokio::test]
async fn a_sign_in_applies_the_workspace_policy_to_settings() {
    let mut policy = enforcing("all", 3);
    policy["workspace_policy"] = json!({
        "version": 2,
        "revision": 5,
        "managed": false,
        "consent": [],
        "sections": {
            "spawn": {
                "locked": { "spawn_max_agents": 4 },
                "defaults": { "spawn_billing_codex": "api" }
            }
        }
    });
    let harness = with_operator_policy(Some(policy)).await;
    let mut client = harness.client().await;
    sign_in_sharing(&harness, &mut client, "new").await;
    eventually("locked", || {
        harness.core.settings()["spawn_max_agents"] == 4
    })
    .await;
    let settings = client.ok("settings.get", json!({})).await;
    assert_eq!(
        settings["organization_policy"]["locked"],
        json!(["spawn_max_agents"])
    );
    assert_eq!(
        settings["organization_policy"]["defaults"],
        json!(["spawn_billing_codex"])
    );
    assert_eq!(settings["spawn_billing_codex"], "api");
    // The lock is the organization's: the person cannot change it.
    let refused = client
        .error("settings.set", json!({"spawn_max_agents": 6}))
        .await;
    assert_eq!(refused.1, "This setting is set by your organization.");
    harness.stop().await;
}

/// A lock already held stays while the policy cannot be read, and goes
/// once a read finds no policy: the person can change the setting again.
#[tokio::test]
async fn a_held_lock_stays_offline_and_lifts_when_the_policy_is_gone() {
    let mut policy = enforcing("all", 3);
    policy["workspace_policy"] = json!({
        "version": 2, "revision": 5, "managed": false, "consent": [],
        "sections": { "spawn": { "locked": { "spawn_max_agents": 4 }, "defaults": {} } }
    });
    let harness = with_operator_policy(Some(policy)).await;
    let mut client = harness.client().await;
    sign_in_sharing(&harness, &mut client, "new").await;
    eventually("locked", || {
        harness.core.settings()["spawn_max_agents"] == 4
    })
    .await;
    // The policy cannot be read: the lock stays.
    std::fs::remove_file(harness.home.join("operator.json")).unwrap();
    client
        .ok(
            "account.connect_workspace",
            json!({"workspace_id": WORKSPACE}),
        )
        .await;
    let refused = client
        .error("settings.set", json!({"spawn_max_agents": 6}))
        .await;
    assert_eq!(refused.1, "This setting is set by your organization.");
    // A read finds no workspace policy: the lock is lifted.
    harness.set_operator_policy(enforcing("all", 3));
    client
        .ok(
            "account.connect_workspace",
            json!({"workspace_id": WORKSPACE}),
        )
        .await;
    eventually("lifted", || {
        harness.core.settings().get("organization_policy").is_none()
    })
    .await;
    client
        .ok("settings.set", json!({"spawn_max_agents": 6}))
        .await;
    harness.stop().await;
}

/// A settings lock the core still holds for a person who is signed out
/// (a lift at sign-out that failed, or one kept from before) is lifted on
/// the next supervision tick.
#[tokio::test]
async fn a_signed_out_core_lifts_a_lock_it_still_holds() {
    let harness = Harness::start_with(|_, setup| {
        *setup.supervise_every.lock().unwrap() = Some(Duration::from_millis(20));
        std::fs::create_dir_all(setup.home.join("app-data")).unwrap();
        std::fs::write(
            setup.home.join("app-data/injectable-agents.json"),
            json!({"registrations": [], "tokens": {}, "spawnMaxAgents": 4,
            "organizationPolicy": {
                "policy": {"locked": {"spawn_max_agents": 4}},
                "appliedDefaults": {}
            }})
            .to_string(),
        )
        .unwrap();
    })
    .await;
    eventually("lifted", || {
        harness.core.settings().get("organization_policy").is_none()
    })
    .await;
    harness.stop().await;
}

/// Signing out lifts the organization's settings policy.
#[tokio::test]
async fn signing_out_lifts_the_organizations_settings_policy() {
    let mut policy = enforcing("all", 3);
    policy["workspace_policy"] = json!({
        "version": 2, "revision": 5, "managed": false, "consent": [],
        "sections": { "spawn": { "locked": { "spawn_max_agents": 4 }, "defaults": {} } }
    });
    let harness = with_operator_policy(Some(policy)).await;
    let mut client = harness.client().await;
    sign_in_sharing(&harness, &mut client, "new").await;
    eventually("locked", || {
        harness.core.settings()["spawn_max_agents"] == 4
    })
    .await;
    client.ok("account.sign_out", json!({})).await;
    assert!(harness.core.settings().get("organization_policy").is_none());
    client
        .ok("settings.set", json!({"spawn_max_agents": 6}))
        .await;
    harness.stop().await;
}

/// A policy that arrives while signed in switches the install to the
/// enforced mode, refuses the person's changes, and gives their mode back
/// once lifted.
#[tokio::test]
async fn an_enforced_mode_replaces_the_persons_and_is_given_back_when_lifted() {
    let harness = with_operator_policy(Some(Value::Null)).await;
    let mut client = harness.client().await;
    sign_in_sharing(&harness, &mut client, "selected").await;
    let (args, _) = &harness.probe.calls("cloud")[0];
    assert!(
        args.contains(&"--selected-sessions-only".to_string()),
        "{args:?}"
    );
    assert!(
        !args.contains(&"--withhold-uploads".to_string()),
        "{args:?}"
    );
    assert!(harness.sharing_sets().is_empty());

    harness.set_operator_policy(enforcing("all", 1));
    client
        .ok(
            "account.connect_workspace",
            json!({"workspace_id": WORKSPACE}),
        )
        .await;
    assert_eq!(harness.sharing_sets(), ["all"]);
    assert_eq!(
        harness.cached_policy()["user_settings"],
        json!({"sharing_mode": "selected"})
    );
    let status = client.ok("uploader.status", json!({})).await;
    assert_eq!(status["enforced_settings"], json!({"sharing_mode": "all"}));
    let (_, message) = client
        .error("uploader.sharing.set", json!({"mode": "selected"}))
        .await;
    assert_eq!(message, ENFORCED);
    let (_, message) = client
        .error(
            "uploader.sessions.exclude",
            json!({"session_keys": ["codex:a"]}),
        )
        .await;
    assert_eq!(message, ENFORCED);

    harness.set_operator_policy(Value::Null);
    client
        .ok(
            "account.connect_workspace",
            json!({"workspace_id": WORKSPACE}),
        )
        .await;
    assert_eq!(harness.sharing_sets(), ["all", "selected"]);
    assert_eq!(harness.cached_policy()["user_settings"], Value::Null);
    harness.stop().await;
}

/// A sign-in whose first read fails, with nothing cached, sets up with
/// uploads withheld; the person cannot resume them, and the first read
/// that succeeds does.
#[tokio::test]
async fn uploads_withheld_at_sign_in_resume_once_the_policy_is_read() {
    let harness = with_operator_policy(None).await;
    let mut client = harness.client().await;
    sign_in_sharing(&harness, &mut client, "new").await;

    let (args, _) = &harness.probe.calls("cloud")[0];
    assert!(args.contains(&"--withhold-uploads".to_string()), "{args:?}");
    assert!(
        args.contains(&"--new-sessions-only".to_string()),
        "{args:?}"
    );
    let cached = harness.cached_policy();
    assert_eq!(cached["withheld"], true);
    assert_eq!(cached["fetched_at"], Value::Null);
    let status = client.ok("uploader.status", json!({})).await;
    assert_eq!(status["uploads_withheld"], true);
    assert_eq!(status["enforced_settings"], Value::Null);
    let (_, message) = client.error("uploader.resume", json!({})).await;
    assert_eq!(message, WITHHELD);
    assert!(harness.probe.calls("resume").is_empty());

    harness.set_operator_policy(Value::Null);
    client
        .ok(
            "account.connect_workspace",
            json!({"workspace_id": WORKSPACE}),
        )
        .await;
    assert_eq!(harness.probe.calls("resume").len(), 1);
    let cached = harness.cached_policy();
    assert_eq!(cached["withheld"], Value::Null);
    assert!(cached["fetched_at"].is_i64(), "{cached}");
    let status = client.ok("uploader.status", json!({})).await;
    assert_eq!(status["uploads_withheld"], Value::Null);
    client.ok("uploader.resume", json!({})).await;
    assert_eq!(harness.probe.calls("resume").len(), 2);
    harness.stop().await;
}

/// A failed read with a policy cached from an earlier sign-in does not keep
/// uploads withheld: the cached policy applies, and setup's hold lifts.
#[tokio::test]
async fn a_failed_read_with_a_cached_policy_does_not_keep_uploads_withheld() {
    let harness = Harness::start_with(|_, setup| {
        let app_data = setup.home.join("app-data");
        std::fs::create_dir_all(&app_data).unwrap();
        std::fs::write(
            app_data.join("policy.json"),
            json!({"workspaces": {WORKSPACE: {"workspace_id": WORKSPACE, "revision": 1,
                "fetched_at": 1, "settings": {"sharing_mode": "all"}}}})
            .to_string(),
        )
        .unwrap();
        setup.env.lock().unwrap().insert(
            "RELAY_DESKTOP_OPERATOR_POLICY".into(),
            setup.home.join("missing.json").to_str().unwrap().into(),
        );
    })
    .await;
    let mut client = harness.client().await;
    sign_in_sharing(&harness, &mut client, "new").await;
    let (args, _) = &harness.probe.calls("cloud")[0];
    // Held only until the cached policy's mode is applied, then resumed.
    assert!(args.contains(&"--withhold-uploads".to_string()), "{args:?}");
    assert!(args.contains(&"--include-existing".to_string()), "{args:?}");
    assert_eq!(harness.cached_policy()["withheld"], Value::Null);
    assert_eq!(harness.probe.calls("resume").len(), 1);
    let status = client.ok("uploader.status", json!({})).await;
    assert_eq!(status["uploads_withheld"], Value::Null);
    harness.stop().await;
}

/// The order of the uploader commands the test ran, by name.
fn command_order(harness: &Harness) -> Vec<String> {
    let state = harness.probe.state.lock().unwrap();
    state
        .calls
        .iter()
        .filter_map(|(args, _)| args.first().cloned())
        .filter(|name| name == "sharing" || name == "resume")
        .collect()
}

/// Uploads withheld at sign-in, under a mode other than the one the
/// policy turns out to enforce, resume only once the enforced mode is
/// applied: resuming first would upload under the setup's mode (here every
/// existing session) until the switch replaced it.
#[tokio::test]
async fn withheld_uploads_resume_only_after_the_enforced_mode_is_applied() {
    let harness = with_operator_policy(None).await;
    let mut client = harness.client().await;
    sign_in_sharing(&harness, &mut client, "all").await;
    let (args, _) = &harness.probe.calls("cloud")[0];
    assert!(args.contains(&"--withhold-uploads".to_string()), "{args:?}");
    assert!(args.contains(&"--include-existing".to_string()), "{args:?}");
    assert!(harness.probe.calls("resume").is_empty());

    harness.set_operator_policy(enforcing("new", 2));
    client
        .ok(
            "account.connect_workspace",
            json!({"workspace_id": WORKSPACE}),
        )
        .await;
    assert_eq!(command_order(&harness), ["sharing", "resume"]);
    assert_eq!(harness.sharing_sets(), ["new"]);
    assert_eq!(harness.cached_policy()["withheld"], Value::Null);
    harness.stop().await;
}

/// Uploads withheld at sign-in under `all` stay withheld while the
/// enforced `new` fails to apply, since `all` shares more; once it applies
/// on a later refresh, they resume after it.
#[tokio::test]
async fn withheld_uploads_stay_withheld_while_the_enforced_mode_fails_to_apply() {
    let harness = with_operator_policy(None).await;
    let mut client = harness.client().await;
    sign_in_sharing(&harness, &mut client, "all").await;
    assert_eq!(harness.cached_policy()["withheld"], true);

    harness.probe.state.lock().unwrap().sharing_fails = Some("The helper failed.".into());
    harness.set_operator_policy(enforcing("new", 2));
    let workspace = json!({"workspace_id": WORKSPACE});
    client
        .ok("account.connect_workspace", workspace.clone())
        .await;
    assert_eq!(harness.sharing_sets(), ["new"]);
    assert!(harness.probe.calls("resume").is_empty());
    assert_eq!(harness.cached_policy()["withheld"], true);

    harness.probe.state.lock().unwrap().sharing_fails = None;
    client.ok("account.connect_workspace", workspace).await;
    assert_eq!(command_order(&harness), ["sharing", "sharing", "resume"]);
    assert_eq!(harness.cached_policy()["withheld"], Value::Null);
    harness.stop().await;
}

/// An install on `selected`, which a session reset keeps from switching to
/// the enforced `new` on every try, resumes its withheld uploads anyway:
/// `selected` shares no more than `new`. The refusal shows once, not on
/// every refresh.
#[tokio::test]
async fn a_narrower_mode_the_enforced_one_is_refused_over_resumes_and_warns_once() {
    let refusal = agent_relay_desktop_core::history::history_access::RESET_LIMITS_SHARING;
    let harness = with_operator_policy(None).await;
    let activity = watch_activity(&harness);
    let mut client = harness.client().await;
    sign_in_sharing(&harness, &mut client, "selected").await;
    assert_eq!(harness.cached_policy()["withheld"], true);

    harness.probe.state.lock().unwrap().sharing_fails = Some(refusal.into());
    harness.set_operator_policy(enforcing("new", 2));
    let workspace = json!({"workspace_id": WORKSPACE});
    client
        .ok("account.connect_workspace", workspace.clone())
        .await;
    assert_eq!(command_order(&harness), ["sharing", "resume"]);
    assert_eq!(harness.cached_policy()["withheld"], Value::Null);
    client.ok("account.connect_workspace", workspace).await;
    assert_eq!(harness.sharing_sets(), ["new", "new"]);
    let warned = |activity: &Arc<Mutex<Vec<String>>>| {
        activity
            .lock()
            .unwrap()
            .iter()
            .filter(|line| line.contains(refusal))
            .count()
    };
    eventually("warned", || warned(&activity) > 0).await;
    assert_eq!(warned(&activity), 1);
    harness.stop().await;
}

/// A sign-in under an enforced mode holds uploads while setup keeps an
/// install's saved mode, and resumes them only once the enforced mode
/// replaced it.
#[tokio::test]
async fn a_sign_in_under_an_enforced_mode_holds_uploads_until_it_is_applied() {
    let harness = with_operator_policy(Some(enforcing("new", 2))).await;
    // Setup keeps the saved `all` of an install made before the lock.
    harness.probe.state.lock().unwrap().keep_saved_mode = Some("all".into());
    let mut client = harness.client().await;
    sign_in_sharing(&harness, &mut client, "selected").await;
    let (args, _) = &harness.probe.calls("cloud")[0];
    assert!(
        args.contains(&"--new-sessions-only".to_string()),
        "{args:?}"
    );
    assert!(args.contains(&"--withhold-uploads".to_string()), "{args:?}");
    eventually("resumed", || !harness.probe.calls("resume").is_empty()).await;
    assert_eq!(command_order(&harness), ["sharing", "resume"]);
    assert_eq!(harness.sharing_sets(), ["new"]);
    harness.stop().await;
}

/// Writes the enrollment key to a file in the test's home, as an install
/// script would, private to this user, and returns its absolute path.
fn enrollment_key_file(harness: &Harness, key: &str) -> PathBuf {
    let path = harness.home.join("enrollment.key");
    std::fs::write(&path, format!("{key}\n")).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
    path
}

fn enrollment_sign_in(file: &std::path::Path) -> Value {
    json!({"sharing": "new", "flow": "enrollment_key", "enrollment_key_file": file})
}

fn enrollment_requests(harness: &Harness) -> Vec<Value> {
    let state = harness.cloud.state.lock().unwrap();
    state
        .requests
        .iter()
        .filter(|request| request.path == "/cloud/api/v1/auth/enrollment/token")
        .map(|request| request.body.clone())
        .collect()
}

/// The key shows up nowhere the person or a log can see it: not in status,
/// published events, the request log or any file under the core's home
/// other than the key file a refused key leaves in place.
fn assert_key_private(harness: &Harness, client: &Client, key: &str) {
    let status = serde_json::to_string(&harness.core.status()).unwrap();
    assert!(!status.contains(key), "key in status");
    let events = serde_json::to_string(&client.events).unwrap();
    assert!(!events.contains(key), "key in events");
    let log = serde_json::to_string(&agent_relay_node::relay::request_log::snapshot()).unwrap();
    assert!(!log.contains(key), "key in the request log");
    let mut pending = vec![harness.home.clone()];
    while let Some(directory) = pending.pop() {
        for entry in std::fs::read_dir(&directory)
            .into_iter()
            .flatten()
            .flatten()
        {
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
            } else if path == harness.home.join("enrollment.key") {
                continue;
            } else if let Ok(bytes) = std::fs::read(&path) {
                let text = String::from_utf8_lossy(&bytes);
                assert!(!text.contains(key), "key in {}", path.display());
            }
        }
    }
}

#[tokio::test]
async fn an_enrollment_key_signs_in_once_without_approval_and_its_file_is_deleted() {
    let harness = Harness::start().await;
    let mut client = harness.client().await;
    client
        .ok("subscribe", json!({"topics": ["sign_in", "status"]}))
        .await;
    let file = enrollment_key_file(&harness, ENROLLMENT_KEY);
    let started = client
        .ok("account.sign_in", enrollment_sign_in(&file))
        .await;
    assert!(started["user_code"].is_null());
    assert!(started["verification_url"].is_null());
    assert_eq!(started["reused_login"], false);

    eventually("signed in", || harness.account_state() == "signed_in").await;
    assert!(!file.exists(), "the spent key file is deleted");

    // One exchange naming this computer, as the device sign-in names it.
    let requests = enrollment_requests(&harness);
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0]["enrollment_key"], ENROLLMENT_KEY);
    assert_eq!(requests[0]["client_name"], "agent-relay-desktop");
    assert_eq!(requests[0]["desktop_host_name"], "Test Desk.local");

    // The rest is the device sign-in's: one install with the session, the
    // session kept renewable in the store, the workspace resolved.
    let installs = harness.probe.calls("cloud");
    assert_eq!(installs.len(), 1);
    assert_eq!(installs[0].1.as_deref(), Some("access-1"));
    let store = harness.store();
    assert_eq!(store["cloudSession"]["accessToken"], "access-1");
    assert_eq!(store["cloudSession"]["refreshToken"], "refresh-1");
    assert_eq!(store["cloud"]["accountWorkspaceID"], WORKSPACE);
    let status = client.ok("status.get", json!({})).await;
    assert_eq!(status["account"]["workspace_id"], WORKSPACE);
    assert_key_private(&harness, &client, ENROLLMENT_KEY);
    harness.stop().await;
}

/// A key minted with the organization's consent answers with the
/// workspace policy: the new computer caches it for the workspace it
/// connects to, managed, even when its first policy read fails.
#[tokio::test]
async fn a_managed_enrollment_key_seeds_the_workspace_policy() {
    let harness = Harness::start_with(|cloud, setup| {
        cloud.state.lock().unwrap().enrollment_extra = json!({
            "managed": true,
            "policy_revision": 9,
            "workspace_policy": {
                "version": 2, "revision": 9, "managed": true,
                "consent": ["accept_spawns"],
                "sections": {"spawn": {"locked": {"accept_spawns": true, "spawn_max_agents": 3}, "defaults": {}}}
            }
        });
        // No policy file: every policy read fails.
        setup.env.lock().unwrap().insert(
            "RELAY_DESKTOP_OPERATOR_POLICY".into(),
            setup.home.join("missing.json").to_str().unwrap().into(),
        );
    })
    .await;
    let mut client = harness.client().await;
    let file = enrollment_key_file(&harness, ENROLLMENT_KEY);
    client
        .ok("account.sign_in", enrollment_sign_in(&file))
        .await;
    let cached = || -> Option<Value> {
        let bytes = std::fs::read(harness.home.join("app-data/workspace-policy.json")).ok()?;
        let saved: Value = serde_json::from_slice(&bytes).ok()?;
        Some(saved["workspaces"][WORKSPACE].clone())
    };
    eventually("seeded", || cached().is_some_and(|c| c["revision"] == 9)).await;
    let cached = cached().unwrap();
    assert_eq!(cached["policy"]["managed"], true);
    assert_eq!(cached["provisional"], true);
    assert_eq!(
        cached["policy"]["sections"]["spawn"]["locked"],
        json!({"accept_spawns": true, "spawn_max_agents": 3})
    );
    // The seeded locks reach the settings from the first launch.
    eventually("applied", || {
        harness.core.settings()["spawn_max_agents"] == 3
    })
    .await;
    let settings = client.ok("settings.get", json!({})).await;
    assert_eq!(settings["organization_policy"]["managed"], true);
    assert_eq!(
        settings["organization_policy"]["locked"],
        json!(["accept_spawns", "spawn_max_agents"])
    );
    harness.stop().await;
}

/// Cloud's fleet view hears this computer's release and platform on every
/// `access/me` read and on the enrollment exchange, and the workspace policy
/// revision once one is applied: the first read, before any, carries none,
/// and a newly applied revision is read again at once rather than in 15
/// minutes.
#[tokio::test]
async fn access_me_tells_cloud_the_release_platform_and_applied_policy_revision() {
    let harness = Harness::start_with(|cloud, setup| {
        cloud.state.lock().unwrap().access_me = Some(json!({
            "workspace_policy": {
                "version": 2, "revision": 10, "managed": false, "consent": [],
                "sections": {"spawn": {"locked": {"spawn_max_agents": 4}, "defaults": {}}}
            }
        }));
        *setup.supervise_every.lock().unwrap() = Some(Duration::from_millis(100));
    })
    .await;
    let mut client = harness.client().await;
    let file = enrollment_key_file(&harness, ENROLLMENT_KEY);
    client
        .ok("account.sign_in", enrollment_sign_in(&file))
        .await;
    let reads = || -> Vec<(Option<String>, Option<String>)> {
        let state = harness.cloud.state.lock().unwrap();
        state
            .requests
            .iter()
            .filter(|r| r.path == format!("/cloud/api/v1/workspaces/{WORKSPACE}/access/me"))
            .map(|r| (r.user_agent.clone(), r.policy_revision.clone()))
            .collect()
    };
    eventually("the revision told", || {
        reads()
            .iter()
            .any(|(_, revision)| revision.as_deref() == Some("10"))
    })
    .await;
    assert_eq!(harness.core.settings()["spawn_max_agents"], 4);
    let platform = if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(windows) {
        "windows"
    } else {
        "linux"
    };
    let agent = format!(
        "AgentRelayDesktop/{} ({platform})",
        agent_relay_node::VERSION
    );
    let reads = reads();
    assert_eq!(
        reads[0].1, None,
        "nothing was applied before the first read"
    );
    // Once told, the revision is told on every read after.
    let told = reads
        .iter()
        .position(|(_, revision)| revision.as_deref() == Some("10"))
        .unwrap();
    assert!(
        reads[told..]
            .iter()
            .all(|(_, revision)| revision.as_deref() == Some("10")),
        "{reads:?}"
    );
    assert!(
        reads
            .iter()
            .all(|(ua, _)| ua.as_deref() == Some(agent.as_str())),
        "{reads:?}"
    );
    let exchange = {
        let state = harness.cloud.state.lock().unwrap();
        state
            .requests
            .iter()
            .find(|r| r.path == "/cloud/api/v1/auth/enrollment/token")
            .and_then(|r| r.user_agent.clone())
    };
    assert_eq!(exchange.as_deref(), Some(agent.as_str()));
    // Every other Cloud call keeps relay-node's own User-Agent and tells no
    // revision.
    let state = harness.cloud.state.lock().unwrap();
    let others: Vec<_> = state
        .requests
        .iter()
        .filter(|r| r.path.starts_with("/cloud/api/v1/"))
        .filter(|r| {
            !r.path.ends_with("/access/me") && r.path != "/cloud/api/v1/auth/enrollment/token"
        })
        .collect();
    assert!(!others.is_empty());
    let relay_node_agent = format!("AgentRelayDesktop/{}", agent_relay_node::VERSION);
    for request in others {
        assert_eq!(request.policy_revision, None, "{}", request.path);
        assert_eq!(
            request.user_agent.as_deref(),
            Some(relay_node_agent.as_str()),
            "{}",
            request.path
        );
    }
    drop(state);
    harness.stop().await;
}

/// Wrong, revoked and already exchanged keys all read the same: the person
/// learns only to ask for a new key. The file is kept for the admin to see.
#[tokio::test]
async fn a_refused_enrollment_key_fails_in_the_same_words_whatever_the_reason() {
    let harness = Harness::start().await;
    let mut client = harness.client().await;
    let mut seen = Vec::new();
    for (key, spent) in [("ek_live_WrongKey0002", false), (ENROLLMENT_KEY, true)] {
        harness.cloud.state.lock().unwrap().enrollment_key =
            (!spent).then(|| ENROLLMENT_KEY.to_string());
        let file = enrollment_key_file(&harness, key);
        client
            .ok("account.sign_in", enrollment_sign_in(&file))
            .await;
        eventually("refused", || harness.account_state() == "error").await;
        let account = client.ok("account.status", json!({})).await;
        assert_eq!(account["phase"], "enrollment_key_rejected");
        assert!(!account.to_string().contains("revoked"));
        seen.push(account["error"].clone());
        assert!(file.exists(), "a refused key's file is kept");
        assert_key_private(&harness, &client, key);
    }
    assert_eq!(
        seen[0],
        "This enrollment key was not accepted. Ask your administrator for a new key."
    );
    assert_eq!(seen[0], seen[1]);
    assert!(harness.probe.calls("cloud").is_empty());
    assert!(harness.store()["cloudSession"].is_null());
    harness.stop().await;
}

/// Cloud asking to slow down is waited out a few times, then the attempt
/// ends as busy with the key unspent.
#[tokio::test]
async fn an_enrollment_key_waits_out_slow_down_a_few_times() {
    let harness = Harness::start_with(|cloud, _| {
        cloud.state.lock().unwrap().enrollment_slow_downs = 2;
    })
    .await;
    let mut client = harness.client().await;
    let file = enrollment_key_file(&harness, ENROLLMENT_KEY);
    client
        .ok("account.sign_in", enrollment_sign_in(&file))
        .await;
    eventually("signed in", || harness.account_state() == "signed_in").await;
    assert_eq!(enrollment_requests(&harness).len(), 3);
    assert!(!file.exists());
    harness.stop().await;

    let harness = Harness::start_with(|cloud, _| {
        cloud.state.lock().unwrap().enrollment_slow_downs = 10;
    })
    .await;
    let mut client = harness.client().await;
    let file = enrollment_key_file(&harness, ENROLLMENT_KEY);
    client
        .ok("account.sign_in", enrollment_sign_in(&file))
        .await;
    eventually("busy", || harness.account_state() == "error").await;
    let account = client.ok("account.status", json!({})).await;
    assert_eq!(account["phase"], "enrollment_key_busy");
    assert_eq!(enrollment_requests(&harness).len(), 4);
    assert!(file.exists());
    assert_key_private(&harness, &client, ENROLLMENT_KEY);
    harness.stop().await;
}

/// A 200 spends the key even when it carries no session: the attempt fails,
/// and the key file is deleted all the same.
#[tokio::test]
async fn a_200_without_a_session_still_deletes_the_spent_key_file() {
    let harness = Harness::start_with(|cloud, _| {
        cloud.state.lock().unwrap().response_overrides.insert(
            (
                "/cloud/api/v1/auth/enrollment/token".into(),
                String::new(),
                "POST".into(),
            ),
            (200, json!({})),
        );
    })
    .await;
    let mut client = harness.client().await;
    let file = enrollment_key_file(&harness, ENROLLMENT_KEY);
    client
        .ok("account.sign_in", enrollment_sign_in(&file))
        .await;
    eventually("failed", || harness.account_state() == "error").await;
    let account = client.ok("account.status", json!({})).await;
    assert_eq!(
        account["error"],
        "Agent Relay Cloud did not return a sign-in session."
    );
    assert_eq!(enrollment_requests(&harness).len(), 1);
    assert!(!file.exists(), "the spent key file is deleted");
    assert_key_private(&harness, &client, ENROLLMENT_KEY);
    harness.stop().await;
}

const ENROLLMENT_PATH: &str = "/cloud/api/v1/auth/enrollment/token";

/// Cloud answers the exchange with `status` instead of exchanging the key.
fn enrollment_answer(cloud: &FakeCloud, status: u16, body: Value) {
    cloud.state.lock().unwrap().response_overrides.insert(
        (ENROLLMENT_PATH.into(), String::new(), "POST".into()),
        (status, body),
    );
}

/// A redirect is not followed and a server error is not retried: each is
/// one request, a failed attempt, and the key file kept for another try.
#[tokio::test]
async fn a_redirected_or_failed_exchange_is_sent_once_and_keeps_the_key_file() {
    for status in [302, 500] {
        let harness = Harness::start_with(|cloud, _| {
            enrollment_answer(cloud, status, json!({"error": "unavailable"}));
            // Followed, the redirect would ask the same path again.
            cloud.state.lock().unwrap().redirect_location =
                Some(format!("{}{ENROLLMENT_PATH}", cloud.site_url));
        })
        .await;
        let mut client = harness.client().await;
        let file = enrollment_key_file(&harness, ENROLLMENT_KEY);
        client
            .ok("account.sign_in", enrollment_sign_in(&file))
            .await;
        eventually("failed", || harness.account_state() == "error").await;
        let account = client.ok("account.status", json!({})).await;
        assert_eq!(
            account["error"], "Enrollment key sign-in did not finish. Try again.",
            "{status}"
        );
        assert_eq!(harness.cloud.requests(ENROLLMENT_PATH).len(), 1, "{status}");
        assert!(file.exists(), "{status}: the unspent key file is kept");
        assert!(harness.store()["cloudSession"].is_null());
        assert_key_private(&harness, &client, ENROLLMENT_KEY);
        harness.stop().await;
    }
}

/// An exchange whose connection closes before any answer may have spent the
/// key: the attempt says so, and the file is kept since nothing says it was.
#[tokio::test]
async fn an_exchange_cut_off_before_its_answer_says_the_key_may_be_used() {
    let harness = Harness::start_with(|cloud, _| {
        cloud.state.lock().unwrap().enrollment_cut_short = CutShort::HangUp;
    })
    .await;
    let mut client = harness.client().await;
    let file = enrollment_key_file(&harness, ENROLLMENT_KEY);
    client
        .ok("account.sign_in", enrollment_sign_in(&file))
        .await;
    eventually("failed", || harness.account_state() == "error").await;
    let account = client.ok("account.status", json!({})).await;
    assert_eq!(
        account["error"],
        "Agent Relay Cloud did not answer, so the enrollment key may have been used. Try again; \
         if the key is not accepted, ask your administrator for a new key."
    );
    assert_eq!(harness.cloud.requests(ENROLLMENT_PATH).len(), 1);
    assert!(file.exists());
    assert_key_private(&harness, &client, ENROLLMENT_KEY);
    harness.stop().await;
}

/// A 200 whose body stops short still spent the key: its file is deleted.
#[tokio::test]
async fn a_200_whose_body_is_cut_short_still_deletes_the_spent_key_file() {
    let harness = Harness::start_with(|cloud, _| {
        cloud.state.lock().unwrap().enrollment_cut_short = CutShort::Truncated;
    })
    .await;
    let mut client = harness.client().await;
    let file = enrollment_key_file(&harness, ENROLLMENT_KEY);
    client
        .ok("account.sign_in", enrollment_sign_in(&file))
        .await;
    eventually("failed", || harness.account_state() == "error").await;
    let account = client.ok("account.status", json!({})).await;
    assert_eq!(
        account["error"],
        "Agent Relay Cloud did not return a sign-in session."
    );
    assert_eq!(harness.cloud.requests(ENROLLMENT_PATH).len(), 1);
    assert!(!file.exists(), "the spent key file is deleted");
    assert_key_private(&harness, &client, ENROLLMENT_KEY);
    harness.stop().await;
}

/// Cancelling while the exchange is in flight does not stop a request
/// already sent: once Cloud spends the key, its file is deleted all the
/// same, and the cancelled attempt keeps no session.
#[tokio::test]
async fn a_key_spent_after_the_sign_in_was_cancelled_still_has_its_file_deleted() {
    let gate = Arc::new(tokio::sync::Notify::new());
    let held = gate.clone();
    let harness = Harness::start_with(move |cloud, _| {
        cloud
            .state
            .lock()
            .unwrap()
            .response_gates
            .insert(ENROLLMENT_PATH.into(), held);
    })
    .await;
    let mut client = harness.client().await;
    let file = enrollment_key_file(&harness, ENROLLMENT_KEY);
    client
        .ok("account.sign_in", enrollment_sign_in(&file))
        .await;
    eventually("exchange sent", || {
        !harness.cloud.requests(ENROLLMENT_PATH).is_empty()
    })
    .await;
    client.ok("account.sign_in.cancel", json!({})).await;
    eventually("cancelled", || harness.account_state() == "signed_out").await;
    assert!(file.exists(), "not answered yet");
    gate.notify_one();
    eventually("spent key file deleted", || !file.exists()).await;
    assert_eq!(harness.cloud.requests(ENROLLMENT_PATH).len(), 1);
    assert_eq!(harness.account_state(), "signed_out");
    assert!(harness.store()["cloudSession"].is_null());
    assert!(harness.probe.calls("cloud").is_empty());
    harness.stop().await;
}

/// Headless, nobody answers a workspace picker: an account with several
/// workspaces signs in to its current one, as a device sign-in does.
#[tokio::test]
async fn an_enrollment_key_keeps_the_current_workspace_of_several() {
    let harness = Harness::start_with(|cloud, _| {
        let mut state = cloud.state.lock().unwrap();
        state.whoami_workspace_count = 2;
        state.desktop_workspaces = Some(json!([
            {"id":"11111111-1111-4111-8111-111111111111", "name":"Other", "organization_name":null},
            {"id": WORKSPACE, "name":"Acme", "organization_name":"Company"}
        ]));
    })
    .await;
    let mut client = harness.client().await;
    let file = enrollment_key_file(&harness, ENROLLMENT_KEY);
    client
        .ok("account.sign_in", enrollment_sign_in(&file))
        .await;
    eventually("signed in", || {
        assert_ne!(
            harness.account.status().phase.as_deref(),
            Some("selecting_workspace")
        );
        harness.account_state() == "signed_in"
    })
    .await;
    let status = client.ok("status.get", json!({})).await;
    assert_eq!(status["account"]["workspace_id"], WORKSPACE);
    assert!(harness
        .cloud
        .requests("/cloud/api/v1/auth/desktop/workspaces")
        .is_empty());
    assert!(!file.exists());
    harness.stop().await;
}

/// A computer that stays connected but whose kept session Cloud refused
/// renews by device approval: an enrollment key is refused before it is
/// read or sent, and its file is left alone.
#[tokio::test]
async fn renewing_a_refused_session_does_not_take_an_enrollment_key() {
    let harness = Harness::start_with(|_, setup| {
        setup.probe.state.lock().unwrap().installs = vec![];
    })
    .await;
    let mut client = harness.client().await;
    client
        .ok(
            "account.sign_in",
            json!({"sharing": "new", "flow": "device"}),
        )
        .await;
    eventually("signed in", || harness.account_state() == "signed_in").await;
    harness.cloud.state.lock().unwrap().members_refused = true;
    let (kind, _) = client.error("people.list", json!({})).await;
    assert_eq!(kind, "not_signed_in");
    let file = enrollment_key_file(&harness, ENROLLMENT_KEY);
    let (kind, message) = client
        .error("account.sign_in", enrollment_sign_in(&file))
        .await;
    assert_eq!(kind, "refused");
    assert_eq!(
        message,
        "This computer is already signed in. Sign in again with device approval."
    );
    assert!(harness.cloud.requests(ENROLLMENT_PATH).is_empty());
    assert!(file.exists());
    // Device approval still renews it.
    let started = client
        .ok(
            "account.sign_in",
            json!({"sharing": "new", "flow": "device"}),
        )
        .await;
    assert_eq!(started["phase"], "waiting_for_device_approval");
    harness.stop().await;
}

/// A site from before enrollment keys answers 404: the attempt says so, the
/// key stays unspent, and device approval still signs in.
#[tokio::test]
async fn a_site_without_enrollment_keys_leaves_device_approval_to_sign_in() {
    let harness = Harness::start_with(|cloud, _| {
        cloud.state.lock().unwrap().response_overrides.insert(
            (
                "/cloud/api/v1/auth/enrollment/token".into(),
                String::new(),
                "POST".into(),
            ),
            (404, json!({"error": "not_found"})),
        );
    })
    .await;
    let mut client = harness.client().await;
    let file = enrollment_key_file(&harness, ENROLLMENT_KEY);
    client
        .ok("account.sign_in", enrollment_sign_in(&file))
        .await;
    eventually("unsupported", || harness.account_state() == "error").await;
    let account = client.ok("account.status", json!({})).await;
    assert_eq!(account["phase"], "enrollment_key_unsupported");
    assert_eq!(
        account["error"],
        "This Agent Relay site does not accept enrollment keys. Sign in with device approval instead."
    );
    assert!(file.exists());

    let started = client
        .ok(
            "account.sign_in",
            json!({"sharing": "new", "flow": "device"}),
        )
        .await;
    assert_eq!(started["user_code"], "ABCD-EFGH");
    eventually("signed in", || harness.account_state() == "signed_in").await;
    assert_key_private(&harness, &client, ENROLLMENT_KEY);
    harness.stop().await;
}

/// The key file goes with the enrollment-key flow and no other, and a file
/// that does not hold a key is refused without quoting it.
#[tokio::test]
async fn an_enrollment_key_sign_in_needs_its_file_and_nothing_else_takes_one() {
    let harness = Harness::start().await;
    let mut client = harness.client().await;
    let (kind, _) = client
        .error(
            "account.sign_in",
            json!({"sharing": "new", "flow": "enrollment_key"}),
        )
        .await;
    assert_eq!(kind, "invalid_params");
    let file = enrollment_key_file(&harness, ENROLLMENT_KEY);
    let (kind, _) = client
        .error(
            "account.sign_in",
            json!({"sharing": "new", "flow": "device", "enrollment_key_file": file}),
        )
        .await;
    assert_eq!(kind, "invalid_params");
    let (kind, _) = client
        .error(
            "account.sign_in",
            json!({"sharing": "new", "flow": "enrollment_key", "enrollment_key_file": "enrollment.key"}),
        )
        .await;
    assert_eq!(kind, "invalid_params");
    std::fs::write(&file, "two words SECRET_NOT_A_KEY\n").unwrap();
    let (kind, message) = client
        .error("account.sign_in", enrollment_sign_in(&file))
        .await;
    assert_eq!(kind, "invalid_params");
    assert!(!message.contains("SECRET_NOT_A_KEY"));
    assert!(enrollment_requests(&harness).is_empty());
    assert!(file.exists());
    // A refused request leaves the computer free to sign in another way.
    client
        .ok(
            "account.sign_in",
            json!({"sharing": "new", "flow": "device"}),
        )
        .await;
    eventually("signed in", || harness.account_state() == "signed_in").await;
    assert_key_private(&harness, &client, ENROLLMENT_KEY);
    harness.stop().await;
}

/// The enrollment-key flow is spelled as the RPC takes it.
#[test]
fn the_enrollment_key_flow_is_named_on_the_wire() {
    assert_eq!(
        serde_json::to_value(Flow::EnrollmentKey).unwrap(),
        "enrollment_key"
    );
}

/// The route a gate-only computer mints its relay-node token on.
fn self_tokens_path() -> String {
    format!("/cloud/api/v1/workspaces/{WORKSPACE}/relay-node/self-tokens")
}

/// A harness whose workspace is gate-only.
async fn gate_only(prepare: impl FnOnce(&FakeCloud)) -> Harness {
    Harness::start_with(|cloud, _| {
        cloud.state.lock().unwrap().relaygate_url = Some("https://gate.example.test".into());
        prepare(cloud);
    })
    .await
}

/// The activity lines the core publishes from now on.
fn watch_activity(harness: &Harness) -> Arc<Mutex<Vec<String>>> {
    let lines = Arc::new(Mutex::new(Vec::new()));
    let mut events = harness.core.hub.subscribe();
    let kept = lines.clone();
    tokio::spawn(async move {
        while let Ok(event) = events.recv().await {
            if let Some(message) = event.data["message"].as_str() {
                kept.lock().unwrap().push(message.to_owned());
            }
        }
    });
    lines
}

async fn sign_in(harness: &Harness) {
    let mut client = harness.client().await;
    client
        .ok(
            "account.sign_in",
            json!({"sharing": "new", "flow": "device"}),
        )
        .await;
    eventually("signed in", || harness.account_state() == "signed_in").await;
}

#[tokio::test]
async fn a_gate_only_sign_in_mints_the_relay_node_token_into_the_keychain() {
    let harness = gate_only(|_| {}).await;
    let entry = node_token::entry(&harness.cloud.site_url, WORKSPACE);
    sign_in(&harness).await;
    eventually("token kept", || harness.keychain.kept(&entry).is_some()).await;
    let kept = harness.keychain.kept(&entry).unwrap();
    assert_eq!(kept.id, "tok_1");
    assert_eq!(kept.token.expose(), "sh_wk_minted1");
    let node = format!("{}-desktop", harness.core.machine_prefix);
    assert_eq!(kept.node_name, node);
    let mints = harness.cloud.requests(&self_tokens_path());
    assert_eq!(mints.len(), 1);
    assert_eq!(mints[0].body["nodeName"], node.as_str());
    assert_eq!(mints[0].bearer.as_deref(), Some("access-1"));
    // The token is in the keychain only.
    let store = std::fs::read_to_string(harness.home.join("app-data/injectable-agents.json"))
        .unwrap_or_default();
    assert!(!store.contains("sh_wk_"));
    // A kept token is supplied again, not minted again.
    harness.account.ensure_relay_node_token().await;
    assert_eq!(harness.cloud.requests(&self_tokens_path()).len(), 1);

    let mut client = harness.client().await;
    client.ok("account.sign_out", json!({})).await;
    assert!(harness.keychain.kept(&entry).is_none());
    let revoke = format!("{}/tok_1", self_tokens_path());
    let session_revoke = "/cloud/api/v1/auth/token/revoke";
    eventually("token and session revoked", || {
        deleted(&harness, "tok_1") && !harness.cloud.requests(session_revoke).is_empty()
    })
    .await;
    assert!(harness.cloud.state.lock().unwrap().self_tokens.is_empty());
    // With the session's bearer, before the session is revoked.
    let requests = harness.cloud.state.lock().unwrap().requests.clone();
    let at = |wanted: &dyn Fn(&support::fake_cloud::Recorded) -> bool| {
        requests.iter().position(wanted).unwrap()
    };
    let delete = at(&|r| r.path == revoke && r.method == "DELETE");
    assert_eq!(requests[delete].bearer.as_deref(), Some("access-1"));
    assert!(delete < at(&|r| r.path == session_revoke));
    harness.stop().await;
}

/// Whether Control was asked to delete the self-token `id`.
fn deleted(harness: &Harness, id: &str) -> bool {
    harness
        .cloud
        .requests(&format!("{}/{id}", self_tokens_path()))
        .iter()
        .any(|r| r.method == "DELETE")
}

/// Runs the mint once no other is running, and waits for it.
async fn mint_now(harness: &Harness) {
    eventually("the mint idle", || {
        !harness.account.relay_node_mint_running()
    })
    .await;
    harness.account.ensure_relay_node_token().await;
}

/// The token the node is handed, or why there is none.
fn held(harness: &Harness) -> Result<String, Option<String>> {
    harness
        .account
        .relay_node_credential()
        .map(|c| c.token.expose().to_string())
}

#[tokio::test]
async fn no_relay_node_token_is_minted_without_a_gate() {
    let harness = Harness::start().await;
    sign_in(&harness).await;
    harness.account.ensure_relay_node_token().await;
    assert!(harness.cloud.requests(&self_tokens_path()).is_empty());
    assert!(harness.keychain.entries.lock().unwrap().is_empty());
    // Signing out does not wait on a keychain it never used.
    let mut client = harness.client().await;
    client.ok("account.sign_out", json!({})).await;
    assert_eq!(harness.keychain.calls(), Vec::<&str>::new());
    harness.stop().await;
}

#[tokio::test]
async fn a_refused_mint_says_why_spawning_is_unavailable_and_sign_in_holds() {
    for (status, code, why) in [
        (
            403,
            "self_mint_disabled",
            "does not allow this computer to mint",
        ),
        (
            403,
            "desktop_session_required",
            "only for a desktop sign-in",
        ),
        (409, "node_name_taken", "already holds the relay-node token"),
        (409, "too_many_tokens", "the most relay-node tokens"),
        (400, "invalid_request", "refused this computer's node name"),
        (404, "not_found", "does not offer relay-node tokens"),
    ] {
        let harness = gate_only(|cloud| {
            cloud
                .state
                .lock()
                .unwrap()
                .self_token_refusals
                .push_back((status, json!({"error": {"code": code}})));
        })
        .await;
        let activity = watch_activity(&harness);
        sign_in(&harness).await;
        let said = |line: &String| {
            line.starts_with("Spawning is unavailable on this computer: ")
                && line.contains(&format!("({code})"))
        };
        eventually(code, || activity.lock().unwrap().iter().any(said)).await;
        let line = activity
            .lock()
            .unwrap()
            .iter()
            .find(|l| said(l))
            .cloned()
            .unwrap();
        assert!(line.contains(why), "{line}");
        if code == "self_mint_disabled" {
            assert_eq!(
                line,
                "Spawning is unavailable on this computer: Agent Relay's Control does not allow \
                 this computer to mint its own relay-node token (self_mint_disabled)."
            );
        }
        assert_eq!(harness.account_state(), "signed_in");
        // The node is told why, without the words the core puts before it.
        let reason = line
            .strip_prefix("Spawning is unavailable on this computer: ")
            .unwrap()
            .to_string();
        assert_eq!(harness.account.relay_node_credential(), Err(Some(reason)));
        // A refusal is not asked again in this session.
        harness.account.ensure_relay_node_token().await;
        assert_eq!(
            harness.cloud.requests(&self_tokens_path()).len(),
            1,
            "{code}"
        );
        assert!(harness.keychain.entries.lock().unwrap().is_empty());
        harness.stop().await;
    }
}

#[tokio::test]
async fn a_rate_limited_mint_waits_retry_after_then_mints() {
    let harness = gate_only(|cloud| {
        let mut state = cloud.state.lock().unwrap();
        state.retry_after = Some("1".into());
        state
            .self_token_refusals
            .push_back((429, json!({"error": {"code": "rate_limited"}})));
    })
    .await;
    let entry = node_token::entry(&harness.cloud.site_url, WORKSPACE);
    sign_in(&harness).await;
    eventually("token kept", || harness.keychain.kept(&entry).is_some()).await;
    let mints = harness.cloud.requests(&self_tokens_path());
    assert_eq!(mints.len(), 2);
    assert!(mints[1].at.duration_since(mints[0].at) >= Duration::from_secs(1));
    assert_eq!(harness.account_state(), "signed_in");
    harness.stop().await;
}

#[tokio::test]
async fn without_a_keychain_nothing_is_minted_and_spawning_says_why() {
    let harness = gate_only(|_| {}).await;
    *harness.keychain.unavailable.lock().unwrap() =
        Some("This computer has no Secret Service keychain (secret-tool is not installed).".into());
    let activity = watch_activity(&harness);
    sign_in(&harness).await;
    eventually("keychain warning", || {
        activity
            .lock()
            .unwrap()
            .iter()
            .any(|l| l.contains("cannot be kept in the keychain"))
    })
    .await;
    harness.account.ensure_relay_node_token().await;
    assert!(harness.cloud.requests(&self_tokens_path()).is_empty());
    assert_eq!(harness.account_state(), "signed_in");
    harness.stop().await;
}

/// The spawn node's status as the core publishes it: Control refused its
/// relay-node credential, or it is back without a refusal.
fn spawn_status(harness: &Harness, refused: bool) {
    use agent_relay_node::relay::state::{SpawnState, SpawnStatus};
    harness.core.hub.update(|status| {
        status.spawn = Some(SpawnStatus {
            state: if refused {
                SpawnState::Off
            } else {
                SpawnState::Connecting
            },
            error: refused.then(|| "Control refused the credential.".to_string()),
            credential_refused: refused.then_some(true),
            ..Default::default()
        })
    });
}

#[tokio::test]
async fn the_node_is_handed_the_minted_relay_node_token_from_memory() {
    let harness = gate_only(|_| {}).await;
    // Nothing loaded or minted yet.
    assert_eq!(harness.account.relay_node_credential(), Err(None));
    sign_in(&harness).await;
    eventually("credential held", || {
        harness.account.relay_node_credential().is_ok()
    })
    .await;
    let credential = harness.account.relay_node_credential().unwrap();
    assert_eq!(credential.control_url, harness.cloud.site_url);
    assert_eq!(
        credential.node_name,
        format!("{}-desktop", harness.core.machine_prefix)
    );
    assert_eq!(credential.token.expose(), "sh_wk_minted1");
    // Answered from memory: the keychain is not asked.
    *harness.keychain.unavailable.lock().unwrap() = Some("The keychain is locked.".into());
    assert_eq!(harness.account.relay_node_credential(), Ok(credential));
    *harness.keychain.unavailable.lock().unwrap() = None;

    let mut client = harness.client().await;
    client.ok("account.sign_out", json!({})).await;
    assert_eq!(harness.account.relay_node_credential(), Err(None));
    harness.stop().await;
}

#[tokio::test]
async fn a_kept_relay_node_token_is_handed_over_without_a_mint() {
    let harness = gate_only(|_| {}).await;
    let entry = node_token::entry(&harness.cloud.site_url, WORKSPACE);
    harness.keychain.keep(
        &entry,
        &node_token::Kept {
            id: "tok_kept".into(),
            node_name: "desk-bound".into(),
            expires_at: Some("2099-01-01T00:00:00Z".into()),
            token: Secret::new("sh_wk_kept1"),
        },
    );
    sign_in(&harness).await;
    eventually("credential held", || {
        harness.account.relay_node_credential().is_ok()
    })
    .await;
    let credential = harness.account.relay_node_credential().unwrap();
    assert_eq!(credential.node_name, "desk-bound");
    assert_eq!(credential.token.expose(), "sh_wk_kept1");
    assert!(harness.cloud.requests(&self_tokens_path()).is_empty());
    harness.stop().await;
}

#[tokio::test]
async fn a_workspace_with_a_relay_key_hands_the_node_no_relay_node_token() {
    let harness = Harness::start().await;
    sign_in(&harness).await;
    harness.account.ensure_relay_node_token().await;
    assert_eq!(harness.account.relay_node_credential(), Err(None));
    harness.stop().await;
}

#[tokio::test]
async fn a_refused_relay_node_token_is_replaced_once_then_spawning_is_unavailable() {
    let harness = gate_only(|_| {}).await;
    let activity = watch_activity(&harness);
    let entry = node_token::entry(&harness.cloud.site_url, WORKSPACE);
    sign_in(&harness).await;
    eventually("first token", || {
        held(&harness) == Ok("sh_wk_minted1".into())
    })
    .await;

    // Control refuses it on the node's bridge: forgotten, and another minted.
    spawn_status(&harness, true);
    eventually("second token", || {
        held(&harness) == Ok("sh_wk_minted2".into())
    })
    .await;
    eventually("first revoked", || deleted(&harness, "tok_1")).await;
    assert_eq!(harness.keychain.kept(&entry).unwrap().id, "tok_2");
    assert_eq!(harness.cloud.requests(&self_tokens_path()).len(), 2);

    // The node starts again with it, and Control refuses that one too.
    spawn_status(&harness, false);
    spawn_status(&harness, true);
    let reason = "Agent Relay's Control refused this computer's new relay-node token too; sign \
                  out and sign in again to try once more (credential_refused).";
    eventually("unavailable", || held(&harness) == Err(Some(reason.into()))).await;
    eventually("second revoked", || deleted(&harness, "tok_2")).await;
    assert!(harness.keychain.kept(&entry).is_none());
    let warning = format!("Spawning is unavailable on this computer: {reason}");
    assert!(activity.lock().unwrap().contains(&warning));
    // Nothing is minted again until the next sign-in.
    spawn_status(&harness, false);
    spawn_status(&harness, true);
    harness.account.ensure_relay_node_token().await;
    assert_eq!(harness.cloud.requests(&self_tokens_path()).len(), 2);
    assert_eq!(held(&harness), Err(Some(reason.into())));
    // No token reached the activity log.
    assert!(!activity
        .lock()
        .unwrap()
        .iter()
        .any(|l| l.contains("sh_wk_")));
    harness.stop().await;
}

/// The spawn node is live on Control's bridge.
fn spawn_live(harness: &Harness) {
    use agent_relay_node::relay::state::{SpawnState, SpawnStatus};
    harness.core.hub.update(|status| {
        status.spawn = Some(SpawnStatus {
            state: SpawnState::Live,
            ..Default::default()
        })
    });
}

/// Another gate-only workspace the account can move to.
const OTHER_WORKSPACE: &str = "6f9619ff-8b86-4011-b42d-00c04fc964ff";

/// The account's workspace becomes `workspace` (as a workspace adoption
/// leaves it), gate-only or not.
fn move_account_to(harness: &Harness, workspace: &str, gate: bool) {
    harness
        .core
        .store
        .update(|s| {
            let cloud = s.cloud.as_mut().unwrap();
            cloud.account_workspace_id = Some(workspace.into());
            cloud.gate_url = gate.then(|| "https://gate.example.test".into());
        })
        .unwrap();
}

#[tokio::test]
async fn a_live_node_resets_the_count_of_refusals_in_a_row() {
    let harness = gate_only(|_| {}).await;
    let activity = watch_activity(&harness);
    sign_in(&harness).await;
    eventually("first token", || {
        held(&harness) == Ok("sh_wk_minted1".into())
    })
    .await;
    spawn_status(&harness, true);
    eventually("second token", || {
        held(&harness) == Ok("sh_wk_minted2".into())
    })
    .await;
    // The node was live with it before Control refused it: a first refusal
    // again, so another is minted.
    spawn_live(&harness);
    spawn_status(&harness, true);
    eventually("third token", || {
        held(&harness) == Ok("sh_wk_minted3".into())
    })
    .await;
    assert_eq!(harness.cloud.requests(&self_tokens_path()).len(), 3);
    eventually("second revoked", || deleted(&harness, "tok_2")).await;
    assert!(!activity
        .lock()
        .unwrap()
        .iter()
        .any(|l| l.contains("(credential_refused)")));
    harness.stop().await;
}

#[tokio::test]
async fn a_token_minted_but_not_kept_is_deleted_at_control() {
    let harness = gate_only(|_| {}).await;
    *harness.keychain.write_fails.lock().unwrap() =
        Some("The keychain could not be written (OSStatus -25308).".into());
    let activity = watch_activity(&harness);
    sign_in(&harness).await;
    let said = |l: &String| {
        l.contains("cannot be kept in the keychain") && l.contains("(OSStatus -25308)")
    };
    eventually("keychain warning", || {
        activity.lock().unwrap().iter().any(said)
    })
    .await;
    assert!(deleted(&harness, "tok_1"));
    let requests = harness.cloud.state.lock().unwrap().requests.clone();
    let mint = requests
        .iter()
        .position(|r| r.path == self_tokens_path() && r.method == "POST")
        .unwrap();
    let delete = requests
        .iter()
        .position(|r| r.path == format!("{}/tok_1", self_tokens_path()))
        .unwrap();
    assert!(mint < delete);
    assert!(harness.cloud.state.lock().unwrap().self_tokens.is_empty());
    assert!(matches!(held(&harness), Err(Some(_))));
    // The keychain takes writes again: the next try mints and keeps a new
    // token, and the warning is not said again.
    *harness.keychain.write_fails.lock().unwrap() = None;
    harness.account.relay_node_mint_retry_now().await;
    mint_now(&harness).await;
    assert_eq!(held(&harness), Ok("sh_wk_minted2".into()));
    let entry = node_token::entry(&harness.cloud.site_url, WORKSPACE);
    assert_eq!(harness.keychain.kept(&entry).unwrap().id, "tok_2");
    assert_eq!(
        activity.lock().unwrap().iter().filter(|l| said(l)).count(),
        1
    );
    assert!(!activity
        .lock()
        .unwrap()
        .iter()
        .any(|l| l.contains("sh_wk_")));
    harness.stop().await;
}

#[tokio::test]
async fn an_unreachable_control_is_not_asked_again_before_the_backoff_passes() {
    let harness = gate_only(|cloud| {
        cloud
            .state
            .lock()
            .unwrap()
            .self_token_refusals
            .push_back((503, json!({"error": {"code": "unavailable"}})));
    })
    .await;
    sign_in(&harness).await;
    eventually("one mint", || {
        harness.cloud.requests(&self_tokens_path()).len() == 1
    })
    .await;
    // Ten seconds before the next: supervision and a direct call wait.
    for _ in 0..3 {
        mint_now(&harness).await;
    }
    assert_eq!(harness.cloud.requests(&self_tokens_path()).len(), 1);
    assert_eq!(held(&harness), Err(None));
    assert_eq!(harness.account_state(), "signed_in");
    harness.stop().await;
}

#[tokio::test]
async fn a_retry_after_over_a_minute_is_left_to_supervision_not_waited_in_place() {
    let harness = gate_only(|cloud| {
        let mut state = cloud.state.lock().unwrap();
        state.retry_after = Some("120".into());
        state
            .self_token_refusals
            .push_back((429, json!({"error": {"code": "rate_limited"}})));
    })
    .await;
    sign_in(&harness).await;
    eventually("one mint", || {
        harness.cloud.requests(&self_tokens_path()).len() == 1
    })
    .await;
    // The mint returned at once: it holds nothing for two minutes.
    eventually("the mint idle", || {
        !harness.account.relay_node_mint_running()
    })
    .await;
    mint_now(&harness).await;
    assert_eq!(harness.cloud.requests(&self_tokens_path()).len(), 1);
    assert_eq!(held(&harness), Err(None));
    harness.stop().await;
}

#[tokio::test]
async fn an_expired_kept_relay_node_token_is_minted_again() {
    let harness = gate_only(|_| {}).await;
    let entry = node_token::entry(&harness.cloud.site_url, WORKSPACE);
    harness.keychain.keep(
        &entry,
        &node_token::Kept {
            id: "tok_old".into(),
            node_name: "desk-bound".into(),
            expires_at: Some("2020-01-01T00:00:00Z".into()),
            token: Secret::new("sh_wk_expired1"),
        },
    );
    sign_in(&harness).await;
    eventually("token minted", || {
        held(&harness) == Ok("sh_wk_minted1".into())
    })
    .await;
    assert_eq!(harness.cloud.requests(&self_tokens_path()).len(), 1);
    assert_eq!(harness.keychain.kept(&entry).unwrap().id, "tok_1");
    harness.stop().await;
}

#[tokio::test]
async fn a_refused_session_is_renewed_once_and_the_mint_tried_again() {
    let harness = gate_only(|cloud| {
        cloud
            .state
            .lock()
            .unwrap()
            .self_token_refusals
            .push_back((401, json!({"error": "unauthorized"})));
    })
    .await;
    sign_in(&harness).await;
    eventually("token minted", || {
        held(&harness) == Ok("sh_wk_minted1".into())
    })
    .await;
    let mints = harness.cloud.requests(&self_tokens_path());
    assert_eq!(mints.len(), 2);
    assert_eq!(mints[0].bearer.as_deref(), Some("access-1"));
    let renewed = mints[1].bearer.clone().unwrap();
    assert_ne!(renewed, "access-1");
    assert!(!harness
        .cloud
        .requests("/cloud/api/v1/auth/token/refresh")
        .is_empty());
    harness.stop().await;
}

#[tokio::test]
async fn a_sign_out_while_the_token_is_kept_revokes_it_and_the_next_sign_in_mints_anew() {
    let harness = gate_only(|_| {}).await;
    let entry = node_token::entry(&harness.cloud.site_url, WORKSPACE);
    let (release, paused) = std::sync::mpsc::channel();
    *harness.keychain.write_paused.lock().unwrap() = Some(paused);
    sign_in(&harness).await;
    eventually("keeping the token", || {
        harness.keychain.calls().contains(&"write")
    })
    .await;
    // Sign-out waits for the mint in flight, so the token it keeps is
    // revoked with the rest rather than left live.
    let mut client = harness.client().await;
    let sign_out = tokio::spawn(async move {
        client.ok("account.sign_out", json!({})).await;
    });
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!sign_out.is_finished());
    assert!(!deleted(&harness, "tok_1"));
    release.send(()).unwrap();
    tokio::time::timeout(Duration::from_secs(20), sign_out)
        .await
        .unwrap()
        .unwrap();
    assert!(deleted(&harness, "tok_1"));
    assert!(harness.cloud.state.lock().unwrap().self_tokens.is_empty());
    assert!(harness.keychain.kept(&entry).is_none());
    assert_eq!(held(&harness), Err(None));
    // With the session's bearer, before the session is revoked.
    let session_revoke = "/cloud/api/v1/auth/token/revoke";
    eventually("session revoked", || {
        !harness.cloud.requests(session_revoke).is_empty()
    })
    .await;
    let requests = harness.cloud.state.lock().unwrap().requests.clone();
    let revoke = format!("{}/tok_1", self_tokens_path());
    let at = |wanted: &dyn Fn(&support::fake_cloud::Recorded) -> bool| {
        requests.iter().position(wanted).unwrap()
    };
    let delete = at(&|r| r.path == revoke && r.method == "DELETE");
    assert_eq!(requests[delete].bearer.as_deref(), Some("access-1"));
    assert!(delete < at(&|r| r.path == session_revoke));
    // The next sign-in finds no token to reuse.
    sign_in(&harness).await;
    eventually("new token", || held(&harness) == Ok("sh_wk_minted2".into())).await;
    assert_eq!(harness.keychain.kept(&entry).unwrap().id, "tok_2");
    harness.stop().await;
}

#[tokio::test]
async fn a_sign_out_cuts_a_retry_after_the_mint_waits_out_in_place_short() {
    let harness = gate_only(|cloud| {
        let mut state = cloud.state.lock().unwrap();
        state.retry_after = Some("50".into());
        for _ in 0..2 {
            state
                .self_token_refusals
                .push_back((429, json!({"error": {"code": "rate_limited"}})));
        }
    })
    .await;
    sign_in(&harness).await;
    eventually("one mint", || {
        harness.cloud.requests(&self_tokens_path()).len() == 1
    })
    .await;
    assert!(harness.account.relay_node_mint_running());
    let mut client = harness.client().await;
    tokio::time::timeout(
        Duration::from_secs(15),
        client.ok("account.sign_out", json!({})),
    )
    .await
    .expect("sign-out waited out the Retry-After");
    assert_eq!(harness.cloud.requests(&self_tokens_path()).len(), 1);
    assert_eq!(harness.cloud.state.lock().unwrap().self_tokens_minted, 0);
    harness.stop().await;
}

/// Makes the saved session's access token stale, here and at Control.
fn stale_session(harness: &Harness) {
    harness.cloud.expire_access();
    let mut store = harness.store();
    store["cloudSession"]["accessTokenExpiresAt"] = json!("2000-01-01T00:00:00Z");
    std::fs::write(
        harness.home.join("app-data/injectable-agents.json"),
        store.to_string(),
    )
    .unwrap();
}

#[tokio::test]
async fn a_sign_out_renews_a_stale_session_before_revoking_the_relay_node_token() {
    let harness = gate_only(|_| {}).await;
    let entry = node_token::entry(&harness.cloud.site_url, WORKSPACE);
    sign_in(&harness).await;
    eventually("token kept", || harness.keychain.kept(&entry).is_some()).await;
    mint_now(&harness).await;
    stale_session(&harness);
    let mut client = harness.client().await;
    client.ok("account.sign_out", json!({})).await;
    assert!(!harness
        .cloud
        .requests("/cloud/api/v1/auth/token/refresh")
        .is_empty());
    let deletes = harness
        .cloud
        .requests(&format!("{}/tok_1", self_tokens_path()));
    assert_eq!(deletes.len(), 1);
    assert_ne!(deletes[0].bearer.as_deref(), Some("access-1"));
    assert!(harness.cloud.state.lock().unwrap().self_tokens.is_empty());
    assert!(harness.keychain.kept(&entry).is_none());
    harness.stop().await;
}

#[tokio::test]
async fn a_relay_node_token_control_did_not_revoke_stays_in_the_keychain() {
    let harness = gate_only(|_| {}).await;
    let entry = node_token::entry(&harness.cloud.site_url, WORKSPACE);
    sign_in(&harness).await;
    eventually("token kept", || harness.keychain.kept(&entry).is_some()).await;
    mint_now(&harness).await;
    // The session cannot be renewed: no DELETE goes out with a bearer
    // Control would refuse. The secret leaves the keychain anyway, and only
    // the token's id stays, as a pending revoke.
    stale_session(&harness);
    harness.cloud.state.lock().unwrap().refresh_status = Some(503);
    let mut client = harness.client().await;
    client.ok("account.sign_out", json!({})).await;
    assert!(!deleted(&harness, "tok_1"));
    assert!(harness.keychain.kept(&entry).is_none());
    assert!(!harness.keychain.holds_secret(&entry));
    assert_eq!(harness.keychain.pending(&entry), ["tok_1"]);
    assert_eq!(harness.account_state(), "signed_out");
    assert_eq!(held(&harness), Err(None));
    // The next sign-in deletes it with its own bearer before minting anew.
    harness.cloud.state.lock().unwrap().refresh_status = None;
    sign_in(&harness).await;
    eventually("new token", || held(&harness) == Ok("sh_wk_minted2".into())).await;
    let requests = harness.cloud.state.lock().unwrap().requests.clone();
    let delete = requests
        .iter()
        .position(|r| r.method == "DELETE" && r.path == format!("{}/tok_1", self_tokens_path()))
        .expect("pending tok_1 deleted");
    let mint = requests
        .iter()
        .rposition(|r| r.method == "POST" && r.path == self_tokens_path())
        .unwrap();
    assert!(delete < mint);
    assert_eq!(requests[delete].bearer, requests[mint].bearer);
    assert_ne!(requests[delete].bearer.as_deref(), Some("access-1"));
    assert_eq!(harness.keychain.kept(&entry).unwrap().id, "tok_2");
    assert!(harness.keychain.pending(&entry).is_empty());
    let tokens = harness.cloud.state.lock().unwrap().self_tokens.clone();
    assert_eq!(tokens.keys().collect::<Vec<_>>(), ["tok_2"]);
    harness.stop().await;
}

#[tokio::test]
async fn a_pending_revoke_control_fails_again_rides_along_with_the_new_token() {
    let harness = gate_only(|_| {}).await;
    let entry = node_token::entry(&harness.cloud.site_url, WORKSPACE);
    sign_in(&harness).await;
    eventually("token kept", || harness.keychain.kept(&entry).is_some()).await;
    mint_now(&harness).await;
    stale_session(&harness);
    harness.cloud.state.lock().unwrap().refresh_status = Some(503);
    let mut client = harness.client().await;
    client.ok("account.sign_out", json!({})).await;
    assert_eq!(harness.keychain.pending(&entry), ["tok_1"]);
    // Control fails the pending DELETE on the next sign-in: the new token
    // is minted anyway, and the old id is kept beside it.
    {
        let mut state = harness.cloud.state.lock().unwrap();
        state.refresh_status = None;
        state.delete_status = Some(500);
    }
    sign_in(&harness).await;
    eventually("new token", || held(&harness) == Ok("sh_wk_minted2".into())).await;
    assert!(deleted(&harness, "tok_1"));
    assert_eq!(harness.keychain.kept(&entry).unwrap().id, "tok_2");
    assert_eq!(harness.keychain.pending(&entry), ["tok_1"]);
    // The following sign-out deletes both.
    harness.cloud.state.lock().unwrap().delete_status = None;
    mint_now(&harness).await;
    client.ok("account.sign_out", json!({})).await;
    let deletes = |id: &str| {
        harness
            .cloud
            .requests(&format!("{}/{id}", self_tokens_path()))
            .iter()
            .filter(|r| r.method == "DELETE")
            .count()
    };
    assert_eq!(deletes("tok_1"), 2);
    assert_eq!(deletes("tok_2"), 1);
    assert!(harness.cloud.state.lock().unwrap().self_tokens.is_empty());
    assert!(harness.keychain.entries.lock().unwrap().is_empty());
    harness.stop().await;
}

#[tokio::test]
async fn a_sign_out_delete_control_fails_leaves_only_the_pending_id() {
    let harness = gate_only(|_| {}).await;
    let entry = node_token::entry(&harness.cloud.site_url, WORKSPACE);
    sign_in(&harness).await;
    eventually("token kept", || harness.keychain.kept(&entry).is_some()).await;
    mint_now(&harness).await;
    harness.cloud.state.lock().unwrap().delete_status = Some(500);
    let mut client = harness.client().await;
    client.ok("account.sign_out", json!({})).await;
    assert!(deleted(&harness, "tok_1"));
    assert!(harness.keychain.kept(&entry).is_none());
    assert!(!harness.keychain.holds_secret(&entry));
    assert_eq!(harness.keychain.pending(&entry), ["tok_1"]);
    assert_eq!(harness.account_state(), "signed_out");
    harness.stop().await;
}

#[tokio::test]
async fn a_sign_out_delete_control_answers_not_found_takes_the_entry_out() {
    let harness = gate_only(|_| {}).await;
    let entry = node_token::entry(&harness.cloud.site_url, WORKSPACE);
    sign_in(&harness).await;
    eventually("token kept", || harness.keychain.kept(&entry).is_some()).await;
    mint_now(&harness).await;
    harness.cloud.state.lock().unwrap().delete_status = Some(404);
    let mut client = harness.client().await;
    client.ok("account.sign_out", json!({})).await;
    assert!(deleted(&harness, "tok_1"));
    assert!(harness.keychain.entries.lock().unwrap().is_empty());
    harness.stop().await;
}

#[tokio::test]
async fn a_sign_out_over_a_failing_keychain_still_signs_out() {
    let harness = gate_only(|_| {}).await;
    let entry = node_token::entry(&harness.cloud.site_url, WORKSPACE);
    sign_in(&harness).await;
    eventually("token kept", || harness.keychain.kept(&entry).is_some()).await;
    mint_now(&harness).await;
    *harness.keychain.unavailable.lock().unwrap() =
        Some("The Secret Service keychain did not answer within 15 seconds.".into());
    let mut client = harness.client().await;
    client.ok("account.sign_out", json!({})).await;
    assert_eq!(harness.account_state(), "signed_out");
    let session_revoke = "/cloud/api/v1/auth/token/revoke";
    eventually("session revoked", || {
        !harness.cloud.requests(session_revoke).is_empty()
    })
    .await;
    // The keychain could not be read: no token id to DELETE, and its entry
    // is left as it is.
    assert!(!deleted(&harness, "tok_1"));
    assert_eq!(harness.keychain.kept(&entry).unwrap().id, "tok_1");
    harness.stop().await;
}

#[tokio::test]
async fn a_sign_out_during_the_keychain_load_cuts_a_retry_after_short() {
    let harness = gate_only(|cloud| {
        let mut state = cloud.state.lock().unwrap();
        state.retry_after = Some("60".into());
        for _ in 0..2 {
            state
                .self_token_refusals
                .push_back((429, json!({"error": {"code": "rate_limited"}})));
        }
    })
    .await;
    let (release, paused) = std::sync::mpsc::channel();
    *harness.keychain.read_paused.lock().unwrap() = Some(paused);
    sign_in(&harness).await;
    eventually("loading the token", || {
        harness.keychain.calls().contains(&"read")
    })
    .await;
    // Sign-out begins while the mint is still at the keychain load, before
    // it has asked Control for anything.
    let mut client = harness.client().await;
    let sign_out = tokio::spawn(async move {
        client.ok("account.sign_out", json!({})).await;
    });
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!sign_out.is_finished());
    release.send(()).unwrap();
    tokio::time::timeout(Duration::from_secs(15), sign_out)
        .await
        .expect("sign-out waited out the Retry-After")
        .unwrap();
    assert!(harness.cloud.requests(&self_tokens_path()).len() <= 1);
    assert_eq!(harness.cloud.state.lock().unwrap().self_tokens_minted, 0);
    harness.stop().await;
}

#[tokio::test]
async fn a_mint_a_sign_out_overtakes_returns_without_a_word() {
    let refused = || (403, json!({"error": {"code": "self_mint_disabled"}}));
    for keychain_fails in [false, true] {
        let harness = gate_only(|cloud| {
            if !keychain_fails {
                cloud
                    .state
                    .lock()
                    .unwrap()
                    .self_token_refusals
                    .push_back(refused());
            }
        })
        .await;
        let (release, paused) = std::sync::mpsc::channel();
        let call = if keychain_fails {
            *harness.keychain.write_fails.lock().unwrap() =
                Some("The keychain could not be written (OSStatus -25308).".into());
            *harness.keychain.write_paused.lock().unwrap() = Some(paused);
            "write"
        } else {
            *harness.keychain.read_paused.lock().unwrap() = Some(paused);
            "read"
        };
        let activity = watch_activity(&harness);
        sign_in(&harness).await;
        eventually("mint paused", || harness.keychain.calls().contains(&call)).await;
        let mut client = harness.client().await;
        let sign_out = tokio::spawn(async move {
            client.ok("account.sign_out", json!({})).await;
        });
        tokio::time::sleep(Duration::from_millis(300)).await;
        release.send(()).unwrap();
        tokio::time::timeout(Duration::from_secs(15), sign_out)
            .await
            .unwrap()
            .unwrap();
        eventually("the mint idle", || {
            !harness.account.relay_node_mint_running()
        })
        .await;
        let lines = activity.lock().unwrap().clone();
        assert!(
            !lines.iter().any(|l| l.contains("Spawning is unavailable")
                || l.contains("cannot be kept in the keychain")),
            "{lines:?}"
        );
        assert_eq!(held(&harness), Err(None));
        if keychain_fails {
            // The token it could not keep is deleted at Control all the same.
            assert!(deleted(&harness, "tok_1"));
            assert!(harness.cloud.state.lock().unwrap().self_tokens.is_empty());
        }
        harness.stop().await;
    }
}

#[tokio::test]
async fn the_accounts_site_keys_and_revokes_the_relay_node_token() {
    // This build signs in to another site than the account's.
    let build = FakeCloud::start().await;
    let harness = Harness::start_with(|cloud, setup| {
        *setup.build_site.lock().unwrap() = Some(build.site_url.clone());
        cloud.state.lock().unwrap().relaygate_url = Some("https://gate.example.test".into());
        let (access, refresh) = cloud.issue();
        std::fs::create_dir_all(setup.home.join("app-data")).unwrap();
        std::fs::write(
            setup.home.join("app-data/injectable-agents.json"),
            json!({"registrations": [], "tokens": {},
                   "cloud": {"key": "", "baseURL": "https://gate.example.test",
                             "accountWorkspaceID": WORKSPACE,
                             "relaygateURL": "https://gate.example.test"},
                   "cloudSession": {"accessToken": access, "refreshToken": refresh,
                                    "accessTokenExpiresAt": "2099-01-01T00:00:00Z",
                                    "siteURL": cloud.site_url}})
            .to_string(),
        )
        .unwrap();
    })
    .await;
    assert_ne!(harness.cloud.site_url, build.site_url);
    mint_now(&harness).await;
    let entry = node_token::entry(&harness.cloud.site_url, WORKSPACE);
    assert_eq!(harness.keychain.kept(&entry).unwrap().id, "tok_1");
    assert!(harness
        .keychain
        .kept(&node_token::entry(&build.site_url, WORKSPACE))
        .is_none());
    let credential = harness.account.relay_node_credential().unwrap();
    assert_eq!(credential.control_url, harness.cloud.site_url);
    assert!(build.requests(&self_tokens_path()).is_empty());
    let mut client = harness.client().await;
    client.ok("account.sign_out", json!({})).await;
    assert!(deleted(&harness, "tok_1"));
    assert!(build
        .requests(&format!("{}/tok_1", self_tokens_path()))
        .is_empty());
    assert!(harness.keychain.entries.lock().unwrap().is_empty());
    harness.stop().await;
}

#[tokio::test]
async fn a_keychain_that_recovers_gets_the_token_without_a_new_sign_in() {
    let harness = gate_only(|_| {}).await;
    *harness.keychain.unavailable.lock().unwrap() =
        Some("The Secret Service keychain did not answer within 15 seconds.".into());
    let activity = watch_activity(&harness);
    sign_in(&harness).await;
    let warned = || {
        activity
            .lock()
            .unwrap()
            .iter()
            .filter(|l| l.contains("cannot be kept in the keychain"))
            .count()
    };
    eventually("keychain warning", || warned() == 1).await;
    assert!(matches!(held(&harness), Err(Some(_))));
    // Still failing: tried again, and not said again.
    harness.account.relay_node_mint_retry_now().await;
    mint_now(&harness).await;
    assert!(
        harness
            .keychain
            .calls()
            .iter()
            .filter(|c| **c == "read")
            .count()
            >= 2
    );
    assert_eq!(warned(), 1);
    assert!(harness.cloud.requests(&self_tokens_path()).is_empty());
    // The keychain answers again: the next try mints, with no sign-in.
    *harness.keychain.unavailable.lock().unwrap() = None;
    harness.account.relay_node_mint_retry_now().await;
    mint_now(&harness).await;
    assert_eq!(held(&harness), Ok("sh_wk_minted1".into()));
    assert_eq!(harness.account_state(), "signed_in");
    harness.stop().await;
}

#[tokio::test]
async fn a_workspace_gate_only_again_hands_its_kept_token_over_again() {
    let harness = gate_only(|_| {}).await;
    sign_in(&harness).await;
    eventually("token held", || {
        held(&harness) == Ok("sh_wk_minted1".into())
    })
    .await;
    mint_now(&harness).await;
    // The workspace stops being gate-only: the node is handed nothing.
    move_account_to(&harness, WORKSPACE, false);
    assert_eq!(held(&harness), Err(None));
    mint_now(&harness).await;
    // Gate-only again: the kept token is handed over, not minted again.
    move_account_to(&harness, WORKSPACE, true);
    mint_now(&harness).await;
    assert_eq!(held(&harness), Ok("sh_wk_minted1".into()));
    assert_eq!(harness.cloud.requests(&self_tokens_path()).len(), 1);
    harness.stop().await;
}

#[tokio::test]
async fn moving_to_another_workspace_stops_handing_over_the_old_workspaces_token() {
    let harness = gate_only(|_| {}).await;
    let entry = node_token::entry(&harness.cloud.site_url, WORKSPACE);
    sign_in(&harness).await;
    eventually("token held", || {
        held(&harness) == Ok("sh_wk_minted1".into())
    })
    .await;
    mint_now(&harness).await;
    // The account moves on without a sign-out: the old token is no answer,
    // even before the mint runs.
    move_account_to(&harness, OTHER_WORKSPACE, true);
    assert_eq!(held(&harness), Err(None));
    // The fake Control offers no tokens there.
    mint_now(&harness).await;
    let Err(Some(reason)) = held(&harness) else {
        panic!("no reason for the other workspace: {:?}", held(&harness));
    };
    assert!(reason.ends_with("(not_found)."), "{reason}");
    // Back again: the first workspace's kept token is handed over.
    move_account_to(&harness, WORKSPACE, true);
    mint_now(&harness).await;
    assert_eq!(held(&harness), Ok("sh_wk_minted1".into()));
    assert_eq!(harness.cloud.requests(&self_tokens_path()).len(), 1);
    // Signed out from the other workspace, the first one's token goes too.
    move_account_to(&harness, OTHER_WORKSPACE, true);
    let mut client = harness.client().await;
    client.ok("account.sign_out", json!({})).await;
    assert!(harness.keychain.kept(&entry).is_none());
    eventually("first token revoked", || deleted(&harness, "tok_1")).await;
    harness.stop().await;
}

// --- Skip on the person's own provider, over the bridge ------------------

/// A fake Claude Code in `dir`: signed in, taking every answer-only option,
/// and answering with one part, then holding its run (and a child it
/// started, whose pid it writes to `child`) open.
#[cfg(unix)]
fn lingering_claude(dir: &std::path::Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join("claude");
    let script = r#"#!/bin/sh
d="$(dirname "$0")"
if [ "$1" = --help ]; then echo '  -p, --print  --output-format <f>  --verbose  --include-partial-messages  --tools <t...>  --permission-mode <m>  --strict-mcp-config  --no-session-persistence  --disable-slash-commands  --settings <s>'; exit 0; fi
if [ "$1" = auth ]; then echo '{"loggedIn": true}'; exit 0; fi
cat > /dev/null
sleep 60 & echo $! > "$d/child"
echo '{"type":"stream_event","parent_tool_use_id":null,"event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"Hi"}}}'
sleep 60
"#;
    std::fs::write(&path, script).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_skip_question_is_its_bridge_connection_s_and_ends_when_it_closes() {
    let bin = tempfile::tempdir().unwrap();
    let claude = lingering_claude(bin.path());
    let h = Harness::start_with(|_, setup| {
        setup.env.lock().unwrap().extend([
            ("RELAY_DESKTOP_CLAUDE".to_string(), claude.display().to_string()),
            ("RELAY_DESKTOP_CODEX".to_string(), bin.path().join("no-codex").display().to_string()),
            ("PATH".to_string(), "/usr/bin:/bin".to_string()),
        ]);
    })
    .await;
    let mut app = h.client().await;
    let mut other = h.client().await;

    let state = app.ok("skip_panel.state", json!({})).await;
    assert_eq!(state["available"], true, "{state}");
    assert_eq!(state["enabled"], true);
    assert_eq!(state["backend"], "local_provider");
    assert_eq!(state["provider"], "claude");

    let page = json!({"page": {"title": "Sessions", "text": "- fix-ci"}});
    let asked = app.ok("skip_panel.ask_stream", page).await;
    let id = asked["id"].as_str().unwrap().to_string();
    let progress = app.ok("skip_panel.ask_read", json!({"id": id, "seen": 0})).await;
    assert_eq!(progress["text"], "Hi", "{progress}");
    let child: i32 = std::fs::read_to_string(bin.path().join("child"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();

    // Another bridge connection can neither read nor stop it.
    let hidden = other.call("skip_panel.ask_read", json!({"id": id, "seen": 0})).await;
    assert_eq!(hidden["error"]["data"]["kind"], "not_found", "{hidden}");
    other.ok("skip_panel.ask_cancel", json!({"id": id})).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(agent_relay_node::platform::process::exists(child));

    // Its own connection closing ends the run and what the run started.
    drop(app);
    let mut ended = false;
    for _ in 0..400 {
        if !agent_relay_node::platform::process::exists(child) {
            ended = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(ended, "the provider's child outlived the connection");
    // A Cloud call stays unavailable; spoken turns are offered.
    let voice = other.ok("skip_panel.voice_state", json!({})).await;
    assert_eq!(voice["available"], false, "{voice}");
    // The provider is ready and the panel on: spoken turns reach the wire.
    assert_eq!(voice["mode"], "local_turns", "{voice}");
    h.stop().await;
}
