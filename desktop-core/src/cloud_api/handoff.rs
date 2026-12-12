//! The browser sign-in's handoff exchange at `/auth/desktop/session`.
//!
//! The request carries the PKCE verifier in its body and its answer carries
//! the renewable session, so it is not sent through `cloud_http`, whose
//! request log keeps the body and scrubs only the bearer. It is sent here
//! with the same rules (no redirect, a sendable origin, the platform's
//! roots, a bounded body) and recorded in the request log with the verifier
//! replaced and every token the request or answer names hidden.

use super::*;
use agent_relay_node::relay::request_log::Capture;
use agent_relay_node::relay::websocket_tls::{client_config, platform_root_environment_is_safe};
use std::io::Read;

const TIMEOUT: Duration = Duration::from_secs(10);
/// The largest answer read.
const MAX_ANSWER_BYTES: u64 = 4 * 1024 * 1024;
const HIDDEN: &str = "[redacted]";

/// A token the answer names, when it is not blank.
fn token(value: &Value, key: &str) -> Option<String> {
    value[key]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .map(str::to_string)
}

/// Trades the browser sign-in's short-lived handoff token for a renewable
/// session. The handoff arrives on a loopback redirect, so Cloud keeps the
/// refresh token out of it; `code_verifier` proves this core opened that
/// sign-in (it matches the challenge on the login URL). Single use. An
/// answer without both tokens, or with a blank one, is no session.
pub async fn exchange_handoff(
    handoff: &CloudSession,
    code_verifier: &Secret,
) -> Result<CloudSession, CloudError> {
    let site = validated_base_url(&handoff.site_url).ok_or(CloudError::Rejected)?;
    let url = format!("{}/auth/desktop/session", api_base(&site));
    let request = (
        site.clone(),
        handoff.access_token.clone(),
        code_verifier.clone(),
    );
    let answer = tokio::task::spawn_blocking(move || {
        let (site, bearer, verifier) = request;
        logged_post(&url, &site, &bearer, &verifier)
    })
    .await
    .unwrap_or(Err(cloud_http::Unreachable))
    .map_err(|_| CloudError::Unreachable)?;
    if !answer.ok() {
        return Err(status_error(&answer));
    }
    let body = answer.inner();
    let (Some(access), Some(refresh)) = (token(body, "accessToken"), token(body, "refreshToken"))
    else {
        return Err(CloudError::Status {
            status: answer.status,
            message: Some("Agent Relay did not return a renewable session.".into()),
        });
    };
    Ok(CloudSession {
        access_token: Secret::new(access),
        access_token_expires_at: string(body, "accessTokenExpiresAt"),
        refresh_token: Some(Secret::new(refresh)),
        refresh_token_expires_at: string(body, "refreshTokenExpiresAt"),
        site_url: site,
    })
}

/// [`post`], recorded in the request log without the verifier, the handoff
/// or any token the answer carries, wherever in the answer they appear.
fn logged_post(
    url: &str,
    site: &str,
    bearer: &Secret,
    verifier: &Secret,
) -> Result<cloud_http::Answer, cloud_http::Unreachable> {
    let shown = json!({ "codeVerifier": HIDDEN });
    let mut capture = Capture::start("Cloud", "POST", url, &shown, bearer.expose());
    let answer = post(url, site, bearer, verifier);
    match &answer {
        Ok(answer) => {
            let body = answer.inner();
            let issued = [token(body, "accessToken"), token(body, "refreshToken")];
            let mut secrets = vec![bearer.expose(), verifier.expose()];
            secrets.extend(issued.iter().flatten().map(String::as_str));
            capture.finish(
                Some(answer.status),
                !answer.ok(),
                &hidden(&answer.body, &secrets),
            );
        }
        Err(_) => capture.finish(None, true, &json!({"error": "unreachable"})),
    }
    answer
}

/// `value` with every occurrence of each of `secrets` in its strings hidden.
fn hidden(value: &Value, secrets: &[&str]) -> Value {
    match value {
        Value::String(text) => Value::String(
            secrets
                .iter()
                .filter(|secret| !secret.trim().is_empty())
                .fold(text.clone(), |text, secret| text.replace(secret, HIDDEN)),
        ),
        Value::Array(items) => items.iter().map(|item| hidden(item, secrets)).collect(),
        Value::Object(fields) => fields
            .iter()
            .map(|(key, value)| (key.clone(), hidden(value, secrets)))
            .collect(),
        other => other.clone(),
    }
}

