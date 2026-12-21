//! The owner inbox against a fake site that answers as hosted Cloud or as
//! self-hosted Control do, and a fake notification delivery.

use super::*;
use crate::contract::owner_inbox::{OwnerInboxDecision, OwnerInboxKind};
use agent_relay_node::relay::cloud_session::{AgentOwner, CloudAccount};
use agent_relay_node::relay::protocol::ErrorKind;
use futures_util::future::BoxFuture;

const SITE: &str = "https://agentrelay.com";
const WS_A: &str = "ws-alpha";
const WS_B: &str = "ws-beta";
const ALICE: &str = "user-alice";
const BOB: &str = "user-bob";
const SECRET_QUESTION: &str = "Should I rotate the prod key 7f3a?";
const SECRET_NOTE: &str = "note: wire 40k to vendor";
const SECRET_ACTION: &str = "deploy --prod payments";

#[derive(Clone, Copy, PartialEq)]
enum Flavor {
    Cloud,
    Control,
}

/// One pending or settled item the site holds.
struct Held {
    workspace: String,
    owner: String,
    row: Value,
}

struct FakeSite {
    flavor: Flavor,
    account: Mutex<Option<CloudAccount>>,
    /// Cloud's workspace memberships: (workspace, user).
    members: Mutex<HashSet<(String, String)>>,
    held: Mutex<Vec<Held>>,
    calls: Mutex<Vec<(String, String, Option<Value>)>>,
    fail_next: Mutex<VecDeque<CloudError>>,
    /// Signs in as this once a request has been received, before it answers.
    switch_during_request: Mutex<Option<Option<CloudAccount>>>,
    truncated: Mutex<bool>,
    /// Changes on every new sign-in (`identity_sync_generation`).
    generation: std::sync::atomic::AtomicU64,
    /// The next listing's answer waits for this.
    hold_listing: Mutex<Option<tokio::sync::oneshot::Receiver<()>>>,
}

fn account(workspace: &str, user: &str) -> CloudAccount {
    CloudAccount {
        site_url: SITE.into(),
        workspace_id: workspace.into(),
        user_id: Some(user.into()),
    }
}

impl FakeSite {
    fn new(flavor: Flavor) -> Arc<Self> {
        let members = [(WS_A, ALICE), (WS_A, BOB), (WS_B, ALICE)]
            .into_iter()
            .map(|(w, u)| (w.to_string(), u.to_string()))
            .collect();
        Arc::new(FakeSite {
            flavor,
            account: Mutex::new(Some(account(WS_A, ALICE))),
            members: Mutex::new(members),
            held: Mutex::new(Vec::new()),
            calls: Mutex::new(Vec::new()),
            fail_next: Mutex::new(VecDeque::new()),
            switch_during_request: Mutex::new(None),
            truncated: Mutex::new(false),
            generation: std::sync::atomic::AtomicU64::new(1),
            hold_listing: Mutex::new(None),
        })
    }

    fn sign_in(&self, next: Option<CloudAccount>) {
        *self.account.lock().unwrap() = next;
    }

    /// The same person signs in again: a new session, a new generation.
    fn sign_in_again(&self) {
        self.generation
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }

    /// Holds the next listing's answer until the sender is used or dropped.
    fn hold_next_listing(&self) -> tokio::sync::oneshot::Sender<()> {
        let (release, held) = tokio::sync::oneshot::channel();
        *self.hold_listing.lock().unwrap() = Some(held);
        release
    }

    fn hold(&self, workspace: &str, owner: &str, row: Value) {
        self.held.lock().unwrap().push(Held {
            workspace: workspace.into(),
            owner: owner.into(),
            row,
        });
    }

    /// Settles an item as if answered from another device.
    fn settle_elsewhere(&self, id: &str) {
        self.held
            .lock()
            .unwrap()
            .retain(|held| held.row["request_id"] != id);
    }

    fn fail(&self, error: CloudError) {
        self.fail_next.lock().unwrap().push_back(error);
    }

    fn posts(&self) -> Vec<(String, Option<Value>)> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|(m, _, _)| m == "POST")
            .map(|(_, p, b)| (p.clone(), b.clone()))
            .collect()
    }

    fn list_paths(&self) -> Vec<String> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|(m, _, _)| m == "GET")
            .map(|(_, p, _)| p.clone())
            .collect()
    }

    /// The question as Cloud serializes it.
    fn question(&self, id: &str, severity: &str, created_at: &str, requester: &str) -> Value {
        match self.flavor {
            Flavor::Cloud => json!({
                "kind": "question",
                "request_id": id,
                "status": "pending",
                "severity": severity,
                "requester": { "agent_id": format!("agt_{requester}"), "name": requester },
                "question": SECRET_QUESTION,
                "created_at": created_at,
            }),
            // Control: same fields, its own order, and nulls spelled out.
            Flavor::Control => json!({
                "request_id": id,
                "kind": "question",
                "created_at": created_at,
                "severity": severity,
                "status": "pending",
                "question": SECRET_QUESTION,
                "requester": { "name": requester, "agent_id": format!("agt_{requester}") },
                "expires_at": null,
            }),
        }
    }

    fn approval(&self, id: &str, severity: &str, created_at: &str, requester: &str) -> Value {
        let action = json!({ "kind": "command", "command": SECRET_ACTION });
        match self.flavor {
            Flavor::Cloud => json!({
                "kind": "approval",
                "request_id": id,
                "status": "pending",
                "severity": severity,
                "requester": { "agent_id": format!("agt_{requester}"), "name": requester },
                "actions": [action],
                "note": SECRET_NOTE,
                "single_use": true,
                "created_at": created_at,
                "expires_at": "2099-01-01T00:00:00Z",
            }),
            Flavor::Control => json!({
                "request_id": id,
                "kind": "approval",
                "created_at": created_at,
                "expires_at": "2099-01-01T00:00:00Z",
                "severity": severity,
                "status": "pending",
                "single_use": true,
                "note": SECRET_NOTE,
                "actions": [action],
                "requester": { "name": requester, "agent_id": format!("agt_{requester}") },
            }),
        }
    }

    /// Who the bearer is, and whether it may use `workspace`'s routes.
    fn authorize(
        &self,
        caller: &Option<CloudAccount>,
        workspace: &str,
    ) -> Result<String, CloudError> {
        let Some(caller) = caller else {
            return Err(CloudError::SignedOut);
        };
        let user = caller.user_id.clone().unwrap_or_default();
        let allowed = match self.flavor {
            // Cloud: any workspace the person is a member of.
            Flavor::Cloud => self
                .members
                .lock()
                .unwrap()
                .contains(&(workspace.to_string(), user.clone())),
            // Control: only the token's own workspace.
            Flavor::Control => caller.workspace_id == workspace,
        };
        if allowed {
            Ok(user)
        } else {
            Err(CloudError::Status {
                status: 403,
                message: None,
                code: None,
            })
        }
    }

    fn route(
        &self,
        method: &str,
        path: &str,
        body: Option<&Value>,
        caller: &Option<CloudAccount>,
    ) -> Result<Value, CloudError> {
        let rest = path.strip_prefix("/workspaces/").ok_or(not_found())?;
        let (workspace, rest) = rest.split_once('/').ok_or(not_found())?;
        let user = self.authorize(caller, workspace)?;
        let mut held = self.held.lock().unwrap();
        if method == "GET" && rest == "delegates/inbox?limit=200" {
            let items: Vec<Value> = held
                .iter()
                .filter(|h| h.workspace == workspace && h.owner == user)
                .map(|h| h.row.clone())
                .collect();
            return Ok(json!({ "items": items, "truncated": *self.truncated.lock().unwrap() }));
        }
        let (kind, id) = if let Some(id) = rest.strip_prefix("delegates/inbox/questions/") {
            ("question", id)
        } else if let Some(id) = rest.strip_prefix("delegates/approval-requests/") {
            ("approval", id)
        } else {
            return Err(not_found());
        };
        let found = held.iter_mut().find(|h| {
            h.workspace == workspace
                && h.owner == user
                && h.row["request_id"] == id
                && h.row["kind"] == kind
        });
        let Some(found) = found else {
            return Err(not_found());
        };
        if found.row["status"] != "pending" {
            return Err(CloudError::Status {
                status: 409,
                message: Some("already settled".into()),
                code: None,
            });
        }
        let body = body.cloned().unwrap_or(Value::Null);
        if kind == "question" {
            found.row["status"] = json!("answered");
            return Ok(json!({ "request_id": id, "status": "answered" }));
        }
        match body["decision"].as_str() {
            Some("approve") => {
                found.row["status"] = json!("approved");
                Ok(
                    json!({ "request_id": id, "status": "approved", "approval_id": "apr_granted01" }),
                )
            }
            Some("deny") => {
                found.row["status"] = json!("denied");
                Ok(json!({ "request_id": id, "status": "denied", "approval_id": null }))
            }
            _ => Err(CloudError::Status {
                status: 400,
                message: None,
                code: None,
            }),
        }
    }
}

