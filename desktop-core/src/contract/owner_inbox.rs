//! The owner inbox: questions and approval requests the signed-in person's
//! own agents are waiting on ([`crate::owner_inbox`]).
//!
//! What an item says (the question, the actions, the note) is for the
//! owner's own app only; the core never logs it, uploads it or puts it in a
//! system notification.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// What an item asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, JsonSchema, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OwnerInboxKind {
    /// An agent's question, answered in words.
    Question,
    /// An agent's request to run exact actions, approved or denied.
    Approval,
}

/// How soon the owner is needed. Blocking and urgent items raise a system
/// notification once; normal items only count.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, JsonSchema, Serialize,
)]
#[serde(rename_all = "snake_case")]
pub enum OwnerInboxSeverity {
    Blocking,
    Urgent,
    Normal,
}

/// One of a question's ready answers, in the order the agent gave them.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, JsonSchema, Serialize)]
pub struct OwnerInboxChoice {
    /// What the answer sends: 1 to 64 ASCII letters, digits, `_` or `-`.
    pub id: String,
    pub label: String,
    /// More about the choice, shown under its label.
    pub description: Option<String>,
}

/// Where a question was asked, as the agent's harness reported it. Every
/// part is optional and only shown, never used to route anything.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, JsonSchema, Serialize)]
pub struct OwnerInboxSource {
    /// The harness that asked (`codex`, `claude`, …), as sent.
    pub harness: Option<String>,
    pub session_id: Option<String>,
    /// The tool the question came from (`AskUserQuestion`, …).
    pub tool: Option<String>,
    /// A short name for the folder the session works in.
    pub cwd_label: Option<String>,
}

/// One pending item.
#[derive(Clone, Debug, PartialEq, Deserialize, JsonSchema, Serialize)]
pub struct OwnerInboxItem {
    pub kind: OwnerInboxKind,
    /// `huq_…` for a question, `apq_…` for an approval request.
    pub request_id: String,
    pub severity: OwnerInboxSeverity,
    /// The agent that asked, as Agent Relay names it.
    pub requester_name: Option<String>,
    pub requester_agent_id: Option<String>,
    /// A question's text.
    pub question: Option<String>,
    /// A question's ready answers, in order; empty for a question answered
    /// in words only (and for every approval request).
    #[serde(default)]
    pub choices: Vec<OwnerInboxChoice>,
    /// The question offers choices this core could not read, so `choices` is
    /// empty and it cannot be answered from this app.
    #[serde(default)]
    pub choices_unreadable: bool,
    /// More than one of `choices` may be picked.
    #[serde(default)]
    pub multi_select: bool,
    /// An answer in words may be sent besides (or instead of) `choices`.
    #[serde(default)]
    pub allow_other: bool,
    /// Where the question was asked.
    pub source: Option<OwnerInboxSource>,
    /// An approval request's exact actions, as the site sent them.
    #[serde(default)]
    pub actions: Vec<serde_json::Value>,
    /// An approval request's note from the agent.
    pub note: Option<String>,
    /// Whether an approval is used up by one action.
    pub single_use: Option<bool>,
    /// RFC 3339, as the site sent it.
    pub created_at: String,
    /// When an approval request expires (RFC 3339).
    pub expires_at: Option<String>,
    /// A system notification was requested for this item.
    pub alerted: bool,
}

/// The inbox of the person signed in, in the active workspace: pending
/// items, most severe first, then oldest.
#[derive(Clone, Debug, PartialEq, Deserialize, JsonSchema, Serialize)]
pub struct OwnerInboxState {
    /// Someone is signed in.
    pub signed_in: bool,
    /// How many items are pending (all severities).
    pub count: u32,
    pub items: Vec<OwnerInboxItem>,
    /// The site holds more than these.
    pub truncated: bool,
    /// Changes whenever `items`, `count` or `withdrawn` change.
    pub revision: u64,
    /// `signed_out`, `loading`, `ready`, `offline` (the items shown may be
    /// stale), `sign_in_again` or `unavailable` (the site has no inbox for
    /// this sign-in).
    pub status: String,
    /// Whether blocking and urgent items get a system notification:
    /// `ready` (they are requested), `no_app` (no app reported lately that
    /// it can show one), `denied`, `unsupported`, `store_failed` (held until
    /// the record of notified items can be saved) or `failed`. Never a
    /// claim that the OS displayed a banner.
    pub notification_status: String,
    /// Request ids whose notification was requested and that are no longer
    /// pending, newest last, kept a few minutes: an app may remove a
    /// notification it still shows for them.
    pub withdrawn: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
pub struct OwnerInboxAnswerParams {
    /// The question's `huq_…` id.
    pub request_id: String,
    /// The answer in words: 1 to 4000 characters. Needed for a question
    /// without choices; with choices, only when it allows another answer.
    pub answer: Option<String>,
    /// The ids of the picked choices, from the listed item's `choices`:
    /// exactly one unless it is `multi_select`.
    #[serde(default)]
    pub choice_ids: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, JsonSchema, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OwnerInboxDecision {
    Approve,
    Deny,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
pub struct OwnerInboxDecideParams {
    /// The approval request's `apq_…` id.
    pub request_id: String,
    pub decision: OwnerInboxDecision,
}

/// An approval request decided from this app.
#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
pub struct OwnerInboxDecided {
    /// `approved` or `denied`, as the site reported it.
    pub status: String,
    /// The approval the agent now holds, when approved.
    pub approval_id: Option<String>,
    pub state: OwnerInboxState,
}
