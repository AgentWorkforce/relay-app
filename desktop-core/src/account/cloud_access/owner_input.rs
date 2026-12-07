//! `CloudAccess::attest_owner_input` for `Account`: asks Cloud, as the
//! signed-in person, whether one still-pending message comes from an
//! owner-operated bot of this exact owner, bound to this exact recipient
//! agent and native session (Cloud's owner-input attestation, cloud #6965
//! @50333f061, `docs/owner-input-attestation.md`).
//!
//! Every outcome is classified into the core's typed `OwnerInputVerdict`
//! (relay #2357, merged as 0a38478; #2366 at 54d83f1 also consults it for
//! managed Claude conversations) and handed to the core unchanged. The
//! mapping is the core author's (relay #2357), and everything but `Verified`
//! fails closed:
//! - `Verified`: a 200 `owner_bot` whose six binding fields match the request
//!   and whose expiry is in the future and no more than 60 s away.
//! - `NotOwner`: a 200 `not_owner_bot`, which makes the sender an ordinary peer.
//! - `Refused`: an explicit 200 `refused`, a 401 (after the one renewal) or
//!   403 (including gate-only), being signed out, or a binding this adapter
//!   will not send.
//! - `Unavailable`: anything else that establishes no verdict. That covers a
//!   signed-in account whose identity has not loaded yet, a malformed body,
//!   an unknown verdict, a positive answer whose proof, binding or expiry
//!   this request cannot use, any 2xx other than 200, a 400, a 404, a 408,
//!   a 429, a 5xx, any other non-2xx status and a transport failure.
//! - `Unsupported`: never produced here. It means an adapter that
//!   deliberately classifies nothing, which is known separately and not
//!   inferred from a 404.
//!
//! Nothing is cached, so a revocation applies to the next call. The call
//! only asks for a verdict and sends no message, so a retry (the core asks
//! again for a pinned delivery) never re-sends anything. Names, hostnames
//! and labels are never sent or consulted, only the immutable ids the core
//! supplies.

use crate::account::Account;
use agent_relay_node::relay::cloud_session::{
    segment, CloudAccess, CloudAccount, CloudError, OwnerInputAttestation, OwnerInputBinding,
    OwnerInputVerdict,
};
use serde_json::{json, Value};

// Cloud's wire contract: cloud #6965 @50333f061 (`docs/owner-input-attestation.md`,
// `messaging/owner-input/attest/route.ts`, `lib/messaging/owner-input.ts`).
// Everything that names the wire shape lives in this block.
mod contract {
    use super::*;

    pub const METHOD: &str = "POST";

    /// The path under `<site>/cloud/api/v1`.
    pub fn path(workspace_id: &str) -> String {
        format!(
            "/workspaces/{}/messaging/owner-input/attest",
            segment(workspace_id)
        )
    }

    /// The workspace is in the path; the person is the bearer's, and is
    /// also named so Cloud can refuse a session that is not that owner's.
    /// Exactly these five fields: Cloud rejects any other (400).
    pub fn body(binding: &OwnerInputBinding) -> Value {
        json!({
            "owner_user_id": binding.owner_user_id,
            "sender_agent_id": binding.sender_agent_id,
            "recipient_agent_id": binding.recipient_agent_id,
            "recipient_session_id": binding.session_id,
            "message_id": binding.message_id,
        })
    }

    /// The only positive verdict; carries `binding` and `expires_at`.
    pub const OWNER_BOT: &str = "owner_bot";
    /// An ordinary peer: the sender has no current or historical owner root.
    pub const NOT_OWNER_BOT: &str = "not_owner_bot";
    /// A definitive refusal of owner input for this binding.
    pub const REFUSED: &str = "refused";

    /// `answer.verdict`, if it is a string.
    pub fn verdict(answer: &Value) -> Option<&str> {
        answer.get("verdict")?.as_str()
    }

    /// The binding a positive `answer` names (its session as `session_id`,
    /// unlike the request's `recipient_session_id`) and its expiry in ms,
    /// or `None` for an answer missing or garbling any of them.
    pub fn proof(answer: &Value) -> Option<(OwnerInputBinding, i64)> {
        let b = answer.get("binding")?;
        let field = |name: &str| b.get(name)?.as_str().map(str::to_string);
        let binding = OwnerInputBinding {
            workspace_id: field("workspace_id")?,
            owner_user_id: field("owner_user_id")?,
            sender_agent_id: field("sender_agent_id")?,
            recipient_agent_id: field("recipient_agent_id")?,
            session_id: field("session_id")?,
            message_id: field("message_id")?,
        };
        let expires_at_ms = agent_relay_node::parse_iso_ms(answer.get("expires_at")?.as_str()?)?;
        Some((binding, expires_at_ms))
    }
}