fn not_found() -> CloudError {
    CloudError::Status {
        status: 404,
        message: None,
        code: None,
    }
}

impl CloudAccess for FakeSite {
    fn account(&self) -> Option<CloudAccount> {
        self.account.lock().unwrap().clone()
    }

    fn agent_owner(&self) -> Option<AgentOwner> {
        None
    }

    fn identity_sync_generation(&self) -> u64 {
        self.generation.load(std::sync::atomic::Ordering::SeqCst)
    }

    fn request(
        &self,
        method: &'static str,
        path: String,
        body: Option<Value>,
    ) -> BoxFuture<'_, Result<Value, CloudError>> {
        let caller = self.account();
        self.calls
            .lock()
            .unwrap()
            .push((method.into(), path.clone(), body.clone()));
        if let Some(next) = self.switch_during_request.lock().unwrap().take() {
            self.sign_in(next);
        }
        let result = match self.fail_next.lock().unwrap().pop_front() {
            Some(error) => Err(error),
            None => self.route(method, &path, body.as_ref(), &caller),
        };
        let held = if method == "GET" {
            self.hold_listing.lock().unwrap().take()
        } else {
            None
        };
        Box::pin(async move {
            if let Some(held) = held {
                let _ = held.await;
            }
            result
        })
    }
}

impl InboxAccess for FakeSite {
    fn post<'a>(
        &'a self,
        principal: &'a Principal,
        path: String,
        body: Value,
    ) -> BoxFuture<'a, Result<Value, CloudError>> {
        if Principal::of(self).as_ref() == Some(principal) {
            self.request("POST", path, Some(body))
        } else {
            Box::pin(async { Err(CloudError::SignedOut) })
        }
    }
}

#[derive(Default)]
struct FakeDelivery {
    sent: Mutex<Vec<(String, String)>>,
    opens: Mutex<Vec<String>>,
    failing: std::sync::atomic::AtomicBool,
    unsupported: bool,
}

impl FakeDelivery {
    fn sent(&self) -> Vec<(String, String)> {
        self.sent.lock().unwrap().clone()
    }

    /// The item each notification opens, in order.
    fn opens(&self) -> Vec<String> {
        self.opens.lock().unwrap().clone()
    }

    fn set_failing(&self, failing: bool) {
        self.failing
            .store(failing, std::sync::atomic::Ordering::SeqCst);
    }
}

impl Delivery for FakeDelivery {
    fn notifications_available(&self) -> bool {
        !self.unsupported
    }

    fn notify(
        &self,
        title: &str,
        body: &str,
        request_id: &str,
    ) -> Result<(), alerts::NotRequested> {
        if self.failing.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(alerts::NotRequested);
        }
        self.sent.lock().unwrap().push((title.into(), body.into()));
        self.opens.lock().unwrap().push(request_id.into());
        Ok(())
    }
}

struct Rig {
    dir: tempfile::TempDir,
    site: Arc<FakeSite>,
    inbox: Arc<Inbox>,
    delivery: FakeDelivery,
    now: Instant,
}

impl Rig {
    fn new(flavor: Flavor) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let site = FakeSite::new(flavor);
        let inbox = Self::inbox_on(dir.path(), &site);
        let now = Instant::now();
        inbox.report_display_at(NotificationPermission::Allowed, now);
        Rig {
            dir,
            site,
            inbox,
            delivery: FakeDelivery::default(),
            now,
        }
    }

    fn inbox_on(dir: &Path, site: &Arc<FakeSite>) -> Arc<Inbox> {
        let weak: Weak<FakeSite> = Arc::downgrade(site);
        Inbox::new(dir, weak)
    }

    /// Restarts the core: a new inbox on the same data folder.
    fn restart(&mut self) {
        self.inbox = Self::inbox_on(self.dir.path(), &self.site);
        self.inbox
            .report_display_at(NotificationPermission::Allowed, self.now);
    }

    /// Lists now, as when an app asks, a little later than the last.
    async fn tick(&mut self) -> Duration {
        self.now += MIN_INTERVAL + Duration::from_millis(1);
        self.inbox
            .report_display_at(NotificationPermission::Allowed, self.now);
        self.inbox.tick(&self.delivery, self.now, true).await
    }

    fn state(&self) -> OwnerInboxState {
        self.inbox.status_at(self.now)
    }

    fn ids(&self) -> Vec<String> {
        self.state()
            .items
            .into_iter()
            .map(|item| item.request_id)
            .collect()
    }

    fn journal_text(&self) -> String {
        std::fs::read_to_string(self.dir.path().join(journal::FILE)).unwrap_or_default()
    }
}

const Q1: &str = "huq_alicequestion1";
const Q2: &str = "huq_alicequestion2";
const P1: &str = "apq_aliceapproval1";
const BOBQ: &str = "huq_bobquestion0001";
const WSB_Q: &str = "huq_alicebetaq0001";

fn flavors() -> [Flavor; 2] {
    [Flavor::Cloud, Flavor::Control]
}

// A1: owner and workspace isolation, and switching accounts.

#[tokio::test]
async fn a1_lists_only_the_signed_in_persons_items_in_the_active_workspace() {
    for flavor in flavors() {
        let mut rig = Rig::new(flavor);
        let s = &rig.site;
        s.hold(
            WS_A,
            ALICE,
            s.question(Q1, "blocking", "2026-12-01T00:00:00Z", "builder"),
        );
        s.hold(
            WS_A,
            BOB,
            s.question(BOBQ, "blocking", "2026-12-01T00:00:00Z", "bobs-agent"),
        );
        s.hold(
            WS_B,
            ALICE,
            s.question(WSB_Q, "blocking", "2026-12-01T00:00:00Z", "beta"),
        );
        rig.tick().await;
        assert_eq!(rig.ids(), vec![Q1.to_string()]);
        assert_eq!(rig.site.list_paths(), vec![client::list_path(WS_A)]);
        assert_eq!(rig.delivery.sent().len(), 1);
    }
}

#[tokio::test]
async fn a1_another_person_clears_everything_at_once_and_lists_theirs() {
    for flavor in flavors() {
        let mut rig = Rig::new(flavor);
        let s = &rig.site;
        s.hold(
            WS_A,
            ALICE,
            s.question(Q1, "urgent", "2026-12-01T00:00:00Z", "builder"),
        );
        s.hold(
            WS_A,
            BOB,
            s.question(BOBQ, "normal", "2026-12-01T00:00:00Z", "bobs-agent"),
        );
        rig.tick().await;
        let before = rig.state();
        assert!(before.items[0].alerted);

        rig.site.sign_in(Some(account(WS_A, BOB)));
        // Before any listing: no item, no count, Alice's alert withdrawn.
        let switched = rig.state();
        assert!(switched.signed_in);
        assert_eq!(switched.count, 0);
        assert!(switched.items.is_empty());
        assert_eq!(switched.status, "loading");
        assert_eq!(switched.withdrawn, vec![Q1.to_string()]);
        assert!(switched.revision > before.revision);

        rig.tick().await;
        assert_eq!(rig.ids(), vec![BOBQ.to_string()]);
        // Bob's item is normal: counted, not notified.
        assert_eq!(rig.delivery.sent().len(), 1);
    }
}

#[tokio::test]
async fn a1_another_workspace_or_site_clears_everything() {
    for flavor in flavors() {
        let mut rig = Rig::new(flavor);
        let s = &rig.site;
        s.hold(
            WS_A,
            ALICE,
            s.question(Q1, "blocking", "2026-12-01T00:00:00Z", "builder"),
        );
        s.hold(
            WS_B,
            ALICE,
            s.question(WSB_Q, "normal", "2026-12-01T00:00:00Z", "beta"),
        );
        rig.tick().await;
        rig.site.sign_in(Some(account(WS_B, ALICE)));
        assert_eq!(rig.state().count, 0);
        rig.tick().await;
        assert_eq!(rig.ids(), vec![WSB_Q.to_string()]);
        assert_eq!(rig.site.list_paths().last(), Some(&client::list_path(WS_B)));

        let mut other_site = account(WS_B, ALICE);
        other_site.site_url = "https://relay.example.org".into();
        rig.site.sign_in(Some(other_site));
        assert_eq!(rig.state().count, 0);
    }
}

