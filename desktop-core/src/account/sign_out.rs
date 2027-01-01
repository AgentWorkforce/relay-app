//! Sign-out and dependent provider credential revocation.
use super::*;
impl Account {
    // Sign-out.

    /// Signs out: forgets and revokes the Cloud session, stops every
    /// uploader command, and disconnects this computer's install.
    pub async fn sign_out(&self) -> Result<(), RpcError> {
        self.native_claude_chat.invalidate();
        // Cancelling setup releases its credential lease before waiting for
        // refresh maintenance. Sign-out must not wait for a stuck child.
        self.prepare_sign_out();
        let _providers = self.provider_credentials.lock().await;
        self.revoke_provider_credentials().await;
        // Lock order: provider_credentials, relay_node_mint, then
        // refreshing. A relay-node mint in flight takes refreshing (to renew
        // the session) while it holds relay_node_mint, so sign-out waits for
        // it here first, cutting a Retry-After it waits out short: the token
        // it mints is then in the keychain, and taken out below. Nothing that
        // holds refreshing waits for relay_node_mint.
        let mut mint = self.relay_node_mint.wait_for_sign_out().await;
        let (session, clear_queued, forgotten) = {
            // A refresh in flight finishes first, then sees the new epoch.
            let _one = self.refreshing.lock().await;
            self.epoch.fetch_add(1, Ordering::SeqCst);
            // A gate-only install's relay-node tokens always leave the
            // keychain, their secrets first: each is then deleted at Control
            // with the session's bearer, renewed first when stale, and its id
            // stays behind as a pending revoke, for the next sign-in's mint,
            // until Control answers it gone. Awaited before the session
            // leaves the store: from then on the queued identity clear, or
            // the revoke below, revokes it, and a DELETE after that would be
            // refused, leaving the token live. Each DELETE is bounded by its
            // timeout.
            self.delete_relay_node_tokens(&mut mint).await;
            // The latest saved session: another process may have rotated it.
            let outcome = match self.core() {
                Some(core) => core
                    .store
                    .update_latest(|store| {
                        let queued = store.queue_desktop_identity_clear(true);
                        (store.cloud_session.take(), queued)
                    })
                    .map_err(|error| error.to_string()),
                None => self.save_session(None).map(|_| (None, false)),
            };
            match outcome {
                Ok((session, queued)) => (session, queued, Ok(())),
                Err(error) => (self.load_session(), false, Err(error)),
            }
        };
        drop(mint);
        // Including a setup's `cloud install`, which has no install yet.
        let _ = self.uploader.runner().cancel_all().await;
        // Revoked by the identity clear when one was queued; the relay-node
        // tokens' DELETEs have already been answered either way.
        if let Some(session) = session.filter(|_| !clear_queued) {
            tokio::spawn(async move { crate::cloud_api::revoke(&session).await });
        }
        self.forget_account_in_core().await;
        *self
            .identity
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        *self
            .workspace_name_retry
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Retry::default();
        if let Some(telemetry) = &self.telemetry {
            telemetry.reset_identity();
        }
        if let Some(target) = self.uploader.target() {
            *self
                .pending_disconnect
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(target);
        }
        self.uploader.attach(None);
        self.show_install(None);
        // The organization's settings policy goes with the account; a lift
        // that fails here is tried again on each supervision tick.
        self.apply_workspace_settings();
        // Messaging's push channel follows the account.
        if let Some(core) = self.core() {
            core.sync_agents().await;
        }
        forgotten.map_err(|message| RpcError::new(ErrorKind::StoreFailed, message))?;
        self.finish_pending_disconnect().await
    }

    /// Takes this sign-in's relay-node tokens out of the keychain, then
    /// deletes them at Control with the latest saved session's bearer,
    /// renewed first when it is stale (sign-out already holds
    /// `refreshing`), best effort. The secret always leaves the keychain;
    /// a token's id stays there as a pending revoke until Control answers
    /// it is gone (2xx or 404), and the next sign-in's mint deletes the ids
    /// left with its own bearer. With no token nothing is sent; with no
    /// usable session, no `DELETE`.
    async fn delete_relay_node_tokens(&self, mint: &mut relay_node_token::MintProgress) {
        let node_tokens = self.forget_relay_node_token(mint).await;
        if node_tokens.is_empty() {
            return;
        }
        let site = self.relay_node_site();
        let Kept::Usable(session) = self.kept_session_for_sign_out(&site).await else {
            return;
        };
        for (workspace, ids) in node_tokens {
            self.revoke_relay_node_tokens(
                &session.site_url,
                &session.access_token,
                &workspace,
                ids,
            )
            .await;
        }
    }
}
