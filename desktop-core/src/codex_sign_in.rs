//! Codex's own sign-in (`codex login`) for another Codex account, from
//! Settings: a new `.codex-<n>` home beside the person's Codex home
//! ([`crate::codex_accounts`]), which the sign-in signs in to through
//! `CODEX_HOME`.
//!
//! The command is Codex's, run where the person can see and answer it, and
//! nothing here reads, copies or logs what it stores. The `codex` that runs
//! is the one the core uses ([`CodexConfig`]'s own search: the Codex app's,
//! a version-managed or npm install, else one on `PATH`). On macOS it runs
//! in Terminal through a `.command` file opened with `open`, which raises no
//! Automation prompt; on Windows in a console of its own. Linux has no way
//! here to open a terminal the person chose, so it makes the home and says
//! what to run there.
//!
//! [`CodexConfig`]: agent_relay_node::relay::codex::CodexConfig
use std::path::{Path, PathBuf};

/// Why the sign-in cannot start, as Settings shows it. None advises a bare
/// `codex login`, which would sign in to the person's default home: one
/// that comes before the new home exists says to try again, and one after
/// names the home in its command ([`crate::account_command`]).
///
/// No `codex` to run; nothing was made.
pub const NOT_FOUND: &str =
    "Agent Relay could not find Codex on this computer. Install Codex, then try Add Codex Account again";
/// The sign-in did not open and whether a home was made is not known.
pub const NOT_STARTED: &str =
    "Agent Relay could not open Codex's sign-in for another account. Try Add Codex Account again";
/// How Linux's refusal starts, which Settings shows as instructions rather
/// than an error.
pub const UNAVAILABLE_LEAD: &str =
    "Starting Codex's sign-in from Agent Relay is not available on Linux.";

/// Whether this platform can open Codex's sign-in for the person.
pub const SUPPORTED: bool = cfg!(any(target_os = "macos", windows));

/// Variables that would make Codex use a login other than the one in its
/// home, or keep its state outside it, removed from every sign-in: API
/// keys and access tokens (`CODEX_API_KEY`, `OPENAI_API_KEY`,
/// `CODEX_ACCESS_TOKEN`), workload identity (`OPENAI_IDENTITY_TOKEN_*`,
/// `OPENAI_FEDERATION_RULE_ID`, `OPENAI_WORKLOAD_IDENTITY_CONTEXT`,
/// `OPENAI_SPIFFE_*`) and a separate state folder (`CODEX_SQLITE_HOME`,
/// which the core skips).
pub const OVERRIDES: &[&str] = &[
    "CODEX_API_KEY",
    "OPENAI_API_KEY",
    "CODEX_ACCESS_TOKEN",
    "OPENAI_IDENTITY_TOKEN_FILE",
    "OPENAI_IDENTITY_TOKEN_SOURCE",
    "OPENAI_FEDERATION_RULE_ID",
    "OPENAI_WORKLOAD_IDENTITY_CONTEXT",
    "OPENAI_SPIFFE_ID",
    "OPENAI_SPIFFE_AUDIENCE",
    "CODEX_SQLITE_HOME",
];

/// The person's Codex home (`CODEX_HOME`, else `~/.codex`) and the `codex`
/// a sign-in would run, as the core finds them.
fn codex(home: &Path) -> (PathBuf, Option<PathBuf>) {
    use agent_relay_node::relay::codex::CodexConfig;
    let config = CodexConfig::from_env(&|key| std::env::var(key).ok(), home);
    (config.home, config.executable)
}

/// Opens Codex's sign-in for another Codex account. `Ok` is the new home.
/// Linux opens no terminal, so it makes the home and says what to run.
pub fn start_account(home: &Path) -> Result<PathBuf, String> {
    let (default, executable) = codex(home);
    if !SUPPORTED {
        let folder = crate::codex_accounts::prepare(&default)?;
        return Err(account_unavailable(&folder));
    }
    let executable = executable.ok_or_else(|| NOT_FOUND.to_string())?;
    let folder = crate::codex_accounts::prepare(&default)?;
    open_account(&executable, &folder)?;
    Ok(folder)
}

