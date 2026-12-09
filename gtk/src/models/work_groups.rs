//! The Topics list's pipeline source: the work groups the session pipeline
//! works out from evidence (contract `session-intel-work-groups/1`, pinned at
//! relayhistory-pipeline 60f8869f; goldens in `shared/work-groups/`). The
//! Mac's `macos/Sources/RelayDesktopCore/WorkGroups.swift` is the reference;
//! the words and the nesting match it.

mod v2;
use agent_relay_desktop_core::contract::work_groups::{WorkGroupsAnswer, WorkGroupsOutcome};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};

/// A group without a summary.
pub const WORK_GROUP_UNTITLED: &str = "Untitled work";
/// A group the pipeline suggested from similar work, not one declared.
pub const WORK_GROUP_SUGGESTED: &str = "Suggested";
/// Under Topics when they come from the pipeline's work groups.
pub const TOPICS_FROM_PIPELINE: &str = "From your sessions";
/// Under Topics when work groups are unavailable and Skip's projects show.
pub const TOPICS_FROM_SKIP: &str = "Skip's projects";
/// A group the evidence shows finished.
pub const WORK_GROUP_COMPLETED: &str = "Completed";
/// Topics from the pipeline when it has no work groups for this person.
pub const TOPICS_FROM_PIPELINE_EMPTY: &str = "No topics from your sessions yet.";
/// A search that matches no topic.
pub const TOPICS_NO_MATCH: &str = "No topics match.";

/// `1 open request`, `3 open requests`.
pub fn work_group_open_requests(count: usize) -> String {
    if count == 1 {
        "1 open request".into()
    } else {
        format!("{count} open requests")
    }
}

/// `1 session`, `4 sessions`.
pub fn work_group_sessions(count: usize) -> String {
    if count == 1 {
        "1 session".into()
    } else {
        format!("{count} sessions")
    }
}

/// `1 active`, `2 active`: sessions whose presence has not expired.
pub fn work_group_active(count: usize) -> String {
    format!("{count} active")
}

/// A session without a display name: `codex session`.
pub fn work_group_unnamed(source: &str) -> String {
    format!("{source} session")
}

// ---------------------------------------------------------------------------
// The contract, as far as the panel reads it.

pub const WORK_GROUPS_CONTRACT: &str = "session-intel-work-groups/1";

/// One page of `GET /v1/session-intel/work-groups`. Fields the panel does
/// not show (evidence, coverage, roles, outcomes) are left undecoded.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkGroupsPage {
    pub contract: String,
    pub workspace: String,
    pub snapshot_id: String,
    pub as_of: String,
    pub groups: Vec<WorkGroup>,
    pub labels: Option<serde_json::Value>,
    pub next_cursor: Option<String>,
}

/// A session, qualified by the harness that recorded it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkGroupSessionRef {
    pub source: String,
    pub session_id: String,
}

