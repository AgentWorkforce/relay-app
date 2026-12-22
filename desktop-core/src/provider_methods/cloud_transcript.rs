//! `sessions.cloud_transcript`: one page of an uploaded session from Cloud's
//! session events (`GET …/reflex/sessions/:id/events`), newest first, as
//! transcript entries the apps already draw.

use super::*;
use crate::contract::cloud_transcript::{
    CloudTranscriptPage, CloudTranscriptParams, StillIndexing,
};
use agent_relay_node::relay::cloud_session::CloudAccess;
use agent_relay_node::relay::contract::transcript::LocalTranscriptEntry;
use agent_relay_node::relay::workspace::Secret;
use agent_relay_node::relay::{cloud_http, cloud_session};
use std::time::Duration;

/// The page size when none is asked for, and the most Cloud gives.
const DEFAULT_LIMIT: u32 = 200;
const MAX_LIMIT: u32 = 1000;

/// Reads after the first that a `session_partial` answer gets, and the wait
/// before each when Cloud names none: the session is in Cloud but its index
/// is still catching up. A `Retry-After` Cloud gives is waited instead, at
/// least `MIN_ASKED_WAIT`; one longer than `MAX_ASKED_WAIT` is not waited
/// here but handed to the app (`StillIndexing`) to schedule.
const PARTIAL_WAITS: [Duration; 3] = [
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(4),
];

const MIN_ASKED_WAIT: Duration = Duration::from_secs(1);
const MAX_ASKED_WAIT: Duration = Duration::from_secs(10);

/// When to read again after the retries if Cloud named no delay.
const DEFAULT_RETRY_AFTER: Duration = Duration::from_secs(5);

/// What a caller without a still-indexing state shows (the overview
/// events): a state that clears on its own, not a failure.
pub(super) const STILL_INDEXING: &str =
    "This session is still being indexed. It will open in a moment; try again shortly.";

pub(super) async fn read(
    core: &Arc<Core>,
    request: CloudTranscriptParams,
) -> Result<CloudTranscriptPage, RpcError> {
    let query = events_query(core, &request)?;
    match read_events(core, &query).await? {
        Read::Page(response) => page(&response),
        Read::StillIndexing(asked) => Ok(still_indexing_page(asked)),
    }
}

/// An empty page saying the session is still being indexed.
pub(super) fn still_indexing_page(asked: Option<Duration>) -> CloudTranscriptPage {
    CloudTranscriptPage {
        entries: Vec::new(),
        next_cursor: None,
        still_indexing: Some(StillIndexing {
            retry_after_secs: asked.unwrap_or(DEFAULT_RETRY_AFTER).as_secs().max(1),
        }),
    }
}

/// `query` read with the `session_partial` retries.
pub(super) async fn read_events(core: &Arc<Core>, query: &str) -> Result<Read, RpcError> {
    let cloud = &core.plugins.cloud;
    read_with_retries(
        |_| fetch(cloud.as_ref(), query),
        |wait| tokio::time::sleep(wait),
    )
    .await
}

/// `query` read for a caller with no still-indexing state: that state is
/// a retryable error carrying `STILL_INDEXING`.
pub(super) async fn read_events_value(core: &Arc<Core>, query: &str) -> Result<Value, RpcError> {
    match read_events(core, query).await? {
        Read::Page(value) => Ok(value),
        Read::StillIndexing(asked) => {
            let mut error = RpcError::new(ErrorKind::CloudFailed, STILL_INDEXING);
            error.retry_after_secs = Some(asked.unwrap_or(DEFAULT_RETRY_AFTER).as_secs().max(1));
            Err(error)
        }
    }
}

/// What the retries came to.
#[derive(Debug, PartialEq)]
pub(super) enum Read {
    Page(Value),
    /// Still being indexed, with the last `Retry-After` Cloud gave.
    StillIndexing(Option<Duration>),
}

