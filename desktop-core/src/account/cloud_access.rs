//! `Account` as the daemon's `CloudAccess`: every Cloud call made as the
//! person goes through `request`, which refreshes the kept session and
//! retries once when Cloud refuses it. The node's `relay_node_credential`
//! hook answers from memory (`relay_node_credential`). Owner-bot input is
//! attested through `request` too (`owner_input`).

use super::*;
use crate::client_telemetry;
use agent_relay_node::relay::cloud_http;
use agent_relay_node::relay::cloud_session::{OwnerInputBinding, OwnerInputVerdict};

mod owner_input;

impl CloudAccess for Account {
    fn may_sync_identities(&self) -> bool {
        self.identity_sync_allowed()
    }

    fn identity_sync_generation(&self) -> u64 {
        self.attempt
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .id
    }

    fn agent_owner(&self) -> Option<AgentOwner> {
        let install = self.uploader.install()?;
        Some(AgentOwner {
            user_id: install.target.account_id?,
            workspace_id: install.target.workspace_id,
        })
    }

    fn account(&self) -> Option<CloudAccount> {
        let identity = self
            .identity
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        if let Some(install) = self.uploader.install() {
            return Some(CloudAccount {
                site_url: install.target.site_url,
                workspace_id: install.target.workspace_id?,
                user_id: install.target.account_id.or(identity.map(|i| i.user_id)),
            });
        }
        let session = self.load_session()?;
        let workspace = self.core()?.store.read(|s| {
            s.cloud
                .as_ref()
                .and_then(|c| c.account_workspace_id.clone())
        })?;
        Some(CloudAccount {
            site_url: session.site_url,
            workspace_id: workspace,
            user_id: identity.map(|i| i.user_id),
        })
    }

    fn attest_owner_input(&self, binding: OwnerInputBinding) -> BoxFuture<'_, OwnerInputVerdict> {
        Box::pin(owner_input::verdict(self, binding))
    }

    fn credential(&self, refused: Option<Secret>) -> BoxFuture<'_, Option<(String, Secret)>> {
        Box::pin(self.pinned_credential(refused))
    }

    fn device_token(&self) -> BoxFuture<'_, Option<Secret>> {
        Box::pin(self.device_bearer())
    }

    fn relay_node_credential(&self) -> Result<cloud_session::RelayNodeCredential, Option<String>> {
        self.held_relay_node_credential()
    }

    fn request(
        &self,
        method: &'static str,
        path: String,
        body: Option<Value>,
    ) -> BoxFuture<'_, Result<Value, CloudError>> {
        Box::pin(async move {
            self.request_status(method, path, body)
                .await
                .map(|(_, value)| value)
        })
    }
}

impl Account {
    /// `CloudAccess::request`, keeping the 2xx status Cloud answered with
    /// (owner input accepts only a 200).
    async fn request_status(
        &self,
        method: &'static str,
        path: String,
        body: Option<Value>,
    ) -> Result<(u16, Value), CloudError> {
        let account = self.account().ok_or(CloudError::SignedOut)?;
        let site = account.site_url;
        let workspace = &account.workspace_id;
        let telemetry =
            (path == crate::history::operator_policy::access_me_path(workspace)).then(|| {
                self.operator_policy
                    .workspace_policies()
                    .applied_revision(workspace)
            });
        let answer = async {
            let (bearer, kept) = self.request_bearer(&site).await?;
            let revision = self.refusal_revision();
            match send(&site, &bearer, method, &path, body.clone(), telemetry).await {
                Err(CloudError::Rejected) if kept => {
                    // Revoked or expired server-side despite looking fresh:
                    // renew once; a session Cloud refuses is forgotten, one
                    // it could not answer for is kept.
                    let renewed = self.renew(&site, &bearer).await?;
                    let revision = self.refusal_revision();
                    let retried =
                        send(&site, &renewed.access_token, method, &path, body, telemetry).await;
                    if matches!(retried, Err(CloudError::Rejected)) {
                        self.note_refused(&renewed);
                    }
                    retried.map(|value| (value, Some((renewed.access_token, revision))))
                }
                other => other.map(|value| (value, kept.then_some((bearer, revision)))),
            }
        }
        .await;
        if let Ok((_, Some((bearer, revision)))) = &answer {
            self.note_cloud_success(bearer, *revision);
        }
        self.note_credential(&answer);
        answer.map(|(value, _)| value)
    }
}

/// One call as the person, giving the 2xx status and its JSON. `access/me`
/// (`telemetry` set, with the workspace policy revision applied, if any)
/// tells Cloud the release, platform and revision for the fleet view; every
/// other call goes as `cloud_session::api` does.
async fn send(
    site: &str,
    bearer: &Secret,
    method: &'static str,
    path: &str,
    body: Option<Value>,
    telemetry: Option<Option<i64>>,
) -> Result<(u16, Value), CloudError> {
    if let Some(revision) = telemetry {
        return client_telemetry::api(site, bearer, method, path, body, revision).await;
    }
    // `cloud_session::api`, which drops the status.
    let answer = cloud_http::send(
        method,
        format!("{}{path}", cloud_session::api_base(site)),
        Some(bearer.expose().to_string()),
        body,
        cloud_session::timeout_for(path),
    )
    .await
    .map_err(|_| CloudError::Unreachable)?;
    if answer.ok() {
        Ok((answer.status, answer.body))
    } else {
        Err(cloud_session::status_error(&answer))
    }
}
