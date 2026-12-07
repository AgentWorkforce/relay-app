//! `Account`'s owner-input verdict against an in-process fake Cloud speaking
//! Cloud's contract (cloud #6965 @50333f061). All verdicts here are
//! synthetic: they prove the adapter's local checks, its classification of
//! every answer into the core's typed `OwnerInputVerdict`, and that the core
//! trait receives that verdict unchanged, not Cloud's own owner-root check.
use super::{classify, verdict as account_verdict, MAX_LIFETIME_MS};
use crate::account::Account;
use crate::history::uploader::{ProcessRunner, Uploader};
use agent_relay_node::relay::cloud_session::{
    CloudAccess, CloudError, Identity, OwnerInputAttestation, OwnerInputBinding, OwnerInputVerdict,
};
use agent_relay_node::relay::daemon::{Config, Core, Plugins};
use agent_relay_node::relay::delivery::DeliveryTiming;
use agent_relay_node::relay::paths::CorePaths;
use agent_relay_node::relay::push::PushTiming;
use agent_relay_node::relay::store::{CloudSession, CloudWorkspace};
use agent_relay_node::relay::workspace::Secret;
use serde_json::{json, Value};
use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;

const WORKSPACE: &str = "0f8fad5b-d9cb-469f-a165-70867728950e";
const OWNER: &str = "user_owner";
const FRESH: &str = "2099-01-01T00:00:00Z";
const ATTEST_PATH: &str =
    "/cloud/api/v1/workspaces/0f8fad5b-d9cb-469f-a165-70867728950e/messaging/owner-input/attest";

