//! The person's provider sign-ins, as account plugin methods.

use super::*;
use agent_relay_node::relay::protocol::ErrorKind;

/// The methods [`claude_sign_in_call`] answers.
const SIGN_IN_METHODS: &[&str] = &[
    method::ClaudeCloudSignIn::NAME,
    method::ClaudeAccountAdd::NAME,
    method::CodexAccountAdd::NAME,
    method::ProviderAccountAdd::NAME,
    method::AccountsUsageRead::NAME,
];

/// `claude_cloud.sign_in`, `claude_account.add`, `codex_account.add` and
/// `provider_account.add`: open a provider's own sign-in for the person;
/// `accounts.usage`: each account's subscription usage (`usage_calls`).
/// An agent session on this computer is refused, as for the person's other
/// controls: the person asks for it in Settings.
pub(super) async fn claude_sign_in_call(
    core: &Arc<Core>,
    context: &CallContext,
    method: &str,
    raw: Value,
) -> Option<Result<Value, RpcError>> {
    if !SIGN_IN_METHODS.contains(&method) {
        return None;
    }
    if let Err(refused) =
        agent_relay_node::relay::person_guard::admit_person_control(core, context).await
    {
        return Some(Err(refused));
    }
    let home = core.config().home.clone();
    Some(if method == method::AccountsUsageRead::NAME {
        super::usage_calls::accounts_usage(home, raw).await
    } else if method == method::ProviderAccountAdd::NAME {
        provider_account_add(home, raw).await
    } else if method == method::CodexAccountAdd::NAME {
        codex_account_add(home, raw).await
    } else if method == method::ClaudeAccountAdd::NAME {
        claude_account_add(home, raw).await
    } else {
        claude_cloud_sign_in(home, raw).await
    })
}

/// `provider_account.add`: a new Grok, Copilot CLI or Pi folder and that
/// provider's sign-in for it.
async fn provider_account_add(home: PathBuf, raw: Value) -> Result<Value, RpcError> {
    answer::<method::ProviderAccountAdd, _>(raw, |params| async move {
        tokio::task::spawn_blocking(move || {
            crate::provider_accounts::start(&params.provider, &home)
        })
        .await
        .unwrap_or_else(|_| Err(crate::provider_accounts::NOT_STARTED.to_string()))
        .map(
            |(provider, folder)| crate::contract::account::ProviderAccountAdded {
                run: provider.run_command(&folder),
                path: folder.to_string_lossy().into_owned(),
            },
        )
        .map_err(|reason| RpcError::new(ErrorKind::Refused, reason))
    })
    .await
}

/// `codex_account.add`: a new Codex home and `codex login` for it.
async fn codex_account_add(home: PathBuf, raw: Value) -> Result<Value, RpcError> {
    answer::<method::CodexAccountAdd, _>(raw, |_| async move {
        tokio::task::spawn_blocking(move || crate::codex_sign_in::start_account(&home))
            .await
            .unwrap_or_else(|_| Err(crate::codex_sign_in::NOT_STARTED.to_string()))
            .map(|folder| crate::contract::account::CodexAccountAdded {
                path: folder.to_string_lossy().into_owned(),
            })
            .map_err(|reason| RpcError::new(ErrorKind::Refused, reason))
    })
    .await
}

/// `claude_account.add`: a new Claude Code folder and its sign-in. A
/// refusal never advises the default folder's `claude auth login`: the
/// sign-in task failing says to try again, as nothing says whether a
/// folder was made.
async fn claude_account_add(home: PathBuf, raw: Value) -> Result<Value, RpcError> {
    answer::<method::ClaudeAccountAdd, _>(raw, |_| async move {
        tokio::task::spawn_blocking(move || crate::claude_account_sign_in::start_account(&home))
            .await
            .unwrap_or_else(|_| Err(crate::claude_account_sign_in::NOT_STARTED.to_string()))
            .map(crate::claude_account_sign_in::added)
            .map_err(|reason| RpcError::new(ErrorKind::Refused, reason))
    })
    .await
}

/// `claude_cloud.sign_in`: Claude Code's own sign-in for the default login.
async fn claude_cloud_sign_in(home: PathBuf, raw: Value) -> Result<Value, RpcError> {
    answer::<method::ClaudeCloudSignIn, _>(raw, |_| async move {
        tokio::task::spawn_blocking(move || crate::claude_sign_in::start(&home))
            .await
            .unwrap_or_else(|_| Err(crate::claude_sign_in::NOT_STARTED.to_string()))
            .map(|()| Done {})
            .map_err(|reason| RpcError::new(ErrorKind::Refused, reason))
    })
    .await
}