/// `…/reflex/sessions/:id/events?order=desc&limit=…[&source=…][&cursor=…]`.
pub(super) fn events_query(
    core: &Arc<Core>,
    request: &CloudTranscriptParams,
) -> Result<String, RpcError> {
    let path = session_path(
        core,
        &SessionOverviewParams {
            session_id: request.session_id.clone(),
            source: None,
        },
    )?;
    query_for(&path, request)
}

fn query_for(path: &str, request: &CloudTranscriptParams) -> Result<String, RpcError> {
    let limit = request.limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT);
    let mut query = format!("{path}/events?order=desc&limit={limit}");
    // Only a source Cloud reported; without one Cloud resolves it.
    if let Some(source) = request.source.as_deref().map(str::trim) {
        if source.len() > 512 {
            return Err(RpcError::invalid_params(
                "Give a session source of at most 512 characters.",
            ));
        }
        if !source.is_empty() {
            query.push_str("&source=");
            query.push_str(&segment(source));
        }
    }
    // The cursor is opaque: sent back byte for byte, only percent-encoded.
    if let Some(cursor) = request
        .cursor
        .as_deref()
        .filter(|cursor| !cursor.is_empty())
    {
        query.push_str("&cursor=");
        query.push_str(&segment(cursor));
    }
    Ok(query)
}

/// One read's outcome.
pub(super) enum Fetched {
    Page(Value),
    /// A 503 or 501 whose reason is `session_partial`, with the
    /// `Retry-After` it gave.
    Indexing(Option<Duration>),
    Failed(RpcError),
}

/// One GET with the account's held bearer, kept as an answer so a
/// `session_partial` reason and its `Retry-After` are seen (the plain
/// request path keeps only a 5xx's status). Without a held credential, or
/// when Cloud refuses the bearer (401), the plain request path answers: it
/// renews the session, records a refusal or success, and tells an offline
/// renewal from an expired sign-in.
pub(super) async fn fetch(cloud: &dyn CloudAccess, query: &str) -> Fetched {
    let Some((site, bearer)) = cloud.credential(None).await else {
        return match cloud.request("GET", query.to_string(), None).await {
            Ok(value) => Fetched::Page(value),
            Err(error) => Fetched::Failed(overview_error(error)),
        };
    };
    let send = |site: String, bearer: Secret| async move {
        cloud_http::send_with_retry_after(
            "GET",
            format!("{}{query}", cloud_session::api_base(&site)),
            Some(bearer.expose().to_string()),
            None,
            cloud_session::REQUEST_TIMEOUT,
        )
        .await
    };
    let answer = send(site, bearer).await;
    if matches!(&answer, Ok((first, _)) if first.status == 401) {
        return match cloud.request("GET", query.to_string(), None).await {
            Ok(value) => Fetched::Page(value),
            Err(error) => Fetched::Failed(overview_error(error)),
        };
    }
    match answer {
        Ok((answer, retry_after)) => classify(&answer, retry_after),
        Err(unreachable) => Fetched::Failed(overview_error(CloudError::from(unreachable))),
    }
}

/// A Cloud answer (and its `Retry-After`) as a page, `Indexing`, or the
/// error the plain request path would have given.
pub(super) fn classify(answer: &cloud_http::Answer, retry_after: Option<Duration>) -> Fetched {
    if answer.ok() {
        return Fetched::Page(answer.body.clone());
    }
    if is_session_partial(answer.status, &answer.body) {
        return Fetched::Indexing(retry_after);
    }
    Fetched::Failed(overview_error(cloud_session::status_error(answer)))
}

/// A 503 or 501 that says the session is still being indexed: the read
/// API's `{error: {code, reason: "session_partial"}}` or the control
/// plane's `{error: "unsupported_by_backend", reason: "session_partial"}`.
pub(super) fn is_session_partial(status: u16, body: &Value) -> bool {
    if status != 503 && status != 501 {
        return false;
    }
    let named = |value: &Value| value.as_str() == Some("session_partial");
    named(&body["reason"]) || named(&body["error"]["reason"]) || named(&body["error"]["code"])
}

