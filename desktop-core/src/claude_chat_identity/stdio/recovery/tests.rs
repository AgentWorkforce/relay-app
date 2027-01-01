use super::*;
use crate::claude_chat_identity::{
    peer::Incarnation,
    registry::{Registry, Scope},
    transport::{Host, Pending, Transport},
};
use std::sync::atomic::{AtomicUsize, Ordering};

fn binding() -> Binding {
    Binding {
        site_url: "https://relay.example".into(),
        workspace_id: "workspace".into(),
        account_id: "owner".into(),
    }
}

fn init() -> Value {
    json!({"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"fixture","version":"1"}}})
}

fn call() -> Value {
    json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"send_relay_message","arguments":{"to":"peer","text":"fixture"}}})
}

fn ok(data: Value) -> Result<(u16, Vec<u8>), ()> {
    Ok((
        200,
        serde_json::to_vec(&json!({"ok":true,"data":data})).unwrap(),
    ))
}

fn initialized(version: &str) -> Result<(u16, Vec<u8>), ()> {
    ok(json!({"jsonrpc":"2.0","id":0,"result":{"protocolVersion":version}}))
}

fn missing() -> Result<(u16, Vec<u8>), ()> {
    ok(
        json!({"jsonrpc":"2.0","id":1,"error":{"code":-32002,"message":"MCP session is not initialized."}}),
    )
}

#[derive(Clone, Default)]
struct TestHost(Arc<AtomicUsize>);
impl Host for TestHost {
    fn peer_may_be_live(&self, _: &Incarnation) -> bool {
        true
    }
    fn scope(&self) -> Option<Scope> {
        Some(Scope {
            site: "https://relay.example".into(),
            user: "owner".into(),
            workspace: "workspace".into(),
            generation: 1,
            provider_account: "fixture".into(),
            provider_generation: 1,
        })
    }
    fn server(&self) -> String {
        "agent-relay-native".into()
    }
    fn pending(&self, _: Pending) -> bool {
        self.0.fetch_add(1, Ordering::SeqCst);
        true
    }
    fn retired(&self, _: [u8; 32]) {}
}

fn transport(host: TestHost) -> Transport {
    Transport::new(&Registry::default(), host)
}

fn peer() -> Incarnation {
    Incarnation {
        helper: (20, 3),
        launcher: Some((19, 2)),
        runtime: (10, 1),
    }
}

fn real_transport() -> (
    Arc<Recovery>,
    Arc<Mutex<Transport>>,
    TestHost,
    Arc<Mutex<Vec<Value>>>,
) {
    let host = TestHost::default();
    let current = Arc::new(Mutex::new(transport(host.clone())));
    let posted = Arc::new(Mutex::new(Vec::new()));
    let target = current.clone();
    let log = posted.clone();
    let recovery = Recovery::new(Arc::new(move |body| {
        let value: Value = serde_json::from_slice(body).unwrap();
        log.lock().unwrap().push(value["request"].clone());
        match target.lock().unwrap().handle(peer(), body, Instant::now()) {
            Ok(data) => ok(data.unwrap_or(Value::Null)),
            Err(_) => Ok((409, b"{\"ok\":false}".to_vec())),
        }
    }));
    (Arc::new(recovery), current, host, posted)
}

#[test]
fn core_replacement_recovers_the_handshake_and_queues_the_call_once() {
    let (recovery, current, host, posted) = real_transport();
    recovery.forward(&binding(), &init()).unwrap();
    *current.lock().unwrap() = transport(host.clone());
    let answer = recovery.forward(&binding(), &call());
    let data = response(&answer, &json!(1)).unwrap();
    assert_eq!(
        data["result"]["structuredContent"]["agent_relay_native_call"]["state"],
        "pending"
    );
    assert_eq!(host.0.load(Ordering::SeqCst), 1);
    let posts = posted.lock().unwrap();
    assert_eq!(posts.len(), 4);
    assert_eq!(posts[0], init());
    assert_eq!(posts[1], call());
    assert_eq!(posts[2], init());
    assert_eq!(
        posts[3],
        call(),
        "only the exact rejected frame may be repeated"
    );
}

