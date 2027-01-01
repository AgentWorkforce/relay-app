use super::diagnostic::{self, Stage};
use super::*;

impl Host for NativeHost {
    fn peer_may_be_live(&self, peer: &peer::Incarnation) -> bool {
        helper_may_be_live(peer, &SystemProcesses::default())
    }
    fn scope(&self) -> Option<Scope> {
        let current = (|| {
            let runtime = self.0.upgrade()?;
            let core = runtime.core.upgrade()?;
            let provider = runtime.selection.lock().ok()?.as_ref()?.provider.clone();
            scope(&core, &provider)
        })();
        diagnostic::required(current, Stage::ScopeChanged)
    }
    fn server(&self) -> String {
        self.0
            .upgrade()
            .and_then(|runtime| runtime.core.upgrade())
            .map_or_else(String::new, |core| server(&core))
    }
    fn pending(&self, pending: Pending) -> bool {
        let Some(runtime) = self.0.upgrade() else {
            diagnostic::log(Stage::PendingUnavailable);
            return false;
        };
        let Some(journal) = runtime.journal.clone() else {
            diagnostic::log(Stage::JournalUnavailable);
            return false;
        };
        let Ok(permit) = runtime.operations.clone().try_acquire_owned() else {
            diagnostic::log(Stage::PendingUnavailable);
            return false;
        };
        let Some(candidates) = runtime
            .candidates
            .lock()
            .ok()
            .and_then(|mut entries| entries.remove(&pending.reservation_id))
        else {
            diagnostic::log(Stage::PendingUnavailable);
            return false;
        };
        if journal
            .register(pending.digest, &pending.scope, now_ms())
            .is_err()
        {
            diagnostic::log(Stage::JournalUnavailable);
            return false;
        }
        // Journal I/O can finish after its route was cancelled. Commit only
        // while that exact request lifetime is still open; never queue late.
        if !runtime
            .registry
            .commit_queue(&pending.digest, Instant::now())
        {
            let trace = diagnostic::verification::Trace::default();
            trace.record(diagnostic::verification::Reason::QueueCommitRefused);
            trace.log(&pending.digest);
            let _ = journal.terminal_no_dispatch(pending.digest, "unavailable", now_ms());
            runtime.registry.cancel(&pending.digest);
            return false;
        }
        let digest = pending.digest;
        let work = runtime.clone();
        let handle = runtime.handle.clone();
        let task = tokio::task::spawn_blocking(move || {
            let _permit = permit;
            handle.block_on(work.verify_and_send(pending, candidates));
        });
        let supervisor = runtime.handle.clone();
        supervisor.spawn(async move {
            if task.await.is_err() {
                let registry = runtime.registry.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    let _ = journal.interrupted(digest, now_ms());
                    registry.complete(&digest);
                })
                .await;
            }
        });
        true
    }
    fn call_status(&self, _peer: peer::Incarnation, digest: [u8; 32]) -> Option<Value> {
        let runtime = self.0.upgrade()?;
        let scope = self.scope()?;
        let status = diagnostic::required(runtime.journal.as_ref(), Stage::JournalUnavailable)?
            .status(digest, &scope, now_ms())
            .map_err(|_| diagnostic::log(Stage::JournalUnavailable))
            .ok()?;
        Some(status_result(status))
    }
    fn retired(&self, digest: [u8; 32]) {
        if let Some(runtime) = self.0.upgrade() {
            runtime.registry.cancel(&digest);
        }
    }
}

fn helper_may_be_live(
    peer: &peer::Incarnation,
    processes: &impl agent_relay_node::relay::process::ProcessTable,
) -> bool {
    match processes.process(peer.helper.0) {
        Some(process) => process.start == peer.helper.1 && !processes.zombie(peer.helper.0),
        None => !processes.process_gone(peer.helper.0),
    }
}

fn status_result(status: Value) -> Value {
    json!({"content":[{"type":"text","text":status.to_string()}],
        "structuredContent":status,"isError":false})
}

impl Runtime {
    pub(super) async fn blocking<T: Send + 'static>(
        &self,
        deadline: Instant,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> Option<T> {
        Self::blocking_in(self.workers.clone(), deadline, work).await
    }

