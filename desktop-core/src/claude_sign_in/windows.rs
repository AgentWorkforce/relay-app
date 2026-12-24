//! Claude Desktop's verified Windows Code payload. No desktop credentials
//! are read: this locates an executable and verifies its Authenticode signer.
use super::{Command, Origin};
use std::path::{Path, PathBuf};

#[cfg(windows)]
pub(super) fn desktop_app_copy(
    home: &Path,
    env: &dyn Fn(&str) -> Option<String>,
) -> Option<Command> {
    let local = env("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home.join("AppData/Local"));
    let roaming = env("APPDATA")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home.join("AppData/Roaming"));
    let mut roots = vec![roaming.join("Claude")];
    // The Microsoft Store build keeps its Code payload outside WindowsApps.
    if let Ok(packages) = std::fs::read_dir(local.join("Claude-Data")) {
        roots.extend(
            packages
                .flatten()
                .filter(|entry| {
                    entry.file_name().to_string_lossy().starts_with("claude_")
                        && real_directory(&entry.path())
                })
                .map(|entry| entry.path()),
        );
    }
    copy_at(&roots)
}

fn real_directory(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|meta| {
        if meta.file_type().is_symlink() || !meta.is_dir() {
            return false;
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if meta.file_attributes() & 0x400 != 0 {
                return false;
            }
        }
        true
    })
}

fn real_file(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|meta| {
        if meta.file_type().is_symlink() || !meta.is_file() {
            return false;
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if meta.file_attributes() & 0x400 != 0 {
                return false;
            }
        }
        true
    })
}

fn copy_at(roots: &[PathBuf]) -> Option<Command> {
    let mut copies = Vec::new();
    for app in roots {
        let root = app.join("claude-code");
        if !real_directory(app) || !real_directory(&root) {
            continue;
        }
        let Ok(versions) = std::fs::read_dir(&root) else {
            continue;
        };
        for version in versions.flatten() {
            let Some(numbers) = version.file_name().to_str().and_then(super::version) else {
                continue;
            };
            if !real_directory(&version.path()) {
                continue;
            }
            let Ok(entries) = std::fs::read_dir(version.path()) else {
                continue;
            };
            for entry in entries.flatten() {
                let dir = entry.path();
                let executable = dir.join("claude.exe");
                if real_directory(&dir)
                    && real_file(&dir.join(".verified"))
                    && real_file(&executable)
                {
                    copies.push((numbers.clone(), executable));
                }
            }
        }
    }
    copies.sort();
    copies.pop().map(|(_, executable)| Command {
        origin: Origin::DesktopApp {
            bundle: executable.clone(),
        },
        executable,
    })
}

#[cfg(windows)]
pub(super) fn signed_by_anthropic(executable: &Path) -> bool {
    use std::os::windows::process::CommandExt;
    use std::process::{Command as Process, Stdio};
    use std::time::{Duration, Instant};
    let powershell = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
        .join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let script = r#"$ErrorActionPreference='Stop'; try { $s=Get-AuthenticodeSignature -LiteralPath $env:RELAY_CLAUDE_VERIFY_PATH; if ($s.Status -eq 'Valid' -and $s.SignerCertificate.GetNameInfo([System.Security.Cryptography.X509Certificates.X509NameType]::SimpleName, $false) -ceq 'Anthropic, PBC') { exit 0 } } catch {}; exit 1"#;
    let Ok(mut child) = Process::new(powershell)
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .env("RELAY_CLAUDE_VERIFY_PATH", executable)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(0x08000000)
        .spawn()
    else {
        return false;
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(25)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn payload(root: &Path, version: &str, verified: bool) -> PathBuf {
        let dir = root.join("claude-code").join(version).join("payload-hash");
        std::fs::create_dir_all(&dir).unwrap();
        if verified {
            std::fs::write(dir.join(".verified"), "verified by Claude").unwrap();
        }
        let executable = dir.join("claude.exe");
        std::fs::write(&executable, "fixture: never executed").unwrap();
        executable
    }
    #[test]
    fn newest_verified_windows_payload_is_available_without_a_cli_install() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("Claude-Data/claude_package");
        payload(&root, "2.1.99", true);
        let expected = payload(&root, "2.1.355", true);
        payload(&root, "2.1.400", false);
        let found = copy_at(&[root]).unwrap();
        assert_eq!(found.executable, expected);
        assert!(matches!(found.origin, Origin::DesktopApp { .. }));
    }
    #[test]
    fn no_verified_payload_does_not_offer_an_untrusted_executable() {
        let temp = tempfile::tempdir().unwrap();
        payload(temp.path(), "2.1.355", false);
        assert!(copy_at(&[temp.path().into()]).is_none());
    }
}
