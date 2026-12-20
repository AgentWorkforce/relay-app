//! The Agents page's source: who spawned which agents and the Relay tasks
//! they work on, read as the signed-in person (`tasks.tree`).
//!
//! Agent Relay Cloud, or a self-hosted relay-control, builds the tree at
//! `/workspaces/{id}/tasks/tree` (contract `relay-tasks-tree/1`) with the
//! bearer the core already uses. It hides every agent whose session this
//! person cannot see before it groups, counts or pages, so the desktop shows
//! the answer as it is and never reads wider data. A route that is missing or
//! switched off reads as unavailable and a refusal as denied; neither is an
//! error, so the page can say why it is empty. The pages of one traversal are
//! merged here, so the apps get one tree.

use crate::contract::method;
use crate::contract::task_tree::{TaskTreeAnswer, TaskTreeManager, TaskTreeNode, TaskTreeOutcome};
use agent_relay_node::relay::cloud_session::{segment, CloudError};
use agent_relay_node::relay::contract::answer;
use agent_relay_node::relay::daemon::Core;
use agent_relay_node::relay::protocol::{ErrorKind, RpcError};
use serde_json::Value;
use std::future::Future;

/// The contract the tree is read in.
pub const CONTRACT: &str = "relay-tasks-tree/1";

/// Pages one traversal may take before it is abandoned as unavailable.
pub const MAX_PAGES: usize = 20;

/// Reads every page of one traversal through `fetch`, which asks for the
/// page after `cursor` (the first page for `None`). A stale cursor restarts
/// the traversal once from the first page, dropping the pages already read,
/// so the answer is always one snapshot.
pub async fn read<F, Fut>(mut fetch: F) -> Result<TaskTreeAnswer, RpcError>
where
    F: FnMut(Option<String>) -> Fut,
    Fut: Future<Output = Result<Value, CloudError>>,
{
    let mut restarted = false;
    'traversal: loop {
        let mut tree = TaskTreeAnswer {
            outcome: TaskTreeOutcome::Ok,
            ..TaskTreeAnswer::default()
        };
        let mut cursor = None;
        for _ in 0..MAX_PAGES {
            let page = match fetch(cursor.take()).await {
                Ok(page) => page,
                Err(CloudError::Status {
                    status: 400 | 409, ..
                }) if !restarted && cursor_was_sent(&tree) => {
                    restarted = true;
                    continue 'traversal;
                }
                Err(error) => return not_read(error),
            };
            if page.get("contract").and_then(Value::as_str) != Some(CONTRACT) {
                return Ok(missing(
                    TaskTreeOutcome::Unavailable,
                    Some("This Agent Relay server does not offer the task tree yet.".into()),
                ));
            }
            merge(&mut tree, &page)?;
            match page
                .get("next_cursor")
                .and_then(Value::as_str)
                .filter(|next| !next.is_empty())
            {
                None => return Ok(tree),
                Some(next) => cursor = Some(next.to_owned()),
            }
        }
        return Ok(missing(
            TaskTreeOutcome::Unavailable,
            Some("Too many pages of tasks.".into()),
        ));
    }
}

/// Whether the traversal has gone past its first page: only a later page's
/// cursor can be stale.
fn cursor_was_sent(tree: &TaskTreeAnswer) -> bool {
    tree.visibility.is_some()
}

fn unreadable() -> RpcError {
    RpcError::new(
        ErrorKind::CloudFailed,
        "Agent Relay returned an unreadable task tree. Try again.",
    )
}

/// Adds one page to the tree. A page's visibility is the weakest seen, so one
/// unchecked page marks the whole answer.
fn merge(tree: &mut TaskTreeAnswer, page: &Value) -> Result<(), RpcError> {
    let visibility = page
        .get("visibility")
        .and_then(Value::as_str)
        .unwrap_or("unavailable")
        .to_owned();
    if tree.visibility.as_deref() != Some("unavailable") {
        tree.visibility = Some(visibility);
    }
    for manager in array(page, "managers")? {
        let mut manager = manager.clone();
        if let Some(tasks) = manager.get_mut("tasks").and_then(Value::as_array_mut) {
            tasks.iter_mut().for_each(with_address);
        }
        let manager: TaskTreeManager = serde_json::from_value(manager).map_err(|_| unreadable())?;
        tree.managers.push(manager);
    }
    tree.unmanaged.extend(nodes(page, "unmanaged")?);
    tree.settled.extend(nodes(page, "settled")?);
    Ok(())
}

fn array<'a>(page: &'a Value, key: &str) -> Result<&'a [Value], RpcError> {
    match page.get(key) {
        None | Some(Value::Null) => Ok(&[]),
        Some(Value::Array(items)) => Ok(items),
        Some(_) => Err(unreadable()),
    }
}

fn nodes(page: &Value, key: &str) -> Result<Vec<TaskTreeNode>, RpcError> {
    array(page, key)?
        .iter()
        .map(|node| {
            let mut node = node.clone();
            with_address(&mut node);
            serde_json::from_value(node).map_err(|_| unreadable())
        })
        .collect()
}

/// Lifts each node's `agentRef.relayAddress` to `owner_address`, through
/// its children.
fn with_address(node: &mut Value) {
    let address = node
        .pointer("/agentRef/relayAddress")
        .and_then(Value::as_str)
        .filter(|address| !address.is_empty())
        .map(|address| Value::String(address.to_owned()));
    if let Some(object) = node.as_object_mut() {
        if let Some(address) = address {
            object.insert("owner_address".into(), address);
        }
        if let Some(children) = object.get_mut("children").and_then(Value::as_array_mut) {
            children.iter_mut().for_each(with_address);
        }
    }
}

fn missing(outcome: TaskTreeOutcome, reason: Option<String>) -> TaskTreeAnswer {
    TaskTreeAnswer {
        outcome,
        reason,
        ..TaskTreeAnswer::default()
    }
}

/// What a failed page means for the page. Signed out and outages stay
/// errors, as every other Cloud read reports them.
fn not_read(error: CloudError) -> Result<TaskTreeAnswer, RpcError> {
    match error {
        CloudError::Status {
            status: 404 | 405 | 501,
            message,
        } => Ok(missing(TaskTreeOutcome::Unavailable, message)),
        CloudError::Status {
            status: 401 | 403,
            message,
        } => Ok(missing(TaskTreeOutcome::Denied, message)),
        CloudError::Status {
            status: 413,
            message,
        } => Ok(missing(
            TaskTreeOutcome::Unavailable,
            message.or(Some("This workspace has too many tasks to show.".into())),
        )),
        CloudError::GateOnly { .. } => Ok(missing(
            TaskTreeOutcome::Unavailable,
            Some("This workspace is gate-only.".into()),
        )),
        other => Err(RpcError::cloud(&other)),
    }
}

/// The route under the account's workspace: active and settled work, with
/// the cursor encoded.
fn path(workspace_id: &str, cursor: Option<&str>) -> String {
    let route = format!(
        "/workspaces/{}/tasks/tree?include=active,settled",
        segment(workspace_id)
    );
    match cursor {
        None => route,
        Some(cursor) => format!(
            "{route}&cursor={}",
            url::form_urlencoded::byte_serialize(cursor.as_bytes()).collect::<String>()
        ),
    }
}

/// Answers `method`, or `None` when this module has no such method.
pub async fn call(core: &Core, method: &str, raw: Value) -> Option<Result<Value, RpcError>> {
    if method != method::TasksTree::NAME {
        return None;
    }
    Some(
        answer::<method::TasksTree, _>(raw, |_| async {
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
