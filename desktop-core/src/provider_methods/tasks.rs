//! A bounded authenticated proxy, never an arbitrary URL or launcher.
use crate::contract::method;
use agent_relay_node::relay::{
    cloud_session::segment,
    contract::answer,
    daemon::Core,
    protocol::{ErrorKind, RpcError},
};
use serde_json::Value;
use std::sync::Arc;

fn route(operation: &str, id: Option<&str>) -> Result<(&'static str, String), RpcError> {
    let task = || -> Result<String, RpcError> {
        let id = id
            .filter(|s| {
                !s.is_empty()
                    && s.len() <= 128
                    && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            })
            .ok_or_else(|| RpcError::invalid_params("Give a task id."))?;
        Ok(format!("/tasks/{}", segment(id)))
    };
    Ok(match operation {
        "list" => ("GET", "/tasks".into()),
        "targets" => ("GET", "/spawn-targets".into()),
        "create" => ("POST", "/tasks".into()),
        "get" => ("GET", task()?),
        "update" => ("PATCH", task()?),
        "spawn" => ("POST", format!("{}/spawn", task()?)),
        _ => return Err(RpcError::invalid_params("Unknown task operation.")),
    })
}
pub(super) async fn call(
    core: &Arc<Core>,
    name: &str,
    raw: &Value,
) -> Option<Result<Value, RpcError>> {
    if name != method::TasksRequest::NAME {
        return None;
    }
    Some(
        answer::<method::TasksRequest, _>(raw.clone(), |params| async move {
            let account = core.plugins.cloud.account().ok_or_else(|| {
                RpcError::new(ErrorKind::NotSignedIn, "Sign in to view workspace tasks.")
            })?;
            if params.workspace_id != account.workspace_id {
                return Err(RpcError::invalid_params(
                    "The workspace changed. Reopen Tasks and try again.",
                ));
            }
            let (verb, suffix) = route(&params.operation, params.task_id.as_deref())?;
            let mut path = format!("/workspaces/{}{}", segment(&account.workspace_id), suffix);
            if matches!(params.operation.as_str(), "list" | "get") {
                if let Some(timezone) = params.timezone {
                    path.push_str(&format!("?timezone={}", segment(&timezone)));
                }
            }
            core.plugins
                .cloud
                .request(verb, path, params.body)
                .await
                .map_err(|e| RpcError::cloud(&e))
        })
        .await,
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn limits_routes_to_workspace_tasks() {
        assert_eq!(
            route("get", Some("task-1")).unwrap(),
            ("GET", "/tasks/task-1".into())
        );
        assert!(route("delete", Some("example")).is_err());
        assert!(route("update", Some("../other")).is_err());
        assert!(route("spawn", None).is_err());
        assert_eq!(
            route("spawn", Some("task-1")).unwrap(),
            ("POST", "/tasks/task-1/spawn".into())
        );
    }
}
