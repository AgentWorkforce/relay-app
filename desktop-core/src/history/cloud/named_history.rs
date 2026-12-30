//! The RelayHistory origin Cloud names for a workspace now, read without
//! issuing a session.
use super::{
    cloud_request, cloud_site, rotate_key, same_stage, whoami, workspace_history_origin,
    RenewalFailure,
};

/// Whether Cloud names another trusted RelayHistory for `workspace` than
/// `history_url`. No answer, a refusal or an origin this build would not
/// upload to is not a move.
pub fn history_moved(api_url: &str, bearer: &str, workspace: &str, history_url: &str) -> bool {
    named_history_origin(api_url, bearer, workspace)
        .is_some_and(|named| !same_stage(&named, history_url))
}

/// `GET {api_url}/api/v1/workspaces/{workspace}/relayhistory/origin`. A
/// self-hosted Control answers `origin`; hosted Cloud answers the workspace's
/// own `relayhistoryOrigin`, `null` meaning its `defaultOrigin`.
fn named_history_origin(api_url: &str, bearer: &str, workspace: &str) -> Option<String> {
    rotate_key::ensure_workspace_id(workspace).ok()?;
    let site = cloud_site(api_url).ok()?;
    let (status, answer) = cloud_request(
        "GET",
        &format!("{api_url}/api/v1/workspaces/{workspace}/relayhistory/origin"),
        Some(bearer),
        None,
    )
    .ok()?;
    if status != 200 {
        return None;
    }
    let named = ["origin", "relayhistoryOrigin", "defaultOrigin"]
        .into_iter()
        .find_map(|field| answer.get(field)?.as_str())?;
    workspace_history_origin(named, &site).ok()
}

/// Whether `bearer` is the person the install was set up by. A session Cloud
/// issues names its organization and workspace but not whose it is, so this is
/// asked before one is saved or moved to.
pub(super) fn still_signed_in_as(
    api_url: &str,
    bearer: &str,
    user_id: &str,
) -> Result<(), RenewalFailure> {
    match whoami(api_url, bearer) {
        Ok(who) if who.user_id == user_id => Ok(()),
        Ok(_) => Err(RenewalFailure::WrongDestination),
        Err(_) => Err(RenewalFailure::CloudUnreachable),
    }
}
