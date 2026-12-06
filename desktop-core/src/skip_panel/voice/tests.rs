//! Calls by voice: what Cloud is sent, and which reports are kept, sent
//! again or dropped.

use super::*;
use agent_relay_node::relay::cloud_session::{CloudAccess, CloudAccount};
use agent_relay_node::relay::daemon::{Config, Plugins};
use agent_relay_node::relay::delivery::DeliveryTiming;
use agent_relay_node::relay::paths::CorePaths;
use agent_relay_node::relay::push::PushTiming;
use futures_util::future::BoxFuture;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::time::Duration;

const START: &str = "POST /workspaces/workspace/voice/live-sessions";

fn usage(id: &str) -> String {
    format!("POST /workspaces/workspace/voice/live-sessions/{id}/usage")
}

/// Agent Relay Cloud with answers queued by `METHOD path` (404 once they
/// run out), every call recorded, and the signed-in workspace changeable.
#[derive(Default)]
struct FakeCloud {
    answers: Mutex<HashMap<String, VecDeque<Result<Value, CloudError>>>>,
    calls: Mutex<Vec<(String, Option<Value>)>>,
    workspace: Mutex<Option<String>>,
    site: Mutex<Option<String>>,
}

impl FakeCloud {
    fn answer(&self, call: &str, answer: Result<Value, CloudError>) {
        self.answers
            .lock()
            .unwrap()
            .entry(call.into())
            .or_default()
            .push_back(answer);
    }

    fn bodies(&self, call: &str) -> Vec<Value> {
        self.calls
            .lock()
            .unwrap()
            .iter()
            .filter(|(c, _)| c == call)
            .map(|(_, body)| body.clone().unwrap_or_default())
            .collect()
    }

    fn sign_in_to(&self, workspace: Option<&str>) {
        *self.workspace.lock().unwrap() = workspace.map(str::to_string);
    }
}

impl CloudAccess for FakeCloud {
    fn agent_owner(&self) -> Option<agent_relay_node::relay::cloud_session::AgentOwner> {
        None
    }

    fn account(&self) -> Option<CloudAccount> {
        let workspace = self.workspace.lock().unwrap().clone()?;
        Some(CloudAccount {
            site_url: self
                .site
                .lock()
                .unwrap()
                .clone()
                .unwrap_or_else(|| "https://agentrelay.com".into()),
            workspace_id: workspace,
            user_id: Some("user-1".into()),
        })
    }

    fn request(
        &self,
        method: &'static str,
        path: String,
        body: Option<Value>,
    ) -> BoxFuture<'_, Result<Value, CloudError>> {
        let call = format!("{method} {path}");
        self.calls.lock().unwrap().push((call.clone(), body));
        let answer = self
            .answers
            .lock()
            .unwrap()
            .get_mut(&call)
            .and_then(VecDeque::pop_front)
            .unwrap_or(Err(CloudError::Status {
                status: 404,
                message: None,
            }));
        Box::pin(async move { answer })
    }
}

struct Harness {
    _temp: tempfile::TempDir,
    core: Arc<Core>,
    cloud: Arc<FakeCloud>,
    panel: SkipPanel,
}

impl Harness {
    fn new() -> Harness {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().to_path_buf();
        let config = Config {
            paths: CorePaths::for_socket(home.join("core.sock")).unwrap(),
            home: home.clone(),
            app_data_dir: home.join("app-data"),
            env: BTreeMap::new(),
            version: "0.0.0-test".into(),
            host_name: "Test Desk.local".into(),
            rediscover_every: Duration::from_secs(3600),
            push_timing: PushTiming::default(),
            delivery_timing: DeliveryTiming::default(),
        };
        let cloud = Arc::new(FakeCloud::default());
        cloud.sign_in_to(Some("workspace"));
        let plugins = Plugins {
            cloud: cloud.clone(),
            ..Plugins::default()
        };
        let (core, _signals) = Core::with_plugins(config, plugins);
        let panel = super::super::for_core(&core);
        Harness {
            _temp: temp,
            core,
            cloud,
            panel,
        }
    }

    fn started(&self, id: &str) {
        self.cloud.answer(
            START,
            Ok(json!({"sessionId": id, "sdp": "v=0 answer", "remainingSeconds": 1200})),
        );
    }

    async fn start(&self) -> Result<SkipVoiceCall, RpcError> {
        let params = SkipVoiceStartParams {
            sdp: "v=0 offer".into(),
            history: vec![
                SkipTurn {
                    role: "assistant".into(),
                    content: "Two sessions; fix-ci waits.".into(),
                },
                SkipTurn {
                    role: "user".into(),
                    content: "Which first?".into(),
                },
            ],
        };
        self.panel.voice_start(&self.core, &params).await
    }

