//! Starting Claude Code's own sign-in (`claude auth login`) for the person,
//! from Settings, when Claude cloud sessions are waiting for it.
//!
//! The command is Claude Code's, run where the person can see and answer
//! it, and nothing here reads, copies or logs what it stores. Which
//! `claude` runs:
//!
//! 1. one the person installed: on `PATH`, else where Claude Code's
//!    installers put it ([`ClaudeConfig`]'s own search);
//! 2. on macOS, else, the copy Claude's desktop app keeps for its Code tab
//!    (`~/Library/Application Support/Claude/claude-code/<version>/<hash>/claude.app`):
//!    the newest one the app marked verified, owned by this user and
//!    writable by no one else, and only when its code signature is
//!    Anthropic's (`com.anthropic.claude-code`, team `Q6L2SF6YDW`);
//!    on Windows, the verified `claude-code` payload under Claude Desktop's
//!    app data, with a valid Authenticode signature from `Anthropic, PBC`.
//!
//! On macOS it runs in Terminal through a `.command` file opened with
//! `open`, which raises no Automation (AppleScript) prompt. When Claude
//! Code's Keychain item appears, Agent Relay asks for access to it as
//! turning cloud sessions on does ([`claude_keychain::ask_access`]), and
//! the next listing uses it. On Windows the command opens in a console of
//! its own. Linux has no way here to open a terminal the person chose, so
//! it is reported unavailable and the status line says what to run.
//!
//! [`ClaudeConfig`]: agent_relay_node::relay::claude::ClaudeConfig
//! [`claude_keychain::ask_access`]: crate::claude_keychain::ask_access
use std::path::{Path, PathBuf};

#[cfg(any(windows, test))]
mod windows;

/// The designated requirement the desktop app's copy must satisfy.
pub const ANTHROPIC_REQUIREMENT: &str = "anchor apple generic and identifier \"com.anthropic.claude-code\" and certificate leaf[subject.OU] = \"Q6L2SF6YDW\"";

/// Why the sign-in cannot start, as Settings shows it. macOS names its
/// Terminal app; Windows and Linux say "a terminal".
#[cfg(target_os = "macos")]
pub const NOT_FOUND: &str = "Agent Relay could not find Claude Code on this computer. Install Claude Code, then run claude auth login in Terminal";
#[cfg(not(target_os = "macos"))]
pub const NOT_FOUND: &str = "Agent Relay could not find Claude Code on this computer. Install Claude Code, then run claude auth login in a terminal";
#[cfg(target_os = "macos")]
pub const NOT_VERIFIED: &str = "The Claude Code that Claude's desktop app includes could not be verified as Anthropic's, so Agent Relay did not run it. Install Claude Code, then run claude auth login in Terminal";
#[cfg(not(target_os = "macos"))]
pub const NOT_VERIFIED: &str = "The Claude Code that Claude's desktop app includes could not be verified as Anthropic's, so Agent Relay did not run it. Install Claude Code, then run claude auth login in a terminal";
pub const UNAVAILABLE: &str = "Starting Claude Code's sign-in from Agent Relay is not available on Linux. Run claude auth login in a terminal";
#[cfg(target_os = "macos")]
pub const NOT_STARTED: &str =
    "Agent Relay could not open Claude Code's sign-in. Run claude auth login in Terminal";
#[cfg(not(target_os = "macos"))]
pub const NOT_STARTED: &str =
    "Agent Relay could not open Claude Code's sign-in. Run claude auth login in a terminal";

/// How long, after the sign-in opens, Agent Relay waits for Claude Code's
/// Keychain item before it stops looking.
#[cfg(target_os = "macos")]
const WATCH_FOR: std::time::Duration = std::time::Duration::from_secs(15 * 60);
#[cfg(target_os = "macos")]
const WATCH_EVERY: std::time::Duration = std::time::Duration::from_secs(2);

/// Where the `claude` the sign-in runs came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    /// One the person installed.
    Installed,
    /// The copy in Claude's desktop app; `bundle` is its macOS `claude.app`
    /// or its Windows executable, whose publisher is checked before use.
    DesktopApp { bundle: PathBuf },
}

/// The `claude` a sign-in would run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    pub executable: PathBuf,
    pub origin: Origin,
}

/// Whether this platform can open Claude Code's sign-in for the person.
pub const SUPPORTED: bool = cfg!(any(target_os = "macos", windows));

/// The `claude` a sign-in would run for the person whose home is `home`,
/// with `env` the environment: found, not yet verified.
pub fn locate(home: &Path, env: &dyn Fn(&str) -> Option<String>) -> Option<Command> {
    locate_with(home, env, None)
}

/// [`locate`] with the system install folders given (`None`: Claude Code's
/// own), so a test never finds this computer's `claude`.
fn locate_with(
    home: &Path,
    env: &dyn Fn(&str) -> Option<String>,
    system: Option<&[PathBuf]>,
) -> Option<Command> {
    installed(home, env, system)
        .map(|executable| Command {
            executable,
            origin: Origin::Installed,
        })
        .or_else(|| {
            cfg!(target_os = "macos")
                .then(|| desktop_app_copy(&crate::claude_desktop::app_dir(home)))
                .flatten()
        })
        .or_else(|| {
            #[cfg(windows)]
            {
                windows::desktop_app_copy(home, env)
            }
            #[cfg(not(windows))]
            {
                None
            }
        })
}

