//! The Agents page's source: each orchestrator, the agents it spawned and the
//! Relay tasks they work on (`tasks.tree`), read as the signed-in person from
//! the control plane's `relay-tasks-tree/1` answer.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// `tasks.tree`'s result: every page of one traversal, merged, or why there
/// is none.
#[derive(Clone, Debug, Default, PartialEq, Serialize, JsonSchema, Deserialize)]
pub struct TaskTreeAnswer {
    pub outcome: TaskTreeOutcome,
    /// One entry per orchestrator with active work: the agent that spawned
    /// the agents working its tasks, in the control plane's order.
    pub managers: Vec<TaskTreeManager>,
    /// Active task trees whose orchestrator is unknown or hidden from this
    /// person.
    pub unmanaged: Vec<TaskTreeNode>,
    /// Task trees whose root is done.
    pub settled: Vec<TaskTreeNode>,
    /// `checked` when agents hidden from this person were removed, or
    /// `unavailable` when the check could not run and every agent tied to a
    /// session was removed. Absent unless the outcome is `ok`.
    pub visibility: Option<String>,
    /// The control plane's own words when the outcome is not `ok`.
    pub reason: Option<String>,
    /// Where the tree came from: `workspace` (the control plane's task
    /// tree) or `local` (agents spawned on this computer, grouped by the
    /// agent that spawned them, while the workspace's tree is not
    /// available or cannot show who spawned whom).
    #[serde(default)]
    pub source: Option<String>,
}

/// Whether the tree could be read for this person.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, JsonSchema, Deserialize)]
#[serde(rename_all = "snake_case")]
#[schemars(extend("x-fallback" = "unavailable"))]
pub enum TaskTreeOutcome {
    Ok,
    /// Not served here: no route (an older control plane), switched off, or
    /// the traversal could not be completed.
    #[default]
    Unavailable,
    /// Refused for this person or workspace.
    Denied,
}

/// An orchestrator and the task trees it manages.
#[derive(Clone, Debug, Default, PartialEq, Serialize, JsonSchema, Deserialize)]
pub struct TaskTreeManager {
    /// Its immutable Relaycast id.
    pub agent_id: String,
    pub agent_name: String,
    /// Its Relaycast roster kind (`agent`, …), when the roster names it.
    #[serde(default)]
    pub kind: Option<String>,
    /// Whether it is online now; absent when unknown.
    #[serde(default)]
    pub online: Option<bool>,
    #[serde(default)]
    pub tasks: Vec<TaskTreeNode>,
}

/// Who a task reports to: its orchestrator.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, JsonSchema, Deserialize)]
pub struct TaskTreeAgent {
    #[serde(default)]
    pub agent_id: Option<String>,
    #[serde(default)]
    pub agent_name: Option<String>,
}

/// One Relay task, the agent working it and its sub-tasks.
#[derive(Clone, Debug, Default, PartialEq, Serialize, JsonSchema, Deserialize)]
pub struct TaskTreeNode {
    pub id: String,
    pub title: String,
    /// `todo`, `in_progress` or `settled`.
    #[serde(default)]
    pub status: String,
    /// The agent working the task, by immutable id and name; absent when
    /// unassigned or hidden from this person.
    #[serde(default)]
    pub owner_agent_id: Option<String>,
    #[serde(default)]
    pub owner_agent_name: Option<String>,
    /// The owner's Relay address, when known.
    #[serde(default)]
    pub owner_address: Option<String>,
    #[serde(default)]
    pub reports_to: Option<TaskTreeAgent>,
    #[serde(default)]
    pub parent_task_id: Option<String>,
    /// The owner's launch: `reserved`, `accepted`, `ready`, `failed`,
    /// `releasing`, `released` or `unknown`.
    #[serde(default)]
    pub spawn_state: Option<String>,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub session_source: Option<String>,
    #[serde(default)]
    pub pr_url: Option<String>,
    /// `open`, `draft`, `merged` or `closed`.
    #[serde(default)]
    pub pr_state: Option<String>,
    /// `pending`, `passing`, `failing` or `unknown`.
    #[serde(default)]
    pub ci_state: Option<String>,
    /// `on_track`, `due_soon`, `overdue`, `stalled`, `dropped`,
    /// `blocked_on_decision`, `completed` or `unknown`.
    #[serde(default)]
    pub reconcile_state: Option<String>,
    /// ISO-8601.
    #[serde(default)]
    pub started_at: Option<String>,
    /// ISO-8601.
    #[serde(default)]
    pub updated_at: Option<String>,
    /// From `started_at` to completion, or to when the answer was made.
    #[serde(default)]
    pub elapsed_ms: Option<i64>,
    #[serde(default)]
    pub children: Vec<TaskTreeNode>,
}
