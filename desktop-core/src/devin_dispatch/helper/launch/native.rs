use super::{token::Token, Child, Handle};
use objc2::{rc::Retained, runtime::NSObjectProtocol, sel, AnyThread};
use objc2_foundation::{
    NSArray, NSData, NSFileHandle, NSOperatingSystemVersion, NSProcessInfo, NSString, NSTask,
    NSTaskTerminationReason, NSURL,
};
use rustix::fd::OwnedFd;
use std::{
    io,
    os::{fd::AsRawFd, unix::process::ExitStatusExt},
    path::Path,
    process::ExitStatus,
    time::{Duration, Instant},
};

pub(super) fn available() -> io::Result<()> {
    let supported =
        NSProcessInfo::processInfo().isOperatingSystemAtLeastVersion(NSOperatingSystemVersion {
            majorVersion: 14,
            minorVersion: 4,
            patchVersion: 0,
        });
    if !supported || !NSTask::new().respondsToSelector(sel!(setLaunchRequirementData:)) {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Verified Devin launch requires macOS 14.4 or newer",
        ));
    }
    Ok(())
}

/// Serialization emitted by Apple's public Swift API:
/// LaunchCodeRequirement.allOf { CodeDirectoryHash(Data(20 bytes)) }, then
/// Process.launchRequirementData (version 1). Only the 20 hash bytes vary.
/// This is an explicit serialization dependency, not a general DER encoder.
/// Unknown hash sizes / unavailable APIs fail closed; no unconstrained launch.
const PREFIX: &[u8] = &[
    0x70, 0x50, 0x02, 0x01, 0x01, 0xb0, 0x4b, 0x30, 0x09, 0x0c, 0x04, 0x63, 0x63, 0x61, 0x74, 0x02,
    0x01, 0x00, 0x30, 0x09, 0x0c, 0x04, 0x63, 0x6f, 0x6d, 0x70, 0x02, 0x01, 0x01, 0x30, 0x28, 0x0c,
    0x04, 0x72, 0x65, 0x71, 0x73, 0xb0, 0x20, 0x30, 0x1e, 0x0c, 0x06, 0x63, 0x64, 0x68, 0x61, 0x73,
    0x68, 0x04, 0x14,
];
const SUFFIX: &[u8] = &[
    0x30, 0x09, 0x0c, 0x04, 0x76, 0x65, 0x72, 0x73, 0x02, 0x01, 0x01,
];
pub(super) fn constraint(hash: &[u8]) -> io::Result<Retained<NSData>> {
    if hash.len() != 20 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Unsupported launch code hash",
        ));
    }
    let mut bytes = PREFIX.to_vec();
    bytes.extend_from_slice(hash);
    bytes.extend_from_slice(SUFFIX);
    serialized_constraint(&bytes)
}
pub(super) fn serialized_constraint(bytes: &[u8]) -> io::Result<Retained<NSData>> {
    // Only the exact supported version-1 single-cdhash requirement can reach
    // NSTask. Reject damaged/unknown serialization before creating a process.
    if bytes.len() != 82 || !bytes.starts_with(PREFIX) || !bytes.ends_with(SUFFIX) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Unsupported launch constraint serialization",
        ));
    }
    Ok(NSData::with_bytes(bytes))
}

