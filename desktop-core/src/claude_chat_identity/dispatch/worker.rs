use super::super::evidence::Witness;
use super::diagnostic::verification::{Reason, Trace};
use super::*;

struct Verification {
    core: Arc<Core>,
    taken: Arc<Taken>,
    login: Arc<crate::subscription_usage::ClaudeLogin>,
    provider: ProviderAccount,
    binding: crate::mcp_settings::Binding,
    expected: PeerExpected,
    peer: peer::Incarnation,
    deadline: Instant,
    trace: Arc<Trace>,
}

struct Matched {
    session: DiscoveredSession,
    candidate: Candidate,
    witness: Witness,
}

impl Verification {
    fn new(runtime: &Runtime, pending: &Pending, trace: Arc<Trace>) -> Option<Self> {
        let core = trace.required(runtime.core.upgrade(), Reason::CoreUnavailable)?;
        let taken = trace.required(
            runtime
                .registry
                .take_for_verification(
                    &pending.digest,
                    pending.connection.clone(),
                    &pending.scope,
                    Instant::now(),
                )
                .ok(),
            Reason::AdmissionUnavailable,
        )?;
        let (login, provider) = trace.required(
            runtime.selection.lock().ok().and_then(|slot| {
                let selected = slot.as_ref()?;
                Some((selected.login.clone(), selected.provider.clone()))
            }),
            Reason::SelectionUnavailable,
        )?;
        let account = trace.required(core.plugins.cloud.account(), Reason::AccountUnavailable)?;
        let binding = crate::mcp_settings::Binding {
            site_url: account.site_url,
            workspace_id: account.workspace_id,
            account_id: trace.required(account.user_id, Reason::AccountUserUnavailable)?,
        };
        let expected =
            trace.required(expected(&core, &binding), Reason::ExpectedHelperUnavailable)?;
        Some(Self {
            core,
            taken: Arc::new(taken),
            login,
            provider,
            binding,
            expected,
            peer: pending.peer,
            deadline: pending.issued_at + BUDGET,
            trace,
        })
    }

    fn current(&self) -> bool {
        self.trace
            .required(scope(&self.core, &self.provider), Reason::ScopeUnavailable)
            .is_some_and(|scope| {
                self.trace.check(peer_live(&self.peer), Reason::PeerNotLive)
                    && self
                        .trace
                        .check(Instant::now() < self.deadline, Reason::VerificationExpired)
                    && self
                        .taken
                        .check_current(&scope, Instant::now(), false)
                        .map_err(|reason| self.trace.record(Reason::Taken(reason)))
                        .is_ok()
            })
    }

    async fn read_candidate(
        &self,
        candidate: &Candidate,
        digest: [u8; 32],
    ) -> Result<Option<Matched>, ()> {
        if !self.current()
            || !self.trace.check(
                registration_current(&self.core, candidate),
                Reason::RegistrationChanged,
            )
        {
            return Err(());
        }
        // Source discovery runs outside the store lock, on the blocking actor.
        let session = self
            .trace
            .required(
                self.core
                    .plugins
                    .sessions
                    .find_session(&candidate.target)
                    .filter(|s| s.live),
                Reason::SessionAbsentOrNotLive,
            )
            .ok_or(())?;
        if !self.trace.check(
            registration_current(&self.core, candidate),
            Reason::RegistrationChanged,
        ) {
            return Err(());
        }
        let login = self.login.clone();
        let provider = self.provider.clone();
        let target = candidate.target.id.clone();
        let tool = self.taken.call.native_tool.clone();
        let arguments = self.taken.call.arguments.clone();
        let reader = witness_reader(
            &self.core,
            &self.provider,
            &self.taken,
            self.peer,
            self.deadline,
        );
        let read = tokio::task::spawn_blocking(move || {
            reader.witness(
                login.as_ref(),
                &provider,
                &Expected {
                    session: &target,
                    native_tool: &tool,
                    arguments: &arguments,
                    receipt_digest: digest,
                },
            )
        });
        let result = tokio::time::timeout(
            self.deadline.saturating_duration_since(Instant::now()),
            read,
        )
        .await
        .map_err(|_| self.trace.record(Reason::WitnessTimeout))?
        .map_err(|_| self.trace.record(Reason::WitnessJoinFailed))?
        .map_err(|refusal| {
            self.trace
                .record(Reason::Provider(diagnostic::Stage::profile(refusal)))
        })?;
        if !self.current()
            || !self.trace.check(
                registration_current(&self.core, candidate),
                Reason::RegistrationChanged,
            )
        {
            return Err(());
        }
        match result {
            Witnessed::Found(witness) => Ok(Some(Matched {
                session,
                candidate: candidate.clone(),
                witness,
            })),
            Witnessed::Waiting => Ok(None),
            Witnessed::Incomplete => {
                self.trace.record(Reason::WitnessIncomplete);
                Err(())
            }
        }
    }

