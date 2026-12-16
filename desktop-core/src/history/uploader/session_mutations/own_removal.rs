use super::super::*;

impl Uploader {
    /// A separate, held member-only request. The probe makes no local store
    /// changes; the receiver must own the per-member upload fence.
    pub async fn sessions_own_removal(
        &self,
        request: &crate::contract::account::OwnRemovalParams,
    ) -> Result<Value, RpcError> {
        if !cfg!(feature = "own-upload-removal-preview") {
            return Err(RpcError::new(
                ErrorKind::Refused,
                "Removing your Cloud copy is not available yet.",
            ));
        }
        if request.source.trim().is_empty()
            || request.session_id.trim().is_empty()
            || request.source.len() > 512
            || request.session_id.len() > 512
            || request.source.starts_with('-')
            || request.session_id.starts_with('-')
            || request.source.chars().any(char::is_control)
            || request.session_id.chars().any(char::is_control)
        {
            return Err(RpcError::invalid_params("Invalid session identity."));
        }
        let target = self.attached_for_delete()?;
        if target.site_url != request.expected_site_url
            || target.account_id.as_deref() != Some(request.expected_account_id.as_str())
            || target.workspace_id.as_deref() != Some(request.expected_workspace_id.as_str())
        {
            return Err(RpcError::new(
                ErrorKind::Refused,
                "The upload connection changed. Refresh sessions and try again.",
            ));
        }
        self.runner
            .run(
                command::sessions_own_removal(&target, &request.source, &request.session_id),
                Some(Duration::from_secs(90)),
            )
            .await
            .map_err(Into::into)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn request(source: &str, session_id: &str) -> crate::contract::account::OwnRemovalParams {
        crate::contract::account::OwnRemovalParams {
            expected_site_url: "https://agentrelay.com".into(),
            expected_account_id: "u1".into(),
            expected_workspace_id: "w1".into(),
            source: source.into(),
            session_id: session_id.into(),
        }
    }
    #[cfg(not(feature = "own-upload-removal-preview"))]
    #[tokio::test]
    async fn own_removal_is_unavailable_in_default_builds() {
        let uploader = Uploader::new(Arc::new(ProcessRunner::new(PathBuf::from("unused"))));
        let error = uploader
            .sessions_own_removal(&request("codex", "s1"))
            .await
            .unwrap_err();
        assert_eq!(
            error.message,
            "Removing your Cloud copy is not available yet."
        );
    }

    #[cfg(feature = "own-upload-removal-preview")]
    #[tokio::test]
    async fn own_removal_rpc_uses_the_512_byte_identity_limit() {
        let uploader = Uploader::new(Arc::new(ProcessRunner::new(PathBuf::from("unused"))));
        let allowed = "é".repeat(256);
        let too_long = "é".repeat(257);
        let valid = uploader
            .sessions_own_removal(&request(&allowed, &allowed))
            .await
            .unwrap_err();
        assert_eq!(valid.message, "Sign in to Agent Relay to upload sessions.");
        for (source, session_id) in [(&too_long, &allowed), (&allowed, &too_long)] {
            let error = uploader
                .sessions_own_removal(&request(source, session_id))
                .await
                .unwrap_err();
            assert_eq!(error.message, "Invalid session identity.");
        }
    }

    #[cfg(feature = "own-upload-removal-preview")]
    #[tokio::test]
    async fn own_removal_refuses_a_stale_ui_target() {
        let uploader = Uploader::new(Arc::new(ProcessRunner::new(PathBuf::from("unused"))));
        uploader.attach(Install::from_json(&json!({
            "site_url": "https://agentrelay.com", "account_id": "u1", "workspace_id": "w1"
        })));
        for field in ["site", "account", "workspace"] {
            let mut stale = request("codex", "s1");
            match field {
                "site" => stale.expected_site_url = "https://other.example".into(),
                "account" => stale.expected_account_id = "u2".into(),
                _ => stale.expected_workspace_id = "w2".into(),
            }
            let error = uploader.sessions_own_removal(&stale).await.unwrap_err();
            assert_eq!(
                error.message,
                "The upload connection changed. Refresh sessions and try again."
            );
        }
    }
}