    async fn end(&self, id: &str, seconds: f64) -> Result<SkipVoiceUsage, RpcError> {
        let params = SkipVoiceUsageParams {
            session_id: id.into(),
            seconds,
        };
        self.panel.voice_usage(&self.core, &params).await
    }
}

fn status(status: u16) -> Result<Value, CloudError> {
    Err(CloudError::Status {
        status,
        message: None,
    })
}

#[test]
fn only_the_mac_can_call_and_the_reason_says_why() {
    let reason = platform_reason();
    if cfg!(target_os = "macos") {
        assert_eq!(reason, None);
    } else {
        assert!(reason.unwrap().contains("isn't available"));
    }
}

#[test]
fn outcomes_send_again_only_what_can_still_be_taken() {
    assert_eq!(outcome(&Ok(json!({}))), Outcome::Taken);
    for again in [408, 429, 500, 502, 503] {
        assert_eq!(outcome(&status(again)), Outcome::Again, "{again}");
    }
    assert_eq!(outcome(&Err(CloudError::Unreachable)), Outcome::Again);
    assert_eq!(outcome(&Err(CloudError::Rejected)), Outcome::Again);
    for dropped in [400, 403, 404, 422] {
        assert_eq!(outcome(&status(dropped)), Outcome::Dropped, "{dropped}");
    }
}

#[test]
fn a_call_starts_with_the_latest_turns_cut_to_clouds_limits() {
    let mut turns: Vec<SkipTurn> = (0..25)
        .map(|n| SkipTurn {
            role: if n % 2 == 0 { "assistant" } else { "user" }.into(),
            content: format!("turn {n}"),
        })
        .collect();
    turns.push(SkipTurn {
        role: "system".into(),
        content: "ignored".into(),
    });
    turns.push(SkipTurn {
        role: "user".into(),
        content: "x".repeat(HISTORY_CHARS + 50),
    });
    let sent = history(&turns);
    assert_eq!(sent.len(), HISTORY);
    // The first turn is Skip's (the summary): it stays, then the latest.
    assert_eq!(sent[0]["text"], "turn 0");
    assert_eq!(sent[1]["text"], "turn 7");
    assert_eq!(
        sent.last().unwrap()["text"]
            .as_str()
            .unwrap()
            .chars()
            .count(),
        HISTORY_CHARS
    );
    assert!(!sent.iter().any(|item| item["role"] == "system"));
}

#[cfg(target_os = "macos")]
mod on_the_mac {
    use super::*;

    #[tokio::test]
    async fn a_call_is_refused_while_the_panel_is_off() {
        let h = Harness::new();
        h.panel.set_enabled(false).unwrap();
        assert!(!h.panel.voice_state().available);
        let error = h.start().await.unwrap_err();
        assert_eq!(error.data.kind, ErrorKind::Refused);
        assert!(h.cloud.bodies(START).is_empty());
    }

    #[tokio::test]
    async fn a_call_takes_the_offer_to_cloud_as_skip_with_the_page() {
        let h = Harness::new();
        h.panel.set_enabled(true).unwrap();
        assert!(h.panel.voice_state().available);
        h.started("rtc_1");
        let call = h.start().await.unwrap();
        assert_eq!(call.session_id, "rtc_1");
        assert_eq!(call.sdp, "v=0 answer");
        assert_eq!(call.remaining_seconds, Some(1200.0));
        let body = &h.cloud.bodies(START)[0];
        assert_eq!(body["agent"], "skip");
        assert_eq!(body["sdp"], "v=0 offer");
        assert_eq!(
            body["history"][0],
            json!({"role": "assistant", "text": "Two sessions; fix-ci waits."})
        );
        assert_eq!(h.panel.calls().calls()[0].seconds, None);
    }

    #[tokio::test]
    async fn clouds_refusals_reach_the_person_in_its_words() {
        let h = Harness::new();
        h.panel.set_enabled(true).unwrap();
        h.cloud.answer(
            START,
            Err(CloudError::Status {
                status: 429,
                message: Some("Too many voice calls are already running".into()),
            }),
        );
        let error = h.start().await.unwrap_err();
        assert_eq!(error.data.kind, ErrorKind::Busy);
        assert_eq!(error.message, "Too many voice calls are already running");
        assert!(h.panel.calls().calls().is_empty());
        h.cloud.sign_in_to(None);
        assert_eq!(
            h.start().await.unwrap_err().data.kind,
            ErrorKind::NotSignedIn
        );
    }

