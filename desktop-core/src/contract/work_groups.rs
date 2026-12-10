//! Topics' pipeline source: the session pipeline's work groups, read as the
//! signed-in person (`work_groups.read`).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// `work_groups.read`'s result: one whole traversal, or why there is none.
#[derive(Clone, Debug, PartialEq, Serialize, JsonSchema, Deserialize)]
pub struct WorkGroupsAnswer {
    /// Contract 2 only after this core opted in and the server served a
    /// complete v2 traversal. Absent from older cores and all v1 answers.
    /// Apps require this marker before displaying generated labels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub negotiated_contract: Option<u8>,
    pub outcome: WorkGroupsOutcome,
    /// Every page of the traversal, verbatim (contract
    /// `session-intel-work-groups/1` or explicitly negotiated `/2`), when
    /// the outcome is `ok`; else empty.
    /// The apps check the pages as one consistent answer before showing any.
    pub pages: Vec<Value>,
    /// The control plane's own words when the outcome is not `ok`.
    pub reason: Option<String>,
}

/// Whether work groups could be read for this person.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, JsonSchema, Deserialize)]
#[serde(rename_all = "snake_case")]
#[schemars(extend("x-fallback" = "unavailable"))]
pub enum WorkGroupsOutcome {
    Ok,
    /// Not served here: no route, switched off, no viewer grant, or the
    /// traversal could not be completed. Topics shows Skip's projects.
    Unavailable,
    /// Refused for this person or workspace. Topics shows Skip's projects;
    /// nothing wider is read.
    Denied,
}
