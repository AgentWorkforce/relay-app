//! Narrow, secret-bearing bridge request for the terminal Share client.
//! The core never persists a link token or echoes one in an error.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ShareAction {
    Create,
    List,
    Revoke,
    Claim,
    Received,
    Events,
}

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ShareRequest {
    pub action: ShareAction,
    pub session_id: Option<String>,
    pub source: Option<String>,
    pub expires_in_days: Option<u8>,
    pub share_id: Option<String>,
    pub token: Option<String>,
    pub cursor: Option<String>,
}
