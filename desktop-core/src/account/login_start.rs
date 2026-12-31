//! Opening the device or browser sign-in an attempt then waits on.

use super::{browser_link, enrollment_key, failed, validation, Account, Flow, Start};
use crate::browser_login::BrowserLogin;
use crate::history::uploader::Install;
use agent_relay_node::relay::cloud_login::{DeviceLogin, DeviceStartBinding, LoginError};
use agent_relay_node::relay::contract::account::SignInLink;
use agent_relay_node::relay::protocol::{ErrorKind, RpcError};
use agent_relay_node::relay::websocket_tls::platform_root_environment_is_safe;
use crate::contract::account::{SignInProvider, SignInRequest};
use std::path::Path;
use std::sync::Once;

/// The state and phase of a sign-in refused because `SSL_CERT_FILE` or
/// `SSL_CERT_DIR` is set: Cloud calls never trust file-selected roots.
pub(crate) const TLS_ROOTS_REFUSED: &str = "tls_roots_refused";
/// What such a sign-in says. Static: it never names the variables' values.
/// The variables are the running core's, so they are removed where it runs.
#[cfg(not(windows))]
pub(crate) const TLS_ROOTS_REFUSED_MESSAGE: &str = "Agent Relay does not accept SSL_CERT_FILE or SSL_CERT_DIR certificate overrides. Remove them from the environment of the Agent Relay core (or the service that starts it) and restart it, for example `env -u SSL_CERT_FILE -u SSL_CERT_DIR agent-relay-probe serve --headless`, and add your CA to the operating system trust store.";
#[cfg(windows)]
pub(crate) const TLS_ROOTS_REFUSED_MESSAGE: &str = "Agent Relay does not accept SSL_CERT_FILE or SSL_CERT_DIR certificate overrides. Remove them from the environment of the Agent Relay core (or the logon task that starts it) and restart it, and add your CA to the operating system trust store.";

/// Whether a certificate-file override would make every Cloud call fail,
/// as node's `platform_root_environment_is_safe` decides. The first refusal
/// is written to core.log once, without the variables' values.
fn certificate_overrides_refused() -> bool {
    if platform_root_environment_is_safe() {
        return false;
    }
    static WARNED: Once = Once::new();
    WARNED.call_once(|| {
        // Never print the environment values: they can contain private paths.
        agent_relay_node::relay::diagnostics::write(format_args!(
            "relay: sign-in refuses certificate-file overrides; remove SSL_CERT_FILE and SSL_CERT_DIR from this core's environment (or its service), restart it, and install the CA in the operating system trust store"
        ));
    });
    true
}

fn refused() -> RpcError {
    RpcError::new(ErrorKind::Refused, TLS_ROOTS_REFUSED_MESSAGE)
}

/// Keep the loopback receiver, state, workspace and PKCE challenge intact,
/// choosing only which Cloud OAuth entry point opens in the browser.
pub(super) fn authorization_url(
    login: &BrowserLogin,
    site: &str,
    reuse: bool,
    workspace: Option<&str>,
    provider: Option<SignInProvider>,
) -> Option<String> {
    let link = login.authorization_url_for_workspace(site, reuse && provider.is_none(), workspace)?;
    let mut url = url::Url::parse(&link).ok()?;
    match provider {
        Some(SignInProvider::Google) => url.set_path("/cloud/api/auth/google/start"),
        Some(SignInProvider::Microsoft) => url.set_path("/cloud/api/auth/microsoft/start"),
        Some(SignInProvider::Oidc) => oidc_start(&mut url)?,
        None => {}
    }
    Some(url.into())
}

/// A self-host site's own OIDC sign-in, `/login/oidc/start`, the one its
/// login page links. Unlike the `/cloud/api/auth/*/start` routes it does not
/// move `next` onto the `/cloud` mount, where the session cookie lives and a
/// shared dashboard host routes to the site, so the return moves here.
fn oidc_start(url: &mut url::Url) -> Option<()> {
    let next = url
        .query_pairs()
        .find(|(key, _)| key == "next")
        .map(|(_, next)| next.into_owned())?;
    let next = if next.starts_with("/api/v1/") {
        format!("/cloud{next}")
    } else {
        next
    };
    url.set_path("/login/oidc/start");
    url.query_pairs_mut().clear().append_pair("next", &next);
    Some(())
}

