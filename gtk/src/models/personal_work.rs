//! The Desktop personal work view (T630): the work the signed-in person's
//! work groups show, read-only, with a chat only where one is verifiably
//! theirs. The Mac's `macos/Sources/RelayDesktopCore/PersonalWork.swift` is
//! the reference; both run `shared/personal-work/cases.json`, in the same
//! words.
//!
//! Work groups are `session-intel-work-groups/1` as pinned (`work_groups`).
//! That contract binds no group or member to a person, so the view is shown
//! only when the serving side attests person scope; otherwise the work stays
//! in Topics, the workspace view. A member's chat comes only from a separate
//! binding: a session on this computer, or one relay roster agent with the
//! member's provider and session id that is the signed-in person's
//! (`is_self` with an owner hash), read for the same person and workspace.
//! Anything less keeps the session, without a chat; work is never dropped
//! or attributed to anyone else.

use super::{WorkGroupNode, WorkGroupTopic};
use agent_relay_desktop_core::contract::work_groups::WorkGroupsAnswer;
use agent_relay_node::relay::people::RosterAgent;

pub const PERSONAL_WORK_TITLE: &str = "Your work";
/// The view without an attested person scope.
pub const PERSONAL_WORK_UNAVAILABLE_SCOPE: &str =
    "Agent Relay can't confirm which work is yours yet. Topics in Sessions shows your workspace's work.";
/// The view when the work groups could not be read.
pub const PERSONAL_WORK_UNAVAILABLE_READ: &str = "Your work can't be read right now.";
/// A member bound to no chat this person can open.
pub const PERSONAL_WORK_NOT_ON_THIS_COMPUTER: &str = "That chat isn't on this computer.";
/// A member whose chat could not be verified as this person's.
pub const PERSONAL_WORK_UNCONFIRMED: &str =
    "Can't confirm this chat is yours, so it isn't opened here.";

/// Who the serving side attests a work-groups answer is scoped to. The core
/// reports none today, so the view is unavailable until it does.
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
    /// The local session row's id.
    pub row: String,
}

/// Why a session in the view has no chat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PersonalWorkNoChat {
    /// Nothing binds it to a chat here.
    NotOnThisComputer,
    /// A chat matched but is not verifiably this person's, or not uniquely.
    Unconfirmed,
}

/// What opening a session in the view does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PersonalWorkChat {
    /// Opens the local session row in the reader.
    Local { row: String },
    /// Opens a relay conversation with this agent over the existing transport.
    Relay { address: String },
    /// Shows the session without a chat.
    None(PersonalWorkNoChat),
}

/// One session under a topic, in outline order.
#[derive(Debug, Clone, PartialEq)]
pub struct PersonalWorkSession {
    pub depth: usize,
    pub node: WorkGroupNode,
    pub chat: PersonalWorkChat,
}

/// One work group with every member it lists.
#[derive(Debug, Clone, PartialEq)]
pub struct PersonalWorkTopic {
    pub topic: WorkGroupTopic,
    pub sessions: Vec<PersonalWorkSession>,
}

/// What the view shows.
#[derive(Debug, Clone, PartialEq)]
pub enum PersonalWorkView {
    /// Nothing read for this person and workspace yet.
    Reading,
    /// Read, but not attested as this person's work.
    UnavailableScope,
    /// Unavailable, refused or inconsistent: nothing wider is shown.
    UnavailableRead,
    Ok(Vec<PersonalWorkTopic>),
}

/// What the view is given: the work groups read for `work_groups_identity`
/// with the attested `scope`, this computer's sessions, and the roster read
/// for `roster_identity`, all judged for `identity`
/// (`site|account|workspace`).
pub struct PersonalWorkInputs<'a> {
    pub answer: Option<&'a WorkGroupsAnswer>,
    pub scope: Option<WorkGroupsScope>,
    pub workspace: &'a str,
    pub identity: &'a str,
    pub work_groups_identity: &'a str,
    pub local: &'a [PersonalWorkLocalSession],
    pub roster: &'a [RosterAgent],
    pub roster_identity: &'a str,
}

/// The view for the inputs' identity.
pub fn personal_work_view(_inputs: &PersonalWorkInputs<'_>) -> PersonalWorkView {
    // Checkpoint 1: the interface only; the cases in
    // shared/personal-work/cases.json define the behaviour.
    PersonalWorkView::Reading
}

#[cfg(test)]
mod tests;
