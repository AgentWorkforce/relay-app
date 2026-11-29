//! The Skip panel: the signed-in person's General conversation with Skip,
//! through the hosted relay tools (`crate::skip_panel`).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Whether this person may see their Skip conversation here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(extend("x-fallback" = "pending"))]
pub enum SkipAccess {
    /// The panel is turned off (`AGENT_RELAY_SKIP_CHAT`, or the setting).
    Off,
    /// Nobody is signed in to a workspace.
    SignedOut,
    /// No read of the conversation has succeeded yet for this person.
    Pending,
    /// A read succeeded for this person and workspace.
    Granted,
    /// Agent Relay refused this person's read: nothing is shown.
    Refused,
    /// This site has no hosted relay tools.
    Unavailable,
}

/// Where one of the person's messages is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(extend("x-fallback" = "accepted"))]
pub enum SkipStatus {
    /// Agent Relay took it; no receipt yet.
    Accepted,
    Delivered,
    Read,
    Replied,
    Failed,
}

/// A message in the conversation, oldest first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SkipMessage {
    pub message_id: String,
    /// The person sent it.
    pub mine: bool,
    pub sender: String,
    pub text: String,
    /// RFC 3339.
    pub created_at: String,
    pub thread_id: Option<String>,
    /// The person's own messages only.
    pub status: Option<SkipStatus>,
}

/// Where a message the person wrote is before Agent Relay has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(extend("x-fallback" = "failed"))]
pub enum SkipOutgoingState {
    /// Being sent now.
    Sending,
    /// The last try had no clear answer; it is tried again with the same key.
    Retrying,
    /// Agent Relay refused it; it waits for Retry or Discard.
    Failed,
}

/// A message not yet in the conversation. Every try carries the same
/// idempotency key, so it is never sent twice.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SkipOutgoing {
    pub client_id: String,
    pub text: String,
    pub created_ms: i64,
    pub state: SkipOutgoingState,
    pub error: Option<String>,
}

/// Everything the panel shows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SkipPanelState {
    /// The panel is on for this computer.
    pub enabled: bool,
    /// The environment decides, so the setting cannot change it.
    pub enabled_by_environment: bool,
    pub access: SkipAccess,
    /// Why the last refresh or send fell short, in words for the person.
    pub notice: Option<String>,
    /// Empty unless `access` is `granted`.
    pub messages: Vec<SkipMessage>,
    /// Older messages exist before the first one shown.
    pub has_earlier: bool,
    pub outbox: Vec<SkipOutgoing>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
pub struct SkipSendParams {
    /// 1–12,000 characters.
    pub text: String,
    /// The caller's id for this message, 8–64 of `A-Z a-z 0-9 _ -`; a send
    /// repeated with the same id is the same message.
    pub client_id: String,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
pub struct SkipOutgoingParams {
    pub client_id: String,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
pub struct SkipEnabledParams {
    pub enabled: bool,
}