/// Whether Settings may offer the sign-in here: a supported platform with a
/// `claude` to run. Never checks a signature, so it stays cheap enough for
/// every status read; [`start`] checks it.
pub fn available(home: &Path) -> bool {
    available_with(home, &|key| std::env::var(key).ok(), None)
}

/// [`available`] with the environment and system install folders given.
fn available_with(
    home: &Path,
    env: &dyn Fn(&str) -> Option<String>,
    system: Option<&[PathBuf]>,
) -> bool {
    SUPPORTED && locate_with(home, env, system).is_some()
}

/// A `claude` the person installed: on `PATH`, else where Claude Code's
/// installers put it.
fn installed(
    home: &Path,
    env: &dyn Fn(&str) -> Option<String>,
    system: Option<&[PathBuf]>,
) -> Option<PathBuf> {
    use agent_relay_node::relay::claude::ClaudeConfig;
    let name = if cfg!(windows) {
        "claude.exe"
    } else {
        "claude"
    };
    env("PATH")
        .into_iter()
        .flat_map(|path| std::env::split_paths(&path).collect::<Vec<_>>())
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(name))
        .find(|path| runnable(path))
        .or_else(|| match system {
            Some(system) => ClaudeConfig::resolve(env, home, system).executable,
            None => ClaudeConfig::from_env(env, home).executable,
        })
}

fn runnable(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.is_file() && meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        meta.is_file()
    }
}

/// A version folder's name as numbers, so `2.1.331` sorts after `2.1.99`.
fn version(name: &str) -> Option<Vec<u64>> {
    name.split('.').map(|part| part.parse().ok()).collect()
}

/// The newest copy of Claude Code that Claude's desktop app under `app_dir`
/// keeps and marked verified, where `app_dir` and every folder from it down
/// to the executable (its `claude-code`, version and copy folders, the
/// bundle, `Contents`, `Contents/MacOS`) and the executable itself are real
/// files and folders, not links, owned by this user or root and writable by
/// no one else.
pub fn desktop_app_copy(app_dir: &Path) -> Option<Command> {
    let root = app_dir.join("claude-code");
    let mut versions: Vec<(Vec<u64>, PathBuf)> = std::fs::read_dir(&root)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            Some((version(name.to_str()?)?, entry.path()))
        })
        .collect();
    versions.sort();
    versions.into_iter().rev().find_map(|(_, folder)| {
        let mut copies: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(&folder)
            .ok()?
            .flatten()
            .map(|entry| entry.path())
            .filter(|copy| copy.join(".verified").is_file())
            .filter_map(|copy| {
                let bundle = copy.join("claude.app");
                let executable = bundle.join("Contents/MacOS/claude");
                (runnable(&executable) && chain_owned_privately(app_dir, &executable))
                    .then(|| std::fs::metadata(&copy).and_then(|m| m.modified()).ok())
                    .flatten()
                    .map(|modified| (modified, bundle))
            })
            .collect();
        copies.sort();
        copies.pop().map(|(_, bundle)| Command {
            executable: bundle.join("Contents/MacOS/claude"),
            origin: Origin::DesktopApp { bundle },
        })
    })
}

/// [`owned_privately`] for `top` and every path from it down to `leaf`,
/// which must lie under it.
fn chain_owned_privately(top: &Path, leaf: &Path) -> bool {
    let Ok(below) = leaf.strip_prefix(top) else {
        return false;
    };
    let mut path = top.to_path_buf();
    if !owned_privately(&path) {
        return false;
    }
    below.components().all(|part| {
        path.push(part);
        owned_privately(&path)
    })
}

/// Not a link, owned by this user or root, and writable by no one else.
fn owned_privately(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let uid = nix::unistd::getuid().as_raw();
        std::fs::symlink_metadata(path).is_ok_and(|m| {
            !m.file_type().is_symlink() && (m.uid() == uid || m.uid() == 0) && m.mode() & 0o022 == 0
        })
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        true
    }
}

/// Whether the bundle at `bundle` is validly signed by Anthropic as Claude
/// Code ([`ANTHROPIC_REQUIREMENT`]), its sealed resources and executable
/// included.
#[cfg(target_os = "macos")]
pub fn signed_by_anthropic(bundle: &Path) -> bool {
    use security_framework::os::macos::code_signing::{Flags, SecRequirement, SecStaticCode};
    let Some(url) = core_foundation::url::CFURL::from_path(bundle, true) else {
        return false;
    };
    let Ok(code) = SecStaticCode::from_path(&url, Flags::NONE) else {
        return false;
    };
    let Ok(requirement) = ANTHROPIC_REQUIREMENT.parse::<SecRequirement>() else {
        return false;
    };
    code.check_validity(Flags::STRICT_VALIDATE, &requirement)
        .is_ok()
}

#[cfg(windows)]
pub fn signed_by_anthropic(executable: &Path) -> bool {
    windows::signed_by_anthropic(executable)
}

