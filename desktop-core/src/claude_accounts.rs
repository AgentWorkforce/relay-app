//! Another Claude account for the person, from Settings ("Add Claude
//! Account…"): a new Claude Code config folder beside their default one,
//! named `.claude-<n>`, that Claude Code's own sign-in then signs in to.
//!
//! The core already watches every `.claude-<n>` folder beside the default
//! (`claude_dirs::siblings`), so the new account's sessions go on the relay,
//! its messages are delivered and its transcripts uploaded with no further
//! setup; provider setup installs Relay's hooks and MCP entry in it once
//! Claude Code writes its `.claude.json` at sign-in.
//!
//! So the account feels like the person's usual Claude Code, the folder
//! links their `settings.json`, `CLAUDE.md`, `skills`, `commands` and
//! `agents` from the default folder, where those exist. Nothing here reads,
//! copies or moves a login: each folder keeps its own, written by Claude
//! Code. A refresh token works once, so two folders must never share one.
use std::path::{Path, PathBuf};

/// The file that marks a folder Agent Relay made for an account.
pub const MARKER: &str = ".agent-relay-account";

/// What the default folder shares with each account's folder, by link.
pub const SHARED: &[&str] = &["settings.json", "CLAUDE.md", "skills", "commands", "agents"];

/// The highest `n` tried for `.claude-<n>`.
const MOST: u32 = 99;

/// Why no folder could be made, as Settings shows it.
pub const NOT_MADE: &str =
    "Agent Relay could not make a folder for another Claude account beside your Claude Code folder";

/// The folder the next account goes in, beside `default` (the person's
/// Claude Code folder): the first `.claude-<n>`, from 2, that is not there,
/// or that Agent Relay made for an account whose sign-in never finished, so
/// an abandoned sign-in is reused rather than leaving a new folder each time.
pub fn next_folder(default: &Path) -> Option<PathBuf> {
    let parent = default.parent()?;
    (2..=MOST)
        .map(|n| parent.join(format!(".claude-{n}")))
        .find(|folder| match std::fs::symlink_metadata(folder) {
            Err(error) => error.kind() == std::io::ErrorKind::NotFound,
            Ok(meta) => meta.is_dir() && unfinished(folder),
        })
}

/// Agent Relay made `folder` and Claude Code never signed in to it: no
/// `.claude.json`, which Claude Code writes when a sign-in finishes.
fn unfinished(folder: &Path) -> bool {
    folder.join(MARKER).is_file() && !folder.join(".claude.json").exists()
}

/// Makes the folder for the next account beside `default`, private to this
/// user, marked as Agent Relay's and linked to the default's shared setup.
pub fn prepare(default: &Path) -> Result<PathBuf, String> {
    let folder = next_folder(default).ok_or_else(|| NOT_MADE.to_string())?;
    make(&folder).map_err(|_| NOT_MADE.to_string())?;
    link_shared(default, &folder);
    Ok(folder)
}

fn make(folder: &Path) -> std::io::Result<()> {
    make_marked(folder, "Made by Agent Relay for another Claude account.\n")
}

/// Makes `folder` private to this user and marks it, with `note`, as one
/// Agent Relay made for an account ([`MARKER`]).
pub(crate) fn make_marked(folder: &Path, note: &str) -> std::io::Result<()> {
    use agent_relay_node::platform::fs as private_fs;
    private_fs::create_private_dir_all(folder)?;
    private_fs::set_mode(folder, 0o700)?;
    let marker = folder.join(MARKER);
    if !marker.is_file() {
        std::fs::write(&marker, note)?;
    }
    Ok(())
}

/// Links each [`SHARED`] item the default folder has into `folder`, leaving
/// alone anything `folder` already holds under that name. A link that cannot
/// be made is skipped: the account still works, with its own setup.
pub fn link_shared(default: &Path, folder: &Path) {
    link_items(default, folder, SHARED);
}

