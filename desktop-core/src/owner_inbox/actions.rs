//! Answering a question, and approving or denying an approval request, from
//! the owner's own app.
//!
//! Only an item the current listing holds for the person signed in now is
//! acted on, in the workspace it was listed in, so an app showing another
//! account's item cannot act on it. The answer is sent once and never
//! logged. An item the site says is settled (answered, decided, expired or
//! gone, 404 or 409) leaves the inbox and the notified journal at once, and
//! the inbox is listed again; a listing that was asked for before cannot
//! bring it back. A sign-in the site refuses for an action (401)
//! clears the inbox and waits for the person to sign in again; no action or
//! listing is retried with it, and another sign-in starts afresh.

use super::*;
use crate::contract::owner_inbox::{OwnerInboxDecided, OwnerInboxDecision, OwnerInboxKind};
use agent_relay_node::relay::protocol::{ErrorKind, RpcError};

impl Inbox {
    pub async fn answer(
        &self,
        request_id: &str,
        answer: &str,
    ) -> Result<OwnerInboxState, RpcError> {
        if !client::valid_id(OwnerInboxKind::Question, request_id) {
            return Err(invalid("That is not a question's id."));
        }
        let length = answer.chars().count();
        if answer.trim().is_empty() || length > client::MAX_ANSWER {
            return Err(invalid("An answer is 1 to 4000 characters."));
        }
        let (cloud, principal) = self.listed_item(OwnerInboxKind::Question, request_id)?;
        let path = client::answer_path(&principal.workspace_id, request_id);
        let result = cloud
            .post(&principal, path, json!({ "answer": answer }))
            .await;
        self.after(&principal, request_id, &result, OwnerInboxKind::Question)?;
        Ok(self.status())
    }

    pub async fn decide(
        &self,
        request_id: &str,
        decision: OwnerInboxDecision,
    ) -> Result<OwnerInboxDecided, RpcError> {
        if !client::valid_id(OwnerInboxKind::Approval, request_id) {
            return Err(invalid("That is not an approval request's id."));
        }
        let (cloud, principal) = self.listed_item(OwnerInboxKind::Approval, request_id)?;
        let word = match decision {
            OwnerInboxDecision::Approve => "approve",
            OwnerInboxDecision::Deny => "deny",
        };
        let path = client::decide_path(&principal.workspace_id, request_id);
        let result = cloud
            .post(&principal, path, json!({ "decision": word }))
            .await;
        let view = self.after(&principal, request_id, &result, OwnerInboxKind::Approval)?;
        let fallback = match decision {
            OwnerInboxDecision::Approve => "approved",
            OwnerInboxDecision::Deny => "denied",
        };
        Ok(OwnerInboxDecided {
            status: view["status"].as_str().unwrap_or(fallback).to_string(),
            approval_id: view["approval_id"].as_str().map(str::to_string),
            state: self.status(),
        })
    }

    /// The account and person to act as, when `request_id` is a listed
    /// item of `kind` of the person signed in now.
    fn listed_item(
        &self,
        kind: OwnerInboxKind,
        request_id: &str,
    ) -> Result<(Arc<dyn InboxAccess>, Principal), RpcError> {
        let Some((cloud, principal)) = self.current() else {
            return Err(RpcError::new(
                ErrorKind::NotSignedIn,
                "Sign in to Agent Relay first.",
            ));
        };
        let mut state = self.state();
        state.belong_to(Some(&principal), Instant::now());
        let listed = state
            .items
            .iter()
            .any(|item| item.kind == kind && item.request_id == request_id);
        if !listed {
            return Err(gone(kind));
        }
        Ok((cloud, principal))
    }

