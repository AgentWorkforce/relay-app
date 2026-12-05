//! Questions read as Skip writes the answer: against a local Cloud that
//! streams on cue, one without the stream, a refused bearer, and answers cut
//! off or failed.

use super::*;
use agent_relay_node::relay::cloud_session::{CloudAccess, CloudAccount, CloudError};
use agent_relay_node::relay::daemon::{Config, Plugins};
use agent_relay_node::relay::delivery::DeliveryTiming;
use agent_relay_node::relay::paths::CorePaths;
use agent_relay_node::relay::push::PushTiming;
use agent_relay_node::relay::workspace::Secret;
use futures_util::future::BoxFuture;
use serde_json::json;
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc;

/// The registry is one per process: tests that open questions take turns.
static SERIAL: Mutex<()> = Mutex::new(());

fn serial() -> std::sync::MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|p| p.into_inner())
}

/// One answer the local Cloud gives, written in parts; `Wait` holds the
/// rest until the test says so.
enum Part {
    Write(String),
    Wait,
}

fn stream(events: &[(&str, Value)]) -> Part {
    Part::Write(
        events
            .iter()
            .map(|(event, data)| format!("event: {event}\ndata: {data}\n\n"))
            .collect(),
    )
}

fn head(status: u16, content_type: &str) -> Part {
    Part::Write(format!(
        "HTTP/1.1 {status} X\r\nContent-Type: {content_type}\r\nConnection: close\r\n\r\n"
    ))
}

/// What one request to the local Cloud carried.
#[derive(Debug)]
struct Received {
    head: String,
    body: Value,
}

/// A Cloud on 127.0.0.1 answering each request with the next script.
struct LocalCloud {
    site: String,
    received: mpsc::Receiver<Received>,
    go: mpsc::Sender<()>,
}

impl LocalCloud {
    fn new(scripts: Vec<Vec<Part>>) -> LocalCloud {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let site = format!("http://{}", listener.local_addr().unwrap());
        let (sent, received) = mpsc::channel();
        let (go, wait) = mpsc::channel::<()>();
        std::thread::spawn(move || {
            for script in scripts {
                let Ok((mut socket, _)) = listener.accept() else { return };
                let _ = sent.send(request(&socket));
                for part in script {
                    match part {
                        Part::Write(text) => {
                            let _ = socket.write_all(text.as_bytes());
                            let _ = socket.flush();
                        }
                        Part::Wait => {
                            let _ = wait.recv();
                        }
                    }
                }
            }
        });
        LocalCloud { site, received, go }
    }
}

fn request(socket: &TcpStream) -> Received {
    let mut reader = BufReader::new(socket.try_clone().unwrap());
    let mut head = String::new();
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        if line == "\r\n" || line.is_empty() {
            break;
        }
        head.push_str(&line);
    }
    let length = head
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("content-length")
                .then(|| value.trim().parse::<usize>().ok())?
        })
        .unwrap_or(0);
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    Received {
        head,
        body: serde_json::from_slice(&body).unwrap_or(Value::Null),
    }
}

/// Signed in at the local Cloud. The kept bearer is for `kept` and a
/// renewed one for `renewed`: another site's when a test says so.
struct FakeCloud {
    site: String,
    kept: String,
    renewed: String,
}

impl CloudAccess for FakeCloud {
    fn agent_owner(&self) -> Option<agent_relay_node::relay::cloud_session::AgentOwner> {
        None
    }

    fn account(&self) -> Option<CloudAccount> {
        Some(CloudAccount {
            site_url: self.site.clone(),
            workspace_id: "workspace".into(),
            user_id: Some("user-1".into()),
        })
    }

    fn credential(&self, refused: Option<Secret>) -> BoxFuture<'_, Option<(String, Secret)>> {
        let (site, bearer) = match refused {
            Some(_) => (self.renewed.clone(), "renewed"),
            None => (self.kept.clone(), "kept"),
        };
        Box::pin(async move { Some((site, Secret::new(bearer))) })
    }

    fn request(
        &self,
        _: &'static str,
        _: String,
        _: Option<Value>,
    ) -> BoxFuture<'_, Result<Value, CloudError>> {
        Box::pin(async { Err(CloudError::Unreachable) })
    }
}

