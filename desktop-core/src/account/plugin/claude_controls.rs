//! Claude settings that only the person at this computer may change.
use super::*;

pub(super) async fn claude_control_call(
    core: &Arc<Core>,
    context: &CallContext,
    method: &str,
    raw: Value,
) -> Option<Result<Value, RpcError>> {
    use agent_relay_node::relay::protocol::ErrorKind;
    if !matches!(
        method,
        method::ClaudeCloudSignIn::NAME | method::ClaudeCoworkSet::NAME
    ) {
        return None;
    }
    if let Err(refused) =
        agent_relay_node::relay::person_guard::admit_person_control(core, context).await
    {
        return Some(Err(refused));
    }
    let home = core.config().home.clone();
    if method == method::ClaudeCoworkSet::NAME {
        return Some(
            answer::<method::ClaudeCoworkSet, _>(raw, |request| async move {
                tokio::task::spawn_blocking(move || {
                    crate::history::cowork::set(&home, request.enabled)
                })
                .await
                .ok()
                .and_then(Result::ok)
                .map(|()| Done {})
                .ok_or_else(|| {
                    RpcError::new(ErrorKind::Refused, "Could not save Claude Cowork sharing.")
                })
            })
            .await,
        );
    }
    Some(
        answer::<method::ClaudeCloudSignIn, _>(raw, |_| async move {
            tokio::task::spawn_blocking(move || crate::claude_sign_in::start(&home))
                .await
                .unwrap_or_else(|_| Err(crate::claude_sign_in::NOT_STARTED.to_string()))
                .map(|()| Done {})
                .map_err(|reason| RpcError::new(ErrorKind::Refused, reason))
        })
        .await,
    )
}