/// The command that signs in to the account in `folder`, for this
/// platform's shell.
pub fn login_command(folder: &Path) -> String {
    crate::account_command::scoped("CODEX_HOME", folder, OVERRIDES, &["codex", "login"])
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
        "Agent Relay could not open Codex's sign-in. Agent Relay made {} for the account: run {} in {}",
        folder.display(),
        login_command(folder),
        crate::account_command::TERMINAL
    )
}

/// The `.command` script that runs `executable login` in Terminal for the
/// account in `folder` (`CODEX_HOME`), says how it went and removes itself.
pub fn account_script(executable: &Path, folder: &Path) -> String {
    use crate::claude_sign_in::shell_quote;
    let unset: String = OVERRIDES
        .iter()
        .map(|key| format!("unset {key}\n"))
        .collect();
    format!(
        "#!/bin/sh\n\
         # Opened by Agent Relay: Codex's own sign-in, for another Codex account.\n\
         rm -f \"$0\"\n\
         {unset}\
         CODEX_HOME={folder}\n\
         export CODEX_HOME\n\
         clear\n\
         echo 'Signing in to another Codex account for Agent Relay.'\n\
         echo 'Sign in with the account you want to add. If your browser is already signed in to ChatGPT with another account, open the sign-in link in a private window.'\n\
         echo\n\
         if {executable} login; then\n\
         \x20 echo\n\
         \x20 echo 'Signed in. Agent Relay now uses this account too. You can close this window.'\n\
         else\n\
         \x20 echo\n\
         \x20 echo 'Codex sign-in did not finish. Try Add Codex Account again from Agent Relay Settings.'\n\
         fi\n",
        folder = shell_quote(&folder.to_string_lossy()),
        executable = shell_quote(&executable.to_string_lossy()),
    )
}

#[cfg(target_os = "macos")]
fn open_account(executable: &Path, folder: &Path) -> Result<(), String> {
    let dir = std::env::temp_dir().join("agent-relay-codex-sign-in");
    if crate::claude_sign_in::open_script(&dir, "Codex sign-in", account_script(executable, folder))
    {
        Ok(())
    } else {
        Err(not_started(folder))
    }
}

/// A console of its own, so the person sees and answers the sign-in.
#[cfg(windows)]
fn open_account(executable: &Path, folder: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
    login_process(executable, folder)
        .creation_flags(CREATE_NEW_CONSOLE)
        .spawn()
        .map(drop)
        .map_err(|_| not_started(folder))
}

#[cfg(not(any(target_os = "macos", windows)))]
fn open_account(_executable: &Path, folder: &Path) -> Result<(), String> {
    Err(account_unavailable(folder))
}

