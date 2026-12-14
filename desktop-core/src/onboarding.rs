//! Terminal onboarding for the private, GTK-free desktop core. Authentication
//! stays in the running core: the wizard receives only public device approval
//! instructions and drives the same account/provider/settings RPCs as the app.
use crate::account::login_start::{TLS_ROOTS_REFUSED, TLS_ROOTS_REFUSED_MESSAGE};
use agent_relay_node::relay::{cli, cloud_login, links::built_in_site_url};
use clap::{Parser, ValueEnum};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::io::{self, IsTerminal, Write};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// The Linux systemd user unit that runs the headless core.
const SYSTEMD_UNIT: &str = "agent-relay.service";
/// The macOS headless LaunchAgent label and plist file name, as written by
/// `macos/install.sh`; keep the two in step.
const LAUNCH_AGENT_LABEL: &str = "com.agentrelay.desktop.core.headless";
#[cfg(target_os = "macos")]
const LAUNCH_AGENT_PLIST: &str = "com.agentrelay.desktop.core.headless.plist";

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
enum Sharing {
    Selected,
    New,
    All,
}
impl Sharing {
    fn name(self) -> &'static str {
        match self {
            Self::Selected => "selected",
            Self::New => "new",
            Self::All => "all",
        }
    }
    fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "selected" | "1" => Some(Self::Selected),
            "new" | "2" => Some(Self::New),
            "all" | "3" => Some(Self::All),
            _ => None,
        }
    }
    /// The policy's title, as Settings words it.
    fn title(self) -> &'static str {
        use crate::history::session_model::SharingModeText;
        use crate::contract::account::SharingMode;
        match self {
            Self::Selected => SharingMode::Selected,
            Self::New => SharingMode::New,
            Self::All => SharingMode::All,
        }
        .title()
    }
}

#[derive(Debug, Parser)]
#[command(
    name = "agent-relay-probe setup",
    about = "Set up Agent Relay without a desktop window"
)]
struct Options {
    #[arg(long, value_name = "PATH")]
    socket: Option<PathBuf>,
    /// Gone: the site is fixed when the core is built. Kept hidden so the
    /// person who still passes it learns why (`site_url_gone`), as a
    /// result event like any other failure, not clap's generic error.
    #[arg(long, hide = true, value_name = "ORIGIN")]
    site_url: Option<String>,
    #[arg(long, value_name = "UUID")]
    workspace: Option<String>,
    /// Provider IDs, separated by commas; "detected" connects installed providers.
    /// "none" explicitly disconnects local MCP providers. Omit to preserve choices.
    #[arg(long, value_name = "IDS|detected|none")]
    providers: Option<String>,
    /// Omit to preserve the saved upload policy. New installations start selected.
    #[arg(long, value_enum)]
    sharing: Option<Sharing>,
    /// Emit newline-delimited JSON events and a final result; never prompt.
    #[arg(long)]
    json: bool,
    /// Never read answers from stdin.
    #[arg(long)]
    non_interactive: bool,
    /// Wait for device approval and preparation instead of returning pending.
    #[arg(long)]
    wait: bool,
    #[arg(long, default_value_t = 600, value_parser = clap::value_parser!(u64).range(1..=3600))]
    timeout: u64,
    /// Start the existing Linux user service if the core is not running.
    #[arg(long)]
    start_service: bool,
    /// Explicitly allow setup past older upload schedules that could not be inspected.
    #[arg(long)]
    acknowledge_uninspected_schedules: bool,
    /// Sign in with an enrollment key from your administrator instead of device approval.
    /// The file holds only the key; "-" reads it from stdin. Used only when this computer is
    /// not signed in. The core deletes the file once Agent Relay accepts the key; a site
    /// without enrollment keys falls back to device approval.
    #[arg(long, value_name = "PATH|-")]
    enrollment_key_file: Option<PathBuf>,
    /// The Claude Code on the web session (cse_...) this setup runs in, so
    /// that session may approve this device's sign-in itself. Defaults to
    /// $CLAUDE_CODE_REMOTE_SESSION_ID.
    #[arg(long, value_name = "ID")]
    web_session_id: Option<String>,
}

/// Where a Claude Code on the web container names its session.
const WEB_SESSION_ENV: &str = "CLAUDE_CODE_REMOTE_SESSION_ID";

impl Options {
    /// `--web-session-id`, else the session the environment names. Only a
    /// well-formed id is kept: anything else is dropped here, so a sign-in
    /// is never started (or refused) with it.
    fn with_web_session(mut self, env: impl Fn(&str) -> Option<String>) -> Self {
        self.web_session_id = self
            .web_session_id
            .take()
            .or_else(|| env(WEB_SESSION_ENV))
            .and_then(|id| cloud_login::valid_web_session_id(&id));
        self
    }
}

