//! Directory-group sharing as the signed-in person. Lists, grants and
//! removals use the workspace the session was uploaded to.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// `sessions.access_groups.list`'s parameters.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, JsonSchema, Serialize)]
pub struct SessionAccessGroupsParams {
    /// The uploaded session, as the roster names it. It is read in the
    /// workspace its upload was sent to (the attached history install's);
    /// while that is unknown, no groups are read.
    pub session_id: String,
}

/// `sessions.access_groups.remove`'s parameters.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, JsonSchema, Serialize)]
pub struct SessionAccessGroupRemoveParams {
    pub session_id: String,
    /// The group's id (a UUID) as a listed row named it.
    pub group_id: String,
}

/// `sessions.access_groups.add`'s parameters.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, JsonSchema, Serialize)]
pub struct SessionAccessGroupAddParams {
    pub session_id: String,
    /// The directory group's UUID, never its display name.
    pub group_id: String,
}

/// Current session groups, or available directory groups for the picker.
/// `sessions.access_groups.directory` uses the same session-scoped params
/// to resolve the upload workspace; it reads that workspace's directory.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, JsonSchema, Deserialize)]
pub struct SessionAccessGroupsAnswer {
    pub outcome: SessionAccessGroupsOutcome,
    /// The session's groups when the outcome is `ok`; else empty.
    pub groups: Vec<SessionAccessGroup>,
    /// A short line to show beside the groups: why a remove failed, that it
    /// was read again instead, or that the groups are being updated.
    pub message: Option<String>,
}

/// One group the session is shared with. Its number on the server (`gid`)
/// is never kept: it is neither shown nor sent back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, JsonSchema, Deserialize)]
pub struct SessionAccessGroup {
    pub group_id: String,
    /// Human-readable directory name; older servers may omit it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    /// `r`, `w` or `rw`, as the server sent it.
    pub perm: String,
    /// `active` or `tombstoned`, as the server sent it. A tombstoned group is
    /// still on the session's access list, so it is shown like any other.
    pub state: String,
}

/// Whether `groups` are the session's groups as the server has them now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, JsonSchema, Deserialize)]
#[serde(rename_all = "snake_case")]
#[schemars(extend("x-fallback" = "unavailable"))]
pub enum SessionAccessGroupsOutcome {
    /// `groups` are current: show one chip per group.
    Ok,
    /// Not found, not served, not configured, not allowed for this person
    /// (which does not mean the session is unshared), or not reachable: show
    /// no chips, and say nothing.
    Unavailable,
    /// A remove did not happen or could not be confirmed and the groups could
    /// not be read again, or the groups are being updated (a list or remove
    /// still `directory_stale` after one retry), or the picker's directory
    /// could not be read for an outage: keep the chips shown and show
    /// `message`.
    Failed,
}