#[cfg(not(any(target_os = "macos", windows)))]
pub fn signed_by_anthropic(_bundle: &Path) -> bool {
    false
}

/// Quote `text` for a POSIX shell.
pub(crate) fn shell_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// The `.command` script that runs `executable auth login` in Terminal,
/// says how it went and removes itself. `CLAUDE_CONFIG_DIR` is cleared, so
/// the sign-in is the default `~/.claude` login cloud sessions read. Once
/// the sign-in succeeds it creates `done`, so the app asks for Keychain
/// access only after Claude Code has written its new login (an old or
/// unusable Keychain item may already be there).
pub fn script(executable: &Path, done: &Path) -> String {
    format!(
        "#!/bin/sh\n\
         # Opened by Agent Relay: Claude Code's own sign-in, for Claude cloud sessions.\n\
         rm -f \"$0\"\n\
         unset CLAUDE_CONFIG_DIR\n\
         clear\n\
         echo 'Signing in to Claude Code for Agent Relay cloud sessions.'\n\
         echo\n\
         if {} auth login; then\n\
         \x20 : > {}\n\
         \x20 echo\n\
         \x20 echo 'Signed in to Claude Code. If macOS asks whether Agent Relay may use Claude Code-credentials, choose Always Allow.'\n\
         \x20 echo 'You can close this window.'\n\
         else\n\
         \x20 echo\n\
         \x20 echo 'Claude Code sign-in did not finish. Try Sign in to Claude Code again from Agent Relay Settings.'\n\
         fi\n",
        shell_quote(&executable.to_string_lossy()),
        shell_quote(&done.to_string_lossy())
    )
}

/// Opens Claude Code's sign-in for the person. `Err` is the plain reason
/// it did not open.
pub fn start(home: &Path) -> Result<(), String> {
    if !SUPPORTED {
        return Err(UNAVAILABLE.to_string());
    }
    let command =
        locate(home, &|key| std::env::var(key).ok()).ok_or_else(|| NOT_FOUND.to_string())?;
    if let Origin::DesktopApp { bundle } = &command.origin {
        if !signed_by_anthropic(bundle) {
            return Err(NOT_VERIFIED.to_string());
        }
    }
    open(&command.executable)
}

/// Opens Claude Code's sign-in for another Claude account: a new
/// `.claude-<n>` folder beside the person's Claude Code folder
/// ([`crate::claude_accounts`]), which the sign-in signs in to. `Ok` is
/// that folder. Linux opens no terminal, so it makes the folder and says
/// what to run there.
pub fn start_account(home: &Path) -> Result<PathBuf, String> {
    let env = |key: &str| std::env::var(key).ok();
    let default = agent_relay_node::relay::claude_dirs::default_home(&env, home);
    if !SUPPORTED {
        let folder = crate::claude_accounts::prepare(&default)?;
        return Err(account_unavailable(&folder));
    }
    let command = locate(home, &env).ok_or_else(|| NOT_FOUND.to_string())?;
    if let Origin::DesktopApp { bundle } = &command.origin {
        if !signed_by_anthropic(bundle) {
            return Err(NOT_VERIFIED.to_string());
        }
    }
    let folder = crate::claude_accounts::prepare(&default)?;
    open_account(&command.executable, &folder)?;
    Ok(folder)
}

/// What Linux says to run for the account in `folder`.
pub fn account_unavailable(folder: &Path) -> String {
    format!(
        "Starting Claude Code's sign-in from Agent Relay is not available on Linux. Agent Relay made {0} for the account: run CLAUDE_CONFIG_DIR={0} claude auth login in a terminal",
        folder.display()
    )
}

/// The `.command` script that runs `executable auth login` in Terminal for
/// the account in `folder` (`CLAUDE_CONFIG_DIR`), says how it went and
/// removes itself. Nothing is read from what the sign-in stores, so there
/// is no Keychain access to ask for and its done file goes unused.
pub fn account_script(executable: &Path, folder: &Path) -> String {
    let unset: String = OVERRIDES
        .iter()
        .map(|key| format!("unset {key}\n"))
        .collect();
    format!(
        "#!/bin/sh\n\
         # Opened by Agent Relay: Claude Code's own sign-in, for another Claude account.\n\
         rm -f \"$0\"\n\
         {unset}\
         CLAUDE_CONFIG_DIR={folder}\n\
         export CLAUDE_CONFIG_DIR\n\
         clear\n\
         echo 'Signing in to another Claude account for Agent Relay.'\n\
         echo 'Sign in with the account you want to add. If your browser is already signed in to claude.ai with another account, open the sign-in link in a private window.'\n\
         echo\n\
         if {executable} auth login; then\n\
         \x20 echo\n\
         \x20 echo 'Signed in. Agent Relay now uses this account too. You can close this window.'\n\
         else\n\
         \x20 echo\n\
         \x20 echo 'Claude Code sign-in did not finish. Try Add Claude Account again from Agent Relay Settings.'\n\
         fi\n",
        folder = shell_quote(&folder.to_string_lossy()),
        executable = shell_quote(&executable.to_string_lossy()),
    )
}

