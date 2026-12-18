//! Share HTTP calls stay in the running core, beside its retained credential.
//! No Share token is written to disk or diagnostics.

use super::*;
use crate::contract::share::{ShareAction, ShareRequest};
use agent_relay_node::relay::{cloud_http, cloud_session};

fn result_error(code: &str) -> Value {
    json!({"ok":false,"code":code})
}

fn binding_matches(
    request: &ShareRequest,
    site: &str,
    workspace: Option<&str>,
    user: Option<&str>,
) -> bool {
    site == request.expected_site_url
        && workspace == Some(request.expected_workspace_id.as_str())
        && user == Some(request.expected_user_id.as_str())
}

async fn bearer_matches_user(
    site: &str,
    bearer: &Secret,
    expected_user_id: &str,
) -> Result<bool, ()> {
    cloud_session::whoami(site, bearer)
        .await
        .map(|identity| identity.user_id == expected_user_id)
        .map_err(|_| ())
}

async fn bearer_user_error(site: &str, bearer: &Secret, expected_user_id: &str) -> Option<Value> {
    match bearer_matches_user(site, bearer, expected_user_id).await {
        Ok(true) => None,
        Ok(false) => Some(result_error("account_changed")),
        Err(()) => Some(result_error("unavailable")),
    }
}

fn segment(value: &str) -> Option<&str> {
    (value.len() == 36 && value.bytes().all(|c| c.is_ascii_hexdigit() || c == b'-'))
        .then_some(value)
}

fn list_path(base: &str, cursor: Option<&str>) -> Option<String> {
    let mut path = format!("{base}?limit=100");
    if let Some(cursor) = cursor {
        if cursor.is_empty() || cursor.len() > 2048 {
            return None;
        }
        path.push_str("&cursor=");
        path.push_str(&url::form_urlencoded::byte_serialize(cursor.as_bytes()).collect::<String>());
    }
    Some(path)
}

fn valid_session_key(source: &str, session: &str) -> bool {
    !source.is_empty()
        && source.len() <= 64
        && source
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        && !session.is_empty()
        && session.len() <= 512
        && source.len() + 1 + session.len() <= 512
}

fn create_route(
    request: &ShareRequest,
    base: String,
) -> Option<(&'static str, String, Option<Value>)> {
    let session = request.session_id.as_deref()?.trim();
    let source = request.source.as_deref()?.trim();
    let days = request.expires_in_days.unwrap_or(7);
    if !valid_session_key(source, session) || !(1..=30).contains(&days) {
        return None;
    }
    Some((
        "POST",
        base,
        Some(json!({"sessionId":session,"source":source,"expiresInDays":days})),
    ))
}

fn route(request: &ShareRequest, workspace: &str) -> Option<(&'static str, String, Option<Value>)> {
    let base = format!("/workspaces/{workspace}/session-shares");
    match request.action {
        ShareAction::Capabilities => Some(("GET", "/capabilities".into(), None)),
        ShareAction::Include => None,
        ShareAction::Create => create_route(request, base),
        ShareAction::List => Some(("GET", list_path(&base, request.cursor.as_deref())?, None)),
        ShareAction::Revoke => Some((
            "DELETE",
            format!("{base}/{}", segment(request.share_id.as_deref()?)?),
            None,
        )),
        ShareAction::Claim => {
            let token = request.token.as_deref()?;
            if token.len() != 43
                || !token
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
            {
                return None;
            }
            Some((
                "POST",
                "/session-shares/claim".into(),
                Some(json!({"token":token})),
            ))
        }
        ShareAction::Received => Some((
            "GET",
            list_path("/session-shares/received", request.cursor.as_deref())?,
            None,
        )),
        ShareAction::Events => {
            let mut path = format!(
                "/session-shares/received/{}/events",
                segment(request.share_id.as_deref()?)?
            );
            if let Some(cursor) = request.cursor.as_deref() {
                if cursor.len() > 8192 {
                    return None;
                }
                path.push_str("?cursor=");
                path.push_str(
                    &url::form_urlencoded::byte_serialize(cursor.as_bytes()).collect::<String>(),
                );
            }
            Some(("GET", path, None))
        }
    }
}

