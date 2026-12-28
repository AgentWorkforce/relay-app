//! Native delivery receiver state. Only ready/pushed work reads an inbox.
use super::*;
use agent_relay_node::relay::protocol::Topic;
use tokio::sync::mpsc;
use tokio::time::Instant;

#[derive(Default)]
struct Receiver {
    streams: HashMap<String, super::super::push::Connection>,
    cursors: Cursors,
    binding: Option<(CloudAccount, u64)>,
    retry: Option<Instant>,
    claim_retries: HashMap<String, Instant>,
}

impl Receiver {
    async fn reconcile(
        &mut self,
        core: &Arc<Core>,
        send: &mpsc::Sender<super::super::push::Event>,
    ) {
        let account = core.plugins.cloud.account();
        let generation = core.plugins.cloud.identity_sync_generation();
        let current = account.clone().map(|account| (account, generation));
        if current != self.binding {
            self.streams.clear();
            self.claim_retries.clear();
            self.cursors = Cursors::default();
            self.binding = current;
        }
        let checking = core.clone();
        let available = tokio::task::spawn_blocking(move || runtime(&checking).is_some())
            .await
            .unwrap_or(false);
        let Some(account) = account.filter(|_| available) else {
            self.streams.clear();
            return;
        };
        let base = format!(
            "/workspaces/{}/messaging/claude-chat-routes",
            segment(&account.workspace_id)
        );
        let raw = match core.plugins.cloud.request("GET", base, None).await {
            Ok(raw) => raw,
            Err(_) => {
                self.retry = Some(Instant::now() + Duration::from_secs(60));
                return;
            }
        };
        let Ok(routes) =
            serde_json::from_value::<Vec<Route>>(raw.get("routes").cloned().unwrap_or(Value::Null))
        else {
            return;
        };
        if routes.len() > 1_000 {
            return;
        }
        self.streams
            .retain(|id, _| routes.iter().any(|route| &route.id == id));
        for route in routes {
            self.open_route(core, &account, generation, route, send)
                .await;
        }
    }

    async fn open_route(
        &mut self,
        core: &Arc<Core>,
        account: &CloudAccount,
        generation: u64,
        route: Route,
        send: &mpsc::Sender<super::super::push::Event>,
    ) {
        if self.streams.contains_key(&route.id)
            || !route.belongs_to(account)
            || !ready(core, account, generation, &route).await
        {
            return;
        }
        match super::super::push::connect(
            core.plugins.cloud.clone(),
            account.clone(),
            generation,
            route.clone(),
            send.clone(),
        )
        .await
        {
            Ok(connection) => {
                self.streams.insert(route.id, connection);
            }
            Err(_) => {
                self.retry = Some(Instant::now() + Duration::from_secs(60));
            }
        }
    }

    async fn pushed(&mut self, core: &Arc<Core>, source: &str, event: super::super::push::Event) {
        use super::super::push::Event;
        match event {
            Event::Ready(id, generation)
            | Event::Changed(id, generation)
            | Event::Retry(id, generation) => {
                self.catch_up(core, source, id, generation).await;
            }
            Event::Closed(id, generation, status) => {
                self.closed(core, id, generation, status).await
            }
        }
    }