/// Refuses a request naming something that is not a workspace, or whose
/// flow and enrollment key file disagree.
pub(super) fn check_request(request: &SignInRequest) -> Result<(), RpcError> {
    if let Some(workspace) = request.workspace.as_deref() {
        if !validation::valid_id(workspace) {
            return Err(RpcError::invalid_params(
                "That is not an Agent Relay workspace.",
            ));
        }
    }
    enrollment_key::check_request(request)
}

/// The link a browser sign-in waits on, as [`authorization_url`] makes it;
/// refused when the site is not an https origin.
pub(super) fn browser_start_link(
    login: &BrowserLogin,
    site: &str,
    reuse: bool,
    workspace: Option<&str>,
    provider: Option<SignInProvider>,
) -> Result<SignInLink, RpcError> {
    authorization_url(login, site, reuse, workspace, provider)
        .map(browser_link)
        .ok_or_else(|| {
            RpcError::new(
                ErrorKind::Refused,
                "The Agent Relay site must be an https origin.",
            )
        })
}

/// What a device sign-in for `request` names when it starts: the Claude Code
/// on the web session it runs in, if any, and the workspace it asks for. The
/// public core leaves out either one that is not well formed.
pub(super) fn device_binding(request: &SignInRequest) -> DeviceStartBinding {
    DeviceStartBinding {
        web_session_id: request.web_session_id.clone(),
        workspace_id: request.workspace.clone(),
    }
}

impl Account {
    /// Opens `flow`'s sign-in for `attempt`; one that cannot open ends the
    /// attempt with its reason. An enrollment key is read from `key_file`;
    /// a device sign-in names `binding` when it starts.
    pub(super) async fn begin_login(
        &self,
        attempt: u64,
        site: &str,
        flow: Flow,
        key_file: Option<&Path>,
        binding: &DeviceStartBinding,
    ) -> Result<Start, RpcError> {
        match flow {
            Flow::Device => match DeviceLogin::begin_with(
                site,
                Some(&self.desktop_host()?),
                binding,
            )
            .await
            {
                Ok(login) => Ok(Start::Device(login)),
                Err(error) => {
                    self.fail(attempt, &error);
                    Err(failed(error.message))
                }
            },
            Flow::Browser => match BrowserLogin::bind().await {
                Ok(login) => Ok(Start::Browser(
                    login.with_desktop_host(&self.desktop_host()?),
                )),
                Err(error) => {
                    self.fail(attempt, &error);
                    Err(failed(error.message))
                }
            },
            Flow::EnrollmentKey => self.enrollment_key_start(attempt, key_file),
        }
    }

    /// Ends `attempt` as `tls_roots_refused` when `SSL_CERT_FILE` or
    /// `SSL_CERT_DIR` is set. Every sign-in calls Cloud, whose clients refuse
    /// file-selected roots; this says so before any flow starts, instead of
    /// the generic "Could not reach Agent Relay Cloud." a refused call gives.
    pub(super) fn refuse_certificate_overrides(&self, attempt: u64) -> Result<(), RpcError> {
        if !certificate_overrides_refused() {
            return Ok(());
        }
        self.fail(
            attempt,
            &LoginError {
                state: TLS_ROOTS_REFUSED,
                message: TLS_ROOTS_REFUSED_MESSAGE.into(),
            },
        );
        Err(refused())
    }

    /// A renewal under a certificate-file override: refused for the same
    /// reason, before any attempt change or Cloud call. The computer stays
    /// signed in; only the status's phase and error say why, so headless
    /// setup reads the stable reason instead of the RPC's text.
    pub(super) fn refuse_renewal(&self) -> Result<(), RpcError> {
        if !certificate_overrides_refused() {
            return Ok(());
        }
        self.update(|account| {
            account.phase = Some(TLS_ROOTS_REFUSED.into());
            account.error = Some(TLS_ROOTS_REFUSED_MESSAGE.into());
        });
        Err(refused())
    }

