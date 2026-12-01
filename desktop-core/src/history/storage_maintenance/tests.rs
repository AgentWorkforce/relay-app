use super::*;

#[test]
fn offline_dispatch_is_before_all_normal_startup() {
    let source = include_str!("../../bin/agent-relay-desktop-probe.rs");
    let position = source.find("storage_maintenance::dispatch").unwrap();
    for startup in [
        "executable_identity::capture_at_start()",
        "daemon::set_plugin_builder",
        "history::probe::main()",
        "agent_relay_node::cli::main()",
    ] {
        assert!(
            position < source.find(startup).unwrap(),
            "maintenance must precede {startup}"
        );
    }
    assert!(dispatch(&["status".into()]).is_none());
}

#[test]
fn arguments_do_not_default_to_an_install_or_echo_private_paths() {
    let args = [
        "storage",
        "migrate-copy",
        "--snapshot-dir",
        "/private/sensitive",
    ]
    .map(str::to_owned);
    assert_eq!(dispatch(&args), Some(2));
    assert!(Command::try_parse_from(["storage", "snapshot"]).is_err());
    assert!(Command::try_parse_from(["storage", "restore"]).is_err());
}

#[cfg(not(unix))]
#[test]
fn unsupported_platform_refuses_before_opening_any_path() {
    let args = CopyArgs {
        snapshot_dir: "/does-not-exist".into(),
        work_dir: "/also-missing".into(),
        expected_seal_sha256: "a".repeat(64),
        max_total_bytes: 1,
    };
    assert_eq!(
        execute(Operation::InspectCopy(args)).unwrap_err(),
        Refusal::UnsupportedPlatform
    );
}

#[cfg(unix)]
mod unix {
    use super::*;
    use crate::history::delivery;
    use std::os::unix::fs::{symlink, PermissionsExt};

    #[derive(Deserialize, Serialize)]
    #[serde(tag = "action")]
    enum TestRequest {
        MakeFixture {
            input: PathBuf,
            snapshot: PathBuf,
            without_projection: bool,
        },
        Execute {
            args: CopyArgs,
            migrate: bool,
        },
    }

    fn child(request: TestRequest, home: &Path) -> serde_json::Value {
        let mut command = std::process::Command::new(std::env::current_exe().unwrap());
        command.args([
            "--exact",
            "history::storage_maintenance::tests::unix::isolated_worker",
            "--nocapture",
        ]);
        // Challenge the same scrubber used by the public command, including
        // an SDK DB-path override and roots whose resolvers can stat paths.
        for key in [
            "AI_HIST_DB",
            "OMP_PROFILE",
            "XDG_DATA_HOME",
            "RELAYHISTORY_VTCODE_WORKSPACES",
            "UNRECOGNIZED_PROVIDER_HOME",
        ] {
            command.env(key, "/sentinel-outside-copy");
        }
        configure_isolation(&mut command, home).unwrap();
        command.env(
            "RELAY_STORAGE_TEST",
            serde_json::to_string(&request).unwrap(),
        );
        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "isolated synthetic worker failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8(output.stdout).unwrap();
        let json = stdout
            .lines()
            .find_map(|line| line.split_once("OFFLINE_RESULT:").map(|(_, value)| value))
            .expect("worker result");
        serde_json::from_str(json).unwrap()
    }

    fn execute(operation: Operation) -> Result<Receipt> {
        let (args, migrate) = match operation {
            Operation::InspectCopy(args) => (args, false),
            Operation::MigrateCopy(args) => (args, true),
            Operation::SnapshotCopy(_) => return Err(Refusal::InvalidArguments),
        };
        // An invalid/missing work parent is refused without spawning a child.
        validate_work_path(&args)?;
        let home = args.work_dir.clone();
        serde_json::from_value(child(TestRequest::Execute { args, migrate }, &home)).unwrap()
    }

