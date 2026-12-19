//! `accounts.usage`, as an account plugin method: each Claude Code folder's
//! and Codex home's subscription usage, for Settings. Only the person may
//! ask (`sign_in_calls` admits the call).

use super::*;
use agent_relay_node::relay::protocol::ErrorKind;

/// Every account's usage, read off the async runtime: reading may wait on
/// Claude's usage endpoint and on `codex app-server` for each home.
pub(super) async fn accounts_usage(home: PathBuf, raw: Value) -> Result<Value, RpcError> {
    answer::<method::AccountsUsageRead, _>(raw, |params| async move {
        tokio::task::spawn_blocking(move || crate::account_usage::read(&home, params.refresh))
            .await
            .map_err(|_| RpcError::new(ErrorKind::Refused, "Usage could not be read"))
    })
    .await
}
