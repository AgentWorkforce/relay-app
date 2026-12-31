use super::*;
use agent_relay_desktop_core::history::{delivery_status, destination};
use rusqlite::{config::DbConfig, Connection, OpenFlags};

const SESSION: &str = "20000000-0000-4000-8000-000000000001";

#[test]
fn source_fixture_worker() {
    let Ok(root) = std::env::var("SNAPSHOT_PUBLIC_CLI_ROOT") else {
        return;
    };
    std::env::remove_var("SNAPSHOT_PUBLIC_CLI_ROOT");
    let root = PathBuf::from(root);
    let target = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("target");
    assert!(root.starts_with(&target));
    assert!(!root.is_symlink());
    assert_eq!(
        fs::read(root.join("synthetic-fixture")).unwrap(),
        b"public-snapshot-fixture-only"
    );
    let reset = root.join("state");
    let source = reset.join("probe/synthetic-source");
    let history = source.join("history.db");
    let queue = delivery::open_db(&history).unwrap();
    let evidence =
        Connection::open_with_flags(&history, OpenFlags::SQLITE_OPEN_READ_WRITE).unwrap();
    for db in [&queue, &evidence] {
        db.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)
            .unwrap();
    }
    let store =
        ai_hist::SessionStore::open(ai_hist::StoreOptions::default().db_path(&history)).unwrap();
    assert_eq!(store.roots().home, source);
    let project = source.join(".claude/projects/synthetic-snapshot");
    fs::create_dir_all(&project).unwrap();
    let transcript = project.join(format!("{SESSION}.jsonl"));
    fs::write(&transcript, format!("{}\n{}\n",
        json!({"type":"user","uuid":"synthetic-user","sessionId":SESSION,"cwd":"/synthetic/project","timestamp":"2026-01-01T00:00:00Z","message":{"role":"user","content":"Synthetic snapshot prompt"}}),
        json!({"type":"assistant","uuid":"synthetic-assistant","parentUuid":"synthetic-user","sessionId":SESSION,"cwd":"/synthetic/project","timestamp":"2026-01-01T00:00:01Z","message":{"id":"synthetic-message","role":"assistant","model":"synthetic-model","content":[{"type":"text","text":"Synthetic snapshot answer"}]}}))).unwrap();
    store
        .hydrate(
            &ai_hist::SessionRef::path(ai_hist::Source::Claude, &transcript),
            ai_hist::HydrateOptions::default().include_related(false),
        )
        .unwrap();
    let read = store
        .session(
            &ai_hist::SessionRef::id(ai_hist::Source::Claude, SESSION),
            ai_hist::SessionQuery::default(),
        )
        .unwrap()
        .unwrap();
    assert_eq!(read.messages.len(), 2);
    drop(store);
    let account = destination::account_id("synthetic-org", Some("synthetic-workspace"));
    let job = delivery::create_job(
        &queue,
        &delivery::DeliveryJobConfig {
            destination_id: "relayhistory".into(),
            instance_id: "synthetic-probe".into(),
            account_id: account.clone(),
            mapping_version: "1".into(),
            selection: delivery::ExportSelection {
                all_sources: true,
                kinds: vec!["session".into()],
                ..Default::default()
            },
            limits: Default::default(),
        },
        100,
    )
    .unwrap();
    let config = delivery_status::Config {
        version: 1,
        site_url: "https://agentrelay.com".into(),
        account_id: "synthetic-account".into(),
        account_email: None,
        account_name: None,
        account_avatar_url: None,
        org_id: "synthetic-org".into(),
        workspace_id: "synthetic-workspace".into(),
        workspace_name: None,
        history_url: "https://history.agentrelay.com".into(),
        cloud_history_origin: None,
        delivery_account: account,
        job_id: job.job_id,
        include_existing: true,
        sharing_mode: None,
        acknowledge_uninspected_schedules: false,
        sharing_unchosen: false,
    };
    fs::write(
        source.join("config.json"),
        serde_json::to_vec(&config).unwrap(),
    )
    .unwrap();
    delivery_status::read_config(&source).unwrap();
    fs::write(source.join("runtime.json"),br#"{"startup_id":"synthetic-run","pid":1,"ready":true,"version":"synthetic","revision":"synthetic"}"#).unwrap();
    for path in [
        source.join("desktop.lock"),
        source.join("collector.lock"),
        reset.join("session-reset.lock"),
        reset.join("session-reset-intent.lock"),
    ] {
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)
            .unwrap();
    }
    let scope = json!({"version":config.version,"site_url":config.site_url,"account_id":config.account_id,"workspace_id":config.workspace_id,"org_id":config.org_id,"history_url":config.history_url,"delivery_account":config.delivery_account,"job_id":config.job_id});
    println!(
        "SNAPSHOT_SCOPE:{}",
        hash(&serde_json::to_vec(&scope).unwrap())
    );
}

