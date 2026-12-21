//! Which login a Claude Code or Codex agent Agent Relay spawns runs under
//! when its spawn names none: the shared, signed-in account with the most
//! usage left (`Plugins::spawn_account_chooser`).
//!
//! The core offers the shared logins it would accept by name (bare folder
//! names under the home folder) and waits a few seconds at most; whatever
//! this answers, it checks the login as it checks a named one, and anything
//! else leaves the spawn on the default login. A spawn that names an
//! account, and a fork, never get here.
//!
//! The usage is Settings' own (`account_usage`): a reading no older than
//! [`FRESH_FOR`] is used as it is; an older one is read again in the
//! background, and a spawn waits at most [`WAIT_AT_MOST`] for it. With no
//! reading in time, or none of the offered logins read, the spawn runs
//! under the default login.
//!
//! Scoring ([`pick`]): a login's headroom is what is left of its fullest
//! five-hour or weekly window (`100 − used`), ignoring a window it lacks.
//! A login over [`NEARLY_USED_UP`] in either window is passed over unless
//! every candidate is. The most headroom wins; a tie goes to the default
//! login, then to the folder name in order.
//!
//! Each harness has its own on/off setting, on unless turned off:
//! [`CLAUDE_SETTING`] and [`CODEX_SETTING`].

use crate::contract::account::{AccountUsageState, AccountsUsage};
use agent_relay_node::relay::agents::SettingsExtension;
use agent_relay_node::relay::harness::{claude, codex, HarnessId};
use agent_relay_node::relay::spawn::account::{AccountChooser, SpawnAccount};
use futures_util::future::BoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Claude: start agents on the account with the most usage left.
pub const CLAUDE_SETTING: &str = "spawn_account_most_usage_claude";
/// Codex: start agents on the account with the most usage left.
pub const CODEX_SETTING: &str = "spawn_account_most_usage_codex";
/// Where the settings are kept, in the app's data folder.
const FILE: &str = "spawn-account-choice.json";

/// A usage reading this recent is used without reading again.
pub const FRESH_FOR: Duration = Duration::from_secs(5 * 60);
/// The longest a spawn waits for a new reading.
pub const WAIT_AT_MOST: Duration = Duration::from_secs(2);
/// How often a waiting spawn looks for the new reading.
const POLL: Duration = Duration::from_millis(100);
/// A login used more than this, in percent, in either window is passed
/// over while another is not.
pub const NEARLY_USED_UP: f64 = 95.0;
/// The windows a login is scored on.
const WINDOWS: [&str; 2] = ["five_hour", "weekly"];

/// The settings file: each harness's choice, absent until the person sets it.
#[derive(Default, Serialize, Deserialize)]
struct Saved {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    claude: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    codex: Option<bool>,
}

/// One read-modify-write of the settings file at a time.
static FILE_LOCK: Mutex<()> = Mutex::new(());

/// `spawn_account_most_usage_claude` and `…_codex` in `settings.get` and
/// `settings.set`.
pub struct Setting {
    file: PathBuf,
}

impl Setting {
    pub fn new(app_data_dir: &Path) -> Setting {
        Setting {
            file: app_data_dir.join(FILE),
        }
    }

    /// A missing or unreadable file is the default: on.
    fn load(&self) -> Saved {
        std::fs::read(&self.file)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    /// Whether spawns of `provider` (`claude`, `codex`) start on the
    /// account with the most usage left.
    pub fn on(&self, provider: &str) -> bool {
        let saved = self.load();
        match provider {
            "claude" => saved.claude.unwrap_or(true),
            "codex" => saved.codex.unwrap_or(true),
            _ => false,
        }
    }

    fn save(&self, change: impl FnOnce(&mut Saved)) -> Result<(), String> {
        let _guard = FILE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut saved = self.load();
        change(&mut saved);
        let bytes = serde_json::to_vec_pretty(&saved).map_err(|_| SAVE_FAILED.to_string())?;
        let written = self
            .file
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .is_ok()
            && atomicwrites::AtomicFile::new(&self.file, atomicwrites::AllowOverwrite)
                .write(|f| std::io::Write::write_all(f, &bytes))
                .is_ok();
        written.then_some(()).ok_or_else(|| SAVE_FAILED.to_string())
    }
}

const SAVE_FAILED: &str = "The spawned agents' account setting could not be saved.";

impl SettingsExtension for Setting {
    fn get(&self) -> Map<String, Value> {
        let mut settings = Map::new();
        settings.insert(CLAUDE_SETTING.into(), json!(self.on("claude")));
        settings.insert(CODEX_SETTING.into(), json!(self.on("codex")));
        settings
    }

