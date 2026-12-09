//! Windows command/shim/job coverage using this test executable as the fake
//! provider. No installed provider, shell interpreter or account is invoked.

use super::*;

const FIXTURE: &str = "skip_panel::local::windows_tests::fixture";
const MODE: &str = "LOCAL_PROVIDER_TEST_MODE";

#[test]
fn fixture() {
    let Ok(mode) = std::env::var(MODE) else {
        return;
    };
    match mode.as_str() {
        "echo" => {
            let mut input = String::new();
            std::io::Read::read_to_string(&mut std::io::stdin(), &mut input).unwrap();
            println!(
                "\n{}",
                serde_json::json!({"input":input,"relay_key":std::env::var("AGENT_RELAY_WORKSPACE_KEY").ok()})
            );
        }
        "spawn" => {
            let child = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", FIXTURE, "--nocapture"])
                .env(MODE, "wait")
                .spawn()
                .unwrap();
            std::fs::write(
                std::env::var("LOCAL_PROVIDER_TEST_PID").unwrap(),
                child.id().to_string(),
            )
            .unwrap();
            std::thread::sleep(Duration::from_secs(30));
        }
        "wait" => std::thread::sleep(Duration::from_secs(30)),
        _ => panic!("unknown fake mode"),
    }
}

fn configured(dir: &Path) -> Local {
    let env = BTreeMap::from([
        ("PATH".into(), std::env::var("PATH").unwrap_or_default()),
        (
            "SystemRoot".into(),
            std::env::var("SystemRoot").unwrap_or_default(),
        ),
        (
            "AGENT_RELAY_WORKSPACE_KEY".into(),
            "synthetic-not-for-child".into(),
        ),
    ]);
    Local::new(env, dir, dir)
}

fn arguments() -> Vec<String> {
    ["--exact", FIXTURE, "--nocapture"]
        .into_iter()
        .map(str::to_string)
        .collect()
}

#[tokio::test]
async fn native_cmd_shim_with_spaces_runs_directly_and_keeps_stdin_literal() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("provider & space");
    std::fs::create_dir(&folder).unwrap();
    std::fs::copy(
        std::env::current_exe().unwrap(),
        folder.join("fake provider.exe"),
    )
    .unwrap();
    let shim = folder.join("claude.cmd");
    // A shell would execute this first line. shim_target instead resolves
    // the native executable and never invokes cmd.exe.
    std::fs::write(&shim, "@exit /b 91\r\n\"%~dp0fake provider.exe\" %*\r\n").unwrap();
    let local = configured(dir.path());
    let mut command = local.command(&shim, &arguments(), true).unwrap();
    command.env(MODE, "echo");
    let input = "literal & | > %PATH% $(never-run)";
    let mut output = None;
    let finished = run(
        command,
        Some(input.into()),
        Duration::from_secs(10),
        &AtomicBool::new(false),
        |line| {
            if let Ok(value) = serde_json::from_str::<Value>(line.trim()) {
                output = Some(value);
            }
        },
    )
    .await
    .unwrap();
    assert!(finished.success);
    let output = output.unwrap();
    assert_eq!(output["input"], input);
    assert!(output["relay_key"].is_null());
}

#[test]
fn unsupported_and_recursive_batch_shims_are_refused_before_a_process_starts() {
    let dir = tempfile::tempdir().unwrap();
    let local = configured(dir.path());
    for (name, body) in [
        ("unknown.cmd", "@echo off\r\n"),
        ("unknown.BAT", "@echo off\r\n"),
        ("recursive.cmd", "\"%~dp0recursive.cmd\" %*\r\n"),
    ] {
        let path = dir.path().join(name);
        std::fs::write(&path, body).unwrap();
        let error = match local.command(&path, &arguments(), true) {
            Err(error) => error,
            Ok(_) => panic!("a batch interpreter could have been started for {name}"),
        };
        assert_eq!(error.kind(), std::io::ErrorKind::Unsupported);
    }
}

#[tokio::test]
async fn cancellation_and_timeout_end_the_windows_job_descendant() {
    for cancelled in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let pid_file = dir.path().join("child-pid");
        let local = configured(dir.path());
        let mut command = local
            .command(&std::env::current_exe().unwrap(), &arguments(), false)
            .unwrap();
        command
            .env(MODE, "spawn")
            .env("LOCAL_PROVIDER_TEST_PID", &pid_file);
        let cancel = Arc::new(AtomicBool::new(false));
        let changed = cancel.clone();
        let asked = tokio::spawn(async move {
            run(command, None, Duration::from_secs(5), &cancel, |_| {}).await
        });
        let mut pid = None;
        for _ in 0..400 {
            pid = std::fs::read_to_string(&pid_file)
                .ok()
                .and_then(|text| text.parse::<i32>().ok());
            if pid.is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let pid = pid.expect("fake provider did not start a descendant");
        if cancelled {
            changed.store(true, Ordering::SeqCst);
        }
        let result = asked.await.unwrap();
        assert!(matches!(
            (&result, cancelled),
            (Err(Stop::Cancelled), true) | (Err(Stop::TimedOut), false)
        ));
        for _ in 0..200 {
            if !agent_relay_node::platform::process::exists(pid) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert!(!agent_relay_node::platform::process::exists(pid));
    }
}
