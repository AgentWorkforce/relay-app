//! Creates a Control room with the retained personal Desktop credential.
//! The room bearer is returned only to the terminal caller for private storage.

use super::*;
use crate::contract::connect::CreateRequest;
use agent_relay_node::relay::cloud_http;

fn error(code: &str) -> Value {
    json!({"ok":false,"code":code})
}

impl Account {
    pub async fn connect_create(&self, request: CreateRequest) -> Result<Value, RpcError> {
        let Some(account) = CloudAccess::account(self) else {
            return Ok(error("sign_in_required"));
        };
        if self.status().state != SignInState::SignedIn || self.status().needs_sign_in {
            return Ok(error("sign_in_required"));
        }
        if request.task.trim().is_empty()
            || request.task.len() > 16_000
            || !(1..=10080).contains(&request.expires_in_minutes)
            || request.agent_name.len() < 2
            || request.agent_name.len() > 48
            || !request
                .agent_name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            return Ok(error("invalid_request"));
        }
        let Some(session) = self.session_for(&account.site_url, FRESH_MARGIN).await else {
            return Ok(error("sign_in_required"));
        };
        let url = format!("{}/cloud/connect", account.site_url.trim_end_matches('/'));
        let body = json!({"task":request.task,"agent_name":request.agent_name,
            "expires_in_minutes":request.expires_in_minutes});
        let send = |token: &Secret, body: Value| {
            cloud_http::send(
                "POST",
                url.clone(),
                Some(token.expose().to_owned()),
                Some(body),
                Duration::from_secs(30),
            )
        };
        let first = send(&session.access_token, body.clone()).await;
        let reply = match first {
            Ok(first) if first.status == 401 => {
                match self.renew(&account.site_url, &session.access_token).await {
                    Ok(fresh) => send(&fresh.access_token, body).await,
                    Err(_) => return Ok(error("sign_in_required")),
                }
            }
            other => other,
        };
        Ok(match reply {
            Ok(reply) if reply.ok() => json!({"ok":true,"data":reply.inner()}),
            Ok(reply) => {
                let code = reply.body["error"]["code"]
                    .as_str()
                    .or_else(|| reply.body["error"].as_str())
                    .unwrap_or(if reply.status == 401 {
                        "sign_in_required"
                    } else {
                        "connect_unavailable"
                    });
                error(match code {
                    "unauthorized" | "sign_in_required" => "sign_in_required",
                    "insufficient_scope" | "connect_forbidden" | "connect_unauthorized" => {
                        "access_refused"
                    }
                    "connect_invalid_request" => "invalid_request",
                    "not_found" => "connect_unavailable",
                    _ => "connect_unavailable",
                })
            }
            Err(_) => error("connect_unavailable"),
        })
    }
}
