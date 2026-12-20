//! Another account for a provider whose command line keeps its login in a
//! folder that one environment variable moves, from Settings ("Add Grok
//! Account…" and the like): a new folder beside the provider's own, named
//! `<folder>-<n>`, and the provider's own sign-in for it.
//!
//! Claude Code (`claude_accounts`) and Codex (`codex_accounts`) have flows
//! of their own. The providers here ([`PROVIDERS`]) are the others whose
//! login lives in that folder, not in a fixed system credential entry,
//! checked against each command line:
//!
//! | Provider | Variable | Login |
//! |---|---|---|
//! | Grok | `GROK_HOME` (`~/.grok`) | `auth.json` there; `grok login` |
//! | GitHub Copilot CLI | `COPILOT_HOME` (`~/.copilot`) | the system credential store, one entry per GitHub user, chosen by `config.json` there; `copilot login` |
//! | Pi | `PI_CODING_AGENT_DIR` (`~/.pi/agent`) | `auth.json` there; `/login` in a session |
//!
//! So the account feels like the person's usual setup, the folder links
//! each provider's shared setup (settings, instructions, skills, hooks,
//! extensions and Relay's own entries, which are the person's on this
//! computer) from the default folder, where those exist. Nothing here
//! reads, copies or moves a login, and the files that hold or choose one
//! are never linked.
use crate::claude_accounts::{link_items, make_marked, MARKER};
use std::path::{Path, PathBuf};

/// One provider's account folders and sign-in.
#[derive(Debug)]
pub struct Provider {
    /// The provider's id in Settings (`grok`, `copilot`, `pi`).
    pub id: &'static str,
    /// Its name as Settings words it.
    pub name: &'static str,
    /// The variable that names the folder.
    pub variable: &'static str,
    /// The default folder, under the home folder, when the variable is not
    /// set.
    pub default: &'static str,
    /// What the default folder shares with each account's, by link.
    pub shared: &'static [&'static str],
    /// A file whose presence means the provider ran or signed in there.
    pub used: &'static [&'static str],
    /// The command and its sign-in arguments (none: the sign-in is in the
    /// session, as [`Provider::hint`] says).
    pub program: &'static str,
    pub login: &'static [&'static str],
    /// What the terminal tells the person before the command runs.
    pub hint: Option<&'static str>,
    /// Variables that would sign in with something other than the folder's
    /// login, removed from the sign-in.
    pub overrides: &'static [&'static str],
}

/// The providers an account can be added for here.
pub const PROVIDERS: &[Provider] = &[
    Provider {
        id: "grok",
        name: "Grok",
        variable: "GROK_HOME",
        default: ".grok",
        shared: &[
            "config.toml",
            "AGENTS.md",
            "hooks",
            "installed-plugins",
            "skills",
            "trusted_folders.toml",
        ],
        used: &["auth.json", "sessions"],
        program: "grok",
        login: &["login"],
        hint: None,
        overrides: &["XAI_API_KEY"],
    },
    Provider {
        id: "copilot",
        name: "Copilot CLI",
        variable: "COPILOT_HOME",
        default: ".copilot",
        shared: &[
            "settings.json",
            "mcp-config.json",
            "copilot-instructions.md",
            "hooks",
            "skills",
            "agents",
            "extensions",
            "installed-plugins",
        ],
        used: &["config.json", "session-state"],
        program: "copilot",
        login: &["login"],
        hint: None,
        overrides: &["COPILOT_GITHUB_TOKEN", "GH_TOKEN", "GITHUB_TOKEN"],
    },
    Provider {
        id: "pi",
        name: "Pi",
        variable: "PI_CODING_AGENT_DIR",
        default: ".pi/agent",
        shared: &[
            "settings.json",
            "AGENTS.md",
            "SYSTEM.md",
            "mcp.json",
            "extensions",
            "skills",
            "prompts",
            "themes",
        ],
        used: &["auth.json", "sessions"],
        program: "pi",
        login: &[],
        hint: Some("Type /login in Pi and choose the provider to sign in to."),
        overrides: &[
            "ANTHROPIC_API_KEY",
            "ANTHROPIC_OAUTH_TOKEN",
            "OPENAI_API_KEY",
            "GEMINI_API_KEY",
            "GROQ_API_KEY",
            "XAI_API_KEY",
            "OPENROUTER_API_KEY",
            "MISTRAL_API_KEY",
            "COPILOT_GITHUB_TOKEN",
            "GH_TOKEN",
            "GITHUB_TOKEN",
        ],
    },
];

