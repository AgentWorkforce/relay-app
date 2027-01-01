use super::super::evidence::Witness;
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
}

struct Matched {
    session: DiscoveredSession,
    candidate: Candidate,
    witness: Witness,
}

impl Verification {
    fn new(runtime: &Runtime, pending: &Pending) -> Option<Self> {
        let core = runtime.core.upgrade()?;
        let taken = runtime
            .registry
            .take_for_verification(
                &pending.digest,
                pending.connection.clone(),
                &pending.scope,
                Instant::now(),
            )
            .ok()?;
        let (login, provider) = runtime.selection.lock().ok().and_then(|slot| {
            let selected = slot.as_ref()?;
            Some((selected.login.clone(), selected.provider.clone()))
        })?;
        let account = core.plugins.cloud.account()?;
        let binding = crate::mcp_settings::Binding {
            site_url: account.site_url,
            workspace_id: account.workspace_id,
            account_id: account.user_id?,
        };
        let expected = expected(&core, &binding)?;
        Some(Self {
            core,
            taken: Arc::new(taken),
            login,
            provider,
            binding,
            expected,
            peer: pending.peer,
            deadline: pending.issued_at + BUDGET,
        })
    }

    fn current(&self) -> bool {
        scope(&self.core, &self.provider).is_some_and(|scope| {
            peer_live(&self.peer)
                && Instant::now() < self.deadline
                && self.taken.is_current(&scope, Instant::now())
        })
    }

    async fn read_candidate(
        &self,
        candidate: &Candidate,
        digest: [u8; 32],
    ) -> Result<Option<Matched>, ()> {
        if !self.current() || !registration_current(&self.core, candidate) {
            return Err(());
        }
        // Source discovery runs outside the store lock, on the blocking actor.
        let session = self
            .core
            .plugins
            .sessions
            .find_session(&candidate.target)
            .filter(|s| s.live)
            .ok_or(())?;
        if !registration_current(&self.core, candidate) {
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
        .map_err(|_| ())?
        .map_err(|_| ())?
        .map_err(|_| ())?;
        if !self.current() || !registration_current(&self.core, candidate) {
            return Err(());
        }
        match result {
            Witnessed::Found(witness) => Ok(Some(Matched {
                session,
                candidate: candidate.clone(),
                witness,
            })),
            Witnessed::Waiting => Ok(None),
            Witnessed::Incomplete => Err(()),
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
        self.verify_operation(&pending, candidates).await;
        if let Some(journal) = &self.journal {
            // Only changes Pending: known dispatch/results cannot be overwritten.
            let _ = journal.terminal_no_dispatch(pending.digest, "unavailable", now_ms());
        }
        self.registry.complete(&pending.digest);
    }

    async fn verify_operation(&self, pending: &Pending, candidates: Vec<Candidate>) {
        let Some(verification) = Verification::new(self, pending) else {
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
        let Some(journal) = &self.journal else { return };
        let core = verification.core.clone();
        let Some(outbound) = self.outbound(&core) else {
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
        let proof = verification.proof(&matched, key.clone());
        if proof.current_session(&core, &request, &key).is_err() {
            proof.0.trace.log(&digest);
            return;
        }
        if journal
            .begin_dispatch(digest, &matched.witness, now_ms())
            .is_err()
        {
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