/// [`link_shared`] for the items `names`.
pub(crate) fn link_items(default: &Path, folder: &Path, names: &[&str]) {
    for name in names {
        let source = default.join(name);
        let target = folder.join(name);
        let Ok(meta) = std::fs::metadata(&source) else {
            continue;
        };
        if std::fs::symlink_metadata(&target).is_ok() {
            continue;
        }
        let _ = link(&source, &target, meta.is_dir());
    }
}

#[cfg(unix)]
fn link(source: &Path, target: &Path, _dir: bool) -> std::io::Result<()> {
    std::os::unix::fs::symlink(source, target)
}

/// Windows makes a link only in Developer Mode or an elevated process. A
/// file falls back to a copy, so the account starts with the person's
/// settings; a folder that cannot be linked is left out.
#[cfg(windows)]
fn link(source: &Path, target: &Path, dir: bool) -> std::io::Result<()> {
    if dir {
        std::os::windows::fs::symlink_dir(source, target)
    } else {
        std::os::windows::fs::symlink_file(source, target)
            .or_else(|_| std::fs::copy(source, target).map(drop))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_account_goes_in_claude_2_and_the_next_skips_a_used_one() {
        let home = tempfile::tempdir().unwrap();
        let default = home.path().join(".claude");
        std::fs::create_dir_all(&default).unwrap();
        assert_eq!(next_folder(&default), Some(home.path().join(".claude-2")));
        // Someone else's folder, or a file, is never reused.
        std::fs::create_dir_all(home.path().join(".claude-2")).unwrap();
        std::fs::write(home.path().join(".claude-3"), "").unwrap();
        assert_eq!(next_folder(&default), Some(home.path().join(".claude-4")));
    }

    #[test]
    fn an_unfinished_sign_in_is_reused_and_a_finished_one_is_not() {
        let home = tempfile::tempdir().unwrap();
        let default = home.path().join(".claude");
        std::fs::create_dir_all(&default).unwrap();
        let first = prepare(&default).unwrap();
        assert_eq!(first, home.path().join(".claude-2"));
        assert!(first.join(MARKER).is_file());
        // The sign-in never finished: the same folder is used again.
        assert_eq!(prepare(&default).unwrap(), first);
        // Claude Code signed in there: the next account gets a new one.
        std::fs::write(first.join(".claude.json"), "{}").unwrap();
        assert_eq!(prepare(&default).unwrap(), home.path().join(".claude-3"));
    }

    #[cfg(unix)]
    #[test]
    fn the_folder_is_private_and_links_the_shared_setup() {
        use std::os::unix::fs::PermissionsExt;
        let home = tempfile::tempdir().unwrap();
        let default = home.path().join(".claude");
        std::fs::create_dir_all(default.join("skills")).unwrap();
        std::fs::write(default.join("settings.json"), "{}").unwrap();
        let folder = prepare(&default).unwrap();
        let mode = std::fs::metadata(&folder).unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0, "only this user may open it");
        for name in ["settings.json", "skills"] {
            assert_eq!(
                std::fs::read_link(folder.join(name)).unwrap(),
                default.join(name)
            );
        }
        // What the default folder lacks is not linked.
        assert!(std::fs::symlink_metadata(folder.join("CLAUDE.md")).is_err());
        // A login is never shared.
        assert!(!folder.join(".claude.json").exists());
        assert!(!folder.join(".credentials.json").exists());
    }

    #[cfg(unix)]
    #[test]
    fn what_the_folder_already_holds_is_left_alone() {
        let home = tempfile::tempdir().unwrap();
        let default = home.path().join(".claude");
        std::fs::create_dir_all(&default).unwrap();
        std::fs::write(default.join("CLAUDE.md"), "default").unwrap();
        let folder = home.path().join(".claude-2");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(MARKER), "").unwrap();
        std::fs::write(folder.join("CLAUDE.md"), "its own").unwrap();
        assert_eq!(prepare(&default).unwrap(), folder);
        assert_eq!(
            std::fs::read_to_string(folder.join("CLAUDE.md")).unwrap(),
            "its own"
        );
    }
}
