use super::*;

fn scope() -> Scope {
    Scope {
        site: "fixture-site".into(),
        user: "fixture-user".into(),
        workspace: "fixture-workspace".into(),
        generation: 1,
        provider_account: "fixture-provider".into(),
        provider_generation: 1,
    }
}

fn taken(now: Instant) -> Taken {
    let registry = Registry::default();
    let queue = QueueGate::new(now + Duration::from_secs(1));
    assert!(queue.commit(now));
    Taken {
        call: Call {
            native_tool: "fixture-tool".into(),
            arguments: json!({}),
            scope: scope(),
        },
        reservation: registry.reserve_with_queue(Connection::new(), now, Some(queue)),
    }
}

#[test]
fn exact_original_deadline_and_completion_window_have_distinct_reasons() {
    let now = Instant::now();
    let call = taken(now);
    assert_eq!(
        call.check_current(&scope(), now + TTL - Duration::from_nanos(1), false),
        Ok(())
    );
    assert_eq!(
        call.check_current(&scope(), now + TTL, false),
        Err(CurrentFailure::AdmissionExpired)
    );
    assert_eq!(call.check_current(&scope(), now + TTL, true), Ok(()));
    assert_eq!(
        call.check_current(&scope(), now + COMPLETION_TTL, true),
        Err(CurrentFailure::CompletionExpired)
    );
    // The supplied clock instant, not wall time or a new check, decides both APIs.
    assert!(call.is_current(&scope(), now));
    assert!(call.completion_is_current(&scope(), now + TTL));
}

#[test]
fn failed_guards_keep_the_existing_short_circuit_priority_before_expiry() {
    let now = Instant::now();
    let mut call = taken(now);
    let mut current = scope();
    current.generation += 1;
    call.reservation.connection.0.store(true, Ordering::SeqCst);
    call.reservation.epoch.fetch_add(1, Ordering::SeqCst);
    call.reservation.cancelled.store(true, Ordering::SeqCst);
    call.reservation.queue.as_ref().unwrap().cancel();
    let expired = now + COMPLETION_TTL;
    assert_eq!(
        call.check_current(&current, expired, false),
        Err(CurrentFailure::ScopeChanged)
    );
    current = scope();
    assert_eq!(
        call.check_current(&current, expired, false),
        Err(CurrentFailure::ConnectionClosed)
    );
    call.reservation.connection.0.store(false, Ordering::SeqCst);
    assert_eq!(
        call.check_current(&current, expired, false),
        Err(CurrentFailure::EpochChanged)
    );
    call.reservation.generation.store(
        call.reservation.epoch.load(Ordering::SeqCst),
        Ordering::SeqCst,
    );
    assert_eq!(
        call.check_current(&current, expired, false),
        Err(CurrentFailure::Cancelled)
    );
    call.reservation.cancelled.store(false, Ordering::SeqCst);
    assert_eq!(
        call.check_current(&current, expired, false),
        Err(CurrentFailure::QueueUnavailable)
    );
    call.reservation.queue = None;
    assert_eq!(
        call.check_current(&current, expired, false),
        Err(CurrentFailure::AdmissionExpired)
    );
    assert_eq!(
        call.check_current(&current, expired, true),
        Err(CurrentFailure::CompletionExpired)
    );
}

#[test]
fn typed_decision_preserves_boolean_contract_across_independent_guard_states() {
    let now = Instant::now();
    for bits in 0..128 {
        let mut call = taken(now);
        let mut current = scope();
        let scope_matches = bits & 1 == 0;
        let connection_open = bits & 2 == 0;
        let epoch_matches = bits & 4 == 0;
        let cancelled = bits & 8 != 0;
        let queue_current = bits & 16 == 0;
        let admission_current = bits & 32 == 0;
        let completion_current = bits & 64 == 0;
        if !scope_matches {
            current.workspace.push_str("-other");
        }
        call.reservation
            .connection
            .0
            .store(!connection_open, Ordering::SeqCst);
        if !epoch_matches {
            call.reservation.epoch.fetch_add(1, Ordering::SeqCst);
        }
        call.reservation
            .cancelled
            .store(cancelled, Ordering::SeqCst);
        if !queue_current {
            call.reservation.queue.as_ref().unwrap().cancel();
        }
        call.reservation.deadline = if admission_current { now + TTL } else { now };
        call.reservation.completion_deadline = if completion_current {
            now + COMPLETION_TTL
        } else {
            now
        };
        let live = scope_matches && connection_open && epoch_matches && !cancelled && queue_current;
        assert_eq!(
            call.is_current(&current, now),
            live && admission_current,
            "admission case {bits}"
        );
        assert_eq!(
            call.completion_is_current(&current, now),
            live && completion_current,
            "completion case {bits}"
        );
    }
}
