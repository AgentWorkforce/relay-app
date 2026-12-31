//! Codex desktop launches HTTP header helpers as executables. Give it one
//! executable path, with the account binding pinned into that private file.
use super::*;

#[cfg(unix)]
use sha2::{Digest, Sha256};
#[cfg(unix)]
use std::io::{self, Write};

#[cfg(unix)]
fn path(home: &Path, server: &str, command: &str) -> io::Result<PathBuf> {
    if !server
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return Err(io::Error::other("Invalid Codex MCP server name"));
    }
    let digest = format!("{:x}", Sha256::digest(command.as_bytes()));
    Ok(home
        .join("agent-relay-mcp")
        .join(server)
        .join(format!("headers-{digest}.sh")))
}

#[cfg(unix)]
pub(super) fn expected(home: &Path, server: &str, command: &str) -> io::Result<String> {
    let path = path(home, server, command)?;
    let path = path
        .to_str()
        .ok_or_else(|| io::Error::other("Codex MCP helper path is not UTF-8"))?;
    // Codex Desktop passes this value to process launching as one executable
    // path. Shell quoting would become literal filename characters.
    Ok(path.to_owned())
}

#[cfg(unix)]
pub(super) fn install(home: &Path, server: &str, command: &str) -> io::Result<String> {
    let path = path(home, server, command)?;
    let directory = path
        .parent()
        .ok_or_else(|| io::Error::other("No helper directory"))?;
    fs::create_dir_all(&directory)?;
    let directory_meta = fs::symlink_metadata(&directory)?;
    if !directory_meta.is_dir()
        || !private_fs::owned_by_current_user(&directory_meta)
        || !private_fs::private_to_owner(&directory_meta, 0o022)
    {
        return Err(io::Error::other("Unsafe Codex MCP helper directory"));
    }
    private_fs::set_mode(&directory, 0o700)?;

    let contents = format!("#!/bin/sh\nexec {command}\n");
    match fs::symlink_metadata(&path) {
        Ok(meta) => {
            if !meta.is_file()
                || !private_fs::owned_by_current_user(&meta)
                || !private_fs::private_to_owner(&meta, 0o077)
                || fs::read_to_string(&path)? != contents
            {
                return Err(io::Error::other("Unsafe Codex MCP helper file"));
            }
            private_fs::set_mode(&path, 0o700)?;
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let mut temporary = tempfile::NamedTempFile::new_in(&directory)?;
            private_fs::set_mode(temporary.path(), 0o700)?;
            temporary.write_all(contents.as_bytes())?;
            temporary.as_file().sync_all()?;
            if let Err(error) = temporary.persist_noclobber(&path) {
                return Err(error.error);
            }
        }
        Err(error) => return Err(error),
    }
    expected(home, server, command)
}

// The Windows Codex client already accepts the command form. Keep its helper
// as the installed executable plus arguments rather than introducing a .cmd
// file that Windows process launching cannot execute directly.
#[cfg(windows)]
pub(super) fn install(_home: &Path, _server: &str, command: &str) -> std::io::Result<String> {
    Ok(command.to_owned())
}

#[cfg(windows)]
pub(super) fn expected(_home: &Path, _server: &str, command: &str) -> std::io::Result<String> {
    Ok(command.to_owned())
}

/// A previous entry name is migratable only when its private wrapper is in
/// this Codex home's exact old scope and still executes this core's helper.
/// Do not treat a matching endpoint or a similarly named profile as proof.
#[cfg(unix)]
pub(super) fn legacy_matches(home: &Path, server: &str, existing: &str, command: &str) -> bool {
    let Ok(expected) = expected(home, server, command) else {
        return false;
    };
    if scope(existing) != scope(&expected) {
        return false;
    }
    let path = Path::new(existing);
    for (path, directory) in [
        (path, false),
        (path.parent().unwrap_or(home), true),
        (path.parent().and_then(Path::parent).unwrap_or(home), true),
    ] {
        let Ok(meta) = fs::symlink_metadata(path) else {
            return false;
        };
        if meta.is_dir() != directory
            || (!directory && !meta.is_file())
            || !private_fs::owned_by_current_user(&meta)
            || !private_fs::private_to_owner(&meta, if directory { 0o022 } else { 0o077 })
            || (!directory && meta.len() > 16_384)
        {
            return false;
        }
    }
    let Ok(text) = fs::read_to_string(path) else {
        return false;
    };
    let Some(old) = text
        .strip_prefix("#!/bin/sh\nexec ")
        .and_then(|s| s.strip_suffix('\n'))
    else {
        return false;
    };
    // The generic matcher also recognizes an unchanged executable prefix.
    // A private wrapper still needs a known, equal socket before that path.
    desktop_helper(old)
        && desktop_helper(command)
        && helper_socket(command).is_some()
        && helper_socket(old) == helper_socket(command)
        && managed_helper(old, command)
}

#[cfg(windows)]
pub(super) fn legacy_matches(_home: &Path, _server: &str, _existing: &str, _command: &str) -> bool {
    // Windows uses the command directly, so existing socket-scoped helper
    // recognition already migrates the entry without a wrapper exception.
    false
}

/// Stable build scope of one of our private Codex wrappers. Different site
/// profile builds have different server directories and cannot adopt each
/// other's hosted MCP entry.
pub(super) fn scope(helper: &str) -> Option<&str> {
    let (parent, file) = helper.rsplit_once('/')?;
    (parent.contains("/agent-relay-mcp/")
        && file.starts_with("headers-")
        && (file.ends_with(".sh") || file.ends_with(".sh'")))
    .then_some(parent)
}

/// Whether `helper` is a path `install` gives the entry `server`, in any
/// Codex home: `<home>/agent-relay-mcp/<server>/headers-<sha256>.sh`.
pub(super) fn is_wrapper_for(helper: &str, server: &str) -> bool {
    let digest = |file: &str| {
        let file = file.trim_end_matches('\'');
        file.strip_prefix("headers-")
            .and_then(|file| file.strip_suffix(".sh"))
            .is_some_and(|digest| {
                digest.len() == 64 && digest.bytes().all(|byte| byte.is_ascii_hexdigit())
            })
    };
    helper.rsplit_once('/').is_some_and(|(directory, file)| {
        digest(file)
            && directory
                .strip_suffix(server)
                .is_some_and(|parent| parent.ends_with("/agent-relay-mcp/"))
    })
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn codex_gets_one_executable_path_that_runs_the_bound_helper() {
        let root = tempfile::tempdir().unwrap();
        let probe = root.path().join("probe");
        let codex_home = root.path().join("Codex home with spaces");
        fs::create_dir_all(&codex_home).unwrap();
        fs::write(&probe, "#!/bin/sh\nprintf '{\"ready\":\"yes\"}\\n'\n").unwrap();
        private_fs::set_mode(&probe, 0o700).unwrap();
        let command = format!("{} mcp-headers --account first", probe.display());
        let helper = install(&codex_home, "agent-relay", &command).unwrap();
        assert_eq!(
            helper,
            expected(&codex_home, "agent-relay", &command).unwrap()
        );
        assert_eq!(
            install(&codex_home, "agent-relay", &command).unwrap(),
            helper
        );
        let output = Command::new(&helper).output().unwrap();
        assert!(output.status.success());
        assert_eq!(output.stdout, b"{\"ready\":\"yes\"}\n");
        let next = expected(&codex_home, "agent-relay", &format!("{command} next")).unwrap();
        assert_ne!(helper, next);
    }
}
