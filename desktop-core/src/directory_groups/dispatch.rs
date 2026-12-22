//! The `directory_groups.*` bridge methods: where the workspace is, and
//! which `Directory` call answers each method.

use super::*;
use crate::history::uploader::Uploader;
use crate::session_access_groups::as_person;
use agent_relay_node::relay::contract::answer;
use agent_relay_node::relay::daemon::Core;

fn unavailable() -> DirectoryGroupsAnswer {
    groups_answer(
        DirectoryGroupsOutcome::Unavailable,
        false,
        Some(Vec::new()),
        None,
    )
}

fn members_unavailable() -> DirectoryGroupMembersAnswer {
    members_answer(
        DirectoryGroupsOutcome::Unavailable,
        false,
        Some(Vec::new()),
        &[],
        None,
    )
}

/// The site and workspace of the attached history install, as for a
/// session's shared groups; `None` while none is attached or it names no
/// workspace.
fn place(uploader: &Uploader) -> Option<(String, String)> {
    let target = uploader.target()?;
    let workspace = target.workspace_id.as_deref()?.trim();
    (!workspace.is_empty() && !target.site_url.is_empty())
        .then(|| (target.site_url.clone(), workspace.to_owned()))
}

/// Answers `method`, or `None` when this module has no such method. Nothing
/// is asked while no workspace is attached.
pub async fn call(
    core: &Core,
    uploader: &Uploader,
    method: &str,
    raw: Value,
) -> Option<Result<Value, RpcError>> {
    if !method.starts_with("directory_groups.") {
        return None;
    }
    let cloud = &*core.plugins.cloud;
    let Some((site, workspace)) = place(uploader) else {
        return without_workspace(method, raw).await;
    };
    let site = site.as_str();
    let directory = Directory::new(
        move |method, path: String, body| async move {
            as_person(cloud, site, method, &path, body).await
        },
        &workspace,
        cloud.account().and_then(|account| account.user_id),
        STALE_RETRY,
    );
    dispatch(&directory, method, raw).await
}

/// Each method's answer through `directory`, after checking its params.
async fn dispatch<F, Fut>(
    directory: &Directory<F>,
    method: &str,
    raw: Value,
) -> Option<Result<Value, RpcError>>
where
    F: Fn(&'static str, String, Option<Value>) -> Fut,
    Fut: Future<Output = Result<Answer, Unreachable>>,
{
    Some(match method {
        method::DirectoryGroupsList::NAME => {
            answer::<method::DirectoryGroupsList, _>(
                raw,
                |_| async move { Ok(directory.list().await) },
            )
            .await
        }
        method::DirectoryGroupsCreate::NAME => {
            answer::<method::DirectoryGroupsCreate, _>(raw, |params| async move {
                Ok(directory.create(&valid_name(&params.display_name)?).await)
            })
            .await
        }
        method::DirectoryGroupsRename::NAME => {
            answer::<method::DirectoryGroupsRename, _>(raw, |params| async move {
                let group_id = valid_group(&params.group_id)?;
                let name = valid_name(&params.display_name)?;
                Ok(directory.rename(group_id, &name).await)
            })
            .await
        }
        method::DirectoryGroupsRetire::NAME => {
            answer::<method::DirectoryGroupsRetire, _>(raw, |params| async move {
                Ok(directory.retire(valid_group(&params.group_id)?).await)
            })
            .await
        }
        method::DirectoryGroupsMembers::NAME => {
            answer::<method::DirectoryGroupsMembers, _>(raw, |params| async move {
                Ok(directory.members(valid_group(&params.group_id)?).await)
            })
            .await
        }
        method::DirectoryGroupsMembersAdd::NAME => {
            answer::<method::DirectoryGroupsMembersAdd, _>(raw, |params| async move {
                let group_id = valid_group(&params.group_id)?;
                let user_id = valid_user(&params.user_id)?;
                Ok(directory.add_member(group_id, user_id).await)
            })
            .await
        }
        method::DirectoryGroupsMembersRemove::NAME => {
            answer::<method::DirectoryGroupsMembersRemove, _>(raw, |params| async move {
                let group_id = valid_group(&params.group_id)?;
                let user_id = valid_user(&params.user_id)?;
                Ok(directory.remove_member(group_id, user_id).await)
            })
            .await
        }
        _ => return None,
    })
}

async fn groups_unavailable<P>(_: P) -> Result<DirectoryGroupsAnswer, RpcError> {
    Ok(unavailable())
}

async fn members_unavailable_for<P>(_: P) -> Result<DirectoryGroupMembersAnswer, RpcError> {
    Ok(members_unavailable())
}

/// With no workspace attached: each method answers `unavailable`, and
/// nothing is asked.
async fn without_workspace(method: &str, raw: Value) -> Option<Result<Value, RpcError>> {
    Some(match method {
        method::DirectoryGroupsList::NAME => {
            answer::<method::DirectoryGroupsList, _>(raw, groups_unavailable).await
        }
        method::DirectoryGroupsCreate::NAME => {
            answer::<method::DirectoryGroupsCreate, _>(raw, groups_unavailable).await
        }
        method::DirectoryGroupsRename::NAME => {
            answer::<method::DirectoryGroupsRename, _>(raw, groups_unavailable).await
        }
        method::DirectoryGroupsRetire::NAME => {
            answer::<method::DirectoryGroupsRetire, _>(raw, groups_unavailable).await
        }
        method::DirectoryGroupsMembers::NAME => {
            answer::<method::DirectoryGroupsMembers, _>(raw, members_unavailable_for).await
        }
        method::DirectoryGroupsMembersAdd::NAME => {
            answer::<method::DirectoryGroupsMembersAdd, _>(raw, members_unavailable_for).await
        }
        method::DirectoryGroupsMembersRemove::NAME => {
            answer::<method::DirectoryGroupsMembersRemove, _>(raw, members_unavailable_for).await
        }
        _ => return None,
    })
}
