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

/// Records which runtime check refused a native peer, as a stable reason tag
/// and a detail that never carries argument values, tokens, account or
/// workspace ids, socket paths or environment. The client still receives
/// only the bare error code.
fn refuse(reason: &'static str, detail: &str, error: &'static str) -> &'static str {
    if detail.is_empty() {
        eprintln!("[copilot-dispatch] native peer refused: {reason}");
    } else {
        eprintln!("[copilot-dispatch] native peer refused: {reason} ({detail})");
    }
    error
}

/// A path reduced to its file name, for refusal logs.
fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "?".into())
}

/// The helper flags [`arguments`] writes; only these names are ever logged.
const VALUE_FLAGS: [&str; 4] = ["--site", "--workspace", "--account", "--socket"];
const DEV_FLAG: &str = "--dev";

/// Splits helper arguments (after the executable) into the subcommand, each
/// known value flag's value, whether `--dev` is present, and how many
/// arguments are neither.
fn parse_helper_args(args: &[String]) -> (Option<&str>, [Option<&str>; 4], bool, usize) {
    let mut values = [None; 4];
    let mut dev = false;
    let mut unknown = 0;
    let mut rest = args.iter().skip(1);
    while let Some(arg) = rest.next() {
        if let Some(i) = VALUE_FLAGS.iter().position(|f| f == arg) {
            match rest.next() {
                Some(v) => values[i] = Some(v.as_str()),
                None => unknown += 1,
            }
        } else if arg == DEV_FLAG {
            dev = true;
        } else {
            unknown += 1;
        }
    }
    (args.first().map(String::as_str), values, dev, unknown)
}

/// Describes how the caller's helper arguments differ from the expected
/// ones by argument name and count only, never by value.
fn args_mismatch(actual: Option<&[String]>, expected: &[String]) -> String {
    let Some(actual) = actual else {
        return "arguments unreadable".into();
    };
    let (a_sub, a_vals, a_dev, a_unknown) = parse_helper_args(actual);
    let (e_sub, e_vals, e_dev, _) = parse_helper_args(expected);
    let mut parts = vec![format!(
        "{} args, expected {}",
        actual.len(),
        expected.len()
    )];
    if a_sub != e_sub {
        parts.push("subcommand differs".into());
    }
    for (i, flag) in VALUE_FLAGS.iter().enumerate() {
        match (a_vals[i], e_vals[i]) {
            (None, Some(_)) => parts.push(format!("{flag} missing")),
            (Some(_), None) => parts.push(format!("{flag} unexpected")),
            (Some(a), Some(e)) if a != e => parts.push(format!("{flag} differs")),
            _ => {}
        }
    }
    if a_dev != e_dev {
        parts.push(format!(
            "{DEV_FLAG} {}",
            if a_dev { "unexpected" } else { "missing" }
        ));
    }
    if a_unknown > 0 {
        parts.push(format!("{a_unknown} unrecognised"));
    }
    if parts.len() == 1 {
        parts.push("order differs".into());
    }
    parts.join(", ")
}

pub(super) fn runtime(
    installer: &Installer,
    binding: &Binding,
    pid: i32,
    uid: u32,
) -> Result<ProcessInfo, &'static str> {
    const UNAVAILABLE: &str = "native_peer_unavailable";
    if !proof::SUPPORTED {
        return Err(refuse(
            "platform_unsupported",
            "",
            "native_platform_unavailable",
        ));
    }
    let table = SystemProcesses::default();
    let caller = table
        .process(pid)
        .ok_or_else(|| refuse("caller_unreadable", "", UNAVAILABLE))?;
    if caller.uid != uid {
        return Err(refuse("caller_uid_mismatch", "", UNAVAILABLE));
    }
    let executable = table
        .executable(pid)
        .ok_or_else(|| refuse("caller_exe_unreadable", "", UNAVAILABLE))?;
    let helper = installer.copilot_helper();
    let expected = std::fs::canonicalize(&helper).map_err(|e| {
        refuse(
            "helper_path_unresolved",
            &format!("{}: {:?}", file_name(&helper), e.kind()),
            UNAVAILABLE,
        )
    })?;
    let actual_args = table.arguments(pid);
    let expected_args = arguments(
        binding,
        installer.copilot_development(),
        installer.copilot_session_socket().as_deref(),
    )
    .map_err(|_| {
        refuse(
            "helper_args_unconfigurable",
            "socket not UTF-8",
            UNAVAILABLE,
        )
    })?;
    if !same_helper(&executable, &expected) {
        return Err(refuse(
            "helper_not_bundled",
            &format!(
                "caller {}, expected {}",
                file_name(&executable),
                file_name(&expected)
            ),
            UNAVAILABLE,
        ));
    }
    if !table.is_trusted_relay_helper(pid, &executable) {
        return Err(refuse(
            "helper_untrusted",
            &file_name(&executable),
            UNAVAILABLE,
        ));
    }
    let actual_tail = actual_args.get(1..);
    if actual_tail != Some(expected_args.as_slice()) {
        return Err(refuse(
            "helper_args_mismatch",
            &args_mismatch(actual_tail, &expected_args),
            UNAVAILABLE,
        ));
    }
    let runtime = proof::runtime(&table, caller.parent, uid)
        .ok_or_else(|| refuse("parent_proof_rejected", "", UNAVAILABLE))?;
    if table.process(pid) != Some(caller) {
        return Err(refuse("caller_changed", "", "native_peer_changed"));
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

    fn binding() -> Binding {
        Binding {
            site_url: "https://agentrelay.example".into(),
            workspace_id: "workspace-secret".into(),
            account_id: "account-secret".into(),
        }
    }

    /// Mismatch details name arguments and counts, never their values.
    #[test]
    fn args_mismatch_names_arguments_without_values() {
        let socket = Path::new("/private/sock/relay.sock");
        let expected = arguments(&binding(), false, Some(socket)).unwrap();
        let mut other = expected.clone();
        other[8] = "/elsewhere/relay.sock".into();
        let detail = args_mismatch(Some(&other), &expected);
        assert_eq!(detail, "9 args, expected 9, --socket differs");

        let plain = arguments(&binding(), true, None).unwrap();
        let detail = args_mismatch(Some(&plain), &expected);
        assert_eq!(
            detail,
            "8 args, expected 9, --socket missing, --dev unexpected"
        );

        let mut extra = expected.clone();
        extra[0] = "other".into();
        extra[4] = "workspace-other".into();
        extra.push("token-secret".into());
        let detail = args_mismatch(Some(&extra), &expected);
        assert_eq!(
            detail,
            "10 args, expected 9, subcommand differs, --workspace differs, 1 unrecognised"
        );

        let mut swapped = expected.clone();
        swapped.swap(1, 3);
        swapped.swap(2, 4);
        assert_eq!(
            args_mismatch(Some(&swapped), &expected),
            "9 args, expected 9, order differs"
        );
        assert_eq!(args_mismatch(None, &expected), "arguments unreadable");

        for d in [
            args_mismatch(Some(&other), &expected),
            args_mismatch(Some(&extra), &expected),
        ] {
            for secret in [
                "secret",
                "agentrelay.example",
                "relay.sock",
                "/private",
                "workspace-other",
            ] {
                assert!(!d.contains(secret), "{d} leaks {secret}");
            }
        }
    }

    #[test]
    fn refusal_paths_are_reduced_to_file_names() {
        let path = Path::new("/Users/someone/Agent Relay.app/Contents/MacOS/Agent Relay Helper");
        assert_eq!(file_name(path), "Agent Relay Helper");
        assert_eq!(file_name(Path::new("/")), "?");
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
