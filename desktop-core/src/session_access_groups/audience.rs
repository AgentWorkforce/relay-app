//! Who may read an uploaded session, beyond its directory-group chips: the
//! owner's audience section (`sessions.audience`, `sessions.audience.change`)
//! and the short labels a session list shows (`sessions.audience.labels`).
//!
//! Routes (control plane `openapi.yaml` and docs/team-scoped-sessions.md),
//! all under `/workspaces/{workspaceId}` of the workspace the session was
//! uploaded to, as the signed-in person ([`as_person`]):
//!
//! - `GET  /sessions/{id}/access`: the card; 403 `not_access_admin` for
//!   anyone but the session's owner or an access administrator.
//! - `GET  /sessions/{id}/access/groups`: the directory groups on it, named.
//! - `PUT  /sessions/{id}/access/audience`: `{audience: private|workspace,
//!   members?: [email]}` replaces the whole read set.
//! - `PATCH /sessions/{id}/access`: `{members: [{email, perm}], reason,
//!   expectedVersion}` replaces the per-person list.
//! - `GET  /session-audience`: `{teamSync, defaultAudience}`.
//!
//! Every change is planned against a fresh read. A version conflict reads
//! again and makes the change once more; a second one reports `changed`.
//! A change the read does not offer is refused before anything is sent.

use super::as_person;
use crate::contract::account::Target;
use crate::contract::method;
use crate::contract::session_access_groups::{
    SessionAudience, SessionAudienceAction, SessionAudienceAnswer, SessionAudienceChange,
    SessionAudienceLabel, SessionAudienceLabels,
};
use crate::history::uploader::Uploader;
use agent_relay_node::relay::cloud_http::{Answer, Unreachable};
use agent_relay_node::relay::cloud_session::{segment, CloudAccess};
use agent_relay_node::relay::contract::answer;
use agent_relay_node::relay::daemon::Core;
use agent_relay_node::relay::protocol::RpcError;
use futures_util::future::BoxFuture;
use serde_json::{json, Value};

mod card;
mod failure;
#[cfg(test)]
mod tests;

use card::{members_after, parse_card, parse_named, reads, Card, Context, Grant};
use failure::{classify, reply, Failure};

/// The most sessions one `sessions.audience.labels` call reads.
pub const LABELS_MAX: usize = 50;
/// How many sessions' access are read at once for labels.
const LABELS_AT_ONCE: usize = 4;

/// Sends one request under the upload workspace's `/workspaces/{id}`.
pub(crate) trait Transport: Sync {
    fn send(
        &self,
        method: &'static str,
        path: String,
        body: Option<Value>,
    ) -> BoxFuture<'_, Result<Answer, Unreachable>>;
}

/// The signed-in person's requests to the upload workspace.
struct Person<'a> {
    cloud: &'a dyn CloudAccess,
    site: String,
    workspace: String,
}

impl Transport for Person<'_> {
    fn send(
        &self,
        method: &'static str,
        path: String,
        body: Option<Value>,
    ) -> BoxFuture<'_, Result<Answer, Unreachable>> {
        Box::pin(async move {
            let path = format!("/workspaces/{}{path}", segment(&self.workspace));
            as_person(self.cloud, &self.site, method, &path, body).await
        })
    }
}

/// The upload workspace's site and id; `None` while unknown. The account's
/// own workspace is never used instead.
fn workspace(target: Option<&Target>) -> Option<(String, String)> {
    let target = target?;
    let workspace = target.workspace_id.as_deref()?.trim();
    (!workspace.is_empty() && !target.site_url.is_empty())
        .then(|| (target.site_url.clone(), workspace.to_owned()))
}

fn bounded(value: &str, max: usize) -> Option<&str> {
    let value = value.trim();
    (!value.is_empty() && value.chars().count() <= max && !value.chars().any(char::is_control))
        .then_some(value)
}

fn access_path(session_id: &str) -> Option<String> {
    bounded(session_id, 512).map(|id| format!("/sessions/{}/access", segment(id)))
}

fn email(value: Option<&str>) -> Option<String> {
    let value = bounded(value?, 320)?;
    let (local, domain) = value.split_once('@')?;
    (!local.is_empty() && !domain.is_empty() && !value.chars().any(char::is_whitespace))
        .then(|| value.to_owned())
}

/// A read's outcome: the view and the card it came from.
struct Read {
    card: Card,
    audience: SessionAudience,
}

fn stop(failure: Failure) -> SessionAudienceAnswer {
    reply(
        match failure {
            Failure::Code(code) => code,
            Failure::Retry => "changed",
            Failure::Unknown => "unavailable",
        },
        None,
    )
}

/// The body of a 2xx answer, if it was one.
async fn body_of(t: &dyn Transport, path: String) -> Option<Value> {
    t.send("GET", path, None)
        .await
        .ok()
        .filter(Answer::ok)
        .map(|answer| answer.body)
}