/// Posts the verifier with the handoff as bearer, naming the site's public
/// origin in `Origin` as the site asks of a native client. Redirects are not
/// followed. Blocking.
fn post(
    url: &str,
    site: &str,
    bearer: &Secret,
    verifier: &Secret,
) -> Result<cloud_http::Answer, cloud_http::Unreachable> {
    if !cloud_http::sendable(url) || !platform_root_environment_is_safe() {
        return Err(cloud_http::Unreachable);
    }
    let origin = url::Url::parse(site)
        .map_err(|_| cloud_http::Unreachable)?
        .origin()
        .ascii_serialization();
    let agent = ureq::AgentBuilder::new()
        .tls_config(client_config())
        .redirects(0)
        .timeout(TIMEOUT)
        .build();
    let response = match agent
        .post(url)
        .set("Accept", "application/json")
        .set(
            "User-Agent",
            &format!("AgentRelayDesktop/{}", agent_relay_node::VERSION),
        )
        .set("Authorization", &format!("Bearer {}", bearer.expose()))
        .set("Origin", &origin)
        .send_json(json!({ "codeVerifier": verifier.expose() }))
    {
        Ok(response) | Err(ureq::Error::Status(_, response)) => response,
        Err(ureq::Error::Transport(_)) => return Err(cloud_http::Unreachable),
    };
    let status = response.status();
    let mut bytes = Vec::new();
    response
        .into_reader()
        .take(MAX_ANSWER_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| cloud_http::Unreachable)?;
    if bytes.len() as u64 > MAX_ANSWER_BYTES {
        return Err(cloud_http::Unreachable);
    }
    let body = if bytes.iter().all(u8::is_ascii_whitespace) {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or(Value::Null)
    };
    Ok(cloud_http::Answer { status, body })
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_relay_node::relay::request_log;

    const VERIFIER: &str = "synthetic-verifier-7f3a";
    const HANDOFF: &str = "synthetic-handoff-7f3a";
    const ACCESS: &str = "synthetic-access-7f3a";
    const REFRESH: &str = "synthetic-refresh-7f3a";

    /// Serves one JSON answer on loopback and hands back the request head it
    /// read. The body is read too before answering: closing a socket with
    /// unread bytes resets the connection, which macOS reports to the client
    /// before the answer.
    fn one_answer(status: &'static str, body: Value) -> (String, std::thread::JoinHandle<String>) {
        use crate::history::cloud::tests::{read_http_request, write_http_response};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let site = format!("http://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let (line, headers, _) = read_http_request(&mut stream);
            write_http_response(&mut stream, status, &body.to_string());
            let origin = headers.get("origin").cloned().unwrap_or_default();
            format!("{}\norigin: {origin}", line.trim_end()).to_lowercase()
        });
        (site, server)
    }

    fn handoff_for(site: &str) -> CloudSession {
        CloudSession {
            access_token: Secret::new(HANDOFF),
            access_token_expires_at: None,
            refresh_token: None,
            refresh_token_expires_at: None,
            site_url: site.to_string(),
        }
    }

    async fn exchanged(site: &str) -> Result<CloudSession, CloudError> {
        exchange_handoff(&handoff_for(site), &Secret::new(VERIFIER)).await
    }

    /// The request log's entries for `site`'s exchange.
    fn logged(site: &str) -> Vec<String> {
        request_log::snapshot()
            .entries
            .iter()
            .filter(|entry| entry.endpoint.starts_with(site))
            .map(|entry| serde_json::to_string(entry).unwrap())
            .collect()
    }

    /// The handoff exchange is a JSON POST to the site, so it names the
    /// site's origin; the answer is read as before.
    #[tokio::test]
    async fn the_handoff_exchange_names_the_site_origin() {
        let (site, server) = one_answer(
            "200 OK",
            json!({"accessToken": ACCESS, "refreshToken": REFRESH}),
        );
        let session = exchanged(&site).await.unwrap();
        let request = server.join().unwrap();
        assert!(request.starts_with("post /cloud/api/v1/auth/desktop/session "));
        assert!(request.ends_with(&format!("\norigin: {site}")), "{request}");
        assert_eq!(session.access_token.expose(), ACCESS);
        assert_eq!(session.refresh_token.unwrap().expose(), REFRESH);
    }

    /// Neither the verifier nor any token reaches the request log, whether
    /// Cloud trades the handoff or refuses it echoing them back.
    #[tokio::test]
    async fn the_request_log_keeps_no_verifier_or_token() {
        let echoed = format!("bad {VERIFIER} for {HANDOFF}");
        for (status, body) in [
            (
                "200 OK",
                json!({"data": {"accessToken": ACCESS, "refreshToken": REFRESH,
                       "session": {"issued": [ACCESS, REFRESH]}}}),
            ),
            ("400 Bad Request", json!({"error": echoed, "verifier": VERIFIER})),
        ] {
            let (site, server) = one_answer(status, body);
            let _ = exchanged(&site).await;
            server.join().unwrap();
            let entries = logged(&site);
            assert_eq!(entries.len(), 1, "{entries:?}");
            for secret in [VERIFIER, HANDOFF, ACCESS, REFRESH] {
                assert!(!entries[0].contains(secret), "{status}: {}", entries[0]);
            }
            assert!(entries[0].contains("/auth/desktop/session"));
        }
    }

    /// A 2xx whose tokens are missing or blank is no session.
    #[tokio::test]
    async fn a_blank_token_is_no_session() {
        for body in [
            json!({"accessToken": ACCESS, "refreshToken": "   "}),
            json!({"accessToken": " \t", "refreshToken": REFRESH}),
            json!({"accessToken": ACCESS, "refreshToken": 7}),
            json!({"accessToken": ACCESS}),
            json!(null),
        ] {
            let (site, server) = one_answer("200 OK", body.clone());
            let ended = exchanged(&site).await;
            server.join().unwrap();
            assert!(
                matches!(ended, Err(CloudError::Status { status: 200, .. })),
                "{body}: {ended:?}"
            );
        }
    }
}
