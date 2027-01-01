use super::super::transport::Admission;
use super::diagnostic::{self, Stage};
use super::*;

impl Manager {
    async fn runtime(&self, core: &Arc<Core>, deadline: Instant) -> Option<Arc<Runtime>> {
        self.runtime_with(core, deadline, |path| {
            Journal::open(&path).ok().map(Arc::new)
        })
        .await
    }

    async fn runtime_with(
        &self,
        core: &Arc<Core>,
        deadline: Instant,
        open: impl FnOnce(std::path::PathBuf) -> Option<Arc<Journal>> + Send + 'static,
    ) -> Option<Arc<Runtime>> {
        // Starting initialization itself never awaits. Each Manager opens its
        // journal once, even if every waiting request times out or is dropped.
        let mut ready = self
            .0
            .get_or_init(|| {
                let (publish, ready) = tokio::sync::watch::channel(None);
                let path = core.config.app_data_dir.clone();
                let core = Arc::downgrade(core);
                let handle = tokio::runtime::Handle::current();
                let work_handle = handle.clone();
                handle.spawn(async move {
                    let journal = tokio::task::spawn_blocking(move || open(path))
                        .await
                        .ok()
                        .flatten();
                    let runtime = Arc::new(Runtime {
                        core,
                        registry: Arc::new(Registry::default()),
                        transport: OnceLock::new(),
                        selection: Mutex::new(None),
                        outbound: Mutex::new(None),
                        candidates: Mutex::new(HashMap::new()),
                        journal,
                        workers: Arc::new(tokio::sync::Semaphore::new(4)),
                        control_workers: Arc::new(tokio::sync::Semaphore::new(2)),
                        operations: Arc::new(tokio::sync::Semaphore::new(4)),
                        handle: work_handle,
                    });
                    let _ = runtime.transport.set(Transport::new(
                        runtime.registry.as_ref(),
                        NativeHost(Arc::downgrade(&runtime)),
                    ));
                    let _ = publish.send(Some(runtime));
                });
                ready
            })
            .clone();
        loop {
            if let Some(runtime) = ready.borrow().clone() {
                return Some(runtime);
            }
            tokio::time::timeout_at(deadline.into(), ready.changed())
                .await
                .ok()?
                .ok()?;
        }
    }

    pub fn invalidate(&self) {
        if let Some(runtime) = self.0.get().and_then(|ready| ready.borrow().clone()) {
            runtime.registry.invalidate();
            if let Some(transport) = runtime.transport.get() {
                transport.invalidate();
            }
            if let Ok(mut selection) = runtime.selection.lock() {
                *selection = None;
            }
            if let Ok(mut outbound) = runtime.outbound.lock() {
                *outbound = None;
            }
            if let Ok(mut candidates) = runtime.candidates.lock() {
                candidates.clear();
            }
        }
    }

    pub async fn route(
        &self,
        outbound: &Outbound,
        pid: i32,
        uid: u32,
        request: &Request,
    ) -> Result<Value, OutboundError> {
        let queue = QueueGate::new(Instant::now() + QUEUE_BUDGET);
        // This guard stays outside every detached blocking closure. Dropping
        // the HTTP route, including timeout, cancels its shared reservation.
        let mut lifetime = queue.cancel_on_drop();
        let answer = tokio::time::timeout_at(
            queue.deadline().into(),
            self.route_before(outbound, pid, uid, request, &queue),
        )
        .await;
        if answer.is_err() {
            diagnostic::log(Stage::AdmissionUnavailable);
        }
        let answer = queue_answer(answer.ok());
        if answer.is_ok() {
            lifetime.disarm();
        }
        answer
    }

