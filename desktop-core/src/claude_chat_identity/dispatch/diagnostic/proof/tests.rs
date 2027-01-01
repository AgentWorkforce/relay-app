use super::*;

#[test]
fn first_failure_is_retained_across_later_checks_without_logging_success() {
    let trace = Trace::default();
    assert_eq!(trace.failure(), None);
    trace.record(
        Mode::Admission,
        Phase::AfterDiscovery,
        Reason::Taken(CurrentFailure::AdmissionExpired),
    );
    trace.record(
        Mode::Completion,
        Phase::BeforeDiscovery,
        Reason::BindingChanged,
    );
    assert_eq!(
        trace.failure(),
        Some(Failure {
            mode: Mode::Admission,
            phase: Phase::AfterDiscovery,
            reason: Reason::Taken(CurrentFailure::AdmissionExpired)
        })
    );
}

#[test]
fn formatted_trace_has_only_closed_labels_and_a_hashed_correlation() {
    let digest = [7; 32];
    let text = line(
        Failure {
            mode: Mode::Admission,
            phase: Phase::AfterDiscovery,
            reason: Reason::Taken(CurrentFailure::AdmissionExpired),
        },
        &digest,
    );
    assert!(text.starts_with("[claude-native] proof mode=admission phase=after_discovery reason=admission_expired correlation_hash="));
    assert!(!text.contains(&"07".repeat(32)));
    let hash = text.rsplit('=').next().unwrap();
    assert_eq!(hash.len(), 64);
    assert!(hash.bytes().all(|b| b.is_ascii_hexdigit()));
    assert_ne!(
        text,
        line(
            Failure {
                mode: Mode::Admission,
                phase: Phase::AfterDiscovery,
                reason: Reason::Taken(CurrentFailure::AdmissionExpired)
            },
            &[8; 32]
        )
    );
}
