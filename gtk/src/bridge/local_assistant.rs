//! A local provider turn owns its socket. It never shares the call pool,
//! reconnects, or retries a prompt. Dropping the connection cancels its run.
use super::*;
use agent_relay_desktop_core::contract::{method as desktop, skip_panel::*};
use agent_relay_node::relay::contract::NoParams;

#[derive(Clone, Debug)]
pub struct LocalAssistantCancellation(Arc<watch::Sender<bool>>);

impl Default for LocalAssistantCancellation {
    fn default() -> Self {
        Self(Arc::new(watch::channel(false).0))
    }
}

impl LocalAssistantCancellation {
    pub fn cancel(&self) {
        self.0.send_replace(true);
    }
}

impl Bridge {
    /// Empties the pool: its connections are to a core that went away.
    pub(super) fn drop_pool(&self) {
        let (idle, questions) = {
            let mut shared = self
                .inner
                .shared
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            shared.generation += 1;
            (
                std::mem::take(&mut shared.idle),
                std::mem::take(&mut shared.owned_questions),
            )
        };
        for question in questions
            .into_iter()
            .filter_map(|question| question.upgrade())
        {
            question.send_replace(true);
        }
        drop(idle);
    }

    pub async fn local_assistant_answer(
        &self,
        params: SkipAskParams,
        cancellation: LocalAssistantCancellation,
        on_text: impl Fn(String) + Send,
    ) -> Result<SkipAnswer, CoreError> {
        {
            let mut shared = self
                .inner
                .shared
                .lock()
                .map_err(|_| CoreError::interrupted())?;
            shared
                .owned_questions
                .retain(|question| question.strong_count() > 0);
            shared.owned_questions.push(Arc::downgrade(&cancellation.0));
        }
        let mut cancelled = cancellation.0.subscribe();
        let mut stopping = self.inner.stopping.subscribe();
        tokio::select! {
            biased;
            _ = cancelled.wait_for(|cancelled| *cancelled) => Err(CoreError::interrupted()),
            _ = stopping.wait_for(|stopping| *stopping) => Err(CoreError::interrupted()),
            answer = self.owned_local_answer(params, on_text) => answer,
        }
    }

    async fn owned_local_answer(
        &self,
        params: SkipAskParams,
        on_text: impl Fn(String) + Send,
    ) -> Result<SkipAnswer, CoreError> {
        let mut connection = Connection::open(&self.inner.options.socket)
            .await
            .map_err(|_| CoreError::unavailable())?;
        let hello = connection.greet().await.map_err(local_error)?;
        let state = local_request::<desktop::SkipPanelState>(&mut connection, NoParams {}).await?;
        if !state.enabled
            || !state.available
            || state.backend.as_deref() != Some("local_provider")
            || !matches!(state.provider.as_deref(), Some("claude" | "codex"))
        {
            return Err(CoreError::core(
                ErrorKind::Refused,
                "No signed-in local Claude or Codex provider is available.",
            ));
        }
        if !hello
            .methods
            .iter()
            .any(|method| method == desktop::SkipPanelAskStream::NAME)
        {
            return local_request::<desktop::SkipPanelAsk>(&mut connection, params).await;
        }
        let started = local_request::<desktop::SkipPanelAskStream>(&mut connection, params).await?;
        let mut seen = 0;
        let mut text = String::new();
        loop {
            let progress = local_request::<desktop::SkipPanelAskRead>(
                &mut connection,
                SkipAskReadParams {
                    id: started.id.clone(),
                    seen,
                },
            )
            .await?;
            if let Some(answer) = progress.answer {
                return Ok(answer);
            }
            seen = seen.max(progress.seq);
            if text != progress.text {
                text = progress.text;
                on_text(text.clone());
            }
        }
    }
}

async fn local_request<M: Method>(
    connection: &mut Connection,
    params: M::Params,
) -> Result<M::Result, CoreError> {
    let timeout = if matches!(M::NAME, "skip_panel.ask_read" | "skip_panel.state") {
        READ_TIMEOUT
    } else {
        CALL_TIMEOUT
    };
    let value = connection
        .request(M::NAME, to_params(&params)?, timeout)
        .await
        .map_err(local_error)?;
    reader::result::<M>(value).map_err(|_| CoreError::unreadable(M::NAME))
}