/// `fields` with the binding every device-approval result carries:
/// `web_session_bound`, whether the core's pending attempt is bound to this
/// setup's own web session (the core names the session it bound only by its
/// hash, `web_session`), and that hash when it is. A pending attempt another
/// setup bound to another session is not this one's. Always present, so a
/// caller can rely on it; false from a core that names no session.
fn with_binding(mut fields: Value, report: &Value, options: &Options) -> Value {
    let own = options
        .web_session_id
        .as_deref()
        .map(cloud_login::web_session_hash);
    let bound = own.is_some() && report["web_session"].as_str() == own.as_deref();
    fields["web_session_bound"] = json!(bound);
    if bound {
        fields["web_session"] = json!(own);
    }
    fields
}

trait Backend {
    fn call(&mut self, method: &'static str, params: Value) -> Result<Value, ()>;
    fn pause(&mut self, duration: Duration);
    fn elapsed(&self) -> Duration;
    fn start_service(&mut self) -> bool;
}
trait Interface {
    fn interactive(&self) -> bool;
    fn event(&mut self, event: &'static str, fields: Value);
    fn prompt(&mut self, question: &str) -> Result<String, ()>;
}
struct LocalCore {
    socket: Option<PathBuf>,
    started: Instant,
}
impl Backend for LocalCore {
    fn call(&mut self, method: &'static str, params: Value) -> Result<Value, ()> {
        // Never copy raw RPC failures into output: auth/provider error messages
        // may originate outside this process. The wizard emits its own reasons.
        cli::call(
            self.socket.as_deref(),
            method,
            params,
            Duration::from_secs(60),
        )
        .map_err(|_| ())
    }
    fn pause(&mut self, duration: Duration) {
        std::thread::sleep(duration);
    }
    fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }
    fn start_service(&mut self) -> bool {
        #[cfg(target_os = "linux")]
        {
            run_quiet("systemctl", &["--user", "start", SYSTEMD_UNIT])
        }
        #[cfg(target_os = "macos")]
        {
            let target = format!("gui/{}/{LAUNCH_AGENT_LABEL}", nix::unistd::getuid());
            if run_quiet("launchctl", &["kickstart", &target]) {
                return true;
            }
            // Not loaded yet: load the installed plist, then kick it again.
            let Some(home) = std::env::var_os("HOME") else {
                return false;
            };
            let plist = PathBuf::from(home)
                .join("Library/LaunchAgents")
                .join(LAUNCH_AGENT_PLIST);
            let domain = format!("gui/{}", nix::unistd::getuid());
            run_quiet(
                "launchctl",
                &["bootstrap", &domain, &plist.to_string_lossy()],
            ) && run_quiet("launchctl", &["kickstart", &target])
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        {
            false
        }
    }
}
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn run_quiet(program: &str, args: &[&str]) -> bool {
    std::process::Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}
struct Terminal {
    json: bool,
    interactive: bool,
}
impl Interface for Terminal {
    fn interactive(&self) -> bool {
        self.interactive
    }
    fn event(&mut self, event: &'static str, mut fields: Value) {
        if self.json {
            fields["event"] = json!(event);
            println!("{fields}");
            return;
        }
        if let Some(message) = fields["message"].as_str() {
            println!("{message}");
        }
        if let Some(line) = failure_detail_line(&fields) {
            println!("{line}");
        }
        if let Some(url) = fields["verification_url_complete"]
            .as_str()
            .or(fields["verification_url"].as_str())
        {
            println!("Approve this server from any computer: {url}");
        }
        if let Some(code) = fields["user_code"].as_str() {
            println!("Approval code: {code}");
        }
        if let Some(url) = fields["url"].as_str() {
            println!("{url}");
        }
        for action in fields["actions"].as_array().into_iter().flatten() {
            if let Some(message) = action["message"].as_str() {
                println!("{message}");
            }
            if let Some(url) = action["url"].as_str() {
                println!("{url}");
            }
        }
    }
    fn prompt(&mut self, question: &str) -> Result<String, ()> {
        if !self.interactive {
            return Err(());
        }
        eprint!("{question} ");
        io::stderr().flush().map_err(|_| ())?;
        let mut answer = String::new();
        if io::stdin().read_line(&mut answer).map_err(|_| ())? == 0 {
            return Err(());
        }
        Ok(answer.trim().to_string())
    }
}

#[derive(Clone, Copy, Debug)]
struct Failure {
    code: &'static str,
    message: &'static str,
    /// The core method whose call failed (`account.sign_in`), when one did:
    /// a name from this file, never the core's answer.
    step: Option<&'static str>,
    /// The core's own reason for a failed sign-in, only when it is one of
    /// [`SIGN_IN_REASONS`].
    detail: Option<&'static str>,
}
impl Failure {
    const fn new(code: &'static str, message: &'static str) -> Self {
        Self {
            code,
            message,
            step: None,
            detail: None,
        }
    }
    fn step() -> Self {
        Self::new("core_request_failed", "Agent Relay could not complete this setup step. Check the running core and retry setup.")
    }
    /// A failed step that names the core method that failed.
    fn at(method: &'static str) -> Self {
        Self {
            step: Some(method),
            ..Self::step()
        }
    }
    /// Cloud calls refuse `SSL_CERT_FILE` and `SSL_CERT_DIR`; the core says
    /// so in the account's phase, and setup in its own words.
    fn tls_roots_refused() -> Self {
        Self::new(TLS_ROOTS_REFUSED, TLS_ROOTS_REFUSED_MESSAGE)
    }
    fn choice() -> Self {
        Self::new(
            "invalid_choice",
            "That setup choice was not recognized. Use the choices shown by --help.",
        )
    }
    /// The `result` event: `code` and `message` as always, then `step` and
    /// `detail` when known.
    fn result(&self) -> Value {
        let mut fields = json!({"status":"error", "code":self.code, "message":self.message});
        if let Some(step) = self.step {
            fields["step"] = json!(step);
        }
        if let Some(detail) = self.detail {
            fields["detail"] = json!(detail);
        }
        fields
    }
}
/// The failed sign-in reasons setup repeats from `account.status`'s `error`.
/// The status can also carry Cloud's own text (a `CloudError::Status` message
/// while the workspace connects) or the uploader's, so its `error` is never
/// passed through: only these exact texts, which the core writes itself, are.
/// From the pinned relay-node `cloud_login.rs` (`DeviceLogin::begin_with`,
/// `poll`) and this crate's `account.rs` and `browser_login.rs`.
const SIGN_IN_REASONS: [&str; 13] = [
    "The Agent Relay site is not a trusted https origin.",
    "The Agent Relay site must be an https origin.",
    "Could not start local sign-in. Try again.",
    "Could not identify this computer for sign-in.",
    "Could not reach Agent Relay Cloud.",
    "Agent Relay Cloud did not start a safe device login.",
    "Agent Relay Cloud returned an approval link on another site.",
    "Agent Relay Cloud did not return a sign-in session.",
    "Agent Relay Cloud changed origin during sign-in.",
    "Could not check the saved sign-in.",
    "Agent Relay did not connect the selected workspace.",
    "Agent Relay returned an account this app cannot use.",
    "Agent Relay could not finish signing in. Please try again.",
];
/// The account's failed sign-in reason, when it is one of [`SIGN_IN_REASONS`].
fn sign_in_reason(account: &Value) -> Option<&'static str> {
    if account["state"] != "error" {
        return None;
    }
    let text = account["error"].as_str()?;
    SIGN_IN_REASONS.into_iter().find(|known| *known == text)
}
/// One line for a person with what a failed `result` adds to its message.
fn failure_detail_line(fields: &Value) -> Option<String> {
    match (fields["step"].as_str(), fields["detail"].as_str()) {
        (Some(step), Some(detail)) => Some(format!("Failed step: {step}. Reason: {detail}")),
        (Some(step), None) => Some(format!("Failed step: {step}.")),
        (None, Some(detail)) => Some(format!("Reason: {detail}")),
        (None, None) => None,
    }
}
fn call(core: &mut impl Backend, method: &'static str, params: Value) -> Result<Value, Failure> {
    core.call(method, params).map_err(|_| Failure::at(method))
}
/// Why `account.sign_in` failed, from the account's status, never from the
/// RPC's text: a refused certificate-file override says how to fix it,
/// anything else is a failed `account.sign_in` step, with the core's reason
/// when it is one of [`SIGN_IN_REASONS`].
fn sign_in_failure(core: &mut impl Backend) -> Failure {
    match core.call("account.status", json!({})) {
        Ok(account) if account["phase"] == TLS_ROOTS_REFUSED => Failure::tls_roots_refused(),
        Ok(account) => Failure {
            detail: sign_in_reason(&account),
            ..Failure::at("account.sign_in")
        },
        Err(()) => Failure::at("account.sign_in"),
    }
}
fn pending(ui: &mut impl Interface, code: &'static str, fields: Value) -> i32 {
    let mut fields = fields;
    fields["status"] = json!("action_required");
    fields["code"] = json!(code);
    ui.event("result", fields);
    2
}
fn auth_ready(report: &Value) -> bool {
    report["state"] == "signed_in"
        && report["needs_sign_in"] != true
        && report["auth_health"] != "sign_in_required"
}
fn approval(report: &Value, options: &Options) -> Value {
    // The core signs in to the site it was built for; a report names it.
    let site = report["site_url"].as_str().unwrap_or(built_in_site_url());
    let origin = |text: &str| {
        url::Url::parse(text)
            .ok()
            .map(|url| url.origin().ascii_serialization())
    };
    let site = origin(site);
    let mut public = json!({"message":"Approve Agent Relay on another device; this server does not need a browser or a forwarded port."});
    for key in ["verification_url", "verification_url_complete"] {
        if let Some(link) = report[key]
            .as_str()
            .filter(|link| origin(link) == site && site.is_some())
        {
            public[key] = json!(link);
        }
    }
    if let Some(code) = report["user_code"].as_str().filter(|code| {
        code.len() <= 32
            && code
                .bytes()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == b'-')
    }) {
        public["user_code"] = json!(code);
    }
    if let Some(seconds) = report["interval"].as_u64() {
        public["poll_after_seconds"] = json!(seconds.clamp(1, 60));
    }
    with_binding(public, report, options)
}
fn sign_in(
    core: &mut impl Backend,
    options: &Options,
    acknowledge: bool,
) -> Result<Value, Failure> {
    core.call(
        "account.sign_in",
        json!({"flow":"device", "workspace":options.workspace, "sharing":"selected", "acknowledge_uninspected_schedules":acknowledge, "web_session_id":options.web_session_id}),
    )
    .map_err(|()| sign_in_failure(core))
}
fn terminal_auth_failure(report: &Value) -> Option<Failure> {
    if report["state"] == "error" && report["phase"] == TLS_ROOTS_REFUSED {
        return Some(Failure::tls_roots_refused());
    }
    match report["state"].as_str()? {
        "denied" => Some(Failure::new("approval_denied", "Device approval was denied. Rerun setup when you are ready to approve this server.")),
        "expired" => Some(Failure::new("approval_expired", "Device approval expired. Rerun setup to get a new code.")),
        "error" => Some(Failure {
            detail: sign_in_reason(report),
            ..Failure::new("sign_in_failed", "Agent Relay sign-in did not finish. Check your account and network, then rerun setup.")
        }),
        _ => None,
    }
}

