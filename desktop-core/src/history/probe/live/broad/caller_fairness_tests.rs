//! Real SDK path failures must not hold a healthy sibling behind the same batch.
use super::*;

const BAD: &str = "11111111-2222-4333-8444-555555555555";
const GOOD: &str = "eeeeeeee-2222-4333-8444-555555555555";

fn native(path: &Path, id: &str) {
    for row in [
        json!({"type":"session-owner","sessionId":id}),
        json!({"type":"user","sessionId":id,"uuid":id,"parentUuid":null,
            "isSidechain":false,"cwd":"/synthetic/fairness","version":"2.1.0",
            "timestamp":chrono::Utc::now().to_rfc3339(),"userType":"external",
            "message":{"role":"user","content":"Synthetic caller fairness evidence"}}),
    ] {
        crate::history::probe::live::tests::append(path, &format!("{row}\n"));
    }
}

fn failed_first(label: &str, fs_event: bool, check: impl FnOnce(&mut Scheduler<'_>, &Path, &Path)) {
    scheduling_tests::with_native_scheduler(label, fs_event, |scheduler, home, _| {
        let project = home.join(".claude/projects/fairness");
        std::fs::create_dir_all(&project).unwrap();
        let bad = project.join(format!("{BAD}.jsonl"));
        let good = project.join(format!("{GOOD}.jsonl"));
        native(&bad, BAD);
        native(&good, GOOD);
        let db = scheduler.context.store.db_path();
        rusqlite::Connection::open(db)
            .unwrap()
            .execute_batch(&format!(
                "CREATE TRIGGER synthetic_bad_path BEFORE INSERT ON session_events
             WHEN NEW.source='claude' AND NEW.session_id='{BAD}'
             BEGIN SELECT RAISE(ABORT,'synthetic exact capture failure'); END;"
            ))
            .unwrap();
        // Establish a real typed SDK refusal, rather than a malformed file
        // that the provider merely skips. Do not use error-message parsing.
        let failure = history::sweep_paths_with_roots(
            &scheduler.context.store,
            true,
            Some(vec![Source::Claude]),
            Some(vec![bad.clone()]),
            vec![],
            || false,
        )
        .unwrap_err();
        assert!(failure.downcast_ref::<ai_hist::Error>().is_some());
        assert!(!matches!(
            collector::capture_error_class(&failure),
            "cancelled" | "sync_locked"
        ));
        scheduler.initial = None;
        scheduler.owed = Some(Owed {
            first: Instant::now(),
            sources: HashSet::from([Source::Claude]),
            full: false,
            fs_event,
            priority: Default::default(),
            paths: HashSet::from([bad.clone(), good.clone()]),
        });
        check(scheduler, &bad, &good);
    });
}

#[test]
fn ordinary_hot_failure_does_not_starve_a_healthy_sibling_without_new_notice() {
    failed_first(
        "history::probe::live::broad::caller_fairness_tests::ordinary_hot_failure_does_not_starve_a_healthy_sibling_without_new_notice",
        true,
        |scheduler, bad, good| {
            // No append, poll or new notice is admitted between grants.
            for _ in 0..3 { scheduler.hot(); }
            assert!(scheduler.context.shared.state().metrics.ticks_failed > 0);
            assert!(crate::history::probe::live::tests::events(scheduler.context.store.db_path(), GOOD) > 0,
                "the same failed-first raw batch must not starve its healthy sibling");
            let pending = scheduler.owed.as_ref().unwrap();
            assert!(pending.paths.contains(bad), "the refused path remains owed");
            assert!(!pending.paths.contains(good), "only the completed sibling is acknowledged");
        },
    );
}

#[test]
fn retained_safety_context_does_not_turn_a_path_failure_into_sibling_starvation() {
    failed_first(
        "history::probe::live::broad::caller_fairness_tests::retained_safety_context_does_not_turn_a_path_failure_into_sibling_starvation",
        false,
        |scheduler, bad, good| {
            for _ in 0..3 { scheduler.hot(); }
            assert!(scheduler.safety.context_count() > 0);
            assert!(crate::history::probe::live::tests::events(scheduler.context.store.db_path(), GOOD) > 0,
                "retaining a proof context alone does not isolate failed paths");
            let pending = scheduler.owed.as_ref().unwrap();
            assert!(pending.paths.contains(bad));
            assert!(!pending.paths.contains(good));
        },
    );
}

#[test]
fn ordinary_window_drains_eight_healthy_singletons_without_losing_the_backlog() {
    scheduling_tests::with_native_scheduler(
        "history::probe::live::broad::caller_fairness_tests::ordinary_window_drains_eight_healthy_singletons_without_losing_the_backlog",
        true,
        |scheduler, home, _| {
            scheduler.initial = None;
            let project = home.join(".claude/projects/healthy-backlog");
            std::fs::create_dir_all(&project).unwrap();
            let ids: Vec<_> = (0..16).map(|n| format!("10000000-2222-4333-8444-{n:012}")).collect();
            let paths: Vec<_> = ids.iter().map(|id| {
                let path = project.join(format!("{id}.jsonl"));
                native(&path, id);
                path
            }).collect();
            scheduler.owed = Some(Owed {
                first: Instant::now(), sources: HashSet::from([Source::Claude]), full: false,
                fs_event: true, priority: Default::default(), paths: paths.iter().cloned().collect(),
            });
            for remaining in [8, 0] {
                scheduler.hot();
                let captured = ids.iter().filter(|id|
                    crate::history::probe::live::tests::events(scheduler.context.store.db_path(), id) > 0).count();
                assert_eq!(captured, 16 - remaining,
                    "one ordinary pacing window must retain the prior eight-path healthy throughput");
                assert_eq!(scheduler.owed.as_ref().map_or(0, |pending| pending.paths.len()), remaining);
                assert!(scheduler.background_due() >= scheduler.context.last.ended + scheduler.options().min_gap,
                    "the window must still pay its configured recovery gap");
            }
            assert!(scheduler.owed.is_none());
        },
    );
}

fn hint_boundaries(label: &str, enabled: bool) {
    failed_first(label, true, |scheduler, _, _| {
        // Each test runs in its own isolated child, never a live collector.
        std::env::set_var(
            "AGENT_RELAY_PROBE_LIVE_DELIVERY",
            if enabled { "1" } else { "0" },
        );
        let db = scheduler.context.store.db_path().to_path_buf();
        let queue = delivery::open_db(&db).unwrap();
        let parent = delivery::create_job(
            &queue,
            &delivery::DeliveryJobConfig {
                destination_id: collector::DESTINATION.into(),
                instance_id: collector::INSTANCE.into(),
                account_id: "synthetic-account".into(),
                mapping_version: "1".into(),
                selection: delivery::ExportSelection {
                    all_sources: true,
                    kinds: vec!["session_event".into()],
                    ..Default::default()
                },
                limits: Default::default(),
            },
            0,
        )
        .unwrap();
        for _ in 0..3 {
            scheduler.hot();
            let unsealed: i64 = queue
                .query_row(
                    "SELECT count(*) FROM delivery_live_ranges WHERE end=-1",
                    [],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(
                unsealed, 0,
                "success and refusal both close their hint boundary"
            );
        }
        let children: i64 = queue
            .query_row("SELECT count(*) FROM delivery_live_lanes", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(children, i64::from(enabled));
        assert_eq!(
            delivery::status(&queue, &parent.job_id)
                .unwrap()
                .acknowledged_cursor,
            0,
            "closing a local hint is not an upload ACK"
        );
        assert!(scheduler.context.shared.state().metrics.ticks_failed > 0);
        assert!(crate::history::probe::live::tests::events(&db, GOOD) > 0);
    });
}

#[test]
fn live_delivery_disabled_keeps_capture_fair_without_creating_hint_children() {
    hint_boundaries("history::probe::live::broad::caller_fairness_tests::live_delivery_disabled_keeps_capture_fair_without_creating_hint_children", false);
}

#[test]
fn live_delivery_enabled_seals_success_and_error_hints_without_acknowledging() {
    hint_boundaries("history::probe::live::broad::caller_fairness_tests::live_delivery_enabled_seals_success_and_error_hints_without_acknowledging", true);
}

#[test]
fn public_head_change_wakes_without_a_report_or_new_verdict() {
    scheduling_tests::with_native_scheduler(
        "history::probe::live::broad::caller_fairness_tests::public_head_change_wakes_without_a_report_or_new_verdict",
        false,
        |scheduler, _, paths| {
            let before = scheduler.context.store.head_revision().unwrap();
            scheduler.context.shared.judge(Some("source_sync_failed".into()));
            scheduler.context.shared.clear();
            crate::history::probe::live::tests::append(&paths[0],
                &crate::history::probe::live::tests::transcript_line("first", "committed-prefix"));
            history::sweep_paths_with_roots(&scheduler.context.store, true,
                Some(vec![Source::Claude]), Some(vec![paths[0].clone()]), vec![], || false).unwrap();
            let after = scheduler.context.store.head_revision().unwrap();
            assert_ne!(before, after, "use real committed SDK evidence");
            // Deliberately do not fold the successful report: the caller can
            // lose an inner report after durable writes. Head is not EOF or
            // evidence eligibility, and this helper must change no verdict.
            wake_written_prefix(Some(before), Some(after), scheduler.context.shared, false);
            assert!(scheduler.context.shared.wait(Instant::now(), || false));
            assert_eq!(scheduler.context.shared.verdict(), Some(Some("source_sync_failed".into())));
            assert_eq!(scheduler.context.shared.state().metrics.ticks_swept, 0);
            for (before, after, stopped) in [(Some(after), Some(after), false),
                (None, Some(after), false), (Some(before), None, false), (Some(before), Some(after), true)] {
                wake_written_prefix(before, after, scheduler.context.shared, stopped);
                assert!(!scheduler.context.shared.wait(Instant::now(), || false));
            }
        },
    );
}

#[test]
fn cold_turns_bound_enumeration_and_acquisition_without_losing_the_round_cursor() {
    scheduling_tests::with_native_scheduler(
        "history::probe::live::broad::caller_fairness_tests::cold_turns_bound_enumeration_and_acquisition_without_losing_the_round_cursor",
        false,
        |scheduler, home, _| {
            let project = home.join(".claude/projects/cold-budget");
            std::fs::create_dir_all(&project).unwrap();
            let ids: Vec<_> = (0..12).map(|n| format!("00000000-0000-4000-8000-{n:012}")).collect();
            for id in &ids { native(&project.join(format!("{id}.jsonl")), id); }
            let mut rounds = history::reconciliation(&scheduler.context.store, &scheduler.roots).unwrap();
            let mut round = rounds.pop_front().unwrap();
            let mut complete = false;
            let mut acquired = 0;
            for _ in 0..128 {
                let step = history::reconcile_step(&mut round, || false).unwrap();
                assert!(step.entries <= 64);
                assert!(step.paths <= 1, "yield to the scheduler before the next atomic acquisition");
                acquired += step.paths;
                if step.complete { complete = true; break; }
            }
            assert!(complete && acquired >= ids.len(), "retained round must converge, not restart its walk");
            for id in ids {
                assert_eq!(crate::history::probe::live::tests::events(scheduler.context.store.db_path(), &id), 1);
            }
        },
    );
}

#[test]
fn ordinary_window_acquires_one_physical_file_once_without_acknowledging_its_other_locator() {
    scheduling_tests::with_native_scheduler(
        "history::probe::live::broad::caller_fairness_tests::ordinary_window_acquires_one_physical_file_once_without_acknowledging_its_other_locator",
        true,
        |scheduler, home, _| {
            scheduler.initial = None;
            let left_dir = home.join(".claude/projects/same-file-left");
            let right_dir = home.join(".claude/projects/same-file-right");
            std::fs::create_dir_all(&left_dir).unwrap();
            std::fs::create_dir_all(&right_dir).unwrap();
            let id = "aaaaaaaa-2222-4333-8444-555555555555";
            let left = left_dir.join(format!("{id}.jsonl"));
            let right = right_dir.join(format!("{id}.jsonl"));
            native(&left, id);
            std::fs::hard_link(&left, &right).unwrap();
            assert!(same_file::is_same_file(&left, &right).unwrap());
            // Establish that BOTH original locators are admitted by the real
            // SDK, rather than relying on a refused symlink/malformed source.
            for path in [&left, &right] {
                assert!(history::sweep_paths_with_roots(
                    &scheduler.context.store, true, Some(vec![Source::Claude]),
                    Some(vec![path.clone()]), vec![], || false,
                ).unwrap().is_some());
            }
            scheduler.owed = Some(Owed {
                first: Instant::now(), sources: HashSet::from([Source::Claude]),
                full: false, fs_event: true, priority: vec![],
                paths: HashSet::from([left.clone(), right.clone()]),
            });
            scheduler.hot();
            let ticks = scheduler.context.shared.state().metrics.ticks_by_trigger
                .get("fs-event").copied().unwrap_or(0);
            assert_eq!(ticks, 1, "different locators of one physical file must not bypass the pacing window");
            let pending = scheduler.owed.as_ref().unwrap();
            assert_eq!(pending.paths.len(), 1, "selector identity must not acknowledge another SDK locator");
            assert!(pending.paths.contains(&left) || pending.paths.contains(&right));
            scheduler.hot();
            assert!(scheduler.owed.is_none(), "the retained locator receives its own later acquisition");
            assert!(crate::history::probe::live::tests::events(scheduler.context.store.db_path(), id) > 0);
        },
    );
}

#[test]
fn a_refused_locator_cannot_permanently_coalesce_its_healthy_alias() {
    scheduling_tests::with_native_scheduler(
        "history::probe::live::broad::caller_fairness_tests::a_refused_locator_cannot_permanently_coalesce_its_healthy_alias",
        true,
        |scheduler, home, _| {
            let first = home.join(".claude/projects/alias-a-refused");
            let second = home.join(".claude/projects/alias-b-healthy");
            std::fs::create_dir_all(&first).unwrap();
            std::fs::create_dir_all(&second).unwrap();
            let id = "bbbbbbbb-2222-4333-8444-555555555555";
            let bad = first.join(format!("{id}.jsonl"));
            let good = second.join(format!("{id}.jsonl"));
            native(&bad, id);
            std::fs::hard_link(&bad, &good).unwrap();
            assert!(same_file::is_same_file(&bad, &good).unwrap());
            let acquire = |path: &Path| history::sweep_paths_with_roots(
                &scheduler.context.store, true, Some(vec![Source::Claude]),
                Some(vec![path.to_path_buf()]), vec![], || false,
            );
            for path in [&bad, &good] { assert!(acquire(path).unwrap().is_some()); }
            let sql_path = bad.to_str().unwrap().replace('\'', "''");
            rusqlite::Connection::open(scheduler.context.store.db_path()).unwrap()
                .execute_batch(&format!(
                    "CREATE TRIGGER synthetic_refused_locator BEFORE INSERT ON sessions
                     WHEN NEW.source='claude' AND NEW.raw_path='{sql_path}'
                     BEGIN SELECT RAISE(ABORT,'synthetic locator refusal'); END;"
                )).unwrap();
            let refused = acquire(&bad).unwrap_err();
            assert!(refused.downcast_ref::<ai_hist::Error>().is_some());
            assert!(ordinary::continue_window::<()>(&Err(refused)), "fixture requires a continuable locator refusal");
            assert!(acquire(&good).unwrap().is_some(), "same physical file has a genuinely healthy locator");
            let row = json!({"type":"user","sessionId":id,
                "uuid":"cccccccc-2222-4333-8444-555555555555","parentUuid":id,
                "isSidechain":false,"cwd":"/synthetic/fairness","version":"2.1.0",
                "timestamp":chrono::Utc::now().to_rfc3339(),"userType":"external",
                "message":{"role":"user","content":"Synthetic healthy alias progress"}});
            crate::history::probe::live::tests::append(&bad, &format!("{row}\n"));
            scheduler.initial = None;
            scheduler.selection = Default::default();
            scheduler.owed = Some(Owed {
                first: Instant::now(), sources: HashSet::from([Source::Claude]),
                full: false, fs_event: true, priority: vec![],
                paths: HashSet::from([bad.clone(), good.clone()]),
            });
            // Sorted same-class A,B order repeats across windows when every
            // selected alias is rotated but failed A claims physical identity.
            // No new filesystem notice, append or poll rescues healthy B.
            for _ in 0..3 { scheduler.hot(); }
            assert!(scheduler.context.shared.state().metrics.ticks_failed > 0);
            assert_eq!(crate::history::probe::live::tests::events(scheduler.context.store.db_path(), id), 2,
                "a failed alias must not suppress healthy physical-file progress");
            let pending = scheduler.owed.as_ref().unwrap();
            assert!(pending.paths.contains(&bad), "refused locator remains owed");
            assert!(!pending.paths.contains(&good), "only real healthy acquisition completes its locator");
        },
    );
}
