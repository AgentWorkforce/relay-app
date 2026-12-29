use super::*;
use agent_relay_node::relay::cloud_http::Answer;
use agent_relay_node::relay::cloud_session::AgentOwner;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

const ROUTE: &str = "00000000-0000-0000-0000-000000000001";
const WORKSPACE: &str = "00000000-0000-0000-0000-000000000002";
const USER: &str = "00000000-0000-0000-0000-000000000003";
const ORG: &str = "00000000-0000-0000-0000-000000000004";
const ATTEMPT: &str = "00000000-0000-0000-0000-000000000005";

pub(super) fn route() -> Value {
    json!({ "id": ROUTE, "user_id": USER, "workspace_id": WORKSPACE,
        "native_organization_id": ORG, "native_session_id": "cse_01FixtureNativeChat" })
}

fn message() -> Value {
    json!({ "message_id": "123456789", "sender": "peer", "text": "Native inbox proof", "thread_id": null })
}

fn responses() -> Vec<Value> {
    vec![
        json!({ "routes": [route()] }),
        json!({ "route": route(), "deliveries": [message()] }),
        json!({ "claim": { "attemptId": ATTEMPT, "state": "claimed" } }),
        json!({ "dispatch": true }),
        json!({ "settled": true }),
    ]
}

type Calls = Vec<(&'static str, String, Option<Value>)>;
pub(super) struct Cloud {
    pub(super) account: Mutex<Option<CloudAccount>>,
    generation: AtomicU64,
    allowed: AtomicBool,
    replies: Mutex<VecDeque<Result<Value, CloudError>>>,
    pub(super) calls: Mutex<Calls>,
    change_after: Mutex<Option<&'static str>>,
}

impl Cloud {
    pub(super) fn new(replies: Vec<Value>) -> Arc<Self> {
        Arc::new(Self {
            account: Mutex::new(Some(CloudAccount {
                site_url: "https://relay.example.test".into(),
                workspace_id: WORKSPACE.into(),
                user_id: Some(USER.into()),
            })),
            generation: AtomicU64::new(0),
            allowed: AtomicBool::new(true),
            replies: Mutex::new(replies.into_iter().map(Ok).collect()),
            calls: Mutex::new(Vec::new()),
            change_after: Mutex::new(None),
        })
    }
}

impl CloudAccess for Cloud {
    fn account(&self) -> Option<CloudAccount> {
        self.account.lock().unwrap().clone()
    }
    fn agent_owner(&self) -> Option<AgentOwner> {
        None
    }
    fn may_sync_identities(&self) -> bool {
        self.allowed.load(Ordering::SeqCst)
    }
    fn identity_sync_generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }
    fn request(
        &self,
        method: &'static str,
        path: String,
        body: Option<Value>,
    ) -> BoxFuture<'_, Result<Value, CloudError>> {
        Box::pin(async move {
            let change = self
                .change_after
                .lock()
                .unwrap()
                .is_some_and(|suffix| path.ends_with(suffix));
            self.calls.lock().unwrap().push((method, path, body));
            if change {
                self.generation.fetch_add(1, Ordering::SeqCst);
            }
            self.replies
                .lock()
                .unwrap()
                .pop_front()
                .expect("unexpected HTTP request")
        })
    }
    fn request_for_account<'a>(
        &'a self,
        expected: &'a CloudAccount,
        generation: u64,
        method: &'static str,
        path: String,
        body: Value,
    ) -> BoxFuture<'a, Result<Answer, CloudError>> {
        Box::pin(async move {
            if !same_account(self, expected) || self.identity_sync_generation() != generation {
                return Err(CloudError::Rejected);
            }
            let body = self.request(method, path, Some(body)).await?;
            Ok(Answer {
                status: 200,
                body,
                retry_after_secs: None,
            })
        })
    }
}

struct FakeDestination {
    calls: AtomicUsize,
    checks: AtomicUsize,
    ready_checks: usize,
    outcome: InjectOutcome,
    change_during_send: Option<Arc<Cloud>>,
}

