//! Configuration eligibility under the same trusted-OS/root-out-of-scope
//! assumption as Security.framework. This is NOT an AMFI attestation or a
//! signal-based calibration: another same-UID process can signal a probe.
//! Full SIP changes require a boot/security-policy transition; cache only a
//! successful exact qualification profile AND full SIP for this process
//! lifetime. Unknown versions/builds/process architectures never admit.
use crate::executable_identity::ExecutableIdentity;
use rustix::fs::{fcntl_getfl, fcntl_setfl, OFlags};
use std::{
    fs::{File, OpenOptions},
    io::{self, PipeReader, Read},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    process::{Child, Command, ExitStatus, Output, Stdio},
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

mod qualification;
const ENABLED: &[u8] = b"System Integrity Protection status: enabled.\n";
const LIMIT: usize = 1024;
static VERIFIED: OnceLock<()> = OnceLock::new();
static CHECKING: Mutex<()> = Mutex::new(());

pub(in crate::devin_dispatch) fn check() -> io::Result<()> {
    if VERIFIED.get().is_some() {
        return Ok(());
    }
    let _checking = CHECKING
        .lock()
        .map_err(|_| unavailable("security eligibility check unavailable"))?;
    if VERIFIED.get().is_some() {
        return Ok(());
    }
    qualification::check()?;
    let tool = Tool::validate(ToolKind::Csrutil)?;
    validate_run(run(ToolKind::Csrutil))?;
    tool.recheck()?;
    // Both profile and full SIP are proven before any positive cache entry.
    // Neither result is persisted or inferred from a caller/environment.
    let _ = VERIFIED.set(());
    Ok(())
}

pub(super) fn admit<T>(launch: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
    after_check(check(), launch)
}
fn after_check<T>(
    eligibility: io::Result<()>,
    launch: impl FnOnce() -> io::Result<T>,
) -> io::Result<T> {
    eligibility?;
    launch()
}
fn unavailable(reason: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        format!("Verified Devin launch is unavailable: {reason}"),
    )
}