    async fn route_before(
        &self,
        outbound: &Outbound,
        pid: i32,
        uid: u32,
        request: &Request,
        queue: &QueueGate,
    ) -> Result<Value, OutboundError> {
        let core = &outbound.core;
        if uid != agent_relay_node::relay::peer::current_uid() || request.body.len() > 1 << 20 {
            return Err(refused_at(Stage::EnvelopeUnavailable));
        }
        let value: Value = serde_json::from_slice(&request.body)
            .map_err(|_| refused_at(Stage::EnvelopeUnavailable))?;
        let binding: crate::mcp_settings::Binding =
            serde_json::from_value(value["binding"].clone())
                .map_err(|_| refused_at(Stage::BindingUnavailable))?;
        if !crate::copilot_dispatch::binding_current(core, &binding) {
            return Err(refused_at(Stage::BindingUnavailable));
        }
        let runtime = self
            .runtime(core, queue.deadline())
            .await
            .ok_or_else(|| refused_at(Stage::JournalUnavailable))?;
        let control =
            value["closed"] == true || value["request"]["method"] == "notifications/cancelled";
        let peer = runtime
            .verify_peer(
                core,
                &binding,
                pid,
                uid,
                control,
                diagnostic::PeerMethod::of(&value),
                queue.deadline(),
            )
            .await?;
        let transport = runtime
            .transport
            .get()
            .ok_or_else(|| refused_at(Stage::TransportUnavailable))?;
        let method = value["request"]["method"].as_str().unwrap_or_default();
        let is_call = method == "tools/call";
        let send = is_call && value["request"]["params"]["name"] == TOOL;
        let status = is_call && value["request"]["params"]["name"] == STATUS_TOOL;
        // Reserve the immutable call and its cancellation fence BEFORE any
        // provider await. No model-supplied sender is accepted by this ticket.
        let admission = if send {
            match transport.reserve_call_with_queue(
                peer.incarnation(),
                &value["request"],
                Instant::now(),
                Some(queue.clone()),
            ) {
                Ok(admission) => Some(admission),
                Err(response) => {
                    return Ok(identify_origin(
                        response,
                        &binding.site_url,
                        &binding.workspace_id,
                    ))
                }
            }
        } else {
            None
        };
        let _lease = runtime
            .capture(core, admission.as_ref(), queue.deadline())
            .await?;
        if send || status {
            runtime
                .select(
                    core,
                    &binding,
                    admission.as_ref().map(Admission::guard),
                    queue.deadline(),
                )
                .await?;
        }
        let answer = runtime
            .reply(
                peer.incarnation(),
                request.body.clone(),
                method,
                admission,
                queue.deadline(),
            )
            .await?;
        Ok(identify_origin(
            answer,
            &binding.site_url,
            &binding.workspace_id,
        ))
    }
}

impl Runtime {
    async fn verify_peer(
        &self,
        core: &Arc<Core>,
        binding: &crate::mcp_settings::Binding,
        pid: i32,
        uid: u32,
        control: bool,
        method: diagnostic::PeerMethod,
        deadline: Instant,
    ) -> Result<peer::Verified, OutboundError> {
        let core = core.clone();
        let binding = binding.clone();
        let pool = if control {
            self.control_workers.clone()
        } else {
            self.workers.clone()
        };
        diagnostic::verify_peer(
            pool,
            deadline.min(Instant::now() + Duration::from_secs(10)),
            pid,
            method,
            move |progress| {
                let expected = expected(&core, &binding)
                    .ok_or(diagnostic::PeerOutcome::ExpectedUnavailable)?;
                progress.verifying();
                peer::verify(
                    &SystemProcesses::default(),
                    &SystemSignatures,
                    &expected,
                    pid,
                    uid,
                )
                .map_err(diagnostic::PeerOutcome::from)
            },
        )
        .await
        .ok_or_else(|| refused_at(Stage::PeerUnavailable))
    }

    async fn capture(
        self: &Arc<Self>,
        core: &Arc<Core>,
        admission: Option<&Admission>,
        deadline: Instant,
    ) -> Result<Option<CandidateLease>, OutboundError> {
        let Some(admission) = admission else {
            return Ok(None);
        };
        let guard = admission.guard();
        let reservation = admission.reservation_id();
        let core = core.clone();
        let runtime = self.clone();
        self.blocking(deadline, move || {
            let captured = candidates(&core);
            if !guard.is_current(Instant::now())
                || captured.is_empty()
                || captured.len() > MAX_CANDIDATES
            {
                return None;
            }
            let mut entries = runtime.candidates.lock().ok()?;
            if !guard.is_current(Instant::now()) {
                return None;
            }
            entries.insert(reservation, captured);
            drop(entries);
            Some(CandidateLease {
                runtime,
                reservation,
            })
        })
        .await
        .flatten()
        .map(Some)
        .ok_or_else(|| refused_at(Stage::CandidatesUnavailable))
    }