    #[tokio::test]
    async fn a_lost_answer_sends_the_same_length_again_and_cloud_keeps_one_charge() {
        let h = Harness::new();
        h.panel.set_enabled(true).unwrap();
        h.started("rtc_1");
        h.start().await.unwrap();
        // Cloud took the report, but its answer never came back.
        h.cloud
            .answer(&usage("rtc_1"), Err(CloudError::Unreachable));
        let first = h.end("rtc_1", 42.5).await.unwrap();
        assert!(!first.reported);
        assert_eq!(h.panel.calls().calls()[0].seconds, Some(42.5));
        // The next call sends the same length first; Cloud finalizes once,
        // and may charge more than the app's seconds (the call's age).
        h.cloud
            .answer(&usage("rtc_1"), Ok(json!({"remainingSeconds": 1100})));
        h.started("rtc_2");
        h.start().await.unwrap();
        let sent = h.cloud.bodies(&usage("rtc_1"));
        assert_eq!(
            sent,
            vec![json!({"seconds": 42.5}), json!({"seconds": 42.5})]
        );
        let left: Vec<String> = h
            .panel
            .calls()
            .calls()
            .into_iter()
            .map(|c| c.session_id)
            .collect();
        assert_eq!(left, ["rtc_2"]);
    }

    #[tokio::test]
    async fn a_retry_answer_keeps_the_report_and_a_refusal_drops_it() {
        let h = Harness::new();
        h.panel.set_enabled(true).unwrap();
        h.started("rtc_1");
        h.start().await.unwrap();
        h.cloud.answer(&usage("rtc_1"), status(503));
        assert!(!h.end("rtc_1", 10.0).await.unwrap().reported);
        assert_eq!(h.panel.calls().calls().len(), 1);
        // Reported again later, it is a call Cloud does not know: dropped.
        h.cloud.answer(&usage("rtc_1"), status(404));
        let again = h.end("rtc_1", 9.0).await.unwrap();
        assert!(again.reported);
        assert!(h.panel.calls().calls().is_empty());
        // The larger length was the one sent both times.
        assert_eq!(
            h.cloud.bodies(&usage("rtc_1")),
            vec![json!({"seconds": 10.0}); 2]
        );
    }

    #[tokio::test]
    async fn a_report_waits_for_the_workspace_its_call_started_in() {
        let h = Harness::new();
        h.panel.set_enabled(true).unwrap();
        h.started("rtc_1");
        h.start().await.unwrap();
        h.cloud.sign_in_to(Some("other"));
        let ended = h.end("rtc_1", 30.0).await.unwrap();
        assert!(!ended.reported);
        assert!(h
            .cloud
            .bodies("POST /workspaces/other/voice/live-sessions/rtc_1/usage")
            .is_empty());
        assert!(h.cloud.bodies(&usage("rtc_1")).is_empty());
        // Back in the call's workspace, the next start sends it there.
        h.cloud.sign_in_to(Some("workspace"));
        h.cloud
            .answer(&usage("rtc_1"), Ok(json!({"remainingSeconds": 900})));
        h.started("rtc_2");
        h.start().await.unwrap();
        assert_eq!(
            h.cloud.bodies(&usage("rtc_1")),
            vec![json!({"seconds": 30.0})]
        );
    }

    #[tokio::test]
    async fn a_call_left_open_is_ended_with_its_age_before_the_next_starts() {
        let h = Harness::new();
        h.panel.set_enabled(true).unwrap();
        h.panel
            .calls()
            .started(Call {
                session_id: "rtc_old".into(),
                site_url: "https://agentrelay.com".into(),
                workspace_id: "workspace".into(),
                started_ms: now_ms() - 3 * 60 * 60 * 1000,
                seconds: None,
            })
            .unwrap();
        h.cloud.answer(&usage("rtc_old"), Ok(json!({})));
        h.started("rtc_new");
        h.start().await.unwrap();
        // Three hours old, so it is sent as a whole call's longest.
        assert_eq!(
            h.cloud.bodies(&usage("rtc_old")),
            vec![json!({"seconds": LONGEST_CALL_SECONDS})]
        );
        let calls = h
            .cloud
            .calls
            .lock()
            .unwrap()
            .iter()
            .map(|(c, _)| c.clone())
            .collect::<Vec<_>>();
        assert_eq!(calls, vec![usage("rtc_old"), START.to_string()]);
    }

