use super::*;

const START: u64 = 1_000;

fn scope() -> Scope {
    Scope {
        site: "https://relay.example".into(),
        user: "owner".into(),
        workspace: "workspace".into(),
        generation: 3,
        provider_account: "account:organization:full-login-fingerprint".into(),
        provider_generation: 4,
    }
}

fn witness(number: u8) -> Witness {
    Witness {
        session: "cse_private_native_session".into(),
        tool_use_id: format!("tool-{number}"),
        request_id: format!("request-{number}"),
        call_id: format!("call-{number}"),
    }
}

fn result(number: u8) -> Value {
    json!({"state":"completed","from":"native-chat-a","to":"same-peer","message_id":format!("message-{number}")})
}

fn prepared(journal: &Journal, number: u8) {
    journal.register([number; 32], &scope(), START).unwrap();
    journal
        .begin_dispatch([number; 32], &witness(number), START + 1)
        .unwrap();
    journal
        .record_result([number; 32], &result(number), START + 2)
        .unwrap();
}

#[test]
fn result_crossing_verification_deadline_is_durable_and_correlated() {
    let root = tempfile::tempdir().unwrap();
    let journal = Journal::open(root.path()).unwrap();
    journal.register([1; 32], &scope(), START).unwrap();
    journal
        .begin_dispatch([1; 32], &witness(1), START + 29_000)
        .unwrap();
    journal
        .record_result([1; 32], &result(1), START + 31_000)
        .unwrap();
    let value = journal.status([1; 32], &scope(), START + 31_001).unwrap();
    assert_eq!(value["state"], "completed");
    assert_eq!(value["result"]["message_id"], "message-1");
    assert_eq!(value["native_call"]["tool_use_id"], "tool-1");
    assert!(journal
        .begin_dispatch([1; 32], &witness(1), START + 31_002)
        .is_err());
    drop(journal);
    let journal = Journal::open(root.path()).unwrap();
    let value = journal.status([1; 32], &scope(), START + 32_000).unwrap();
    assert_eq!(value["result"], result(1));
    assert_eq!(value["notice"]["state"], "in_doubt");
}

#[test]
fn pending_expiry_and_interrupted_recovery_have_no_guessed_sender_or_witness() {
    let root = tempfile::tempdir().unwrap();
    let journal = Journal::open(root.path()).unwrap();
    journal.register([1; 32], &scope(), START).unwrap();
    journal.register([2; 32], &scope(), START).unwrap();
    let value = journal.status([1; 32], &scope(), START + 30_000).unwrap();
    assert_eq!(value["state"], "not_sent");
    assert_eq!(value["reason"], "verification_expired");
    assert!(value.get("native_call").is_none());
    assert!(value.get("result").is_none());
    assert!(value.get("from").is_none());
    assert!(value.get("to").is_none());
    assert_eq!(
        journal.begin_dispatch([1; 32], &witness(1), START + 30_000),
        Err(Error::State)
    );
    drop(journal);
    let journal = Journal::open(root.path()).unwrap();
    let value = journal.status([2; 32], &scope(), START + 2).unwrap();
    assert_eq!(value["state"], "not_sent");
    assert_eq!(value["reason"], "verification_interrupted");
    assert!(value.get("native_call").is_none());
    assert!(journal.begin_notice([2; 32], START + 3).is_err());
}

#[test]
fn crash_at_dispatch_barrier_is_unknown_and_never_becomes_sendable_again() {
    let root = tempfile::tempdir().unwrap();
    let journal = Journal::open(root.path()).unwrap();
    journal.register([1; 32], &scope(), START).unwrap();
    journal
        .begin_dispatch([1; 32], &witness(1), START + 1)
        .unwrap();
    drop(journal);
    let journal = Journal::open(root.path()).unwrap();
    let value = journal.status([1; 32], &scope(), START + 2).unwrap();
    assert_eq!(value["state"], "unconfirmed");
    assert_eq!(value["native_call"]["call_id"], "call-1");
    assert_eq!(
        journal.begin_dispatch([1; 32], &witness(1), START + 3),
        Err(Error::State)
    );
    assert_eq!(
        journal.register([1; 32], &scope(), START + 3),
        Err(Error::State)
    );
    assert_eq!(
        journal.terminal_no_dispatch([1; 32], "cancelled", START + 3),
        Err(Error::State)
    );
}

