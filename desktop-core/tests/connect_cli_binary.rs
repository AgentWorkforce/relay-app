//! The shipped probe selects an older room once, then runs the older client.
#![cfg(unix)]

use agent_relay_node::{
    platform,
    relay::{outbound, peer},
};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    os::unix::net::UnixListener,
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

const PROBE: &str = env!("CARGO_BIN_EXE_agent-relay-desktop-probe");

#[test]
fn older_room_selection_survives_the_probe_reexec() {
    let home = tempfile::Builder::new()
        .prefix("connect-binary-")
        .tempdir_in("/tmp")
        .unwrap();
    let old = "a".repeat(43);
    let control = "00000000-0000-0000-0000-000000000001";
    let private = home
        .path()
        .join(".agentworkforce/connect-cli/com.agentrelay.desktop.connect");
    let socket = outbound::default_socket(
        &|key| (key == "TMPDIR").then(|| home.path().to_string_lossy().into_owned()),
        &private,
        peer::current_uid(),
    );
    platform::fs::create_private_dir_all(socket.parent().unwrap()).unwrap();
    let listener = UnixListener::bind(&socket).unwrap();
    listener.set_nonblocking(true).unwrap();
    let pointer = outbound::pointer_directory(home.path()).join("relay-socket");
    platform::fs::create_private_dir_all(pointer.parent().unwrap()).unwrap();
    fs::write(&pointer, socket.to_string_lossy().as_bytes()).unwrap();

    let state_root = home.path().join(".agentworkforce/desktop/control-connect");
    platform::fs::create_private_dir_all(&state_root).unwrap();
    let state_key = format!("{:x}", Sha256::digest(b"target-session"));
    platform::fs::write_private(
        &state_root.join(format!("{state_key}.json")),
        &serde_json::to_vec(&json!({
            "site":"https://control.example",
            "room":control,
            "link":format!("https://control.example/connect/{control}"),
            "role":"guest",
            "token":"private-seat",
            "join_key":null,
            "expires_at":"2099-01-01T00:00:00Z"
        }))
        .unwrap(),
    )
    .unwrap();

    let seen = Arc::new(Mutex::new(Vec::new()));
    let stop = Arc::new(AtomicBool::new(false));
    let deny_whoami = Arc::new(AtomicBool::new(false));
    let live_room = Arc::new(Mutex::new(old.clone()));
    let worker = {
        let seen = Arc::clone(&seen);
        let stop = Arc::clone(&stop);
        let deny_whoami = Arc::clone(&deny_whoami);
        let live_room = Arc::clone(&live_room);
        std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(20);
            while !stop.load(Ordering::Relaxed) && Instant::now() < deadline {
                let Ok((stream, _)) = listener.accept() else {
                    std::thread::sleep(Duration::from_millis(5));
                    continue;
                };
                stream.set_nonblocking(false).unwrap();
                let mut reader = BufReader::new(stream);
                let mut first = String::new();
                reader.read_line(&mut first).unwrap();
                let path = first.split_whitespace().nth(1).unwrap_or("").to_owned();
                let mut size = 0;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" || line == "\n" {
                        break;
                    }
                    if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        size = value.trim().parse::<usize>().unwrap();
                    }
                }
                let mut body = vec![0; size];
                reader.read_exact(&mut body).unwrap();
                seen.lock().unwrap().push(path.clone());
                let data = match path.as_str() {
                    "/whoami" if deny_whoami.load(Ordering::Relaxed) => json!({}),
                    "/whoami" => json!({"session_id":"target-session"}),
                    "/connect/ready" => json!({"ready":true}),
                    "/connect/local-state" => json!({"active":true}),
                    "/connect/status" => json!({
                        "connect_id":live_room.lock().unwrap().clone(),
                        "expires_at":"2099-01-01T00:00:00Z"
                    }),
                    "/connect/send" => json!({"sent":true}),
                    "/connect/leave" => json!({"left":true}),
                    other => panic!("unexpected mock core route: {other}"),
                };
                let answer = json!({"ok":true,"data":data}).to_string();
                write!(
                    reader.get_mut(),
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                    answer.len()
                )
                .unwrap();
            }
        })
    };

    let run = |args: &[&str], text: &str| {
        let mut child = Command::new(PROBE)
            .env_clear()
            .env("HOME", home.path())
            .env("TMPDIR", home.path())
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(text.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    };

    let selected = run(&["connect", "--room", &old, "status"], "");
    assert!(selected.status.success(), "{selected:?}");
    assert!(String::from_utf8_lossy(&selected.stdout).contains(&old));
    let key = "relay-connect-request:0123456789abcdef0123456789abcdef0123456789abcdef";
    let sent = run(
        &["connect", "--room", &old, "send", "--idempotency-key", key],
        "older room text",
    );
    assert!(sent.status.success(), "{sent:?}");
    let ambiguous = run(
        &["connect", "send", "--idempotency-key", key],
        "ambiguous text",
    );
    assert_eq!(ambiguous.status.code(), Some(5), "{ambiguous:?}");
    let unknown = run(
        &[
            "connect",
            "--room",
            "unknown",
            "send",
            "--idempotency-key",
            key,
        ],
        "unknown room text",
    );
    assert_eq!(unknown.status.code(), Some(5), "{unknown:?}");
    let wrong_session = run(
        &["connect", "--session", "other-session", "send"],
        "wrong room text",
    );
    assert_eq!(wrong_session.status.code(), Some(4), "{wrong_session:?}");
    let wrong_leave = run(&["connect", "--session", "other-session", "leave"], "");
    assert_eq!(wrong_leave.status.code(), Some(4), "{wrong_leave:?}");
    deny_whoami.store(true, Ordering::Relaxed);
    let unknown_session = run(&["connect", "send"], "unverified room text");
    assert_eq!(
        unknown_session.status.code(),
        Some(2),
        "{unknown_session:?}"
    );
    let requests = seen.lock().unwrap();
    assert_eq!(
        requests
            .iter()
            .filter(|path| path.as_str() == "/connect/send")
            .count(),
        1
    );
    assert!(!requests.iter().any(|path| path == "/connect/leave"));
    drop(requests);
    deny_whoami.store(false, Ordering::Relaxed);
    let leave = run(&["connect", "--room", &old, "leave"], "");
    assert!(leave.status.success(), "{leave:?}");
    assert!(seen
        .lock()
        .unwrap()
        .iter()
        .any(|path| path == "/connect/leave"));
    // A hand-set marker must still match the current session and the older
    // core's live room. Changing that room between passes never sends text.
    *live_room.lock().unwrap() = "b".repeat(43);
    let mut hash = Sha256::new();
    hash.update("status".len().to_le_bytes());
    hash.update(b"status");
    let marker = json!({
        "session":"target-session",
        "room":old,
        "arguments_hash":format!("{:x}", hash.finalize())
    })
    .to_string();
    let hand_set = Command::new(PROBE)
        .env_clear()
        .env("HOME", home.path())
        .env("TMPDIR", home.path())
        .env("AGENT_RELAY_PROBE_DIRECT_OLDER_CONNECT", marker)
        .args(["connect", "status"])
        .output()
        .unwrap();
    assert_eq!(hand_set.status.code(), Some(5), "{hand_set:?}");
    stop.store(true, Ordering::Relaxed);
    worker.join().unwrap();
}