#[tokio::test]
async fn a1_signing_out_clears_everything() {
    for flavor in flavors() {
        let mut rig = Rig::new(flavor);
        let s = &rig.site;
        s.hold(
            WS_A,
            ALICE,
            s.question(Q1, "blocking", "2026-12-01T00:00:00Z", "builder"),
        );
        rig.tick().await;
        rig.site.sign_in(None);
        let state = rig.state();
        assert!(!state.signed_in);
        assert_eq!((state.count, state.status.as_str()), (0, "signed_out"));
        assert_eq!(state.withdrawn, vec![Q1.to_string()]);
        let calls = rig.site.calls.lock().unwrap().len();
        assert_eq!(rig.tick().await, POLL_EVERY);
        assert_eq!(
            rig.site.calls.lock().unwrap().len(),
            calls,
            "no listing signed out"
        );
    }
}

#[tokio::test]
async fn a1_a_listing_answered_after_a_switch_belongs_to_nobody() {
    for flavor in flavors() {
        let mut rig = Rig::new(flavor);
        let s = &rig.site;
        s.hold(
            WS_A,
            ALICE,
            s.question(Q1, "blocking", "2026-12-01T00:00:00Z", "builder"),
        );
        *rig.site.switch_during_request.lock().unwrap() = Some(Some(account(WS_A, BOB)));
        rig.tick().await;
        let state = rig.state();
        assert_eq!(state.count, 0);
        assert!(rig.delivery.sent().is_empty());
        assert!(!rig.journal_text().contains(Q1));
    }
}

#[tokio::test]
async fn a1_an_action_on_another_accounts_item_is_refused_without_a_request() {
    for flavor in flavors() {
        let mut rig = Rig::new(flavor);
        let s = &rig.site;
        s.hold(
            WS_A,
            ALICE,
            s.question(Q1, "normal", "2026-12-01T00:00:00Z", "builder"),
        );
        s.hold(
            WS_A,
            ALICE,
            s.approval(P1, "normal", "2026-12-01T00:00:00Z", "builder"),
        );
        rig.tick().await;
        rig.site.sign_in(Some(account(WS_A, BOB)));
        let error = rig.inbox.answer(Q1, Some("yes"), &[]).await.unwrap_err();
        assert_eq!(error.data.kind, ErrorKind::NotFound);
        let error = rig
            .inbox
            .decide(P1, OwnerInboxDecision::Approve)
            .await
            .unwrap_err();
        assert_eq!(error.data.kind, ErrorKind::NotFound);
        rig.site.sign_in(None);
        let error = rig.inbox.answer(Q1, Some("yes"), &[]).await.unwrap_err();
        assert_eq!(error.data.kind, ErrorKind::NotSignedIn);
        assert!(rig.site.posts().is_empty());
    }
}

// A2: one notification across retries and restarts, withdrawn when settled
// elsewhere.

#[tokio::test]
async fn a2_one_notification_across_retries_failures_and_a_restart() {
    for flavor in flavors() {
        let mut rig = Rig::new(flavor);
        let s = &rig.site;
        s.hold(
            WS_A,
            ALICE,
            s.question(Q1, "blocking", "2026-12-01T00:00:00Z", "builder"),
        );
        for _ in 0..3 {
            rig.tick().await;
        }
        rig.site.fail(CloudError::Status {
            status: 503,
            message: None,
            code: None,
        });
        rig.tick().await;
        rig.now += BACKOFF;
        rig.tick().await;
        assert_eq!(rig.delivery.sent().len(), 1);

        rig.restart();
        rig.tick().await;
        rig.tick().await;
        assert_eq!(
            rig.delivery.sent().len(),
            1,
            "a restart does not notify again"
        );
        assert!(rig.state().items[0].alerted);
    }
}

#[tokio::test]
async fn a2_an_item_settled_elsewhere_is_withdrawn_and_forgotten() {
    for flavor in flavors() {
        let mut rig = Rig::new(flavor);
        let s = &rig.site;
        s.hold(
            WS_A,
            ALICE,
            s.question(Q1, "blocking", "2026-12-01T00:00:00Z", "builder"),
        );
        s.hold(
            WS_A,
            ALICE,
            s.question(Q2, "normal", "2026-12-01T00:00:01Z", "builder"),
        );
        rig.tick().await;
        assert!(rig.journal_text().contains(Q1));
        rig.site.settle_elsewhere(Q1);
        rig.tick().await;
        let state = rig.state();
        assert_eq!(state.withdrawn, vec![Q1.to_string()]);
        assert_eq!(rig.ids(), vec![Q2.to_string()]);
        assert!(!rig.journal_text().contains(Q1));

        // After a restart too, a settled item notified before is withdrawn.
        let s = &rig.site;
        s.hold(
            WS_A,
            ALICE,
            s.approval(P1, "urgent", "2026-12-01T00:00:02Z", "builder"),
        );
        rig.tick().await;
        assert!(rig.journal_text().contains(P1));
        rig.restart();
        rig.site.settle_elsewhere(P1);
        rig.tick().await;
        assert_eq!(rig.state().withdrawn, vec![P1.to_string()]);
        assert!(!rig.journal_text().contains(P1));

        // Withdrawn ids age out of the report.
        rig.now += WITHDRAWN_FOR + Duration::from_secs(1);
        assert!(rig.state().withdrawn.is_empty());
    }
}

#[tokio::test]
async fn a2_a_truncated_listing_withdraws_nothing() {
    let mut rig = Rig::new(Flavor::Cloud);
    let s = &rig.site;
    s.hold(
        WS_A,
        ALICE,
        s.question(Q1, "blocking", "2026-12-01T00:00:00Z", "builder"),
    );
    rig.tick().await;
    rig.site.settle_elsewhere(Q1);
    *rig.site.truncated.lock().unwrap() = true;
    rig.tick().await;
    let state = rig.state();
    assert!(state.truncated && state.withdrawn.is_empty());
    assert!(rig.journal_text().contains(Q1));
}

// A3: which severities notify, and the order.

#[tokio::test]
async fn a3_blocking_and_urgent_notify_once_normal_only_counts_most_severe_first() {
    for flavor in flavors() {
        let mut rig = Rig::new(flavor);
        let s = &rig.site;
        s.hold(
            WS_A,
            ALICE,
            s.question("huq_normalold0001", "normal", "2026-11-01T00:00:00Z", "a"),
        );
        s.hold(
            WS_A,
            ALICE,
            s.approval("apq_urgentnew0001", "urgent", "2026-12-02T00:00:00Z", "b"),
        );
        s.hold(
            WS_A,
            ALICE,
            s.question("huq_blockingnew01", "blocking", "2026-12-03T00:00:00Z", "c"),
        );
        s.hold(
            WS_A,
            ALICE,
            s.question("huq_urgentold0001", "urgent", "2026-12-01T00:00:00Z", "d"),
        );
        s.hold(
            WS_A,
            ALICE,
            s.question("huq_oddseverity01", "critical", "2026-10-01T00:00:00Z", "e"),
        );
        rig.tick().await;
        let state = rig.state();
        let order: Vec<&str> = state.items.iter().map(|i| i.request_id.as_str()).collect();
        assert_eq!(
            order,
            [
                "huq_blockingnew01",
                "huq_urgentold0001",
                "apq_urgentnew0001",
                "huq_oddseverity01",
                "huq_normalold0001",
            ]
        );
        assert_eq!(state.count, 5);
        let alerted: Vec<bool> = state.items.iter().map(|i| i.alerted).collect();
        assert_eq!(alerted, [true, true, true, false, false]);
        // One notification per item, each with the same fixed text.
        assert_eq!(
            rig.delivery.sent(),
            vec![(TITLE.to_string(), BODY.to_string()); 3]
        );
        // Each opens its own item, and only says which.
        let mut opens = rig.delivery.opens();
        opens.sort();
        let mut alerted: Vec<String> = state
            .items
            .iter()
            .filter(|item| item.alerted)
            .map(|item| item.request_id.clone())
            .collect();
        alerted.sort();
        assert_eq!(opens, alerted);
    }
}

#[test]
fn a_notification_link_names_only_the_item() {
    assert_eq!(
        alerts::link("huq_blockold0001"),
        "agent-relay-owner-inbox:huq_blockold0001"
    );
    assert!(alerts::link("apq_x0000001").starts_with(alerts::LINK));
}

