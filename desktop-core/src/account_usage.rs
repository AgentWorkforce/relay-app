//! Each account's subscription usage, for Settings (`accounts.usage`): every
//! Claude Code config folder Agent Relay watches and every Codex home, so a
//! person with several accounts sees how much of each plan is left.
//!
//! Claude: the folder's own login, from its `.credentials.json`, else on
//! macOS from the Keychain item Claude Code keeps for that folder
//! ([`claude_keychain::service_for`]), read quietly and only while Claude
//! Code cloud sessions are on, the consent every read of those items rests
//! on (as `subscription_usage` reads the default login). Its usage comes
//! from Claude's usage endpoint, as for the spawn node's advertisement. The
//! email Settings shows beside the folder comes from Claude Code's
//! `.claude.json` (`oauthAccount.emailAddress`). Nothing is kept but the
//! reading, and the email is never logged or sent anywhere.
//!
//! Codex: Codex itself reads each home's limits. `codex app-server` runs
//! with `CODEX_HOME` naming the home and answers `account/rateLimits/read`
//! from that home's login, and `account/read` names the email it is signed
//! in with; Agent Relay never reads a Codex login. The homes
//! are the ones the core watches (`codex_dirs`), so a `.codex-<n>` folder
//! counts only once it holds a login or Codex's state.
//!
//! [`claude_keychain::service_for`]: crate::claude_keychain::service_for
use crate::contract::account::{
    AccountUsage, AccountUsageState, AccountUsageWindow, AccountsUsage,
};
use agent_relay_node::relay::codex_dirs::CodexHomes;
use agent_relay_node::relay::spawn::usage::UsageWindow;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// A reading is reused for this long unless the person asks again.
const FRESH_FOR: Duration = Duration::from_secs(5 * 60);
/// A refresh the person asks for is not repeated sooner than this.
const REFRESH_AT_MOST: Duration = Duration::from_secs(30);
/// How long Codex may take to answer for one home.
const CODEX_TIMEOUT: Duration = Duration::from_secs(15);

static CACHE: Mutex<Option<(Instant, AccountsUsage)>> = Mutex::new(None);

/// Every account's usage: the cached reading while fresh, else a new one.
/// `refresh` asks for a new one unless the last is very recent.
pub fn read(home: &Path, refresh: bool) -> AccountsUsage {
    let fresh = if refresh { REFRESH_AT_MOST } else { FRESH_FOR };
    {
        let cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((at, usage)) = cache.as_ref() {
            if at.elapsed() < fresh {
                return usage.clone();
            }
        }
    }
    let usage = AccountsUsage {
        accounts: claude(home).into_iter().chain(codex(home)).collect(),
    };
    *CACHE.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), usage.clone()));
    usage
}

/// The last reading, when it is no older than `max_age`, without reading
/// again (`spawn_account_choice`).
pub fn cached(max_age: Duration) -> Option<AccountsUsage> {
    let cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    cache
        .as_ref()
        .filter(|(at, _)| at.elapsed() <= max_age)
        .map(|(_, usage)| usage.clone())
}

fn env(key: &str) -> Option<String> {
    std::env::var(key).ok()
}

/// Every watched Claude Code folder's usage, the default first.
fn claude(home: &Path) -> Vec<AccountUsage> {
    use agent_relay_node::relay::claude_dirs::{self, ClaudeDirs};
    use agent_relay_node::relay::workspace::relay_home;
    let default = claude_dirs::default_home(&env, home);
    let unsuffixed = env("CLAUDE_CONFIG_DIR").is_none();
    ClaudeDirs::from_env(&env, home, &relay_home(&env, home))
        .watched(&default)
        .into_iter()
        .map(|dir| {
            let is_default = unsuffixed && dir.path == default;
            let mut usage = claude_folder(&dir.path, is_default);
            usage.email = claude_email(&claude_json(home, &dir.path));
            usage
        })
        .collect()
}

