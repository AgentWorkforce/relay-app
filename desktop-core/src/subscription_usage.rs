//! Refresh Claude subscription usage while the spawn host requests it.
//! Codex rollout events do not prove which login produced their limits or
//! whether that login is still selected, so they cannot inform routing.

use agent_relay_node::relay::harness::{claude, HarnessId};
use agent_relay_node::relay::spawn::usage::{HarnessUsage, SubscriptionUsage, UsageWindow};
use chrono::{DateTime, Utc};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// How often Claude is read again.
pub const INTERVAL: Duration = Duration::from_secs(5 * 60);
/// How long after the core starts the first reading waits, so it never
/// competes with startup.
pub const FIRST_DELAY: Duration = Duration::from_secs(20);
/// How often the thread checks whether a reading is due.
const TICK: Duration = Duration::from_secs(15);
const LOGIN_CHECK_MAX_AGE: Duration = Duration::from_secs(25);
/// A heartbeat (every 12 s) asked this recently: a spawn node is advertising.
const ASKED_WITHIN: Duration = Duration::from_secs(60);
/// How long Claude's usage request may take.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
/// After Anthropic answers 429, Claude is not asked again for this long.
const RATE_LIMITED_PAUSE: Duration = Duration::from_secs(30 * 60);
/// Claude's usage endpoint. Not a published API: a reply it cannot read is
/// treated as unknown.
pub const CLAUDE_USAGE_URL: &str = "https://api.anthropic.com/api/oauth/usage";
const CLAUDE_BETA: &str = "oauth-2025-04-20";
/// A measurement remains usable for at most one interval and two polls.
const MAX_AGE: Duration = Duration::from_secs(330);

pub const CLAUDE_SOURCE: &str = "claude-oauth-usage";

#[derive(Clone, Default)]
pub struct Snapshot(Arc<Mutex<State>>);

#[derive(Default)]
struct State {
    reading: Option<Reading>,
    asked: Option<Instant>,
    generation: u64,
    last_read: Option<Instant>,
}

struct Reading {
    usage: HarnessUsage,
    token_digest: [u8; 32],
    expires_at_ms: i64,
    login_checked_at: Instant,
}

impl State {
    fn clear(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.asked = None;
        self.reading = None;
        self.last_read = None;
    }

    fn expire_demand(&mut self, now: Instant) {
        if self
            .asked
            .is_some_and(|asked| now.duration_since(asked) > ASKED_WITHIN)
        {
            self.clear();
        }
    }
}

impl Snapshot {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn begin(&self, now: Instant, paused_until: Option<Instant>) -> Option<u64> {
        let mut state = self.state();
        state.expire_demand(now);
        state.asked?;
        if paused_until.is_some_and(|until| now < until)
            || state
                .last_read
                .is_some_and(|at| now.duration_since(at) < INTERVAL)
        {
            return None;
        }
        state.last_read = Some(now);
        // A failed or interrupted refresh leaves usage unknown.
        state.reading = None;
        Some(state.generation)
    }

    fn finish(&self, now: Instant, generation: u64, reading: Option<Reading>) {
        let mut state = self.state();
        state.expire_demand(now);
        if state.generation == generation && state.asked.is_some() {
            state.reading = reading;
        }
    }

    fn verify_cached_login(&self, read_login: impl FnOnce() -> Result<ClaudeLogin, NoLogin>) {
        let (generation, token_digest) = {
            let mut state = self.state();
            state.expire_demand(Instant::now());
            let Some(reading) = &state.reading else {
                return;
            };
            (state.generation, reading.token_digest)
        };
        if !self.requested(generation) {
            return;
        }
        let login = read_login();
        let mut state = self.state();
        if state.generation != generation {
            return;
        }
        if let (Some(reading), Ok(login)) = (&mut state.reading, login) {
            if login.token_digest() == token_digest && login.plan == reading.usage.plan {
                reading.login_checked_at = Instant::now();
                reading.expires_at_ms = login.expires_at_ms;
                return;
            }
        }
        state.reading = None;
        state.last_read = None;
    }