    /// Settles the item when the site says it is settled, asks for a new
    /// listing, and maps a failure to what the app shows.
    fn after(
        &self,
        principal: &Principal,
        request_id: &str,
        result: &Result<Value, CloudError>,
        kind: OwnerInboxKind,
    ) -> Result<Value, RpcError> {
        let settled = match result {
            Ok(_) => true,
            Err(CloudError::Status { status, .. }) => matches!(status, 404 | 409),
            Err(_) => false,
        };
        // The sign-in no longer acts here: nothing more is sent with it, and
        // the inbox asks the person to sign in again.
        let refused = matches!(
            result,
            Err(CloudError::Rejected | CloudError::Status { status: 401, .. })
        );
        let now = Instant::now();
        let mut journal = self.journal();
        let mut state = self.state();
        if self.signed_in_now(&mut state, principal, now) {
            if settled {
                let scope = journal::Scope::of(principal);
                if journal.contains(&scope, request_id) {
                    journal.unrecord(&scope, &[request_id.to_string()]);
                }
                state.settle(request_id, now);
            }
            if refused {
                state.clear(now);
                state.status = Status::SignInAgain;
                state.refused = true;
            }
            if settled || refused {
                // A listing already under way answered from before this.
                state.epoch += 1;
            }
        }
        drop(state);
        drop(journal);
        self.wake.notify_one();
        match result {
            Ok(view) => Ok(view.clone()),
            Err(error) => {
                debug(format_args!("an action failed: {}", kind_of(error)));
                Err(refusal(error, kind))
            }
        }
    }
}

/// The message of the conflict an expired item gets (the site's 409 code
/// `expired`), which the apps show as it is and answer by listing again.
pub const EXPIRED: &str = "Request expired";

/// Whether the site's 409 says the item expired. The site's code does not
/// reach the core, only its short message ("This question has expired").
fn expired(message: Option<&str>) -> bool {
    message.is_some_and(|message| message.to_ascii_lowercase().contains("expired"))
}

fn invalid(message: &str) -> RpcError {
    RpcError::new(ErrorKind::InvalidParams, message)
}

fn gone(kind: OwnerInboxKind) -> RpcError {
    let message = match kind {
        OwnerInboxKind::Question => "This question is no longer waiting for you.",
        OwnerInboxKind::Approval => "This approval request is no longer waiting for you.",
    };
    RpcError::new(ErrorKind::NotFound, message)
}

/// What the app shows for a failed action: the site's own short message
/// where it has one, never anything the item said.
fn refusal(error: &CloudError, kind: OwnerInboxKind) -> RpcError {
    match error {
        CloudError::SignedOut => RpcError::new(ErrorKind::NotSignedIn, error.to_string()),
        CloudError::Rejected | CloudError::Status { status: 401, .. } => {
            RpcError::new(ErrorKind::Unauthorized, "Sign in to Agent Relay again.")
        }
        CloudError::Status { status: 403, .. } => RpcError::new(
            ErrorKind::CloudRefused,
            "You don't have permission to answer or decide this request.",
        ),
        CloudError::Status { status: 404, .. } => gone(kind),
        CloudError::Status {
            status: 409,
            message,
            ..
        } if expired(message.as_deref()) => RpcError::new(ErrorKind::Conflict, EXPIRED),
        CloudError::Status { status: 409, .. } => RpcError::new(
            ErrorKind::Conflict,
            match kind {
                OwnerInboxKind::Question => "This question was already answered differently.",
                OwnerInboxKind::Approval => {
                    "This approval request was already decided or has expired."
                }
            },
        ),
        CloudError::Status { status: 429, .. } => {
            RpcError::new(ErrorKind::RateLimited, error.to_string())
        }
        CloudError::Status { status, .. } if *status >= 500 => {
            RpcError::new(ErrorKind::CloudFailed, error.to_string())
        }
        CloudError::Unreachable | CloudError::AccessBlocked(_) => {
            RpcError::new(ErrorKind::CloudFailed, error.to_string())
        }
        CloudError::Status { .. } | CloudError::GateOnly { .. } => {
            RpcError::new(ErrorKind::CloudRefused, error.to_string())
        }
    }
}