#[tokio::test]
async fn a3_normal_items_alone_raise_no_notification() {
    let mut rig = Rig::new(Flavor::Control);
    let s = &rig.site;
    s.hold(
        WS_A,
        ALICE,
        s.question(Q1, "normal", "2026-12-01T00:00:00Z", "builder"),
    );
    rig.tick().await;
    assert_eq!(rig.state().count, 1);
    assert!(rig.delivery.sent().is_empty());
    assert!(!rig.journal_text().contains(Q1));
}

// A5: actions carry the listed workspace and the item's own id.

#[tokio::test]
async fn a5_answer_goes_to_the_question_in_its_workspace_and_settles_it() {
    for flavor in flavors() {
        let mut rig = Rig::new(flavor);
        let s = &rig.site;
        s.hold(
            WS_A,
            ALICE,
            s.question(Q1, "blocking", "2026-12-01T00:00:00Z", "builder"),
        );
        rig.tick().await;
        let state = rig
            .inbox
            .answer(Q1, Some("Yes, rotate it"), &[])
            .await
            .unwrap();
        assert_eq!(
            rig.site.posts(),
            vec![(
                format!("/workspaces/{WS_A}/delegates/inbox/questions/{Q1}"),
                Some(json!({ "answer": "Yes, rotate it" }))
            )]
        );
        assert_eq!(state.count, 0);
        assert_eq!(state.withdrawn, vec![Q1.to_string()]);
        // Not listed any more: refused here, no second request.
        let error = rig.inbox.answer(Q1, Some("again"), &[]).await.unwrap_err();
        assert_eq!(error.data.kind, ErrorKind::NotFound);
        assert_eq!(rig.site.posts().len(), 1);
    }
}

#[tokio::test]
async fn a5_approve_and_deny_go_to_the_approval_request_and_report_the_approval() {
    for flavor in flavors() {
        let mut rig = Rig::new(flavor);
        let s = &rig.site;
        s.hold(
            WS_A,
            ALICE,
            s.approval(P1, "urgent", "2026-12-01T00:00:00Z", "builder"),
        );
        s.hold(
            WS_A,
            ALICE,
            s.approval("apq_aliceapproval2", "normal", "2026-12-01T00:00:01Z", "b"),
        );
        rig.tick().await;
        let approved = rig
            .inbox
            .decide(P1, OwnerInboxDecision::Approve)
            .await
            .unwrap();
        assert_eq!(approved.status, "approved");
        assert_eq!(approved.approval_id.as_deref(), Some("apr_granted01"));
        let denied = rig
            .inbox
            .decide("apq_aliceapproval2", OwnerInboxDecision::Deny)
            .await
            .unwrap();
        assert_eq!(
            (denied.status.as_str(), denied.approval_id),
            ("denied", None)
        );
        assert_eq!(denied.state.count, 0);
        assert_eq!(
            rig.site.posts(),
            vec![
                (
                    format!("/workspaces/{WS_A}/delegates/approval-requests/{P1}"),
                    Some(json!({ "decision": "approve" }))
                ),
                (
                    format!("/workspaces/{WS_A}/delegates/approval-requests/apq_aliceapproval2"),
                    Some(json!({ "decision": "deny" }))
                ),
            ]
        );
    }
}

#[tokio::test]
async fn a5_an_item_already_settled_on_the_site_leaves_the_inbox() {
    for flavor in flavors() {
        let mut rig = Rig::new(flavor);
        let s = &rig.site;
        s.hold(
            WS_A,
            ALICE,
            s.approval(P1, "normal", "2026-12-01T00:00:00Z", "builder"),
        );
        s.hold(
            WS_A,
            ALICE,
            s.question(Q1, "normal", "2026-12-01T00:00:00Z", "builder"),
        );
        rig.tick().await;
        // Decided and answered on another device since the listing.
        for held in rig.site.held.lock().unwrap().iter_mut() {
            held.row["status"] = json!("settled");
        }
        let error = rig
            .inbox
            .decide(P1, OwnerInboxDecision::Deny)
            .await
            .unwrap_err();
        assert_eq!(error.data.kind, ErrorKind::Conflict);
        rig.site.settle_elsewhere(Q1);
        let error = rig.inbox.answer(Q1, Some("yes"), &[]).await.unwrap_err();
        assert_eq!(error.data.kind, ErrorKind::NotFound);
        assert_eq!(rig.state().count, 0);
    }
}

#[tokio::test]
async fn a5_a_failed_action_keeps_the_item() {
    let mut rig = Rig::new(Flavor::Cloud);
    let s = &rig.site;
    s.hold(
        WS_A,
        ALICE,
        s.question(Q1, "normal", "2026-12-01T00:00:00Z", "builder"),
    );
    rig.tick().await;
    rig.site.fail(CloudError::Status {
        status: 503,
        message: None,
        code: None,
    });
    let error = rig.inbox.answer(Q1, Some("yes"), &[]).await.unwrap_err();
    assert_eq!(error.data.kind, ErrorKind::CloudFailed);
    rig.site.fail(CloudError::Status {
        status: 429,
        message: None,
        code: None,
    });
    let error = rig.inbox.answer(Q1, Some("yes"), &[]).await.unwrap_err();
    assert_eq!(error.data.kind, ErrorKind::RateLimited);
    assert_eq!(rig.ids(), vec![Q1.to_string()]);
}

#[tokio::test]
async fn a_question_the_site_wants_confirmed_elsewhere_stays_waiting() {
    let mut rig = Rig::new(Flavor::Cloud);
    let s = &rig.site;
    s.hold(
        WS_A,
        ALICE,
        s.question(Q1, "blocking", "2026-12-01T00:00:00Z", "builder"),
    );
    rig.tick().await;
    rig.site.fail(CloudError::Status {
        status: 409,
        message: Some("A structured question requires a human confirmation".into()),
        code: Some("confirmation_required".into()),
    });
    let error = rig.inbox.answer(Q1, Some("yes"), &[]).await.unwrap_err();
    assert_eq!(error.data.kind, ErrorKind::CloudRefused);
    assert_eq!(error.message, actions::CONFIRM_ELSEWHERE);
    // Not taken as answered elsewhere: it is still listed, still notified.
    assert_eq!(rig.ids(), vec![Q1.to_string()]);
    assert!(rig.journal_text().contains(Q1));
}

#[tokio::test]
async fn a5_a_refused_sign_in_asks_for_sign_in_and_is_not_used_again() {
    for flavor in flavors() {
        for refused in [
            CloudError::Rejected,
            CloudError::Status {
                status: 401,
                message: None,
                code: None,
            },
        ] {
            let mut rig = Rig::new(flavor);
            let s = &rig.site;
            s.hold(
                WS_A,
                ALICE,
                s.question(Q1, "blocking", "2026-12-01T00:00:00Z", "builder"),
            );
            s.hold(
                WS_A,
                BOB,
                s.question(BOBQ, "normal", "2026-12-01T00:00:00Z", "bobs-agent"),
            );
            rig.tick().await;
            assert!(rig.state().items[0].alerted);
            rig.site.fail(refused);
            let error = rig.inbox.answer(Q1, Some("yes"), &[]).await.unwrap_err();
            assert_eq!(error.data.kind, ErrorKind::Unauthorized);
            let state = rig.state();
            assert_eq!((state.status.as_str(), state.count), ("sign_in_again", 0));
            assert_eq!(state.withdrawn, vec![Q1.to_string()]);
            assert_eq!(rig.site.posts().len(), 1);

            // Nothing more goes out with that sign-in: no retry of the
            // answer, and no listing before the pause ends.
            let error = rig.inbox.answer(Q1, Some("yes"), &[]).await.unwrap_err();
            assert_eq!(error.data.kind, ErrorKind::NotFound);
            let listings = rig.site.list_paths().len();
            assert!(rig.tick().await > Duration::ZERO);
            assert_eq!(rig.site.list_paths().len(), listings);
            assert_eq!(rig.site.posts().len(), 1);
            // Not after the pause either: only a new sign-in lists again.
            rig.now += ROUTE_OFF_BACKOFF * 2;
            rig.tick().await;
            assert_eq!(rig.site.list_paths().len(), listings);
            assert_eq!(rig.state().status, "sign_in_again");

            // Another person signing in starts afresh and never acts on
            // Alice's item.
            rig.site.sign_in(Some(account(WS_A, BOB)));
            rig.tick().await;
            assert_eq!(rig.ids(), vec![BOBQ.to_string()]);
            let error = rig.inbox.answer(Q1, Some("yes"), &[]).await.unwrap_err();
            assert_eq!(error.data.kind, ErrorKind::NotFound);
            assert_eq!(rig.site.posts().len(), 1);
        }
    }
}