    /// One pass of the collection thread: refresh when a reading is due and
    /// Claude is not paused (an answer of 429 pauses it for
    /// [`RATE_LIMITED_PAUSE`]), otherwise check the cached reading's login
    /// again.
    fn tick(
        &self,
        now: Instant,
        paused_until: &mut Option<Instant>,
        refresh: impl FnOnce(u64) -> (Option<Reading>, bool),
        verify: impl FnOnce(),
    ) {
        if let Some(generation) = self.begin(now, *paused_until) {
            let (usage, rate_limited) = refresh(generation);
            if rate_limited {
                *paused_until = Some(now + RATE_LIMITED_PAUSE);
            }
            self.finish(now, generation, usage);
        } else {
            verify();
        }
    }

    fn requested(&self, generation: u64) -> bool {
        let mut state = self.state();
        state.expire_demand(Instant::now());
        state.generation == generation && state.asked.is_some()
    }
}

fn current(usage: &HarnessUsage, now: DateTime<Utc>) -> Option<&HarnessUsage> {
    let age = now
        .signed_duration_since(usage.observed_at?)
        .to_std()
        .ok()?;
    if age >= MAX_AGE
        || usage.error.is_some()
        || usage.windows.is_empty()
        || usage
            .windows
            .iter()
            .any(|window| window.resets_at.is_some_and(|reset| reset <= now))
    {
        return None;
    }
    Some(usage)
}

impl SubscriptionUsage for Snapshot {
    fn set_offered(&self, harnesses: &[HarnessId]) {
        let mut state = self.state();
        let now = Instant::now();
        state.expire_demand(now);
        if harnesses.contains(&claude::ID) {
            state.asked = Some(now);
        } else if state.asked.is_some() {
            state.clear();
        }
    }

    fn usage(&self, harness: HarnessId) -> Option<HarnessUsage> {
        if harness != claude::ID {
            return None;
        }
        let mut state = self.state();
        let now = Instant::now();
        state.expire_demand(now);
        let reading = state.reading.as_ref()?;
        let wall_time = Utc::now();
        if now.duration_since(reading.login_checked_at) >= LOGIN_CHECK_MAX_AGE
            || wall_time.timestamp_millis() >= reading.expires_at_ms
        {
            return None;
        }
        current(&reading.usage, wall_time).cloned()
    }
}

/// Gives the core this computer's Claude subscription usage, for the spawn
/// node to advertise while sharing is on (`Plugins::subscription_usage`).
pub fn install(
    mut plugins: agent_relay_node::relay::daemon::Plugins,
    config: &agent_relay_node::relay::daemon::Config,
) -> agent_relay_node::relay::daemon::Plugins {
    plugins.subscription_usage = Some(Arc::new(start(config.home.clone())));
    plugins
}

