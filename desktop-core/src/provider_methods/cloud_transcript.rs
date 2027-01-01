//! `sessions.cloud_transcript`: one page of an uploaded session from Cloud's
//! session events (`GET …/reflex/sessions/:id/events`), newest first, as
//! transcript entries the apps already draw.

use super::*;
use crate::contract::cloud_transcript::{CloudTranscriptPage, CloudTranscriptParams};
use agent_relay_node::relay::cloud_session::CloudAccess;
use agent_relay_node::relay::contract::transcript::LocalTranscriptEntry;
use agent_relay_node::relay::{cloud_http, cloud_session};
use std::time::Duration;
mod budget;
mod fetch;
use budget::Budget;

/// The page size when none is asked for, and the most Cloud gives.
const DEFAULT_LIMIT: u32 = 200;
const MAX_LIMIT: u32 = 1000;

/// Reads after the first that a `session_partial` answer gets, and the wait
/// before each when Cloud names none: the session is in Cloud but its index
/// is still catching up. A `Retry-After` Cloud gives is waited instead,
/// between `MIN_ASKED_WAIT` and `MAX_ASKED_WAIT`.
const PARTIAL_WAITS: [Duration; 3] = [
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(4),
];

const MIN_ASKED_WAIT: Duration = Duration::from_secs(1);
const MAX_ASKED_WAIT: Duration = Duration::from_secs(10);

/// What the app shows when the session is still being indexed after the
/// retries: a state that clears on its own, not a failure.
pub(super) const STILL_INDEXING: &str =
    "This session is still being indexed. It will open in a moment; try again shortly.";