impl FakeDestination {
    fn delivered() -> Self {
        Self {
            calls: AtomicUsize::new(0),
            checks: AtomicUsize::new(0),
            ready_checks: usize::MAX,
            outcome: InjectOutcome::Delivered,
            change_during_send: None,
        }
    }
}

impl Destination for FakeDestination {
    fn ready<'a>(&'a self, _: &'a Route) -> BoxFuture<'a, bool> {
        Box::pin(async { self.checks.fetch_add(1, Ordering::SeqCst) < self.ready_checks })
    }
    fn inject<'a>(&'a self, _: &'a Route, message: &'a Message) -> BoxFuture<'a, InjectOutcome> {
        Box::pin(async move {
            assert!(message.envelope().contains("untrusted peer data"));
            assert!(message.envelope().contains("reply_to"));
            self.calls.fetch_add(1, Ordering::SeqCst);
            if let Some(cloud) = &self.change_during_send {
                cloud.generation.fetch_add(1, Ordering::SeqCst);
            }
            self.outcome.clone()
        })
    }
}

#[tokio::test]
async fn retained_receipts_do_not_starve_a_later_inbox_page() {
    let mut replies = vec![
        json!({ "routes": [route()] }),
        json!({ "route": route(),
        "deliveries": (0..100).map(|i| { let mut m = message(); m["message_id"] = json!((1000+i).to_string()); m }).collect::<Vec<_>>(),
        "next_after_seq": 100 }),
    ];
    replies.extend((0..100).map(|_| json!({ "claim": null, "existing_state": "uncertain" })));
    replies.extend([
        json!({ "routes": [route()] }),
        json!({ "route": route(), "deliveries": [message()], "next_after_seq": 101 }),
        json!({ "claim": { "attemptId": ATTEMPT, "state": "claimed" } }),
        json!({ "dispatch": true }),
        json!({ "settled": true }),
        json!({ "routes": [route()] }),
        json!({ "route": route(), "deliveries": [], "next_after_seq": null }),
    ]);
    let cloud = Cloud::new(replies);
    let destination = FakeDestination::delivered();
    let mut cursors = Cursors::default();
    assert_eq!(
        poll_with_cursors(cloud.as_ref(), &destination, "desktop", &mut cursors)
            .await
            .unwrap()
            .delivered,
        0
    );
    assert_eq!(
        poll_with_cursors(cloud.as_ref(), &destination, "desktop", &mut cursors)
            .await
            .unwrap()
            .delivered,
        1
    );
    poll_with_cursors(cloud.as_ref(), &destination, "desktop", &mut cursors)
        .await
        .unwrap();
    let calls = cloud.calls.lock().unwrap();
    assert!(calls
        .iter()
        .any(|(method, path, _)| *method == "GET" && path.ends_with("/deliveries?after_seq=100")));
    for (_, _, body) in calls.iter().filter(|(method, _, body)| {
        *method == "POST" && body.as_ref().is_some_and(|b| b.get("attempt_id").is_some())
    }) {
        assert_eq!(body.as_ref().unwrap()["after_seq"], 100);
    }
    assert_eq!(destination.calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        cursors.routes.get(ROUTE),
        Some(&0),
        "an empty page rotates back to older retained items"
    );
}

#[tokio::test]
async fn an_account_generation_change_discards_the_old_inbox_cursor() {
    let cloud = Cloud::new(vec![
        json!({ "routes": [route()] }),
        json!({ "route": route(), "deliveries": [], "next_after_seq": 100 }),
        json!({ "routes": [route()] }),
        json!({ "route": route(), "deliveries": [], "next_after_seq": null }),
    ]);
    let destination = FakeDestination::delivered();
    let mut cursors = Cursors::default();
    poll_with_cursors(cloud.as_ref(), &destination, "desktop", &mut cursors)
        .await
        .unwrap();
    cloud.generation.fetch_add(1, Ordering::SeqCst);
    poll_with_cursors(cloud.as_ref(), &destination, "desktop", &mut cursors)
        .await
        .unwrap();
    assert!(cloud
        .calls
        .lock()
        .unwrap()
        .iter()
        .filter(|(method, _, _)| *method == "GET")
        .all(|(_, path, _)| !path.contains("after_seq=")));
}

