//! No test here runs, or could run, Claude Code: every run is a fake runner
//! or a fake executable, and [`tick`] refuses in a test build.
use super::super::claude_cloud::tests::credentials;
use super::super::tests::{bare_home, ClaudeStub, EnvGuard, ENV_LOCK};
use super::super::{enumerate_with, mark_enumerated, ConnectorReport, Enumeration};
use super::state::State;
use super::*;
use crate::claude_keychain::ReadError;
use crate::claude_locator::launch::tests::{signing, start};
use crate::claude_locator::launch::Launched;
use crate::history::delivery_status::status::tests::install;
use std::cell::{Cell, RefCell};
use std::os::unix::fs::PermissionsExt;
use std::sync::{Arc, Mutex};

const HOUR: i64 = 60 * 60 * 1000;
const MINUTE: i64 = 60 * 1000;

/// A login in the Keychain: what it holds, when it was last written, and
/// how it answers. A read that would show a prompt is counted.
struct Item {
    secret: Mutex<Result<String, ReadError>>,
    written: Mutex<i64>,
    quiet: Mutex<bool>,
    reads: Mutex<u32>,
    prompts: Mutex<u32>,
}

impl claude_cloud::KeychainSource for Item {
    fn present(&self) -> bool {
        true
    }
    fn read(&self, interactive: bool) -> Result<Vec<u8>, ReadError> {
        *self.reads.lock().unwrap() += 1;
        *self.prompts.lock().unwrap() += u32::from(interactive);
        self.secret.lock().unwrap().clone().map(String::into_bytes)
    }
    fn modified_ms(&self) -> Option<i64> {
        Some(*self.written.lock().unwrap())
    }
    fn quiet_for_claude_code(&self) -> bool {
        *self.quiet.lock().unwrap()
    }
}

/// A runner that does `act` in place of Claude Code, and counts.
struct Acts<'a> {
    runs: Cell<u32>,
    act: &'a dyn Fn(&Path, &dyn Fn() -> bool) -> Ran,
}

impl Runner for Acts<'_> {
    fn run(&self, _home: &Path, folder: &Path, stop: &dyn Fn() -> bool) -> Ran {
        self.runs.set(self.runs.get() + 1);
        (self.act)(folder, stop)
    }
}

/// A signed-in install with cloud sessions on, whose Keychain login expired
/// an hour ago and whose last listing said so.
struct Case {
    _env: Vec<EnvGuard>,
    home: tempfile::TempDir,
    install: tempfile::TempDir,
    app_data: tempfile::TempDir,
    item: Arc<Item>,
    keychain: claude_cloud::Keychain,
    now: Cell<i64>,
    expired: i64,
    _lock: std::sync::MutexGuard<'static, ()>,
}

impl Case {
    fn new() -> Case {
        let lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (home, env) = bare_home();
        std::fs::create_dir_all(home.path().join(".claude")).unwrap();
        let now = now_ms();
        let expired = now - HOUR;
        let item = Arc::new(Item {
            secret: Mutex::new(Ok(credentials(expired))),
            written: Mutex::new(expired - 8 * HOUR),
            quiet: Mutex::new(true),
            reads: Mutex::new(0),
            prompts: Mutex::new(0),
        });
        let case = Case {
            _env: env,
            home,
            install: install(&[]),
            app_data: tempfile::tempdir().unwrap(),
            keychain: claude_cloud::Keychain::new(item.clone()),
            item,
            now: Cell::new(now),
            expired,
            _lock: lock,
        };
        case.listed("failed", Some(claude_cloud::EXPIRED));
        case
    }

    fn db(&self) -> PathBuf {
        self.install.path().join("history.db")
    }

    fn host(&self) -> Host<'_> {
        Host {
            home: self.home.path(),
            data_dir: self.install.path().to_path_buf(),
            keychain: self.keychain.clone(),
            claude: true,
        }
    }

    /// A listing now, with that result for Claude.
    fn listed(&self, state: &str, reason: Option<&str>) {
        let mut report = Enumeration {
            connectors: vec![ConnectorReport {
                connector: CLAUDE_WEB_CONNECTOR.into(),
                state: state.into(),
                sessions: 0,
                reason: reason.map(str::to_string),
                at_ms: self.now.get(),
                last_success_ms: None,
            }],
            version: None,
        };
        mark_enumerated(&self.db(), &mut report).unwrap();
    }

    fn login(&self, expires: i64) {
        *self.item.secret.lock().unwrap() = Ok(credentials(expires));
        *self.item.written.lock().unwrap() = self.now.get();
    }

    fn tick(&self, runner: &dyn Runner) -> bool {
        tick_with(
            &self.host(),
            &self.db(),
            self.app_data.path(),
            runner,
            &|| self.now.get(),
            &|| false,
        )
    }

    /// A listing that still fails, then a look.
    fn pass(&self, runner: &dyn Runner) -> bool {
        self.listed("failed", Some(claude_cloud::EXPIRED));
        self.tick(runner)
    }

    fn pending(&self) -> bool {
        let at = [expired_at(&self.db()).unwrap_or_default(), 0, self.now.get()];
        pending_with(
            self.install.path(),
            self.home.path(),
            self.app_data.path(),
            at,
        )
    }

    fn state(&self) -> State {
        state::load(&folder(self.home.path())).unwrap()
    }

    /// No run, and no attempt counted.
    fn runs_nothing(&self, why: &str) {
        let runner = does_nothing();
        assert!(!self.tick(&runner), "{why}");
        assert_eq!(runner.runs.get(), 0, "{why}");
        assert_eq!(self.state().attempts_today(), 0, "{why}");
    }

    fn set(&self, name: &str, contents: &str) {
        std::fs::write(self.install.path().join(name), contents).unwrap();
    }
}

