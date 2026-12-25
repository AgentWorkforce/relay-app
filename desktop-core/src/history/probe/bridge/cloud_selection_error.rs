//! Upload-selection failures, in words the person can act on.
use super::user_error;

const SIGN_IN: &str = "Sign in to Agent Relay again to finish the Cloud upload change.";
const OTHER_ACCOUNT: &str = "This computer is signed in to a different account than the one uploading here, so the Cloud upload change was not made.";
const NOT_APPLIED: &str = "Agent Relay Cloud could not apply this upload change. Try again later; if it continues, contact support.";
const UNCONFIRMED: &str =
    "Could not confirm the Cloud upload change. Check your connection and try again.";

pub(super) fn cloud_selection_error(error: anyhow::Error) -> anyhow::Error {
    user_error(match crate::history::destination::failure_of(&error) {
        Some(crate::history::delivery::DeliveryFailure::AuthenticationRequired) => SIGN_IN,
        Some(crate::history::delivery::DeliveryFailure::PermissionDenied) => OTHER_ACCOUNT,
        Some(crate::history::delivery::DeliveryFailure::InvalidPayload) => NOT_APPLIED,
        _ => UNCONFIRMED,
    })
}

/// A new sharing change refused because replaying an earlier pending one
/// failed: says the earlier change is in the way, keeping why it failed
/// (sign-in needed, another account, a change Cloud refused, or Cloud not
/// answering). Any other failure is returned as it is.
pub(super) fn earlier_change_error(error: anyhow::Error) -> anyhow::Error {
    let Some(super::super::UserError(message)) = error.downcast_ref::<super::super::UserError>()
    else {
        return error;
    };
    user_error(match *message {
        SIGN_IN => "An earlier sharing update needs you to sign in to Agent Relay again, so this change was not made. Sign in again, or run `agent-relay-probe sharing cancel --account <account> --workspace <workspace>` to discard the earlier update first (`agent-relay-probe installs` lists both IDs).",
        OTHER_ACCOUNT => "An earlier sharing update was refused because this computer is signed in to a different account than the one uploading here, so this change was not made. Sign in with that account, or run `agent-relay-probe sharing cancel --account <account> --workspace <workspace>` to discard the earlier update first (`agent-relay-probe installs` lists both IDs).",
        NOT_APPLIED => "Agent Relay Cloud could not apply an earlier sharing update, so this change was not made. Run `agent-relay-probe sharing cancel --account <account> --workspace <workspace>` to discard the earlier update (`agent-relay-probe installs` lists both IDs); if it continues, contact support.",
        UNCONFIRMED => "An earlier sharing update is still waiting for Agent Relay Cloud, so this change was not made. Try again later, or run `agent-relay-probe sharing cancel --account <account> --workspace <workspace>` to discard the earlier update first (`agent-relay-probe installs` lists both IDs).",
        _ => return error,
    })
}
