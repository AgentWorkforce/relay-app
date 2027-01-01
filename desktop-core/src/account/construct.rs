//! Construct the account and its native call managers together.
use super::*;

impl Account {
    pub fn new(
        env: &std::collections::BTreeMap<String, String>,
        app_data_dir: &std::path::Path,
        uploader: Arc<Uploader>,
    ) -> Account {
        Account {
            copilot_dispatch: Default::default(),
            native_claude_chat: Default::default(),
            core: OnceLock::new(),
            transcript_reads: Arc::new(tokio::sync::Semaphore::new(4)),
            chat_display: OnceLock::new(),
            site_url: built_in_site_url().to_string(),
            env_token: env
                .get("CLOUD_API_ACCESS_TOKEN")
                .map(|token| token.trim())
                .filter(|token| !token.is_empty())
                .map(Secret::new),
            legacy_session: SessionFile::new(app_data_dir),
            operator_policy: operator_policy::for_uploader(env, app_data_dir, &uploader),
            uploader,
            attempt: Mutex::default(),
            epoch: AtomicU64::new(0),
            refreshing: tokio::sync::Mutex::new(()),
            session_refusal: Mutex::default(),
            workspace_recovery: tokio::sync::Mutex::new(None),
            identity: Mutex::new(None),
            auth_check: tokio::sync::Mutex::new(()),
            mcp_capability: tokio::sync::Mutex::new(None),
            provider_credentials: tokio::sync::Mutex::new(()),
            auth_task: Mutex::new(None),
            auth_generation: AtomicU64::new(0),
            connection_checks: Default::default(),
            pending_disconnect: Mutex::new(None),
            disconnecting: tokio::sync::Mutex::new(()),
            identity_sync: Default::default(),
            contractors: OnceLock::new(),
            coordination_advisories: OnceLock::new(),
            telemetry: None,
            upload_observations: Mutex::default(),
            upload_sample: AtomicU64::new(0),
            command_line_copy: None,
            launch_at_login_after_sign_in: true,
            relay_uploads: Arc::new(crate::history::relay_uploads::RelayUploads::new(
                app_data_dir,
            )),
            session_locations: None,
            mcp_config: OnceLock::new(),
            attestation_key: Default::default(),
            service_callers: service_callers::Callers::new(),
            supervise_every: crate::history::uploader::SUPERVISE_EVERY,
            wake: tokio::sync::Notify::new(),
            upload_auth_retry: Mutex::default(),
            workspace_name_retry: Mutex::default(),
            workspace_unavailable: Mutex::default(),
            relay_node_keychain: Arc::new(crate::relay_node_token::Os),
            relay_node_mint: Default::default(),
            relay_node_held: Mutex::default(),
        }
    }
}

impl Account {
    /// This account's contractor access.
    pub(crate) fn contractors(
        &self,
        core: &Arc<Core>,
    ) -> Arc<crate::contractor_access::ContractorAccess> {
        self.contractors
            .get_or_init(|| crate::contractor_access::for_core(core))
            .clone()
    }
}