/// The provider `id`, when an account can be added for it here.
pub fn provider(id: &str) -> Option<&'static Provider> {
    PROVIDERS.iter().find(|provider| provider.id == id)
}

/// The highest `n` tried for `<folder>-<n>`.
const MOST: u32 = 99;

impl Provider {
    /// The person's folder for this provider: the variable when set to an
    /// absolute or `~` path, else [`Provider::default`] under `home`.
    pub fn default_folder(&self, home: &Path, env: &dyn Fn(&str) -> Option<String>) -> PathBuf {
        env(self.variable)
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
            .and_then(|value| match value.strip_prefix("~/") {
                Some(rest) => Some(home.join(rest)),
                None => Some(PathBuf::from(&value)).filter(|path| path.is_absolute()),
            })
            .unwrap_or_else(|| home.join(self.default))
    }

    /// Why no folder could be made, as Settings shows it.
    pub fn not_made(&self) -> String {
        format!(
            "Agent Relay could not make a folder for another {} account beside your {} folder",
            self.name, self.name
        )
    }

    /// The folder the next account goes in, beside `default`: the first
    /// `<name>-<n>`, from 2, that is not there, or that Agent Relay made for
    /// an account the provider never signed in to or ran in.
    pub fn next_folder(&self, default: &Path) -> Option<PathBuf> {
        let parent = default.parent()?;
        let name = default.file_name()?.to_str()?;
        (2..=MOST)
            .map(|n| parent.join(format!("{name}-{n}")))
            .find(|folder| match std::fs::symlink_metadata(folder) {
                Err(error) => error.kind() == std::io::ErrorKind::NotFound,
                Ok(meta) => {
                    meta.is_dir()
                        && folder.join(MARKER).is_file()
                        && !self.used.iter().any(|name| folder.join(name).exists())
                }
            })
    }

    /// Makes the folder for the next account beside `default`, private to
    /// this user, marked as Agent Relay's and linked to the shared setup.
    pub fn prepare(&self, default: &Path) -> Result<PathBuf, String> {
        let folder = self.next_folder(default).ok_or_else(|| self.not_made())?;
        make_marked(
            &folder,
            &format!("Made by Agent Relay for another {} account.\n", self.name),
        )
        .map_err(|_| self.not_made())?;
        link_items(default, &folder, self.shared);
        Ok(folder)
    }

    /// How to use the account in `folder` from this platform's terminal,
    /// its path quoted for the shell ([`crate::account_command`]).
    pub fn run_command(&self, folder: &Path) -> String {
        crate::account_command::scoped(self.variable, folder, &[], &[self.program])
    }

    /// The sign-in command for the account in `folder`, as typed.
    pub fn login_command(&self, folder: &Path) -> String {
        let words: Vec<&str> = std::iter::once(self.program)
            .chain(self.login.iter().copied())
            .collect();
        crate::account_command::scoped(self.variable, folder, self.overrides, &words)
    }

    /// Why it could not start: the command was not found.
    pub fn not_found(&self) -> String {
        format!(
            "Agent Relay could not find {} on this computer. Install it, then try again",
            self.name
        )
    }

    /// Why it could not start: the terminal did not open.
    pub fn not_started(&self, folder: &Path) -> String {
        format!(
            "Agent Relay could not open {}'s sign-in. Run {} in {}",
            self.name,
            self.login_command(folder),
            crate::account_command::TERMINAL
        )
    }

    /// What Linux says to run for the account in `folder`.
    pub fn unavailable(&self, folder: &Path) -> String {
        format!(
            "Starting {0}'s sign-in from Agent Relay is not available on Linux. Agent Relay made {1} for the account: run {2} in a terminal",
            self.name,
            folder.display(),
            self.login_command(folder)
        )
    }

    /// The `.command` script that signs in to the account in `folder` in
    /// Terminal, says how it went and removes itself.
    pub fn script(&self, executable: &Path, folder: &Path) -> String {
        use crate::claude_sign_in::shell_quote;
        let unset: String = self
            .overrides
            .iter()
            .map(|key| format!("unset {key}\n"))
            .collect();
        let hint = self
            .hint
            .map(|hint| format!("echo {}\n", shell_quote(hint)))
            .unwrap_or_default();
        let command: Vec<String> = std::iter::once(shell_quote(&executable.to_string_lossy()))
            .chain(self.login.iter().map(|word| shell_quote(word)))
            .collect();
        format!(
            "#!/bin/sh\n\
             # Opened by Agent Relay: {name}'s own sign-in, for another {name} account.\n\
             rm -f \"$0\"\n\
             {unset}\
             {variable}={folder}\n\
             export {variable}\n\
             clear\n\
             echo {intro}\n\
             echo 'Sign in with the account you want to add. If your browser is already signed in with another account, open the sign-in link in a private window.'\n\
             {hint}\
             echo\n\
             if {command}; then\n\
             \x20 echo\n\
             \x20 echo {done}\n\
             else\n\
             \x20 echo\n\
             \x20 echo {failed}\n\
             fi\n",
            name = self.name,
            variable = self.variable,
            folder = shell_quote(&folder.to_string_lossy()),
            intro = shell_quote(&format!(
                "Signing in to another {} account for Agent Relay.",
                self.name
            )),
            command = command.join(" "),
            done = shell_quote(&format!(
                "Done. To use this account, run {}. You can close this window.",
                self.run_command(folder)
            )),
            failed = shell_quote(&format!(
                "{} sign-in did not finish. Try Add {} Account again from Agent Relay Settings.",
                self.name, self.name
            )),
        )
    }

