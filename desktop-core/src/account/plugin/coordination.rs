//! The account's turn-end advisories and owner inbox: made once at startup.

use super::super::*;

/// What the account hands out about the person's agents: turn-end
/// advisories and the owner inbox, both made once at startup.
#[derive(Default)]
pub(crate) struct Coordination {
    pub advisories: std::sync::OnceLock<Arc<crate::coordination_advisories::Advisories>>,
    pub owner_inbox: std::sync::OnceLock<Arc<crate::owner_inbox::Inbox>>,
}

impl Account {
    /// The core's turn-end advisories: always registered (plugins are fixed at
    /// startup), handing out nothing while the setting is off. The account
    /// starts their poller with its other watchers.
    pub fn register_coordination_advisories(
        self: &Arc<Self>,
        config: &agent_relay_node::relay::daemon::Config,
        plugins: &mut agent_relay_node::relay::daemon::Plugins,
    ) {
        let cloud: std::sync::Weak<dyn agent_relay_node::relay::cloud_session::CloudAccess> =
            Arc::downgrade(self) as _;
        let advisories = crate::coordination_advisories::for_account(config, cloud.clone());
        plugins.turn_end_advisories = Some(advisories.clone());
        let _ = self.coordination.advisories.set(advisories);
        // Like the operator policy read, the inbox never renews the session
        // itself: it lists once supervision has a fresh one, and asks for
        // sign-in again once none can be had (not refreshable, or refused).
        let account = Arc::downgrade(self);
        let fresh = Box::new(move || {
            use crate::owner_inbox::Freshness;
            let Some(account) = account.upgrade() else {
                return Freshness::Renewing;
            };
            if account.env_token.is_some() {
                return Freshness::Fresh;
            }
            if account.needs_sign_in_now() {
                return Freshness::SignInAgain;
            }
            let fresh = account.load_session().is_some_and(|session| {
                access_is_fresh(
                    &session,
                    FRESH_MARGIN,
                    agent_relay_node::relay::state::now_ms(),
                )
            });
            if fresh {
                Freshness::Fresh
            } else {
                Freshness::Renewing
            }
        });
        let inbox = crate::owner_inbox::for_account(config, cloud, fresh);
        let _ = self.coordination.owner_inbox.set(inbox);
    }
}