fn claude_folder(folder: &Path, is_default: bool) -> AccountUsage {
    use crate::subscription_usage::{
        claude_windows, fetch_claude_usage, parse_claude_login, FetchError,
    };
    let now_ms = chrono::Utc::now().timestamp_millis();
    let login = match claude_login_bytes(folder, is_default) {
        Ok(bytes) => parse_claude_login(&bytes, now_ms),
        Err(state) => return account("claude", folder, state, None, Vec::new()),
    };
    let Ok(login) = login else {
        return account(
            "claude",
            folder,
            AccountUsageState::SignedOut,
            None,
            Vec::new(),
        );
    };
    let windows = match fetch_claude_usage(&login) {
        Ok(body) => claude_windows(&body),
        Err(FetchError::RateLimited | FetchError::Unavailable) => None,
    };
    match windows {
        Some(windows) => account(
            "claude",
            folder,
            AccountUsageState::Read,
            login.plan.clone(),
            windows.iter().map(window).collect(),
        ),
        None => account(
            "claude",
            folder,
            AccountUsageState::Unavailable,
            login.plan.clone(),
            Vec::new(),
        ),
    }
}

/// The `.claude.json` Claude Code keeps beside `folder`'s login: in the
/// home folder for `~/.claude`, which Claude Code uses without
/// `CLAUDE_CONFIG_DIR`, else inside the folder; the rule hosted MCP setup
/// follows (`mcp_settings`).
fn claude_json(home: &Path, folder: &Path) -> PathBuf {
    if folder == home.join(".claude") {
        home.join(".claude.json")
    } else {
        folder.join(".claude.json")
    }
}

/// The email of the claude.ai login `.claude.json` names
/// (`oauthAccount.emailAddress`), for display only. Nothing else is kept.
fn claude_email(file: &Path) -> Option<String> {
    let bytes = std::fs::read(file).ok()?;
    let config: Value = serde_json::from_slice(&bytes).ok()?;
    email(config.get("oauthAccount")?.get("emailAddress")?)
}

/// A non-empty email string.
fn email(value: &Value) -> Option<String> {
    value
        .as_str()
        .map(str::trim)
        .filter(|email| email.contains('@'))
        .map(str::to_string)
}

/// The folder's Claude Code login: its `.credentials.json`, else on macOS
/// its Keychain item while cloud sessions are on.
fn claude_login_bytes(folder: &Path, is_default: bool) -> Result<Vec<u8>, AccountUsageState> {
    match std::fs::read(folder.join(".credentials.json")) {
        Ok(bytes) => return Ok(bytes),
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            return Err(AccountUsageState::Unavailable)
        }
        Err(_) => {}
    }
    keychain_login(folder, is_default)
}

#[cfg(target_os = "macos")]
fn keychain_login(folder: &Path, is_default: bool) -> Result<Vec<u8>, AccountUsageState> {
    use crate::claude_keychain;
    let service = claude_keychain::service_for(folder, is_default);
    if !claude_keychain::present_service(&service) {
        return Err(AccountUsageState::SignedOut);
    }
    if !agent_relay_node::relay::claude_dirs::cloud_sessions_on_here() {
        return Err(AccountUsageState::NeedsKeychainAccess);
    }
    claude_keychain::read_service(&service, false)
        .map_err(|_| AccountUsageState::NeedsKeychainAccess)
}

#[cfg(not(target_os = "macos"))]
fn keychain_login(_folder: &Path, _is_default: bool) -> Result<Vec<u8>, AccountUsageState> {
    Err(AccountUsageState::SignedOut)
}

/// Every Codex home the core watches (the default, `.codex-<name>` homes
/// beside it holding a login or Codex's state, `AGENT_RELAY_CODEX_HOMES`,
/// homes added in Settings and seen running), the default first.
fn codex_homes(homes: &CodexHomes, default: &Path) -> Vec<PathBuf> {
    homes
        .watched(default)
        .into_iter()
        .map(|dir| dir.path)
        .collect()
}

