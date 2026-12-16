//! Account-bound creation of a Control Connect room for the terminal.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Clone, Deserialize, Serialize, JsonSchema)]
pub struct CreateRequest {
    pub task: String,
    pub agent_name: String,
    pub expires_in_minutes: u32,
    pub idempotency_key: String,
}

#[derive(Clone, Deserialize, Serialize, JsonSchema)]
pub struct ClaimRequest {
    pub connect_id: String,
    pub claim_secret: String,
}
