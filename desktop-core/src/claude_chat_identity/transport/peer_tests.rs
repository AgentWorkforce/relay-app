use super::*;
use agent_relay_node::relay::process::{FakeProcess, FakeProcesses};
use std::collections::HashSet;
use std::sync::Mutex;

const UID: u32 = 501;
const HELPER: i32 = 300;
const LAUNCHER: i32 = 200;
const RUNTIME: i32 = 100;

struct Files {
    _root: tempfile::TempDir,
    helper: PathBuf,
    copy: PathBuf,
    claude: PathBuf,
    disclaimer: PathBuf,
    other_claude: PathBuf,
    windows_claude: PathBuf,
}

fn files() -> Files {
    let root = tempfile::tempdir().unwrap();
    let make = |relative: &str| {
        let path = root.path().join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, relative).unwrap();
        path
    };
    let helper = make("Agent Relay.app/Contents/MacOS/Agent Relay Helper");
    let copy = root.path().join("Copy Helper");
    std::fs::copy(&helper, &copy).unwrap();
    Files {
        helper,
        copy,
        claude: make("Claude.app/Contents/MacOS/Claude"),
        disclaimer: make("Claude.app/Contents/Helpers/disclaimer"),
        other_claude: make("Other/Claude.app/Contents/MacOS/Claude"),
        windows_claude: make("AnthropicClaude/app-1.0.0/claude.exe"),
        _root: root,
    }
}

/// File signatures by exact path, like the system proof by signed file, and
/// live running-code signatures by pid, like `SecCode` by pid.
#[derive(Default)]
struct Signed {
    desktop: Mutex<HashSet<PathBuf>>,
    launcher: Mutex<HashSet<PathBuf>>,
    desktop_live: Mutex<HashSet<i32>>,
    launcher_live: Mutex<HashSet<i32>>,
    replace_file_on_desktop_live: Mutex<Option<(PathBuf, PathBuf)>>,
}
impl Signatures for Signed {
    fn claude_desktop(&self, executable: &Path) -> bool {
        self.desktop.lock().unwrap().contains(executable)
    }
    fn claude_launcher(&self, executable: &Path) -> bool {
        self.launcher.lock().unwrap().contains(executable)
    }
    fn claude_desktop_live(&self, pid: i32) -> bool {
        if let Some((from, to)) = self.replace_file_on_desktop_live.lock().unwrap().take() {
            std::fs::rename(from, to).unwrap();
        }
        self.desktop_live.lock().unwrap().contains(&pid)
    }
    fn claude_launcher_live(&self, pid: i32) -> bool {
        self.launcher_live.lock().unwrap().contains(&pid)
    }
}

fn args() -> Vec<String> {
    arguments("https://relay.example", "workspace", "account", false)
}

fn process(parent: i32, start: u64, exe: &Path, argv: Vec<String>) -> FakeProcess {
    FakeProcess {
        parent,
        uid: UID,
        start,
        executable: Some(exe.to_path_buf()),
        arguments: argv,
        ..FakeProcess::default()
    }
}

fn helper_argv(f: &Files) -> Vec<String> {
    let mut argv = vec![f.helper.to_string_lossy().into_owned()];
    argv.extend(args());
    argv
}

/// The observed macOS chain: Claude → disclaimer → helper.
fn macos_chain(f: &Files) -> (FakeProcesses, Signed) {
    let table = FakeProcesses::default();
    table.insert(
        RUNTIME,
        process(1, 10, &f.claude, vec![f.claude.to_string_lossy().into()]),
    );
    let mut launched = vec![
        f.disclaimer.to_string_lossy().into_owned(),
        "--pgroup".into(),
        "--".into(),
    ];
    launched.extend(helper_argv(f));
    table.insert(LAUNCHER, process(RUNTIME, 20, &f.disclaimer, launched));
    table.insert(HELPER, process(LAUNCHER, 30, &f.helper, helper_argv(f)));
    table
        .trusted_relay_helpers
        .lock()
        .unwrap()
        .insert(f.helper.clone());
    let signed = Signed::default();
    signed.desktop.lock().unwrap().insert(f.claude.clone());
    signed.launcher.lock().unwrap().insert(f.disclaimer.clone());
    signed.desktop_live.lock().unwrap().insert(RUNTIME);
    signed.launcher_live.lock().unwrap().insert(LAUNCHER);
    (table, signed)
}

