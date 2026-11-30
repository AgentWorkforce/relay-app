//! How much of this computer's Claude and Codex subscriptions is left, read
//! in the background and handed to the spawn node
//! (`agent_relay_node::relay::spawn::usage`), which advertises it with each
//! `spawn:<harness>` capability. An agent choosing where to spawn can then
//! pass over a computer whose plan is used up ("Claude on mini-a is at
//! 100% until Thursday") and pick one with room.
//!
//! ```text
//! every 5 min while the spawn node advertises, on a thread of its own:
//!   Claude: Claude Code's own login ─▶ GET api.anthropic.com/api/oauth/usage
//!           ─▶ five-hour and weekly windows (percent used, reset time)
//!   Codex:  the newest session file under ~/.codex/sessions
//!           ─▶ the last `rate_limits` Codex recorded (primary, secondary)
//!   ─▶ snapshot in memory ─▶ every heartbeat reads it without waiting
//! ```
//!
//! Claude's login is read the way the `claude-web` history connector reads
//! it (`history::probe::remote_sources::claude_cloud`): the credentials file
//! while its token is current; on macOS otherwise the Keychain item, quietly
//! (never raising macOS's prompt) and only while the person has Claude Code
//! cloud sessions turned on, the consent every read of that item rests on.
//! The token is sent only to Anthropic, is never refreshed, stored, rewritten
//! or logged, and an expired one is never sent. Codex is read from files
//! only, with no request.
//!
//! What leaves this computer is percentages, reset times, the plan name and
//! an opaque account id (a hash, never an email address), so an agent can
//! tell that two computers share one subscription.

use agent_relay_node::relay::harness::{claude, codex, HarnessId};
use agent_relay_node::relay::spawn::usage::{HarnessUsage, SubscriptionUsage, UsageWindow};
use chrono::{DateTime, TimeZone, Utc};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

/// How often both harnesses are read again.
pub const INTERVAL: Duration = Duration::from_secs(5 * 60);
/// How long after the core starts the first reading waits, so it never
/// competes with startup.
pub const FIRST_DELAY: Duration = Duration::from_secs(20);
/// How often the thread checks whether a reading is due.
const TICK: Duration = Duration::from_secs(15);
/// A heartbeat (every 12 s) asked this recently: a spawn node is advertising.
const ASKED_WITHIN: Duration = Duration::from_secs(60);
/// How long Claude's usage request may take.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
/// After Anthropic answers 429, Claude is not asked again for this long.
const RATE_LIMITED_PAUSE: Duration = Duration::from_secs(30 * 60);
/// Claude's usage endpoint. Not a published API: a reply it cannot read is
/// reported as an error, never guessed at.
pub const CLAUDE_USAGE_URL: &str = "https://api.anthropic.com/api/oauth/usage";
const CLAUDE_BETA: &str = "oauth-2025-04-20";
/// The most bytes read from the end of a Codex session file.
const CODEX_TAIL: u64 = 512 * 1024;
/// Codex session files older than this say nothing current.
const CODEX_MAX_AGE: Duration = Duration::from_secs(8 * 24 * 60 * 60);

pub const CLAUDE_SOURCE: &str = "claude-oauth-usage";
pub const CODEX_SOURCE: &str = "codex-session";

/// The latest reading per harness, shared between the reading thread and
/// the spawn node's heartbeats, and when a heartbeat last asked: nothing is
/// read while no spawn node is advertising.
#[derive(Clone, Default)]
pub struct Snapshot(Arc<Mutex<State>>);

#[derive(Default)]
struct State {
    readings: BTreeMap<&'static str, HarnessUsage>,
    asked: Option<Instant>,
}

impl Snapshot {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn set(&self, harness: HarnessId, usage: Option<HarnessUsage>) {
        let mut state = self.state();
        match usage {
            Some(usage) => state.readings.insert(harness.name(), usage),
            None => state.readings.remove(harness.name()),
        };
    }

    fn reading(&self, harness: HarnessId) -> Option<HarnessUsage> {
        self.state().readings.get(harness.name()).cloned()
    }

    /// Whether a heartbeat asked within [`ASKED_WITHIN`].
    fn wanted(&self) -> bool {
        self.state()
            .asked
            .is_some_and(|asked| asked.elapsed() <= ASKED_WITHIN)
    }
}

