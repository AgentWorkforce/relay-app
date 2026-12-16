//! Creates a Control room with the retained personal Desktop credential.
//! The room bearer is returned only to the terminal caller for private storage.

use super::*;
use crate::connect_http;
use crate::contract::connect::{ClaimRequest, CreateRequest};

fn error(code: &str) -> Value {
    json!({"ok":false,"code":code})
}

impl Account {
    pub async fn connect_capabilities(&self) -> Result<Value, RpcError> {
        let Some(account) = CloudAccess::account(self) else {
            return Ok(error("sign_in_required"));
        };
        let Some(session) = self.session_for(&account.site_url, FRESH_MARGIN).await else {
            return Ok(error("sign_in_required"));
        };
        let url = format!(
            "{}/cloud/api/v1/capabilities",
            account.site_url.trim_end_matches('/')
        );
        let send = |token: &Secret| {
            connect_http::send(
                "GET",
                url.clone(),
                Some(token.expose().to_owned()),
                None,
                Duration::from_secs(5),
                connect_http::MAX_ROOM,
            )
        };
        let first = send(&session.access_token).await;
        let answer = match first {
            Ok(first) if first.status == 401 => {
                match self.renew(&account.site_url, &session.access_token).await {
                    Ok(fresh) => send(&fresh.access_token).await,
                    Err(_) => return Ok(error("sign_in_required")),
                }
            }
            other => other,
        };
        Ok(match answer {
            Ok(answer) if answer.ok() && answer.inner()["capabilities"]["connect"].is_boolean() => {
                json!({"ok":true,"control":true,"enabled":answer.inner()["capabilities"]["connect"]})
            }
            Ok(answer) if answer.ok() => json!({"ok":true,"control":false}),
            Ok(answer) if answer.status == 404 => json!({"ok":true,"control":false}),
            Ok(answer) if answer.status == 401 => error("sign_in_required"),
            _ => error("connect_unavailable"),
        })
    }
    pub async fn connect_create(&self, request: CreateRequest) -> Result<Value, RpcError> {
        let Some(account) = CloudAccess::account(self) else {
            return Ok(error("sign_in_required"));
        };
        if account.site_url != request.expected_site_url
            || account.workspace_id != request.expected_workspace_id
        {
            return Ok(error("account_changed"));
        }
        if self.status().state != SignInState::SignedIn || self.status().needs_sign_in {
            return Ok(error("sign_in_required"));
        }
        if request.task.trim().is_empty()
            || request.task.len() > 16_000
            || !(1..=10080).contains(&request.expires_in_minutes)
            || !(32..=256).contains(&request.idempotency_key.len())
            || !request
                .idempotency_key
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            || request.agent_name.len() < 2
            || request.agent_name.len() > 48
            || !request
                .agent_name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            || !request
                .agent_name
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_alphanumeric)
            || !request
                .agent_name
                .as_bytes()
                .last()
                .is_some_and(u8::is_ascii_alphanumeric)
        {
            return Ok(error("invalid_request"));
        }
        let Some(session) = self.session_for(&account.site_url, FRESH_MARGIN).await else {
            return Ok(error("sign_in_required"));
        };
        let url = format!("{}/cloud/connect", account.site_url.trim_end_matches('/'));
        let body = json!({"task":request.task,"agent_name":request.agent_name,
            "expires_in_minutes":request.expires_in_minutes,"idempotency_key":request.idempotency_key});
        let send = |token: &Secret, body: Value| {
            connect_http::send(
                "POST",
                url.clone(),
                Some(token.expose().to_owned()),
                Some(body),
                Duration::from_secs(30),
                connect_http::MAX_ROOM,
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
            Ok(reply) if reply.status == 404 => error("connect_off"),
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
                    "connect_create_conflict" => "create_key_conflict",
                    "connect_rate_limited" => "rate_limited",
                    "connect_ended" | "connect_expired" => "connect_gone",
                    "not_found" => "connect_unavailable",
                    _ => "connect_unavailable",
                })
            }
            Err(_) => error("connect_unavailable"),
        })
    }

    pub async fn connect_claim(&self, request: ClaimRequest) -> Result<Value, RpcError> {
        if request.connect_id.len() != 36
            || !request.connect_id.bytes().enumerate().all(|(i, b)| {
                if [8, 13, 18, 23].contains(&i) {
                    b == b'-'
                } else {
                    b.is_ascii_hexdigit()
                }
            })
            || request.claim_secret.is_empty()
            || request.claim_secret.len() > 128
        {
            return Ok(error("invalid_request"));
        }
        let Some(account) = CloudAccess::account(self) else {
            return Ok(error("sign_in_required"));
        };
        if account.site_url != request.expected_site_url
            || account.workspace_id != request.expected_workspace_id
        {
            return Ok(error("account_changed"));
        }
        if self.status().state != SignInState::SignedIn || self.status().needs_sign_in {
            return Ok(error("sign_in_required"));
        }
        let Some(session) = self.session_for(&account.site_url, FRESH_MARGIN).await else {
            return Ok(error("sign_in_required"));
        };
        let url = format!(
            "{}/cloud/api/v1/connect/saved/{}/claim",
            account.site_url.trim_end_matches('/'),
            request.connect_id
        );
        let body = json!({"claimSecret":request.claim_secret});
        let send = |token: &Secret, body: Value| {
            connect_http::send(
                "POST",
                url.clone(),
                Some(token.expose().to_owned()),
                Some(body),
                Duration::from_secs(30),
                connect_http::MAX_ROOM,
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
            Ok(reply) if reply.status == 401 => error("sign_in_required"),
            Ok(reply) if reply.status == 403 || reply.status == 404 => error("claim_refused"),
            _ => error("connect_unavailable"),
        })
    }
}