    async fn select(
        &self,
        core: &Arc<Core>,
        binding: &crate::mcp_settings::Binding,
        guard: Option<super::super::registry::Reservation>,
        deadline: Instant,
    ) -> Result<(), OutboundError> {
        let core = core.clone();
        let binding = binding.clone();
        let transition_guard = guard.clone();
        let selection = self
            .blocking(
                deadline.min(Instant::now() + Duration::from_secs(10)),
                move || {
                    if guard
                        .as_ref()
                        .is_some_and(|g| !g.is_current(Instant::now()))
                    {
                        diagnostic::log(Stage::AdmissionUnavailable);
                        return None;
                    }
                    let login =
                        Arc::new(diagnostic::required(login(&core), Stage::LoginUnavailable)?);
                    let provider = reader(&core)
                        .profile(login.as_ref())
                        .map_err(|reason| {
                            diagnostic::log(Stage::profile(reason));
                        })
                        .ok()?;
                    if guard
                        .as_ref()
                        .is_some_and(|g| !g.is_current(Instant::now()))
                    {
                        diagnostic::log(Stage::AdmissionUnavailable);
                        return None;
                    }
                    if !crate::copilot_dispatch::binding_current(&core, &binding) {
                        diagnostic::log(Stage::BindingUnavailable);
                        return None;
                    }
                    if scope(&core, &provider).is_none() {
                        diagnostic::log(Stage::ScopeChanged);
                        return None;
                    }
                    Some(Selection { login, provider })
                },
            )
            .await
            .ok_or_else(|| refused_at(Stage::SelectionUnavailable))?
            .ok_or_else(refused)?;
        let mut slot = self
            .selection
            .lock()
            .map_err(|_| refused_at(Stage::SelectionUnavailable))?;
        if slot
            .as_ref()
            .is_some_and(|old| old.provider != selection.provider)
        {
            if !self.registry.rotate_provider(transition_guard.as_ref()) {
                return Err(refused_at(Stage::AdmissionUnavailable));
            }
        }
        *slot = Some(selection);
        Ok(())
    }

    async fn reply(
        self: &Arc<Self>,
        incarnation: peer::Incarnation,
        body: Vec<u8>,
        method: &str,
        admission: Option<Admission>,
        deadline: Instant,
    ) -> Result<Value, OutboundError> {
        // Initialization checks process lifetimes on the bounded worker too.
        // Control frames only mutate in-memory fences, outside request capacity.
        if !matches!(method, "tools/call" | "initialize") {
            return self
                .transport
                .get()
                .ok_or_else(|| refused_at(Stage::TransportUnavailable))?
                .handle(incarnation, &body, Instant::now())
                .map(|v| v.unwrap_or(Value::Null))
                .map_err(|_| refused_at(Stage::TransportUnavailable));
        }
        let runtime = self.clone();
        let initializing = method == "initialize";
        self.blocking(
            deadline.min(Instant::now() + Duration::from_secs(10)),
            move || {
                let transport = runtime.transport.get()?;
                if !initializing {
                    transport.retain_live_peers();
                }
                let handled = match admission {
                    Some(admission) => {
                        transport.handle_reserved(incarnation, &body, Instant::now(), admission)
                    }
                    None => transport.handle(incarnation, &body, Instant::now()),
                };
                handled.ok().map(|v| v.unwrap_or(Value::Null))
            },
        )
        .await
        .flatten()
        .ok_or_else(|| refused_at(Stage::TransportUnavailable))
    }
}

// An HTTP/route error does not establish that queue commit lost the race.
// Keep definite JSON-RPC validation errors, but never turn a missing or failed
// response into a claim that no action ran.
fn queue_answer(answer: Option<Result<Value, OutboundError>>) -> Result<Value, OutboundError> {
    answer.and_then(Result::ok).ok_or_else(|| OutboundError::new(
        409, "claude_chat_native_outcome_unconfirmed",
        "Agent Relay could not confirm whether this native call was queued. Do not repeat this call.",
    ))
}

#[cfg(test)]
#[path = "deadline_tests.rs"]
mod deadline_tests;