fn codex(home: &Path) -> Vec<AccountUsage> {
    use agent_relay_node::relay::codex::CodexConfig;
    use agent_relay_node::relay::workspace::relay_home;
    let config = CodexConfig::from_env(&env, home);
    let watched = CodexHomes::from_env(&env, home, &relay_home(&env, home));
    let homes = codex_homes(&watched, &config.home);
    let Some(executable) = config.executable else {
        return homes
            .iter()
            .map(|home| {
                account(
                    "codex",
                    home,
                    AccountUsageState::Unavailable,
                    None,
                    Vec::new(),
                )
            })
            .collect();
    };
    homes
        .iter()
        .map(|home| match codex_rate_limits(&executable, home) {
            Some((limits, signed_in)) => {
                let mut usage = codex_usage(home, &limits);
                usage.email = signed_in.as_ref().and_then(codex_email);
                usage
            }
            None => account(
                "codex",
                home,
                AccountUsageState::Unavailable,
                None,
                Vec::new(),
            ),
        })
        .collect()
}

/// `account/rateLimits/read` from `codex app-server` run for `codex_home`:
/// its JSON-RPC answer (result or error), with Codex's `account/read`
/// answer when it came first, or `None` when Codex did not answer in time.
/// The server is stopped either way.
fn codex_rate_limits(executable: &Path, codex_home: &Path) -> Option<(Value, Option<Value>)> {
    use std::io::{BufRead, BufReader, Write};
    use std::process::{Command, Stdio};
    let mut command = Command::new(executable);
    command
        .arg("app-server")
        .env("CODEX_HOME", codex_home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    for key in crate::codex_sign_in::OVERRIDES {
        command.env_remove(key);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command.spawn().ok()?;
    let mut stdin = child.stdin.take()?;
    let stdout = child.stdout.take()?;
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            let Ok(message) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if message.get("id") == Some(&Value::from(3)) {
                let _ = sender.send(message);
            } else if message.get("id") == Some(&Value::from(2)) {
                let _ = sender.send(message);
                break;
            }
        }
    });
    let requests = [
        serde_json::json!({"id": 1, "method": "initialize", "params": {"clientInfo": {"name": "agent-relay-desktop", "version": env!("CARGO_PKG_VERSION")}}}),
        serde_json::json!({"method": "initialized"}),
        serde_json::json!({"id": 3, "method": "account/read", "params": {"refreshToken": false}}),
        serde_json::json!({"id": 2, "method": "account/rateLimits/read"}),
    ];
    let written = requests
        .iter()
        .all(|request| writeln!(stdin, "{request}").is_ok());
    // Codex answers in order; an older Codex without `account/read`
    // answers it with an error, and the limits still count.
    let deadline = Instant::now() + CODEX_TIMEOUT;
    let mut signed_in = None;
    let mut answer = None;
    while written {
        let left = deadline.saturating_duration_since(Instant::now());
        let Ok(message) = receiver.recv_timeout(left) else {
            break;
        };
        if message.get("id") == Some(&Value::from(3)) {
            signed_in = Some(message);
        } else {
            answer = Some(message);
            break;
        }
    }
    drop(stdin);
    let _ = child.kill();
    let _ = child.wait();
    answer.map(|answer| (answer, signed_in))
}

/// The email of the ChatGPT account Codex's `account/read` answer names,
/// for display only; none for an API key or a home not signed in.
fn codex_email(answer: &Value) -> Option<String> {
    email(answer.get("result")?.get("account")?.get("email")?)
}

/// A home's usage from Codex's answer: its plan and each limit window
/// (`primary`, `secondary`). An error answer is a home that is not signed
/// in.
fn codex_usage(home: &Path, answer: &Value) -> AccountUsage {
    let Some(limits) = answer
        .get("result")
        .and_then(|result| result.get("rateLimits"))
    else {
        return account(
            "codex",
            home,
            AccountUsageState::SignedOut,
            None,
            Vec::new(),
        );
    };
    let plan = limits
        .get("planType")
        .and_then(Value::as_str)
        .map(str::to_string);
    let windows: Vec<AccountUsageWindow> = ["primary", "secondary"]
        .iter()
        .filter_map(|key| limits.get(*key).filter(|window| !window.is_null()))
        .filter_map(codex_window)
        .collect();
    let state = if windows.is_empty() {
        AccountUsageState::Unavailable
    } else {
        AccountUsageState::Read
    };
    account("codex", home, state, plan, windows)
}