#[test]
fn a_deliberately_closed_core_incarnation_is_never_reopened() {
    let (recovery, current, host, posted) = real_transport();
    recovery.forward(&binding(), &init()).unwrap();
    current.lock().unwrap().invalidate();
    assert!(uninitialized(
        &recovery.forward(&binding(), &call()),
        &json!(1)
    ));
    assert_eq!(
        posted.lock().unwrap().len(),
        3,
        "declined initialize prevents retry"
    );
    assert_eq!(host.0.load(Ordering::SeqCst), 0);
}

fn scripted(answers: Vec<Result<(u16, Vec<u8>), ()>>) -> (Arc<Recovery>, Arc<AtomicUsize>) {
    let answers = Mutex::new(std::collections::VecDeque::from(answers));
    let count = Arc::new(AtomicUsize::new(0));
    let counted = count.clone();
    (
        Arc::new(Recovery::new(Arc::new(move |_| {
            counted.fetch_add(1, Ordering::SeqCst);
            answers
                .lock()
                .unwrap()
                .pop_front()
                .expect("unexpected extra post")
        }))),
        count,
    )
}

#[test]
fn ambiguous_pending_and_noncanonical_answers_are_never_replayed() {
    let mut failures = vec![
        Err(()), Ok((409, b"{\"ok\":false}".to_vec())), Ok((200, b"not json".to_vec())),
        Ok((200, vec![b' '; MAX_RESPONSE + 1])),
        ok(json!({"jsonrpc":"2.0","id":1,"result":{"state":"pending","receipt":"fixture"}})),
        ok(json!({"jsonrpc":"2.0","id":2,"error":{"code":-32002,"message":"MCP session is not initialized."}})),
        ok(json!({"jsonrpc":"2.0","id":1,"error":{"code":-32000,"message":"MCP session is not initialized."}})),
        ok(json!({"jsonrpc":"2.0","id":1,"error":{"code":-32002,"message":"another refusal"}})),
        Ok((200, serde_json::to_vec(&json!({"ok":false,"data":{"jsonrpc":"2.0","id":1,"error":{"code":-32002,"message":"MCP session is not initialized."}}})).unwrap())),
    ];
    for failure in failures.drain(..) {
        let (recovery, count) = scripted(vec![initialized("2025-06-18"), failure.clone()]);
        recovery.forward(&binding(), &init()).unwrap();
        assert_eq!(recovery.forward(&binding(), &call()), failure);
        assert_eq!(count.load(Ordering::SeqCst), 2);
    }
}

#[test]
fn only_a_successful_original_initialize_can_be_cached() {
    for original in [
        Err(()),
        missing(),
        ok(json!({"jsonrpc":"2.0","id":9,"result":{"protocolVersion":"2025-06-18"}})),
    ] {
        let (recovery, count) = scripted(vec![original, missing()]);
        let _ = recovery.forward(&binding(), &init());
        assert!(uninitialized(
            &recovery.forward(&binding(), &call()),
            &json!(1)
        ));
        assert_eq!(count.load(Ordering::SeqCst), 2);
    }
}

#[test]
fn close_before_forward_posts_nothing_even_if_core_is_already_initialized() {
    let (recovery, _, host, posted) = real_transport();
    recovery.forward(&binding(), &init()).unwrap();
    posted.lock().unwrap().clear();
    recovery.close();
    assert!(recovery.forward(&binding(), &call()).is_err());
    assert!(posted.lock().unwrap().is_empty());
    assert_eq!(host.0.load(Ordering::SeqCst), 0);
}

#[test]
fn cancellation_before_forward_posts_nothing_even_if_core_is_already_initialized() {
    let (recovery, _, host, posted) = real_transport();
    recovery.forward(&binding(), &init()).unwrap();
    posted.lock().unwrap().clear();
    recovery.cancel(&json!(1));
    assert!(recovery.forward(&binding(), &call()).is_err());
    assert!(posted.lock().unwrap().is_empty());
    assert_eq!(host.0.load(Ordering::SeqCst), 0);
}

