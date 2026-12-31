use super::*;

impl Identities {
    pub(super) async fn retry_desktop_identity_clears(&self) {
        let pending = self.store.read(|store| {
            store
                .desktop_identity_clears_pending
                .clone()
                .unwrap_or_default()
        });
        for clear in pending {
            let Ok(session) = self.send_desktop_identity_clear(&clear).await else {
                // One old credential must not starve the current account's
                // upsert. It remains durable and is retried on supervision.
                continue;
            };
            // Cloud no longer holds what it last accepted from this source,
            // so the current set is sent again on this pass.
            self.state.forget_synced();
            if clear.revoke_after {
                crate::cloud_api::revoke(&session).await;
            }
            let request_id = clear.request_id.clone();
            let _ = self.store.update(|store| {
                if let Some(clears) = store.desktop_identity_clears_pending.as_mut() {
                    clears.retain(|current| current.request_id != request_id);
                    if clears.is_empty() {
                        store.desktop_identity_clears_pending = None;
                    }
                }
            });
        }
    }

    async fn send_desktop_identity_clear(
        &self,
        clear: &DesktopIdentityClear,
    ) -> Result<CloudSession, CloudError> {
        let body = || json!({"source_id": clear.source_id, "identities": []});
        let mut session = match self.fresh_clear_session(clear).await {
            Ok(session) => session,
            Err(saved_error) => {
                return self
                    .send_clear_with_current_account(clear, body())
                    .await
                    .map(|_| clear.session.clone())
                    .map_err(|current_error| {
                        if current_error == CloudError::Rejected {
                            saved_error
                        } else {
                            current_error
                        }
                    });
            }
        };
        match cleared(
            cloud_session::api(
                &session.site_url,
                &session.access_token,
                "PUT",
                &path(&clear.workspace_id),
                Some(body()),
            )
            .await,
        ) {
            Ok(()) => return Ok(session),
            Err(CloudError::Rejected)
                if can_refresh(&session, agent_relay_node::relay::state::now_ms()) =>
            {
                if let Ok(refreshed) = self.refresh_clear_session(clear, &session).await {
                    session = refreshed;
                    if cleared(
                        cloud_session::api(
                            &session.site_url,
                            &session.access_token,
                            "PUT",
                            &path(&clear.workspace_id),
                            Some(body()),
                        )
                        .await,
                    )
                    .is_ok()
                    {
                        return Ok(session);
                    }
                }
            }
            Err(_) => {}
        }
        // A later sign-in by the same owner can finish a clear whose saved
        // credential expired. Cloud still proves ownership and workspace.
        self.send_clear_with_current_account(clear, body())
            .await
            .map(|_| session)
    }

    async fn send_clear_with_current_account(
        &self,
        clear: &DesktopIdentityClear,
        body: Value,
    ) -> Result<(), CloudError> {
        let same_workspace = self
            .plugins
            .cloud
            .account()
            .is_some_and(|account| account.workspace_id == clear.workspace_id);
        if !same_workspace {
            return Err(CloudError::Rejected);
        }
        cleared(
            self.plugins
                .cloud
                .request("PUT", path(&clear.workspace_id), Some(body))
                .await,
        )
    }

    async fn fresh_clear_session(
        &self,
        clear: &DesktopIdentityClear,
    ) -> Result<CloudSession, CloudError> {
        let session = clear.session.clone();
        let now = agent_relay_node::relay::state::now_ms();
        if access_is_fresh(&session, FRESH_MARGIN, now) || !can_refresh(&session, now) {
            return Ok(session);
        }
        self.refresh_clear_session(clear, &session).await
    }

    /// Refreshes the clear's session under the store's session refresh lock,
    /// from what the store holds now: a copy another holder already rotated
    /// is used as it is. The new pair replaces every copy of the old one, the
    /// kept session included when the clear shares it, so no holder is left
    /// with a refresh token Cloud has retired.
    async fn refresh_clear_session(
        &self,
        clear: &DesktopIdentityClear,
        seen: &CloudSession,
    ) -> Result<CloudSession, CloudError> {
        let _lock = self
            .store
            .lock_session_refresh()
            .await
            .ok_or(CloudError::Unreachable)?;
        self.store.reload().map_err(|_| CloudError::Unreachable)?;
        let request_id = clear.request_id.clone();
        let current = self
            .store
            .read(|store| {
                store
                    .desktop_identity_clears_pending
                    .iter()
                    .flatten()
                    .find(|pending| pending.request_id == request_id)
                    .map(|pending| pending.session.clone())
            })
            .unwrap_or_else(|| seen.clone());
        if &current != seen {
            return Ok(current);
        }
        let refreshed = cloud_session::refresh(&current).await?;
        self.store
            .update_latest(|store| store.rotate_session(&current, Some(&refreshed)))
            .map_err(|_| CloudError::Unreachable)?;
        Ok(refreshed)
    }
}
