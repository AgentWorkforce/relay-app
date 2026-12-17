//! Reuse the public native validator; a shared runtime is not a chat identity.
use super::{control, intent::Peer};
use crate::mcp_settings::{Binding, Installer};
use agent_relay_node::relay::{
    copilot::proof,
    process::{ProcessInfo, ProcessTable, SystemProcesses},
};
use std::path::{Path, PathBuf};

/// macOS can report either bundled helper hardlink as the live executable.
/// Copies with the same bytes or basename are still different executables.
fn same_helper(actual: &Path, expected: &Path) -> bool {
    same_file::is_same_file(actual, expected).unwrap_or(false)
}

pub(crate) trait Verifier: Send + Sync {
    fn runtime(
        &self,
        installer: &Installer,
        binding: &Binding,
        pid: i32,
        uid: u32,
    ) -> Result<ProcessInfo, &'static str>;
    fn held(
        &self,
        installer: &Installer,
        runtime: ProcessInfo,
        sid: &str,
    ) -> Result<Peer, &'static str>;
    fn hook(
        &self,
        installer: &Installer,
        pid: i32,
        uid: u32,
        sid: &str,
    ) -> Result<Peer, &'static str>;
}

pub(super) struct Kernel;
impl Verifier for Kernel {
    fn runtime(
        &self,
        i: &Installer,
        b: &Binding,
        p: i32,
        u: u32,
    ) -> Result<ProcessInfo, &'static str> {
        runtime(i, b, p, u)
    }
    fn held(&self, i: &Installer, r: ProcessInfo, s: &str) -> Result<Peer, &'static str> {
        held(i, r, s)
    }
    fn hook(&self, i: &Installer, p: i32, u: u32, s: &str) -> Result<Peer, &'static str> {
        hook(i, p, u, s)
    }
}

pub(crate) fn arguments(binding: &Binding, development: bool) -> Vec<String> {
    let mut args = vec![
        "copilot-mcp".into(),
        "--site".into(),
        binding.site_url.clone(),
        "--workspace".into(),
        binding.workspace_id.clone(),
        "--account".into(),
        binding.account_id.clone(),
    ];
    if development {
        args.push("--dev".into());
    }
    args
}

/// The class of a caller that was started as an Agent Relay helper
/// (`subcommand` is its first argument) but is not the installed helper file
/// or not run with its exact arguments: most likely a helper still running
/// from before an update. It is refused like any other mismatch; only the
/// chat is told to restart its MCP server.
pub(crate) const HELPER_OUTDATED: &str = "native_helper_outdated";

/// [`HELPER_OUTDATED`] when process `pid` was started as `subcommand`, else
/// `other`. Arguments are forgeable, so this only chooses what a refusal
/// says; it never admits a caller.
pub(crate) fn mismatch(
    table: &dyn ProcessTable,
    pid: i32,
    subcommand: &str,
    other: &'static str,
) -> &'static str {
    if table.arguments(pid).get(1).map(String::as_str) == Some(subcommand) {
        HELPER_OUTDATED
    } else {
        other
    }
}

/// Process `pid`, run by `uid` as the trusted helper file `expected` with
/// exactly `args`.
fn helper(
    table: &dyn ProcessTable,
    pid: i32,
    uid: u32,
    expected: &Path,
    args: &[String],
) -> Result<ProcessInfo, &'static str> {
    let caller = table
        .process(pid)
        .filter(|p| p.uid == uid)
        .ok_or("native_peer_unavailable")?;
    let executable = table
        .executable(pid)
        .filter(|actual| same_helper(actual, expected));
    let Some(executable) = executable.filter(|_| table.arguments(pid).get(1..) == Some(args))
    else {
        return Err(mismatch(
            table,
            pid,
            "copilot-mcp",
            "native_peer_unavailable",
        ));
    };
    if !table.is_trusted_relay_helper(pid, &executable) {
        return Err("native_peer_unavailable");
    }
    Ok(caller)
}

pub(super) fn runtime(
    installer: &Installer,
    binding: &Binding,
    pid: i32,
    uid: u32,
) -> Result<ProcessInfo, &'static str> {
    if !proof::SUPPORTED {
        return Err("native_platform_unavailable");
    }
    let table = SystemProcesses::default();
    let expected =
        std::fs::canonicalize(installer.copilot_helper()).map_err(|_| "native_peer_unavailable")?;
    let caller = helper(
        &table,
        pid,
        uid,
        &expected,
        &arguments(binding, installer.copilot_development()),
    )?;
    let runtime = proof::runtime(&table, caller.parent, uid).ok_or("native_peer_unavailable")?;
    if table.process(pid) != Some(caller) {
        return Err("native_peer_changed");
    }
    Ok(runtime)
}

#[cfg(test)]
mod helper_tests {
    use super::*;

    #[test]
    fn bundled_hardlink_names_match_but_copied_or_replaced_helpers_do_not() {
        let root = tempfile::tempdir().unwrap();
        let helper = root.path().join("Agent Relay Helper");
        let sessions = root.path().join("Agent Relay Helper (Sessions)");
        let copy = root.path().join("Copy");
        std::fs::write(&helper, "synthetic helper").unwrap();
        std::fs::hard_link(&helper, &sessions).unwrap();
        std::fs::copy(&helper, &copy).unwrap();
        assert!(same_helper(&sessions, &helper));
        assert!(same_helper(&helper, &sessions));
        assert!(!same_helper(&copy, &helper));
        std::fs::remove_file(&helper).unwrap();
        assert!(!same_helper(&sessions, &helper));
        std::fs::write(&helper, "synthetic helper").unwrap();
        assert!(!same_helper(&sessions, &helper));
    }