    fn set(&self, key: &str, value: &Value) -> Option<Result<(), String>> {
        if key != CLAUDE_SETTING && key != CODEX_SETTING {
            return None;
        }
        let Some(on) = value.as_bool() else {
            return Some(Err(format!("{key} must be true or false.")));
        };
        Some(self.save(|saved| match key {
            CLAUDE_SETTING => saved.claude = Some(on),
            _ => saved.codex = Some(on),
        }))
    }
}

/// Where the usage comes from: Settings' readings in production.
pub trait UsageSource: Send + Sync + 'static {
    /// The last reading, when no older than [`FRESH_FOR`]. Never waits.
    fn fresh(&self) -> Option<AccountsUsage>;
    /// Reads every account's usage again. Blocking: it may wait on Claude's
    /// usage endpoint and on Codex for each home.
    fn refresh(&self);
}

/// Settings' own readings (`account_usage`), shared with the Settings page.
pub struct SettingsUsage {
    home: PathBuf,
}

impl UsageSource for SettingsUsage {
    fn fresh(&self) -> Option<AccountsUsage> {
        crate::account_usage::cached(FRESH_FOR)
    }

    fn refresh(&self) {
        let _ = crate::account_usage::read(&self.home, false);
    }
}

/// The chooser the core asks (`AccountChooser`).
pub struct MostUsageLeft {
    home: PathBuf,
    setting: Setting,
    usage: Arc<dyn UsageSource>,
    /// A background reading is under way; another is not started.
    refreshing: Arc<AtomicBool>,
    wait: Duration,
}

impl MostUsageLeft {
    /// The chooser for logins under `home`, on while `setting` says so,
    /// reading usage from `usage`.
    pub fn new(home: PathBuf, setting: Setting, usage: impl UsageSource) -> MostUsageLeft {
        MostUsageLeft {
            home,
            setting,
            usage: Arc::new(usage),
            refreshing: Arc::new(AtomicBool::new(false)),
            wait: WAIT_AT_MOST,
        }
    }

    /// Starts one background reading unless one is under way.
    fn refresh_in_background(&self) {
        if self.refreshing.swap(true, Ordering::SeqCst) {
            return;
        }
        let (usage, refreshing) = (self.usage.clone(), self.refreshing.clone());
        let started = std::thread::Builder::new()
            .name("spawn-account-usage".into())
            .spawn(move || {
                usage.refresh();
                refreshing.store(false, Ordering::SeqCst);
            });
        if started.is_err() {
            self.refreshing.store(false, Ordering::SeqCst);
        }
    }
}

/// `claude` or `codex`, as usage readings name the provider; `None` for a
/// harness without logins to choose.
fn provider(harness: HarnessId) -> Option<&'static str> {
    if harness == claude::ID {
        Some("claude")
    } else if harness == codex::ID {
        Some("codex")
    } else {
        None
    }
}

