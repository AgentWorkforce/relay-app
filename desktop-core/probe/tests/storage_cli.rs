//! The public storage route, including its env-cleared reexec. Synthetic stores
//! only: fixture owner-open runs in a separate explicitly isolated process.
#![cfg(unix)]

use agent_relay_desktop_core::ai_hist;
use agent_relay_desktop_core::history::delivery;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};
#[cfg(any(target_os = "macos", target_os = "linux"))]
use std::{
    fs::OpenOptions,
    io::{Read, Seek, SeekFrom, Write},
    os::unix::{fs::OpenOptionsExt, process::CommandExt},
    process::{Child, ExitStatus},
    time::{Duration, Instant},
};

const PROBE: &str = env!("CARGO_BIN_EXE_agent-relay-desktop-probe");

fn isolate(command: &mut Command, home: &Path) {
    command.env_clear().stdin(Stdio::null());
    for name in ["HOME", "USERPROFILE", "TMPDIR"] {
        command.env(name, home);
    }
    for (name, directory) in [
        ("XDG_DATA_HOME", "data"),
        ("XDG_CONFIG_HOME", "config"),
        ("XDG_CACHE_HOME", "cache"),
    ] {
        command.env(name, home.join(directory));
    }
    #[cfg(target_os = "macos")]
    command.env(
        "__CF_USER_TEXT_ENCODING",
        format!("0x{:X}:0x0:0x0", nix::unistd::geteuid().as_raw()),
    );
}

