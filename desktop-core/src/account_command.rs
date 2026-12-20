//! The command Settings tells the person to type for an account folder Agent
//! Relay made ("Add Claude Account…", "Add Codex Account…" and the other
//! providers'): the provider's command with the variable that names the
//! folder set for it, quoted for the shell this platform's terminal runs.
//!
//! Advice for an added account always names its folder: a bare
//! `claude auth login` or `codex login` signs in to the person's default
//! folder, the login they already use. A refusal that comes before any
//! folder exists gives no command at all.
//!
//! A sign-in command also clears the variables that would make the
//! provider sign in with something other than the folder's login (its
//! `OVERRIDES`), as the macOS scripts `unset` them and Windows removes them
//! from its console: `env -u NAME …` in a POSIX shell, `Remove-Item
//! Env:NAME` in PowerShell.
//!
//! macOS and Linux terminals run a POSIX shell; Windows Terminal and the
//! console open PowerShell, where `$env:NAME='…'` sets the variable.
use std::path::Path;

/// The shell a command is written for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shell {
    /// `sh`, `zsh`, `bash`: macOS and Linux.
    Posix,
    /// Windows PowerShell and PowerShell 7.
    PowerShell,
}

/// The shell this platform's terminal runs.
pub const SHELL: Shell = if cfg!(windows) {
    Shell::PowerShell
} else {
    Shell::Posix
};

/// How this platform's refusals name where to type a command: macOS names
/// its Terminal app, Windows PowerShell, Linux "a terminal".
#[cfg(target_os = "macos")]
pub const TERMINAL: &str = "Terminal";
#[cfg(windows)]
pub const TERMINAL: &str = "PowerShell";
#[cfg(not(any(target_os = "macos", windows)))]
pub const TERMINAL: &str = "a terminal";

/// `words` run with `variable` naming `folder` and each of `clear` unset,
/// for this platform's shell.
pub fn scoped(variable: &str, folder: &Path, clear: &[&str], words: &[&str]) -> String {
    scoped_for(SHELL, variable, &folder.to_string_lossy(), clear, words)
}

/// [`scoped`] for `shell`.
pub fn scoped_for(
    shell: Shell,
    variable: &str,
    folder: &str,
    clear: &[&str],
    words: &[&str],
) -> String {
    let words = words.join(" ");
    match shell {
        Shell::Posix => {
            let unset: String = clear.iter().map(|key| format!("-u {key} ")).collect();
            let env = if clear.is_empty() {
                String::new()
            } else {
                format!("env {unset}")
            };
            format!("{env}{variable}={} {words}", posix_quote(folder))
        }
        Shell::PowerShell => {
            let remove = if clear.is_empty() {
                String::new()
            } else {
                let paths: Vec<String> = clear.iter().map(|key| format!("Env:{key}")).collect();
                format!("Remove-Item {} -ErrorAction Ignore; ", paths.join(", "))
            };
            format!(
                "{remove}$env:{variable}={}; {words}",
                powershell_quote(folder)
            )
        }
    }
}

/// `text` as one POSIX shell word: as it is when every character is one
/// the shell leaves alone, else in single quotes.
pub fn posix_quote(text: &str) -> String {
    let plain = !text.is_empty()
        && !text.starts_with('~')
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "/._-+,:@%=".contains(c));
    if plain {
        text.to_string()
    } else {
        format!("'{}'", text.replace('\'', r"'\''"))
    }
}

/// `text` as one PowerShell string: in single quotes, where nothing
/// expands and a quote is written twice.
pub fn powershell_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

