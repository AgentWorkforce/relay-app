//! `CloudAccess::attest_owner_input` for `Account`: asks Cloud, as the
//! signed-in person, whether one stored message comes from an active
//! owner-operated bot of this exact owner, bound to this exact recipient
//! agent and session. Only a positive verdict that names all six binding
//! fields exactly, with a short future expiry, is returned; every other
//! outcome (signed out, gate-only, missing route, refusal, network failure,
//! 5xx, an unreadable or mismatched answer, an expired or over-long proof,
//! revocation) is `None`, which the core treats as unavailable and never as
//! verified. Nothing is cached, so a revocation applies to the next call.
//! The call is a read-only verdict request: it sends no message, so a retry
//! (the core asks again for a pinned delivery) never re-sends anything.
//! Names, hostnames and labels are never sent or consulted: only the
//! immutable ids the core supplies.

use agent_relay_node::relay::cloud_session::{
    segment, CloudAccess, CloudAccount, OwnerInputAttestation, OwnerInputBinding,
};
use serde_json::{json, Value};

// CONTRACT PENDING: approval-classes-owner feat/cloud-attested-owner-input
// The Cloud route, request body and answer below are placeholders until that
// branch is published; everything that names the wire shape lives in this
// block. Cloud's existing `POST /workspaces/{id}/messaging/native-authority`
// classifies owner vs peer but carries no session binding, no expiry and no
// owner-bot subscription check, so it is deliberately not used here.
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
    pub fn body(binding: &OwnerInputBinding) -> Value {
        json!({
            "owner_user_id": binding.owner_user_id,
            "sender_agent_id": binding.sender_agent_id,
            "recipient_agent_id": binding.recipient_agent_id,
            "recipient_session_id": binding.session_id,
            "message_id": binding.message_id,
        })
    }

    /// The only positive verdict.
    pub const VERIFIED: &str = "owner_bot";

    /// `(verdict, binding as Cloud echoed it, expiry ms)`, or `None` for an
    /// answer missing any of them.
    pub fn parse(answer: &Value) -> Option<(&str, OwnerInputBinding, i64)> {
        let verdict = answer.get("verdict")?.as_str()?;
        let b = answer.get("binding")?;
        let field = |name: &str| b.get(name)?.as_str().map(str::to_string);
        let binding = OwnerInputBinding {
            workspace_id: field("workspace_id")?,
            owner_user_id: field("owner_user_id")?,
            sender_agent_id: field("sender_agent_id")?,
            recipient_agent_id: field("recipient_agent_id")?,
            session_id: field("recipient_session_id")?,
            message_id: field("message_id")?,
        };
        let expires_at_ms = agent_relay_node::parse_iso_ms(answer.get("expires_at")?.as_str()?)?;
        Some((verdict, binding, expires_at_ms))
    }
}

/// The longest proof accepted, matching the core's own 60-second bound.
pub(super) const MAX_LIFETIME_MS: i64 = 60_000;

/// Whether `binding` may be asked about with `account`: every field set,
/// and the workspace and owner exactly the signed-in account's.
pub(super) fn askable(account: Option<&CloudAccount>, binding: &OwnerInputBinding) -> bool {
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
    filled
        && sender_agent_id != recipient_agent_id
        && account.is_some_and(|account| {
            &account.workspace_id == workspace_id
                && account.user_id.as_deref() == Some(owner_user_id.as_str())
        })
}

/// The attestation `answer` gives for `binding` at `now_ms`, or `None`
/// unless it is the positive verdict for exactly `binding` and expires in
/// the future, no more than `MAX_LIFETIME_MS` from now.
pub(super) fn verify(
    binding: &OwnerInputBinding,
    answer: &Value,
    now_ms: i64,
) -> Option<OwnerInputAttestation> {
    let (verdict, echoed, expires_at_ms) = contract::parse(answer)?;
    (verdict == contract::VERIFIED
        && &echoed == binding
        && expires_at_ms > now_ms
        && expires_at_ms <= now_ms.saturating_add(MAX_LIFETIME_MS))
    .then(|| OwnerInputAttestation {
        binding: binding.clone(),
        expires_at_ms,
    })
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as i64)
}

/// The account's attestation for `binding`; see the module comment.
pub(super) async fn attest(
    access: &(impl CloudAccess + ?Sized),
    binding: OwnerInputBinding,
) -> Option<OwnerInputAttestation> {
    if !askable(access.account().as_ref(), &binding) {
        return None;
    }
    let answer = access
        .request(
            contract::METHOD,
            contract::path(&binding.workspace_id),
            Some(contract::body(&binding)),
        )
        .await
        .ok()?;
    // The account may have changed while Cloud answered.
    if !askable(access.account().as_ref(), &binding) {
        return None;
    }
    verify(&binding, &answer, now_ms())
}

#[cfg(test)]
mod tests;
