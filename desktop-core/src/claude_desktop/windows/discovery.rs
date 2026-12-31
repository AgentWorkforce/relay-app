//! Tolerant read-only discovery, independent of native configuration writes.
use super::{redirected, Path, PathBuf};

pub(super) struct ReadOnly {
    pub installed: bool,
    pub caches: Vec<PathBuf>,
}

pub(super) fn read_only(home: &Path, env: &dyn Fn(&str) -> Option<String>) -> ReadOnly {
    let local = base(home, env, "LOCALAPPDATA", "AppData/Local");
    let roaming = base(home, env, "APPDATA", "AppData/Roaming");
    let mut caches = vec![roaming.join("Claude")];
    let profiles = profiles(&local.join("Claude-Data"));
    let installed = !profiles.is_empty()
        || std::fs::metadata(local.join("AnthropicClaude")).is_ok_and(|meta| meta.is_dir());
    caches.extend(profiles);
    caches.sort();
    caches.dedup();
    ReadOnly { installed, caches }
}

fn base(home: &Path, env: &dyn Fn(&str) -> Option<String>, key: &str, fallback: &str) -> PathBuf {
    env(key)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| home.join(fallback))
}

fn profiles(parent: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(parent) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().starts_with("claude_"))
        .filter(|entry| {
            std::fs::symlink_metadata(entry.path())
                .is_ok_and(|meta| meta.is_dir() && !redirected(&meta))
        })
        .map(|entry| entry.path())
        .collect()
}