    #[test]
    fn isolated_worker() {
        let Ok(request) = std::env::var("RELAY_STORAGE_TEST") else {
            return;
        };
        std::env::remove_var("RELAY_STORAGE_TEST");
        let request: TestRequest = serde_json::from_str(&request).unwrap();
        match request {
            TestRequest::MakeFixture {
                input,
                snapshot,
                without_projection,
            } => {
                assert!(
                    std::env::vars_os().collect::<std::collections::BTreeMap<_, _>>()
                        == isolation_environment(&input),
                    "unexpected environment in isolated synthetic worker"
                );
                let history = input.join(HISTORY);
                let queue = delivery::open_db(&history).unwrap();
                let options = ai_hist::StoreOptions::default()
                    .db_path(&history)
                    .read_only(true);
                let reader = ai_hist::SessionStore::open(options).unwrap();
                assert_eq!(reader.roots().home, input);
                assert_eq!(reader.roots().claude, input.join(".claude"));
                let roots = serde_json::to_value(reader.roots()).unwrap();
                assert_eq!(
                    roots["provider_roots"]["omp"],
                    serde_json::json!([input.join(".omp/agent/sessions")])
                );
                assert_eq!(roots["provider_roots"]["vtcode"], serde_json::json!([]));
                drop(reader);
                delivery::set_session_excluded(
                    &queue,
                    &delivery::SessionIdentity {
                        source: "claude".into(),
                        session_id: "synthetic-private-session".into(),
                    },
                    true,
                )
                .unwrap();
                let job = delivery::create_job(
                    &queue,
                    &delivery::DeliveryJobConfig {
                        destination_id: "synthetic-destination".into(),
                        instance_id: "synthetic-instance".into(),
                        account_id: "synthetic-account".into(),
                        mapping_version: "synthetic-v1".into(),
                        selection: delivery::ExportSelection {
                            all_sources: true,
                            kinds: vec!["session".into()],
                            ..Default::default()
                        },
                        limits: Default::default(),
                    },
                    1,
                )
                .unwrap();
                // Synthetic unresolved wire bytes and independent ACK/capture
                // cursors: owner-open must not deliver, acknowledge or rewrite.
                queue.execute("UPDATE delivery_jobs SET journal_cursor=42,acknowledged_cursor=13,worker_id='synthetic-worker',lease_until_ms=1 WHERE id=?", [&job.job_id]).unwrap();
                queue.execute("INSERT INTO delivery_batches(id,job_id,state,payload,prepared,records,bytes,journal_end,created_ms)
                    VALUES('synthetic-batch',?,'leased',?,'synthetic-frozen-wire-bytes',1,77,42,1)", rusqlite::params![job.job_id,
                    r#"{"records":[{"source":"claude","session_id":"synthetic-private-session"}]}"#]).unwrap();
                if without_projection {
                    // Fixture: an older derived projection, not copied migration SQL.
                    queue
                        .execute_batch(
                            "DROP TRIGGER delivery_pending_sessions_insert;
                        DROP TRIGGER delivery_pending_sessions_delete;
                        DROP TRIGGER delivery_pending_sessions_update;
                        DROP TABLE delivery_pending_sessions;",
                        )
                        .unwrap();
                }
                let evidence = rusqlite::Connection::open_with_flags(
                    &history,
                    rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
                )
                .unwrap();
                evidence
                    .backup(
                        rusqlite::MAIN_DB,
                        snapshot.join(HISTORY),
                        rusqlite::backup::NO_PROGRESS,
                    )
                    .unwrap();
                queue
                    .backup(
                        rusqlite::MAIN_DB,
                        snapshot.join(QUEUE),
                        rusqlite::backup::NO_PROGRESS,
                    )
                    .unwrap();
                println!("OFFLINE_RESULT:{}", serde_json::json!({"created":true}));
            }
            TestRequest::Execute { args, migrate } => {
                let operation = if migrate {
                    Operation::MigrateCopy(args)
                } else {
                    Operation::InspectCopy(args)
                };
                let result = crate::history::storage_maintenance::execute(operation);
                println!("OFFLINE_RESULT:{}", serde_json::to_string(&result).unwrap());
            }
        }
    }

    #[test]
    fn process_configuration_drops_provider_and_unknown_environment() {
        let mut command = std::process::Command::new("not-executed");
        for name in [
            "OMP_PROFILE",
            "XDG_DATA_HOME",
            "RELAYHISTORY_VTCODE_WORKSPACES",
            "CLOUD_TOKEN",
            "UNRECOGNIZED_PROVIDER_HOME",
        ] {
            command.env(name, "/sentinel-outside-copy");
        }
        let work = Path::new("/isolated/work");
        configure_isolation(&mut command, work).unwrap();
        let actual: std::collections::BTreeMap<_, _> = command
            .get_envs()
            .map(|(key, value)| (key.to_os_string(), value.unwrap().to_os_string()))
            .collect();
        assert_eq!(actual, isolation_environment(work));
        // Claiming the internal flag cannot bypass unknown-environment refusal.
        let result =
            crate::history::storage_maintenance::execute(Operation::MigrateCopy(CopyArgs {
                snapshot_dir: "/not-opened".into(),
                work_dir: work.into(),
                expected_seal_sha256: "a".repeat(64),
                max_total_bytes: 1,
            }));
        assert_eq!(result.unwrap_err(), Refusal::IsolationRequired);
    }

    struct Fixture {
        root: tempfile::TempDir,
        snapshot: PathBuf,
        seal: String,
    }

    impl Fixture {
        // Only synthetic stores, initialized through the real schema owner.
        // This backup setup is not a live common-cut snapshot implementation.
        fn new(without_projection: bool) -> Self {
            // Keep even synthetic database fixtures beside this checkout's
            // build output, never in the operator's default temporary home.
            let base = Path::new(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .unwrap()
                .join("target");
            match fs::create_dir(&base) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => panic!("cannot create synthetic fixture root: {error}"),
            }
            absolute_without_links(&base).unwrap();
            let root = tempfile::Builder::new()
                .permissions(fs::Permissions::from_mode(0o700))
                .tempdir_in(base)
                .unwrap();
            let input = root.path().join("synthetic-owner");
            create_private_dir(&input).unwrap();
            let snapshot = root.path().join("before");
            create_private_dir(&snapshot).unwrap();
            let result = child(
                TestRequest::MakeFixture {
                    input: input.clone(),
                    snapshot: snapshot.clone(),
                    without_projection,
                },
                &input,
            );
            assert_eq!(result, serde_json::json!({"created":true}));
            let mut fixture = Self {
                root,
                snapshot,
                seal: String::new(),
            };
            fixture.reseal();
            fixture
        }

        fn unseal(&self) {
            fs::set_permissions(&self.snapshot, fs::Permissions::from_mode(0o700)).unwrap();
            for name in [SEAL, HISTORY, QUEUE] {
                let path = self.snapshot.join(name);
                if path.exists() && !path.is_symlink() {
                    fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
                }
            }
        }

        fn reseal(&mut self) {
            self.unseal();
            let seal = Seal {
                protocol: 1,
                purpose: "offline_storage_qa".into(),
                state: "sealed".into(),
                provenance: "unqualified_offline_copy".into(),
                history: fingerprint(&mut File::open(self.snapshot.join(HISTORY)).unwrap())
                    .unwrap(),
                delivery_queue: fingerprint(&mut File::open(self.snapshot.join(QUEUE)).unwrap())
                    .unwrap(),
            };
            let bytes = serde_json::to_vec(&seal).unwrap();
            self.write_seal(&bytes);
        }

        fn write_seal(&mut self, bytes: &[u8]) {
            self.unseal();
            fs::write(self.snapshot.join(SEAL), bytes).unwrap();
            self.seal = digest(bytes);
            for name in [SEAL, HISTORY, QUEUE] {
                fs::set_permissions(self.snapshot.join(name), fs::Permissions::from_mode(0o400))
                    .unwrap();
            }
            fs::set_permissions(&self.snapshot, fs::Permissions::from_mode(0o500)).unwrap();
        }

        fn args(&self, name: &str) -> CopyArgs {
            CopyArgs {
                snapshot_dir: self.snapshot.clone(),
                work_dir: self.root.path().join(name),
                expected_seal_sha256: self.seal.clone(),
                max_total_bytes: 100 * 1024 * 1024,
            }
        }

        fn hashes(&self) -> Vec<String> {
            [SEAL, HISTORY, QUEUE]
                .map(|name| digest(&fs::read(self.snapshot.join(name)).unwrap()))
                .into()
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            self.unseal();
        }
    }

    #[test]
    fn a_crashed_child_is_not_reported_as_an_isolation_refusal() {
        let output = std::process::Command::new("/bin/sh")
            .args([
                "-c",
                "printf 'private synthetic child diagnostic' >&2; kill -KILL $$",
            ])
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert!(!output.stderr.is_empty());
        assert_eq!(child_receipt(output).unwrap_err(), Refusal::ChildFailed);
    }

    #[test]
    fn writable_file_inside_sealed_directory_is_refused_before_work_exists() {
        let fixture = Fixture::new(false);
        assert_eq!(
            fs::metadata(&fixture.snapshot)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o500
        );
        fs::set_permissions(
            fixture.snapshot.join(HISTORY),
            fs::Permissions::from_mode(0o600),
        )
        .unwrap();
        assert_eq!(
            execute(Operation::MigrateCopy(fixture.args("work"))).unwrap_err(),
            Refusal::UnsafeSource
        );
        assert!(!fixture.root.path().join("work").exists());
    }

    #[test]
    fn actual_owner_migrates_only_work_and_preserves_before_bytes_and_exclusions() {
        let fixture = Fixture::new(true);
        let before = fixture.hashes();
        let work = fixture.args("work").work_dir;
        let receipt = execute(Operation::MigrateCopy(fixture.args("work"))).unwrap();
        assert_eq!(fixture.hashes(), before);
        assert_eq!(receipt.phase, "complete");
        assert_eq!(receipt.common_cut, "unqualified");
        assert_eq!(receipt.previous_reader, "not_checked");
        assert_eq!(receipt.counts.as_ref().unwrap().delivery_exclusions, 1);
        let reopened = delivery::open_db_readonly(&work.join(HISTORY)).unwrap();
        let cursors: (i64, i64, String, i64) = reopened.query_row("SELECT journal_cursor,acknowledged_cursor,worker_id,lease_until_ms FROM delivery_jobs", [], |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?))).unwrap();
        assert_eq!(cursors, (42, 13, "synthetic-worker".into(), 1));
        let bytes: (String, String, i64) = reopened
            .query_row(
                "SELECT state,prepared,journal_end FROM delivery_batches",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert_eq!(
            bytes,
            ("leased".into(), "synthetic-frozen-wire-bytes".into(), 42)
        );
        assert!(
            delivery::pending_sessions(&reopened, "unconfigured", &[]).is_ok(),
            "real owner initialized the missing projection"
        );
        assert!(delivery::is_explicitly_excluded(
            &reopened,
            &delivery::SessionIdentity {
                source: "claude".into(),
                session_id: "synthetic-private-session".into(),
            }
        )
        .unwrap());
        let json = fs::read_to_string(work.join(STATE)).unwrap();
        assert!(!json.contains("synthetic-private-session"));
        assert!(!json.contains(&work.display().to_string()));
        assert_eq!(
            fs::metadata(&work).unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert_eq!(
            fs::metadata(work.join(STATE)).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    #[test]
    fn inspection_is_disposable_and_does_not_run_the_owner_migration() {
        let fixture = Fixture::new(true);
        let before = fixture.hashes();
        execute(Operation::InspectCopy(fixture.args("inspect"))).unwrap();
        let reopened =
            delivery::open_db_readonly(&fixture.root.path().join("inspect").join(HISTORY)).unwrap();
        assert!(
            delivery::pending_sessions(&reopened, "unconfigured", &[]).is_err(),
            "inspect must not initialize a missing projection"
        );
        assert_eq!(fixture.hashes(), before);
    }

    #[test]
    fn mismatched_pair_is_not_repaired_and_failed_workspace_is_not_reused() {
        let mut fixture = Fixture::new(false);
        fixture.unseal();
        let queue = rusqlite::Connection::open(fixture.snapshot.join(QUEUE)).unwrap();
        queue
            .execute("UPDATE _relay_delivery_sidecar SET phase='copied'", [])
            .unwrap();
        drop(queue);
        fixture.reseal();
        let before = fixture.hashes();
        assert_eq!(
            execute(Operation::InspectCopy(fixture.args("failed"))).unwrap_err(),
            Refusal::ReaderOpenFailed
        );
        assert_eq!(fixture.hashes(), before);
        let state: serde_json::Value = serde_json::from_slice(
            &fs::read(fixture.root.path().join("failed").join(STATE)).unwrap(),
        )
        .unwrap();
        assert_eq!(state["phase"], "failed");
        assert_eq!(
            execute(Operation::MigrateCopy(fixture.args("failed"))).unwrap_err(),
            Refusal::WorkExists
        );
    }

    #[test]
    fn two_individually_valid_but_unrelated_stores_fail_the_owner_pair_witness() {
        let mut first = Fixture::new(false);
        let second = Fixture::new(false);
        first.unseal();
        fs::copy(second.snapshot.join(QUEUE), first.snapshot.join(QUEUE)).unwrap();
        first.reseal();
        let before = first.hashes();
        assert_eq!(
            execute(Operation::InspectCopy(first.args("inspect-mismatch"))).unwrap_err(),
            Refusal::ReaderOpenFailed
        );
        assert_eq!(
            execute(Operation::MigrateCopy(first.args("migrate-mismatch"))).unwrap_err(),
            Refusal::OwnerOpenFailed
        );
        assert_eq!(first.hashes(), before);
    }

    #[test]
    fn refuses_missing_unsealed_writable_wal_and_tampered_inputs_before_work_creation() {
        let mut fixture = Fixture::new(false);
        let mut args = fixture.args("work");
        args.expected_seal_sha256 = "a".repeat(64);
        assert_eq!(
            execute(Operation::MigrateCopy(args)).unwrap_err(),
            Refusal::SealMismatch
        );
        let mut args = fixture.args("work");
        args.max_total_bytes = 1;
        assert_eq!(
            execute(Operation::MigrateCopy(args)).unwrap_err(),
            Refusal::ByteLimit
        );
        fixture.unseal();
        assert_eq!(
            execute(Operation::MigrateCopy(fixture.args("work"))).unwrap_err(),
            Refusal::UnsafeSource
        );
        fixture.reseal();
        fs::set_permissions(&fixture.snapshot, fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(fixture.snapshot.join("history.db-wal"), []).unwrap();
        fs::set_permissions(&fixture.snapshot, fs::Permissions::from_mode(0o500)).unwrap();
        assert_eq!(
            execute(Operation::MigrateCopy(fixture.args("work"))).unwrap_err(),
            Refusal::UnsafeSource
        );
        fixture.unseal();
        fs::remove_file(fixture.snapshot.join("history.db-wal")).unwrap();
        fixture.reseal();
        fs::set_permissions(
            fixture.snapshot.join(HISTORY),
            fs::Permissions::from_mode(0o600),
        )
        .unwrap();
        fs::write(fixture.snapshot.join(HISTORY), "not the sealed bytes").unwrap();
        fs::set_permissions(
            fixture.snapshot.join(HISTORY),
            fs::Permissions::from_mode(0o400),
        )
        .unwrap();
        assert_eq!(
            execute(Operation::MigrateCopy(fixture.args("work"))).unwrap_err(),
            Refusal::SealMismatch
        );
        fixture.unseal();
        fs::remove_file(fixture.snapshot.join(SEAL)).unwrap();
        fs::set_permissions(&fixture.snapshot, fs::Permissions::from_mode(0o500)).unwrap();
        assert_eq!(
            execute(Operation::MigrateCopy(fixture.args("work"))).unwrap_err(),
            Refusal::UnsafeSource
        );
        assert!(!fixture.root.path().join("work").exists());
    }

    #[test]
    fn a_hash_matching_envelope_cannot_claim_snapshot_authority_or_bypass_strict_schema() {
        let mut fixture = Fixture::new(false);
        let original: serde_json::Value =
            serde_json::from_slice(&fs::read(fixture.snapshot.join(SEAL)).unwrap()).unwrap();
        let mut claimed = original.clone();
        claimed["provenance"] = "qualified_common_cut".into();
        let mut unknown = original.clone();
        unknown["snapshot_authority"] = true.into();
        let mut wrong_protocol = original;
        wrong_protocol["protocol"] = 2.into();
        let mut envelopes = vec![b"{".to_vec(), vec![b'x'; MAX_SEAL as usize + 1]];
        envelopes.extend(
            [claimed, unknown, wrong_protocol].map(|value| serde_json::to_vec(&value).unwrap()),
        );
        for bytes in envelopes {
            fixture.write_seal(&bytes);
            assert_eq!(
                execute(Operation::MigrateCopy(fixture.args("never-created"))).unwrap_err(),
                Refusal::InvalidSeal
            );
            assert!(!fixture.root.path().join("never-created").exists());
        }
    }

    #[test]
    fn refuses_aliases_existing_work_and_overlap() {
        let fixture = Fixture::new(false);
        let alias = fixture.root.path().join("alias");
        symlink(&fixture.snapshot, &alias).unwrap();
        let mut args = fixture.args("work");
        args.snapshot_dir = alias;
        assert_eq!(
            execute(Operation::MigrateCopy(args)).unwrap_err(),
            Refusal::UnsafePath
        );
        fs::hard_link(
            fixture.snapshot.join(HISTORY),
            fixture.root.path().join("linked.db"),
        )
        .unwrap();
        assert_eq!(
            execute(Operation::MigrateCopy(fixture.args("work"))).unwrap_err(),
            Refusal::UnsafeSource
        );
        fs::remove_file(fixture.root.path().join("linked.db")).unwrap();
        fs::set_permissions(fixture.root.path(), fs::Permissions::from_mode(0o775)).unwrap();
        assert_eq!(
            execute(Operation::MigrateCopy(fixture.args("work"))).unwrap_err(),
            Refusal::UnsafePath
        );
        fs::set_permissions(fixture.root.path(), fs::Permissions::from_mode(0o700)).unwrap();
        fs::create_dir(fixture.root.path().join("existing")).unwrap();
        assert_eq!(
            execute(Operation::MigrateCopy(fixture.args("existing"))).unwrap_err(),
            Refusal::WorkExists
        );
        let mut args = fixture.args("work");
        args.work_dir = fixture.snapshot.join("child");
        assert_eq!(
            execute(Operation::MigrateCopy(args)).unwrap_err(),
            Refusal::UnsafePath
        );
        let mut args = fixture.args("work");
        args.work_dir = fixture.root.path().join("missing-parent").join("work");
        assert_eq!(
            execute(Operation::MigrateCopy(args)).unwrap_err(),
            Refusal::UnsafePath
        );
    }
}
