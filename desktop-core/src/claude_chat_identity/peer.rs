//! Native runtime peer for the app-owned Claude Chat MCP helper.
//!
//! A verified peer is the exact helper executable this app installed, with
//! the exact arguments the installer wrote, launched by the official Claude
//! Desktop app. It names a transport connection, never a Chat thread: both
//! Chat threads share it. It is one of the fences a queued call must still
//! satisfy; it is not identity and grants nothing by itself.
//!
//! Observed on Claude Desktop (macOS, 2026-12-30):
//! `Claude.app/Contents/MacOS/Claude` (designated identifier
//! `com.anthropic.claudefordesktop`, team `Q6L2SF6YDW`) starts
//! `Claude.app/Contents/Helpers/disclaimer --pgroup -- <command> <args…>`
//! (identifier `disclaimer`, same team), which starts the server.
//!
//! No basename or path alone is authority: the helper is compared as the
//! same file as the installed one and must pass the table's relay-helper
//! signature proof; each Claude process is checked by its file's code
//! signature, by its live running-code signature (by pid), by bundle
//! containment and by uid; and every process is re-read afterwards
//! so a pid reused during the checks refuses. Platforms other than macOS
//! and Windows report the native transport unavailable.
use agent_relay_node::relay::process::{ProcessInfo, ProcessTable};
use std::path::{Path, PathBuf};

/// The helper subcommand and its argument names, as the installer writes them.
pub(crate) const SUBCOMMAND: &str = "claude-chat-mcp";

/// One live helper process with its verified launch chain. Used as the
/// transport connection key: a restarted helper or app is a new incarnation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Incarnation {
    pub helper: (i32, u64),
    pub launcher: Option<(i32, u64)>,
    pub runtime: (i32, u64),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Verified {
    pub helper: ProcessInfo,
    /// macOS `disclaimer`, when present.
    pub launcher: Option<ProcessInfo>,
    /// The Claude Desktop main process.
    pub runtime: ProcessInfo,
}

impl Verified {
    pub fn incarnation(&self) -> Incarnation {
        let key = |p: &ProcessInfo| (p.pid, p.start);
        Incarnation {
            helper: key(&self.helper),
            launcher: self.launcher.as_ref().map(key),
            runtime: key(&self.runtime),
        }
    }

    /// Whether every process of this chain is still the same incarnation.
    pub fn still_live(&self, table: &dyn ProcessTable) -> bool {
        table.process(self.helper.pid) == Some(self.helper)
            && self
                .launcher
                .map_or(true, |l| table.process(l.pid) == Some(l))
            && table.process(self.runtime.pid) == Some(self.runtime)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// This platform has no verified Claude Desktop native transport.
    PlatformUnavailable,
    /// The caller is not the exact installed helper with exact arguments.
    PeerUnavailable,
    /// The helper was not launched by the official Claude Desktop app.
    RuntimeUnverified,
    /// A process in the chain changed while it was being checked.
    PeerChanged,
}

impl Refusal {
    pub fn class(self) -> &'static str {
        match self {
            Refusal::PlatformUnavailable => "native_platform_unavailable",
            Refusal::PeerUnavailable => "native_peer_unavailable",
            Refusal::RuntimeUnverified => "native_peer_unavailable",
            Refusal::PeerChanged => "native_peer_changed",
        }
    }
}

/// What the installer wrote: the helper file and its exact argv[1..].
pub(crate) struct Expected {
    pub helper: PathBuf,
    pub arguments: Vec<String>,
}

/// The argv[1..] the installer writes for this helper. No credential,
/// socket or identity argument exists.
pub(crate) fn arguments(
    site: &str,
    workspace: &str,
    account: &str,
    development: bool,
) -> Vec<String> {
    let mut args = vec![
        SUBCOMMAND.to_owned(),
        "--site".into(),
        site.into(),
        "--workspace".into(),
        workspace.into(),
        "--account".into(),
        account.into(),
    ];
    if development {
        args.push("--dev".into());
    }
    args
}

