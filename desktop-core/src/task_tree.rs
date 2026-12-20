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
use crate::contract::task_tree::{
    TaskTreeAgent, TaskTreeAnswer, TaskTreeManager, TaskTreeNode, TaskTreeOutcome,
};
use agent_relay_node::relay::cloud_session::{segment, CloudError};
use agent_relay_node::relay::contract::agents::LocalAgent;
use agent_relay_node::relay::contract::answer;
use agent_relay_node::relay::daemon::Core;
use agent_relay_node::relay::protocol::{ErrorKind, RpcError};
use agent_relay_node::relay::state::{ProcessLiveness, WorkState};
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
            ..
        } => Ok(missing(TaskTreeOutcome::Unavailable, message)),
        CloudError::Status {
            status: 401 | 403,
            message,
            ..
        } => Ok(missing(TaskTreeOutcome::Denied, message)),
        CloudError::Status {
            status: 413,
            message,
            ..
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
            let workspace = read(|cursor| {
                cloud.request("GET", path(&account.workspace_id, cursor.as_deref()), None)
            })
            .await;
            let local = local_tree(&core.agents_list().agents, chrono::Utc::now());
            Ok(choose(workspace, local)?)
        })
        .await,
    )
}

/// The workspace's tree when it can say who spawned whom; else the agents
/// spawned on this computer, when there are any; else the workspace's
/// answer as it is, so the page can say why it is empty.
fn choose(
    workspace: Result<TaskTreeAnswer, RpcError>,
    local: TaskTreeAnswer,
) -> Result<TaskTreeAnswer, RpcError> {
    let usable = matches!(&workspace, Ok(tree)
        if tree.outcome == TaskTreeOutcome::Ok
            && tree.visibility.as_deref() == Some("checked")
            && !is_empty(tree));
    if usable || is_empty(&local) {
        return workspace.map(|tree| TaskTreeAnswer {
            source: Some("workspace".into()),
            ..tree
        });
    }
    Ok(local)
}

fn is_empty(tree: &TaskTreeAnswer) -> bool {
    tree.managers.iter().all(|m| m.tasks.is_empty())
        && tree.unmanaged.is_empty()
        && tree.settled.is_empty()
}

/// The agents spawned on this computer, under the agent that spawned each
/// (`spawn.orchestrator`, its verified orchestrator or vouched requester),
/// in the shape of the workspace's tree. An agent nobody spawned is left
/// out; one whose spawner is only claimed is under no orchestrator; one that
/// has ended is done work.
pub fn local_tree(agents: &[LocalAgent], now: chrono::DateTime<chrono::Utc>) -> TaskTreeAnswer {
    let mut tree = TaskTreeAnswer {
        outcome: TaskTreeOutcome::Ok,
        visibility: Some("checked".into()),
        source: Some("local".into()),
        ..TaskTreeAnswer::default()
    };
    for agent in agents {
        let Some(spawn) = &agent.spawn else { continue };
        let Some(by) = &spawn.orchestrator else {
            continue;
        };
        let Some(key) = by.agent_id.clone().or_else(|| by.name.clone()) else {
            continue;
        };
        let name = by.name.clone().unwrap_or_else(|| key.clone());
        let running = spawn.holds_slot || spawn.process.state == ProcessLiveness::Running;
        let ended = !running
            && (spawn.process.state == ProcessLiveness::Exited
                || spawn.work.state == WorkState::Completed);
        let (status, spawn_state) = if spawn.unfinished.is_some() {
            ("in_progress", "failed")
        } else if ended {
            ("settled", "released")
        } else {
            ("in_progress", "ready")
        };
        let started = chrono::DateTime::parse_from_rfc3339(&agent.registered_at)
            .ok()
            .map(|at| at.with_timezone(&chrono::Utc));
        let updated = [spawn.work.at.as_deref(), spawn.process.at.as_deref()]
            .into_iter()
            .flatten()
            .filter_map(|at| chrono::DateTime::parse_from_rfc3339(at).ok())
            .max()
            .map(|at| at.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
            .or_else(|| Some(agent.registered_at.clone()));
        let source = serde_json::to_value(agent.target.kind)
            .ok()
            .and_then(|kind| kind.as_str().map(str::to_owned));
        let node = TaskTreeNode {
            id: spawn
                .task_id
                .clone()
                .unwrap_or_else(|| format!("agent:{}", agent.name)),
            title: if agent.title.trim().is_empty() {
                agent.name.clone()
            } else {
                agent.title.clone()
            },
            status: status.into(),
            owner_agent_id: None,
            owner_agent_name: Some(agent.alias.clone().unwrap_or_else(|| agent.name.clone())),
            owner_address: Some(agent.address.clone()).filter(|a| !a.is_empty()),
            reports_to: Some(TaskTreeAgent {
                agent_id: by.agent_id.clone(),
                agent_name: by.name.clone(),
            }),
            spawn_state: Some(spawn_state.into()),
            session_id: Some(agent.target.id.clone()).filter(|id| !id.is_empty()),
            session_source: source,
            started_at: Some(agent.registered_at.clone()),
            updated_at: updated,
            elapsed_ms: started.map(|at| (now - at).num_milliseconds().max(0)),
            ..TaskTreeNode::default()
        };
        if status == "settled" {
            tree.settled.push(node);
            continue;
        }
        // A parent the node could not check is never shown as confirmed.
        if !by.verified {
            tree.unmanaged.push(node);
            continue;
        }
        match tree.managers.iter_mut().find(|m| m.agent_id == key) {
            Some(manager) => manager.tasks.push(node),
            None => tree.managers.push(TaskTreeManager {
                agent_id: key,
                agent_name: name,
                kind: None,
                online: agents
                    .iter()
                    .any(|a| by.name.as_deref() == Some(a.name.as_str()))
                    .then_some(true),
                tasks: vec![node],
            }),
        }
    }
    tree.managers
        .sort_by(|a, b| a.agent_name.cmp(&b.agent_name));
    tree
}

#[cfg(test)]
mod tests;