impl SubscriptionUsage for Snapshot {
    fn usage(&self, harness: HarnessId) -> Option<HarnessUsage> {
        let mut state = self.state();
        state.asked = Some(Instant::now());
        state.readings.get(harness.name()).cloned()
    }
}

/// Starts reading under `home` in the background and returns the snapshot
/// the spawn node reads. The thread lives as long as the process, and reads
/// only while a spawn node is advertising (a heartbeat asked lately): at
/// once when one starts, then every [`INTERVAL`].
pub fn start(home: PathBuf) -> Snapshot {
    let snapshot = Snapshot::default();
    let shared = snapshot.clone();
    let spawned = std::thread::Builder::new()
        .name("subscription-usage".into())
        .spawn(move || {
            std::thread::sleep(FIRST_DELAY);
            let mut last_read: Option<Instant> = None;
            let mut claude_paused_until: Option<Instant> = None;
            loop {
                let due = last_read.is_none_or(|at| at.elapsed() >= INTERVAL);
                if due && shared.wanted() {
                    last_read = Some(Instant::now());
                    if claude_paused_until.is_none_or(|until| Instant::now() >= until) {
                        claude_paused_until = None;
                        let (usage, rate_limited) = read_claude(&home);
                        if rate_limited {
                            claude_paused_until = Some(Instant::now() + RATE_LIMITED_PAUSE);
                        }
                        // Keep the last good windows through a rate limit, marked.
                        let usage = match (usage, rate_limited) {
                            (Some(failed), true) => {
                                Some(keep_windows(shared.reading(claude::ID), failed))
                            }
                            (usage, _) => usage,
                        };
                        shared.set(claude::ID, usage);
                    }
                    shared.set(codex::ID, read_codex(&codex_home(&home), Utc::now()));
                }
                std::thread::sleep(TICK);
            }
        });
    if let Err(error) = spawned {
        agent_relay_node::relay::diagnostics::write(format_args!(
            "subscription usage: could not start its thread: {error}"
        ));
    }
    snapshot
}

/// A failed reading that keeps the previous reading's windows, so a
/// passing rate limit does not make a used-up plan look unknown.
fn keep_windows(previous: Option<HarnessUsage>, failed: HarnessUsage) -> HarnessUsage {
    match previous {
        Some(previous) if !previous.windows.is_empty() => HarnessUsage {
            error: failed.error,
            ..previous
        },
        _ => failed,
    }
}

// ---- Claude ----------------------------------------------------------------

/// Claude Code's login, as far as this reading needs it.
#[derive(Debug, PartialEq)]
struct ClaudeLogin {
    token: String,
    plan: Option<String>,
}

/// Why there is no Claude login to read with.
#[derive(Debug, PartialEq)]
enum NoLogin {
    /// Claude Code is not signed in here (or the Keychain may not be read):
    /// nothing is advertised.
    Missing,
    /// Signed in, but the token has expired: advertised as an error.
    Expired,
    Unreadable,
}

/// Reads Claude's usage. The second value says Anthropic answered 429.
fn read_claude(home: &Path) -> (Option<HarnessUsage>, bool) {
    let now = Utc::now();
    let login = match claude_login(home, now.timestamp_millis()) {
        Ok(login) => login,
        Err(NoLogin::Missing) => return (None, false),
        Err(NoLogin::Expired) => {
            return (
                Some(failure(
                    CLAUDE_SOURCE,
                    now,
                    "Claude Code's sign-in has expired",
                )),
                false,
            )
        }
        Err(NoLogin::Unreadable) => {
            return (
                Some(failure(
                    CLAUDE_SOURCE,
                    now,
                    "Claude Code's sign-in could not be read",
                )),
                false,
            )
        }
    };
    let account = claude_account(home);
    let reply = ureq::AgentBuilder::new()
        .redirects(0)
        .timeout(REQUEST_TIMEOUT)
        .try_proxy_from_env(true)
        .build()
        .get(CLAUDE_USAGE_URL)
        .set("Authorization", &format!("Bearer {}", login.token))
        .set("anthropic-beta", CLAUDE_BETA)
        .set("Accept", "application/json")
        .call();
    let (mut usage, rate_limited) = match reply {
        Ok(response) => match response.into_json::<Value>() {
            Ok(body) => match claude_windows(&body) {
                Some(windows) => (
                    HarnessUsage {
                        observed_at: Some(now),
                        source: CLAUDE_SOURCE.into(),
                        windows,
                        ..HarnessUsage::default()
                    },
                    false,
                ),
                None => (
                    failure(CLAUDE_SOURCE, now, "Claude's usage reply had no limits"),
                    false,
                ),
            },
            Err(_) => (
                failure(CLAUDE_SOURCE, now, "Claude's usage reply was not JSON"),
                false,
            ),
        },
        Err(ureq::Error::Status(status, _)) => (
            failure(
                CLAUDE_SOURCE,
                now,
                &format!("Claude's usage request was refused ({status})"),
            ),
            status == 429,
        ),
        Err(ureq::Error::Transport(_)) => (
            failure(CLAUDE_SOURCE, now, "Claude's usage could not be reached"),
            false,
        ),
    };
    usage.plan = login.plan;
    usage.account = account;
    (Some(usage), rate_limited)
}

