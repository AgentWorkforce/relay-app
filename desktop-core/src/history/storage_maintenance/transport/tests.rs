use super::*;
use std::{os::unix::fs::PermissionsExt, time::Instant};

#[test]
fn owned_child() {
    let Ok(mode) = std::env::var("SNAPSHOT_TRANSPORT_TEST") else {
        return;
    };
    if mode == "large" {
        println!("{}", "x".repeat(17 * 1024));
        return;
    }
    let root = PathBuf::from(mode);
    let signals = Signals::new().unwrap();
    fs::write(root.join("ready"), b"ready").unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while !signals.cancelled() {
        assert!(
            Instant::now() < deadline,
            "owned child did not receive cancellation"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    fs::write(root.join("exited"), b"closed").unwrap();
}

fn command(home: &Path, mode: &str) -> Command {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command.args([
        "--exact",
        "history::storage_maintenance::transport::tests::owned_child",
        "--nocapture",
    ]);
    configure_isolation(&mut command, home).unwrap();
    command.env("SNAPSHOT_TRANSPORT_TEST", mode);
    command
}

#[test]
fn cancellation_waits_for_only_the_owned_child_and_does_not_accept_a_late_success() {
    let target = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("target");
    let root = tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in(target)
        .unwrap();
    let started = Instant::now();
    let cancelled =
        || root.path().join("ready").exists() || started.elapsed() > Duration::from_secs(2);
    assert!(matches!(
        wait_with(
            command(root.path(), root.path().to_str().unwrap()),
            &cancelled
        ),
        Err(Refusal::Cancelled)
    ));
    assert!(root.path().join("ready").exists());
    assert_eq!(
        fs::read(root.path().join("exited")).unwrap(),
        b"closed",
        "wait must reap after the owned child handles its signal"
    );
}

#[test]
fn oversized_child_stdout_cannot_be_a_receipt() {
    let target = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("target");
    let root = tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in(target)
        .unwrap();
    assert!(matches!(
        wait_with(command(root.path(), "large"), &|| false),
        Err(Refusal::ReceiptFailed)
    ));
}
