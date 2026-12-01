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
    if mode == "success" {
        println!("synthetic-transport-success");
        return;
    }
    if let Some(root) = mode.strip_prefix("stubborn:") {
        let root = PathBuf::from(root);
        let _signals = Signals::new().unwrap();
        fs::write(root.join("ready"), b"ready").unwrap();
        let until = Instant::now() + Duration::from_secs(5);
        // Deliberately ignore the cooperative flag, but never outlive this
        // private synthetic test if the escalation regression is broken.
        while Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
        fs::write(root.join("survived-grace"), b"not-killed").unwrap();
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

#[test]
fn parent_cancel_after_observed_child_exit_does_not_mask_success() {
    let target = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("target");
    let root = tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in(target)
        .unwrap();
    let flag = Arc::new(AtomicBool::new(false));
    let late = flag.clone();
    let mut options = WaitOptions::standard();
    options.after_observed_exit = Some(Box::new(move || late.store(true, Ordering::Relaxed)));
    let output = wait_with_options(
        command(root.path(), "success"),
        &|| flag.load(Ordering::Relaxed),
        options,
    )
    .unwrap();
    assert!(flag.load(Ordering::Relaxed));
    assert!(output.status.success());
    assert!(String::from_utf8(output.stdout)
        .unwrap()
        .contains("synthetic-transport-success"));
    assert!(output.stderr.is_empty());
}

#[test]
fn uncooperative_owned_child_is_killed_after_grace_and_reaped() {
    let target = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("target");
    let root = tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in(target)
        .unwrap();
    let mut options = WaitOptions::standard();
    options.cancel_grace = Duration::from_millis(50);
    assert!(matches!(
        wait_with_options(
            command(root.path(), &format!("stubborn:{}", root.path().display())),
            &|| root.path().join("ready").exists(),
            options
        ),
        Err(Refusal::Cancelled)
    ));
    assert!(root.path().join("ready").exists());
    assert!(!root.path().join("survived-grace").exists());
    // Absence of the fallback witness proves termination before its5s exit;
    // no timing claim includes runner/binary-launch scheduling delay.
}