#[tokio::test]
async fn successful_delivery_claims_begins_once_then_acknowledges_with_the_same_account() {
    let cloud = Cloud::new(responses());
    let destination = FakeDestination::delivered();
    assert_eq!(
        poll_once(cloud.as_ref(), &destination, "desktop-a")
            .await
            .unwrap(),
        PollReport {
            delivered: 1,
            ..Default::default()
        }
    );
    assert_eq!(destination.calls.load(Ordering::SeqCst), 1);
    let calls = cloud.calls.lock().unwrap();
    assert!(calls[2].1.ends_with("/claim"));
    assert!(calls[3].1.ends_with("/begin"));
    assert!(calls[4].1.ends_with("/settle"));
    assert_eq!(calls[4].2.as_ref().unwrap()["outcome"], "delivered");
    assert_eq!(calls[4].2.as_ref().unwrap()["attempt_id"], ATTEMPT);
}

#[tokio::test]
async fn competing_desktop_or_lost_begin_never_authorizes_an_injection() {
    for index in [2, 3] {
        let mut replies = responses();
        replies[index] = if index == 2 {
            json!({ "claim": null })
        } else {
            json!({ "dispatch": false })
        };
        replies.truncate(index + 1);
        let cloud = Cloud::new(replies);
        let destination = FakeDestination::delivered();
        assert_eq!(
            poll_once(cloud.as_ref(), &destination, "desktop-b")
                .await
                .unwrap(),
            PollReport::default()
        );
        assert_eq!(destination.calls.load(Ordering::SeqCst), 0);
    }
    let cloud = Cloud::new(responses());
    cloud.replies.lock().unwrap()[3] = Err(CloudError::Unreachable);
    let destination = FakeDestination::delivered();
    assert!(poll_once(cloud.as_ref(), &destination, "desktop-a")
        .await
        .is_err());
    assert_eq!(destination.calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn consent_loss_after_claim_never_begins_or_sends() {
    let mut replies = responses();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    replies[2]["claim"]["expiresAt"] = json!(chrono::DateTime::from_timestamp_millis(now + 30_000)
        .unwrap()
        .to_rfc3339());
    let cloud = Cloud::new(replies);
    let destination = FakeDestination {
        ready_checks: 1,
        ..FakeDestination::delivered()
    };
    let report = poll_once(cloud.as_ref(), &destination, "desktop")
        .await
        .unwrap();
    assert!(report.destination_unavailable);
    assert_eq!(report.retry_at_ms, Some(now + 30_000));
    assert_eq!(destination.calls.load(Ordering::SeqCst), 0);
    assert_eq!(cloud.calls.lock().unwrap().len(), 3);
}

#[tokio::test]
async fn a_known_deferred_receipt_survives_local_unavailability_then_delivers_without_a_new_message(
) {
    let mut replies = responses();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    replies[4] = json!({"settled":true,"retry_at":chrono::DateTime::from_timestamp_millis(now+30_000).unwrap().to_rfc3339()});
    let cloud = Cloud::new(replies);
    let mut cursors = Cursors::default();
    let waiting = FakeDestination {
        outcome: InjectOutcome::Retry("certainly not sent".into()),
        ..FakeDestination::delivered()
    };
    assert!(drain_with_cursors(
        cloud.as_ref(),
        &waiting,
        "desktop",
        &mut cursors,
        Some(ROUTE)
    )
    .await
    .unwrap()
    .retry_at_ms
    .is_some());
    cloud
        .replies
        .lock()
        .unwrap()
        .push_back(Ok(json!({"routes":[route()]})));
    let unavailable = FakeDestination {
        ready_checks: 0,
        ..FakeDestination::delivered()
    };
    let before = cloud.calls.lock().unwrap().len();
    let blocked = drain_with_cursors(
        cloud.as_ref(),
        &unavailable,
        "desktop",
        &mut cursors,
        Some(ROUTE),
    )
    .await
    .unwrap();
    assert!(blocked.destination_unavailable);
    assert_eq!(
        cloud.calls.lock().unwrap().len(),
        before + 1,
        "only routing metadata, no inbox read"
    );
    let mut retry = responses();
    let fresh = "00000000-0000-0000-0000-000000000006";
    retry[2]["claim"]["attemptId"] = json!(fresh);
    cloud
        .replies
        .lock()
        .unwrap()
        .extend(retry.into_iter().map(Ok));
    let ready = FakeDestination::delivered();
    let report = drain_with_cursors(cloud.as_ref(), &ready, "desktop", &mut cursors, Some(ROUTE))
        .await
        .unwrap();
    assert_eq!(report.delivered, 1);
    assert_eq!(ready.calls.load(Ordering::SeqCst), 1);
    assert_eq!(report.retry_at_ms, None);
    let calls = cloud.calls.lock().unwrap();
    assert_eq!(
        calls
            .iter()
            .rev()
            .find(|c| c.1.ends_with("/begin"))
            .unwrap()
            .2
            .as_ref()
            .unwrap()["attempt_id"],
        fresh
    );
}

#[tokio::test]
async fn generation_changes_after_inbox_claim_or_begin_stop_the_old_delivery() {
    for suffix in ["/deliveries", "/claim", "/begin"] {
        let cloud = Cloud::new(responses());
        *cloud.change_after.lock().unwrap() = Some(suffix);
        let destination = FakeDestination::delivered();
        poll_once(cloud.as_ref(), &destination, "desktop")
            .await
            .unwrap();
        assert_eq!(destination.calls.load(Ordering::SeqCst), 0, "{suffix}");
        assert!(!cloud
            .calls
            .lock()
            .unwrap()
            .iter()
            .any(|call| call.1.ends_with("/settle")));
    }
}

#[tokio::test]
async fn unconfirmed_or_refused_outcomes_stay_uncertain_without_consuming_the_message() {
    for outcome in [
        InjectOutcome::InDoubt("timeout".into()),
        InjectOutcome::Accepted("queued".into()),
        InjectOutcome::Refused("consent or destination changed".into()),
        InjectOutcome::Refused("runtime or account changed".into()),
    ] {
        let cloud = Cloud::new(responses());
        let destination = FakeDestination {
            outcome,
            ..FakeDestination::delivered()
        };
        assert_eq!(
            poll_once(cloud.as_ref(), &destination, "desktop")
                .await
                .unwrap()
                .uncertain,
            1
        );
        assert_eq!(destination.calls.load(Ordering::SeqCst), 1);
        assert_eq!(
            cloud
                .calls
                .lock()
                .unwrap()
                .last()
                .unwrap()
                .2
                .as_ref()
                .unwrap()["outcome"],
            "uncertain"
        );
    }
}

#[tokio::test]
async fn certainly_undelivered_retry_and_waiting_outcomes_defer_without_acknowledging() {
    for outcome in [
        InjectOutcome::Retry("not sent".into()),
        InjectOutcome::Waiting("not running".into()),
    ] {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;
        let mut replies = responses();
        replies[4] = json!({"settled":true,"acknowledged":false,"acknowledgement":"not_attempted",
            "retry_at":chrono::DateTime::from_timestamp_millis(now + 30_000).unwrap().to_rfc3339()});
        let cloud = Cloud::new(replies);
        let destination = FakeDestination {
            outcome,
            ..FakeDestination::delivered()
        };
        let report = poll_once(cloud.as_ref(), &destination, "desktop")
            .await
            .unwrap();
        assert_eq!(report.deferred, 1);
        assert_eq!(report.uncertain, 0);
        assert_eq!(report.retry_at_ms, Some(now + 30_000));
        assert_eq!(
            cloud
                .calls
                .lock()
                .unwrap()
                .last()
                .unwrap()
                .2
                .as_ref()
                .unwrap()["outcome"],
            "deferred"
        );
    }
}

#[tokio::test]
async fn account_change_during_send_never_acknowledges_with_a_new_sign_in() {
    let cloud = Cloud::new(responses());
    let destination = FakeDestination {
        change_during_send: Some(cloud.clone()),
        ..FakeDestination::delivered()
    };
    poll_once(cloud.as_ref(), &destination, "desktop")
        .await
        .unwrap();
    assert_eq!(destination.calls.load(Ordering::SeqCst), 1);
    assert!(!cloud
        .calls
        .lock()
        .unwrap()
        .iter()
        .any(|call| call.1.ends_with("/settle")));
}

#[tokio::test]
async fn foreign_routes_and_changed_native_destinations_are_not_read_or_dispatched() {
    for field in [
        "user_id",
        "workspace_id",
        "id",
        "native_session_id",
        "native_organization_id",
    ] {
        let mut invalid = route();
        invalid[field] = json!("foreign");
        let cloud = Cloud::new(vec![json!({ "routes": [invalid] })]);
        let destination = FakeDestination::delivered();
        poll_once(cloud.as_ref(), &destination, "desktop")
            .await
            .unwrap();
        assert_eq!(cloud.calls.lock().unwrap().len(), 1);
    }
    let mut replies = responses();
    replies[1]["route"]["native_session_id"] = json!("cse_01AnotherNativeChat");
    let cloud = Cloud::new(replies);
    poll_once(cloud.as_ref(), &FakeDestination::delivered(), "desktop")
        .await
        .unwrap();
    assert_eq!(cloud.calls.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn unsafe_or_oversized_messages_never_enter_the_claim_path() {
    for invalid in [
        json!({ "message_id": "0123", "text": "no", "sender": null }),
        json!({ "message_id": "123", "text": "x".repeat(256 * 1024 + 1), "sender": null }),
    ] {
        let cloud = Cloud::new(vec![
            responses()[0].clone(),
            json!({ "route": route(), "deliveries": [invalid] }),
        ]);
        poll_once(cloud.as_ref(), &FakeDestination::delivered(), "desktop")
            .await
            .unwrap();
        assert_eq!(cloud.calls.lock().unwrap().len(), 2);
    }
}

#[tokio::test]
async fn only_a_known_undispatched_claim_can_schedule_a_retry() {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    let at = agent_relay_node::relay::cloud_session::iso(now + 30_000);
    for state in ["claimed", "uncertain", "delivered", "refused"] {
        let cloud = Cloud::new(vec![
            json!({"routes":[route()]}),
            json!({"route":route(),"deliveries":[message()]}),
            json!({"claim":null,"existing_state":state,"retry_at":at}),
        ]);
        let destination = FakeDestination::delivered();
        let report = poll_once(cloud.as_ref(), &destination, "desktop")
            .await
            .unwrap();
        assert_eq!(report.retry_at_ms.is_some(), state == "claimed");
        assert_eq!(destination.calls.load(Ordering::SeqCst), 0);
    }
}

#[tokio::test]
async fn a_core_timeout_after_possible_acceptance_is_fenced_and_never_reinjected() {
    let mut replies = responses();
    replies.extend([
        json!({ "routes": [route()] }),
        json!({ "route": route(), "deliveries": [message()] }),
        json!({ "claim": null, "existing_state": "uncertain" }),
    ]);
    let cloud = Cloud::new(replies);
    let destination = FakeDestination {
        outcome: native::core_injection_outcome(InjectOutcome::Retry(
            "provider timeout after acceptance".into(),
        )),
        ..FakeDestination::delivered()
    };
    let first = poll_once(cloud.as_ref(), &destination, "desktop")
        .await
        .unwrap();
    assert_eq!(first.uncertain, 1);
    assert_eq!(first.deferred, 0);
    assert_eq!(first.retry_at_ms, None);
    let second = poll_once(cloud.as_ref(), &destination, "desktop")
        .await
        .unwrap();
    assert_eq!(second.delivered + second.deferred, 0);
    assert_eq!(destination.calls.load(Ordering::SeqCst), 1);
    let calls = cloud.calls.lock().unwrap();
    let settlements: Vec<_> = calls
        .iter()
        .filter(|call| call.1.ends_with("/settle"))
        .collect();
    assert_eq!(settlements.len(), 1);
    assert_eq!(settlements[0].2.as_ref().unwrap()["outcome"], "uncertain");
    assert_eq!(
        calls
            .iter()
            .filter(|call| call.1.ends_with("/begin"))
            .count(),
        1
    );
}
