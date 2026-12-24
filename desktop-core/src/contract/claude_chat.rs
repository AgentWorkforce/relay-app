//! Person-selected destinations for ordinary Claude Chat inboxes.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
pub struct ClaudeInboxTarget {
    pub identity_id: String,
    pub agent_name: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
pub struct ClaudeInboxSession {
    pub session_id: String,
    pub title: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
pub struct ClaudeInboxBinding {
    pub id: String,
    pub identity_id: String,
    pub session_id: String,
    pub agent_name: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, JsonSchema)]
pub struct ClaudeInboxOptions {
    pub available: bool,
    pub message: Option<String>,
    pub targets: Vec<ClaudeInboxTarget>,
    pub sessions: Vec<ClaudeInboxSession>,
    pub bindings: Vec<ClaudeInboxBinding>,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ClaudeInboxBindParams {
    pub identity_id: String,
    pub session_id: String,
    pub confirmed: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ClaudeInboxUnlinkParams {
    pub binding_id: String,
}
