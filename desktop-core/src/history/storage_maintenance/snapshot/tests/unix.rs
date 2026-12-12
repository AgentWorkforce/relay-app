use super::*;
use crate::history::{delivery, delivery_status::Config};
use rusqlite::{config::DbConfig, Connection, OpenFlags};
use std::{
    os::unix::fs::PermissionsExt,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread,
};

#[derive(Serialize, Deserialize)]
struct FixtureInfo {
    scope: String,
    lease: delivery::DeliveryLease,
    ack: delivery::DeliveryAcknowledgment,
    prepared: String,
}
#[derive(Serialize, Deserialize)]
#[serde(tag = "action")]
enum Request {
    Create {
        source: PathBuf,
        reset: PathBuf,
    },
    Run {
        args: Options,
        info: FixtureInfo,
        scenario: String,
    },
}

#[derive(Debug, Serialize, Deserialize)]
struct CloseObservation {
    admitted: Vec<Option<admission::Identity>>,
    owner_closed: bool,
    before: Vec<Option<admission::Identity>>,
    after_close: Vec<Option<admission::Identity>>,
    after_control: Vec<Option<admission::Identity>>,
    forced_replacement: bool,
    at_guard_boundary: Option<Vec<Option<admission::Identity>>>,
}

fn aux_identities(source: &Path) -> Vec<Option<admission::Identity>> {
    [HISTORY, QUEUE]
        .into_iter()
        .flat_map(|name| ["wal", "shm"].map(move |suffix| source.join(format!("{name}-{suffix}"))))
        .map(|path| admission::identity(&path).ok())
        .collect()
}

fn child(request: Request, home: &Path) -> serde_json::Value {
    let mut command = std::process::Command::new(std::env::current_exe().unwrap());
    command.args([
        "--exact",
        "history::storage_maintenance::snapshot::tests::unix::worker",
        "--nocapture",
    ]);
    configure_isolation(&mut command, home).unwrap();
    command.env(
        "SNAPSHOT_FIXTURE_REQUEST",
        serde_json::to_string(&request).unwrap(),
    );
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "synthetic snapshot worker failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = String::from_utf8(output.stdout).unwrap();
    let result = text
        .lines()
        .find_map(|line| line.split_once("SNAPSHOT_RESULT:").map(|(_, s)| s))
        .expect("synthetic result");
    serde_json::from_str(result).unwrap()
}