#[test]
fn supervised_interruption_settles_each_barrier_without_losing_known_results() {
    let root = tempfile::tempdir().unwrap();
    let journal = Journal::open(root.path()).unwrap();
    journal.register([1; 32], &scope(), START).unwrap();
    journal.register([2; 32], &scope(), START).unwrap();
    journal
        .begin_dispatch([2; 32], &witness(2), START + 1)
        .unwrap();
    prepared(&journal, 3);
    prepared(&journal, 4);
    let stale_attempt = journal.begin_notice([4; 32], START + 3).unwrap();
    prepared(&journal, 5);
    let delivered = journal.begin_notice([5; 32], START + 3).unwrap();
    journal
        .settle_notice(delivered, &InjectOutcome::Delivered, START + 4)
        .unwrap();
    for number in 1..=5 {
        journal.interrupted([number; 32], START + 31_000).unwrap();
    }
    let pending = journal.status([1; 32], &scope(), START + 31_001).unwrap();
    assert_eq!(pending["state"], "not_sent");
    assert_eq!(pending["reason"], "verification_interrupted");
    assert!(pending.get("native_call").is_none());
    let dispatched = journal.status([2; 32], &scope(), START + 31_001).unwrap();
    assert_eq!(dispatched["state"], "unconfirmed");
    assert_eq!(dispatched["notice"]["state"], "ready");
    assert_eq!(
        journal.begin_dispatch([2; 32], &witness(2), START + 31_001),
        Err(Error::State)
    );
    assert_eq!(
        journal.status([3; 32], &scope(), START + 31_001).unwrap()["result"],
        result(3)
    );
    assert_eq!(
        journal.status([3; 32], &scope(), START + 31_001).unwrap()["notice"]["state"],
        "ready"
    );
    let attempted = journal.status([4; 32], &scope(), START + 31_001).unwrap();
    assert_eq!(attempted["result"], result(4));
    assert_eq!(attempted["notice"]["state"], "in_doubt");
    assert_eq!(
        journal.settle_notice(stale_attempt, &InjectOutcome::Delivered, START + 31_002),
        Err(Error::State)
    );
    assert!(matches!(
        journal.begin_notice([4; 32], START + 31_002),
        Err(Error::State)
    ));
    assert_eq!(
        journal.status([5; 32], &scope(), START + 31_001).unwrap()["notice"]["state"],
        "delivered"
    );
    // Repeating the supervisor handback is idempotent and survives a reopen.
    journal.interrupted([2; 32], START + 31_002).unwrap();
    drop(journal);
    let journal = Journal::open(root.path()).unwrap();
    assert_eq!(
        journal.status([2; 32], &scope(), START + 31_003).unwrap()["state"],
        "unconfirmed"
    );
    assert_eq!(
        journal.status([4; 32], &scope(), START + 31_003).unwrap()["notice"]["state"],
        "in_doubt"
    );
    assert_eq!(
        journal.status([5; 32], &scope(), START + 31_003).unwrap()["result"],
        result(5)
    );
}

#[test]
fn native_notice_retry_is_uncertain_and_never_reopens_original_send() {
    let root = tempfile::tempdir().unwrap();
    let journal = Journal::open(root.path()).unwrap();
    prepared(&journal, 1);
    let attempt = journal.begin_notice([1; 32], START + 3).unwrap();
    assert!(attempt.text().contains(&correlation_id(&[1; 32])));
    assert!(attempt.text().contains("tool-1"));
    journal
        .settle_notice(
            attempt,
            &InjectOutcome::Retry("not a trustworthy no-send certificate".into()),
            START + 4,
        )
        .unwrap();
    assert!(matches!(
        journal.begin_notice([1; 32], START + 5),
        Err(Error::State)
    ));
    assert!(matches!(
        journal.begin_notice([1; 32], START + 60_000),
        Err(Error::State)
    ));
    assert_eq!(
        journal.begin_dispatch([1; 32], &witness(1), START + 5),
        Err(Error::State)
    );
    let status = journal.status([1; 32], &scope(), START + 60_000).unwrap();
    assert_eq!(status["notice"]["state"], "in_doubt");
    assert_eq!(status["result"], result(1));
}