    /// How `account.sign_in` starts `attempt`, after refusing a
    /// certificate-file override: the default sign-in continues in the
    /// background, a device request reuses an eligible login, and any other
    /// opens `flow`'s sign-in.
    pub(super) async fn start_login(
        &self,
        attempt: u64,
        site: &str,
        request: &SignInRequest,
        flow: Flow,
    ) -> Result<Start, RpcError> {
        self.refuse_certificate_overrides(attempt)?;
        // Default setup reuses an eligible login before opening Google. An
        // explicit browser request (Use another account) chooses an account.
        let reusable = if request.flow == Some(Flow::Device) {
            self.reusable_session(site).await
        } else {
            None
        };
        if request.flow.is_none() {
            Ok(Start::Continue)
        } else if let Some(session) = reusable {
            Ok(Start::Reused(session))
        } else {
            let file = request.enrollment_key_file.as_deref();
            let binding = device_binding(request);
            self.begin_login(attempt, site, flow, file, &binding).await
        }
    }

    /// The sign-in a renewal of `install` opens, its phase and its link. A
    /// renewal names no web session: Cloud does not let a session approve a
    /// sign-in again while the person's earlier approval for it stands.
    pub(super) async fn renewal_start(
        &self,
        install: &Install,
        flow: Flow,
        provider: Option<SignInProvider>,
    ) -> Result<(Start, &'static str, SignInLink), RpcError> {
        let site = &install.target.site_url;
        match flow {
            Flow::Device => {
                let login = DeviceLogin::begin(site, Some(&self.desktop_host()?))
                    .await
                    .map_err(|error| failed(error.message))?;
                let link = login.public();
                Ok((Start::Device(login), "waiting_for_device_approval", link))
            }
            Flow::Browser => {
                let login = self.desktop_browser_login().await?;
                let workspace = install.target.workspace_id.as_deref();
                let link = browser_start_link(&login, site, true, workspace, provider)?;
                Ok((Start::Browser(login), "waiting_for_browser", link))
            }
            Flow::EnrollmentKey => Err(enrollment_key::renewal_refused()),
        }
    }

    /// A browser sign-in that is the desktop's own, naming this computer.
    pub(super) async fn desktop_browser_login(&self) -> Result<BrowserLogin, RpcError> {
        let login = BrowserLogin::bind()
            .await
            .map_err(|error| failed(error.message))?;
        Ok(login.with_desktop_host(&self.desktop_host()?))
    }