#[test]
fn an_extended_older_room_still_blocks_an_unqualified_send() {
    let home = tempfile::Builder::new()
        .prefix("connect-expiry-")
        .tempdir_in("/tmp")
        .unwrap();
    let old = "e".repeat(43);
    let control = "00000000-0000-0000-0000-000000000002";
    let state_root = home.path().join(".agentworkforce/desktop/control-connect");
    platform::fs::create_private_dir_all(&state_root).unwrap();
    let key = format!("{:x}", Sha256::digest(b"target-session"));
    platform::fs::write_private(
        &state_root.join(format!("{key}.json")),
        &serde_json::to_vec(&json!({
            "site":"https://control.example",
            "room":control,
            "link":format!("https://control.example/connect/{control}"),
            "role":"guest",
            "token":"private-seat",
            "join_key":null,
            "expires_at":"2099-01-01T00:00:00Z"
        }))
        .unwrap(),
    )
    .unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let site = format!("http://{}", listener.local_addr().unwrap());
    let private = home
        .path()
        .join(".agentworkforce/connect-cli/com.agentrelay.desktop.connect");
    platform::fs::create_private_dir_all(&private).unwrap();
    platform::fs::write_private(
        &private.join("connect-sessions.json"),
        &serde_json::to_vec(&json!({
            "version":1,
            "sessions":[{"target":{"id":"target-session"},"connect_id":old,
                "expires_at":"2000-01-01T00:00:00Z","cloud_site":site}]
        }))
        .unwrap(),
    )
    .unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let worker = {
        let stop = Arc::clone(&stop);
        std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(10);
            while !stop.load(Ordering::Relaxed) && Instant::now() < deadline {
                let Ok((mut stream, _)) = listener.accept() else {
                    std::thread::sleep(Duration::from_millis(5));
                    continue;
                };
                stream.set_nonblocking(false).unwrap();
                let mut request = [0u8; 1024];
                stream.read(&mut request).unwrap();
                let body = r#"{"status":"active"}"#;
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
        })
    };
    let mut child = Command::new(PROBE)
        .env_clear()
        .env("HOME", home.path())
        .env("TMPDIR", home.path())
        .args(["connect", "--session", "target-session", "send"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"text").unwrap();
    let output = child.wait_with_output().unwrap();
    stop.store(true, Ordering::Relaxed);
    worker.join().unwrap();
    assert_eq!(output.status.code(), Some(5), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("ambiguous_room"));
}

