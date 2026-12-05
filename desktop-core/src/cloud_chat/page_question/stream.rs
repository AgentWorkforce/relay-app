//! Skip chat's answer read as it is written: `POST skip/chat` with
//! `Accept: text/event-stream`, Cloud's opt-in stream. Cloud sends a
//! `progress` event before each tool Skip runs, `delta`s of the answer's
//! text, then `done` with the whole answer, or `error`. A stream that ends
//! with neither is a failed answer (502). A Cloud without the stream answers
//! in one JSON body, which is read as the whole answer.
//!
//! Only the Skip panel's questions asked on a call use it
//! (`skip_panel.ask_stream`), so a call can start speaking with the first
//! sentence. The request goes out with the credential `CloudAccess::request`
//! would use, renewed once if Cloud refuses it, never following a redirect.

use super::*;
use agent_relay_node::relay::cloud_http::{self, Answer};
use agent_relay_node::relay::cloud_session::{api_base, status_error, SKIP_TIMEOUT};
use agent_relay_node::relay::request_log::Capture;
use agent_relay_node::relay::websocket_tls;
use agent_relay_node::relay::workspace::Secret;
use std::io::{BufRead, BufReader, Read};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

/// The largest answer read, stream or body.
pub(crate) const MAX_ANSWER: u64 = 4 * 1024 * 1024;

/// Marks a question asked on a call. Cloud then answers from what it was
/// given, without looking anything up first, or says a short line before it
/// does, so the call is not silent. A Cloud without it ignores the header.
pub(crate) const SPOKEN_HEADER: &str = "X-Skip-Spoken";

/// Something Skip did while answering.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Progress {
    /// Skip is running this tool.
    Tool(String),
    /// The next part of the answer's text.
    Text(String),
}

/// Told of each [`Progress`] as it arrives, on a blocking thread.
pub(crate) type OnProgress = Arc<dyn Fn(Progress) + Send + Sync>;

/// Why a streamed answer did not arrive.
#[derive(Debug, PartialEq)]
pub(crate) enum StreamError {
    Cloud(CloudError),
    /// The asker stopped reading.
    Cancelled,
}

impl Chat {
    /// Posts `messages` as [`Chat::post`] does and reads the answer as it is
    /// written: the `response` of `done`, or a Cloud without the stream's
    /// whole body. `spoken` marks a question asked on a call.
    pub(super) async fn post_streaming(
        &self,
        messages: &[ChatTurn],
        spoken: bool,
        cancel: Arc<AtomicBool>,
        progress: OnProgress,
    ) -> Result<Value, StreamError> {
        let body = self.body(messages).await;
        let path = self.path("chat");
        let cloud = &self.core.plugins.cloud;
        let site = &self.account.site_url;
        let attempt = |refused: Option<Secret>| {
            let (path, body, cancel, progress) =
                (path.clone(), body.clone(), cancel.clone(), progress.clone());
            async move {
                // Only the site this conversation's account is on.
                let (at, bearer) = cloud
                    .credential(refused)
                    .await
                    .filter(|(at, _)| at == site)
                    .ok_or(StreamError::Cloud(CloudError::SignedOut))?;
                let sent = bearer.clone();
                let answer = tokio::task::spawn_blocking(move || {
                    post_blocking(&at, &sent, &path, &body, spoken, &cancel, &*progress)
                })
                .await
                .unwrap_or(Err(StreamError::Cloud(CloudError::Unreachable)));
                Ok::<_, StreamError>((answer, bearer))
            }
        };
        match attempt(None).await? {
            // Refused before anything was read: renewed once, as `request`
            // renews, unless the asker has stopped meanwhile.
            (Err(StreamError::Cloud(CloudError::Rejected)), _) if cancel.load(Ordering::SeqCst) => {
                Err(StreamError::Cancelled)
            }
            (Err(StreamError::Cloud(CloudError::Rejected)), bearer) => {
                attempt(Some(bearer)).await?.0
            }
            (answer, _) => answer,
        }
    }
}

/// `POST <site>/cloud/api/v1<path>` with `bearer`, asking for the stream;
/// `spoken` adds [`SPOKEN_HEADER`].
pub(crate) fn post_blocking(
    site: &str,
    bearer: &Secret,
    path: &str,
    body: &Value,
    spoken: bool,
    cancel: &AtomicBool,
    progress: &(dyn Fn(Progress) + Send + Sync),
) -> Result<Value, StreamError> {
    let url = format!("{}{path}", api_base(site));
    let mut capture = Capture::start("Cloud", "POST", &url, body, bearer.expose());
    let mut reading = Reading {
        started: Instant::now(),
        ..Reading::default()
    };
    let result = send(&url, bearer, body, spoken, cancel, progress, &mut reading);
    // How the answer arrived, for latency: when its first words came, and
    // how long the whole took.
    let summary = |response: Value| {
        json!({
            "stream": reading.streamed,
            "deltas": reading.deltas,
            "textChars": reading.text_chars,
            "firstTextMs": reading.first_text_ms,
            "ms": reading.started.elapsed().as_millis() as u64,
            "response": response,
        })
    };
    match &result {
        Ok(response) => capture.finish(reading.status, false, &summary(response.clone())),
        Err(error) => capture.finish(
            reading.status,
            true,
            &summary(json!({ "error": format!("{error:?}") })),
        ),
    }
    result
}

/// What a request read, for the request log.
struct Reading {
    started: Instant,
    status: Option<u16>,
    streamed: bool,
    deltas: usize,
    text_chars: usize,
    first_text_ms: Option<u64>,
}