    #[tokio::test]
    async fn a_report_for_a_call_never_started_here_is_refused() {
        let h = Harness::new();
        h.panel.set_enabled(true).unwrap();
        let error = h.end("rtc_unknown", 3.0).await.unwrap_err();
        assert_eq!(error.data.kind, ErrorKind::InvalidParams);
        assert!(h.end("rtc_unknown", f64::NAN).await.is_err());
    }

    #[tokio::test]
    async fn a_start_cloud_answers_without_an_offer_answer_is_ended_at_once() {
        let h = Harness::new();
        h.panel.set_enabled(true).unwrap();
        h.cloud.answer(
            START,
            Ok(json!({"sessionId": "rtc_1", "remainingSeconds": 60})),
        );
        h.cloud.answer(&usage("rtc_1"), Ok(json!({})));
        let error = h.start().await.unwrap_err();
        assert_eq!(error.data.kind, ErrorKind::CloudFailed);
        assert_eq!(
            h.cloud.bodies(&usage("rtc_1")),
            vec![json!({"seconds": 0.0})]
        );
        assert!(h.panel.calls().calls().is_empty());
    }

    #[tokio::test]
    async fn a_report_is_kept_while_signed_out_and_sent_by_the_next_state_read() {
        let h = Harness::new();
        h.panel.set_enabled(true).unwrap();
        h.started("rtc_1");
        h.start().await.unwrap();
        h.cloud.answer(&usage("rtc_1"), Err(CloudError::SignedOut));
        assert!(!h.end("rtc_1", 20.0).await.unwrap().reported);
        assert_eq!(h.panel.calls().calls().len(), 1);
        // The app reads the state every 30 seconds; that sends it.
        h.cloud.answer(&usage("rtc_1"), Ok(json!({})));
        assert!(h.panel.voice_state_now(&h.core).await.available);
        assert_eq!(h.cloud.bodies(&usage("rtc_1")).len(), 2);
        assert!(h.panel.calls().calls().is_empty());
    }

    #[tokio::test]
    async fn the_same_workspace_on_another_site_is_not_sent_the_report() {
        let h = Harness::new();
        h.panel.set_enabled(true).unwrap();
        h.started("rtc_1");
        h.start().await.unwrap();
        *h.cloud.site.lock().unwrap() = Some("https://relay.example.com".into());
        assert!(!h.end("rtc_1", 5.0).await.unwrap().reported);
        assert!(h.cloud.bodies(&usage("rtc_1")).is_empty());
        assert_eq!(h.panel.calls().calls()[0].seconds, Some(5.0));
    }

    #[tokio::test]
    async fn a_bad_length_for_a_known_call_is_refused_and_not_sent() {
        let h = Harness::new();
        h.panel.set_enabled(true).unwrap();
        h.started("rtc_1");
        h.start().await.unwrap();
        for bad in [f64::NAN, -1.0, f64::INFINITY] {
            let error = h.end("rtc_1", bad).await.unwrap_err();
            assert_eq!(error.data.kind, ErrorKind::InvalidParams);
        }
        assert!(h.cloud.bodies(&usage("rtc_1")).is_empty());
        assert_eq!(h.panel.calls().calls()[0].seconds, None);
    }
}

#[test]
fn a_long_conversation_keeps_the_pages_summary_in_the_calls_history() {
    let mut turns = vec![SkipTurn {
        role: "assistant".into(),
        content: "The summary.".into(),
    }];
    turns.extend((0..30).map(|n| SkipTurn {
        role: if n % 2 == 0 { "user" } else { "assistant" }.into(),
        content: format!("turn {n}"),
    }));
    let sent = history(&turns);
    assert_eq!(sent.len(), HISTORY);
    assert_eq!(sent[0]["text"], "The summary.");
    assert_eq!(sent.last().unwrap()["text"], "turn 29");
    assert_eq!(sent[1]["text"], "turn 11");
}

#[test]
fn an_empty_summary_keeps_no_stale_turn_in_its_place() {
    let mut turns = vec![SkipTurn {
        role: "assistant".into(),
        content: "  ".into(),
    }];
    turns.extend((0..30).map(|n| SkipTurn {
        role: if n % 2 == 0 { "user" } else { "assistant" }.into(),
        content: format!("turn {n}"),
    }));
    let sent = history(&turns);
    assert_eq!(sent.len(), HISTORY);
    // Only the latest turns: "turn 0", the oldest question, is not kept as
    // if it were the summary.
    assert_eq!(sent[0]["text"], "turn 10");
    assert_eq!(sent.last().unwrap()["text"], "turn 29");
}
