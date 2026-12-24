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
use crate::contract::owner_inbox::{
    OwnerInboxDecided, OwnerInboxDecision, OwnerInboxItem, OwnerInboxKind,
};
use agent_relay_node::relay::protocol::{ErrorKind, RpcError};

impl Inbox {
    /// Answers a question: in words (`answer`), with some of its choices
    /// (`choice_ids`), or both when it allows another answer.
    pub async fn answer(
        &self,
        request_id: &str,
        answer: Option<&str>,
        choice_ids: &[String],
    ) -> Result<OwnerInboxState, RpcError> {
        if !client::valid_id(OwnerInboxKind::Question, request_id) {
            return Err(invalid("That is not a question's id."));
        }
        let answer = answer.filter(|answer| !answer.trim().is_empty());
        if answer.is_some_and(|answer| answer.chars().count() > client::MAX_ANSWER) {
            return Err(invalid("An answer is 1 to 4000 characters."));
        }
        let (cloud, principal, item) = self.listed_item(OwnerInboxKind::Question, request_id)?;
        let body = answer_body(&item, answer, choice_ids)?;
        let path = client::answer_path(&principal.workspace_id, request_id);
        let result = cloud.post(&principal, path, body).await;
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
        let (cloud, principal, _) = self.listed_item(OwnerInboxKind::Approval, request_id)?;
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

    /// The account and person to act as, and the item as listed, when
    /// `request_id` is a listed item of `kind` of the person signed in now.
    fn listed_item(
        &self,
        kind: OwnerInboxKind,
        request_id: &str,
    ) -> Result<(Arc<dyn InboxAccess>, Principal, OwnerInboxItem), RpcError> {
        let Some((cloud, principal)) = self.current() else {
            return Err(RpcError::new(
                ErrorKind::NotSignedIn,
                "Sign in to Agent Relay first.",
            ));
        };
        let mut state = self.state();
        state.belong_to(Some(&principal), Instant::now());
        let Some(item) = state
            .items
            .iter()
            .find(|item| item.kind == kind && item.request_id == request_id)
            .cloned()
        else {
            return Err(gone(kind));
        };
        Ok((cloud, principal, item))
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
            // Still waiting: the site wants this answer confirmed elsewhere.
            Err(error) if needs_confirmation(error) => false,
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

/// What answering `item` sends: `{"answer"}` for a question without
/// choices; `{"choice_ids"}` with ids from its listed choices (exactly one
/// unless it is multi-select), in the agent's order; `{"answer"}` alone
/// when it allows another answer; or both only for a multi-select question
/// that allows another answer, as the site's `resolveSelection` takes them.
/// Never an id the agent did not offer, and nothing at all when the choices
/// it did offer could not be read.
pub(crate) fn answer_body(
    item: &OwnerInboxItem,
    answer: Option<&str>,
    choice_ids: &[String],
) -> Result<Value, RpcError> {
    if item.choices_unreadable {
        return Err(invalid(CHOICES_UNREADABLE));
    }
    if item.choices.is_empty() {
        if !choice_ids.is_empty() {
            return Err(invalid("This question has no choices; answer it in words."));
        }
        let Some(answer) = answer else {
            return Err(invalid("An answer is 1 to 4000 characters."));
        };
        return Ok(json!({ "answer": answer }));
    }
    if choice_ids.is_empty() {
        return match answer {
            Some(answer) if item.allow_other => Ok(json!({ "answer": answer })),
            Some(_) => Err(invalid("Pick one of this question's choices.")),
            None if item.allow_other => Err(invalid("Pick a choice or type an answer.")),
            None => Err(invalid("Pick one of this question's choices.")),
        };
    }
    if answer.is_some() && !(item.multi_select && item.allow_other) {
        return Err(invalid(
            "Send either your choices or your own answer, not both.",
        ));
    }
    if choice_ids
        .iter()
        .any(|id| !item.choices.iter().any(|choice| choice.id == *id))
    {
        return Err(invalid("That is not one of this question's choices."));
    }
    // The agent's order, whatever order they were picked in; a repeat is one pick.
    let picked: Vec<&str> = item
        .choices
        .iter()
        .map(|choice| choice.id.as_str())
        .filter(|id| choice_ids.iter().any(|picked| picked == id))
        .collect();
    if picked.len() > 1 && !item.multi_select {
        return Err(invalid("Pick one of this question's choices."));
    }
    Ok(match answer {
        Some(answer) => json!({ "choice_ids": picked, "answer": answer }),
        None => json!({ "choice_ids": picked }),
    })
}

/// Why a question whose choices could not be read is not answered; the apps
/// show the same words in place of its answer controls.
pub const CHOICES_UNREADABLE: &str = "This version of Agent Relay can't read this question's choices. Update Agent Relay, or answer in the agent's session.";

/// The message of the conflict an expired item gets (the site's 409 code
/// `expired`), which the apps show as it is and answer by listing again.
pub const EXPIRED: &str = "Request expired";

/// Whether the site's 409 says the item expired. The site's code does not
/// reach the core, only its short message ("This question has expired").
fn expired(message: Option<&str>) -> bool {
    message.is_some_and(|message| message.to_ascii_lowercase().contains("expired"))
}

/// What the app shows when the site takes this answer only through a
/// confirmed client: the question stays where it is.
pub const CONFIRM_ELSEWHERE: &str =
    "Answer this question in the Agent Relay app on your phone; this site needs it confirmed there.";

/// Whether the site refused the answer until it is confirmed in a human
/// client (`409 confirmation_required`): the question is still waiting.
fn needs_confirmation(error: &CloudError) -> bool {
    matches!(
        error,
        CloudError::Status { status: 409, code: Some(code), .. } if code == "confirmation_required"
    )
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
        error if needs_confirmation(error) => {
            RpcError::new(ErrorKind::CloudRefused, CONFIRM_ELSEWHERE)
        }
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
