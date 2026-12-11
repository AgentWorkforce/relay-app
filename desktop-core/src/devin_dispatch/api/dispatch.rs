use super::*;
#[derive(Clone, Copy)]
struct Dispatch<'a> {
    account: &'a Account,
    core: &'a Arc<Core>,
    pid: i32,
    uid: u32,
    envelope: &'a Envelope,
}
impl Dispatch<'_> {
    fn run(&self) -> Result<Value, OutboundError> {
        let Self {
            account,
            core,
            pid,
            uid,
            envelope,
        } = *self;
        // A stale/ended binding cannot keep an old submitted claim looking live.
        prune(core, account);
        let initial = match current(core, account, &envelope) {
            Ok(current) => current,
            Err(error) => {
                retire_peer(core, account, uid, pid);
                return Err(error);
            }
        };
        match envelope.op.as_str() {
            "bootstrap" => return self.bootstrap(initial),
            "finish" => {
                return self.finish(initial, envelope.session.as_deref().ok_or_else(refused)?)
            }
            _ => {}
        }
        let sid = envelope.session.as_deref().ok_or_else(refused)?;
        let peer = match verify(&initial, uid, pid, &envelope) {
            Ok(peer) => peer,
            Err(error) => {
                retire_peer(core, account, uid, pid);
                return Err(error);
            }
        };
        let reg = registration(core, sid)?;
        let bound = binding(core, &envelope, &initial, peer, reg);
        let lease = account
            .devin_dispatch
            .lease(bound.clone())
            .map_err(|_| refused())?;
        match envelope.op.as_str() {
            "poll" => self.poll(sid, &bound, &lease),
            "submit" => self.submit(sid, &bound, &lease),
            _ => Err(refused()),
        }
    }
    fn bootstrap(&self, initial: Current) -> Result<Value, OutboundError> {
        let Self {
            pid, uid, envelope, ..
        } = *self;
        if envelope.session.is_some()
            || envelope.child.is_some()
            || envelope.ticket.is_some()
            || !initial.runtime.signed()
        {
            return Err(refused());
        }
        let expected = proof::Expected {
            helper: &initial.helper,
            arguments: &initial.arguments,
            native: &initial.runtime.native,
            runtime: &initial.runtime.executable,
        };
        proof::verify_parent(&initial.evidence, &expected, uid, pid, initial.controller)
            .ok_or_else(refused)?;
        return Ok(json!({"ready":true}));
    }
    fn finish(&self, initial: Current, sid: &str) -> Result<Value, OutboundError> {
        let Self {
            account,
            core,
            pid,
            uid,
            envelope,
        } = *self;
        // Completion can legitimately arrive after the owned child has exited.
        // Authenticate the same helper/native parent and use its immutable saved
        // child birth; this path grants no new turn or inbox read.
        if !initial.runtime.signed() {
            return Err(refused());
        }
        let expected = proof::Expected {
            helper: &initial.helper,
            arguments: &initial.arguments,
            native: &initial.runtime.native,
            runtime: &initial.runtime.executable,
        };
        let (helper, native) = proof::verify_parent(
            &initial.evidence,
            &expected,
            uid,
            pid,
            initial.controller.clone(),
        )
        .ok_or_else(refused)?;
        let lease = account
            .devin_dispatch
            .lookup(uid, pid, helper.start)
            .map_err(|_| refused())?
            .ok_or_else(refused)?;
        let original = lease.binding();
        if original.peer.helper != helper
            || original.peer.native != native
            || original.peer.controller != initial.controller
            || original.peer.child.pid != envelope.child.ok_or_else(refused)?
            || original.registration.target.id != sid
            || original.scope != crate::devin_dispatch::settings::scope(&envelope.binding)
            || original.generation
                != format!(
                    "{}-{}",
                    initial.choice.generation,
                    core.plugins.cloud.identity_sync_generation()
                )
            || registration(core, sid)? != original.registration
        {
            retire_peer(core, account, uid, pid);
            return Err(refused());
        }
        let ticket = envelope.ticket.as_deref().ok_or_else(refused)?;
        let outcome = match envelope.outcome.as_deref() {
            Some("inserted") => Delivery::Inserted,
            Some("not_submitted") => Delivery::NotSubmitted,
            Some("in_doubt") => Delivery::InDoubt,
            _ => return Err(refused()),
        };
        lease
            .finish(ticket, outcome, |active, outcome| {
                let result = match outcome {
                    Delivery::Inserted => {
                        inbox::delivered(&initial.evidence.config, &active.receipt)
                    }
                    Delivery::NotSubmitted => {
                        inbox::undelivered(&initial.evidence.config, &active.receipt)
                    }
                    Delivery::InDoubt => inbox::in_doubt(&initial.evidence.config, &active.receipt),
                };
                result.map_err(|_| control::Refused::Unavailable)
            })
            .map_err(|_| refused())?;
        return Ok(json!({"settled":true}));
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
        } = *self;
        let _poll = lease.poll().map_err(|_| refused())?;
        let until = Instant::now() + Duration::from_secs(15);
        loop {
            let fresh = current(core, account, &envelope)?;
            if !allowed(core, &fresh) || registration(core, sid)? != bound.registration {
                return Ok(json!({"offers":[]}));
            }
            if let Some(offer) = core
                .pending_devin_for(&bound.registration)
                .into_iter()
                .next()
            {
                let checked = verify(&fresh, uid, pid, &envelope)?;
                if binding(core, &envelope, &fresh, checked, bound.registration.clone()) != *bound {
                    return Err(refused());
                }
                let last = current(core, account, &envelope)?;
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
        } = *self;
        let ticket = envelope.ticket.as_deref().ok_or_else(refused)?;
        let delivery = envelope.delivery_id.as_deref().ok_or_else(refused)?;
        let digest = envelope.digest.as_deref().ok_or_else(refused)?;
        let identity = format!("{delivery}:{digest}");
        lease
            .submit(ticket, &identity, || {
                let fresh = current(core, account, &envelope)
                    .map_err(|_| control::Refused::BindingChanged)?;
                let peer = verify(&fresh, uid, pid, &envelope)
                    .map_err(|_| control::Refused::BindingChanged)?;
                if binding(
                    core,
                    &envelope,
                    &fresh,
                    peer,
                    registration(core, sid).map_err(|_| control::Refused::BindingChanged)?,
                ) != *bound
                {
                    return Err(control::Refused::BindingChanged);
                }
                // Recheck policy after the signature work, with no await before claim.
                let last = current(core, account, &envelope)
                    .map_err(|_| control::Refused::BindingChanged)?;
                if !allowed(core, &last) {
                    return Err(control::Refused::Cancelled);
                }
                let offer = core
                    .pending_devin_for(&bound.registration)
                    .into_iter()
                    .find(|o| o.delivery_id == delivery && hash(&o.text) == digest)
                    .ok_or(control::Refused::Cancelled)?;
                let who = consumer(&last, &bound)?;
                let claim = inbox::claim_exact(
                    &last.evidence.config,
                    sid,
                    &offer.message_id,
                    &offer.text,
                    &who,
                )
                .map_err(|_| control::Refused::Unavailable)?
                .ok_or(control::Refused::Cancelled)?;
                if inbox::submitted(&last.evidence.config, &claim.receipt).is_err() {
                    let _ = inbox::in_doubt(&last.evidence.config, &claim.receipt);
                    return Err(control::Refused::Unavailable);
                }
                Ok(Active {
                    receipt: claim.receipt,
                })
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
) -> Result<Value, OutboundError> {
    Dispatch {
        account,
        core,
        pid,
        uid,
        envelope: &envelope,
    }
    .run()
}
