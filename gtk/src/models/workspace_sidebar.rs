//! The window's left panel: Home, Sessions, Your machines and Saved views,
//! and what Home shows. The Mac's `WorkspaceSidebar.swift`
//! (`RelayDesktopCore`) has the same rows in the same words.

use super::{elsewhere_activity, SkipPageSnapshot};
use agent_relay_desktop_core::contract::chat::{Project, ProjectSession, ProjectsReport};
use agent_relay_desktop_core::cloud_chat::SkipWorkState;
use agent_relay_node::relay::people::{RosterAgent, RosterWhere};
use chrono::{DateTime, Utc};
use std::collections::{BTreeMap, HashSet};

pub const SIDEBAR_HOME: &str = "Home";
pub const SIDEBAR_SESSIONS: &str = "Sessions";
pub const SIDEBAR_MACHINES: &str = "Your machines";
pub const SIDEBAR_SAVED_VIEWS: &str = "Saved views";
pub const SIDEBAR_NO_SAVED_VIEWS: &str = "Save a search on Sessions to keep it here.";
pub const SIDEBAR_THIS_COMPUTER: &str = "This computer";
/// The one row for every cloud server (an AWS private host name such as
/// `ip-192-0-2-4`) with agents on the relay.
pub const SIDEBAR_CLOUD_SERVERS: &str = "Cloud servers";
pub const MACHINE_SUBTITLE: &str = "Agents on the relay";

// Home's words, as the Mac's `HomeCopy`.
pub const HOME_HEADING: &str = "Ask about your agents";
pub const HOME_PLACEHOLDER: &str = "Message Skip, or dictate with the microphone…";
/// Linux and Windows have no system dictation the app can start.
pub const HOME_PLACEHOLDER_NO_DICTATION: &str = "Message Skip…";
pub const HOME_SCOPE: &str =
    "Your direct messages with Skip on Agent Relay: the same conversation in Skip and on your other devices.";
// A stable build's Home asks Skip about the page instead of messaging it
// (`docs/beta-features.md`).
pub const HOME_PLACEHOLDER_STABLE: &str = "Ask anything, or dictate with the microphone…";
pub const HOME_PLACEHOLDER_NO_DICTATION_STABLE: &str = "Ask anything…";
pub const HOME_SCOPE_STABLE: &str =
    "Skip answers from what Home shows: your current work, machines and live agents.";
pub const HOME_DICTATE: &str = "Dictate";
pub const HOME_DICTATION_UNAVAILABLE: &str = "Dictation isn't available on this computer.";
pub const HOME_SEND: &str = "Send";
pub const HOME_TURN_ON: &str = "Turn on Skip";
pub const HOME_OFF: &str = "Skip is off. Turn it on to ask about your agents.";
pub const HOME_LOADING: &str = "Reading your conversation with Skip…";
pub const HOME_SENDING: &str = "Sending…";
pub const HOME_AWAITING_REPLY: &str = "Sent. Skip's reply shows here.";
pub const HOME_UNCONFIRMED: &str =
    "Not confirmed: this may have reached Skip. Check the conversation before you send it again.";
pub const HOME_SEND_AGAIN: &str = "Edit and send again";
pub const HOME_DISMISS: &str = "Dismiss";
pub const HOME_SUGGESTIONS_TITLE: &str = "Suggestions";
pub const HOME_SUGGESTIONS: [&str; 4] = [
    "What did the agents get done today?",
    "Where are agents stuck right now?",
    "What needs me next?",
    "Which agents are working on the same thing?",
];
pub const HOME_CURRENT_WORK: &str = "Current work";
pub const HOME_REFRESH: &str = "Refresh";
pub const HOME_READING: &str = "Reading your current work…";
pub const HOME_EMPTY: &str =
    "No current work yet. Skip groups your sessions into projects as your agents work.";
pub const HOME_TRY_AGAIN: &str = "Try again";
pub const HOME_NOT_ON_THIS_COMPUTER: &str = "That chat isn't on this computer.";

