//! The questions an app reads as Skip writes the answer: named, read,
//! stopped, swept and limited. The provider runs themselves are tested in
//! `local`.

use super::*;

/// The registry is one per process: tests that open questions take turns.
static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// The owner a test's question has: connection `connection` of core 1.
pub(crate) fn by(connection: Option<u64>) -> Owner {
    Owner { core: 1, connection }
}

pub(crate) async fn serial() -> tokio::sync::MutexGuard<'static, ()> {
    SERIAL.lock().await
}

#[tokio::test]
async fn progress_is_read_as_it_is_written_then_the_whole_answer() {
    let _turn = serial().await;
    let (go, wait) = tokio::sync::oneshot::channel::<()>();
    let question = open(by(None), move |_, progress| async move {
        progress(Progress::Tool("thinking".into()));
        progress(Progress::Text("It is ".into()));
        let _ = wait.await;
        progress(Progress::Text("waiting.".into()));
        Ok("It is waiting.\nSUGGESTIONS: Why? | Next?".to_string())
    })
    .unwrap();
    let first = read(by(None), &SkipAskReadParams {
        id: question.id.clone(),
        seen: 0,
    })
    .await
    .unwrap();
    assert!(first.answer.is_none());
    assert!(first.seq >= 1);
    go.send(()).unwrap();
    let mut seen = first.seq;
    let whole = loop {
        let now = read(by(None), &SkipAskReadParams {
            id: question.id.clone(),
            seen,
        })
        .await
        .unwrap();
        seen = now.seq;
        if let Some(answer) = now.answer {
            assert_eq!(now.text, "It is waiting.");
            assert_eq!(now.tool.as_deref(), Some("thinking"));
            break answer;
        }
    };
    assert_eq!(whole.message, "It is waiting.");
    assert_eq!(whole.suggestions, ["Why?", "Next?"]);
    // Read whole, it is forgotten.
    let gone = read(by(None), &SkipAskReadParams { id: question.id, seen }).await.unwrap_err();
    assert_eq!(gone.data.kind, ErrorKind::NotFound);
}

/// A question that runs until it is stopped, as a provider's run does.
async fn until_stopped(cancel: Arc<AtomicBool>) -> Result<String, RpcError> {
    while !cancel.load(Ordering::SeqCst) {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    Err(RpcError::new(ErrorKind::Conflict, "stopped"))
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
    let _turn = serial().await;
    let stopped = Arc::new(Mutex::new(None::<Arc<AtomicBool>>));
    let kept = stopped.clone();
    let question = open(by(None), move |cancel, _| {
        *kept.lock().unwrap() = Some(cancel.clone());
        until_stopped(cancel)
    })
    .unwrap();
    cancel(by(None), &SkipAskCancelParams {
        id: question.id.clone(),
    });
    assert!(stopped.lock().unwrap().as_ref().unwrap().load(Ordering::Relaxed));
    let gone = read(by(None), &SkipAskReadParams {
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
    let _turn = serial().await;
    let stopped = Arc::new(Mutex::new(None::<Arc<AtomicBool>>));
    let kept = stopped.clone();
    let question = open(by(None), move |cancel, _| {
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
    let gone = read(by(None), &SkipAskReadParams {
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
    let _turn = serial().await;
    let pending = || open(by(None), |cancel, _| until_stopped(cancel));
    let ids: Vec<String> = (0..OPEN).map(|_| pending().unwrap().id).collect();
    assert_eq!(pending().unwrap_err().data.kind, ErrorKind::Busy);
    for id in ids {
        cancel(by(None), &SkipAskCancelParams { id });
    }
    all_forgotten().await;
}

#[tokio::test]
async fn a_stopped_question_keeps_its_place_until_its_run_ends() {
    let _turn = serial().await;
    let release = Arc::new(AtomicBool::new(false));
    // Runs that only end when let go, however often they are stopped.
    let slow = || {
        let release = release.clone();
        open(by(None), move |_, _| async move {
            while !release.load(Ordering::SeqCst) {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            Err(RpcError::new(ErrorKind::Conflict, "stopped"))
        })
    };
    for _ in 0..OPEN {
        let id = slow().unwrap().id;
        cancel(by(None), &SkipAskCancelParams { id: id.clone() });
        let gone = read(by(None), &SkipAskReadParams { id, seen: 0 }).await.unwrap_err();
        assert_eq!(gone.data.kind, ErrorKind::NotFound);
    }
    // Stopping and asking again never has more than OPEN runs open.
    assert_eq!(slow().unwrap_err().data.kind, ErrorKind::Busy);
    release.store(true, Ordering::SeqCst);
    all_forgotten().await;
    let again = slow().unwrap().id;
    cancel(by(None), &SkipAskCancelParams { id: again });
    all_forgotten().await;
}

#[tokio::test]
async fn a_question_is_its_connection_s_alone_and_stops_when_it_closes() {
    let _turn = serial().await;
    let stopped = Arc::new(Mutex::new(None::<Arc<AtomicBool>>));
    let kept = stopped.clone();
    let question = open(by(Some(7)), move |cancel, _| {
        *kept.lock().unwrap() = Some(cancel.clone());
        until_stopped(cancel)
    })
    .unwrap();
    let cancel_flag = stopped.lock().unwrap().clone().unwrap();
    // Another connection, or the core itself, can neither stop nor read it.
    for other in [by(Some(8)), by(None), Owner { core: 2, connection: Some(7) }] {
        cancel(
            other,
            &SkipAskCancelParams {
                id: question.id.clone(),
            },
        );
        assert!(!cancel_flag.load(Ordering::SeqCst));
        let hidden = read(
            other,
            &SkipAskReadParams {
                id: question.id.clone(),
                seen: 0,
            },
        )
        .await
        .unwrap_err();
        assert_eq!(hidden.data.kind, ErrorKind::NotFound);
    }
    // Another connection closing leaves it; its own closing stops it.
    connection_closed(by(Some(8)));
    connection_closed(by(None));
    // The same connection id on another core is another connection.
    connection_closed(Owner { core: 2, connection: Some(7) });
    assert!(!cancel_flag.load(Ordering::SeqCst));
    connection_closed(by(Some(7)));
    assert!(cancel_flag.load(Ordering::SeqCst));
    all_forgotten().await;
}