fn does_nothing() -> Acts<'static> {
    Acts {
        runs: Cell::new(0),
        act: &|_, _| Ran::Ended,
    }
}

#[test]
fn an_expired_login_is_renewed_by_one_run_and_listed() {
    let case = Case::new();
    let api = ClaudeStub::start(false);
    let _base = EnvGuard::set("RELAYHISTORY_CLAUDE_API_BASE_URL", api.url());
    assert!(case.pending(), "an attempt is about to be made");
    let (during, inside) = (Cell::new(false), RefCell::new(PathBuf::new()));
    let act = |cwd: &Path, _: &dyn Fn() -> bool| {
        during.set(case.pending());
        *inside.borrow_mut() = cwd.to_path_buf();
        assert_eq!(std::fs::read_dir(cwd).unwrap().count(), 0);
        let mode = std::fs::metadata(cwd).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
        case.now.set(case.now.get() + 20_000);
        case.login(now_ms() + 8 * HOUR);
        Ran::Ended
    };
    let runner = Acts {
        runs: Cell::new(0),
        act: &act,
    };
    assert!(case.tick(&runner));
    assert!(during.get(), "the sign-in is not offered during the run");
    assert!(!inside.borrow().exists(), "the run's folder is removed");
    assert_eq!(*case.item.prompts.lock().unwrap(), 0);
    let report = enumerate_with(&case.host(), &case.db(), || false)
        .unwrap()
        .expect("listed at once");
    assert_eq!(report.connectors[0].state, "listed");
    assert_eq!(report.connectors[0].sessions, 1);
    assert!(!case.tick(&runner));
    assert_eq!(runner.runs.get(), 1);
}

#[test]
fn a_run_that_does_nothing_is_retried_less_often_and_then_given_up_on() {
    let case = Case::new();
    let runner = does_nothing();
    let mut waits = Vec::new();
    let mut last = case.now.get();
    // A listing every five minutes for six hours, then every hour of a day.
    for pass in 0..6 * 12 + 24 {
        let before = runner.runs.get();
        assert!(!case.pass(&runner));
        if runner.runs.get() > before {
            waits.push((case.now.get() - last) / MINUTE);
            last = case.now.get();
            // A restart changes nothing: the state is read from disk.
            assert!(!case.pass(&runner));
            assert_eq!(runner.runs.get(), before + 1);
        }
        let step = if pass < 6 * 12 { 5 * MINUTE } else { HOUR };
        case.now.set(case.now.get() + step);
    }
    assert_eq!(waits, [0, 10, 40, 160]);
    assert_eq!(runner.runs.get(), state::PER_EPISODE);
    assert!(!case.pending(), "given up: the sign-in is offered");
}

#[test]
fn the_sign_in_is_offered_only_when_no_retry_is_near() {
    let case = Case::new();
    let runner = does_nothing();
    case.pass(&runner);
    assert!(case.pending(), "retried in ten minutes");
    case.now.set(case.now.get() + 10 * MINUTE);
    let act = |_: &Path, _: &dyn Fn() -> bool| {
        assert!(case.pending(), "running, however far away the next one is");
        Ran::Ended
    };
    let second = Acts {
        runs: Cell::new(0),
        act: &act,
    };
    case.pass(&second);
    assert_eq!(second.runs.get(), 1);
    assert!(!case.pending(), "the next retry is forty minutes away");
    case.now.set(case.now.get() + 30 * MINUTE);
    assert!(case.pending(), "the next retry is ten minutes away");
    // Nobody made it: not pending forever.
    case.now.set(case.now.get() + 20 * MINUTE);
    assert!(!case.pending());
}