/// Reads until a page comes back, retrying `Indexing` up to
/// `PARTIAL_WAITS.len()` times: after the `Retry-After` Cloud asked for (at
/// least 1 s), else the matching `PARTIAL_WAITS` entry. A `Retry-After`
/// longer than `MAX_ASKED_WAIT`, or still indexing after the last retry,
/// answers `StillIndexing` at once for the app to schedule.
pub(super) async fn read_with_retries<F, Fut, S, SFut>(
    mut fetch: F,
    mut sleep: S,
) -> Result<Read, RpcError>
where
    F: FnMut(usize) -> Fut,
    Fut: std::future::Future<Output = Fetched>,
    S: FnMut(Duration) -> SFut,
    SFut: std::future::Future<Output = ()>,
{
    let mut attempt = 0;
    loop {
        match fetch(attempt).await {
            Fetched::Page(value) => return Ok(Read::Page(value)),
            Fetched::Failed(error) => return Err(error),
            Fetched::Indexing(asked) => {
                let Some(fallback) = PARTIAL_WAITS.get(attempt) else {
                    return Ok(Read::StillIndexing(asked));
                };
                let wait = match asked {
                    Some(asked) if asked > MAX_ASKED_WAIT => {
                        return Ok(Read::StillIndexing(Some(asked)))
                    }
                    Some(asked) => asked.max(MIN_ASKED_WAIT),
                    None => *fallback,
                };
                sleep(wait).await;
            }
        }
        attempt += 1;
    }
}

/// Cloud's events page as transcript entries.
pub(super) fn page(response: &Value) -> Result<CloudTranscriptPage, RpcError> {
    let events = response["events"].as_array().ok_or_else(|| {
        RpcError::new(
            ErrorKind::Internal,
            "Cloud returned invalid session events.",
        )
    })?;
    Ok(CloudTranscriptPage {
        entries: events.iter().filter_map(entry).collect(),
        next_cursor: response["nextCursor"]
            .as_str()
            .filter(|cursor| !cursor.is_empty())
            .map(str::to_string),
        still_indexing: None,
    })
}

/// What Claude Code adds to a session as the person's turn without the
/// person writing it: a SessionStart hook's context.
const HOOK_CONTEXT: &str = "SessionStart hook additional context:";

/// One event as an entry: who wrote it, and whether it is text, thinking
/// or tool work. An event with nothing to show is left out, and so are
/// copies: Claude's prompt log (`history`) repeats each prompt the
/// transcript has, and a hook's context in the person's turn is not something they wrote.
fn entry(event: &Value) -> Option<LocalTranscriptEntry> {
    let id = event["eventId"].as_str()?.to_string();
    let kind_of = event["type"].as_str().unwrap_or_default();
    if kind_of == "history" {
        return None;
    }
    let persons = matches!(event["actorRole"].as_str(), Some("user" | "human"))
        || (event["actorRole"].is_null() && kind_of == "user");
    if persons
        && event["content"]
            .as_str()
            .is_some_and(|content| content.trim_start().starts_with(HOOK_CONTEXT))
    {
        return None;
    }
    let tool = event["toolName"].as_str().filter(|name| !name.is_empty());
    let content = event["content"].as_str().unwrap_or_default();
    let kind = match kind_of {
        "tool_use" | "tool_call" => "tool_use",
        "tool_result" => "tool_result",
        "thinking" | "reasoning" => "thinking",
        _ if tool.is_some() => "tool_use",
        _ if !persons && recorded_call(content) => "tool_use",
        _ => "text",
    };
    let role = match (event["actorRole"].as_str(), kind_of) {
        (_, "tool_result") => "tool_result",
        (Some("user" | "human"), _) | (None, "user") => "user",
        (Some("system" | "developer"), _) => "system",
        _ => "assistant",
    };
    let text = if content.trim().is_empty() {
        tool?.to_string()
    } else {
        content.to_string()
    };
    let timestamp_ms = event["ts"]
        .as_str()
        .and_then(|ts| chrono::DateTime::parse_from_rfc3339(ts).ok())
        .map_or(0, |ts| ts.timestamp_millis());
    Some(LocalTranscriptEntry {
        id,
        role: role.into(),
        kind: kind.into(),
        text,
        image_path: None,
        timestamp_ms,
        truncated: event["contentTruncated"].as_bool().unwrap_or(false),
    })
}

