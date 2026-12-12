//! Read-only qualification context for the owned benign launch fixtures.
use std::{
    io::{self, Read},
    process::{Command, ExitStatus, Stdio},
    time::{Duration, Instant},
};

pub(super) fn code_hash(requirement: &str) -> &str {
    let hash = requirement
        .rsplit_once("cdhash H\"")
        .unwrap()
        .1
        .strip_suffix('"')
        .unwrap();
    assert_eq!(hash.len(), 40, "captured CodeDirectory hash: {requirement}");
    hash
}

fn wait(child: &mut std::process::Child, budget: Duration) -> io::Result<ExitStatus> {
    let deadline = Instant::now() + budget;
    while Instant::now() < deadline {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    Err(io::Error::new(
        io::ErrorKind::TimedOut,
        "owned diagnostic deadline exceeded",
    ))
}

fn output(program: &str, args: &[&str], budget: Duration) -> io::Result<(ExitStatus, String)> {
    // A regular scratch file cannot fill a pipe and block the child. Read
    // back only a bounded prefix; no reader thread or inherited stdin.
    let capture = tempfile::tempfile()?;
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(capture.try_clone()?)
        .stderr(capture.try_clone()?)
        .spawn()?;
    let status = match wait(&mut child, budget) {
        Ok(status) => status,
        Err(error) => {
            let _ = child.kill();
            let cleanup = wait(&mut child, Duration::from_secs(2));
            return Err(io::Error::new(
                error.kind(),
                format!("{error}; owned diagnostic cleanup={cleanup:?}"),
            ));
        }
    };
    use std::io::{Seek, SeekFrom};
    let mut capture = capture;
    capture.seek(SeekFrom::Start(0))?;
    let mut bytes = Vec::new();
    capture.take(32 * 1024).read_to_end(&mut bytes)?;
    Ok((status, String::from_utf8_lossy(&bytes).into_owned()))
}

pub(super) fn host_context() {
    for (program, args) in [
        ("/usr/bin/csrutil", vec!["status"]),
        ("/usr/bin/sw_vers", vec![]),
        ("/usr/bin/uname", vec!["-s", "-r", "-m"]),
    ] {
        eprintln!(
            "B4 context {program} {args:?}: {:?}",
            output(program, &args, Duration::from_secs(5))
        );
    }
    // Public Swift DSL constructs data only. It never runs Process, changes
    // security settings, or opens an installed Devin conversation. Optional
    // diagnostic failure is printed, never treated as qualification success.
    const SWIFT: &str = r#"import Foundation
import LightweightCodeRequirements
if #available(macOS 14.4, *) {
    do {
        let encoder = Process()
        encoder.launchRequirement = try LaunchCodeRequirement.allOf {
            CodeDirectoryHash(Data(repeating: 0, count: 20))
        }
        if let data = encoder.launchRequirementData {
            print("public Swift zero-hash bytes=\(data.count) hex=\(data.map { String(format: "%02x", $0) }.joined())")
        } else { print("public Swift launchRequirementData unavailable") }
    } catch { print("public Swift serialization error: \(error)") }
} else { print("public Swift launch requirement API unavailable") }
"#;
    eprintln!(
        "B4 optional public Swift serialization diagnostic: {:?}",
        output("/usr/bin/swift", &["-e", SWIFT], Duration::from_secs(30))
    );
}
