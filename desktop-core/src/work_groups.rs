//! Topics' pipeline source: the work groups the session pipeline works out
//! from evidence (contract `session-intel-work-groups/1`), read as the
//! signed-in person.
//!
//! The desktop never holds a Reader credential. Agent Relay Cloud, or a
//! self-hosted relay-control, reads the groups server-side at
//! `/workspaces/{id}/session-intel/work-groups[?cursor=]` with the bearer the
//! core already uses, and answers with the Reader's page. A route that is
//! missing, switched off or without a viewer grant reads as unavailable; a
//! refusal reads as denied. Neither falls back to wider data. The pages are
//! handed back verbatim: the apps check them as one traversal
//! (`macos/Sources/RelayDesktopCore/WorkGroups.swift`,
//! `gtk/src/models/work_groups.rs`).

use crate::contract::method;
use crate::contract::work_groups::{WorkGroupsAnswer, WorkGroupsOutcome};
use agent_relay_node::relay::cloud_session::{segment, CloudError};
use agent_relay_node::relay::contract::answer;
use agent_relay_node::relay::daemon::Core;
use agent_relay_node::relay::protocol::{ErrorKind, RpcError};
use serde_json::Value;
use std::future::Future;

/// Pages one traversal may take before it is abandoned as unavailable.
pub const MAX_PAGES: usize = 20;

/// Reads every page of one traversal through `fetch`, which asks for the
/// page after `cursor` (the first page for `None`). A stale cursor restarts
/// the traversal once, from the first page; pages already read are dropped,
/// so the answer is always one snapshot.
pub async fn read<F, Fut>(mut fetch: F) -> Result<WorkGroupsAnswer, RpcError>
where
    F: FnMut(Option<String>) -> Fut,
    Fut: Future<Output = Result<Value, CloudError>>,
{
    let mut restarted = false;
    'traversal: loop {
        let mut pages: Vec<Value> = Vec::new();
        let mut cursor = None;
        loop {
            let page = match fetch(cursor.take()).await {
                Ok(page) => page,
                Err(CloudError::Status { status: 409, .. }) if !restarted => {
                    restarted = true;
                    continue 'traversal;
                }
                Err(error) => return not_read(error),
            };
            if !page.is_object() {
                return Err(RpcError::new(
                    ErrorKind::CloudFailed,
                    "Agent Relay Cloud returned unreadable work groups. Try again.",
                ));
            }
            let next = page
                .get("nextCursor")
                .and_then(Value::as_str)
                .filter(|next| !next.is_empty())
                .map(str::to_owned);
            pages.push(page);
            match next {
                None => {
                    return Ok(WorkGroupsAnswer {
                        outcome: WorkGroupsOutcome::Ok,
                        pages,
                        reason: None,
                    })
                }
                Some(_) if pages.len() >= MAX_PAGES => {
                    return Ok(missing(
                        WorkGroupsOutcome::Unavailable,
                        Some("Too many pages of work groups.".into()),
                    ))
                }
                Some(next) => cursor = Some(next),
            }
        }
    }
}

fn missing(outcome: WorkGroupsOutcome, reason: Option<String>) -> WorkGroupsAnswer {
    WorkGroupsAnswer {
        outcome,
        pages: Vec::new(),
        reason,
    }
}

/// What a failed page means for Topics. Signed out and outages stay errors,
/// as every other Cloud read reports them.
fn not_read(error: CloudError) -> Result<WorkGroupsAnswer, RpcError> {
    match error {
        CloudError::Status {
            status: 404 | 405 | 409 | 501,
            message,
            ..
        } => Ok(missing(WorkGroupsOutcome::Unavailable, message)),
        CloudError::Status {
            status: 401 | 403,
            message,
            ..
        } => Ok(missing(WorkGroupsOutcome::Denied, message)),
        CloudError::GateOnly { .. } => Ok(missing(
            WorkGroupsOutcome::Unavailable,
            Some("This workspace is gate-only.".into()),
        )),
        other => Err(RpcError::cloud(&other)),
    }
}

/// The route under the account's workspace, with the cursor encoded.
fn path(workspace_id: &str, cursor: Option<&str>) -> String {
    let route = format!(
        "/workspaces/{}/session-intel/work-groups",
        segment(workspace_id)
    );
    match cursor {
        None => route,
        Some(cursor) => format!(
            "{route}?cursor={}",
            url::form_urlencoded::byte_serialize(cursor.as_bytes()).collect::<String>()
        ),
    }
}

/// Answers `method`, or `None` when this module has no such method.
pub async fn call(core: &Core, method: &str, raw: Value) -> Option<Result<Value, RpcError>> {
    if method != method::WorkGroupsRead::NAME {
        return None;
    }
    Some(
        answer::<method::WorkGroupsRead, _>(raw, |_| async {
            let account = core.plugins.cloud.account().ok_or_else(|| {
                RpcError::new(ErrorKind::NotSignedIn, "Sign in to Agent Relay first.")
            })?;
            if account.workspace_id.is_empty() {
                return Err(RpcError::new(
                    ErrorKind::NotSignedIn,
                    "Connect to an Agent Relay workspace to continue.",
                ));
            }
            let cloud = &core.plugins.cloud;
            read(|cursor| {
                cloud.request("GET", path(&account.workspace_id, cursor.as_deref()), None)
            })
            .await
        })
        .await,
    )
}

#[cfg(test)]
mod tests;
