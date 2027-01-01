use super::*;
use std::sync::atomic::AtomicUsize;
#[tokio::test(start_paused = true)]
async fn one_deadline_is_not_reset_and_cancellation_refuses_new_phases() {
    let budget = Budget::new();
    tokio::time::advance(Duration::from_secs(26)).await;
    assert_eq!(budget.remaining().unwrap(), Duration::from_secs(1));
    tokio::time::advance(Duration::from_secs(1)).await;
    assert!(budget.check().is_err());
    let budget = Budget::new();
    let waiter = Waiting(budget.clone());
    drop(waiter);
    assert!(budget.check().is_err());
}
#[tokio::test(start_paused = true)]
async fn full_lane_times_out_without_starting_more_work() {
    let lane = Arc::new(tokio::sync::Semaphore::new(1));
    let held = lane.clone().acquire_owned().await.unwrap();
    let starts = Arc::new(AtomicUsize::new(0));
    let counted = starts.clone();
    let result = run(lane.clone(), move |_| {
        counted.fetch_add(1, Ordering::SeqCst);
        Ok(())
    })
    .await;
    assert!(result.is_err());
    assert_eq!(starts.load(Ordering::SeqCst), 0);
    drop(held);
    assert_eq!(lane.available_permits(), 1);
}
#[tokio::test]
async fn expired_waiter_keeps_auth_persistence_alive_and_capacity_until_it_drains() {
    let lane = Arc::new(tokio::sync::Semaphore::new(1));
    let (started, ready) = tokio::sync::oneshot::channel();
    let finish = Arc::new(tokio::sync::Notify::new());
    let running = finish.clone();
    let persisted = Arc::new(AtomicUsize::new(0));
    let saved = persisted.clone();
    let gets = Arc::new(AtomicUsize::new(0));
    let sent = gets.clone();
    let runtime = tokio::runtime::Handle::current();
    let call = tokio::spawn(run(lane.clone(), move |budget| {
        let _ = started.send(());
        runtime.block_on(running.notified());
        saved.fetch_add(1, Ordering::SeqCst); // owned auth completion persists before checking caller cancellation
        budget.check()?;
        sent.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }));
    ready.await.unwrap();
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(28)).await;
    assert!(call.await.unwrap().is_err());
    assert_eq!(lane.available_permits(), 0);
    assert_eq!(persisted.load(Ordering::SeqCst), 0);
    finish.notify_one();
    let drained = lane.acquire_owned().await.unwrap();
    assert_eq!(persisted.load(Ordering::SeqCst), 1);
    assert_eq!(gets.load(Ordering::SeqCst), 0);
    drop(drained);
}
#[tokio::test]
async fn caller_drop_does_not_release_the_owned_worker_or_admit_a_late_get() {
    let lane = Arc::new(tokio::sync::Semaphore::new(1));
    let (started, ready) = tokio::sync::oneshot::channel();
    let (finish, waiting) = std::sync::mpsc::channel();
    let late = Arc::new(AtomicUsize::new(0));
    let copied = late.clone();
    let call = tokio::spawn(run(lane.clone(), move |budget| {
        let _ = started.send(());
        waiting.recv().unwrap();
        budget.check()?;
        copied.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }));
    ready.await.unwrap();
    call.abort();
    let _ = call.await;
    assert_eq!(lane.available_permits(), 0);
    finish.send(()).unwrap();
    let _drained = lane.acquire_owned().await.unwrap();
    assert_eq!(late.load(Ordering::SeqCst), 0);
}
#[tokio::test]
async fn successful_result_and_existing_auth_error_are_not_reclassified() {
    let lane = Arc::new(tokio::sync::Semaphore::new(1));
    assert_eq!(run(lane.clone(), |_| Ok(7)).await.unwrap(), 7);
    let error = run::<(), _>(lane, |_| {
        Err(RpcError::new(ErrorKind::NotSignedIn, "synthetic rejection"))
    })
    .await
    .unwrap_err();
    assert_eq!(error.message, "synthetic rejection");
}

#[test]
fn a_worker_queued_behind_blocking_work_does_not_start_after_the_deadline() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .max_blocking_threads(1)
        .build()
        .unwrap();
    runtime.block_on(async {
        let (started, ready) = tokio::sync::oneshot::channel();
        let (release, held) = std::sync::mpsc::channel();
        let occupying = tokio::task::spawn_blocking(move || {
            let _ = started.send(());
            held.recv().unwrap();
        });
        ready.await.unwrap();
        tokio::time::pause();
        let lane = Arc::new(tokio::sync::Semaphore::new(1));
        let count = Arc::new(AtomicUsize::new(0));
        let seen = count.clone();
        let request = tokio::spawn(run(lane.clone(), move |_| {
            seen.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }));
        for _ in 0..32 {
            if lane.available_permits() == 0 {
                break;
            }
            tokio::task::yield_now().await;
        }
        assert_eq!(lane.available_permits(), 0);
        tokio::time::advance(Duration::from_secs(28)).await;
        assert!(request.await.unwrap().is_err());
        assert_eq!(count.load(Ordering::SeqCst), 0);
        release.send(()).unwrap();
        occupying.await.unwrap();
        let _drained = lane.acquire_owned().await.unwrap();
        assert_eq!(count.load(Ordering::SeqCst), 0);
    });
}

#[tokio::test(start_paused = true)]
async fn an_already_ready_page_is_not_published_when_polled_after_the_deadline() {
    let budget = Budget::new();
    let (sender, receiver) = tokio::sync::oneshot::channel();
    sender.send(Ok(7)).unwrap();
    tokio::time::advance(Duration::from_secs(28)).await;
    assert!(receive_before_deadline(receiver, &budget).await.is_err());
}