fn codex_window(window: &Value) -> Option<AccountUsageWindow> {
    let used_percent = window
        .get("usedPercent")?
        .as_f64()
        .filter(|used| (0.0..=100.0).contains(used))?;
    let minutes = window
        .get("windowDurationMins")
        .and_then(Value::as_u64)
        .and_then(|minutes| u32::try_from(minutes).ok());
    Some(AccountUsageWindow {
        window: match minutes {
            Some(300) => "five_hour".into(),
            Some(10080) => "weekly".into(),
            Some(minutes) => format!("{minutes}_minutes"),
            None => "limit".into(),
        },
        used_percent,
        resets_at_ms: window
            .get("resetsAt")
            .and_then(Value::as_i64)
            .map(|seconds| seconds * 1000),
        window_minutes: minutes,
    })
}

fn window(window: &UsageWindow) -> AccountUsageWindow {
    AccountUsageWindow {
        window: window.window.clone(),
        used_percent: window.used_percent,
        resets_at_ms: window.resets_at.map(|at| at.timestamp_millis()),
        window_minutes: window.window_minutes,
    }
}

fn account(
    provider: &str,
    path: &Path,
    state: AccountUsageState,
    plan: Option<String>,
    windows: Vec<AccountUsageWindow>,
) -> AccountUsage {
    AccountUsage {
        provider: provider.into(),
        path: path.to_string_lossy().into_owned(),
        email: None,
        state,
        plan,
        windows,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_limits_become_named_windows_with_the_plan() {
        let answer = serde_json::json!({"id": 2, "result": {"rateLimits": {
            "planType": "plus",
            "primary": {"usedPercent": 34, "windowDurationMins": 300, "resetsAt": 1_800_000_000},
            "secondary": {"usedPercent": 12.5, "windowDurationMins": 10080, "resetsAt": null},
        }}});
        let usage = codex_usage(Path::new("/home/me/.codex-2"), &answer);
        assert_eq!(usage.provider, "codex");
        assert_eq!(usage.path, "/home/me/.codex-2");
        assert_eq!(usage.state, AccountUsageState::Read);
        assert_eq!(usage.plan.as_deref(), Some("plus"));
        assert_eq!(
            usage.windows,
            vec![
                AccountUsageWindow {
                    window: "five_hour".into(),
                    used_percent: 34.0,
                    resets_at_ms: Some(1_800_000_000_000),
                    window_minutes: Some(300),
                },
                AccountUsageWindow {
                    window: "weekly".into(),
                    used_percent: 12.5,
                    resets_at_ms: None,
                    window_minutes: Some(10080),
                },
            ]
        );
    }

    #[test]
    fn a_codex_home_without_a_login_or_limits_says_so() {
        let error =
            serde_json::json!({"id": 2, "error": {"code": -32600, "message": "not logged in"}});
        let usage = codex_usage(Path::new("/h/.codex"), &error);
        assert_eq!(usage.state, AccountUsageState::SignedOut);
        let empty = serde_json::json!({"id": 2, "result": {"rateLimits": {"primary": null, "secondary": null}}});
        assert_eq!(
            codex_usage(Path::new("/h/.codex"), &empty).state,
            AccountUsageState::Unavailable
        );
        let odd = serde_json::json!({"id": 2, "result": {"rateLimits": {"primary": {"usedPercent": 140}}}});
        assert_eq!(
            codex_usage(Path::new("/h/.codex"), &odd).state,
            AccountUsageState::Unavailable
        );
    }

    #[test]
    fn only_codex_homes_with_a_login_or_state_are_read() {
        let root = tempfile::tempdir().unwrap();
        let default = root.path().join(".codex");
        std::fs::create_dir_all(&default).unwrap();
        for (name, marker) in [
            (".codex-2", Some("auth.json")),
            (".codex-3", None),
            (".codex-work", Some("state_5.sqlite")),
            (".codexes", Some("auth.json")),
        ] {
            let home = root.path().join(name);
            std::fs::create_dir_all(&home).unwrap();
            if let Some(marker) = marker {
                std::fs::write(home.join(marker), "").unwrap();
            }
        }
        assert_eq!(
            codex_homes(&CodexHomes::default(), &default),
            vec![
                default.clone(),
                root.path().join(".codex-2"),
                root.path().join(".codex-work"),
            ]
        );
    }

    #[test]
    fn a_claude_folder_without_a_login_is_signed_out() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join(".claude-9-test-not-signed-in");
        std::fs::create_dir_all(&folder).unwrap();
        let usage = claude_folder(&folder, false);
        assert_eq!(usage.provider, "claude");
        assert_eq!(usage.email, None);
        assert_eq!(usage.state, AccountUsageState::SignedOut);
        assert!(usage.windows.is_empty());
        // An expired login is signed out too, without a request.
        std::fs::write(
            folder.join(".credentials.json"),
            r#"{"claudeAiOauth":{"accessToken":"t","expiresAt":1}}"#,
        )
        .unwrap();
        assert_eq!(
            claude_folder(&folder, false).state,
            AccountUsageState::SignedOut
        );
    }

    #[test]
    fn a_claude_folders_email_comes_from_its_claude_json() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path();
        let default = home.join(".claude");
        let other = home.join(".claude-2");
        std::fs::create_dir_all(&default).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        // `~/.claude`'s `.claude.json` is in the home folder.
        assert_eq!(claude_json(home, &default), home.join(".claude.json"));
        assert_eq!(claude_json(home, &other), other.join(".claude.json"));
        std::fs::write(
            home.join(".claude.json"),
            r#"{"oauthAccount":{"emailAddress":"person@example.com","organizationName":"Example"}}"#,
        )
        .unwrap();
        assert_eq!(
            claude_email(&claude_json(home, &default)).as_deref(),
            Some("person@example.com")
        );
        // Not signed in, or an API key: no email.
        assert_eq!(claude_email(&claude_json(home, &other)), None);
        std::fs::write(other.join(".claude.json"), r#"{"primaryApiKey":"k"}"#).unwrap();
        assert_eq!(claude_email(&other.join(".claude.json")), None);
        std::fs::write(other.join(".claude.json"), "not json").unwrap();
        assert_eq!(claude_email(&other.join(".claude.json")), None);
    }

    #[test]
    fn a_codex_homes_email_comes_from_codexs_account_answer() {
        let chatgpt = serde_json::json!({"id": 3, "result": {"account": {
            "type": "chatgpt", "email": "person@example.com", "planType": "plus"}}});
        assert_eq!(codex_email(&chatgpt).as_deref(), Some("person@example.com"));
        let api_key = serde_json::json!({"id": 3, "result": {"account": {"type": "apiKey"}}});
        assert_eq!(codex_email(&api_key), None);
        let signed_out = serde_json::json!({"id": 3, "result": {"account": null}});
        assert_eq!(codex_email(&signed_out), None);
        let older = serde_json::json!({"id": 3, "error": {"code": -32601, "message": "unknown"}});
        assert_eq!(codex_email(&older), None);
    }

    #[test]
    fn an_account_without_an_email_leaves_it_out_of_its_answer() {
        let usage = account(
            "claude",
            Path::new("/p"),
            AccountUsageState::SignedOut,
            None,
            Vec::new(),
        );
        let json = serde_json::to_value(&usage).unwrap();
        assert!(json.get("email").is_none());
        let named = AccountUsage {
            email: Some("person@example.com".into()),
            ..usage
        };
        let json = serde_json::to_value(&named).unwrap();
        assert_eq!(json["email"], "person@example.com");
    }
}
