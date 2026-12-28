//! Person-only management. A hosted tool call cannot establish a native route.
use super::*;
use crate::contract::{claude_chat::*, method};
use agent_relay_node::relay::contract::{answer, Done};
use agent_relay_node::relay::daemon::{CallContext, Core};
use agent_relay_node::relay::protocol::{ErrorKind, RpcError};
use agent_relay_node::relay::store::SessionKind;
use std::sync::Arc;

const UNAVAILABLE: &str = "Claude Chat inbox delivery is unavailable. Check Claude cloud-session sharing, direct incoming-message delivery and Claude sign-in.";

fn refused(message: &str) -> RpcError {
    RpcError::new(ErrorKind::Refused, message)
}

fn account(core: &Core) -> Result<(CloudAccount, u64), RpcError> {
    let cloud = core.plugins.cloud.as_ref();
    let account = cloud
        .account()
        .filter(|a| a.user_id.is_some() && cloud.may_sync_identities())
        .ok_or_else(|| refused("Sign in to Agent Relay and connect this workspace first."))?;
    Ok((account, cloud.identity_sync_generation()))
}

fn still_bound(core: &Core, account: &CloudAccount, generation: u64) -> Result<(), RpcError> {
    if same_account(core.plugins.cloud.as_ref(), account)
        && core.plugins.cloud.identity_sync_generation() == generation
    {
        Ok(())
    } else {
        Err(refused(
            "The signed-in account changed. Open Claude inbox delivery again.",
        ))
    }
}

fn base(account: &CloudAccount) -> String {
    format!(
        "/workspaces/{}/messaging/claude-chat-routes",
        segment(&account.workspace_id)
    )
}

async fn request(
    core: &Core,
    account: &CloudAccount,
    generation: u64,
    method: &'static str,
    path: String,
    body: Value,
) -> Result<Value, RpcError> {
    still_bound(core, account, generation)?;
    let options_request = method == "GET" && path.ends_with("/claude-chat-routes");
    let answer = core
        .plugins
        .cloud
        .request_for_account(account, generation, method, path, body)
        .await
        .map_err(|error| RpcError::cloud(&error))?;
    still_bound(core, account, generation)?;
    if options_request && matches!(answer.status, 404 | 405) {
        return Err(refused(
            "This site does not support Claude Chat inbox delivery yet.",
        ));
    }
    if !answer.ok() {
        return Err(RpcError::cloud(
            &agent_relay_node::relay::cloud_session::status_error(&answer),
        ));
    }
    Ok(answer.inner().clone())
}

#[derive(Deserialize)]
struct CloudRoute {
    #[serde(flatten)]
    route: Route,
    identity_id: String,
}

async fn options(
    core: &Arc<Core>,
    account: &CloudAccount,
    generation: u64,
) -> Result<ClaudeInboxOptions, RpcError> {
    let raw = match request(core, account, generation, "GET", base(account), Value::Null).await {
        Ok(raw) => raw,
        Err(error) => return Err(error),
    };
    let parse_error = || refused("Agent Relay returned unreadable Claude inbox destinations.");
    let targets: Vec<ClaudeInboxTarget> =
        serde_json::from_value(raw.get("targets").cloned().ok_or_else(parse_error)?)
            .map_err(|_| parse_error())?;
    let routes: Vec<CloudRoute> =
        serde_json::from_value(raw.get("routes").cloned().ok_or_else(parse_error)?)
            .map_err(|_| parse_error())?;
    if targets.len() > 1_000
        || routes.len() > 1_000
        || targets.iter().any(|t| !is_uuid(&t.identity_id))
    {
        return Err(parse_error());
    }
    let bindings = routes
        .into_iter()
        .filter(|r| r.route.belongs_to(account))
        .filter_map(|r| {
            let target = targets.iter().find(|t| t.identity_id == r.identity_id)?;
            Some(ClaudeInboxBinding {
                id: r.route.id,
                identity_id: r.identity_id,
                session_id: r.route.native_session_id,
                agent_name: target.agent_name.clone(),
            })
        })
        .collect();
    let mut report = ClaudeInboxOptions {
        targets,
        bindings,
        ..Default::default()
    };
    // Keep unlink available even when local sharing/delivery has been disabled.
    if core.claude_delivery_status().organization_hold {
        report.message = Some("Your organization holds incoming messages for approval. Hosted Claude inbox delivery is unavailable while that rule applies.".into());
        return Ok(report);
    }
    let organization = native::organization(core).await;
    still_bound(core, account, generation)?;
    let Some(_organization) = organization else {
        report.message = Some(UNAVAILABLE.into());
        return Ok(report);
    };
    still_bound(core, account, generation)?;
    let directory = core.plugins.sessions.clone();
    let discovered = tokio::task::spawn_blocking(move || directory.sessions())
        .await
        .map_err(|_| refused("Claude chats could not be listed. Try again."))?;
    let Some(workspace) = core.workspace() else {
        return Err(refused("Connect this workspace first."));
    };
    let eligible = discovered
        .into_iter()
        .filter(|s| s.live && s.target.kind == SessionKind::ClaudeCloud)
        .filter(|s| {
            core.store.read(|store| {
                store.registrations.iter().any(|r| {
                    r.target == s.target
                        && r.base_url == workspace.base_url
                        && r.workspace_key.as_ref() == Some(&workspace.key)
                })
            })
        })
        .collect::<Vec<_>>();
    let Some(policy) = &core.plugins.session_policy else {
        return Err(refused(UNAVAILABLE));
    };
    let admission = policy
        .admitted(core, eligible.iter().map(|s| s.target.clone()).collect())
        .await;
    still_bound(core, account, generation)?;
    report.sessions = eligible
        .into_iter()
        .filter(|s| admission.admits(&s.target))
        .map(|s| ClaudeInboxSession {
            session_id: s.target.id,
            title: s.title,
        })
        .collect();
    report
        .sessions
        .sort_by(|a, b| a.title.cmp(&b.title).then(a.session_id.cmp(&b.session_id)));
    report
        .sessions
        .dedup_by(|a, b| a.session_id == b.session_id);
    report.available = true;
    report.message = if report.targets.is_empty() {
        Some("Ask Claude to ‘Go on Agent Relay’, then refresh to choose its Relay inbox.".into())
    } else if report.sessions.is_empty() {
        Some("No shared Claude chats are on Relay on this computer. Turn on cloud-session sharing and put the chat on Relay first.".into())
    } else {
        None
    };
    Ok(report)
}

