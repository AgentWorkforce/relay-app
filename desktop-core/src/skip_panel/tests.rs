use super::*;
use std::collections::VecDeque;

/// Answers each tool from a queue of canned results and records calls.
#[derive(Default)]
struct FakeHost {
    owner: Mutex<Option<Owner>>,
    answers: Mutex<BTreeMap<String, VecDeque<Result<Value, ToolError>>>>,
    calls: Mutex<Vec<(String, Value)>>,
}

impl FakeHost {
    fn signed_in(account: &str) -> Arc<Self> {
        let host = Arc::new(Self::default());
        host.sign_in(account);
        host
    }

    fn sign_in(&self, account: &str) {
        *self.owner.lock().unwrap() = Some(Owner {
            site_url: "https://agentrelay.test".into(),
            workspace_id: "ws".into(),
            account_id: account.into(),
        });
    }

    fn answer(&self, tool: &str, result: Result<Value, ToolError>) {
        self.answers
            .lock()
            .unwrap()
            .entry(tool.into())
            .or_default()
            .push_back(result);
    }

    fn calls(&self, tool: &str) -> Vec<Value> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|(name, _)| name == tool)
            .map(|(_, args)| args.clone())
            .collect()
    }
}

impl Host for FakeHost {
    fn owner(&self) -> Option<Owner> {
        self.owner.lock().unwrap().clone()
    }

    fn tool<'a>(
        &'a self,
        _owner: &'a Owner,
        name: &'a str,
        arguments: Value,
    ) -> BoxFuture<'a, Result<Value, ToolError>> {
        self.calls.lock().unwrap().push((name.into(), arguments));
        let next = self
            .answers
            .lock()
            .unwrap()
            .get_mut(name)
            .and_then(VecDeque::pop_front)
            .unwrap_or(Err(ToolError::Unreachable));
        Box::pin(async move { next })
    }
}

fn code(kind: ErrorKind) -> i64 {
    RpcError::new(kind, "").code
}

struct Harness {
    dir: tempfile::TempDir,
    host: Arc<FakeHost>,
    panel: SkipPanel,
}

fn harness(environment: Option<&str>) -> Harness {
    let dir = tempfile::tempdir().unwrap();
    let host = FakeHost::signed_in("person");
    let panel = SkipPanel::new(
        dir.path(),
        environment.map(str::to_string),
        None,
        host.clone(),
    );
    Harness { dir, host, panel }
}

fn on() -> Harness {
    harness(Some("1"))
}

fn message(id: &str, mine: bool, text: &str) -> Value {
    json!({"message_id": id, "sender": if mine {"khaliq"} else {"skip"}, "text": text,
           "created_at": "2026-11-29T03:00:00.000Z", "thread_id": null, "mine": mine})
}

fn page(messages: Vec<Value>, earlier: Value) -> Result<Value, ToolError> {
    Ok(json!({"you": "khaliq", "conversation_id": "dm_1", "messages": messages, "earlier": earlier}))
}

async fn granted() -> Harness {
    let h = on();
    h.host.answer("read_relay_conversation", page(vec![], Value::Null));
    assert_eq!(h.panel.refresh().await.access, SkipAccess::Granted);
    h
}

#[test]
fn the_panel_is_off_by_default_and_the_environment_wins() {
    assert!(!enabled(None, false));
    assert!(enabled(None, true));
    assert!(enabled(Some("1"), false));
    assert!(enabled(Some("true"), false));
    assert!(!enabled(Some("0"), true));
    assert!(enabled(Some("maybe"), true));
    let h = harness(None);
    assert_eq!(h.panel.state().access, SkipAccess::Off);
    assert!(!h.panel.state().enabled_by_environment);
    assert_eq!(h.panel.set_enabled(true).unwrap().access, SkipAccess::Pending);
    let forced = harness(Some("0"));
    forced.panel.set_enabled(true).unwrap();
    let state = forced.panel.state();
    assert_eq!(state.access, SkipAccess::Off);
    assert!(state.enabled_by_environment);
}

#[tokio::test]
async fn nothing_is_asked_while_off_or_signed_out() {
    let h = harness(None);
    assert_eq!(h.panel.refresh().await.access, SkipAccess::Off);
    let h = on();
    *h.host.owner.lock().unwrap() = None;
    assert_eq!(h.panel.refresh().await.access, SkipAccess::SignedOut);
    assert!(h.host.calls.lock().unwrap().is_empty());
}

#[tokio::test]
async fn access_waits_for_a_successful_read_even_an_empty_one() {
    let h = on();
    assert_eq!(h.panel.state().access, SkipAccess::Pending);
    let state = h.panel.refresh().await;
    assert_eq!(state.access, SkipAccess::Pending);
    assert_eq!(state.notice.as_deref(), Some(NOTICE_UNREACHABLE));
    h.host.answer("read_relay_conversation", page(vec![], Value::Null));
    let state = h.panel.refresh().await;
    assert_eq!(state.access, SkipAccess::Granted);
    assert!(state.messages.is_empty());
    assert_eq!(
        h.host.calls("read_relay_conversation")[0],
        json!({"agent": "skip", "limit": 30})
    );
}

