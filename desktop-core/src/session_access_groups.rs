//! The groups an uploaded session is shared with: the "shared with <group>"
//! chips in a session's details, and their remove action.
//!
//! The session's access list lives at
//! `/workspaces/{workspaceId}/sessions/{sessionId}/access/groups`, read
//! (`GET`) and narrowed (`DELETE` with `{"groupId":…}`) with the same person
//! bearer the core sends on its other Cloud calls; never a workspace or
//! service credential. Granting is not offered here. The workspace is the
//! one the session was uploaded to: the attached history install's, which
//! is what the session's Uploaded status attests. While that is unknown no
//! request is made; the account's own workspace is never used instead.
//!
//! The route may not be served at all: every refusal or outage of a list
//! reads as `unavailable`, and the apps show no chips (a `403` says only that
//! this person may not see the list, not that the session is unshared). A
//! remove that fails keeps the chips shown, with a short message. A
//! `409 directory_stale` wrote nothing: the same request is sent once more
//! after a short pause, and if the directory is still stale the chips shown
//! are kept with a short message. A remove whose outcome is not known
//! (`504 session_access_outcome_unknown`, no answer) or that lost a race
//! (`409` other than `directory_stale`) is never sent again: the list is read
//! again instead, and that answer is shown.

use crate::contract::account::Target;
use crate::contract::method;
use crate::contract::session_access_groups::{
    SessionAccessGroup, SessionAccessGroupsAnswer, SessionAccessGroupsOutcome,
};
use crate::history::uploader::Uploader;
use agent_relay_node::relay::cloud_http::{self, Answer, Unreachable};
use agent_relay_node::relay::cloud_session::{api_base, segment, timeout_for, CloudAccess};
use agent_relay_node::relay::contract::answer;
use agent_relay_node::relay::daemon::Core;
use agent_relay_node::relay::protocol::RpcError;
use serde_json::{json, Value};
use std::future::Future;
use std::time::Duration;

/// How long to wait before sending a request again that Cloud answered
/// `409 directory_stale` (nothing was written).
pub const STALE_RETRY: Duration = Duration::from_millis(1500);

/// Shown when the group directory stayed stale through the one retry.
pub const STALE_MESSAGE: &str = "Groups are being updated. Try again shortly.";

