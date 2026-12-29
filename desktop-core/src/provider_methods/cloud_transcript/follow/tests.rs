use super::super::window::tests::line;
use super::super::window::Key;
use super::*;
use serde_json::json;
use std::collections::VecDeque;
use std::sync::atomic::AtomicBool;

/// What the next connection to the live stream does.
enum Script {
    Refuse(Option<u16>, Option<u64>),
    /// Sends these, then closes; `Hold` keeps it open instead.
    Send(Vec<Frame>),
    Hold(Vec<Frame>),
}

/// A Cloud whose `/events` page can change and whose streams follow a script.
struct Fake {
    page: Mutex<Result<Vec<Value>, ErrorKind>>,
    streams: Mutex<VecDeque<Script>>,
    /// The cursor of each connection, and when it was made.
    opened: Mutex<Vec<(Option<String>, Duration)>>,
    reads: AtomicUsize,
    held: Mutex<Vec<mpsc::Sender<Frame>>>,
    signed_in: AtomicBool,
    started: Instant,
}

impl Fake {
    fn new(page: Vec<Value>, streams: Vec<Script>) -> Arc<Fake> {
        Arc::new(Fake {
            page: Mutex::new(Ok(page)),
            streams: Mutex::new(streams.into()),
            opened: Mutex::default(),
            reads: AtomicUsize::new(0),
            held: Mutex::default(),
            signed_in: AtomicBool::new(true),
            started: Instant::now(),
        })
    }

    fn set_page(&self, page: Result<Vec<Value>, ErrorKind>) {
        *self.page.lock().unwrap() = page;
    }

    fn cursors(&self) -> Vec<Option<String>> {
        let opened = self.opened.lock().unwrap();
        opened.iter().map(|(cursor, _)| cursor.clone()).collect()
    }

    fn reads(&self) -> usize {
        self.reads.load(Ordering::SeqCst)
    }
}

impl Source for Arc<Fake> {
    fn named(&self) -> Option<&str> {
        None
    }

    fn current(&self) -> bool {
        self.signed_in.load(Ordering::SeqCst)
    }

    fn page(&self) -> BoxFuture<'_, Result<Value, RpcError>> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        let page = self.page.lock().unwrap().clone();
        Box::pin(std::future::ready(
            page.map(|events| json!({"events": events}))
                .map_err(|kind| RpcError::new(kind, "no")),
        ))
    }

    fn open<'a>(
        &'a self,
        source: &'a str,
        cursor: Option<&'a str>,
    ) -> BoxFuture<'a, Result<mpsc::Receiver<Frame>, Refused>> {
        assert_eq!(source, "claude");
        let made = (cursor.map(str::to_string), self.started.elapsed());
        self.opened.lock().unwrap().push(made);
        let script = self.streams.lock().unwrap().pop_front();
        let (frames, hold) = match script {
            Some(Script::Refuse(status, seconds)) => {
                let retry_after = seconds.map(Duration::from_secs);
                let refused = Refused {
                    status,
                    retry_after,
                };
                return Box::pin(std::future::ready(Err(refused)));
            }
            Some(Script::Send(frames)) => (frames, false),
            Some(Script::Hold(frames)) => (frames, true),
            None => (vec![Frame::Ready], true),
        };
        let (sender, receiver) = mpsc::channel(16);
        for frame in frames {
            sender.try_send(frame).unwrap();
        }
        if hold {
            self.held.lock().unwrap().push(sender);
        }
        Box::pin(std::future::ready(Ok(receiver)))
    }
}

fn events(events: Vec<Value>, removed: Vec<Key>, cursor: Option<&str>) -> Frame {
    let cursor = cursor.map(str::to_string);
    Frame::Events {
        events,
        removed,
        cursor,
    }
}

/// Follows `cloud`; the running follower and a call that keeps it going.
fn start(cloud: &Arc<Fake>) -> (Call, tokio::task::JoinHandle<()>) {
    let follower = Follower::new(200);
    let call = follower.call();
    let cloud = cloud.clone();
    let run = tokio::spawn(async move { follower.run(&cloud).await });
    (call, run)
}