#[tokio::test]
async fn sending_needs_access_first() {
    let h = on();
    let error = h.panel.send("hello", "client-0001").await.unwrap_err();
    assert_eq!(error.code, code(ErrorKind::Refused));
    assert!(h.host.calls("send_relay_message").is_empty());
}

#[tokio::test]
async fn a_send_goes_as_the_person_with_one_key_and_shows_accepted() {
    let h = granted().await;
    h.host.answer(
        "send_relay_message",
        Ok(json!({"message_id": "200", "conversation_id": "dm_1", "status": "queued_unconfirmed"})),
    );
    let state = h.panel.send("  Status?  ", "client-0001").await.unwrap();
    assert_eq!(
        h.host.calls("send_relay_message"),
        vec![json!({"to": "skip", "text": "Status?", "as_person": true,
                    "idempotency_key": "desktop-skip-client-0001"})]
    );
    assert!(state.outbox.is_empty());
    assert_eq!(state.messages.len(), 1);
    assert_eq!(state.messages[0].status, Some(SkipStatus::Accepted));
    // The same id again is the same message: nothing more is sent.
    h.panel.send("Status?", "client-0001").await.unwrap();
    assert_eq!(h.host.calls("send_relay_message").len(), 1);
}

#[tokio::test]
async fn an_unclear_send_is_kept_and_retried_with_the_same_key() {
    let h = granted().await;
    h.host.answer("send_relay_message", Err(ToolError::Unreachable));
    let state = h.panel.send("Status?", "client-0002").await.unwrap();
    assert_eq!(state.outbox[0].state, SkipOutgoingState::Retrying);
    assert_eq!(state.notice.as_deref(), Some(NOTICE_UNREACHABLE));
    // It survives the core restarting.
    let again = SkipPanel::new(h.dir.path(), Some("1".into()), None, h.host.clone());
    assert_eq!(again.state().outbox.len(), 1);
    h.host.answer("read_relay_conversation", page(vec![], Value::Null));
    h.host.answer("send_relay_message", Ok(json!({"message_id": "201"})));
    let state = again.refresh().await;
    assert!(state.outbox.is_empty());
    let keys: Vec<Value> = h
        .host
        .calls("send_relay_message")
        .into_iter()
        .map(|call| call["idempotency_key"].clone())
        .collect();
    assert_eq!(keys, vec![json!("desktop-skip-client-0002"); 2]);
}

#[tokio::test]
async fn a_refused_send_waits_for_retry_or_discard() {
    let h = granted().await;
    h.host
        .answer("send_relay_message", Err(ToolError::Failed("Unknown agent skip".into())));
    let state = h.panel.send("Status?", "client-0003").await.unwrap();
    assert_eq!(state.outbox[0].state, SkipOutgoingState::Failed);
    assert_eq!(state.outbox[0].error.as_deref(), Some("Unknown agent skip"));
    // A refresh does not resend a refused message by itself.
    h.host.answer("read_relay_conversation", page(vec![], Value::Null));
    h.panel.refresh().await;
    assert_eq!(h.host.calls("send_relay_message").len(), 1);
    h.host.answer("send_relay_message", Ok(json!({"message_id": "202"})));
    assert!(h.panel.retry("client-0003").await.unwrap().outbox.is_empty());
    assert_eq!(
        h.host.calls("send_relay_message")[1]["idempotency_key"],
        "desktop-skip-client-0003"
    );
    assert_eq!(
        h.panel.retry("client-0003").await.unwrap_err().code,
        code(ErrorKind::NotFound)
    );
    h.host
        .answer("send_relay_message", Err(ToolError::Failed("nope".into())));
    h.panel.send("Again", "client-0004").await.unwrap();
    assert!(h.panel.discard("client-0004").unwrap().outbox.is_empty());
}

#[tokio::test]
async fn bad_messages_are_refused_before_anything_is_saved() {
    let h = granted().await;
    for (text, id) in [("   ", "client-0005"), ("hi", "short"), ("hi", "bad id with spaces")] {
        assert_eq!(
            h.panel.send(text, id).await.unwrap_err().code,
            code(ErrorKind::InvalidParams)
        );
    }
    let long = "x".repeat(TEXT_CHARS + 1);
    assert!(h.panel.send(&long, "client-0005").await.is_err());
    assert!(h.panel.state().outbox.is_empty());
}

#[tokio::test]
async fn a_refused_read_forgets_the_conversation_and_shows_nothing() {
    let h = on();
    h.host.answer(
        "read_relay_conversation",
        page(vec![message("100", true, "hi"), message("101", false, "hello")], Value::Null),
    );
    assert_eq!(h.panel.refresh().await.messages.len(), 2);
    h.host.answer("read_relay_conversation", Err(ToolError::Refused));
    let state = h.panel.refresh().await;
    assert_eq!(state.access, SkipAccess::Refused);
    assert!(state.messages.is_empty());
    let saved = load(&h.panel.path(&h.host.owner().unwrap()));
    assert!(saved.messages.is_empty() && !saved.granted);
    assert!(h.panel.send("hi", "client-0006").await.is_err());
    h.host.answer("read_relay_conversation", page(vec![], Value::Null));
    assert_eq!(h.panel.refresh().await.access, SkipAccess::Granted);
}

