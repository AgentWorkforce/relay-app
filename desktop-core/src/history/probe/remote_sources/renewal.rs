//! Having Claude Code renew its own expired login.
//!
//! Claude Code's access token lasts about eight hours, and only Claude Code
//! renews it, when it runs. Where nobody runs it, cloud sessions stop. So
//! when a listing found the login expired, Agent Relay asks Claude Code to
//! make one small request ([`run`]); Claude Code renews its login on the way
//! and writes it itself, and the next listing reads it. Agent Relay never
//! refreshes, copies or writes the login, and reads only what every pass
//! reads of it.
//!
//! What has to hold, all of it checked again for every run:
//!
//! - the last listing recorded [`EXPIRED`](claude_cloud::EXPIRED), and the
//!   login, read again just before the run, still is (present, its own
//!   `expiresAt` past). Any other reason, and nothing runs; nothing runs
//!   before expiry;
//! - the person left it on ([`setting`]), Claude Code cloud sessions are on
//!   and `~/.claude` is shared, the install is signed in, its uploads are
//!   not paused and the operator policy does not withhold them
//!   ([`allowed`]). These are looked at during the run too, which is stopped
//!   when one ends;
//! - no Keychain question could come up: the login keychain is unlocked and
//!   the item lets the `security` tool Claude Code uses read it
//!   ([`quiet_for_claude_code`](claude_cloud::KeychainSource));
//! - the budget allows it ([`state`]), which is written down before the run,
//!   so a crash or a restart never earns another;
//! - no other process is at it (a lock file, held for the whole attempt).
//!
//! It worked when the login read afterwards is unexpired and not the one
//! that had expired, whatever the run's exit code and however often the
//! Keychain item was rewritten. An episode is one expired login, known by
//! the `expiresAt` the existing reader parses, so a rewrite that renews
//! nothing is still the same episode.
//!
//! macOS only, because only there can a `claude` be verified as Anthropic's
//! before it is run ([`crate::claude_locator::launch`]). Elsewhere the
//! setting is reported unavailable and nothing is ever run.
use super::{claude_cloud, claude_login_shared, last_enumeration, now_ms, Host};
use super::{CLAUDE_WEB_CONNECTOR, ENUMERATE_INTERVAL};
use crate::claude_locator::launch::may_launch;
use crate::history::{delivery, delivery_status, operator_policy};
use agent_relay_node::platform::fs as private_fs;
use agent_relay_node::relay::claude_dirs;
use run::Ran;
use state::Budget;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

mod run;
pub(crate) mod setting;
mod state;
#[cfg(all(test, unix))]
mod tests;

/// Whether this platform can do it.
pub(crate) const SUPPORTED: bool = cfg!(target_os = "macos");
/// What the status says meanwhile, in place of the expired sign-in.
pub(crate) const RENEWING: &str =
    "Claude Code is renewing its sign-in. Cloud sessions resume when it finishes";
/// The folder under `~/.agentworkforce` everything here is kept in. One per
/// person, not per install or build, so several share one budget.
const FOLDER: &str = "claude-sign-in-renewal";
/// How long after a listing the first attempt has to start before the
/// status stops expecting it.
const GRACE_MS: i64 = 2 * 60 * 1000;
/// How long the login is waited for after a run: a busy Keychain, not the
/// run, is all that can still delay it.
const READ_AFTER: Duration = Duration::from_secs(15);

fn folder(home: &Path) -> PathBuf {
    home.join(".agentworkforce").join(FOLDER)
}

/// What runs Claude Code: the verified one, or a test's.
trait Runner {
    fn run(&self, home: &Path, folder: &Path, stop: &dyn Fn() -> bool) -> Ran;
}

/// When the last listing found the login expired, if it did.
fn expired_at(db: &Path) -> Option<i64> {
    last_enumeration(db)
        .connectors
        .iter()
        .find(|connector| connector.connector == CLAUDE_WEB_CONNECTOR)
        .filter(|connector| connector.reason.as_deref() == Some(claude_cloud::EXPIRED))
        .map(|connector| connector.at_ms)
}