#[test]
fn refused_uncertain_and_queue_acceptance_outcomes_never_get_automatic_retry() {
    for (outcome, expected) in [
        (InjectOutcome::Refused("permanent".into()), "refused"),
        (InjectOutcome::InDoubt("possibly sent".into()), "in_doubt"),
        (
            InjectOutcome::Waiting("not an explicit no-send certificate".into()),
            "in_doubt",
        ),
        (InjectOutcome::Accepted("queued".into()), "in_doubt"),
        (InjectOutcome::WaitingForTurn("queued".into()), "in_doubt"),
    ] {
        let root = tempfile::tempdir().unwrap();
        let journal = Journal::open(root.path()).unwrap();
        prepared(&journal, 1);
        let attempt = journal.begin_notice([1; 32], START + 3).unwrap();
        journal.settle_notice(attempt, &outcome, START + 4).unwrap();
        drop(journal);
        let journal = Journal::open(root.path()).unwrap();
        assert_eq!(
            journal.status([1; 32], &scope(), START + 5).unwrap()["notice"]["state"],
            expected
        );
        assert!(matches!(
            journal.begin_notice([1; 32], START + 2_000),
            Err(Error::State)
        ));
        assert_eq!(
            journal.begin_dispatch([1; 32], &witness(1), START + 5),
            Err(Error::State)
        );
    }
}

#[test]
fn crash_during_notice_stays_uncertain_even_if_old_worker_later_reports_delivered() {
    let root = tempfile::tempdir().unwrap();
    let journal = Journal::open(root.path()).unwrap();
    prepared(&journal, 1);
    let stale_attempt = journal.begin_notice([1; 32], START + 3).unwrap();
    drop(journal);
    let journal = Journal::open(root.path()).unwrap();
    assert_eq!(
        journal.status([1; 32], &scope(), START + 4).unwrap()["notice"]["state"],
        "in_doubt"
    );
    assert_eq!(
        journal.settle_notice(stale_attempt, &InjectOutcome::Delivered, START + 5),
        Err(Error::State)
    );
    assert!(matches!(
        journal.begin_notice([1; 32], START + 2_000),
        Err(Error::State)
    ));
}

#[test]
fn same_peer_out_of_order_calls_keep_independent_native_correlation_and_results() {
    let root = tempfile::tempdir().unwrap();
    let journal = Journal::open(root.path()).unwrap();
    for number in [1, 2] {
        journal.register([number; 32], &scope(), START).unwrap();
        journal
            .begin_dispatch([number; 32], &witness(number), START + 1)
            .unwrap();
    }
    journal
        .record_result([2; 32], &result(2), START + 2)
        .unwrap();
    journal
        .record_result(
            [1; 32],
            &json!({"state":"unconfirmed","error":"private upstream error"}),
            START + 3,
        )
        .unwrap();
    let second = journal.begin_notice([2; 32], START + 4).unwrap();
    let first = journal.begin_notice([1; 32], START + 5).unwrap();
    assert!(second.text().contains("tool-2"));
    assert!(!second.text().contains("tool-1"));
    assert!(first.text().contains("tool-1"));
    assert!(!first.text().contains("tool-2"));
    assert!(!first.text().contains("private upstream error"));
    assert_ne!(first.key(), second.key());
    journal
        .settle_notice(first, &InjectOutcome::Refused("gone".into()), START + 6)
        .unwrap();
    journal
        .settle_notice(second, &InjectOutcome::Delivered, START + 7)
        .unwrap();
    assert_eq!(
        journal.status([1; 32], &scope(), START + 8).unwrap()["state"],
        "unconfirmed"
    );
    assert_eq!(
        journal.status([2; 32], &scope(), START + 8).unwrap()["result"]["message_id"],
        "message-2"
    );
}

#[test]
fn stable_full_scope_allows_read_recovery_only_and_never_cross_account_lookup() {
    let root = tempfile::tempdir().unwrap();
    let journal = Journal::open(root.path()).unwrap();
    prepared(&journal, 1);
    let mut current = scope();
    current.generation += 1;
    current.provider_generation += 1;
    assert_eq!(
        journal.status([1; 32], &current, START + 3).unwrap()["state"],
        "completed"
    );
    assert_eq!(
        journal.begin_dispatch([1; 32], &witness(1), START + 3),
        Err(Error::State)
    );
    for field in ["site", "user", "workspace", "provider"] {
        let mut wrong = current.clone();
        match field {
            "site" => wrong.site.push_str(".other"),
            "user" => wrong.user.push_str("other"),
            "workspace" => wrong.workspace.push_str("other"),
            _ => wrong.provider_account.push_str("rotated-login"),
        }
        assert_eq!(
            journal.status([1; 32], &wrong, START + 4),
            Err(Error::ScopeMismatch)
        );
    }
}