impl Default for Reading {
    fn default() -> Self {
        Reading {
            started: Instant::now(),
            status: None,
            streamed: false,
            deltas: 0,
            text_chars: 0,
            first_text_ms: None,
        }
    }
}

fn send(
    url: &str,
    bearer: &Secret,
    body: &Value,
    spoken: bool,
    cancel: &AtomicBool,
    progress: &(dyn Fn(Progress) + Send + Sync),
    reading: &mut Reading,
) -> Result<Value, StreamError> {
    let unreachable = || StreamError::Cloud(CloudError::Unreachable);
    if !cloud_http::sendable(url) {
        return Err(unreachable());
    }
    if url.starts_with("https://") && !websocket_tls::platform_root_environment_is_safe() {
        return Err(unreachable());
    }
    let agent = ureq::AgentBuilder::new()
        .tls_config(websocket_tls::client_config())
        .redirects(0)
        .timeout(SKIP_TIMEOUT)
        .build();
    let encoded = serde_json::to_vec(body).unwrap_or_default();
    let mut request = agent.post(url);
    if spoken {
        request = request.set(SPOKEN_HEADER, "1");
    }
    let response = request
        .set("Accept", "text/event-stream")
        // Each event as it is sent, not held back for compression.
        .set("Accept-Encoding", "identity")
        .set("Content-Type", "application/json")
        .set(
            "User-Agent",
            &format!("AgentRelayDesktop/{}", agent_relay_node::VERSION),
        )
        .set("Authorization", &format!("Bearer {}", bearer.expose()))
        .send_bytes(&encoded);
    let response = match response {
        Ok(response) | Err(ureq::Error::Status(_, response)) => response,
        Err(ureq::Error::Transport(_)) => return Err(unreachable()),
    };
    let status = response.status();
    reading.status = Some(status);
    let ok = (200..300).contains(&status);
    if !ok || response.content_type() != "text/event-stream" {
        let mut bytes = Vec::new();
        response
            .into_reader()
            .take(MAX_ANSWER + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| unreachable())?;
        if bytes.len() as u64 > MAX_ANSWER {
            return Err(unreachable());
        }
        let answer = Answer {
            status,
            body: serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        };
        if !ok {
            return Err(StreamError::Cloud(status_error(&answer)));
        }
        return Ok(answer.inner().clone());
    }
    reading.streamed = true;
    let started = reading.started;
    read_events(
        BufReader::new(response.into_reader().take(MAX_ANSWER)),
        cancel,
        &mut |event| {
            if let Progress::Text(text) = &event {
                reading
                    .first_text_ms
                    .get_or_insert(started.elapsed().as_millis() as u64);
                reading.deltas += 1;
                reading.text_chars += text.chars().count();
            }
            progress(event)
        },
    )
}

/// Reads server-sent events until `done` or `error`.
pub(crate) fn read_events(
    reader: impl BufRead,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(Progress),
) -> Result<Value, StreamError> {
    let mut event = String::new();
    let mut data = String::new();
    for line in reader.lines() {
        if cancel.load(Ordering::Relaxed) {
            return Err(StreamError::Cancelled);
        }
        let line = line.map_err(|_| StreamError::Cloud(CloudError::Unreachable))?;
        if line.is_empty() {
            if let Some(done) = dispatch(&event, &data, progress)? {
                return Ok(done);
            }
            event.clear();
            data.clear();
            continue;
        }
        if line.starts_with(':') {
            continue;
        }
        let (field, value) = line.split_once(':').unwrap_or((&line, ""));
        let value = value.strip_prefix(' ').unwrap_or(value);
        match field {
            "event" => event = value.to_string(),
            "data" => {
                if !data.is_empty() {
                    data.push('\n');
                }
                data.push_str(value);
            }
            _ => {}
        }
    }
    if cancel.load(Ordering::Relaxed) {
        return Err(StreamError::Cancelled);
    }
    if let Some(done) = dispatch(&event, &data, progress)? {
        return Ok(done);
    }
    // Neither `done` nor `error`: the answer was cut off.
    Err(StreamError::Cloud(CloudError::Status {
        status: 502,
        message: None,
    }))
}

/// One event: the whole answer when it is `done`.
fn dispatch(
    event: &str,
    data: &str,
    progress: &mut dyn FnMut(Progress),
) -> Result<Option<Value>, StreamError> {
    let Ok(value) = serde_json::from_str::<Value>(data) else {
        return Ok(None);
    };
    match value["type"].as_str().unwrap_or(event) {
        "progress" => {
            if let Some(tool) = value["tool"].as_str().filter(|tool| !tool.is_empty()) {
                progress(Progress::Tool(tool.to_string()));
            }
        }
        "delta" => {
            if let Some(text) = value["text"].as_str().filter(|text| !text.is_empty()) {
                progress(Progress::Text(text.to_string()));
            }
        }
        "done" if value["response"].is_object() => return Ok(Some(value["response"].clone())),
        "done" => {
            return Err(StreamError::Cloud(CloudError::Status {
                status: 502,
                message: None,
            }))
        }
        "error" => {
            let status = value["status"]
                .as_u64()
                .filter(|status| (400..600).contains(status))
                .unwrap_or(502) as u16;
            return Err(StreamError::Cloud(CloudError::Status {
                status,
                message: None,
            }));
        }
        _ => {}
    }
    Ok(None)
}