#[test]
fn a_crash_during_the_run_never_earns_another() {
    let case = Case::new();
    let runner = Acts {
        runs: Cell::new(0),
        act: &|_, _| panic!("the process stops here"),
    };
    for _ in 0..20 {
        let pass = std::panic::AssertUnwindSafe(|| case.pass(&runner));
        let _ = std::panic::catch_unwind(pass);
        case.now.set(case.now.get() + 10_000);
    }
    assert_eq!(runner.runs.get(), 1);
    assert_eq!(case.state().attempts_today(), 1);
    // A crash every time still ends with the episode's few attempts.
    for _ in 0..24 {
        let pass = std::panic::AssertUnwindSafe(|| case.pass(&runner));
        let _ = std::panic::catch_unwind(pass);
        case.now.set(case.now.get() + HOUR);
    }
    assert_eq!(runner.runs.get(), state::PER_EPISODE);
}

#[test]
fn a_day_has_only_so_many_runs_whatever_expires() {
    let case = Case::new();
    let mut expired = case.expired;
    let runner = does_nothing();
    let mut runs = Vec::new();
    // Every listing finds another login that just expired.
    for _ in 0..3 * 24 * 2 {
        expired += 1;
        case.login(expired);
        let before = runner.runs.get();
        case.pass(&runner);
        if runner.runs.get() > before {
            runs.push(case.now.get());
        }
        case.now.set(case.now.get() + 30 * MINUTE);
    }
    for start in &runs {
        let day = runs.iter().filter(|at| (0..24 * HOUR).contains(&(*at - start)));
        assert!(day.count() <= state::PER_DAY);
    }
    assert_eq!(runs.len(), 3 * state::PER_DAY);
}

#[test]
fn a_rewrite_that_renews_nothing_is_no_new_episode_and_no_success() {
    let case = Case::new();
    let act = |_: &Path, _: &dyn Fn() -> bool| {
        case.login(case.expired);
        Ran::Ended
    };
    let runner = Acts {
        runs: Cell::new(0),
        act: &act,
    };
    assert!(!case.pass(&runner), "a rewritten item is not a renewed login");
    // Claude Code rewrites it every few seconds, the same expired login in
    // it, or an older one.
    for n in 0..30 {
        case.now.set(case.now.get() + 10_000);
        case.login(case.expired - (n % 2) * HOUR);
        assert!(!case.pass(&runner));
    }
    assert_eq!(runner.runs.get(), 1);
}

#[test]
fn rewrites_of_an_expired_login_are_not_listed_again() {
    let case = Case::new();
    let api = ClaudeStub::start(false);
    let _base = EnvGuard::set("RELAYHISTORY_CLAUDE_API_BASE_URL", api.url());
    let list = || enumerate_with(&case.host(), &case.db(), || false).unwrap();
    std::fs::remove_file(super::super::marker(&case.db())).unwrap();
    let report = list().expect("none was recorded");
    assert_eq!(
        report.connectors[0].reason.as_deref(),
        Some(claude_cloud::EXPIRED)
    );
    for _ in 0..5 {
        case.now.set(case.now.get() + 60_000);
        case.login(case.expired);
        let reads = *case.item.reads.lock().unwrap();
        // However often it is looked at, each rewrite is read once.
        for _ in 0..5 {
            assert_eq!(list(), None);
            // Also once the answer it was read from is no longer kept.
            case.keychain.forget();
        }
        assert_eq!(*case.item.reads.lock().unwrap(), reads + 1);
    }
    assert_eq!(api.requests(), 0);
    case.now.set(case.now.get() + 60_000);
    case.login(now_ms() + 8 * HOUR);
    assert_eq!(list().expect("renewed").connectors[0].state, "listed");
}

#[test]
fn a_login_renewed_elsewhere_runs_nothing() {
    let case = Case::new();
    // After the listing, and after a kept answer of the expired one.
    let _ = claude_cloud::current(case.home.path(), &case.keychain, now_ms());
    *case.item.secret.lock().unwrap() = Ok(credentials(now_ms() + 8 * HOUR));
    case.runs_nothing("renewed by a chat");
}