pub fn start(home: PathBuf) -> Snapshot {
    let snapshot = Snapshot::default();
    let shared = snapshot.clone();
    let spawned = std::thread::Builder::new()
        .name("subscription-usage".into())
        .spawn(move || {
            std::thread::sleep(FIRST_DELAY);
            let mut paused_until = None;
            loop {
                let login = || claude_login(&home, Utc::now().timestamp_millis());
                shared.tick(
                    Instant::now(),
                    &mut paused_until,
                    |generation| {
                        read_claude(login, fetch_claude_usage, || shared.requested(generation))
                    },
                    || shared.verify_cached_login(login),
                );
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

/// Claude Code's login, as far as this reading needs it.
#[cfg_attr(test, derive(Debug))]
#[derive(PartialEq)]
pub(crate) struct ClaudeLogin {
    token: String,
    pub(crate) plan: Option<String>,
    expires_at_ms: i64,
}

impl ClaudeLogin {
    fn token_digest(&self) -> [u8; 32] {
        Sha256::digest(self.token.as_bytes()).into()
    }
}

// Native Chat verification reuses the selected login without exposing its token.
impl crate::claude_chat_identity::provider::Login for ClaudeLogin {
    fn authorize(&self, request: ureq::Request) -> ureq::Request {
        request.set("Authorization", &format!("Bearer {}", self.token))
    }
    fn fingerprint(&self) -> [u8; 32] { self.token_digest() }
}

/// Why there is no Claude login to read with.
#[derive(Debug, PartialEq)]
pub(crate) enum NoLogin {
    /// Claude Code is not signed in here (or the Keychain may not be read):
    /// nothing is advertised.
    Missing,
    /// Signed in, but the token has expired.
    Expired,
    Unreadable,
}

pub(crate) enum FetchError {
    RateLimited,
    Unavailable,
}

fn read_claude(
    mut read_login: impl FnMut() -> Result<ClaudeLogin, NoLogin>,
    fetch: impl FnOnce(&ClaudeLogin) -> Result<Value, FetchError>,
    requested: impl Fn() -> bool,
) -> (Option<Reading>, bool) {
    let now = Utc::now();
    if !requested() {
        return (None, false);
    }
    let Ok(login) = read_login() else {
        return (None, false);
    };
    if !requested() || Utc::now().timestamp_millis() >= login.expires_at_ms {
        return (None, false);
    }
    let body = match fetch(&login) {
        Ok(body) => body,
        Err(FetchError::RateLimited) => return (None, true),
        Err(FetchError::Unavailable) => return (None, false),
    };
    let Some(windows) = claude_windows(&body) else {
        return (None, false);
    };
    if !requested() || !same_login(&login, read_login()) {
        return (None, false);
    }

    (
        Some(Reading {
            token_digest: login.token_digest(),
            expires_at_ms: login.expires_at_ms,
            login_checked_at: Instant::now(),
            usage: HarnessUsage {
                observed_at: Some(now),
                source: CLAUDE_SOURCE.into(),
                plan: login.plan,
                windows,
                ..HarnessUsage::default()
            },
        }),
        false,
    )
}

pub(crate) fn fetch_claude_usage(login: &ClaudeLogin) -> Result<Value, FetchError> {
    let response = ureq::AgentBuilder::new()
        .redirects(0)
        .timeout(REQUEST_TIMEOUT)
        .try_proxy_from_env(true)
        .build()
        .get(CLAUDE_USAGE_URL)
        .set("Authorization", &format!("Bearer {}", login.token))
        .set("anthropic-beta", CLAUDE_BETA)
        .set("Accept", "application/json")
        .call()
        .map_err(|error| match error {
            ureq::Error::Status(429, _) => FetchError::RateLimited,
            _ => FetchError::Unavailable,
        })?;
    response.into_json().map_err(|_| FetchError::Unavailable)
}

fn same_login(selected: &ClaudeLogin, current: Result<ClaudeLogin, NoLogin>) -> bool {
    current.as_ref() == Ok(selected)
}

/// Use Claude Code's credential file when present. Only a missing file
/// allows the macOS Keychain fallback, subject to Claude cloud consent.
fn claude_login(home: &Path, now_ms: i64) -> Result<ClaudeLogin, NoLogin> {
    use crate::history::probe::remote_sources::claude_cloud::credentials_path;
    select_claude_login(
        std::fs::read(credentials_path(home)),
        now_ms,
        keychain_login,
    )
}

fn select_claude_login(
    file: std::io::Result<Vec<u8>>,
    now_ms: i64,
    keychain: impl FnOnce() -> Option<Vec<u8>>,
) -> Result<ClaudeLogin, NoLogin> {
    match file {
        Ok(bytes) => parse_claude_login(&bytes, now_ms),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            parse_claude_login(&keychain().ok_or(NoLogin::Missing)?, now_ms)
        }
        Err(_) => Err(NoLogin::Unreadable),
    }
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

pub(crate) fn parse_claude_login(bytes: &[u8], now_ms: i64) -> Result<ClaudeLogin, NoLogin> {
    let value: Value = serde_json::from_slice(bytes).map_err(|_| NoLogin::Unreadable)?;
    let oauth = value.get("claudeAiOauth").ok_or(NoLogin::Unreadable)?;
    let token = oauth
        .get("accessToken")
        .and_then(Value::as_str)
        .filter(|token| !token.trim().is_empty())
        .ok_or(NoLogin::Unreadable)?;
    let expires = oauth
        .get("expiresAt")
        .and_then(Value::as_i64)
        .ok_or(NoLogin::Unreadable)?;
    if expires <= now_ms {
        return Err(NoLogin::Expired);
    }
    Ok(ClaudeLogin {
        token: token.to_string(),
        expires_at_ms: expires,
        plan: oauth
            .get("subscriptionType")
            .and_then(Value::as_str)
            .filter(|plan| matches!(*plan, "free" | "pro" | "max" | "team" | "enterprise"))
            .map(str::to_string),
    })
}

/// The windows in Claude's usage reply: each top-level object with a numeric
/// `utilization` (percent) and an optional `resets_at`. `None` when there is
/// none at all.
pub(crate) fn claude_windows(body: &Value) -> Option<Vec<UsageWindow>> {
    let mut windows = Vec::new();
    for (key, limit) in body.as_object()? {
        if limit.is_null()
            || !matches!(
                key.as_str(),
                "five_hour"
                    | "seven_day"
                    | "seven_day_opus"
                    | "seven_day_sonnet"
                    | "seven_day_oauth_apps"
                    | "seven_day_cowork"
            )
        {
            continue;
        }
        let used_percent = limit
            .get("utilization")?
            .as_f64()
            .filter(|used| (0.0..=100.0).contains(used))?;
        let resets_at = match limit.get("resets_at") {
            None | Some(Value::Null) => None,
            Some(reset) => Some(
                DateTime::parse_from_rfc3339(reset.as_str()?)
                    .ok()?
                    .with_timezone(&Utc),
            ),
        };
        windows.push(UsageWindow {
            window: claude_window_name(key),
            used_percent,
            resets_at,
            window_minutes: if key == "five_hour" {
                Some(300)
            } else {
                Some(7 * 24 * 60)
            },
        });
    }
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
                plan: Some("max".into()),
                expires_at_ms: 2000,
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
    fn expired_reset_and_old_no_reset_are_unknown() {
        let now = at("2026-11-30T09:00:00Z");
        let mut usage = HarnessUsage {
            observed_at: Some(now),
            windows: vec![UsageWindow {
                window: "weekly".into(),
                used_percent: 100.0,
                resets_at: None,
                window_minutes: None,
            }],
            ..HarnessUsage::default()
        };
        assert!(current(&usage, now).is_some());
        assert!(current(&usage, now + chrono::Duration::seconds(330)).is_none());
        assert!(current(&usage, now - chrono::Duration::seconds(1)).is_none());
        usage.windows[0].resets_at = Some(now);
        assert!(current(&usage, now).is_none());
        usage.windows[0].resets_at = None;
        usage.error = Some("synthetic failure".into());
        assert!(current(&usage, now).is_none());
        usage.error = None;
        usage.observed_at = None;
        assert!(current(&usage, now).is_none());
    }

    #[test]
    fn sign_out_switch_and_invalid_expiration_cannot_validate_a_reading() {
        let selected = parse_claude_login(
            br#"{"claudeAiOauth":{"accessToken":"old","expiresAt":2000}}"#,
            1000,
        )
        .unwrap();
        let switch = parse_claude_login(
            br#"{"claudeAiOauth":{"accessToken":"new","expiresAt":2000}}"#,
            1000,
        );
        assert!(!same_login(&selected, switch));
        assert!(!same_login(&selected, Err(NoLogin::Missing)));
        for bytes in [
            br#"{"claudeAiOauth":{"accessToken":"old"}}"#.as_slice(),
            br#"{"claudeAiOauth":{"accessToken":"old","expiresAt":"2000"}}"#.as_slice(),
        ] {
            assert_eq!(parse_claude_login(bytes, 1000), Err(NoLogin::Unreadable));
        }
    }

    #[test]
    fn an_invalid_selected_credential_does_not_fall_back_to_another_login() {
        let keychain = || panic!("selected file must not fall back");
        let expired = br#"{"claudeAiOauth":{"accessToken":"old","expiresAt":1000}}"#;
        assert_eq!(
            select_claude_login(Ok(expired.to_vec()), 1000, keychain),
            Err(NoLogin::Expired)
        );
        assert_eq!(
            select_claude_login(
                Err(std::io::ErrorKind::PermissionDenied.into()),
                1000,
                keychain
            ),
            Err(NoLogin::Unreadable)
        );
        let missing = Err(std::io::ErrorKind::NotFound.into());
        assert_eq!(
            select_claude_login(missing, 1000, || None),
            Err(NoLogin::Missing)
        );
    }

    #[test]
    fn a_cached_reading_is_discarded_when_the_login_changes() {
        let snapshot = Snapshot::default();
        snapshot.set_offered(&[claude::ID]);
        let generation = snapshot.begin(Instant::now(), None).unwrap();
        let fixture = |token: &str| ClaudeLogin {
            token: token.into(),
            plan: None,
            expires_at_ms: i64::MAX,
        };
        snapshot.finish(
            Instant::now(),
            generation,
            Some(Reading {
                usage: HarnessUsage::default(),
                token_digest: fixture("old").token_digest(),
                expires_at_ms: i64::MAX,
                login_checked_at: Instant::now(),
            }),
        );
        snapshot.verify_cached_login(|| Ok(fixture("old")));
        assert!(snapshot.state().reading.is_some());
        snapshot.verify_cached_login(|| Ok(fixture("new")));
        assert!(snapshot.state().reading.is_none());
        assert!(snapshot.begin(Instant::now(), None).is_some());
    }

    #[test]
    fn errors_and_login_changes_make_provider_data_unknown() {
        let login = |token: &str| ClaudeLogin {
            token: token.into(),
            plan: Some("max".into()),
            expires_at_ms: i64::MAX,
        };
        let limited = read_claude(
            || Ok(login("first")),
            |_| Err(FetchError::RateLimited),
            || true,
        );
        assert!(limited.0.is_none() && limited.1);
        let failed = read_claude(
            || Ok(login("first")),
            |_| Err(FetchError::Unavailable),
            || true,
        );
        assert!(failed.0.is_none() && !failed.1);
        let mut logins = [login("first"), login("second")].into_iter();
        let response = || json!({"five_hour": {"utilization": 50}});
        let switched = read_claude(
            || logins.next().ok_or(NoLogin::Missing),
            |_| Ok(response()),
            || true,
        );
        assert!(switched.0.is_none() && !switched.1);
        let (reading, _) = read_claude(|| Ok(login("first")), |_| Ok(response()), || true);
        let usage = reading.unwrap().usage;
        assert_eq!(usage.account, None);
        assert_eq!(usage.plan.as_deref(), Some("max"));
        assert_eq!(usage.windows[0].used_percent, 50.0);
        let cancelled = read_claude(
            || panic!("no login read after cancellation"),
            |_| panic!("no request after cancellation"),
            || false,
        );
        assert!(cancelled.0.is_none() && !cancelled.1);
    }

    #[test]
    fn a_backoff_never_returns_an_old_reading_or_schedules_a_retry() {
        let snapshot = Snapshot::default();
        snapshot.set_offered(&[claude::ID]);
        let now = Instant::now();
        let generation = snapshot.begin(now, None).unwrap();
        snapshot.finish(now, generation, None);
        let paused_until = now + RATE_LIMITED_PAUSE;
        assert!(snapshot.begin(now + INTERVAL, Some(paused_until)).is_none());
        assert!(snapshot.usage(claude::ID).is_none());
    }

    #[test]
    fn unrecognized_provider_fields_are_not_published() {
        let body = json!({
            "private@example.invalid": {"utilization": 100},
            "five_hour": {"utilization": 5, "resets_at": "invalid"}
        });
        assert!(claude_windows(&body).is_none());
        let login = parse_claude_login(
            br#"{"claudeAiOauth":{"accessToken":"old","expiresAt":2000,"subscriptionType":"private@example.invalid","accountUuid":"abc"}}"#,
            1000,
        ).unwrap();
        assert_eq!(login.plan, None);
    }

    #[test]
    fn demand_is_per_harness_and_reenable_discards_in_flight_reads() {
        let snapshot = Snapshot::default();
        let now = Instant::now();
        let codex = agent_relay_node::relay::harness::codex::ID;
        snapshot.set_offered(&[codex]);
        assert_eq!(snapshot.usage(codex), None);
        assert_eq!(snapshot.begin(now, None), None);
        assert_eq!(snapshot.usage(claude::ID), None);
        assert_eq!(snapshot.begin(now, None), None);
        snapshot.set_offered(&[claude::ID]);
        let generation = snapshot.begin(Instant::now(), None).unwrap();
        snapshot.set_offered(&[]);
        assert!(!snapshot.requested(generation));
        assert_eq!(snapshot.usage(claude::ID), None);
        snapshot.set_offered(&[claude::ID]);
        let next = snapshot.begin(Instant::now(), None).unwrap();
        assert_ne!(generation, next);
        snapshot.finish(
            Instant::now(),
            generation,
            Some(Reading {
                usage: HarnessUsage::default(),
                token_digest: [0; 32],
                expires_at_ms: 0,
                login_checked_at: Instant::now(),
            }),
        );
        assert!(snapshot.state().reading.is_none());
        snapshot.finish(Instant::now(), next, None);
        assert!(snapshot.state().reading.is_none());
    }

    #[test]
    fn a_fresh_claude_reading_is_served_and_codex_never_is() {
        let snapshot = Snapshot::default();
        snapshot.set_offered(&[claude::ID]);
        let generation = snapshot.begin(Instant::now(), None).unwrap();
        let usage = HarnessUsage {
            observed_at: Some(Utc::now()),
            source: CLAUDE_SOURCE.into(),
            windows: vec![UsageWindow {
                window: "five_hour".into(),
                used_percent: 40.0,
                resets_at: Some(Utc::now() + chrono::Duration::hours(1)),
                window_minutes: Some(300),
            }],
            ..HarnessUsage::default()
        };
        snapshot.finish(
            Instant::now(),
            generation,
            Some(Reading {
                usage,
                token_digest: [1; 32],
                expires_at_ms: i64::MAX,
                login_checked_at: Instant::now(),
            }),
        );
        let served = snapshot
            .usage(claude::ID)
            .expect("a fresh reading is served");
        assert_eq!(served.windows[0].used_percent, 40.0);
        assert_eq!(served.source, CLAUDE_SOURCE);
        let codex = agent_relay_node::relay::harness::codex::ID;
        assert_eq!(snapshot.usage(codex), None);
    }

    #[test]
    fn a_rate_limit_pauses_claude_for_thirty_minutes() {
        let snapshot = Snapshot::default();
        // Demand as a heartbeat at `at` would leave it.
        let ask = |at: Instant| snapshot.state().asked = Some(at);
        let start = Instant::now();
        let mut paused_until = None;
        ask(start);
        snapshot.tick(start, &mut paused_until, |_| (None, true), || {});
        assert_eq!(paused_until, Some(start + RATE_LIMITED_PAUSE));

        let mut refreshed = false;
        let due = start + INTERVAL + Duration::from_secs(1);
        ask(due);
        snapshot.tick(
            due,
            &mut paused_until,
            |_| {
                refreshed = true;
                (None, false)
            },
            || {},
        );
        assert!(!refreshed, "still paused once the interval has passed");

        let resumed = start + RATE_LIMITED_PAUSE + Duration::from_secs(1);
        ask(resumed);
        snapshot.tick(
            resumed,
            &mut paused_until,
            |_| {
                refreshed = true;
                (None, false)
            },
            || {},
        );
        assert!(refreshed, "asked again once the pause is over");
    }
}