    pub(super) async fn blocking_in<T: Send + 'static>(
        pool: Arc<tokio::sync::Semaphore>,
        deadline: Instant,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> Option<T> {
        let permit = tokio::time::timeout_at(deadline.into(), pool.acquire_owned())
            .await
            .ok()?
            .ok()?;
        let task = tokio::task::spawn_blocking(move || {
            let _permit = permit;
            if Instant::now() >= deadline {
                None
            } else {
                Some(work())
            }
        });
        tokio::time::timeout_at(deadline.into(), task)
            .await
            .ok()?
            .ok()?
    }

    pub(super) fn outbound(&self, core: &Arc<Core>) -> Option<Arc<Outbound>> {
        let mut slot = self.outbound.lock().ok()?;
        if let Some(outbound) = slot.as_ref() {
            return Some(outbound.clone());
        }
        let direct = core.plugins.relay_send.as_ref()?.direct_delivery.clone();
        let outbound = Arc::new(Outbound::new(core.clone(), direct));
        *slot = Some(outbound.clone());
        Some(outbound)
    }
}

#[cfg(test)]
mod blocking_tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn helper_retention_requires_positive_evidence_before_discarding_fences() {
        use agent_relay_node::relay::process::{FakeProcess, FakeProcesses};
        let processes = FakeProcesses::default();
        let peer = peer::Incarnation {
            helper: (10, 3),
            launcher: None,
            runtime: (20, 1),
        };
        // An incomplete process lookup must not turn a live cancellation into
        // a fresh connection. Only a known exit or another start permits it.
        assert!(helper_may_be_live(&peer, &processes));
        processes.gone.lock().unwrap().insert(10);
        assert!(!helper_may_be_live(&peer, &processes));
        processes.gone.lock().unwrap().clear();
        processes.insert(
            10,
            FakeProcess {
                start: 3,
                ..Default::default()
            },
        );
        assert!(helper_may_be_live(&peer, &processes));
        processes.insert(
            10,
            FakeProcess {
                start: 4,
                ..Default::default()
            },
        );
        assert!(!helper_may_be_live(&peer, &processes));
        processes.insert(
            10,
            FakeProcess {
                start: 3,
                zombie: true,
                ..Default::default()
            },
        );
        assert!(!helper_may_be_live(&peer, &processes));
    }

    #[test]
    fn journal_recovery_is_a_valid_mcp_tool_result() {
        let root = tempfile::tempdir().unwrap();
        let journal = Journal::open(root.path()).unwrap();
        let scope = Scope {
            site: "https://relay.example".into(),
            user: "owner".into(),
            workspace: "workspace".into(),
            generation: 1,
            provider_account: "provider:org:full-fingerprint".into(),
            provider_generation: 1,
        };
        journal.register([3; 32], &scope, 1000).unwrap();
        journal
            .terminal_no_dispatch([3; 32], "verification_expired", 31000)
            .unwrap();
        let recovered = journal.status([3; 32], &scope, 31001).unwrap();
        let result = status_result(recovered.clone());
        assert_eq!(result["content"][0]["type"], "text");
        assert_eq!(
            serde_json::from_str::<Value>(result["content"][0]["text"].as_str().unwrap()).unwrap(),
            recovered
        );
        assert_eq!(result["structuredContent"]["state"], "not_sent");
        assert_eq!(result["isError"], false);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn occupied_request_workers_do_not_block_control_or_runtime_progress() {
        let requests = Arc::new(tokio::sync::Semaphore::new(4));
        let controls = Arc::new(tokio::sync::Semaphore::new(2));
        let (started, ready) = mpsc::channel();
        let (release, released) = std::sync::mpsc::channel();
        let released = Arc::new(Mutex::new(released));
        let mut tasks = Vec::new();
        for _ in 0..4 {
            let pool = requests.clone();
            let started = started.clone();
            let released = released.clone();
            tasks.push(tokio::spawn(async move {
                Runtime::blocking_in(pool, Instant::now() + Duration::from_secs(10), move || {
                    started.send(()).unwrap();
                    let _ = released.lock().unwrap().recv();
                })
                .await
            }));
        }
        let mut count = 0;
        while count < 4 {
            while ready.try_recv().is_ok() {
                count += 1;
            }
            tokio::task::yield_now().await;
        }
        let answer =
            Runtime::blocking_in(controls, Instant::now() + Duration::from_secs(2), || 42).await;
        // Always release workers, including a failed assertion path.
        for _ in 0..4 {
            let _ = release.send(());
        }
        for task in tasks {
            assert!(task.await.unwrap().is_some());
        }
        assert_eq!(answer, Some(42));
    }
}