fn failure(source: &str, now: DateTime<Utc>, error: &str) -> HarnessUsage {
    HarnessUsage {
        observed_at: Some(now),
        source: source.into(),
        error: Some(error.into()),
        ..HarnessUsage::default()
    }
}

/// The credentials file while its token is current; on macOS otherwise the
/// Keychain item, read quietly, and only with Claude Code cloud sessions on.
fn claude_login(home: &Path, now_ms: i64) -> Result<ClaudeLogin, NoLogin> {
    use crate::history::probe::remote_sources::claude_cloud::credentials_path;
    let file = std::fs::read(credentials_path(home)).ok();
    let from_file = file
        .as_deref()
        .map(|bytes| parse_claude_login(bytes, now_ms));
    if let Some(Ok(login)) = from_file {
        return Ok(login);
    }
    if let Some(bytes) = keychain_login() {
        return parse_claude_login(&bytes, now_ms);
    }
    from_file.unwrap_or(Err(NoLogin::Missing))
}

#[cfg(target_os = "macos")]
fn keychain_login() -> Option<Vec<u8>> {
    use agent_relay_node::relay::claude_dirs::cloud_sessions_on_here;
    if !cloud_sessions_on_here() || !crate::claude_keychain::present() {
        return None;
    }
    crate::claude_keychain::read(false).ok()
}

#[cfg(not(target_os = "macos"))]
fn keychain_login() -> Option<Vec<u8>> {
    None
}

fn parse_claude_login(bytes: &[u8], now_ms: i64) -> Result<ClaudeLogin, NoLogin> {
    let value: Value = serde_json::from_slice(bytes).map_err(|_| NoLogin::Unreadable)?;
    let oauth = value.get("claudeAiOauth").ok_or(NoLogin::Unreadable)?;
    let token = oauth
        .get("accessToken")
        .and_then(Value::as_str)
        .filter(|token| !token.trim().is_empty())
        .ok_or(NoLogin::Unreadable)?;
    if oauth
        .get("expiresAt")
        .and_then(Value::as_i64)
        .is_some_and(|expires| expires <= now_ms)
    {
        return Err(NoLogin::Expired);
    }
    Ok(ClaudeLogin {
        token: token.to_string(),
        plan: oauth
            .get("subscriptionType")
            .and_then(Value::as_str)
            .map(str::to_string),
    })
}

/// The windows in Claude's usage reply: each top-level object with a numeric
/// `utilization` (percent) and an optional `resets_at`. `None` when there is
/// none at all.
fn claude_windows(body: &Value) -> Option<Vec<UsageWindow>> {
    let mut windows: Vec<UsageWindow> = body
        .as_object()?
        .iter()
        .filter_map(|(key, limit)| {
            let used = limit.get("utilization")?.as_f64()?;
            Some(UsageWindow {
                window: claude_window_name(key),
                used_percent: used,
                resets_at: limit
                    .get("resets_at")
                    .and_then(Value::as_str)
                    .and_then(|at| DateTime::parse_from_rfc3339(at).ok())
                    .map(|at| at.with_timezone(&Utc)),
                window_minutes: match key.as_str() {
                    "five_hour" => Some(300),
                    key if key.starts_with("seven_day") => Some(7 * 24 * 60),
                    _ => None,
                },
            })
        })
        .collect();
    // The plan-wide windows first, so a bounded list keeps them.
    windows.sort_by_key(|window| match window.window.as_str() {
        "five_hour" => 0,
        "weekly" => 1,
        _ => 2,
    });
    (!windows.is_empty()).then_some(windows)
}

