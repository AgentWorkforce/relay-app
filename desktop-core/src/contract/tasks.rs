//! Account-scoped Tasks API bridge shared by all desktop clients.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
pub struct TasksRequestParams {
    pub operation: String,
    /// The workspace shown by the UI when the operation began.
    pub workspace_id: String,
    pub task_id: Option<String>,
    pub body: Option<serde_json::Value>,
    pub timezone: Option<String>,
}
