//! First pre-dispatch refusal only. No caller/provider text is accepted.
use super::super::super::registry::CurrentFailure;
use super::Stage;
use sha2::{Digest, Sha256};
use std::sync::Mutex;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in super::super) enum Reason {
    CoreUnavailable,
    AdmissionUnavailable,
    SelectionUnavailable,
    AccountUnavailable,
    AccountUserUnavailable,
    ExpectedHelperUnavailable,
    ScopeUnavailable,
    PeerNotLive,
    VerificationExpired,
    Taken(CurrentFailure),
    RegistrationChanged,
    SessionAbsentOrNotLive,
    WitnessTimeout,
    WitnessJoinFailed,
    Provider(Stage),
    WitnessIncomplete,
    Ambiguous,
    JournalUnavailable,
    OutboundUnavailable,
    QueueCommitRefused,
    DispatchCommitRefused,
}
impl Reason {
    fn name(self) -> &'static str {
        match self {
            Self::CoreUnavailable => "core_unavailable",
            Self::AdmissionUnavailable => "admission_unavailable",
            Self::SelectionUnavailable => "selection_unavailable",
            Self::AccountUnavailable => "account_unavailable",
            Self::AccountUserUnavailable => "account_user_unavailable",
            Self::ExpectedHelperUnavailable => "expected_helper_unavailable",
            Self::ScopeUnavailable => "scope_unavailable",
            Self::PeerNotLive => "peer_not_live",
            Self::VerificationExpired => "verification_expired",
            Self::Taken(reason) => reason.name(),
            Self::RegistrationChanged => "registration_changed",
            Self::SessionAbsentOrNotLive => "session_absent_or_not_live",
            Self::WitnessTimeout => "witness_timeout",
            Self::WitnessJoinFailed => "witness_join_failed",
            Self::Provider(stage) => stage.name(),
            Self::WitnessIncomplete => "witness_incomplete",
            Self::Ambiguous => "ambiguous",
            Self::JournalUnavailable => "journal_unavailable",
            Self::OutboundUnavailable => "outbound_unavailable",
            Self::QueueCommitRefused => "queue_commit_refused",
            Self::DispatchCommitRefused => "dispatch_commit_refused",
        }
    }
}
#[derive(Default)]
pub(in super::super) struct Trace(Mutex<Option<Reason>>);
impl Trace {
    pub(in super::super) fn record(&self, reason: Reason) {
        if let Ok(mut first) = self.0.lock() {
            first.get_or_insert(reason);
        }
    }
    pub(in super::super) fn required<T>(&self, value: Option<T>, reason: Reason) -> Option<T> {
        if value.is_none() {
            self.record(reason);
        }
        value
    }
    pub(in super::super) fn check(&self, value: bool, reason: Reason) -> bool {
        if !value {
            self.record(reason);
        }
        value
    }
    fn take(&self) -> Option<Reason> {
        self.0.lock().ok().and_then(|mut first| first.take())
    }
    pub(in super::super) fn log(&self, digest: &[u8; 32]) {
        if let Some(reason) = self.take() {
            agent_relay_node::relay::diagnostics::write(format_args!("{}", line(reason, digest)));
        }
    }
}
fn line(reason: Reason, digest: &[u8; 32]) -> String {
    let hash = super::super::super::completion::correlation_id(&Sha256::digest(digest).into());
    format!(
        "[claude-native] verification reason={} correlation_hash={hash}",
        reason.name()
    )
}
#[cfg(test)]
mod tests;