/// Reads the session's groups through `send`, which makes one request to
/// the session's access-groups route. A `409 directory_stale` is asked once
/// more after `stale_retry`.
pub async fn list<F, Fut>(mut send: F, stale_retry: Duration) -> SessionAccessGroupsAnswer
where
    F: FnMut(&'static str, Option<Value>) -> Fut,
    Fut: Future<Output = Result<Answer, Unreachable>>,
{
    match unless_stale(&mut send, "GET", None, stale_retry).await {
        Ok(answer) if answer.ok() => match groups(&answer) {
            Some(groups) => current(groups, None),
            None => unavailable(),
        },
        // Still stale after the retry: nothing is known to have changed, so
        // the chips shown stay, with a note.
        Ok(answer) if is_stale(&answer) => failed(STALE_MESSAGE),
        // Not found, not served, not configured, not an access admin,
        // refused or down: no chips, and nothing said. A 403 is not an
        // answer that the session is unshared, so nothing claims it is.
        _ => unavailable(),
    }
}

/// Removes `group_id` from the session through `send`, once. A remove that
/// may or may not have happened is never repeated: the list is read again.
/// Only a `409 directory_stale`, which wrote nothing, is sent once more.
pub async fn remove<F, Fut>(
    mut send: F,
    group_id: &str,
    stale_retry: Duration,
) -> SessionAccessGroupsAnswer
where
    F: FnMut(&'static str, Option<Value>) -> Fut,
    Fut: Future<Output = Result<Answer, Unreachable>>,
{
    let answer = match unless_stale(
        &mut send,
        "DELETE",
        Some(remove_body(group_id)),
        stale_retry,
    )
    .await
    {
        Ok(answer) => answer,
        Err(Unreachable) => {
            return reread(
                send,
                "Couldn't confirm the change. Showing sharing as it is now.",
                stale_retry,
            )
            .await
        }
    };
    if answer.ok() {
        return match groups(&answer) {
            Some(groups) => current(groups, None),
            None => reread(send, "Removed. Showing sharing as it is now.", stale_retry).await,
        };
    }
    if is_stale(&answer) {
        return failed(STALE_MESSAGE);
    }
    match answer.status {
        409 => {
            reread(
                send,
                "Sharing changed elsewhere. Showing it as it is now.",
                stale_retry,
            )
            .await
        }
        504 => {
            reread(
                send,
                "Couldn't confirm the change. Showing sharing as it is now.",
                stale_retry,
            )
            .await
        }
        status => failed(refusal(status, code(&answer.body).as_deref())),
    }
}

/// Sends `method` once, and once more after `pause` if Cloud answered
/// `409 directory_stale`: that answer wrote nothing, so the same request is
/// safe to repeat. Nothing is read in between.
async fn unless_stale<F, Fut>(
    send: &mut F,
    method: &'static str,
    body: Option<Value>,
    pause: Duration,
) -> Result<Answer, Unreachable>
where
    F: FnMut(&'static str, Option<Value>) -> Fut,
    Fut: Future<Output = Result<Answer, Unreachable>>,
{
    let answer = send(method, body.clone()).await?;
    if !is_stale(&answer) {
        return Ok(answer);
    }
    if !pause.is_zero() {
        tokio::time::sleep(pause).await;
    }
    send(method, body).await
}

/// Whether Cloud answered `409 directory_stale`: nothing was written.
fn is_stale(answer: &Answer) -> bool {
    answer.status == 409 && code(&answer.body).as_deref() == Some("directory_stale")
}

/// The remove request's body: the group's id and nothing else.
pub fn remove_body(group_id: &str) -> Value {
    json!({ "groupId": group_id })
}

/// Why a remove was refused, in a line the apps show as is.
fn refusal(status: u16, code: Option<&str>) -> &'static str {
    match (status, code) {
        (401, _) => "Sign in to Agent Relay again to change sharing.",
        (404, Some("unknown_group")) => "That group no longer exists.",
        (404, _) => "This session isn't on Agent Relay Cloud.",
        (403, _) => "You can't change who this session is shared with.",
        (400, _) => "Couldn't remove that group.",
        (503, _) => "Sharing can't be changed right now. Try again later.",
        _ => "Couldn't remove that group. Try again.",
    }
}

/// The list read again after a remove that may have happened; `message`
/// says so beside the answer. If it cannot be read, the chips are kept.
async fn reread<F, Fut>(send: F, message: &str, stale_retry: Duration) -> SessionAccessGroupsAnswer
where
    F: FnMut(&'static str, Option<Value>) -> Fut,
    Fut: Future<Output = Result<Answer, Unreachable>>,
{
    let answer = list(send, stale_retry).await;
    match answer.outcome {
        SessionAccessGroupsOutcome::Ok => current(answer.groups, Some(message.into())),
        _ => failed("Couldn't confirm the change. Try again later."),
    }
}

/// The error code of a refusal: `{"error":"code"}`,
/// `{"error":{"code":"code"}}` or `{"code":"code"}`.
pub fn code(body: &Value) -> Option<String> {
    body["error"]
        .as_str()
        .or(body["error"]["code"].as_str())
        .or(body["code"].as_str())
        .map(str::to_owned)
}

/// The groups of a `{access, groups}` answer, read tolerantly: unknown
/// fields are ignored, a row without a UUID `groupId` is skipped, and the
/// server's `gid` is dropped. `None` when there is no `groups` list.
pub fn groups(answer: &Answer) -> Option<Vec<SessionAccessGroup>> {
    let rows = answer.inner().get("groups")?.as_array()?;
    Some(
        rows.iter()
            .filter_map(|row| {
                let group_id = row.get("groupId")?.as_str()?.trim();
                is_uuid(group_id).then(|| SessionAccessGroup {
                    group_id: group_id.to_owned(),
                    perm: text(row, "perm").unwrap_or_default(),
                    state: text(row, "state").unwrap_or_else(|| "active".into()),
                })
            })
            .collect(),
    )
}

fn text(row: &Value, key: &str) -> Option<String> {
    row.get(key)?.as_str().map(str::to_owned)
}

/// Whether `value` is a UUID in its usual hyphenated form.
pub fn is_uuid(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() == 36
        && bytes.iter().enumerate().all(|(index, byte)| match index {
            8 | 13 | 18 | 23 => *byte == b'-',
            _ => byte.is_ascii_hexdigit(),
        })
}

fn current(groups: Vec<SessionAccessGroup>, message: Option<String>) -> SessionAccessGroupsAnswer {
    SessionAccessGroupsAnswer {
        outcome: SessionAccessGroupsOutcome::Ok,
        groups,
        message,
    }
}

fn unavailable() -> SessionAccessGroupsAnswer {
    SessionAccessGroupsAnswer {
        outcome: SessionAccessGroupsOutcome::Unavailable,
        groups: Vec::new(),
        message: None,
    }
}

fn failed(message: &str) -> SessionAccessGroupsAnswer {
    SessionAccessGroupsAnswer {
        outcome: SessionAccessGroupsOutcome::Failed,
        groups: Vec::new(),
        message: Some(message.into()),
    }
}

/// The session's access-groups route in `workspace_id`.
pub fn path(workspace_id: &str, session_id: &str) -> String {
    format!(
        "/workspaces/{}/sessions/{}/access/groups",
        segment(workspace_id),
        segment(session_id)
    )
}

/// Where `session_id`'s access list is: the site and route in the workspace
/// its upload was sent to, the attached history install's `target`. `None`
/// when no install is attached, it names no workspace, or the id is not
/// one; the account's workspace is never used instead.
pub fn route(target: Option<&Target>, session_id: &str) -> Option<(String, String)> {
    let target = target?;
    let workspace_id = target.workspace_id.as_deref()?.trim();
    let session_id = session_id.trim();
    (!workspace_id.is_empty()
        && !target.site_url.is_empty()
        && !session_id.is_empty()
        && session_id.len() <= 512)
        .then(|| (target.site_url.clone(), path(workspace_id, session_id)))
}

/// Whether `a` and `b` name the same site, ignoring a trailing slash.
fn same_site(a: &str, b: &str) -> bool {
    a.trim_end_matches('/')
        .eq_ignore_ascii_case(b.trim_end_matches('/'))
}

/// One request as the signed-in person: the bearer the core's other Cloud
/// calls use, renewed once if Cloud refuses it. Signed out, or signed in to
/// another site than the upload's `upload_site`, answers as a 401: the
/// bearer is never sent elsewhere.
async fn as_person(
    cloud: &dyn CloudAccess,
    upload_site: &str,
    method: &'static str,
    path: &str,
    body: Option<Value>,
) -> Result<Answer, Unreachable> {
    let signed_out = Answer {
        status: 401,
        body: Value::Null,
    };
    let Some((site, bearer)) = cloud.credential(None).await else {
        return Ok(signed_out);
    };
    if !same_site(&site, upload_site) {
        return Ok(signed_out);
    }
    let send = |site: &str, bearer: String, body: Option<Value>| {
        cloud_http::send(
            method,
            format!("{}{path}", api_base(site)),
            Some(bearer),
            body,
            timeout_for(path),
        )
    };
    let answer = send(&site, bearer.expose().to_string(), body.clone()).await?;
    if answer.status != 401 {
        return Ok(answer);
    }
    match cloud.credential(Some(bearer)).await {
        Some((site, renewed)) if same_site(&site, upload_site) => {
            send(&site, renewed.expose().to_string(), body).await
        }
        _ => Ok(signed_out),
    }
}

/// Answers `method`, or `None` when this module has no such method.
/// `uploader`'s attached install names the workspace the uploaded sessions
/// went to.
pub async fn call(
    core: &Core,
    uploader: &Uploader,
    method: &str,
    raw: Value,
) -> Option<Result<Value, RpcError>> {
    let cloud = &*core.plugins.cloud;
    if !matches!(
        method,
        method::SessionAccessGroupsList::NAME | method::SessionAccessGroupsRemove::NAME
    ) {
        return None;
    }
    let upload_target = uploader.target();
    let upload_target = upload_target.as_ref();
    match method {
        method::SessionAccessGroupsList::NAME => Some(
            answer::<method::SessionAccessGroupsList, _>(raw, |params| async move {
                let Some((site, path)) = route(upload_target, &params.session_id) else {
                    return Ok(unavailable());
                };
                Ok(list(
                    |method, body| as_person(cloud, &site, method, &path, body),
                    STALE_RETRY,
                )
                .await)
            })
            .await,
        ),
        method::SessionAccessGroupsRemove::NAME => Some(
            answer::<method::SessionAccessGroupsRemove, _>(raw, |params| async move {
                let group_id = params.group_id.trim();
                if !is_uuid(group_id) {
                    return Err(RpcError::invalid_params("Give the group's id."));
                }
                let Some((site, path)) = route(upload_target, &params.session_id) else {
                    return Ok(failed(
                        "Sharing can't be changed right now. Try again later.",
                    ));
                };
                Ok(remove(
                    |method, body| as_person(cloud, &site, method, &path, body),
                    group_id,
                    STALE_RETRY,
                )
                .await)
            })
            .await,
        ),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
