use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
pub struct T3PairingStatus {
    pub state: String,
    pub server_url: Option<String>,
    pub full_access: bool,
    pub pending: bool,
    pub warning: Option<String>,
}

#[derive(Deserialize, Serialize, JsonSchema)]
pub struct T3ConnectParams {
    pub server_url: String,
}

#[derive(Deserialize, Serialize, JsonSchema)]
pub struct T3ConnectResult {
    pub authorization_url: String,
}

#[derive(Deserialize, Serialize, JsonSchema)]
pub struct T3FullAccessParams {
    pub enabled: bool,
}
