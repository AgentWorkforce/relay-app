//! Discovery and ownership checks for Claude Desktop’s macOS payloads.
use super::{runnable, version, Command, Origin};
use std::path::{Path, PathBuf};

/// The newest copy of Claude Code that Claude's desktop app under `app_dir`
/// keeps and marked verified, where `app_dir` and every folder from it down
/// to the executable (its `claude-code`, version and copy folders, the
/// bundle, `Contents`, `Contents/MacOS`) and the executable itself are real
/// files and folders, not links, owned by this user or root and writable by
/// no one else.
pub fn desktop_app_copy(app_dir: &Path) -> Option<Command> {
    let root = app_dir.join("claude-code");
    let mut versions: Vec<(Vec<u64>, PathBuf)> = std::fs::read_dir(&root)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            Some((version(name.to_str()?)?, entry.path()))
        })
        .collect();
    versions.sort();
    versions.into_iter().rev().find_map(|(_, folder)| {
        let mut copies: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(&folder)
            .ok()?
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
        copies.pop().map(|(_, bundle)| Command {
            executable: bundle.join("Contents/MacOS/claude"),
            origin: Origin::DesktopApp { bundle },
        })
    })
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
