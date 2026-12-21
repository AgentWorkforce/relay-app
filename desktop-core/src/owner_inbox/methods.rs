//! `owner_inbox.status`, `.answer` and `.decide`, for the apps.
//!
//! All three are the person's own: an agent session on this computer is
//! refused them (`admit_person_control`), as for the person's other
//! controls, so an agent can neither read its owner's inbox nor answer or
//! approve its own request.

use super::*;
use crate::contract::method;
use agent_relay_node::relay::contract::answer;
use agent_relay_node::relay::daemon::CallContext;
use agent_relay_node::relay::protocol::{ErrorKind, RpcError};

/// Answers an owner-inbox method for `context`'s caller, or `None` for any
/// other method.
pub(crate) async fn call(
    core: &Core,
    context: &CallContext,
    inbox: Option<Arc<Inbox>>,
    name: &str,
    raw: Value,
) -> Option<Result<Value, RpcError>> {
    if !matches!(
        name,
        method::OwnerInboxStatus::NAME
            | method::OwnerInboxAnswer::NAME
            | method::OwnerInboxDecide::NAME
    ) {
        return None;
    }
    if let Err(refused) =
        agent_relay_node::relay::person_guard::admit_person_control(core, context).await
    {
        return Some(Err(refused));
    }
    dispatch(inbox, name, raw).await
}

/// Answers an owner-inbox method for a caller already admitted.
pub(super) async fn dispatch(
    inbox: Option<Arc<Inbox>>,
    name: &str,
    raw: Value,
) -> Option<Result<Value, RpcError>> {
    let unavailable = || {
        RpcError::new(
            ErrorKind::Refused,
            "The owner inbox is not available in this build.",
        )
    };
    match name {
        method::OwnerInboxStatus::NAME => Some(
            answer::<method::OwnerInboxStatus, _>(raw, |_| async move {
                Ok(inbox.ok_or_else(unavailable)?.status())
            })
            .await,
        ),
        method::OwnerInboxAnswer::NAME => Some(
            answer::<method::OwnerInboxAnswer, _>(raw, |request| async move {
                let inbox = inbox.ok_or_else(unavailable)?;
                inbox
                    .answer(
                        &request.request_id,
                        request.answer.as_deref(),
                        &request.choice_ids,
                    )
                    .await
            })
            .await,
        ),
        method::OwnerInboxDecide::NAME => Some(
            answer::<method::OwnerInboxDecide, _>(raw, |request| async move {
                let inbox = inbox.ok_or_else(unavailable)?;
                inbox.decide(&request.request_id, request.decision).await
            })
            .await,
        ),
        _ => None,
    }
}
