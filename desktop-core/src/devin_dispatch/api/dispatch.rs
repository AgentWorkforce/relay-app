use super::*;
#[derive(Clone, Copy)]
struct Dispatch<'a> {
    account: &'a Account,
    core: &'a Arc<Core>,
    pid: i32,
    uid: u32,
    envelope: &'a Envelope,
    host: &'a dyn Host,
}
impl Dispatch<'_> {
    fn run(&self) -> Result<Value, OutboundError> {
        let Self {
            account,
            core,
            pid,
            uid,
            envelope,
            ..
        } = *self;
        // Receipt authority belongs to the original lease even when current
        // account/setup/cloud generations have changed. It grants no new work.
        if matches!(envelope.op.as_str(), "finish" | "written" | "defer") {
            return self.receipt();
        }
        prune_with(core, account, self.host);
        let initial = current(core, account, envelope, self.host)?;
        if envelope.op == "bootstrap" {
            return self.bootstrap(initial);
        }
        let sid = envelope.session.as_deref().ok_or_else(refused)?;
        let peer = verify(&initial, uid, pid, envelope)?;
        let reg = registration(core, sid)?;
        let bound = binding(core, envelope, &initial, peer, reg);
        let lease = account
            .devin_dispatch
            .lease(bound.clone())
            .map_err(|_| refused())?;
        match envelope.op.as_str() {
            "poll" => self.poll(sid, &bound, &lease),
            "submit" => self.submit(sid, &bound, &lease),
            "begin_write" => self.begin_write(&bound, &lease),
            _ => Err(refused()),
        }
    }

    fn bootstrap(&self, initial: Current) -> Result<Value, OutboundError> {
        let Self {
            pid, uid, envelope, ..
        } = *self;
        if envelope.session.is_some() || envelope.child.is_some() || envelope.ticket.is_some() {
            return Err(refused());
        }
        let expected = proof::Expected {
            helper: &initial.helper,
            arguments: &initial.arguments,
            native: &initial.runtime.native,
            runtime: &initial.runtime.executable,
        };
        proof::verify_parent(
            initial.evidence.as_ref(),
            &expected,
            uid,
            pid,
            initial.controller,
        )
        .ok_or_else(refused)?;
        if !self.host.static_signed(&initial.runtime) {
            return Err(refused());
        }
        return Ok(json!({"ready":true}));
    }
    fn receipt_lease(
        &self,
    ) -> Result<(control::Lease<Registration, Active>, DevinConfig), OutboundError> {
        let Self {
            account,
            core,
            pid,
            uid,
            envelope,
            host,
        } = *self;
        let config = DevinConfig::from_env(
            &|key| core.config().env.get(key).cloned(),
            &core.config().home,
        );
        let evidence = host.evidence(&config);
        let helper = evidence
            .process(pid)
            .filter(|p| p.uid == uid)
            .ok_or_else(refused)?;
        let lease = account
            .devin_dispatch
            .lookup(uid, pid, helper.start)
            .map_err(|_| refused())?
            .ok_or_else(refused)?;
        let original = lease.binding();
        let expected = proof::Expected {
            helper: &original.helper_image,
            arguments: &original.arguments,
            native: &original.native_image,
            runtime: &original.runtime_image,
        };
        let controller = evidence
            .process(std::process::id() as i32)
            .ok_or_else(refused)?;
        let (helper, native) =
            proof::verify_parent(evidence.as_ref(), &expected, uid, pid, controller.clone())
                .ok_or_else(refused)?;
        if original.peer.helper != helper
            || original.peer.native != native
            || original.peer.controller != controller
            || original.peer.child.pid != envelope.child.ok_or_else(refused)?
            || Some(original.registration.target.id.as_str()) != envelope.session.as_deref()
            || original.scope != super::super::settings::scope(&envelope.binding)
            || original
                .generation
                .rsplit_once('-')
                .map(|(generation, _)| generation)
                != Some(envelope.generation.as_str())
        {
            return Err(refused());
        }
        Ok((lease, config))
    }
    fn receipt(&self) -> Result<Value, OutboundError> {
        let (lease, config) = self.receipt_lease()?;
        let envelope = self.envelope;
        let ticket = envelope.ticket.as_deref().ok_or_else(refused)?;
        match envelope.op.as_str() {
            "defer" => {
                lease
                    .defer(ticket, |active| {
                        self.core
                            .defer_devin_offer(
                                &lease.binding().registration,
                                &active.delivery_id,
                                &active.message_id,
                                &active.text,
                                &active.receipt,
                            )
                            .map_err(|_| control::Refused::Unavailable)
                    })
                    .map_err(|_| refused())?;
                Ok(json!({"deferred":true}))
            }
            "written" => {
                lease.written(ticket).map_err(|_| refused())?;
                Ok(json!({"written":true}))
            }
            "finish" => {
                let outcome = match envelope.outcome.as_deref() {
                    Some("inserted") => Delivery::Inserted,
                    Some("not_submitted") => Delivery::NotSubmitted,
                    Some("in_doubt") => Delivery::InDoubt,
                    _ => return Err(refused()),
                };
                if outcome == Delivery::NotSubmitted {
                    lease
                        .defer(ticket, |active| {
                            self.core
                                .defer_devin_offer(
                                    &lease.binding().registration,
                                    &active.delivery_id,
                                    &active.message_id,
                                    &active.text,
                                    &active.receipt,
                                )
                                .map_err(|_| control::Refused::Unavailable)
                        })
                        .map_err(|_| refused())?;
                } else {
                    lease
                        .finish(ticket, outcome, |active, outcome| {
                            let result = match outcome {
                                Delivery::Inserted => inbox::delivered(&config, &active.receipt),
                                Delivery::InDoubt => inbox::in_doubt(&config, &active.receipt),
                                Delivery::NotSubmitted => self.core.defer_devin_offer(
                                    &lease.binding().registration,
                                    &active.delivery_id,
                                    &active.message_id,
                                    &active.text,
                                    &active.receipt,
                                ),
                            };
                            result.map_err(|_| control::Refused::Unavailable)
                        })
                        .map_err(|_| refused())?;
                }
                Ok(json!({"settled":true}))
            }
            _ => Err(refused()),
        }
    }
    fn poll(
        &self,
        sid: &str,
        bound: &control::Binding<Registration>,
        lease: &control::Lease<Registration, Active>,
    ) -> Result<Value, OutboundError> {
        let Self {
            account,
            core,
            pid,
            uid,
            envelope,
            ..
        } = *self;
        let _poll = lease.poll().map_err(|_| refused())?;
        let until = Instant::now() + Duration::from_secs(15);
        loop {
            let fresh = current(core, account, envelope, self.host)?;
            if !account.devin_dispatch.accepts()
                || !allowed(core, &fresh)
                || registration(core, sid)? != bound.registration
            {
                return Ok(json!({"offers":[]}));
            }
            if let Some(offer) = core
                .pending_devin_for(&bound.registration)
                .into_iter()
                .next()
            {
                let checked = verify(&fresh, uid, pid, envelope)?;
                if binding(core, envelope, &fresh, checked, bound.registration.clone()) != *bound {
                    return Err(refused());
                }
                let last = current(core, account, envelope, self.host)?;
                if !allowed(core, &last) {
                    return Ok(json!({"offers":[]}));
                }
                return Ok(
                    json!({"offers":[{"delivery_id":offer.delivery_id,"message_id":offer.message_id,"text":offer.text}]}),
                );
            }
            if Instant::now() >= until {
                return Ok(json!({"offers":[]}));
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }
    fn submit(
        &self,
        sid: &str,
        bound: &control::Binding<Registration>,
        lease: &control::Lease<Registration, Active>,
    ) -> Result<Value, OutboundError> {
        let Self {
            account,
            core,
            pid,
            uid,
            envelope,
            ..
        } = *self;
        let ticket = envelope.ticket.as_deref().ok_or_else(refused)?;
        let delivery = envelope.delivery_id.as_deref().ok_or_else(refused)?;
        let digest = envelope.digest.as_deref().ok_or_else(refused)?;
        let identity = format!("{delivery}:{digest}");
        lease
            .submit(ticket, &identity, || {
                let fresh = current(core, account, envelope, self.host)
                    .map_err(|_| control::Refused::BindingChanged)?;
                let peer = verify(&fresh, uid, pid, envelope)
                    .map_err(|_| control::Refused::BindingChanged)?;
                if binding(
                    core,
                    envelope,
                    &fresh,
                    peer,
                    registration(core, sid).map_err(|_| control::Refused::BindingChanged)?,
                ) != *bound
                {
                    return Err(control::Refused::BindingChanged);
                }
                let offer = core
                    .pending_devin_for(&bound.registration)
                    .into_iter()
                    .find(|o| o.delivery_id == delivery && hash(&o.text) == digest)
                    .ok_or(control::Refused::Cancelled)?;
                let who = consumer(&fresh, bound)?;
                let claim = core
                    .claim_devin_offer_if(
                        &bound.registration,
                        delivery,
                        &offer.message_id,
                        &offer.text,
                        &who,
                        || {
                            policy_current(
                                core,
                                account,
                                envelope,
                                bound,
                                delivery,
                                &offer.message_id,
                                &offer.text,
                            )
                        },
                    )
                    .map_err(|_| control::Refused::Unavailable)?
                    .ok_or(control::Refused::Cancelled)?;
                Ok(Active {
                    receipt: claim.receipt,
                    delivery_id: offer.delivery_id,
                    message_id: offer.message_id,
                    text: offer.text,
                })
            })
            .map_err(|_| refused())?;
        Ok(json!({"reserved":true}))
    }
    fn begin_write(
        &self,
        bound: &control::Binding<Registration>,
        lease: &control::Lease<Registration, Active>,
    ) -> Result<Value, OutboundError> {
        let Self {
            account,
            core,
            pid,
            uid,
            envelope,
            ..
        } = *self;
        let ticket = envelope.ticket.as_deref().ok_or_else(refused)?;
        // Kernel and dynamic signatures precede journal acquisition. Final
        // current policy is re-read inside submitted_if after any journal wait.
        let fresh = current(core, account, envelope, self.host)?;
        let peer = verify(&fresh, uid, pid, envelope)?;
        let sid = envelope.session.as_deref().ok_or_else(refused)?;
        if binding(core, envelope, &fresh, peer, registration(core, sid)?) != *bound {
            return Err(refused());
        }
        lease
            .begin_write(ticket, |active| {
                if envelope.delivery_id.as_deref() != Some(active.delivery_id.as_str())
                    || envelope.digest.as_deref() != Some(hash(&active.text).as_str())
                {
                    return Err(control::Refused::ReceiptChanged);
                }
                inbox::submitted_if(&fresh.config, &active.receipt, || {
                    policy_current(
                        core,
                        account,
                        envelope,
                        bound,
                        &active.delivery_id,
                        &active.message_id,
                        &active.text,
                    )
                })
                .map_err(|_| control::Refused::Unavailable)
            })
            .map_err(|_| refused())?;
        Ok(json!({"submitted":true}))
    }
}
pub(super) fn run_bound(
    account: &Account,
    core: &Arc<Core>,
    pid: i32,
    uid: u32,
    envelope: Envelope,
    host: &dyn Host,
) -> Result<Value, OutboundError> {
    Dispatch {
        account,
        core,
        pid,
        uid,
        envelope: &envelope,
        host,
    }
    .run()
}