#[test]
fn fixture_owner_worker() {
    let Ok(root) = std::env::var("STORAGE_CLI_SYNTHETIC_ROOT") else {
        return;
    };
    std::env::remove_var("STORAGE_CLI_SYNTHETIC_ROOT");
    let root = PathBuf::from(root);
    let input = root.join("synthetic-owner");
    // No app/profile/account/plugin startup and no provider scan. The actual
    // owner initializes both stores; explicit SDK read-only open checks roots.
    let history = input.join("history.db");
    let queue = delivery::open_db(&history).unwrap();
    let reader = ai_hist::SessionStore::open(
        ai_hist::StoreOptions::default()
            .db_path(&history)
            .read_only(true),
    )
    .unwrap();
    assert_eq!(reader.roots().home, input);
    drop(reader);
    delivery::set_session_excluded(
        &queue,
        &delivery::SessionIdentity {
            source: "claude".into(),
            session_id: "synthetic-cli-session".into(),
        },
        true,
    )
    .unwrap();
    let history =
        rusqlite::Connection::open_with_flags(history, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    for (db, name) in [(&history, "history.db"), (&queue, "delivery-queue.db")] {
        db.backup(
            rusqlite::MAIN_DB,
            root.join("before").join(name),
            rusqlite::backup::NO_PROGRESS,
        )
        .unwrap();
    }
}

fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

struct Fixture {
    root: tempfile::TempDir,
    seal: String,
}

impl Fixture {
    fn new() -> Self {
        let base = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .join("target");
        fs::create_dir_all(&base).unwrap();
        let root = tempfile::Builder::new()
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir_in(base)
            .unwrap();
        for name in ["synthetic-owner", "before"] {
            fs::create_dir(root.path().join(name)).unwrap();
            fs::set_permissions(root.path().join(name), fs::Permissions::from_mode(0o700)).unwrap();
        }
        let mut command = Command::new(std::env::current_exe().unwrap());
        isolate(&mut command, &root.path().join("synthetic-owner"));
        let output = command
            .args(["--exact", "fixture_owner_worker", "--nocapture"])
            .env("STORAGE_CLI_SYNTHETIC_ROOT", root.path())
            .output()
            .unwrap();
        assert!(output.status.success(), "synthetic owner failed");
        let mut fixture = Self {
            root,
            seal: String::new(),
        };
        fixture.seal();
        fixture
    }

    fn before(&self) -> PathBuf {
        self.root.path().join("before")
    }

    fn seal(&mut self) {
        let before = self.before();
        fs::set_permissions(&before, fs::Permissions::from_mode(0o700)).unwrap();
        let entry = |name| {
            let bytes = fs::read(before.join(name)).unwrap();
            json!({"bytes":bytes.len(),"sha256":hash(&bytes)})
        };
        let bytes = serde_json::to_vec(&json!({
            "protocol":1,"purpose":"offline_storage_qa","state":"sealed",
            "provenance":"unqualified_offline_copy",
            "history":entry("history.db"),"delivery_queue":entry("delivery-queue.db")
        }))
        .unwrap();
        self.seal = hash(&bytes);
        let path = before.join("offline-pair.json");
        if path.exists() {
            fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        }
        fs::write(path, bytes).unwrap();
        for name in ["history.db", "delivery-queue.db", "offline-pair.json"] {
            fs::set_permissions(before.join(name), fs::Permissions::from_mode(0o400)).unwrap();
        }
        fs::set_permissions(before, fs::Permissions::from_mode(0o500)).unwrap();
    }

    fn command(&self, operation: &str, work: &str, seal: &str) -> Command {
        let mut command = Command::new(PROBE);
        isolate(&mut command, &self.root.path().join("parent-home-not-used"));
        // These sentinels must be removed by the real public reexec route.
        for name in ["AI_HIST_DB", "OMP_PROFILE", "UNRECOGNIZED_PROVIDER_HOME"] {
            command.env(name, self.root.path().join("sentinel-must-not-exist"));
        }
        command
            .args(["storage", operation, "--snapshot-dir"])
            .arg(self.before())
            .arg("--work-dir")
            .arg(self.root.path().join(work))
            .args([
                "--expected-seal-sha256",
                seal,
                "--max-total-bytes",
                "134217728",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }

    fn hashes(&self) -> Vec<String> {
        ["history.db", "delivery-queue.db", "offline-pair.json"]
            .map(|name| hash(&fs::read(self.before().join(name)).unwrap()))
            .into()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        fs::set_permissions(self.before(), fs::Permissions::from_mode(0o700)).unwrap();
    }
}

fn receipt(output: &Output) -> Value {
    assert!(
        output.stderr.is_empty(),
        "CLI must not forward private stderr"
    );
    serde_json::from_slice(&output.stdout).expect("one public JSON receipt")
}

#[test]
fn public_cli_reexec_inspects_migrates_and_propagates_wrong_seal() {
    let fixture = Fixture::new();
    let before = fixture.hashes();
    for (operation, work) in [("inspect-copy", "inspect"), ("migrate-copy", "migrate")] {
        let output = fixture
            .command(operation, work, &fixture.seal)
            .output()
            .unwrap();
        assert!(output.status.success());
        let public = receipt(&output);
        assert_eq!(public["phase"], "complete");
        assert_eq!(public["operation"], operation.replace('-', "_"));
        assert_eq!(public["counts"]["delivery_exclusions"], 1);
        let persisted: Value = serde_json::from_slice(
            &fs::read(fixture.root.path().join(work).join("offline-qa.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(public, persisted);
        let refused_work = format!("wrong-{work}");
        let output = fixture
            .command(operation, &refused_work, &"a".repeat(64))
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert_eq!(
            receipt(&output),
            json!({"protocol":1,"phase":"refused","refusal":"seal_mismatch"})
        );
        assert!(!fixture.root.path().join(refused_work).exists());
    }
    assert_eq!(fixture.hashes(), before);
    assert!(!fixture.root.path().join("sentinel-must-not-exist").exists());
}

#[test]
fn public_invalid_arguments_never_echo_private_paths() {
    let output = Command::new(PROBE)
        .args([
            "storage",
            "migrate-copy",
            "--snapshot-dir",
            "/private/sensitive",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        output.stdout,
        b"{\"protocol\":1,\"phase\":\"refused\",\"refusal\":\"invalid_arguments\"}\n"
    );
    assert!(output.stderr.is_empty());
}

// waitid(WNOWAIT) is supported by the pinned libc and macOS/Linux APIs.
// Unlike Child::try_wait, every observation retains the waitable leader, so
// its numeric group identity cannot be recycled before group cleanup. Regular
// output files also avoid a surviving pipe writer blocking output collection.
#[cfg(any(target_os = "macos", target_os = "linux"))]
struct MutationChild {
    child: Child,
    owns_group: bool,
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
impl MutationChild {
    fn spawn(mut command: Command) -> Self {
        command.process_group(0);
        Self {
            child: command.spawn().unwrap(),
            owns_group: true,
        }
    }

    fn has_exited(&mut self) -> bool {
        let mut info = std::mem::MaybeUninit::<nix::libc::siginfo_t>::zeroed();
        // SAFETY: info points to initialized, correctly sized writable storage;
        // P_PID selects only this owned child. WNOWAIT never reaps the leader.
        let result = unsafe {
            nix::libc::waitid(
                nix::libc::P_PID,
                self.child.id(),
                info.as_mut_ptr(),
                nix::libc::WEXITED | nix::libc::WNOHANG | nix::libc::WNOWAIT,
            )
        };
        if result != 0 {
            let error = std::io::Error::last_os_error();
            if error.kind() == std::io::ErrorKind::Interrupted {
                return false;
            }
            // Unexpected outside reaping loses our authority to signal this
            // numeric identity. Fail the test without claiming group cleanup.
            if error.raw_os_error() == Some(nix::libc::ECHILD) {
                self.owns_group = false;
            }
            panic!("nonreaping child observation failed");
        }
        // SAFETY: zero initialization covers the no-event WNOHANG case; a
        // successful waitid supplies si_pid when an exit event is available.
        unsafe { info.assume_init().si_pid() != 0 }
    }

    fn cleanup(&mut self) -> std::io::Result<ExitStatus> {
        assert!(self.owns_group, "child group ownership was lost");
        let _ = nix::sys::signal::killpg(
            nix::unistd::Pid::from_raw(self.child.id() as i32),
            nix::sys::signal::Signal::SIGKILL,
        );
        let _ = self.child.kill();
        // Never signal this PID/PGID again after the only reaping operation.
        self.owns_group = false;
        self.child.wait()
    }

    fn wait_bounded(&mut self, timeout: Duration) -> ExitStatus {
        let deadline = Instant::now() + timeout;
        while !self.has_exited() {
            assert!(Instant::now() < deadline, "mutation CLI exit timed out");
            std::thread::sleep(Duration::from_millis(10));
        }
        self.cleanup().unwrap()
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
impl Drop for MutationChild {
    fn drop(&mut self) {
        if self.owns_group {
            let _ = self.cleanup();
        }
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn bounded_output(path: &Path) -> Vec<u8> {
    let mut bytes = Vec::new();
    fs::File::open(path)
        .unwrap()
        .take(64 * 1024 + 1)
        .read_to_end(&mut bytes)
        .unwrap();
    assert!(bytes.len() <= 64 * 1024, "unexpectedly large CLI output");
    bytes
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn source_bytes_changed_after_admission_are_reported_as_source_changed() {
    let mut fixture = Fixture::new();
    let history = fixture.before().join("history.db");
    let original_history_hash = hash(&fs::read(&history).unwrap());
    fs::set_permissions(&history, fs::Permissions::from_mode(0o600)).unwrap();
    let mut writer = OpenOptions::new().write(true).open(history).unwrap();
    let queue = fixture.before().join("delivery-queue.db");
    fs::set_permissions(&queue, fs::Permissions::from_mode(0o600)).unwrap();
    // Bounded padding gives an observation window, not a deterministic
    // production barrier: early completion or observation timeout fails the
    // test. Mutate the first file only after it has been copied:
    // both copied hashes pass, so the post-copy source revalidation must refuse.
    OpenOptions::new()
        .write(true)
        .open(queue)
        .unwrap()
        .set_len(64 * 1024 * 1024)
        .unwrap();
    fixture.seal();
    let stdout_path = fixture.root.path().join("mutation.stdout");
    let stderr_path = fixture.root.path().join("mutation.stderr");
    let output_file = |path: &Path| {
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)
            .unwrap()
    };
    let mut command = fixture.command("inspect-copy", "changed", &fixture.seal);
    command.stdout(output_file(&stdout_path));
    command.stderr(output_file(&stderr_path));
    let mut child = MutationChild::spawn(command);
    let deadline = Instant::now() + Duration::from_secs(30);
    while !fixture
        .root
        .path()
        .join("changed/delivery-queue.db")
        .exists()
    {
        assert!(!child.has_exited(), "CLI finished before mutation");
        assert!(Instant::now() < deadline, "CLI never began copying");
        std::thread::yield_now();
    }
    writer.seek(SeekFrom::Start(0)).unwrap();
    writer.write_all(b"changed").unwrap();
    writer.sync_all().unwrap();
    drop(writer);
    let status = child.wait_bounded(Duration::from_secs(30));
    // Cleanup precedes reading output, including any surviving group member.
    drop(child);
    let output = Output {
        status,
        stdout: bounded_output(&stdout_path),
        stderr: bounded_output(&stderr_path),
    };
    assert!(!output.status.success());
    assert_eq!(receipt(&output)["refusal"], "source_changed");
    assert_eq!(
        hash(&fs::read(fixture.root.path().join("changed/history.db")).unwrap()),
        original_history_hash
    );
    let persisted: Value = serde_json::from_slice(
        &fs::read(fixture.root.path().join("changed/offline-qa.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(persisted["phase"], "failed");
    assert_eq!(persisted["refusal"], "source_changed");
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[path = "storage_cli/snapshot.rs"]
mod snapshot;
