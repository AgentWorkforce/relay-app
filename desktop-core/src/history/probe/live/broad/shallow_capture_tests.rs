//! A native-shaped, valid UUID transcript discovered before exact acquisition.
use super::*;

const SESSION: &str = "11111111-2222-4333-8444-555555555555";

fn write_native(path: &Path) {
    let now = chrono::Utc::now();
    let rows = [
        json!({"type":"session-owner","sessionId":SESSION}),
        json!({"type":"user","sessionId":SESSION,"uuid":"22222222-3333-4444-8555-666666666666",
            "parentUuid":null,"isSidechain":false,"cwd":"/synthetic/project","version":"2.1.0",
            "timestamp":(now - chrono::Duration::seconds(1)).to_rfc3339(),"userType":"external",
            "message":{"role":"user","content":"Synthetic native prompt"}}),
        json!({"type":"assistant","sessionId":SESSION,"uuid":"33333333-4444-4555-8666-777777777777",
            "parentUuid":"22222222-3333-4444-8555-666666666666","isSidechain":false,
            "cwd":"/synthetic/project","version":"2.1.0","timestamp":now.to_rfc3339(),
            "message":{"role":"assistant","content":[{"type":"text","text":"Synthetic native answer"}],
                "model":"synthetic","stop_reason":"end_turn","usage":{"input_tokens":1,"output_tokens":1}}}),
    ];
    for row in rows {
        crate::history::probe::live::tests::append(path, &format!("{row}\n"));
    }
}

fn state(store: &ai_hist::SessionStore) -> (String, i64, i64, i64) {
    let conn = rusqlite::Connection::open(store.db_path()).unwrap();
    conn.query_row(
        "SELECT discovery_state,source_stamp IS NOT NULL,
        (SELECT COUNT(*) FROM session_events WHERE source='claude' AND session_id=?1),
        (SELECT COUNT(*) FROM session_hydration_checkpoints WHERE source='claude' AND session_id=?1)
        FROM sessions WHERE source='claude' AND session_id=?1",
        [SESSION],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
    )
    .unwrap()
}

fn discover_first(scheduler: &mut Scheduler<'_>, paths: &[PathBuf]) -> PathBuf {
    let path = paths[0].parent().unwrap().join(format!("{SESSION}.jsonl"));
    write_native(&path);
    let mut discovery = ai_hist::DiscoveryOptions::default().sources([Source::Claude]);
    discovery.paths = Some(vec![path.clone()]);
    let report = scheduler.context.store.discover(discovery).unwrap();
    assert!(
        report.diagnostics.is_empty(),
        "synthetic discovery diagnostics: {:?}",
        report.diagnostics
    );
    assert!(
        report.discovered + report.skipped_unchanged > 0,
        "synthetic discovery must establish the shallow row"
    );
    assert_eq!(state(&scheduler.context.store), ("shallow".into(), 1, 0, 0));
    path
}

#[test]
fn a_forced_native_event_materializes_a_discovered_uuid_transcript() {
    scheduling_tests::with_native_scheduler(
        "history::probe::live::broad::shallow_capture_tests::a_forced_native_event_materializes_a_discovered_uuid_transcript",
        true,
        |scheduler, _, paths| {
            let path = discover_first(scheduler, paths);
            scheduler.context.watch.fold((Instant::now(), Some(path.clone())), &mut scheduler.owed, &mut scheduler.lost);
            assert!(scheduler.owed.as_ref().unwrap().paths.contains(&path));
            assert!(scheduler.owed.as_ref().unwrap().fs_event);
            scheduler.hot();
            let after = state(&scheduler.context.store);
            assert_eq!(after.0, "full");
            assert!(after.2 >= 2, "native prompt and assistant must materialize");
            assert_eq!(after.3, 1);
        },
    );
}

#[test]
fn a_recent_poll_materializes_a_discovered_uuid_without_another_write() {
    scheduling_tests::with_native_scheduler(
        "history::probe::live::broad::shallow_capture_tests::a_recent_poll_materializes_a_discovered_uuid_without_another_write",
        false,
        |scheduler, _, paths| {
            let path = discover_first(scheduler, paths);
            scheduler.poll_recent(Instant::now());
            assert!(scheduler.owed.as_ref().is_some_and(|pending| pending.paths.contains(&path)),
                "shallow discovery must leave a recent acquisition obligation without another write");
            assert!(!scheduler.owed.as_ref().unwrap().fs_event);
            scheduler.hot();
            let after = state(&scheduler.context.store);
            assert_eq!(after.0, "full");
            assert!(after.2 >= 2, "native prompt and assistant must materialize");
            assert_eq!(after.3, 1);
        },
    );
}

