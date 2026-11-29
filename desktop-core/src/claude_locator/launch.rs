//! A Claude Code that Agent Relay may start itself: found, verified and
//! started in one go, so nothing is ever launched on an earlier check.
//!
//! [`verified`] tries every `claude` in order (installed ones first, then
//! the desktop app's copies, newest first) and takes the first that passes:
//!
//! - its real path (a launcher link such as `~/.local/bin/claude` is
//!   resolved, and only what it names is checked and started) has no link
//!   in it, and the file and every folder from `/` down are owned by this
//!   user or root and writable by no one else;
//! - its code signature is valid and Anthropic's
//!   ([`ANTHROPIC_REQUIREMENT`]);
//! - the file did not change while the signature was checked.
//!
//! [`Verified::launch`] checks all of that again right before the start
//! (Claude's desktop app replaces its copy when it updates), and asks the
//! system whose code the started process is: one that is not Anthropic's is
//! killed, with its process group. macOS has no way to start an already open
//! file, so a swap between the last check and the start can still run
//! briefly. Only root or this user, who already run anything here, can make
//! one: no folder on the way is writable by anyone else. Access control
//! lists, and code that moves out of the process group before it is killed,
//! are not looked at.
//!
//! macOS only. A Claude Code on Linux carries no signature to check, and
//! checking Windows' needs foreign calls this crate does not make, so
//! [`verified`] refuses there. Test and debug builds, and any process under
//! CI, are refused too: none of them may start a real `claude`.
//!
//! [`ANTHROPIC_REQUIREMENT`]: super::ANTHROPIC_REQUIREMENT
use super::{installed_all, Found, Origin};
use agent_relay_node::platform::process::{own_group, Group};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};

/// Why nothing was launched.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaunchRefused {
    /// This platform, build or environment starts no `claude`.
    Unavailable,
    /// No `claude` here passed every check.
    NotVerified,
    /// The verified `claude` changed before it was started.
    Changed,
    /// It was started and killed: the process is not Anthropic's code.
    NotAnthropic,
    /// The system did not start it.
    NotStarted,
}

impl std::fmt::Display for LaunchRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            LaunchRefused::Unavailable => "Claude Code is not started by this build here",
            LaunchRefused::NotVerified => "no Claude Code here could be verified as Anthropic's",
            LaunchRefused::Changed => "Claude Code changed before it was started",
            LaunchRefused::NotAnthropic => "what was started was not Anthropic's and was stopped",
            LaunchRefused::NotStarted => "Claude Code could not be started",
        })
    }
}

impl std::error::Error for LaunchRefused {}

/// Whose code a file or a process is.
pub(crate) trait Signature {
    fn file(&self, found: &Found, real: &Path) -> bool;
    fn running(&self, pid: u32) -> bool;
    /// A folder taken as protected, with everything above it: none, but in
    /// tests, whose temporary folder may be anywhere.
    fn taken_as_private(&self) -> Option<PathBuf> {
        None
    }
}

/// The system's answer, for Anthropic's Claude Code.
pub(crate) struct Anthropic;

impl Signature for Anthropic {
    fn file(&self, found: &Found, real: &Path) -> bool {
        super::signed_by_anthropic(match &found.origin {
            Origin::Installed => real,
            Origin::DesktopApp { bundle } => bundle,
        })
    }

    fn running(&self, pid: u32) -> bool {
        running_meets(pid, super::ANTHROPIC_REQUIREMENT)
    }
}

#[cfg(target_os = "macos")]
fn running_meets(pid: u32, requirement: &str) -> bool {
    use security_framework::os::macos::code_signing::{
        Flags, GuestAttributes, SecCode, SecRequirement,
    };
    let (Ok(pid), Ok(requirement)) = (i32::try_from(pid), requirement.parse::<SecRequirement>())
    else {
        return false;
    };
    let mut attributes = GuestAttributes::new();
    attributes.set_pid(pid);
    SecCode::copy_guest_with_attribues(None, &attributes, Flags::NONE)
        .and_then(|code| code.check_validity(Flags::NONE, &requirement))
        .is_ok()
}