#[derive(Clone, Copy)]
enum ToolKind {
    Csrutil,
    SwVers,
}
impl ToolKind {
    fn path(self) -> &'static str {
        match self {
            Self::Csrutil => "/usr/bin/csrutil",
            Self::SwVers => "/usr/bin/sw_vers",
        }
    }
    fn requirement(self) -> &'static str {
        match self {
            Self::Csrutil => "anchor apple and identifier \"com.apple.csrutil\"",
            Self::SwVers => "anchor apple and identifier \"com.apple.sw_vers\"",
        }
    }
    fn argument(self) -> &'static str {
        match self {
            Self::Csrutil => "status",
            Self::SwVers => "-buildVersion",
        }
    }
}
struct Tool {
    kind: ToolKind,
    file: File,
    identity: ExecutableIdentity,
}
impl Tool {
    fn validate(kind: ToolKind) -> io::Result<Self> {
        check_paths(kind)?;
        let path = std::path::Path::new(kind.path());
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)
            .map_err(|_| unavailable("system security tool unavailable"))?;
        let identity = ExecutableIdentity::of(path)
            .ok_or_else(|| unavailable("system security tool identity unavailable"))?;
        let tool = Self {
            kind,
            file,
            identity,
        };
        tool.recheck()?;
        if !crate::code_signing::static_valid(path, false, kind.requirement()) {
            return Err(unavailable("system security tool could not be verified"));
        }
        tool.recheck()?;
        Ok(tool)
    }
    fn recheck(&self) -> io::Result<()> {
        check_paths(self.kind)?;
        let held = self
            .file
            .metadata()
            .map_err(|_| unavailable("system security tool unreadable"))?;
        let path = std::fs::symlink_metadata(self.kind.path())
            .map_err(|_| unavailable("system security tool unreadable"))?;
        if (held.dev(), held.ino(), held.len(), held.modified().ok())
            != (path.dev(), path.ino(), path.len(), path.modified().ok())
            || ExecutableIdentity::of(std::path::Path::new(self.kind.path())).as_ref()
                != Some(&self.identity)
        {
            return Err(unavailable("system security tool changed"));
        }
        Ok(())
    }
}
fn check_paths(kind: ToolKind) -> io::Result<()> {
    // Fixed root/platform paths, never user input, PATH resolution, or a
    // user-writable copied utility. Root mutation of the OS is out of scope.
    for (path, file) in [
        ("/", false),
        ("/usr", false),
        ("/usr/bin", false),
        (kind.path(), true),
    ] {
        let meta = std::fs::symlink_metadata(path)
            .map_err(|_| unavailable("system security tool unavailable"))?;
        if meta.uid() != 0
            || meta.mode() & 0o022 != 0
            || if file {
                !meta.is_file()
            } else {
                !meta.is_dir()
            }
        {
            return Err(unavailable("system security tool path is not trusted"));
        }
    }
    Ok(())
}
fn validate_output(output: &Output) -> io::Result<()> {
    if !output.status.success() || output.stdout != ENABLED || !output.stderr.is_empty() {
        return Err(unavailable("System Integrity Protection must be fully enabled; disabled, custom or unknown configurations are not supported"));
    }
    Ok(())
}
fn validate_run(result: io::Result<Output>) -> io::Result<()> {
    let output =
        result.map_err(|_| unavailable("system security configuration could not be read"))?;
    validate_output(&output)
}
fn run(kind: ToolKind) -> io::Result<Output> {
    let (stdout, out_writer) = io::pipe()?;
    let (stderr, err_writer) = io::pipe()?;
    let stdout = Capture::new(stdout)?;
    let stderr = Capture::new(stderr)?;
    let child = Command::new(kind.path())
        .arg(kind.argument())
        .env_clear()
        .env("LC_ALL", "C")
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(out_writer)
        .stderr(err_writer)
        .spawn()?;
    collect(child, stdout, stderr, Duration::from_secs(3))
}
fn collect(
    mut child: Child,
    mut stdout: Capture,
    mut stderr: Capture,
    budget: Duration,
) -> io::Result<Output> {
    let mut observed = None;
    match observe(&mut child, &mut observed, &mut stdout, &mut stderr, budget) {
        Ok(()) => {}
        Err(error) => {
            // Only this unreaped owned Child may be killed. This cleanup is
            // never positive eligibility evidence and must not block forever.
            return match cleanup_if_owned(observed, &error, || {
                child.kill()?;
                wait(&mut child, Duration::from_secs(1))
            }) {
                Some(cleanup) => Err(io::Error::new(
                    error.kind(),
                    format!("{error}; owned security-tool cleanup={cleanup:?}"),
                )),
                None => Err(error),
            };
        }
    }
    Ok(Output {
        status: observed.ok_or_else(|| io::Error::other("security tool exit unavailable"))?,
        stdout: stdout.bytes,
        stderr: stderr.bytes,
    })
}
fn cleanup_if_owned(
    observed: Option<ExitStatus>,
    error: &io::Error,
    cleanup: impl FnOnce() -> io::Result<ExitStatus>,
) -> Option<io::Result<ExitStatus>> {
    // A reaped child or ECHILD means the cached PID is no longer signal
    // authority, even if a later drain/cap/EOF check fails.
    if observed.is_some() || error.raw_os_error() == Some(libc::ECHILD) {
        None
    } else {
        Some(cleanup())
    }
}
fn observe(
    child: &mut Child,
    observed: &mut Option<ExitStatus>,
    stdout: &mut Capture,
    stderr: &mut Capture,
    budget: Duration,
) -> io::Result<()> {
    let deadline = Instant::now() + budget;
    loop {
        if observed.is_none() {
            *observed = child.try_wait()?;
        }
        stdout.drain()?;
        stderr.drain()?;
        if observed.is_some() && stdout.eof && stderr.eof {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "security tool output/exit exceeded deadline",
            ));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}
fn wait(child: &mut Child, budget: Duration) -> io::Result<ExitStatus> {
    let deadline = Instant::now() + budget;
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        if Instant::now() >= deadline {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "security tool exceeded deadline",
            ));
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}
struct Capture {
    reader: PipeReader,
    bytes: Vec<u8>,
    eof: bool,
}
impl Capture {
    fn new(reader: PipeReader) -> io::Result<Self> {
        let flags = fcntl_getfl(&reader)?;
        fcntl_setfl(&reader, flags | OFlags::NONBLOCK)?;
        Ok(Self {
            reader,
            bytes: Vec::new(),
            eof: false,
        })
    }
    fn drain(&mut self) -> io::Result<()> {
        // Anonymous pipe evidence has no discoverable scratch pathname or
        // retained file that another same-UID process can open and rewrite.
        // No reader thread exists; each stream has a strict byte bound.
        let mut buffer = [0u8; 256];
        loop {
            match self.reader.read(&mut buffer) {
                Ok(0) => {
                    self.eof = true;
                    return Ok(());
                }
                Ok(count) => {
                    if self.bytes.len() + count > LIMIT {
                        return Err(io::Error::other("security tool output exceeded limit"));
                    }
                    self.bytes.extend_from_slice(&buffer[..count]);
                }
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                    ) =>
                {
                    return Ok(())
                }
                Err(error) => return Err(error),
            }
        }
    }
}
#[cfg(test)]
mod tests;
