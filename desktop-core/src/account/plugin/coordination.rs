//! The account's turn-end advisories and owner inbox: made once at startup.

use super::super::*;
use crate::contract::method;
use agent_relay_node::relay::contract::answer;
use agent_relay_node::relay::daemon::CallContext;
use agent_relay_node::relay::person_guard::admit_person_control;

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
        let advisories = crate::coordination_advisories::for_account(config, cloud);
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
        let inbox = crate::owner_inbox::for_account(config, Arc::downgrade(self) as _, fresh);
        let _ = self.coordination.owner_inbox.set(inbox);
    }
}

/// `coordination_advisories.status`, `.set`, `.notifications.set` and
/// `.notifications.display`.
pub(super) async fn coordination_call(
    core: &Arc<Core>,
    context: &CallContext,
    account: &Arc<Account>,
    method: &str,
    raw: Value,
) -> Option<Result<Value, RpcError>> {
    let advisories = account.coordination.advisories.get().cloned();
    let unavailable = || {
        RpcError::new(
            ErrorKind::Refused,
            "Coordination advisories are not available in this build.",
        )
    };
    match method {
        method::CoordinationAdvisoriesStatus::NAME => Some(
            answer::<method::CoordinationAdvisoriesStatus, _>(raw, |_| async move {
                let advisories = advisories.ok_or_else(unavailable)?;
                Ok(advisories.report())
            })
            .await,
        ),
        method::CoordinationAdvisoriesSet::NAME => Some(
            answer::<method::CoordinationAdvisoriesSet, _>(raw, |request| async move {
                let advisories = advisories.ok_or_else(unavailable)?;
                let saved = tokio::task::spawn_blocking(move || {
                    advisories.set_enabled(request.enabled)?;
                    Ok::<_, String>(advisories.report())
                })
                .await
                .unwrap_or_else(|_| {
                    Err("The coordination advisories setting could not be saved.".into())
                });
                saved.map_err(|message| RpcError::new(ErrorKind::StoreFailed, message))
            })
            .await,
        ),
        method::CoordinationNotificationsSet::NAME => Some(
            answer::<method::CoordinationNotificationsSet, _>(raw, |request| async move {
                let advisories = advisories.ok_or_else(unavailable)?;
                tokio::task::spawn_blocking(move || {
                    advisories.set_notifications_enabled(request.enabled)?;
                    Ok::<_, String>(advisories.report())
                })
                .await
                .unwrap_or_else(|_| {
                    Err("The urgent notification setting could not be saved.".into())
                })
                .map_err(|message| RpcError::new(ErrorKind::StoreFailed, message))
            })
            .await,
        ),
        method::CoordinationNotificationsDisplay::NAME => Some(
            answer::<method::CoordinationNotificationsDisplay, _>(raw, |request| async move {
                admit_person_control(core, context).await?;
                // The owner inbox's notifications go to the same apps.
                if let Some(inbox) = account.coordination.owner_inbox.get() {
                    inbox.report_display(request.permission);
                }
                let advisories = advisories.ok_or_else(unavailable)?;
                advisories.report_display(request.permission);
                Ok(advisories.report())
            })
            .await,
        ),
        _ => None,
    }
}
