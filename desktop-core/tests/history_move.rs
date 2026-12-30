//! A collector started from a terminal has no supervisor. When its workspace's
//! History moves, it hands over to a new collector that uploads there.
use agent_relay_desktop_core::history::cloud;
use agent_relay_desktop_core::history::delivery::{self, DeliveryJobConfig, ExportSelection};
use agent_relay_desktop_core::history::destination;
use serde_json::{json, Value};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    path::Path,
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

/// The collector the test started, and the one that took over from it.
struct Collectors<'a>(Child, &'a Path);
impl Drop for Collectors<'_> {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
        if let Some(startup_id) = read(self.1, "runtime.json")["startup_id"].as_str() {
            let stop = json!({ "startup_id": startup_id }).to_string();
            let _ = fs::write(self.1.join("stop.json"), stop);
        }
        let started = Instant::now();
        while read(self.1, "runtime.json")["ready"] == true
            && started.elapsed() < Duration::from_secs(20)
        {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

fn read(directory: &Path, name: &str) -> Value {
    fs::read(directory.join(name))
        .ok()
        .and_then(|data| serde_json::from_slice(&data).ok())
        .unwrap_or_default()
}

type Asked = Arc<Mutex<Vec<String>>>;

/// Answers every request with `answer(line)`, its `METHOD path`.
fn serve(answer: impl Fn(&str) -> (u16, Value) + Send + 'static) -> (String, Asked) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let asked = Asked::default();
    let log = asked.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut request = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            let _ = request.read_line(&mut line);
            let line = line
                .rsplit_once(' ')
                .map_or("", |(line, _)| line)
                .to_owned();
            let mut length = 0;
            loop {
                let mut header = String::new();
                if request.read_line(&mut header).unwrap_or(0) < 3 {
                    break;
                }
                let header = header.to_ascii_lowercase();
                if let Some(value) = header.strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap_or(0);
                }
            }
            let _ = request.take(length).read_to_end(&mut Vec::new());
            let (status, body) = answer(&line);
            log.lock().unwrap().push(line);
            let body = body.to_string();
            let _ = write!(
                stream,
                "HTTP/1.1 {status} Answer\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    (url, asked)
}

#[test]
fn a_collector_without_a_supervisor_restarts_at_the_new_history() {
    let home = tempfile::tempdir().unwrap();
    let directory = home.path().join("probe");
    fs::create_dir(&directory).unwrap();
    let (old, _) = serve(|_| (410, json!({"error": "gone"})));
    let (new, uploads) = serve(|_| (503, json!({"error": "starting"})));
    let named = new.clone();
    let (site, _) = serve(move |line| {
        if line.ends_with("/relayhistory/origin") {
            (200, json!({ "origin": named }))
        } else if line.ends_with("/relayhistory/session") {
            let session = json!({
                "baseUrl": named, "orgId": "org", "workspaceId": "workspace",
                "accessToken": "rth_at_new", "refreshToken": "rth_rt_new",
                "accessTokenExpiresAt": "2999-01-01T00:00:00Z", "scopes": ["rth:sync"],
            });
            (200, session)
        } else if line.ends_with("/auth/whoami") {
            (200, json!({"user": {"id": "account"}}))
        } else {
            (404, json!({"error": "history_upload_direct_off"}))
        }
    });

    let claude = home.path().join(".claude/projects/project");
    fs::create_dir_all(&claude).unwrap();
    let row = json!({
        "type": "user", "uuid": "one", "sessionId": "session", "cwd": "/tmp/project",
        "timestamp": "2026-01-01T00:00:00.000Z",
        "message": {"role": "user", "content": "Fix it"},
    });
    fs::write(claude.join("session.jsonl"), format!("{row}\n")).unwrap();
    let conn = delivery::open_db(&directory.join("history.db")).unwrap();
    let job = delivery::create_job(
        &conn,
        &DeliveryJobConfig {
            destination_id: "relayhistory".into(),
            instance_id: "teams-probe".into(),
            account_id: destination::account_id("org", Some("workspace")),
            mapping_version: destination::MAPPING_VERSION.into(),
            selection: ExportSelection {
                all_sources: true,
                kinds: vec!["history".into(), "session_event".into(), "session".into()],
                ..Default::default()
            },
            limits: Default::default(),
        },
        0,
    )
    .unwrap();
    let config = json!({
        "version": 1, "site_url": site, "account_id": "account", "org_id": "org",
        "workspace_id": "workspace", "history_url": old,
        "delivery_account": job.config.account_id, "job_id": job.job_id,
        "include_existing": true, "sharing_mode": "all",
        "acknowledge_uninspected_schedules": true,
    });
    fs::write(directory.join("config.json"), config.to_string()).unwrap();
    // The only test in this binary, so nothing else reads the variable.
    std::env::set_var("RELAYHISTORY_HOME", &directory);
    cloud::save_auth(&cloud::StoredAuth {
        base_url: old,
        access_token: "rth_at_old".into(),
        refresh_token: Some("rth_rt_old".into()),
        org_id: Some("org".into()),
        workspace_id: Some("workspace".into()),
        ..Default::default()
    })
    .unwrap();

    let _collectors = Collectors(
        Command::new(env!("CARGO_BIN_EXE_agent-relay-desktop-probe"))
            .env("HOME", home.path())
            .env("USERPROFILE", home.path())
            .env("CLAUDE_CONFIG_DIR", home.path().join(".claude"))
            .env("CODEX_HOME", home.path().join(".codex"))
            .env("GROK_HOME", home.path().join(".grok"))
            .env("OPENCODE_DB", home.path().join("opencode.db"))
            .env("CLOUD_API_ACCESS_TOKEN", "cld_at_person")
            .args(["run", "--directory"])
            .arg(&directory)
            .args(["--startup-id", "first"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
        &directory,
    );
    let started = Instant::now();
    loop {
        let runtime = read(&directory, "runtime.json");
        let uploading = uploads
            .lock()
            .unwrap()
            .iter()
            .any(|line| line == "POST /v1/delivery/batches");
        if runtime["startup_id"] != "first" && runtime["ready"] == true && uploading {
            break;
        }
        assert!(
            started.elapsed() < Duration::from_secs(60),
            "no collector took over at the new history: {runtime}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(read(&directory, "config.json")["history_url"], new);
    assert!(!directory.join("sharing-change.json").exists());
}