fn claude_window_name(key: &str) -> String {
    match key {
        "seven_day" => "weekly".into(),
        key => match key.strip_prefix("seven_day_") {
            Some(model) => format!("weekly_{model}"),
            None => key.into(),
        },
    }
}

/// An opaque id for the Claude account: a hash of the account id Claude
/// Code records in `~/.claude.json` (or `$CLAUDE_CONFIG_DIR/.claude.json`).
fn claude_account(home: &Path) -> Option<String> {
    let config = std::env::var_os("CLAUDE_CONFIG_DIR")
        .filter(|dir| !dir.is_empty())
        .map(|dir| PathBuf::from(dir).join(".claude.json"))
        .unwrap_or_else(|| home.join(".claude.json"));
    let value: Value = serde_json::from_slice(&std::fs::read(config).ok()?).ok()?;
    let account = value.get("oauthAccount")?;
    let id = account
        .get("accountUuid")
        .or_else(|| account.get("emailAddress"))?
        .as_str()?;
    Some(opaque("claude", id))
}

/// `acct_` and the first 16 hex digits of a SHA-256 of the provider and
/// id: stable, so two computers on one login match, and never the id itself.
fn opaque(provider: &str, id: &str) -> String {
    let digest = Sha256::digest(format!("agent-relay-usage:{provider}:{id}").as_bytes());
    let hex: String = digest.iter().take(8).map(|b| format!("{b:02x}")).collect();
    format!("acct_{hex}")
}

// ---- Codex -----------------------------------------------------------------

fn codex_home(home: &Path) -> PathBuf {
    std::env::var_os("CODEX_HOME")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".codex"))
}

/// The last rate limits Codex recorded in its newest session file, or
/// `None` when it has recorded none lately (not signed in with ChatGPT,
/// billed by API key, or not used for a week).
fn read_codex(codex_home: &Path, now: DateTime<Utc>) -> Option<HarnessUsage> {
    let file = newest_session(&codex_home.join("sessions"))?;
    let line = last_rate_limits(&file)?;
    let mut usage = codex_usage(&line, now)?;
    usage.account = codex_account(codex_home);
    Some(usage)
}

/// The most recently written `rollout-*.jsonl` under `sessions`, which Codex
/// lays out as `YYYY/MM/DD/`: only the newest few day folders are looked at.
fn newest_session(sessions: &Path) -> Option<PathBuf> {
    let newest_dirs = |dir: &Path, keep: usize| -> Vec<PathBuf> {
        let mut dirs: Vec<PathBuf> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.is_dir())
            .collect();
        dirs.sort();
        dirs.into_iter().rev().take(keep).collect()
    };
    let mut best: Option<(SystemTime, PathBuf)> = None;
    let oldest = SystemTime::now().checked_sub(CODEX_MAX_AGE)?;
    for year in newest_dirs(sessions, 2) {
        for month in newest_dirs(&year, 2) {
            for day in newest_dirs(&month, 8) {
                for entry in std::fs::read_dir(&day).into_iter().flatten().flatten() {
                    let path = entry.path();
                    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                    if !(name.starts_with("rollout-") && name.ends_with(".jsonl")) {
                        continue;
                    }
                    let Ok(modified) = entry.metadata().and_then(|m| m.modified()) else {
                        continue;
                    };
                    if modified >= oldest && best.as_ref().is_none_or(|(at, _)| modified > *at) {
                        best = Some((modified, path));
                    }
                }
            }
        }
    }
    best.map(|(_, path)| path)
}

/// The last line in the file's tail that carries `rate_limits`.
fn last_rate_limits(file: &Path) -> Option<Value> {
    let mut handle = std::fs::File::open(file).ok()?;
    let len = handle.metadata().ok()?.len();
    let start = len.saturating_sub(CODEX_TAIL);
    handle.seek(SeekFrom::Start(start)).ok()?;
    let mut reader = BufReader::new(handle.take(CODEX_TAIL));
    if start > 0 {
        // The first line of a cut tail is partial.
        let mut skipped = Vec::new();
        reader.read_until(b'\n', &mut skipped).ok()?;
    }
    reader
        .lines()
        .map_while(Result::ok)
        .filter(|line| line.contains("\"rate_limits\""))
        .filter_map(|line| serde_json::from_str::<Value>(&line).ok())
        .filter(|value| rate_limits_of(value).is_some_and(|limits| limits.is_object()))
        .last()
}

fn rate_limits_of(line: &Value) -> Option<&Value> {
    line.pointer("/payload/rate_limits")
        .or_else(|| line.pointer("/payload/info/rate_limits"))
        .or_else(|| line.get("rate_limits"))
}

