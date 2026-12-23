//! The Agents page as rows: each orchestrator with the tasks its agents work
//! (By agent), or each task with the agents working it (By task), from one
//! `tasks.tree` answer. The Mac's `TaskTreeOutline.swift` is the reference;
//! the rows, their words and their order match it.

use agent_relay_desktop_core::contract::task_tree::{
    TaskTreeAnswer, TaskTreeNode, TaskTreeOutcome,
};
use chrono::DateTime;

pub const AGENTS_TITLE: &str = "Agents";
pub const AGENTS_SUBTITLE: &str = "Orchestrators and their tasks";
pub const NO_ORCHESTRATOR: &str = "No orchestrator";
pub const DONE: &str = "Done";
pub const UNASSIGNED: &str = "Unassigned";
/// Shown while the tree is built from this computer's spawns.
pub const LOCAL_SOURCE_NOTE: &str =
    "Showing agents spawned on this computer. Your workspace's task tree isn't available yet.";
pub const HIDDEN_AGENTS_NOTE: &str =
    "Some agents are hidden because Agent Relay couldn't check which sessions you can see.";

/// How the page groups its rows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TaskTreeGrouping {
    #[default]
    ByAgent,
    ByTask,
}

/// The preference that remembers the grouping, named and valued as the
/// Mac's `UserDefaults` key.
pub const GROUPING_PREFERENCE: &str = "AgentTasksGrouping";

impl TaskTreeGrouping {
    /// The stored name.
    pub fn as_str(self) -> &'static str {
        match self {
            TaskTreeGrouping::ByAgent => "byAgent",
            TaskTreeGrouping::ByTask => "byTask",
        }
    }

    /// The grouping a stored name means; anything unknown is By agent.
    pub fn from_name(name: &str) -> TaskTreeGrouping {
        if name == "byTask" {
            TaskTreeGrouping::ByTask
        } else {
            TaskTreeGrouping::ByAgent
        }
    }
}

impl TaskTreeGrouping {
    pub const ALL: [TaskTreeGrouping; 2] = [TaskTreeGrouping::ByAgent, TaskTreeGrouping::ByTask];

    pub fn title(self) -> &'static str {
        match self {
            TaskTreeGrouping::ByAgent => "By agent",
            TaskTreeGrouping::ByTask => "By task",
        }
    }

    /// Its name in preferences.
    pub fn key(self) -> &'static str {
        match self {
            TaskTreeGrouping::ByAgent => "byAgent",
            TaskTreeGrouping::ByTask => "byTask",
        }
    }

    pub fn from_key(key: &str) -> TaskTreeGrouping {
        if key == "byTask" {
            TaskTreeGrouping::ByTask
        } else {
            TaskTreeGrouping::ByAgent
        }
    }
}

/// A pull request's colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrTint {
    Passing,
    Failing,
    Merged,
    Neutral,
}

/// What sits at the right of a task row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TaskTreeAccessory {
    /// A pull request: opens `url`.
    PullRequest { url: String, tint: PrTint },
    /// The task is done.
    Settled,
    /// The agent's launch failed, or its work stalled or was dropped.
    Attention(Option<String>),
    /// An agent is working the task.
    Working,
    /// Not started: shown dimmed, with how long it has waited.
    Waiting(Option<String>),
}

impl TaskTreeAccessory {
    pub fn of(node: &TaskTreeNode) -> TaskTreeAccessory {
        let elapsed = node.elapsed_ms.map(compact_elapsed);
        if let Some(url) = node.pr_url.as_ref().filter(|url| !url.is_empty()) {
            return TaskTreeAccessory::PullRequest {
                url: url.clone(),
                tint: tint(node.pr_state.as_deref(), node.ci_state.as_deref()),
            };
        }
        if node.status == "settled" {
            return TaskTreeAccessory::Settled;
        }
        if node.spawn_state.as_deref() == Some("failed")
            || matches!(node.reconcile_state.as_deref(), Some("stalled" | "dropped"))
        {
            return TaskTreeAccessory::Attention(elapsed);
        }
        if node.status == "in_progress" {
            return TaskTreeAccessory::Working;
        }
        TaskTreeAccessory::Waiting(elapsed)
    }

