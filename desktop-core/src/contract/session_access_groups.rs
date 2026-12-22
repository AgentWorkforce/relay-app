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

/// `sessions.audience`'s parameters: who may read one uploaded session, in
/// the workspace its upload was sent to.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, JsonSchema, Serialize)]
pub struct SessionAudienceParams {
    pub session_id: String,
}

/// One change the session's owner makes to who may read it. Each is planned
/// against a fresh read of the session's access.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SessionAudienceAction {
    /// Only the owner and the owner's own agents read it: every group and
    /// person is removed.
    MakePrivate,
    /// Every internal member of the workspace reads it; offered only with
    /// the workspace's team sync on.
    ShareWorkspace,
    /// One current member, by `email`, reads it.
    AddPerson,
    /// One person (`user_id`, as `people` named them) no longer reads it.
    RemovePerson,
}

/// `sessions.audience.change`'s parameters.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, JsonSchema, Serialize)]
pub struct SessionAudienceChange {
    pub session_id: String,
    pub action: SessionAudienceAction,
    /// `add_person`'s email.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    /// `remove_person`'s person.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_id: Option<String>,
}

/// `sessions.audience` and `sessions.audience.change`'s answer. `audience`
/// is the session's access after the call; a failed change still carries
/// it when it could be read again.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct SessionAudienceAnswer {
    pub ok: bool,
    /// A stable code when `ok` is false: `not_owner`, `changed`,
    /// `unknown_member`, `not_configured`, `not_found`, `unavailable`,
    /// `outcome_unknown`, `refused`, `sign_in_required` or
    /// `invalid_request`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    /// The sentence to show for `code`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audience: Option<SessionAudience>,
}

/// Who may read a session, ready to draw. The directory groups on it are the
/// group chips' (`sessions.access_groups.*`); `summary` names them too.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct SessionAudience {
    /// The access card's version the view was read at.
    pub version: u64,
    /// No group, person or policy reader may read it.
    pub private: bool,
    /// One sentence: "Private: …" or "Shared with Design and Finn.".
    pub summary: String,
    /// The short label the session's row and header show: "Private",
    /// "Shared with Design", "Shared with Design +2" or "Shared by workspace
    /// policy".
    pub label: String,
    /// Whether the workspace's team sync is on; `None` when unknown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team_sync: Option<bool>,
    /// The people who may read it, in the card's order.
    pub people: Vec<AudiencePerson>,
    /// Readers the workspace's policy lets in beyond the named groups and
    /// people (a mode bit, or a group the directory does not name).
    pub policy_readers: bool,
    pub can_make_private: bool,
    pub can_share_workspace: bool,
    /// False while a former member holds more than a read: the people list
    /// can't be sent back without losing it.
    pub can_edit_people: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct AudiencePerson {
    pub user_id: String,
    /// Their name, else their email, else "Former member".
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    /// Still a member of the workspace.
    pub member: bool,
}

/// `sessions.audience.labels`'s parameters: the uploaded sessions a list
/// shows, at most 50.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, JsonSchema, Serialize)]
pub struct SessionAudienceLabelsParams {
    pub session_ids: Vec<String>,
}

/// One label per session whose access was read. A session that could not
/// be read for an outage is left out, so asking again later may label it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, JsonSchema, Serialize)]
pub struct SessionAudienceLabels {
    pub labels: Vec<SessionAudienceLabel>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, JsonSchema, Serialize)]
pub struct SessionAudienceLabel {
    pub session_id: String,
    /// `SessionAudience.label`; `None` when the person may not see who
    /// reads it (not theirs) or Cloud has no access list for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}
