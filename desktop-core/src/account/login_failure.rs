//! How a sign-in attempt that ended without signing in is reported.

use super::Account;
use agent_relay_node::relay::cloud_login::LoginError;
use agent_relay_node::relay::cloud_session::CloudError;
use agent_relay_node::relay::state::{AccountAction, SignInState};
use crate::telemetry::{TelemetryFailure, TelemetryOperation, TelemetryOutcome};

/// What an expired device sign-in says, on every platform: the site let the
/// approval lapse or ended it, as a password reset does (`expired_token`).
pub(super) const SIGN_IN_EXPIRED: &str = "Your sign-in expired. Sign in again.";

/// A device sign-in that ended: an expired one asks to sign in again in the
/// same words everywhere; any other ending is reported as it came.
pub(super) fn device_ended(error: LoginError) -> LoginError {
    if error.state == "expired" {
        LoginError {
            message: SIGN_IN_EXPIRED.into(),
            ..error
        }
    } else {
        error
    }
}

/// A browser sign-in whose return Cloud would not trade for a renewable
/// session (`crate::cloud_api::exchange_handoff`). The attempt ends here
/// rather than keep the return's short-lived handoff session, which Cloud
/// never marks as this desktop's. The words are fixed: neither Cloud's text
/// nor any token or the verifier reaches them.
pub(super) fn exchange_failed(error: &CloudError) -> LoginError {
    let message = match error {
        CloudError::Unreachable => {
            "Agent Relay could not be reached to finish signing in. Check your connection and try again."
                .to_string()
        }
        CloudError::Status { status, .. } if (200..300).contains(status) => {
            "Agent Relay did not return a renewable session, so sign-in did not finish. Try again."
                .to_string()
        }
        CloudError::Status { status, .. } => {
            format!("Agent Relay refused to finish this sign-in (HTTP {status}). Try again.")
        }
        CloudError::Rejected | CloudError::SignedOut | CloudError::GateOnly { .. } => {
            "Agent Relay refused to finish this sign-in. Try again.".to_string()
        }
    };
    LoginError {
        state: "error",
        message,
    }
}

impl Account {
    /// Ends `attempt` with `error`: its state, message and, when the person
    /// can fix it, the action that does.
    pub(super) fn fail(&self, attempt: u64, error: &LoginError) {
        let state = match error.state {
            "cancelled" => SignInState::SignedOut,
            "denied" => SignInState::Denied,
            "expired" => SignInState::Expired,
            _ => SignInState::Error,
        };
        if self.attempt.lock().unwrap().id == attempt {
            let outcome = if state == SignInState::SignedOut {
                TelemetryOutcome::Cancelled
            } else {
                TelemetryOutcome::Failed
            };
            self.track(
                TelemetryOperation::SignIn,
                outcome,
                (outcome == TelemetryOutcome::Failed).then_some(TelemetryFailure::Unexpected),
            );
        }
        self.set_link(attempt, None);
        self.set(attempt, |account| {
            account.state = state;
            account.phase = super::enrollment_key::ended_phase(error.state);
            account.progress = None;
            account.error = (state != SignInState::SignedOut).then(|| error.message.clone());
            account.action =
                (error.state == "no_workspace").then_some(AccountAction::CreateWorkspace);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ended(state: &'static str) -> LoginError {
        device_ended(LoginError {
            state,
            message: "Device sign-in was declined or expired. Start sign-in again.".into(),
        })
    }

    #[test]
    fn an_expired_device_sign_in_asks_to_sign_in_again() {
        let error = ended("expired");
        assert_eq!(error.state, "expired");
        assert_eq!(error.message, SIGN_IN_EXPIRED);
    }

    #[test]
    fn a_failed_exchange_says_why_in_fixed_words() {
        let cases = [
            (
                CloudError::Unreachable,
                "Agent Relay could not be reached to finish signing in. Check your connection and try again.",
            ),
            (
                CloudError::Status {
                    status: 200,
                    message: Some("Agent Relay did not return a renewable session.".into()),
                },
                "Agent Relay did not return a renewable session, so sign-in did not finish. Try again.",
            ),
            (
                CloudError::Status {
                    status: 500,
                    message: None,
                },
                "Agent Relay refused to finish this sign-in (HTTP 500). Try again.",
            ),
            (
                // Cloud's own text is not repeated.
                CloudError::Status {
                    status: 400,
                    message: Some("bad verifier synthetic-verifier".into()),
                },
                "Agent Relay refused to finish this sign-in (HTTP 400). Try again.",
            ),
            (
                CloudError::Rejected,
                "Agent Relay refused to finish this sign-in. Try again.",
            ),
        ];
        for (error, message) in cases {
            let ended = exchange_failed(&error);
            assert_eq!(ended.state, "error");
            assert_eq!(ended.message, message);
            assert!(!ended.message.contains("synthetic"));
        }
    }

    #[test]
    fn other_device_endings_keep_their_message() {
        for state in ["denied", "cancelled", "error", "no_workspace"] {
            let error = ended(state);
            assert_eq!(error.state, state);
            assert_ne!(error.message, SIGN_IN_EXPIRED);
        }
    }
}