#[test]
fn ended_control_seat_does_not_force_create_when_capability_is_missing() {
    let home = tempfile::Builder::new()
        .prefix("connect-create-")
        .tempdir_in("/tmp")
        .unwrap();
    let desktop = home.path().join(".agentworkforce/desktop");
    platform::fs::create_private_dir_all(&desktop).unwrap();
    let rpc = UnixListener::bind(desktop.join("core.sock")).unwrap();
    rpc.set_nonblocking(true).unwrap();
    let rpc_worker = std::thread::spawn(move || {
        let started = Instant::now();
        let stream = loop {
            match rpc.accept() {
                Ok((stream, _)) => break stream,
                Err(_) if started.elapsed() < Duration::from_secs(10) => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(error) => panic!("capability was not checked: {error}"),
            }
        };
        stream.set_nonblocking(false).unwrap();
        let mut reader = BufReader::new(stream);
        for (id, method) in [(1, "hello"), (2, "connect.capabilities")] {
            let mut request = String::new();
            reader.read_line(&mut request).unwrap();
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(&request).unwrap()["method"],
                method
            );
            writeln!(
                reader.get_mut(),
                "{}",
                json!({"jsonrpc":"2.0","id":id,"result":{}})
            )
            .unwrap();
        }
    });
    let old = UnixListener::bind(desktop.join("old.sock")).unwrap();
    fs::write(
        desktop.join("relay-socket"),
        desktop.join("old.sock").to_string_lossy().as_bytes(),
    )
    .unwrap();
    let old_worker = std::thread::spawn(move || {
        let (mut stream, _) = old.accept().unwrap();
        let mut request = [0u8; 1024];
        stream.read(&mut request).unwrap();
        let body = r#"{"ok":true,"data":{"session_id":"target-session"}}"#;
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
    });
    let state_root = desktop.join("control-connect");
    platform::fs::create_private_dir_all(&state_root).unwrap();
    let key = format!("{:x}", Sha256::digest(b"target-session"));
    let room = "00000000-0000-0000-0000-000000000003";
    platform::fs::write_private(
        &state_root.join(format!("{key}.json")),
        &serde_json::to_vec(&json!({
            "site":"https://control.example",
            "room":room,
            "link":format!("https://control.example/connect/{room}"),
            "role":"guest",
            "token":null,
            "join_key":null,
            "expires_at":"2000-01-01T00:00:00Z"
        }))
        .unwrap(),
    )
    .unwrap();
    let output = Command::new(PROBE)
        .env_clear()
        .env("HOME", home.path())
        .env("TMPDIR", home.path())
        .args(["connect", "create", "--task", ""])
        .output()
        .unwrap();
    rpc_worker.join().unwrap();
    old_worker.join().unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("task must contain"));
}