fn map_answer(answer: cloud_http::Answer) -> Value {
    if answer.ok() {
        return json!({"ok":true,"data":answer.inner()});
    }
    let code = answer.body["error"]["code"]
        .as_str()
        .or_else(|| answer.body["error"].as_str())
        .unwrap_or(match answer.status {
            401 => "sign_in_required",
            403 => "access_refused",
            404 => "not_found",
            409 => "session_changing",
            410 => "share_gone",
            429 => "rate_limited",
            _ => "unavailable",
        });
    // Never reflect arbitrary server text, which might include a capability.
    let safe = match code {
        "unauthorized"
        | "sign_in_required"
        | "credential_refused"
        | "invalid_request"
        | "not_session_owner"
        | "not_found"
        | "share_expired"
        | "share_revoked"
        | "share_not_available"
        | "share_unsupported"
        | "rate_limited"
        | "session_shares_unavailable"
        | "unverifiable_origin"
        | "too_large"
        | "workspace_not_verified"
        | "session_changing"
        | "share_generation_changed"
        | "session_not_uploaded" => code,
        _ => "unavailable",
    };
    if safe == "share_generation_changed" || (answer.status == 409 && safe == "unavailable") {
        result_error("session_changing")
    } else {
        result_error(safe)
    }
}

async fn include_session(account: &Account, request: &ShareRequest) -> Value {
    let Some(source) = request.source.as_deref() else {
        return result_error("invalid_request");
    };
    let Some(session) = request.session_id.as_deref() else {
        return result_error("invalid_request");
    };
    if !valid_session_key(source, session) {
        return result_error("invalid_request");
    }
    let Some(install) = account.uploader.install() else {
        return result_error("unavailable");
    };
    if !binding_matches(
        request,
        &install.target.site_url,
        install.target.workspace_id.as_deref(),
        install.target.account_id.as_deref(),
    ) {
        return result_error("account_changed");
    }
    let key = format!("{source}:{session}");
    match account
        .uploader
        .sessions_change_for(&install.target, true, &[key])
        .await
    {
        Ok(data) => json!({"ok":true,"data":data}),
        Err(_) => result_error("unavailable"),
    }
}

