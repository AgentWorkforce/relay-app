//! `CloudAccess::attest_owner_input` for `Account`: asks Cloud, as the
//! signed-in person, whether one still-pending message comes from an
//! owner-operated bot of this exact owner, bound to this exact recipient
//! agent and native session (Cloud's owner-input attestation, cloud #6965
//! @50333f061, `docs/owner-input-attestation.md`).
//!
//! Every outcome is classified into an `OwnerInputVerdict` whose variants
//! are the core's coming typed trait result: `Verified` (200 `owner_bot`,
//! accepted only when all six binding fields match the request and it
//! expires in the future, no more than 60 s away), `NotOwner` (200
//! `not_owner_bot`, an ordinary peer), `Refused` (200 `refused`, a mismatched
//! or unusable proof, an unreadable body or unknown verdict, 400/401/403,
//! signed out, or a binding this adapter will not send), `Unavailable`
//! (503 `owner_input_unavailable`, other 5xx, a transport failure) and
//! `Unsupported` (404: an older Cloud without the route). `Unavailable` and
//! `Unsupported` are never a peer and never verified. Nothing is cached,
//! so a revocation applies to the next call. The call is a read-only
//! verdict request: it sends no message, so a retry (the core asks again
//! for a pinned delivery) never re-sends anything. Names, hostnames and
//! labels are never sent or consulted: only the immutable ids the core
//! supplies.
//!
//! The core trait still returns `Option`, so `attest` collapses the verdict
//! at that boundary (see `OwnerInputVerdict::into_core`).

use agent_relay_node::relay::cloud_session::{
    segment, CloudAccess, CloudAccount, CloudError, OwnerInputAttestation, OwnerInputBinding,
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

/// What Cloud's attestation established for one binding. Provenance only:
/// none of these grants an approval, permission answer or release. The
/// variants are the core's typed trait result (relay#2357) one to one, so
/// this maps onto it directly once the pin carries it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum OwnerInputVerdict {
    /// 200 `owner_bot` naming exactly the requested binding, expiring in
    /// the future and no more than `MAX_LIFETIME_MS` away.
    Verified(OwnerInputAttestation),
    /// 200 `not_owner_bot`: ordinary peer classification is permitted.
    NotOwner,
    /// Refuse owner input and never reinterpret an already selected native
    /// delivery as a peer's: 200 `refused`; a positive answer whose binding
    /// differs, or whose expiry is missing, past or over-long; an unknown
    /// verdict or unreadable body; 400 and any other 4xx but 404, 408 and
    /// 429; 401/403 (including gate-only); signed out; and a binding this
    /// adapter will not send (an empty field, sender == recipient, or not
    /// the signed-in owner's workspace and person).
    Refused,
    /// No verdict could be established: 503 `owner_input_unavailable`, any
    /// other 5xx, 408/429, or a transport failure. Retry; never `NotOwner`
    /// or `Verified`.
    Unavailable,
    /// 404: this Cloud has no attestation route (an older Cloud). Never
    /// `NotOwner` or `Verified`.
    Unsupported,
}

impl OwnerInputVerdict {
    /// The core's `CloudAccess::attest_owner_input` answer.
    ///
    /// TEMPORARY COLLAPSE: the pinned core trait (relay d73dc268) returns
    /// `Option<OwnerInputAttestation>`, so only `Verified` becomes `Some` and
    /// `NotOwner`, `Refused`, `Unavailable` and `Unsupported` all become
    /// `None` (which the core treats as unverified). Cloud's contract says
    /// an `Option` that collapses these is insufficient; this goes away once
    /// the core trait returns `OwnerInputVerdict` itself (relay#2357, whose
    /// author has the contract brief).
    pub(super) fn into_core(self) -> Option<OwnerInputAttestation> {
        match self {
            OwnerInputVerdict::Verified(proof) => Some(proof),
            OwnerInputVerdict::NotOwner
            | OwnerInputVerdict::Refused
            | OwnerInputVerdict::Unavailable
            | OwnerInputVerdict::Unsupported => None,
        }
    }
}

/// The verdict that stands without asking Cloud about `binding` with
/// `account`, or `None` when it may be asked: every field set, and the
/// workspace and owner exactly the signed-in account's.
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
    let own = account.is_some_and(|account| {
        &account.workspace_id == workspace_id
            && account.user_id.as_deref() == Some(owner_user_id.as_str())
    });
    (!filled || sender_agent_id == recipient_agent_id || !own).then_some(OwnerInputVerdict::Refused)
}

/// The verdict Cloud's `outcome` (the 2xx JSON, or why there was none)
/// gives for the requested `binding` at `now_ms`.
pub(super) fn classify(
    binding: &OwnerInputBinding,
    outcome: Result<&Value, &CloudError>,
    now_ms: i64,
) -> OwnerInputVerdict {
    let answer = match outcome {
        Ok(answer) => answer,
        // 401 (after the one renewal `request` makes), a session that
        // cannot be renewed, and 403 including a gate-only workspace's.
        Err(CloudError::Rejected | CloudError::SignedOut | CloudError::GateOnly { .. }) => {
            return OwnerInputVerdict::Refused
        }
        Err(CloudError::Status { status: 404, .. }) => return OwnerInputVerdict::Unsupported,
        // 503 `owner_input_unavailable`, any other 5xx, a timeout or a rate
        // limit: worth asking again.
        Err(CloudError::Status {
            status: 408 | 429 | 500..,
            ..
        }) => return OwnerInputVerdict::Unavailable,
        // 400, 401, 403 and every other refusal status.
        Err(CloudError::Status { .. }) => return OwnerInputVerdict::Refused,
        Err(CloudError::Unreachable) => return OwnerInputVerdict::Unavailable,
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
            // A positive answer this binding cannot use is refused, never a
            // peer.
            _ => OwnerInputVerdict::Refused,
        },
        Some(contract::NOT_OWNER_BOT) => OwnerInputVerdict::NotOwner,
        Some(contract::REFUSED) => OwnerInputVerdict::Refused,
        // An unknown verdict or a body with none.
        _ => OwnerInputVerdict::Refused,
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as i64)
}

/// The account's verdict for `binding`; see the module comment.
pub(super) async fn verdict(
    access: &(impl CloudAccess + ?Sized),
    binding: OwnerInputBinding,
) -> OwnerInputVerdict {
    if let Some(verdict) = unaskable(access.account().as_ref(), &binding) {
        return verdict;
    }
    let outcome = access
        .request(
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
    classify(&binding, outcome.as_ref(), now_ms())
}

/// `CloudAccess::attest_owner_input`: `verdict`, collapsed to the core's
/// `Option` (temporarily; see `OwnerInputVerdict::into_core`).
pub(super) async fn attest(
    access: &(impl CloudAccess + ?Sized),
    binding: OwnerInputBinding,
) -> Option<OwnerInputAttestation> {
    verdict(access, binding).await.into_core()
}

#[cfg(test)]
mod tests;