#[tokio::test]
async fn an_action_forbidden_for_one_item_keeps_the_other_items_and_sign_in() {
    for flavor in flavors() {
        let mut rig = Rig::new(flavor);
        let s = &rig.site;
        for id in [Q1, Q2] {
            s.hold(
                WS_A,
                ALICE,
                s.question(id, "normal", "2026-12-01T00:00:00Z", "builder"),
            );
        }
        rig.tick().await;
        rig.site.fail(CloudError::Status {
            status: 403,
            message: None,
            code: None,
        });
        let error = rig.inbox.answer(Q1, Some("yes"), &[]).await.unwrap_err();
        assert_eq!(error.data.kind, ErrorKind::CloudRefused);
        assert_eq!(rig.state().status, "ready");
        assert_eq!(rig.state().count, 2);
        rig.inbox.answer(Q2, Some("yes"), &[]).await.unwrap();
        assert_eq!(rig.state().count, 1);
        assert_eq!(rig.site.posts().len(), 2);
    }
}

#[tokio::test]
async fn a_backlog_delivers_a_bounded_batch_without_losing_pending_items() {
    for flavor in flavors() {
        let mut rig = Rig::new(flavor);
        let s = &rig.site;
        for index in 0..8 {
            let id = format!("huq_burst{index:08}");
            s.hold(
                WS_A,
                ALICE,
                s.question(&id, "blocking", "2026-12-01T00:00:00Z", "builder"),
            );
        }
        rig.tick().await;
        assert_eq!(rig.state().count, 8);
        assert_eq!(rig.delivery.sent().len(), alerts::MAX_PER_POLL);
        assert_eq!(
            rig.state().items.iter().filter(|item| item.alerted).count(),
            alerts::MAX_PER_POLL
        );
        rig.now += POLL_EVERY;
        rig.tick().await;
        assert_eq!(rig.delivery.sent().len(), alerts::MAX_PER_POLL * 2);
        rig.now += POLL_EVERY;
        rig.tick().await;
        assert_eq!(rig.delivery.sent().len(), 8);
        assert!(rig.state().items.iter().all(|item| item.alerted));
    }
}

#[tokio::test]
async fn a5_a_settled_item_leaves_the_notified_journal() {
    for flavor in flavors() {
        let mut rig = Rig::new(flavor);
        let s = &rig.site;
        s.hold(
            WS_A,
            ALICE,
            s.question(Q1, "blocking", "2026-12-01T00:00:00Z", "builder"),
        );
        s.hold(
            WS_A,
            ALICE,
            s.question(Q2, "urgent", "2026-12-01T00:00:01Z", "builder"),
        );
        s.hold(
            WS_A,
            ALICE,
            s.approval(P1, "blocking", "2026-12-01T00:00:02Z", "builder"),
        );
        rig.tick().await;
        let journal = rig.journal_text();
        assert!(journal.contains(Q1) && journal.contains(Q2) && journal.contains(P1));

        // Answered here: 200.
        rig.inbox.answer(Q1, Some("yes"), &[]).await.unwrap();
        assert!(!rig.journal_text().contains(Q1));
        // Gone on the site: 404.
        rig.site.fail(CloudError::Status {
            status: 404,
            message: None,
            code: None,
        });
        let error = rig.inbox.answer(Q2, Some("yes"), &[]).await.unwrap_err();
        assert_eq!(error.data.kind, ErrorKind::NotFound);
        assert!(!rig.journal_text().contains(Q2));
        // Already decided: 409.
        rig.site.fail(CloudError::Status {
            status: 409,
            message: None,
            code: None,
        });
        let error = rig
            .inbox
            .decide(P1, OwnerInboxDecision::Approve)
            .await
            .unwrap_err();
        assert_eq!(error.data.kind, ErrorKind::Conflict);
        assert!(!rig.journal_text().contains(P1));

        let state = rig.state();
        assert_eq!(state.count, 0);
        assert_eq!(
            state.withdrawn,
            vec![Q1.to_string(), Q2.to_string(), P1.to_string()]
        );
        // Nothing comes back as already notified after a restart.
        rig.restart();
        let journal = rig.journal_text();
        assert!(!journal.contains(Q1) && !journal.contains(Q2) && !journal.contains(P1));
    }
}

#[tokio::test]
async fn an_expired_item_says_so_and_leaves_the_inbox() {
    let mut rig = Rig::new(Flavor::Cloud);
    let s = &rig.site;
    s.hold(
        WS_A,
        ALICE,
        s.question(Q1, "normal", "2026-12-01T00:00:00Z", "builder"),
    );
    s.hold(
        WS_A,
        ALICE,
        s.question(Q2, "normal", "2026-12-01T00:00:01Z", "builder"),
    );
    rig.tick().await;
    // The site's 409 `expired`: its short message is all that arrives.
    rig.site.fail(CloudError::Status {
        status: 409,
        message: Some("This question has expired".into()),
        code: None,
    });
    let error = rig.inbox.answer(Q1, Some("yes"), &[]).await.unwrap_err();
    assert_eq!(error.data.kind, ErrorKind::Conflict);
    assert_eq!(error.message, actions::EXPIRED);
    // Another 409 keeps its own message.
    rig.site.fail(CloudError::Status {
        status: 409,
        message: Some("This question was already answered".into()),
        code: None,
    });
    let error = rig.inbox.answer(Q2, Some("yes"), &[]).await.unwrap_err();
    assert_eq!(error.data.kind, ErrorKind::Conflict);
    assert_ne!(error.message, actions::EXPIRED);
    let state = rig.state();
    assert_eq!(state.count, 0);
    assert!(state.items.is_empty());
}

#[tokio::test]
async fn a5_malformed_ids_and_answers_are_refused_before_any_request() {
    let mut rig = Rig::new(Flavor::Cloud);
    let s = &rig.site;
    s.hold(
        WS_A,
        ALICE,
        s.question(Q1, "normal", "2026-12-01T00:00:00Z", "builder"),
    );
    rig.tick().await;
    for (id, answer) in [
        ("huq_../../x", "yes"),
        (P1, "yes"),
        (Q1, "   "),
        (Q1, &"x".repeat(client::MAX_ANSWER + 1)),
    ] {
        let error = rig.inbox.answer(id, Some(answer), &[]).await.unwrap_err();
        assert_eq!(error.data.kind, ErrorKind::InvalidParams, "{id}");
    }
    let error = rig
        .inbox
        .decide(Q1, OwnerInboxDecision::Approve)
        .await
        .unwrap_err();
    assert_eq!(error.data.kind, ErrorKind::InvalidParams);
    assert!(rig.site.posts().is_empty());
}

// A6: a notification that could not be requested keeps the item and is
// tried again.

#[tokio::test]
async fn a6_a_failed_notification_keeps_the_item_and_retries() {
    for flavor in flavors() {
        let mut rig = Rig::new(flavor);
        let s = &rig.site;
        s.hold(
            WS_A,
            ALICE,
            s.question(Q1, "blocking", "2026-12-01T00:00:00Z", "builder"),
        );
        rig.delivery.set_failing(true);
        rig.tick().await;
        let state = rig.state();
        assert_eq!(state.notification_status, "failed");
        assert_eq!((state.count, state.items[0].alerted), (1, false));
        assert!(!rig.journal_text().contains(Q1));

        rig.delivery.set_failing(false);
        rig.tick().await;
        rig.tick().await;
        assert_eq!(rig.delivery.sent().len(), 1);
        assert_eq!(rig.state().notification_status, "ready");
    }
}

#[tokio::test]
async fn a6_an_unsaveable_journal_holds_the_notification_and_keeps_the_item() {
    let dir = tempfile::tempdir().unwrap();
    // The data folder is a file: the journal cannot be saved.
    let blocked = dir.path().join("not-a-folder");
    std::fs::write(&blocked, b"").unwrap();
    let site = FakeSite::new(Flavor::Cloud);
    site.hold(
        WS_A,
        ALICE,
        site.question(Q1, "blocking", "2026-12-01T00:00:00Z", "builder"),
    );
    let inbox = Rig::inbox_on(&blocked, &site);
    let now = Instant::now();
    inbox.report_display_at(NotificationPermission::Allowed, now);
    let delivery = FakeDelivery::default();
    inbox.tick(&delivery, now, true).await;
    let state = inbox.status_at(now);
    assert_eq!(state.notification_status, "store_failed");
    assert_eq!(state.count, 1);
    assert!(delivery.sent().is_empty());
}

