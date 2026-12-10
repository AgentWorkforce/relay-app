use super::super::proof::Process;
use super::*;
fn binding() -> Binding<String> {
    let p = |pid, parent| Process {
        pid,
        uid: 501,
        start: pid as u64,
        parent,
    };
    Binding {
        scope: Scope {
            site: "https://example.test".into(),
            workspace: "one".into(),
            account: "person".into(),
        },
        generation: "generation".into(),
        peer: Verified {
            helper: p(30, 20),
            native: p(20, 0),
            controller: p(10, 0),
            child: p(40, 30),
        },
        registration: "full original registration".into(),
    }
}
fn lease() -> Arc<Lease<String, String>> {
    Registry::default().lease(binding()).unwrap()
}
#[test]
fn cancellation_before_submission_never_calls_the_journal_or_provider() {
    let l = lease();
    l.finish("attempt", Delivery::NotSubmitted, |_, _| {
        panic!("no receipt exists")
    })
    .unwrap();
    assert_eq!(
        l.submit("attempt", "original delivery and digest", || panic!(
            "cancelled submission cannot claim"
        )),
        Err(Refused::Cancelled)
    );
    assert_eq!(
        l.submit("fresh-attempt", "original delivery and digest", || Ok(
            "exact original receipt".into()
        )),
        Ok("exact original receipt".into())
    );
}
#[test]
fn submission_before_cancellation_settles_only_its_original_receipt() {
    let l = lease();
    l.submit("attempt", "original delivery and digest", || {
        Ok("receipt-one".into())
    })
    .unwrap();
    let mut called = false;
    l.finish("attempt", Delivery::NotSubmitted, |r, o| {
        assert_eq!(r, "receipt-one");
        assert_eq!(*o, Delivery::NotSubmitted);
        called = true;
        Ok(())
    })
    .unwrap();
    assert!(called);
    l.finish("attempt", Delivery::NotSubmitted, |_, _| {
        panic!("terminal retries do not repeat side effects")
    })
    .unwrap();
    assert_eq!(
        l.finish("attempt", Delivery::Inserted, |_, _| Ok(())),
        Err(Refused::ReceiptChanged)
    );
}
#[test]
fn a_failed_receipt_save_stays_submitted_and_blocks_another_claim() {
    let l = lease();
    l.submit("one", "original delivery and digest", || {
        Ok("receipt".into())
    })
    .unwrap();
    assert_eq!(
        l.finish("one", Delivery::Inserted, |_, _| Err(Refused::Unavailable)),
        Err(Refused::Unavailable)
    );
    assert_eq!(
        l.submit("two", "original delivery and digest", || panic!(
            "active receipt must retain ownership"
        )),
        Err(Refused::Busy)
    );
    assert_eq!(
        l.submit("one", "original delivery and digest", || panic!(
            "idempotent read must not recreate receipt"
        )),
        Ok("receipt".into())
    );
}
#[test]
fn one_poll_per_helper_is_released_without_consuming_on_drop() {
    let l = lease();
    let poll = l.poll().unwrap();
    assert!(matches!(l.poll(), Err(Refused::Busy)));
    drop(poll);
    assert!(l.poll().is_ok());
    assert_eq!(
        l.submit("one", "original delivery and digest", || Ok(
            "receipt".into()
        )),
        Ok("receipt".into())
    );
}
#[test]
fn workspace_registration_and_process_generation_cannot_rebind_a_live_lease() {
    let registry: Registry<String, String> = Registry::default();
    registry.lease(binding()).unwrap();
    for n in 0..4 {
        let mut b = binding();
        match n {
            0 => b.scope.workspace = "other".into(),
            1 => b.registration = "changed full registration".into(),
            2 => b.generation = "replaced".into(),
            _ => b.peer.child.start = 999,
        }
        assert!(matches!(registry.lease(b), Err(Refused::BindingChanged)));
    }
}
#[test]
fn retiring_the_exact_birth_returns_unknown_claims_and_closes_retained_handles() {
    let registry = Registry::default();
    let l = registry.lease(binding()).unwrap();
    l.submit("one", "original delivery and digest", || {
        Ok("receipt-one".to_owned())
    })
    .unwrap();
    assert!(registry.retire(501, 30, 999).unwrap().is_empty());
    assert_eq!(registry.retire(501, 30, 30).unwrap(), vec!["receipt-one"]);
    assert_eq!(
        l.submit("two", "original delivery and digest", || panic!(
            "retired lease cannot submit"
        )),
        Err(Refused::BindingChanged)
    );
    assert!(matches!(l.poll(), Err(Refused::BindingChanged)));
}

#[test]
fn a_reused_ticket_cannot_borrow_the_receipt_for_changed_content() {
    let l = lease();
    l.submit("ticket", "original delivery and digest", || {
        Ok("receipt".to_owned())
    })
    .unwrap();
    assert_eq!(
        l.submit("ticket", "changed delivery or digest", || panic!(
            "changed content cannot claim"
        )),
        Err(Refused::ReceiptChanged)
    );
    assert_eq!(
        l.submit("ticket", "original delivery and digest", || panic!(
            "exact retry is a read"
        )),
        Ok("receipt".to_owned())
    );
}