struct Harness {
    _temp: tempfile::TempDir,
    core: Arc<Core>,
    panel: SkipPanel,
    cloud: LocalCloud,
}

impl Harness {
    fn new(scripts: Vec<Vec<Part>>) -> Harness {
        Harness::with_credentials(scripts, None, None)
    }

    /// The credential is for another site, at first or once renewed.
    fn with_credentials(
        scripts: Vec<Vec<Part>>,
        kept: Option<&str>,
        renewed: Option<&str>,
    ) -> Harness {
        let cloud = LocalCloud::new(scripts);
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
        let plugins = Plugins {
            cloud: Arc::new(FakeCloud {
                site: cloud.site.clone(),
                kept: kept.map_or_else(|| cloud.site.clone(), str::to_string),
                renewed: renewed.map_or_else(|| cloud.site.clone(), str::to_string),
            }),
            ..Plugins::default()
        };
        let (core, _signals) = Core::with_plugins(config, plugins);
        let panel = super::super::for_core(&core);
        panel.set_enabled(true).unwrap();
        Harness {
            _temp: temp,
            core,
            panel,
            cloud,
        }
    }

    fn ask(&self) -> SkipAskStream {
        self.ask_about("- fix-ci (claude)", true)
    }

    fn ask_about(&self, page: &str, spoken: bool) -> SkipAskStream {
        self.panel
            .ask_stream(
                &self.core,
                &SkipAskParams {
                    page: SkipPage {
                        title: "Sessions".into(),
                        text: page.into(),
                    },
                    question: Some("Why is fix-ci stuck?".into()),
                    turns: vec![],
                    spoken,
                },
            )
            .unwrap()
    }

    /// Reads until the answer is whole or fails, returning each read.
    async fn read_all(&self, id: &str) -> Result<Vec<SkipAskProgress>, RpcError> {
        let mut reads = vec![];
        let mut seen = 0;
        loop {
            let read = read(&SkipAskReadParams { id: id.into(), seen }).await?;
            seen = read.seq;
            let whole = read.answer.is_some();
            reads.push(read);
            if whole {
                return Ok(reads);
            }
        }
    }
}

fn done(message: &str) -> (&'static str, Value) {
    (
        "done",
        json!({"type": "done", "response": {"message": message, "actions": [], "references": [], "toolCalls": []}}),
    )
}

fn delta(text: &str) -> (&'static str, Value) {
    ("delta", json!({"type": "delta", "text": text}))
}

