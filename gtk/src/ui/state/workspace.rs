//! What Home, Topics and Your machines hold for the signed-in person and
//! workspace: Skip's projects, the pipeline's work groups, the chosen
//! machine and the session opened from it.

use agent_relay_node::relay::people::RosterAgent;
use std::collections::{BTreeMap, BTreeSet, HashSet};

/// Skip's projects as Home and Topics read them, and what Your machines
/// shows.
#[derive(Clone, Debug, Default)]
pub struct WorkspaceData {
    /// `chat.projects` as last answered.
    pub projects: Option<agent_relay_desktop_core::contract::chat::ProjectsState>,
    pub projects_error: Option<String>,
    /// Whose projects these are: another person or workspace starts over.
    pub projects_identity: String,
    /// A rebuild was asked for once this identity, because there was none.
    pub projects_requested: bool,
    /// A read or a rebuild is on its way.
    pub projects_loading: bool,
    /// The machine page's machine, by `WorkspaceMachine::id`.
    pub machine: Option<String>,
    /// The session opened from the machine page.
    pub remote: Option<RemoteSession>,
    /// The topics opened to their chats, by project id.
    pub open_topics: HashSet<String>,
    /// Topics' chats found not to be on this computer, by `SOURCE:ID`.
    pub missing: HashSet<String>,
}

impl WorkspaceData {
    /// Skip's projects, the ones that need the person first.
    pub fn topics(&self) -> Vec<crate::models::WorkTopic> {
        crate::models::WorkTopic::list(
            self.projects
                .as_ref()
                .and_then(|state| state.report.as_ref()),
        )
    }

    /// The sessions Skip says need the person, by session id.
    pub fn needs_you(&self) -> HashSet<String> {
        use agent_relay_desktop_core::cloud_chat::SkipWorkState;
        self.projects
            .iter()
            .flat_map(|state| state.report.iter())
            .flat_map(|report| report.projects.iter())
            .flat_map(|project| project.sessions.iter())
            .filter(|session| session.state == SkipWorkState::NeedsYou)
            .map(|session| session.session_id.clone())
            .collect()
    }
}

/// The pipeline's work groups as Topics reads them
/// (`ui/work_group_topics.rs`).
#[derive(Clone, Debug, Default)]
pub struct WorkGroupTopicsData {
    /// `work_groups.read` as last answered, as topics; `None` while none
    /// were read. An unavailable or refused read is `None` and never widens
    /// to other data: Topics shows Skip's projects.
    pub topics: Option<Vec<crate::models::WorkGroupTopic>>,
    /// Whose work groups these are: another person or workspace drops them.
    pub identity: String,
    /// A read is on its way.
    pub reading: bool,
    /// The topics opened to their sessions, by group id.
    pub open: BTreeSet<String>,
    /// The session last found not to be on this computer, by group id, as
    /// `source/sessionId`.
    pub missing: BTreeMap<String, String>,
    /// `work_groups.read`'s last answer, whole, for Home's Your work.
    pub answer: Option<agent_relay_desktop_core::contract::work_groups::WorkGroupsAnswer>,
    /// The last read failed, or the core has no such method: Your work says
    /// it can't be read until a read succeeds.
    pub failed: bool,
    /// Your work's session last found no longer listed here, as
    /// `group id|source/sessionId`.
    pub personal_missing: Option<String>,
}

/// Another computer's agent's session, read from Agent Relay's history:
/// oldest to newest, older pages on request.
#[derive(Clone, Debug)]
pub struct RemoteSession {
    pub agent: RosterAgent,
    /// The site, person and workspace it was opened for; another one never
    /// shows it.
    pub identity: String,
    pub events: Vec<agent_relay_desktop_core::contract::chat::SessionEvent>,
    /// The next older page, when there is one.
    pub cursor: Option<String>,
    pub loading: bool,
    pub loaded: bool,
    pub error: Option<String>,
}

impl RemoteSession {
    pub fn new(agent: RosterAgent, identity: String) -> RemoteSession {
        RemoteSession {
            agent,
            identity,
            events: Vec::new(),
            cursor: None,
            loading: false,
            loaded: false,
            error: None,
        }
    }
}
