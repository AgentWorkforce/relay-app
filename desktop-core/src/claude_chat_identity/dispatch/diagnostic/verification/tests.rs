use super::*;

#[test]
fn first_refusal_wins_and_can_only_be_emitted_once() {
    let trace = Trace::default();
    assert!(trace.check(true, Reason::PeerNotLive));
    assert_eq!(trace.required(Some(7), Reason::ScopeUnavailable), Some(7));
    assert!(!trace.check(false, Reason::WitnessTimeout));
    trace.record(Reason::WitnessIncomplete);
    assert_eq!(trace.take(), Some(Reason::WitnessTimeout));
    assert_eq!(trace.take(), None);
}

#[test]
fn waiting_and_success_checks_do_not_produce_a_failure() {
    let trace = Trace::default();
    for _ in 0..100 {
        assert!(trace.check(true, Reason::VerificationExpired));
        assert_eq!(
            trace.required(Some(()), Reason::RegistrationChanged),
            Some(())
        );
    }
    assert_eq!(trace.take(), None);
}

#[test]
fn closed_reasons_and_digest_only_never_export_receipt_or_input() {
    use CurrentFailure::*;
    let reasons = [
        Reason::CoreUnavailable,
        Reason::AdmissionUnavailable,
        Reason::SelectionUnavailable,
        Reason::AccountUnavailable,
        Reason::AccountUserUnavailable,
        Reason::ExpectedHelperUnavailable,
        Reason::ScopeUnavailable,
        Reason::PeerNotLive,
        Reason::VerificationExpired,
        Reason::RegistrationChanged,
        Reason::SessionAbsentOrNotLive,
        Reason::WitnessTimeout,
        Reason::WitnessJoinFailed,
        Reason::WitnessIncomplete,
        Reason::Ambiguous,
        Reason::JournalUnavailable,
        Reason::OutboundUnavailable,
        Reason::QueueCommitRefused,
        Reason::DispatchCommitRefused,
        Reason::Taken(ScopeChanged),
        Reason::Taken(ConnectionClosed),
        Reason::Taken(EpochChanged),
        Reason::Taken(Cancelled),
        Reason::Taken(QueueUnavailable),
        Reason::Taken(AdmissionExpired),
        Reason::Taken(CompletionExpired),
        Reason::Provider(Stage::ProfileNotOptedIn),
        Reason::Provider(Stage::ProfileUnauthorized),
        Reason::Provider(Stage::ProfileRateLimited),
        Reason::Provider(Stage::ProfileUnavailable),
        Reason::Provider(Stage::ProfileLimit),
        Reason::Provider(Stage::ProfileInvalid),
        Reason::Provider(Stage::ProfileLoginChanged),
        Reason::Provider(Stage::ProfileEvidenceRefused),
    ];
    let digest = [0xab; 32];
    let raw = crate::claude_chat_identity::completion::correlation_id(&digest);
    for reason in reasons {
        let name = reason.name();
        assert!(name.bytes().all(|b| b.is_ascii_lowercase() || b == b'_'));
        let text = line(reason, &digest);
        assert!(text.starts_with("[claude-native] verification reason="));
        let hash = text.split("correlation_hash=").nth(1).unwrap();
        assert_eq!(hash.len(), 64);
        assert!(hash.bytes().all(|b| b.is_ascii_hexdigit()));
        assert!(!text.contains(&raw));
        assert!(!text.contains("native-chat-call-v1."));
    }
}

#[test]
fn short_circuit_order_keeps_first_failed_predicate() {
    let trace = Trace::default();
    let mut later_called = false;
    let accepted = trace.check(false, Reason::PeerNotLive) && {
        later_called = true;
        trace.check(false, Reason::VerificationExpired)
    };
    assert!(!accepted);
    assert!(!later_called);
    assert_eq!(trace.take(), Some(Reason::PeerNotLive));
}