/// The longest proof accepted, matching the core's own 60-second bound.
pub(super) const MAX_LIFETIME_MS: i64 = 60_000;

/// The verdict that stands without asking Cloud about `binding` with
/// `account`, or `None` when it may be asked: every field set, and the
/// workspace and owner exactly the signed-in account's. A signed-in
/// account whose identity has not loaded yet (just after a restart, before
/// `whoami`) cannot be compared with the owner: `Unavailable`, not a
/// refusal.
pub(super) fn unaskable(
    account: Option<&CloudAccount>,
    binding: &OwnerInputBinding,
) -> Option<OwnerInputVerdict> {
    let OwnerInputBinding {
        workspace_id,
        owner_user_id,
        sender_agent_id,
        recipient_agent_id,
        session_id,
        message_id,
    } = binding;
    let filled = [
        workspace_id,
        owner_user_id,
        sender_agent_id,
        recipient_agent_id,
        session_id,
        message_id,
    ]
    .iter()
    .all(|value| !value.trim().is_empty());
    // Cloud answers an empty field 400, and refuses a sender that is its
    // own recipient (200 `refused`), an owner that is not the bearer's and
    // a workspace the person is not a member of (403); signed out there is
    // no human bearer at all (401). All of these are `Refused`.
    if !filled || sender_agent_id == recipient_agent_id {
        return Some(OwnerInputVerdict::Refused);
    }
    let Some(account) = account.filter(|account| &account.workspace_id == workspace_id) else {
        return Some(OwnerInputVerdict::Refused);
    };
    match account.user_id.as_deref() {
        None => Some(OwnerInputVerdict::Unavailable),
        Some(user_id) if user_id == owner_user_id => None,
        Some(_) => Some(OwnerInputVerdict::Refused),
    }
}

/// The verdict Cloud's `outcome` (the 2xx status and JSON, or why there
/// was none) gives for the requested `binding` at `now_ms`.
pub(super) fn classify(
    binding: &OwnerInputBinding,
    outcome: Result<(u16, &Value), &CloudError>,
    now_ms: i64,
) -> OwnerInputVerdict {
    let answer = match outcome {
        Ok((200, answer)) => answer,
        // Cloud answers every verdict 200; a 201, 202 or 204 is not its
        // contract, whatever the body says.
        Ok(_) => return OwnerInputVerdict::Unavailable,
        // 401 (after the one renewal `request` makes), a session that
        // cannot be renewed, and 403 including a gate-only workspace's.
        Err(CloudError::Rejected | CloudError::SignedOut | CloudError::GateOnly { .. }) => {
            return OwnerInputVerdict::Refused
        }
        Err(CloudError::Status {
            status: 401 | 403, ..
        }) => return OwnerInputVerdict::Refused,
        // 400, 404, 408, 429, 5xx (503 `owner_input_unavailable` included),
        // every other status and a transport failure: no verdict.
        Err(CloudError::Status { .. } | CloudError::Unreachable) => {
            return OwnerInputVerdict::Unavailable
        }
    };
    // A 2xx body that is not JSON reaches here as `Null`: no verdict.
    match contract::verdict(answer) {
        Some(contract::OWNER_BOT) => match contract::proof(answer) {
            Some((echoed, expires_at_ms))
                if &echoed == binding
                    && expires_at_ms > now_ms
                    && expires_at_ms <= now_ms.saturating_add(MAX_LIFETIME_MS) =>
            {
                OwnerInputVerdict::Verified(OwnerInputAttestation {
                    binding: binding.clone(),
                    expires_at_ms,
                })
            }
            // A positive answer this binding cannot use proves nothing:
            // never verified, never a peer.
            _ => OwnerInputVerdict::Unavailable,
        },
        Some(contract::NOT_OWNER_BOT) => OwnerInputVerdict::NotOwner,
        Some(contract::REFUSED) => OwnerInputVerdict::Refused,
        // An unknown verdict or a body with none.
        _ => OwnerInputVerdict::Unavailable,
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as i64)
}

/// `CloudAccess::attest_owner_input`: the account's verdict for `binding`;
/// see the module comment.
pub(super) async fn verdict(access: &Account, binding: OwnerInputBinding) -> OwnerInputVerdict {
    if let Some(verdict) = unaskable(access.account().as_ref(), &binding) {
        return verdict;
    }
    let outcome = access
        .request_status(
            contract::METHOD,
            contract::path(&binding.workspace_id),
            Some(contract::body(&binding)),
        )
        .await;
    // The account may have changed while Cloud answered: the answer was
    // then for a person who is no longer signed in here.
    if let Some(verdict) = unaskable(access.account().as_ref(), &binding) {
        return verdict;
    }
    let outcome = outcome.as_ref().map(|(status, answer)| (*status, answer));
    classify(&binding, outcome, now_ms())
}

#[cfg(test)]
mod tests;
