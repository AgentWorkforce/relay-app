//! A bound SSE connection. Ready causes one catch-up; inbox_changed causes a
//! drain. Comments are transport keepalives and never cause a mailbox read.
use super::*;
use agent_relay_node::relay::websocket_tls::{client_config, platform_root_environment_is_safe};
use agent_relay_node::relay::workspace::Secret;
use agent_relay_node::relay::{cf_access, cloud_http, cloud_session::api_base};
use std::io::{BufRead, BufReader, Read};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::Duration;
use tokio::sync::mpsc;

pub(super) enum Event {
    Ready(String, u64),
    Changed(String, u64),
    /// Local retry of a pending pushed catch-up, never a wire event.
    Retry(String, u64),
    Closed(String, u64, Option<u16>),
}
pub(super) struct Connection {
    stop: Arc<AtomicBool>,
    pub bearer: Secret,
}
#[cfg(test)]
impl Connection {
    pub(super) fn fixture() -> Self {
        Self {
            stop: Arc::new(AtomicBool::new(false)),
            bearer: Secret::new("fixture"),
        }
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

#[derive(Default)]
struct Parser {
    event: String,
    data: String,
    bytes: usize,
    ready: bool,
}
impl Parser {
    fn line(&mut self, line: &[u8], route: &str) -> Result<Option<bool>, ()> {
        self.bytes += line.len();
        if line.len() > 4096 || self.bytes > 8192 {
            return Err(());
        }
        let line = std::str::from_utf8(line)
            .map_err(|_| ())?
            .trim_end_matches(['\r', '\n']);
        if line.is_empty() {
            let event = std::mem::take(&mut self.event);
            let data = std::mem::take(&mut self.data);
            self.bytes = 0;
            if event != "ready" && event != "inbox_changed" {
                return Ok(None);
            }
            let value: Value = serde_json::from_str(&data).map_err(|_| ())?;
            if value.get("route_id").and_then(Value::as_str) != Some(route) {
                return Err(());
            }
            if event == "ready" {
                if self.ready {
                    return Err(());
                }
                self.ready = true;
                return Ok(Some(true));
            }
            if !self.ready {
                return Err(());
            }
            return Ok(Some(false));
        }
        if line.starts_with(':') {
            return Ok(None);
        }
        if let Some(value) = line.strip_prefix("event:") {
            self.event = value.trim_start().to_owned();
        }
        if let Some(value) = line.strip_prefix("data:") {
            self.data.push_str(value.trim_start());
            self.data.push('\n');
        }
        Ok(None)
    }
}
struct Stream {
    cloud: Arc<dyn CloudAccess>,
    account: CloudAccount,
    generation: u64,
    route_id: String,
    events: mpsc::Sender<Event>,
    stop: Arc<AtomicBool>,
    bearer: Secret,
    url: String,
}

impl Stream {
    fn bound(&self) -> bool {
        !self.stop.load(Ordering::SeqCst)
            && same_account(self.cloud.as_ref(), &self.account)
            && self.cloud.identity_sync_generation() == self.generation
    }

    fn response(&self) -> Result<ureq::Response, Option<u16>> {
        let agent = ureq::AgentBuilder::new()
            .tls_config(client_config())
            .redirects(0)
            .timeout_connect(Duration::from_secs(10))
            .timeout_read(Duration::from_secs(30))
            .build();
        let request = agent
            .get(&self.url)
            .set("Authorization", &format!("Bearer {}", self.bearer.expose()))
            .set("Accept", "text/event-stream")
            .set("User-Agent", &crate::client_telemetry::user_agent());
        let request = cf_access::hops::with_headers(request, cf_access::config(), &self.url);
        let response = match request.call() {
            Ok(value) => value,
            Err(ureq::Error::Status(status, _)) => return Err(Some(status)),
            Err(_) => return Err(None),
        };
        if response.status() != 200
            || !response.header("Content-Type").is_some_and(|value| {
                value
                    .split(';')
                    .next()
                    .is_some_and(|kind| kind.trim() == "text/event-stream")
            })
        {
            return Err(Some(response.status()));
        }
        Ok(response)
    }

    fn read(&self) -> Result<(), Option<u16>> {
        if !self.bound() {
            return Ok(());
        }
        let mut reader = BufReader::new(self.response()?.into_reader());
        let mut parser = Parser::default();
        while self.bound() {
            let mut line = Vec::new();
            let count = Read::take(&mut reader, 4097)
                .read_until(b'\n', &mut line)
                .map_err(|_| None)?;
            if count == 0 {
                return Err(None);
            }
            if !self.bound() {
                return Ok(());
            }
            if let Some(ready) = parser.line(&line, &self.route_id).map_err(|_| None)? {
                let event = if ready {
                    Event::Ready(self.route_id.clone(), self.generation)
                } else {
                    Event::Changed(self.route_id.clone(), self.generation)
                };
                if self.events.blocking_send(event).is_err() {
                    return Ok(());
                }
            }
        }
        Ok(())
    }

    fn run(self) {
        let result = self.read();
        if self.bound() {
            let _ = self.events.blocking_send(Event::Closed(
                self.route_id,
                self.generation,
                result.err().flatten(),
            ));
        }
    }
}

pub(super) async fn connect(
    cloud: Arc<dyn CloudAccess>,
    account: CloudAccount,
    generation: u64,
    route: Route,
    events: mpsc::Sender<Event>,
) -> Result<Connection, CloudError> {
    let (site, bearer) = cloud.credential(None).await.ok_or(CloudError::SignedOut)?;
    if site != account.site_url
        || !same_account(cloud.as_ref(), &account)
        || cloud.identity_sync_generation() != generation
    {
        return Err(CloudError::Rejected);
    }
    let url = format!(
        "{}/workspaces/{}/messaging/claude-chat-routes/{}/events",
        api_base(&site),
        segment(&account.workspace_id),
        segment(&route.id)
    );
    if !cloud_http::sendable(&url) || !platform_root_environment_is_safe() {
        return Err(CloudError::Unreachable);
    }
    let stop = Arc::new(AtomicBool::new(false));
    let stream = Stream {
        cloud,
        account,
        generation,
        route_id: route.id,
        events,
        stop: stop.clone(),
        bearer: bearer.clone(),
        url,
    };
    tokio::task::spawn_blocking(move || stream.run());
    Ok(Connection { stop, bearer })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_bound_ready_and_push_events_wake_delivery() {
        let mut parser = Parser::default();
        for line in [": heartbeat\n", "\n"] {
            assert_eq!(parser.line(line.as_bytes(), "route"), Ok(None));
        }
        assert_eq!(parser.line(b"event: ready\n", "route"), Ok(None));
        parser
            .line(b"data: {\"route_id\":\"route\"}\n", "route")
            .unwrap();
        assert_eq!(parser.line(b"\n", "route"), Ok(Some(true)));
        parser.line(b"event: inbox_changed\n", "route").unwrap();
        parser
            .line(b"data: {\"route_id\":\"route\"}\n", "route")
            .unwrap();
        assert_eq!(parser.line(b"\n", "route"), Ok(Some(false)));
        parser.line(b"event: inbox_changed\n", "route").unwrap();
        parser
            .line(b"data: {\"route_id\":\"foreign\"}\n", "route")
            .unwrap();
        assert!(parser.line(b"\n", "route").is_err());
    }
    #[test]
    fn unready_foreign_or_oversized_push_frames_never_wake_delivery() {
        let mut parser = Parser::default();
        parser.line(b"event: inbox_changed\n", "route").unwrap();
        parser
            .line(b"data: {\"route_id\":\"route\"}\n", "route")
            .unwrap();
        assert!(parser.line(b"\n", "route").is_err());
        assert!(Parser::default().line(&vec![b'x'; 4097], "route").is_err());
    }
}