fn expected(f: &Files) -> Expected {
    Expected {
        helper: f.helper.clone(),
        arguments: args(),
    }
}

fn check(table: &FakeProcesses, signed: &Signed, f: &Files) -> Result<Verified, Refusal> {
    verify_chain(table, signed, &expected(f), HELPER, UID, false)
}

#[test]
fn the_observed_claude_desktop_chain_verifies_with_its_incarnation() {
    let f = files();
    let (table, signed) = macos_chain(&f);
    let verified = check(&table, &signed, &f).unwrap();
    assert_eq!(verified.runtime.pid, RUNTIME);
    assert_eq!(verified.launcher.map(|l| l.pid), Some(LAUNCHER));
    let incarnation = verified.incarnation();
    assert_eq!(incarnation.helper, (HELPER, 30));
    assert!(verified.still_live(&table));
    // A restarted helper reusing the pid is a different incarnation.
    let mut again = table.process_record(HELPER).unwrap();
    again.start = 31;
    table.insert(HELPER, again);
    assert!(!verified.still_live(&table));
    assert_ne!(
        check(&table, &signed, &f).unwrap().incarnation(),
        incarnation
    );
}

#[test]
fn claude_desktop_as_the_direct_parent_also_verifies() {
    let f = files();
    let (table, signed) = macos_chain(&f);
    let mut helper = table.process_record(HELPER).unwrap();
    helper.parent = RUNTIME;
    table.insert(HELPER, helper);
    let verified = check(&table, &signed, &f).unwrap();
    assert_eq!(verified.launcher, None);
}

#[test]
fn a_copied_helper_or_one_failing_the_helper_signature_is_refused() {
    let f = files();
    let (table, signed) = macos_chain(&f);
    let mut copy = table.process_record(HELPER).unwrap();
    copy.executable = Some(f.copy.clone());
    table.insert(HELPER, copy);
    table
        .trusted_relay_helpers
        .lock()
        .unwrap()
        .insert(f.copy.clone());
    assert_eq!(check(&table, &signed, &f), Err(Refusal::PeerUnavailable));

    let (table, signed) = macos_chain(&f);
    table.trusted_relay_helpers.lock().unwrap().clear();
    assert_eq!(check(&table, &signed, &f), Err(Refusal::PeerUnavailable));
}

#[test]
fn changed_or_extra_helper_arguments_and_other_users_are_refused() {
    let f = files();
    for change in 0..4 {
        let (table, signed) = macos_chain(&f);
        let mut helper = table.process_record(HELPER).unwrap();
        match change {
            0 => helper.arguments.push("--token".into()),
            1 => helper.arguments[3] = "https://other.example".into(),
            2 => helper.arguments.truncate(2),
            _ => helper.uid = UID + 1,
        }
        table.insert(HELPER, helper);
        assert_eq!(
            check(&table, &signed, &f),
            Err(Refusal::PeerUnavailable),
            "{change}"
        );
    }
}

#[test]
fn a_trusted_file_does_not_vouch_for_a_live_process_failing_its_signature() {
    let f = files();
    // The on-disk Claude app is trusted, but the running runtime's code is
    // not valid for the Claude Desktop requirement (replaced or modified).
    let (table, signed) = macos_chain(&f);
    signed.desktop_live.lock().unwrap().clear();
    assert!(signed.claude_desktop(&f.claude));
    assert_eq!(check(&table, &signed, &f), Err(Refusal::RuntimeUnverified));
    // The same for the disclaimer launcher.
    let (table, signed) = macos_chain(&f);
    signed.launcher_live.lock().unwrap().clear();
    assert!(signed.claude_launcher(&f.disclaimer));
    assert_eq!(check(&table, &signed, &f), Err(Refusal::RuntimeUnverified));
    // A live proof for a different pid (for example a sibling Claude
    // process) never stands in for the runtime in the chain.
    let (table, signed) = macos_chain(&f);
    *signed.desktop_live.lock().unwrap() = HashSet::from([RUNTIME + 1]);
    assert_eq!(check(&table, &signed, &f), Err(Refusal::RuntimeUnverified));
    // The live checks do not replace the file checks either.
    let (table, signed) = macos_chain(&f);
    signed.desktop.lock().unwrap().clear();
    assert_eq!(check(&table, &signed, &f), Err(Refusal::RuntimeUnverified));
}