// Sessions' Agent chats panel, as the Mac's `AgentChatsPanel`.
pub const AGENT_CHATS_CHATS: &str = "Chats";
pub const AGENT_CHATS_TOPICS: &str = "Topics";
pub const AGENT_CHATS_SEARCH_TOPICS: &str = "Search topics";
pub const AGENT_CHATS_ALL: &str = "All";
pub const AGENT_CHATS_NEEDS_YOU: &str = "Needs you";
pub const AGENT_CHATS_ACTIVE: &str = "Active";
pub const AGENT_CHATS_PICK: &str = "Pick a chat to read it.";
pub const AGENT_CHATS_SHOW_HIDDEN: &str = "Show hidden";
pub const AGENT_CHATS_HIDDEN: &str = "Hidden";
pub const AGENT_CHATS_UNHIDE: &str = "Unhide";
pub const TOPICS_GROUPING: &str = "Skip is grouping your chats into topics…";
pub const TOPICS_EMPTY: &str = "No topics yet. Skip groups your chats into topics as your agents work.";
pub const TOPICS_GROUP: &str = "Group my chats";

// Saved views' menu, as the Mac's `WorkspaceNavigation`.
pub const SAVED_VIEW_DEFAULT: &str = "Default";
pub const SAVED_VIEW_OPEN_BY_DEFAULT: &str = "Open by default";
pub const SAVED_VIEW_NOT_BY_DEFAULT: &str = "Don't open by default";
pub const SAVED_VIEW_DELETE: &str = "Delete";

// A machine's page, as the Mac's `MachinePage` and `RemoteSessionView`.
pub const MACHINE_EMPTY: &str = "No agents from this computer are on the relay right now.";
pub const MACHINE_MESSAGE: &str = "Message";
pub const MACHINE_OPEN_SESSION: &str = "Open the session";
pub const REMOTE_BACK: &str = "Back";
pub const REMOTE_EARLIER: &str = "Show earlier";
pub const REMOTE_READING: &str = "Reading…";
pub const REMOTE_LOADING: &str = "Reading the session…";
pub const REMOTE_NO_SESSION: &str = "This agent hasn't shared a session with Agent Relay.";
pub const REMOTE_EMPTY: &str = "Nothing from this session has reached Agent Relay's history yet.";
pub const REMOTE_YOU: &str = "You";
pub const REMOTE_AGENT: &str = "Agent";

/// One cloud server's heading under Cloud servers: `Server 192.0.2.4`.
pub fn machine_server_text(address: &str) -> String {
    format!("Server {address}")
}

/// `1 agent on the relay`, `7 agents on the relay`.
pub fn machine_agents_text(count: usize) -> String {
    match count {
        1 => "1 agent on the relay".into(),
        count => format!("{count} agents on the relay"),
    }
}