#[test]
fn a_fresh_native_path_gets_an_opportunity_before_old_work_finishes_its_cost_wait() {
    scheduling_tests::with_native_scheduler(
        "history::probe::live::broad::shallow_capture_tests::a_fresh_native_path_gets_an_opportunity_before_old_work_finishes_its_cost_wait",
        true,
        |scheduler, _, paths| {
            scheduler.initial = None;
            let now = Instant::now();
            scheduler.context.last = Swept { ended: now, took: Duration::from_millis(76_892) };
            scheduler.owed = Some(Owed {
                first: now, sources: HashSet::from([Source::Claude]), full: false,
                fs_event: true, priority: Default::default(), paths: HashSet::from([paths[0].clone()]),
            });
            let archive_due = scheduler.hot_due().unwrap();
            assert!(archive_due >= now + Duration::from_secs(760),
                "known old work must retain its existing cost-recovery budget: wait={:?}, factor={}", archive_due.saturating_duration_since(now), scheduler.options().duty_factor);
            let fresh = discover_first(scheduler, paths);
            scheduler.context.watch.fold((now, Some(fresh.clone())), &mut scheduler.owed, &mut scheduler.lost);
            let fresh_due = scheduler.hot_due().unwrap();
            eprintln!("synthetic_archive_wait_ms={} synthetic_fresh_wait_ms={} factor={}",
                archive_due.saturating_duration_since(now).as_millis(), fresh_due.saturating_duration_since(now).as_millis(), scheduler.options().duty_factor);
            assert!(fresh_due <= now + Duration::from_secs(30),
                "a newly created native transcript must not inherit minutes of unrelated archive cost debt");
            crate::history::probe::live::tests::append(&paths[0],
                &crate::history::probe::live::tests::transcript_line("first", "archive-still-owed"));
            scheduler.hot_ready(fresh_due);
            assert_eq!(state(&scheduler.context.store).0, "full");
            assert!(state(&scheduler.context.store).2 >= 2);
            assert!(!scheduler.owed.as_ref().unwrap().paths.contains(&fresh));
            assert!(scheduler.owed.as_ref().unwrap().paths.contains(&paths[0]),
                "a borrowed turn must not uncap the retained archive batch");
            assert_eq!(crate::history::probe::live::tests::events(scheduler.context.store.db_path(), "first"), 1);
            assert!(scheduler.background_due() > archive_due,
                "borrowing must add current acquisition cost to the old recovery debt");
            assert!(scheduler.hot_due().unwrap() >= archive_due,
                "remaining non-current work must still owe the entire old cost gap");
            scheduler.hot_ready(scheduler.background_due());
            assert_eq!(crate::history::probe::live::tests::events(scheduler.context.store.db_path(), "first"), 2,
                "the retained archive obligation must remain capturable after recovery");
        },
    );
}

#[test]
fn a_safety_current_turn_materializes_one_path_and_retains_the_archive_batch() {
    scheduling_tests::with_native_scheduler(
        "history::probe::live::broad::shallow_capture_tests::a_safety_current_turn_materializes_one_path_and_retains_the_archive_batch",
        false,
        |scheduler, _, paths| {
            scheduler.initial = None;
            let now = Instant::now();
            scheduler.context.last = Swept { ended: now, took: Duration::from_millis(76_892) };
            let fresh = discover_first(scheduler, paths);
            scheduler.owed = Some(Owed { first: now, sources: HashSet::from([Source::Claude]),
                full: false, fs_event: false, priority: Default::default(),
                paths: HashSet::from([paths[0].clone(), paths[1].clone()]) });
            scheduler.poll_recent(now);
            assert_eq!(scheduler.current_path(), Some(fresh.clone()));
            assert!(scheduler.hot_due().unwrap() <= now + Duration::from_secs(30));
            scheduler.hot_ready(scheduler.hot_due().unwrap());
            let after = state(&scheduler.context.store);
            assert_eq!(after.0, "full");
            assert!(after.2 >= 2);
            assert_eq!(after.3, 1);
            let pending = scheduler.owed.as_ref().unwrap();
            assert!(paths.iter().all(|path| pending.paths.contains(path)));
            assert!(!pending.paths.contains(&fresh));
            assert!(!pending.fs_event);
            assert!(scheduler.safety.context_count() > 0);
        },
    );
}

#[test]
fn failed_current_hints_rotate_without_forgiving_debt_or_dropping_paths() {
    scheduling_tests::with_native_scheduler(
        "history::probe::live::broad::shallow_capture_tests::failed_current_hints_rotate_without_forgiving_debt_or_dropping_paths",
        true,
        |scheduler, _, paths| {
            scheduler.initial = None;
            let now = Instant::now();
            scheduler.context.last = Swept { ended: now, took: Duration::from_millis(76_892) };
            scheduler.owed = Some(Owed { first: now, sources: HashSet::from([Source::Claude]),
                full: true, fs_event: true, priority: paths.to_vec(), paths: paths.iter().cloned().collect() });
            let due = scheduler.background_due();
            let db = scheduler.context.store.db_path().to_path_buf();
            scheduler.context.store = history::open_read(&db).unwrap();
            assert_eq!(scheduler.current_path(), Some(paths[0].clone()));
            scheduler.hot_current();
            assert_eq!(scheduler.current_path(), Some(paths[1].clone()));
            assert!(scheduler.background_due() > due);
            let paced = scheduler.hot_due().unwrap();
            assert!(paced >= scheduler.context.last.ended + gap(scheduler.context.last.took, scheduler.options()),
                "failed current attempts owe their own retry/cost pace");
            let pending = scheduler.owed.as_ref().unwrap();
            assert!(pending.full && paths.iter().all(|path| pending.paths.contains(path)));
            scheduler.context.store = history::open(&db).unwrap();
            scheduler.hot_current();
            assert!(scheduler.owed.as_ref().unwrap().paths.contains(&paths[0]));
            assert!(!scheduler.owed.as_ref().unwrap().paths.contains(&paths[1]));
        },
    );
}