fn binding() -> OwnerInputBinding {
    OwnerInputBinding {
        workspace_id: WORKSPACE.into(),
        owner_user_id: OWNER.into(),
        sender_agent_id: "agent_owner_bot".into(),
        recipient_agent_id: "agent_recipient".into(),
        session_id: "session_exact".into(),
        message_id: "msg_stored_1".into(),
    }
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn iso(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .unwrap()
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

fn echoed(b: &OwnerInputBinding) -> Value {
    json!({
        "workspace_id": b.workspace_id,
        "owner_user_id": b.owner_user_id,
        "sender_agent_id": b.sender_agent_id,
        "recipient_agent_id": b.recipient_agent_id,
        "session_id": b.session_id,
        "message_id": b.message_id,
    })
}

/// A positive verdict for `b`, expiring `in_ms` from now.
fn verdict(b: &OwnerInputBinding, in_ms: i64) -> String {
    json!({"verdict": "owner_bot", "binding": echoed(b), "expires_at": iso(now_ms() + in_ms)})
        .to_string()
}

#[derive(Clone)]
enum Reply {
    Answer(u16, String),
    /// Run the hook once the request has arrived, then answer: something
    /// that happens here while Cloud is answering.
    AnswerAfter(u16, String, Arc<dyn Fn() + Send + Sync>),
    /// Close the connection without answering.
    HangUp,
}

#[derive(Clone, Debug)]
struct Seen {
    path: String,
    authorization: String,
    body: String,
}

/// Answers the session refresh with a renewed pair, the attest route with
/// the next scripted reply (404 when none is left), and anything else with
/// 404; records every request.
struct FakeCloud {
    site: String,
    replies: Arc<Mutex<VecDeque<Reply>>>,
    seen: Arc<Mutex<Vec<Seen>>>,
    refreshes: Arc<AtomicUsize>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for FakeCloud {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl FakeCloud {
    async fn start() -> FakeCloud {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let site = format!("http://{}", listener.local_addr().unwrap());
        let replies = Arc::new(Mutex::new(VecDeque::new()));
        let seen = Arc::new(Mutex::new(Vec::new()));
        let refreshes = Arc::new(AtomicUsize::new(0));
        let (r, s, c) = (replies.clone(), seen.clone(), refreshes.clone());
        let task = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let (r, s, c) = (r.clone(), s.clone(), c.clone());
                tokio::spawn(async move {
                    let (read, mut write) = stream.into_split();
                    let mut reader = BufReader::new(read);
                    let mut line = String::new();
                    reader.read_line(&mut line).await.unwrap();
                    let path = line.split_whitespace().nth(1).unwrap_or("").to_string();
                    let (mut length, mut authorization) = (0, String::new());
                    loop {
                        let mut header = String::new();
                        reader.read_line(&mut header).await.unwrap();
                        if header.trim().is_empty() {
                            break;
                        }
                        if let Some((name, value)) = header.trim().split_once(':') {
                            if name.eq_ignore_ascii_case("content-length") {
                                length = value.trim().parse().unwrap();
                            } else if name.eq_ignore_ascii_case("authorization") {
                                authorization = value.trim().to_string();
                            }
                        }
                    }
                    let mut body = vec![0; length];
                    reader.read_exact(&mut body).await.unwrap();
                    s.lock().unwrap().push(Seen {
                        path: path.clone(),
                        authorization,
                        body: String::from_utf8_lossy(&body).into_owned(),
                    });
                    let reply = if path.ends_with("/auth/token/refresh") {
                        c.fetch_add(1, Ordering::SeqCst);
                        Reply::Answer(
                            200,
                            json!({"accessToken": "renewed-access",
                                "refreshToken": "renewed-refresh",
                                "accessTokenExpiresAt": FRESH})
                            .to_string(),
                        )
                    } else if path == ATTEST_PATH {
                        r.lock()
                            .unwrap()
                            .pop_front()
                            .unwrap_or(Reply::Answer(404, "{}".into()))
                    } else {
                        Reply::Answer(404, "{}".into())
                    };
                    let reply = match reply {
                        Reply::AnswerAfter(status, body, hook) => {
                            hook();
                            Reply::Answer(status, body)
                        }
                        other => other,
                    };
                    if let Reply::Answer(status, body) = reply {
                        let response = format!(
                            "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                            body.len()
                        );
                        let _ = write.write_all(response.as_bytes()).await;
                    }
                });
            }
        });
        FakeCloud {
            site,
            replies,
            seen,
            refreshes,
            task,
        }
    }

    fn script(&self, replies: impl IntoIterator<Item = Reply>) {
        self.replies.lock().unwrap().extend(replies);
    }

    fn attests(&self) -> Vec<Seen> {
        self.seen
            .lock()
            .unwrap()
            .iter()
            .filter(|seen| seen.path == ATTEST_PATH)
            .cloned()
            .collect()
    }

    /// Every path other than the session refresh and the attest route.
    fn other_paths(&self) -> Vec<String> {
        self.seen
            .lock()
            .unwrap()
            .iter()
            .map(|seen| seen.path.clone())
            .filter(|path| path != ATTEST_PATH && !path.ends_with("/auth/token/refresh"))
            .collect()
    }
}

/// Sets the signed-in person's loaded identity to `user`; `None` is a
/// sign-in whose identity has not loaded yet (before `whoami`).
fn identify(account: &Account, user: Option<&str>) {
    *account.identity.lock().unwrap() = user.map(|user_id| Identity {
        user_id: user_id.into(),
        email: None,
        name: Some("Owner's bot on build-host-7".into()),
        avatar_url: None,
        current_workspace_id: None,
        current_workspace_name: None,
        workspace_count: None,
        current_workspace_avatar_url: None,
        current_workspace_plan: None,
    });
}

/// Signs out of the person: the kept session is gone.
fn sign_out(core: &Core) {
    core.store.update(|s| s.cloud_session = None).unwrap();
}

struct Harness {
    cloud: FakeCloud,
    core: Arc<Core>,
    account: Arc<Account>,
    _temp: tempfile::TempDir,
}

impl Harness {
    /// Signed in as `OWNER` in `WORKSPACE` with a fresh kept session.
    async fn new() -> Harness {
        let cloud = FakeCloud::start().await;
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().to_path_buf();
        let app_data_dir = home.join("app");
        let account = Arc::new(
            Account::new(
                &BTreeMap::new(),
                &app_data_dir,
                Arc::new(Uploader::new(Arc::new(ProcessRunner::new(
                    home.join("unused-probe"),
                )))),
            )
            .with_site(&cloud.site)
            .unwrap(),
        );
        let config = Config {
            paths: CorePaths::for_socket(home.join("core.sock")).unwrap(),
            home,
            app_data_dir,
            env: BTreeMap::new(),
            version: "test".into(),
            host_name: "build-host-7.example.test".into(),
            rediscover_every: Duration::from_secs(3600),
            push_timing: PushTiming::default(),
            delivery_timing: DeliveryTiming::default(),
        };
        let plugins = Plugins {
            account: Some(account.clone().into_plugin()),
            cloud: account.clone() as Arc<dyn CloudAccess>,
            ..Plugins::default()
        };
        let (core, _) = Core::with_plugins(config, plugins);
        let site = cloud.site.clone();
        core.store
            .update(|s| {
                s.cloud = Some(CloudWorkspace {
                    key: Secret::new(""),
                    base_url: site.clone(),
                    workspace_id: Some("rw_test".into()),
                    account_workspace_id: Some(WORKSPACE.into()),
                    name: None,
                    relayfile_workspace_id: None,
                    gate_url: None,
                });
                s.cloud_session = Some(CloudSession {
                    access_token: Secret::new("kept-access"),
                    refresh_token: Some(Secret::new("kept-refresh")),
                    site_url: site.clone(),
                    access_token_expires_at: Some(FRESH.into()),
                    refresh_token_expires_at: None,
                });
            })
            .unwrap();
        let harness = Harness {
            cloud,
            core,
            account,
            _temp: temp,
        };
        harness.sign_in_as(Some(OWNER));
        harness
    }

    fn sign_in_as(&self, user: Option<&str>) {
        identify(&self.account, user);
    }

    /// The core trait's answer, `CloudAccess::attest_owner_input`.
    async fn attest(&self, b: OwnerInputBinding) -> OwnerInputVerdict {
        tokio::time::timeout(Duration::from_secs(10), self.account.attest_owner_input(b))
            .await
            .expect("attest_owner_input must not hang")
    }

    /// The core trait's proof, for an answer that must be `Verified`.
    async fn proof(&self, b: OwnerInputBinding) -> (OwnerInputBinding, i64) {
        match self.attest(b).await {
            OwnerInputVerdict::Verified(proof) => (proof.binding, proof.expires_at_ms),
            other => panic!("expected Verified, got {other:?}"),
        }
    }

    async fn verdict(&self, b: OwnerInputBinding) -> OwnerInputVerdict {
        tokio::time::timeout(Duration::from_secs(10), account_verdict(&*self.account, b))
            .await
            .expect("the owner-input verdict must not hang")
    }

    /// Scripts `replies` once for the adapter's verdict and once more for
    /// the core trait, and checks both are `expected`: the trait hands the
    /// core the typed verdict unchanged.
    async fn check(&self, replies: &[Reply], expected: &OwnerInputVerdict) {
        self.cloud.script(replies.iter().cloned());
        let got = self.verdict(binding()).await;
        assert!(same(&got, expected), "got {got:?}, expected {expected:?}");
        self.cloud.script(replies.iter().cloned());
        let core = self.attest(binding()).await;
        assert!(
            same(&core, expected),
            "core answer {core:?} for {expected:?}"
        );
        assert_ne!(core, OwnerInputVerdict::Unsupported);
    }
}

impl Harness {
    /// Scripts each reply, then expects its verdict, in order.
    async fn script_and_expect(&self, cases: impl IntoIterator<Item = (Reply, OwnerInputVerdict)>) {
        for (reply, expected) in cases {
            self.cloud.script([reply]);
            assert_eq!(self.verdict(binding()).await, expected);
        }
    }
}

/// `a` is `b`, but a `Verified` expiry is relative to the moment its reply
/// was built, so only its binding is compared.
fn same(a: &OwnerInputVerdict, b: &OwnerInputVerdict) -> bool {
    match (a, b) {
        (OwnerInputVerdict::Verified(a), OwnerInputVerdict::Verified(b)) => a.binding == b.binding,
        _ => a == b,
    }
}

fn owner_bot() -> OwnerInputVerdict {
    OwnerInputVerdict::Verified(OwnerInputAttestation {
        binding: binding(),
        expires_at_ms: 0,
    })
}

fn ok(body: Value) -> Reply {
    Reply::Answer(200, body.to_string())
}

// One test per row of Cloud's contract table, plus every way a positive
// answer can be unusable.

#[tokio::test]
async fn row_owner_bot_for_the_exact_binding_is_verified() {
    let h = Harness::new().await;
    h.check(
        &[Reply::Answer(200, verdict(&binding(), 30_000))],
        &owner_bot(),
    )
    .await;
}

#[tokio::test]
async fn row_owner_bot_naming_another_value_in_any_binding_field_is_unavailable() {
    let h = Harness::new().await;
    let fields: [fn(&mut OwnerInputBinding); 6] = [
        |b| b.workspace_id = "ws-other".into(),
        |b| b.owner_user_id = "user_other".into(),
        |b| b.sender_agent_id = "agent_other".into(),
        |b| b.recipient_agent_id = "agent_other_recipient".into(),
        |b| b.session_id = "session_other".into(),
        |b| b.message_id = "msg_other".into(),
    ];
    for change in fields {
        let mut other = binding();
        change(&mut other);
        h.check(
            &[Reply::Answer(200, verdict(&other, 30_000))],
            &OwnerInputVerdict::Unavailable,
        )
        .await;
    }
}

#[tokio::test]
async fn row_owner_bot_with_the_request_field_name_for_the_session_is_unavailable() {
    // The answer names the session `session_id`; the request's
    // `recipient_session_id` in its place is an unreadable binding.
    let h = Harness::new().await;
    let mut wrong = echoed(&binding());
    let session = wrong.as_object_mut().unwrap().remove("session_id").unwrap();
    wrong["recipient_session_id"] = session;
    h.check(
        &[ok(json!({"verdict": "owner_bot", "binding": wrong,
            "expires_at": iso(now_ms() + 30_000)}))],
        &OwnerInputVerdict::Unavailable,
    )
    .await;
}

#[tokio::test]
async fn row_owner_bot_already_expired_is_unavailable() {
    let h = Harness::new().await;
    for in_ms in [-1_000, 0] {
        h.check(
            &[Reply::Answer(200, verdict(&binding(), in_ms))],
            &OwnerInputVerdict::Unavailable,
        )
        .await;
    }
}

#[tokio::test]
async fn row_owner_bot_expiring_more_than_60_s_away_is_unavailable() {
    let h = Harness::new().await;
    for in_ms in [MAX_LIFETIME_MS + 5_000, 24 * 3600 * 1000] {
        h.check(
            &[Reply::Answer(200, verdict(&binding(), in_ms))],
            &OwnerInputVerdict::Unavailable,
        )
        .await;
    }
}

#[tokio::test]
async fn row_owner_bot_without_expires_at_is_unavailable() {
    let h = Harness::new().await;
    h.check(
        &[ok(
            json!({"verdict": "owner_bot", "binding": echoed(&binding())}),
        )],
        &OwnerInputVerdict::Unavailable,
    )
    .await;
}

#[tokio::test]
async fn row_not_owner_bot_is_an_ordinary_peer() {
    let h = Harness::new().await;
    h.check(
        &[ok(json!({"verdict": "not_owner_bot"}))],
        &OwnerInputVerdict::NotOwner,
    )
    .await;
}

#[tokio::test]
async fn row_refused_is_refused() {
    let h = Harness::new().await;
    h.check(
        &[ok(json!({"verdict": "refused"}))],
        &OwnerInputVerdict::Refused,
    )
    .await;
}

#[tokio::test]
async fn row_401_after_the_one_renewal_is_refused() {
    let h = Harness::new().await;
    let unauthorized = || {
        Reply::Answer(
            401,
            json!({"code": "unauthorized", "error": "Unauthorized"}).to_string(),
        )
    };
    h.check(
        &[unauthorized(), unauthorized()],
        &OwnerInputVerdict::Refused,
    )
    .await;
}

#[tokio::test]
async fn row_403_is_refused() {
    let h = Harness::new().await;
    // Both bodies the route sends with 403.
    h.check(
        &[Reply::Answer(
            403,
            json!({"verdict": "refused"}).to_string(),
        )],
        &OwnerInputVerdict::Refused,
    )
    .await;
    h.check(
        &[Reply::Answer(
            403,
            json!({"code": "forbidden", "error": "Forbidden"}).to_string(),
        )],
        &OwnerInputVerdict::Refused,
    )
    .await;
}

#[tokio::test]
async fn row_400_request_validation_is_unavailable() {
    let h = Harness::new().await;
    h.check(
        &[Reply::Answer(
            400,
            json!({"code": "invalid_request", "error": "Invalid request"}).to_string(),
        )],
        &OwnerInputVerdict::Unavailable,
    )
    .await;
}

#[tokio::test]
async fn row_503_owner_input_unavailable_is_unavailable_never_a_peer() {
    let h = Harness::new().await;
    h.check(
        &[Reply::Answer(
            503,
            json!({"code": "owner_input_unavailable",
                "error": "Owner input verification is unavailable"})
            .to_string(),
        )],
        &OwnerInputVerdict::Unavailable,
    )
    .await;
}

#[tokio::test]
async fn row_an_unknown_verdict_or_no_verdict_is_unavailable() {
    let h = Harness::new().await;
    for unknown in ["peer", "none", "OWNER_BOT", "revoked", ""] {
        h.check(
            &[ok(
                json!({"verdict": unknown, "binding": echoed(&binding()),
                "expires_at": iso(now_ms() + 30_000)}),
            )],
            &OwnerInputVerdict::Unavailable,
        )
        .await;
    }
    h.check(&[ok(json!({}))], &OwnerInputVerdict::Unavailable)
        .await;
}

#[tokio::test]
async fn row_malformed_json_is_unavailable() {
    let h = Harness::new().await;
    h.check(
        &[Reply::Answer(200, "not json".into())],
        &OwnerInputVerdict::Unavailable,
    )
    .await;
    h.check(
        &[Reply::Answer(200, "{\"verdict\": \"not_owner_bot\"".into())],
        &OwnerInputVerdict::Unavailable,
    )
    .await;
}

#[tokio::test]
async fn row_404_route_absent_on_an_older_cloud_is_unavailable_not_unsupported() {
    // `Unsupported` means an adapter that deliberately classifies nothing;
    // a missing route is only a verdict that could not be established.
    let h = Harness::new().await;
    h.check(
        &[Reply::Answer(
            404,
            json!({"error": "not_found"}).to_string(),
        )],
        &OwnerInputVerdict::Unavailable,
    )
    .await;
}

#[tokio::test]
async fn row_another_5xx_a_rate_limit_or_a_transport_failure_is_unavailable() {
    let h = Harness::new().await;
    for status in [408, 429, 500, 502, 504] {
        h.check(
            &[Reply::Answer(status, "{}".into())],
            &OwnerInputVerdict::Unavailable,
        )
        .await;
    }
    h.check(&[Reply::HangUp], &OwnerInputVerdict::Unavailable)
        .await;
}

#[tokio::test]
async fn row_any_other_non_2xx_status_is_unavailable() {
    let h = Harness::new().await;
    for status in [405, 409, 410, 422, 451] {
        h.check(
            &[Reply::Answer(status, "{}".into())],
            &OwnerInputVerdict::Unavailable,
        )
        .await;
    }
}

#[tokio::test]
async fn row_owner_bot_for_the_exact_binding_with_a_2xx_other_than_200_is_unavailable() {
    let h = Harness::new().await;
    for status in [201, 202, 203, 206] {
        h.check(
            &[Reply::Answer(status, verdict(&binding(), 30_000))],
            &OwnerInputVerdict::Unavailable,
        )
        .await;
    }
    h.check(
        &[Reply::Answer(204, String::new())],
        &OwnerInputVerdict::Unavailable,
    )
    .await;
}

#[tokio::test]
async fn a_verified_owner_bot_message_is_attested_for_exactly_its_binding() {
    let h = Harness::new().await;
    h.cloud
        .script([Reply::Answer(200, verdict(&binding(), 30_000))]);
    let before = now_ms();
    let (proved, expires) = h.proof(binding()).await;
    assert_eq!(proved, binding());
    assert!(expires > before && expires <= now_ms() + MAX_LIFETIME_MS);
    let attests = h.cloud.attests();
    assert_eq!(attests.len(), 1);
    assert_eq!(attests[0].authorization, "Bearer kept-access");
    // Only immutable ids go out: no name, hostname or label.
    let sent: Value = serde_json::from_str(&attests[0].body).unwrap();
    assert_eq!(
        sent,
        json!({
            "owner_user_id": OWNER,
            "sender_agent_id": "agent_owner_bot",
            "recipient_agent_id": "agent_recipient",
            "recipient_session_id": "session_exact",
            "message_id": "msg_stored_1",
        })
    );
    assert!(!attests[0].body.contains("build-host") && !attests[0].body.contains("Owner's bot"));
}

#[tokio::test]
async fn a_foreign_or_forged_sender_is_never_verified() {
    let h = Harness::new().await;
    // Cloud's own answers for a sender that is not this owner's bot, and a
    // positive verdict naming another sender (a forged or foreign proof).
    let forged = OwnerInputBinding {
        sender_agent_id: "agent_someone_else".into(),
        ..binding()
    };
    h.script_and_expect([
        (
            ok(json!({"verdict": "refused"})),
            OwnerInputVerdict::Refused,
        ),
        (
            Reply::Answer(403, json!({"verdict": "refused"}).to_string()),
            OwnerInputVerdict::Refused,
        ),
        (
            Reply::Answer(200, verdict(&forged, 30_000)),
            OwnerInputVerdict::Unavailable,
        ),
    ])
    .await;
    assert_eq!(h.cloud.attests().len(), 3);
}

#[tokio::test]
async fn a_binding_for_another_owner_workspace_or_with_a_missing_field_is_never_asked() {
    let h = Harness::new().await;
    let never_asked = [
        (
            OwnerInputBinding {
                owner_user_id: "user_other".into(),
                ..binding()
            },
            OwnerInputVerdict::Refused,
        ),
        (
            OwnerInputBinding {
                workspace_id: "other-workspace".into(),
                ..binding()
            },
            OwnerInputVerdict::Refused,
        ),
        (
            OwnerInputBinding {
                sender_agent_id: "agent_recipient".into(),
                ..binding()
            },
            OwnerInputVerdict::Refused,
        ),
        (
            OwnerInputBinding {
                sender_agent_id: String::new(),
                ..binding()
            },
            OwnerInputVerdict::Refused,
        ),
        (
            OwnerInputBinding {
                session_id: " ".into(),
                ..binding()
            },
            OwnerInputVerdict::Refused,
        ),
        (
            OwnerInputBinding {
                message_id: String::new(),
                ..binding()
            },
            OwnerInputVerdict::Refused,
        ),
    ];
    for (b, expected) in never_asked {
        h.cloud.script([Reply::Answer(200, verdict(&b, 30_000))]);
        assert_eq!(h.verdict(b.clone()).await, expected, "{b:?}");
        assert_eq!(h.attest(b).await, OwnerInputVerdict::Refused);
    }
    // Signed in, but the identity has not loaded yet (just after a
    // restart, before `whoami`): no verdict yet, and nothing is asked.
    h.sign_in_as(None);
    assert_eq!(h.verdict(binding()).await, OwnerInputVerdict::Unavailable);
    assert_eq!(h.attest(binding()).await, OwnerInputVerdict::Unavailable);
    // A binding this adapter will not send stays refused meanwhile.
    let own_recipient = OwnerInputBinding {
        sender_agent_id: "agent_recipient".into(),
        ..binding()
    };
    assert_eq!(h.verdict(own_recipient).await, OwnerInputVerdict::Refused);
    // Signed out of the person (no kept session): refused, nothing asked.
    h.sign_in_as(Some(OWNER));
    sign_out(&h.core);
    assert_eq!(h.verdict(binding()).await, OwnerInputVerdict::Refused);
    assert_eq!(h.attest(binding()).await, OwnerInputVerdict::Refused);
    assert!(h.cloud.attests().is_empty());
}

/// The account changes between sending and Cloud's answer: an
/// `owner_bot` answer for the person who was signed in proves nothing for
/// whoever is signed in now.
#[tokio::test]
async fn an_account_change_while_cloud_answers_is_never_verified() {
    let h = Harness::new().await;
    let account = h.account.clone();
    let switch: Arc<dyn Fn() + Send + Sync> =
        Arc::new(move || identify(&account, Some("user_other")));
    let account = h.account.clone();
    let unloaded: Arc<dyn Fn() + Send + Sync> = Arc::new(move || identify(&account, None));
    let core = h.core.clone();
    let signed_out: Arc<dyn Fn() + Send + Sync> = Arc::new(move || sign_out(&core));
    for (hook, expected) in [
        (switch, OwnerInputVerdict::Refused),
        (unloaded, OwnerInputVerdict::Unavailable),
        (signed_out, OwnerInputVerdict::Refused),
    ] {
        h.sign_in_as(Some(OWNER));
        h.core
            .store
            .update(|s| {
                s.cloud_session = Some(CloudSession {
                    access_token: Secret::new("kept-access"),
                    refresh_token: Some(Secret::new("kept-refresh")),
                    site_url: h.cloud.site.clone(),
                    access_token_expires_at: Some(FRESH.into()),
                    refresh_token_expires_at: None,
                });
            })
            .unwrap();
        let asked = h.cloud.attests().len();
        h.cloud
            .script([Reply::AnswerAfter(200, verdict(&binding(), 30_000), hook)]);
        assert_eq!(h.verdict(binding()).await, expected);
        assert_eq!(h.cloud.attests().len(), asked + 1, "Cloud was asked");
    }
}

#[tokio::test]
async fn a_revocation_applies_to_the_next_call_nothing_is_cached() {
    let h = Harness::new().await;
    h.cloud.script([
        Reply::Answer(200, verdict(&binding(), 30_000)),
        ok(json!({"verdict": "refused"})),
        Reply::Answer(403, json!({"verdict": "refused"}).to_string()),
    ]);
    assert!(matches!(
        h.attest(binding()).await,
        OwnerInputVerdict::Verified(_)
    ));
    assert_eq!(h.verdict(binding()).await, OwnerInputVerdict::Refused);
    assert_eq!(h.verdict(binding()).await, OwnerInputVerdict::Refused);
    assert_eq!(h.cloud.attests().len(), 3);
}

#[tokio::test]
async fn a_refused_session_is_renewed_once_and_a_second_refusal_is_refused() {
    let h = Harness::new().await;
    h.cloud.script([
        Reply::Answer(401, "{}".into()),
        Reply::Answer(200, verdict(&binding(), 30_000)),
    ]);
    assert!(matches!(
        h.attest(binding()).await,
        OwnerInputVerdict::Verified(_)
    ));
    assert_eq!(h.cloud.refreshes.load(Ordering::SeqCst), 1);
    let attests = h.cloud.attests();
    assert_eq!(attests[1].authorization, "Bearer renewed-access");
    h.cloud.script([
        Reply::Answer(401, "{}".into()),
        Reply::Answer(401, "{}".into()),
    ]);
    assert_eq!(h.verdict(binding()).await, OwnerInputVerdict::Refused);
}

#[tokio::test]
async fn a_retry_for_the_same_message_asks_again_with_the_same_binding_and_sends_nothing() {
    let h = Harness::new().await;
    h.cloud.script([
        Reply::Answer(200, verdict(&binding(), 30_000)),
        Reply::Answer(503, "{}".into()),
        Reply::Answer(200, verdict(&binding(), 30_000)),
    ]);
    let first = h.proof(binding()).await;
    assert_eq!(h.verdict(binding()).await, OwnerInputVerdict::Unavailable);
    let again = h.proof(binding()).await;
    assert_eq!(first.0, again.0);
    let attests = h.cloud.attests();
    assert_eq!(attests.len(), 3);
    assert!(attests.iter().all(|seen| seen.body == attests[0].body));
    // The adapter only asks for a verdict: no message, inbox or send route.
    assert_eq!(h.cloud.other_paths(), Vec::<String>::new());
}

#[test]
fn classify_maps_every_outcome_onto_the_core_verdicts() {
    let now = 1_800_000_000_000;
    let answer = |verdict: &str, b: &OwnerInputBinding, expires: i64| json!({"verdict": verdict, "binding": echoed(b), "expires_at": iso(expires)});
    let c = |outcome: Result<&Value, &CloudError>| {
        classify(&binding(), outcome.map(|answer| (200, answer)), now)
    };
    assert_eq!(
        c(Ok(&answer("owner_bot", &binding(), now + 30_000))),
        OwnerInputVerdict::Verified(OwnerInputAttestation {
            binding: binding(),
            expires_at_ms: now + 30_000,
        })
    );
    assert!(matches!(
        c(Ok(&answer("owner_bot", &binding(), now + MAX_LIFETIME_MS))),
        OwnerInputVerdict::Verified(_)
    ));
    for unusable in [
        answer("owner_bot", &binding(), now + MAX_LIFETIME_MS + 1),
        answer("owner_bot", &binding(), now),
        answer("owner", &binding(), now + 1_000),
        // A sender name in place of its id never matches.
        answer(
            "owner_bot",
            &OwnerInputBinding {
                sender_agent_id: "khaliq-bot".into(),
                ..binding()
            },
            now + 1_000,
        ),
        json!({"verdict": "owner_bot", "binding": echoed(&binding()), "expires_at": "soon"}),
        json!({"verdict": "owner_bot"}),
        json!({"verdict": 1}),
        json!(null),
        json!("not_owner_bot"),
    ] {
        assert_eq!(
            c(Ok(&unusable)),
            OwnerInputVerdict::Unavailable,
            "{unusable}"
        );
    }
    // Only a 200 is Cloud's answer: the exact proof under any other 2xx
    // is no verdict.
    let exact = answer("owner_bot", &binding(), now + 30_000);
    for status in [201, 202, 203, 204, 206, 299] {
        assert_eq!(
            classify(&binding(), Ok((status, &exact)), now),
            OwnerInputVerdict::Unavailable,
            "{status}"
        );
    }
    assert_eq!(
        c(Ok(&json!({"verdict": "not_owner_bot"}))),
        OwnerInputVerdict::NotOwner
    );
    assert_eq!(
        c(Ok(&json!({"verdict": "refused"}))),
        OwnerInputVerdict::Refused
    );
    let status = |status: u16| CloudError::Status {
        status,
        message: None,
    };
    for refused in [
        CloudError::Rejected,
        CloudError::SignedOut,
        CloudError::GateOnly {
            relaygate_url: None,
        },
        status(401),
        status(403),
    ] {
        assert_eq!(c(Err(&refused)), OwnerInputVerdict::Refused, "{refused:?}");
    }
    for unavailable in [
        status(400),
        status(404),
        status(410),
        status(422),
        status(503),
        status(500),
        status(599),
        status(408),
        status(429),
        CloudError::Unreachable,
    ] {
        assert_eq!(
            c(Err(&unavailable)),
            OwnerInputVerdict::Unavailable,
            "{unavailable:?}"
        );
    }
}

/// Every verdict the adapter produces reaches the core trait unchanged, one
/// scripted answer each. `Unsupported` has no Cloud answer: this adapter
/// never produces it (only an adapter that deliberately classifies nothing
/// does), and it is the core's own type, so it would pass through as is.
#[tokio::test]
async fn each_verdict_reaches_the_core_unchanged() {
    let h = Harness::new().await;
    let cases = [
        (Reply::Answer(200, verdict(&binding(), 30_000)), owner_bot()),
        (
            ok(json!({"verdict": "not_owner_bot"})),
            OwnerInputVerdict::NotOwner,
        ),
        (
            ok(json!({"verdict": "refused"})),
            OwnerInputVerdict::Refused,
        ),
        (
            Reply::Answer(503, "{}".into()),
            OwnerInputVerdict::Unavailable,
        ),
    ];
    for (reply, expected) in cases {
        h.check(&[reply], &expected).await;
    }
    // A sweep of every answer shape the rows above use: none is ever
    // `Unsupported` at the core.
    for reply in [
        Reply::Answer(404, "{}".into()),
        Reply::Answer(400, "{}".into()),
        Reply::Answer(200, "not json".into()),
        ok(json!({"verdict": "unknown"})),
        Reply::HangUp,
    ] {
        h.cloud.script([reply]);
        assert_eq!(h.attest(binding()).await, OwnerInputVerdict::Unavailable);
    }
}