#[cfg(target_os = "macos")]
fn open_account(executable: &Path, folder: &Path) -> Result<(), String> {
    let dir = std::env::temp_dir().join("agent-relay-claude-sign-in");
    if open_script(&dir, SCRIPT_PREFIX, account_script(executable, folder)) {
        Ok(())
    } else {
        Err(NOT_STARTED.to_string())
    }
}

/// Writes `contents` as a new `.command` script named from `prefix` in the
/// private folder `dir` and opens it in Terminal with `open`, which raises
/// no Automation prompt. False when it could not be written or opened; an
/// unopened script is removed. The script removes itself when it runs.
#[cfg(target_os = "macos")]
pub(crate) fn open_script(dir: &Path, prefix: &str, contents: String) -> bool {
    let Ok((path, _)) = write_named_in(dir, prefix, |_| contents) else {
        return false;
    };
    let opened = std::process::Command::new("/usr/bin/open")
        .arg(&path)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    if !opened {
        let _ = std::fs::remove_file(&path);
    }
    opened
}

/// How Claude Code's sign-in scripts are named.
#[cfg(target_os = "macos")]
const SCRIPT_PREFIX: &str = "Claude Code sign-in";

#[cfg(windows)]
fn open_account(executable: &Path, folder: &Path) -> Result<(), String> {
    open_console(executable, Some(folder))
}

#[cfg(not(any(target_os = "macos", windows)))]
fn open_account(_executable: &Path, folder: &Path) -> Result<(), String> {
    Err(account_unavailable(folder))
}

#[cfg(target_os = "macos")]
fn open(executable: &Path) -> Result<(), String> {
    let (path, done) = write_script(executable).map_err(|_| NOT_STARTED.to_string())?;
    let opened = std::process::Command::new("/usr/bin/open")
        .arg(&path)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    if !opened {
        let _ = std::fs::remove_file(&path);
        return Err(NOT_STARTED.to_string());
    }
    watch_for_login(done);
    Ok(())
}