#[test]
fn result_storage_and_notice_drop_all_unapproved_fields_and_raw_provider_errors() {
    let root = tempfile::tempdir().unwrap();
    let journal = Journal::open(root.path()).unwrap();
    journal.register([1; 32], &scope(), START).unwrap();
    journal
        .begin_dispatch([1; 32], &witness(1), START + 1)
        .unwrap();
    let mut value = result(1);
    for field in [
        "text",
        "arguments",
        "token",
        "thinking",
        "from_address",
        "unexpected",
    ] {
        value[field] = "DO_NOT_PERSIST_SECRET".into();
    }
    journal.record_result([1; 32], &value, START + 2).unwrap();
    let attempt = journal.begin_notice([1; 32], START + 3).unwrap();
    assert!(!attempt.text().contains("DO_NOT_PERSIST_SECRET"));
    journal
        .settle_notice(
            attempt,
            &InjectOutcome::InDoubt("DO_NOT_PERSIST_SECRET".into()),
            START + 4,
        )
        .unwrap();
    let bytes = std::fs::read(&journal.path).unwrap();
    let text = String::from_utf8(bytes).unwrap();
    assert!(!text.contains("DO_NOT_PERSIST_SECRET"));
    assert!(!text.contains("from_address"));
    assert!(!text.contains("cse_private_native_session"));
    assert!(!text.contains("full-login-fingerprint"));
    assert_eq!(
        journal.terminal_no_dispatch([2; 32], "a raw provider error", START),
        Err(Error::Invalid)
    );
}

#[test]
fn capacity_never_evicts_live_send_or_notice_and_expired_settled_records_can_be_pruned() {
    let root = tempfile::tempdir().unwrap();
    let journal = Journal::open(root.path()).unwrap();
    // One transaction keeps the capacity fixture small; normal methods still
    // govern the live barriers and the capacity/pruning behavior under test.
    journal.register([0; 32], &scope(), START).unwrap();
    journal
        .begin_dispatch([0; 32], &witness(0), START + 1)
        .unwrap();
    journal
        .change(|state| {
            let template = state.records[&correlation_id(&[0; 32])].clone();
            for number in 1..MAX_RECORDS {
                let mut record = template.clone();
                record.stage = Stage::NoDispatch {
                    reason: "cancelled".into(),
                };
                record.witness = None;
                state
                    .records
                    .insert(correlation_id(&[number as u8; 32]), record);
            }
            Ok(())
        })
        .unwrap();
    let fresh = [128u8; 32].map(|b| b.wrapping_add(1));
    // Distinct from the fixture's repeated-byte digests.
    let mut fresh = fresh;
    fresh[0] = 42;
    assert_eq!(
        journal.register(fresh, &scope(), START + 2),
        Err(Error::Capacity)
    );
    journal
        .register(fresh, &scope(), START + RETAIN_MS + 1)
        .unwrap();
    assert_eq!(
        journal
            .status([0; 32], &scope(), START + RETAIN_MS + 2)
            .unwrap()["state"],
        "dispatching"
    );
}

#[test]
fn journal_lock_prevents_concurrent_recovery_and_corruption_is_not_overwritten() {
    let root = tempfile::tempdir().unwrap();
    let journal = Journal::open(root.path()).unwrap();
    assert!(matches!(
        Journal::open(root.path()),
        Err(Error::Unavailable)
    ));
    let path = journal.path.clone();
    drop(journal);
    private_fs::write_atomic(&path, b"not valid journal data").unwrap();
    assert!(matches!(Journal::open(root.path()), Err(Error::Invalid)));
    assert_eq!(std::fs::read(path).unwrap(), b"not valid journal data");
}

