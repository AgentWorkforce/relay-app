//! Claude Code's own sign-in for another Claude account ("Add Claude
//! Account…"): a new `.claude-<n>` folder beside the person's Claude Code
//! folder ([`crate::claude_accounts`]), which `claude auth login` signs in
//! to through `CLAUDE_CONFIG_DIR`. The `claude` it runs is found and checked
//! as for the default sign-in ([`crate::claude_sign_in`]).
//!
//! The person's default folder is never signed in to from here, so no
//! refusal advises a bare `claude auth login`, which would sign in to it:
//! one that comes before the folder exists says to try again, and one that
//! comes after names the folder in the command it gives
//! ([`crate::account_command`]).
use crate::account_command::{scoped, TERMINAL};
use crate::claude_accounts::Prepared;
use crate::claude_sign_in::{Command, Origin};
use std::path::Path;

/// No `claude` to run; nothing was made.
pub const NOT_FOUND: &str = "Agent Relay could not find Claude Code on this computer. Install Claude Code, then try Add Claude Account again";
/// The desktop app's copy failed its signature check; nothing was made.
pub const NOT_VERIFIED: &str = "The Claude Code that Claude's desktop app includes could not be verified as Anthropic's, so Agent Relay did not run it. Install Claude Code, then try Add Claude Account again";
/// The sign-in did not open and whether a folder was made is not known.
pub const NOT_STARTED: &str =
    "Agent Relay could not open Claude Code's sign-in for another account. Try Add Claude Account again";
/// How Linux's refusal starts, which Settings shows as instructions rather
/// than an error.
pub const UNAVAILABLE_LEAD: &str =
    "Starting Claude Code's sign-in from Agent Relay is not available on Linux.";

/// The command that signs in to the account in `folder`, for this
/// platform's shell, with Claude Code's auth overrides cleared as the
/// macOS script and the Windows console clear them.
pub fn login_command(folder: &Path) -> String {
    scoped(
        "CLAUDE_CONFIG_DIR",
        folder,
        crate::claude_sign_in::OVERRIDES,
        &["claude", "auth", "login"],
    )
}

/// What Linux says to run for the account in `folder`.
pub fn account_unavailable(folder: &Path) -> String {
    format!(
        "{UNAVAILABLE_LEAD} Agent Relay made {} for the account: run {} in a terminal",
        folder.display(),
        login_command(folder)
    )
}

/// Why the sign-in for the account in `folder` did not open.
pub fn not_started(folder: &Path) -> String {
    format!(
        "Agent Relay could not open Claude Code's sign-in. Agent Relay made {} for the account: run {} in {TERMINAL}",
        folder.display(),
        login_command(folder)
    )
}

/// What adding an account is done with, so a test can stand in for this
/// computer's `claude` and terminal.
pub(crate) struct Steps<'a> {
    /// Whether this platform opens the sign-in ([`crate::claude_sign_in::SUPPORTED`]).
    pub supported: bool,
    /// The `claude` to run, if any.
    pub locate: &'a dyn Fn() -> Option<Command>,
    /// Whether the desktop app's copy at this bundle is Anthropic's.
    pub verified: &'a dyn Fn(&Path) -> bool,
    /// Opens the sign-in of `executable` for the folder.
    pub open: &'a dyn Fn(&Path, &Path) -> Result<(), String>,
}

/// Opens Claude Code's sign-in for another Claude account. `Ok` is the
/// folder it signs in to. Linux opens no terminal, so it makes the folder
/// and says what to run there.
pub fn start_account(home: &Path) -> Result<Prepared, String> {
    let env = |key: &str| std::env::var(key).ok();
    let default = agent_relay_node::relay::claude_dirs::default_home(&env, home);
    start_account_with(
        &default,
        &Steps {
            supported: crate::claude_sign_in::SUPPORTED,
            locate: &|| crate::claude_sign_in::locate(home, &env),
            verified: &crate::claude_sign_in::signed_by_anthropic,
            open: &open_account,
        },
    )
}

/// [`start_account`] beside the person's Claude Code folder `default`.
/// Everything that can refuse without a folder does so before one is made.
pub(crate) fn start_account_with(default: &Path, steps: &Steps) -> Result<Prepared, String> {
    if !steps.supported {
        let prepared = crate::claude_accounts::prepare(default)?;
        return Err(account_unavailable(&prepared.folder));
    }
    let command = (steps.locate)().ok_or_else(|| NOT_FOUND.to_string())?;
    if let Origin::DesktopApp { bundle } = &command.origin {
        if !(steps.verified)(bundle) {
            return Err(NOT_VERIFIED.to_string());
        }
    }
    let prepared = crate::claude_accounts::prepare(default)?;
    (steps.open)(&command.executable, &prepared.folder)?;
    Ok(prepared)
}

/// The `.command` script that runs `executable auth login` in Terminal for
/// the account in `folder` (`CLAUDE_CONFIG_DIR`), says how it went and
/// removes itself. Nothing is read from what the sign-in stores, so there
/// is no Keychain access to ask for and its done file goes unused.
pub fn account_script(executable: &Path, folder: &Path) -> String {
    use crate::claude_sign_in::shell_quote;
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
        unset = crate::claude_sign_in::unset_overrides(),
        folder = shell_quote(&folder.to_string_lossy()),
        executable = shell_quote(&executable.to_string_lossy()),
    )
}

#[cfg(target_os = "macos")]
fn open_account(executable: &Path, folder: &Path) -> Result<(), String> {
    use crate::claude_sign_in::{open_script, SCRIPT_PREFIX};
    let dir = std::env::temp_dir().join("agent-relay-claude-sign-in");
    if open_script(&dir, SCRIPT_PREFIX, account_script(executable, folder)) {
        Ok(())
    } else {
        Err(not_started(folder))
    }
}

#[cfg(windows)]
fn open_account(executable: &Path, folder: &Path) -> Result<(), String> {
    crate::claude_sign_in::open_console(executable, Some(folder)).map_err(|_| not_started(folder))
}

#[cfg(not(any(target_os = "macos", windows)))]
fn open_account(_executable: &Path, folder: &Path) -> Result<(), String> {
    Err(account_unavailable(folder))
}

/// The folder a sign-in that opened signs in to, as `claude_account.add`
/// answers.
pub fn added(prepared: Prepared) -> crate::contract::account::ClaudeAccountAdded {
    crate::contract::account::ClaudeAccountAdded {
        path: prepared.folder.to_string_lossy().into_owned(),
        not_shared: prepared.not_shared,
    }
}

#[cfg(test)]
mod tests;