#[cfg(target_os = "macos")]
#[test]
fn the_system_live_signature_refuses_processes_that_are_not_claude_desktop() {
    // This test process exists and runs, but is not Anthropic-signed code.
    let own = std::process::id() as i32;
    assert!(!SystemSignatures.claude_desktop_live(own));
    assert!(!SystemSignatures.claude_launcher_live(own));
    // No such process, and pids the kernel owns.
    for pid in [0, 1, -1, i32::MAX] {
        assert!(!SystemSignatures.claude_desktop_live(pid), "{pid}");
    }
}

#[test]
fn an_unsigned_or_foreign_bundle_runtime_or_launcher_is_refused() {
    let f = files();
    // Same names, unsigned runtime.
    let (table, signed) = macos_chain(&f);
    signed.desktop.lock().unwrap().clear();
    assert_eq!(check(&table, &signed, &f), Err(Refusal::RuntimeUnverified));
    // Unsigned launcher.
    let (table, signed) = macos_chain(&f);
    signed.launcher.lock().unwrap().clear();
    assert_eq!(check(&table, &signed, &f), Err(Refusal::RuntimeUnverified));
    // A signed Claude from another bundle above this bundle's disclaimer.
    let (table, signed) = macos_chain(&f);
    let mut runtime = table.process_record(RUNTIME).unwrap();
    runtime.executable = Some(f.other_claude.clone());
    table.insert(RUNTIME, runtime);
    signed
        .desktop
        .lock()
        .unwrap()
        .insert(f.other_claude.clone());
    assert_eq!(check(&table, &signed, &f), Err(Refusal::RuntimeUnverified));
}

#[test]
fn a_launcher_running_anything_but_this_exact_helper_is_refused() {
    let f = files();
    for change in 0..3 {
        let (table, signed) = macos_chain(&f);
        let mut launcher = table.process_record(LAUNCHER).unwrap();
        match change {
            0 => launcher.arguments[1] = "--other".into(),
            1 => launcher.arguments[3] = f.copy.to_string_lossy().into(),
            _ => launcher.arguments.push("--dev".into()),
        }
        table.insert(LAUNCHER, launcher);
        assert_eq!(
            check(&table, &signed, &f),
            Err(Refusal::RuntimeUnverified),
            "{change}"
        );
    }
}

#[test]
fn an_arbitrary_same_user_parent_is_refused() {
    let f = files();
    let (table, signed) = macos_chain(&f);
    let shell = PathBuf::from("/bin/zsh");
    table.insert(LAUNCHER, process(RUNTIME, 20, &shell, vec!["zsh".into()]));
    assert_eq!(check(&table, &signed, &f), Err(Refusal::RuntimeUnverified));
    // Launchd (pid 1) is never a runtime.
    let (table, signed) = macos_chain(&f);
    let mut helper = table.process_record(HELPER).unwrap();
    helper.parent = 1;
    table.insert(HELPER, helper);
    assert_eq!(check(&table, &signed, &f), Err(Refusal::RuntimeUnverified));
}

#[test]
fn an_executable_change_during_verification_refuses_as_changed() {
    let f = files();
    let (table, signed) = macos_chain(&f);
    // The kernel reports the helper's image, then something else on re-read.
    table
        .executable_sequence
        .lock()
        .unwrap()
        .insert(HELPER, vec![f.helper.clone(), f.copy.clone()]);
    assert_eq!(check(&table, &signed, &f), Err(Refusal::PeerChanged));
}

fn helper_alias(f: &Files, table: &FakeProcesses) -> PathBuf {
    let alias = f.helper.with_file_name("Agent Relay Helper (Sessions)");
    std::fs::hard_link(&f.helper, &alias).unwrap();
    table
        .executable_sequence
        .lock()
        .unwrap()
        .insert(HELPER, vec![f.helper.clone(), alias.clone()]);
    alias
}

#[test]
fn helper_hardlink_change_during_verification_keeps_same_file_identity() {
    let f = files();
    let (table, signed) = macos_chain(&f);
    helper_alias(&f, &table);
    let verified = check(&table, &signed, &f).unwrap();
    assert_eq!(verified.incarnation().helper, (HELPER, 30));
    assert!(verified.still_live(&table));
}