#[test]
fn failed_durable_barrier_blocks_all_later_effect_barriers_until_recovery() {
    let root = tempfile::tempdir().unwrap();
    let journal = Journal::open(root.path()).unwrap();
    journal.register([1; 32], &scope(), START).unwrap();
    let saved = journal.path.with_extension("saved");
    std::fs::rename(&journal.path, &saved).unwrap();
    // Atomic replacement cannot replace a directory. This simulates a durable
    // write failure without changing profile permissions or using live stores.
    std::fs::create_dir(&journal.path).unwrap();
    assert_eq!(
        journal.begin_dispatch([1; 32], &witness(1), START + 1),
        Err(Error::Unavailable)
    );
    std::fs::remove_dir(&journal.path).unwrap();
    std::fs::rename(&saved, &journal.path).unwrap();
    assert_eq!(
        journal.begin_dispatch([1; 32], &witness(1), START + 2),
        Err(Error::Unavailable)
    );
    assert_eq!(
        journal.record_result([1; 32], &result(1), START + 3),
        Err(Error::Unavailable)
    );
    drop(journal);
    let journal = Journal::open(root.path()).unwrap();
    let value = journal.status([1; 32], &scope(), START + 4).unwrap();
    assert_eq!(value["state"], "not_sent");
    assert_eq!(value["reason"], "verification_interrupted");
}

#[test]
fn recovered_ready_and_legacy_retry_never_authorize_completion_replay() {
    let root = tempfile::tempdir().unwrap();
    let journal = Journal::open(root.path()).unwrap();
    for number in [1, 2, 3] {
        prepared(&journal, number);
    }
    journal
        .change(|state| {
            let legacy = record_mut(state, &[2; 32])?;
            legacy.notice = Notice::Retry {
                not_before_ms: START + 4,
            };
            legacy.attempts = MAX_NOTICE_ATTEMPTS;
            // Legacy Ready with an earlier attempt must also never be replayed.
            record_mut(state, &[3; 32])?.attempts = 1;
            Ok(())
        })
        .unwrap();
    assert!(matches!(
        journal.begin_notice([2; 32], START + 60_000),
        Err(Error::State)
    ));
    assert!(matches!(
        journal.begin_notice([3; 32], START + 60_000),
        Err(Error::State)
    ));
    drop(journal);
    let journal = Journal::open(root.path()).unwrap();
    for number in [1, 2, 3] {
        assert!(matches!(
            journal.begin_notice([number; 32], START + 60_000),
            Err(Error::State)
        ));
        assert_eq!(
            journal.begin_dispatch([number; 32], &witness(number), START + 60_000),
            Err(Error::State)
        );
        let value = journal
            .status([number; 32], &scope(), START + 60_000)
            .unwrap();
        assert_eq!(value["notice"]["state"], "in_doubt");
        assert_eq!(value["result"], result(number));
    }
    // Zero attempted notices is a valid recovery-only uncertain state on later opens.
    drop(journal);
    let journal = Journal::open(root.path()).unwrap();
    assert_eq!(
        journal.status([1; 32], &scope(), START + 60_001).unwrap()["notice"]["attempts"],
        0
    );
}

#[test]
fn expired_notice_retains_known_result_for_status_without_reopening_send() {
    let root = tempfile::tempdir().unwrap();
    let journal = Journal::open(root.path()).unwrap();
    prepared(&journal, 1);
    assert!(matches!(
        journal.begin_notice([1; 32], START + RETAIN_MS + 3),
        Err(Error::Expired)
    ));
    assert_eq!(
        journal
            .status([1; 32], &scope(), START + RETAIN_MS + 4)
            .unwrap()["result"],
        result(1)
    );
    assert_eq!(
        journal.begin_dispatch([1; 32], &witness(1), START + RETAIN_MS + 5),
        Err(Error::State)
    );
}

mod adapter;

#[cfg(unix)]
#[test]
fn private_modes_and_symlink_rejection() {
    use std::os::unix::{fs::symlink, fs::PermissionsExt};
    let root = tempfile::tempdir().unwrap();
    let journal = Journal::open(root.path()).unwrap();
    assert_eq!(
        std::fs::metadata(&journal.path)
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    assert_eq!(
        std::fs::metadata(journal.path.parent().unwrap())
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o700
    );
    let path = journal.path.clone();
    drop(journal);
    let outside = root.path().join("outside");
    std::fs::rename(&path, &outside).unwrap();
    symlink(&outside, &path).unwrap();
    assert!(matches!(
        Journal::open(root.path()),
        Err(Error::Unavailable)
    ));
}