/// One session line's `rate_limits`: `primary` and `secondary`, each with
/// `used_percent`, `window_minutes` and `resets_at` (Unix seconds) or
/// `resets_in_seconds` (from the line's `timestamp`).
fn codex_usage(line: &Value, now: DateTime<Utc>) -> Option<HarnessUsage> {
    let limits = rate_limits_of(line)?;
    let observed_at = line
        .get("timestamp")
        .and_then(Value::as_str)
        .and_then(|at| DateTime::parse_from_rfc3339(at).ok())
        .map(|at| at.with_timezone(&Utc));
    let windows: Vec<UsageWindow> = ["primary", "secondary"]
        .iter()
        .filter_map(|slot| {
            let limit = limits.get(*slot)?;
            let used = limit.get("used_percent")?.as_f64()?;
            let minutes = limit
                .get("window_minutes")
                .and_then(Value::as_u64)
                .and_then(|m| u32::try_from(m).ok());
            let resets_at = limit
                .get("resets_at")
                .and_then(Value::as_i64)
                .and_then(|secs| Utc.timestamp_opt(secs, 0).single())
                .or_else(|| {
                    let seconds = limit.get("resets_in_seconds")?.as_i64()?;
                    Some(observed_at.unwrap_or(now) + chrono::Duration::seconds(seconds))
                });
            Some(UsageWindow {
                window: match minutes {
                    Some(300) => "five_hour".into(),
                    Some(10080) => "weekly".into(),
                    _ => (*slot).into(),
                },
                used_percent: used,
                resets_at,
                window_minutes: minutes,
            })
        })
        .collect();
    if windows.is_empty() {
        return None;
    }
    Some(HarnessUsage {
        observed_at: observed_at.or(Some(now)),
        source: CODEX_SOURCE.into(),
        plan: limits
            .get("plan_type")
            .and_then(Value::as_str)
            .map(str::to_string),
        windows,
        ..HarnessUsage::default()
    })
}