/// Calls until the transcript shows exactly `texts`, newest first, and `live`.
async fn shows(call: &Call, texts: &[&str], live: bool) {
    let mut after: Option<String> = None;
    let started = Instant::now();
    loop {
        if let Ok(update) = call.next(after.as_deref()).await {
            let page = update.page.as_ref();
            let shown = page.is_some_and(|page| {
                page.entries
                    .iter()
                    .map(|e| e.text.as_str())
                    .eq(texts.iter().copied())
            });
            if shown && update.live == live {
                return;
            }
            after = Some(update.revision);
        }
        assert!(
            started.elapsed() < Duration::from_secs(120),
            "never showed {texts:?}"
        );
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
}

#[tokio::test(start_paused = true)]
async fn live_frames_reach_a_waiting_call_without_a_poll() {
    let cloud = Fake::new(vec![line("a", 1, "one")], vec![]);
    let (call, _run) = start(&cloud);
    shows(&call, &["one"], true).await;
    let (reads, started) = (cloud.reads(), Instant::now());
    let stream = cloud.held.lock().unwrap()[0].clone();
    let removed = vec![Key::of(&line("a", 1, "")).unwrap()];
    stream
        .send(events(vec![line("b", 2, "two")], removed, Some("c1")))
        .await
        .unwrap();
    shows(&call, &["two"], true).await;
    assert!(started.elapsed() < Duration::from_millis(50));
    assert_eq!(cloud.reads(), reads);
}

#[tokio::test(start_paused = true)]
async fn a_call_with_the_shown_revision_waits_and_then_says_nothing_changed() {
    let cloud = Fake::new(vec![line("a", 1, "one")], vec![]);
    let (call, _run) = start(&cloud);
    shows(&call, &["one"], true).await;
    let shown = call.next(None).await.unwrap();
    let started = Instant::now();
    let same = call.next(Some(&shown.revision)).await.unwrap();
    assert_eq!(started.elapsed(), WAIT);
    assert_eq!((same.revision, same.page), (shown.revision, None));
    // A revision from another follower answers at once.
    assert!(call.next(Some("other-1")).await.unwrap().page.is_some());
}

#[tokio::test(start_paused = true)]
async fn a_renewal_resumes_from_the_last_cursor_and_a_resync_drops_it() {
    let (opening, second) = (vec![line("b", 2, "two")], vec![line("c", 3, "three")]);
    let cloud = Fake::new(
        vec![line("a", 1, "one")],
        vec![Script::Hold(vec![
            Frame::Ready,
            events(opening, vec![], Some("c1")),
        ])],
    );
    let (call, _run) = start(&cloud);
    shows(&call, &["two", "one"], true).await;
    let reads = cloud.reads();
    cloud.streams.lock().unwrap().push_back(Script::Hold(vec![
        Frame::Ready,
        events(second, vec![], None),
    ]));
    tokio::time::sleep(Duration::from_secs(12)).await;
    let first = cloud.held.lock().unwrap()[0].clone();
    first
        .send(Frame::End {
            renew: true,
            cursor: None,
        })
        .await
        .unwrap();
    shows(&call, &["three", "two", "one"], true).await;
    assert_eq!(cloud.cursors(), [None, Some("c1".to_string())]);
    assert_eq!(cloud.reads(), reads, "a renewal reads no page");

    cloud.set_page(Ok(vec![line("z", 9, "reloaded")]));
    tokio::time::sleep(Duration::from_secs(12)).await;
    let second = cloud.held.lock().unwrap()[1].clone();
    second.send(Frame::Resync).await.unwrap();
    shows(&call, &["reloaded"], true).await;
    assert_eq!(cloud.cursors().last(), Some(&None));
}

#[tokio::test(start_paused = true)]
async fn a_refusal_falls_back_to_reading_events_and_waits_as_asked() {
    let cloud = Fake::new(
        vec![line("a", 1, "one")],
        vec![Script::Refuse(Some(503), Some(12))],
    );
    let (call, _run) = start(&cloud);
    shows(&call, &["one"], false).await;
    cloud.set_page(Ok(vec![line("b", 2, "two")]));
    // Polled, not streamed, before the asked wait is over.
    shows(&call, &["two"], false).await;
    assert_eq!(cloud.cursors().len(), 1);
    shows(&call, &["two"], true).await;
    let opened = cloud.opened.lock().unwrap().clone();
    assert!(opened[1].1 - opened[0].1 >= Duration::from_secs(12));
}

#[tokio::test(start_paused = true)]
async fn a_lost_stream_shows_the_page_and_opens_again_without_a_cursor() {
    let cloud = Fake::new(
        vec![line("a", 1, "one")],
        vec![Script::Send(vec![
            Frame::Ready,
            events(vec![line("b", 2, "two")], vec![], Some("c1")),
        ])],
    );
    let (call, _run) = start(&cloud);
    shows(&call, &["one"], false).await;
    shows(&call, &["one"], true).await;
    // The page replaced what the cursor had passed, so it is not resumed.
    assert_eq!(cloud.cursors(), [None, None]);
}

#[tokio::test(start_paused = true)]
async fn a_cursor_that_no_longer_fits_is_dropped_at_once() {
    let cloud = Fake::new(
        vec![line("a", 1, "one")],
        vec![Script::Hold(vec![
            Frame::Ready,
            events(vec![], vec![], Some("c1")),
        ])],
    );
    let (call, _run) = start(&cloud);
    shows(&call, &["one"], true).await;
    cloud
        .streams
        .lock()
        .unwrap()
        .push_back(Script::Refuse(Some(409), None));
    tokio::time::sleep(Duration::from_secs(2)).await;
    let before = cloud.started.elapsed();
    let stream = cloud.held.lock().unwrap()[0].clone();
    stream
        .send(Frame::End {
            renew: true,
            cursor: None,
        })
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(10)).await;
    assert_eq!(cloud.cursors(), [None, Some("c1".to_string()), None]);
    assert!(cloud.opened.lock().unwrap()[2].1 - before < BRIEF);
}

