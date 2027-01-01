//! First failed predicate only; no success logs or additional authority reads.
use super::super::super::registry::CurrentFailure;
use sha2::{Digest, Sha256};
use std::sync::Mutex;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in super::super) enum Mode {
    Admission,
    Completion,
}

impl Mode {
    fn name(self) -> &'static str {
        match self {
            Self::Admission => "admission",
            Self::Completion => "completion",
        }
    }

    pub(in super::super) fn completion(self) -> bool {
        self == Self::Completion
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in super::super) enum Phase {
    RequestBinding,
    BeforeDiscovery,
    SelectedHelper,
    PeerProof,
    DiscoveredSession,
    AfterDiscovery,
}

impl Phase {
    fn name(self) -> &'static str {
        match self {
            Self::RequestBinding => "request_binding",
            Self::BeforeDiscovery => "before_discovery",
            Self::SelectedHelper => "selected_helper",
            Self::PeerProof => "peer_proof",
            Self::DiscoveredSession => "discovered_session",
            Self::AfterDiscovery => "after_discovery",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in super::super) enum Reason {
    ScopePolicy,
    ScopeConsent,
    AccountUnavailable,
    ProviderLoginUnavailable,
    ProviderLoginChanged,
    UserUnavailable,
    BindingChanged,
    RegistrationChanged,
    PeerNotLive,
    Taken(CurrentFailure),
    HelperUnavailable,
    HelperChanged,
    PeerUnverified,
    PeerIncarnationChanged,
    SessionAbsent,
    SessionNotLive,
    RequestChanged,
}

impl Reason {
    fn name(self) -> &'static str {
        match self {
            Self::ScopePolicy => "scope_policy",
            Self::ScopeConsent => "scope_consent",
            Self::AccountUnavailable => "account_unavailable",
            Self::ProviderLoginUnavailable => "provider_login_unavailable",
            Self::ProviderLoginChanged => "provider_login_changed",
            Self::UserUnavailable => "user_unavailable",
            Self::BindingChanged => "binding_changed",
            Self::RegistrationChanged => "registration_changed",
            Self::PeerNotLive => "peer_not_live",
            Self::Taken(reason) => reason.name(),
            Self::HelperUnavailable => "helper_unavailable",
            Self::HelperChanged => "helper_changed",
            Self::PeerUnverified => "peer_unverified",
            Self::PeerIncarnationChanged => "peer_incarnation_changed",
            Self::SessionAbsent => "session_absent",
            Self::SessionNotLive => "session_not_live",
            Self::RequestChanged => "request_changed",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in super::super) struct Failure {
    pub mode: Mode,
    pub phase: Phase,
    pub reason: Reason,
}

#[derive(Default)]
pub(in super::super) struct Trace(Mutex<Option<Failure>>);

impl Trace {
    pub(in super::super) fn record(&self, mode: Mode, phase: Phase, reason: Reason) {
        if let Ok(mut first) = self.0.lock() {
            first.get_or_insert(Failure {
                mode,
                phase,
                reason,
            });
        }
    }

    pub(in super::super) fn failure(&self) -> Option<Failure> {
        self.0.lock().ok().and_then(|first| *first)
    }

    /// Called only after refusal/Core return, never during an authorized send.
    pub(in super::super) fn log(&self, digest: &[u8; 32]) {
        if let Some(failure) = self.failure() {
            agent_relay_node::relay::diagnostics::write(format_args!("{}", line(failure, digest)));
        }
    }
}

fn line(failure: Failure, digest: &[u8; 32]) -> String {
    let correlation_hash =
        super::super::super::completion::correlation_id(&Sha256::digest(digest).into());
    format!(
        "[claude-native] proof mode={} phase={} reason={} correlation_hash={correlation_hash}",
        failure.mode.name(),
        failure.phase.name(),
        failure.reason.name()
    )
}

#[cfg(test)]
mod tests;