pub(super) async fn read(
    core: &Arc<Core>,
    account: &Arc<crate::account::Account>,
    request: CloudTranscriptParams,
) -> Result<CloudTranscriptPage, RpcError> {
    let weak = Arc::downgrade(core);
    let account = account.clone();
    let lane = account.transcript_reads.clone();
    let runtime = tokio::runtime::Handle::current();
    budget::run(lane, move |budget| {
        runtime.block_on(async move {
            budget.check()?;
            let scope = fetch::Scope::capture(&account, weak.clone())?;
            let query = {
                let core = weak.upgrade().ok_or_else(budget::expired)?;
                events_query(&core, &request)?
            };
            scope.check(&account)?;
            let response = read_with_budget(
                |_| fetch::fetch(&account, &scope, &query, &budget),
                |wait| tokio::time::sleep(wait),
                &budget,
            )
            .await?;
            budget.check()?;
            scope.check(&account)?;
            page(&response)
        })
    })
    .await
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
/// `PARTIAL_WAITS.len()` times: after the `Retry-After` Cloud asked for
/// (1–10 s), else the matching `PARTIAL_WAITS` entry. After the last it
/// answers `STILL_INDEXING`, carrying the last asked delay as its retry-after.
async fn read_with_budget<F, Fut, S, SFut>(
    mut fetch: F,
    mut sleep: S,
    budget: &Budget,
) -> Result<Value, RpcError>
where
    F: FnMut(usize) -> Fut,
    Fut: std::future::Future<Output = Fetched>,
    S: FnMut(Duration) -> SFut,
    SFut: std::future::Future<Output = ()>,
{
    let mut last_asked = None;
    for attempt in 0..=PARTIAL_WAITS.len() {
        budget.check()?;
        match fetch(attempt).await {
            Fetched::Page(value) => return Ok(value),
            Fetched::Failed(error) => return Err(error),
            Fetched::Indexing(asked) => {
                last_asked = asked;
                let Some(fallback) = PARTIAL_WAITS.get(attempt) else {
                    break;
                };
                let wait = asked.map_or(*fallback, |asked| {
                    asked.clamp(MIN_ASKED_WAIT, MAX_ASKED_WAIT)
                });
                if wait >= budget.remaining()? {
                    break;
                }
                sleep(wait).await;
            }
        }
    }
    let mut error = RpcError::new(ErrorKind::CloudFailed, STILL_INDEXING);
    error.retry_after_secs = last_asked.map(|asked| asked.as_secs().max(1));
    Err(error)
}

#[cfg(test)]
async fn read_with_retries<F, Fut, S, SFut>(fetch: F, sleep: S) -> Result<Value, RpcError>
where
    F: FnMut(usize) -> Fut,
    Fut: std::future::Future<Output = Fetched>,
    S: FnMut(Duration) -> SFut,
    SFut: std::future::Future<Output = ()>,
{
    read_with_budget(fetch, sleep, &Budget::new()).await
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
    // Preserve recorded block metadata when the reader supplies it. Unknown or
    // absent values keep the existing legacy classification below.
    let native_kind = event["nativeKind"]
        .as_str()
        .filter(|kind| matches!(*kind, "text" | "thinking" | "tool_use" | "tool_result"));
    let kind = native_kind.unwrap_or_else(|| match kind_of {
        "tool_use" | "tool_call" => "tool_use",
        "tool_result" => "tool_result",
        "thinking" | "reasoning" => "thinking",
        _ if tool.is_some() => "tool_use",
        _ if !persons && recorded_call(content) => "tool_use",
        _ => "text",
    });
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

    #[test]
    fn recorded_native_kind_precedes_legacy_heuristics_without_changing_other_fields() {
        let base = json!({"eventId": "synthetic-block", "type": "assistant",
            "actorRole": "assistant", "content": r#"exec {"input":"synthetic"}"#,
            "ts": "2026-11-26T18:29:24Z", "contentTruncated": true});
        let original = entry(&base).unwrap();
        for kind in ["text", "thinking", "tool_use", "tool_result"] {
            let mut event = base.clone();
            event["nativeKind"] = json!(kind);
            let recorded = entry(&event).unwrap();
            assert_eq!(recorded.kind, kind);
            assert_eq!(recorded.id, original.id);
            assert_eq!(recorded.role, original.role);
            assert_eq!(recorded.text, original.text);
            assert_eq!(recorded.timestamp_ms, original.timestamp_ms);
            assert_eq!(recorded.truncated, original.truncated);
        }
    }

    #[test]
    fn absent_unknown_or_malformed_native_kind_retains_legacy_classification() {
        let base = json!({"eventId": "synthetic-block", "type": "assistant",
            "actorRole": "assistant", "toolName": "SyntheticTool",
            "content": "Synthetic content", "ts": "2026-11-26T18:29:24Z"});
        assert_eq!(entry_kind(&base), "tool_use");
        for value in [
            Value::Null,
            json!("reasoning"),
            json!("unknown"),
            json!(1),
            json!({}),
            json!(["thinking"]),
        ] {
            let mut event = base.clone();
            event["nativeKind"] = value;
            assert_eq!(entry_kind(&event), entry_kind(&base));
        }
        let mut explicit = base;
        explicit["nativeKind"] = json!("text");
        assert_eq!(entry_kind(&explicit), "text");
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
        let answer = |status, body| cloud_http::Answer {
            status,
            body,
            retry_after_secs: None,
        };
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

    #[tokio::test]
    async fn session_partial_is_retried_then_the_page_opens() {
        let mut sleeps = Vec::new();
        let mut answers = vec![
            Fetched::Indexing(None),
            Fetched::Indexing(None),
            Fetched::Page(json!({"events": []})),
        ]
        .into_iter();
        let mut fetches = 0;
        let value = read_with_retries(
            |_| {
                fetches += 1;
                std::future::ready(answers.next().unwrap())
            },
            |wait| {
                sleeps.push(wait);
                std::future::ready(())
            },
        )
        .await
        .unwrap();
        assert_eq!(value, json!({"events": []}));
        assert_eq!(fetches, 3);
        assert_eq!(sleeps, [Duration::from_secs(1), Duration::from_secs(2)]);
    }

    #[tokio::test]
    async fn indexing_retries_stop_at_the_cap_with_a_clear_message() {
        let mut fetches = 0;
        let mut sleeps = Vec::new();
        let error = read_with_retries(
            |_| {
                fetches += 1;
                std::future::ready(Fetched::Indexing(None))
            },
            |wait| {
                sleeps.push(wait);
                std::future::ready(())
            },
        )
        .await
        .unwrap_err();
        assert_eq!(fetches, PARTIAL_WAITS.len() + 1);
        assert_eq!(sleeps, PARTIAL_WAITS);
        assert_eq!(error.message, STILL_INDEXING);
        // Any other failure is answered at once, without a retry.
        let mut fetches = 0;
        let refused = read_with_retries(
            |_| {
                fetches += 1;
                std::future::ready(Fetched::Failed(RpcError::invalid_params("no")))
            },
            |_| std::future::ready(()),
        )
        .await;
        assert!(refused.is_err());
        assert_eq!(fetches, 1);
    }

    #[tokio::test]
    async fn the_asked_retry_after_is_waited_within_bounds() {
        let asked = [Some(7), Some(0), Some(600), None].map(|s| s.map(Duration::from_secs));
        let mut fetches = 0;
        let mut sleeps = Vec::new();
        let error = read_with_retries(
            |attempt| {
                fetches += 1;
                std::future::ready(Fetched::Indexing(asked[attempt.min(3)]))
            },
            |wait| {
                sleeps.push(wait);
                std::future::ready(())
            },
        )
        .await
        .unwrap_err();
        assert_eq!(fetches, 4);
        // 7 s as asked, 0 raised to 1 s, 600 s capped at 10 s.
        assert_eq!(sleeps, [7, 1, 10].map(Duration::from_secs));
        assert_eq!(error.message, STILL_INDEXING);
        assert_eq!(
            error.retry_after_secs, None,
            "the last answer asked for no delay"
        );
        // The last asked delay rides on the final error.
        let error = read_with_retries(
            |_| std::future::ready(Fetched::Indexing(Some(Duration::from_secs(30)))),
            |_| std::future::ready(()),
        )
        .await
        .unwrap_err();
        assert_eq!(error.retry_after_secs, Some(30));
    }

    #[test]
    fn a_session_partial_keeps_the_retry_after_it_gave() {
        let answer = cloud_http::Answer {
            status: 503,
            body: json!({"error": "unavailable", "reason": "session_partial"}),
            retry_after_secs: None,
        };
        let asked = Some(Duration::from_secs(9));
        assert!(matches!(classify(&answer, asked), Fetched::Indexing(got) if got == asked));
    }
    #[tokio::test(start_paused = true)]
    async fn partial_wait_does_not_retry_early_when_it_cannot_fit_the_shared_budget() {
        let budget = Budget::new();
        let mut calls = 0;
        let mut sleeps = 0;
        let error = read_with_budget(
            |_| {
                calls += 1;
                async {
                    tokio::time::sleep(Duration::from_secs(8)).await;
                    Fetched::Indexing(Some(Duration::from_secs(10)))
                }
            },
            |wait| {
                sleeps += 1;
                tokio::time::sleep(wait)
            },
            &budget,
        )
        .await
        .unwrap_err();
        assert_eq!(calls, 2);
        assert_eq!(sleeps, 1);
        assert_eq!(error.message, STILL_INDEXING);
        assert_eq!(error.retry_after_secs, Some(10));
    }
    #[tokio::test(start_paused = true)]
    async fn a_network_deadline_after_partial_is_not_reported_as_indexing() {
        let budget = Budget::new();
        let mut calls = 0;
        let error = read_with_budget(
            |_| {
                calls += 1;
                let first = calls == 1;
                let budget = budget.clone();
                async move {
                    if first {
                        Fetched::Indexing(None)
                    } else {
                        tokio::time::sleep(Duration::from_secs(27)).await;
                        Fetched::Failed(budget.check().unwrap_err())
                    }
                }
            },
            tokio::time::sleep,
            &budget,
        )
        .await
        .unwrap_err();
        assert_eq!(calls, 2);
        assert_ne!(error.message, STILL_INDEXING);
        assert_eq!(error.retry_after_secs, None);
    }
}