#[cfg(not(target_os = "macos"))]
fn running_meets(_pid: u32, _requirement: &str) -> bool {
    false
}

/// Whether this platform, build and environment may start a real `claude`.
pub fn may_launch() -> bool {
    cfg!(target_os = "macos")
        && !cfg!(test)
        && !cfg!(debug_assertions)
        && std::env::var_os("CI").is_none()
}

/// Which file a path named when it was checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamp {
    file: (u64, u64),
    size: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}

impl Stamp {
    #[cfg(unix)]
    fn of(path: &Path) -> Option<Stamp> {
        use std::os::unix::fs::MetadataExt;
        let m = std::fs::symlink_metadata(path).ok()?;
        m.file_type().is_file().then(|| Stamp {
            file: (m.dev(), m.ino()),
            size: m.len(),
            modified: (m.mtime(), m.mtime_nsec()),
            changed: (m.ctime(), m.ctime_nsec()),
        })
    }

    /// Nothing is launched here, so nothing is ever the same file.
    #[cfg(not(unix))]
    fn of(_path: &Path) -> Option<Stamp> {
        None
    }
}

/// A `claude` that passed every check, to be started now.
#[derive(Debug)]
pub struct Verified {
    found: Found,
    real: PathBuf,
    stamp: Stamp,
}

/// A started `claude`, the leader of `group`.
pub struct Launched {
    pub child: Child,
    pub group: Group,
}

/// The `claude` to start for the person whose home is `home`, with `env` the
/// environment it is looked for in.
pub fn verified(home: &Path, env: &dyn Fn(&str) -> Option<String>) -> Result<Verified, LaunchRefused> {
    if !may_launch() {
        return Err(LaunchRefused::Unavailable);
    }
    let mut candidates = installed_all(home, env);
    candidates.extend(super::desktop_app_copies(&crate::claude_desktop::app_dir(
        home,
    )));
    first_verified(candidates, &Anthropic)
}

/// The first of `candidates` that passes every check.
pub(crate) fn first_verified(
    candidates: Vec<Found>,
    signature: &dyn Signature,
) -> Result<Verified, LaunchRefused> {
    candidates
        .into_iter()
        .find_map(|found| check(found, signature))
        .ok_or(LaunchRefused::NotVerified)
}

fn check(found: Found, signature: &dyn Signature) -> Option<Verified> {
    let real = std::fs::canonicalize(&found.executable).ok()?;
    if let Origin::DesktopApp { bundle } = &found.origin {
        // The bundle that is checked is the one the executable is in.
        let bundle = std::fs::canonicalize(bundle).ok()?;
        if real != bundle.join("Contents/MacOS/claude") {
            return None;
        }
    }
    if !super::runnable(&real) || !private_from_the_top(&real, signature.taken_as_private().as_deref()) {
        return None;
    }
    let stamp = Stamp::of(&real)?;
    let signed = signature.file(&found, &real);
    (signed && Stamp::of(&real) == Some(stamp)).then_some(Verified { found, real, stamp })
}

/// Whether the real path `path` and every folder above it are owned by this
/// user or root and writable by no one else, with no link. A system folder
/// anyone may add to but not rename others' files in (`/tmp`) is allowed.
fn private_from_the_top(path: &Path, top: Option<&Path>) -> bool {
    let mut chain = path.ancestors().take_while(|folder| Some(*folder) != top);
    chain.next().is_some_and(super::owned_privately)
        && chain.all(|folder| super::owned_privately(folder) || shared_safely(folder))
}

#[cfg(unix)]
fn shared_safely(folder: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    const STICKY: u32 = 0o1000;
    std::fs::symlink_metadata(folder)
        .is_ok_and(|m| m.file_type().is_dir() && m.uid() == 0 && m.mode() & STICKY != 0)
}