#[tokio::test]
async fn a_spoken_question_is_read_as_skip_writes_it() {
    let _turn = serial();
    let h = Harness::new(vec![vec![
        head(200, "text/event-stream"),
        Part::Write(": skip-chat\n\n".into()),
        stream(&[
            ("progress", json!({"type": "progress", "tool": "list_sessions"})),
            delta("It is waiting on CI. "),
        ]),
        Part::Wait,
        stream(&[
            delta("Then it merges.\nACTIONS: open_session fix-ci"),
            done("It is waiting on CI. Then it merges.\nACTIONS: open_session fix-ci"),
        ]),
    ]]);
    let question = h.ask();

    // The first sentence is read before Skip is done.
    let mut seen = 0;
    let first = loop {
        let read = read(&SkipAskReadParams {
            id: question.id.clone(),
            seen,
        })
        .await
        .unwrap();
        seen = read.seq;
        if !read.text.is_empty() {
            break read;
        }
    };
    assert_eq!(first.text, "It is waiting on CI. ");
    assert_eq!(first.tool.as_deref(), Some("list_sessions"));
    assert_eq!(first.answer, None);

    h.cloud.go.send(()).unwrap();
    let reads = h.read_all(&question.id).await.unwrap();
    let last = reads.last().unwrap();
    assert_eq!(
        last.text,
        "It is waiting on CI. Then it merges.\nACTIONS: open_session fix-ci"
    );
    let answer = last.answer.as_ref().unwrap();
    assert_eq!(answer.message, "It is waiting on CI. Then it merges.");

    let sent = h.cloud.received.recv().unwrap();
    assert!(sent.head.starts_with("POST /cloud/api/v1/workspaces/workspace/skip/chat "));
    assert!(sent.head.contains("Accept: text/event-stream"));
    assert!(sent.head.contains("Authorization: Bearer kept"));
    // Asked on a call, so Cloud answers without looking anything up first.
    assert!(sent.head.contains("X-Skip-Spoken: 1"));
    let asked = sent.body["messages"].as_array().unwrap().last().unwrap()["content"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(asked.starts_with("Why is fix-ci stuck?"));
    assert!(asked.contains("out loud"));

    // The request log says how the answer arrived.
    let logged = agent_relay_node::relay::request_log::snapshot()
        .entries
        .into_iter()
        .find(|entry| entry.endpoint.starts_with(&h.cloud.site))
        .unwrap();
    let logged: Value = serde_json::from_str(&logged.response).unwrap();
    assert_eq!(logged["stream"], true);
    assert_eq!(logged["deltas"], 2);
    assert!(logged["firstTextMs"].as_u64().is_some());
    assert!(logged["firstTextMs"].as_u64() <= logged["ms"].as_u64());

    // Read whole, the question is over.
    let gone = read(&SkipAskReadParams {
        id: question.id.clone(),
        seen: 0,
    })
    .await
    .unwrap_err();
    assert_eq!(gone.data.kind, ErrorKind::NotFound);
}

#[tokio::test]
async fn a_typed_question_is_not_marked_spoken() {
    let _turn = serial();
    let h = Harness::new(vec![vec![
        head(200, "text/event-stream"),
        stream(&[delta("Both are stuck."), done("Both are stuck.")]),
    ]]);
    let question = h.ask_about("- fix-ci (claude)", false);
    let reads = h.read_all(&question.id).await.unwrap();
    assert_eq!(reads.last().unwrap().answer.clone().unwrap().message, "Both are stuck.");
    let sent = h.cloud.received.recv().unwrap();
    assert!(!sent.head.to_ascii_lowercase().contains("x-skip-spoken"));
}

#[tokio::test]
async fn a_cloud_without_the_stream_answers_whole() {
    let _turn = serial();
    let h = Harness::new(vec![vec![
        head(200, "application/json"),
        Part::Write(json!({"message": "It waits on CI.", "actions": []}).to_string()),
    ]]);
    let question = h.ask();
    let reads = h.read_all(&question.id).await.unwrap();
    let last = reads.last().unwrap();
    assert_eq!(last.seq, 0);
    assert_eq!(last.answer.as_ref().unwrap().message, "It waits on CI.");
}

#[tokio::test]
async fn a_refused_bearer_is_renewed_once() {
    let _turn = serial();
    let h = Harness::new(vec![
        vec![
            head(401, "application/json"),
            Part::Write(json!({"error": "unauthorized"}).to_string()),
        ],
        vec![head(200, "text/event-stream"), stream(&[delta("Yes."), done("Yes.")])],
    ]);
    let question = h.ask();
    let reads = h.read_all(&question.id).await.unwrap();
    assert_eq!(reads.last().unwrap().answer.as_ref().unwrap().message, "Yes.");
    assert!(h.cloud.received.recv().unwrap().head.contains("Bearer kept"));
    assert!(h.cloud.received.recv().unwrap().head.contains("Bearer renewed"));
}

#[tokio::test]
async fn refused_twice_is_signed_out_after_two_requests() {
    let _turn = serial();
    let refused = || {
        vec![
            head(401, "application/json"),
            Part::Write(json!({"error": "unauthorized"}).to_string()),
        ]
    };
    let h = Harness::new(vec![refused(), refused(), refused()]);
    let question = h.ask();
    let error = h.read_all(&question.id).await.unwrap_err();
    assert_eq!(error.data.kind, ErrorKind::NotSignedIn);
    assert!(h.cloud.received.recv().unwrap().head.contains("Bearer kept"));
    assert!(h.cloud.received.recv().unwrap().head.contains("Bearer renewed"));
    assert!(
        h.cloud
            .received
            .recv_timeout(Duration::from_millis(300))
            .is_err(),
        "never a third"
    );
}

#[tokio::test]
async fn a_credential_for_another_site_is_never_sent() {
    let _turn = serial();
    let elsewhere = Harness::with_credentials(vec![], Some("https://elsewhere.example"), None);
    let question = elsewhere.ask();
    let error = elsewhere.read_all(&question.id).await.unwrap_err();
    assert_eq!(error.data.kind, ErrorKind::NotSignedIn);
    assert!(elsewhere
        .cloud
        .received
        .recv_timeout(Duration::from_millis(300))
        .is_err());

    // Renewed for another site after a refusal: no second request.
    let renewed_elsewhere = Harness::with_credentials(
        vec![
            vec![
                head(401, "application/json"),
                Part::Write(json!({"error": "unauthorized"}).to_string()),
            ],
            vec![head(200, "text/event-stream"), stream(&[delta("Yes."), done("Yes.")])],
        ],
        None,
        Some("https://elsewhere.example"),
    );
    let question = renewed_elsewhere.ask();
    let error = renewed_elsewhere.read_all(&question.id).await.unwrap_err();
    assert_eq!(error.data.kind, ErrorKind::NotSignedIn);
    let first = renewed_elsewhere.cloud.received.recv().unwrap();
    assert!(first.head.contains("Bearer kept"));
    assert!(renewed_elsewhere
        .cloud
        .received
        .recv_timeout(Duration::from_millis(300))
        .is_err());
}

#[tokio::test]
async fn an_answer_too_long_is_no_answer() {
    let _turn = serial();
    let long = "a".repeat(crate::cloud_chat::stream::MAX_ANSWER as usize);
    let h = Harness::new(vec![vec![
        head(200, "text/event-stream"),
        stream(&[delta("It is waiting. "), delta(&long), done("It is waiting.")]),
    ]]);
    let question = h.ask();
    let error = h.read_all(&question.id).await.unwrap_err();
    assert_eq!(error.data.kind, ErrorKind::CloudFailed);
    assert_eq!(open_count(), 0);
}

#[tokio::test]
async fn an_answer_cut_off_or_failed_is_no_answer() {
    let _turn = serial();
    let cut = Harness::new(vec![vec![head(200, "text/event-stream"), stream(&[delta("It is")])]]);
    let question = cut.ask();
    let error = cut.read_all(&question.id).await.unwrap_err();
    assert_eq!(error.data.kind, ErrorKind::CloudFailed);

    let failed = Harness::new(vec![vec![
        head(200, "text/event-stream"),
        stream(&[(
            "error",
            json!({"type": "error", "status": 503, "error": "model unavailable"}),
        )]),
    ]]);
    let question = failed.ask();
    let error = failed.read_all(&question.id).await.unwrap_err();
    assert_eq!(error.data.kind, ErrorKind::CloudFailed);
    assert!(!error.message.contains("model unavailable"));

    let refused = Harness::new(vec![vec![
        head(429, "application/json"),
        Part::Write(json!({"message": "Slow down."}).to_string()),
    ]]);
    let question = refused.ask();
    let error = refused.read_all(&question.id).await.unwrap_err();
    assert_eq!(error.data.kind, ErrorKind::CloudFailed, "a rate limit is Cloud's, to try again");
    assert_eq!(open_count(), 0);
}

/// A question that runs until it is stopped, as a request to Cloud does.
fn until_stopped(cancel: Arc<AtomicBool>) -> impl Future<Output = Result<ChatReply, RpcError>> {
    async move {
        while !cancel.load(Ordering::SeqCst) {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        Err(RpcError::new(ErrorKind::Conflict, "stopped"))
    }
}

/// Waits until no question is open, or fails after a while.
async fn all_forgotten() {
    for _ in 0..200 {
        if open_count() == 0 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("{} questions are still open", open_count());
}

#[tokio::test]
async fn a_question_is_stopped_and_forgotten_when_cancelled() {
    let _turn = serial();
    let stopped = Arc::new(Mutex::new(None::<Arc<AtomicBool>>));
    let kept = stopped.clone();
    let question = open(move |cancel, _| {
        *kept.lock().unwrap() = Some(cancel.clone());
        until_stopped(cancel)
    })
    .unwrap();
    cancel(&SkipAskCancelParams {
        id: question.id.clone(),
    });
    assert!(stopped.lock().unwrap().as_ref().unwrap().load(Ordering::Relaxed));
    let gone = read(&SkipAskReadParams {
        id: question.id,
        seen: 0,
    })
    .await
    .unwrap_err();
    assert_eq!(gone.data.kind, ErrorKind::NotFound);
    all_forgotten().await;
}

#[tokio::test]
async fn a_question_nobody_reads_is_stopped_and_forgotten() {
    let _turn = serial();
    let stopped = Arc::new(Mutex::new(None::<Arc<AtomicBool>>));
    let kept = stopped.clone();
    let question = open(move |cancel, _| {
        *kept.lock().unwrap() = Some(cancel.clone());
        until_stopped(cancel)
    })
    .unwrap();
    let cancel = stopped.lock().unwrap().clone().unwrap();
    sweep_at(Instant::now() + IDLE - Duration::from_secs(1));
    assert!(!cancel.load(Ordering::Relaxed), "read recently enough");
    assert_eq!(open_count(), 1);

    sweep_at(Instant::now() + IDLE);
    assert!(cancel.load(Ordering::Relaxed));
    let gone = read(&SkipAskReadParams {
        id: question.id,
        seen: 0,
    })
    .await
    .unwrap_err();
    assert_eq!(gone.data.kind, ErrorKind::NotFound);
    all_forgotten().await;
}

#[tokio::test]
async fn only_a_few_questions_are_open_at_once() {
    let _turn = serial();
    let pending = || open(|cancel, _| until_stopped(cancel));
    let ids: Vec<String> = (0..OPEN).map(|_| pending().unwrap().id).collect();
    assert_eq!(pending().unwrap_err().data.kind, ErrorKind::Busy);
    for id in ids {
        cancel(&SkipAskCancelParams { id });
    }
    all_forgotten().await;
}

#[tokio::test]
async fn a_stopped_question_keeps_its_place_until_its_request_stops() {
    let _turn = serial();
    let release = Arc::new(AtomicBool::new(false));
    // Requests that only end when let go, however often they are stopped.
    let slow = || {
        let release = release.clone();
        open(move |_, _| async move {
            while !release.load(Ordering::SeqCst) {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            Err(RpcError::new(ErrorKind::Conflict, "stopped"))
        })
    };
    for _ in 0..OPEN {
        let id = slow().unwrap().id;
        cancel(&SkipAskCancelParams { id: id.clone() });
        let gone = read(&SkipAskReadParams { id, seen: 0 }).await.unwrap_err();
        assert_eq!(gone.data.kind, ErrorKind::NotFound);
    }
    // Stopping and asking again never has more than OPEN requests running.
    assert_eq!(slow().unwrap_err().data.kind, ErrorKind::Busy);
    release.store(true, Ordering::SeqCst);
    all_forgotten().await;
    let again = slow().unwrap().id;
    cancel(&SkipAskCancelParams { id: again });
    all_forgotten().await;
}

#[test]
fn events_are_read_line_by_line() {
    let input = "event: progress\ndata: {\"type\":\"progress\",\"tool\":\"t\"}\n\n\
                 : comment\n\n\
                 event: delta\ndata: {\"type\":\"delta\",\ndata: \"text\":\"Hi.\"}\n\n\
                 event: delta\ndata: {\"type\":\"delta\",\"text\":\"\"}\n\n\
                 event: done\ndata: {\"type\":\"done\",\"response\":{\"message\":\"Hi.\"}}\n\n";
    let mut seen = vec![];
    let done = crate::cloud_chat::stream::read_events(input.as_bytes(), &AtomicBool::new(false), &mut |p| seen.push(p))
        .unwrap();
    assert_eq!(
        seen,
        vec![Progress::Tool("t".into()), Progress::Text("Hi.".into())]
    );
    assert_eq!(done["message"], "Hi.");

    let stopped = crate::cloud_chat::stream::read_events(
        input.as_bytes(),
        &AtomicBool::new(true),
        &mut |_| {},
    );
    assert!(stopped.is_err());
}
