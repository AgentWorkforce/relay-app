use super::*;

#[test]
fn validated_rotation_carries_only_its_unissued_ticket_without_resetting_lifetimes() {
    let registry = Registry::default();
    let now = Instant::now();
    let old = registry.reserve(Connection::new(), now);
    let own = registry.reserve(Connection::new(), now);
    let cloned = own.clone();
    assert!(registry.rotate_provider(Some(&own)));
    assert!(!old.is_current(now));
    assert!(cloned.is_current(now + Duration::from_secs(2)));
    assert_eq!(own.deadline, now + TTL);
    assert_eq!(own.completion_deadline, now + COMPLETION_TTL);
    assert!(!cloned.is_current(now + TTL));
    registry.invalidate();
    assert!(!own.is_current(now));
}

#[test]
fn external_invalidation_never_authorizes_a_carry_forward() {
    let registry = Registry::default();
    let now = Instant::now();
    let own = registry.reserve(Connection::new(), now);
    registry.invalidate(); // sign-out/account epoch changed during profile await
    let before = registry.epoch.load(Ordering::SeqCst);
    assert!(!registry.rotate_provider(Some(&own)));
    assert_eq!(registry.epoch.load(Ordering::SeqCst), before);
    assert!(!own.is_current(now));
}

#[test]
fn cancellation_close_queue_expiry_and_issued_calls_cannot_be_reopened() {
    for mode in 0..5 {
        let registry = Registry::default();
        let now = Instant::now();
        let queue = QueueGate::new(now + Duration::from_secs(12));
        let mut own = registry.reserve_with_queue(Connection::new(), now, Some(queue.clone()));
        match mode {
            0 => {
                own.cancel();
            }
            1 => {
                own.connection.0.store(true, Ordering::SeqCst);
            }
            2 => {
                queue.cancel();
            }
            3 => {
                own.deadline = now;
            }
            _ => {
                own.issued.store(true, Ordering::SeqCst);
            }
        };
        assert!(!registry.rotate_provider(Some(&own)));
        assert_eq!(registry.epoch.load(Ordering::SeqCst), 0);
    }
}

#[test]
fn another_rotation_revokes_the_first_carried_ticket_and_cross_registry_is_refused() {
    let registry = Registry::default();
    let other = Registry::default();
    let now = Instant::now();
    let first = registry.reserve(Connection::new(), now);
    assert!(registry.rotate_provider(Some(&first)));
    assert!(!other.rotate_provider(Some(&first)));
    let second = registry.reserve(Connection::new(), now);
    assert!(registry.rotate_provider(Some(&second)));
    assert!(!first.is_current(now));
    assert!(second.is_current(now));
}
