//! Account-bound creation of a Control Connect room for the terminal.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CapabilitiesRequest {}

#[derive(Clone, Deserialize, Serialize, JsonSchema)]
pub struct CreateRequest {
    pub expected_site_url: String,
    pub expected_workspace_id: String,
    pub task: String,
    pub agent_name: String,
    pub expires_in_minutes: u32,
    pub idempotency_key: String,
}

#[derive(Clone, Deserialize, Serialize, JsonSchema)]
pub struct ClaimRequest {
    pub expected_site_url: String,
    pub expected_workspace_id: String,
    pub connect_id: String,
    pub claim_secret: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn account_bound_calls_require_the_selected_site_and_workspace() {
        let create = json!({"task":"help","agent_name":"host","expires_in_minutes":60,"idempotency_key":"a".repeat(32)});
        assert!(serde_json::from_value::<CreateRequest>(create.clone()).is_err());
        let claim =
            json!({"connect_id":"00000000-0000-0000-0000-000000000001","claim_secret":"private"});
        assert!(serde_json::from_value::<ClaimRequest>(claim.clone()).is_err());
        for request in [create, claim] {
            let mut pinned = request;
            pinned["expected_site_url"] = json!("https://site.example");
            pinned["expected_workspace_id"] = json!("workspace");
            if pinned.get("task").is_some() {
                assert!(serde_json::from_value::<CreateRequest>(pinned).is_ok());
            } else {
                assert!(serde_json::from_value::<ClaimRequest>(pinned).is_ok());
            }
        }
    }

    #[test]
    fn capabilities_accepts_only_an_empty_object() {
        assert!(serde_json::from_value::<CapabilitiesRequest>(json!({})).is_ok());
        assert!(serde_json::from_value::<CapabilitiesRequest>(json!("not an object")).is_err());
        assert!(serde_json::from_value::<CapabilitiesRequest>(json!({"token":"x"})).is_err());
    }
}