#[tokio::test]
async fn a6_no_app_or_denied_holds_the_notification_until_an_app_can_show_it() {
    let mut rig = Rig::new(Flavor::Cloud);
    let s = &rig.site;
    s.hold(
        WS_A,
        ALICE,
        s.question(Q1, "blocking", "2026-12-01T00:00:00Z", "builder"),
    );
    rig.now += MIN_INTERVAL;
    rig.inbox
        .report_display_at(NotificationPermission::Denied, rig.now);
    rig.inbox.tick(&rig.delivery, rig.now, true).await;
    assert_eq!(rig.state().notification_status, "denied");

    rig.now += alerts::DISPLAY_REPORT_LIVE + MIN_INTERVAL;
    rig.inbox.tick(&rig.delivery, rig.now, true).await;
    assert_eq!(rig.state().notification_status, "no_app");
    assert!(rig.delivery.sent().is_empty());

    rig.tick().await;
    assert_eq!(rig.delivery.sent().len(), 1);

    let unsupported = FakeDelivery {
        unsupported: true,
        ..FakeDelivery::default()
    };
    rig.now += MIN_INTERVAL;
    rig.inbox.tick(&unsupported, rig.now, true).await;
    assert_eq!(rig.state().notification_status, "unsupported");
}

// Privacy: nothing an item says leaves the app's own view.

#[tokio::test]
async fn privacy_notifications_and_the_journal_carry_no_item_content() {
    for flavor in flavors() {
        let mut rig = Rig::new(flavor);
        let s = &rig.site;
        s.hold(
            WS_A,
            ALICE,
            s.question(Q1, "blocking", "2026-12-01T00:00:00Z", "builder"),
        );
        rig.tick().await;
        let s = &rig.site;
        s.hold(
            WS_A,
            ALICE,
            s.approval(P1, "urgent", "2026-12-01T00:00:01Z", "deployer"),
        );
        rig.tick().await;
        // Fixed text only: no agent's name, question, action or note.
        let sent = rig.delivery.sent();
        assert_eq!(sent, vec![(TITLE.to_string(), BODY.to_string()); 2]);
        for (title, body) in &sent {
            for leaked in [
                SECRET_QUESTION,
                SECRET_NOTE,
                SECRET_ACTION,
                "builder",
                "deployer",
            ] {
                assert!(!title.contains(leaked) && !body.contains(leaked));
            }
        }
        // The journal holds ids only: no content and no agent names.
        let journal = rig.journal_text();
        for leaked in [
            SECRET_QUESTION,
            SECRET_NOTE,
            SECRET_ACTION,
            "builder",
            "deployer",
        ] {
            assert!(!journal.contains(leaked), "journal holds {leaked}");
        }
        assert!(journal.contains(Q1) && journal.contains(P1));
        // The app's own view does have the content.
        let state = rig.state();
        assert_eq!(state.items[0].question.as_deref(), Some(SECRET_QUESTION));
        assert_eq!(state.items[1].note.as_deref(), Some(SECRET_NOTE));
        assert_eq!(state.items[1].actions[0]["command"], SECRET_ACTION);
    }
}

#[test]
fn privacy_the_notification_text_is_fixed_and_generic() {
    assert_eq!(TITLE, "Needs your input");
    for text in [TITLE, BODY] {
        assert!(!text.contains('\n') && !text.chars().any(char::is_numeric));
    }
}

// Pacing and refusals.

#[tokio::test]
async fn listing_backs_off_on_busy_and_offline_and_keeps_the_items() {
    let mut rig = Rig::new(Flavor::Cloud);
    let s = &rig.site;
    s.hold(
        WS_A,
        ALICE,
        s.question(Q1, "normal", "2026-12-01T00:00:00Z", "builder"),
    );
    rig.tick().await;
    for (error, expected) in [
        (
            CloudError::Status {
                status: 429,
                message: None,
                code: None,
            },
            BACKOFF,
        ),
        (
            CloudError::Status {
                status: 503,
                message: None,
                code: None,
            },
            BACKOFF * 2,
        ),
        (CloudError::Unreachable, BACKOFF * 4),
    ] {
        rig.site.fail(error);
        assert_eq!(rig.tick().await, expected);
        let state = rig.state();
        assert_eq!((state.status.as_str(), state.count), ("offline", 1));
        // Not listed again before the backoff, even when asked.
        let calls = rig.site.list_paths().len();
        let wait = rig.tick().await;
        assert!(wait > Duration::ZERO && wait <= expected);
        assert_eq!(rig.site.list_paths().len(), calls);
        rig.now += expected;
    }
    rig.tick().await;
    assert_eq!(rig.state().status, "ready");
}

#[tokio::test]
async fn listing_refused_sign_in_or_route_clears_the_items() {
    for (error, status) in [
        (CloudError::Rejected, "sign_in_again"),
        (
            CloudError::Status {
                status: 401,
                message: None,
                code: None,
            },
            "sign_in_again",
        ),
        (
            CloudError::Status {
                status: 403,
                message: None,
                code: None,
            },
            "sign_in_again",
        ),
        (
            CloudError::Status {
                status: 404,
                message: None,
                code: None,
            },
            "unavailable",
        ),
        (
            CloudError::GateOnly {
                relaygate_url: None,
            },
            "unavailable",
        ),
    ] {
        let mut rig = Rig::new(Flavor::Control);
        let s = &rig.site;
        s.hold(
            WS_A,
            ALICE,
            s.question(Q1, "blocking", "2026-12-01T00:00:00Z", "builder"),
        );
        rig.tick().await;
        rig.site.fail(error);
        assert_eq!(rig.tick().await, ROUTE_OFF_BACKOFF);
        let state = rig.state();
        assert_eq!((state.status.as_str(), state.count), (status, 0));
        assert_eq!(state.withdrawn, vec![Q1.to_string()]);
        // A refused sign-in is not listed with again, however long after;
        // a site without the route is asked again after the pause.
        let listings = rig.site.list_paths().len();
        rig.now += ROUTE_OFF_BACKOFF;
        rig.tick().await;
        let again = usize::from(status != "sign_in_again");
        assert_eq!(rig.site.list_paths().len(), listings + again, "{status}");
        if status == "sign_in_again" {
            rig.site.sign_in_again();
            rig.tick().await;
            assert_eq!(rig.site.list_paths().len(), listings + 1);
            assert_eq!(rig.state().status, "ready");
        }
    }
}

#[tokio::test]
async fn polling_waits_between_listings_unless_asked() {
    let mut rig = Rig::new(Flavor::Cloud);
    rig.tick().await;
    let now = rig.now + Duration::from_secs(10);
    assert_eq!(
        rig.inbox.tick(&rig.delivery, now, false).await,
        POLL_EVERY - Duration::from_secs(10)
    );
    let now = rig.now + Duration::from_secs(1);
    assert_eq!(
        rig.inbox.tick(&rig.delivery, now, true).await,
        MIN_INTERVAL - Duration::from_secs(1)
    );
    assert_eq!(rig.site.list_paths().len(), 1);
}

#[tokio::test]
async fn a_listing_asked_for_too_soon_runs_once_the_interval_passes() {
    let mut rig = Rig::new(Flavor::Cloud);
    rig.tick().await;
    let soon = rig.now + Duration::from_secs(1);
    assert_eq!(
        rig.inbox.tick(&rig.delivery, soon, true).await,
        MIN_INTERVAL - Duration::from_secs(1)
    );
    // The poller wakes from the short sleep, not asked again: still due.
    let later = rig.now + MIN_INTERVAL;
    assert_eq!(
        rig.inbox.tick(&rig.delivery, later, false).await,
        POLL_EVERY
    );
    assert_eq!(rig.site.list_paths().len(), 2);
    // And only once.
    let after = later + MIN_INTERVAL;
    assert_eq!(
        rig.inbox.tick(&rig.delivery, after, false).await,
        POLL_EVERY - MIN_INTERVAL
    );
    assert_eq!(rig.site.list_paths().len(), 2);
}

