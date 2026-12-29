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
    fn retry_after(&mut self, delay: Duration) {
        let due = Instant::now() + delay;
        self.retry = Some(self.retry.map_or(due, |old| old.min(due)));
    }

    fn local_changed(
        &mut self,
        current: Option<(CloudAccount, u64)>,
        topic: &Topic,
        data: &Value,
    ) -> bool {
        let settings = *topic == Topic::Invalidated
            && data.get("what").and_then(Value::as_str) == Some("settings");
        let sessions = *topic == Topic::Invalidated
            && data.get("what").and_then(Value::as_str) == Some("sessions");
        if settings {
            self.streams.clear();
            self.claim_retries.clear();
        }
        current != self.binding || settings || sessions
    }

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
        let Some(account) = account else {
            self.streams.clear();
            self.retry = None;
            return;
        };
        if !available {
            self.streams.clear();
            self.retry_after(Duration::from_secs(30));
            return;
        }
        let base = format!(
            "/workspaces/{}/messaging/claude-chat-routes",
            segment(&account.workspace_id)
        );
        let raw = match core.plugins.cloud.request("GET", base, None).await {
            Ok(raw) => raw,
            Err(_) => {
                self.retry_after(Duration::from_secs(60));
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
        if self.streams.contains_key(&route.id) || !route.belongs_to(account) {
            return;
        }
        if !ready(core, account, generation, &route).await {
            // Recheck local readiness and routing metadata, never an idle inbox.
            // Another healthy stream must not strand this destination.
            self.retry_after(Duration::from_secs(30));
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
                self.retry_after(Duration::from_secs(60));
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
                    self.retry_after(Duration::from_secs(60));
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
        self.retry_after(Duration::from_secs(60));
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
                        if receiver.local_changed(current, &event.topic, &event.data) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::claude_chat_delivery::{
        push::Connection,
        tests::{route, Cloud},
    };
    use agent_relay_node::relay::{
        daemon::{Config, Plugins},
        delivery::DeliveryTiming,
        paths::CorePaths,
        push::PushTiming,
    };
    use std::collections::BTreeMap;

    fn core(cloud: Arc<Cloud>) -> (tempfile::TempDir, Arc<Core>) {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().to_path_buf();
        let config = Config {
            paths: CorePaths::for_socket(home.join("core.sock")).unwrap(),
            home: home.clone(),
            app_data_dir: home.join("app-data"),
            env: BTreeMap::new(),
            version: "test".into(),
            host_name: "Test Desk.local".into(),
            rediscover_every: Duration::from_secs(3600),
            push_timing: PushTiming::default(),
            delivery_timing: DeliveryTiming::default(),
        };
        let (core, _) = Core::with_plugins(
            config,
            Plugins {
                cloud,
                ..Plugins::default()
            },
        );
        (temp, core)
    }

    #[tokio::test(start_paused = true)]
    async fn an_unready_route_retries_with_another_stream_open_without_reading_inboxes() {
        let cloud = Cloud::new(vec![]);
        let account = cloud.account().unwrap();
        let (_temp, core) = core(cloud.clone());
        let mut receiver = Receiver::default();
        receiver
            .streams
            .insert("healthy".into(), Connection::fixture());
        let (send, _receive) = mpsc::channel(4);
        let before = Instant::now();
        receiver
            .open_route(
                &core,
                &account,
                0,
                serde_json::from_value(route()).unwrap(),
                &send,
            )
            .await;
        assert!(receiver.streams.contains_key("healthy"));
        assert_eq!(receiver.retry, Some(before + Duration::from_secs(30)));
        assert!(cloud.calls.lock().unwrap().is_empty());
        tokio::time::advance(Duration::from_secs(30)).await;
        assert!(receiver.retry.unwrap() <= Instant::now());
    }

    #[test]
    fn session_changes_reconcile_while_preserving_an_existing_stream() {
        let mut receiver = Receiver::default();
        receiver
            .streams
            .insert("healthy".into(), Connection::fixture());
        assert!(!receiver.local_changed(None, &Topic::Invalidated, &json!({"what":"other"})));
        assert!(receiver.local_changed(None, &Topic::Invalidated, &json!({"what":"sessions"})));
        assert!(receiver.streams.contains_key("healthy"));
        assert!(receiver.local_changed(None, &Topic::Invalidated, &json!({"what":"settings"})));
        assert!(receiver.streams.is_empty());
    }

    #[tokio::test]
    async fn unavailable_runtime_retries_metadata_but_sign_out_stops_the_timer() {
        let cloud = Cloud::new(vec![]);
        let (_temp, core) = core(cloud.clone());
        let mut receiver = Receiver::default();
        let (send, _receive) = mpsc::channel(4);
        receiver.reconcile(&core, &send).await;
        assert!(receiver.retry.is_some());
        assert!(cloud.calls.lock().unwrap().is_empty());
        // A signed-out cloud must not leave a background retry running.
        *cloud.account.lock().unwrap() = None;
        receiver.reconcile(&core, &send).await;
        assert!(receiver.retry.is_none());
    }
}
