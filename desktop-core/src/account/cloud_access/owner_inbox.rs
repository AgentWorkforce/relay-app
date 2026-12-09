//! Person-only inbox writes, bound to the sign-in that listed the item.

use super::super::*;
use crate::coordination_advisories::Principal;
use crate::owner_inbox::InboxAccess;

impl InboxAccess for Account {
    fn post<'a>(
        &'a self,
        principal: &'a Principal,
        path: String,
        body: Value,
    ) -> BoxFuture<'a, Result<Value, CloudError>> {
        Box::pin(async move {
            let user = principal.user_id.as_deref().ok_or(CloudError::SignedOut)?;
            let check = self
                .pinned_context(&principal.site, &principal.workspace_id, user)
                .ok_or(CloudError::SignedOut)?;
            let site = &check.target.site_url;
            let ensure_current = || {
                if self.health_is_current(&check)
                    && self.identity_sync_generation() == principal.generation
                {
                    Ok(())
                } else {
                    Err(CloudError::SignedOut)
                }
            };
            let credential = || async {
                ensure_current()?;
                let credential = self
                    .desktop_credential(&check, agent_relay_node::relay::state::now_ms(), false)
                    .await;
                ensure_current()?;
                credential.map(|(bearer, _)| bearer)
            };

            let bearer = credential().await?;
            let result = cloud_session::api(site, &bearer, "POST", &path, Some(body.clone())).await;
            ensure_current()?;
            if !matches!(result, Err(CloudError::Rejected)) {
                return result;
            }

            // Renewal can return a replacement session kept during the
            // request. Prove its account and workspace again before retrying.
            let renewed = self.renew_for_health(site, &bearer).await;
            ensure_current()?;
            renewed?;
            let bearer = credential().await?;
            let result = cloud_session::api(site, &bearer, "POST", &path, Some(body)).await;
            ensure_current()?;
            result
        })
    }
}