impl WorkGroupSessionRef {
    /// `source/sessionId`, unique within a workspace.
    pub fn key(&self) -> String {
        format!("{}/{}", self.source, self.session_id)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct WorkGroup {
    pub id: String,
    pub kind: String,
    pub summary: Option<String>,
    pub state: String,
    pub member_count: usize,
    pub members: Vec<WorkGroupMember>,
    pub edges: Vec<WorkGroupEdge>,
    pub pull_requests: Vec<WorkGroupPullRequestRef>,
    pub decisions: Vec<WorkGroupDecision>,
    raw: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkGroupMember {
    pub session: WorkGroupSessionRef,
    pub display_name: Option<String>,
    pub presence: Option<WorkGroupPresenceRef>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WorkGroupFields {
    pub id: String,
    pub kind: String,
    pub summary: Option<String>,
    pub state: String,
    pub member_count: usize,
    pub members: Vec<WorkGroupMember>,
    pub edges: Vec<WorkGroupEdge>,
    pub pull_requests: Vec<WorkGroupPullRequestRef>,
    pub decisions: Vec<WorkGroupDecision>,
}
impl<'de> Deserialize<'de> for WorkGroup {
    fn deserialize<D: serde::Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
        let raw = serde_json::Value::deserialize(decoder)?;
        let f: WorkGroupFields =
            serde_json::from_value(raw.clone()).map_err(serde::de::Error::custom)?;
        Ok(Self {
            id: f.id,
            kind: f.kind,
            summary: f.summary,
            state: f.state,
            member_count: f.member_count,
            members: f.members,
            edges: f.edges,
            pull_requests: f.pull_requests,
            decisions: f.decisions,
            raw,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkGroupPresenceRef {
    pub observed_at: String,
    pub expires_at: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct WorkGroupEdge {
    pub kind: String,
    pub from: WorkGroupSessionRef,
    pub to: Option<WorkGroupSessionRef>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct WorkGroupPullRequestRef {
    pub repository: String,
    pub number: u64,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct WorkGroupDecision {
    pub id: String,
    pub status: String,
}

// ---------------------------------------------------------------------------
// A whole traversal.

/// Why a traversal was refused whole: nothing partial is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkGroupsInvalid {
    Contract,
    Workspace,
    Snapshot,
    MemberCount,
    RepeatedGroup,
    Empty,
    Metadata,
}

impl std::fmt::Display for WorkGroupsInvalid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Contract => "a page is not session-intel-work-groups/1",
            Self::Workspace => "a page is for another workspace",
            Self::Snapshot => "the pages are from different snapshots",
            Self::MemberCount => "a group's members do not match its member count",
            Self::RepeatedGroup => "a group appears more than once",
            Self::Empty => "no pages were read",
            Self::Metadata => "a v2 group has inconsistent display or membership metadata",
        })
    }
}

impl std::error::Error for WorkGroupsInvalid {}

/// The groups of `pages`, in the order the pages give them, provided every
/// page is this contract, for `workspace`, from the first page's snapshot,
/// and counts each group's members once.
pub fn work_groups_traversal(
    pages: &[WorkGroupsPage],
    workspace: &str,
) -> Result<Vec<WorkGroup>, WorkGroupsInvalid> {
    let first = pages.first().ok_or(WorkGroupsInvalid::Empty)?;
    let mut seen = HashSet::new();
    let mut groups = Vec::new();
    for page in pages {
        validate_page(page, first, workspace)?;
        for group in &page.groups {
            if page.contract.ends_with("/2") {
                v2::validate(&group.raw)?;
            }
            let members: HashSet<_> = group.members.iter().map(|m| &m.session).collect();
            if members.len() != group.members.len()
                || group.members.len() != group.member_count
                || group.member_count == 0
            {
                return Err(WorkGroupsInvalid::MemberCount);
            }
            if !seen.insert(group.id.clone()) {
                return Err(WorkGroupsInvalid::RepeatedGroup);
            }
            groups.push(group.clone());
        }
    }
    Ok(groups)
}

fn validate_page(
    page: &WorkGroupsPage,
    first: &WorkGroupsPage,
    workspace: &str,
) -> Result<(), WorkGroupsInvalid> {
    if ![WORK_GROUPS_CONTRACT, "session-intel-work-groups/2"].contains(&page.contract.as_str())
        || page.contract != first.contract
    {
        return Err(WorkGroupsInvalid::Contract);
    }
    if page.workspace != workspace {
        return Err(WorkGroupsInvalid::Workspace);
    }
    if page.snapshot_id != first.snapshot_id || page.as_of != first.as_of {
        return Err(WorkGroupsInvalid::Snapshot);
    }
    if page.contract.ends_with("/2")
        && (!matches!(
            page.labels.as_ref().and_then(|v| v["state"].as_str()),
            Some("on" | "off")
        ) || page.labels != first.labels)
    {
        return Err(WorkGroupsInvalid::Metadata);
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Topics.

/// When a session was last seen and when that sighting lapses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkGroupPresence {
    pub observed_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
}

/// A session under a topic, with the sessions it spawned beneath it.
#[derive(Debug, Clone, PartialEq)]
pub struct WorkGroupNode {
    pub session: WorkGroupSessionRef,
    pub name: String,
    pub presence: Option<WorkGroupPresence>,
    pub children: Vec<WorkGroupNode>,
}

impl WorkGroupNode {
    /// Present only inside `[observedAt, expiresAt)`: a displayed presence
    /// goes away at its expiry without another read.
    pub fn is_present(&self, now: DateTime<Utc>) -> bool {
        self.presence
            .is_some_and(|p| p.observed_at <= now && now < p.expires_at)
    }

    /// This node and everything under it, parents first.
    pub fn flattened(&self) -> Vec<&WorkGroupNode> {
        let mut nodes = vec![self];
        for child in &self.children {
            nodes.extend(child.flattened());
        }
        nodes
    }
}

/// A pull request a group's evidence names, once per repository and number.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct WorkGroupPullRequest {
    pub repository: String,
    pub number: u64,
}

impl WorkGroupPullRequest {
    /// `owner/repo#7`.
    pub fn text(&self) -> String {
        format!("{}#{}", self.repository, self.number)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkGroupState {
    Open,
    Completed,
    Unknown,
}

/// One work group as the Topics list shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct WorkGroupTopic {
    pub id: String,
    pub label: String,
    pub generated_summary: String,
    label_expires_at: Option<DateTime<Utc>>,
    fallback_label: String,
    model_title: bool,
    pub expires_at: Option<DateTime<Utc>>,
    pub suggested: bool,
    pub state: WorkGroupState,
    pub pull_requests: Vec<WorkGroupPullRequest>,
    /// Distinct requests still pending or reopened.
    pub open_requests: usize,
    pub member_count: usize,
    /// The sessions, nested only where a spawn is evidenced; every session
    /// once, so several roots are normal and nobody is made the lead.
    pub members: Vec<WorkGroupNode>,
}

impl WorkGroupTopic {
    pub fn new(group: &WorkGroup) -> Self {
        Self::at(group, Utc::now())
    }

    pub fn at(group: &WorkGroup, now: DateTime<Utc>) -> Self {
        let display = v2::display(&group.raw, now);
        let summary = group.summary.as_deref().map(str::trim).unwrap_or("");
        let mut repositories = HashSet::new();
        let pull_requests = group
            .pull_requests
            .iter()
            .filter(|pull| {
                repositories.insert(format!(
                    "{}#{}",
                    pull.repository.to_lowercase(),
                    pull.number
                ))
            })
            .map(|pull| WorkGroupPullRequest {
                repository: pull.repository.clone(),
                number: pull.number,
            })
            .collect();
        let open_requests = group
            .decisions
            .iter()
            .filter(|d| d.status == "pending" || d.status == "reopened")
            .map(|d| d.id.as_str())
            .collect::<HashSet<_>>()
            .len();
        Self {
            id: group.id.clone(),
            label: display.0.unwrap_or_else(|| {
                if summary.is_empty() {
                    WORK_GROUP_UNTITLED.into()
                } else {
                    summary.into()
                }
            }),
            generated_summary: display.1.unwrap_or_default(),
            label_expires_at: v2::label_expiry(&group.raw),
            fallback_label: if summary.is_empty() {
                WORK_GROUP_UNTITLED.into()
            } else {
                summary.into()
            },
            model_title: group.raw["titleSource"] == "model",
            expires_at: if group.kind == "semantic" {
                v2::expiry(&group.raw)
            } else {
                None
            },
            suggested: group.kind == "suggested" || group.kind == "semantic",
            state: match group.state.as_str() {
                "open" => WorkGroupState::Open,
                "completed" => WorkGroupState::Completed,
                _ => WorkGroupState::Unknown,
            },
            pull_requests,
            open_requests,
            member_count: group.member_count,
            members: work_group_tree(group),
        }
    }

    /// Hide generated labels when a cached snapshot crosses their expiry.
    pub fn refreshed(&self, now: DateTime<Utc>) -> Self {
        let mut topic = self.clone();
        if self.label_expires_at.is_some_and(|expiry| now >= expiry) {
            if self.model_title {
                topic.label.clone_from(&self.fallback_label);
            }
            topic.generated_summary.clear();
        }
        topic
    }

    /// Sessions present at `now`.
    pub fn present(&self, now: DateTime<Utc>) -> usize {
        self.members
            .iter()
            .flat_map(WorkGroupNode::flattened)
            .filter(|node| node.is_present(now))
            .count()
    }

    /// Every session, parents before the sessions they spawned, with how
    /// deep each sits, for a list that indents instead of nesting widgets.
    pub fn outline(&self) -> Vec<(usize, &WorkGroupNode)> {
        fn rows<'a>(
            node: &'a WorkGroupNode,
            depth: usize,
            out: &mut Vec<(usize, &'a WorkGroupNode)>,
        ) {
            out.push((depth, node));
            for child in &node.children {
                rows(child, depth + 1, out);
            }
        }
        let mut out = Vec::new();
        for member in &self.members {
            rows(member, 0, &mut out);
        }
        out
    }

    /// Whether a Topics search shows this topic: its label or one of its
    /// pull requests contains `search`, ignoring case; an empty search
    /// shows every topic.
    pub fn matches(&self, search: &str) -> bool {
        let search = search.trim().to_lowercase();
        search.is_empty()
            || self.label.to_lowercase().contains(&search)
            || self
                .pull_requests
                .iter()
                .any(|pull| pull.text().to_lowercase().contains(&search))
    }

    /// The topics a `work_groups.read` answer gives for `workspace`, or
    /// `None` when Topics should show Skip's projects: the read was
    /// unavailable or denied, or its pages are not one consistent traversal.
    pub fn from_answer(answer: &WorkGroupsAnswer, workspace: &str) -> Option<Vec<Self>> {
        if answer.outcome != WorkGroupsOutcome::Ok {
            return None;
        }
        let pages = answer
            .pages
            .iter()
            .map(|page| serde_json::from_value::<WorkGroupsPage>(page.clone()))
            .collect::<Result<Vec<_>, _>>()
            .ok()?;
        work_groups_traversal(&pages, workspace)
            .ok()
            .map(|groups| Self::list(&groups))
    }

    /// Open requests first, then open and unknown work, finished work last;
    /// otherwise the pipeline's own order.
    pub fn list(groups: &[WorkGroup]) -> Vec<Self> {
        let rank = |topic: &Self| {
            if topic.open_requests > 0 {
                0
            } else if topic.state == WorkGroupState::Completed {
                2
            } else {
                1
            }
        };
        let mut topics: Vec<Self> = groups.iter().map(Self::new).collect();
        topics.sort_by_key(rank);
        topics
    }
}

/// Members nested by evidenced spawn edges between two members. Roots are
/// members nobody in the group spawned, in member order; a cycle with no
/// such root starts at its first member. A session already placed is not
/// repeated, so a cycle-closing edge or a second parent adds nothing. Other
/// edge kinds never nest.
fn work_group_tree(group: &WorkGroup) -> Vec<WorkGroupNode> {
    let mut members: HashMap<&WorkGroupSessionRef, &WorkGroupMember> = HashMap::new();
    let mut order = Vec::new();
    for member in &group.members {
        if !members.contains_key(&member.session) {
            members.insert(&member.session, member);
            order.push(&member.session);
        }
    }
    let mut children: HashMap<&WorkGroupSessionRef, Vec<&WorkGroupSessionRef>> = HashMap::new();
    let mut spawned = HashSet::new();
    for edge in group.edges.iter().filter(|e| e.kind == "spawn") {
        let Some(to) = edge.to.as_ref() else { continue };
        if to == &edge.from || !members.contains_key(&edge.from) || !members.contains_key(to) {
            continue;
        }
        let list = children.entry(&edge.from).or_default();
        if !list.contains(&to) {
            list.push(to);
            spawned.insert(to);
        }
    }
    struct Builder<'a> {
        members: HashMap<&'a WorkGroupSessionRef, &'a WorkGroupMember>,
        children: HashMap<&'a WorkGroupSessionRef, Vec<&'a WorkGroupSessionRef>>,
        placed: HashSet<&'a WorkGroupSessionRef>,
    }
    impl<'a> Builder<'a> {
        fn node(&mut self, session: &'a WorkGroupSessionRef) -> Option<WorkGroupNode> {
            let member = *self.members.get(session)?;
            if !self.placed.insert(session) {
                return None;
            }
            let name = member.display_name.as_deref().map(str::trim).unwrap_or("");
            let presence = member.presence.as_ref().and_then(|p| {
                Some(WorkGroupPresence {
                    observed_at: parse_time(&p.observed_at)?,
                    expires_at: parse_time(&p.expires_at)?,
                })
            });
            let kids = self.children.get(session).cloned().unwrap_or_default();
            Some(WorkGroupNode {
                session: session.clone(),
                name: if name.is_empty() {
                    work_group_unnamed(&session.source)
                } else {
                    name.into()
                },
                presence,
                children: kids.into_iter().filter_map(|kid| self.node(kid)).collect(),
            })
        }
    }
    let mut builder = Builder {
        members,
        children,
        placed: HashSet::new(),
    };
    let mut roots: Vec<_> = order
        .iter()
        .filter(|s| !spawned.contains(*s))
        .filter_map(|s| builder.node(s))
        .collect();
    roots.extend(order.iter().filter_map(|s| builder.node(s)));
    roots
}

fn parse_time(text: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(text)
        .ok()
        .map(|t| t.with_timezone(&Utc))
}

/// Where the Topics list reads from: the pipeline's work groups when they
/// can be read for this person, else Skip's projects, labeled as Skip's.
#[derive(Debug, Clone, PartialEq)]
pub enum TopicsSource {
    WorkGroups(Vec<WorkGroupTopic>),
    SkipProjects,
}

impl TopicsSource {
    /// Work groups only when a read succeeded; an unavailable or refused
    /// read never widens to other data, it falls back to Skip's projects.
    pub fn new(work_groups: Option<Vec<WorkGroupTopic>>) -> Self {
        work_groups.map_or(Self::SkipProjects, Self::WorkGroups)
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::WorkGroups(_) => TOPICS_FROM_PIPELINE,
            Self::SkipProjects => TOPICS_FROM_SKIP,
        }
    }
}

#[cfg(test)]
mod tests;