/// What a machine's agent is doing: its activity's doing, repository and
/// branch, else its description.
pub fn machine_agent_detail(agent: &RosterAgent) -> String {
    let parts: Vec<String> = agent
        .activity
        .as_ref()
        .map(|activity| {
            [&activity.doing, &activity.repo, &activity.branch]
                .into_iter()
                .filter_map(|part| part.as_deref().map(str::trim))
                .filter(|part| !part.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    if parts.is_empty() {
        agent.description.clone()
    } else {
        parts.join(" · ")
    }
}

/// What a Your machines row stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MachineKind {
    ThisComputer,
    Desktop,
    Cloud,
    /// Every cloud server, as one row.
    Servers,
}

/// A computer with agents on the relay, as Your machines lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceMachine {
    /// [`WorkspaceMachine::THIS_COMPUTER`] for this computer, else the
    /// machine's key.
    pub id: String,
    pub name: String,
    pub kind: MachineKind,
    /// Sessions on this computer; agents on the relay elsewhere.
    pub count: usize,
}

impl WorkspaceMachine {
    pub const THIS_COMPUTER: &'static str = "this";
    pub const CLOUD_SERVERS: &'static str = "cloud-servers";

    /// This computer first, with its session count, then every other
    /// machine in the roster by name with how many of its agents are on the
    /// relay. Spellings of one machine (`Ada-Mac-Mini`,
    /// `ada-mac-mini-desktop`) are one row under the most readable;
    /// `host_names` are this computer's own, and agents there count as this
    /// computer. Every cloud server (see [`server_address`]) is one Cloud
    /// servers row.
    pub fn list(
        computer_name: &str,
        host_names: &[String],
        local_sessions: usize,
        roster: &[RosterAgent],
    ) -> Vec<WorkspaceMachine> {
        let own: HashSet<String> = std::iter::once(computer_name)
            .chain(host_names.iter().map(String::as_str))
            .map(machine_key)
            .filter(|key| !key.is_empty())
            .collect();
        let mut machines: BTreeMap<String, (Vec<String>, MachineKind, usize)> = BTreeMap::new();
        for agent in roster
            .iter()
            .filter(|agent| agent.where_runs != RosterWhere::ThisComputer)
        {
            let name = machine_host_name(agent);
            let id = machine_key(&name);
            if own.contains(&id) {
                continue;
            }
            if server_address(&name).is_some() {
                let entry = machines
                    .entry(Self::CLOUD_SERVERS.into())
                    .or_insert_with(|| (vec![SIDEBAR_CLOUD_SERVERS.into()], MachineKind::Servers, 0));
                entry.2 += 1;
                continue;
            }
            let kind = if agent.where_runs == RosterWhere::Cloud || name == "Cloud" {
                MachineKind::Cloud
            } else {
                MachineKind::Desktop
            };
            let entry = machines.entry(id).or_insert_with(|| (Vec::new(), kind, 0));
            entry.0.push(name);
            entry.2 += 1;
        }
        let mut others: Vec<WorkspaceMachine> = machines
            .into_iter()
            .map(|(id, (names, kind, count))| WorkspaceMachine {
                id,
                name: readable_machine_name(&names),
                kind,
                count,
            })
            .collect();
        others.sort_by_key(|machine| machine.name.to_lowercase());
        let name = computer_name.trim();
        let this = WorkspaceMachine {
            id: Self::THIS_COMPUTER.into(),
            name: if name.is_empty() {
                SIDEBAR_THIS_COMPUTER.into()
            } else {
                name.into()
            },
            kind: MachineKind::ThisComputer,
            count: local_sessions,
        };
        std::iter::once(this).chain(others).collect()
    }

    /// The roster agents this row stands for, working first, then by name;
    /// under Cloud servers, server by server.
    pub fn agents<'a>(&self, roster: &'a [RosterAgent]) -> Vec<&'a RosterAgent> {
        self.agent_groups(roster)
            .into_iter()
            .flat_map(|(_, agents)| agents)
            .collect()
    }

    /// The roster agents this row stands for, in groups: one untitled
    /// group, or under Cloud servers one group per server titled
    /// `Server <address>`, in address order.
    pub fn agent_groups<'a>(&self, roster: &'a [RosterAgent]) -> Vec<(Option<String>, Vec<&'a RosterAgent>)> {
        if self.kind == MachineKind::ThisComputer {
            return Vec::new();
        }
        let order = |left: &&RosterAgent, right: &&RosterAgent| {
            elsewhere_activity(left)
                .rank()
                .cmp(&elsewhere_activity(right).rank())
                .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
        };
        let elsewhere = roster
            .iter()
            .filter(|agent| agent.where_runs != RosterWhere::ThisComputer);
        if self.kind != MachineKind::Servers {
            let mut agents: Vec<&RosterAgent> = elsewhere
                .filter(|agent| machine_key(&machine_host_name(agent)) == self.id)
                .collect();
            agents.sort_by(order);
            return if agents.is_empty() { Vec::new() } else { vec![(None, agents)] };
        }
        let mut servers: BTreeMap<[u8; 4], (String, Vec<&RosterAgent>)> = BTreeMap::new();
        for agent in elsewhere {
            if let Some(address) = server_address(&machine_host_name(agent)) {
                let mut octets = [0u8; 4];
                for (slot, part) in octets.iter_mut().zip(address.split('.')) {
                    *slot = part.parse().unwrap_or(0);
                }
                servers.entry(octets).or_insert_with(|| (address, Vec::new())).1.push(agent);
            }
        }
        servers
            .into_values()
            .map(|(address, mut agents)| {
                agents.sort_by(order);
                (Some(machine_server_text(&address)), agents)
            })
            .collect()
    }
}

/// One machine's key, whatever the spelling: lower case, letters and
/// digits only, without `.local`, `-desktop`, `-desktop-<number>` or a
/// trailing id.
pub fn machine_key(name: &str) -> String {
    let mut name = name.trim().to_lowercase();
    for suffix in [".local", ".lan"] {
        if let Some(stripped) = name.strip_suffix(suffix) {
            name = stripped.to_string();
        }
    }
    let name = without_id(&name);
    without_desktop(name)
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect()
}

