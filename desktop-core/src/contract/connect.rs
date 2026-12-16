//! Account-bound creation of a Control Connect room for the terminal.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
pub struct CreateRequest {
    pub task: String,
    pub agent_name: String,
    pub expires_in_minutes: u32,
}
