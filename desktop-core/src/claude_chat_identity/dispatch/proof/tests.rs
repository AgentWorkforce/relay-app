use super::super::diagnostic::proof::Failure;
use super::*;
use crate::claude_chat_identity::registry::CurrentFailure;
use std::cell::{Cell, RefCell};

struct Fixture {
    calls: RefCell<Vec<&'static str>>,
    fences: Cell<usize>,
    failure: Option<(Phase, Reason)>,
}

impl Fixture {
    fn new(failure: Option<(Phase, Reason)>) -> Self {
        Self {
            calls: RefCell::new(Vec::new()),
            fences: Cell::new(0),
            failure,
        }
    }

    fn step(&self, name: &'static str, phase: Phase) -> Result<(), Reason> {
        self.calls.borrow_mut().push(name);
        match self.failure {
            Some((failed, reason)) if failed == phase => Err(reason),
            _ => Ok(()),
        }
    }
}

impl Checks for Fixture {
    type Session = u8;

    fn fence(&self, _: Mode) -> Result<(), Reason> {
        let pass = self.fences.get();
        self.fences.set(pass + 1);
        if pass == 0 {
            self.step("before", Phase::BeforeDiscovery)
        } else {
            self.step("after", Phase::AfterDiscovery)
        }
    }
    fn helper(&self) -> Result<(), Reason> {
        self.step("helper", Phase::SelectedHelper)
    }
    fn peer(&self) -> Result<(), Reason> {
        self.step("peer", Phase::PeerProof)
    }
    fn session(&self) -> Result<u8, Reason> {
        self.step("discovery", Phase::DiscoveredSession)?;
        Ok(42)
    }
}

#[test]
fn successful_production_sequence_checks_both_fences_and_discovers_only_once() {
    let checks = Fixture::new(None);
    let trace = Trace::default();
    assert_eq!(checked(&checks, &trace, Mode::Admission).unwrap(), 42);
    assert_eq!(
        *checks.calls.borrow(),
        ["before", "helper", "peer", "discovery", "after"]
    );
    assert_eq!(trace.failure(), None);
}

#[test]
fn failure_records_its_original_phase_without_probing_later_checks() {
    let cases = [
        (Phase::BeforeDiscovery, Reason::ProviderLoginUnavailable, 1),
        (Phase::SelectedHelper, Reason::HelperChanged, 2),
        (Phase::PeerProof, Reason::PeerUnverified, 3),
        (Phase::DiscoveredSession, Reason::SessionAbsent, 4),
    ];
    for (phase, reason, count) in cases {
        let checks = Fixture::new(Some((phase, reason)));
        let trace = Trace::default();
        let error = checked(&checks, &trace, Mode::Admission).unwrap_err();
        let original = refused();
        assert_eq!(
            (error.status, error.code, error.message),
            (original.status, original.code, original.message)
        );
        assert_eq!(checks.calls.borrow().len(), count);
        assert_eq!(
            trace.failure().unwrap(),
            Failure {
                mode: Mode::Admission,
                phase,
                reason
            }
        );
    }
}

#[test]
fn expiry_after_a_successful_discovery_refuses_without_refresh_or_second_lookup() {
    let reason = Reason::Taken(CurrentFailure::AdmissionExpired);
    let checks = Fixture::new(Some((Phase::AfterDiscovery, reason)));
    let trace = Trace::default();
    assert!(checked(&checks, &trace, Mode::Admission).is_err());
    assert_eq!(
        *checks.calls.borrow(),
        ["before", "helper", "peer", "discovery", "after"]
    );
    let failure = trace.failure().unwrap();
    assert_eq!(failure.phase, Phase::AfterDiscovery);
    assert_eq!(failure.reason, reason);
}

#[test]
fn completion_uses_the_same_sequence_but_retains_its_distinct_lifetime_reason() {
    let reason = Reason::Taken(CurrentFailure::CompletionExpired);
    let checks = Fixture::new(Some((Phase::BeforeDiscovery, reason)));
    let trace = Trace::default();
    assert!(checked(&checks, &trace, Mode::Completion).is_err());
    assert_eq!(*checks.calls.borrow(), ["before"]);
    assert_eq!(trace.failure().unwrap().mode, Mode::Completion);
    assert_eq!(trace.failure().unwrap().reason, reason);
}