    /// This computer's name, which a desktop sign-in carries for the
    /// approval page to show.
    pub(super) fn desktop_host(&self) -> Result<String, RpcError> {
        let core = self
            .core()
            .ok_or_else(|| failed("Could not identify this computer for sign-in."))?;
        Ok(core.config.host_name.clone())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::contract::account::{Flow, SharingMode};
    use agent_relay_node::relay::daemon::{Config, Core};
    use agent_relay_node::relay::paths::CorePaths;
    use agent_relay_node::relay::state::{AccountStatus, SignInState};
    use std::sync::Arc;

    const CHILD: &str = "RELAY_SIGN_IN_TLS_CHILD";
    const PRIVATE_ROOTS: &str = "unused-test-root-path";

    /// A signed-out account on a fresh core whose site is a closed local
    /// port, so no call leaves this computer. The fields keep it alive.
    pub(crate) struct TestAccount {
        pub(crate) account: Arc<Account>,
        pub(crate) runtime: tokio::runtime::Runtime,
        pub(crate) site: String,
        _core: Arc<Core>,
        _signals: tokio::sync::mpsc::UnboundedReceiver<agent_relay_node::relay::push::PushSignal>,
        _dir: tempfile::TempDir,
    }

    pub(crate) fn test_account() -> TestAccount {
        let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let site = format!("http://127.0.0.1:{}", closed.local_addr().unwrap().port());
        drop(closed);
        test_account_at(site)
    }

    /// A signed-out account on a fresh core whose site is `site`, a local
    /// Cloud the test runs.
    pub(crate) fn test_account_at(site: String) -> TestAccount {
        let dir = tempfile::tempdir().unwrap();
        let account = Arc::new(
            Account::new(
                &Default::default(),
                &dir.path().join("app-data"),
                Arc::new(crate::history::uploader::Uploader::new(Arc::new(
                    crate::history::uploader::ProcessRunner::new(dir.path().join("no-probe")),
                ))),
            )
            .with_site(&site)
            .unwrap(),
        );
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let (core, signals) = runtime.block_on(async {
            Core::new(Config {
                paths: CorePaths::for_socket(dir.path().join("core.sock")).unwrap(),
                home: dir.path().into(),
                app_data_dir: dir.path().join("app-data"),
                env: Default::default(),
                version: "0.0.0-test".into(),
                host_name: "Test Desk.local".into(),
                rediscover_every: std::time::Duration::from_secs(3600),
                push_timing: Default::default(),
                delivery_timing: Default::default(),
            })
        });
        account.attach(&core);
        TestAccount {
            account,
            runtime,
            site,
            _core: core,
            _signals: signals,
            _dir: dir,
        }
    }

    impl TestAccount {
        /// Signs the account in to workspace-a with Cloud asking this
        /// computer to approve again, so `account.sign_in` renews.
        pub(crate) fn needing_renewal(&self) -> AccountStatus {
            let install = Install::from_json(
                &serde_json::json!({"site_url": self.site, "workspace_id": "workspace-a"}),
            )
            .unwrap();
            self.account.uploader.attach(Some(install));
            self.account.update(|status| {
                *status = AccountStatus {
                    state: SignInState::SignedIn,
                    site_url: Some(self.site.clone()),
                    workspace_id: Some("workspace-a".into()),
                    auth_health: Some("sign_in_required".into()),
                    ..AccountStatus::default()
                }
            })
        }
    }

    /// A site's OIDC sign-in opens its own `/login/oidc/start`, returning
    /// to the desktop login on the `/cloud` mount with the loopback, state
    /// and challenge intact; it never reuses the browser's session.
    #[test]
    fn an_oidc_sign_in_opens_the_site_oidc_start() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let login = runtime.block_on(BrowserLogin::bind()).unwrap();
        let site = "https://relay.example.com";
        let plain = authorization_url(&login, site, false, Some("workspace-a"), None).unwrap();
        let oidc = authorization_url(
            &login,
            site,
            true,
            Some("workspace-a"),
            Some(SignInProvider::Oidc),
        )
        .unwrap();
        let oidc = url::Url::parse(&oidc).unwrap();
        assert_eq!(oidc.origin(), url::Url::parse(site).unwrap().origin());
        assert_eq!(oidc.path(), "/login/oidc/start");
        let pairs: Vec<(String, String)> = oidc.query_pairs().into_owned().collect();
        assert_eq!(pairs.len(), 1, "{pairs:?}");
        assert_eq!(pairs[0].0, "next");
        let plain_next = url::Url::parse(&plain)
            .unwrap()
            .query_pairs()
            .find(|(key, _)| key == "next")
            .map(|(_, next)| next.into_owned())
            .unwrap();
        assert!(plain_next.starts_with("/api/v1/cli/login?"), "{plain_next}");
        assert_eq!(pairs[0].1, format!("/cloud{plain_next}"));
        for field in [
            "redirect_uri=",
            "state=",
            "code_challenge=",
            "workspace=workspace-a",
        ] {
            assert!(pairs[0].1.contains(field), "{field} in {}", pairs[0].1);
        }
    }