    /// Words for the accessory, for its tooltip and screen readers.
    pub fn label(&self) -> String {
        match self {
            TaskTreeAccessory::PullRequest { tint, .. } => match tint {
                PrTint::Passing => "Pull request, checks passing".into(),
                PrTint::Failing => "Pull request, checks failing".into(),
                PrTint::Merged => "Pull request merged".into(),
                PrTint::Neutral => "Pull request".into(),
            },
            TaskTreeAccessory::Settled => "Done".into(),
            TaskTreeAccessory::Attention(elapsed) => format!(
                "Needs attention{}",
                elapsed
                    .as_ref()
                    .map(|e| format!(", {e}"))
                    .unwrap_or_default()
            ),
            TaskTreeAccessory::Working => "Working".into(),
            TaskTreeAccessory::Waiting(elapsed) => format!(
                "Not started{}",
                elapsed
                    .as_ref()
                    .map(|e| format!(", waiting {e}"))
                    .unwrap_or_default()
            ),
        }
    }

    fn is_waiting(&self) -> bool {
        matches!(self, TaskTreeAccessory::Waiting(_))
    }
}

fn tint(pr: Option<&str>, ci: Option<&str>) -> PrTint {
    match (pr, ci) {
        (Some("merged"), _) => PrTint::Merged,
        (Some("closed"), _) => PrTint::Neutral,
        (_, Some("failing")) => PrTint::Failing,
        (_, Some("passing")) | (Some("open" | "draft"), _) => PrTint::Passing,
        _ => PrTint::Neutral,
    }
}

/// What a drawn row is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TaskTreeRowKind {
    /// An orchestrator (By agent) heading its group.
    Manager { online: Option<bool> },
    /// A group with no agent of its own: no orchestrator, or done work.
    Section,
    /// A task (By agent), or a root task heading its group (By task).
    Task,
    /// The agent working a task (By task).
    Agent,
}

/// One drawn row of the outline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskTreeRow {
    pub id: String,
    pub kind: TaskTreeRowKind,
    /// How far it is indented under its group's heading: 0 for headings.
    pub depth: usize,
    pub title: String,
    /// The agent working a task, or the task an agent works.
    pub detail: Option<String>,
    /// At the right of a heading: when its work last changed (`22m`).
    pub trailing: Option<String>,
    pub accessory: Option<TaskTreeAccessory>,
    /// The agent a click messages: its address when known, else its name.
    pub agent_endpoint: Option<String>,
    /// The local session a click opens, when the task's agent has one.
    pub session_id: Option<String>,
    pub session_source: Option<String>,
    pub group: String,
    /// Not started: drawn dimmed.
    pub dimmed: bool,
}

/// One collapsible group: a heading and its rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskTreeGroup {
    pub id: String,
    pub heading: TaskTreeRow,
    pub rows: Vec<TaskTreeRow>,
    /// Done work starts collapsed.
    pub collapsed_by_default: bool,
}

/// What the page says instead of rows, when it has none to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskTreeNotice {
    pub title: String,
    pub detail: Option<String>,
}

/// The notice for an answer with nothing to draw; `None` when it has rows.
pub fn notice(tree: &TaskTreeAnswer) -> Option<TaskTreeNotice> {
    match tree.outcome {
        TaskTreeOutcome::Denied => Some(TaskTreeNotice {
            title: "You can't see this workspace's tasks.".into(),
            detail: tree.reason.clone(),
        }),
        TaskTreeOutcome::Unavailable => Some(TaskTreeNotice {
            title: "Your Agent Relay server doesn't show agent tasks yet.".into(),
            detail: tree.reason.clone(),
        }),
        TaskTreeOutcome::Ok if is_empty(tree) => Some(TaskTreeNotice {
            title: "No agent tasks yet".into(),
            detail: Some(
                "When an agent spawns agents for Relay tasks, they show here with their tasks."
                    .into(),
            ),
        }),
        TaskTreeOutcome::Ok => None,
    }
}

/// Whether the answer hid agents it could not check.
pub fn hides_agents(tree: &TaskTreeAnswer) -> bool {
    tree.outcome == TaskTreeOutcome::Ok && tree.visibility.as_deref() == Some("unavailable")
}

/// Whether the tree was built from this computer's spawns.
pub fn is_local(tree: &TaskTreeAnswer) -> bool {
    tree.outcome == TaskTreeOutcome::Ok && tree.source.as_deref() == Some("local")
}

