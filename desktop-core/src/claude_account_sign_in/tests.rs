//! Every way adding a Claude account can fail, in a fixture home whose
//! `.claude` holds a primary login: that login is left exactly as it was,
//! and no refusal advises a `claude auth login` that would sign in to it.
use super::*;
use crate::account_command::advises_unscoped;
use std::collections::BTreeMap;
use std::path::PathBuf;

/// A home with the person's primary Claude Code login in it.
struct Fixture {
    _root: tempfile::TempDir,
    home: PathBuf,
}

impl Fixture {
    fn new() -> Fixture {
        let root = tempfile::tempdir().unwrap();
        // A name a shell would split or expand, so the commands are quoted.
        let home = root.path().join("Jo's home");
        let claude = home.join(".claude");
        std::fs::create_dir_all(claude.join("skills")).unwrap();
        std::fs::write(claude.join("skills/one.md"), "skill").unwrap();
        std::fs::write(claude.join("settings.json"), r#"{"theme":"dark"}"#).unwrap();
        std::fs::write(claude.join("CLAUDE.md"), "instructions").unwrap();
        std::fs::write(claude.join(".credentials.json"), "primary login").unwrap();
        std::fs::write(home.join(".claude.json"), r#"{"oauthAccount":"primary"}"#).unwrap();
        Fixture { _root: root, home }
    }

    fn default(&self) -> PathBuf {
        self.home.join(".claude")
    }

    /// Every file, folder and link of the primary login, with contents.
    fn primary(&self) -> BTreeMap<PathBuf, String> {
        let mut found = BTreeMap::new();
        snapshot(&self.default(), &self.default(), &mut found);
        found.insert(
            PathBuf::from("~/.claude.json"),
            std::fs::read_to_string(self.home.join(".claude.json")).unwrap(),
        );
        found
    }
}

fn snapshot(root: &Path, path: &Path, found: &mut BTreeMap<PathBuf, String>) {
    let meta = std::fs::symlink_metadata(path).unwrap();
    let key = path.strip_prefix(root).unwrap().to_path_buf();
    if meta.is_dir() {
        found.insert(key, "folder".into());
        for entry in std::fs::read_dir(path).unwrap() {
            snapshot(root, &entry.unwrap().path(), found);
        }
    } else if meta.file_type().is_symlink() {
        found.insert(key, format!("link {:?}", std::fs::read_link(path).unwrap()));
    } else {
        found.insert(key, std::fs::read_to_string(path).unwrap());
    }
}

fn installed(at: &Path) -> Option<Command> {
    Some(Command {
        executable: at.join("claude"),
        origin: Origin::Installed,
    })
}

/// Adds an account in `fixture` with `steps`, and checks what every
/// attempt must hold, whatever its outcome.
fn add(fixture: &Fixture, steps: &Steps) -> Result<Prepared, String> {
    let before = fixture.primary();
    let outcome = start_account_with(&fixture.default(), steps);
    assert_eq!(fixture.primary(), before, "the primary login is untouched");
    if let Err(refused) = &outcome {
        assert_scoped(refused);
    }
    outcome
}

fn assert_scoped(message: &str) {
    assert!(
        !advises_unscoped(message, "CLAUDE_CONFIG_DIR", "claude auth login"),
        "{message}"
    );
}

#[test]
fn no_claude_refuses_before_any_folder_with_no_command() {
    let fixture = Fixture::new();
    let refused = add(
        &fixture,
        &Steps {
            supported: true,
            locate: &|| None,
            verified: &|_| true,
            open: &|_, _| panic!("nothing to open"),
        },
    )
    .unwrap_err();
    assert_eq!(refused, NOT_FOUND);
    assert!(!refused.contains("auth login"));
    assert!(!fixture.home.join(".claude-2").exists());
}

#[test]
fn an_unverified_copy_refuses_before_any_folder_with_no_command() {
    let fixture = Fixture::new();
    let bundle = fixture.home.join("claude.app");
    let refused = add(
        &fixture,
        &Steps {
            supported: true,
            locate: &|| {
                Some(Command {
                    executable: bundle.join("Contents/MacOS/claude"),
                    origin: Origin::DesktopApp {
                        bundle: bundle.clone(),
                    },
                })
            },
            verified: &|_| false,
            open: &|_, _| panic!("an unverified copy is never run"),
        },
    )
    .unwrap_err();
    assert_eq!(refused, NOT_VERIFIED);
    assert!(!refused.contains("auth login"));
    assert!(!fixture.home.join(".claude-2").exists());
}

#[test]
fn a_sign_in_that_does_not_open_names_the_new_folder() {
    let fixture = Fixture::new();
    let folder = fixture.home.join(".claude-2");
    let refused = add(
        &fixture,
        &Steps {
            supported: true,
            locate: &|| installed(&fixture.home),
            verified: &|_| true,
            open: &|_, folder| Err(not_started(folder)),
        },
    )
    .unwrap_err();
    assert_eq!(refused, not_started(&folder));
    assert!(refused.contains(&login_command(&folder)), "{refused}");
    assert!(folder.is_dir());
}

#[test]
fn no_folder_to_make_refuses_with_no_command() {
    let fixture = Fixture::new();
    for n in 2..=99 {
        std::fs::write(fixture.home.join(format!(".claude-{n}")), "").unwrap();
    }
    let refused = add(
        &fixture,
        &Steps {
            supported: true,
            locate: &|| installed(&fixture.home),
            verified: &|_| true,
            open: &|_, _| panic!("no folder to sign in to"),
        },
    )
    .unwrap_err();
    assert_eq!(refused, crate::claude_accounts::NOT_MADE);
}

#[test]
fn without_a_terminal_the_folder_is_made_and_its_command_given() {
    let fixture = Fixture::new();
    let refused = add(
        &fixture,
        &Steps {
            supported: false,
            locate: &|| panic!("Linux runs nothing"),
            verified: &|_| true,
            open: &|_, _| panic!("Linux opens nothing"),
        },
    )
    .unwrap_err();
    let folder = fixture.home.join(".claude-2");
    assert_eq!(refused, account_unavailable(&folder));
    assert!(refused.starts_with(UNAVAILABLE_LEAD));
    assert!(refused.contains(&login_command(&folder)));
}

#[test]
fn a_sign_in_that_opens_signs_in_to_the_new_folder_only() {
    let fixture = Fixture::new();
    let opened = std::cell::RefCell::new(None);
    let prepared = add(
        &fixture,
        &Steps {
            supported: true,
            locate: &|| installed(&fixture.home),
            verified: &|_| true,
            open: &|_, folder| {
                opened.replace(Some(folder.to_path_buf()));
                Ok(())
            },
        },
    )
    .unwrap();
    assert_eq!(prepared.folder, fixture.home.join(".claude-2"));
    assert_eq!(opened.into_inner(), Some(prepared.folder.clone()));
    assert!(!prepared.folder.join(".credentials.json").exists());
    let added = added(prepared);
    assert!(added.not_shared.is_empty(), "{:?}", added.not_shared);
}

#[test]
fn the_unknown_failure_gives_no_command() {
    assert_scoped(NOT_STARTED);
    assert!(!NOT_STARTED.contains("auth login"));
}

/// The command a refusal gives sets the folder for a real shell, however
/// its path is spelled, and clears every one of Claude Code's auth
/// overrides there, as the macOS script `unset`s them and Windows removes
/// them from its console.
#[cfg(unix)]
#[test]
fn the_command_given_sets_the_folder_and_clears_overrides_in_a_shell() {
    let fixture = Fixture::new();
    let folder = fixture.home.join(".claude-2");
    let command = login_command(&folder);
    let unset: String = crate::claude_sign_in::OVERRIDES
        .iter()
        .map(|key| format!("-u {key} "))
        .collect();
    assert!(
        command.starts_with(&format!("env {unset}CLAUDE_CONFIG_DIR=")),
        "{command}"
    );
    let seen: String = crate::claude_sign_in::OVERRIDES
        .iter()
        .map(|key| format!("${{{key}-unset}},"))
        .collect();
    let probe = command.replace(
        " claude auth login",
        &format!(r#" sh -c 'printf "%s|%s" "$CLAUDE_CONFIG_DIR" "{seen}"'"#),
    );
    let mut shell = std::process::Command::new("/bin/sh");
    shell.args(["-c", &probe]);
    for key in crate::claude_sign_in::OVERRIDES {
        shell.env(key, "set by the person's shell");
    }
    let output = shell.output().unwrap();
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        format!(
            "{}|{}",
            folder.display(),
            "unset,".repeat(crate::claude_sign_in::OVERRIDES.len())
        )
    );
}

/// Windows gives a PowerShell command and names PowerShell.
#[cfg(windows)]
#[test]
fn windows_refusals_give_a_powershell_command() {
    let folder = Path::new(r"C:\Users\Jo's home\.claude-2");
    let command = login_command(folder);
    assert!(
        command.ends_with(
            r"; $env:CLAUDE_CONFIG_DIR='C:\Users\Jo''s home\.claude-2'; claude auth login"
        ),
        "{command}"
    );
    assert!(command.starts_with("Remove-Item Env:ANTHROPIC_API_KEY, "));
    for key in crate::claude_sign_in::OVERRIDES {
        assert!(command.contains(&format!("Env:{key}")), "{key}");
    }
    assert!(not_started(folder).ends_with(" in PowerShell"));
    assert_scoped(&not_started(folder));
}

#[test]
fn the_account_script_signs_in_to_its_folder() {
    let script = account_script(
        Path::new("/usr/local/bin/claude"),
        Path::new("/Users/me/.claude-2"),
    );
    assert!(script.starts_with("#!/bin/sh\n"));
    assert!(script.contains("rm -f \"$0\"\n"));
    assert!(script.contains("CLAUDE_CONFIG_DIR='/Users/me/.claude-2'\nexport CLAUDE_CONFIG_DIR\n"));
    // The same variables Windows removes from its console.
    for key in crate::claude_sign_in::OVERRIDES {
        assert!(script.contains(&format!("unset {key}\n")), "{key}");
    }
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
    assert_scoped(&refused);
}