    /// Run in a child process the parent test starts with the environment
    /// it names, so no test here mutates this process's environment.
    #[test]
    fn certificate_override_child() {
        let Ok(mode) = std::env::var(CHILD) else {
            return;
        };
        let test = test_account();
        let (account, runtime, site) = (&test.account, &test.runtime, &test.site);
        for flow in [
            Some(Flow::Device),
            None,
            Some(Flow::Browser),
            Some(Flow::Device),
        ] {
            let result = runtime.block_on(account.sign_in(SignInRequest {
                workspace: None,
                sharing: SharingMode::Selected,
                acknowledge_uninspected_schedules: false,
                flow,
                provider: None,
                enrollment_key_file: None,
                web_session_id: None,
            }));
            let status = account.status();
            if mode == "refused" {
                let error = result.unwrap_err();
                assert_eq!(error.data.kind, ErrorKind::Refused);
                assert_eq!(error.message, TLS_ROOTS_REFUSED_MESSAGE);
                assert_eq!(status.state, SignInState::Error);
                assert_eq!(status.phase.as_deref(), Some(TLS_ROOTS_REFUSED));
                assert_eq!(status.error.as_deref(), Some(TLS_ROOTS_REFUSED_MESSAGE));
                assert!(!TLS_ROOTS_REFUSED_MESSAGE.contains(PRIVATE_ROOTS));
            } else {
                assert_ne!(status.phase.as_deref(), Some(TLS_ROOTS_REFUSED));
                assert_ne!(status.error.as_deref(), Some(TLS_ROOTS_REFUSED_MESSAGE));
            }
        }
        // A signed-in computer renewing its approval keeps its state.
        let install = Install::from_json(
            &serde_json::json!({"site_url": site, "workspace_id": "workspace-a"}),
        )
        .unwrap();
        for flow in [Flow::Device, Flow::Browser] {
            // Each flow starts from the plain signed-in status, so it proves
            // its own refusal write.
            let signed_in = account.update(|status| {
                *status = AccountStatus {
                    state: SignInState::SignedIn,
                    site_url: Some(site.clone()),
                    workspace_id: Some("workspace-a".into()),
                    ..AccountStatus::default()
                }
            });
            assert_eq!(account.status().phase, None);
            assert_eq!(account.status().error, None);
            let renewed = runtime.block_on(account.renew_sign_in(install.clone(), flow, None));
            if mode == "refused" {
                let error = renewed.unwrap_err();
                assert_eq!(error.data.kind, ErrorKind::Refused);
                assert_eq!(error.message, TLS_ROOTS_REFUSED_MESSAGE);
                // Still signed in, as before; only the reason is added.
                let status = account.status();
                assert_eq!(status.state, SignInState::SignedIn);
                assert_eq!(status.phase.as_deref(), Some(TLS_ROOTS_REFUSED));
                assert_eq!(status.error.as_deref(), Some(TLS_ROOTS_REFUSED_MESSAGE));
                assert_eq!(
                    AccountStatus {
                        phase: None,
                        error: None,
                        ..status
                    },
                    signed_in
                );
            } else if let Err(error) = renewed {
                assert_ne!(error.message, TLS_ROOTS_REFUSED_MESSAGE);
            }
        }
    }

    #[test]
    fn a_certificate_override_refuses_sign_in_with_its_reason_logged_once() {
        for (key, value, refused) in [
            ("SSL_CERT_FILE", PRIVATE_ROOTS, true),
            ("SSL_CERT_DIR", PRIVATE_ROOTS, true),
            ("SSL_CERT_FILE", "", false),
            ("SSL_CERT_DIR", "", false),
        ] {
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "account::login_start::tests::certificate_override_child",
                ])
                .env_remove("SSL_CERT_FILE")
                .env_remove("SSL_CERT_DIR")
                .env(key, value)
                .env(CHILD, if refused { "refused" } else { "allowed" })
                .output()
                .unwrap();
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(output.status.success(), "{key}={value:?}: {stdout}");
            assert!(stdout.contains("1 passed"));
            let diagnostic = String::from_utf8_lossy(&output.stderr);
            let logged = diagnostic
                .matches("sign-in refuses certificate-file overrides")
                .count();
            assert_eq!(
                logged,
                usize::from(refused),
                "{key}={value:?}: {diagnostic}"
            );
            assert!(!diagnostic.contains(PRIVATE_ROOTS));
        }
    }
}