#[test]
fn only_an_expired_login_is_renewed() {
    let case = Case::new();
    for reason in [
        claude_cloud::UNREADABLE,
        claude_cloud::NOT_SIGNED_IN,
        claude_cloud::DESKTOP_APP_NOT_ENOUGH,
        claude_cloud::FOLDER_NOT_SHARED,
        claude_cloud::KEYCHAIN_DENIED,
        claude_cloud::KEYCHAIN_REFRESHED,
        claude_cloud::KEYCHAIN_LOCKED,
        claude_cloud::KEYCHAIN_WAITING,
        claude_cloud::PREPARE_FAILED,
        claude_cloud::OLD_EXPIRED,
        claude_cloud::OLD_UNREADABLE,
        "Claude.ai cloud-session sync failed (CONNECTOR_FAILURE). Agent Relay will try again automatically",
    ] {
        for state in ["failed", "unavailable"] {
            case.listed(state, Some(reason));
            case.runs_nothing(reason);
        }
    }
    case.listed("listed", None);
    case.runs_nothing("listed");
    // And the login itself has to be expired, whatever the listing said:
    // claude.ai refusing a token whose time has not come included.
    case.listed("failed", Some(claude_cloud::EXPIRED));
    for (login, why) in [
        (credentials(now_ms() + 1), "not expired yet"),
        (credentials(now_ms() + HOUR), "refused by claude.ai"),
        (
            r#"{"claudeAiOauth":{"accessToken":"t"}}"#.into(),
            "says no expiry",
        ),
        (r#"{"mcpOAuth":{}}"#.into(), "unreadable"),
    ] {
        *case.item.secret.lock().unwrap() = Ok(login);
        case.now.set(now_ms() - 5);
        case.listed("failed", Some(claude_cloud::EXPIRED));
        case.runs_nothing(why);
    }
    for code in [-25337, -25293] {
        *case.item.secret.lock().unwrap() = Err(ReadError {
            code: Some(code),
            locked: false,
        });
        case.now.set(case.now.get() + 60_000);
        case.listed("failed", Some(claude_cloud::EXPIRED));
        case.runs_nothing("Keychain refused");
    }
    assert_eq!(*case.item.prompts.lock().unwrap(), 0);
}

#[test]
fn an_expired_file_is_renewed_where_there_is_no_keychain_item() {
    let case = Case::new();
    let file = case.home.path().join(".claude/.credentials.json");
    std::fs::write(&file, credentials(case.expired)).unwrap();
    struct FileOnly;
    impl claude_cloud::KeychainSource for FileOnly {
        fn present(&self) -> bool {
            false
        }
        fn read(&self, _: bool) -> Result<Vec<u8>, ReadError> {
            panic!("there is no item")
        }
        fn quiet_for_claude_code(&self) -> bool {
            true
        }
    }
    let host = Host {
        keychain: claude_cloud::Keychain::new(Arc::new(FileOnly)),
        ..case.host()
    };
    let act = |_: &Path, _: &dyn Fn() -> bool| {
        std::fs::write(&file, credentials(now_ms() + 8 * HOUR)).unwrap();
        Ran::Ended
    };
    let runner = Acts {
        runs: Cell::new(0),
        act: &act,
    };
    let now = || case.now.get();
    let app_data = case.app_data.path();
    assert!(tick_with(&host, &case.db(), app_data, &runner, &now, &|| false));
    assert_eq!(runner.runs.get(), 1);
}

#[test]
fn nothing_runs_unless_everything_is_on() {
    use agent_relay_node::relay::claude_dirs::ClaudeDirs;
    let case = Case::new();
    let home = case.home.path();
    let env = |key: &str| std::env::var(key).ok();
    let off = |why: &str| {
        assert!(!case.pending(), "{why}: nothing is said to be under way");
        case.runs_nothing(why);
    };
    assert!(case.pending());

    setting::set(&env, home, false).unwrap();
    off("the setting is off");
    let choice = home.join(".agentworkforce/relay/claude-sign-in-renewal.json");
    std::fs::write(&choice, "{").unwrap();
    off("the setting cannot be read");
    setting::set(&env, home, true).unwrap();

    let dirs = ClaudeDirs::from_env(&env, home, &home.join(".agentworkforce/relay"));
    dirs.set_cloud_sessions(false).unwrap();
    off("cloud sessions are off");
    dirs.set_cloud_sessions(true).unwrap();
    let claude = home.join(".claude");
    dirs.set_shared(claude.to_str().unwrap(), false, &claude)
        .unwrap();
    off("the folder is not shared");
    dirs.set_shared(claude.to_str().unwrap(), true, &claude)
        .unwrap();

    let override_file = home.join("other.json");
    std::fs::write(&override_file, credentials(case.expired)).unwrap();
    {
        let _other = EnvGuard::set(claude_cloud::CREDENTIALS_ENV, &override_file);
        off("the login is another file");
    }

    for name in [
        "signed-out.json",
        "sharing-change.json",
        "session-reset-pending.json",
    ] {
        case.set(name, "{}");
        off(name);
        std::fs::remove_file(case.install.path().join(name)).unwrap();
    }
    let config = case.install.path().join("config.json");
    std::fs::rename(&config, config.with_extension("away")).unwrap();
    off("signed out");
    std::fs::rename(config.with_extension("away"), &config).unwrap();

    let conn = delivery::open_db(&case.db()).unwrap();
    let job = delivery_status::read_config(case.install.path())
        .unwrap()
        .job_id;
    delivery::pause_job(&conn, &job).unwrap();
    off("paused");
    delivery::resume_job(&conn, &job).unwrap();

    let policy = case.app_data.path().join(operator_policy::FILE);
    std::fs::write(&policy, "unreadable").unwrap();
    off("the operator policy cannot be read");
    std::fs::remove_file(&policy).unwrap();

    *case.item.quiet.lock().unwrap() = false;
    case.runs_nothing("a Keychain question could come up");
    assert!(!case.pending());
    *case.item.quiet.lock().unwrap() = true;

    // All of it put back.
    case.now.set(case.now.get() + HOUR);
    let runner = does_nothing();
    case.pass(&runner);
    assert_eq!(runner.runs.get(), 1);
}

#[test]
fn turning_it_off_stops_a_run_under_way() {
    let case = Case::new();
    let env = |key: &str| std::env::var(key).ok();
    let act = |_: &Path, stop: &dyn Fn() -> bool| {
        assert!(!stop());
        setting::set(&env, case.home.path(), false).unwrap();
        let until = Instant::now() + Duration::from_secs(10);
        while !stop() {
            assert!(Instant::now() < until, "never stopped");
            std::thread::sleep(Duration::from_millis(50));
        }
        Ran::Stopped
    };
    let runner = Acts {
        runs: Cell::new(0),
        act: &act,
    };
    assert!(!case.tick(&runner));
    assert_eq!(case.state().attempts_today(), 1);
}

#[test]
fn a_claude_that_cannot_be_started_costs_no_attempt() {
    let case = Case::new();
    let runner = Acts {
        runs: Cell::new(0),
        act: &|_, _| Ran::NotLaunched,
    };
    assert!(!case.tick(&runner));
    assert_eq!(case.state().attempts_today(), 0);
    assert!(!case.pending(), "the sign-in is offered");
    // It is not looked for again at once.
    case.now.set(case.now.get() + 5 * MINUTE);
    case.pass(&runner);
    assert_eq!(runner.runs.get(), 1);
}

#[test]
fn nothing_runs_when_it_cannot_be_written_down_first() {
    let case = Case::new();
    let kept = folder(case.home.path());
    std::fs::create_dir_all(&kept).unwrap();
    // A folder where the state belongs: it can be neither read nor written.
    std::fs::create_dir(kept.join("state.json")).unwrap();
    let runner = does_nothing();
    assert!(!case.tick(&runner));
    assert_eq!(runner.runs.get(), 0);
    std::fs::remove_dir(kept.join("state.json")).unwrap();
    // A damaged one does not start the budget over.
    std::fs::write(kept.join("state.json"), "{").unwrap();
    assert!(!case.tick(&runner));
    assert_eq!(runner.runs.get(), 0);
    assert!(!case.pending());
    std::fs::remove_file(kept.join("state.json")).unwrap();
    // Readable, but the attempt cannot be recorded.
    let looks = Cell::new(0);
    let now = || {
        looks.set(looks.get() + 1);
        if looks.get() == 4 {
            assert!(kept.join(run::CWD).exists(), "about to start");
            std::fs::set_permissions(&kept, std::fs::Permissions::from_mode(0o500)).unwrap();
        }
        case.now.get()
    };
    let app_data = case.app_data.path();
    let host = case.host();
    assert!(!tick_with(&host, &case.db(), app_data, &runner, &now, &|| false));
    assert_eq!(runner.runs.get(), 0);
    std::fs::set_permissions(&kept, std::fs::Permissions::from_mode(0o700)).unwrap();
    case.pass(&runner);
    assert_eq!(runner.runs.get(), 1);
}

#[test]
fn a_linked_folder_is_not_used() {
    let case = Case::new();
    let kept = folder(case.home.path());
    let elsewhere = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(kept.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(elsewhere.path(), &kept).unwrap();
    let runner = does_nothing();
    assert!(!case.tick(&runner));
    assert_eq!(runner.runs.get(), 0);
    // A link where the run's folder belongs is removed, not followed.
    std::fs::remove_file(&kept).unwrap();
    std::fs::create_dir(&kept).unwrap();
    std::fs::write(elsewhere.path().join("keep"), "").unwrap();
    std::os::unix::fs::symlink(elsewhere.path(), kept.join(run::CWD)).unwrap();
    let cwd = run::empty_folder(&kept).unwrap();
    assert!(!std::fs::symlink_metadata(&cwd).unwrap().is_symlink());
    assert!(elsewhere.path().join("keep").exists());
    // What a run that was cut short left is gone before the next one.
    std::fs::write(cwd.join("CLAUDE.md"), "left").unwrap();
    let cwd = run::empty_folder(&kept).unwrap();
    assert_eq!(std::fs::read_dir(cwd).unwrap().count(), 0);
}

#[test]
fn two_at_once_run_one() {
    let case = Case::new();
    let other = does_nothing();
    let act = |_: &Path, _: &dyn Fn() -> bool| {
        // Another process' look while this run is under way.
        let host = Host {
            keychain: claude_cloud::Keychain::new(case.item.clone()),
            ..case.host()
        };
        let later = || case.now.get() + HOUR;
        let app_data = case.app_data.path();
        assert!(!tick_with(&host, &case.db(), app_data, &other, &later, &|| false));
        Ran::Ended
    };
    let runner = Acts {
        runs: Cell::new(0),
        act: &act,
    };
    case.tick(&runner);
    assert_eq!((runner.runs.get(), other.runs.get()), (1, 0));
}

#[test]
fn the_lock_is_another_processs_too() {
    let home = tempfile::tempdir().unwrap();
    let kept = folder(home.path());
    let held = state::lock(&kept).unwrap();
    assert!(state::lock(&kept).is_none());
    drop(held);
    // Held by a process of its own, then let go when it ends.
    let python = std::process::Command::new("python3")
        .args(["-c", "import fcntl,sys;f=open(sys.argv[1],'w');fcntl.flock(f,fcntl.LOCK_EX);print('x',flush=True);sys.stdin.read()"])
        .arg(kept.join("lock"))
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn();
    let Ok(mut python) = python else {
        return;
    };
    let mut line = [0_u8; 1];
    std::io::Read::read_exact(python.stdout.as_mut().unwrap(), &mut line).unwrap();
    assert!(state::lock(&kept).is_none());
    drop(python.stdin.take());
    python.wait().unwrap();
    assert!(state::lock(&kept).is_some());
}

/// Claude Code's rewrite withdraws this helper's access (-25293). What
/// [`crate::claude_keychain::read`] then answers is its `security` fallback:
/// the new login, and the run counts; or, refused, the reason a listing
/// gives for that, with no success and no prompt.
#[test]
fn the_login_is_read_after_the_rewrite_or_the_run_did_not_work() {
    let case = Case::new();
    let recovers = |_: &Path, _: &dyn Fn() -> bool| {
        case.login(now_ms() + 8 * HOUR);
        Ran::Ended
    };
    let runner = Acts {
        runs: Cell::new(0),
        act: &recovers,
    };
    assert!(case.tick(&runner));

    case.now.set(now_ms() + 9 * HOUR);
    let refused = |_: &Path, _: &dyn Fn() -> bool| {
        *case.item.secret.lock().unwrap() = Err(ReadError {
            code: Some(crate::claude_keychain::PARTITION_DENIED),
            locked: false,
        });
        *case.item.written.lock().unwrap() = case.now.get() + 1_000;
        Ran::Ended
    };
    let runner = Acts {
        runs: Cell::new(0),
        act: &refused,
    };
    assert!(!case.pass(&runner));
    assert_eq!(runner.runs.get(), 1);
    let report = enumerate_with(&case.host(), &case.db(), || false)
        .unwrap()
        .expect("the rewrite is worth a listing, which says why");
    assert_eq!(
        report.connectors[0].reason.as_deref(),
        Some(claude_cloud::KEYCHAIN_REFRESHED)
    );
    case.runs_nothing_more(&runner);
    assert_eq!(*case.item.prompts.lock().unwrap(), 0);
}

impl Case {
    fn runs_nothing_more(&self, runner: &Acts) {
        let before = runner.runs.get();
        assert!(!self.tick(runner));
        assert_eq!(runner.runs.get(), before);
    }
}

#[test]
fn a_renewal_in_the_second_the_expired_login_was_read_is_seen() {
    // The item's date counts in seconds, so it cannot tell the two apart.
    let case = Case::new();
    let same_second = |_: &Path, _: &dyn Fn() -> bool| {
        *case.item.secret.lock().unwrap() = Ok(credentials(now_ms() + 8 * HOUR));
        Ran::Ended
    };
    assert!(case.tick(&Acts {
        runs: Cell::new(0),
        act: &same_second,
    }));
}

#[test]
fn the_exit_is_not_what_counts() {
    // Killed at its limit, but the login was renewed before that.
    let case = Case::new();
    let late = |_: &Path, _: &dyn Fn() -> bool| {
        case.login(now_ms() + 8 * HOUR);
        Ran::TimedOut
    };
    assert!(case.tick(&Acts {
        runs: Cell::new(0),
        act: &late,
    }));
}

#[test]
fn a_login_that_only_looks_fresh_again_was_not_renewed() {
    // The clock went back past the same login's expiry during the run.
    let case = Case::new();
    let act = |_: &Path, _: &dyn Fn() -> bool| {
        case.now.set(case.expired - HOUR);
        Ran::Ended
    };
    assert!(!case.tick(&Acts {
        runs: Cell::new(0),
        act: &act,
    }));
}

#[test]
fn a_test_build_never_gets_as_far_as_a_real_run() {
    let case = Case::new();
    assert!(!tick(&case.host(), &case.db(), &|| false));
    assert!(!folder(case.home.path()).exists());
    assert_eq!(
        run::ClaudeCode.run(case.home.path(), case.home.path(), &|| false),
        Ran::NotLaunched
    );
}

#[test]
fn the_setting_is_on_until_turned_off() {
    let home = tempfile::tempdir().unwrap();
    let env = |_: &str| None;
    assert!(setting::on(&env, home.path()));
    setting::set(&env, home.path(), false).unwrap();
    assert!(!setting::on(&env, home.path()));
    setting::set(&env, home.path(), true).unwrap();
    assert!(setting::on(&env, home.path()));
}

// ---- the command ----

#[test]
fn the_arguments_are_exactly_these() {
    assert_eq!(
        run::ARGUMENTS,
        [
            "-p",
            "Reply with OK",
            "--model",
            "haiku",
            "--output-format",
            "text",
            "--no-session-persistence",
            "--tools",
            "",
            "--safe-mode",
            "--setting-sources",
            "",
            "--settings",
            r#"{"disableAllHooks":true}"#,
            "--strict-mcp-config",
            "--disable-slash-commands",
            "--no-chrome",
            "--permission-prompts=none",
        ]
    );
    assert!(!run::ARGUMENTS.contains(&"--bare"));
}

/// A fake `claude`, verified and started the way the real one is, with the
/// environment `env`.
fn start_fake(
    home: &Path,
    body: &str,
    env: &dyn Fn(&str) -> Option<std::ffi::OsString>,
) -> (Launched, PathBuf) {
    let claude = home.join("bin/claude");
    std::fs::create_dir_all(claude.parent().unwrap()).unwrap();
    std::fs::write(&claude, format!("#!/bin/sh\n{body}")).unwrap();
    for path in [claude.parent().unwrap(), &claude] {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let kept = folder(home);
    private_folder(&kept).unwrap();
    let cwd = run::empty_folder(&kept).unwrap();
    let signature = signing("bin/claude");
    let configure = |command: &mut std::process::Command| run::configure(command, home, &cwd, env);
    let started = start(&claude, &configure, &signature).unwrap_or_else(|e| panic!("{e}"));
    (started, cwd)
}

#[test]
fn the_command_gets_its_own_environment_folder_and_nothing_else() {
    let home = tempfile::tempdir().unwrap();
    let out = home.path().join("out");
    let body = format!(
        "{{ /usr/bin/env; echo \"cwd=$(pwd -P)\"; for a in \"$@\"; do echo \"arg=$a\"; done; \
         echo \"stdin=$(cat | wc -c | tr -d ' ')\"; }} > '{}'\necho printed; echo printed >&2\n",
        out.display()
    );
    // An environment with everything that must not reach it.
    let allowed = [
        "USER",
        "LOGNAME",
        "TMPDIR",
        "LANG",
        "LC_ALL",
        "HTTPS_PROXY",
        "HTTP_PROXY",
        "NO_PROXY",
        "https_proxy",
        "http_proxy",
        "no_proxy",
        "NODE_EXTRA_CA_CERTS",
    ];
    assert_eq!(run::PASSED_ON, allowed);
    let env = |key: &str| {
        Some(std::ffi::OsString::from(match key {
            "USER" => "me",
            "LOGNAME" => "me",
            "TMPDIR" => "/tmp",
            "LANG" => "en_US.UTF-8",
            "HTTPS_PROXY" => "http://proxy.example.test",
            name if allowed.contains(&name) => return None,
            _ => "hostile",
        }))
    };
    let hostile = [
        "ANTHROPIC_API_KEY",
        "ANTHROPIC_AUTH_TOKEN",
        "ANTHROPIC_BASE_URL",
        "CLAUDE_CODE_OAUTH_TOKEN",
        "CLAUDE_CODE_USE_BEDROCK",
        "CLAUDE_CONFIG_DIR",
        "CLAUDECODE",
        "AGENT_RELAY_HOME",
    ];
    let lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let guards: Vec<EnvGuard> = hostile
        .iter()
        .map(|name| EnvGuard::set(name, "hostile"))
        .collect();
    let (started, cwd) = start_fake(home.path(), &body, &env);
    let ran = run::wait(started, Duration::from_secs(120), &|| false);
    drop(guards);
    drop(lock);
    assert_eq!(ran, Ran::Ended);
    let text = std::fs::read_to_string(&out).unwrap();
    let mut args = text.lines().filter_map(|line| line.strip_prefix("arg="));
    for expected in run::ARGUMENTS {
        assert_eq!(args.next(), Some(expected));
    }
    assert_eq!(args.next(), None);
    let mut names: Vec<&str> = text
        .lines()
        .take_while(|line| !line.starts_with("cwd="))
        .filter_map(|line| line.split_once('='))
        .map(|(name, _)| name)
        // The shell's own, and macOS's.
        .filter(|name| !["PWD", "OLDPWD", "SHLVL", "_", "__CF_USER_TEXT_ENCODING"].contains(name))
        .collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "CLAUDE_CODE_SKIP_PROMPT_HISTORY",
            "DISABLE_AUTOUPDATER",
            "HOME",
            "HTTPS_PROXY",
            "LANG",
            "LOGNAME",
            "PATH",
            "SHELL",
            "TMPDIR",
            "USER",
        ]
    );
    assert!(text.contains("PATH=/usr/bin:/bin:/usr/sbin:/sbin\n"));
    assert!(text.contains(&format!("HOME={}\n", home.path().display())));
    assert!(!text.contains("hostile"));
    let cwd = std::fs::canonicalize(cwd).unwrap();
    assert!(text.contains(&format!("cwd={}\n", cwd.display())));
    assert!(text.contains("stdin=0\n"));
}

fn alive(pid: &Path) -> bool {
    let pid: i32 = std::fs::read_to_string(pid)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    agent_relay_node::platform::process::exists(pid)
}

fn until(what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(180);
    while !done() {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_run_past_its_limit_or_no_longer_wanted_is_killed_with_its_group() {
    assert_eq!(run::LIMIT, Duration::from_secs(90));
    for stop in [false, true] {
        let home = tempfile::tempdir().unwrap();
        let child = home.path().join("child");
        let body = format!(
            "trap '' TERM\nsleep 300 &\necho $! > '{0}.partial'\nmv '{0}.partial' '{0}'\nwait\n",
            child.display()
        );
        let (started, _) = start_fake(home.path(), &body, &|_| None);
        until("the fake never started its child", || child.exists());
        assert!(alive(&child));
        let before = Instant::now();
        let ran = run::wait(started, Duration::from_millis(300), &|| stop);
        assert!(before.elapsed() < Duration::from_secs(15));
        assert_eq!(ran, if stop { Ran::Stopped } else { Ran::TimedOut });
        until("its child outlived it", || !alive(&child));
    }
}

// ---- not a chat ----

/// Claude Code publishes a record of the run like any session's. It is
/// hidden while it runs, and only it; afterwards its folder is gone.
#[test]
fn the_run_is_never_listed_as_a_chat() {
    use crate::history::sources::Catalogs;
    use agent_relay_node::relay::session_sources::RemoteSessions;
    use agent_relay_node::relay::store::{SessionKind, Target};
    let home = tempfile::tempdir().unwrap();
    let kept = home.path().join(".agentworkforce");
    private_folder(&kept.join(FOLDER)).unwrap();
    let registry = home.path().join(".claude/sessions");
    std::fs::create_dir_all(&registry).unwrap();
    let cwd = run::empty_folder(&kept.join(FOLDER)).unwrap();
    let record = |pid: u32, id: &str, cwd: &Path| {
        // Bytes after the record, as an interrupted write leaves.
        let record = serde_json::json!({"pid": pid, "sessionId": id, "cwd": cwd,
            "kind": "interactive", "entrypoint": "sdk-cli", "messagingSocketPath": "/s"});
        std::fs::write(registry.join(format!("{pid}.json")), format!("{record}}}")).unwrap();
    };
    let ours = "11111111-2222-4333-8444-555555555555";
    record(11, ours, &std::fs::canonicalize(&cwd).unwrap());
    record(12, "99999999-2222-4333-8444-555555555555", home.path());
    assert_eq!(running_sessions(&kept, &registry), [ours]);
    let config =
        agent_relay_node::relay::local::LocalConfig::from_env(&|_| None, home.path());
    let hidden = Catalogs::at(kept.join("probe")).hidden(&config);
    assert_eq!(
        hidden,
        [Target::new(SessionKind::ClaudeTerminal, ours)].into()
    );
    std::fs::remove_dir_all(&cwd).unwrap();
    assert!(running_sessions(&kept, &registry).is_empty());
}

/// What keeps it from being put on the relay by itself: the core never
/// takes a `-p` run, or one with no terminal, for a chat a person types in.
#[test]
fn the_run_is_not_one_the_core_puts_on_the_relay() {
    use agent_relay_node::relay::claude::{is_interactive_terminal, TerminalSession};
    use agent_relay_node::relay::process::{FakeProcess, FakeProcesses};
    let record = br#"{"pid":11,"sessionId":"11111111-2222-4333-8444-555555555555",
        "kind":"interactive","entrypoint":"sdk-cli","messagingSocketPath":"/s"}"#;
    let session = TerminalSession::decode(record).unwrap();
    let mut arguments = vec!["claude".to_string()];
    arguments.extend(run::ARGUMENTS.iter().map(|argument| argument.to_string()));
    let process = |arguments: &[String]| {
        let table = FakeProcesses::default();
        let process = FakeProcess {
            parent: 1,
            arguments: arguments.to_vec(),
            has_terminal: true,
            ..FakeProcess::default()
        };
        table.insert(11, process);
        table
    };
    assert!(!is_interactive_terminal(&process(&arguments), &session));
    // The same process without `-p` would be.
    arguments.remove(1);
    assert!(is_interactive_terminal(&process(&arguments), &session));
}