/// Code-signature proofs, separated so the chain logic is testable. Each
/// Claude process must pass BOTH its on-disk file proof and its live
/// running-code proof: a trusted file at the path does not vouch for a
/// process whose running image is not that signed code.
pub(crate) trait Signatures: Send + Sync {
    /// The Claude Desktop main executable file: on macOS validly signed as
    /// `com.anthropic.claudefordesktop` by team `Q6L2SF6YDW` inside an
    /// installed app; on Windows Authenticode-signed by `Anthropic, PBC`.
    fn claude_desktop(&self, executable: &Path) -> bool;
    /// macOS `Contents/Helpers/disclaimer` of that same app bundle, signed
    /// as `disclaimer` by team `Q6L2SF6YDW`. Never true on Windows.
    fn claude_launcher(&self, executable: &Path) -> bool;
    /// The running process `pid` is valid code satisfying the Claude
    /// Desktop requirement (macOS: `SecCode` guest by pid, strict).
    fn claude_desktop_live(&self, pid: i32) -> bool;
    /// The running process `pid` is valid code satisfying the `disclaimer`
    /// requirement. Never true on Windows.
    fn claude_launcher_live(&self, pid: i32) -> bool;
}

/// The bundle root (`…/Claude.app`) an executable path sits in, by its
/// macOS layout. Path layout only narrows; signatures decide.
fn bundle_of(executable: &Path, inner: &[&str]) -> Option<PathBuf> {
    let mut path = executable;
    for expected in inner.iter().rev() {
        if path.file_name()?.to_str()? != *expected {
            return None;
        }
        path = path.parent()?;
    }
    (path.extension()? == "app").then(|| path.to_path_buf())
}

fn same_file(a: &Path, b: &Path) -> bool {
    same_file::is_same_file(a, b).unwrap_or(false)
}

/// The command `disclaimer` was asked to run: `--pgroup -- <cmd> <args…>`.
/// Any other option shape refuses.
fn launched_command(arguments: &[String]) -> Option<&[String]> {
    match arguments {
        [_, flag, separator, rest @ ..] if flag == "--pgroup" && separator == "--" => Some(rest),
        _ => None,
    }
}

/// Verify `pid` (the socket peer) against the platform's chain.
pub(crate) fn verify(
    table: &dyn ProcessTable,
    signatures: &dyn Signatures,
    expected: &Expected,
    pid: i32,
    uid: u32,
) -> Result<Verified, Refusal> {
    if !cfg!(any(target_os = "macos", windows)) {
        return Err(Refusal::PlatformUnavailable);
    }
    verify_chain(table, signatures, expected, pid, uid, cfg!(windows))
}

/// The platform-independent chain check; `windows` selects the Windows
/// layout (no launcher, `claude.exe`).
pub(crate) fn verify_chain(
    table: &dyn ProcessTable,
    signatures: &dyn Signatures,
    expected: &Expected,
    pid: i32,
    uid: u32,
    windows: bool,
) -> Result<Verified, Refusal> {
    let table = table.uncached().unwrap_or(table);
    let (helper, helper_file, installed) = verify_helper(table, expected, pid, uid)?;
    let chain = RuntimeChain {
        table,
        signatures,
        expected,
        installed: &installed,
        uid,
    };
    let (launcher, runtime, runtime_exe) = chain.parent(&helper, windows)?;
    if !signatures.claude_desktop(&runtime_exe) || !signatures.claude_desktop_live(runtime.pid) {
        return Err(Refusal::RuntimeUnverified);
    }
    let verified = Verified {
        helper,
        launcher,
        runtime,
    };
    // Nothing changed while the slow signature checks ran, and the kernel
    // still names the same executables. macOS can name either hardlink of
    // the installed helper, so compare with the open file captured before
    // verification, not with the spelling of that first kernel path.
    if !verified.still_live(table)
        || !helper_file_unchanged(table, pid, &installed, &helper_file)
        || table.executable(runtime.pid).as_deref() != Some(runtime_exe.as_path())
    {
        return Err(Refusal::PeerChanged);
    }
    Ok(verified)
}

fn helper_file_unchanged(
    table: &dyn ProcessTable,
    pid: i32,
    installed: &Path,
    initial: &same_file::Handle,
) -> bool {
    let current = table
        .executable(pid)
        .and_then(|path| same_file::Handle::from_path(path).ok());
    let installed = same_file::Handle::from_path(installed).ok();
    current.as_ref() == Some(initial) && installed.as_ref() == Some(initial)
}

