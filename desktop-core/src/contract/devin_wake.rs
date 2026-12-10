//! Local Devin Desktop wake preference, independent of cloud credentials.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DevinWakeParams {
    pub enabled: bool,
}
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
pub struct DevinWakeState {
    pub available: bool,
    pub connected: bool,
    pub configured: bool,
    pub enabled: bool,
    pub detail: String,
}