#[tokio::test]
async fn another_owner_never_sees_the_last_ones_conversation() {
    let h = on();
    h.host.answer(
        "read_relay_conversation",
        page(vec![message("100", true, "secret")], Value::Null),
    );
    h.panel.refresh().await;
    let first = h.panel.path(&h.host.owner().unwrap());
    assert!(first.exists());
    h.host.sign_in("someone-else");
    let state = h.panel.state();
    assert_eq!(state.access, SkipAccess::Pending);
    assert!(state.messages.is_empty());
    assert!(!first.exists());
}

#[tokio::test]
async fn older_pages_load_before_the_first_message() {
    let h = on();
    h.host.answer(
        "read_relay_conversation",
        page(vec![message("110", true, "b"), message("111", false, "c")], json!("110")),
    );
    let state = h.panel.refresh().await;
    assert!(state.has_earlier);
    h.host.answer(
        "read_relay_conversation",
        page(vec![message("90", false, "a")], Value::Null),
    );
    let state = h.panel.earlier().await;
    assert_eq!(
        h.host.calls("read_relay_conversation")[1],
        json!({"agent": "skip", "limit": 30, "before": "110"})
    );
    let ids: Vec<&str> = state.messages.iter().map(|m| m.message_id.as_str()).collect();
    assert_eq!(ids, ["90", "110", "111"]);
    assert!(!state.has_earlier);
}

#[tokio::test]
async fn statuses_come_from_receipts_and_skips_replies() {
    let h = on();
    h.host.answer(
        "read_relay_conversation",
        page(
            vec![
                message("100", true, "first"),
                message("101", false, "answer"),
                message("102", true, "second"),
            ],
            Value::Null,
        ),
    );
    h.host.answer(
        "get_relay_message_status",
        Ok(json!({"message_id": "102", "receipts": [{"status": "consumed"}]})),
    );
    let state = h.panel.refresh().await;
    let statuses: Vec<Option<SkipStatus>> = state.messages.iter().map(|m| m.status).collect();
    assert_eq!(
        statuses,
        [Some(SkipStatus::Replied), None, Some(SkipStatus::Delivered)]
    );
    // Only the unanswered message is looked up, as the person.
    assert_eq!(
        h.host.calls("get_relay_message_status"),
        vec![json!({"message_id": "102", "as_person": true})]
    );
}

#[tokio::test]
async fn a_read_as_another_identity_starts_the_conversation_over() {
    let h = on();
    h.host.answer(
        "read_relay_conversation",
        page(vec![message("100", true, "mine")], Value::Null),
    );
    assert_eq!(h.panel.refresh().await.messages.len(), 1);
    h.host.answer(
        "read_relay_conversation",
        Ok(json!({"you": "claude-desktop-chat", "messages": [], "earlier": null})),
    );
    let state = h.panel.refresh().await;
    assert!(state.messages.is_empty());
    // An answer that names nobody is not trusted at all.
    h.host.answer(
        "read_relay_conversation",
        Ok(json!({"messages": [message("100", true, "mine")], "earlier": null})),
    );
    let state = h.panel.refresh().await;
    assert!(state.messages.is_empty());
    assert_eq!(state.notice.as_deref(), Some(NOTICE_UNREACHABLE));
}

#[tokio::test]
async fn a_site_without_the_tools_says_so() {
    let h = on();
    h.host.answer("read_relay_conversation", Err(ToolError::Absent));
    let state = h.panel.refresh().await;
    assert_eq!(state.access, SkipAccess::Unavailable);
    assert_eq!(state.notice.as_deref(), Some(NOTICE_UNAVAILABLE));
}

#[test]
fn the_lead_can_be_named_by_the_environment() {
    let dir = tempfile::tempdir().unwrap();
    let panel = SkipPanel::new(
        dir.path(),
        None,
        Some("skip@cloud".into()),
        FakeHost::signed_in("person"),
    );
    assert_eq!(panel.lead, "skip@cloud");
    let panel = SkipPanel::new(dir.path(), None, Some("  ".into()), FakeHost::signed_in("p"));
    assert_eq!(panel.lead, DEFAULT_LEAD);
}

#[test]
fn pages_read_cursors_in_every_shape() {
    let messages = vec![message("120", false, "x"), message("119", true, "y")];
    assert_eq!(Page::parse(&page(messages.clone(), json!("119")).unwrap()).earlier.as_deref(), Some("119"));
    assert_eq!(Page::parse(&page(messages.clone(), json!(true)).unwrap()).earlier.as_deref(), Some("119"));
    assert_eq!(
        Page::parse(&page(messages.clone(), json!({"before": "119"})).unwrap()).earlier.as_deref(),
        Some("119")
    );
    assert_eq!(Page::parse(&page(messages, json!(false)).unwrap()).earlier, None);
}
