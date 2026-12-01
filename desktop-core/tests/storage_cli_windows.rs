//! Windows must refuse before inspecting or creating any maintenance path.
#![cfg(windows)]

use serde_json::{json, Value};
use std::process::Command;

#[test]
fn snapshot_copy_refuses_unsupported_platform_before_creating_missing_paths() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("missing-source");
    let reset = root.path().join("missing-reset");
    let output = root.path().join("missing-output");
    // Keep the runner's loader environment. This route must return before
    // app/profile/account/provider startup; explicit paths all remain absent.
    let response = Command::new(env!("CARGO_BIN_EXE_agent-relay-desktop-probe"))
        .args(["storage", "snapshot-copy", "--source-dir"])
        .arg(&source)
        .arg("--reset-root")
        .arg(&reset)
        .arg("--output-dir")
        .arg(&output)
        .args([
            "--expected-scope-sha256",
            &"a".repeat(64),
            "--max-source-bytes",
            "1",
            "--max-wal-bytes",
            "1",
            "--min-free-bytes",
            "1",
            "--max-steps",
            "1",
            "--max-duration-ms",
            "1",
        ])
        .output()
        .unwrap();
    assert_eq!(response.status.code(), Some(1));
    assert!(response.stderr.is_empty());
    assert_eq!(
        serde_json::from_slice::<Value>(&response.stdout).unwrap(),
        json!({"protocol":1,"phase":"refused","refusal":"unsupported_platform"})
    );
    assert!(!source.exists());
    assert!(!reset.exists());
    assert!(!output.exists());
    assert!(!root.path().join("missing-output.incomplete").exists());
    assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 0);
}
