//! Narrow, secret-bearing bridge request for the terminal Share client.
//! The core never persists a link token or echoes one in an error.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ShareAction {
    Capabilities,
    Include,
    Create,
    List,
    Revoke,
    Claim,
    Received,
    Events,
}

#[derive(Clone, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ShareRequest {
    pub action: ShareAction,
    pub expected_site_url: String,
    pub expected_workspace_id: String,
    pub expected_user_id: String,
    pub session_id: Option<String>,
    pub source: Option<String>,
    pub expires_in_days: Option<u8>,
    pub share_id: Option<String>,
    pub token: Option<String>,
    pub cursor: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn share_calls_require_the_selected_site_and_workspace() {
        let mut request = json!({"action":"list"});
        assert!(serde_json::from_value::<ShareRequest>(request.clone()).is_err());
        request["expectedSiteUrl"] = json!("https://site.example");
        request["expectedWorkspaceId"] = json!("workspace");
        assert!(serde_json::from_value::<ShareRequest>(request.clone()).is_err());
        request["expectedUserId"] = json!("person");
        assert!(serde_json::from_value::<ShareRequest>(request).is_ok());
    }
}