#[test]
fn a_helper_hardlink_does_not_bypass_trust_arguments_or_runtime_signatures() {
    for change in ["helper trust", "helper arguments", "runtime signature"] {
        let f = files();
        let (table, signed) = macos_chain(&f);
        helper_alias(&f, &table);
        match change {
            "helper trust" => table.trusted_relay_helpers.lock().unwrap().clear(),
            "helper arguments" => {
                let mut helper = table.process_record(HELPER).unwrap();
                helper.arguments.push("--untrusted".into());
                table.insert(HELPER, helper);
            }
            _ => signed.desktop_live.lock().unwrap().clear(),
        }
        let expected = if change == "runtime signature" {
            Refusal::RuntimeUnverified
        } else {
            Refusal::PeerUnavailable
        };
        assert_eq!(check(&table, &signed, &f), Err(expected), "{change}");
    }
}

#[test]
fn runtime_hardlink_change_during_verification_still_refuses() {
    let f = files();
    let (table, signed) = macos_chain(&f);
    let alias = f.claude.with_file_name("Claude hardlink");
    std::fs::hard_link(&f.claude, &alias).unwrap();
    table
        .executable_sequence
        .lock()
        .unwrap()
        .insert(RUNTIME, vec![f.claude.clone(), alias]);
    assert_eq!(check(&table, &signed, &f), Err(Refusal::PeerChanged));
}

#[cfg(unix)]
#[test]
fn replacing_the_installed_helper_path_during_verification_refuses() {
    let f = files();
    let (table, signed) = macos_chain(&f);
    *signed.replace_file_on_desktop_live.lock().unwrap() = Some((f.copy.clone(), f.helper.clone()));
    assert_eq!(check(&table, &signed, &f), Err(Refusal::PeerChanged));
}

#[cfg(unix)]
#[test]
fn an_old_helper_hardlink_cannot_hide_replacement_of_the_installed_path() {
    let f = files();
    let (table, signed) = macos_chain(&f);
    helper_alias(&f, &table);
    *signed.replace_file_on_desktop_live.lock().unwrap() = Some((f.copy.clone(), f.helper.clone()));
    assert_eq!(check(&table, &signed, &f), Err(Refusal::PeerChanged));
}

#[test]
fn windows_layout_needs_a_signed_claude_exe_direct_parent_and_no_launcher() {
    let f = files();
    let table = FakeProcesses::default();
    table.insert(
        RUNTIME,
        process(1, 10, &f.windows_claude, vec!["claude.exe".into()]),
    );
    table.insert(HELPER, process(RUNTIME, 30, &f.helper, helper_argv(&f)));
    table
        .trusted_relay_helpers
        .lock()
        .unwrap()
        .insert(f.helper.clone());
    let signed = Signed::default();
    assert_eq!(
        verify_chain(&table, &signed, &expected(&f), HELPER, UID, true),
        Err(Refusal::RuntimeUnverified)
    );
    signed
        .desktop
        .lock()
        .unwrap()
        .insert(f.windows_claude.clone());
    signed.desktop_live.lock().unwrap().insert(RUNTIME);
    assert!(verify_chain(&table, &signed, &expected(&f), HELPER, UID, true).is_ok());
    // A macOS disclaimer layout is never accepted on Windows.
    let (table, signed) = macos_chain(&f);
    assert_eq!(
        verify_chain(&table, &signed, &expected(&f), HELPER, UID, true),
        Err(Refusal::RuntimeUnverified)
    );
}

#[test]
fn other_platforms_report_the_native_transport_unavailable() {
    let f = files();
    let (table, signed) = macos_chain(&f);
    let result = verify(&table, &signed, &expected(&f), HELPER, UID);
    if cfg!(target_os = "macos") {
        assert!(result.is_ok());
    } else if cfg!(windows) {
        // The macOS launcher layout is never a Windows chain.
        assert_eq!(result, Err(Refusal::RuntimeUnverified));
    } else {
        assert_eq!(result, Err(Refusal::PlatformUnavailable));
    }
}

#[test]
fn refusal_classes_are_static() {
    for refusal in [
        Refusal::PlatformUnavailable,
        Refusal::PeerUnavailable,
        Refusal::RuntimeUnverified,
        Refusal::PeerChanged,
    ] {
        assert!(refusal.class().starts_with("native_"));
    }
}