#[tokio::test(start_paused = true)]
async fn streams_that_keep_failing_are_opened_less_often() {
    let refusals = (0..5).map(|_| Script::Refuse(None, None)).collect();
    let cloud = Fake::new(vec![line("a", 1, "one")], refusals);
    let (call, _run) = start(&cloud);
    shows(&call, &["one"], true).await;
    let opened = cloud.opened.lock().unwrap().clone();
    let gaps: Vec<u64> = opened
        .windows(2)
        .map(|o| (o[1].1 - o[0].1).as_secs())
        .collect();
    assert_eq!(gaps, [1, 2, 4, 8, 16]);
    assert_eq!(wait(9, None), LONGEST_BACKOFF);
    assert_eq!(wait(0, Some(Duration::from_secs(9999))), UNSUPPORTED);
}

#[tokio::test(start_paused = true)]
async fn a_refused_page_clears_the_transcript_and_an_unreachable_one_does_not() {
    let refusals = (0..9).map(|_| Script::Refuse(Some(503), Some(5))).collect();
    let cloud = Fake::new(vec![line("a", 1, "one")], refusals);
    let (call, _run) = start(&cloud);
    shows(&call, &["one"], false).await;
    cloud.set_page(Err(ErrorKind::CloudFailed));
    tokio::time::sleep(Duration::from_secs(11)).await;
    assert!(call.next(None).await.unwrap().page.is_some());
    cloud.set_page(Err(ErrorKind::CloudRefused));
    tokio::time::sleep(Duration::from_secs(11)).await;
    assert_eq!(
        call.next(None).await.unwrap_err().data.kind,
        ErrorKind::CloudRefused
    );
}

#[tokio::test(start_paused = true)]
async fn following_ends_when_nobody_calls_or_the_account_changes() {
    let cloud = Fake::new(vec![line("a", 1, "one")], vec![]);
    let (call, run) = start(&cloud);
    tokio::time::sleep(IDLE * 3).await;
    assert!(!run.is_finished(), "a waiting call keeps it");
    let dropped = Instant::now();
    drop(call);
    run.await.unwrap();
    assert!(dropped.elapsed() >= IDLE && dropped.elapsed() <= IDLE + POLL);

    let cloud = Fake::new(vec![line("a", 1, "one")], vec![]);
    let (_call, run) = start(&cloud);
    tokio::time::sleep(Duration::from_secs(1)).await;
    cloud.signed_in.store(false, Ordering::SeqCst);
    tokio::time::timeout(POLL * 2, run).await.unwrap().unwrap();
}