#[cfg(not(unix))]
fn shared_safely(_folder: &Path) -> bool {
    false
}

impl Verified {
    /// Starts it in a process group of its own, with `configure` given the
    /// command (no shell) first. Everything is checked again before the
    /// start, and the running process's code right after it.
    pub fn launch(self, configure: impl FnOnce(&mut Command)) -> Result<Launched, LaunchRefused> {
        self.launch_with(configure, &Anthropic)
    }

    pub(crate) fn launch_with(
        self,
        configure: impl FnOnce(&mut Command),
        signature: &dyn Signature,
    ) -> Result<Launched, LaunchRefused> {
        let mut command = Command::new(&self.real);
        configure(&mut command);
        own_group(&mut command);
        let again = check(self.found, signature).ok_or(LaunchRefused::Changed)?;
        if again.real != self.real || again.stamp != self.stamp {
            return Err(LaunchRefused::Changed);
        }
        let mut child = command.spawn().map_err(|_| LaunchRefused::NotStarted)?;
        let group = Group::of(&child);
        if !signature.running(child.id()) || Stamp::of(&self.real) != Some(self.stamp) {
            group.kill();
            let _ = child.wait();
            return Err(LaunchRefused::NotAnthropic);
        }
        Ok(Launched { child, group })
    }
}

#[cfg(test)]
#[cfg(unix)]
pub(crate) mod tests {
    use super::*;
    use crate::claude_locator::tests::{copy, executable};
    use std::cell::Cell;
    use std::os::unix::fs::PermissionsExt;

    /// Accepts the files whose real path holds `accept`, and any process
    /// unless told otherwise.
    pub(crate) struct Fake {
        pub(crate) accept: &'static str,
        pub(crate) process: bool,
        pub(crate) files: Cell<u32>,
    }

    pub(crate) fn signing(accept: &'static str) -> Fake {
        Fake {
            accept,
            process: true,
            files: Cell::new(0),
        }
    }

    impl Signature for Fake {
        fn file(&self, _found: &Found, real: &Path) -> bool {
            self.files.set(self.files.get() + 1);
            real.to_string_lossy().contains(self.accept)
        }
        fn running(&self, _pid: u32) -> bool {
            self.process
        }
        fn taken_as_private(&self) -> Option<PathBuf> {
            std::fs::canonicalize(std::env::temp_dir()).ok()
        }
    }

    pub(crate) fn installed(path: &Path) -> Found {
        Found {
            executable: path.to_path_buf(),
            origin: Origin::Installed,
        }
    }