fn configured_source(source: &Path, reset: &Path) -> FixtureInfo {
    let history = source.join(HISTORY);
    let queue = delivery::open_db(&history).unwrap();
    let evidence =
        Connection::open_with_flags(&history, OpenFlags::SQLITE_OPEN_READ_WRITE).unwrap();
    for db in [&queue, &evidence] {
        db.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)
            .unwrap();
    }
    evidence.execute("INSERT INTO sessions(source,session_id,first_prompt,last_activity_ms) VALUES('codex','snapshot-session','Synthetic fixture',10)",[]).unwrap();
    let account = crate::history::destination::account_id("org", Some("workspace"));
    delivery::set_session_excluded(
        &queue,
        &delivery::SessionIdentity {
            source: "codex".into(),
            session_id: "excluded-synthetic".into(),
        },
        true,
    )
    .unwrap();
    let job = delivery::create_job(
        &queue,
        &delivery::DeliveryJobConfig {
            destination_id: "relayhistory".into(),
            instance_id: "teams-probe".into(),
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
    delivery::prepare_batch(&queue, &job.job_id, 100).unwrap();
    let claim = delivery::claim_batch(&queue, &job.job_id, "fixture-worker", 60_000, &|| 100)
        .unwrap()
        .expect("real prepared session fixture");
    delivery::store_prepared_payload(
        &queue,
        &claim.lease,
        "1",
        "application/json",
        r#"{"synthetic":true}"#,
        &|| 100,
    )
    .unwrap();
    let prepared: String = queue
        .query_row(
            "SELECT prepared FROM delivery_batches WHERE id=?",
            [&claim.lease.batch_id],
            |row| row.get(0),
        )
        .unwrap();
    let ack = delivery::DeliveryAcknowledgment {
        batch_id: claim.batch.batch_id.clone(),
        accepted_revision_ids: claim
            .batch
            .records
            .iter()
            .map(|r| r.revision_id.clone())
            .collect(),
        unsupported_revision_ids: vec![],
        suppressed_revision_ids: vec![],
        rejected_revision_ids: vec![],
        isolation_frontier: vec![],
        acceptance_level: delivery::AcceptanceLevel::Durable,
    };
    let config = Config {
        version: 1,
        site_url: "https://agentrelay.com".into(),
        account_id: "account".into(),
        account_email: None,
        account_name: None,
        account_avatar_url: None,
        org_id: "org".into(),
        workspace_id: "workspace".into(),
        workspace_name: None,
        history_url: "https://history.agentrelay.com".into(),
        cloud_history_origin: None,
        delivery_account: account,
        job_id: job.job_id,
        include_existing: true,
        sharing_mode: Some(crate::contract::account::SharingMode::All),
        acknowledge_uninspected_schedules: false,
        sharing_unchosen: false,
    };
    crate::history::delivery_status::validate_config(config.clone()).unwrap();
    fs::write(
        source.join("config.json"),
        serde_json::to_vec(&config).unwrap(),
    )
    .unwrap();
    fs::write(source.join("runtime.json"),br#"{"startup_id":"synthetic-run","pid":1,"ready":true,"version":"1.0.0","revision":"synthetic"}"#).unwrap();
    for path in [
        source.join("desktop.lock"),
        source.join("collector.lock"),
        reset.join("session-reset-intent.lock"),
        reset.join("session-reset.lock"),
    ] {
        drop(private_file(&path).unwrap());
    }
    for db in [&queue, &evidence] {
        db.execute_batch("CREATE TABLE snapshot_test_value(epoch INTEGER NOT NULL,payload BLOB);INSERT INTO snapshot_test_value VALUES(0,zeroblob(262144));").unwrap();
    }
    let scope = serde_json::json!({"version":config.version,"site_url":config.site_url,"account_id":config.account_id,
        "workspace_id":config.workspace_id,"org_id":config.org_id,"history_url":config.history_url,
        "delivery_account":config.delivery_account,"job_id":config.job_id});
    FixtureInfo {
        scope: digest(&serde_json::to_vec(&scope).unwrap()),
        lease: claim.lease,
        ack,
        prepared,
    }
}

struct Fixture {
    root: tempfile::TempDir,
    source: PathBuf,
    reset: PathBuf,
    info: FixtureInfo,
}
impl Fixture {
    fn new() -> Self {
        Self::with_layout(false)
    }
    /// `development`: a Dev build's layout, the reset root
    /// `state/dev` and its collectors in `state/probe.dev`.
    fn with_layout(development: bool) -> Self {
        let target = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join("target");
        fs::create_dir_all(&target).unwrap();
        absolute_without_links(&target).unwrap();
        let root = tempfile::Builder::new()
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir_in(target)
            .unwrap();
        let state = root.path().join("state");
        create_private_dir(&state).unwrap();
        let (reset, probes) = if development {
            let reset = state.join("dev");
            create_private_dir(&reset).unwrap();
            (reset, state.join("probe.dev"))
        } else {
            (state.clone(), state.join("probe"))
        };
        create_private_dir(&probes).unwrap();
        let source = probes.join("synthetic-install");
        create_private_dir(&source).unwrap();
        let info = serde_json::from_value(child(
            Request::Create {
                source: source.clone(),
                reset: reset.clone(),
            },
            &source,
        ))
        .unwrap();
        Self {
            root,
            source,
            reset,
            info,
        }
    }
    fn args(&self) -> Options {
        Options {
            source_dir: self.source.clone(),
            reset_root: self.reset.clone(),
            output_dir: self.root.path().join("output"),
            expected_scope_sha256: self.info.scope.clone(),
            max_source_bytes: 64 * 1024 * 1024,
            max_wal_bytes: 32 * 1024 * 1024,
            min_free_bytes: 1024 * 1024,
            max_steps: 1024,
            max_duration_ms: 20_000,
        }
    }
    fn run(&self, scenario: &str, mutate: impl FnOnce(&mut Options)) -> Result<Receipt> {
        self.run_observed(scenario, mutate).0
    }
    fn run_observed(
        &self,
        scenario: &str,
        mutate: impl FnOnce(&mut Options),
    ) -> (Result<Receipt>, Option<CloseObservation>) {
        let mut args = self.args();
        mutate(&mut args);
        let home = admission::stage_path(&args).unwrap();
        let info = serde_json::from_value(serde_json::to_value(&self.info).unwrap()).unwrap();
        let value = child(
            Request::Run {
                args,
                info,
                scenario: scenario.into(),
            },
            &home,
        );
        (
            serde_json::from_value(value["result"].clone()).unwrap(),
            serde_json::from_value(value["close_observation"].clone()).unwrap(),
        )
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        for output in [
            self.root.path().join("output"),
            self.root.path().join("output.incomplete"),
        ] {
            let pair = output.join("pair");
            if pair.exists() {
                let _ = fs::set_permissions(pair, fs::Permissions::from_mode(0o700));
            }
        }
    }
}

fn writer(source: &Path) -> (Connection, Connection) {
    let history =
        Connection::open_with_flags(source.join(HISTORY), OpenFlags::SQLITE_OPEN_READ_WRITE)
            .unwrap();
    let queue =
        Connection::open_with_flags(source.join(QUEUE), OpenFlags::SQLITE_OPEN_READ_WRITE).unwrap();
    for db in [&history, &queue] {
        db.busy_timeout(Duration::from_millis(100)).unwrap();
        db.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)
            .unwrap();
    }
    (history, queue)
}

fn case(
    args: Options,
    info: FixtureInfo,
    scenario: &str,
) -> (Result<Receipt>, Option<CloseObservation>) {
    let (history, queue) = writer(&args.source_dir);
    let source = args.source_dir.clone();
    let output = args.output_dir.clone();
    let work = admission::stage_path(&args).unwrap();
    let reset = args.reset_root.clone();
    let cancelled = Arc::new(AtomicBool::new(false));
    let cancel = cancelled.clone();
    let mut acted = false;
    let mut acked = false;
    let mut held_intent = None;
    let mut reset_writer = None;
    let mut held = Some((history, queue));
    let mut close_observation = None;
    let mut admitted_auxiliary = None;
    let mut retained_auxiliary = None;
    let mut paired_writer = None;
    let mut hook = |stage| -> Result<()> {
        if stage == Stage::Admitted
            && matches!(
                scenario,
                "close-race" | "close-race-drift" | "transient-aux-gap"
            )
        {
            admitted_auxiliary = Some(aux_identities(&source));
        }
        if stage == Stage::BeforeSourceOpen && scenario == "transient-aux-gap" && !acted {
            acted = true;
            let before = aux_identities(&source);
            let path = source.join(format!("{HISTORY}-shm"));
            let held_path = source.join("transient-synthetic-shm");
            fs::rename(&path, &held_path).unwrap();
            let after_gap = aux_identities(&source);
            fs::rename(&held_path, &path).unwrap();
            close_observation = Some(CloseObservation {
                admitted: admitted_auxiliary.clone().unwrap(),
                owner_closed: false,
                before,
                after_close: after_gap,
                after_control: aux_identities(&source),
                forced_replacement: false,
                at_guard_boundary: None,
            });
            return Ok(());
        }

        if stage == Stage::BeforeSourceOpen
            && matches!(scenario, "huge-history-phase" | "huge-queue-phase")
            && !acted
        {
            acted = true;
            let (db, prefix) = if scenario == "huge-history-phase" {
                (&held.as_ref().unwrap().0, "done")
            } else {
                (&held.as_ref().unwrap().1, "ready")
            };
            db.execute(
                "UPDATE _relay_delivery_sidecar SET phase=?1 || CAST(zeroblob(?2) AS TEXT)",
                rusqlite::params![prefix, 2 * 1024 * 1024],
            )
            .unwrap();
            return Ok(());
        }
        if scenario == "missing-primary" && stage == Stage::BeforeSourceOpen && !acted {
            acted = true;
            fs::remove_file(source.join(HISTORY)).unwrap();
            return Ok(());
        }
        if matches!(scenario, "close-race" | "close-race-drift")
            && stage == Stage::BeforeSourceOpen
            && !acted
        {
            acted = true;
            let before = aux_identities(&source);
            // Only the deterministic negative control retains the old SHM
            // inode. It is not a production descriptor/identity protocol.
            let retained = if scenario == "close-race-drift" {
                Some(admission::existing_file(
                    &source.join(format!("{HISTORY}-shm")),
                    false,
                )?)
            } else {
                None
            };
            for db in [&held.as_ref().unwrap().0, &held.as_ref().unwrap().1] {
                let _: i64 = db
                    .query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get(0))
                    .unwrap();
                db.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, false)
                    .unwrap();
            }
            held.take();
            let after_close = aux_identities(&source);
            if let Some(retained) = retained {
                let path = source.join(format!("{HISTORY}-shm"));
                match fs::rename(&path, source.join("retained-synthetic-shm")) {
                    Ok(()) => {}
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                    Err(_) => panic!("cannot retain synthetic auxiliary"),
                }
                drop(private_file(&path).unwrap());
                assert_ne!(
                    before[1],
                    admission::identity(&path).ok(),
                    "control must replace the admitted SHM inode"
                );
                // Drop only after run_with closes all SQLite handles. This
                // avoids releasing active SQLite locks through an extra fd.
                retained_auxiliary = Some(retained);
            }
            close_observation = Some(CloseObservation {
                admitted: admitted_auxiliary.clone().unwrap(),
                owner_closed: true,
                before,
                after_close,
                after_control: aux_identities(&source),
                forced_replacement: scenario == "close-race-drift",
                at_guard_boundary: None,
            });
            return Ok(());
        }
        if stage == Stage::Fenced {
            if let Some(observation) = close_observation.as_mut() {
                // Source opens and the production Input::recheck have already
                // completed. Old-owner close-time stats precede that boundary.
                observation.at_guard_boundary = Some(aux_identities(&source));
            }
        }
        if scenario == "paired-fenced" && stage == Stage::Fenced {
            let source = source.clone();
            let (attempt_tx, attempt_rx) = std::sync::mpsc::channel();
            let (release_tx, release_rx) = std::sync::mpsc::channel();
            let worker = thread::spawn(move || {
                let (history, queue) = writer(&source);
                let h = history.execute_batch("BEGIN IMMEDIATE").is_ok();
                let q = queue.execute_batch("BEGIN IMMEDIATE").is_ok();
                if h && q {
                    history
                        .execute("UPDATE snapshot_test_value SET epoch=1", [])
                        .unwrap();
                    queue
                        .execute("UPDATE snapshot_test_value SET epoch=1", [])
                        .unwrap();
                    queue.execute_batch("COMMIT").unwrap();
                    history.execute_batch("COMMIT").unwrap();
                } else {
                    if q {
                        queue.execute_batch("ROLLBACK").unwrap();
                    }
                    if h {
                        history.execute_batch("ROLLBACK").unwrap();
                    }
                }
                attempt_tx.send((h, q)).unwrap();
                if release_rx.recv_timeout(Duration::from_secs(5)).is_err() {
                    return;
                }
                history.execute_batch("BEGIN IMMEDIATE").unwrap();
                queue.execute_batch("BEGIN IMMEDIATE").unwrap();
                history
                    .execute("UPDATE snapshot_test_value SET epoch=1", [])
                    .unwrap();
                queue
                    .execute("UPDATE snapshot_test_value SET epoch=1", [])
                    .unwrap();
                queue.execute_batch("COMMIT").unwrap();
                history.execute_batch("COMMIT").unwrap();
            });
            let (history_acquired, queue_acquired) =
                attempt_rx.recv_timeout(Duration::from_secs(5)).unwrap();
            paired_writer = Some((worker, release_tx));
            assert!(
                !history_acquired,
                "history IMMEDIATE fence did not block paired writer"
            );
            assert!(
                !queue_acquired,
                "queue IMMEDIATE fence did not block paired writer"
            );
            for db in [&held.as_ref().unwrap().0, &held.as_ref().unwrap().1] {
                let epoch: i64 = db
                    .query_row("SELECT epoch FROM snapshot_test_value", [], |r| r.get(0))
                    .unwrap();
                assert_eq!(epoch, 0, "paired writer committed before fence release");
            }
        }
        if scenario == "paired-fenced" && stage == Stage::Released {
            let (worker, release) = paired_writer.take().unwrap();
            release.send(()).unwrap();
            worker.join().unwrap();
        }
        if scenario == "cancel" && stage == Stage::Released {
            cancel.store(true, Ordering::Relaxed);
        }
        if scenario == "seal-error" && stage == Stage::BeforeSeal {
            return Err(Refusal::SealFailed);
        }
        if scenario == "seal-collision" && stage == Stage::BeforeSeal {
            let pair = work.join("pair");
            fs::write(pair.join(SEAL), b"retain").unwrap();
        }
        if scenario == "timeout" && stage == Stage::Released {
            std::thread::sleep(Duration::from_millis(25));
        }
        if scenario == "writes" && stage == Stage::Step && !acked {
            acked = true;
            let source = source.clone();
            let lease = info.lease.clone();
            let ack = info.ack.clone();
            thread::spawn(move || {
                let (_, queue) = writer(&source);
                delivery::acknowledge(&queue, &lease, &ack, &|| 200).unwrap();
                queue
                    .execute("UPDATE snapshot_test_value SET epoch=1", [])
                    .unwrap();
            })
            .join()
            .unwrap();
        }
        if scenario == "publish-race" && stage == Stage::BeforeSeal {
            create_private_dir(&output)?;
            fs::write(output.join("retain"), b"existing-output").unwrap();
        }
        if stage != Stage::Released || acted {
            return Ok(());
        }
        acted = true;
        match scenario {
            "writes" => {
                let source = source.clone();
                let lease = info.lease.clone();
                thread::spawn(move || {
                    let (history, queue) = writer(&source);
                    delivery::renew_lease(&queue, &lease, 60_000, &|| 200).unwrap();

                    history
                        .execute("UPDATE snapshot_test_value SET epoch=1", [])
                        .unwrap();
                })
                .join()
                .unwrap();
            }
            "phase" => {
                held.as_ref()
                    .unwrap()
                    .1
                    .execute("UPDATE _relay_delivery_sidecar SET phase='copied'", [])
                    .unwrap();
            }
            "lifecycle" => fs::write(
                source.join("stop.json"),
                br#"{"startup_id":"synthetic-run"}"#,
            )
            .unwrap(),
            "identity" => {
                fs::rename(source.join(HISTORY), source.join("replaced.db")).unwrap();
            }
            "reset-intent" => {
                let path = reset.join("session-reset-intent.lock");
                let lock = admission::existing_file(&path, true)?;
                fs2::FileExt::try_lock_exclusive(&lock).unwrap();
                // Retain until the check; dropping would remove the request.
                held_intent = Some(lock);
            }
            "reset-writer" => {
                let root = reset.clone();
                let (sender, receiver) = std::sync::mpsc::channel();
                let writer = thread::spawn(move || {
                    let _access = crate::history::history_access::writer(&root).unwrap();
                    sender.send(()).unwrap();
                });
                let until = Instant::now() + Duration::from_secs(1);
                while !crate::history::history_access::reset_requested_existing(&reset).unwrap() {
                    assert!(Instant::now() < until, "reset must advertise intent");
                    thread::yield_now();
                }
                assert!(
                    matches!(
                        receiver.try_recv(),
                        Err(std::sync::mpsc::TryRecvError::Empty)
                    ),
                    "reset writer cannot enter while the source reader is retained"
                );
                reset_writer = Some((writer, receiver));
            }
            _ => {}
        }
        Ok(())
    };
    let committed_path = output.clone();
    let late_cancel = scenario == "cancel-after-publication";
    let result = run_with(
        args,
        &|| cancelled.load(Ordering::Relaxed) || (late_cancel && committed_path.exists()),
        &mut hook,
    );
    drop(hook);
    if let Some((writer, receiver)) = reset_writer {
        receiver.recv_timeout(Duration::from_secs(1)).unwrap();
        writer.join().unwrap();
    }
    drop(retained_auxiliary);
    if let Some((worker, release)) = paired_writer {
        drop(release);
        worker.join().unwrap();
    }
    (result, close_observation)
}