fn local_error(error: ConnectionError) -> CoreError {
    match error {
        ConnectionError::Core(error) => error,
        ConnectionError::Transport(_) => CoreError::interrupted(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake_core::{Answer, FakeCore};
    use agent_relay_node::relay::protocol::RpcError;
    use std::sync::atomic::AtomicU64;

    fn params() -> SkipAskParams {
        SkipAskParams {
            page: SkipPage {
                title: "Sessions".into(),
                text: "One local session".into(),
            },
            question: Some("What needs me?".into()),
            turns: vec![],
            spoken: false,
        }
    }
    fn local(core: &FakeCore) {
        core.answer("skip_panel.state", json!({"available":true,"enabled":true,"enabled_by_environment":false,"backend":"local_provider","provider":"codex"}));
    }
    fn bridge(path: &Path) -> (Bridge, mpsc::Receiver<BridgeEvent>) {
        Bridge::start(
            BridgeOptions {
                socket: path.into(),
                host: None,
                service: None,
            },
            &tokio::runtime::Handle::current(),
        )
    }
    async fn closed(core: &FakeCore, connection: u64) {
        tokio::time::timeout(Duration::from_secs(3), async {
            while !core.connection_closed(connection) {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("owned question socket closed");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn owned_question_keeps_one_connection_during_concurrent_pool_reads() {
        let (_directory, path) = super::super::tests::socket_directory();
        let core = FakeCore::start(&path).unwrap();
        local(&core);
        let owner = Arc::new(AtomicU64::new(0));
        let (started, release) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
        let called = core.clone();
        let bound = owner.clone();
        core.answer(
            "skip_panel.ask_stream",
            Answer::with(move |_| {
                bound.store(
                    *called
                        .connections_for("skip_panel.ask_stream")
                        .last()
                        .unwrap(),
                    Ordering::SeqCst,
                );
                async { Ok(json!({"id":"q"})) }
            }),
        );
        let called = core.clone();
        let bound = owner.clone();
        let (seen, waiting) = (started.clone(), release.clone());
        core.answer("skip_panel.ask_read", Answer::with(move |_| {
            let allowed = called.connections_for("skip_panel.ask_read").last().copied() == Some(bound.load(Ordering::SeqCst));
            let (seen, waiting) = (seen.clone(), waiting.clone());
            async move {
                if !allowed { return Err(RpcError::new(ErrorKind::NotFound, "Not this connection.")); }
                seen.notify_one(); waiting.notified().await;
                Ok(json!({"seq":1,"text":"Done","tool":null,"answer":{"message":"Done","suggestions":[],"actions":[]}}))
            }
        }));
        core.answer("test.background", json!({"ok":true}));
        let (bridge, _events) = bridge(&path);
        let asking = bridge.clone();
        let question = tokio::spawn(async move {
            asking
                .local_assistant_answer(params(), LocalAssistantCancellation::default(), |_| {})
                .await
        });
        tokio::time::timeout(Duration::from_secs(3), started.notified())
            .await
            .expect("the owned read started");
        let bound = owner.load(Ordering::SeqCst);
        let mut reads = Vec::new();
        for _ in 0..12 {
            let bridge = bridge.clone();
            reads.push(tokio::spawn(async move {
                bridge.call_value("test.background", json!({})).await
            }));
        }
        for read in reads {
            assert_eq!(read.await.unwrap().unwrap(), json!({"ok":true}));
        }
        assert!(core
            .connections_for("test.background")
            .iter()
            .all(|connection| *connection != bound));
        let other = bridge
            .call_value("skip_panel.ask_read", json!({"id":"q","seen":0}))
            .await
            .unwrap_err();
        assert_eq!(other.kind(), Some(ErrorKind::NotFound));
        release.notify_one();
        assert_eq!(question.await.unwrap().unwrap().message, "Done");
        assert_eq!(core.connections_for("skip_panel.state"), [bound]);
        assert_eq!(core.connections_for("skip_panel.ask_stream"), [bound]);
        assert_eq!(
            core.connections_for("skip_panel.ask_read")
                .iter()
                .filter(|connection| **connection == bound)
                .count(),
            1
        );
        closed(&core, bound).await;
        bridge.stop().await;
        core.stop().await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn cancellation_closes_owned_socket_without_replaying_or_using_pool() {
        cancelled_case(false).await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn pool_reset_closes_active_owned_question_socket() {
        cancelled_case(true).await;
    }

    async fn cancelled_case(reset_pool: bool) {
        let (_directory, path) = super::super::tests::socket_directory();
        let core = FakeCore::start(&path).unwrap();
        local(&core);
        core.answer("skip_panel.ask_stream", json!({"id":"q"}));
        let (started, release) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
        let (seen, waiting) = (started.clone(), release.clone());
        core.answer(
            "skip_panel.ask_read",
            Answer::with(move |_| {
                let (seen, waiting) = (seen.clone(), waiting.clone());
                async move {
                    seen.notify_one();
                    waiting.notified().await;
                    Ok(json!({"seq":1,"text":"late","tool":null,"answer":null}))
                }
            }),
        );
        let (bridge, _events) = bridge(&path);
        let asking = bridge.clone();
        let cancellation = LocalAssistantCancellation::default();
        let stop = cancellation.clone();
        let question = tokio::spawn(async move {
            asking
                .local_assistant_answer(params(), cancellation, |_| {})
                .await
        });
        tokio::time::timeout(Duration::from_secs(3), started.notified())
            .await
            .expect("the owned read started");
        let owner = core.connections_for("skip_panel.ask_stream")[0];
        if reset_pool {
            bridge.drop_pool();
        } else {
            stop.cancel();
        }
        assert!(tokio::time::timeout(Duration::from_secs(1), question)
            .await
            .unwrap()
            .unwrap()
            .is_err());
        release.notify_one();
        closed(&core, owner).await;
        assert_eq!(core.called("skip_panel.ask_stream").len(), 1);
        assert!(core.called("skip_panel.ask").is_empty());
        assert!(
            core.called("skip_panel.ask_cancel").is_empty(),
            "closing the owning socket cancels its run"
        );
        bridge.stop().await;
        core.stop().await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn owned_connection_rechecks_local_marker_before_any_prompt() {
        let (_directory, path) = super::super::tests::socket_directory();
        let core = FakeCore::start(&path).unwrap();
        core.answer(
            "skip_panel.state",
            json!({"enabled":true,"enabled_by_environment":false}),
        );
        core.answer(
            "skip_panel.ask",
            json!({"message":"hosted","suggestions":[],"actions":[]}),
        );
        let (bridge, _events) = bridge(&path);
        assert_eq!(
            bridge
                .local_assistant_answer(params(), LocalAssistantCancellation::default(), |_| {})
                .await
                .unwrap_err()
                .kind(),
            Some(ErrorKind::Refused)
        );
        assert!(core.called("skip_panel.ask").is_empty());
        bridge.stop().await;
        core.stop().await;
    }
}
