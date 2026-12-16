//! Private Connect transport. Room IDs, seat tokens and recovery keys never enter request diagnostics.

use agent_relay_node::relay::{cf_access, cloud_http, websocket_tls};
use serde_json::{json, Value};
use std::{io::Read, time::Duration};

pub const MAX_PROJECTION: usize = 128 * 1024;
pub const MAX_ROOM: usize = 8 * 1024 * 1024;

pub fn send_blocking(
    method: &str,
    url: &str,
    bearer: Option<&str>,
    body: Option<&Value>,
    timeout: Duration,
    limit: usize,
) -> Result<cloud_http::Answer, ()> {
    if !cloud_http::sendable(url) || !websocket_tls::platform_root_environment_is_safe() {
        return Err(());
    }
    let agent = ureq::AgentBuilder::new()
        .tls_config(websocket_tls::client_config())
        .redirects(0)
        .timeout(timeout)
        .build();
    let mut request = agent
        .request(method, url)
        .set("Accept", "application/json")
        .set(
            "User-Agent",
            &format!("AgentRelayDesktop/{}", agent_relay_node::VERSION),
        );
    if let Some(bearer) = bearer {
        request = request.set("Authorization", &format!("Bearer {bearer}"));
    }
    request = cf_access::hops::with_headers(request, cf_access::config(), url);
    let response = match body {
        Some(body) => request.send_json(body),
        None => request.call(),
    };
    let response = match response {
        Ok(response) | Err(ureq::Error::Status(_, response)) => response,
        Err(ureq::Error::Transport(_)) => return Err(()),
    };
    let status = response.status();
    let retry_after = response
        .header("Retry-After")
        .and_then(|value| value.trim().parse::<u64>().ok());
    let mut bytes = Vec::new();
    response
        .into_reader()
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| ())?;
    if bytes.len() > limit {
        return Err(());
    }
    let mut body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    if (200..300).contains(&status) && !body.is_object() {
        return Err(());
    }
    if matches!(status, 429 | 503) {
        if let Some(seconds) = retry_after {
            if !body.is_object() {
                body = json!({});
            }
            body["retry_after_seconds"] = json!(seconds);
        }
    }
    Ok(cloud_http::Answer { status, body })
}

pub async fn send(
    method: &'static str,
    url: String,
    bearer: Option<String>,
    body: Option<Value>,
    timeout: Duration,
    limit: usize,
) -> Result<cloud_http::Answer, ()> {
    tokio::task::spawn_blocking(move || {
        send_blocking(
            method,
            &url,
            bearer.as_deref(),
            body.as_ref(),
            timeout,
            limit,
        )
    })
    .await
    .unwrap_or(Err(()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::Write, net::TcpListener};

    #[test]
    fn does_not_follow_redirects_or_read_oversized_projection() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let marker = format!("private-room-{}", std::process::id());
        let site = format!("http://{}/connect/{marker}", listener.local_addr().unwrap());
        let worker = std::thread::spawn(move || {
            for (status, body) in [
                (302, "redirect".to_owned()),
                (200, "x".repeat(MAX_PROJECTION + 1)),
            ] {
                let (mut stream, _) = listener.accept().unwrap();
                let mut request = [0u8; 1024];
                let _ = stream.read(&mut request).unwrap();
                write!(stream, "HTTP/1.1 {status} Test\r\nLocation: https://elsewhere.example/\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
            }
        });
        let first = send_blocking(
            "GET",
            &site,
            None,
            None,
            Duration::from_secs(2),
            MAX_PROJECTION,
        )
        .unwrap();
        assert_eq!(first.status, 302);
        assert!(send_blocking(
            "GET",
            &site,
            None,
            None,
            Duration::from_secs(2),
            MAX_PROJECTION
        )
        .is_err());
        worker.join().unwrap();
        assert!(agent_relay_node::relay::request_log::snapshot()
            .entries
            .iter()
            .all(|entry| !entry.endpoint.contains(&marker)));
    }

    #[test]
    fn accepts_an_invite_projection_with_a_long_non_ascii_task() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!(
            "http://{}/connect/fixture.json",
            listener.local_addr().unwrap()
        );
        let task = "ü".repeat(16_000);
        let body = serde_json::json!({"protocol":"control-room-v1","task":task}).to_string();
        assert!(body.len() > 16 * 1024);
        assert!(body.len() < MAX_PROJECTION);
        let worker = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0u8; 1024];
            let _ = stream.read(&mut request).unwrap();
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        });
        let answer = send_blocking(
            "GET",
            &url,
            None,
            None,
            Duration::from_secs(2),
            MAX_PROJECTION,
        )
        .unwrap();
        worker.join().unwrap();
        assert_eq!(
            answer.body["task"].as_str().unwrap().chars().count(),
            16_000
        );
    }
    #[test]
    fn preserves_numeric_retry_after_for_room_polling() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!(
            "http://{}/cloud/connect/room/inbox",
            listener.local_addr().unwrap()
        );
        let worker = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0u8; 1024];
            let _ = stream.read(&mut request).unwrap();
            let body = r#"{"error":{"code":"connect_busy"}}"#;
            write!(stream, "HTTP/1.1 503 Service Unavailable\r\nContent-Type: application/json\r\nRetry-After: 3\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        });
        let answer = send_blocking(
            "GET",
            &url,
            None,
            None,
            Duration::from_secs(2),
            MAX_PROJECTION,
        )
        .unwrap();
        worker.join().unwrap();
        assert_eq!(answer.body["retry_after_seconds"], 3);
    }
}