fn verify_helper(
    table: &dyn ProcessTable,
    expected: &Expected,
    pid: i32,
    uid: u32,
) -> Result<(ProcessInfo, same_file::Handle, PathBuf), Refusal> {
    // 1. The exact installed helper, exact arguments, this user.
    let helper = table
        .process(pid)
        .filter(|p| p.uid == uid)
        .ok_or(Refusal::PeerUnavailable)?;
    let executable = table.executable(pid).ok_or(Refusal::PeerUnavailable)?;
    let installed =
        std::fs::canonicalize(&expected.helper).map_err(|_| Refusal::PeerUnavailable)?;
    let helper_file =
        same_file::Handle::from_path(&executable).map_err(|_| Refusal::PeerUnavailable)?;
    let argv = table.arguments(pid);
    if !same_file(&executable, &installed)
        || !table.is_trusted_relay_helper(pid, &executable)
        || argv.get(1..) != Some(expected.arguments.as_slice())
    {
        return Err(Refusal::PeerUnavailable);
    }
    Ok((helper, helper_file, installed))
}

struct RuntimeChain<'a> {
    table: &'a dyn ProcessTable,
    signatures: &'a dyn Signatures,
    expected: &'a Expected,
    installed: &'a Path,
    uid: u32,
}

impl RuntimeChain<'_> {
    fn parent(
        &self,
        helper: &ProcessInfo,
        windows: bool,
    ) -> Result<(Option<ProcessInfo>, ProcessInfo, PathBuf), Refusal> {
        let Self { table, uid, .. } = *self;
        // 2. Its parent: Claude Desktop itself, or on macOS its `disclaimer`
        //    launcher from the same bundle, whose parent is Claude Desktop.
        let parent = table
            .process(helper.parent)
            .filter(|p| p.uid == uid && p.pid > 1)
            .ok_or(Refusal::RuntimeUnverified)?;
        let parent_exe = table
            .executable(parent.pid)
            .ok_or(Refusal::RuntimeUnverified)?;
        if !windows && bundle_of(&parent_exe, &["Contents", "Helpers", "disclaimer"]).is_some() {
            self.launched(parent, parent_exe)
        } else {
            let shaped = if windows {
                parent_exe
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.eq_ignore_ascii_case("claude.exe"))
            } else {
                bundle_of(&parent_exe, &["Contents", "MacOS", "Claude"]).is_some()
            };
            if !shaped {
                return Err(Refusal::RuntimeUnverified);
            }
            Ok((None, parent, parent_exe))
        }
    }

    fn launched(
        &self,
        parent: ProcessInfo,
        parent_exe: PathBuf,
    ) -> Result<(Option<ProcessInfo>, ProcessInfo, PathBuf), Refusal> {
        let Self {
            table,
            signatures,
            expected,
            installed,
            uid,
        } = *self;
        let bundle = bundle_of(&parent_exe, &["Contents", "Helpers", "disclaimer"])
            .ok_or(Refusal::RuntimeUnverified)?;
        let launched = table.arguments(parent.pid);
        let command = launched_command(&launched).ok_or(Refusal::RuntimeUnverified)?;
        // The launched command must be this helper with the same arguments.
        let (program, rest) = command.split_first().ok_or(Refusal::RuntimeUnverified)?;
        if !same_file(Path::new(program), installed)
            || rest != expected.arguments.as_slice()
            || !signatures.claude_launcher(&parent_exe)
            || !signatures.claude_launcher_live(parent.pid)
        {
            return Err(Refusal::RuntimeUnverified);
        }
        let runtime = table
            .process(parent.parent)
            .filter(|p| p.uid == uid && p.pid > 1)
            .ok_or(Refusal::RuntimeUnverified)?;
        let runtime_exe = table
            .executable(runtime.pid)
            .ok_or(Refusal::RuntimeUnverified)?;
        if bundle_of(&runtime_exe, &["Contents", "MacOS", "Claude"]).as_deref()
            != Some(bundle.as_path())
        {
            return Err(Refusal::RuntimeUnverified);
        }
        Ok((Some(parent), runtime, runtime_exe))
    }
}

/// The system's code-signature proofs.
pub(crate) struct SystemSignatures;

#[cfg(target_os = "macos")]
mod macos {
    use std::os::unix::fs::MetadataExt;
    use std::path::Path;