/// Whether the answer has any task to show.
pub fn is_empty(tree: &TaskTreeAnswer) -> bool {
    tree.managers.iter().all(|m| m.tasks.is_empty())
        && tree.unmanaged.is_empty()
        && tree.settled.is_empty()
}

pub fn groups(
    tree: &TaskTreeAnswer,
    grouping: TaskTreeGrouping,
    now_ms: i64,
) -> Vec<TaskTreeGroup> {
    match grouping {
        TaskTreeGrouping::ByAgent => by_agent(tree, now_ms),
        TaskTreeGrouping::ByTask => by_task(tree, now_ms),
    }
}

fn by_agent(tree: &TaskTreeAnswer, now_ms: i64) -> Vec<TaskTreeGroup> {
    let mut groups: Vec<TaskTreeGroup> = tree
        .managers
        .iter()
        .map(|manager| {
            let id = format!("manager:{}", manager.agent_id);
            let heading = TaskTreeRow {
                id: id.clone(),
                kind: TaskTreeRowKind::Manager {
                    online: manager.online,
                },
                depth: 0,
                title: manager.agent_name.clone(),
                detail: None,
                trailing: newest(&manager.tasks, now_ms),
                accessory: None,
                agent_endpoint: Some(manager.agent_name.clone()),
                session_id: None,
                session_source: None,
                group: id.clone(),
                dimmed: false,
            };
            TaskTreeGroup {
                rows: task_rows(&manager.tasks, 1, &id),
                id,
                heading,
                collapsed_by_default: false,
            }
        })
        .collect();
    if !tree.unmanaged.is_empty() {
        groups.push(section(
            "unmanaged",
            NO_ORCHESTRATOR,
            &tree.unmanaged,
            now_ms,
            false,
        ));
    }
    if !tree.settled.is_empty() {
        groups.push(section("settled", DONE, &tree.settled, now_ms, true));
    }
    groups
}

fn section(
    id: &str,
    title: &str,
    nodes: &[TaskTreeNode],
    now_ms: i64,
    collapsed: bool,
) -> TaskTreeGroup {
    let id = format!("section:{id}");
    let heading = TaskTreeRow {
        id: id.clone(),
        kind: TaskTreeRowKind::Section,
        depth: 0,
        title: title.into(),
        detail: None,
        trailing: newest(nodes, now_ms),
        accessory: None,
        agent_endpoint: None,
        session_id: None,
        session_source: None,
        group: id.clone(),
        dimmed: false,
    };
    TaskTreeGroup {
        rows: task_rows(nodes, 1, &id),
        id,
        heading,
        collapsed_by_default: collapsed,
    }
}

fn task_rows(nodes: &[TaskTreeNode], depth: usize, group: &str) -> Vec<TaskTreeRow> {
    nodes
        .iter()
        .flat_map(|node| {
            let mut rows = vec![task_row(node, depth, group)];
            rows.extend(task_rows(&node.children, depth + 1, group));
            rows
        })
        .collect()
}

fn task_row(node: &TaskTreeNode, depth: usize, group: &str) -> TaskTreeRow {
    let accessory = TaskTreeAccessory::of(node);
    TaskTreeRow {
        id: format!("{group}|task:{}", node.id),
        kind: TaskTreeRowKind::Task,
        depth,
        title: node.title.clone(),
        detail: Some(
            node.owner_agent_name
                .clone()
                .unwrap_or_else(|| UNASSIGNED.into()),
        ),
        trailing: None,
        dimmed: accessory.is_waiting(),
        accessory: Some(accessory),
        agent_endpoint: endpoint(node),
        session_id: node.session_id.clone(),
        session_source: node.session_source.clone(),
        group: group.into(),
    }
}

fn by_task(tree: &TaskTreeAnswer, now_ms: i64) -> Vec<TaskTreeGroup> {
    let mut groups: Vec<TaskTreeGroup> = tree
        .managers
        .iter()
        .flat_map(|manager| manager.tasks.iter())
        .chain(tree.unmanaged.iter())
        .map(task_group)
        .collect();
    if !tree.settled.is_empty() {
        groups.push(section("settled", DONE, &tree.settled, now_ms, true));
    }
    groups
}