pub(crate) async fn call(
    core: &Arc<Core>,
    context: &CallContext,
    name: &str,
    raw: Value,
) -> Option<Result<Value, RpcError>> {
    if ![
        method::ClaudeInboxOptionsRead::NAME,
        method::ClaudeInboxBind::NAME,
        method::ClaudeInboxUnlink::NAME,
    ]
    .contains(&name)
    {
        return None;
    }
    if let Err(error) =
        agent_relay_node::relay::person_guard::admit_person_control(core, context).await
    {
        return Some(Err(error));
    }
    Some(match name {
        method::ClaudeInboxOptionsRead::NAME => answer::<method::ClaudeInboxOptionsRead, _>(raw, |_| async {
            let (account, generation) = account(core)?;
            options(core, &account, generation).await
        }).await,
        method::ClaudeInboxBind::NAME => answer::<method::ClaudeInboxBind, _>(raw, |params| async move {
            let (account, generation) = account(core)?;
            if !params.confirmed || !is_uuid(&params.identity_id) || !params.session_id.starts_with("cse_")
                || !agent_relay_node::relay::store::is_claude_session_id(&params.session_id) {
                return Err(refused("Choose a Relay inbox and a Claude chat, then confirm the link."));
            }
            let current = options(core, &account, generation).await?;
            if !current.available || !current.targets.iter().any(|t| t.identity_id == params.identity_id)
                || !current.sessions.iter().any(|s| s.session_id == params.session_id) {
                return Err(refused("This inbox or Claude chat is unavailable. Refresh and choose it again."));
            }
            let org = native::organization(core).await.ok_or_else(|| refused(UNAVAILABLE))?;
            let route = Route { id: agent_relay_node::relay::store::random_uuid(), user_id: account.user_id.clone().unwrap_or_default(),
                workspace_id: account.workspace_id.clone(), native_organization_id: org.clone(), native_session_id: params.session_id.clone() };
            if !native::ready(core, &account, generation, &route).await { return Err(refused(UNAVAILABLE)); }
            request(core, &account, generation, "PUT", base(&account), json!({ "identity_id": params.identity_id,
                "native_session_id": params.session_id, "native_organization_id": org, "confirmed": true })).await?;
            core.hub().invalidated(agent_relay_node::relay::state::Listing::Settings);
            Ok(Done {})
        }).await,
        _ => answer::<method::ClaudeInboxUnlink, _>(raw, |params| async move {
            let (account, generation) = account(core)?;
            if !is_uuid(&params.binding_id) { return Err(refused("Choose an existing inbox link.")); }
            request(core, &account, generation, "DELETE", format!("{}/{}", base(&account), segment(&params.binding_id)), Value::Null).await?;
            core.hub().invalidated(agent_relay_node::relay::state::Listing::Settings);
            Ok(Done {})
        }).await,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_relay_node::relay::daemon::{Config, Plugins};
    use agent_relay_node::relay::paths::CorePaths;
    use agent_relay_node::relay::sessions::{CallerMiss, DiscoveredSession, SessionDirectory};

    struct AgentCaller;
    impl SessionDirectory for AgentCaller {
        fn sessions(&self) -> Vec<DiscoveredSession> {
            Vec::new()
        }
        fn caller(&self, _pid: i32) -> Result<DiscoveredSession, CallerMiss> {
            Err(CallerMiss::Unattributed)
        }
    }

    #[tokio::test]
    async fn agents_cannot_list_bind_or_unlink_person_selected_inbox_destinations() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().to_path_buf();
        let config = Config {
            paths: CorePaths::for_socket(home.join("core.sock")).unwrap(),
            home: home.clone(),
            app_data_dir: home.join("app-data"),
            env: Default::default(),
            version: "test".into(),
            host_name: "test".into(),
            rediscover_every: std::time::Duration::from_secs(3600),
            push_timing: Default::default(),
            delivery_timing: Default::default(),
        };
        let (core, _signals) = Core::with_plugins(
            config,
            Plugins {
                sessions: Arc::new(AgentCaller),
                ..Plugins::default()
            },
        );
        let context = CallContext {
            peer_pid: Some(4105),
            connection_id: Some(1),
        };
        for method in [
            method::ClaudeInboxOptionsRead::NAME,
            method::ClaudeInboxBind::NAME,
            method::ClaudeInboxUnlink::NAME,
        ] {
            let error = call(&core, &context, method, json!({}))
                .await
                .unwrap()
                .unwrap_err();
            assert_eq!(error.data.kind, ErrorKind::Refused);
            assert!(
                error.message.contains("inside an agent session"),
                "{error:?}"
            );
        }
    }
}
