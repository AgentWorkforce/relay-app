//! One hosted MCP tool call as the signed-in person, for the Skip panel
//! (`crate::skip_panel`). The bearer is this desktop's own retained session,
//! confirmed against the pinned site, workspace and account exactly as
//! `account.mcp_headers` confirms it. No `X-Agent-Relay-Desktop` marker is
//! sent, so the hosted server never resolves the call to a chat identity:
//! it acts as the person. The token never leaves the core.

use super::*;
use crate::skip_panel::{Owner, ToolError};

impl Account {
    /// Whose Skip conversation this computer shows: the signed-in site,
    /// workspace and account, when all three are known.
    pub(crate) fn skip_owner(&self) -> Option<Owner> {
        if self.status().state != SignInState::SignedIn {
            return None;
        }
        let target = self.uploader.target()?;
        Some(Owner {
            site_url: target.site_url,
            workspace_id: target.workspace_id.filter(|id| !id.is_empty())?,
            account_id: target.account_id.filter(|id| !id.is_empty())?,
        })
    }

    /// Calls the hosted tool `name` with `arguments` as `owner`, renewing the
    /// session once if the hosted server refuses it. A sign-in that changed
    /// meanwhile is `OwnerChanged`, so no answer is kept for another person.
    pub(crate) async fn hosted_tool(
        &self,
        owner: &Owner,
        name: &str,
        arguments: Value,
    ) -> Result<Value, ToolError> {
        let check = self
            .pinned_context(&owner.site_url, &owner.workspace_id, &owner.account_id)
            .ok_or(ToolError::OwnerChanged)?;
        let now = agent_relay_node::relay::state::now_ms();
        let (token, _) = self
            .desktop_credential(&check, now, false)
            .await
            .map_err(credential_error)?;
        let site = check.target.site_url.clone();
        let answer = match call_tool(&site, &token, name, &arguments).await {
            Err(ToolError::Refused) => {
                self.renew_for_health(&site, &token)
                    .await
                    .map_err(credential_error)?;
                let now = agent_relay_node::relay::state::now_ms();
                let (renewed, _) = self
                    .desktop_credential(&check, now, false)
                    .await
                    .map_err(credential_error)?;
                call_tool(&site, &renewed, name, &arguments).await
            }
            answer => answer,
        };
        if !self.health_is_current(&check) {
            return Err(ToolError::OwnerChanged);
        }
        answer
    }
}

fn credential_error(error: CloudError) -> ToolError {
    match error {
        CloudError::Rejected | CloudError::SignedOut => ToolError::SignedOut,
        _ => ToolError::Unreachable,
    }
}

/// `tools/call` on `site`'s hosted MCP route with `token`.
async fn call_tool(
    site: &str,
    token: &Secret,
    name: &str,
    arguments: &Value,
) -> Result<Value, ToolError> {
    let url = format!("{}/mcp/shared-sessions", cloud_session::api_base(site));
    let body = json!({
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": name, "arguments": arguments},
    })
    .to_string();
    let token = token.clone();
    let raw = tokio::task::spawn_blocking(move || {
        agent_relay_node::relay::cloud_http::send_raw_blocking(
            "POST",
            &url,
            Some(token.expose()),
            &[
                ("Accept", "application/json, text/event-stream"),
                ("Content-Type", "application/json"),
                ("MCP-Protocol-Version", "2025-06-18"),
            ],
            Some(body.as_bytes()),
            cloud_session::REQUEST_TIMEOUT,
        )
    })
    .await
    .map_err(|_| ToolError::Unreachable)?
    .map_err(|_| ToolError::Unreachable)?;
    tool_answer(raw.status, &raw.body)
}

