//! Finding Claude Code on this computer: one the person installed first,
//! otherwise (macOS) the copy Claude's desktop app keeps for its Code tab
//! (`~/Library/Application Support/Claude/claude-code/<version>/<hash>/claude.app`):
//! the newest one the app marked verified, owned by this user and writable
//! by no one else, and only when its code signature is Anthropic's
//! (`com.anthropic.claude-code`, team `Q6L2SF6YDW`).
//!
//! Two ways in:
//!
//! - [`locate`]: what "Sign in to Claude Code" opens where the person sees
//!   it. Found, not verified; the sign-in checks the app's copy itself.
//! - [`launch::verified`]: a `claude` Agent Relay itself may start, its
//!   ownership, links and Anthropic signature checked on every launch.
use std::path::{Path, PathBuf};

pub mod launch;

/// The designated requirement the desktop app's copy must satisfy.
pub const ANTHROPIC_REQUIREMENT: &str = "anchor apple generic and identifier \"com.anthropic.claude-code\" and certificate leaf[subject.OU] = \"Q6L2SF6YDW\"";

/// Where a found `claude` came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    /// One the person installed.
    Installed,
    /// The copy in Claude's desktop app; `bundle` is its `claude.app`.
    DesktopApp { bundle: PathBuf },
}

/// A `claude` that was found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub executable: PathBuf,
    pub origin: Origin,
}

/// The `claude` a sign-in would run for the person whose home is `home`,
/// with `env` the environment: found, not yet verified.
pub fn locate(home: &Path, env: &dyn Fn(&str) -> Option<String>) -> Option<Found> {
    locate_with(home, env, None)
}

/// [`locate`] with the system install folders given (`None`: Claude Code's
/// own), so a test never finds this computer's `claude`.
pub(crate) fn locate_with(
    home: &Path,
    env: &dyn Fn(&str) -> Option<String>,
    system: Option<&[PathBuf]>,
) -> Option<Found> {
    installed(home, env, system)
        .map(|executable| Found {
            executable,
            origin: Origin::Installed,
        })
        .or_else(|| {
            cfg!(target_os = "macos")
                .then(|| desktop_app_copy(&crate::claude_desktop::app_dir(home)))
                .flatten()
        })
}

/// Every `claude` the person installed, in the order [`locate`] prefers:
/// each one on `PATH`, then where Claude Code's installers put it.
fn installed_all(home: &Path, env: &dyn Fn(&str) -> Option<String>) -> Vec<Found> {
    use agent_relay_node::relay::claude::ClaudeConfig;
    let mut all: Vec<PathBuf> = env("PATH")
        .into_iter()
        .flat_map(|path| std::env::split_paths(&path).collect::<Vec<_>>())
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join("claude"))
        .filter(|path| runnable(path))
        .chain(ClaudeConfig::from_env(env, home).executable)
        .collect();
    let mut seen = std::collections::HashSet::new();
    all.retain(|path| seen.insert(path.clone()));
    all.into_iter()
        .map(|executable| Found {
            executable,
            origin: Origin::Installed,
        })
        .collect()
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
pub fn desktop_app_copy(app_dir: &Path) -> Option<Found> {
    desktop_app_copies(app_dir).into_iter().next()
}

/// Every copy [`desktop_app_copy`] could choose, newest first.
pub fn desktop_app_copies(app_dir: &Path) -> Vec<Found> {
    let mut versions: Vec<(Vec<u64>, PathBuf)> = std::fs::read_dir(app_dir.join("claude-code"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            Some((version(name.to_str()?)?, entry.path()))
        })
        .collect();
    versions.sort();
    versions
        .into_iter()
        .rev()
        .flat_map(|(_, folder)| copies_in(app_dir, &folder))
        .collect()
}

/// One version folder's copies that may be used, newest first.
fn copies_in(app_dir: &Path, folder: &Path) -> Vec<Found> {
    let mut copies: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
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
    copies
        .into_iter()
        .rev()
        .map(|(_, bundle)| Found {
            executable: bundle.join("Contents/MacOS/claude"),
            origin: Origin::DesktopApp { bundle },
        })
        .collect()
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

/// Whether the bundle, or the executable on its own, at `bundle` is validly signed by Anthropic as Claude
/// Code ([`ANTHROPIC_REQUIREMENT`]), its sealed resources and executable
/// included.
#[cfg(target_os = "macos")]
pub fn signed_by_anthropic(bundle: &Path) -> bool {
    use security_framework::os::macos::code_signing::{Flags, SecRequirement, SecStaticCode};
    let Some(url) = core_foundation::url::CFURL::from_path(bundle, bundle.is_dir()) else {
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

#[cfg(not(target_os = "macos"))]
pub fn signed_by_anthropic(_bundle: &Path) -> bool {
    false
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[cfg(unix)]
    pub(crate) fn executable(path: &Path) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[cfg(unix)]
    pub(crate) fn copy(app: &Path, version: &str, hash: &str, verified: bool) -> PathBuf {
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
            Some(Found {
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
}