    async fn unique(
        &self,
        candidates: &[Candidate],
        digest: [u8; 32],
    ) -> Result<Option<Matched>, ()> {
        let mut found = None;
        for candidate in candidates {
            if let Some(matched) = self.read_candidate(candidate, digest).await? {
                if found.is_some() {
                    self.trace.record(Reason::Ambiguous);
                    return Err(());
                }
                found = Some(matched);
            }
        }
        Ok(found)
    }

    fn proof(self, matched: &Matched, key: String) -> Proof {
        Proof(Arc::new(VerifiedCall {
            taken: self.taken,
            provider: self.provider,
            expected: self.expected,
            binding: self.binding,
            peer: self.peer,
            session: matched.session.clone(),
            candidate: matched.candidate.clone(),
            key,
            trace: diagnostic::proof::Trace::default(),
        }))
    }
}

impl Runtime {
    // This whole actor runs on a bounded blocking thread. Its async portions
    // yield for network/timers, without moving synchronous work onto Tokio workers.
    pub(super) async fn verify_and_send(
        self: Arc<Self>,
        pending: Pending,
        candidates: Vec<Candidate>,
    ) {
        let trace = Arc::new(Trace::default());
        self.verify_operation(&pending, candidates, trace.clone())
            .await;
        trace.log(&pending.digest);
        if let Some(journal) = &self.journal {
            // Only changes Pending: known dispatch/results cannot be overwritten.
            let _ = journal.terminal_no_dispatch(pending.digest, "unavailable", now_ms());
        }
        self.registry.complete(&pending.digest);
    }

    async fn verify_operation(
        &self,
        pending: &Pending,
        candidates: Vec<Candidate>,
        trace: Arc<Trace>,
    ) {
        let Some(verification) = Verification::new(self, pending, trace) else {
            return;
        };
        while verification.current() {
            match verification.unique(&candidates, pending.digest).await {
                Ok(Some(matched)) => {
                    self.dispatch_known(pending.digest, verification, matched)
                        .await;
                    return;
                }
                Ok(None) => tokio::time::sleep(Duration::from_millis(350)).await,
                Err(()) => return, // incomplete/ambiguous reads never choose a sender
            }
        }
    }

    async fn dispatch_known(&self, digest: [u8; 32], verification: Verification, matched: Matched) {
        let Some(journal) = &self.journal else {
            verification.trace.record(Reason::JournalUnavailable);
            return;
        };
        let core = verification.core.clone();
        let Some(outbound) = self.outbound(&core) else {
            verification.trace.record(Reason::OutboundUnavailable);
            return;
        };
        let request = verification
            .taken
            .call
            .arguments
            .as_object()
            .cloned()
            .unwrap_or_default();
        let key = format!("native-chat-v1-{}", hex(&digest));
        let trace = verification.trace.clone();
        let proof = verification.proof(&matched, key.clone());
        if proof.current_session(&core, &request, &key).is_err() {
            proof.0.trace.log(&digest);
            return;
        }
        if journal
            .begin_dispatch(digest, &matched.witness, now_ms())
            .is_err()
        {
            trace.record(Reason::DispatchCommitRefused);
            return;
        }
        let answer = outbound
            .send_verified_native(proof.clone(), &request, key)
            .await;
        let result = match answer {
            Ok(value) => json!({"state":"completed", "from":value["from"],
                "message_id":value["message_id"], "to":value["to"]}),
            Err(error) => {
                diagnostic::send_error(&error, &digest);
                proof.0.trace.log(&digest);
                json!({"state":"unconfirmed"})
            }
        };
        // Persist the known result independently of the original verification TTL.
        if journal.record_result(digest, &result, now_ms()).is_err() {
            return;
        }
        Self::deliver_notice(&core, &proof, journal, digest, &matched.session).await;
    }

    async fn deliver_notice(
        core: &Core,
        proof: &Proof,
        journal: &Journal,
        digest: [u8; 32],
        session: &DiscoveredSession,
    ) {
        use agent_relay_node::relay::inject::InjectOutcome;
        if proof.completion_session(core).is_err() {
            proof.0.trace.log(&digest);
            return;
        }
        let Ok(attempt) = journal.begin_notice(digest, now_ms()) else {
            return;
        };
        // This pinned Claude adapter does not certify non-submission: even its
        // Retry variant can mean an accepted turn with a lost CLI receipt.
        // Retain every uncertain outcome for read-only recovery, without replay.
        let outcome = if proof.completion_session(core).is_ok() {
            core.plugins
                .injector
                .inject(&session.target, attempt.key(), attempt.text())
        } else {
            proof.0.trace.log(&digest);
            InjectOutcome::Refused("native authority changed".into())
        };
        let _ = journal.settle_notice(attempt, &outcome, now_ms());
    }
}
