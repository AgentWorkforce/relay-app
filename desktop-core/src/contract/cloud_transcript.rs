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
    /// The session's stored source, only as Cloud reported it (the session
    /// list). When absent Cloud resolves it; never guess it from the harness,
    /// since a wrong source is not corrected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// Continues from where an earlier page ended: an earlier page's
    /// `next_cursor`, passed back exactly as given.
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

/// `sessions.cloud_transcript.follow`'s parameters.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, JsonSchema, Serialize)]
pub struct CloudTranscriptFollowParams {
    /// The uploaded session, as the roster names it.
    pub session_id: String,
    /// The session's stored source, only as Cloud reported it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// The `revision` already shown, to wait for a different one; absent
    /// answers with the transcript as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
}

/// The newest part of an uploaded session, kept current while it is followed.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema, Deserialize)]
pub struct CloudTranscriptUpdate {
    /// Passed back as `after` in the next call.
    pub revision: String,
    /// Whether Cloud is streaming the session, rather than it being read
    /// again every few seconds.
    pub live: bool,
    /// Replaces the page shown before it; absent when nothing changed.
    pub page: Option<CloudTranscriptPage>,
}
