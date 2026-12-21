//! The workspace's directory groups, managed as the signed-in person in
//! Settings › Account › Groups. Only workspace admins may change them;
//! everyone else sees them read-only.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// `directory_groups.create`'s parameters.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, JsonSchema, Serialize)]
pub struct DirectoryGroupCreateParams {
    /// Trimmed before it is sent; 1 to 80 characters.
    pub display_name: String,
}

/// `directory_groups.rename`'s parameters.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, JsonSchema, Serialize)]
pub struct DirectoryGroupRenameParams {
    /// The group's id (a UUID) as a listed row named it.
    pub group_id: String,
    /// Trimmed before it is sent; 1 to 80 characters.
    pub display_name: String,
}

/// `directory_groups.retire`'s and `directory_groups.members`' parameters.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, JsonSchema, Serialize)]
pub struct DirectoryGroupParams {
    /// The group's id (a UUID) as a listed row named it.
    pub group_id: String,
}

/// `directory_groups.members.add`'s and `.remove`'s parameters.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, JsonSchema, Serialize)]
pub struct DirectoryGroupMemberParams {
    pub group_id: String,
    /// The workspace member's user id, as a listed member or candidate named it.
    pub user_id: String,
}

/// The workspace's groups, or what happened to a change.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, JsonSchema, Deserialize)]
pub struct DirectoryGroupsAnswer {
    pub outcome: DirectoryGroupsOutcome,
    /// Whether this person may create, rename and retire groups and change
    /// their members. `false` shows the groups read-only.
    pub can_manage: bool,
    /// The groups as the server has them now, or `None` to keep the groups
    /// shown (they could not be read).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub groups: Option<Vec<DirectoryGroup>>,
    /// A short line to show above the groups, as is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// One active directory group. Control lists active groups only: a retired
/// group is no longer listed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, JsonSchema, Deserialize)]
pub struct DirectoryGroup {
    pub group_id: String,
    /// The group's name; older servers may omit it, and the id is shown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    /// How many people are in the group, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member_count: Option<u32>,
}

/// One group's members, and the workspace members who could be added.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, JsonSchema, Deserialize)]
pub struct DirectoryGroupMembersAnswer {
    pub outcome: DirectoryGroupsOutcome,
    pub can_manage: bool,
    /// The group's members now, or `None` when they could not be read (keep
    /// those shown) or may not be read by this person (`admin_only`: keep the
    /// group's count and show `message`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub members: Option<Vec<DirectoryGroupMember>>,
    /// Workspace members not in the group, sorted by name; empty when they
    /// could not be read or this person may not add anyone.
    pub candidates: Vec<DirectoryGroupMember>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// A person in, or available to, a group.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, JsonSchema, Deserialize)]
pub struct DirectoryGroupMember {
    pub user_id: String,
    /// The workspace member's name, else email; the user id when the
    /// person is not among the workspace's members.
    pub name: String,
}

/// How a directory-group answer should be shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, JsonSchema, Deserialize)]
#[serde(rename_all = "snake_case")]
#[schemars(extend("x-fallback" = "outage"))]
pub enum DirectoryGroupsOutcome {
    /// Current; a change, if any, was made.
    Ok,
    /// Refused as not an admin (401/403): show read-only, never as an error.
    AdminOnly,
    /// The groups changed elsewhere, are being updated, or the target is
    /// gone (404/409/stale): what is shown was read again; show `message`.
    Refreshed,
    /// Not reachable or failed: keep what is shown and show `message`.
    Outage,
    /// No workspace to ask (signed out, or no workspace attached).
    Unavailable,
}