impl AccountChooser for MostUsageLeft {
    fn choose(
        &self,
        harness: HarnessId,
        accounts: Vec<SpawnAccount>,
    ) -> BoxFuture<'static, Option<String>> {
        let Some(provider) = provider(harness).filter(|p| self.setting.on(p)) else {
            return Box::pin(async { None });
        };
        let fresh = self.usage.fresh();
        if fresh.is_none() {
            self.refresh_in_background();
        }
        let (usage, home, wait) = (self.usage.clone(), self.home.clone(), self.wait);
        Box::pin(async move {
            let reading = match fresh {
                Some(reading) => Some(reading),
                None => {
                    let deadline = Instant::now() + wait;
                    loop {
                        if let Some(reading) = usage.fresh() {
                            break Some(reading);
                        }
                        if Instant::now() >= deadline {
                            break None;
                        }
                        tokio::time::sleep(POLL).await;
                    }
                }
            };
            pick(provider, &accounts, &home, &reading?)
        })
    }
}

/// Gives the core the chooser and its settings.
pub fn install(
    mut plugins: agent_relay_node::relay::daemon::Plugins,
    config: &agent_relay_node::relay::daemon::Config,
) -> agent_relay_node::relay::daemon::Plugins {
    // Both read and write the same file; neither keeps state of its own.
    plugins
        .settings
        .push(Arc::new(Setting::new(&config.app_data_dir)));
    plugins.spawn_account_chooser = Some(Arc::new(MostUsageLeft::new(
        config.home.clone(),
        Setting::new(&config.app_data_dir),
        SettingsUsage {
            home: config.home.clone(),
        },
    )));
    plugins
}

/// One offered login with a usable reading.
struct Candidate<'a> {
    label: &'a str,
    default: bool,
    /// What is left of its fullest scored window, in tenths of a percent.
    headroom: i64,
    /// Its fullest scored window, in percent.
    fullest: f64,
}

/// Whether `a` and `b` name the same folder.
fn same_folder(a: &Path, b: &Path) -> bool {
    a == b
        || matches!(
            (std::fs::canonicalize(a), std::fs::canonicalize(b)),
            (Ok(a), Ok(b)) if a == b
        )
}

