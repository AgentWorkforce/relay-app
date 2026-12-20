//! The person's uploaded sessions that this computer does not have.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// `sessions.elsewhere`'s parameters.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, JsonSchema, Serialize)]
pub struct SessionsElsewhereParams {
    /// The previous page's `next_cursor`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
}

/// One session `sessions.continue_here` can bring to this computer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, JsonSchema, Deserialize)]
pub struct SessionElsewhere {
    pub session_id: String,
    /// The tool that ran it: `claude` or `codex`.
    pub source: String,
    /// Absent when none is recorded yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The project as it was uploaded; not a folder on this computer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_active_ms: Option<i64>,
}

/// A page of them, most recently active first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, JsonSchema, Deserialize)]
pub struct SessionsElsewherePage {
    pub sessions: Vec<SessionElsewhere>,
    /// Absent on the last page. A page with no sessions can still have one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<String>,
}
