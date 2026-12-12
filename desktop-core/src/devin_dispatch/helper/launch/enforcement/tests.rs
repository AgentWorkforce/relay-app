use super::*;
use agent_relay_node::relay::process::{ProcessTable, SystemProcesses};
use std::{cell::Cell, io::Write, os::unix::process::ExitStatusExt};

fn output(code: i32, stdout: &[u8], stderr: &[u8]) -> Output {
    Output {
        status: ExitStatus::from_raw(code << 8),
        stdout: stdout.into(),
        stderr: stderr.into(),
    }
}
fn refuses_without_launch(result: io::Result<Output>) {
    let directory = tempfile::tempdir().unwrap();
    let marker = directory.path().join("target-must-not-execute");
    let launched = Cell::new(false);
    let result = after_check(validate_run(result), || {
        launched.set(true);
        std::fs::write(&marker, b"executed")
    });
    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::Unsupported);
    assert!(!launched.get());
    assert!(!marker.exists());
}
#[test]
fn only_exact_fully_enabled_status_can_reach_the_launch_boundary() {
    let admitted = after_check(validate_run(Ok(output(0, ENABLED, b""))), || Ok(7)).unwrap();
    assert_eq!(admitted, 7);
    for value in [
        b"".as_slice(),
        b"System Integrity Protection status: disabled.\n",
        b"System Integrity Protection status: unknown.\n",
        b"System Integrity Protection status: enabled (Custom Configuration).\n",
        b"System Integrity Protection status: enabled.",
        b"System Integrity Protection status: enabled.\r\n",
        b" System Integrity Protection status: enabled.\n",
        b"System Integrity Protection status: enabled.\nextra\n",
    ] {
        refuses_without_launch(Ok(output(0, value, b"")));
    }
    refuses_without_launch(Ok(output(1, ENABLED, b"")));
    refuses_without_launch(Ok(output(0, ENABLED, b"warning")));
}
#[test]
fn unavailable_or_uncertain_evidence_never_invokes_the_target() {
    for kind in [
        io::ErrorKind::NotFound,
        io::ErrorKind::PermissionDenied,
        io::ErrorKind::Interrupted,
        io::ErrorKind::TimedOut,
        io::ErrorKind::Other,
    ] {
        refuses_without_launch(Err(io::Error::new(
            kind,
            "injected read-only evidence failure",
        )));
    }
}
#[test]
fn security_tool_capture_is_bounded() {
    let (reader, mut writer) = io::pipe().unwrap();
    let mut capture = Capture::new(reader).unwrap();
    writer.write_all(&vec![b'x'; LIMIT + 1]).unwrap();
    drop(writer);
    assert!(capture.drain().is_err());
    assert!(capture.bytes.len() <= LIMIT);
}
#[test]
fn timeout_kills_and_reaps_only_the_owned_utility_and_never_admits() {
    let (stdout, out_writer) = io::pipe().unwrap();
    let (stderr, err_writer) = io::pipe().unwrap();
    let child = Command::new("/bin/sleep")
        .arg("30")
        .stdin(Stdio::null())
        .stdout(out_writer)
        .stderr(err_writer)
        .spawn()
        .unwrap();
    let pid = child.id() as i32;
    let table = SystemProcesses::default();
    let birth = table.process(pid).unwrap();
    let result = collect(
        child,
        Capture::new(stdout).unwrap(),
        Capture::new(stderr).unwrap(),
        Duration::from_millis(20),
    );
    assert_eq!(result.as_ref().unwrap_err().kind(), io::ErrorKind::TimedOut);
    refuses_without_launch(result);
    // Raw process evidence retains zombies; do not reap it from the test.
    assert!(table.process_gone(pid) || table.process(pid).is_some_and(|p| p.start != birth.start));
}
#[test]
fn a_filled_stdout_pipe_cannot_block_cleanup_or_admit() {
    let (stdout, out_writer) = io::pipe().unwrap();
    let (stderr, err_writer) = io::pipe().unwrap();
    let child = Command::new("/usr/bin/yes")
        .arg("owned-b4-output-cap-test")
        .stdin(Stdio::null())
        .stdout(out_writer)
        .stderr(err_writer)
        .spawn()
        .unwrap();
    let pid = child.id() as i32;
    let table = SystemProcesses::default();
    let birth = table.process(pid).unwrap();
    let result = collect(
        child,
        Capture::new(stdout).unwrap(),
        Capture::new(stderr).unwrap(),
        Duration::from_secs(1),
    );
    assert!(result
        .as_ref()
        .unwrap_err()
        .to_string()
        .contains("output exceeded limit"));
    refuses_without_launch(result);
    assert!(table.process_gone(pid) || table.process(pid).is_some_and(|p| p.start != birth.start));
}
#[test]
fn an_empty_open_pipe_is_not_eof() {
    let (reader, writer) = io::pipe().unwrap();
    let mut capture = Capture::new(reader).unwrap();
    capture.drain().unwrap();
    assert!(!capture.eof);
    drop(writer);
    // Another concurrently spawning child can briefly inherit the writer
    // before exec closes it. Production collect also polls for real EOF.
    let deadline = Instant::now() + Duration::from_secs(1);
    while !capture.eof && Instant::now() < deadline {
        capture.drain().unwrap();
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(capture.eof);
}
#[test]
fn a_reaped_exit_still_requires_both_pipe_eofs() {
    let (stdout, out_writer) = io::pipe().unwrap();
    let (stderr, err_writer) = io::pipe().unwrap();
    let retained_writer = out_writer.try_clone().unwrap();
    let child = Command::new("/usr/bin/true")
        .stdin(Stdio::null())
        .stdout(out_writer)
        .stderr(err_writer)
        .spawn()
        .unwrap();
    let pid = child.id() as i32;
    let result = collect(
        child,
        Capture::new(stdout).unwrap(),
        Capture::new(stderr).unwrap(),
        Duration::from_millis(50),
    );
    assert_eq!(result.as_ref().unwrap_err().kind(), io::ErrorKind::TimedOut);
    refuses_without_launch(result);
    assert!(SystemProcesses::default().process_gone(pid));
    drop(retained_writer);
}
#[test]
fn post_reap_failure_or_echild_never_invokes_cleanup() {
    let mut child = Command::new("/usr/bin/true")
        .stdin(Stdio::null())
        .spawn()
        .unwrap();
    let reaped = wait(&mut child, Duration::from_secs(1)).unwrap();
    let signalled = Cell::new(false);
    for (observed, error) in [
        (
            Some(reaped),
            io::Error::new(io::ErrorKind::TimedOut, "pipe EOF after reaping"),
        ),
        (Some(reaped), io::Error::other("output cap after reaping")),
        (None, io::Error::from_raw_os_error(libc::ECHILD)),
    ] {
        assert!(cleanup_if_owned(observed, &error, || {
            signalled.set(true);
            child.kill()?;
            wait(&mut child, Duration::from_secs(1))
        })
        .is_none());
    }
    assert!(!signalled.get());
}
