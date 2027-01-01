//! Owner-local refusal stages. No caller or provider value reaches this log.
use super::provider;

mod peer;
pub(super) mod proof;
mod send;
pub(super) mod verification;
pub(super) use peer::{verify as verify_peer, Method as PeerMethod, Outcome as PeerOutcome};
pub(super) use send::error as send_error;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stage {
    EnvelopeUnavailable,
    BindingUnavailable,
    PeerUnavailable,
    CandidatesUnavailable,
    AdmissionUnavailable,
    LoginUnavailable,
    ProfileNotOptedIn,
    ProfileUnauthorized,
    ProfileRateLimited,
    ProfileUnavailable,
    ProfileLimit,
    ProfileInvalid,
    ProfileLoginChanged,
    ProfileEvidenceRefused,
    ScopeChanged,
    SelectionUnavailable,
    TransportUnavailable,
    JournalUnavailable,
    PendingUnavailable,
}

impl Stage {
    fn name(self) -> &'static str {
        match self {
            Self::EnvelopeUnavailable => "envelope_unavailable",
            Self::BindingUnavailable => "binding_unavailable",
            Self::PeerUnavailable => "peer_unavailable",
            Self::CandidatesUnavailable => "candidates_unavailable",
            Self::AdmissionUnavailable => "admission_unavailable",
            Self::LoginUnavailable => "login_unavailable",
            Self::ProfileNotOptedIn => "profile_not_opted_in",
            Self::ProfileUnauthorized => "profile_unauthorized",
            Self::ProfileRateLimited => "profile_rate_limited",
            Self::ProfileUnavailable => "profile_unavailable",
            Self::ProfileLimit => "profile_limit",
            Self::ProfileInvalid => "profile_invalid",
            Self::ProfileLoginChanged => "profile_login_changed",
            Self::ProfileEvidenceRefused => "profile_evidence_refused",
            Self::ScopeChanged => "scope_changed",
            Self::SelectionUnavailable => "selection_unavailable",
            Self::TransportUnavailable => "transport_unavailable",
            Self::JournalUnavailable => "journal_unavailable",
            Self::PendingUnavailable => "pending_unavailable",
        }
    }

    pub(super) fn profile(refusal: provider::Refusal) -> Self {
        match refusal {
            provider::Refusal::NotOptedIn => Self::ProfileNotOptedIn,
            provider::Refusal::Unauthorized => Self::ProfileUnauthorized,
            provider::Refusal::RateLimited => Self::ProfileRateLimited,
            provider::Refusal::Unavailable => Self::ProfileUnavailable,
            provider::Refusal::Limit => Self::ProfileLimit,
            provider::Refusal::Invalid => Self::ProfileInvalid,
            provider::Refusal::LoginChanged => Self::ProfileLoginChanged,
            provider::Refusal::Evidence(_) => Self::ProfileEvidenceRefused,
        }
    }
}

fn line(stage: Stage) -> String {
    format!("[claude-native] refused stage={}", stage.name())
}

/// Existing bounded, private Core diagnostics and its existing stderr mirror.
/// Only the static enum is accepted, never errors, requests, IDs or credentials.
pub(super) fn log(stage: Stage) {
    agent_relay_node::relay::diagnostics::write(format_args!("{}", line(stage)));
}

pub(super) fn required<T>(value: Option<T>, stage: Stage) -> Option<T> {
    if value.is_none() {
        log(stage);
    }
    value
}

#[cfg(test)]
#[path = "diagnostic_tests.rs"]
mod tests;
