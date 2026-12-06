//! `Account::attest_owner_input` against an in-process fake Cloud. All
//! verdicts here are synthetic: they prove the adapter's local checks and
//! its mapping of every non-verified outcome to `None`, not Cloud's own
//! owner-bot subscription check (CONTRACT PENDING, see `owner_input.rs`).
use super::{verify, MAX_LIFETIME_MS};
use crate::account::Account;
use crate::history::uploader::{ProcessRunner, Uploader};
use agent_relay_node::relay::cloud_session::{CloudAccess, Identity, OwnerInputBinding};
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
        "recipient_session_id": b.session_id,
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

struct Harness {
    cloud: FakeCloud,
    _core: Arc<Core>,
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
            host_name: "ip-10-0-0-1.ec2.internal".into(),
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
            _core: core,
            account,
            _temp: temp,
        };
        harness.sign_in_as(Some(OWNER));
        harness
    }

    fn sign_in_as(&self, user: Option<&str>) {
        *self.account.identity.lock().unwrap() = user.map(|user_id| Identity {
            user_id: user_id.into(),
            email: None,
            name: Some("Khaliq's bot on ip-10-0-0-1".into()),
            avatar_url: None,
            current_workspace_id: None,
            current_workspace_name: None,
            workspace_count: None,
            current_workspace_avatar_url: None,
            current_workspace_plan: None,
        });
    }

    async fn attest(&self, b: OwnerInputBinding) -> Option<(OwnerInputBinding, i64)> {
        tokio::time::timeout(Duration::from_secs(10), self.account.attest_owner_input(b))
            .await
            .expect("attest_owner_input must not hang")
            .map(|proof| (proof.binding, proof.expires_at_ms))
    }
}

#[tokio::test]
async fn a_verified_owner_bot_message_is_attested_for_exactly_its_binding() {
    let h = Harness::new().await;
    h.cloud
        .script([Reply::Answer(200, verdict(&binding(), 30_000))]);
    let before = now_ms();
    let (proved, expires) = h.attest(binding()).await.expect("verified");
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
    assert!(!attests[0].body.contains("ec2") && !attests[0].body.contains("Khaliq"));
}

#[tokio::test]
async fn a_foreign_or_forged_sender_is_refused() {
    let h = Harness::new().await;
    // Cloud's own refusals of a sender that is not this owner's bot.
    h.cloud.script([
        Reply::Answer(
            200,
            json!({"verdict": "none", "binding": echoed(&binding()),
            "expires_at": iso(now_ms() + 30_000)})
            .to_string(),
        ),
        Reply::Answer(403, json!({"error": "forbidden"}).to_string()),
        Reply::Answer(200, json!({"verdict": "peer"}).to_string()),
        // A verdict naming another sender: a forged/foreign proof.
        Reply::Answer(
            200,
            verdict(
                &OwnerInputBinding {
                    sender_agent_id: "agent_someone_else".into(),
                    ..binding()
                },
                30_000,
            ),
        ),
    ]);
    for _ in 0..4 {
        assert_eq!(h.attest(binding()).await, None);
    }
    assert_eq!(h.cloud.attests().len(), 4);
}

#[tokio::test]
async fn a_binding_for_another_owner_workspace_or_with_a_missing_field_is_never_asked() {
    let h = Harness::new().await;
    let foreign = [
        OwnerInputBinding {
            owner_user_id: "user_other".into(),
            ..binding()
        },
        OwnerInputBinding {
            workspace_id: "other-workspace".into(),
            ..binding()
        },
        OwnerInputBinding {
            sender_agent_id: String::new(),
            ..binding()
        },
        OwnerInputBinding {
            session_id: " ".into(),
            ..binding()
        },
        OwnerInputBinding {
            message_id: String::new(),
            ..binding()
        },
        OwnerInputBinding {
            sender_agent_id: "agent_recipient".into(),
            ..binding()
        },
    ];
    for b in foreign {
        h.cloud.script([Reply::Answer(200, verdict(&b, 30_000))]);
        assert_eq!(h.attest(b).await, None);
    }
    // Signed out of the person (no user id): nothing is asked either.
    h.sign_in_as(None);
    assert_eq!(h.attest(binding()).await, None);
    assert!(h.cloud.attests().is_empty());
}

#[tokio::test]
async fn a_verdict_that_differs_in_any_one_binding_field_is_refused() {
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
        h.cloud
            .script([Reply::Answer(200, verdict(&other, 30_000))]);
        assert_eq!(h.attest(binding()).await, None, "{other:?}");
    }
    assert_eq!(h.cloud.attests().len(), 6);
}

#[tokio::test]
async fn an_expired_or_over_long_proof_is_refused() {
    let h = Harness::new().await;
    for in_ms in [-1_000, 0, MAX_LIFETIME_MS + 5_000, 24 * 3600 * 1000] {
        h.cloud
            .script([Reply::Answer(200, verdict(&binding(), in_ms))]);
        assert_eq!(h.attest(binding()).await, None, "{in_ms}");
    }
}

