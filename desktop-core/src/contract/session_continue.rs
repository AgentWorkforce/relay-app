//! Continuing an uploaded session on this computer.

use crate::session_locations::SessionResumeCommand;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// `sessions.continue_here`'s parameters.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, JsonSchema, Serialize)]
pub struct SessionContinueParams {
    /// The uploaded session to continue.
    pub session_id: String,
    /// The tool that ran it: `claude` or `codex`.
    pub source: String,
    /// The project folder on this computer to continue in.
    pub directory: String,
}

/// The copy made on this computer, and the command that opens it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, JsonSchema, Deserialize)]
pub struct SessionContinued {
    /// The copy's own session id. The original keeps its id and is not
    /// written to, so the other computer can still use it.
    pub session_id: String,
    pub command: SessionResumeCommand,
    /// Messages, tool calls and results in the copy.
    pub restored: u32,
    /// Earlier ones left out: a compaction replaced them, or the session is
    /// longer than a model can take in.
    pub omitted: u32,
    /// Tool calls with no uploaded result. The copy says so in their place.
    pub unfinished_calls: u32,
}