/// What a `tools/call` reply says: the tool's structured result, or why
/// there is none.
pub(crate) fn tool_answer(status: u16, body: &[u8]) -> Result<Value, ToolError> {
    match status {
        401 | 403 => return Err(ToolError::Refused),
        404 => return Err(ToolError::Absent),
        200..=299 => {}
        _ => return Err(ToolError::Unreachable),
    }
    let reply = json_or_event(body).ok_or(ToolError::Unreachable)?;
    if let Some(error) = reply.get("error").filter(|e| !e.is_null()) {
        let message = error["message"].as_str().unwrap_or("The tool call failed.");
        return Err(ToolError::Failed(message.to_string()));
    }
    let result = &reply["result"];
    let text = result["content"]
        .as_array()
        .and_then(|items| items.iter().find_map(|item| item["text"].as_str()));
    if result["isError"].as_bool() == Some(true) {
        let message = text.unwrap_or("The tool call failed.");
        // A refusal the tool words as forbidden is the same as a 403.
        if message.contains("\"status\":403") || message.to_ascii_lowercase().contains("forbidden")
        {
            return Err(ToolError::Refused);
        }
        return Err(ToolError::Failed(message.to_string()));
    }
    if result["structuredContent"].is_object() {
        return Ok(result["structuredContent"].clone());
    }
    text.and_then(|text| serde_json::from_str::<Value>(text).ok())
        .filter(Value::is_object)
        .ok_or(ToolError::Unreachable)
}

/// A JSON body, or the last `data:` event of a server-sent event stream.
fn json_or_event(body: &[u8]) -> Option<Value> {
    if let Ok(value) = serde_json::from_slice::<Value>(body) {
        return Some(value);
    }
    let text = std::str::from_utf8(body).ok()?;
    text.lines()
        .filter_map(|line| line.strip_prefix("data:"))
        .filter_map(|data| serde_json::from_str::<Value>(data.trim()).ok())
        .last()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_structured_result_is_the_answer() {
        let body = json!({"jsonrpc":"2.0","id":1,"result":{
            "content":[{"type":"text","text":"{}"}],
            "structuredContent":{"messages":[]}}});
        assert_eq!(
            tool_answer(200, body.to_string().as_bytes()).unwrap(),
            json!({"messages": []})
        );
    }

    #[test]
    fn text_content_is_read_when_there_is_no_structured_result() {
        let body = json!({"result":{"content":[{"type":"text","text":"{\"message_id\":\"7\"}"}]}});
        assert_eq!(
            tool_answer(200, body.to_string().as_bytes()).unwrap()["message_id"],
            "7"
        );
    }

    #[test]
    fn an_event_stream_reply_is_read_from_its_last_data_line() {
        let body = "event: message\ndata: {\"result\":{\"structuredContent\":{\"ok\":true}}}\n\n";
        assert_eq!(tool_answer(200, body.as_bytes()).unwrap(), json!({"ok": true}));
    }

    #[test]
    fn refusals_absence_and_failures_are_told_apart() {
        assert_eq!(tool_answer(403, b""), Err(ToolError::Refused));
        assert_eq!(tool_answer(401, b""), Err(ToolError::Refused));
        assert_eq!(tool_answer(404, b""), Err(ToolError::Absent));
        assert_eq!(tool_answer(502, b""), Err(ToolError::Unreachable));
        assert_eq!(tool_answer(200, b"not json"), Err(ToolError::Unreachable));
        let failed = json!({"result":{"isError":true,"content":[{"type":"text","text":"Unknown agent skip"}]}});
        assert_eq!(
            tool_answer(200, failed.to_string().as_bytes()),
            Err(ToolError::Failed("Unknown agent skip".into()))
        );
        let forbidden = json!({"result":{"isError":true,"content":[{"type":"text","text":"Forbidden: not a workspace member"}]}});
        assert_eq!(
            tool_answer(200, forbidden.to_string().as_bytes()),
            Err(ToolError::Refused)
        );
        let rpc = json!({"error":{"code":-32602,"message":"bad params"}});
        assert_eq!(
            tool_answer(200, rpc.to_string().as_bytes()),
            Err(ToolError::Failed("bad params".into()))
        );
    }
}
