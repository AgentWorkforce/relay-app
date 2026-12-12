use super::*;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Mutex,
};

/// Synthetic evidence is confined to tests; the product always reads the
/// kernel and refuses platforms without the signature proof.
pub(in crate::devin_dispatch) struct Evidence {
    pub process: Mutex<Option<ProcessInfo>>,
    pub executable: Mutex<PathBuf>,
    pub signed: AtomicBool,
    pub expected: PathBuf,
    _directory: tempfile::TempDir,
}
impl Evidence {
    pub fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let expected = directory.path().join("signed-image");
        std::fs::write(&expected, "fixture executable").unwrap();
        Self {
            process: Mutex::new(Some(ProcessInfo {
                pid: std::process::id() as i32,
                uid: agent_relay_node::relay::peer::current_uid(),
                parent: 123,
                start: 1,
            })),
            executable: Mutex::new(expected.clone()),
            expected,
            signed: AtomicBool::new(true),
            _directory: directory,
        }
    }
    pub fn info(&self) -> ProcessInfo {
        self.process.lock().unwrap().unwrap()
    }
}
impl LiveEvidence for Evidence {
    fn process(&self, pid: i32) -> Option<ProcessInfo> {
        self.process.lock().unwrap().filter(|p| p.pid == pid)
    }
    fn executable(&self, _pid: i32) -> Option<PathBuf> {
        Some(self.executable.lock().unwrap().clone())
    }
    fn file(&self, path: &Path) -> Option<ExecutableIdentity> {
        ExecutableIdentity::of(path)
    }
    fn signed(&self, _pid: i32, _expected: &Path, _role: Role) -> bool {
        self.signed.load(Ordering::SeqCst)
    }
    fn signed_image(
        &self,
        pid: i32,
        expected: &Path,
        role: Role,
        requirement: Option<&str>,
    ) -> bool {
        requirement.is_none_or(|r| r == "test-image") && self.signed(pid, expected, role)
    }
}
#[test]
fn child_expected_identity_and_code_requirement_come_from_before_launch() {
    let evidence = Evidence::new();
    let info = evidence.info();
    let owner = ProcessInfo {
        pid: info.parent,
        ..info
    };
    let before = evidence.file(&evidence.expected).unwrap();
    assert!(LiveProcess::capture_child(
        &evidence,
        info.pid,
        owner,
        &evidence.expected,
        before.clone(),
        "test-image"
    )
    .is_some());
    assert!(LiveProcess::capture_child(
        &evidence,
        info.pid,
        owner,
        &evidence.expected,
        before.clone(),
        "other-vendor-image"
    )
    .is_none());
    let replacement = evidence.expected.with_file_name("replacement-before-spawn");
    std::fs::write(&replacement, "fixture executable").unwrap();
    std::fs::rename(&replacement, &evidence.expected).unwrap();
    assert!(LiveProcess::capture_child(
        &evidence,
        info.pid,
        owner,
        &evidence.expected,
        before,
        "test-image"
    )
    .is_none());
}
#[test]
fn product_child_evidence_requires_the_prelaunch_image_requirement() {
    let evidence = SystemEvidence::default();
    let pid = std::process::id() as i32;
    assert!(!evidence.signed_image(pid, &std::env::current_exe().unwrap(), Role::Child, None));
}
#[test]
fn launch_requires_live_signature_parent_uid_birth_and_exact_installed_image() {
    for fault in 0..7 {
        let evidence = Evidence::new();
        let info = evidence.info();
        match fault {
            0 => evidence.signed.store(false, Ordering::SeqCst),
            1 => evidence.process.lock().unwrap().as_mut().unwrap().parent += 1,
            2 => evidence.process.lock().unwrap().as_mut().unwrap().uid += 1,
            3 => evidence.process.lock().unwrap().as_mut().unwrap().start = 0,
            4 => *evidence.process.lock().unwrap() = None,
            5 => {
                let other = evidence.expected.with_file_name("other-image");
                std::fs::write(&other, "fixture executable").unwrap();
                *evidence.executable.lock().unwrap() = other;
            }
            _ => {}
        }
        let identity = LiveProcess::capture(
            &evidence,
            info.pid,
            info.uid,
            Some(info.parent),
            &evidence.expected,
            Role::Child,
        );
        assert_eq!(identity.is_some(), fault == 6, "fault {fault}");
    }
}
#[test]
fn pinned_launch_rechecks_birth_parent_signature_and_file_replacement() {
    for fault in 0..5 {
        let evidence = Evidence::new();
        let info = evidence.info();
        let identity = LiveProcess::capture(
            &evidence,
            info.pid,
            info.uid,
            Some(info.parent),
            &evidence.expected,
            Role::Child,
        )
        .unwrap();
        match fault {
            0 => evidence.process.lock().unwrap().as_mut().unwrap().start += 1,
            1 => evidence.process.lock().unwrap().as_mut().unwrap().parent += 1,
            2 => evidence.signed.store(false, Ordering::SeqCst),
            3 => {
                let replacement = evidence.expected.with_file_name("replacement");
                std::fs::write(&replacement, "fixture executable").unwrap();
                std::fs::rename(replacement, &evidence.expected).unwrap();
            }
            _ => *evidence.process.lock().unwrap() = None,
        }
        assert!(!identity.verify_with(&evidence, info.pid), "fault {fault}");
    }
}
#[cfg(not(target_os = "macos"))]
#[test]
fn unsupported_platforms_never_supply_live_launch_or_server_authority() {
    let evidence = SystemEvidence::default();
    let pid = std::process::id() as i32;
    let executable = std::env::current_exe().unwrap();
    assert!(!evidence.signed(pid, &executable, Role::Child));
    assert!(!evidence.signed(pid, &executable, Role::Server));
}