    #[test]
    fn a_replaced_or_removed_helper_is_outdated_and_any_other_caller_unavailable() {
        use agent_relay_node::relay::process::{FakeProcess, FakeProcesses};
        let root = tempfile::tempdir().unwrap();
        let installed = root.path().join("agent-relay-probe");
        std::fs::write(&installed, "synthetic helper").unwrap();
        let binding = Binding {
            site_url: "https://agentrelay.com".into(),
            workspace_id: "w".into(),
            account_id: "a".into(),
        };
        let expected = arguments(&binding, false);
        let uid = agent_relay_node::relay::peer::current_uid();
        let table = FakeProcesses::default();
        let process = |executable: Option<PathBuf>, args: &[String]| FakeProcess {
            parent: 1,
            uid,
            start: 7,
            executable,
            arguments: std::iter::once("agent-relay-probe".to_string())
                .chain(args.iter().cloned())
                .collect(),
            ..Default::default()
        };
        let check = |pid| helper(&table, pid, uid, &installed, &expected);
        let trust = |path: &Path| {
            let mut trusted = table.trusted_relay_helpers.lock().unwrap();
            trusted.insert(path.to_path_buf());
        };
        trust(&installed);
        table.insert(1, process(Some(installed.clone()), &expected));
        assert!(check(1).is_ok());
        // A helper still running from before an update: its file was
        // replaced or removed, or the update changed its arguments.
        let previous = root.path().join("previous");
        std::fs::write(&previous, "synthetic helper").unwrap();
        trust(&previous);
        table.insert(2, process(Some(previous.clone()), &expected));
        table.insert(3, process(None, &expected));
        let dev = arguments(&binding, true);
        table.insert(4, process(Some(installed.clone()), &dev));
        for pid in [2, 3, 4] {
            assert_eq!(check(pid), Err(HELPER_OUTDATED), "{pid}");
        }
        std::fs::remove_file(&previous).unwrap();
        assert_eq!(check(2), Err(HELPER_OUTDATED));
        // A site profile build expects `--socket <path>` after the binding
        // (acbcfcb3, on the hotfix line); a helper started by a build from
        // before it has none, and one with an old socket path differs too.
        let with_socket = |socket: &str| {
            let mut args = expected.clone();
            args.extend(["--socket".to_string(), socket.to_string()]);
            args
        };
        let profile = with_socket("/profile/relay.sock");
        let socketless = |pid| helper(&table, pid, uid, &installed, &profile);
        assert_eq!(socketless(1), Err(HELPER_OUTDATED));
        table.insert(9, process(Some(installed.clone()), &profile));
        assert!(socketless(9).is_ok());
        table.insert(
            10,
            process(Some(installed.clone()), &with_socket("/old.sock")),
        );
        assert_eq!(socketless(10), Err(HELPER_OUTDATED));
        assert_eq!(check(9), Err(HELPER_OUTDATED));
        // Any other caller, including the installed file run for something
        // else, an untrusted executable, or another user's process.
        table.insert(5, process(Some(installed.clone()), &expected[1..]));
        table.insert(6, process(Some(PathBuf::from("/bin/sh")), &[]));
        let mut foreign = process(Some(installed.clone()), &expected);
        foreign.uid = uid + 1;
        table.insert(7, foreign);
        for pid in [5, 6, 7, 8] {
            assert_eq!(check(pid), Err("native_peer_unavailable"), "{pid}");
        }
        let untrusted = FakeProcesses::default();
        untrusted.insert(1, process(Some(installed.clone()), &expected));
        assert_eq!(
            helper(&untrusted, 1, uid, &installed, &expected),
            Err("native_peer_unavailable")
        );
    }
}

pub(super) fn held(
    installer: &Installer,
    runtime: ProcessInfo,
    sid: &str,
) -> Result<Peer, &'static str> {
    let table = SystemProcesses::default();
    let config = installer.copilot_native_config();
    if !proof::held(&config, &table, runtime.pid, runtime.uid)
        .iter()
        .any(|id| id == sid)
        || table.process(runtime.pid) != Some(runtime)
    {
        return Err("native_chat_unavailable");
    }
    let hold = config
        .sessions()
        .join(sid)
        .join(format!("inuse.{}.hold", runtime.pid));
    let stamp = std::fs::metadata(hold)
        .ok()
        .and_then(|m| control::identity(&m))
        .ok_or("native_chat_unavailable")?;
    if table.process(runtime.pid) != Some(runtime) {
        return Err("native_peer_changed");
    }
    Ok(Peer {
        runtime,
        hold: stamp,
    })
}

pub(super) fn hook(
    installer: &Installer,
    pid: i32,
    uid: u32,
    sid: &str,
) -> Result<Peer, &'static str> {
    // The caller already passed SessionDirectory::copilot_hook, which verifies
    // the managed command, signature and direct ancestry. Snapshot that same
    // incarnation for later redemption; do not infer SID from this parent.
    let table = SystemProcesses::default();
    let hook = table
        .process(pid)
        .filter(|p| p.uid == uid)
        .ok_or("native_peer_unavailable")?;
    // Windows launches managed hooks through PowerShell; the public proof
    // verifies that shell and resolves the runtime which started it.
    let launcher = proof::hook_launcher(&table, &hook).ok_or("native_peer_unavailable")?;
    let runtime = proof::runtime(&table, launcher, uid).ok_or("native_peer_unavailable")?;
    let peer = held(installer, runtime, sid)?;
    if table.process(pid) != Some(hook) {
        return Err("native_peer_changed");
    }
    Ok(peer)
}

pub(super) fn journal(installer: &Installer, sid: &str) -> PathBuf {
    installer
        .copilot_native_config()
        .sessions()
        .join(sid)
        .join("events.jsonl")
}
