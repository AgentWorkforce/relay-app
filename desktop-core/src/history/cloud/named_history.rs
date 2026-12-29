//! The RelayHistory origin Cloud names for a workspace now, read without
//! issuing a session.
use super::{
    cloud_request, cloud_site, rotate_key, same_stage, whoami, workspace_history_origin, Renewal,
    RenewalFailure, StoredAuth,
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

/// A session Cloud issued for this organization and workspace at another
/// History. It is a move only for the person the install was set up by; the
/// caller saves it with the move.
pub(super) fn moved_for(
    session: StoredAuth,
    api_url: &str,
    bearer: &str,
    user_id: &str,
) -> Renewal {
    match whoami(api_url, bearer) {
        Ok(who) if who.user_id == user_id => Renewal::Moved(session),
        Ok(_) => Renewal::Failed(RenewalFailure::WrongDestination),
        Err(_) => Renewal::Failed(RenewalFailure::CloudUnreachable),
    }
}
