//! Keep the one explicit contract-negotiation signal. Generic Cloud errors
//! intentionally discard 5xx bodies; no other error body is preserved here.
use agent_relay_node::relay::cloud_session::CloudError;
use agent_relay_node::relay::workspace::Secret;
use agent_relay_node::relay::{cloud_http, cloud_session};
use serde_json::Value;

pub(crate) const UNSUPPORTED_CONTRACT: &str = "param_contract";

pub(crate) fn v2_path(path: &str) -> bool {
    let Some((route, query)) = path.split_once('?') else {
        return false;
    };
    route.starts_with("/workspaces/")
        && route.ends_with("/session-intel/work-groups")
        && url::form_urlencoded::parse(query.as_bytes())
            .any(|(key, value)| key == "contract" && value == "2")
}

fn unsupported(status: u16, body: &Value) -> bool {
    status == 501
        && body["error"]["code"] == "unsupported_by_backend"
        && body["error"]["reason"] == UNSUPPORTED_CONTRACT
}

pub(crate) async fn api(site: &str, bearer: &Secret, path: &str) -> Result<Value, CloudError> {
    let answer = cloud_http::send(
        "GET",
        format!("{}{path}", cloud_session::api_base(site)),
        Some(bearer.expose().to_string()),
        None,
        cloud_session::REQUEST_TIMEOUT,
    )
    .await
    .map_err(|_| CloudError::Unreachable)?;
    if answer.ok() {
        return Ok(answer.body);
    }
    if unsupported(answer.status, &answer.body) {
        return Err(CloudError::Status {
            status: 501,
            message: Some(UNSUPPORTED_CONTRACT.into()),
            code: None,
        });
    }
    Err(cloud_session::status_error(&answer))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn only_the_exact_nested_unsupported_signal_is_preserved() {
        let fixture: Value = serde_json::from_str(include_str!(
            "../../../shared/work-groups/v2-b-old-server-fallback.json"
        ))
        .unwrap();
        assert!(unsupported(501, &fixture["response"]["body"]));
        for code in [200, 401, 403, 404, 500, 502] {
            assert!(!unsupported(code, &fixture["response"]["body"]));
        }
        for body in [
            json!({"reason":"param_contract"}),
            json!({"error":{"code":"unsupported_by_backend","message":"param_contract"}}),
            json!({"error":{"code":"unsupported_by_backend","reason":"work_group_viewer_scope_unavailable"}}),
        ] {
            assert!(!unsupported(501, &body));
        }
        assert!(v2_path(
            "/workspaces/example/session-intel/work-groups?contract=2&cursor=opaque"
        ));
        assert!(!v2_path(
            "/workspaces/example/session-intel/work-groups?cursor=opaque"
        ));
    }
}