#[test]
fn a_cancelled_scheduled_worker_keeps_its_fence_past_the_tombstone_ttl() {
    let (recovery, _, host, posted) = real_transport();
    recovery.forward(&binding(), &init()).unwrap();
    posted.lock().unwrap().clear();
    // The real reader registers after capacity admission, before thread spawn.
    recovery.scheduled(&call());
    recovery.cancel(&json!(1));
    *recovery
        .state
        .lock()
        .unwrap()
        .cancelled
        .get_mut("n:1")
        .unwrap() = Instant::now() - Duration::from_secs(1);
    assert!(recovery.forward(&binding(), &call()).is_err());
    assert!(posted.lock().unwrap().is_empty());
    assert_eq!(host.0.load(Ordering::SeqCst), 0);
    assert!(!recovery.state.lock().unwrap().active.contains("n:1"));
}

#[test]
fn declined_or_different_protocol_reinitialization_never_retries_the_call() {
    for renewed in [
        Err(()),
        Ok((409, b"{\"ok\":false}".to_vec())),
        initialized("2025-03-26"),
    ] {
        let (recovery, count) = scripted(vec![initialized("2025-06-18"), missing(), renewed]);
        recovery.forward(&binding(), &init()).unwrap();
        assert!(uninitialized(
            &recovery.forward(&binding(), &call()),
            &json!(1)
        ));
        assert_eq!(count.load(Ordering::SeqCst), 3);
    }
}

#[test]
fn one_exact_refusal_allows_at_most_one_retry() {
    let (recovery, count) = scripted(vec![
        initialized("2025-06-18"),
        missing(),
        initialized("2025-06-18"),
        missing(),
    ]);
    recovery.forward(&binding(), &init()).unwrap();
    assert!(uninitialized(
        &recovery.forward(&binding(), &call()),
        &json!(1)
    ));
    assert_eq!(count.load(Ordering::SeqCst), 4);
}

#[test]
fn observed_close_and_cancellation_prevent_a_later_recovery() {
    for close in [false, true] {
        let (recovery, count) = scripted(vec![initialized("2025-06-18"), missing()]);
        recovery.forward(&binding(), &init()).unwrap();
        if close {
            recovery.close();
        } else {
            recovery.cancel(&json!(1));
        }
        assert!(recovery.forward(&binding(), &call()).is_err());
        assert_eq!(count.load(Ordering::SeqCst), 1);
    }
}

#[test]
fn concurrent_close_or_cancel_during_reinitialization_prevents_retry() {
    for close in [false, true] {
        let count = Arc::new(AtomicUsize::new(0));
        let counted = count.clone();
        let (entered, observed) = std::sync::mpsc::channel();
        let (release, blocked) = std::sync::mpsc::channel();
        let blocked = Mutex::new(blocked);
        let recovery = Arc::new(Recovery::new(Arc::new(move |_| {
            match counted.fetch_add(1, Ordering::SeqCst) {
                0 => initialized("2025-06-18"),
                1 => missing(),
                2 => {
                    entered.send(()).unwrap();
                    blocked
                        .lock()
                        .unwrap()
                        .recv_timeout(Duration::from_secs(3))
                        .unwrap();
                    initialized("2025-06-18")
                }
                _ => panic!("closed or cancelled call was repeated"),
            }
        })));
        recovery.forward(&binding(), &init()).unwrap();
        let worker = std::thread::spawn({
            let recovery = recovery.clone();
            move || recovery.forward(&binding(), &call())
        });
        let reached = observed.recv_timeout(Duration::from_secs(2)).is_ok();
        if close {
            recovery.close();
        } else {
            recovery.cancel(&json!(1));
        }
        release.send(()).unwrap();
        let answer = worker.join().unwrap();
        assert!(reached);
        assert!(uninitialized(&answer, &json!(1)));
        assert_eq!(count.load(Ordering::SeqCst), 3);
    }
}