/// Whether an agent's `content` is a tool call some uploads record as its
/// text, `<tool> {"<argument>": …}` (Codex's `exec {"input": …}`), rather
/// than as a tool event. A message that happens to open with a word and a
/// brace is prose, so the brace must open a JSON object on the same line.
fn recorded_call(content: &str) -> bool {
    let Some((name, arguments)) = content.split_once(' ') else {
        return false;
    };
    // A sentence's last word ends with its full stop; a tool's name does not.
    !name.is_empty()
        && !name.ends_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
        && arguments.starts_with("{\"")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_become_entries_newest_first_with_the_next_cursor() {
        let response = json!({
            "sessionId": "s",
            "nextCursor": "c-2",
            "events": [
                {"eventId": "e3", "type": "assistant", "actorRole": "assistant",
                 "content": "Done.", "ts": "2026-11-22T10:00:02Z", "contentTruncated": false},
                {"eventId": "e2", "type": "tool_use", "actorRole": "assistant",
                 "content": null, "toolName": "Bash", "ts": "2026-11-22T10:00:01Z"},
                {"eventId": "e1", "type": "user", "actorRole": "user",
                 "content": "Fix CI", "ts": "2026-11-22T10:00:00Z"},
                {"eventId": "e0", "type": "assistant", "actorRole": "assistant",
                 "content": "  ", "ts": "2026-11-22T09:59:59Z"}
            ]
        });
        let page = page(&response).unwrap();
        assert_eq!(page.next_cursor.as_deref(), Some("c-2"));
        let shown: Vec<(&str, &str, &str, &str)> = page
            .entries
            .iter()
            .map(|entry| {
                (
                    entry.id.as_str(),
                    entry.role.as_str(),
                    entry.kind.as_str(),
                    entry.text.as_str(),
                )
            })
            .collect();
        assert_eq!(
            shown,
            [
                ("e3", "assistant", "text", "Done."),
                ("e2", "assistant", "tool_use", "Bash"),
                ("e1", "user", "text", "Fix CI"),
            ]
        );
        assert!(page.entries[0].timestamp_ms > page.entries[2].timestamp_ms);
    }

    #[test]
    fn a_tool_call_recorded_as_agent_text_is_a_tool_call() {
        let event = |content: &str, role: &str| {
            json!({"eventId": "e", "type": "assistant", "actorRole": role, "toolName": null,
                   "content": content, "ts": "2026-11-26T18:29:24Z", "contentTruncated": true})
        };
        let call =
            "exec {\"input\":\"text(await tools.exec_command({cmd:`cat AGENTS.md`}))\n[truncated]";
        let entry = entry(&event(call, "assistant")).unwrap();
        assert_eq!(
            (entry.role.as_str(), entry.kind.as_str()),
            ("assistant", "tool_use")
        );
        assert_eq!(entry.text, call);
        for prose in [
            "Done. {\"ok\": true} came back",
            "Here is the config:\n{\"a\": 1}",
            "exec { not json",
            "Ready",
        ] {
            assert_eq!(entry_kind(&event(prose, "assistant")), "text", "{prose}");
        }
        // A person typing the same shape is still a person's message.
        assert_eq!(entry_kind(&event(call, "user")), "text");
    }

    fn entry_kind(event: &Value) -> String {
        entry(event).unwrap().kind
    }

    #[test]
    fn prompt_log_copies_and_hook_context_are_left_out() {
        let page = page(&json!({"events": [
            {"eventId": "h1", "type": "history", "actorRole": "user", "content": "ping"},
            {"eventId": "u1", "type": "user", "actorRole": "user",
             "content": "SessionStart hook additional context: This session joins"},
            {"eventId": "u2", "type": "user", "actorRole": "user", "content": "ping"},
        ]}))
        .unwrap();
        let ids: Vec<&str> = page.entries.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["u2"]);
        // An agent quoting the hook's words is still the agent's text.
        let quoted = super::page(&json!({"events": [
            {"eventId": "a1", "type": "assistant", "actorRole": "assistant",
             "content": "SessionStart hook additional context: is what you saw"},
        ]}))
        .unwrap();
        assert_eq!(quoted.entries.len(), 1);
    }

    #[test]
    fn a_page_without_events_is_refused() {
        assert!(page(&json!({"sessionId": "s"})).is_err());
        let end = page(&json!({"events": [], "nextCursor": null})).unwrap();
        assert!(end.entries.is_empty() && end.next_cursor.is_none());
    }

    fn params(source: Option<&str>, cursor: Option<&str>) -> CloudTranscriptParams {
        CloudTranscriptParams {
            session_id: "s".into(),
            source: source.map(str::to_string),
            cursor: cursor.map(str::to_string),
            limit: None,
        }
    }

    #[test]
    fn a_reported_source_is_sent_and_the_cursor_returns_verbatim() {
        let cursor = "b96c1:eyJvIjo0Mn0+/==&x";
        let query = query_for(
            "/workspaces/w/reflex/sessions/s",
            &params(Some("claude"), Some(cursor)),
        )
        .unwrap();
        let url = url::Url::parse(&format!("https://x{query}")).unwrap();
        let pairs: std::collections::BTreeMap<_, _> = url.query_pairs().into_owned().collect();
        assert_eq!(pairs["source"], "claude");
        assert_eq!(
            pairs["cursor"], cursor,
            "the opaque cursor round-trips byte for byte"
        );
        assert_eq!(pairs["order"], "desc");
        let named = query_for("/p", &params(Some("codex"), None)).unwrap();
        assert_eq!(named, "/p/events?order=desc&limit=200&source=codex");
        // Without a reported source it is left out and Cloud resolves it.
        let unnamed = query_for("/p", &params(None, None)).unwrap();
        assert_eq!(unnamed, "/p/events?order=desc&limit=200");
        assert_eq!(query_for("/p", &params(Some(" "), None)).unwrap(), unnamed);
        assert!(query_for("/p", &params(Some(&"x".repeat(513)), None)).is_err());
    }

    #[test]
    fn session_partial_is_recognised_in_either_body() {
        let native = json!({"error": {"code": "unavailable", "reason": "session_partial"}});
        let control = json!({"error": "unsupported_by_backend", "reason": "session_partial"});
        assert!(is_session_partial(503, &native));
        assert!(is_session_partial(501, &control));
        assert!(!is_session_partial(500, &native));
        assert!(!is_session_partial(
            503,
            &json!({"error": "relayhistory_session_failed"})
        ));
        let answer = |status, body| cloud_http::Answer { status, body };
        assert!(matches!(
            classify(&answer(503, native), None),
            Fetched::Indexing(None)
        ));
        assert!(matches!(
            classify(&answer(200, json!({"events": []})), None),
            Fetched::Page(_)
        ));
        let failed = answer(503, json!({"error": "relayhistory_session_failed"}));
        match classify(&failed, Some(Duration::from_secs(5))) {
            Fetched::Failed(error) => assert_ne!(error.message, STILL_INDEXING),
            _ => panic!("another 503 is a failure"),
        }
    }

    /// `read_with_retries` with recorded waits and no real sleeping.
    async fn retried(answers: Vec<Fetched>) -> (Result<Read, RpcError>, usize, Vec<Duration>) {
        let mut answers = answers.into_iter();
        let mut fetches = 0;
        let mut sleeps = Vec::new();
        let result = read_with_retries(
            |_| {
                fetches += 1;
                std::future::ready(answers.next().expect("an answer per fetch"))
            },
            |wait| {
                sleeps.push(wait);
                std::future::ready(())
            },
        )
        .await;
        (result, fetches, sleeps)
    }

    #[tokio::test]
    async fn session_partial_is_retried_then_the_page_opens() {
        let (result, fetches, sleeps) = retried(vec![
            Fetched::Indexing(None),
            Fetched::Indexing(None),
            Fetched::Page(json!({"events": []})),
        ])
        .await;
        assert_eq!(result.unwrap(), Read::Page(json!({"events": []})));
        assert_eq!(fetches, 3);
        assert_eq!(sleeps, [Duration::from_secs(1), Duration::from_secs(2)]);
    }

    #[tokio::test]
    async fn indexing_retries_stop_at_the_cap_as_still_indexing() {
        let (result, fetches, sleeps) =
            retried((0..4).map(|_| Fetched::Indexing(None)).collect()).await;
        assert_eq!(result.unwrap(), Read::StillIndexing(None));
        assert_eq!(fetches, PARTIAL_WAITS.len() + 1);
        assert_eq!(sleeps, PARTIAL_WAITS);
        let page = still_indexing_page(None);
        assert!(page.entries.is_empty());
        assert_eq!(
            page.still_indexing,
            Some(StillIndexing {
                retry_after_secs: 5
            })
        );
        // Any other failure is answered at once, without a retry.
        let (refused, fetches, _) =
            retried(vec![Fetched::Failed(RpcError::invalid_params("no"))]).await;
        assert!(refused.is_err());
        assert_eq!(fetches, 1);
    }

    #[tokio::test]
    async fn the_asked_retry_after_is_waited_and_a_long_one_handed_to_the_app() {
        let asked = |seconds| Fetched::Indexing(Some(Duration::from_secs(seconds)));
        let (result, fetches, sleeps) =
            retried(vec![asked(7), asked(0), asked(10), asked(3)]).await;
        // 7 s as asked, 0 raised to 1 s, 10 s (the most waited here); then the cap.
        assert_eq!(sleeps, [7, 1, 10].map(Duration::from_secs));
        assert_eq!(fetches, 4);
        assert_eq!(
            result.unwrap(),
            Read::StillIndexing(Some(Duration::from_secs(3)))
        );
        // A Retry-After of 60 s is not waited in the core: handed back at once.
        let (result, fetches, sleeps) = retried(vec![asked(60)]).await;
        assert_eq!(
            result.unwrap(),
            Read::StillIndexing(Some(Duration::from_secs(60)))
        );
        assert_eq!((fetches, sleeps.len()), (1, 0));
        assert_eq!(
            still_indexing_page(Some(Duration::from_secs(60))).still_indexing,
            Some(StillIndexing {
                retry_after_secs: 60
            })
        );
    }

    #[test]
    fn a_session_partial_keeps_the_retry_after_it_gave() {
        let answer = cloud_http::Answer {
            status: 503,
            body: json!({"error": "unavailable", "reason": "session_partial"}),
        };
        let asked = Some(Duration::from_secs(9));
        assert!(matches!(classify(&answer, asked), Fetched::Indexing(got) if got == asked));
    }

    mod fetching {
        use super::super::*;
        use agent_relay_node::relay::cloud_session::{AgentOwner, CloudAccount};
        use futures_util::future::BoxFuture;
        use std::io::{BufRead, BufReader, Write};
        use std::net::TcpListener;
        use std::sync::Mutex;

        /// A Cloud whose held credential points at a local server, and whose
        /// plain request path answers `fallback`, recording each call.
        struct LocalCloud {
            site: String,
            fallback: Result<Value, CloudError>,
            requests: Mutex<Vec<String>>,
        }

        impl CloudAccess for LocalCloud {
            fn account(&self) -> Option<CloudAccount> {
                None
            }
            fn agent_owner(&self) -> Option<AgentOwner> {
                None
            }
            fn request(
                &self,
                _: &'static str,
                path: String,
                _: Option<Value>,
            ) -> BoxFuture<'_, Result<Value, CloudError>> {
                self.requests.lock().unwrap().push(path);
                let answer = self.fallback.clone();
                Box::pin(async move { answer })
            }
            fn credential(&self, _: Option<Secret>) -> BoxFuture<'_, Option<(String, Secret)>> {
                let site = self.site.clone();
                Box::pin(async move { Some((site, Secret::new("token"))) })
            }
        }

        /// Serves one request with `response` and returns the request line.
        fn serve(response: String) -> (String, std::thread::JoinHandle<String>) {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let site = format!("http://{}", listener.local_addr().unwrap());
            let server = std::thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(&mut stream);
                let mut first = String::new();
                reader.read_line(&mut first).unwrap();
                loop {
                    let mut line = String::new();
                    assert!(reader.read_line(&mut line).unwrap() > 0);
                    if line == "\r\n" {
                        break;
                    }
                }
                drop(reader);
                stream.write_all(response.as_bytes()).unwrap();
                first
            });
            (site, server)
        }

        fn http(status: &str, extra: &str, body: &str) -> String {
            format!(
                "HTTP/1.1 {status}\r\n{extra}Content-Length: {}\r\n\r\n{body}",
                body.len()
            )
        }

        fn cloud(site: String) -> LocalCloud {
            LocalCloud {
                site,
                fallback: Ok(json!({"events": [], "via": "request"})),
                requests: Mutex::new(Vec::new()),
            }
        }

        #[tokio::test]
        async fn a_session_partial_503_is_indexing_with_its_retry_after() {
            let (site, server) = serve(http(
                "503 Service Unavailable",
                "Retry-After: 12\r\n",
                r#"{"error":"relayhistory_session_failed","reason":"session_partial"}"#,
            ));
            let cloud = cloud(site);
            let fetched = fetch(
                &cloud,
                "/workspaces/w/reflex/sessions/s/events?source=claude",
            )
            .await;
            let line = server.join().unwrap();
            assert!(line.starts_with(
                "GET /cloud/api/v1/workspaces/w/reflex/sessions/s/events?source=claude "
            ));
            assert!(
                matches!(fetched, Fetched::Indexing(Some(wait)) if wait == Duration::from_secs(12))
            );
            assert!(cloud.requests.lock().unwrap().is_empty());
        }

        #[tokio::test]
        async fn a_page_is_read_from_the_held_credential() {
            let (site, server) = serve(http("200 OK", "", r#"{"events":[]}"#));
            let cloud = cloud(site);
            let fetched = fetch(&cloud, "/p/events").await;
            server.join().unwrap();
            assert!(matches!(fetched, Fetched::Page(value) if value == json!({"events": []})));
        }

        #[tokio::test]
        async fn a_refused_bearer_goes_through_the_request_path() {
            let (site, server) = serve(http("401 Unauthorized", "", "{}"));
            let mut refused = cloud(site);
            let fetched = fetch(&refused, "/p/events").await;
            server.join().unwrap();
            assert!(matches!(&fetched, Fetched::Page(value) if value["via"] == "request"));
            assert_eq!(*refused.requests.lock().unwrap(), ["/p/events"]);
            // Offline renewal stays a retryable failure, not "sign in again".
            let (site, server) = serve(http("401 Unauthorized", "", "{}"));
            refused = LocalCloud {
                fallback: Err(CloudError::Unreachable),
                ..cloud(site)
            };
            let fetched = fetch(&refused, "/p/events").await;
            server.join().unwrap();
            match fetched {
                Fetched::Failed(error) => assert_eq!(error.data.kind, ErrorKind::CloudFailed),
                _ => panic!("an unreachable renewal is a failure"),
            }
        }

        #[tokio::test]
        async fn another_5xx_is_a_failure_not_indexing() {
            let (site, server) = serve(http(
                "503 Service Unavailable",
                "Retry-After: 5\r\n",
                r#"{"error":"not_configured"}"#,
            ));
            let cloud = cloud(site);
            let fetched = fetch(&cloud, "/p/events").await;
            server.join().unwrap();
            assert!(matches!(fetched, Fetched::Failed(_)));
        }
    }
}
