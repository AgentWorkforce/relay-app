//! Where Skip's sends go: only the registration `chat.act` or a push
//! checked, re-checked against the store just before sending, as the
//! signed-in person. A send refused there was certainly not sent, so its
//! receipt is dropped and it can be sent once the cause is fixed.

use super::*;

/// The address to send to for `validated`, re-read from `registrations`
/// just before sending: the one registration for the same session, still on
/// the account's workspace and at the same address. Anything else fails
/// closed, so a send never reaches another agent that shares the name.
pub(super) fn recheck_address(
    validated: &Registration,
    registrations: &[Registration],
    cloud: Option<&CloudWorkspace>,
    machine_prefix: &str,
) -> Result<String, RpcError> {
    let key = validated.target.key();
    let mut matching = registrations.iter().filter(|r| r.target.key() == key);
    let (current, again) = (matching.next(), matching.next());
    let Some(current) = current else {
        return Err(RpcError::new(
            ErrorKind::NotFound,
            "This agent is no longer addressable. Enable the session in Agents before sending.",
        ));
    };
    if again.is_some() {
        return Err(RpcError::new(
            ErrorKind::Refused,
            "This session is registered more than once. Nothing was sent.",
        ));
    }
    if !belongs_to_cloud(current, cloud) {
        return Err(RpcError::new(
            ErrorKind::Refused,
            "This session belongs to a different Agent Relay workspace. Connect the account workspace in Agents before sending.",
        ));
    }
    let address = validated.direct_address(machine_prefix);
    if current.workspace_key != validated.workspace_key
        || current.base_url != validated.base_url
        || current.direct_address(machine_prefix) != address
    {
        return Err(RpcError::new(
            ErrorKind::Refused,
            "This agent changed before the message was sent. Nothing was sent.",
        ));
    }
    Ok(address)
}

impl Chat {
    /// `validated`'s address, re-checked against the store now
    /// (`recheck_address`).
    pub(super) fn recheck(&self, validated: &Registration) -> Result<String, RpcError> {
        self.core.store.read(|store| {
            recheck_address(
                validated,
                &store.registrations,
                store.cloud.as_ref(),
                &self.core.machine_prefix,
            )
        })
    }

    /// Sends `text` to `address` as the signed-in person, and only as them:
    /// after a sign-out this fails rather than falling back to this
    /// computer's test sender.
    pub(super) async fn send_as_person(
        &self,
        address: String,
        text: &str,
    ) -> Result<Option<String>, RpcError> {
        if self.core.plugins.cloud.account().is_none() {
            return Err(signed_out());
        }
        #[cfg(test)]
        super::tests::dispatched(&self.core, &address);
        let sent = self
            .core
            .send_as_person(
                &agent_relay_node::relay::links::Endpoint::Address(address),
                text,
                None,
            )
            .await?;
        Ok(sent.message_id)
    }

    /// Drops the action's `sending` receipt after the check before sending
    /// refused it, in the conversation it was proposed in.
    pub(super) fn forget_action(&self, action_id: &str, conversation: u64) -> Result<(), RpcError> {
        with_state(&self.conversation, |state| {
            state.pending_actions.remove(action_id);
            if state.conversation != conversation {
                return Ok(());
            }
            let mut saved: SavedConversation = load(&self.conversation).unwrap_or_default();
            saved.receipts.remove(action_id);
            save(&self.conversation, &saved)
        })?;
        self.core.hub.invalidated(Listing::Chat);
        Ok(())
    }

    /// Drops the push's `sending` receipt after the check before sending
    /// refused it, and answers why it did not send.
    pub(super) fn forget_push(
        &self,
        key: &str,
        epoch: u64,
        error: RpcError,
    ) -> Result<(PushOutcomeKind, Option<String>), RpcError> {
        with_state(&self.conversation, |state| {
            if state.epoch != epoch {
                return Ok(());
            }
            let Some(mut saved) = load::<SavedProjects>(&self.projects) else {
                return Ok(());
            };
            saved.receipts.remove(key);
            save(&self.projects, &saved)
        })?;
        let outcome = match error.data.kind {
            ErrorKind::NotFound => PushOutcomeKind::RegisterFailed,
            _ => PushOutcomeKind::OtherWorkspace,
        };
        Ok((outcome, Some(error.message)))
    }
}