/// The dotted address of a cloud server's host name: `192.0.2.4` for an AWS
/// private host name `ip-192-0-2-4`, also with a domain (`.ec2.internal`),
/// `-desktop` or a trailing id; None for anything else.
pub fn server_address(name: &str) -> Option<String> {
    let host = name.trim().to_lowercase();
    let host = host.split('.').next().unwrap_or_default();
    let host = without_desktop(without_id(host));
    let parts: Vec<&str> = host.split('-').collect();
    if parts.len() != 5 || parts[0] != "ip" {
        return None;
    }
    let octets = &parts[1..];
    octets
        .iter()
        .all(|part| {
            !part.is_empty()
                && part.len() <= 3
                && part.chars().all(|c| c.is_ascii_digit())
                && part.parse::<u16>().is_ok_and(|value| value <= 255)
        })
        .then(|| octets.join("."))
}

/// A name without a trailing `-<id>` of six or more digits.
fn without_id(name: &str) -> &str {
    match name.rsplit_once('-') {
        Some((head, id)) if id.chars().count() >= 6 && id.chars().all(|c| c.is_numeric()) => head,
        _ => name,
    }
}

/// A name without a trailing `-desktop` or `-desktop-<number>`
/// (`bobs-macbook-pro-desktop-8735`), as the desktop app names its own
/// computer.
fn without_desktop(name: &str) -> &str {
    let mut name = name;
    if let Some((head, number)) = name.rsplit_once('-') {
        if !number.is_empty()
            && number.chars().all(|c| c.is_numeric())
            && head.to_lowercase().ends_with("-desktop")
        {
            name = head;
        }
    }
    if name.to_lowercase().ends_with("-desktop") {
        name = &name[..name.len() - "-desktop".len()];
    }
    name
}

/// The spelling a row shows: the one with capitals (a computer's own name,
/// like `Ada-Mac-Mini`) with spaces for dashes, else the shortest, without
/// `-desktop` or `-desktop-<number>`.
fn readable_machine_name(names: &[String]) -> String {
    let trimmed: Vec<&str> = names.iter().map(|name| without_desktop(name)).collect();
    let capitals = |name: &str| name.chars().filter(|c| c.is_uppercase()).count();
    let cased = trimmed
        .iter()
        .filter(|name| capitals(name) > 0)
        .fold(None::<&str>, |best, name| match best {
            Some(best) if capitals(best) >= capitals(name) => Some(best),
            _ => Some(name),
        });
    if let Some(cased) = cased {
        return if cased.contains(' ') {
            cased.to_string()
        } else {
            cased.replace('-', " ")
        };
    }
    trimmed
        .iter()
        .min_by_key(|name| name.chars().count())
        .map(|name| name.to_string())
        .or_else(|| names.first().cloned())
        .unwrap_or_default()
}

/// The machine an agent elsewhere is listed under.
pub fn machine_host_name(agent: &RosterAgent) -> String {
    let host = agent.host.as_deref().unwrap_or_default().trim();
    if !host.is_empty() {
        return host.to_string();
    }
    if agent.where_runs == RosterWhere::Cloud {
        return "Cloud".into();
    }
    address_host(agent.address.as_deref()).unwrap_or_else(|| "Another computer".into())
}

/// The machine in an address `name@<machine>-<id>`: `ada-mac-mini` from
/// `ada@ada-mac-mini-229221621257396224`; Cloud for `cloud-<id>`.
pub fn address_host(address: Option<&str>) -> Option<String> {
    let (_, machine) = address?.rsplit_once('@')?;
    let machine = without_id(machine);
    if machine == "cloud" {
        return Some("Cloud".into());
    }
    (!machine.is_empty()).then(|| machine.to_string())
}

/// One of Skip's projects, as Home's Current work and the Topics list show
/// it: what it is, the agents on it, how many chats and how many need you.
#[derive(Clone, Debug, PartialEq)]
pub struct WorkTopic {
    pub id: String,
    pub name: String,
    pub summary: String,
    pub next: Option<String>,
    pub state: SkipWorkState,
    pub sessions: Vec<ProjectSession>,
    /// Each harness once, in the order its first chat lists it.
    pub sources: Vec<String>,
    pub needs_you: usize,
    pub updated_at: Option<DateTime<Utc>>,
}

impl WorkTopic {
    pub fn new(project: &Project) -> WorkTopic {
        let mut seen = HashSet::new();
        WorkTopic {
            id: project.id.clone(),
            name: project.name.clone(),
            summary: project.summary.clone(),
            next: project
                .next
                .clone()
                .filter(|next| !next.trim().is_empty()),
            state: project.state,
            sessions: project.sessions.clone(),
            sources: project
                .sessions
                .iter()
                .map(|session| session.source.clone())
                .filter(|source| !source.is_empty() && seen.insert(source.clone()))
                .collect(),
            needs_you: project
                .sessions
                .iter()
                .filter(|session| session.state == SkipWorkState::NeedsYou)
                .count(),
            updated_at: project.last_active_at.as_deref().and_then(topic_date),
        }
    }

