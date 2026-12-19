//! The person's provider sign-ins, as account plugin methods.

use super::*;

/// `claude_cloud.sign_in`: opens Claude Code's own sign-in for the person.
/// An agent session on this computer is refused, as for the person's other
/// controls: the person asks for it in Settings.
pub(super) async fn claude_sign_in_call(
    core: &Arc<Core>,
    context: &CallContext,
    method: &str,
    raw: Value,
) -> Option<Result<Value, RpcError>> {
    use agent_relay_node::relay::protocol::ErrorKind;
    if method != method::ClaudeCloudSignIn::NAME && method != method::ClaudeAccountAdd::NAME {
        return None;
    }
    if let Err(refused) =
        agent_relay_node::relay::person_guard::admit_person_control(core, context).await
    {
        return Some(Err(refused));
    }
    let home = core.config().home.clone();
    if method == method::ClaudeAccountAdd::NAME {
        return Some(
            answer::<method::ClaudeAccountAdd, _>(raw, |_| async move {
                tokio::task::spawn_blocking(move || crate::claude_sign_in::start_account(&home))
                    .await
                    .unwrap_or_else(|_| Err(crate::claude_sign_in::NOT_STARTED.to_string()))
                    .map(|folder| crate::contract::account::ClaudeAccountAdded {
                        path: folder.to_string_lossy().into_owned(),
                    })
                    .map_err(|reason| RpcError::new(ErrorKind::Refused, reason))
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
