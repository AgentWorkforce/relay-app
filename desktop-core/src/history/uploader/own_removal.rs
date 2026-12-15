//! Held member-only Cloud copy removal. The probe changes no local store.

use super::{command, Uploader};
use agent_relay_node::relay::protocol::{ErrorKind, RpcError};
use serde_json::Value;
use std::time::Duration;

impl Uploader {
    /// The receiver must own the per-member upload fence.
    pub async fn sessions_own_removal(
        &self,
        source: &str,
        session_id: &str,
    ) -> Result<Value, RpcError> {
        if !cfg!(feature = "own-upload-removal-preview") {
            return Err(RpcError::new(
                ErrorKind::Refused,
                "Removing your Cloud copy is not available yet.",
            ));
        }
        if source.trim().is_empty()
            || session_id.trim().is_empty()
            || source.len() > 512
            || session_id.len() > 512
            || source.chars().any(char::is_control)
            || session_id.chars().any(char::is_control)
        {
            return Err(RpcError::invalid_params("Invalid session identity."));
        }
        let target = self.attached()?;
        self.runner
            .run(
                command::sessions_own_removal(&target, source, session_id),
                Some(Duration::from_secs(90)),
            )
            .await
            .map_err(Into::into)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::uploader::ProcessRunner;
    use std::{path::PathBuf, sync::Arc};

    #[cfg(not(feature = "own-upload-removal-preview"))]
    #[tokio::test]
    async fn unavailable_in_default_builds() {
        let uploader = Uploader::new(Arc::new(ProcessRunner::new(PathBuf::from("unused"))));
        let error = uploader
            .sessions_own_removal("codex", "s1")
            .await
            .unwrap_err();
        assert_eq!(
            error.message,
            "Removing your Cloud copy is not available yet."
        );
    }

    #[cfg(feature = "own-upload-removal-preview")]
    #[tokio::test]
    async fn rpc_uses_the_512_byte_identity_limit() {
        let uploader = Uploader::new(Arc::new(ProcessRunner::new(PathBuf::from("unused"))));
        let allowed = "é".repeat(256);
        let too_long = "é".repeat(257);
        let valid = uploader
            .sessions_own_removal(&allowed, &allowed)
            .await
            .unwrap_err();
        assert_eq!(valid.message, "Sign in to Agent Relay to upload sessions.");
        for (source, session_id) in [(&too_long, &allowed), (&allowed, &too_long)] {
            let error = uploader
                .sessions_own_removal(source, session_id)
                .await
                .unwrap_err();
            assert_eq!(error.message, "Invalid session identity.");
        }
    }
}
