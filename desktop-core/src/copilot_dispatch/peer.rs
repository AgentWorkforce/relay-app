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

/// The helper's arguments after the executable, as Copilot's
/// `mcp-config.json` names them and Core expects to find them on the calling
/// process: the binding, a site profile build's session socket, and `--dev`
/// for the development build. A socket path that is not valid UTF-8 cannot
/// be written to Copilot's JSON configuration as itself, so it is refused
/// rather than written in a lossy spelling that names a different path.
pub(crate) fn arguments(
    binding: &Binding,
    development: bool,
    socket: Option<&Path>,
) -> Result<Vec<String>, &'static str> {
    let mut args = vec![
        "copilot-mcp".into(),
        "--site".into(),
        binding.site_url.clone(),
        "--workspace".into(),
        binding.workspace_id.clone(),
        "--account".into(),
        binding.account_id.clone(),
    ];
    if let Some(socket) = socket {
        args.push("--socket".into());
        args.push(socket.to_str().ok_or(SOCKET_NOT_UTF8)?.to_owned());
    }
    if development {
        args.push("--dev".into());
    }
    Ok(args)
}

/// Why a build whose session socket path is not valid UTF-8 cannot configure
/// Copilot's helper.
pub(crate) const SOCKET_NOT_UTF8: &str = "This Agent Relay profile's session socket path is not valid UTF-8, so Copilot's helper cannot name it. Move the profile to a UTF-8 path and try again.";

/// Every reason tag [`runtime`] can log. Tags are fixed at compile time.
#[cfg(test)]
const REFUSAL_TAGS: [&str; 11] = [
    "platform_unsupported",
    "caller_unreadable",
    "caller_uid_mismatch",
    "caller_exe_unreadable",
    "helper_path_unresolved",
    "helper_args_unconfigurable",
    "helper_not_bundled",
    "helper_untrusted",
    "helper_args_mismatch",
    "parent_proof_rejected",
    "caller_changed",
];

/// Records which runtime check refused a native peer. Only a fixed,
/// compile-time reason tag is logged, never a value derived from runtime
/// data. The client still receives only the bare error code. The tag goes to
/// stderr and to the core's persistent `core.log`.
fn refuse(reason: &'static str, error: &'static str) -> &'static str {
    agent_relay_node::relay::diagnostics::write(format_args!(
        "[copilot-dispatch] native peer refused: {reason}"
    ));
    error
}

pub(super) fn runtime(
    installer: &Installer,
    binding: &Binding,
    pid: i32,
    uid: u32,
) -> Result<ProcessInfo, &'static str> {
    const UNAVAILABLE: &str = "native_peer_unavailable";
    if !proof::SUPPORTED {
        return Err(refuse("platform_unsupported", "native_platform_unavailable"));
    }
    let table = SystemProcesses::default();
    let Some(caller) = table.process(pid) else {
        return Err(refuse("caller_unreadable", UNAVAILABLE));
    };
    if caller.uid != uid {
        return Err(refuse("caller_uid_mismatch", UNAVAILABLE));
    }
    let executable = table
        .executable(pid)
        .ok_or_else(|| refuse("caller_exe_unreadable", UNAVAILABLE))?;
    let expected = std::fs::canonicalize(installer.copilot_helper())
        .map_err(|_| refuse("helper_path_unresolved", UNAVAILABLE))?;
    let actual_args = table.arguments(pid);
    let expected_args = arguments(
        binding,
        installer.copilot_development(),
        installer.copilot_session_socket().as_deref(),
    )
    .map_err(|_| refuse("helper_args_unconfigurable", UNAVAILABLE))?;
    if !same_helper(&executable, &expected) {
        return Err(refuse("helper_not_bundled", UNAVAILABLE));
    }
    if !table.is_trusted_relay_helper(pid, &executable) {
        return Err(refuse("helper_untrusted", UNAVAILABLE));
    }
    if actual_args.get(1..) != Some(expected_args.as_slice()) {
        return Err(refuse("helper_args_mismatch", UNAVAILABLE));
    }
    let runtime = proof::runtime(&table, caller.parent, uid)
        .ok_or_else(|| refuse("parent_proof_rejected", UNAVAILABLE))?;
    if table.process(pid) != Some(caller) {
        return Err(refuse("caller_changed", "native_peer_changed"));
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
    fn refuse_returns_the_error_unchanged() {
        for error in [
            "native_platform_unavailable",
            "native_peer_unavailable",
            "native_peer_changed",
        ] {
            assert_eq!(refuse("test_tag", error), error);
        }
    }

    #[test]
    fn refusal_tags_are_fixed_lowercase_words() {
        for tag in REFUSAL_TAGS {
            assert!(
                !tag.is_empty() && tag.bytes().all(|b| b.is_ascii_lowercase() || b == b'_'),
                "{tag} is not ^[a-z_]+$"
            );
        }
        let source = include_str!("peer.rs");
        let body = &source[source.find("pub(super) fn runtime(").unwrap()..];
        let body = &body[..body.find("#[cfg(test)]").unwrap()];
        for tag in REFUSAL_TAGS {
            assert_eq!(body.matches(&format!("refuse(\"{tag}\",")).count(), 1, "{tag}");
        }
        assert_eq!(body.matches("refuse(").count(), REFUSAL_TAGS.len());
    }

    /// A socket path that is not UTF-8 is refused, never written lossily.
    #[cfg(unix)]
    #[test]
    fn a_non_utf8_socket_is_refused_rather_than_mangled() {
        use std::os::unix::ffi::OsStrExt;
        let binding = Binding {
            site_url: "https://agentrelay.example".into(),
            workspace_id: "w".into(),
            account_id: "a".into(),
        };
        let socket = Path::new(std::ffi::OsStr::from_bytes(b"/tmp/p\xff/relay.sock"));
        assert!(socket.to_str().is_none());
        assert_eq!(
            arguments(&binding, false, Some(socket)),
            Err(SOCKET_NOT_UTF8)
        );
        assert_eq!(
            arguments(&binding, true, Some(socket)),
            Err(SOCKET_NOT_UTF8)
        );
        let utf8 = Path::new("/tmp/p\u{e9}/relay.sock");
        let args = arguments(&binding, false, Some(utf8)).unwrap();
        assert_eq!(args[7..], ["--socket", "/tmp/p\u{e9}/relay.sock"]);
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