    /// The command that signs in to the account in `folder`, with
    /// [`Provider::overrides`] removed. Windows runs it in a console of its
    /// own.
    #[cfg_attr(not(windows), allow(dead_code))]
    fn command(&self, executable: &Path, folder: &Path) -> std::process::Command {
        let mut command = std::process::Command::new(executable);
        command.args(self.login);
        for key in self.overrides {
            command.env_remove(key);
        }
        command.env(self.variable, folder);
        command
    }

    /// The provider's command line: for Grok the copy Grok keeps in its
    /// folder (where it installs itself), else on `PATH`, else where its
    /// installers put it (`~/.local/bin`, Homebrew, npm and Bun global
    /// folders, mise's newest Node).
    pub fn locate(
        &self,
        home: &Path,
        env: &dyn Fn(&str) -> Option<String>,
        default: &Path,
    ) -> Option<PathBuf> {
        self.locate_with(home, env, default, SYSTEM_FOLDERS)
    }

    /// [`Provider::locate`] with the system install folders given, so a
    /// test never finds this computer's commands.
    fn locate_with(
        &self,
        home: &Path,
        env: &dyn Fn(&str) -> Option<String>,
        default: &Path,
        system: &[&str],
    ) -> Option<PathBuf> {
        let mut folders = Vec::new();
        if self.id == "grok" {
            folders.push(default.join("bin"));
        }
        folders.extend(
            env("PATH")
                .map(|path| std::env::split_paths(&path).collect::<Vec<_>>())
                .unwrap_or_default()
                .into_iter()
                .filter(|folder| folder.is_absolute()),
        );
        folders.extend(install_folders(home, env));
        folders.extend(system.iter().map(PathBuf::from));
        agent_relay_node::platform::exe::find_in(folders, self.program)
    }
}

/// Homebrew's and the usual system folders for commands.
#[cfg(not(windows))]
const SYSTEM_FOLDERS: &[&str] = &["/opt/homebrew/bin", "/usr/local/bin"];
#[cfg(windows)]
const SYSTEM_FOLDERS: &[&str] = &[];

/// Where command-line installers put commands, beyond `PATH`: an app
/// started from the desktop has no shell `PATH`.
fn install_folders(home: &Path, env: &dyn Fn(&str) -> Option<String>) -> Vec<PathBuf> {
    let mut folders = vec![home.join(".local/bin"), home.join(".bun/bin")];
    if cfg!(windows) {
        folders.push(
            env("APPDATA")
                .map(PathBuf::from)
                .unwrap_or_else(|| home.join(r"AppData\Roaming"))
                .join("npm"),
        );
    } else {
        folders.push(home.join(".npm-global/bin"));
        let mise = home.join(".local/share/mise/installs/node");
        let mut nodes: Vec<PathBuf> = std::fs::read_dir(mise)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path().join("bin"))
            .collect();
        nodes.sort();
        folders.extend(nodes.into_iter().rev());
    }
    folders
}

/// Whether this platform can open a provider's sign-in for the person.
pub const SUPPORTED: bool = cfg!(any(target_os = "macos", windows));

/// Opens `id`'s sign-in for another account. `Ok` is the new folder.
/// Linux opens no terminal, so it makes the folder and says what to run.
pub fn start(id: &str, home: &Path) -> Result<(&'static Provider, PathBuf), String> {
    let provider = provider(id).ok_or_else(|| UNSUPPORTED.to_string())?;
    let env = |key: &str| std::env::var(key).ok();
    let default = provider.default_folder(home, &env);
    if !SUPPORTED {
        let folder = provider.prepare(&default)?;
        return Err(provider.unavailable(&folder));
    }
    let executable = provider
        .locate(home, &env, &default)
        .ok_or_else(|| provider.not_found())?;
    let folder = provider.prepare(&default)?;
    open(provider, &executable, &folder)?;
    Ok((provider, folder))
}

