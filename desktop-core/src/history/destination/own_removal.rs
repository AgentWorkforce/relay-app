//! Held self-hosted member removal. The History writer owns authorization,
//! member isolation, and its durable fence against later uploads.
use super::{account_id, cloud, command_answer, command_budget};
use anyhow::{ensure, Result};
use serde_json::{json, Value};
use std::time::Duration;

const REFUSED: &str = "Could not remove your Cloud copy. Try again later.";
const WORKSPACE_HEADER: &str = "X-Relayhistory-Workspace-Id";

/// A bounded service backoff. The probe keeps it across manual requests; no
/// failure, including this one, is an acknowledgement of removal.
#[derive(Debug)]
pub struct RetryAfter(pub Duration);
impl std::fmt::Display for RetryAfter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(REFUSED)
    }
}
impl std::error::Error for RetryAfter {}

fn retry_after(value: Option<&str>) -> Option<Duration> {
    let value = value?.trim();
    let milliseconds = if value.bytes().all(|byte| byte.is_ascii_digit()) {
        value.parse::<u64>().ok()?.checked_mul(1000)?
    } else {
        let at = chrono::DateTime::parse_from_rfc2822(value).ok()?;
        u64::try_from(
            at.signed_duration_since(chrono::Utc::now())
                .num_milliseconds(),
        )
        .ok()?
    };
    (1..=300_000)
        .contains(&milliseconds)
        .then(|| Duration::from_millis(milliseconds))
}

fn valid_identity(source: &str, session_id: &str) -> bool {
    !source.trim().is_empty()
        && !session_id.trim().is_empty()
        && !source.starts_with('-')
        && !session_id.starts_with('-')
        && source.len() <= 512
        && session_id.len() <= 512
        && !source.chars().any(char::is_control)
        && !session_id.chars().any(char::is_control)
}

fn accepted(workspace_id: &str, attested_workspace: Option<&str>, body: Value) -> Result<()> {
    ensure!(
        attested_workspace == Some(workspace_id) && body["updated"] == true,
        REFUSED
    );
    Ok(())
}

