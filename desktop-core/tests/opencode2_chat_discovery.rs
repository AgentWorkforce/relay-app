//! An OpenCode 2 chat a person started is found the way an OpenCode 1 chat
//! is: Agent Relay's global plugin, which an OpenCode 2.5.1 TUI loads,
//! writes the same `<runtime>/<pid>.json` record beside its socket. The
//! record below has the exact shape OpenCode 2.5.1 produced on macOS. The
//! process is synthetic; no OpenCode, account or network is used.
#![cfg(unix)]

use agent_relay_node::relay::opencode::{discover, OpenCodeConfig};
use agent_relay_node::relay::process::{FakeProcess, FakeProcesses};
use agent_relay_node::relay::store::SessionKind;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

const PID: i32 = 4210;
const SESSION: &str = "ses_d47bebae1ffeEQOa6R85boxrLG";

fn uid() -> u32 {
    agent_relay_node::relay::peer::current_uid()
}

struct Runtime {
    _dir: tempfile::TempDir,
    config: OpenCodeConfig,
    _listener: std::os::unix::net::UnixListener,
}

/// A private runtime holding one OpenCode 2.5.1 plugin record and its socket.
fn runtime(record_pid: i32) -> Runtime {
    let dir = tempfile::tempdir().unwrap();
    let runtime = dir.path().join("rt");
    std::fs::create_dir(&runtime).unwrap();
    std::fs::set_permissions(&runtime, std::fs::Permissions::from_mode(0o700)).unwrap();
    let socket = runtime.join(format!("{PID}.sock"));
    let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    let project = dir.path().join("proj");
    std::fs::create_dir(&project).unwrap();
    let record = serde_json::json!({
        "version": 999,
        "pid": record_pid,
        "socket": socket.to_str().unwrap(),
        "directory": project.to_str().unwrap(),
        "sessions": [{
            "id": SESSION,
            "title": "",
            "directory": project.to_str().unwrap(),
            "updated": 1798387620867_i64
        }]
    });
    let path = runtime.join(format!("{PID}.json"));
    std::fs::write(&path, serde_json::to_vec(&record).unwrap()).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    Runtime {
        config: OpenCodeConfig {
            config_dir: dir.path().join("config/opencode"),
            data_dir: dir.path().join("data/opencode"),
            runtime,
        },
        _dir: dir,
        _listener: listener,
    }
}

/// Homebrew's OpenCode 2.5.1, the executable a TUI runs as.
fn opencode2(table: &FakeProcesses, executable: &Path) {
    table.insert(
        PID,
        FakeProcess {
            parent: 1,
            uid: uid(),
            start: 21,
            executable: Some(executable.to_path_buf()),
            arguments: vec!["opencode".into(), "/private/tmp/proj".into()],
            ..Default::default()
        },
    );
}

#[test]
fn an_opencode_2_tui_chat_is_discovered_as_an_open_opencode_session() {
    let runtime = runtime(PID);
    let table = FakeProcesses::default();
    opencode2(&table, Path::new("/opt/homebrew/Cellar/opencode/2.5.1/bin/opencode"));
    let rows = discover(&runtime.config, &table, uid());
    assert_eq!(rows.len(), 1, "{rows:?}");
    let row = &rows[0];
    assert_eq!(row.target.kind, SessionKind::OpenCodeOpen);
    assert_eq!(row.target.id, SESSION);
    assert!(row.target.is_valid());
    assert!(row.live);
}

#[test]
fn an_opencode_2_record_naming_another_process_is_not_a_chat() {
    let runtime = runtime(PID + 1);
    let table = FakeProcesses::default();
    opencode2(&table, Path::new("/opt/homebrew/Cellar/opencode/2.5.1/bin/opencode"));
    assert!(discover(&runtime.config, &table, uid()).is_empty());
}

#[test]
fn a_record_held_by_a_process_that_is_not_opencode_is_not_a_chat() {
    let runtime = runtime(PID);
    let table = FakeProcesses::default();
    opencode2(&table, Path::new("/usr/bin/node"));
    assert!(discover(&runtime.config, &table, uid()).is_empty());
}