#[tokio::test]
async fn a_revocation_applies_to_the_next_call_nothing_is_cached() {
    let h = Harness::new().await;
    h.cloud.script([
        Reply::Answer(200, verdict(&binding(), 30_000)),
        Reply::Answer(
            200,
            json!({"verdict": "revoked", "binding": echoed(&binding()),
            "expires_at": iso(now_ms() + 30_000)})
            .to_string(),
        ),
        Reply::Answer(410, json!({"error": "revoked"}).to_string()),
    ]);
    assert!(h.attest(binding()).await.is_some());
    assert_eq!(h.attest(binding()).await, None);
    assert_eq!(h.attest(binding()).await, None);
    assert_eq!(h.cloud.attests().len(), 3);
}

#[tokio::test]
async fn a_missing_route_server_error_network_failure_or_unreadable_answer_is_unavailable() {
    let h = Harness::new().await;
    h.cloud.script([
        Reply::Answer(404, json!({"error": "not_found"}).to_string()),
        Reply::Answer(500, json!({"error": "internal"}).to_string()),
        Reply::Answer(503, "".into()),
        Reply::HangUp,
        Reply::Answer(200, "not json".into()),
        Reply::Answer(200, json!({"verdict": "owner_bot"}).to_string()),
        Reply::Answer(
            200,
            json!({"verdict": "owner_bot", "binding": echoed(&binding()),
            "expires_at": "soon"})
            .to_string(),
        ),
        Reply::Answer(
            200,
            json!({"verdict": "OWNER_BOT", "binding": echoed(&binding()),
            "expires_at": iso(now_ms() + 30_000)})
            .to_string(),
        ),
        Reply::Answer(403, json!({"error": "gate_only"}).to_string()),
    ]);
    for case in 0..9 {
        assert_eq!(h.attest(binding()).await, None, "case {case}");
    }
    // Nothing scripted is left: the default answer is the missing route.
    assert_eq!(h.attest(binding()).await, None);
    assert_eq!(h.cloud.attests().len(), 10);
}

#[tokio::test]
async fn a_refused_session_is_renewed_once_and_a_second_refusal_is_unavailable() {
    let h = Harness::new().await;
    h.cloud.script([
        Reply::Answer(401, "{}".into()),
        Reply::Answer(200, verdict(&binding(), 30_000)),
    ]);
    assert!(h.attest(binding()).await.is_some());
    assert_eq!(h.cloud.refreshes.load(Ordering::SeqCst), 1);
    let attests = h.cloud.attests();
    assert_eq!(attests[1].authorization, "Bearer renewed-access");
    h.cloud.script([
        Reply::Answer(401, "{}".into()),
        Reply::Answer(401, "{}".into()),
    ]);
    assert_eq!(h.attest(binding()).await, None);
}

#[tokio::test]
async fn a_retry_for_the_same_message_asks_again_with_the_same_binding_and_sends_nothing() {
    let h = Harness::new().await;
    h.cloud.script([
        Reply::Answer(200, verdict(&binding(), 30_000)),
        Reply::Answer(503, "{}".into()),
        Reply::Answer(200, verdict(&binding(), 30_000)),
    ]);
    let first = h.attest(binding()).await.expect("verified");
    assert_eq!(h.attest(binding()).await, None);
    let again = h.attest(binding()).await.expect("verified again");
    assert_eq!(first.0, again.0);
    let attests = h.cloud.attests();
    assert_eq!(attests.len(), 3);
    assert!(attests.iter().all(|seen| seen.body == attests[0].body));
    // The adapter only asks for a verdict: no message, inbox or send route.
    assert_eq!(h.cloud.other_paths(), Vec::<String>::new());
}

#[test]
fn verify_takes_only_the_exact_positive_verdict_within_the_window() {
    let now = 1_800_000_000_000;
    let answer = |verdict: &str, b: &OwnerInputBinding, expires: i64| json!({"verdict": verdict, "binding": echoed(b), "expires_at": iso(expires)});
    let ok = verify(
        &binding(),
        &answer("owner_bot", &binding(), now + 30_000),
        now,
    )
    .unwrap();
    assert_eq!((ok.binding, ok.expires_at_ms), (binding(), now + 30_000));
    assert!(verify(
        &binding(),
        &answer("owner_bot", &binding(), now + MAX_LIFETIME_MS),
        now
    )
    .is_some());
    assert!(verify(
        &binding(),
        &answer("owner_bot", &binding(), now + MAX_LIFETIME_MS + 1),
        now
    )
    .is_none());
    assert!(verify(&binding(), &answer("owner_bot", &binding(), now), now).is_none());
    assert!(verify(&binding(), &answer("owner", &binding(), now + 1_000), now).is_none());
    assert!(verify(&binding(), &json!(null), now).is_none());
    // A sender name in place of its id never matches.
    let named = OwnerInputBinding {
        sender_agent_id: "khaliq-bot".into(),
        ..binding()
    };
    assert!(verify(&binding(), &answer("owner_bot", &named, now + 1_000), now).is_none());
}
