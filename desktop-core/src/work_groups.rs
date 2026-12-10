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

pub(crate) mod transport;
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

/// Opt-in only after the owner admits the server's Beta rollout. Unset,
/// malformed and all other values keep the production read on contract 1.
pub const V2_ENVIRONMENT: &str = "AGENT_RELAY_WORK_GROUPS_V2";

async fn read_configured<F, Fut>(
    environment: Option<&str>,
    fetch: F,
) -> Result<WorkGroupsAnswer, RpcError>
where
    F: FnMut(u8, Option<String>) -> Fut,
    Fut: Future<Output = Result<Value, CloudError>>,
{
    let enabled = environment == Some("1");
    read_versioned(fetch, if enabled { 2 } else { 1 }, enabled).await
}

/// Reads every page of one traversal through `fetch`, which asks for the
/// page after `cursor` (the first page for `None`). A stale cursor restarts
/// the traversal once, from the first page; pages already read are dropped,
/// so the answer is always one snapshot.
pub async fn read<F, Fut>(mut fetch: F) -> Result<WorkGroupsAnswer, RpcError>
where
    F: FnMut(Option<String>) -> Fut,
    Fut: Future<Output = Result<Value, CloudError>>,
{
    read_versioned(|_, cursor| fetch(cursor), 1, false).await
}

/// Contract 2 on every page. Downgrade only after an explicit first-page
/// unsupported-contract response, beginning a fresh cursorless v1 traversal.
pub async fn read_negotiated<F, Fut>(fetch: F) -> Result<WorkGroupsAnswer, RpcError>
where
    F: FnMut(u8, Option<String>) -> Fut,
    Fut: Future<Output = Result<Value, CloudError>>,
{
    read_versioned(fetch, 2, true).await
}

async fn read_versioned<F, Fut>(
    mut fetch: F,
    mut version: u8,
    downgrade: bool,
) -> Result<WorkGroupsAnswer, RpcError>
where
    F: FnMut(u8, Option<String>) -> Fut,
    Fut: Future<Output = Result<Value, CloudError>>,
{
    let mut restarted = false;
    'traversal: loop {
        let mut pages: Vec<Value> = Vec::new();
        let mut cursor = None;
        loop {
            let first = pages.is_empty() && cursor.is_none();
            let page = match fetch(version, cursor.take()).await {
                Err(CloudError::Status {
                    status: 501,
                    message,
                }) if downgrade
                    && version == 2
                    && first
                    && message.as_deref() == Some(transport::UNSUPPORTED_CONTRACT) =>
                {
                    version = 1;
                    continue 'traversal;
                }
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
            if page["contract"].as_str() != Some(contract_name(version)) {
                return Ok(missing(
                    WorkGroupsOutcome::Unavailable,
                    Some("The work-group contract changed during the read.".into()),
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
                        negotiated_contract: (version == 2).then_some(2),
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

fn contract_name(version: u8) -> &'static str {
    match version {
        2 => "session-intel-work-groups/2",
        _ => "session-intel-work-groups/1",
    }
}

fn missing(outcome: WorkGroupsOutcome, reason: Option<String>) -> WorkGroupsAnswer {
    WorkGroupsAnswer {
        negotiated_contract: None,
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
        } => Ok(missing(WorkGroupsOutcome::Unavailable, message)),
        CloudError::Status {
            status: 401 | 403,
            message,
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

fn versioned_path(workspace: &str, version: u8, cursor: Option<&str>) -> String {
    let mut path = path(workspace, cursor);
    if version == 2 {
        path.push_str(if cursor.is_some() {
            "&contract=2"
        } else {
            "?contract=2"
        });
    }
    path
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
            let config = core.config();
            read_configured(
                config.env.get(V2_ENVIRONMENT).map(String::as_str),
                |version, cursor| {
                    cloud.request(
                        "GET",
                        versioned_path(&account.workspace_id, version, cursor.as_deref()),
                        None,
                    )
                },
            )
            .await
        })
        .await,
    )
}

#[cfg(test)]
mod tests;