impl Account {
    pub async fn share_call(&self, request: ShareRequest) -> Result<Value, RpcError> {
        let Some(account) = CloudAccess::account(self) else {
            return Ok(result_error("sign_in_required"));
        };
        if !binding_matches(
            &request,
            &account.site_url,
            Some(&account.workspace_id),
            account.user_id.as_deref(),
        ) {
            return Ok(result_error("account_changed"));
        }
        if self.status().state != SignInState::SignedIn || self.status().needs_sign_in {
            return Ok(result_error("sign_in_required"));
        }
        if matches!(&request.action, ShareAction::Include) {
            return Ok(include_session(self, &request).await);
        }
        let Some((method, path, body)) = route(&request, &account.workspace_id) else {
            return Ok(result_error("invalid_request"));
        };
        let Some(session) = self.session_for(&account.site_url, FRESH_MARGIN).await else {
            return Ok(result_error("sign_in_required"));
        };
        if let Some(error) = bearer_user_error(
            &account.site_url,
            &session.access_token,
            &request.expected_user_id,
        )
        .await
        {
            return Ok(error);
        }
        let binding_still_matches = || {
            CloudAccess::account(self).is_some_and(|current| {
                binding_matches(
                    &request,
                    &current.site_url,
                    Some(&current.workspace_id),
                    current.user_id.as_deref(),
                )
            }) && self.status().state == SignInState::SignedIn
                && !self.status().needs_sign_in
        };
        if !binding_still_matches() {
            return Ok(result_error("account_changed"));
        }
        let url = format!("{}{path}", cloud_session::api_base(&account.site_url));
        let send = |bearer: &Secret, body: Option<Value>| {
            cloud_http::send(
                method,
                url.clone(),
                Some(bearer.expose().to_owned()),
                body,
                Duration::from_secs(30),
            )
        };
        let first = send(&session.access_token, body.clone()).await;
        let answer = match first {
            Ok(first) if first.status == 401 => {
                match self.renew(&account.site_url, &session.access_token).await {
                    Ok(fresh) if binding_still_matches() => {
                        if let Some(error) = bearer_user_error(
                            &account.site_url,
                            &fresh.access_token,
                            &request.expected_user_id,
                        )
                        .await
                        {
                            return Ok(error);
                        }
                        if !binding_still_matches() {
                            return Ok(result_error("account_changed"));
                        }
                        send(&fresh.access_token, body).await
                    }
                    Ok(_) => return Ok(result_error("account_changed")),
                    Err(_) => return Ok(result_error("sign_in_required")),
                }
            }
            other => other,
        };
        Ok(match answer {
            Ok(value) => map_answer(value),
            Err(_) => result_error("unavailable"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    #[test]
    fn include_and_create_check_the_combined_session_key_limit() {
        let source = "codex";
        let maximum_id = "a".repeat(512 - source.len() - 1);
        assert!(valid_session_key(source, &maximum_id));
        assert!(!valid_session_key(source, &format!("{maximum_id}a")));

        let request = ShareRequest {
            action: ShareAction::Create,
            expected_site_url: "https://api.example".into(),
            expected_workspace_id: "workspace".into(),
            expected_user_id: "person".into(),
            session_id: Some(format!("{maximum_id}a")),
            source: Some(source.into()),
            expires_in_days: Some(7),
            share_id: None,
            token: None,
            cursor: None,
        };
        assert!(route(&request, "workspace").is_none());
    }

    #[tokio::test]
    async fn share_bearer_owner_must_match_the_pinned_user() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let site = format!("http://{}", listener.local_addr().unwrap());
        let worker = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            std::io::BufRead::read_line(&mut reader, &mut line).unwrap();
            assert!(line.starts_with("GET /cloud/api/v1/auth/whoami "));
            loop {
                line.clear();
                std::io::BufRead::read_line(&mut reader, &mut line).unwrap();
                if line == "\r\n" {
                    break;
                }
            }
            let body = r#"{"user":{"id":"user-b"}}"#;
            write!(stream, "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len()).unwrap();
        });
        let token = Secret::new("fixture-only");
        assert_eq!(
            bearer_matches_user(&site, &token, "user-a").await,
            Ok(false)
        );
        worker.join().unwrap();
    }

    #[test]
    fn capabilities_use_the_signed_in_sites_api_base() {
        let request = ShareRequest {
            action: ShareAction::Capabilities,
            expected_site_url: "https://api.example".into(),
            expected_workspace_id: "workspace".into(),
            expected_user_id: "person".into(),
            session_id: None,
            source: None,
            expires_in_days: None,
            share_id: None,
            token: None,
            cursor: None,
        };
        let (method, path, body) = route(&request, "workspace").unwrap();
        assert_eq!(method, "GET");
        assert_eq!(path, "/capabilities");
        assert!(body.is_none());
        assert_eq!(
            format!("{}{}", cloud_session::api_base("https://api.example"), path),
            "https://api.example/cloud/api/v1/capabilities"
        );
    }

    #[test]
    fn include_and_cloud_calls_reject_a_changed_site_workspace_or_user() {
        let request = ShareRequest {
            action: ShareAction::Include,
            expected_site_url: "https://api.example".into(),
            expected_workspace_id: "workspace".into(),
            expected_user_id: "person".into(),
            session_id: Some("session".into()),
            source: Some("codex".into()),
            expires_in_days: None,
            share_id: None,
            token: None,
            cursor: None,
        };
        assert!(binding_matches(
            &request,
            "https://api.example",
            Some("workspace"),
            Some("person")
        ));
        assert!(!binding_matches(
            &request,
            "https://other.example",
            Some("workspace"),
            Some("person")
        ));
        assert!(!binding_matches(
            &request,
            "https://api.example",
            Some("other-workspace"),
            Some("person")
        ));
        assert!(!binding_matches(
            &request,
            "https://api.example",
            Some("workspace"),
            Some("other-person")
        ));
        assert!(!binding_matches(
            &request,
            "https://api.example",
            Some("workspace"),
            None
        ));
        assert!(
            route(&request, "workspace").is_none(),
            "include cannot reach an HTTP route"
        );
    }

    #[test]
    fn lists_accept_a_bounded_opaque_next_cursor() {
        let cursor = "page+/=?";
        for action in [ShareAction::List, ShareAction::Received] {
            let mut request = ShareRequest {
                action,
                expected_site_url: "https://api.example".into(),
                expected_workspace_id: "workspace".into(),
                expected_user_id: "person".into(),
                session_id: None,
                source: None,
                expires_in_days: None,
                share_id: None,
                token: None,
                cursor: Some(cursor.into()),
            };
            let (method, path, body) = route(&request, "workspace").unwrap();
            assert_eq!(method, "GET");
            assert!(path.contains("?limit=100&cursor=page%2B%2F%3D%3F"));
            assert!(body.is_none());
            request.cursor = Some("x".repeat(2049));
            assert!(route(&request, "workspace").is_none());
        }
    }

    #[test]
    fn maps_permanent_refusals_without_echoing_server_text() {
        for code in ["unverifiable_origin", "too_large", "workspace_not_verified"] {
            assert_eq!(
                map_answer(cloud_http::Answer {
                    status: 422,
                    body: json!({"error":{"code":code,"message":"secret"}})
                }),
                result_error(code)
            );
        }
    }

    #[test]
    fn saved_transcript_refusal_is_permanent_and_does_not_echo_text() {
        let reply = map_answer(cloud_http::Answer {
            status: 422,
            body: json!({"error":{"code":"share_not_available","message":"private upstream text"}}),
        });
        assert_eq!(reply, result_error("share_not_available"));
    }

    #[test]
    fn unsupported_and_temporary_share_failures_remain_distinct() {
        for code in ["share_unsupported", "session_shares_unavailable"] {
            let reply = map_answer(cloud_http::Answer {
                status: 503,
                body: json!({"error":{"code":code,"message":"private upstream text"}}),
            });
            assert_eq!(reply, result_error(code));
        }
    }

    #[test]
    fn rate_limit_and_invalid_request_keep_stable_codes() {
        for (status, code) in [(429, "rate_limited"), (400, "invalid_request")] {
            let reply = map_answer(cloud_http::Answer {
                status,
                body: json!({"error":{"code":code}}),
            });
            assert_eq!(reply, result_error(code));
        }
    }

    #[test]
    fn claim_route_never_places_token_in_url() {
        let token = "a".repeat(43);
        let request = ShareRequest {
            action: ShareAction::Claim,
            expected_site_url: "https://api.example".into(),
            expected_workspace_id: "workspace".into(),
            expected_user_id: "person".into(),
            session_id: None,
            source: None,
            expires_in_days: None,
            share_id: None,
            token: Some(token.clone()),
            cursor: None,
        };
        let (_, path, body) = route(&request, "workspace").unwrap();
        assert!(!path.contains(&token));
        assert_eq!(body.unwrap()["token"], token);
    }

    #[test]
    fn event_route_accepts_the_contract_cursor_limit() {
        let mut request = ShareRequest {
            action: ShareAction::Events,
            expected_site_url: "https://api.example".into(),
            expected_workspace_id: "workspace".into(),
            expected_user_id: "person".into(),
            session_id: None,
            source: None,
            expires_in_days: None,
            share_id: Some("00000000-0000-0000-0000-000000000001".into()),
            token: None,
            cursor: Some("a".repeat(8192)),
        };
        assert!(route(&request, "workspace").is_some());
        request.cursor = Some("a".repeat(8193));
        assert!(route(&request, "workspace").is_none());
    }

    #[tokio::test]
    async fn local_contract_mock_answers_created_share_without_exposing_bearer() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let site = format!("http://{}", listener.local_addr().unwrap());
        let worker = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut bytes = Vec::new();
            let mut chunk = [0u8; 8192];
            loop {
                let len = stream.read(&mut chunk).unwrap();
                assert!(len > 0, "mock client closed before sending request");
                bytes.extend_from_slice(&chunk[..len]);
                let Some(header_end) = bytes.windows(4).position(|part| part == b"\r\n\r\n") else {
                    continue;
                };
                let headers = String::from_utf8_lossy(&bytes[..header_end]).to_ascii_lowercase();
                let length: usize = headers
                    .lines()
                    .find_map(|line| line.strip_prefix("content-length: "))
                    .unwrap_or("0")
                    .parse()
                    .unwrap();
                if bytes.len() >= header_end + 4 + length {
                    break;
                }
            }
            let request = String::from_utf8_lossy(&bytes);
            assert!(request
                .starts_with("POST /cloud/api/v1/workspaces/workspace/session-shares HTTP/1.1"));
            assert!(request
                .to_ascii_lowercase()
                .contains("authorization: bearer fixture-only"));
            let body = r#"{"share":{"id":"00000000-0000-0000-0000-000000000001","expiresAt":"2026-12-23T00:00:00Z"},"url":"http://127.0.0.1/cloud/shared/redacted"}"#;
            write!(stream, "HTTP/1.1 201 Created\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}", body.len(), body).unwrap();
        });
        let route = ShareRequest {
            action: ShareAction::Create,
            expected_site_url: site.clone(),
            expected_workspace_id: "workspace".into(),
            expected_user_id: "person".into(),
            session_id: Some("session".into()),
            source: Some("codex".into()),
            expires_in_days: Some(7),
            share_id: None,
            token: None,
            cursor: None,
        };
        let (method, path, body) = super::route(&route, "workspace").unwrap();
        let response = cloud_http::send(
            method,
            format!("{}{path}", cloud_session::api_base(&site)),
            Some("fixture-only".into()),
            body,
            Duration::from_secs(2),
        )
        .await
        .unwrap();
        worker.join().unwrap();
        assert_eq!(
            map_answer(response)["data"]["share"]["id"],
            "00000000-0000-0000-0000-000000000001"
        );
    }
}