/// Why the sign-in did not open, when nothing more is known.
pub const NOT_STARTED: &str = "Agent Relay could not open the sign-in";

/// Why a provider without a folder of its own per login has no account to
/// add.
pub const UNSUPPORTED: &str =
    "Agent Relay cannot add another account for this provider: its login is not kept in a folder of its own";

#[cfg(target_os = "macos")]
fn open(provider: &Provider, executable: &Path, folder: &Path) -> Result<(), String> {
    let dir = std::env::temp_dir().join("agent-relay-provider-sign-in");
    if crate::claude_sign_in::open_script(
        &dir,
        &format!("{} sign-in", provider.name),
        provider.script(executable, folder),
    ) {
        Ok(())
    } else {
        Err(provider.not_started(folder))
    }
}

/// A console of its own, so the person sees and answers the sign-in.
#[cfg(windows)]
fn open(provider: &Provider, executable: &Path, folder: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
    provider
        .command(executable, folder)
        .creation_flags(CREATE_NEW_CONSOLE)
        .spawn()
        .map(drop)
        .map_err(|_| provider.not_started(folder))
}

#[cfg(not(any(target_os = "macos", windows)))]
fn open(provider: &Provider, _executable: &Path, folder: &Path) -> Result<(), String> {
    Err(provider.unavailable(folder))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grok() -> &'static Provider {
        provider("grok").unwrap()
    }

    #[test]
    fn only_providers_with_a_login_folder_are_offered() {
        let ids: Vec<_> = PROVIDERS.iter().map(|provider| provider.id).collect();
        assert_eq!(ids, ["grok", "copilot", "pi"]);
        for id in ["cursor", "muse", "antigravity", "claude", "codex"] {
            assert!(provider(id).is_none(), "{id}");
        }
        for provider in PROVIDERS {
            for login in ["auth.json", "config.json", "credentials.json"] {
                assert!(!provider.shared.contains(&login), "{} {login}", provider.id);
            }
        }
    }

    #[test]
    fn the_default_folder_follows_the_variable() {
        let home = Path::new("/home/me");
        let none = |_: &str| None;
        assert_eq!(grok().default_folder(home, &none), home.join(".grok"));
        let pi = provider("pi").unwrap();
        assert_eq!(pi.default_folder(home, &none), home.join(".pi/agent"));
        let set = |key: &str| (key == "GROK_HOME").then(|| "~/work/grok".to_string());
        assert_eq!(grok().default_folder(home, &set), home.join("work/grok"));
        let relative = |key: &str| (key == "GROK_HOME").then(|| "grok".to_string());
        assert_eq!(grok().default_folder(home, &relative), home.join(".grok"));
    }

    #[test]
    fn the_next_folder_skips_used_ones_and_reuses_an_unfinished_one() {
        let root = tempfile::tempdir().unwrap();
        let default = root.path().join(".grok");
        std::fs::create_dir_all(&default).unwrap();
        let first = grok().prepare(&default).unwrap();
        assert_eq!(first, root.path().join(".grok-2"));
        assert!(first.join(MARKER).is_file());
        assert_eq!(grok().prepare(&default).unwrap(), first);
        std::fs::write(first.join("auth.json"), "{}").unwrap();
        assert_eq!(
            grok().prepare(&default).unwrap(),
            root.path().join(".grok-3")
        );
        // Someone else's folder is never reused.
        std::fs::create_dir_all(root.path().join(".grok-4")).unwrap();
        std::fs::remove_dir_all(root.path().join(".grok-3")).unwrap();
        std::fs::create_dir_all(root.path().join(".grok-3")).unwrap();
        assert_eq!(
            grok().prepare(&default).unwrap(),
            root.path().join(".grok-5")
        );
    }

    #[test]
    fn pi_accounts_go_beside_its_agent_folder() {
        let root = tempfile::tempdir().unwrap();
        let default = root.path().join(".pi/agent");
        std::fs::create_dir_all(&default).unwrap();
        let pi = provider("pi").unwrap();
        assert_eq!(
            pi.prepare(&default).unwrap(),
            root.path().join(".pi/agent-2")
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_folder_is_private_and_links_the_shared_setup_never_a_login() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        let default = root.path().join(".copilot");
        std::fs::create_dir_all(default.join("hooks")).unwrap();
        std::fs::write(default.join("mcp-config.json"), "{}").unwrap();
        std::fs::write(default.join("config.json"), "{}").unwrap();
        let copilot = provider("copilot").unwrap();
        let folder = copilot.prepare(&default).unwrap();
        let mode = std::fs::metadata(&folder).unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0);
        for name in ["hooks", "mcp-config.json"] {
            assert_eq!(
                std::fs::read_link(folder.join(name)).unwrap(),
                default.join(name)
            );
        }
        assert!(std::fs::symlink_metadata(folder.join("config.json")).is_err());
        assert!(std::fs::symlink_metadata(folder.join("skills")).is_err());
    }

    #[test]
    fn the_script_signs_in_to_its_folder_without_overrides() {
        let script = grok().script(
            Path::new("/usr/local/bin/grok"),
            Path::new("/Users/me/.grok-2"),
        );
        assert!(script.starts_with("#!/bin/sh\n"));
        assert!(script.contains("rm -f \"$0\"\n"));
        assert!(script.contains("unset XAI_API_KEY\n"));
        assert!(script.contains("GROK_HOME='/Users/me/.grok-2'\nexport GROK_HOME\n"));
        assert!(script.contains("if '/usr/local/bin/grok' 'login'; then"));
        assert!(script.contains("run GROK_HOME=/Users/me/.grok-2 grok."));
        let pi = provider("pi").unwrap();
        let script = pi.script(
            Path::new("/opt/homebrew/bin/pi"),
            Path::new("/Users/me/.pi/agent-2"),
        );
        assert!(script.contains("if '/opt/homebrew/bin/pi'; then"));
        assert!(script.contains("echo 'Type /login in Pi"));
        assert!(script.contains("unset ANTHROPIC_API_KEY\n"));
    }

    #[test]
    fn the_command_names_its_folder_and_drops_overrides() {
        let copilot = provider("copilot").unwrap();
        let command = copilot.command(Path::new("copilot"), Path::new("/home/me/.copilot-2"));
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            [std::ffi::OsStr::new("login")]
        );
        let envs: Vec<_> = command.get_envs().collect();
        assert!(envs.iter().any(|(key, value)| *key == "COPILOT_HOME"
            && *value == Some(std::ffi::OsStr::new("/home/me/.copilot-2"))));
        for key in copilot.overrides {
            assert!(envs
                .iter()
                .any(|(name, value)| *name == std::ffi::OsStr::new(key) && value.is_none()));
        }
    }

    #[test]
    fn a_provider_is_found_where_its_installer_puts_it() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path();
        let default = home.join(".grok");
        let bin = default.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let none = |_: &str| None;
        assert_eq!(grok().locate_with(home, &none, &default, &[]), None);
        let grok_bin = bin.join(if cfg!(windows) { "grok.exe" } else { "grok" });
        std::fs::write(&grok_bin, "").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&grok_bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        assert_eq!(
            grok().locate_with(home, &none, &default, &[]),
            Some(grok_bin)
        );
    }

    #[test]
    fn an_unknown_provider_is_refused_before_anything_is_made() {
        let root = tempfile::tempdir().unwrap();
        assert_eq!(start("cursor", root.path()).unwrap_err(), UNSUPPORTED);
        assert!(std::fs::read_dir(root.path()).unwrap().next().is_none());
    }

    #[cfg(not(any(target_os = "macos", windows)))]
    #[test]
    fn linux_makes_the_folder_and_says_what_to_run() {
        let home = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(home.path().join(".grok")).unwrap();
        let refused = start("grok", home.path()).unwrap_err();
        let folder = home.path().join(".grok-2");
        assert!(folder.is_dir());
        assert_eq!(refused, grok().unavailable(&folder));
        assert!(refused.contains(&grok().login_command(&folder)));
    }

    #[test]
    fn commands_quote_the_folder_for_the_shell() {
        let folder = Path::new("/home/Jo's home/.grok-2");
        #[cfg(not(windows))]
        {
            assert_eq!(
                grok().login_command(folder),
                r"env -u XAI_API_KEY GROK_HOME='/home/Jo'\''s home/.grok-2' grok login"
            );
            assert_eq!(
                provider("pi")
                    .unwrap()
                    .run_command(Path::new("/home/me/.pi/agent-2")),
                "PI_CODING_AGENT_DIR=/home/me/.pi/agent-2 pi"
            );
        }
        #[cfg(windows)]
        assert_eq!(
            grok().login_command(Path::new(r"C:\Users\me\.grok-2")),
            r"Remove-Item Env:XAI_API_KEY -ErrorAction Ignore; $env:GROK_HOME='C:\Users\me\.grok-2'; grok login"
        );
        assert!(grok()
            .not_started(folder)
            .contains(&grok().login_command(folder)));
    }
}
