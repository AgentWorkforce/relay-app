//! Where this build's history collectors and reset state live.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{ensure, Result};

use super::home;
use crate::history::build_scope::Scope;

/// This build's collector root under [`home`]. The core passes its data
/// directory in `AGENT_RELAY_APP_DATA_DIR`; a relative value is ignored.
/// A development root that is a symlink is refused rather than followed,
/// since it could lead a Dev build into the installed app's collectors.
pub(super) fn root() -> Result<PathBuf> {
    let scope = Scope::from_env();
    let root = scope.collector_root(&home()?);
    if scope == Scope::Development {
        refuse_symlink(&root)?;
    }
    Ok(root)
}

pub(super) fn root_in(home: &Path) -> PathBuf {
    Scope::from_env().collector_root(home)
}

/// This build's reset and reader state root: `~/.agentworkforce`, or a
/// development build's `~/.agentworkforce/dev`, refused when a symlink.
pub(super) fn state_root() -> Result<PathBuf> {
    let scope = Scope::from_env();
    let root = scope.state_root(&home()?);
    if scope == Scope::Development {
        refuse_symlink(&root)?;
    }
    Ok(root)
}

fn refuse_symlink(path: &Path) -> Result<()> {
    if let Ok(metadata) = fs::symlink_metadata(path) {
        ensure!(
            !metadata.file_type().is_symlink(),
            "{} is a symlink; refusing to follow it",
            path.display()
        );
    }
    Ok(())
}

/// Creates `path` and makes it private to the user. The leaf is checked
/// with `symlink_metadata` first, so a symlink is refused and never has
/// its target's permissions changed.
pub(super) fn private_directory(path: &Path) -> Result<()> {
    fs::create_dir_all(path)?;
    let metadata = fs::symlink_metadata(path)?;
    ensure!(
        !metadata.file_type().is_symlink() && metadata.is_dir(),
        "{} is not a directory",
        path.display()
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn a_symlinked_directory_is_refused_and_its_target_untouched() {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempfile::tempdir().unwrap();
        let target = temp.path().join("probe");
        fs::create_dir(&target).unwrap();
        fs::set_permissions(&target, fs::Permissions::from_mode(0o755)).unwrap();
        let link = temp.path().join("probe.dev");
        std::os::unix::fs::symlink(&target, &link).unwrap();

        assert!(refuse_symlink(&link).is_err());
        assert!(private_directory(&link).is_err());
        let mode = fs::metadata(&target).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o755, "the symlink's target keeps its permissions");

        let real = temp.path().join("real");
        private_directory(&real).unwrap();
        assert!(refuse_symlink(&real).is_ok());
        assert!(refuse_symlink(&temp.path().join("missing")).is_ok());
        let mode = fs::metadata(&real).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700);
    }
}