pub(super) struct Process {
    task: Retained<NSTask>,
    token: Option<Token>,
}
impl Process {
    pub(super) fn id(&self) -> Option<u32> {
        self.task
            .isRunning()
            .then(|| self.task.processIdentifier() as u32)
    }
    pub(super) fn try_wait(&self) -> Option<ExitStatus> {
        if self.task.isRunning() {
            return None;
        }
        let status = self.task.terminationStatus();
        let raw = if self.task.terminationReason() == NSTaskTerminationReason::Exit {
            status << 8
        } else {
            status
        };
        Some(ExitStatus::from_raw(raw))
    }
    pub(super) fn start_kill(&self) -> io::Result<()> {
        if !self.task.isRunning() {
            return Ok(());
        }
        self.token
            .as_ref()
            .ok_or_else(|| io::Error::other("Owned task token unavailable"))?
            .kill()
    }
}
impl Drop for Process {
    fn drop(&mut self) {
        if !self.task.isRunning() {
            return;
        }
        if let Some(token) = &self.token {
            let _ = token.kill();
        } else {
            // Capture failed before a usable token existed. Foundation may
            // SIGTERM this owned newly spawned task AND its subtasks here;
            // this fallback is broader than the exact-child token kill above.
            // Use the owned task API, never a looked-up PID.
            self.task.terminate();
        }
        // Foundation owns exit observation/reaping; no reader or wait thread
        // is left blocking the Tokio runtime's shutdown.
    }
}
fn file_handle(fd: &OwnedFd) -> Retained<NSFileHandle> {
    // Rust owns the descriptor through launchAndReturnError. Foundation only
    // borrows it for the child's standard descriptor duplication.
    NSFileHandle::initWithFileDescriptor_closeOnDealloc(
        NSFileHandle::alloc(),
        fd.as_raw_fd(),
        false,
    )
}
pub(super) fn spawn(path: &Path, arguments: &[&str], hash: &[u8]) -> io::Result<Child> {
    available()?;
    let path = path
        .to_str()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Invalid executable path"))?;
    let task = NSTask::new();
    task.setExecutableURL(Some(&NSURL::fileURLWithPath(&NSString::from_str(path))));
    let args: Vec<_> = arguments.iter().map(|v| NSString::from_str(v)).collect();
    let args: Vec<_> = args.iter().map(|v| &**v).collect();
    task.setArguments(Some(&NSArray::from_slice(&args)));
    let requirement = constraint(hash)?;
    task.setLaunchRequirementData(Some(&requirement));
    if task.launchRequirementData().as_deref() != Some(&*requirement) {
        return Err(io::Error::other("Launch constraint was not retained"));
    }
    let (input, writer) = io::pipe()?;
    let (reader, output) = io::pipe()?;
    let (input, writer): (OwnedFd, OwnedFd) = (input.into(), writer.into());
    let (reader, output): (OwnedFd, OwnedFd) = (reader.into(), output.into());
    let (input_handle, output_handle) = (file_handle(&input), file_handle(&output));
    // SAFETY: these public setters accept NSFileHandle or NSPipe only; both
    // arguments here are retained NSFileHandles whose FDs remain open until
    // the launch call returns. stderr inherits the parent's existing handle.
    unsafe {
        task.setStandardInput(Some(&input_handle));
        task.setStandardOutput(Some(&output_handle));
        task.setStandardError(Some(&NSFileHandle::fileHandleWithStandardError()));
    }
    // No environment/current-directory override: Foundation inherits exactly
    // the helper's environment/cwd, as the previous Command launcher did.
    task.launchAndReturnError()
        .map_err(|error| io::Error::other(error.to_string()))?;
    let mut process = Process { task, token: None };
    match Token::capture(process.task.processIdentifier()) {
        Ok(token) => process.token = Some(token),
        Err(error) => {
            // A kernel-rejected image can lose its task identity before
            // Foundation observes termination. Wait only for that owned
            // NSTask's completion; never return a running tokenless child.
            if !completed_within(|| process.task.isRunning(), Duration::from_millis(100)) {
                return Err(error);
            }
        }
    }
    drop((input_handle, output_handle, input, output));
    let stdin = tokio::process::ChildStdin::from_std(std::process::ChildStdin::from(writer))?;
    let stdout = tokio::process::ChildStdout::from_std(std::process::ChildStdout::from(reader))?;
    Ok(Child {
        stdin: Some(stdin),
        stdout: Some(stdout),
        stderr: None,
        handle: Handle::Native(process),
    })
}

fn completed_within(mut running: impl FnMut() -> bool, budget: Duration) -> bool {
    let deadline = Instant::now() + budget;
    while running() {
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delayed_completion_is_observed_but_a_running_tokenless_child_is_refused() {
        let mut observations = [true, true, false].into_iter();
        assert!(completed_within(
            || observations.next().unwrap_or(true),
            Duration::from_millis(100)
        ));
        assert!(!completed_within(|| true, Duration::ZERO));
        assert!(completed_within(|| false, Duration::ZERO));
    }
}
