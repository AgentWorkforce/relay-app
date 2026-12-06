//! `owner_inbox.status`, `.answer` and `.decide`, for the apps.

use super::*;
use crate::contract::method;
use agent_relay_node::relay::contract::answer;
use agent_relay_node::relay::protocol::{ErrorKind, RpcError};

/// Answers an owner-inbox method, or `None` for any other.
pub(crate) async fn call(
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
                inbox.answer(&request.request_id, &request.answer).await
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
