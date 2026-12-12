use super::*;
use agent_relay_node::relay::process::{ProcessInfo, ProcessTable, SystemProcesses};
use std::{
    os::unix::process::ExitStatusExt,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use tokio::io::AsyncReadExt;
mod diagnostics;

async fn finish(child: &mut Child) -> std::process::ExitStatus {
    tokio::time::timeout(Duration::from_secs(10), child.wait())
        .await
        .expect("owned child finishes within deadline")
        .unwrap()
}
async fn reaped(pid: i32, birth: ProcessInfo) {
    // Raw ProcessTable retains zombies. Only confirmed ESRCH or a different
    // birth establishes that Foundation reaped this exact owned child.
    let table = SystemProcesses::default();
    tokio::time::timeout(Duration::from_secs(10), async {
        while !table.process_gone(pid)
            && !table.process(pid).is_some_and(|p| p.start != birth.start)
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the exact owned task must be reaped");
}
const REQUIREMENT: &str = "identifier \"devin-relay-launch-test\"";
fn command_status(program: &Path, args: &[&str]) -> std::process::ExitStatus {
    let mut child = std::process::Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            return status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!(
                "owned fixture utility exceeded deadline: {}",
                program.display()
            );
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}
fn fixture(directory: &Path, name: &str, byte: u8) -> PathBuf {
    let executable = directory.join(name);
    let source = directory.join(format!("{name}.c"));
    std::fs::write(&source, format!("#include <fcntl.h>\n#include <unistd.h>\nint main(int n,char **v){{if(n!=2)return 2;int f=open(v[1],O_WRONLY|O_CREAT|O_EXCL,0600);if(f<0)return 3;char b={byte};int r=write(f,&b,1);close(f);return r==1?0:4;}}\n")).unwrap();
    for (program, args) in [
        (
            "/usr/bin/cc",
            vec![
                "-Os",
                "-o",
                executable.to_str().unwrap(),
                source.to_str().unwrap(),
            ],
        ),
        (
            "/usr/bin/codesign",
            vec![
                "--force",
                "--sign",
                "-",
                "--identifier",
                "devin-relay-launch-test",
                executable.to_str().unwrap(),
            ],
        ),
    ] {
        let status = command_status(Path::new(program), &args);
        assert!(status.success(), "{program}: {status:?}");
    }
    executable
}
#[tokio::test]
async fn kernel_constraint_accepts_the_prevalidated_image() {
    let directory = tempfile::tempdir().unwrap();
    let executable = fixture(directory.path(), "verified-image", b'O');
    let marker = directory.path().join("executed-original");
    let image = image::Image::capture(&executable, REQUIREMENT).unwrap();
    let mut child = image.spawn(&[marker.to_str().unwrap()]).unwrap();
    let status = finish(&mut child).await;
    assert!(status.success(), "{status:?}");
    assert!(marker.exists());
}
#[tokio::test]
async fn prelaunch_replacement_never_executes_foreign_or_unsigned_substituted_content() {
    use std::os::unix::fs::PermissionsExt;
    diagnostics::host_context();
    for unsigned in [false, true] {
        let directory = tempfile::tempdir().unwrap();
        let executable = fixture(directory.path(), "verified-image", b'O');
        let replacement = directory.path().join("replacement");
        let marker = directory.path().join("substitute-must-never-execute");
        let image = image::Image::capture(&executable, REQUIREMENT).unwrap();
        let original_requirement = image.requirement();
        let original_hash = diagnostics::code_hash(original_requirement);
        eprintln!("B4 unsigned={unsigned} original_requirement={original_requirement:?} original_cdhash={original_hash}");
        let original = directory.path().join("original-does-execute");
        let mut accepted = image.spawn(&[original.to_str().unwrap()]).unwrap();
        let original_status = finish(&mut accepted).await;
        let original_bytes = std::fs::read(&original);
        eprintln!("B4 unsigned={unsigned} original_status={original_status:?} original_marker={original_bytes:?}");
        assert!(
            original_status.success(),
            "unsigned={unsigned}; original_marker={original_bytes:?}"
        );
        assert_eq!(original_bytes.unwrap(), [b'O']);
        let foreign_evidence = if unsigned {
            std::fs::write(&replacement, "#!/bin/sh\n/usr/bin/touch \"$1\"\n").unwrap();
            std::fs::set_permissions(&replacement, std::fs::Permissions::from_mode(0o700)).unwrap();
            let interpreter = image::Image::capture(Path::new("/bin/sh"), "anchor apple")
                .map(|image| image.requirement().to_owned());
            format!("unsigned script; foreign_cdhash=none; interpreter=/bin/sh; static_interpreter_requirement={interpreter:?}")
        } else {
            fixture(directory.path(), "replacement", b'X');
            let foreign = image::Image::capture(&replacement, REQUIREMENT).unwrap();
            let foreign_hash = diagnostics::code_hash(foreign.requirement());
            eprintln!(
                "B4 unsigned={unsigned} foreign_requirement={:?} foreign_cdhash={foreign_hash}",
                foreign.requirement()
            );
            assert_ne!(original_hash, foreign_hash, "signed fixture CodeDirectory hashes must differ; original={original_requirement:?}; foreign={:?}", foreign.requirement());
            format!(
                "foreign_requirement={:?}; foreign_cdhash={foreign_hash}",
                foreign.requirement()
            )
        };
        let control = directory
            .path()
            .join("unconstrained-substitute-does-execute");
        let control_status = command_status(&replacement, &[control.to_str().unwrap()]);
        let control_bytes = std::fs::read(&control);
        eprintln!("B4 unsigned={unsigned} {foreign_evidence}; control_status={control_status:?}; control_marker={control_bytes:?}");
        assert!(
            control_status.success(),
            "unsigned={unsigned}; control_marker={control_bytes:?}"
        );
        let control_bytes = control_bytes.unwrap();
        assert_eq!(control_bytes, if unsigned { vec![] } else { vec![b'X'] });
        // This is the actual prelaunch replacement boundary: capture has
        // completed; spawn intentionally resolves the now-replaced path.
        // The kernel must deny its code hash BEFORE ANY userspace executes.
        std::fs::rename(&replacement, &executable).unwrap();
        let mut refused = image
            .spawn(&[marker.to_str().unwrap()])
            .expect("observe the kernel-refused owned process");
        let status = finish(&mut refused).await;
        // Read BEFORE asserting the signal: exit0 alone cannot tell whether
        // original O79, native replacement X88, or the script actually ran.
        let constrained_bytes = std::fs::read(&marker);
        let evidence = format!("unsigned={unsigned}; original_requirement={original_requirement:?}; original_cdhash={original_hash}; {foreign_evidence}; control_marker={control_bytes:?}; constrained_marker={constrained_bytes:?}; constrained_status={status:?}");
        eprintln!("B4 substitution result: {evidence}");
        assert_eq!(status.signal(), Some(libc::SIGKILL), "{evidence}");
        assert!(!marker.exists(), "{evidence}");
    }
}
#[tokio::test]
async fn captured_task_token_force_kills_and_wait_reaps_only_the_owned_child() {
    let image = image::Image::capture(Path::new("/bin/sleep"), "anchor apple").unwrap();
    let mut child = image.spawn(&["30"]).unwrap();
    let pid = child.id().unwrap() as i32;
    let birth = SystemProcesses::default().process(pid).unwrap();
    child.start_kill().unwrap();
    assert!(!finish(&mut child).await.success());
    assert!(child.id().is_none());
    reaped(pid, birth).await;
    child.start_kill().unwrap();
}
#[tokio::test]
async fn dropping_the_owned_task_kills_it_without_a_blocking_wait_thread() {
    let image = image::Image::capture(Path::new("/bin/sleep"), "anchor apple").unwrap();
    let child = image.spawn(&["30"]).unwrap();
    let pid = child.id().unwrap() as i32;
    let birth = SystemProcesses::default().process(pid).unwrap();
    drop(child);
    reaped(pid, birth).await;
}
#[test]
fn unknown_hash_lengths_and_damaged_serializations_have_no_launch_fallback() {
    for length in [0, 19, 21, 32] {
        assert!(native::constraint(&vec![0; length]).is_err());
    }
    let valid = native::constraint(&[0; 20]).unwrap();
    assert_eq!(valid.len(), 82);
    let mut bad = valid.to_vec();
    bad[0] ^= 1;
    assert!(native::serialized_constraint(&bad).is_err());
    assert!(native::serialized_constraint(&bad[..81]).is_err());
}
#[tokio::test]
#[ignore = "manual read-only launch of this computer's installed signed Devin CLI"]
async fn installed_signed_devin_launches_with_the_captured_constraint_and_exact_task_token() {
    let runtime =
        crate::devin_dispatch::runtime::locate(Path::new("/nonexistent-user-home")).unwrap();
    let image = Image::prepare(&runtime).unwrap();
    let mut child = image.spawn(&["--version"]).unwrap();
    let mut output = String::new();
    tokio::time::timeout(
        Duration::from_secs(10),
        child.stdout.as_mut().unwrap().read_to_string(&mut output),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(finish(&mut child).await.success());
    assert!(output.starts_with("devin "));
}
#[tokio::test]
#[ignore = "manual owned signed Devin --version child; exact-token force-kill only"]
async fn installed_signed_devin_can_be_force_killed_by_its_exact_task_token() {
    let runtime =
        crate::devin_dispatch::runtime::locate(Path::new("/nonexistent-user-home")).unwrap();
    let image = Image::prepare(&runtime).unwrap();
    let mut killed = false;
    // --version may finish before the parent can signal. The small retry
    // bound is a failure guard, never permission to signal a looked-up PID.
    for _ in 0..3 {
        let mut child = image.spawn(&["--version"]).unwrap();
        child.start_kill().unwrap();
        if finish(&mut child).await.signal() == Some(libc::SIGKILL) {
            killed = true;
            break;
        }
    }
    assert!(
        killed,
        "owned signed child must be killed through its exact token"
    );
}