/// Whether `message` advises running `login` (`claude auth login`, `codex
/// login`) without `variable` set for it in the same command: advice that
/// would sign in to the default folder rather than an added account's.
pub fn advises_unscoped(message: &str, variable: &str, login: &str) -> bool {
    let posix = format!("{variable}=");
    let powershell = format!("$env:{variable}=");
    message.match_indices(login).any(|(at, _)| {
        let before = &message[..at];
        // The command starts where the sentence's "run " is.
        let command = before
            .rfind("run ")
            .map_or(before, |run| &before[run + 4..]);
        !(command.contains(&posix) || command.contains(&powershell))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_path_is_left_as_it_is_and_any_other_is_quoted() {
        assert_eq!(posix_quote("/home/me/.claude-2"), "/home/me/.claude-2");
        assert_eq!(
            posix_quote("/home/my folder/.claude-2"),
            "'/home/my folder/.claude-2'"
        );
        assert_eq!(
            posix_quote("/home/it's/.claude-2"),
            r"'/home/it'\''s/.claude-2'"
        );
        assert_eq!(posix_quote("/home/$USER/x"), "'/home/$USER/x'");
        assert_eq!(posix_quote("~/x"), "'~/x'");
        assert_eq!(posix_quote(""), "''");
    }

    #[test]
    fn the_command_sets_the_folder_for_each_shell() {
        assert_eq!(
            scoped_for(
                Shell::Posix,
                "CLAUDE_CONFIG_DIR",
                "/home/my folder/.claude-2",
                &[],
                &["claude", "auth", "login"]
            ),
            "CLAUDE_CONFIG_DIR='/home/my folder/.claude-2' claude auth login"
        );
        assert_eq!(
            scoped_for(
                Shell::PowerShell,
                "CLAUDE_CONFIG_DIR",
                r"C:\Users\O'Neil\.claude-2",
                &[],
                &["claude", "auth", "login"]
            ),
            r"$env:CLAUDE_CONFIG_DIR='C:\Users\O''Neil\.claude-2'; claude auth login"
        );
    }

    #[test]
    fn a_sign_in_command_clears_the_overrides_in_each_shell() {
        let clear = ["ANTHROPIC_API_KEY", "CLAUDE_CODE_OAUTH_TOKEN"];
        assert_eq!(
            scoped_for(
                Shell::Posix,
                "CLAUDE_CONFIG_DIR",
                "/home/me/.claude-2",
                &clear,
                &["claude", "auth", "login"]
            ),
            "env -u ANTHROPIC_API_KEY -u CLAUDE_CODE_OAUTH_TOKEN CLAUDE_CONFIG_DIR=/home/me/.claude-2 claude auth login"
        );
        assert_eq!(
            scoped_for(
                Shell::PowerShell,
                "CLAUDE_CONFIG_DIR",
                r"C:\Users\me\.claude-2",
                &clear,
                &["claude", "auth", "login"]
            ),
            r"Remove-Item Env:ANTHROPIC_API_KEY, Env:CLAUDE_CODE_OAUTH_TOKEN -ErrorAction Ignore; $env:CLAUDE_CONFIG_DIR='C:\Users\me\.claude-2'; claude auth login"
        );
    }

    #[test]
    fn unscoped_advice_is_recognised() {
        let login = "claude auth login";
        let variable = "CLAUDE_CONFIG_DIR";
        assert!(advises_unscoped(
            "Install Claude Code, then run claude auth login in Terminal",
            variable,
            login
        ));
        assert!(!advises_unscoped(
            "Agent Relay made /h/.claude-2 for the account: run CLAUDE_CONFIG_DIR=/h/.claude-2 claude auth login in a terminal",
            variable,
            login
        ));
        assert!(!advises_unscoped(
            r"Agent Relay made C:\h\.claude-2 for the account: run $env:CLAUDE_CONFIG_DIR='C:\h\.claude-2'; claude auth login in PowerShell",
            variable,
            login
        ));
        assert!(!advises_unscoped(
            "run env -u ANTHROPIC_API_KEY CLAUDE_CONFIG_DIR=/h/.claude-2 claude auth login in a terminal",
            variable,
            login
        ));
        assert!(advises_unscoped(
            "run env -u ANTHROPIC_API_KEY claude auth login in a terminal",
            variable,
            login
        ));
        assert!(!advises_unscoped(
            "Try Add Claude Account again",
            variable,
            login
        ));
    }

    #[cfg(windows)]
    #[test]
    fn windows_writes_commands_for_powershell() {
        assert_eq!(SHELL, Shell::PowerShell);
        assert_eq!(TERMINAL, "PowerShell");
        assert_eq!(
            scoped(
                "CODEX_HOME",
                Path::new(r"C:\Users\me\.codex-2"),
                &[],
                &["codex", "login"]
            ),
            r"$env:CODEX_HOME='C:\Users\me\.codex-2'; codex login"
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn macos_and_linux_write_commands_for_a_posix_shell() {
        assert_eq!(SHELL, Shell::Posix);
        assert_eq!(
            scoped(
                "CODEX_HOME",
                Path::new("/Users/me/.codex-2"),
                &[],
                &["codex", "login"]
            ),
            "CODEX_HOME=/Users/me/.codex-2 codex login"
        );
    }
}