fn task_group(root: &TaskTreeNode) -> TaskTreeGroup {
    let id = format!("task:{}", root.id);
    let accessory = TaskTreeAccessory::of(root);
    let heading = TaskTreeRow {
        id: id.clone(),
        kind: TaskTreeRowKind::Task,
        depth: 0,
        title: root.title.clone(),
        detail: root
            .reports_to
            .as_ref()
            .and_then(|agent| agent.agent_name.as_ref())
            .map(|name| format!("Orchestrator: {name}")),
        trailing: None,
        dimmed: accessory.is_waiting(),
        accessory: Some(accessory),
        agent_endpoint: endpoint(root),
        session_id: root.session_id.clone(),
        session_source: root.session_source.clone(),
        group: id.clone(),
    };
    // A task nobody owns yet has no agent row: "Unassigned" is not an agent.
    let owner = root.owner_agent_name.as_ref().map(|name| TaskTreeRow {
        id: format!("{id}|agent:{}", root.id),
        kind: TaskTreeRowKind::Agent,
        depth: 1,
        title: name.clone(),
        detail: None,
        trailing: None,
        accessory: None,
        agent_endpoint: endpoint(root),
        session_id: root.session_id.clone(),
        session_source: root.session_source.clone(),
        group: id.clone(),
        dimmed: false,
    });
    let mut rows: Vec<TaskTreeRow> = owner.into_iter().collect();
    rows.extend(agent_rows(&root.children, 1, &id));
    TaskTreeGroup {
        id,
        heading,
        rows,
        collapsed_by_default: false,
    }
}

fn agent_rows(nodes: &[TaskTreeNode], depth: usize, group: &str) -> Vec<TaskTreeRow> {
    nodes
        .iter()
        .flat_map(|node| {
            let accessory = TaskTreeAccessory::of(node);
            // A sub-task nobody owns yet shows as the task itself, not as an agent.
            let owner = node.owner_agent_name.as_ref();
            let mut rows = vec![TaskTreeRow {
                id: format!("{group}|agent:{}", node.id),
                kind: if owner.is_some() {
                    TaskTreeRowKind::Agent
                } else {
                    TaskTreeRowKind::Task
                },
                depth,
                title: owner.unwrap_or(&node.title).clone(),
                detail: owner.map(|_| node.title.clone()),
                trailing: None,
                dimmed: accessory.is_waiting(),
                accessory: Some(accessory),
                agent_endpoint: endpoint(node),
                session_id: node.session_id.clone(),
                session_source: node.session_source.clone(),
                group: group.into(),
            }];
            rows.extend(agent_rows(&node.children, depth + 1, group));
            rows
        })
        .collect()
}

fn endpoint(node: &TaskTreeNode) -> Option<String> {
    node.owner_address
        .clone()
        .or_else(|| node.owner_agent_name.clone())
}

/// How long ago the newest change among `nodes` and their children was.
pub fn newest(nodes: &[TaskTreeNode], now_ms: i64) -> Option<String> {
    fn latest(nodes: &[TaskTreeNode]) -> Option<i64> {
        nodes
            .iter()
            .flat_map(|node| {
                [
                    node.updated_at
                        .as_deref()
                        .and_then(|at| DateTime::parse_from_rfc3339(at).ok())
                        .map(|at| at.timestamp_millis()),
                    latest(&node.children),
                ]
            })
            .flatten()
            .max()
    }
    latest(nodes).map(|at| compact_elapsed((now_ms - at).max(0)))
}

/// `now`, `22m`, `3h` or `1d`.
pub fn compact_elapsed(ms: i64) -> String {
    let seconds = ms.max(0) / 1000;
    if seconds < 60 {
        "now".into()
    } else if seconds < 3600 {
        format!("{}m", seconds / 60)
    } else if seconds < 86_400 {
        format!("{}h", seconds / 3600)
    } else {
        format!("{}d", seconds / 86_400)
    }
}

/// `Updated 2 minutes ago`, for the page's header.
pub fn updated_label(read_at_ms: Option<i64>, now_ms: i64) -> String {
    match read_at_ms {
        None => String::new(),
        Some(at) => format!(
            "Updated {}",
            crate::models::relative_ms(Some(at), now_ms).to_lowercase()
        ),
    }
}

#[cfg(test)]
mod tests;