    /// Verifies and starts `path`, again when the system could not start it:
    /// another test's fork can briefly hold a file just written open, and
    /// Linux starts no file that is open for writing.
    pub(crate) fn start(
        path: &Path,
        configure: &dyn Fn(&mut Command),
        signature: &Fake,
    ) -> Result<Launched, LaunchRefused> {
        for _ in 0..100 {
            let result = first_verified(vec![installed(path)], signature)
                .and_then(|found| found.launch_with(configure, signature));
            if result.as_ref().err() != Some(&LaunchRefused::NotStarted) {
                return result;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        Err(LaunchRefused::NotStarted)
    }

    fn mode(path: &Path, mode: u32) {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    /// A private folder holding a fake `claude` that writes `ran`.
    fn fixture() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bin/claude");
        executable(&path);
        let ran = dir.path().join("ran");
        std::fs::write(
            &path,
            format!("#!/bin/sh\necho ran > '{}'\n", ran.display()),
        )
        .unwrap();
        mode(path.parent().unwrap(), 0o755);
        (dir, path, ran)
    }

    fn refused(found: Found, signature: &Fake) {
        assert_eq!(
            first_verified(vec![found], signature).unwrap_err(),
            LaunchRefused::NotVerified
        );
    }

    #[test]
    fn nothing_real_is_launched_by_tests_or_ci() {
        assert!(!may_launch());
        let home = tempfile::tempdir().unwrap();
        assert_eq!(
            verified(home.path(), &|_| None).unwrap_err(),
            LaunchRefused::Unavailable
        );
    }

    #[test]
    fn a_verified_claude_starts_in_a_group_of_its_own() {
        let (_dir, path, ran) = fixture();
        let signature = signing("claude");
        let mut started = start(&path, &|_| {}, &signature).unwrap();
        let pid = nix::unistd::Pid::from_raw(started.child.id() as i32);
        // Read before it is reaped, so the pid is still its own.
        let group = nix::unistd::getpgid(Some(pid));
        assert!(started.child.wait().unwrap().success());
        assert!(group.is_ok_and(|group| group == pid));
        assert!(ran.is_file());
        // Once when it was found, and again right before the start.
        let checks = signature.files.get();
        assert!(checks >= 2 && checks % 2 == 0, "{checks}");
    }

    #[test]
    fn a_badly_signed_claude_is_passed_over_for_the_next() {
        let (_dir, path, ran) = fixture();
        refused(installed(&path), &signing("elsewhere"));
        assert!(!ran.exists());
        let app = tempfile::tempdir().unwrap();
        mode(app.path(), 0o700);
        let older = copy(app.path(), "2.1.1", "good", true);
        let newer = copy(app.path(), "2.1.9", "bad", true);
        let mut candidates = vec![installed(&path)];
        candidates.extend(crate::claude_locator::desktop_app_copies(app.path()));
        assert!(candidates[1].executable.starts_with(&newer));
        let found = first_verified(candidates.clone(), &signing("2.1.1/")).unwrap();
        assert!(found.found.executable.starts_with(&older));
        // Both signed: the newer one.
        let found = first_verified(candidates, &signing("claude.app")).unwrap();
        assert!(found.found.executable.starts_with(&newer));
    }

    #[test]
    fn a_claude_others_can_change_is_refused() {
        let (dir, path, _) = fixture();
        let signature = signing("claude");
        for shared in [path.as_path(), path.parent().unwrap(), dir.path()] {
            let before = std::fs::metadata(shared).unwrap().permissions();
            for shared_mode in [0o775, 0o757] {
                mode(shared, shared_mode);
                refused(installed(&path), &signature);
            }
            std::fs::set_permissions(shared, before).unwrap();
        }
        assert!(first_verified(vec![installed(&path)], &signature).is_ok());
        assert_eq!(signature.files.get(), 1, "refused before the signature");
    }

    #[test]
    fn the_real_check_goes_up_to_the_root() {
        assert_eq!(Anthropic.taken_as_private(), None);
        // A system program: root's all the way up, whatever this user owns.
        assert!(private_from_the_top(Path::new("/bin/sh"), None) || cfg!(target_os = "linux"));
        // A folder others can write anywhere above, unless root's and sticky.
        let dir = tempfile::tempdir().unwrap();
        let top = std::fs::canonicalize(dir.path()).unwrap();
        let path = top.join("a/b/claude");
        executable(&path);
        for folder in ["a", "a/b"] {
            mode(&top.join(folder), 0o755);
        }
        assert!(private_from_the_top(&path, Some(&top)));
        mode(&top.join("a"), 0o1777);
        assert!(!private_from_the_top(&path, Some(&top)), "sticky, not root's");
    }

    #[test]
    fn a_launcher_link_starts_only_the_verified_file_it_names() {
        let (dir, path, _) = fixture();
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        let found = first_verified(vec![installed(&link)], &signing("bin/claude")).unwrap();
        assert_eq!(found.real, std::fs::canonicalize(&path).unwrap());
        // What it names is judged, not the link.
        mode(&path, 0o777);
        refused(installed(&link), &signing("claude"));
        // A desktop app copy with a link inside is not one.
        let app = tempfile::tempdir().unwrap();
        mode(app.path(), 0o700);
        let bundle = copy(app.path(), "2.1.1", "a", true);
        let inside = bundle.join("Contents/MacOS/claude");
        let copied = || Found {
            executable: inside.clone(),
            origin: Origin::DesktopApp {
                bundle: bundle.clone(),
            },
        };
        assert!(first_verified(vec![copied()], &signing("")).is_ok());
        std::fs::rename(&inside, app.path().join("elsewhere")).unwrap();
        std::os::unix::fs::symlink(app.path().join("elsewhere"), &inside).unwrap();
        refused(copied(), &signing(""));
    }

    #[test]
    fn a_claude_swapped_after_it_was_verified_is_not_launched() {
        let (dir, path, ran) = fixture();
        let signature = signing("claude");
        // Replaced by another file that would pass every check too.
        let found = first_verified(vec![installed(&path)], &signature).unwrap();
        let other = dir.path().join("other");
        std::fs::copy(&path, &other).unwrap();
        std::fs::rename(&other, &path).unwrap();
        let result = found.launch_with(|_| {}, &signature);
        assert_eq!(result.err(), Some(LaunchRefused::Changed));
        // A launcher pointed elsewhere.
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        let found = first_verified(vec![installed(&link)], &signature).unwrap();
        let second = dir.path().join("second/claude");
        executable(&second);
        std::fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink(&second, &link).unwrap();
        let result = found.launch_with(|_| {}, &signature);
        assert_eq!(result.err(), Some(LaunchRefused::Changed));
        // No longer Anthropic's, or writable by others since.
        let found = first_verified(vec![installed(&path)], &signature).unwrap();
        let result = found.launch_with(|_| {}, &signing("elsewhere"));
        assert_eq!(result.err(), Some(LaunchRefused::Changed));
        let found = first_verified(vec![installed(&path)], &signature).unwrap();
        mode(path.parent().unwrap(), 0o777);
        let result = found.launch_with(|_| {}, &signature);
        assert_eq!(result.err(), Some(LaunchRefused::Changed));
        assert!(!ran.exists());
    }

    #[test]
    fn a_claude_changed_while_its_signature_is_checked_is_refused() {
        struct Swaps(PathBuf);
        impl Signature for Swaps {
            fn file(&self, _found: &Found, real: &Path) -> bool {
                std::fs::copy(real, &self.0).unwrap();
                std::fs::rename(&self.0, real).unwrap();
                true
            }
            fn running(&self, _pid: u32) -> bool {
                true
            }
            fn taken_as_private(&self) -> Option<PathBuf> {
                signing("").taken_as_private()
            }
        }
        let (dir, path, _) = fixture();
        assert_eq!(
            first_verified(vec![installed(&path)], &Swaps(dir.path().join("x"))).unwrap_err(),
            LaunchRefused::NotVerified
        );
    }

    #[test]
    fn a_process_that_is_not_anthropics_is_killed() {
        let (_dir, path, _) = fixture();
        std::fs::write(&path, "#!/bin/sh\nsleep 60 &\nwait\n").unwrap();
        let signature = Fake {
            process: false,
            ..signing("claude")
        };
        let before = std::time::Instant::now();
        let result = start(&path, &|_| {}, &signature);
        assert_eq!(result.err(), Some(LaunchRefused::NotAnthropic));
        assert!(before.elapsed() < std::time::Duration::from_secs(30));
    }

    /// The running-code check against a system program: Apple's, and not
    /// Anthropic's. No `claude` is involved.
    #[cfg(target_os = "macos")]
    #[test]
    fn the_running_code_check_reads_the_process_it_is_given() {
        let mut child = Command::new("/bin/sleep").arg("30").spawn().unwrap();
        let apple = running_meets(child.id(), "anchor apple");
        let anthropic = Anthropic.running(child.id());
        let _ = child.kill();
        let _ = child.wait();
        assert!(apple);
        assert!(!anthropic);
    }
}