/// `executable login` with `CODEX_HOME` naming `folder` and every
/// [`OVERRIDES`] variable removed. Windows runs it in a console of its own.
#[cfg_attr(not(windows), allow(dead_code))]
fn login_process(executable: &Path, folder: &Path) -> std::process::Command {
    let mut command = std::process::Command::new(executable);
    command.arg("login");
    for key in OVERRIDES {
        command.env_remove(key);
    }
    command.env("CODEX_HOME", folder);
    command
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_login_command_names_its_home_and_drops_overrides() {
        let command = login_process(Path::new("codex"), Path::new("/home/me/.codex-2"));
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            [std::ffi::OsStr::new("login")]
        );
        let envs: Vec<_> = command.get_envs().collect();
        assert!(envs.iter().any(|(key, value)| *key == "CODEX_HOME"
            && *value == Some(std::ffi::OsStr::new("/home/me/.codex-2"))));
        for key in OVERRIDES {
            assert!(envs
                .iter()
                .any(|(name, value)| *name == std::ffi::OsStr::new(key) && value.is_none()));
        }
    }

    #[test]
    fn the_account_script_signs_in_to_its_home() {
        let script = account_script(
            Path::new("/usr/local/bin/codex"),
            Path::new("/Users/me/.codex-2"),
        );
        assert!(script.starts_with("#!/bin/sh\n"));
        assert!(script.contains("rm -f \"$0\"\n"));
        assert!(script.contains("CODEX_HOME='/Users/me/.codex-2'\nexport CODEX_HOME\n"));
        for key in [
            "CODEX_API_KEY",
            "OPENAI_API_KEY",
            "CODEX_ACCESS_TOKEN",
            "CODEX_SQLITE_HOME",
        ] {
            assert!(script.contains(&format!("unset {key}\n")), "{key}");
        }
        assert!(script.contains("if '/usr/local/bin/codex' login; then"));
        assert!(!script.contains("auth.json"));
    }

    #[cfg(not(any(target_os = "macos", windows)))]
    #[test]
    fn linux_makes_the_account_home_and_says_what_to_run() {
        let home = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(home.path().join(".codex")).unwrap();
        let refused = start_account(home.path()).unwrap_err();
        let folder = home.path().join(".codex-2");
        assert!(folder.is_dir());
        assert_eq!(refused, account_unavailable(&folder));
        assert!(refused.contains(&login_command(&folder)));
    }

    /// No refusal advises a bare `codex login`, which would sign in to the
    /// default home; those after the new home exists name it.
    #[test]
    fn refusals_never_advise_the_default_homes_sign_in() {
        use crate::account_command::advises_unscoped;
        let folder = Path::new("/home/Jo's home/.codex-2");
        for refusal in [
            NOT_FOUND.to_string(),
            NOT_STARTED.to_string(),
            not_started(folder),
            account_unavailable(folder),
        ] {
            assert!(
                !advises_unscoped(&refusal, "CODEX_HOME", "codex login"),
                "{refusal}"
            );
        }
        assert!(!NOT_FOUND.contains("codex login"));
        assert!(!NOT_STARTED.contains("codex login"));
        assert!(not_started(folder).contains(&login_command(folder)));
        #[cfg(not(windows))]
        {
            let unset: String = OVERRIDES.iter().map(|key| format!("-u {key} ")).collect();
            assert_eq!(
                login_command(folder),
                format!(r"env {unset}CODEX_HOME='/home/Jo'\''s home/.codex-2' codex login")
            );
        }
        #[cfg(windows)]
        {
            let command = login_command(Path::new(r"C:\Users\me\.codex-2"));
            assert!(
                command.starts_with("Remove-Item Env:CODEX_API_KEY, "),
                "{command}"
            );
            assert!(command.ends_with(r"; $env:CODEX_HOME='C:\Users\me\.codex-2'; codex login"));
            for key in OVERRIDES {
                assert!(command.contains(&format!("Env:{key}")), "{key}");
            }
        }
    }

    /// The command Linux shows sets the home and clears every override in a
    /// real shell, as the macOS script and the Windows console do.
    #[cfg(unix)]
    #[test]
    fn the_command_given_clears_the_overrides_in_a_shell() {
        let folder = Path::new("/home/Jo's home/.codex-2");
        let probe = login_command(folder).replace(
            " codex login",
            r#" sh -c 'printf "%s|%s" "$CODEX_HOME" "${OPENAI_API_KEY-unset}${CODEX_API_KEY-unset}"'"#,
        );
        let output = std::process::Command::new("/bin/sh")
            .args(["-c", &probe])
            .env("OPENAI_API_KEY", "a key")
            .env("CODEX_API_KEY", "another")
            .output()
            .unwrap();
        assert_eq!(
            String::from_utf8(output.stdout).unwrap(),
            format!("{}|unsetunset", folder.display())
        );
    }
}
