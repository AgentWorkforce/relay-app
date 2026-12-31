use super::super::transport::Admission;
use super::diagnostic::{self, Stage};
use super::*;

impl Manager {
    async fn runtime(&self, core: &Arc<Core>) -> Arc<Runtime> {
        self.0
            .get_or_init(|| async {
                let path = core.config.app_data_dir.clone();
                let journal = tokio::task::spawn_blocking(move || Journal::open(&path))
                    .await
                    .ok()
                    .and_then(Result::ok)
                    .map(Arc::new);
                let runtime = Arc::new(Runtime {
                    core: Arc::downgrade(core),
                    registry: Arc::new(Registry::default()),
                    transport: OnceLock::new(),
                    selection: Mutex::new(None),
                    outbound: Mutex::new(None),
                    candidates: Mutex::new(HashMap::new()),
                    journal,
                    workers: Arc::new(tokio::sync::Semaphore::new(4)),
                    control_workers: Arc::new(tokio::sync::Semaphore::new(2)),
                    operations: Arc::new(tokio::sync::Semaphore::new(4)),
                    handle: tokio::runtime::Handle::current(),
                });
                let _ = runtime.transport.set(Transport::new(
                    runtime.registry.as_ref(),
                    NativeHost(Arc::downgrade(&runtime)),
                ));
                runtime
            })
            .await
            .clone()
    }

    pub fn invalidate(&self) {
        if let Some(runtime) = self.0.get() {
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
        let runtime = self.runtime(core).await;
        let control =
            value["closed"] == true || value["request"]["method"] == "notifications/cancelled";
        let peer = runtime
            .verify_peer(core, &binding, pid, uid, control)
            .await?;
        let transport = runtime
            .transport
            .get()
            .ok_or_else(|| refused_at(Stage::TransportUnavailable))?;
        let is_call = value["request"]["method"] == "tools/call";
        let send = is_call && value["request"]["params"]["name"] == TOOL;
        let status = is_call && value["request"]["params"]["name"] == STATUS_TOOL;
        // Reserve the immutable call and its cancellation fence BEFORE any
        // provider await. No model-supplied sender is accepted by this ticket.
        let admission = if send {
            match transport.reserve_call(peer.incarnation(), &value["request"], Instant::now()) {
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
        let _lease = runtime.capture(core, admission.as_ref())?;
        if send || status {
            runtime
                .select(core, &binding, admission.as_ref().map(Admission::guard))
                .await?;
        }
        let answer = runtime
            .reply(peer.incarnation(), request.body.clone(), is_call, admission)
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
    ) -> Result<peer::Verified, OutboundError> {
        let core = core.clone();
        let binding = binding.clone();
        let pool = if control {
            self.control_workers.clone()
        } else {
            self.workers.clone()
        };
        Self::blocking_in(pool, Instant::now() + Duration::from_secs(10), move || {
            let expected = expected(&core, &binding)?;
            peer::verify(
                &SystemProcesses::default(),
                &SystemSignatures,
                &expected,
                pid,
                uid,
            )
            .ok()
        })
        .await
        .flatten()
        .ok_or_else(|| refused_at(Stage::PeerUnavailable))
    }

    fn capture(
        self: &Arc<Self>,
        core: &Core,
        admission: Option<&Admission>,
    ) -> Result<Option<CandidateLease>, OutboundError> {
        let Some(admission) = admission else {
            return Ok(None);
        };
        let captured = candidates(core);
        if captured.is_empty() || captured.len() > MAX_CANDIDATES {
            return Err(refused_at(Stage::CandidatesUnavailable));
        }
        self.candidates
            .lock()
            .map_err(|_| refused_at(Stage::CandidatesUnavailable))?
            .insert(admission.reservation_id(), captured);
        Ok(Some(CandidateLease {
            runtime: self.clone(),
            reservation: admission.reservation_id(),
        }))
    }

    async fn select(
        &self,
        core: &Arc<Core>,
        binding: &crate::mcp_settings::Binding,
        guard: Option<super::super::registry::Reservation>,
    ) -> Result<(), OutboundError> {
        let core = core.clone();
        let binding = binding.clone();
        let selection = self
            .blocking(Instant::now() + Duration::from_secs(10), move || {
                if guard
                    .as_ref()
                    .is_some_and(|g| !g.is_current(Instant::now()))
                {
                    diagnostic::log(Stage::AdmissionUnavailable);
                    return None;
                }
                let login = Arc::new(diagnostic::required(login(&core), Stage::LoginUnavailable)?);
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
            })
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
            self.registry.invalidate();
        }
        *slot = Some(selection);
        Ok(())
    }

    async fn reply(
        self: &Arc<Self>,
        incarnation: peer::Incarnation,
        body: Vec<u8>,
        is_call: bool,
        admission: Option<Admission>,
    ) -> Result<Value, OutboundError> {
        // Control frames only mutate in-memory fences, outside request capacity.
        if !is_call {
            return self
                .transport
                .get()
                .ok_or_else(|| refused_at(Stage::TransportUnavailable))?
                .handle(incarnation, &body, Instant::now())
                .map(|v| v.unwrap_or(Value::Null))
                .map_err(|_| refused_at(Stage::TransportUnavailable));
        }
        let runtime = self.clone();
        self.blocking(Instant::now() + Duration::from_secs(10), move || {
            let transport = runtime.transport.get()?;
            transport.retain_live(|incarnation| {
                use agent_relay_node::relay::process::ProcessTable;
                SystemProcesses::default()
                    .process(incarnation.helper.0)
                    .is_some_and(|p| p.start == incarnation.helper.1)
            });
            let handled = match admission {
                Some(admission) => {
                    transport.handle_reserved(incarnation, &body, Instant::now(), admission)
                }
                None => transport.handle(incarnation, &body, Instant::now()),
            };
            handled.ok().map(|v| v.unwrap_or(Value::Null))
        })
        .await
        .flatten()
        .ok_or_else(|| refused_at(Stage::TransportUnavailable))
    }
}