/// The label of the offered login of `provider` with the most usage left,
/// or `None` when none of them has a reading (the default login then).
/// `offered` names each by its bare folder name under `home`.
pub fn pick(
    provider: &str,
    offered: &[SpawnAccount],
    home: &Path,
    usage: &AccountsUsage,
) -> Option<String> {
    let candidates: Vec<Candidate> = offered
        .iter()
        .filter_map(|account| {
            let folder = home.join(&account.label);
            let reading = usage.accounts.iter().find(|reading| {
                reading.provider == provider && same_folder(Path::new(&reading.path), &folder)
            })?;
            // Signed in and read: anything else cannot be scored.
            if reading.state != AccountUsageState::Read {
                return None;
            }
            let fullest = reading
                .windows
                .iter()
                .filter(|window| WINDOWS.contains(&window.window.as_str()))
                .map(|window| window.used_percent.clamp(0.0, 100.0))
                .reduce(f64::max)?;
            Some(Candidate {
                label: &account.label,
                default: account.default,
                headroom: ((100.0 - fullest) * 10.0).round() as i64,
                fullest,
            })
        })
        .collect();
    let room = candidates.iter().any(|c| c.fullest <= NEARLY_USED_UP);
    candidates
        .into_iter()
        .filter(|candidate| !room || candidate.fullest <= NEARLY_USED_UP)
        .max_by(|a, b| {
            a.headroom
                .cmp(&b.headroom)
                .then(a.default.cmp(&b.default))
                // Earlier names win: the reverse order is "greater".
                .then(b.label.cmp(a.label))
        })
        .map(|best| best.label.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contract::account::{AccountUsage, AccountUsageWindow};

    fn window(name: &str, used: f64) -> AccountUsageWindow {
        AccountUsageWindow {
            window: name.into(),
            used_percent: used,
            resets_at_ms: None,
            window_minutes: None,
        }
    }

    fn reading(
        provider: &str,
        home: &Path,
        name: &str,
        state: AccountUsageState,
        windows: Vec<AccountUsageWindow>,
    ) -> AccountUsage {
        AccountUsage {
            provider: provider.into(),
            path: home.join(name).to_string_lossy().into_owned(),
            state,
            plan: None,
            email: None,
            windows,
        }
    }

    fn offered(names: &[&str]) -> Vec<SpawnAccount> {
        names
            .iter()
            .enumerate()
            .map(|(i, name)| SpawnAccount::new(PathBuf::from(name), i == 0, true))
            .collect()
    }

    fn read(home: &Path, logins: &[(&str, Vec<AccountUsageWindow>)]) -> AccountsUsage {
        AccountsUsage {
            accounts: logins
                .iter()
                .map(|(name, windows)| {
                    reading(
                        "claude",
                        home,
                        name,
                        AccountUsageState::Read,
                        windows.clone(),
                    )
                })
                .collect(),
        }
    }

    #[test]
    fn the_login_whose_fullest_window_has_the_most_left_wins() {
        let home = Path::new("/home/me");
        let usage = read(
            home,
            &[
                (
                    ".claude",
                    vec![window("five_hour", 10.0), window("weekly", 80.0)],
                ),
                (
                    ".claude-2",
                    vec![window("five_hour", 50.0), window("weekly", 40.0)],
                ),
                // Other windows are not scored.
                (
                    ".claude-3",
                    vec![window("five_hour", 60.0), window("weekly_opus", 1.0)],
                ),
            ],
        );
        let offered = offered(&[".claude", ".claude-2", ".claude-3"]);
        assert_eq!(
            pick("claude", &offered, home, &usage).as_deref(),
            Some(".claude-2")
        );
    }

    #[test]
    fn a_missing_window_is_ignored_and_a_login_without_either_is_not_scored() {
        let home = Path::new("/home/me");
        let usage = read(
            home,
            &[
                (".claude", vec![window("weekly", 70.0)]),
                (".claude-2", vec![window("five_hour", 20.0)]),
                (".claude-3", vec![window("weekly_opus", 0.0)]),
            ],
        );
        let offered = offered(&[".claude", ".claude-2", ".claude-3"]);
        assert_eq!(
            pick("claude", &offered, home, &usage).as_deref(),
            Some(".claude-2")
        );
    }

    #[test]
    fn a_nearly_used_up_login_is_passed_over_unless_every_one_is() {
        let home = Path::new("/home/me");
        // Over 95% weekly, though its five hours are unused: passed over
        // for a login with room.
        let usage = read(
            home,
            &[
                (
                    ".claude",
                    vec![window("five_hour", 0.0), window("weekly", 96.0)],
                ),
                (
                    ".claude-2",
                    vec![window("five_hour", 90.0), window("weekly", 10.0)],
                ),
            ],
        );
        let offered = offered(&[".claude", ".claude-2"]);
        assert_eq!(
            pick("claude", &offered, home, &usage).as_deref(),
            Some(".claude-2")
        );
        // Every one over: the most headroom still wins.
        let usage = read(
            home,
            &[
                (".claude", vec![window("five_hour", 99.0)]),
                (".claude-2", vec![window("weekly", 97.0)]),
            ],
        );
        assert_eq!(
            pick("claude", &offered, home, &usage).as_deref(),
            Some(".claude-2")
        );
    }

    #[test]
    fn a_tie_goes_to_the_default_then_to_the_folder_name() {
        let home = Path::new("/home/me");
        let same = || vec![window("five_hour", 30.0), window("weekly", 30.0)];
        let usage = read(
            home,
            &[
                (".claude", same()),
                (".claude-b", same()),
                (".claude-a", same()),
            ],
        );
        assert_eq!(
            pick(
                "claude",
                &offered(&[".claude", ".claude-b", ".claude-a"]),
                home,
                &usage
            )
            .as_deref(),
            Some(".claude")
        );
        // Without the default among the tied, the first name.
        assert_eq!(
            pick(
                "claude",
                &offered(&[".claude-x", ".claude-b", ".claude-a"]),
                home,
                &usage
            )
            .as_deref(),
            Some(".claude-a")
        );
    }

    #[test]
    fn signed_out_unread_unlisted_and_other_providers_logins_are_not_candidates() {
        let home = Path::new("/home/me");
        let low = || vec![window("five_hour", 1.0), window("weekly", 1.0)];
        let usage = AccountsUsage {
            accounts: vec![
                reading(
                    "claude",
                    home,
                    ".claude",
                    AccountUsageState::Read,
                    vec![window("five_hour", 70.0)],
                ),
                reading(
                    "claude",
                    home,
                    ".claude-2",
                    AccountUsageState::SignedOut,
                    low(),
                ),
                reading(
                    "claude",
                    home,
                    ".claude-3",
                    AccountUsageState::Unavailable,
                    low(),
                ),
                reading(
                    "claude",
                    home,
                    ".claude-4",
                    AccountUsageState::NeedsKeychainAccess,
                    low(),
                ),
                // Read, but not offered (not shared).
                reading("claude", home, ".claude-5", AccountUsageState::Read, low()),
                // Another provider's folder of the same name.
                reading("codex", home, ".claude-6", AccountUsageState::Read, low()),
            ],
        };
        let offered = offered(&[
            ".claude",
            ".claude-2",
            ".claude-3",
            ".claude-4",
            ".claude-6",
        ]);
        assert_eq!(
            pick("claude", &offered, home, &usage).as_deref(),
            Some(".claude")
        );
        // No reading of any offered login: the default login.
        assert_eq!(pick("claude", &offered[1..], home, &usage), None);
        assert_eq!(
            pick(
                "claude",
                &offered,
                home,
                &AccountsUsage { accounts: vec![] }
            ),
            None
        );
    }

    /// A usage source whose reading appears `after` a refresh starts.
    #[derive(Clone)]
    struct Fake(Arc<FakeUsage>);

    impl UsageSource for Fake {
        fn fresh(&self) -> Option<AccountsUsage> {
            self.0.fresh()
        }

        fn refresh(&self) {
            self.0.refresh()
        }
    }

    struct FakeUsage {
        reading: Mutex<Option<AccountsUsage>>,
        next: AccountsUsage,
        after: Duration,
        refreshes: std::sync::atomic::AtomicUsize,
    }

    impl FakeUsage {
        fn fresh(&self) -> Option<AccountsUsage> {
            self.reading.lock().unwrap().clone()
        }

        fn refresh(&self) {
            self.refreshes.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(self.after);
            *self.reading.lock().unwrap() = Some(self.next.clone());
        }
    }

    fn chooser(
        app_data: &Path,
        home: &Path,
        cached: Option<AccountsUsage>,
        after: Duration,
    ) -> (MostUsageLeft, Arc<FakeUsage>) {
        let next = read(
            home,
            &[
                (".claude", vec![window("five_hour", 60.0)]),
                (".claude-2", vec![window("five_hour", 5.0)]),
            ],
        );
        let usage = Arc::new(FakeUsage {
            reading: Mutex::new(cached),
            next,
            after,
            refreshes: Default::default(),
        });
        let mut chooser =
            MostUsageLeft::new(home.into(), Setting::new(app_data), Fake(usage.clone()));
        chooser.wait = Duration::from_millis(400);
        (chooser, usage)
    }

    #[tokio::test]
    async fn a_fresh_reading_is_used_without_reading_again() {
        let dir = tempfile::tempdir().unwrap();
        let home = Path::new("/home/me");
        let cached = read(
            home,
            &[
                (".claude", vec![window("five_hour", 1.0)]),
                (".claude-2", vec![window("five_hour", 50.0)]),
            ],
        );
        let (chooser, usage) = chooser(dir.path(), home, Some(cached), Duration::ZERO);
        let answer = chooser
            .choose(claude::ID, offered(&[".claude", ".claude-2"]))
            .await;
        assert_eq!(answer.as_deref(), Some(".claude"));
        assert_eq!(usage.refreshes.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn a_stale_reading_is_read_again_and_waited_for_briefly() {
        let dir = tempfile::tempdir().unwrap();
        let home = Path::new("/home/me");
        let (chooser, usage) = chooser(dir.path(), home, None, Duration::from_millis(50));
        let answer = chooser
            .choose(claude::ID, offered(&[".claude", ".claude-2"]))
            .await;
        assert_eq!(answer.as_deref(), Some(".claude-2"));
        assert_eq!(usage.refreshes.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn a_reading_that_is_not_ready_in_time_leaves_the_default_and_finishes_in_the_background()
    {
        let dir = tempfile::tempdir().unwrap();
        let home = Path::new("/home/me");
        let (chooser, usage) = chooser(dir.path(), home, None, Duration::from_millis(900));
        let started = Instant::now();
        let answer = chooser
            .choose(claude::ID, offered(&[".claude", ".claude-2"]))
            .await;
        assert_eq!(answer, None);
        assert!(started.elapsed() < Duration::from_millis(800));
        // A second spawn meanwhile starts no second reading.
        let _ = chooser
            .choose(claude::ID, offered(&[".claude", ".claude-2"]))
            .await;
        assert_eq!(usage.refreshes.load(Ordering::SeqCst), 1);
        // The reading lands for the next spawn.
        tokio::time::sleep(Duration::from_millis(600)).await;
        let answer = chooser
            .choose(claude::ID, offered(&[".claude", ".claude-2"]))
            .await;
        assert_eq!(answer.as_deref(), Some(".claude-2"));
    }

    #[tokio::test]
    async fn turned_off_or_another_harness_leaves_the_default_without_reading() {
        let dir = tempfile::tempdir().unwrap();
        let home = Path::new("/home/me");
        let (chooser, usage) = chooser(dir.path(), home, None, Duration::ZERO);
        let setting = Setting::new(dir.path());
        assert_eq!(setting.set(CLAUDE_SETTING, &json!(false)), Some(Ok(())));
        assert_eq!(
            chooser
                .choose(claude::ID, offered(&[".claude", ".claude-2"]))
                .await,
            None
        );
        assert_eq!(
            chooser
                .choose(
                    agent_relay_node::relay::harness::grok::ID,
                    offered(&[".grok", ".grok-2"])
                )
                .await,
            None
        );
        assert_eq!(usage.refreshes.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn the_core_gets_the_chooser_and_its_settings() {
        use agent_relay_node::relay::daemon::{Config, Plugins};
        let dir = tempfile::tempdir().unwrap();
        let config = Config {
            paths: agent_relay_node::relay::paths::CorePaths::for_socket(
                dir.path().join("core.sock"),
            )
            .unwrap(),
            home: dir.path().to_path_buf(),
            app_data_dir: dir.path().join("app-data"),
            env: Default::default(),
            version: "0.0.0-test".into(),
            host_name: "Test Desk.local".into(),
            rediscover_every: Duration::from_secs(3600),
            push_timing: Default::default(),
            delivery_timing: Default::default(),
        };
        let plugins = install(Plugins::default(), &config);
        assert!(plugins.spawn_account_chooser.is_some());
        let settings: Map<String, Value> = plugins
            .settings
            .iter()
            .flat_map(|extension| extension.get())
            .collect();
        assert_eq!(settings[CLAUDE_SETTING], true);
        assert_eq!(settings[CODEX_SETTING], true);
    }

    #[test]
    fn each_harness_setting_is_on_until_turned_off() {
        let dir = tempfile::tempdir().unwrap();
        let setting = Setting::new(dir.path());
        let get = setting.get();
        assert_eq!(get[CLAUDE_SETTING], true);
        assert_eq!(get[CODEX_SETTING], true);
        assert_eq!(setting.set(CODEX_SETTING, &json!(false)), Some(Ok(())));
        assert!(setting.on("claude"));
        assert!(!setting.on("codex"));
        assert_eq!(Setting::new(dir.path()).get()[CODEX_SETTING], false);
        assert!(matches!(
            setting.set(CLAUDE_SETTING, &json!("on")),
            Some(Err(_))
        ));
        assert_eq!(setting.set("contractor_access", &json!(true)), None);
    }
}