/// Whether the person and their organization allow a run for the install in
/// `directory` now. Anything that cannot be read is no.
fn allowed(directory: &Path, home: &Path, app_data: &Path) -> bool {
    let env = |key: &str| std::env::var(key).ok();
    setting::on(&env, home)
        && !claude_cloud::overridden()
        && claude_dirs::cloud_sessions_on(&env, home)
        && claude_login_shared(home)
        && uploading(directory, app_data)
}

/// Signed in to Agent Relay, with uploads running: not paused, blocked,
/// withheld by the operator policy, or in the middle of a sharing change.
fn uploading(directory: &Path, app_data: &Path) -> bool {
    let absent = [
        "signed-out.json",
        "sharing-change.json",
        "session-reset-pending.json",
    ];
    if absent.iter().any(|name| directory.join(name).exists()) {
        return false;
    }
    let Ok(config) = delivery_status::read_config(directory) else {
        return false;
    };
    operator_policy::upload_hold(app_data, &config.workspace_id)
        != operator_policy::UploadHold::Blocked
        && delivery::open_db_readonly(&directory.join("history.db"))
            .and_then(|conn| delivery::job_state(&conn, &config.job_id))
            .is_ok_and(|state| state == "active")
}

/// One look, after a listing. True when the login was renewed.
pub(super) fn tick(host: &Host, db: &Path, stopped: &dyn Fn() -> bool) -> bool {
    if !SUPPORTED || !may_launch() || !host.claude {
        return false;
    }
    let app_data = crate::history::retention::app_data_dir();
    tick_with(host, db, &app_data, &run::ClaudeCode, &now_ms, stopped)
}

/// Has Claude Code renew its own expired login, when the last listing on
/// `db` found it expired and everything allows it. True when
/// the login was renewed: list again.
pub fn renew_claude_login(db: &Path, home: &Path, stopped: &dyn Fn() -> bool) -> bool {
    tick(&Host::system(home, db), db, stopped)
}

fn tick_with(
    host: &Host,
    db: &Path,
    app_data: &Path,
    runner: &dyn Runner,
    now: &dyn Fn() -> i64,
    stopped: &dyn Fn() -> bool,
) -> bool {
    let (Some(listed), Some(directory)) = (expired_at(db), db.parent()) else {
        return false;
    };
    if stopped() || !allowed(directory, host.home, app_data) {
        return false;
    }
    let kept = folder(host.home);
    // Held until the attempt is over; another process leaves it to this one.
    let Some(_lock) = state::lock(&kept) else {
        return false;
    };
    let Some(mut state) = state::load(&kept) else {
        return false;
    };
    if !state.due_a_look(listed, now()) {
        return false;
    }
    // Read afresh: whatever else renews Claude Code's login (a chat the
    // person started) may have since the listing.
    let Some(expired) = still_expired(host, now()) else {
        state.looked(now());
        state::save(&kept, &state);
        return false;
    };
    let allowed_now = state.begin(expired, now()) == Budget::Allowed;
    let quiet = allowed_now && host.keychain.source().quiet_for_claude_code();
    if !quiet {
        state.looked(now());
        if allowed_now {
            state.skipped(now());
        }
        state::save(&kept, &state);
        return false;
    }
    let Some(cwd) = run::empty_folder(&kept) else {
        return false;
    };
    state.started(now());
    if !state::save(&kept, &state) {
        let _ = std::fs::remove_dir(&cwd);
        return false;
    }
    let last_look = std::cell::Cell::new(Instant::now());
    let stop = || {
        if stopped() {
            return true;
        }
        if last_look.get().elapsed() < Duration::from_secs(1) {
            return false;
        }
        last_look.set(Instant::now());
        !allowed(directory, host.home, app_data)
    };
    let ran = runner.run(host.home, &cwd, &stop);
    let _ = std::fs::remove_dir_all(&cwd);
    if ran == Ran::NotLaunched {
        state.not_launched(now());
        state::save(&kept, &state);
        return false;
    }
    let renewed = ran != Ran::Stopped && renewed(host, expired, now, stopped);
    state.finished(renewed, now());
    state::save(&kept, &state);
    renewed
}