/// A name no earlier sign-in used: this process, the time and a counter, so
/// a second click never reuses (or removes) a script Terminal may still be
/// opening, and `create_new` refuses any file already there.
#[cfg(target_os = "macos")]
fn script_name(prefix: &str) -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos());
    format!(
        "{prefix} {}-{nanos}-{}.command",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

/// Writes the script, owner-only, in a private folder of this user's
/// temporary directory.
#[cfg(target_os = "macos")]
fn write_script(executable: &Path) -> std::io::Result<(PathBuf, PathBuf)> {
    write_script_in(
        &std::env::temp_dir().join("agent-relay-claude-sign-in"),
        executable,
    )
}

/// A script that never ran is removed this long after it was written; a
/// newer one may be one Terminal is still opening.
#[cfg(target_os = "macos")]
const LEFTOVER_AFTER: std::time::Duration = std::time::Duration::from_secs(10 * 60);

/// Removes, from the private folder `dir`, scripts an earlier sign-in wrote
/// that never ran (a script that runs removes itself) and done files no
/// watch consumed: only this user's owner-only regular files named as
/// [`script_name`] names them and written over [`LEFTOVER_AFTER`] ago,
/// never a link.
#[cfg(target_os = "macos")]
fn remove_leftover_scripts(dir: &Path, prefix: &str) {
    use std::os::unix::fs::MetadataExt;
    let uid = nix::unistd::getuid().as_raw();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let named = name.to_str().is_some_and(|name| {
            name.strip_prefix(prefix)
                .is_some_and(|rest| rest.starts_with(' '))
                && (name.ends_with(".command") || name.ends_with(".done"))
        });
        let leftover = named
            && std::fs::symlink_metadata(entry.path()).is_ok_and(|m| {
                m.file_type().is_file()
                    && m.uid() == uid
                    && m.mode() & 0o077 == 0
                    && m.modified()
                        .ok()
                        .and_then(|written| written.elapsed().ok())
                        .is_some_and(|age| age > LEFTOVER_AFTER)
            });
        if leftover {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// [`write_script`] in the folder `dir`, first removing its leftovers.
#[cfg(target_os = "macos")]
fn write_script_in(dir: &Path, executable: &Path) -> std::io::Result<(PathBuf, PathBuf)> {
    write_contents_in(dir, |done| script(executable, done))
}

/// Writes the script `contents` makes from its done file into the private
/// folder `dir`, first removing its leftovers.
#[cfg(target_os = "macos")]
fn write_contents_in(
    dir: &Path,
    contents: impl FnOnce(&Path) -> String,
) -> std::io::Result<(PathBuf, PathBuf)> {
    write_named_in(dir, SCRIPT_PREFIX, contents)
}

/// [`write_contents_in`] for scripts named from `prefix`.
#[cfg(target_os = "macos")]
fn write_named_in(
    dir: &Path,
    prefix: &str,
    contents: impl FnOnce(&Path) -> String,
) -> std::io::Result<(PathBuf, PathBuf)> {
    use agent_relay_node::platform::fs as private_fs;
    use std::io::Write;
    private_fs::create_private_dir_all(dir)?;
    private_fs::set_mode(dir, 0o700)?;
    remove_leftover_scripts(dir, prefix);
    // Each click gets its own script and done file (script_name is unique
    // per click), so one click's sign-in never stands in for another's.
    let path = dir.join(script_name(prefix));
    let done = path.with_extension("done");
    let _ = std::fs::remove_file(&done);
    let mut file = private_fs::private(std::fs::OpenOptions::new().write(true).create_new(true))
        .open(&path)?;
    file.write_all(contents(&done).as_bytes())?;
    file.sync_all()?;
    drop(file);
    private_fs::set_mode(&path, 0o700)?;
    Ok((path, done))
}

/// Waits, on a thread of its own, for the sign-in script to report that
/// `claude auth login` succeeded (its `done` file), then asks for access to
/// Claude Code's Keychain item as turning cloud sessions on does. Waiting
/// for the script, not for the item, matters when an old or unusable item
/// is already there: asking before the login rewrites it could leave the
/// new login without access. One watch at a time; a later click's `done`
/// file replaces the one being watched.
#[cfg(target_os = "macos")]
fn watch_for_login(done: PathBuf) {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Mutex;
    static WATCHING: AtomicBool = AtomicBool::new(false);
    static LATEST: Mutex<Option<PathBuf>> = Mutex::new(None);
    if let Ok(mut latest) = LATEST.lock() {
        // A newer click supersedes the previous one; its done file, if it
        // turns up, is never counted.
        if let Some(previous) = latest.replace(done) {
            let _ = std::fs::remove_file(previous);
        }
    }
    if WATCHING.swap(true, Ordering::AcqRel) {
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("claude-sign-in-watch".into())
        .spawn(|| {
            let deadline = std::time::Instant::now() + WATCH_FOR;
            let mut finished = None;
            while std::time::Instant::now() < deadline {
                let done = LATEST.lock().ok().and_then(|latest| latest.clone());
                if ready_to_ask(
                    &mut finished,
                    done.as_deref(),
                    &crate::claude_keychain::present,
                ) {
                    crate::claude_keychain::ask_access(
                        agent_relay_node::relay::claude_dirs::cloud_sessions_on_here,
                    );
                    break;
                }
                std::thread::sleep(WATCH_EVERY);
            }
            WATCHING.store(false, Ordering::Release);
        });
    if spawned.is_err() {
        WATCHING.store(false, Ordering::Release);
    }
}

/// One poll of the watch: whether to ask for Keychain access now. `latest`
/// is the newest click's done file. Its creation is consumed once seen and
/// remembered in `finished` (as that click's file), so an item that shows
/// up only on a later poll, or a lookup that fails once, still gets its
/// access request. A newer click clears what an older one finished: only
/// the latest click's sign-in counts.
#[cfg(target_os = "macos")]
fn ready_to_ask(
    finished: &mut Option<PathBuf>,
    latest: Option<&Path>,
    present: &dyn Fn() -> bool,
) -> bool {
    let Some(latest) = latest else {
        return false;
    };
    if finished.as_deref() != Some(latest) {
        *finished = None;
    }
    if std::fs::remove_file(latest).is_ok() {
        *finished = Some(latest.to_path_buf());
    }
    finished.is_some() && present()
}

/// `executable auth login` with `CLAUDE_CONFIG_DIR` removed, so the sign-in
/// is the default `~/.claude` login cloud sessions read, as the macOS
/// script's `unset` does; with `folder`, `CLAUDE_CONFIG_DIR` names it, so
/// the sign-in is that account's ([`start_account`]). Windows runs it in a
/// console of its own.
#[cfg_attr(not(windows), allow(dead_code))]
fn login_command(executable: &Path, folder: Option<&Path>) -> std::process::Command {
    let mut command = std::process::Command::new(executable);
    command.args(["auth", "login"]);
    for key in OVERRIDES {
        command.env_remove(key);
    }
    match folder {
        Some(folder) => command.env("CLAUDE_CONFIG_DIR", folder),
        None => command.env_remove("CLAUDE_CONFIG_DIR"),
    };
    command
}

/// Variables that would make Claude Code use a login other than the one in
/// its config folder, removed from every sign-in.
const OVERRIDES: &[&str] = &[
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "CLAUDE_CODE_OAUTH_TOKEN",
    "CLAUDE_CODE_OAUTH_TOKEN_FILE_DESCRIPTOR",
    "CLAUDE_CODE_API_KEY_FILE_DESCRIPTOR",
    "CLAUDE_SECURESTORAGE_CONFIG_DIR",
];

/// A console of its own, so the person sees and answers the sign-in.
#[cfg(windows)]
fn open(executable: &Path) -> Result<(), String> {
    open_console(executable, None)
}

#[cfg(windows)]
fn open_console(executable: &Path, folder: Option<&Path>) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
    login_command(executable, folder)
        .creation_flags(CREATE_NEW_CONSOLE)
        .spawn()
        .map(drop)
        .map_err(|_| NOT_STARTED.to_string())
}

#[cfg(not(any(target_os = "macos", windows)))]
fn open(_executable: &Path) -> Result<(), String> {
    Err(UNAVAILABLE.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    fn executable(path: &Path) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[cfg(unix)]
    fn copy(app: &Path, version: &str, hash: &str, verified: bool) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let folder = app.join("claude-code").join(version).join(hash);
        let bundle = folder.join("claude.app");
        executable(&bundle.join("Contents/MacOS/claude"));
        // Whatever the umask, every folder down to the executable is the
        // person's alone to change.
        for dir in [
            app.to_path_buf(),
            app.join("claude-code"),
            app.join("claude-code").join(version),
            folder.clone(),
            bundle.clone(),
            bundle.join("Contents"),
            bundle.join("Contents/MacOS"),
        ] {
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        if verified {
            std::fs::write(folder.join(".verified"), "x").unwrap();
        }
        bundle
    }

    #[cfg(unix)]
    #[test]
    fn the_newest_verified_desktop_app_copy_is_chosen() {
        let app = tempfile::tempdir().unwrap();
        copy(app.path(), "2.1.99", "old", true);
        let newest = copy(app.path(), "2.1.331", "good", true);
        copy(app.path(), "2.1.400", "unverified", false);
        std::fs::create_dir_all(app.path().join("claude-code/not-a-version/x")).unwrap();
        let found = desktop_app_copy(app.path()).unwrap();
        assert_eq!(found.executable, newest.join("Contents/MacOS/claude"));
        assert_eq!(found.origin, Origin::DesktopApp { bundle: newest });
    }

    #[cfg(unix)]
    #[test]
    fn a_copy_others_can_write_is_not_run() {
        use std::os::unix::fs::PermissionsExt;
        let app = tempfile::tempdir().unwrap();
        let older = copy(app.path(), "2.1.1", "a", true);
        let shared = copy(app.path(), "2.1.2", "b", true);
        std::fs::set_permissions(
            shared.join("Contents/MacOS/claude"),
            std::fs::Permissions::from_mode(0o777),
        )
        .unwrap();
        assert_eq!(
            desktop_app_copy(app.path()).map(|found| found.origin),
            Some(Origin::DesktopApp { bundle: older })
        );
        assert_eq!(desktop_app_copy(&app.path().join("absent")), None);
    }

    #[cfg(unix)]
    #[test]
    fn an_installed_claude_comes_before_the_desktop_apps() {
        let home = tempfile::tempdir().unwrap();
        let bin = home.path().join("bin");
        executable(&bin.join("claude"));
        let path = bin.to_string_lossy().to_string();
        let env = |key: &str| (key == "PATH").then(|| path.clone());
        assert_eq!(
            locate_with(home.path(), &env, Some(&[])),
            Some(Command {
                executable: bin.join("claude"),
                origin: Origin::Installed,
            })
        );
        // Where Claude Code's installer puts it, with nothing on PATH.
        executable(&home.path().join(".local/bin/claude"));
        let none = |_: &str| None;
        assert_eq!(
            locate_with(home.path(), &none, Some(&[])).map(|found| found.executable),
            Some(home.path().join(".local/bin/claude"))
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_desktop_apps_copy_is_used_without_an_installed_claude() {
        let home = tempfile::tempdir().unwrap();
        let bundle = copy(
            &crate::claude_desktop::app_dir(home.path()),
            "2.1.331",
            "5cdc5c10ac5c",
            true,
        );
        let none = |_: &str| None;
        assert_eq!(
            locate_with(home.path(), &none, Some(&[])).map(|found| found.origin),
            Some(Origin::DesktopApp {
                bundle: bundle.clone()
            })
        );
        // A copy that is not Anthropic's signed bundle is never run.
        assert!(!signed_by_anthropic(&bundle));
    }

    #[test]
    fn the_script_runs_claude_code_login_and_removes_itself() {
        let script = script(
            Path::new("/Users/me/Library/Application Support/Claude/it's/claude"),
            Path::new("/tmp/agent relay/sign-in.done"),
        );
        assert!(script.starts_with("#!/bin/sh\n"));
        assert!(script.contains("rm -f \"$0\"\n"));
        assert!(script.contains("unset CLAUDE_CONFIG_DIR\n"));
        assert!(script.contains(
            "if '/Users/me/Library/Application Support/Claude/it'\\''s/claude' auth login; then"
        ));
        assert!(!script.contains("security "));
        // Success, and only success, tells the app the login was written.
        let (succeeded, failed) = script.split_once("else\n").unwrap();
        assert!(succeeded.contains("  : > '/tmp/agent relay/sign-in.done'\n"));
        assert!(!failed.contains("sign-in.done"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_login_counts_as_finished_only_once_the_script_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let done = dir.path().join("sign-in.done");
        let mut finished = None;
        // An item is there, but the script has not reported: an old or
        // unusable login, so the watch keeps waiting.
        assert!(!ready_to_ask(&mut finished, Some(&done), &|| true));
        std::fs::write(&done, "").unwrap();
        // Reported, but the item is not found yet (or the lookup failed).
        assert!(!ready_to_ask(&mut finished, Some(&done), &|| false));
        assert!(!done.exists(), "the done file is consumed");
        // A later poll that finds the item still asks.
        assert!(ready_to_ask(&mut finished, Some(&done), &|| true));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn only_the_latest_clicks_sign_in_counts() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("a.done"), dir.path().join("b.done"));

        // B supersedes A before A finishes: A's late report never counts.
        let mut finished = None;
        assert!(!ready_to_ask(&mut finished, Some(&a), &|| true));
        std::fs::write(&a, "").unwrap();
        assert!(!ready_to_ask(&mut finished, Some(&b), &|| true));
        std::fs::write(&b, "").unwrap();
        assert!(ready_to_ask(&mut finished, Some(&b), &|| true));

        // A finishes while the item is not found yet, then B starts: the
        // watch waits for B instead of asking on A's sign-in.
        let mut finished = None;
        std::fs::write(&a, "").unwrap();
        assert!(!ready_to_ask(&mut finished, Some(&a), &|| false));
        assert!(!ready_to_ask(&mut finished, Some(&b), &|| true));
        std::fs::write(&b, "").unwrap();
        assert!(ready_to_ask(&mut finished, Some(&b), &|| true));
    }

    #[cfg(unix)]
    #[test]
    fn a_copy_in_a_folder_others_can_write_is_not_run() {
        use std::os::unix::fs::PermissionsExt;
        for writable in [
            "claude-code",
            "claude-code/2.1.2",
            "claude-code/2.1.2/b",
            "claude-code/2.1.2/b/claude.app",
            "claude-code/2.1.2/b/claude.app/Contents",
            "claude-code/2.1.2/b/claude.app/Contents/MacOS",
        ] {
            let app = tempfile::tempdir().unwrap();
            std::fs::set_permissions(app.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
            let shared = copy(app.path(), "2.1.2", "b", true);
            std::fs::set_permissions(
                app.path().join(writable),
                std::fs::Permissions::from_mode(0o777),
            )
            .unwrap();
            assert_eq!(desktop_app_copy(app.path()), None, "{writable}");
            std::fs::set_permissions(
                app.path().join(writable),
                std::fs::Permissions::from_mode(0o755),
            )
            .unwrap();
            assert_eq!(
                desktop_app_copy(app.path()).map(|found| found.origin),
                Some(Origin::DesktopApp { bundle: shared }),
                "{writable}"
            );
        }
        // The app's own data folder counts too.
        let app = tempfile::tempdir().unwrap();
        copy(app.path(), "2.1.2", "b", true);
        std::fs::set_permissions(app.path(), std::fs::Permissions::from_mode(0o777)).unwrap();
        assert_eq!(desktop_app_copy(app.path()), None);
    }

    /// Runs on Linux too, where a link's own mode is always 0777, so the
    /// writable-by-others check refuses a link even without the link check;
    /// on macOS a link has the umask's mode and only the link check refuses
    /// it. Either way no link anywhere in the chain is followed.
    #[cfg(unix)]
    #[test]
    fn a_linked_copy_is_not_run() {
        use std::os::unix::fs::PermissionsExt;
        for linked in [
            "claude-code",
            "claude-code/2.1.2",
            "claude-code/2.1.2/b",
            "claude-code/2.1.2/b/claude.app",
            "claude-code/2.1.2/b/claude.app/Contents",
            "claude-code/2.1.2/b/claude.app/Contents/MacOS",
            "claude-code/2.1.2/b/claude.app/Contents/MacOS/claude",
        ] {
            let app = tempfile::tempdir().unwrap();
            std::fs::set_permissions(app.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
            copy(app.path(), "2.1.2", "b", true);
            // The same file or folder, moved elsewhere and linked back.
            let elsewhere = tempfile::tempdir().unwrap();
            let real = elsewhere.path().join("real");
            std::fs::rename(app.path().join(linked), &real).unwrap();
            std::os::unix::fs::symlink(&real, app.path().join(linked)).unwrap();
            assert_eq!(desktop_app_copy(app.path()), None, "{linked}");
            // A link to nothing is refused too.
            std::fs::remove_file(app.path().join(linked)).unwrap();
            std::os::unix::fs::symlink(elsewhere.path().join("gone"), app.path().join(linked))
                .unwrap();
            assert_eq!(desktop_app_copy(app.path()), None, "{linked} broken");
        }
    }

    #[test]
    fn the_sign_in_is_available_only_with_a_claude_to_run() {
        let home = tempfile::tempdir().unwrap();
        let none = |_: &str| None;
        assert!(!available_with(home.path(), &none, Some(&[])));
        let bin = home.path().join("bin");
        #[cfg(unix)]
        executable(&bin.join("claude"));
        #[cfg(windows)]
        {
            std::fs::create_dir_all(&bin).unwrap();
            std::fs::write(bin.join("claude.exe"), "").unwrap();
        }
        let path = bin.to_string_lossy().to_string();
        let env = |key: &str| (key == "PATH").then(|| path.clone());
        assert!(locate_with(home.path(), &env, Some(&[])).is_some());
        // macOS and Windows open it; Linux has a claude to run but no
        // terminal to open it in, so Settings never offers it there.
        #[cfg(any(target_os = "macos", windows))]
        assert!(available_with(home.path(), &env, Some(&[])));
        #[cfg(not(any(target_os = "macos", windows)))]
        assert!(!available_with(home.path(), &env, Some(&[])));
    }

    #[test]
    fn the_login_command_clears_claude_config_dir() {
        let command = login_command(Path::new("claude"), None);
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            [std::ffi::OsStr::new("auth"), std::ffi::OsStr::new("login")]
        );
        assert!(command
            .get_envs()
            .any(|(key, value)| key == "CLAUDE_CONFIG_DIR" && value.is_none()));
    }

    #[test]
    fn the_account_login_command_names_its_folder_and_drops_overrides() {
        let command = login_command(Path::new("claude"), Some(Path::new("/home/me/.claude-2")));
        let envs: Vec<_> = command.get_envs().collect();
        assert!(envs.iter().any(|(key, value)| *key == "CLAUDE_CONFIG_DIR"
            && *value == Some(std::ffi::OsStr::new("/home/me/.claude-2"))));
        for key in OVERRIDES {
            assert!(envs
                .iter()
                .any(|(name, value)| *name == std::ffi::OsStr::new(key) && value.is_none()));
        }
    }

    #[test]
    fn the_account_script_signs_in_to_its_folder() {
        let script = account_script(
            Path::new("/usr/local/bin/claude"),
            Path::new("/Users/me/.claude-2"),
        );
        assert!(script.starts_with("#!/bin/sh\n"));
        assert!(script.contains("rm -f \"$0\"\n"));
        assert!(
            script.contains("CLAUDE_CONFIG_DIR='/Users/me/.claude-2'\nexport CLAUDE_CONFIG_DIR\n")
        );
        assert!(script.contains("unset ANTHROPIC_API_KEY\n"));
        assert!(script.contains("unset CLAUDE_CODE_OAUTH_TOKEN\n"));
        assert!(script.contains("if '/usr/local/bin/claude' auth login; then"));
        assert!(!script.contains("security "));
    }

    #[cfg(not(any(target_os = "macos", windows)))]
    #[test]
    fn linux_makes_the_account_folder_and_says_what_to_run() {
        let home = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(home.path().join(".claude")).unwrap();
        let refused = start_account(home.path()).unwrap_err();
        let folder = home.path().join(".claude-2");
        assert!(folder.is_dir());
        assert_eq!(refused, account_unavailable(&folder));
        assert!(refused.contains("claude auth login"));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn every_sign_in_writes_a_script_of_its_own() {
        let (first, first_done) = write_script(Path::new("/usr/bin/true")).unwrap();
        let (second, second_done) = write_script(Path::new("/usr/bin/true")).unwrap();
        assert_ne!(first, second);
        assert_ne!(first_done, second_done);
        assert!(first.is_file() && second.is_file());
        let _ = std::fs::remove_file(first);
        let _ = std::fs::remove_file(second);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_sign_in_removes_only_old_scripts_that_never_ran() {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("agent-relay-claude-sign-in");
        let old = std::time::SystemTime::now() - 2 * LEFTOVER_AFTER;
        let write = |name: &str, mode: u32, written: std::time::SystemTime| {
            let path = dir.join(name);
            let file = std::fs::File::create(&path).unwrap();
            file.set_modified(written).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
            path
        };
        std::fs::create_dir_all(&dir).unwrap();
        let leftover = write("Claude Code sign-in 1-2-0.command", 0o700, old);
        let unconsumed = write("Claude Code sign-in 1-2-0.done", 0o600, old);
        let now = std::time::SystemTime::now();
        let recent = write("Claude Code sign-in 1-3-0.command", 0o700, now);
        let shared = write("Claude Code sign-in 1-4-0.command", 0o744, old);
        let other = write("notes.command", 0o700, old);
        let target = write("target", 0o700, old);
        let link = dir.join("Claude Code sign-in 1-5-0.command");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        // The link itself owner-only and old, so only the link check keeps it.
        use nix::sys::stat::{fchmodat, lutimes, FchmodatFlags, Mode};
        fchmodat(None, &link, Mode::S_IRWXU, FchmodatFlags::NoFollowSymlink).unwrap();
        let ago = nix::sys::time::TimeVal::new(1_000_000_000, 0);
        lutimes(&link, &ago, &ago).unwrap();
        let (written, _) = write_script_in(&dir, Path::new("/usr/bin/true")).unwrap();
        assert!(!leftover.exists());
        assert!(
            !unconsumed.exists(),
            "an old done file no watch consumed goes too"
        );
        for kept in [&recent, &shared, &other, &target, &written] {
            assert!(kept.is_file(), "{}", kept.display());
        }
        assert!(link.symlink_metadata().is_ok());
    }

    #[test]
    fn refusals_name_the_terminal_this_platform_has() {
        for refusal in [NOT_FOUND, NOT_STARTED] {
            if cfg!(target_os = "macos") {
                assert!(refusal.ends_with("in Terminal"), "{refusal}");
            } else {
                assert!(refusal.ends_with("in a terminal"), "{refusal}");
            }
        }
    }

    #[cfg(not(any(target_os = "macos", windows)))]
    #[test]
    fn linux_reports_the_sign_in_unavailable() {
        let home = tempfile::tempdir().unwrap();
        assert!(!available(home.path()));
        assert_eq!(start(home.path()), Err(UNAVAILABLE.to_string()));
    }
}
