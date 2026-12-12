//! The tested Devin Desktop channel. Presence is cheap; signatures are checked
//! when setup or the authenticated managed route actually starts local work.
use crate::executable_identity::ExecutableIdentity;
use agent_relay_node::relay::process::{ProcessInfo, ProcessTable, SystemProcesses};
use std::path::{Path, PathBuf};
pub const APP_REQUIREMENT:&str="anchor apple generic and identifier \"com.exafunction.windsurf\" and certificate leaf[subject.OU] = \"83Z2LHX6XW\"";
pub const NATIVE_REQUIREMENT:&str="anchor apple generic and identifier \"com.exafunction.windsurf.helper\" and certificate leaf[subject.OU] = \"83Z2LHX6XW\"";
pub const CLI_REQUIREMENT:&str="anchor apple generic and identifier \"devin\" and certificate leaf[subject.OU] = \"83Z2LHX6XW\"";
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Runtime {
    pub bundle: PathBuf,
    pub executable: PathBuf,
    pub native: PathBuf,
    pub version: String,
}
impl Runtime {
    pub fn signed(&self) -> bool {
        crate::code_signing::static_valid(&self.bundle, true, APP_REQUIREMENT)
            && crate::code_signing::static_valid(&self.executable, false, CLI_REQUIREMENT)
            && crate::code_signing::static_valid(&self.native, false, NATIVE_REQUIREMENT)
    }
    /// The file and exact signing requirement were captured BEFORE launch.
    /// Never turn a post-launch path lookup into expected-image authority.
    pub(super) fn child(
        &self,
        pid: i32,
        file: Option<&ExecutableIdentity>,
        requirement: &str,
    ) -> Option<LiveProcess> {
        let evidence = SystemEvidence::default();
        let owner = evidence.process(std::process::id() as i32)?;
        LiveProcess::capture_child(
            &evidence,
            pid,
            owner,
            &self.executable,
            file?.clone(),
            requirement,
        )
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Role {
    Server,
    Child,
}
pub(super) trait LiveEvidence: Send + Sync {
    fn process(&self, pid: i32) -> Option<ProcessInfo>;
    fn executable(&self, pid: i32) -> Option<PathBuf>;
    fn file(&self, path: &Path) -> Option<ExecutableIdentity>;
    fn signed(&self, pid: i32, expected: &Path, role: Role) -> bool;
    fn signed_image(
        &self,
        pid: i32,
        expected: &Path,
        role: Role,
        requirement: Option<&str>,
    ) -> bool {
        requirement.is_none() && self.signed(pid, expected, role)
    }
}
#[derive(Default)]
pub(super) struct SystemEvidence(SystemProcesses);
impl LiveEvidence for SystemEvidence {
    fn process(&self, pid: i32) -> Option<ProcessInfo> {
        self.0.process(pid).filter(|_| !self.0.zombie(pid))
    }
    fn executable(&self, pid: i32) -> Option<PathBuf> {
        self.0.executable(pid)
    }
    fn file(&self, path: &Path) -> Option<ExecutableIdentity> {
        ExecutableIdentity::of(path)
    }
    fn signed(&self, pid: i32, expected: &Path, role: Role) -> bool {
        if !cfg!(target_os = "macos") {
            return false;
        }
        match role {
            Role::Server => self.0.is_trusted_relay_helper(pid, expected),
            Role::Child => crate::code_signing::live_valid(pid, CLI_REQUIREMENT),
        }
    }
    fn signed_image(
        &self,
        pid: i32,
        expected: &Path,
        role: Role,
        requirement: Option<&str>,
    ) -> bool {
        match (role, requirement) {
            (Role::Child, Some(requirement)) => crate::code_signing::live_valid(pid, requirement),
            (Role::Server, None) => self.signed(pid, expected, role),
            _ => false,
        }
    }
}
/// A kernel birth plus the installed file identity, rechecked around each
/// exchange/write. Neither a path nor a JSON response is process authority.
#[derive(Clone, Debug)]
pub(super) struct LiveProcess {
    process: ProcessInfo,
    expected: PathBuf,
    file: ExecutableIdentity,
    role: Role,
    requirement: Option<String>,
}
impl LiveProcess {
    pub(super) fn pid(&self) -> i32 {
        self.process.pid
    }
    pub(super) fn capture(
        e: &dyn LiveEvidence,
        pid: i32,
        uid: u32,
        parent: Option<i32>,
        expected: &Path,
        role: Role,
    ) -> Option<Self> {
        let process = e.process(pid).filter(|p| {
            p.pid == pid
                && pid > 0
                && p.uid == uid
                && p.start != 0
                && parent.is_none_or(|parent| p.parent == parent)
        })?;
        let result = Self {
            process,
            expected: expected.into(),
            file: e.file(expected)?,
            role,
            requirement: None,
        };
        result.verify_with(e, pid).then_some(result)
    }
    pub(super) fn capture_child(
        e: &dyn LiveEvidence,
        pid: i32,
        owner: ProcessInfo,
        expected: &Path,
        file: ExecutableIdentity,
        requirement: &str,
    ) -> Option<Self> {
        let process = e.process(pid).filter(|p| {
            p.pid == pid && pid > 0 && p.uid == owner.uid && p.parent == owner.pid && p.start != 0
        })?;
        let result = Self {
            process,
            expected: expected.into(),
            file,
            role: Role::Child,
            requirement: Some(requirement.into()),
        };
        result.verify_with(e, pid).then_some(result)
    }
    pub(super) fn verify(&self, pid: i32) -> bool {
        self.verify_with(&SystemEvidence::default(), pid)
    }
    pub(super) fn verify_with(&self, e: &dyn LiveEvidence, pid: i32) -> bool {
        if pid != self.process.pid || e.process(pid) != Some(self.process) {
            return false;
        }
        let Some(actual) = e.executable(pid) else {
            return false;
        };
        if e.file(&actual).as_ref() != Some(&self.file)
            || e.file(&self.expected).as_ref() != Some(&self.file)
            || !e.signed_image(pid, &self.expected, self.role, self.requirement.as_deref())
        {
            return false;
        }
        e.process(pid) == Some(self.process)
            && e.executable(pid).as_ref() == Some(&actual)
            && e.file(&actual).as_ref() == Some(&self.file)
            && e.file(&self.expected).as_ref() == Some(&self.file)
    }
}
#[cfg(target_os = "macos")]
pub fn locate(home: &Path) -> Option<Runtime> {
    for bundle in [
        PathBuf::from("/Applications/Devin.app"),
        home.join("Applications/Devin.app"),
    ] {
        if let Some(runtime) = at(&bundle) {
            return Some(runtime);
        }
    }
    None
}
#[cfg(not(target_os = "macos"))]
pub fn locate(_home: &Path) -> Option<Runtime> {
    None
}
#[cfg(target_os = "macos")]
fn at(bundle: &Path) -> Option<Runtime> {
    use core_foundation::{bundle::CFBundle, string::CFString};
    let url = core_foundation::url::CFURL::from_path(bundle, true)?;
    let app = CFBundle::new(url)?;
    let info = app.info_dictionary();
    let field = |key: &str| {
        info.find(CFString::new(key))
            .and_then(|v| v.downcast::<CFString>())
            .map(|v| v.to_string())
    };
    if field("CFBundleIdentifier")?.as_str() != "com.exafunction.windsurf" {
        return None;
    }
    let version = field("CFBundleShortVersionString")?;
    let parts: Vec<u32> = version
        .split('.')
        .map(str::parse)
        .collect::<Result<_, _>>()
        .ok()?;
    if parts.as_slice() < [3, 17, 16].as_slice() {
        return None;
    }
    let executable = bundle.join("Contents/Resources/app/extensions/windsurf/devin/bin/devin");
    let native = bundle
        .join("Contents/Frameworks/Devin Helper (Plugin).app/Contents/MacOS/Devin Helper (Plugin)");
    (executable.is_file() && native.is_file()).then(|| Runtime {
        bundle: bundle.into(),
        executable,
        native,
        version,
    })
}
#[cfg(test)]
#[path = "helper/identity_tests.rs"]
pub(super) mod identity_tests;
#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(target_os = "macos")]
    #[test]
    fn a_missing_bundle_has_no_compatible_runtime() {
        assert!(at(Path::new("/no-such-relay-devin-bundle")).is_none());
    }
    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "manual read-only proof against this computer's installed Devin"]
    fn installed_devin_seals_match_the_native_app_and_bundled_cli() {
        let runtime =
            locate(Path::new("/nonexistent-user-home")).expect("installed compatible Devin");
        assert!(runtime.signed());
    }
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn unsupported_platforms_offer_no_registry_activation() {
        assert!(locate(Path::new("/irrelevant")).is_none());
    }
}