/// The poller never renews a session that is not fresh; a listing asked for
/// meanwhile runs once it is.
#[tokio::test]
async fn a_listing_waits_for_a_fresh_session_and_never_renews_it() {
    let dir = tempfile::tempdir().unwrap();
    let site = FakeSite::new(Flavor::Cloud);
    let fresh = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let weak: Weak<FakeSite> = Arc::downgrade(&site);
    let gate = fresh.clone();
    let inbox = Inbox::listing_when(
        dir.path(),
        weak,
        Box::new(move || {
            if gate.load(std::sync::atomic::Ordering::SeqCst) {
                Freshness::Fresh
            } else {
                Freshness::Renewing
            }
        }),
    );
    let delivery = FakeDelivery::default();
    let now = Instant::now();
    assert_eq!(inbox.tick(&delivery, now, true).await, MIN_INTERVAL);
    assert!(site.list_paths().is_empty());
    assert_eq!(inbox.status_at(now).status, "loading");
    fresh.store(true, std::sync::atomic::Ordering::SeqCst);
    let later = now + MIN_INTERVAL;
    assert_eq!(inbox.tick(&delivery, later, false).await, POLL_EVERY);
    assert_eq!(site.list_paths().len(), 1);
}

/// A session that cannot be renewed (not refreshable, or Cloud refused it)
/// is a refused sign-in: the items go, the person is asked to sign in again,
/// and nothing is listed until another sign-in.
#[tokio::test]
async fn a_session_that_cannot_be_renewed_asks_for_sign_in_and_clears_the_items() {
    let dir = tempfile::tempdir().unwrap();
    let site = FakeSite::new(Flavor::Cloud);
    site.hold(
        WS_A,
        ALICE,
        site.question(Q1, "blocking", "2026-12-01T00:00:00Z", "builder"),
    );
    let session = Arc::new(Mutex::new(Freshness::Fresh));
    let weak: Weak<FakeSite> = Arc::downgrade(&site);
    let gate = session.clone();
    let inbox = Inbox::listing_when(dir.path(), weak, Box::new(move || *gate.lock().unwrap()));
    let delivery = FakeDelivery::default();
    let mut now = Instant::now();
    inbox.report_display_at(NotificationPermission::Allowed, now);
    assert_eq!(inbox.tick(&delivery, now, true).await, POLL_EVERY);
    assert_eq!(inbox.status_at(now).count, 1);
    assert_eq!(delivery.sent().len(), 1);

    *session.lock().unwrap() = Freshness::SignInAgain;
    now += MIN_INTERVAL;
    assert_eq!(inbox.tick(&delivery, now, true).await, POLL_EVERY);
    let state = inbox.status_at(now);
    assert_eq!((state.status.as_str(), state.count), ("sign_in_again", 0));
    assert_eq!(state.withdrawn, vec![Q1.to_string()]);
    assert_eq!(site.list_paths().len(), 1);

    // Not listed with again, even should the session look fresh once more.
    *session.lock().unwrap() = Freshness::Fresh;
    now += ROUTE_OFF_BACKOFF;
    inbox.tick(&delivery, now, true).await;
    assert_eq!(site.list_paths().len(), 1);
    assert_eq!(inbox.status_at(now).status, "sign_in_again");

    // A new sign-in lists again.
    site.sign_in_again();
    now += MIN_INTERVAL;
    inbox.report_display_at(NotificationPermission::Allowed, now);
    assert_eq!(inbox.tick(&delivery, now, true).await, POLL_EVERY);
    assert_eq!(site.list_paths().len(), 2);
    let state = inbox.status_at(now);
    assert_eq!((state.status.as_str(), state.count), ("ready", 1));
}

// Reading the routes' answers.

#[test]
fn a_listing_skips_what_is_not_a_pending_item_of_a_known_kind() {
    let site = FakeSite::new(Flavor::Control);
    let mut answered = site.question(Q2, "urgent", "2026-12-01T00:00:00Z", "a");
    answered["status"] = json!("answered");
    let listing = client::listing(&json!({
        "items": [
            site.question(Q1, "urgent", "2026-12-01T00:00:00Z", "a"),
            site.question(Q1, "urgent", "2026-12-01T00:00:00Z", "dup"),
            answered,
            { "kind": "poll", "request_id": "huq_unknownkind1", "status": "pending" },
            site.question("huq_short", "urgent", "2026-12-01T00:00:00Z", "a"),
            site.approval("huq_wrongprefix1", "urgent", "2026-12-01T00:00:00Z", "a"),
        ],
        "truncated": true,
    }))
    .unwrap();
    let ids: Vec<&str> = listing
        .items
        .iter()
        .map(|i| i.request_id.as_str())
        .collect();
    assert_eq!(ids, [Q1]);
    assert!(listing.truncated);
    assert_eq!(listing.items[0].kind, OwnerInboxKind::Question);
    assert!(client::listing(&json!({ "error": "x" })).is_none());
}

