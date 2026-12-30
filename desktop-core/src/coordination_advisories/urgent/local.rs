//! The local delivery adapter for urgent advisories.

use super::{Delivery, Observation};
use agent_relay_node::relay::daemon::Core;
use agent_relay_node::relay::inject::InjectOutcome;
use agent_relay_node::relay::store::Target;
use futures_util::future::BoxFuture;
use std::sync::Arc;

/// Whether this build's platform can request a system notification at all.
pub(in crate::coordination_advisories) fn platform_notifies() -> bool {
    cfg!(any(target_os = "macos", target_os = "linux", windows))
}

pub(in crate::coordination_advisories) struct Local(pub Arc<Core>);

impl Delivery for Local {
    fn inject<'a>(
        &'a self,
        target: &'a Target,
        id: &'a str,
        text: &'a str,
    ) -> BoxFuture<'a, InjectOutcome> {
        Box::pin(async move {
            match registration(&self.0, target) {
                Some(registration) => self.0.inject_local_notice(&registration, id, text).await,
                None => InjectOutcome::Refused(
                    "This session is not registered for local agent notices.".into(),
                ),
            }
        })
    }
    fn notifications_available(&self) -> bool {
        platform_notifies()
    }
    fn notify(&self, title: &str, body: &str) {
        self.0.hub.notify(title, body, None);
    }
    fn reaches(&self, target: &Target) -> bool {
        registration(&self.0, target).is_some()
    }
    /// The core's read-only look at a note it was handed: no text, no
    /// submission. No live registration: nothing is observed (fenced).
    fn observe<'a>(&'a self, target: &'a Target, id: &'a str) -> BoxFuture<'a, Observation> {
        Box::pin(async move {
            let Some(registration) = registration(&self.0, target) else {
                return Observation::Fenced;
            };
            observation_of(self.0.observe_local_notice(&registration, id).await)
        })
    }
}

/// The core's answer as this side's observation. Only the core's
/// `Delivered` settles a note; every other answer leaves it held.
pub(super) fn observation_of(
    seen: agent_relay_node::relay::local_notices::NoticeObservation,
) -> Observation {
    use agent_relay_node::relay::local_notices::NoticeObservation;
    match seen {
        NoticeObservation::Delivered => Observation::Delivered,
        NoticeObservation::Pending(_) => Observation::Pending,
        NoticeObservation::InDoubt(_) => Observation::InDoubt,
        NoticeObservation::Unsupported => Observation::Unsupported,
        NoticeObservation::Fenced(_) => Observation::Fenced,
    }
}

/// The live, unarchived registration a local notice for `target` goes to.
pub(in crate::coordination_advisories) fn registration(
    core: &Core,
    target: &Target,
) -> Option<agent_relay_node::relay::store::Registration> {
    core.store.read(|store| {
        store
            .registrations
            .iter()
            .find(|r| &r.target == target && r.missing_since.is_none() && r.archived_at.is_none())
            .cloned()
    })
}