    /// Skip's projects, the ones that need you first, then most recent.
    pub fn list(report: Option<&ProjectsReport>) -> Vec<WorkTopic> {
        let mut topics: Vec<WorkTopic> = report
            .map(|report| report.projects.iter().map(WorkTopic::new).collect())
            .unwrap_or_default();
        // A stable sort keeps Skip's order among equals.
        topics.sort_by(|left, right| {
            (right.needs_you > 0)
                .cmp(&(left.needs_you > 0))
                .then_with(|| match (left.updated_at, right.updated_at) {
                    (Some(l), Some(r)) => r.cmp(&l),
                    (Some(_), None) => std::cmp::Ordering::Less,
                    (None, Some(_)) => std::cmp::Ordering::Greater,
                    (None, None) => std::cmp::Ordering::Equal,
                })
        });
        topics
    }

    pub fn chats(&self) -> usize {
        self.sessions.len()
    }

    /// `1 chat`, `7 chats`.
    pub fn chats_text(&self) -> String {
        match self.chats() {
            1 => "1 chat".into(),
            chats => format!("{chats} chats"),
        }
    }
}

/// `now`, `5m`, `3h`, `2d`, `4w`; empty without a date.
pub fn topic_age(date: Option<DateTime<Utc>>, now: DateTime<Utc>) -> String {
    let Some(date) = date else {
        return String::new();
    };
    let seconds = (now - date).num_seconds().max(0);
    match seconds {
        s if s < 60 => "now".into(),
        s if s < 3_600 => format!("{}m", s / 60),
        s if s < 86_400 => format!("{}h", s / 3_600),
        s if s < 7 * 86_400 => format!("{}d", s / 86_400),
        s => format!("{}w", s / (7 * 86_400)),
    }
}

/// An ISO-8601 time, with or without fractional seconds.
pub fn topic_date(text: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(text)
        .ok()
        .map(|date| date.with_timezone(&Utc))
}

fn work_state_name(state: SkipWorkState) -> &'static str {
    match state {
        SkipWorkState::NeedsYou => "needs_you",
        SkipWorkState::Ready => "ready",
        SkipWorkState::Working => "working",
        SkipWorkState::Idle => "idle",
        SkipWorkState::Done => "done",
    }
}

pub const HOME_PAGE_KEY: &str = "home";

/// What a stable build's Home tells Skip it is showing: the projects, then this computer's
/// sessions and the agents elsewhere, so a question about either has
/// something to read. The basis leaves out the counts that move with the
/// roster, so they alone never ask for a new summary.
pub fn home_page(
    topics: &[WorkTopic],
    machines: &[WorkspaceMachine],
    live_on_relay: usize,
) -> SkipPageSnapshot {
    let mut lines = vec!["Home: the person's current work across their agents.".to_string()];
    if topics.is_empty() {
        lines.push("No projects reported yet.".into());
    } else {
        lines.push(format!("Projects: {}.", topics.len()));
        for topic in topics.iter().take(20) {
            let mut line = format!(
                "- {} ({}, {}",
                topic.name,
                work_state_name(topic.state),
                topic.chats_text()
            );
            if topic.needs_you > 0 {
                line.push_str(&format!(", {} need you", topic.needs_you));
            }
            line.push_str(&format!("): {}", topic.summary));
            if let Some(next) = &topic.next {
                line.push_str(&format!(" Next: {next}"));
            }
            lines.push(line);
        }
    }
    let basis = lines.join("\n");
    lines.push("Machines:".into());
    for machine in machines {
        let what = if machine.kind == MachineKind::ThisComputer {
            "sessions on this computer"
        } else {
            "agents on the relay"
        };
        lines.push(format!("- {}: {} {what}", machine.name, machine.count));
    }
    lines.push(format!("Live agents on the relay: {live_on_relay}."));
    SkipPageSnapshot {
        key: HOME_PAGE_KEY.into(),
        title: SIDEBAR_HOME.into(),
        text: lines.join("\n"),
        basis,
    }
}

#[cfg(test)]
mod tests;