mod auth;
mod providers;
#[cfg(test)]
use providers::provider_ids;

/// Why `--site-url` is refused: this core signs in to the one site it was
/// built for, and no option changes that.
fn site_url_gone() -> String {
    format!(
        "--site-url is gone: this core is built for {} and signs in there. The site is fixed when \
         the core is built (AGENT_RELAY_SITE_URL at build time); a core for another site is \
         another build.",
        built_in_site_url()
    )
}
fn setup(
    core: &mut impl Backend,
    ui: &mut impl Interface,
    options: &Options,
) -> Result<i32, Failure> {
    ui.event(
        "started",
        json!({"message":"Set up Agent Relay on this computer."}),
    );
    if options.site_url.is_some() {
        ui.event(
            "result",
            json!({"status":"error", "code":"site_url_gone", "message":site_url_gone()}),
        );
        // Status 1 like every other setup failure; 2 is action_required.
        return Ok(1);
    }
    match auth::connect(core, ui, options)? {
        auth::Connection::Ready(account) => providers::configure(core, ui, options, &account),
        auth::Connection::Pending(exit) => Ok(exit),
    }
}

/// Private binary dispatch; help and argument errors never contact the core.
pub fn run(arguments: &[String]) -> i32 {
    let mut options = match Options::try_parse_from(
        std::iter::once("agent-relay-probe setup".to_string())
            .chain(arguments.iter().cloned()),
    ) {
        Ok(options) => options.with_web_session(|name| std::env::var(name).ok()),
        Err(error) => {
            let exit = error.exit_code();
            let _ = error.print();
            return exit;
        }
    };
    // Held until setup returns: a key read from stdin is deleted once the
    // core has read it, on drop, or when setup is interrupted.
    let _stdin_key = match auth::prepare_enrollment_key(&mut options) {
        Ok(file) => file,
        Err(failure) => {
            let json = options.json;
            Terminal {
                json,
                interactive: false,
            }
            .event("result", failure.result());
            return 1;
        }
    };
    let mut core = LocalCore {
        socket: options.socket.clone(),
        started: Instant::now(),
    };
    let mut terminal = Terminal {
        json: options.json,
        interactive: !options.non_interactive
            && !options.json
            && io::stdin().is_terminal()
            && io::stdout().is_terminal(),
    };
    match setup(&mut core, &mut terminal, &options) {
        Ok(exit) => exit,
        Err(failure) => {
            terminal.event("result", failure.result());
            1
        }
    }
}

#[cfg(test)]
mod tests;