struct SnapshotFixture {
    root: tempfile::TempDir,
    source: PathBuf,
    reset: PathBuf,
    scope: String,
}
impl SnapshotFixture {
    fn new() -> Self {
        let target = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .join("target");
        fs::create_dir_all(&target).unwrap();
        let root = tempfile::Builder::new()
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir_in(target)
            .unwrap();
        let reset = root.path().join("state");
        let source = reset.join("probe/synthetic-source");
        for path in [&reset, &reset.join("probe"), &source] {
            fs::create_dir(path).unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
        }
        fs::write(
            root.path().join("synthetic-fixture"),
            b"public-snapshot-fixture-only",
        )
        .unwrap();
        let mut worker = Command::new(std::env::current_exe().unwrap());
        isolate(&mut worker, &source);
        let result = worker
            .args([
                "--exact",
                "snapshot::source_fixture_worker",
                "--nocapture",
                "--test-threads=1",
            ])
            .env("SNAPSHOT_PUBLIC_CLI_ROOT", root.path())
            .output()
            .unwrap();
        assert!(result.status.success(), "isolated real SDK fixture failed");
        let text = String::from_utf8(result.stdout).unwrap();
        let scope = text
            .lines()
            .find_map(|line| {
                line.split_once("SNAPSHOT_SCOPE:")
                    .map(|(_, s)| s.to_owned())
            })
            .unwrap();
        Self {
            root,
            source,
            reset,
            scope,
        }
    }
    fn command(&self, name: &str, scope: &str) -> Command {
        let mut command = Command::new(PROBE);
        isolate(&mut command, &self.root.path().join("parent-home"));
        command.env(
            "AI_HIST_DB",
            self.root.path().join("sentinel-must-not-exist"),
        );
        command
            .args(["storage", "snapshot-copy", "--source-dir"])
            .arg(&self.source)
            .arg("--reset-root")
            .arg(&self.reset)
            .arg("--output-dir")
            .arg(self.root.path().join(name))
            .args([
                "--expected-scope-sha256",
                scope,
                "--max-source-bytes",
                "16777216",
                "--max-wal-bytes",
                "16777216",
                "--min-free-bytes",
                "1048576",
                "--max-steps",
                "1024",
                "--max-duration-ms",
                "20000",
            ]);
        command
    }
    fn run(&self, name: &str, scope: &str) -> Output {
        let out = self.root.path().join(format!("{name}.stdout"));
        let err = self.root.path().join(format!("{name}.stderr"));
        let file = |path: &Path| {
            fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(path)
                .unwrap()
        };
        let mut command = self.command(name, scope);
        command.stdout(file(&out)).stderr(file(&err));
        let mut child = MutationChild::spawn(command);
        let status = child.wait_bounded(Duration::from_secs(45));
        drop(child);
        Output {
            status,
            stdout: bounded_output(&out),
            stderr: bounded_output(&err),
        }
    }
}
impl Drop for SnapshotFixture {
    fn drop(&mut self) {
        let _ = fs::set_permissions(
            self.root.path().join("success/pair"),
            fs::Permissions::from_mode(0o700),
        );
    }
}

#[test]
fn public_snapshot_reexec_preserves_prepared_receipt_and_scope_refusal() {
    let fixture = SnapshotFixture::new();
    let result = fixture.run("success", &fixture.scope);
    assert!(result.status.success());
    let stdout = receipt(&result);
    assert_eq!(stdout["operation"], "snapshot_copy");
    assert_eq!(stdout["phase"], "complete");
    assert_eq!(stdout["qualification"], "unqualified_offline_copy");
    let disk: Value = serde_json::from_slice(
        &fs::read(fixture.root.path().join("success/snapshot-receipt.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        disk["phase"], "prepared",
        "disk alone cannot assert successful publication"
    );
    let mut shared = stdout.clone();
    shared["phase"] = "prepared".into();
    assert_eq!(
        shared, disk,
        "every shared receipt field must match exactly"
    );
    let pair = fixture.root.path().join("success/pair");
    // The parent must not open an SDK resolver under the runner's HOME.
    // Creation/capture was isolated above; inspect copied SQLite read-only.
    let copied =
        Connection::open_with_flags(pair.join("history.db"), OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    let events: i64 = copied
        .query_row("SELECT count(*) FROM session_events", [], |row| row.get(0))
        .unwrap();
    assert_eq!(events, 2);
    drop(copied);
    let denied = fixture.run("wrong-scope", &"a".repeat(64));
    assert!(!denied.status.success());
    assert_eq!(
        receipt(&denied),
        json!({"protocol":1,"phase":"refused","refusal":"scope_mismatch"})
    );
    assert!(!fixture.root.path().join("wrong-scope").exists());
    assert!(!fixture.root.path().join("wrong-scope.incomplete").exists());
    assert!(!fixture.root.path().join("sentinel-must-not-exist").exists());
}