/// Whether team sync is on. An older control plane has no setting: 404 is
/// off; any other failure is unknown.
async fn team_sync(t: &dyn Transport) -> Option<bool> {
    let answer = t.send("GET", "/session-audience".into(), None).await.ok()?;
    match answer.status {
        200..=299 => answer.body["teamSync"].as_bool(),
        404 => Some(false),
        _ => None,
    }
}

async fn read(t: &dyn Transport, base: &str) -> Result<Read, SessionAudienceAnswer> {
    let answer = t
        .send("GET", base.to_owned(), None)
        .await
        .map_err(|_| reply("unavailable", None))?;
    if !answer.ok() {
        return Err(stop(classify(&answer)));
    }
    let card = parse_card(&answer.body).ok_or_else(|| reply("unavailable", None))?;
    let (named, team_sync) =
        futures_util::join!(body_of(t, format!("{base}/groups")), team_sync(t));
    let context = Context {
        named: named.as_ref().map(parse_named).unwrap_or_default(),
        team_sync,
    };
    let audience = card::view(&card, &context);
    Ok(Read { card, audience })
}

/// One request a change makes, or none when the read already shows it.
enum Plan {
    Write(&'static str, String, Value),
    Nothing,
}

fn patch(base: &str, card: &Card, members: Vec<(String, String)>, reason: &str) -> Plan {
    let members: Vec<Value> = members
        .into_iter()
        .map(|(email, perm)| json!({"email": email, "perm": perm}))
        .collect();
    Plan::Write(
        "PATCH",
        base.to_owned(),
        json!({"members": members, "reason": reason, "expectedVersion": card.version}),
    )
}

fn same_email(grant: &Grant, email: &str) -> bool {
    grant
        .email
        .as_deref()
        .is_some_and(|known| known.eq_ignore_ascii_case(email))
}

fn add_person(base: &str, card: &Card, email: &str) -> Plan {
    if card
        .members
        .iter()
        .any(|grant| same_email(grant, email) && reads(&grant.perm))
    {
        return Plan::Nothing;
    }
    let known = card.members.iter().any(|grant| same_email(grant, email));
    let mut members = members_after(card, |grant| {
        Some(if same_email(grant, email) {
            "rw".into()
        } else {
            grant.perm.clone()
        })
    });
    if !known {
        members.push((email.to_owned(), "r".into()));
    }
    patch(base, card, members, "desktop audience: share with a person")
}

fn remove_person(base: &str, card: &Card, user_id: &str) -> Plan {
    let members = members_after(card, |grant| {
        match (grant.user_id == user_id, grant.perm.as_str()) {
            (true, "rw") => Some("w".into()),
            (true, _) => None,
            (false, perm) => Some(perm.into()),
        }
    });
    patch(base, card, members, "desktop audience: remove a person")
}

fn workspace_plan(read: &Read, base: &str) -> Option<Plan> {
    let members: Vec<&str> = read
        .card
        .members
        .iter()
        .filter(|grant| grant.member && reads(&grant.perm))
        .filter_map(|grant| grant.email.as_deref())
        .collect();
    read.audience.can_share_workspace.then(|| {
        Plan::Write(
            "PUT",
            format!("{base}/audience"),
            json!({"audience": "workspace", "members": members}),
        )
    })
}

/// The change `request` asks for, against `read`; `None` when the read does
/// not offer it.
fn plan(read: &Read, base: &str, request: &SessionAudienceChange) -> Option<Plan> {
    let people = read.audience.can_edit_people;
    match request.action {
        SessionAudienceAction::MakePrivate if !read.audience.can_make_private => {
            Some(Plan::Nothing)
        }
        SessionAudienceAction::MakePrivate => Some(Plan::Write(
            "PUT",
            format!("{base}/audience"),
            json!({"audience": "private"}),
        )),
        SessionAudienceAction::ShareWorkspace => workspace_plan(read, base),
        SessionAudienceAction::AddPerson if people => Some(add_person(
            base,
            &read.card,
            &email(request.email.as_deref())?,
        )),
        SessionAudienceAction::RemovePerson if people => {
            let user = request.user_id.as_deref()?.trim();
            read.audience
                .people
                .iter()
                .any(|person| person.user_id == user)
                .then(|| remove_person(base, &read.card, user))
        }
        SessionAudienceAction::AddPerson | SessionAudienceAction::RemovePerson => None,
    }
}

fn done(audience: SessionAudience) -> SessionAudienceAnswer {
    SessionAudienceAnswer {
        ok: true,
        audience: Some(audience),
        ..SessionAudienceAnswer::default()
    }
}

/// The answer after a write failed with `code`: the session read again where
/// that helps the person see where things stand.
async fn after_failure(t: &dyn Transport, base: &str, code: &'static str) -> SessionAudienceAnswer {
    reply(code, read(t, base).await.ok().map(|read| read.audience))
}

/// Answers `sessions.audience` for `session_id`.
pub(crate) async fn show(t: &dyn Transport, session_id: &str) -> SessionAudienceAnswer {
    let Some(base) = access_path(session_id) else {
        return reply("invalid_request", None);
    };
    match read(t, &base).await {
        Ok(read) => done(read.audience),
        Err(failed) => failed,
    }
}

/// Answers one `sessions.audience.change`.
pub(crate) async fn change(
    t: &dyn Transport,
    request: &SessionAudienceChange,
) -> SessionAudienceAnswer {
    let Some(base) = access_path(&request.session_id) else {
        return reply("invalid_request", None);
    };
    for _ in 0..2 {
        let current = match read(t, &base).await {
            Ok(current) => current,
            Err(failed) => return failed,
        };
        let (method, path, body) = match plan(&current, &base, request) {
            None => return reply("invalid_request", Some(current.audience)),
            Some(Plan::Nothing) => return done(current.audience),
            Some(Plan::Write(method, path, body)) => (method, path, body),
        };
        let Ok(answer) = t.send(method, path, Some(body)).await else {
            return after_failure(t, &base, "outcome_unknown").await;
        };
        if answer.ok() {
            return show(t, &request.session_id).await;
        }
        match classify(&answer) {
            Failure::Retry => continue,
            Failure::Unknown => return after_failure(t, &base, "outcome_unknown").await,
            Failure::Code(code) => return reply(code, Some(current.audience)),
        }
    }
    after_failure(t, &base, "changed").await
}

/// One session's label: `Some(None)` when there is none to show (not the
/// person's, or no access list), `None` when it could not be read.
async fn label_of(t: &dyn Transport, session_id: String) -> Option<SessionAudienceLabel> {
    let base = access_path(&session_id)?;
    let answer = t.send("GET", base.clone(), None).await.ok()?;
    let label = if matches!(answer.status, 403 | 404) {
        None
    } else {
        let card = parse_card(&answer.body).filter(|_| answer.ok())?;
        let named = body_of(t, format!("{base}/groups")).await;
        let context = Context {
            named: named.as_ref().map(parse_named).unwrap_or_default(),
            team_sync: None,
        };
        Some(card::view(&card, &context).label)
    };
    Some(SessionAudienceLabel { session_id, label })
}

/// Answers `sessions.audience.labels`: each session's label, a few read at
/// once, in the order asked.
pub(crate) async fn labels(t: &dyn Transport, session_ids: &[String]) -> SessionAudienceLabels {
    let mut wanted: Vec<String> = Vec::new();
    for id in session_ids.iter().map(|id| id.trim()) {
        if wanted.len() < LABELS_MAX && !wanted.iter().any(|seen| seen == id) {
            wanted.push(id.to_owned());
        }
    }
    let mut labels = Vec::new();
    for chunk in wanted.chunks(LABELS_AT_ONCE) {
        let reads: Vec<_> = chunk.iter().cloned().map(|id| label_of(t, id)).collect();
        labels.extend(
            futures_util::future::join_all(reads)
                .await
                .into_iter()
                .flatten(),
        );
    }
    SessionAudienceLabels { labels }
}

/// Answers `method`, or `None` when it is not one of these. `uploader`'s
/// attached install names the workspace the uploaded sessions went to.
pub async fn call(
    core: &Core,
    uploader: &Uploader,
    method: &str,
    raw: Value,
) -> Option<Result<Value, RpcError>> {
    if !matches!(
        method,
        method::SessionsAudience::NAME
            | method::SessionsAudienceChange::NAME
            | method::SessionsAudienceLabels::NAME
    ) {
        return None;
    }
    let target = uploader.target();
    let person = workspace(target.as_ref()).map(|(site, workspace)| Person {
        cloud: &*core.plugins.cloud,
        site,
        workspace,
    });
    let person = person.as_ref();
    Some(match method {
        method::SessionsAudience::NAME => {
            answer::<method::SessionsAudience, _>(raw, |params| async move {
                Ok(match person {
                    Some(person) => show(person, &params.session_id).await,
                    None => reply("not_found", None),
                })
            })
            .await
        }
        method::SessionsAudienceChange::NAME => {
            answer::<method::SessionsAudienceChange, _>(raw, |params| async move {
                Ok(match person {
                    Some(person) => change(person, &params).await,
                    None => reply("not_found", None),
                })
            })
            .await
        }
        _ => {
            answer::<method::SessionsAudienceLabels, _>(raw, |params| async move {
                Ok(match person {
                    Some(person) => labels(person, &params.session_ids).await,
                    None => SessionAudienceLabels::default(),
                })
            })
            .await
        }
    })
}