    pub(super) const DESKTOP: &str = "anchor apple generic and identifier \"com.anthropic.claudefordesktop\" and certificate leaf[subject.OU] = \"Q6L2SF6YDW\"";
    pub(super) const LAUNCHER: &str = "anchor apple generic and identifier \"disclaimer\" and certificate leaf[subject.OU] = \"Q6L2SF6YDW\"";

    /// Under `/Applications` or `~/Applications`, owned by root or this user
    /// and writable by no one else, as an installed app is.
    pub(super) fn installed(path: &Path) -> bool {
        let uid = agent_relay_node::relay::peer::current_uid();
        let rooted = path.starts_with("/Applications")
            || std::env::var_os("HOME")
                .is_some_and(|home| path.starts_with(Path::new(&home).join("Applications")));
        rooted
            && std::fs::metadata(path)
                .is_ok_and(|m| (m.uid() == 0 || m.uid() == uid) && m.mode() & 0o022 == 0)
    }

    pub(super) fn signed(path: &Path, requirement: &str) -> bool {
        use security_framework::os::macos::code_signing::{Flags, SecRequirement, SecStaticCode};
        let Some(url) = core_foundation::url::CFURL::from_path(path, false) else {
            return false;
        };
        let Ok(code) = SecStaticCode::from_path(&url, Flags::NONE) else {
            return false;
        };
        let Ok(requirement) = requirement.parse::<SecRequirement>() else {
            return false;
        };
        code.check_validity(Flags::STRICT_VALIDATE, &requirement)
            .is_ok()
    }

    /// The running code of `pid`, as the kernel tracks it, is valid and
    /// satisfies `requirement`; the same pattern as Core's
    /// `process::macos_signing::trusted_process`. A process whose on-disk
    /// file was replaced with signed code, or whose running image was
    /// modified or invalidated, fails here even when [`signed`] passes.
    /// The caller re-reads the incarnation afterwards, so a pid reused
    /// during this check refuses.
    pub(super) fn live(pid: i32, requirement: &str) -> bool {
        use security_framework::os::macos::code_signing::{
            Flags, GuestAttributes, SecCode, SecRequirement,
        };
        if pid <= 1 {
            return false;
        }
        let Ok(requirement) = requirement.parse::<SecRequirement>() else {
            return false;
        };
        let mut attributes = GuestAttributes::new();
        attributes.set_pid(pid);
        SecCode::copy_guest_with_attribues(None, &attributes, Flags::NONE)
            .and_then(|code| code.check_validity(Flags::STRICT_VALIDATE, &requirement))
            .is_ok()
    }
}

impl Signatures for SystemSignatures {
    #[cfg(target_os = "macos")]
    fn claude_desktop(&self, executable: &Path) -> bool {
        macos::installed(executable) && macos::signed(executable, macos::DESKTOP)
    }
    #[cfg(target_os = "macos")]
    fn claude_launcher(&self, executable: &Path) -> bool {
        macos::installed(executable) && macos::signed(executable, macos::LAUNCHER)
    }
    #[cfg(target_os = "macos")]
    fn claude_desktop_live(&self, pid: i32) -> bool {
        macos::live(pid, macos::DESKTOP)
    }
    #[cfg(target_os = "macos")]
    fn claude_launcher_live(&self, pid: i32) -> bool {
        macos::live(pid, macos::LAUNCHER)
    }
    #[cfg(windows)]
    fn claude_desktop(&self, executable: &Path) -> bool {
        crate::claude_sign_in::signed_by_anthropic(executable)
    }
    #[cfg(windows)]
    fn claude_launcher(&self, _executable: &Path) -> bool {
        false
    }
    /// Windows has no running-code validity API used here. The guard stays
    /// the Authenticode check of the image path the kernel reports for this
    /// pid, re-read after the check with the process start time.
    #[cfg(windows)]
    fn claude_desktop_live(&self, pid: i32) -> bool {
        pid > 0
    }
    #[cfg(windows)]
    fn claude_launcher_live(&self, _pid: i32) -> bool {
        false
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    fn claude_desktop(&self, _executable: &Path) -> bool {
        false
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    fn claude_launcher(&self, _executable: &Path) -> bool {
        false
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    fn claude_desktop_live(&self, _pid: i32) -> bool {
        false
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    fn claude_launcher_live(&self, _pid: i32) -> bool {
        false
    }
}

#[cfg(test)]
#[path = "transport/peer_tests.rs"]
mod tests;
