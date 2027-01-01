//! The existing proof sequence, with its first failed local predicate retained.
use super::diagnostic::proof::{Mode, Phase, Reason, Trace};
use super::*;

pub(super) fn scope_checked(core: &Core, provider: &ProviderAccount) -> Result<Scope, Reason> {
    if !core.plugins.cloud.may_sync_identities() {
        return Err(Reason::ScopePolicy);
    }
    if !shared(core) {
        return Err(Reason::ScopeConsent);
    }
    let account = core
        .plugins
        .cloud
        .account()
        .ok_or(Reason::AccountUnavailable)?;
    let current = login(core).ok_or(Reason::ProviderLoginUnavailable)?;
    if current.fingerprint() != provider.login {
        return Err(Reason::ProviderLoginChanged);
    }
    Ok(Scope {
        site: account.site_url,
        user: account.user_id.ok_or(Reason::UserUnavailable)?,
        workspace: account.workspace_id,
        generation: core.plugins.cloud.identity_sync_generation(),
        provider_account: format!(
            "{}:{}:{}",
            provider.account,
            provider.organization,
            hex(&provider.login)
        ),
        provider_generation: 0,
    })
}

trait Checks {
    type Session;
    fn fence(&self, mode: Mode) -> Result<(), Reason>;
    fn helper(&self) -> Result<(), Reason>;
    fn peer(&self) -> Result<(), Reason>;
    fn session(&self) -> Result<Self::Session, Reason>;
}

fn observed<T>(
    trace: &Trace,
    mode: Mode,
    phase: Phase,
    value: Result<T, Reason>,
) -> Result<T, OutboundError> {
    value.map_err(|reason| {
        trace.record(mode, phase, reason);
        refused()
    })
}

fn checked<C: Checks>(checks: &C, trace: &Trace, mode: Mode) -> Result<C::Session, OutboundError> {
    observed(trace, mode, Phase::BeforeDiscovery, checks.fence(mode))?;
    observed(trace, mode, Phase::SelectedHelper, checks.helper())?;
    observed(trace, mode, Phase::PeerProof, checks.peer())?;
    let session = observed(trace, mode, Phase::DiscoveredSession, checks.session())?;
    // Discovery may block: do not carry an earlier authorization across it.
    observed(trace, mode, Phase::AfterDiscovery, checks.fence(mode))?;
    Ok(session)
}

struct Bound<'a> {
    call: &'a VerifiedCall,
    core: &'a Core,
}

impl Checks for Bound<'_> {
    type Session = DiscoveredSession;

    fn fence(&self, mode: Mode) -> Result<(), Reason> {
        let (core, call) = (self.core, self.call);
        let current = scope_checked(core, &call.provider)?;
        if !crate::copilot_dispatch::binding_current(core, &call.binding) {
            return Err(Reason::BindingChanged);
        }
        if !registration_current(core, &call.candidate) {
            return Err(Reason::RegistrationChanged);
        }
        if !peer_live(&call.peer) {
            return Err(Reason::PeerNotLive);
        }
        call.taken
            .check_current(&current, Instant::now(), mode.completion())
            .map_err(Reason::Taken)
    }

    fn helper(&self) -> Result<(), Reason> {
        let current = expected(self.core, &self.call.binding).ok_or(Reason::HelperUnavailable)?;
        if current.helper != self.call.expected.helper
            || current.arguments != self.call.expected.arguments
        {
            return Err(Reason::HelperChanged);
        }
        Ok(())
    }

    fn peer(&self) -> Result<(), Reason> {
        let peer = peer::verify(
            &SystemProcesses::default(),
            &SystemSignatures,
            &self.call.expected,
            self.call.peer.helper.0,
            agent_relay_node::relay::peer::current_uid(),
        )
        .map_err(|_| Reason::PeerUnverified)?;
        if peer.incarnation() != self.call.peer {
            return Err(Reason::PeerIncarnationChanged);
        }
        Ok(())
    }

    fn session(&self) -> Result<DiscoveredSession, Reason> {
        let session = self
            .core
            .plugins
            .sessions
            .find_session(&self.call.session.target)
            .ok_or(Reason::SessionAbsent)?;
        if !session.live {
            return Err(Reason::SessionNotLive);
        }
        Ok(session)
    }
}

impl Proof {
    pub(super) fn completion_session(
        &self,
        core: &Core,
    ) -> Result<DiscoveredSession, OutboundError> {
        self.current(core, Mode::Completion)
    }

    pub(super) fn current(
        &self,
        core: &Core,
        mode: Mode,
    ) -> Result<DiscoveredSession, OutboundError> {
        checked(
            &Bound {
                call: &self.0,
                core,
            },
            &self.0.trace,
            mode,
        )
    }
}

#[cfg(test)]
mod tests;
