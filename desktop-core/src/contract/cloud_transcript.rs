//! An uploaded session's transcript read back from Agent Relay Cloud: how
//! the apps show the full conversation of one of your agents on another
//! computer, from the session it uploads.

use agent_relay_node::relay::contract::transcript::LocalTranscriptEntry;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// `sessions.cloud_transcript`'s parameters.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, JsonSchema, Serialize)]
pub struct CloudTranscriptParams {
    /// The uploaded session, as the roster names it.
    pub session_id: String,
    /// Continues from where an earlier page ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
    /// At most this many events, newest first; 200 when absent, 1000 at most.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

/// One page of an uploaded session, newest entries first, as the local
/// reader's entries.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema, Deserialize)]
pub struct CloudTranscriptPage {
    pub entries: Vec<LocalTranscriptEntry>,
    /// Where the next, older page starts; absent at the session's start.
    pub next_cursor: Option<String>,
}

/// A fact about an uploaded session that only an authoritative Cloud field
/// may state. Nothing else (a timestamp, an event id, a cursor, a summary's
/// time, the transcript's status) stands in for it: without that field it
/// is `Unknown`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fact<T> {
    Known(T),
    Unknown,
}

/// Which upload of a session a page is from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Generation {
    Current,
    Stale,
}

/// Whether the session's owner published it to the workspace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Visibility {
    Published,
    Hidden,
}

/// What Cloud answered when asked for a session's events, without any of
/// them: never its transcript, id, title, owner, project, repository,
/// branch or machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloudAnswer {
    /// Events for the session asked about.
    Events,
    /// No events.
    Empty,
    /// Cloud refused this desktop's workspace or sign-in.
    Refused,
    /// No trustworthy answer: an error, attestation unavailable, Cloud
    /// unreachable, or a page that is not the session's.
    Unavailable,
}

/// What the local Skip assistant may be told of one Cloud session. Built by
/// the core, never sent on the wire. Cloud sends no generation or
/// publication field today, so both are `Unknown` and the session's
/// transcript and details are withheld whatever Cloud answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CloudSessionContext {
    pub answer: CloudAnswer,
    pub generation: Fact<Generation>,
    pub visibility: Fact<Visibility>,
}

impl CloudSessionContext {
    /// `answer` with neither fact known.
    pub fn unknown(answer: CloudAnswer) -> CloudSessionContext {
        CloudSessionContext {
            answer,
            generation: Fact::Unknown,
            visibility: Fact::Unknown,
        }
    }
}