/// When the login expired, if it is there and has: read now, never from a
/// kept answer.
fn still_expired(host: &Host, now_ms: i64) -> Option<i64> {
    host.keychain.forget();
    match claude_cloud::current(host.home, &host.keychain, now_ms) {
        claude_cloud::Current::Expired(at) => Some(at),
        _ => None,
    }
}

/// Whether the login is now unexpired and another than the one that expired
/// at `expired`. A changed item proves nothing: only this does.
fn renewed(host: &Host, expired: i64, now: &dyn Fn() -> i64, stopped: &dyn Fn() -> bool) -> bool {
    let until = Instant::now() + READ_AFTER;
    loop {
        host.keychain.forget();
        match claude_cloud::current(host.home, &host.keychain, now()) {
            claude_cloud::Current::Fresh(at) => return at != Some(expired),
            claude_cloud::Current::NotRead(why)
                if why == claude_cloud::KEYCHAIN_WAITING
                    && !stopped()
                    && Instant::now() < until =>
            {
                std::thread::sleep(Duration::from_millis(100));
            }
            _ => return false,
        }
    }
}

/// Whether, for the install in `directory` whose listing at `listed_ms`
/// found the login expired (the last that worked was at `worked_ms`), an
/// attempt is running, or starts or is retried soon: nothing for the person
/// to do yet. Reads no login.
pub(crate) fn pending(directory: &Path, listed_ms: i64, worked_ms: i64) -> bool {
    if !SUPPORTED || !may_launch() {
        return false;
    }
    let Ok(home) = agent_relay_node::relay::paths::home() else {
        return false;
    };
    let app_data = crate::history::retention::app_data_dir();
    let at = [listed_ms, worked_ms, now_ms()];
    pending_with(directory, &home, &app_data, at)
}

fn pending_with(
    directory: &Path,
    home: &Path,
    app_data: &Path,
    [listed, worked, now]: [i64; 3],
) -> bool {
    state::load(&folder(home)).is_some_and(|state| state.pending(listed, worked, now))
        && allowed(directory, home, app_data)
}

/// The ids of Claude Code sessions in `registry` that a renewal under
/// `kept` (`~/.agentworkforce`) is running: the sessions whose folder is
/// the renewal's own. Claude Code publishes a record of every session it
/// runs, this one too, and it is nobody's chat.
pub(crate) fn running_sessions(kept: &Path, registry: &Path) -> Vec<String> {
    let Ok(cwd) = std::fs::canonicalize(kept.join(FOLDER).join(run::CWD)) else {
        return Vec::new();
    };
    std::fs::read_dir(registry)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.path().extension().is_some_and(|e| e == "json"))
        .filter_map(|entry| std::fs::read(entry.path()).ok())
        .filter_map(|bytes| {
            let record: serde_json::Value = serde_json::Deserializer::from_slice(&bytes)
                .into_iter()
                .next()?
                .ok()?;
            let there = std::fs::canonicalize(record["cwd"].as_str()?).ok()?;
            (there == cwd).then(|| record["sessionId"].as_str().map(str::to_string))?
        })
        .collect()
}

/// `~/.agentworkforce/claude-sign-in-renewal`, private to this user and no
/// link.
fn private_folder(path: &Path) -> Option<()> {
    private_fs::create_private_dir_all(path).ok()?;
    let meta = std::fs::symlink_metadata(path).ok()?;
    let ours = meta.file_type().is_dir() && private_fs::owned_by_current_user(&meta);
    ours.then(|| private_fs::set_mode(path, 0o700).ok())?
}