#[test]
fn worker() {
    let Ok(text) = std::env::var("SNAPSHOT_FIXTURE_REQUEST") else {
        return;
    };
    std::env::remove_var("SNAPSHOT_FIXTURE_REQUEST");
    match serde_json::from_str::<Request>(&text).unwrap() {
        Request::Create { source, reset } => println!(
            "SNAPSHOT_RESULT:{}",
            serde_json::to_string(&configured_source(&source, &reset)).unwrap()
        ),
        Request::Run {
            args,
            info,
            scenario,
        } => println!("SNAPSHOT_RESULT:{}", {
            let (result, close_observation) = case(args, info, &scenario);
            serde_json::to_string(
                &serde_json::json!({"result":result,"close_observation":close_observation}),
            )
            .unwrap()
        }),
    }
}

#[test]
fn actual_pair_cut_retains_prepared_bytes_while_real_ack_and_renewal_progress() {
    let fixture = Fixture::new();
    let result = fixture.run("writes", |_| {}).unwrap();
    assert_eq!(result.phase, "complete");
    assert_eq!(result.qualification, "unqualified_offline_copy");
    assert_eq!(result.scope_sha256, fixture.info.scope);
    assert_eq!(
        result.witness.as_ref().unwrap().format,
        crate::storage_format::UPLOAD_QUEUE_FORMAT
    );
    let disk: Receipt = serde_json::from_slice(
        &fs::read(fixture.args().output_dir.join("snapshot-receipt.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        disk.phase, "prepared",
        "disk presence cannot independently assert command success"
    );
    assert_eq!(disk.witness, result.witness);
    let pair = fixture.args().output_dir.join("pair");
    let source =
        Connection::open_with_flags(fixture.source.join(QUEUE), OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    let copy =
        Connection::open_with_flags(pair.join(QUEUE), OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let state = |db: &Connection| {
        db.query_row(
            "SELECT state,prepared FROM delivery_batches WHERE id=?",
            [&fixture.info.lease.batch_id],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?)),
        )
        .unwrap()
    };
    assert_eq!(state(&copy).0, "leased");
    assert!(delivery::is_explicitly_excluded(
        &copy,
        &delivery::SessionIdentity {
            source: "codex".into(),
            session_id: "excluded-synthetic".into()
        }
    )
    .unwrap());
    assert_eq!(state(&source).0, "acknowledged");
    assert_eq!(
        state(&source).1,
        None,
        "normal ACK clears its live prepared bytes"
    );
    assert_eq!(
        state(&copy).1.as_deref(),
        Some(fixture.info.prepared.as_str()),
        "snapshot retains exact pre-ACK bytes"
    );
    for name in [HISTORY, QUEUE] {
        let copied =
            Connection::open_with_flags(pair.join(name), OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        assert_eq!(
            copied
                .query_row("SELECT epoch FROM snapshot_test_value", [], |row| row
                    .get::<_, i64>(0))
                .unwrap(),
            0
        );
    }
    // The resulting strict pair is admitted by the unchanged copy-only reader.
    let options = CopyArgs {
        snapshot_dir: pair,
        work_dir: fixture.root.path().join("verify-copy"),
        expected_seal_sha256: result.seal_sha256.unwrap(),
        max_total_bytes: 64 * 1024 * 1024,
    };
    assert!(validate(&options).is_ok());
}

#[test]
fn all_aborts_remain_incomplete_and_release_existing_source_guards() {
    for (scenario, expected) in [
        ("cancel", Refusal::Cancelled),
        ("seal-error", Refusal::SealFailed),
        ("seal-collision", Refusal::SealFailed),
        ("phase", Refusal::WitnessMismatch),
        ("lifecycle", Refusal::SourcePending),
        ("identity", Refusal::MetadataFailed),
        ("reset-intent", Refusal::Cancelled),
        ("reset-writer", Refusal::Cancelled),
    ] {
        let fixture = Fixture::new();
        assert_eq!(
            fixture.run(scenario, |_| {}).unwrap_err(),
            expected,
            "{scenario}"
        );
        assert!(!fixture.args().output_dir.exists());
        let lock = admission::existing_file(&fixture.source.join("desktop.lock"), true).unwrap();
        fs2::FileExt::try_lock_exclusive(&lock).unwrap();
    }
}

#[test]
fn budgets_refuse_without_success_or_missing_primary_creation() {
    for (scenario, expected) in [
        ("steps", Refusal::StepBudget),
        ("space", Refusal::SpaceBudget),
        ("wal", Refusal::WalBudget),
        ("bytes", Refusal::ByteLimit),
        ("timeout", Refusal::TimeBudget),
    ] {
        let fixture = Fixture::new();
        let result = fixture.run(scenario, |args| match scenario {
            "steps" => args.max_steps = 1,
            "space" => args.min_free_bytes = u64::MAX,
            "wal" => args.max_wal_bytes = 1,
            "bytes" => args.max_source_bytes = 1,
            "timeout" => args.max_duration_ms = 20,
            _ => {}
        });
        assert_eq!(result.unwrap_err(), expected, "{scenario}");
        assert!(!fixture.args().output_dir.exists());
    }
}

#[test]
fn missing_existing_paths_and_wrong_scope_are_nonmutating() {
    let fixture = Fixture::new();
    let mut args = fixture.args();
    args.expected_scope_sha256 = "a".repeat(64);
    assert!(matches!(Input::admit(&args), Err(Refusal::ScopeMismatch)));
    let missing = fixture.source.join("desktop.lock");
    fs::remove_file(&missing).unwrap();
    assert!(Input::admit(&fixture.args()).is_err());
    assert!(!missing.exists());
    assert!(!fixture.args().output_dir.exists());
}

#[test]
fn a_development_builds_collectors_are_admitted_beside_its_reset_root() {
    let fixture = Fixture::with_layout(true);
    assert!(Input::admit(&fixture.args()).is_ok());
    // The installed app's reset root never admits a Dev collector.
    let mut installed = fixture.args();
    installed.reset_root = fixture.reset.parent().unwrap().to_path_buf();
    assert!(matches!(Input::admit(&installed), Err(Refusal::UnsafePath)));
}

#[test]
fn existing_control_reset_and_migration_locks_refuse_without_output() {
    for (root, name) in [
        ("source", "desktop.lock"),
        ("source", "delivery-queue.migration-lock"),
        ("reset", "session-reset.lock"),
    ] {
        let fixture = Fixture::new();
        let path = if root == "source" {
            &fixture.source
        } else {
            &fixture.reset
        }
        .join(name);
        let lock = admission::existing_file(&path, true).unwrap();
        fs2::FileExt::try_lock_exclusive(&lock).unwrap();
        assert_eq!(
            fixture.run("plain", |_| {}).unwrap_err(),
            Refusal::LockBusy,
            "{name}"
        );
        assert!(!fixture.root.path().join("output.incomplete").exists());
    }
}

#[test]
fn oversized_phase_with_valid_prefix_refuses_and_releases_every_source_fence() {
    for scenario in ["huge-history-phase", "huge-queue-phase"] {
        let fixture = Fixture::new();
        assert_eq!(
            fixture.run(scenario, |_| {}).unwrap_err(),
            Refusal::WitnessMismatch
        );
        assert!(!fixture.args().output_dir.exists());
        let (history, queue) = writer(&fixture.source);
        let corrupted = if scenario == "huge-history-phase" {
            &history
        } else {
            &queue
        };
        let phase_bytes: u64 = corrupted
            .query_row(
                "SELECT length(CAST(phase AS BLOB)) FROM _relay_delivery_sidecar WHERE singleton=1",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert!(
            phase_bytes > 2 * 1024 * 1024,
            "fixture must contain the actual oversized value"
        );
        // Both write fences were held before witness reads. Neither may leak
        // when malformed phase data refuses, nor may the lifetime guards leak.
        history.execute_batch("BEGIN IMMEDIATE").unwrap();
        queue.execute_batch("BEGIN IMMEDIATE;ROLLBACK").unwrap();
        history.execute_batch("ROLLBACK").unwrap();
        for path in [
            fixture.source.join("desktop.lock"),
            fixture.source.join("delivery-queue.migration-lock"),
            fixture.reset.join("session-reset.lock"),
            fixture.reset.join("session-reset-intent.lock"),
        ] {
            let lock = admission::existing_file(&path, true).unwrap();
            fs2::FileExt::try_lock_exclusive(&lock).unwrap();
        }
    }
}

#[test]
fn failed_queue_fence_releases_history_fence_without_touching_queue_transaction() {
    let fixture = Fixture::new();
    let (history, queue) = writer(&fixture.source);
    queue.execute_batch("BEGIN IMMEDIATE").unwrap();
    assert_eq!(fixture.run("plain", |_| {}).unwrap_err(), Refusal::LockBusy);
    assert!(
        !queue.is_autocommit(),
        "other owner's transaction is untouched"
    );
    history.execute_batch("BEGIN IMMEDIATE;ROLLBACK").unwrap();
    queue.execute_batch("ROLLBACK").unwrap();
    assert!(!fixture.args().output_dir.exists());
}

#[test]
fn failed_history_fence_leaves_no_queue_fence_and_other_history_transaction_untouched() {
    let fixture = Fixture::new();
    let (history, queue) = writer(&fixture.source);
    history.execute_batch("BEGIN IMMEDIATE").unwrap();
    assert_eq!(fixture.run("plain", |_| {}).unwrap_err(), Refusal::LockBusy);
    assert!(
        !history.is_autocommit(),
        "other owner's history transaction is untouched"
    );
    queue.execute_batch("BEGIN IMMEDIATE;ROLLBACK").unwrap();
    history.execute_batch("ROLLBACK").unwrap();
    assert!(!fixture.args().output_dir.exists());
}

#[test]
fn paired_writer_cannot_commit_while_fenced_and_copy_contains_neither_update() {
    let fixture = Fixture::new();
    let receipt = fixture.run("paired-fenced", |_| {}).unwrap();
    assert_eq!(receipt.phase, "complete");
    for name in [HISTORY, QUEUE] {
        let source = Connection::open_with_flags(
            fixture.source.join(name),
            OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap();
        let copy = Connection::open_with_flags(
            fixture.args().output_dir.join("pair").join(name),
            OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap();
        let epoch = |db: &Connection| {
            db.query_row("SELECT epoch FROM snapshot_test_value", [], |r| {
                r.get::<_, i64>(0)
            })
            .unwrap()
        };
        assert_eq!(
            epoch(&source),
            1,
            "paired writer must progress after release"
        );
        assert_eq!(
            epoch(&copy),
            0,
            "both copied halves must precede the paired write"
        );
    }
}

fn assert_close_primary_and_queue_unchanged(
    fixture: &Fixture,
    identities: [admission::Identity; 2],
) {
    for (name, identity) in [HISTORY, QUEUE].into_iter().zip(identities) {
        assert_eq!(
            admission::identity(&fixture.source.join(name)).unwrap(),
            identity
        );
    }
    let (_, queue) = writer(&fixture.source);
    let (state, prepared): (String, String) = queue
        .query_row(
            "SELECT state,prepared FROM delivery_batches WHERE id=?",
            [&fixture.info.lease.batch_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(state, "leased");
    assert_eq!(prepared, fixture.info.prepared);
}

fn assert_guard_bound_close_outcome(result: &Result<Receipt>, observation: &CloseObservation) {
    match result {
        Ok(receipt) => {
            // The guard samples after SQLite opens. A close-time gap alone is
            // not persistent identity drift (restoration/reuse is possible).
            assert_eq!(
                observation.at_guard_boundary.as_ref(),
                Some(&observation.admitted),
                "success must retain admitted identities at the actual guard boundary"
            );
            assert_eq!(receipt.phase, "complete");
            assert_eq!(receipt.qualification, "unqualified_offline_copy");
        }
        Err(error) => assert!(
            matches!(
                error,
                Refusal::SourceChanged | Refusal::MetadataFailed | Refusal::SourceOpenFailed
            ),
            "unexpected genuine-close refusal: {error:?}"
        ),
    }
}

#[test]
fn transient_auxiliary_gap_restored_before_guard_is_not_persistent_drift() {
    let fixture = Fixture::new();
    let (result, observation) = fixture.run_observed("transient-aux-gap", |_| {});
    let observation = observation.unwrap();
    assert!(!observation.owner_closed);
    assert_ne!(
        observation.before, observation.after_close,
        "must actually observe the temporary SHM gap"
    );
    assert_eq!(
        observation.after_control, observation.admitted,
        "restore original identity before opening"
    );
    assert!(
        result.is_ok(),
        "a restored auxiliary identity must pass unchanged production guards: {result:?}"
    );
    assert_guard_bound_close_outcome(&result, &observation);
}

#[test]
fn owner_close_records_auxiliary_observation_and_never_recreates_primary() {
    let fixture = Fixture::new();
    let identities =
        [HISTORY, QUEUE].map(|name| admission::identity(&fixture.source.join(name)).unwrap());
    let (closed, observation) = fixture.run_observed("close-race", |_| {});
    let observation = observation.unwrap();
    assert!(!observation.forced_replacement);
    let closed_probe = closed.as_ref().map(|receipt| serde_json::json!({"phase":receipt.phase,"qualification":receipt.qualification})).map_err(|error| *error);
    println!(
        "owner_close_guard_probe:{}",
        serde_json::json!({"observation":&observation,"closed_result":closed_probe})
    );
    println!(
        "owner_close_auxiliary_drift_observed={}",
        observation.before != observation.after_close
    );
    assert!(observation.owner_closed);
    assert_guard_bound_close_outcome(&closed, &observation);
    assert_close_primary_and_queue_unchanged(&fixture, identities);
    let missing = Fixture::new();
    assert_eq!(
        missing.run("missing-primary", |_| {}).unwrap_err(),
        Refusal::SourceOpenFailed
    );
    assert!(
        !missing.source.join(HISTORY).exists(),
        "RW without CREATE must not recreate the primary"
    );
}

#[test]
fn deterministic_auxiliary_replacement_after_owner_close_refuses() {
    let fixture = Fixture::new();
    let identities =
        [HISTORY, QUEUE].map(|name| admission::identity(&fixture.source.join(name)).unwrap());
    let (result, observation) = fixture.run_observed("close-race-drift", |_| {});
    let observation = observation.unwrap();
    assert!(observation.forced_replacement);
    assert_ne!(observation.before[1], observation.after_control[1]);
    assert!(
        matches!(
            result,
            Err(Refusal::SourceChanged | Refusal::MetadataFailed | Refusal::SourceOpenFailed)
        ),
        "deterministic auxiliary replacement must refuse"
    );
    assert!(!fixture.args().output_dir.exists());
    assert_close_primary_and_queue_unchanged(&fixture, identities);
}

#[test]
fn publication_collision_preserves_existing_output_and_failed_work_cannot_be_reused() {
    let fixture = Fixture::new();
    assert_eq!(
        fixture.run("publish-race", |_| {}).unwrap_err(),
        Refusal::WorkExists
    );
    assert_eq!(
        fs::read(fixture.args().output_dir.join("retain")).unwrap(),
        b"existing-output"
    );
    assert!(!fixture.args().output_dir.join("pair").exists());
    assert_eq!(
        fixture.run("plain", |_| {}).unwrap_err(),
        Refusal::WorkExists
    );
}

#[test]
fn producer_source_handles_do_not_checkpoint_or_delete_admitted_auxiliaries_on_close() {
    let fixture = Fixture::new();
    let before: Vec<_> = [HISTORY, QUEUE]
        .into_iter()
        .flat_map(|name| {
            [
                name.to_string(),
                format!("{name}-wal"),
                format!("{name}-shm"),
            ]
        })
        .map(|name| {
            let path = fixture.source.join(name);
            let metadata = fs::metadata(&path).unwrap();
            (
                path.clone(),
                admission::identity(&path).unwrap(),
                metadata.len(),
                metadata.modified().unwrap(),
            )
        })
        .collect();
    fixture.run("plain", |_| {}).unwrap();
    for (path, identity, length, modified) in before {
        assert_eq!(admission::identity(&path).unwrap(), identity);
        let metadata = fs::metadata(&path).unwrap();
        assert_eq!(metadata.len(), length);
        // SHM is ordinary SQLite lock/read-mark bookkeeping; primary + WAL
        // contents are not checkpointed or truncated by producer close.
        if path.extension().and_then(|s| s.to_str()) != Some("db-shm") {
            assert_eq!(metadata.modified().unwrap(), modified);
        }
    }
}

#[test]
fn auxiliary_aliases_and_source_aliases_refuse_before_any_output() {
    use std::os::unix::fs::symlink;
    let fixture = Fixture::new();
    let link = fixture.source.join("history.db-wal");
    fs::rename(&link, fixture.source.join("saved-wal")).unwrap();
    symlink("saved-wal", &link).unwrap();
    assert!(matches!(
        Input::admit(&fixture.args()),
        Err(Refusal::UnsafeSource)
    ));
    assert!(!fixture.root.path().join("output.incomplete").exists());

    let fixture = Fixture::new();
    fs::hard_link(
        fixture.source.join(HISTORY),
        fixture.root.path().join("alias"),
    )
    .unwrap();
    assert!(matches!(
        Input::admit(&fixture.args()),
        Err(Refusal::UnsafeSource)
    ));
}

#[test]
fn durable_publication_is_not_revoked_by_a_late_cancel_flag() {
    let fixture = Fixture::new();
    let result = fixture.run("cancel-after-publication", |_| {});
    assert!(
        result.is_ok(),
        "successful durable publication must not be revoked by a late flag: {result:?}"
    );
    let receipt = result.unwrap();
    assert_eq!(receipt.phase, "complete");
    let disk: Receipt = serde_json::from_slice(
        &fs::read(fixture.args().output_dir.join("snapshot-receipt.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(disk.phase, "prepared");
    assert_eq!(disk.qualification, "unqualified_offline_copy");
}