/// An opaque id for the ChatGPT account Codex signed in with
/// (`auth.json`'s `tokens.account_id`).
fn codex_account(codex_home: &Path) -> Option<String> {
    let value: Value =
        serde_json::from_slice(&std::fs::read(codex_home.join("auth.json")).ok()?).ok()?;
    let id = value.pointer("/tokens/account_id")?.as_str()?;
    (!id.is_empty()).then(|| opaque("codex", id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn at(text: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(text)
            .unwrap()
            .with_timezone(&Utc)
    }

    #[test]
    fn claude_login_needs_a_current_token_and_keeps_the_plan() {
        let login =
            br#"{"claudeAiOauth":{"accessToken":"t","expiresAt":2000,"subscriptionType":"max"}}"#;
        assert_eq!(
            parse_claude_login(login, 1000),
            Ok(ClaudeLogin {
                token: "t".into(),
                plan: Some("max".into())
            })
        );
        assert_eq!(parse_claude_login(login, 2000), Err(NoLogin::Expired));
        assert_eq!(parse_claude_login(b"{}", 0), Err(NoLogin::Unreadable));
        assert_eq!(parse_claude_login(b"not json", 0), Err(NoLogin::Unreadable));
        assert_eq!(
            parse_claude_login(br#"{"claudeAiOauth":{"accessToken":" "}}"#, 0),
            Err(NoLogin::Unreadable)
        );
    }

    #[test]
    fn claude_reply_becomes_named_windows_plan_wide_first() {
        let body = json!({
            "seven_day_opus": {"utilization": 3.0, "resets_at": null},
            "seven_day": {"utilization": 100.0, "resets_at": "2026-12-02T02:00:00.123+00:00"},
            "five_hour": {"utilization": 33, "resets_at": "2026-11-30T12:00:00Z"},
            "seven_day_oauth_apps": null,
            "extra_usage": {"is_enabled": false}
        });
        let windows = claude_windows(&body).unwrap();
        let names: Vec<&str> = windows.iter().map(|w| w.window.as_str()).collect();
        assert_eq!(names, ["five_hour", "weekly", "weekly_opus"]);
        assert_eq!(windows[0].used_percent, 33.0);
        assert_eq!(windows[0].window_minutes, Some(300));
        assert_eq!(windows[1].resets_at, Some(at("2026-12-02T02:00:00.123Z")));
        assert_eq!(windows[2].resets_at, None);
        assert_eq!(claude_windows(&json!({"error": "x"})), None);
    }

    #[test]
    fn codex_rate_limits_become_windows_with_reset_times() {
        let line = json!({
            "timestamp": "2026-11-30T09:00:00.000Z",
            "type": "event_msg",
            "payload": {"type": "token_count", "rate_limits": {
                "primary": {"used_percent": 42.5, "window_minutes": 300, "resets_in_seconds": 3600},
                "secondary": {"used_percent": 100.0, "window_minutes": 10080, "resets_at": 1796090400},
                "plan_type": "pro"
            }}
        });
        let usage = codex_usage(&line, at("2026-11-30T10:00:00Z")).unwrap();
        assert_eq!(usage.source, CODEX_SOURCE);
        assert_eq!(usage.plan.as_deref(), Some("pro"));
        assert_eq!(usage.observed_at, Some(at("2026-11-30T09:00:00Z")));
        assert_eq!(usage.windows[0].window, "five_hour");
        assert_eq!(usage.windows[0].resets_at, Some(at("2026-11-30T10:00:00Z")));
        assert_eq!(usage.windows[1].window, "weekly");
        assert_eq!(
            usage.windows[1].resets_at,
            Utc.timestamp_opt(1796090400, 0).single()
        );
        let empty = json!({"payload": {"rate_limits": {"primary": null}}});
        assert!(codex_usage(&empty, at("2026-11-30T10:00:00Z")).is_none());
    }

    #[test]
    fn codex_reading_takes_the_newest_session_and_its_last_limits() {
        let home = tempfile::tempdir().unwrap();
        let today = Utc::now().format("%Y/%m/%d").to_string();
        let day = home.path().join("sessions").join(today);
        std::fs::create_dir_all(&day).unwrap();
        let line = |used: f64| {
            json!({"timestamp": Utc::now().to_rfc3339(), "type": "event_msg",
                "payload": {"type": "token_count",
                    "rate_limits": {"primary": {"used_percent": used, "window_minutes": 300}}}})
            .to_string()
        };
        std::fs::write(
            day.join("rollout-a.jsonl"),
            format!("{}\n{}\n{{\"type\":\"other\"}}\n", line(10.0), line(55.0)),
        )
        .unwrap();
        std::fs::write(day.join("notes.txt"), line(99.0)).unwrap();
        std::fs::write(
            home.path().join("auth.json"),
            r#"{"tokens":{"account_id":"acc-123"}}"#,
        )
        .unwrap();
        let usage = read_codex(home.path(), Utc::now()).unwrap();
        assert_eq!(usage.windows[0].used_percent, 55.0);
        let account = usage.account.unwrap();
        assert!(account.starts_with("acct_") && !account.contains("acc-123"));
        assert_eq!(account, opaque("codex", "acc-123"));
        assert_eq!(read_codex(&home.path().join("missing"), Utc::now()), None);
    }

    #[test]
    fn a_rate_limited_reading_keeps_the_last_windows() {
        let previous = HarnessUsage {
            source: CLAUDE_SOURCE.into(),
            windows: vec![UsageWindow {
                window: "weekly".into(),
                used_percent: 100.0,
                resets_at: None,
                window_minutes: None,
            }],
            ..HarnessUsage::default()
        };
        let failed = failure(CLAUDE_SOURCE, Utc::now(), "refused (429)");
        let kept = keep_windows(Some(previous.clone()), failed.clone());
        assert_eq!(kept.windows, previous.windows);
        assert_eq!(kept.error.as_deref(), Some("refused (429)"));
        assert_eq!(keep_windows(None, failed.clone()), failed);
    }

    #[test]
    fn the_snapshot_answers_per_harness_and_forgets_a_cleared_one() {
        let snapshot = Snapshot::default();
        snapshot.set(claude::ID, Some(failure(CLAUDE_SOURCE, Utc::now(), "x")));
        assert!(snapshot.usage(claude::ID).is_some());
        assert!(snapshot.usage(codex::ID).is_none());
        snapshot.set(claude::ID, None);
        assert!(snapshot.reading(claude::ID).is_none());
    }

    #[test]
    fn nothing_is_wanted_until_a_heartbeat_asks() {
        let snapshot = Snapshot::default();
        assert!(!snapshot.wanted());
        snapshot.usage(codex::ID);
        assert!(snapshot.wanted());
    }
}