/// POST exactly one local identity using a fresh member-bound workspace sync
/// session. No local history, upload membership, or Relay registration changes.
pub fn remove_own_upload(
    auth: &cloud::StoredAuth,
    expected_account: &str,
    workspace_id: &str,
    source: &str,
    session_id: &str,
) -> Result<()> {
    ensure!(
        valid_identity(source, session_id) && !workspace_id.is_empty(),
        REFUSED
    );
    let check = |current: &cloud::StoredAuth| {
        let org = current.org_id.as_deref().filter(|id| !id.is_empty());
        ensure!(
            current.workspace_id.as_deref() == Some(workspace_id)
                && org.is_some_and(|org| account_id(org, Some(workspace_id)) == expected_account),
            REFUSED
        );
        Ok(())
    };
    check(auth)?;
    let url = format!(
        "{}/v1/delivery/sessions/own-removal",
        cloud::normalized_stage(&auth.base_url)?
    );
    let body = json!({"account_id": expected_account, "source": source, "session_id": session_id})
        .to_string();
    let agent = cloud::history_agent()
        .redirects(0)
        .timeout(Duration::from_secs(30))
        .build();
    let budget = command_budget(Duration::from_secs(30));
    let response = cloud::send_with_fixed_auth_checked_with_budget(
        auth,
        |current, remaining| {
            agent
                .post(&url)
                .timeout(remaining.unwrap_or(Duration::from_secs(30)))
                .set("Authorization", &format!("Bearer {}", current.access_token))
                .set("Content-Type", "application/json")
                .send_string(&body)
                .map_err(Box::new)
        },
        |error| match error {
            ureq::Error::Status(503, response) => retry_after(response.header("Retry-After"))
                .map(|delay| anyhow::Error::new(RetryAfter(delay)))
                .unwrap_or_else(|| anyhow::anyhow!(REFUSED)),
            _ => anyhow::anyhow!(REFUSED),
        },
        check,
        Some(&budget),
    )?;
    ensure!(response.status() == 200, REFUSED);
    let content_type = response.header("Content-Type").unwrap_or("");
    ensure!(
        content_type
            .split(';')
            .next()
            .is_some_and(|kind| kind.trim().eq_ignore_ascii_case("application/json")),
        REFUSED
    );
    let attested = response.header(WORKSPACE_HEADER).map(str::to_owned);
    let answer = command_answer(response).map_err(|_| anyhow::anyhow!(REFUSED))?;
    accepted(workspace_id, attested.as_deref(), answer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::time::Instant;

    fn with_receiver(
        status: &str,
        header: &str,
        answer: &str,
    ) -> (cloud::StoredAuth, std::thread::JoinHandle<String>) {
        with_receiver_type(status, header, answer, "application/json")
    }

    fn with_receiver_type(
        status: &str,
        header: &str,
        answer: &str,
        content_type: &str,
    ) -> (cloud::StoredAuth, std::thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base_url = format!("http://{}", listener.local_addr().unwrap());
        let auth = cloud::StoredAuth {
            base_url,
            access_token: "rth_at_member".into(),
            access_token_expires_at: None,
            refresh_token: None,
            org_id: Some("org".into()),
            workspace_id: Some("ws".into()),
        };
        let (status, header, answer, content_type) = (
            status.to_owned(),
            header.to_owned(),
            answer.to_owned(),
            content_type.to_owned(),
        );
        let server = std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(3);
            listener.set_nonblocking(true).unwrap();
            let (mut stream, _) = loop {
                match listener.accept() {
                    Ok(connection) => break connection,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        assert!(
                            Instant::now() < deadline,
                            "client never connected to test receiver"
                        );
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Err(error) => panic!("test receiver accept failed: {error}"),
                }
            };
            stream.set_nonblocking(false).unwrap();
            let mut bytes = Vec::new();
            let mut buffer = [0; 4096];
            loop {
                let remaining = deadline.saturating_duration_since(Instant::now());
                assert!(
                    !remaining.is_zero(),
                    "client did not finish the test request"
                );
                stream.set_read_timeout(Some(remaining)).unwrap();
                let n = stream
                    .read(&mut buffer)
                    .expect("client did not finish the test request");
                assert!(n > 0, "client closed before sending the full test request");
                bytes.extend_from_slice(&buffer[..n]);
                if let Some(split) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                    let headers = String::from_utf8_lossy(&bytes[..split]);
                    let len = headers
                        .lines()
                        .find_map(|line| {
                            let (name, value) = line.split_once(':')?;
                            name.eq_ignore_ascii_case("content-length")
                                .then(|| value.trim().parse::<usize>().ok())
                                .flatten()
                        })
                        .unwrap();
                    if bytes.len() >= split + 4 + len {
                        break;
                    }
                }
            }
            let response = format!("HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\n{header}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}", answer.len());
            stream.write_all(response.as_bytes()).unwrap();
            String::from_utf8(bytes).unwrap()
        });
        (auth, server)
    }

    #[test]
    fn receiver_fails_fast_when_the_client_refuses_before_connecting() {
        let account = account_id("org", Some("ws"));
        let (auth, server) = with_receiver(
            "200 OK",
            "X-Relayhistory-Workspace-Id: ws",
            r#"{"updated":true}"#,
        );
        let started = Instant::now();
        // The account assertion fails before the client opens a socket.
        assert!(
            remove_own_upload(&auth, &format!("{account}-other"), "ws", "codex", "s1").is_err()
        );
        assert!(
            server.join().is_err(),
            "receiver unexpectedly accepted a request"
        );
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn receiver_fails_fast_when_the_client_closes_mid_request() {
        let (auth, server) = with_receiver(
            "200 OK",
            "X-Relayhistory-Workspace-Id: ws",
            r#"{"updated":true}"#,
        );
        let address = auth.base_url.strip_prefix("http://").unwrap();
        let mut client = TcpStream::connect(address).unwrap();
        client
            .write_all(b"POST /v1/delivery/sessions/own-removal HTTP/1.1\r\n")
            .unwrap();
        drop(client);
        let started = Instant::now();
        assert!(
            server.join().is_err(),
            "receiver unexpectedly accepted an incomplete request"
        );
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn transport_sends_exact_identity_and_requires_attested_acknowledgement() {
        let account = account_id("org", Some("ws"));
        let (auth, server) = with_receiver(
            "200 OK",
            "X-Relayhistory-Workspace-Id: ws",
            r#"{"updated":true}"#,
        );
        remove_own_upload(&auth, &account, "ws", "codex", "s1").unwrap();
        let request = server.join().unwrap();
        assert!(request.starts_with("POST /v1/delivery/sessions/own-removal HTTP/1.1\r\n"));
        assert!(request
            .to_ascii_lowercase()
            .contains("authorization: bearer rth_at_member"));
        let body = request.split("\r\n\r\n").nth(1).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(body).unwrap(),
            json!({"account_id": account, "source": "codex", "session_id": "s1"})
        );

        let (auth, server) = with_receiver(
            "200 OK",
            "X-Relayhistory-Workspace-Id: other",
            r#"{"updated":true}"#,
        );
        assert!(remove_own_upload(&auth, &account, "ws", "codex", "s1").is_err());
        server.join().unwrap();

        let (auth, server) = with_receiver(
            "404 Not Found",
            "X-Relayhistory-Workspace-Id: ws",
            r#"{"private":"not-owned"}"#,
        );
        let error = remove_own_upload(&auth, &account, "ws", "codex", "s1").unwrap_err();
        assert_eq!(error.to_string(), REFUSED);
        server.join().unwrap();

        let (auth, server) = with_receiver(
            "503 Service Unavailable",
            "Retry-After: 2",
            r#"{"private":"busy"}"#,
        );
        let error = remove_own_upload(&auth, &account, "ws", "codex", "s1").unwrap_err();
        assert_eq!(
            error.downcast_ref::<RetryAfter>().unwrap().0,
            Duration::from_secs(2)
        );
        server.join().unwrap();
    }

    #[test]
    fn acknowledgement_requires_http_200_and_json_type() {
        let account = account_id("org", Some("ws"));
        for status in ["201 Created", "204 No Content"] {
            let (auth, server) = with_receiver(
                status,
                "X-Relayhistory-Workspace-Id: ws",
                r#"{"updated":true}"#,
            );
            assert!(remove_own_upload(&auth, &account, "ws", "codex", "s1").is_err());
            server.join().unwrap();
        }
        let (auth, server) = with_receiver_type(
            "200 OK",
            "X-Relayhistory-Workspace-Id: ws",
            r#"{"updated":true}"#,
            "text/plain",
        );
        assert!(remove_own_upload(&auth, &account, "ws", "codex", "s1").is_err());
        server.join().unwrap();
    }

    #[test]
    fn retry_after_accepts_only_bounded_positive_delays() {
        assert_eq!(retry_after(Some("1")), Some(Duration::from_secs(1)));
        assert_eq!(retry_after(Some("300")), Some(Duration::from_secs(300)));
        for value in ["0", "301", "-1", "12x", "99999999999999999999"] {
            assert!(retry_after(Some(value)).is_none());
        }
        assert!(retry_after(None).is_none());
        let near = (chrono::Utc::now() + chrono::Duration::seconds(60)).to_rfc2822();
        assert!(retry_after(Some(&near)).is_some());
    }

    #[test]
    fn only_an_exact_workspace_attested_update_completes() {
        assert!(accepted("ws", Some("ws"), json!({"updated": true})).is_ok());
        for (header, value) in [
            (None, json!({"updated": true})),
            (Some("other"), json!({"updated": true})),
            (Some("ws"), json!({"updated": false})),
            (Some("ws"), json!({"updated": 1})),
        ] {
            assert!(accepted("ws", header, value).is_err());
        }
    }

    #[test]
    fn request_requires_one_bounded_identity() {
        assert!(valid_identity("codex", "session:1"));
        assert!(valid_identity(&"é".repeat(256), "id")); // 512 UTF-8 bytes
        assert!(valid_identity("codex", &"é".repeat(256)));
        assert!(!valid_identity(&"é".repeat(257), "id"));
        assert!(!valid_identity("codex", &"é".repeat(257)));
        for (source, id) in [
            ("", "id"),
            ("codex", ""),
            ("codex\n", "id"),
            ("codex", "id\0"),
        ] {
            assert!(!valid_identity(source, id));
        }
        assert!(!valid_identity("   ", "id"));
        assert!(!valid_identity("codex", "   "));
    }
}