#[tokio::test]
async fn the_methods_answer_over_the_contract() {
    let mut rig = Rig::new(Flavor::Cloud);
    let s = &rig.site;
    s.hold(
        WS_A,
        ALICE,
        s.question(Q1, "normal", "2026-12-01T00:00:00Z", "builder"),
    );
    rig.tick().await;
    let status = methods::dispatch(Some(rig.inbox.clone()), "owner_inbox.status", json!({}))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(status["count"], 1);
    let answered = methods::dispatch(
        Some(rig.inbox.clone()),
        "owner_inbox.answer",
        json!({ "request_id": Q1, "answer": "ok" }),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(answered["count"], 0);
    let missing = methods::dispatch(None, "owner_inbox.status", json!({}))
        .await
        .unwrap();
    assert_eq!(missing.unwrap_err().data.kind, ErrorKind::Refused);
    assert!(
        methods::dispatch(None, "coordination_advisories.status", json!({}))
            .await
            .is_none()
    );
}

/// Places every caller with a pid under an agent process whose session
/// cannot be named: the person guard treats it as an agent session.
struct EveryCallerAnAgent;

impl agent_relay_node::relay::sessions::SessionDirectory for EveryCallerAnAgent {
    fn sessions(&self) -> Vec<agent_relay_node::relay::sessions::DiscoveredSession> {
        Vec::new()
    }

    fn caller(
        &self,
        _pid: i32,
    ) -> Result<
        agent_relay_node::relay::sessions::DiscoveredSession,
        agent_relay_node::relay::sessions::CallerMiss,
    > {
        Err(agent_relay_node::relay::sessions::CallerMiss::Unattributed)
    }
}

fn guarded_core(dir: &Path) -> Arc<Core> {
    use agent_relay_node::relay::daemon::{Config, Plugins};
    use agent_relay_node::relay::paths::CorePaths;
    let config = Config {
        paths: CorePaths::for_socket(dir.join("core.sock")).unwrap(),
        home: dir.to_path_buf(),
        app_data_dir: dir.join("app-data"),
        env: Default::default(),
        version: "0.0.0-test".into(),
        host_name: "Test Desk.local".into(),
        rediscover_every: Duration::from_secs(3600),
        push_timing: Default::default(),
        delivery_timing: Default::default(),
    };
    let plugins = Plugins {
        sessions: Arc::new(EveryCallerAnAgent),
        ..Plugins::default()
    };
    Core::with_plugins(config, plugins).0
}

#[tokio::test]
async fn an_agent_session_is_refused_every_owner_inbox_method() {
    use agent_relay_node::relay::daemon::CallContext;
    let mut rig = Rig::new(Flavor::Cloud);
    let s = &rig.site;
    s.hold(
        WS_A,
        ALICE,
        s.approval(P1, "blocking", "2026-12-01T00:00:00Z", "builder"),
    );
    s.hold(
        WS_A,
        ALICE,
        s.question(Q1, "blocking", "2026-12-01T00:00:01Z", "builder"),
    );
    rig.tick().await;
    let home = tempfile::tempdir().unwrap();
    let core = guarded_core(home.path());
    let agent = CallContext {
        peer_pid: Some(4105),
        connection_id: Some(1),
    };
    for (name, params) in [
        ("owner_inbox.status", json!({})),
        (
            "owner_inbox.decide",
            json!({ "request_id": P1, "decision": "approve" }),
        ),
        (
            "owner_inbox.answer",
            json!({ "request_id": Q1, "answer": "yes" }),
        ),
    ] {
        let refused = call(&core, &agent, Some(rig.inbox.clone()), name, params)
            .await
            .unwrap()
            .unwrap_err();
        assert_eq!(refused.data.kind, ErrorKind::Refused, "{name}");
        assert!(!refused.message.contains(SECRET_QUESTION));
    }
    assert!(rig.site.posts().is_empty(), "nothing was sent");
    assert_eq!(rig.state().count, 2);
    // The person's own app (no agent above it) is served.
    let person = CallContext {
        peer_pid: None,
        connection_id: Some(2),
    };
    let decided = call(
        &core,
        &person,
        Some(rig.inbox.clone()),
        "owner_inbox.decide",
        json!({ "request_id": P1, "decision": "approve" }),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(decided["status"], "approved");
    assert!(call(
        &core,
        &agent,
        None,
        "coordination_advisories.status",
        json!({})
    )
    .await
    .is_none());
}

#[tokio::test]
async fn only_the_person_can_report_owner_inbox_notification_display() {
    use crate::account::{plugin::AccountMethods, Account};
    use crate::history::uploader::{ProcessRunner, Uploader};
    use agent_relay_node::relay::daemon::{CallContext, MethodExtension, Plugins};

    let home = tempfile::tempdir().unwrap();
    let core = guarded_core(home.path());
    let config = core.config();
    let uploader = Arc::new(Uploader::new(Arc::new(ProcessRunner::new(
        home.path().join("no-probe"),
    ))));
    let account = Arc::new(Account::new(&config.env, &config.app_data_dir, uploader));
    account.register_coordination_advisories(config, &mut Plugins::default());
    let methods = AccountMethods(account);
    let display = "coordination_advisories.notifications.display";
    let agent = CallContext {
        peer_pid: Some(4105),
        connection_id: Some(1),
    };
    let person = CallContext {
        peer_pid: None,
        connection_id: Some(2),
    };

    for permission in ["allowed", "denied"] {
        let refused = methods
            .call(&core, &agent, display, json!({"permission": permission}))
            .await
            .unwrap()
            .unwrap_err();
        assert_eq!(refused.data.kind, ErrorKind::Refused);
    }
    methods
        .call(&core, &person, display, json!({"permission": "allowed"}))
        .await
        .unwrap()
        .unwrap();
}

// Races between a listing and an action, and new sign-ins.

#[tokio::test]
async fn a_listing_under_way_when_an_item_is_settled_does_not_bring_it_back() {
    for flavor in flavors() {
        let mut rig = Rig::new(flavor);
        let s = &rig.site;
        s.hold(
            WS_A,
            ALICE,
            s.question(Q1, "blocking", "2026-12-01T00:00:00Z", "builder"),
        );
        rig.tick().await;
        assert_eq!(rig.delivery.sent().len(), 1);

        // A listing asked for before the answer, answered after it.
        let release = rig.site.hold_next_listing();
        rig.now += MIN_INTERVAL + Duration::from_millis(1);
        let now = rig.now;
        let (wait, answered) = tokio::join!(rig.inbox.tick(&rig.delivery, now, true), async {
            let answered = rig.inbox.answer(Q1, Some("yes"), &[]).await;
            release.send(()).unwrap();
            answered
        });
        answered.unwrap();
        assert_eq!(wait, MIN_INTERVAL);
        let state = rig.state();
        assert_eq!(state.count, 0);
        assert_eq!(state.withdrawn, vec![Q1.to_string()]);
        assert_eq!(rig.delivery.sent().len(), 1, "not notified again");
        assert!(!rig.journal_text().contains(Q1));
        // The next listing is the site's answer after the settle.
        rig.tick().await;
        assert_eq!(rig.state().count, 0);
        assert_eq!(rig.delivery.sent().len(), 1);
    }
}

#[tokio::test]
async fn a_listing_under_way_when_the_sign_in_is_refused_keeps_sign_in_again() {
    let mut rig = Rig::new(Flavor::Cloud);
    let s = &rig.site;
    s.hold(
        WS_A,
        ALICE,
        s.question(Q1, "blocking", "2026-12-01T00:00:00Z", "builder"),
    );
    rig.tick().await;
    let release = rig.site.hold_next_listing();
    rig.now += MIN_INTERVAL + Duration::from_millis(1);
    let now = rig.now;
    let (_, answered) = tokio::join!(rig.inbox.tick(&rig.delivery, now, true), async {
        // The listing has taken its answer; the action is refused.
        rig.site.fail(CloudError::Rejected);
        let answered = rig.inbox.answer(Q1, Some("yes"), &[]).await;
        release.send(()).unwrap();
        answered
    });
    assert_eq!(answered.unwrap_err().data.kind, ErrorKind::Unauthorized);
    let state = rig.state();
    assert_eq!((state.status.as_str(), state.count), ("sign_in_again", 0));
    assert_eq!(rig.delivery.sent().len(), 1);
}

#[tokio::test]
async fn a_listing_or_failure_for_another_principal_is_not_taken() {
    let mut rig = Rig::new(Flavor::Cloud);
    let s = &rig.site;
    s.hold(
        WS_A,
        ALICE,
        s.question(Q1, "blocking", "2026-12-01T00:00:00Z", "builder"),
    );
    // Alice's blocking item is listed but not yet notified, so a stray
    // alert would notify it.
    rig.delivery.set_failing(true);
    rig.tick().await;
    rig.delivery.set_failing(false);
    assert!(rig.delivery.sent().is_empty());
    let alice = rig.inbox.current().unwrap().1;
    let bob = Principal {
        user_id: Some(BOB.into()),
        ..alice.clone()
    };
    let epoch = rig.inbox.state().epoch;
    let before = rig.state();
    // Neither a listing nor a failure of Bob's touches Alice's inbox.
    let listing = client::Listing {
        items: Vec::new(),
        truncated: false,
    };
    assert!(!rig.inbox.listed(&bob, epoch, listing, rig.now));
    assert_eq!(
        rig.inbox
            .failed(&bob, epoch, &CloudError::Rejected, rig.now),
        MIN_INTERVAL
    );
    rig.inbox.alert(&bob, &rig.delivery, rig.now);
    assert!(rig.delivery.sent().is_empty());
    assert_eq!(rig.state(), before);
    assert_eq!(rig.inbox.state().principal.as_ref(), Some(&alice));

    // Bob signs in, and no call has seen it yet: Alice's listing, failure
    // and alert are checked against the live sign-in, not the cached one.
    rig.site.sign_in(Some(account(WS_A, BOB)));
    let listing = client::Listing {
        items: Vec::new(),
        truncated: false,
    };
    assert!(!rig.inbox.listed(&alice, epoch, listing, rig.now));
    assert_eq!(
        rig.inbox
            .failed(&alice, epoch, &CloudError::Unreachable, rig.now),
        MIN_INTERVAL
    );
    rig.inbox.alert(&alice, &rig.delivery, rig.now);
    assert!(rig.delivery.sent().is_empty());
}

/// A sign-in whose person is unknown is never taken for the one before:
/// signing in again with no known identity clears the items.
#[tokio::test]
async fn a_new_sign_in_of_an_unknown_person_does_not_inherit_the_items() {
    let mut rig = Rig::new(Flavor::Control);
    let mut unknown = account(WS_A, ALICE);
    unknown.user_id = None;
    rig.site.sign_in(Some(unknown));
    let s = &rig.site;
    // The fake site lists an unknown caller's items as person "".
    s.hold(
        WS_A,
        "",
        s.question(Q1, "blocking", "2026-12-01T00:00:00Z", "builder"),
    );
    rig.tick().await;
    assert_eq!(rig.ids(), vec![Q1.to_string()]);
    rig.site.sign_in_again();
    let state = rig.state();
    assert_eq!((state.status.as_str(), state.count), ("loading", 0));
    assert_eq!(state.withdrawn, vec![Q1.to_string()]);
}

#[tokio::test]
async fn signing_in_again_as_the_same_person_keeps_the_items_and_their_notifications() {
    let mut rig = Rig::new(Flavor::Control);
    let s = &rig.site;
    s.hold(
        WS_A,
        ALICE,
        s.question(Q1, "blocking", "2026-12-01T00:00:00Z", "builder"),
    );
    rig.tick().await;
    assert_eq!(rig.delivery.sent().len(), 1);
    rig.site.sign_in_again();
    let state = rig.state();
    assert_eq!(state.count, 1);
    assert!(state.items[0].alerted);
    assert!(state.withdrawn.is_empty());
    rig.tick().await;
    let state = rig.state();
    assert_eq!((state.status.as_str(), state.count), ("ready", 1));
    assert!(state.items[0].alerted && state.withdrawn.is_empty());
    assert_eq!(rig.delivery.sent().len(), 1, "not notified again");

    // Another workspace is another scope: cleared and withdrawn.
    rig.site.sign_in(Some(account(WS_B, ALICE)));
    let state = rig.state();
    assert_eq!(state.count, 0);
    assert_eq!(state.withdrawn, vec![Q1.to_string()]);
}
