//! Whether Claude's desktop app (Claude.app) is installed here, so a missing
//! Claude Code login can say that signing in to the desktop app alone is
//! not enough for cloud sessions.
//!
//! The desktop app's sign-in is never read. Installation checks inspect only
//! app folders; sign-in uses Claude Code's own supported command. Explicitly
//! shared conversation caches are passed to relayhistory separately for Chat
//! history. Cookies and the desktop app's login files are never opened here.
use std::path::{Path, PathBuf};

/// The desktop app's data folder on macOS for the person whose home is
/// `home`: `~/Library/Application Support/Claude`. Only its `claude-code`
/// folder, the copies of Claude Code the app keeps for its Code tab, is
/// ever looked at ([`crate::claude_sign_in::desktop_app_copy`]).
pub fn app_dir(home: &Path) -> PathBuf {
    home.join("Library/Application Support/Claude")
}

/// Where the desktop app is installed when it is, for the person whose home
/// is `home`: `/Applications/Claude.app` or `~/Applications/Claude.app` on
/// macOS, `%LOCALAPPDATA%\AnthropicClaude` on Windows. Linux has no build
/// of the desktop app, so nothing is listed there. Tests look only under
/// `home` (no system `/Applications`, no `%LOCALAPPDATA%`), so they never
/// see this computer's app.
pub fn install_locations(home: &Path) -> Vec<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        let mut locations = vec![home.join("Applications/Claude.app")];
        if !cfg!(test) {
            locations.insert(0, PathBuf::from("/Applications/Claude.app"));
        }
        locations
    }
    #[cfg(windows)]
    {
        vec![std::env::var_os("LOCALAPPDATA")
            .filter(|dir| !dir.is_empty() && !cfg!(test))
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join("AppData").join("Local"))
            .join("AnthropicClaude")]
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = home;
        Vec::new()
    }
}

/// Whether Claude's desktop app is installed for the person whose home is
/// `home`. Only checks that its bundle or install folder exists.
pub fn installed(home: &Path) -> bool {
    install_locations(home)
        .iter()
        .any(|location| std::fs::metadata(location).is_ok_and(|meta| meta.is_dir()))
}

/// Makes this platform's desktop app install under `home`, as a test sees
/// it; `false` on Linux, which has none.
#[cfg(test)]
pub(crate) fn install_for_test(home: &Path) -> bool {
    match install_locations(home).pop() {
        Some(location) => {
            std::fs::create_dir_all(location).unwrap();
            true
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn the_mac_app_is_found_by_its_bundle_alone() {
        let home = tempfile::tempdir().unwrap();
        assert!(!installed(home.path()));
        // The app's data folder, sign-in or not, is not an install.
        std::fs::create_dir_all(app_dir(home.path())).unwrap();
        std::fs::write(app_dir(home.path()).join("config.json"), "{}").unwrap();
        assert!(!installed(home.path()));
        std::fs::create_dir_all(home.path().join("Applications/Claude.app/Contents")).unwrap();
        assert!(installed(home.path()));
        assert_eq!(
            app_dir(Path::new("/Users/me")),
            Path::new("/Users/me/Library/Application Support/Claude")
        );
    }

    #[cfg(not(any(target_os = "macos", windows)))]
    #[test]
    fn linux_has_no_desktop_app() {
        let home = tempfile::tempdir().unwrap();
        assert!(install_locations(home.path()).is_empty());
        assert!(!installed(home.path()));
    }
}

/// Conversation-content caches shared through the Claude cloud-session opt-in.
/// These roots are separate from Claude Code's credential home: Keychain-backed
/// connectors use a private temporary home that has no Desktop app cache.
/// No cookies, app login or browser storage other than the conversation cache
/// are opened by the provider source.
pub fn conversation_cache_dirs(home: &Path) -> Vec<PathBuf> {
    conversation_cache_dirs_with(home, &|key| {
        (!cfg!(test)).then(|| std::env::var(key).ok()).flatten()
    })
}
fn conversation_cache_dirs_with(home: &Path, env: &dyn Fn(&str) -> Option<String>) -> Vec<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        let _ = env;
        vec![app_dir(home)]
    }
    #[cfg(windows)]
    {
        let base = |key: &str, fallback: &str| {
            env(key)
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .unwrap_or_else(|| home.join(fallback))
        };
        let mut roots = vec![base("APPDATA", "AppData/Roaming").join("Claude")];
        if let Ok(entries) =
            std::fs::read_dir(base("LOCALAPPDATA", "AppData/Local").join("Claude-Data"))
        {
            roots.extend(
                entries
                    .flatten()
                    .filter(|e| e.file_name().to_string_lossy().starts_with("claude_"))
                    .filter_map(|e| {
                        e.file_type()
                            .ok()
                            .filter(|t| t.is_dir() && !t.is_symlink())
                            .map(|_| e.path())
                    }),
            );
        }
        roots.sort();
        roots.dedup();
        roots
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = (home, env);
        Vec::new()
    }
}
