//! Exercises the production initialization and request fences without providers.
use super::*;
use agent_relay_node::relay::{
    daemon::{Config, Plugins},
    paths::CorePaths,
};
use std::sync::atomic::{AtomicUsize, Ordering};

fn core(home: &tempfile::TempDir) -> Arc<Core> {
    let config = Config {
        paths: CorePaths::for_socket(home.path().join("core.sock")).unwrap(),
        home: home.path().into(),
        app_data_dir: home.path().join("app-data"),
        env: Default::default(),
        version: "native-deadline-test".into(),
        host_name: "Native Deadline Test".into(),
        rediscover_every: Duration::from_secs(3600),
        push_timing: Default::default(),
        delivery_timing: Default::default(),
    };
    Core::with_plugins(config, Plugins::default()).0
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn timed_out_waiters_share_one_slow_journal_initialization() {
    let home = tempfile::tempdir().unwrap();
    let core = core(&home);
    let manager = Arc::new(Manager::default());
    let opens = Arc::new(AtomicUsize::new(0));
    let (release, hold) = std::sync::mpsc::channel();
    let (started, started_rx) = tokio::sync::oneshot::channel();
    let first = tokio::spawn({
        let manager = manager.clone();
        let core = core.clone();
        let opens = opens.clone();
        async move {
            manager
                .runtime_with(
                    &core,
                    Instant::now() + Duration::from_millis(20),
                    move |_| {
                        opens.fetch_add(1, Ordering::SeqCst);
                        let _ = started.send(());
                        hold.recv_timeout(Duration::from_secs(3)).unwrap();
                        None
                    },
                )
                .await
        }
    });
    tokio::time::timeout(Duration::from_secs(2), started_rx)
        .await
        .unwrap()
        .unwrap();
    assert!(first.await.unwrap().is_none());
    assert!(manager
        .runtime_with(
            &core,
            Instant::now() + Duration::from_millis(20),
            |_| panic!("a timed-out caller must not start another journal open"),
        )
        .await
        .is_none());
    release.send(()).unwrap();
    assert!(manager
        .runtime_with(&core, Instant::now() + Duration::from_secs(2), |_| panic!(
            "completed shared initialization must be reused"
        ),)
        .await
        .is_some());
    assert_eq!(opens.load(Ordering::SeqCst), 1);
}

#[test]
fn route_errors_and_timeouts_never_claim_that_nothing_ran() {
    for answer in [
        None,
        Some(Err(OutboundError::new(
            409,
            "earlier_route_error",
            "No new send was dispatched.",
        ))),
    ] {
        let error = queue_answer(answer).unwrap_err();
        assert_eq!(error.status, 409);
        assert_eq!(error.code, "claude_chat_native_outcome_unconfirmed");
        assert!(error.message.contains("could not confirm whether"));
        assert!(error.message.contains("Do not repeat"));
        assert!(!error.message.contains("No new send"));
    }
}

#[test]
fn definite_json_rpc_validation_and_capacity_responses_are_preserved() {
    for code in [-32602, -32000] {
        let response =
            json!({"jsonrpc":"2.0","id":7,"error":{"code":code,"message":"specific refusal"}});
        assert_eq!(queue_answer(Some(Ok(response.clone()))).unwrap(), response);
    }
}
