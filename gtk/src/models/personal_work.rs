//! Home's **Your work** (T630): the signed-in person's work groups,
//! read-only, every session listed and a chat only where one is verifiably
//! theirs. The Mac's `macos/Sources/RelayDesktopCore/PersonalWork.swift` is
//! the reference; both run `shared/personal-work/cases.json`, in the same
//! words.
//!
//! Work groups are `session-intel-work-groups/1` as pinned (`work_groups`).
//! That contract binds no group or member to a person, so the view shows
//! work only when the serving side attests person scope; until then it says
//! so, and the work stays in Topics, the workspace view. A session opens
//! only when it is on this computer ([`PersonalWorkChats`]); every other
//! session stays listed without a chat. Work is never dropped or attributed
//! to anyone else.

use super::{WorkGroupNode, WorkGroupSessionRef, WorkGroupTopic};
use agent_relay_desktop_core::contract::work_groups::WorkGroupsAnswer;
use agent_relay_node::relay::people::RosterAgent;
use std::collections::HashMap;

pub const PERSONAL_WORK_TITLE: &str = "Your work";
/// Attested, not read yet.
pub const PERSONAL_WORK_READING: &str = "Reading your work…";
/// Attested and read, with no work groups.
pub const PERSONAL_WORK_EMPTY: &str = "No work of yours yet.";
/// The view without an attested person scope.
pub const PERSONAL_WORK_UNAVAILABLE_SCOPE: &str =
    "Agent Relay can't confirm which work is yours yet. Topics in Sessions shows your workspace's work.";
/// The view when the work groups could not be read.
pub const PERSONAL_WORK_UNAVAILABLE_READ: &str = "Your work can't be read right now.";
/// A session that is not on this computer, or not attested as the person's.
pub const PERSONAL_WORK_OWNER_NOT_ATTESTED: &str =
    "Agent Relay can't confirm this chat is yours, so it isn't opened here.";

/// Who the serving side attests a work-groups answer is scoped to. The core
/// attests none today (`work_groups.read` carries no scope), so the view is
/// unavailable until it does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkGroupsScope {
    Person,
    Workspace,
}

/// A session on this computer that the local reader can open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersonalWorkLocalSession {
    pub source: String,
    pub session_id: String,
    /// The local session row's key.
    pub row: String,
}

/// Why a session in the view has no chat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PersonalWorkNoChat {
    /// Not on this computer, and nothing attests the chat is the person's.
    OwnerNotAttested,
}

/// What opening a session in the view does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PersonalWorkChat {
    /// Opens the local session row in the reader.
    Local { row: String },
    /// Lists the session without a chat.
    None(PersonalWorkNoChat),
}

/// Which sessions open as the person's chats. Only sessions on this
/// computer do, matched by harness and id. The roster is taken but binds
/// nothing: a roster agent's `is_self` and `owner_hash` come from metadata
/// its registering client publishes, so they attest no ownership. An
/// attested binding belongs here, and has to change the shared cases'
/// `roster-self-is-not-attested` on purpose.
pub struct PersonalWorkChats {
    local: HashMap<WorkGroupSessionRef, String>,
}

impl PersonalWorkChats {
    pub fn new(local: &[PersonalWorkLocalSession], _roster: &[RosterAgent]) -> Self {
        let mut rows = HashMap::new();
        for session in local {
            let key = WorkGroupSessionRef {
                source: session.source.clone(),
                session_id: session.session_id.clone(),
            };
            rows.entry(key).or_insert_with(|| session.row.clone());
        }
        Self { local: rows }
    }

    pub fn chat(&self, session: &WorkGroupSessionRef) -> PersonalWorkChat {
        match self.local.get(session) {
            Some(row) => PersonalWorkChat::Local { row: row.clone() },
            None => PersonalWorkChat::None(PersonalWorkNoChat::OwnerNotAttested),
        }
    }
}

/// One session under a topic, in outline order.
#[derive(Debug, Clone, PartialEq)]
pub struct PersonalWorkSession {
    pub depth: usize,
    pub node: WorkGroupNode,
    pub chat: PersonalWorkChat,
}

/// One work group with every session it lists.
#[derive(Debug, Clone, PartialEq)]
pub struct PersonalWorkTopic {
    pub topic: WorkGroupTopic,
    pub sessions: Vec<PersonalWorkSession>,
}

/// What the view shows.
#[derive(Debug, Clone, PartialEq)]
pub enum PersonalWorkView {
    /// Attested, but nothing read for this person and workspace yet.
    Reading,
    /// Not attested as this person's work: nothing is shown.
    UnavailableScope,
    /// Unavailable, refused or inconsistent: nothing wider is shown.
    UnavailableRead,
    Ok(Vec<PersonalWorkTopic>),
}

/// What the view is read from: the work groups read for
/// `work_groups_identity` (`site|account|workspace`), `failed` when the
/// last read for it failed, judged for `identity` and its `workspace`.
pub struct PersonalWorkRead<'a> {
    pub scope: Option<WorkGroupsScope>,
    pub answer: Option<&'a WorkGroupsAnswer>,
    pub failed: bool,
    pub work_groups_identity: &'a str,
    pub identity: &'a str,
    pub workspace: &'a str,
}

/// The view for `read.identity`: nothing without an attested person scope;
/// nothing read for another identity; nothing when the last read failed;
/// nothing until an answer was read; nothing wider than one consistent
/// traversal for the workspace; else every group with every session, each
/// with the chat `chats` gives it.
pub fn personal_work_view(
    read: &PersonalWorkRead<'_>,
    chats: impl FnOnce() -> PersonalWorkChats,
) -> PersonalWorkView {
    if read.scope != Some(WorkGroupsScope::Person) {
        return PersonalWorkView::UnavailableScope;
    }
    if read.work_groups_identity != read.identity {
        return PersonalWorkView::Reading;
    }
    if read.failed {
        return PersonalWorkView::UnavailableRead;
    }
    let Some(answer) = read.answer else {
        return PersonalWorkView::Reading;
    };
    let Some(topics) = WorkGroupTopic::from_answer(answer, read.workspace) else {
        return PersonalWorkView::UnavailableRead;
    };
    let chats = chats();
    PersonalWorkView::Ok(
        topics
            .into_iter()
            .map(|topic| {
                let sessions = topic
                    .outline()
                    .into_iter()
                    .map(|(depth, node)| PersonalWorkSession {
                        depth,
                        node: node.clone(),
                        chat: chats.chat(&node.session),
                    })
                    .collect();
                PersonalWorkTopic { topic, sessions }
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests;
