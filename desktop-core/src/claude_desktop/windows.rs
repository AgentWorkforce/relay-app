//! Windows Claude layouts. Discovery is not a native-peer trust decision:
//! the running app still has to pass the existing Authenticode checks.
use std::path::{Path, PathBuf};
mod discovery;

const STORE_PROFILE: &str = "Claude-Data/claude_pzs8sxrjxfjjc";
const CONFIG: &str = "claude_desktop_config.json";

#[derive(Default)]
pub(super) struct Layout {
    pub installed: bool,
    pub config: Option<PathBuf>,
    pub caches: Vec<PathBuf>,
}

impl Layout {
    pub(super) fn discover(home: &Path, env: &dyn Fn(&str) -> Option<String>) -> Self {
        // Read-only discovery must survive an unrelated unsafe write target.
        // It conveys neither native configuration nor native-peer authority.
        let read = discovery::read_only(home, env);
        Self {
            installed: read.installed,
            caches: read.caches,
            config: Self::resolve(home, env).and_then(|layout| layout.config),
        }
    }

    fn resolve(home: &Path, env: &dyn Fn(&str) -> Option<String>) -> Option<Self> {
        let local = base(home, env, "LOCALAPPDATA", "AppData/Local")?;
        let roaming = base(home, env, "APPDATA", "AppData/Roaming")?;
        let classic_install = directory(&local.join("AnthropicClaude"))?;
        let classic = roaming.join("Claude");
        directory(&classic)?;
        let store = local.join(STORE_PROFILE);
        let store_present = directory(&store)?;
        let mut candidates = Vec::new();
        if classic_install {
            candidates.push(classic.clone());
        }
        if store_present {
            candidates.push(store.clone());
        }
        // Never pick one of two app profiles by directory order or recency.
        let config = if candidates.len() == 1 {
            let path = candidates.pop()?.join(CONFIG);
            file_target(&path).then_some(path)
        } else {
            None
        };
        let mut caches = vec![classic];
        if store_present {
            caches.push(store);
        }
        caches.sort();
        caches.dedup();
        Some(Self {
            installed: classic_install || store_present,
            config,
            caches,
        })
    }
}

fn base(
    home: &Path,
    env: &dyn Fn(&str) -> Option<String>,
    key: &str,
    fallback: &str,
) -> Option<PathBuf> {
    let path = env(key)
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(fallback));
    (path.is_absolute() && safe_path(&path)).then_some(path)
}

/// Missing directories may be created later, but an existing non-directory,
/// link, junction or unreadable target must not become a different fallback.
fn directory(path: &Path) -> Option<bool> {
    if !safe_path(path) {
        return None;
    }
    match std::fs::symlink_metadata(path) {
        Ok(meta) => meta.is_dir().then_some(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Some(false),
        Err(_) => None,
    }
}

fn file_target(path: &Path) -> bool {
    safe_path(path)
        && match std::fs::symlink_metadata(path) {
            Ok(meta) => meta.is_file(),
            Err(error) => error.kind() == std::io::ErrorKind::NotFound,
        }
}

fn safe_path(path: &Path) -> bool {
    path.ancestors().enumerate().all(|(depth, ancestor)| {
        match std::fs::symlink_metadata(ancestor) {
            Ok(meta) => !redirected(&meta) && (depth == 0 || meta.is_dir()),
            Err(error) => error.kind() == std::io::ErrorKind::NotFound,
        }
    })
}

fn redirected(meta: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        meta.file_type().is_symlink()
    }
}

#[cfg(test)]
mod tests;