    async fn catch_up(&mut self, core: &Arc<Core>, source: &str, id: String, generation: u64) {
        if !self.streams.contains_key(&id)
            || generation != core.plugins.cloud.identity_sync_generation()
        {
            return;
        }
        let Some(account) = core.plugins.cloud.account() else {
            return;
        };
        let destination = NativeDestination(core.clone(), account, generation);
        // Reactivated deliveries can retain an older upstream sequence. Start
        // every pushed pass at zero; durable message-ID receipts prevent repeats.
        self.cursors.routes.insert(id.clone(), 0);
        self.claim_retries.remove(&id);
        // A finite catch-up after ready or a push; never an idle inbox read.
        for _ in 0..1_000 {
            let report = match drain_with_cursors(
                core.plugins.cloud.as_ref(),
                &destination,
                source,
                &mut self.cursors,
                Some(&id),
            )
            .await
            {
                Ok(report) => report,
                Err(_) => {
                    self.streams.remove(&id);
                    self.retry = Some(Instant::now() + Duration::from_secs(60));
                    break;
                }
            };
            let now_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as i64;
            if let Some(due) = claim_retry_deadline(&report, now_ms, Instant::now()) {
                self.claim_retries
                    .entry(id.clone())
                    .and_modify(|old| *old = (*old).min(due))
                    .or_insert(due);
            }
            if self.cursors.routes.get(&id).copied().unwrap_or(0) == 0 {
                break;
            }
        }
    }

    async fn closed(&mut self, core: &Arc<Core>, id: String, generation: u64, status: Option<u16>) {
        if generation != core.plugins.cloud.identity_sync_generation() {
            return;
        }
        if let Some(connection) = self.streams.remove(&id) {
            if status == Some(401) {
                let _ = core
                    .plugins
                    .cloud
                    .credential(Some(connection.bearer.clone()))
                    .await;
            }
        }
        self.claim_retries.remove(&id);
        // Retry a failed transport; this does not read an idle mailbox.
        self.retry = Some(Instant::now() + Duration::from_secs(60));
    }
}

pub(crate) async fn watch(core: Arc<Core>) {
    let Some(source) = core
        .store
        .read(|store| store.desktop_sync_source_id.clone())
    else {
        return;
    };
    let mut shutdown = core.shutdown_requested();
    let mut local = core.hub().subscribe();
    let (send, mut pushed) = mpsc::channel(64);
    let mut receiver = Receiver::default();
    let mut reconcile = true;
    loop {
        if *shutdown.borrow() {
            return;
        }
        if reconcile {
            reconcile = false;
            receiver.reconcile(&core, &send).await;
        }
        let retry_at = receiver
            .retry
            .unwrap_or_else(|| Instant::now() + Duration::from_secs(24 * 60 * 60));
        let claim_due = receiver.claim_retries.values().copied().min();
        let claim_at = claim_due.unwrap_or(retry_at);
        let event = tokio::select! {
            _ = shutdown.changed() => return,
            _ = tokio::time::sleep_until(retry_at), if receiver.retry.is_some() => {
                receiver.retry = None; reconcile = true; None
            },
            _ = tokio::time::sleep_until(claim_at), if claim_due.is_some() => {
                let id = receiver.claim_retries.iter().min_by_key(|(_,at)| **at).map(|(id,_)| id.clone()).unwrap();
                receiver.claim_retries.remove(&id);
                // Keep pushed catch-up work or a known receipt deadline. A
                // locally unready pass reads routing metadata, never idle mail.
                Some(super::super::push::Event::Retry(id, core.plugins.cloud.identity_sync_generation()))
            },
            event = local.recv() => {
                match event {
                    Ok(event) if event.topic == Topic::Shutdown => return,
                    Ok(event) => {
                        let current = core.plugins.cloud.account().map(|account| (account, core.plugins.cloud.identity_sync_generation()));
                        let settings = event.topic == Topic::Invalidated && event.data.get("what").and_then(Value::as_str) == Some("settings");
                        let sessions = event.topic == Topic::Invalidated && event.data.get("what").and_then(Value::as_str) == Some("sessions");
                        if current != receiver.binding || settings || (sessions && receiver.streams.is_empty()) {
                            if settings { receiver.streams.clear(); receiver.claim_retries.clear(); }
                            reconcile = true;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => { receiver.streams.clear(); reconcile = true; },
                    Err(_) => return,
                }
                None
            },
            event = pushed.recv() => event,
        };
        if let Some(event) = event {
            receiver.pushed(&core, &source, event).await;
        }
    }
}
