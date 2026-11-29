//! The one command a renewal runs: what it is given, where it runs, and how
//! it is ended.
//!
//! No shell. The flags leave nothing of the person's to run or read: no
//! saved session, no tools, no hooks, plugins, skills, MCP servers or
//! `CLAUDE.md` (`--safe-mode`), and no user, project or local settings
//! (`--setting-sources ""`), which could also name another login
//! (`apiKeyHelper`, `env`). `--bare` is never used: it ignores the login.
//! Settings an administrator manages for the computer still apply, with
//! their hooks.
//!
//! The environment is built, not inherited: no API key, token, provider or
//! `CLAUDE_CONFIG_DIR` can reach it, so the login it uses, and renews, is
//! the default one in the person's home. Its folder is empty, private and
//! its own; it reads nothing and what it prints is discarded unread.
use super::Runner;
use crate::claude_locator::launch::{self, Launched, LaunchRefused};
use agent_relay_node::platform::fs as private_fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub(super) const PROMPT: &str = "Reply with OK";

/// The arguments, every one of them in `claude --help` (2.1.332). The prompt
/// follows `-p` at once: `--tools` takes every word after it that is not an
/// option.
pub(super) const ARGUMENTS: [&str; 18] = [
    "-p",
    PROMPT,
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
];

/// What is passed on when it is set: who and where the person is, and how
/// this network is reached.
pub(super) const PASSED_ON: [&str; 12] = [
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

/// What is always set. `CLAUDE_CODE_SKIP_PROMPT_HISTORY` keeps the prompt
/// out of Claude Code's history and `DISABLE_AUTOUPDATER` keeps the run from
/// updating Claude Code; neither is needed for anything above.
pub(super) const ALWAYS: [(&str, &str); 4] = [
    ("PATH", "/usr/bin:/bin:/usr/sbin:/sbin"),
    ("SHELL", "/bin/sh"),
    ("CLAUDE_CODE_SKIP_PROMPT_HISTORY", "1"),
    ("DISABLE_AUTOUPDATER", "1"),
];

/// The run's own folder, in the renewal folder: one path, so Claude Code
/// remembers one project, made anew for every run.
pub(super) const CWD: &str = "run";
/// How long a run may take.
pub(super) const LIMIT: Duration = Duration::from_secs(90);
const POLL: Duration = Duration::from_millis(100);

/// How a run went. Not whether it renewed anything: only the login says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ran {
    /// Nothing was started.
    NotLaunched,
    Ended,
    TimedOut,
    /// It was stopped because it was no longer wanted.
    Stopped,
}

/// An empty, private [`CWD`] under `kept`; `None` when there cannot be one,
/// and then nothing runs.
pub(super) fn empty_folder(kept: &Path) -> Option<PathBuf> {
    let folder = kept.join(CWD);
    // A run that was cut short left its folder; a link is removed, not
    // followed.
    if std::fs::symlink_metadata(&folder).is_ok_and(|m| m.file_type().is_dir()) {
        std::fs::remove_dir_all(&folder).ok()?;
    } else {
        let _ = std::fs::remove_file(&folder);
    }
    private_fs::private_dir(&mut std::fs::DirBuilder::new())
        .create(&folder)
        .ok()?;
    Some(folder)
}

/// Everything the command is given but its executable.
pub(super) fn configure(
    command: &mut Command,
    home: &Path,
    folder: &Path,
    env: &dyn Fn(&str) -> Option<std::ffi::OsString>,
) {
    command
        .args(ARGUMENTS)
        .current_dir(folder)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .env_clear()
        .env("HOME", home)
        .envs(ALWAYS);
    for name in PASSED_ON {
        if let Some(value) = env(name) {
            command.env(name, value);
        }
    }
}

/// Anthropic's Claude Code, found and verified for this run.
pub(super) struct ClaudeCode;

impl Runner for ClaudeCode {
    fn run(&self, home: &Path, folder: &Path, stop: &dyn Fn() -> bool) -> Ran {
        let Ok(verified) = launch::verified(home, &|key| std::env::var(key).ok()) else {
            return Ran::NotLaunched;
        };
        // Verifying takes a moment: still wanted?
        if stop() {
            return Ran::NotLaunched;
        }
        let env = |key: &str| std::env::var_os(key);
        match verified.launch(|command| configure(command, home, folder, &env)) {
            Ok(started) => wait(started, LIMIT, stop),
            // It ran for a moment before it was killed.
            Err(LaunchRefused::NotAnthropic) => Ran::Ended,
            Err(_) => Ran::NotLaunched,
        }
    }
}

/// Waits for it to end, at most `limit` and while it is wanted; past that
/// its whole process group is killed.
pub(super) fn wait(mut started: Launched, limit: Duration, stop: &dyn Fn() -> bool) -> Ran {
    let until = Instant::now() + limit;
    let ended = loop {
        if matches!(started.child.try_wait(), Ok(Some(_))) {
            return Ran::Ended;
        }
        if stop() {
            break Ran::Stopped;
        }
        if Instant::now() >= until {
            break Ran::TimedOut;
        }
        std::thread::sleep(POLL);
    };
    started.group.kill();
    let _ = started.child.wait();
    ended
}