#[test]
fn both_current_hint_classes_get_turns_during_old_recovery() {
    scheduling_tests::with_native_scheduler(
        "history::probe::live::broad::shallow_capture_tests::both_current_hint_classes_get_turns_during_old_recovery",
        true,
        |scheduler, _, paths| {
            scheduler.initial = None;
            let now = Instant::now();
            scheduler.context.last = Swept { ended: now, took: Duration::from_millis(76_892) };
            scheduler.owed = Some(Owed { first: now, sources: HashSet::from([Source::Claude]),
                full: false, fs_event: true, priority: vec![paths[1].clone()], paths: paths.iter().cloned().collect() });
            scheduler.recent_hot = vec![paths[0].clone()];
            assert_eq!(scheduler.current_path(), Some(paths[0].clone()));
            scheduler.hot_current();
            assert_eq!(scheduler.current_path(), Some(paths[1].clone()));
            scheduler.hot_current();
            assert!(scheduler.owed.is_none());
        },
    );
}

#[test]
fn consent_revocation_discards_borrowable_paths_without_forgiving_cost() {
    scheduling_tests::with_native_scheduler(
        "history::probe::live::broad::shallow_capture_tests::consent_revocation_discards_borrowable_paths_without_forgiving_cost",
        true,
        |scheduler, home, paths| {
            scheduler.initial = None;
            let now = Instant::now();
            scheduler.context.last = Swept { ended: now, took: Duration::from_millis(76_892) };
            scheduler.context.watch.fold((now, Some(paths[0].clone())), &mut scheduler.owed, &mut scheduler.lost);
            scheduler.hot_current();
            let owed = scheduler.background_due();
            crate::history::probe::live::tests::append(&paths[0],
                &crate::history::probe::live::tests::transcript_line("first", "denied"));
            scheduler.context.watch.fold((now, Some(paths[0].clone())), &mut scheduler.owed, &mut scheduler.lost);
            scheduler.recent_hot = vec![paths[0].clone()];
            use agent_relay_node::relay::{claude_dirs::ClaudeDirs, workspace::relay_home};
            let env = |key: &str| std::env::var(key).ok();
            ClaudeDirs::from_env(&env, home, &relay_home(&env, home))
                .set_shared(home.join(".claude").to_str().unwrap(), false, &home.join(".claude")).unwrap();
            scheduler.roots.invalidate();
            assert!(scheduler.prepare());
            assert!(scheduler.current_path().is_none());
            assert!(scheduler.hot_due().is_none());
            assert_eq!(scheduler.background_due(), owed);
            scheduler.context.watch.fold((now, Some(paths[0].clone())), &mut scheduler.owed, &mut scheduler.lost);
            scheduler.hot_current();
            assert_eq!(crate::history::probe::live::tests::events(scheduler.context.store.db_path(), "first"), 1,
                "a borrowed lane must not reacquire a revoked transcript");
        },
    );
}

#[test]
fn a_repaid_background_deadline_wins_over_a_current_hint() {
    scheduling_tests::with_native_scheduler(
        "history::probe::live::broad::shallow_capture_tests::a_repaid_background_deadline_wins_over_a_current_hint",
        true,
        |scheduler, _, paths| {
            scheduler.initial = None;
            let now = Instant::now();
            scheduler.context.last = Swept { ended: now, took: Duration::from_millis(76_892) };
            let fresh = discover_first(scheduler, paths);
            for (path, id) in paths.iter().zip(["first", "second"]) {
                crate::history::probe::live::tests::append(path,
                    &crate::history::probe::live::tests::transcript_line(id, "archive-turn"));
            }
            scheduler.owed = Some(Owed { first: now, sources: HashSet::from([Source::Claude]),
                full: false, fs_event: true, priority: vec![fresh.clone()],
                paths: paths.iter().cloned().chain([fresh]).collect() });
            assert!(scheduler.current_path().is_some());
            let repaid = scheduler.background_due();
            scheduler.hot_ready(repaid);
            assert!(scheduler.background_due() < repaid,
                "a due ordinary turn establishes new cost instead of retaining borrowed archive debt");
            assert_eq!(scheduler.owed.as_ref().unwrap().paths.len(), 2,
                "an ordinary turn also yields after one acquisition");
            for _ in 0..2 { scheduler.hot_ready(scheduler.background_due()); }
            for id in ["first", "second"] {
                assert_eq!(crate::history::probe::live::tests::events(scheduler.context.store.db_path(), id), 2,
                    "due ordinary turns must finish their retained archive paths");
            }
            assert_eq!(state(&scheduler.context.store).0, "full");
            assert!(scheduler.owed.is_none());
        },
    );
}
