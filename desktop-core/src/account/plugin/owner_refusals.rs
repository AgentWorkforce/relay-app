//! The account plugin's durable owner-refusal notice methods.

use super::*;
use agent_relay_node::relay::protocol::ErrorKind;

pub(super) async fn call(
    core: &Arc<Core>,
    method: &str,
    raw: Value,
) -> Option<Result<Value, RpcError>> {
    let identities = crate::desktop_identity::Identities::new(core.clone());
    match method {
        method::OwnerRefusalsPending::NAME => Some(
            answer::<method::OwnerRefusalsPending, _>(raw, |_| async move {
                identities
                    .pending_owner_refusals()
                    .map_err(|message| RpcError::new(ErrorKind::StoreFailed, message))
            })
            .await,
        ),
        method::OwnerRefusalsAcknowledge::NAME => Some(
            answer::<method::OwnerRefusalsAcknowledge, _>(raw, |request| async move {
                identities
                    .acknowledge_owner_refusal(&request.id)
                    .map(|_| Done {})
                    .map_err(|message| RpcError::new(ErrorKind::StoreFailed, message))
            })
            .await,
        ),
        _ => None,
    }
}
