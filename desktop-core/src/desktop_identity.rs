//! Reconciles this desktop's Relaycast agents with the signed-in person's
//! hosted MCP identities. Cloud receives the complete set for one stable,
//! installation-scoped source id. Agent tokens are sent only in the HTTPS
//! request body and are never logged.

use crate::account::Account;
use agent_relay_node::relay::cloud_session::{
    self, access_is_fresh, can_refresh, segment, AgentOwner, CloudAccount, CloudError,
};
use agent_relay_node::relay::daemon::Core;
use agent_relay_node::relay::hosted_mcp;
use agent_relay_node::relay::state::{Level, Verification, WorkspaceStatus};
use agent_relay_node::relay::store::{CloudSession, DesktopIdentityClear, SessionKind, Target};
use agent_relay_node::relay::workspace::Workspace;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub(crate) mod async_handoff;
mod capability_retry;
pub(crate) mod claude;
mod copilot;
mod failure;
mod native;
mod outcome;
mod payload;
mod receipts;
mod refusal;
mod synced;
use receipts::paths as receipt_paths;

const FRESH_MARGIN: Duration = Duration::from_secs(60);

/// The identity sync's lock and the hosted MCP links Cloud last reported.
/// The links stay in memory: the refresh pass reads them again.
#[derive(Default)]
pub struct DesktopIdentitySync {
    lock: tokio::sync::Mutex<()>,
    links: Mutex<McpLinks>,
    refused: Mutex<Option<refusal::RefusedSnapshot>>,
    synced: Mutex<Option<synced::SyncedSnapshot>>,
    native_capability: Mutex<Option<native::Capability>>,
    capability_read_failed: Mutex<Option<capability_retry::FailedRead>>,
    /// This login's last async handoff declaration Cloud took.
    async_declared: Mutex<Option<async_handoff::Declared>>,
    /// This run's last async handoff declaration sent, whether or not Cloud
    /// answered: Cloud may have taken one whose answer was lost.
    async_attempted: Mutex<Option<async_handoff::Declared>>,
}

/// Link times by agent id, for the account workspace that reported them
/// and the identity clears already queued when it did.
#[derive(Default)]
struct McpLinks {
    workspace_id: String,
    clears_seen: BTreeSet<(String, String)>,
    linked_at: BTreeMap<String, String>,
}

fn path(workspace_id: &str) -> String {
    format!(
        "/workspaces/{}/messaging/desktop-identities",
        segment(workspace_id)
    )
}

/// A clear is finished once Cloud holds no identities for its source. A
/// deleted workspace holds none, so its 404 ends the clear instead of
/// retrying it on every supervision pass.
fn cleared(result: Result<Value, CloudError>) -> Result<(), CloudError> {
    match result {
        Ok(_) | Err(CloudError::Status { status: 404, .. }) => Ok(()),
        Err(error) => Err(error),
    }
}

fn verified_as_account_workspace(
    active: Option<&Workspace>,
    status: &WorkspaceStatus,
    account_relay_workspace_id: Option<&String>,
) -> bool {
    active.is_some_and(|workspace| {
        status.verification == Verification::Verified
            && status.base_url.as_ref() == Some(&workspace.base_url)
            && status.workspace_id.as_ref() == account_relay_workspace_id
    })
}

/// Whether a recorded owner is the signed-in person in the account workspace.
/// An owner recorded without a workspace matches on the person alone.
fn owner_matches(owner: &AgentOwner, account: &CloudAccount) -> bool {
    Some(owner.user_id.as_str()) == account.user_id.as_deref()
        && owner
            .workspace_id
            .as_deref()
            .is_none_or(|workspace| workspace == account.workspace_id)
}

/// The identity sync of one core: its account's state, or a state of its own
/// where a test runs it without an account.
pub struct Identities {
    core: Arc<Core>,
    account: Option<Arc<Account>>,
    state: Arc<DesktopIdentitySync>,
}

impl std::ops::Deref for Identities {
    type Target = Core;

    fn deref(&self) -> &Core {
        &self.core
    }
}

impl Identities {
    pub fn new(core: Arc<Core>) -> Identities {
        let account = core
            .plugins
            .account
            .clone()
            .and_then(|account| account.as_any().downcast::<Account>().ok());
        let state = account
            .as_ref()
            .map_or_else(Default::default, |account| account.identity_sync.clone());
        Identities {
            core,
            account,
            state,
        }
    }

    fn note_identity_sync(&self, succeeded: Option<bool>) {
        if self.account.is_some() {
            crate::account::cloud_binding::note_identity_sync(&self.core, succeeded);
        }
    }

    pub async fn sync_desktop_identities(&self) {
        let _one = self.state.lock.lock().await;
        // A clear completes below: links cached before it was queued go now.
        self.forget_cleared_links();
        self.retry_desktop_identity_clears().await;
        self.sync_current_desktop_identities().await;
    }

    /// The canonical Codex registration for this exact thread must have a
    /// current credential and an accepted receipt in the current snapshot.
    pub(crate) fn codex_identity_accepted(&self, target: &Target) -> bool {
        if target.kind != SessionKind::Codex {
            return false;
        }
        let Some(account) = self.plugins.cloud.account() else {
            return false;
        };
        let generation = self.plugins.cloud.identity_sync_generation();
        let (support, _) = self.native_support(&account, generation);
        let Some(identity) = self.store.read(|store| {
            let registration = store.registration_for(target)?;
            if registration.missing_since.is_some() {
                return None;
            }
            let token = store.tokens.get(&registration.name)?;
            match &registration.spawn {
                Some(spawn) => {
                    native::spawned_identity(registration, spawn, token, &self.machine_prefix)
                }
                None => Some(native::sending_identity(
                    registration,
                    token,
                    &self.machine_prefix,
                    support,
                )),
            }
        }) else {
            return false;
        };
        if identity["native_session"] != json!({"kind": "codex", "id": target.id}) {
            return false;
        }
        let Some(current) = self.sync_payload(&account, generation, None) else {
            return false;
        };
        self.state
            .identity_synced_in_payload(&account, generation, &current, &identity)
            && self.plugins.cloud.account().as_ref() == Some(&account)
            && self.plugins.cloud.identity_sync_generation() == generation
    }

    async fn sync_before(&self, deadline: Instant) -> Option<()> {
        let wait = deadline.checked_duration_since(Instant::now())?;
        // Keep the lock through an in-flight PUT even if the hook stops
        // waiting. A newer snapshot must not be overwritten by an older PUT.
        let core = self.core.clone();
        let sync = tokio::spawn(async move {
            Identities::new(core).sync_desktop_identities().await;
        });
        tokio::time::timeout(wait, sync).await.ok()?.ok()
    }

    async fn sync_current_desktop_identities(&self) {
        let Some(account) = self.plugins.cloud.account() else {
            return;
        };
        // Agent tokens go only with a session confirmed as this person's.
        if !self.plugins.cloud.may_sync_identities() {
            self.note_identity_sync(None);
            return;
        }
        let generation = self.plugins.cloud.identity_sync_generation();
        if !self.read_capability_before_sync(&account, generation).await {
            return;
        }
        let Some(payload) = self.sync_payload(&account, generation, None) else {
            return;
        };
        if self.state.already_synced(&account, generation, &payload) {
            return;
        }
        if let Some(unsupported) =
            self.state
                .wait_for_refusal_retry(&account, generation, &payload.body)
        {
            // A site without the identity route is no failed sync on a
            // backoff pass either (`failure::identity_sync_unsupported`).
            self.note_identity_sync(if unsupported { None } else { Some(false) });
            return;
        }
        let clears = self.queued_identity_clears();
        match self
            .plugins
            .cloud
            .request(
                "PUT",
                path(&account.workspace_id),
                Some(payload.body.clone()),
            )
            .await
        {
            Ok(response) => {
                if self.plugins.cloud.account().as_ref() != Some(&account)
                    || self.plugins.cloud.identity_sync_generation() != generation
                {
                    return;
                }
                outcome::log(&payload.body, &response);
                if let Some(message) = outcome::owner_refusal(&payload.body, &response) {
                    self.hub.activity(Level::Warning, message);
                }
                self.state.forget_refusal();
                self.state
                    .remember_synced(account.clone(), generation, payload, &response);
                self.note_identity_sync(Some(true));
                self.apply_mcp_links(&account.workspace_id, &clears, &response);
            }
            Err(error) => self.sync_failed(account, generation, payload.body, error),
        }
    }

    /// Reads which of this desktop's synced identities a hosted MCP session
    /// has linked to since the last sync, and which native identity proofs
    /// Cloud accepts. Capability discovery also runs before the first agent
    /// joins: Claude needs that confirmation to attest its first chat. The
    /// read sends no agent tokens.
    pub async fn refresh_mcp_links(&self) {
        let Some(account) = self.plugins.cloud.account() else {
            return;
        };
        // Clears complete only under this lock, so none can finish while
        // the read is in flight; one queued meanwhile changes the pending
        // set, and `apply_mcp_links` then drops the response.
        let _one = self.state.lock.lock().await;
        let generation = self.plugins.cloud.identity_sync_generation();
        // With no agent present there are no links to learn: once this
        // account generation's capability is known, nothing is read until
        // an agent joins or the account changes.
        let known = self.state.capability_known(&account, generation);
        let present = self.store.read(|store| {
            store
                .registrations
                .iter()
                .any(|registration| registration.missing_since.is_none())
        });
        if present || !known {
            let _ = self.read_capability_locked(&account, generation).await;
        }
    }

    /// The identity read behind [`Self::refresh_mcp_links`] and the first
    /// sync of an account generation: records the native capability and
    /// hosted MCP links Cloud reports for this desktop source. The caller
    /// holds `state.lock`. Nothing is read without a source bound to the
    /// account's workspace, and the read sends no agent tokens. A failed
    /// read, or one answered for an account generation no longer current,
    /// changes nothing. An error only when a read was sent and failed.
    pub(super) async fn read_capability_locked(
        &self,
        account: &CloudAccount,
        generation: u64,
    ) -> Result<(), CloudError> {
        let source_id = self.store.read(|store| {
            let cloud = store.cloud.as_ref()?;
            (cloud.account_workspace_id.as_deref() == Some(account.workspace_id.as_str()))
                .then(|| store.desktop_sync_source_id.clone())
                .flatten()
        });
        let Some(source_id) = source_id else {
            return Ok(());
        };
        let path = format!(
            "{}?source_id={}",
            path(&account.workspace_id),
            segment(&source_id)
        );
        let clears = self.queued_identity_clears();
        let (path, extra) = receipt_paths(path, self.receipt_queries());
        // Publish a complete snapshot only after all batches succeed in the
        // same account generation. Never infer a release from a failed GET.
        let mut response = self.plugins.cloud.request("GET", path, None).await?;
        for query in extra {
            if self.plugins.cloud.account().as_ref() != Some(account)
                || self.plugins.cloud.identity_sync_generation() != generation
            {
                return Ok(());
            }
            let mut page = self.plugins.cloud.request("GET", query, None).await?;
            if let Some(rows) = response["spawn_receipts"].as_array_mut() {
                rows.append(
                    page["spawn_receipts"]
                        .as_array_mut()
                        .ok_or(CloudError::Unreachable)?,
                );
            }
        }
        self.state.forget_failed_capability_read();
        if self.plugins.cloud.account().as_ref() != Some(account)
            || self.plugins.cloud.identity_sync_generation() != generation
        {
            return Ok(());
        }
        self.record_native_capability(account, generation, &response);
        self.apply_mcp_links(&account.workspace_id, &clears, &response);
        Ok(())
    }

    fn mcp_links(&self) -> std::sync::MutexGuard<'_, McpLinks> {
        // Only plain map writes happen under it: a poisoned guard is whole.
        let links = &self.state.links;
        links
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The identity clears queued now, each by its request (or, for one
    /// saved without a request id, its workspace and source), with the
    /// account workspace it clears.
    fn queued_identity_clears(&self) -> BTreeSet<(String, String)> {
        self.store.read(|store| {
            let clears = store.desktop_identity_clears_pending.iter().flatten();
            clears
                .map(|clear| {
                    let fallback = || format!("{}/{}", clear.workspace_id, clear.source_id);
                    let id = clear.request_id.clone().unwrap_or_else(fallback);
                    (id, clear.workspace_id.clone())
                })
                .collect()
        })
    }

    /// Drops the cached links once a clear was queued after they were
    /// reported (a sign-out or switch): Cloud drops its links with it.
    fn forget_cleared_links(&self) {
        let clears = self.queued_identity_clears();
        let mut links = self.mcp_links();
        if !clears.is_subset(&links.clears_seen) {
            *links = McpLinks::default();
        }
    }

    /// When a hosted MCP session last linked itself to `agent_id`, as the
    /// signed-in account's workspace reported it. Nothing while signed out,
    /// for another account, or once an identity clear (a sign-out or switch)
    /// was queued after Cloud reported it: that clear drops Cloud's links.
    /// A clear that was already queued, such as an old one still failing,
    /// does not hide what was reported since.
    pub fn mcp_linked_at(&self, agent_id: &str) -> Option<String> {
        let account = self.plugins.cloud.account()?;
        self.forget_cleared_links();
        let links = self.mcp_links();
        (links.workspace_id == account.workspace_id)
            .then(|| links.linked_at.get(agent_id).cloned())
            .flatten()
    }

    /// Records the hosted MCP links Cloud reported for `workspace_id`. A
    /// response without `identities` (an older Cloud, or a failed link read)
    /// changes nothing; an identity listed without a link loses its old one.
    /// Dropped: a response for an account that is no longer the signed-in
    /// one; one in flight while an identity clear was queued or finished
    /// (`clears` is the set queued when the request was sent); and any while
    /// a clear of this same workspace is still queued, since Cloud is about
    /// to drop the links it reports.
    pub fn apply_mcp_links(
        &self,
        workspace_id: &str,
        clears: &BTreeSet<(String, String)>,
        response: &Value,
    ) {
        let Some(identities) = response.get("identities").and_then(Value::as_array) else {
            return;
        };
        let current = self
            .plugins
            .cloud
            .account()
            .is_some_and(|account| account.workspace_id == workspace_id);
        let clearing = clears.iter().any(|(_, cleared)| cleared == workspace_id);
        if !current || clearing || self.queued_identity_clears() != *clears {
            return;
        }
        let mut links = self.mcp_links();
        if links.workspace_id != workspace_id || links.clears_seen != *clears {
            *links = McpLinks {
                workspace_id: workspace_id.to_string(),
                clears_seen: clears.clone(),
                linked_at: BTreeMap::new(),
            };
        }
        for identity in identities {
            let Some(agent_id) = identity.get("agent_id").and_then(Value::as_str) else {
                continue;
            };
            let linked =
                identity.get("linked_mcp").and_then(Value::as_str) == Some(hosted_mcp::SERVER_NAME);
            match identity.get("linked_at").and_then(Value::as_str) {
                Some(at) if linked => {
                    links.linked_at.insert(agent_id.to_string(), at.to_string());
                }
                _ => {
                    links.linked_at.remove(agent_id);
                }
            }
        }
    }

    async fn retry_desktop_identity_clears(&self) {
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

#[cfg(test)]
mod tests {
    use super::failure::identity_sync_unsupported;
    use super::*;
    use agent_relay_node::relay::cloud_session::{CloudAccess, CloudAccount};
    use agent_relay_node::relay::daemon::{Config, Plugins};
    use agent_relay_node::relay::delivery::DeliveryTiming;
    use agent_relay_node::relay::hosted_mcp::{McpAccess, NO_SERVER as NO_SERVER_FOR_TEST};
    use agent_relay_node::relay::paths::CorePaths;
    use agent_relay_node::relay::push::PushTiming;
    use agent_relay_node::relay::spawn::node::NODE_FILE;
    use agent_relay_node::relay::state::{SpawnClaim, SpawnClaimState, SpawnState, SpawnStatus};
    use agent_relay_node::relay::store::{
        iso8601_from_seconds, AgentAlias, CloudWorkspace, Registration, RetiredAlias, SessionKind,
        SpawnOrigin, SpawnOwner, Target,
    };
    use agent_relay_node::relay::workspace::Secret;
    use futures_util::future::BoxFuture;
    use sha2::{Digest, Sha256};
    use std::collections::BTreeMap;
    use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::Mutex;
    use std::thread;
    use std::time::Instant;

    const WORKSPACE: &str = "50587328-441d-4acb-b8f3-dbe1b3c5de99";
    const CAST: &str = "https://cast.agentrelay.com";
    const KEY: &str = "rk_live_cloudcloud";
    const LOCAL_KEY: &str = "rk_live_local_local";

    #[derive(Default)]
    struct FakeCloud {
        calls: Mutex<Vec<(String, String, Option<Value>)>>,
        identity_sync_generation: AtomicU64,
        /// What every request answers; an accepted count when unset.
        response: Mutex<Option<Value>>,
        /// Runs when a request is sent, before it answers.
        on_request: Mutex<Option<Box<dyn Fn() + Send>>>,
        /// When set, every request fails with this error.
        failure: Mutex<Option<CloudError>>,
        /// The account's site; production when unset.
        site: Mutex<Option<String>>,
    }

    impl FakeCloud {
        /// The requests that change Cloud's identities (syncs and clears),
        /// without the capability read before a generation's first sync.
        fn writes(&self) -> Vec<(String, String, Option<Value>)> {
            let calls = self.calls.lock().unwrap();
            calls
                .iter()
                .filter(|(m, _, _)| m != "GET")
                .cloned()
                .collect()
        }
    }

    impl CloudAccess for FakeCloud {
        fn identity_sync_generation(&self) -> u64 {
            self.identity_sync_generation.load(Ordering::SeqCst)
        }

        fn agent_owner(&self) -> Option<agent_relay_node::relay::cloud_session::AgentOwner> {
            None
        }

        fn account(&self) -> Option<CloudAccount> {
            Some(CloudAccount {
                site_url: self
                    .site
                    .lock()
                    .unwrap()
                    .clone()
                    .unwrap_or_else(|| "https://agentrelay.com".into()),
                workspace_id: WORKSPACE.into(),
                user_id: Some("user-1".into()),
            })
        }

        fn request(
            &self,
            method: &'static str,
            path: String,
            body: Option<Value>,
        ) -> BoxFuture<'_, Result<Value, CloudError>> {
            let accepted_count = body
                .as_ref()
                .and_then(|body| body["identities"].as_array())
                .map_or(0, Vec::len);
            self.calls.lock().unwrap().push((method.into(), path, body));
            if let Some(hook) = self.on_request.lock().unwrap().as_ref() {
                hook();
            }
            if let Some(error) = self.failure.lock().unwrap().clone() {
                return Box::pin(async move { Err(error) });
            }
            let mut response = self
                .response
                .lock()
                .unwrap()
                .clone()
                .unwrap_or_else(|| json!({"synced": accepted_count}));
            if method == "PUT" && response.get("synced").is_none() {
                response["synced"] = json!(accepted_count);
            }
            Box::pin(async move { Ok(response) })
        }
    }

    fn core() -> (tempfile::TempDir, Identities, Arc<FakeCloud>) {
        core_with(false)
    }

    /// A core with the account plugin, and so this installation's
    /// attestation key.
    fn core_with_account() -> (tempfile::TempDir, Identities, Arc<FakeCloud>) {
        core_with(true)
    }

    fn core_with(account: bool) -> (tempfile::TempDir, Identities, Arc<FakeCloud>) {
        core_prepared(account, |_| {})
    }

    fn core_prepared(
        account: bool,
        prepare: impl FnOnce(&Config),
    ) -> (tempfile::TempDir, Identities, Arc<FakeCloud>) {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().to_path_buf();
        let config = Config {
            paths: CorePaths::for_socket(home.join("core.sock")).unwrap(),
            home: home.clone(),
            app_data_dir: home.join("app-data"),
            env: BTreeMap::new(),
            version: "test".into(),
            host_name: "Test Desk.local".into(),
            rediscover_every: Duration::from_secs(3600),
            push_timing: PushTiming::default(),
            delivery_timing: DeliveryTiming::default(),
        };
        prepare(&config);
        let cloud = Arc::new(FakeCloud::default());
        let account = account.then(|| {
            let runner = crate::history::uploader::ProcessRunner::new(home.join("no-probe"));
            let uploader = crate::history::uploader::Uploader::new(Arc::new(runner));
            let account =
                Account::new(&BTreeMap::new(), &home.join("app-data"), Arc::new(uploader));
            Arc::new(account).into_plugin()
        });
        let plugins = Plugins {
            cloud: cloud.clone(),
            account,
            ..Plugins::default()
        };
        let (core, _) = Core::with_plugins(config, plugins);
        (temp, Identities::new(core), cloud)
    }

    fn registration(name: &str, agent_id: &str, key: &str) -> Registration {
        Registration {
            name: name.into(),
            agent_id: agent_id.into(),
            target: Target::new(
                SessionKind::Codex,
                agent_relay_node::relay::store::random_uuid(),
            ),
            title: name.into(),
            base_url: CAST.into(),
            registered_at: iso8601_from_seconds(0.0),
            workspace_key: Some(Secret::new(key)),
            control_url: None,
            machine_prefix: Some("test-desk".into()),
            registered_target: None,
            added_by_session: None,
            auto_activated: None,
            missing_since: None,
            archived_at: None,
            webhook: None,
            reply_with_final_answer: None,
            integration_channel_id: None,
            integration_channel_name: None,
            integrations: None,
            route_binding: None,
            spawn: None,
            mcp: None,
            alias: None,
            retired_aliases: None,
            cleared: None,
            gate: None,
            owner_input_generation: None,
        }
    }

    /// A site that answers every request with 401. It counts the requests it
    /// reads and stops once the client has returned and its accept queue is
    /// empty, or at `SITE_DEADLINE`, so a client that sends fewer requests than
    /// a test expects fails that test's count instead of hanging the run.
    struct RejectingSite {
        url: String,
        client_returned: Arc<AtomicBool>,
        server: thread::JoinHandle<usize>,
    }

    const SITE_DEADLINE: Duration = Duration::from_secs(10);

    impl RejectingSite {
        fn start() -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}", listener.local_addr().unwrap());
            listener.set_nonblocking(true).unwrap();
            let client_returned = Arc::new(AtomicBool::new(false));
            let returned = client_returned.clone();
            let server = thread::spawn(move || {
                let deadline = Instant::now() + SITE_DEADLINE;
                let mut requests = 0;
                loop {
                    // Read the flag before accepting: every connection the
                    // client made is queued before it returns, so an empty
                    // queue after that means it is done.
                    let stopped = returned.load(Ordering::SeqCst);
                    let stream = match listener.accept() {
                        Ok((stream, _)) => stream,
                        Err(error) if error.kind() == ErrorKind::WouldBlock => {
                            if stopped || Instant::now() >= deadline {
                                return requests;
                            }
                            thread::sleep(Duration::from_millis(5));
                            continue;
                        }
                        Err(error) => panic!("{error}"),
                    };
                    if reject(stream) {
                        requests += 1;
                    }
                }
            });
            Self {
                url,
                client_returned,
                server,
            }
        }

        /// The number of requests the site read, once the client has returned.
        async fn finish(self) -> usize {
            self.client_returned.store(true, Ordering::SeqCst);
            let server = self.server;
            tokio::time::timeout(
                SITE_DEADLINE + Duration::from_secs(5),
                tokio::task::spawn_blocking(move || server.join()),
            )
            .await
            .expect("rejecting site stopped")
            .unwrap()
            .unwrap()
        }
    }

    /// Reads one request and answers 401. Returns false when the client
    /// closed the connection before sending a request.
    fn reject(mut stream: TcpStream) -> bool {
        stream.set_nonblocking(false).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap() == 0 {
            return false;
        }
        let mut content_length = 0;
        loop {
            line.clear();
            let read = reader.read_line(&mut line).unwrap();
            assert_ne!(read, 0, "client closed a request before its headers ended");
            let header = line.trim_end();
            if header.is_empty() {
                break;
            }
            if let Some((name, value)) = header.split_once(':') {
                if name.eq_ignore_ascii_case("content-length") {
                    content_length = value.trim().parse().unwrap();
                }
            }
        }
        let mut body = vec![0; content_length];
        reader.read_exact(&mut body).unwrap();
        stream
            .write_all(
                b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}",
            )
            .unwrap();
        true
    }

    #[tokio::test]
    async fn sync_sends_exact_addresses_and_tokens_only_for_the_account_workspace() {
        let (_temp, core, cloud) = core();
        core.store
            .update(|store| {
                store.cloud = Some(CloudWorkspace {
                    key: Secret::new(KEY),
                    base_url: CAST.into(),
                    workspace_id: Some("rw_cast".into()),
                    account_workspace_id: Some(WORKSPACE.into()),
                    name: Some("Acme".into()),
                    relayfile_workspace_id: None,
                    gate_url: None,
                });
                assert!(store.add(
                    registration("claude-session", "agent-1", KEY),
                    Secret::new("agent-secret"),
                ));
                store.agent_owners.insert(
                    "agent-1".into(),
                    agent_relay_node::relay::cloud_session::AgentOwner {
                        user_id: "user-1".into(),
                        workspace_id: Some(WORKSPACE.into()),
                    },
                );
                assert!(store.add(
                    registration("another-workspace", "agent-2", "rk_live_otherother"),
                    Secret::new("other-secret"),
                ));
                store.agent_owners.insert(
                    "agent-2".into(),
                    agent_relay_node::relay::cloud_session::AgentOwner {
                        user_id: "user-1".into(),
                        workspace_id: Some(WORKSPACE.into()),
                    },
                );
                // Its session ended: its token is not handed to Cloud.
                let mut absent = registration("ended-session", "agent-3", KEY);
                absent.missing_since = Some("2026-10-01T12:00:00Z".into());
                assert!(store.add(absent, Secret::new("absent-secret")));
                store.agent_owners.insert(
                    "agent-3".into(),
                    agent_relay_node::relay::cloud_session::AgentOwner {
                        user_id: "user-1".into(),
                        workspace_id: Some(WORKSPACE.into()),
                    },
                );
                assert!(store.add(
                    registration("foreign", "agent-4", KEY),
                    Secret::new("foreign-secret")
                ));
                store.agent_owners.insert(
                    "agent-4".into(),
                    agent_relay_node::relay::cloud_session::AgentOwner {
                        user_id: "user-2".into(),
                        workspace_id: Some(WORKSPACE.into()),
                    },
                );
                assert!(store.add(
                    registration("unknown", "agent-5", KEY),
                    Secret::new("unknown-secret")
                ));
            })
            .unwrap();

        core.sync_desktop_identities().await;

        let calls = cloud.writes();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, "PUT");
        assert_eq!(calls[0].1, path(WORKSPACE));
        let body = calls[0].2.as_ref().unwrap();
        assert!(agent_relay_node::relay::store::is_uuid(
            body["source_id"].as_str().unwrap()
        ));
        // An agent with no owner record (one registered before owners were
        // recorded) still syncs; Cloud checks its owner. One recorded for
        // another person does not.
        assert_eq!(
            body["identities"],
            json!([
                {
                    "name": "claude-session",
                    "address": "claude-session@test-desk-agent-1",
                    "agent_id": "agent-1",
                    "token": "agent-secret",
                },
                {
                    "name": "unknown",
                    "address": "unknown@test-desk-agent-5",
                    "agent_id": "agent-5",
                    "token": "unknown-secret",
                },
            ])
        );
        assert!(!body.to_string().contains("other-secret"));
        assert!(!body.to_string().contains("absent-secret"));
        assert!(!body.to_string().contains("foreign-secret"));
    }

    #[tokio::test]
    async fn a_web_session_identity_carries_its_container_session_id() {
        let (_temp, core, cloud) = core();
        core.store
            .update(|store| {
                account_cloud(store);
                let mut web = registration("web", "agent-1", KEY);
                web.target = Target::new(SessionKind::ClaudeCloud, "session_01AbCdEfGhIjKlMn");
                assert!(store.add(web, Secret::new("web-secret")));
                assert!(store.add(
                    registration("cli", "agent-2", KEY),
                    Secret::new("cli-secret")
                ));
            })
            .unwrap();

        core.sync_desktop_identities().await;

        let calls = cloud.writes();
        let identities = &calls[0].2.as_ref().unwrap()["identities"];
        assert_eq!(identities[0]["name"], "web");
        assert_eq!(identities[0]["web_session_id"], "cse_01AbCdEfGhIjKlMn");
        assert_eq!(identities[1]["name"], "cli");
        assert!(identities[1].get("web_session_id").is_none());
    }

    #[tokio::test]
    async fn a_renamed_codex_chat_syncs_its_current_sender_without_moving_native_authority() {
        let (_temp, core, cloud) = core();
        let mut chat = registration("original", "agent-1", KEY);
        let initial_alias = AgentAlias {
            name: "first-alias".into(),
            agent_id: "agent-2".into(),
            token: Secret::new("initial-fixture"),
            registered_at: iso8601_from_seconds(1.0),
            gate: None,
            owner_input_generation: None,
        };
        chat.alias = Some(initial_alias.clone());
        core.store
            .update(|store| {
                account_cloud(store);
                assert!(store.add(chat.clone(), Secret::new("original-fixture")));
            })
            .unwrap();

        *cloud.response.lock().unwrap() =
            Some(json!({"capabilities": {"native_session_identity": 1}}));
        core.sync_desktop_identities().await;
        let writes = cloud.writes();
        assert_eq!(
            writes[0].2.as_ref().unwrap()["identities"],
            json!([{
                "name": "original", "address": "original@test-desk-agent-1",
                "agent_id": "agent-1", "token": "original-fixture",
                "native_session": { "kind": "codex", "id": chat.target.id }
            }])
        );

        *cloud.response.lock().unwrap() =
            Some(json!({"capabilities": {"native_session_identity": 1, "codex_active_sender": 1}}));
        cloud
            .identity_sync_generation
            .fetch_add(1, Ordering::SeqCst);
        core.sync_desktop_identities().await;

        let current_alias = AgentAlias {
            name: "current-alias".into(),
            agent_id: "agent-3".into(),
            token: Secret::new("current-fixture"),
            registered_at: iso8601_from_seconds(2.0),
            gate: None,
            owner_input_generation: None,
        };
        chat.alias = Some(current_alias.clone());
        chat.retired_aliases = Some(vec![RetiredAlias {
            alias: initial_alias.clone(),
            retired_at: iso8601_from_seconds(2.0),
        }]);
        core.store
            .update(|store| store.update(chat.clone()))
            .unwrap();
        core.sync_desktop_identities().await;

        let writes = cloud.writes();
        assert_eq!(writes.len(), 3);
        for (request, alias) in [(1, initial_alias), (2, current_alias)] {
            let body = writes[request].2.as_ref().unwrap();
            assert_eq!(
                body["source_id"],
                writes[0].2.as_ref().unwrap()["source_id"]
            );
            assert_eq!(
                body["identities"],
                json!([
                    { "name": "original", "address": "original@test-desk-agent-1",
                        "agent_id": "agent-1", "token": "original-fixture",
                        "native_session": { "kind": "codex", "id": chat.target.id } },
                    { "name": alias.name, "address": format!("{}@test-desk-{}", alias.name, alias.agent_id),
                        "agent_id": alias.agent_id, "token": alias.token,
                        "native_session": { "kind": "codex_sender", "id": chat.target.id } }
                ])
            );
        }
    }

    /// A rotated-away lead's thread that joined again by itself must not
    /// speak as the lead: an automatic registration's rows that name a name
    /// another registration answers to are left out. Its own row stays, and
    /// a registration made by hand keeps its alias row.
    #[tokio::test]
    async fn an_automatic_registration_never_syncs_another_registrations_name() {
        let (_temp, core, cloud) = core();
        *cloud.response.lock().unwrap() =
            Some(json!({"capabilities": {"native_session_identity": 1, "codex_active_sender": 1}}));
        let lead_alias = |agent_id: &str| AgentAlias {
            name: "layered-repo".into(),
            agent_id: agent_id.into(),
            token: Secret::new(format!("{agent_id}-fixture")),
            registered_at: iso8601_from_seconds(1.0),
            gate: None,
            owner_input_generation: None,
        };
        let lead = registration("codex-repo-lead", "agent-1", KEY);
        let mut old = registration("codex-repo-delegated-task", "agent-2", KEY);
        old.auto_activated = Some(true);
        old.alias = Some(lead_alias("agent-3"));
        let mut by_hand = old.clone();
        by_hand.auto_activated = None;
        let mut fresh = lead.clone();
        fresh.alias = Some(lead_alias("agent-4"));
        core.store
            .update(|store| {
                account_cloud(store);
                assert!(store.add(fresh.clone(), Secret::new("lead-fixture")));
                assert!(store.add(old.clone(), Secret::new("old-fixture")));
            })
            .unwrap();
        // The sync records Cloud's native capability, which the rows follow.
        core.sync_desktop_identities().await;
        assert_eq!(
            cloud.writes()[0].2.as_ref().unwrap()["identities"]
                .as_array()
                .unwrap()
                .len(),
            3
        );
        let snapshot = || {
            let account = cloud.account().unwrap();
            let generation = cloud.identity_sync_generation();
            core.sync_payload(&account, generation, None).unwrap().body["identities"].clone()
        };
        let names = |identities: Value| -> Vec<(String, String)> {
            identities
                .as_array()
                .unwrap()
                .iter()
                .map(|row| {
                    (
                        row["name"].as_str().unwrap().to_owned(),
                        row["native_session"]["kind"].as_str().unwrap().to_owned(),
                    )
                })
                .collect()
        };
        let pair = |name: &str, kind: &str| (name.to_owned(), kind.to_owned());
        assert_eq!(
            names(snapshot()),
            [
                pair("codex-repo-lead", "codex"),
                pair("layered-repo", "codex_sender"),
                pair("codex-repo-delegated-task", "codex"),
            ]
        );

        // Core drops the contested alias when it saves the store. Reapply
        // the automatic rename after the lead releases it.
        assert!(core.store.read(|store| {
            store.registration_for(&old.target).unwrap().alias.is_none()
        }));
        core.store
            .update(|store| {
                store.update(lead.clone());
                store.update(old.clone());
            })
            .unwrap();
        assert_eq!(names(snapshot()).len(), 3);
        core.store
            .update(|store| store.update(fresh.clone()))
            .unwrap();

        // One made by hand is the person's own naming: it keeps both rows.
        core.store
            .update(|store| store.update(by_hand.clone()))
            .unwrap();
        assert_eq!(
            names(snapshot()),
            [
                pair("codex-repo-lead", "codex"),
                pair("layered-repo", "codex_sender"),
                pair("codex-repo-delegated-task", "codex"),
                pair("layered-repo", "codex_sender"),
            ]
        );
    }

    /// A fresh lead session the Desktop put on the relay by itself, then
    /// renamed by its kit to the lead's name, syncs that name and address:
    /// alone, and beside a rotated-away session that came back holding the
    /// same name from an older rename, which loses its row instead.
    #[tokio::test]
    async fn a_fresh_session_renamed_to_the_lead_name_keeps_syncing_it() {
        let (_temp, core, cloud) = core();
        *cloud.response.lock().unwrap() =
            Some(json!({"capabilities": {"native_session_identity": 1, "codex_active_sender": 1}}));
        let lead_alias = |agent_id: &str, at: f64| AgentAlias {
            name: "layered-repo".into(),
            agent_id: agent_id.into(),
            token: Secret::new(format!("{agent_id}-fixture")),
            registered_at: iso8601_from_seconds(at),
            gate: None,
            owner_input_generation: None,
        };
        let mut fresh = registration("codex-repo-session", "agent-1", KEY);
        fresh.auto_activated = Some(true);
        core.store
            .update(|store| {
                account_cloud(store);
                assert!(store.add(fresh.clone(), Secret::new("fresh-fixture")));
            })
            .unwrap();
        core.sync_desktop_identities().await;
        // The kit's rename: the same row, now answering to the lead's name.
        fresh.alias = Some(lead_alias("agent-2", 20.0));
        core.store
            .update(|store| store.update(fresh.clone()))
            .unwrap();
        let rows = || {
            let account = cloud.account().unwrap();
            let generation = cloud.identity_sync_generation();
            let body = core.sync_payload(&account, generation, None).unwrap().body;
            body["identities"]
                .as_array()
                .unwrap()
                .iter()
                .map(|row| {
                    (
                        row["name"].as_str().unwrap().to_owned(),
                        row["address"].as_str().unwrap().to_owned(),
                        row["native_session"]["id"].as_str().unwrap().to_owned(),
                    )
                })
                .collect::<Vec<_>>()
        };
        let id = |r: &Registration| r.target.id.to_ascii_lowercase();
        let renamed = (
            "layered-repo".to_owned(),
            "layered-repo@test-desk-agent-2".to_owned(),
            id(&fresh),
        );
        let own = (
            "codex-repo-session".to_owned(),
            "codex-repo-session@test-desk-agent-1".to_owned(),
            id(&fresh),
        );
        assert_eq!(rows(), [own.clone(), renamed.clone()]);

        let mut old = registration("codex-repo-delegated-task-2", "agent-3", KEY);
        old.auto_activated = Some(true);
        old.alias = Some(lead_alias("agent-4", 10.0));
        core.store
            .update(|store| assert!(store.add(old.clone(), Secret::new("old-fixture"))))
            .unwrap();
        let old_own = (
            "codex-repo-delegated-task-2".to_owned(),
            "codex-repo-delegated-task-2@test-desk-agent-3".to_owned(),
            id(&old),
        );
        assert_eq!(rows(), [own, renamed, old_own]);
    }

    #[test]
    fn equal_time_alias_claims_match_core_across_workspace_keys() {
        let at = "2026-12-20T07:50:05.000Z";
        let contender = |name, primary_id, alias_id: &str, key, registered_at: &str| {
            let mut chat = registration(name, primary_id, key);
            chat.auto_activated = Some(true);
            chat.alias = Some(AgentAlias {
                name: "layered-repo".into(),
                agent_id: alias_id.into(),
                token: Secret::new(format!("{alias_id}-fixture")),
                registered_at: registered_at.into(),
                gate: None,
                owner_input_generation: None,
            });
            chat
        };
        for (old_at, fresh_at, expected) in [
            (at, at, "alias-z"),
            ("2026-12-20T07:50:05.0009Z", at, "alias-z"),
            ("invalid", "invalid", "alias-z"),
            (at, "invalid", "alias-a"),
            ("invalid", at, "alias-z"),
            ("2026-12-20T07:50:05.001Z", at, "alias-a"),
        ] {
            // The primary id order is the opposite of the alias id order.
            let old = contender("old", "primary-z", "alias-a", KEY, old_at);
            let fresh = contender("fresh", "primary-a", "alias-z", LOCAL_KEY, fresh_at);
            for registrations in [vec![old.clone(), fresh.clone()], vec![fresh, old]] {
                let resolved = payload::resolve_aliases(&registrations);
                let winners = resolved
                    .iter()
                    .filter_map(|registration| {
                        registration
                            .alias
                            .as_ref()
                            .map(|alias| alias.agent_id.as_str())
                    })
                    .collect::<Vec<_>>();
                assert_eq!(resolved.len(), 2);
                assert_eq!(winners, [expected]);
            }
        }
    }

    #[tokio::test]
    async fn a_stale_forwarding_address_cannot_hide_or_adopt_the_current_codex_thread() {
        let (_temp, core, cloud) = core();
        *cloud.response.lock().unwrap() =
            Some(json!({"capabilities": {"native_session_identity": 1, "codex_active_sender": 1}}));
        let alias = |id: &str, at| AgentAlias {
            name: "layered-repo".into(),
            agent_id: id.into(),
            token: Secret::new(format!("{id}-fixture")),
            registered_at: iso8601_from_seconds(at),
            gate: None,
            owner_input_generation: None,
        };
        let mut old = registration("old", "old-primary", KEY);
        old.retired_aliases = Some(vec![RetiredAlias {
            alias: alias("old-alias", 30.0),
            retired_at: iso8601_from_seconds(chrono::Utc::now().timestamp() as f64),
        }]);
        let mut fresh = registration("fresh", "fresh-primary", KEY);
        fresh.auto_activated = Some(true);
        fresh.alias = Some(alias("fresh-alias", 20.0));
        core.store
            .update(|store| {
                account_cloud(store);
                assert!(store.add(old.clone(), Secret::new("old-fixture")));
                assert!(store.add(fresh.clone(), Secret::new("fresh-fixture")));
            })
            .unwrap();
        assert!(core.store.read(|store| {
            store
                .registration_named("old")
                .unwrap()
                .retired()
                .any(|alias| alias.agent_id == "old-alias")
        }));
        core.sync_desktop_identities().await;

        let account = cloud.account().unwrap();
        let generation = cloud.identity_sync_generation();
        let body = core.sync_payload(&account, generation, None).unwrap().body;
        let rows = body["identities"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| (&row["address"], &row["native_session"]["id"]))
            .collect::<Vec<_>>();
        assert_eq!(
            rows,
            [
                (&json!("old@test-desk-old-primary"), &json!(old.target.id)),
                (
                    &json!("fresh@test-desk-fresh-primary"),
                    &json!(fresh.target.id)
                ),
                (
                    &json!("layered-repo@test-desk-fresh-alias"),
                    &json!(fresh.target.id)
                ),
            ]
        );
    }

    #[tokio::test]
    async fn a_manual_alias_does_not_remove_an_automatic_chats_canonical_row() {
        let (_temp, core, cloud) = core();
        *cloud.response.lock().unwrap() =
            Some(json!({"capabilities": {"native_session_identity": 1, "codex_active_sender": 1}}));
        let mut automatic = registration("canonical", "automatic-id", KEY);
        automatic.auto_activated = Some(true);
        let mut manual = registration("manual", "manual-id", KEY);
        manual.alias = Some(AgentAlias {
            name: automatic.name.clone(),
            agent_id: "manual-alias-id".into(),
            token: Secret::new("manual-alias-fixture"),
            registered_at: iso8601_from_seconds(20.0),
            gate: None,
            owner_input_generation: None,
        });
        core.store
            .update(|store| {
                account_cloud(store);
                assert!(store.add(automatic.clone(), Secret::new("automatic-fixture")));
                assert!(store.add(manual.clone(), Secret::new("manual-fixture")));
            })
            .unwrap();
        core.sync_desktop_identities().await;

        let account = cloud.account().unwrap();
        let generation = cloud.identity_sync_generation();
        let body = core.sync_payload(&account, generation, None).unwrap().body;
        let rows = body["identities"].as_array().unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0]["address"], "canonical@test-desk-automatic-id");
        assert_eq!(
            rows[0]["native_session"],
            json!({"kind": "codex", "id": automatic.target.id})
        );
        assert_eq!(rows[2]["address"], "canonical@test-desk-manual-alias-id");
        assert_eq!(rows[2]["native_session"]["id"], manual.target.id);
    }

    #[tokio::test]
    async fn ended_and_ineligible_claimants_do_not_displace_a_current_alias() {
        use agent_relay_node::relay::app_store::STORE_FILE;
        use agent_relay_node::relay::store::{Store, StoreFile};

        let alias = |id: &str| AgentAlias {
            name: "shared-name".into(),
            agent_id: id.into(),
            token: Secret::new(format!("{id}-fixture")),
            registered_at: iso8601_from_seconds(20.0),
            gate: None,
            owner_input_generation: None,
        };
        let mut live = registration("live", "live-id", KEY);
        live.auto_activated = Some(true);
        live.alias = Some(alias("live-alias-id"));
        let mut ended = registration("ended", "ended-id", KEY);
        ended.alias = Some(alias("ended-alias-id"));
        ended.missing_since = Some(iso8601_from_seconds(30.0));
        let mut other_workspace = registration("elsewhere", "other-workspace-id", LOCAL_KEY);
        other_workspace.alias = Some(alias("other-workspace-alias-id"));
        let mut foreign = registration("foreign", "foreign-id", KEY);
        foreign.alias = Some(alias("foreign-alias-id"));

        // Load a synthetic snapshot without a Core merge first resolving the collision.
        let (_temp, core, cloud) = core_prepared(false, |config| {
            let mut store = Store::default();
            store.ensure_desktop_sync_source_id();
            account_cloud(&mut store);
            for registration in [live.clone(), ended, other_workspace, foreign] {
                assert!(store.add(registration, Secret::new("agent-fixture")));
            }
            store.agent_owners.insert(
                "foreign-id".into(),
                AgentOwner {
                    user_id: "somebody-else".into(),
                    workspace_id: Some(WORKSPACE.into()),
                },
            );
            StoreFile::new(config.app_data_dir.join(STORE_FILE), "test-desk")
                .save(&store)
                .unwrap();
        });
        assert!(core.store.read(|store| {
            store.registrations.len() == 4
                && store
                    .registrations
                    .iter()
                    .all(|registration| registration.alias.is_some())
        }));
        *cloud.response.lock().unwrap() =
            Some(json!({"capabilities": {"native_session_identity": 1, "codex_active_sender": 1}}));
        core.sync_desktop_identities().await;

        let account = cloud.account().unwrap();
        let generation = cloud.identity_sync_generation();
        let body = core.sync_payload(&account, generation, None).unwrap().body;
        let rows = body["identities"].as_array().unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["address"], "live@test-desk-live-id");
        assert_eq!(rows[1]["address"], "shared-name@test-desk-live-alias-id");
        assert_eq!(
            rows[1]["native_session"],
            json!({"kind": "codex_sender", "id": live.target.id})
        );
    }

    #[tokio::test]
    async fn a_store_from_before_owner_records_still_syncs_its_agents() {
        // v2026.10.42 and earlier recorded no `agentOwners`: their agents
        // must keep their Cloud identities after an update.
        let (_temp, core, cloud) = core();
        core.store
            .update(|store| {
                account_cloud(store);
                assert!(store.add(registration("first", "agent-1", KEY), Secret::new("one")));
                assert!(store.add(registration("second", "agent-2", KEY), Secret::new("two")));
                assert!(store.agent_owners.is_empty());
            })
            .unwrap();

        core.sync_desktop_identities().await;

        let calls = cloud.writes();
        assert_eq!(calls.len(), 1);
        let names: Vec<&str> = calls[0].2.as_ref().unwrap()["identities"]
            .as_array()
            .unwrap()
            .iter()
            .map(|identity| identity["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["first", "second"]);
    }

    #[tokio::test]
    async fn scoped_workers_need_an_exact_launch_receipt_in_the_current_generation() {
        for versioned in [false, true] {
            check_scoped_launch_receipts(versioned).await;
        }
    }

    async fn check_scoped_launch_receipts(versioned: bool) {
        let (_temp, core, cloud) = core_with_account();
        let digest = format!("{:x}", Sha256::digest(KEY.as_bytes()));
        std::fs::create_dir_all(&core.config.app_data_dir).unwrap();
        std::fs::write(
            core.config.app_data_dir.join(NODE_FILE),
            json!({
                "nodeID":"node-1","nodeName":"test-desk","baseURL":CAST,"workspace":&digest[..16],
            })
            .to_string(),
        )
        .unwrap();
        core.hub.update(|status| {
            status.spawn = Some(SpawnStatus {
                state: SpawnState::Live,
                node_name: Some("test-desk".into()),
                claim: Some(SpawnClaim {
                    state: SpawnClaimState::Claimed,
                    note: None,
                }),
                ..SpawnStatus::default()
            })
        });
        let mut targets = vec![];
        let mut receipts = vec![];
        core.store.update(|store| {
            account_cloud(store);
            for (name, kind) in [("codex", SessionKind::Codex), ("claude", SessionKind::ClaudeTerminal)] {
                let mut worker = registration(name, name, KEY);
                worker.target.kind = kind;
                targets.push(worker.target.clone());
                let invocation = format!("launch-{name}");
                worker.spawn = Some(serde_json::from_value(json!({
                    "nodeID":"node-1","nodeName":"test-desk","invocationID":invocation,"harness":name
                })).unwrap());
                receipts.push(json!({"relay_workspace_id":"rw_cast","node_id":"node-1","invocation_id":invocation,
                    "agent_id":name,"name":name,"address":format!("{name}@test-desk"),"kind":name}));
                store.agent_owners.insert(name.into(), AgentOwner {
                    user_id: "user-1".into(), workspace_id: Some(WORKSPACE.into()),
                });
                assert!(store.add(worker, Secret::new("test-token")));
            }
        }).unwrap();
        let response = |rows: Vec<Value>| {
            json!({
                "capabilities":{"native_session_identity":1,"spawned_native_session_identity":1,
                    "claude_session_attestation":1, "claude_active_alias": u8::from(versioned)},
                "claude_attestation_version": if versioned { json!(2) } else { Value::Null },
                "spawn_receipts":rows,
            })
        };
        *cloud.response.lock().unwrap() = Some(response(receipts.clone()));
        core.sync_desktop_identities().await;
        let account = cloud.account().unwrap();
        let generation = cloud.identity_sync_generation();
        assert!(cloud.calls.lock().unwrap()[0]
            .1
            .contains("&spawn_node_id=node-1&spawn_invocation_id=launch-claude&spawn_invocation_id=launch-codex"));
        let payload = cloud.writes()[0].2.clone().unwrap();
        let rows = payload["identities"].as_array().unwrap();
        assert_eq!(rows.len(), 2);
        assert!(rows.iter().all(|r| r["spawn_node_id"] == "node-1"
            && r["spawn_invocation_id"] == format!("launch-{}", r["name"].as_str().unwrap())));
        assert!(core.codex_identity_accepted(&targets[0]));
        let signer = core
            .current_claude_identity(&account, generation, &targets[1])
            .unwrap();
        assert!(core.claude_identity_accepted(&account, generation, &targets[1], &signer));
        assert_eq!(signer.sender().binds_credential, versioned);
        for field in [
            "relay_workspace_id",
            "node_id",
            "invocation_id",
            "agent_id",
            "name",
            "address",
            "kind",
        ] {
            let mut wrong = receipts.clone();
            for row in &mut wrong {
                row[field] = json!("mismatch");
            }
            core.record_native_capability(&account, generation, &response(wrong));
            assert_eq!(
                core.sync_payload(&account, generation, None).unwrap().body["identities"],
                json!([]),
                "{field}"
            );
        }
        let mut duplicate = receipts.clone();
        duplicate.extend(receipts.clone());
        core.record_native_capability(&account, generation, &response(duplicate));
        assert!(!core.codex_identity_accepted(&targets[0]));
        assert!(core
            .current_claude_identity(&account, generation, &targets[1])
            .is_none());
        core.refresh_worker_receipt(&targets[0]).await;
        assert!(core.codex_identity_accepted(&targets[0]));
        cloud
            .identity_sync_generation
            .fetch_add(1, Ordering::SeqCst);
        assert!(!core.codex_identity_accepted(&targets[0]));
        assert!(!core.claude_identity_accepted(&account, generation, &targets[1], &signer));
    }

    #[tokio::test]
    async fn a_native_spawn_syncs_only_as_a_scoped_actor_from_a_claimed_node() {
        let (_temp, core, cloud) = core();
        let credited_owner = AgentOwner {
            user_id: "user-1".into(),
            workspace_id: Some(WORKSPACE.into()),
        };
        let bound_owner = SpawnOwner {
            user_id: credited_owner.user_id.clone(),
            workspace_id: WORKSPACE.into(),
            relay_workspace_id: "rw_cast".into(),
            actor_id: "actor-1".into(),
            authority_hash: "authority-fixture".into(),
        };
        let mut spawned = registration("spawned", "agent-2", KEY);
        spawned.alias = Some(AgentAlias {
            name: "alias".into(),
            agent_id: "agent-3".into(),
            token: Secret::new("alias-fixture"),
            registered_at: iso8601_from_seconds(1.0),
            gate: None,
            owner_input_generation: None,
        });
        let origin = SpawnOrigin {
            node_id: "node-1".into(),
            node_name: "test-desk".into(),
            invocation_id: "invocation-1".into(),
            harness: "codex".into(),
            requester: None,
            launcher: None,
            process: None,
            worker_cwd: None,
            owner: Some(bound_owner.clone()),
            taken_over_at: None,
            task_unconfirmed: None,
            gate_launch: false,
            approval_profile: None,
            approval_profile_defaulted: false,
            codex_full_access: false,
            orchestrator: None,
            task_id: None,
            account: None,
        };
        spawned.spawn = Some(origin.clone());
        let mut grok = registration("spawned-grok", "agent-4", KEY);
        grok.target.kind = SessionKind::Grok;
        grok.spawn = spawned.spawn.clone().map(|spawn| SpawnOrigin {
            harness: "grok".into(),
            invocation_id: "invocation-2".into(),
            ..spawn
        });
        core.store
            .update(|store| {
                account_cloud(store);
                assert!(store.add(registration("session", "agent-1", KEY), Secret::new("one")));
                assert!(store.add(spawned.clone(), Secret::new("two")));
                assert!(store.add(grok.clone(), Secret::new("four")));
                for agent in [&spawned, &grok] {
                    store
                        .agent_owners
                        .insert(agent.agent_id.clone(), credited_owner.clone());
                }
            })
            .unwrap();
        let live = SpawnStatus {
            state: SpawnState::Live,
            node_name: Some("test-desk".into()),
            claim: Some(SpawnClaim {
                state: SpawnClaimState::Claimed,
                note: None,
            }),
            ..SpawnStatus::default()
        };
        let write_enrollment = |id, name| {
            let digest = format!("{:x}", Sha256::digest(KEY.as_bytes()));
            let enrollment = json!({
                "nodeID": id, "nodeName": name, "baseURL": CAST,
                "workspace": &digest[..16],
            });
            std::fs::write(
                core.config.app_data_dir.join(NODE_FILE),
                serde_json::to_vec(&enrollment).unwrap(),
            )
            .unwrap();
        };
        write_enrollment("node-1", "test-desk");
        core.hub.update(|status| status.spawn = Some(live.clone()));
        // Cloud must explicitly support checking a spawn's live agent and
        // node claim before Desktop includes its credential in the snapshot.
        *cloud.response.lock().unwrap() = Some(json!({
            "capabilities": {"native_session_identity": 1}
        }));

        core.sync_desktop_identities().await;
        let first = cloud.writes();
        let ordinary = first[0].2.as_ref().unwrap()["identities"][0].clone();
        assert_eq!(ordinary["agent_id"], "agent-1");
        assert_eq!(
            first[0].2.as_ref().unwrap()["identities"],
            json!([ordinary])
        );

        *cloud.response.lock().unwrap() = Some(json!({
            "capabilities": {
                "native_session_identity": 1,
                "codex_active_sender": 1,
                "provider_native_session_identity": 1,
                "spawned_native_session_identity": 1
            }
        }));
        cloud
            .identity_sync_generation
            .fetch_add(1, Ordering::SeqCst);
        core.sync_desktop_identities().await;
        let calls = cloud.writes();
        assert_eq!(calls.len(), 2);
        let with_spawn = json!([ordinary, {
            "name": "spawned",
            "address": "spawned@test-desk",
            "agent_id": "agent-2",
            "token": "two",
            "native_session": {"kind": "codex", "id": spawned.target.id},
            "spawn_node_id": "node-1",
        }]);
        assert_eq!(calls[1].2.as_ref().unwrap()["identities"], with_spawn);
        assert!(core.codex_identity_accepted(&spawned.target));

        let snapshot = || {
            let account = cloud.account().unwrap();
            let generation = cloud.identity_sync_generation();
            core.sync_payload(&account, generation, None).unwrap().body["identities"].clone()
        };
        let without_spawn = json!([ordinary]);
        let update_origin = |origin| {
            core.store
                .update(|store| {
                    let mut registration = spawned.clone();
                    registration.spawn = Some(origin);
                    store.update(registration);
                })
                .unwrap();
        };

        for (reason, denied) in [
            (
                // A worker started under B without a bound owner can be
                // credited to A after B releases and A claims this node.
                // The current A claim and per-agent credit are insufficient.
                "unbound old worker after node transfer",
                SpawnOrigin {
                    owner: None,
                    ..origin.clone()
                },
            ),
            (
                "different owner",
                SpawnOrigin {
                    owner: Some(SpawnOwner {
                        user_id: "other-user".into(),
                        ..bound_owner.clone()
                    }),
                    ..origin.clone()
                },
            ),
            (
                "owner in another workspace",
                SpawnOrigin {
                    owner: Some(SpawnOwner {
                        workspace_id: "other-workspace".into(),
                        ..bound_owner.clone()
                    }),
                    ..origin.clone()
                },
            ),
            (
                "gate launch",
                SpawnOrigin {
                    gate_launch: true,
                    ..origin.clone()
                },
            ),
            (
                "taken over",
                SpawnOrigin {
                    taken_over_at: Some(iso8601_from_seconds(2.0)),
                    ..origin.clone()
                },
            ),
            (
                "different node with the same name",
                SpawnOrigin {
                    node_id: "node-2".into(),
                    ..origin.clone()
                },
            ),
        ] {
            update_origin(denied);
            assert_eq!(snapshot(), without_spawn, "{reason}");
        }

        write_enrollment("bad/node", "test-desk");
        update_origin(SpawnOrigin {
            node_id: "bad/node".into(),
            ..origin.clone()
        });
        assert_eq!(
            snapshot(),
            without_spawn,
            "malformed ID leaves ordinary rows"
        );
        update_origin(origin);

        // A stale name in the spawn's record does not change its node ID.
        write_enrollment("node-1", "renamed-desk");
        assert_eq!(
            snapshot(),
            without_spawn,
            "live status has a different enrollment name"
        );
        core.hub.update(|status| {
            status.spawn.as_mut().unwrap().node_name = Some("renamed-desk".into());
        });
        assert_eq!(snapshot(), with_spawn, "same ID after node rename");
        core.hub.update(|status| {
            status.spawn.as_mut().unwrap().state = SpawnState::Waiting;
        });
        assert_eq!(snapshot(), without_spawn, "node is offline");
        core.store
            .update(|store| store.agent_owners.remove(&spawned.agent_id))
            .unwrap();
        core.hub.update(|status| {
            status.spawn.as_mut().unwrap().state = SpawnState::Live;
        });
        assert_eq!(snapshot(), without_spawn, "missing node-owner credit");
        core.store
            .update(|store| {
                store
                    .agent_owners
                    .insert(spawned.agent_id.clone(), credited_owner)
            })
            .unwrap();
        core.hub.update(|status| {
            status.spawn.as_mut().unwrap().claim.as_mut().unwrap().state =
                SpawnClaimState::OwnedByOther;
        });
        assert_eq!(
            snapshot(),
            without_spawn,
            "node claim belongs to another person"
        );
        core.hub.update(|status| {
            status.spawn.as_mut().unwrap().claim.as_mut().unwrap().state = SpawnClaimState::Claimed;
        });
        assert_eq!(snapshot(), with_spawn);

        *cloud.response.lock().unwrap() = Some(json!({
            "capabilities": {"native_session_identity": 1}
        }));
        core.refresh_mcp_links().await;
        core.sync_desktop_identities().await;
        let calls = cloud.writes();
        assert_eq!(calls.len(), 3);
        assert_eq!(calls[2].2.as_ref().unwrap()["identities"], without_spawn);
        assert!(!core.codex_identity_accepted(&spawned.target));

        *cloud.response.lock().unwrap() = Some(json!({
            "capabilities": {
                "native_session_identity": 1,
                "spawned_native_session_identity": 1
            },
            "synced": 1,
            "skipped": [{"agent_id": "agent-2", "reason": "not_owned"}]
        }));
        cloud
            .identity_sync_generation
            .fetch_add(1, Ordering::SeqCst);
        core.sync_desktop_identities().await;
        assert_eq!(
            cloud.writes()[3].2.as_ref().unwrap()["identities"],
            with_spawn
        );
        assert!(!core.codex_identity_accepted(&spawned.target));
    }

    #[tokio::test]
    async fn an_agent_recorded_for_another_person_or_workspace_stays_here() {
        let (_temp, core, cloud) = core();
        core.store
            .update(|store| {
                account_cloud(store);
                for (name, id, user, workspace) in [
                    ("mine", "agent-1", "user-1", Some(WORKSPACE)),
                    ("theirs", "agent-2", "user-2", Some(WORKSPACE)),
                    ("elsewhere", "agent-3", "user-1", Some("another-workspace")),
                    ("mine-anywhere", "agent-4", "user-1", None),
                ] {
                    assert!(store.add(registration(name, id, KEY), Secret::new(name)));
                    store.agent_owners.insert(
                        id.into(),
                        agent_relay_node::relay::cloud_session::AgentOwner {
                            user_id: user.into(),
                            workspace_id: workspace.map(Into::into),
                        },
                    );
                }
            })
            .unwrap();

        core.sync_desktop_identities().await;

        let calls = cloud.writes();
        let names: Vec<&str> = calls[0].2.as_ref().unwrap()["identities"]
            .as_array()
            .unwrap()
            .iter()
            .map(|identity| identity["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["mine", "mine-anywhere"]);
    }

    #[tokio::test]
    async fn a_permanent_identity_refusal_is_reported_once_per_snapshot() {
        let (_temp, core, cloud) = core();
        *cloud.failure.lock().unwrap() = Some(CloudError::Status {
            status: 403,
            message: Some(
                "Desktop identity @first could not be verified in this workspace.".into(),
            ),
            code: None,
        });
        core.store
            .update(|store| {
                account_cloud(store);
                assert!(store.add(registration("first", "agent-1", KEY), Secret::new("one")));
            })
            .unwrap();
        let mut events = core.hub.subscribe();

        core.sync_desktop_identities().await;
        core.sync_desktop_identities().await;

        let reported = std::iter::from_fn(|| events.try_recv().ok())
            .filter(|event| event.topic == agent_relay_node::relay::protocol::Topic::Activity)
            .map(|event| {
                event.data["message"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string()
            })
            .collect::<Vec<_>>();
        assert_eq!(
            reported,
            ["Desktop identity sync failed (HTTP 403): Desktop identity @first could not be verified in this workspace."]
        );
        assert!(!reported[0].contains("one"));
        assert_eq!(cloud.writes().len(), 1);

        *cloud.failure.lock().unwrap() = None;
        core.store
            .update(|store| {
                assert!(store.add(registration("second", "agent-2", KEY), Secret::new("two")));
            })
            .unwrap();
        core.sync_desktop_identities().await;
        assert_eq!(cloud.writes().len(), 2);
    }

    #[test]
    fn a_404_means_no_identity_route_only_beside_another_site() {
        let missing = CloudError::Status {
            status: 404,
            message: Some("Route not found".into()),
            code: None,
        };
        assert!(identity_sync_unsupported(
            "https://gcp-proof.example",
            &missing
        ));
        assert!(!identity_sync_unsupported(
            agent_relay_node::relay::links::DEFAULT_SITE_URL,
            &missing
        ));
        for error in [
            CloudError::Unreachable,
            CloudError::Rejected,
            CloudError::Status {
                status: 403,
                message: None,
                code: None,
            },
            CloudError::Status {
                status: 503,
                message: None,
                code: None,
            },
        ] {
            assert!(
                !identity_sync_unsupported("https://gcp-proof.example", &error),
                "{error}"
            );
        }
    }

    /// A self-hosted site without the identity route (relay-control, seen
    /// in an end-to-end test) is not a failed sync: said once,
    /// at Info, and not held against the sign-in.
    #[tokio::test]
    async fn a_site_without_the_identity_route_is_reported_once_and_not_as_a_failure() {
        let (_temp, core, cloud) = core();
        *cloud.site.lock().unwrap() = Some("https://gcp-proof.example".into());
        *cloud.failure.lock().unwrap() = Some(CloudError::Status {
            status: 404,
            message: Some("Route not found".into()),
            code: None,
        });
        core.store
            .update(|store| {
                account_cloud(store);
                assert!(store.add(registration("first", "agent-1", KEY), Secret::new("one")));
            })
            .unwrap();
        // With an account, so the sync's outcome reaches `cloud_binding`.
        let core = Identities {
            account: Some(Arc::new(Account::new(
                &BTreeMap::new(),
                &core.config().app_data_dir,
                Arc::new(crate::history::uploader::Uploader::new(Arc::new(
                    crate::history::uploader::ProcessRunner::new(
                        core.config().home.join("unused-probe"),
                    ),
                ))),
            ))),
            core: core.core.clone(),
            state: core.state.clone(),
        };
        crate::account::cloud_binding::note_ready_for_test(&core);
        let mut events = core.hub.subscribe();

        core.sync_desktop_identities().await;
        assert_eq!(crate::account::cloud_binding::report(&core), Some("ready"));
        // The next pass backs off; still no failed sync.
        core.sync_desktop_identities().await;
        assert_eq!(crate::account::cloud_binding::report(&core), Some("ready"));

        let reported = std::iter::from_fn(|| events.try_recv().ok())
            .filter(|event| event.topic == agent_relay_node::relay::protocol::Topic::Activity)
            .map(|event| {
                (
                    event.data["level"].as_str().unwrap_or_default().to_string(),
                    event.data["message"]
                        .as_str()
                        .unwrap_or_default()
                        .to_string(),
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(
            reported,
            [(
                "info".to_string(),
                "Desktop identity sync is not available on https://gcp-proof.example; this computer's agents are not linked to hosted MCP sessions.".to_string()
            )]
        );
        assert_eq!(cloud.writes().len(), 1, "backed off like a refusal");
    }

    #[tokio::test]
    async fn an_unchanged_set_cloud_accepted_is_not_sent_again() {
        let (_temp, core, cloud) = core();
        core.store
            .update(|store| {
                account_cloud(store);
                assert!(store.add(registration("first", "agent-1", KEY), Secret::new("one")));
            })
            .unwrap();
        core.sync_desktop_identities().await;
        core.sync_desktop_identities().await;
        assert_eq!(cloud.writes().len(), 1, "Cloud already holds it");

        // A changed set is sent at once.
        core.store
            .update(|store| {
                assert!(store.add(registration("second", "agent-2", KEY), Secret::new("two")));
            })
            .unwrap();
        core.sync_desktop_identities().await;
        assert_eq!(cloud.writes().len(), 2);

        // So is the same set after a new sign-in.
        cloud
            .identity_sync_generation
            .fetch_add(1, Ordering::SeqCst);
        core.sync_desktop_identities().await;
        assert_eq!(cloud.writes().len(), 3);
    }

    #[tokio::test]
    async fn a_sync_cloud_answers_with_every_identity_skipped_completes() {
        let (_temp, core, cloud) = core();
        *cloud.response.lock().unwrap() = Some(json!({
            "synced": 0,
            "skipped": [{"agent_id": "agent-1", "reason": "unverified"}],
        }));
        core.store
            .update(|store| {
                account_cloud(store);
                assert!(store.add(registration("first", "agent-1", KEY), Secret::new("one")));
            })
            .unwrap();
        core.sync_desktop_identities().await;
        core.sync_desktop_identities().await;
        assert_eq!(cloud.writes().len(), 1, "a 200 is a sync");
    }

    #[tokio::test]
    async fn a_skipped_codex_registration_is_not_synced() {
        let (_temp, core, cloud) = core();
        let chat = registration("first", "agent-1", KEY);
        core.store
            .update(|store| {
                account_cloud(store);
                assert!(store.add(chat.clone(), Secret::new("one")));
            })
            .unwrap();
        *cloud.response.lock().unwrap() = Some(json!({
            "capabilities": {"native_session_identity": 1},
            "synced": 0,
            "skipped": [{"agent_id": "agent-1", "reason": "unverified"}]
        }));
        core.sync_desktop_identities().await;
        let body = cloud.writes()[0].2.clone().unwrap();
        let account = core.plugins.cloud.account().unwrap();
        let generation = core.plugins.cloud.identity_sync_generation();
        assert!(!core.state.identity_synced(
            &account,
            generation,
            body["source_id"].as_str().unwrap(),
            &body["identities"][0]
        ));
    }

    #[tokio::test(start_paused = true)]
    async fn a_skipped_codex_registration_retries_and_becomes_ready_after_acceptance() {
        let (_temp, core, cloud) = core();
        let chat = registration("first", "agent-1", KEY);
        core.store
            .update(|store| {
                account_cloud(store);
                assert!(store.add(chat.clone(), Secret::new("one")));
            })
            .unwrap();
        *cloud.response.lock().unwrap() = Some(json!({
            "capabilities": {"native_session_identity": 1},
            "synced": 0,
            "skipped": [{"agent_id": "agent-1", "reason": "unverified"}]
        }));
        core.sync_desktop_identities().await;
        assert!(!core.codex_identity_accepted(&chat.target));
        *cloud.response.lock().unwrap() = Some(json!({"synced": 1}));
        core.sync_desktop_identities().await;
        assert_eq!(cloud.writes().len(), 1, "skipped rows use a short retry");
        tokio::time::advance(Duration::from_secs(61)).await;
        core.sync_desktop_identities().await;
        assert_eq!(cloud.writes().len(), 2);
        assert!(core.codex_identity_accepted(&chat.target));
    }

    #[tokio::test(start_paused = true)]
    async fn an_unchanged_not_owned_registration_waits_for_refresh() {
        let (_temp, core, cloud) = core();
        let mut events = core.hub.subscribe();
        let chat = registration("first", "agent-1", KEY);
        core.store
            .update(|store| {
                account_cloud(store);
                assert!(store.add(chat.clone(), Secret::new("one")));
            })
            .unwrap();
        *cloud.response.lock().unwrap() = Some(json!({
            "capabilities": {"native_session_identity": 1},
            "synced": 0,
            "skipped": [{"agent_id": "agent-1", "reason": "not_owned"}]
        }));
        core.sync_desktop_identities().await;
        assert!(!core.codex_identity_accepted(&chat.target));
        let warnings = activity_lines(&mut events);
        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0].0, "warning");
        assert!(warnings[0].1.contains("@first"));
        assert!(warnings[0].1.contains("cannot be claimed automatically"));
        *cloud.response.lock().unwrap() = Some(json!({"synced": 1}));
        tokio::time::advance(Duration::from_secs(61)).await;
        core.sync_desktop_identities().await;
        assert_eq!(
            cloud.writes().len(),
            1,
            "unchanged not_owned rows do not retry every minute"
        );
        assert!(!core.codex_identity_accepted(&chat.target));
        assert!(activity_lines(&mut events).is_empty());
        tokio::time::advance(Duration::from_secs(30 * 60)).await;
        core.sync_desktop_identities().await;
        assert_eq!(
            cloud.writes().len(),
            2,
            "the normal refresh rechecks ownership"
        );
        assert!(core.codex_identity_accepted(&chat.target));
    }

    #[tokio::test]
    async fn a_changed_codex_credential_or_account_cannot_reuse_an_accepted_receipt() {
        let (_temp, core, cloud) = core();
        let chat = registration("first", "agent-1", KEY);
        core.store
            .update(|store| {
                account_cloud(store);
                assert!(store.add(chat.clone(), Secret::new("one")));
            })
            .unwrap();
        *cloud.response.lock().unwrap() = Some(json!({
            "capabilities": {"native_session_identity": 1}, "synced": 1
        }));
        core.sync_desktop_identities().await;
        assert!(core.codex_identity_accepted(&chat.target));
        core.store
            .update(|store| {
                store
                    .tokens
                    .insert(chat.name.clone(), Secret::new("changed"));
            })
            .unwrap();
        assert!(!core.codex_identity_accepted(&chat.target));
        core.store
            .update(|store| {
                store.tokens.insert(chat.name.clone(), Secret::new("one"));
            })
            .unwrap();
        *cloud.site.lock().unwrap() = Some("https://another.agentrelay.com".into());
        assert!(!core.codex_identity_accepted(&chat.target));
        *cloud.site.lock().unwrap() = None;
        core.store
            .update(|store| {
                let current = store.registration_for(&chat.target).unwrap().name.clone();
                store
                    .registrations
                    .iter_mut()
                    .find(|registration| registration.target == chat.target)
                    .unwrap()
                    .name = "renamed".into();
                let token = store.tokens.remove(&current).unwrap();
                store.tokens.insert("renamed".into(), token);
            })
            .unwrap();
        assert!(!core.codex_identity_accepted(&chat.target));
    }

    #[tokio::test(start_paused = true)]
    async fn a_codex_receipt_requires_an_exact_count_and_expires() {
        let (_temp, core, cloud) = core();
        let chat = registration("first", "agent-1", KEY);
        core.store
            .update(|store| {
                account_cloud(store);
                assert!(store.add(chat.clone(), Secret::new("one")));
            })
            .unwrap();
        *cloud.response.lock().unwrap() = Some(json!({
            "capabilities": {"native_session_identity": 1}, "synced": true
        }));
        core.sync_desktop_identities().await;
        assert!(!core.codex_identity_accepted(&chat.target));
        *cloud.response.lock().unwrap() = Some(json!({"synced": 1}));
        tokio::time::advance(Duration::from_secs(61)).await;
        core.sync_desktop_identities().await;
        assert!(core.codex_identity_accepted(&chat.target));
        tokio::time::advance(Duration::from_secs(30 * 60)).await;
        assert!(!core.codex_identity_accepted(&chat.target));
    }

    #[tokio::test]
    async fn a_failed_sync_is_not_taken_as_synced() {
        let (_temp, core, cloud) = core();
        core.store
            .update(|store| {
                account_cloud(store);
                assert!(store.add(registration("first", "agent-1", KEY), Secret::new("one")));
            })
            .unwrap();
        core.sync_desktop_identities().await;
        *cloud.failure.lock().unwrap() = Some(CloudError::Status {
            status: 500,
            message: None,
            code: None,
        });
        core.store
            .update(|store| {
                assert!(store.add(registration("second", "agent-2", KEY), Secret::new("two")));
            })
            .unwrap();
        core.sync_desktop_identities().await;
        *cloud.failure.lock().unwrap() = None;
        core.sync_desktop_identities().await;
        assert_eq!(cloud.writes().len(), 3, "the failed set is sent again");
    }

    #[tokio::test]
    async fn cloud_unable_to_verify_backs_off_like_a_refusal() {
        let (_temp, core, cloud) = core();
        *cloud.failure.lock().unwrap() = Some(CloudError::Status {
            status: 503,
            message: Some("Agent Relay could not verify desktop identities right now.".into()),
            code: None,
        });
        core.store
            .update(|store| {
                account_cloud(store);
                assert!(store.add(registration("first", "agent-1", KEY), Secret::new("one")));
            })
            .unwrap();
        let mut events = core.hub.subscribe();
        core.sync_desktop_identities().await;
        core.sync_desktop_identities().await;
        assert_eq!(cloud.writes().len(), 1, "not sent again every pass");
        let reported = std::iter::from_fn(|| events.try_recv().ok())
            .filter(|event| event.topic == agent_relay_node::relay::protocol::Topic::Activity)
            .count();
        assert_eq!(reported, 1, "reported once");
    }

    #[tokio::test]
    async fn a_new_sign_in_retries_an_unchanged_refusal() {
        let (_temp, core, cloud) = core();
        *cloud.failure.lock().unwrap() = Some(CloudError::Status {
            status: 403,
            message: None,
            code: None,
        });
        core.store
            .update(|store| {
                account_cloud(store);
                assert!(store.add(registration("first", "agent-1", KEY), Secret::new("one")));
            })
            .unwrap();
        core.sync_desktop_identities().await;
        assert_eq!(cloud.writes().len(), 1);

        *cloud.failure.lock().unwrap() = None;
        cloud
            .identity_sync_generation
            .fetch_add(1, Ordering::SeqCst);
        core.sync_desktop_identities().await;

        assert_eq!(cloud.writes().len(), 2);
    }

    #[test]
    fn a_different_key_needs_a_verified_matching_relay_workspace() {
        let active = Workspace {
            key: Secret::new(LOCAL_KEY),
            base_url: CAST.into(),
            workspace_id: Some("rw_cast".into()),
            source: Default::default(),
            control_url: None,
            gate_url: None,
        };
        let mut status = WorkspaceStatus::discovered(Some(&active));
        let account_id = "rw_cast".to_string();
        assert!(!verified_as_account_workspace(
            Some(&active),
            &status,
            Some(&account_id)
        ));
        assert_eq!(status.verification, Verification::Pending);
        status.verification = Verification::Verified;
        assert!(verified_as_account_workspace(
            Some(&active),
            &status,
            Some(&account_id)
        ));
        status.workspace_id = Some("rw_other".into());
        assert!(!verified_as_account_workspace(
            Some(&active),
            &status,
            Some(&account_id)
        ));
    }

    #[tokio::test]
    async fn a_failed_old_workspace_clear_does_not_starve_the_current_upsert() {
        let (_temp, core, cloud) = core();
        core.store
            .update(|store| {
                let source = store.desktop_sync_source_id.clone().unwrap();
                store.cloud = Some(CloudWorkspace {
                    key: Secret::new(KEY),
                    base_url: CAST.into(),
                    workspace_id: Some("rw_cast".into()),
                    account_workspace_id: Some(WORKSPACE.into()),
                    name: None,
                    relayfile_workspace_id: None,
                    gate_url: None,
                });
                store.desktop_identity_clears_pending = Some(vec![DesktopIdentityClear::new(
                    "00000000-0000-4000-8000-000000000099".into(),
                    source,
                    CloudSession {
                        access_token: Secret::new("old-access"),
                        access_token_expires_at: Some("2099-01-01T00:00:00Z".into()),
                        refresh_token: None,
                        refresh_token_expires_at: None,
                        site_url: "http://127.0.0.1:1".into(),
                    },
                    false,
                )]);
            })
            .unwrap();

        core.sync_desktop_identities().await;

        assert_eq!(cloud.writes().len(), 1);
        assert_eq!(
            core.store
                .read(|store| store.desktop_identity_clears_pending.as_ref().map(Vec::len)),
            Some(1)
        );
    }

    #[tokio::test]
    async fn a_deleted_workspace_finishes_its_clear() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let site = format!("http://{}", listener.local_addr().unwrap());
        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut content_length = 0;
            let mut line = String::new();
            loop {
                line.clear();
                reader.read_line(&mut line).unwrap();
                let header = line.trim_end();
                if header.is_empty() {
                    break;
                }
                if let Some((name, value)) = header.split_once(':') {
                    if name.eq_ignore_ascii_case("content-length") {
                        content_length = value.trim().parse().unwrap();
                    }
                }
            }
            let mut body = vec![0; content_length];
            reader.read_exact(&mut body).unwrap();
            let answer = r#"{"error":"Workspace not found"}"#;
            let mut stream = stream;
            write!(
                stream,
                "HTTP/1.1 404 Not Found\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                answer.len()
            )
            .unwrap();
        });
        let (_temp, core, _cloud) = core();
        core.store
            .update(|store| {
                let source = store.desktop_sync_source_id.clone().unwrap();
                store.desktop_identity_clears_pending = Some(vec![DesktopIdentityClear::new(
                    "0fb35c2e-861f-4d44-848e-fa3f5a3e192e".into(),
                    source,
                    CloudSession {
                        access_token: Secret::new("old-access"),
                        access_token_expires_at: Some("2099-01-01T00:00:00Z".into()),
                        refresh_token: None,
                        refresh_token_expires_at: None,
                        site_url: site,
                    },
                    false,
                )]);
            })
            .unwrap();

        core.sync_desktop_identities().await;
        server.join().unwrap();

        assert_eq!(
            core.store
                .read(|store| store.desktop_identity_clears_pending.clone()),
            None
        );
    }

    #[tokio::test]
    async fn current_sign_in_finishes_clear_when_saved_refresh_fails() {
        let (_temp, core, cloud) = core();
        core.store
            .update(|store| {
                let source = store.desktop_sync_source_id.clone().unwrap();
                store.desktop_identity_clears_pending = Some(vec![DesktopIdentityClear::new(
                    WORKSPACE.into(),
                    source,
                    CloudSession {
                        access_token: Secret::new("expired-access"),
                        access_token_expires_at: Some("2000-01-01T00:00:00Z".into()),
                        refresh_token: Some(Secret::new("rejected-refresh")),
                        refresh_token_expires_at: Some("2099-01-01T00:00:00Z".into()),
                        site_url: "http://127.0.0.1:1".into(),
                    },
                    false,
                )]);
            })
            .unwrap();

        core.sync_desktop_identities().await;

        assert_eq!(cloud.calls.lock().unwrap().len(), 1);
        assert_eq!(
            core.store
                .read(|store| store.desktop_identity_clears_pending.as_ref().map(Vec::len)),
            None
        );
    }

    #[tokio::test]
    async fn a_finished_clear_has_the_current_set_sent_again() {
        let (_temp, core, cloud) = core();
        core.store
            .update(|store| {
                account_cloud(store);
                assert!(store.add(registration("first", "agent-1", KEY), Secret::new("one")));
            })
            .unwrap();
        core.sync_desktop_identities().await;
        assert_eq!(cloud.writes().len(), 1);

        // A clear for this source, left by an earlier sign-in, finishes now
        // and empties what Cloud holds from it.
        core.store
            .update(|store| {
                let source = store.desktop_sync_source_id.clone().unwrap();
                store.desktop_identity_clears_pending = Some(vec![DesktopIdentityClear::new(
                    WORKSPACE.into(),
                    source,
                    CloudSession {
                        access_token: Secret::new("expired-access"),
                        access_token_expires_at: Some("2000-01-01T00:00:00Z".into()),
                        refresh_token: Some(Secret::new("rejected-refresh")),
                        refresh_token_expires_at: Some("2099-01-01T00:00:00Z".into()),
                        site_url: "http://127.0.0.1:1".into(),
                    },
                    false,
                )]);
            })
            .unwrap();
        core.sync_desktop_identities().await;

        let calls = cloud.writes();
        assert_eq!(calls.len(), 3, "the clear, then the unchanged set again");
        let (_, _, body) = calls.last().unwrap();
        assert_eq!(
            body.as_ref().unwrap()["identities"]
                .as_array()
                .map(Vec::len),
            Some(1)
        );
    }

    #[tokio::test]
    async fn current_sign_in_finishes_clear_when_rejected_access_cannot_refresh() {
        let (_temp, core, cloud) = core();
        let site = RejectingSite::start();
        core.store
            .update(|store| {
                let source = store.desktop_sync_source_id.clone().unwrap();
                store.desktop_identity_clears_pending = Some(vec![DesktopIdentityClear::new(
                    WORKSPACE.into(),
                    source,
                    CloudSession {
                        access_token: Secret::new("rejected-access"),
                        access_token_expires_at: Some("2099-01-01T00:00:00Z".into()),
                        refresh_token: Some(Secret::new("rejected-refresh")),
                        refresh_token_expires_at: Some("2099-01-01T00:00:00Z".into()),
                        site_url: site.url.clone(),
                    },
                    false,
                )]);
            })
            .unwrap();

        core.sync_desktop_identities().await;
        assert_eq!(site.finish().await, 2);

        assert_eq!(cloud.calls.lock().unwrap().len(), 1);
        assert_eq!(
            core.store
                .read(|store| store.desktop_identity_clears_pending.as_ref().map(Vec::len)),
            None
        );
    }

    fn account_cloud(store: &mut agent_relay_node::relay::store::Store) {
        store.cloud = Some(CloudWorkspace {
            key: Secret::new(KEY),
            base_url: CAST.into(),
            workspace_id: Some("rw_cast".into()),
            account_workspace_id: Some(WORKSPACE.into()),
            name: None,
            relayfile_workspace_id: None,
            gate_url: None,
        });
    }

    fn registered_at(at: &str, name: &str, agent_id: &str) -> Registration {
        Registration {
            registered_at: at.into(),
            ..registration(name, agent_id, KEY)
        }
    }

    /// What `Core::relay_mcp_access` answers with this sync as the account.
    fn access(core: &Identities, name: &str) -> McpAccess {
        let registration = core.store.read(|store| {
            store
                .registrations
                .iter()
                .find(|registration| registration.name == name)
                .unwrap()
                .clone()
        });
        let linked = core.mcp_linked_at(&registration.agent_id);
        let linked = hosted_mcp::linked_after(
            &registration.registered_at,
            Some(hosted_mcp::SERVER_NAME),
            linked.as_deref(),
        );
        if linked.is_some() {
            McpAccess::Declared
        } else {
            McpAccess::from_declared(registration.mcp.as_deref())
        }
    }

    #[tokio::test]
    async fn a_hosted_mcp_link_cloud_reports_since_registration_shows_the_tools() {
        let (_temp, core, cloud) = core();
        core.store
            .update(|store| {
                account_cloud(store);
                for (name, id) in [
                    ("linked", "agent-1"),
                    ("stale", "agent-2"),
                    ("plain", "agent-3"),
                ] {
                    assert!(store.add(
                        registered_at("2026-10-15T15:00:00Z", name, id),
                        Secret::new(format!("{name}-secret")),
                    ));
                }
            })
            .unwrap();
        *cloud.response.lock().unwrap() = Some(json!({"synced": 3, "identities": [
            {"agent_id": "agent-1", "linked_mcp": "agent-relay-sessions", "linked_at": "2026-10-15T15:05:00.000Z"},
            {"agent_id": "agent-2", "linked_mcp": "agent-relay-sessions", "linked_at": "2026-10-15T14:00:00.000Z"},
            {"agent_id": "agent-3", "linked_mcp": null, "linked_at": null},
        ]}));

        core.sync_desktop_identities().await;

        assert_eq!(access(&core, "linked"), McpAccess::Declared);
        assert_eq!(access(&core, "stale"), McpAccess::Unknown);
        assert_eq!(access(&core, "plain"), McpAccess::Unknown);
        assert_eq!(
            core.mcp_linked_at("agent-1"),
            Some("2026-10-15T15:05:00.000Z".into())
        );
    }

    #[tokio::test]
    async fn a_link_outranks_the_declared_word_and_leaves_when_cloud_drops_it() {
        let (_temp, core, cloud) = core();
        core.store
            .update(|store| {
                account_cloud(store);
                let mut said_none = registered_at("2026-10-15T15:00:00Z", "said-none", "agent-1");
                said_none.mcp = Some(NO_SERVER_FOR_TEST.into());
                assert!(store.add(said_none, Secret::new("secret")));
            })
            .unwrap();
        assert_eq!(access(&core, "said-none"), McpAccess::SocketOnly);
        *cloud.response.lock().unwrap() = Some(json!({"identities": [
            {"agent_id": "agent-1", "linked_mcp": "agent-relay-sessions", "linked_at": "2026-10-15T15:05:00Z"},
        ]}));

        core.refresh_mcp_links().await;
        assert_eq!(access(&core, "said-none"), McpAccess::Declared);
        {
            let calls = cloud.calls.lock().unwrap();
            let (method, path, body) = calls.last().unwrap();
            assert_eq!(method, "GET");
            let source = core
                .store
                .read(|store| store.desktop_sync_source_id.clone().unwrap());
            assert_eq!(
                path,
                &format!("{}?source_id={source}", super::path(WORKSPACE))
            );
            assert!(body.is_none(), "the link read sends no tokens");
        }

        // An older Cloud without the report changes nothing.
        *cloud.response.lock().unwrap() = Some(json!({"synced": 1}));
        core.sync_desktop_identities().await;
        assert_eq!(access(&core, "said-none"), McpAccess::Declared);

        // leave_relay removed the binding: back to the declared word.
        *cloud.response.lock().unwrap() = Some(json!({"identities": [
            {"agent_id": "agent-1", "linked_mcp": null, "linked_at": null},
        ]}));
        core.refresh_mcp_links().await;
        assert_eq!(access(&core, "said-none"), McpAccess::SocketOnly);
    }

    #[tokio::test]
    async fn capability_discovery_does_not_wait_for_the_first_agent_to_join() {
        let (_temp, core, cloud) = core();
        core.refresh_mcp_links().await;
        assert!(cloud.calls.lock().unwrap().is_empty());
        *cloud.response.lock().unwrap() = Some(json!({
            "identities": [],
            "capabilities": {"claude_session_attestation": 1}
        }));
        core.store.update(account_cloud).unwrap();
        assert!(core.store.read(|store| store.registrations.is_empty()));
        assert!(!core.claude_attestation_verified());

        core.refresh_mcp_links().await;

        assert!(core.claude_attestation_verified());
        let calls = cloud.calls.lock().unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, "GET");
        assert!(calls[0].2.is_none(), "discovery sends no agent tokens");
    }

    /// Cloud replaces the registered attestation key with each sync's: the
    /// first sync after launch must not go before the capability is known.
    #[tokio::test]
    async fn the_first_sync_reads_the_capability_and_sends_the_attestation_key() {
        let (_temp, core, cloud) = core_with_account();
        core.store
            .update(|store| {
                account_cloud(store);
                assert!(store.add(registration("chat", "agent-1", KEY), Secret::new("secret")));
            })
            .unwrap();
        *cloud.response.lock().unwrap() = Some(json!({
            "synced": 1,
            "identities": [],
            "capabilities": {"claude_session_attestation": 1}
        }));
        assert!(!core.claude_attestation_verified());

        core.sync_desktop_identities().await;

        assert!(core.claude_attestation_verified());
        let key = core.account.as_ref().unwrap();
        let key = key.attestation_key.get(&core.config.app_data_dir).unwrap();
        let calls = cloud.calls.lock().unwrap();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].0, "GET");
        assert!(calls[0].2.is_none(), "the capability read sends no tokens");
        assert_eq!(calls[1].0, "PUT");
        assert_eq!(
            calls[1].2.as_ref().unwrap()["attestation_key"],
            key.registration()
        );
    }

    #[tokio::test]
    async fn a_sync_with_the_capability_known_reads_nothing_first() {
        let (_temp, core, cloud) = core_with_account();
        core.store
            .update(|store| {
                account_cloud(store);
                assert!(store.add(registration("chat", "agent-1", KEY), Secret::new("secret")));
            })
            .unwrap();
        *cloud.response.lock().unwrap() = Some(json!({
            "synced": 1,
            "identities": [],
            "capabilities": {"cursor_session_attestation": 1}
        }));
        core.refresh_mcp_links().await;
        assert_eq!(cloud.calls.lock().unwrap().len(), 1);

        core.sync_desktop_identities().await;

        let calls = cloud.calls.lock().unwrap();
        assert_eq!(calls.len(), 2, "only the PUT follows the read");
        assert_eq!(calls[1].0, "PUT");
        assert!(calls[1]
            .2
            .as_ref()
            .unwrap()
            .get("attestation_key")
            .is_some());
    }

    /// A sync without the capability would carry no attestation key and so
    /// delete the one Cloud holds: after a failed read it waits for one that
    /// succeeds, and that sync carries the key.
    #[tokio::test]
    async fn a_failed_capability_read_holds_back_a_sync_that_would_drop_the_key() {
        let (_temp, core, cloud) = core_with_account();
        core.store
            .update(|store| {
                account_cloud(store);
                assert!(store.add(registration("chat", "agent-1", KEY), Secret::new("secret")));
            })
            .unwrap();
        *cloud.response.lock().unwrap() = Some(json!({
            "synced": 1,
            "identities": [],
            "capabilities": {"claude_session_attestation": 1}
        }));
        *cloud.failure.lock().unwrap() = Some(CloudError::Unreachable);
        crate::account::cloud_binding::note_ready_for_test(&core);

        core.sync_desktop_identities().await;

        assert_eq!(cloud.calls.lock().unwrap().len(), 1, "only the read");
        assert!(cloud.writes().is_empty(), "no sync without the key");
        assert_eq!(
            crate::account::cloud_binding::report(&core),
            Some("sync_failed")
        );

        // Once the read succeeds, the sync goes with the key.
        *cloud.failure.lock().unwrap() = None;
        core.state
            .capability_read_failed
            .lock()
            .unwrap()
            .as_mut()
            .unwrap()
            .retry_at = Instant::now();
        core.sync_desktop_identities().await;

        let key = core.account.as_ref().unwrap();
        let key = key.attestation_key.get(&core.config.app_data_dir).unwrap();
        let calls = cloud.calls.lock().unwrap();
        assert_eq!(calls.len(), 3);
        assert_eq!(calls[1].0, "GET");
        assert_eq!(calls[2].0, "PUT");
        assert_eq!(
            calls[2].2.as_ref().unwrap()["attestation_key"],
            key.registration()
        );
        drop(calls);
        assert_eq!(crate::account::cloud_binding::report(&core), Some("ready"));
    }

    /// The links refresh reads while the capability is unknown; a read that
    /// succeeds there lets the next sync go at once, with the key.
    #[tokio::test]
    async fn a_refreshed_capability_releases_a_held_back_sync() {
        let (_temp, core, cloud) = core_with_account();
        core.store
            .update(|store| {
                account_cloud(store);
                assert!(store.add(registration("chat", "agent-1", KEY), Secret::new("secret")));
            })
            .unwrap();
        *cloud.response.lock().unwrap() = Some(json!({
            "synced": 1,
            "identities": [],
            "capabilities": {"cursor_session_attestation": 1}
        }));
        *cloud.failure.lock().unwrap() = Some(CloudError::Unreachable);
        core.sync_desktop_identities().await;
        assert!(cloud.writes().is_empty());

        *cloud.failure.lock().unwrap() = None;
        core.refresh_mcp_links().await;
        core.sync_desktop_identities().await;

        let writes = cloud.writes();
        assert_eq!(writes.len(), 1);
        assert!(writes[0]
            .2
            .as_ref()
            .unwrap()
            .get("attestation_key")
            .is_some());
    }

    /// Without the account plugin there is no attestation key to lose, so a
    /// failed read does not hold the sync back.
    #[tokio::test]
    async fn a_failed_capability_read_does_not_hold_back_a_sync_without_a_key() {
        let (_temp, core, cloud) = core();
        core.store
            .update(|store| {
                account_cloud(store);
                assert!(store.add(registration("chat", "agent-1", KEY), Secret::new("secret")));
            })
            .unwrap();
        let weak = Arc::downgrade(&cloud);
        *cloud.on_request.lock().unwrap() = Some(Box::new(move || {
            let cloud = weak.upgrade().unwrap();
            let first = cloud.calls.lock().unwrap().len() == 1;
            *cloud.failure.lock().unwrap() = first.then_some(CloudError::Unreachable);
        }));

        core.sync_desktop_identities().await;

        let calls = cloud.calls.lock().unwrap();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].0, "GET");
        assert_eq!(calls[1].0, "PUT");
        assert!(calls[1]
            .2
            .as_ref()
            .unwrap()
            .get("attestation_key")
            .is_none());
    }

    #[tokio::test]
    async fn a_sign_in_change_during_the_capability_read_sends_no_sync() {
        let (_temp, core, cloud) = core_with_account();
        core.store
            .update(|store| {
                account_cloud(store);
                assert!(store.add(registration("chat", "agent-1", KEY), Secret::new("secret")));
            })
            .unwrap();
        let weak = Arc::downgrade(&cloud);
        *cloud.on_request.lock().unwrap() = Some(Box::new(move || {
            let cloud = weak.upgrade().unwrap();
            if cloud.calls.lock().unwrap().last().unwrap().0 == "GET" {
                cloud
                    .identity_sync_generation
                    .fetch_add(1, Ordering::SeqCst);
            }
        }));

        core.sync_desktop_identities().await;

        let calls = cloud.calls.lock().unwrap();
        assert_eq!(calls.len(), 1, "no PUT follows the read");
        assert_eq!(calls[0].0, "GET");
    }

    #[tokio::test]
    async fn a_failed_capability_read_is_retried_soon_then_backs_off() {
        let (_temp, core, cloud) = core_with_account();
        core.store
            .update(|store| {
                account_cloud(store);
                assert!(store.add(registration("chat", "agent-1", KEY), Secret::new("secret")));
            })
            .unwrap();
        *cloud.failure.lock().unwrap() = Some(CloudError::Unreachable);
        let methods = |cloud: &FakeCloud| -> Vec<String> {
            let calls = cloud.calls.lock().unwrap();
            calls.iter().map(|(method, _, _)| method.clone()).collect()
        };
        let delay = |core: &Identities| {
            core.state
                .capability_read_failed
                .lock()
                .unwrap()
                .as_ref()
                .unwrap()
                .delay
        };
        let expire = |core: &Identities| {
            core.state
                .capability_read_failed
                .lock()
                .unwrap()
                .as_mut()
                .unwrap()
                .retry_at = Instant::now();
        };

        core.sync_desktop_identities().await;
        assert_eq!(methods(&cloud), ["GET"]);
        assert_eq!(
            delay(&core),
            Duration::from_secs(30),
            "the first retry is soon"
        );

        // Within the backoff nothing is sent, a changed set included: it
        // would go without the key.
        core.store
            .update(|store| {
                assert!(store.add(registration("other", "agent-2", KEY), Secret::new("secret")));
            })
            .unwrap();
        core.sync_desktop_identities().await;
        assert_eq!(methods(&cloud), ["GET"]);

        // Once it has passed, the next sync reads again, and each failure
        // doubles the wait up to the refusal retry interval.
        for expected in [60, 120, 240, 300, 300] {
            expire(&core);
            core.sync_desktop_identities().await;
            assert_eq!(methods(&cloud).last().unwrap(), "GET");
            assert_eq!(delay(&core), Duration::from_secs(expected));
        }
        assert!(cloud.writes().is_empty());

        // A new sign-in reads at once, backoff or not, and starts the wait
        // over.
        cloud
            .identity_sync_generation
            .fetch_add(1, Ordering::SeqCst);
        let before = cloud.calls.lock().unwrap().len();
        core.sync_desktop_identities().await;
        assert_eq!(methods(&cloud)[before..], ["GET"]);
        assert_eq!(delay(&core), Duration::from_secs(30));
    }

    /// A core with the account plugin and one agent whose capability reads
    /// fail with `error` while `reads_fail` is set; every other request
    /// succeeds and advertises the attestation capability.
    fn core_with_failing_reads(
        error: CloudError,
    ) -> (
        tempfile::TempDir,
        Identities,
        Arc<FakeCloud>,
        Arc<AtomicBool>,
    ) {
        let (temp, core, cloud) = core_with_account();
        core.store
            .update(|store| {
                account_cloud(store);
                assert!(store.add(registration("chat", "agent-1", KEY), Secret::new("secret")));
            })
            .unwrap();
        *cloud.response.lock().unwrap() = Some(json!({
            "synced": 1,
            "identities": [],
            "capabilities": {"claude_session_attestation": 1}
        }));
        let reads_fail = Arc::new(AtomicBool::new(true));
        let weak = Arc::downgrade(&cloud);
        let failing = reads_fail.clone();
        *cloud.on_request.lock().unwrap() = Some(Box::new(move || {
            let cloud = weak.upgrade().unwrap();
            let get = cloud.calls.lock().unwrap().last().unwrap().0 == "GET";
            *cloud.failure.lock().unwrap() =
                (get && failing.load(Ordering::SeqCst)).then(|| error.clone());
        }));
        (temp, core, cloud, reads_fail)
    }

    /// Lets the next sync read the capability again, or, with `hold`, also
    /// ends the hold of the failed reads so far.
    fn expire_capability_retry(core: &Identities, hold: bool) {
        let mut failed = core.state.capability_read_failed.lock().unwrap();
        let read = failed.as_mut().unwrap();
        read.retry_at = Instant::now();
        if hold {
            read.hold_ends = Instant::now();
        }
    }

    /// The activity lines published since `events` subscribed, as level and
    /// message.
    fn activity_lines(
        events: &mut tokio::sync::broadcast::Receiver<agent_relay_node::relay::protocol::Event>,
    ) -> Vec<(String, String)> {
        std::iter::from_fn(|| events.try_recv().ok())
            .filter(|event| event.topic == agent_relay_node::relay::protocol::Topic::Activity)
            .map(|event| {
                let text = |field: &str| event.data[field].as_str().unwrap_or_default().to_string();
                (text("level"), text("message"))
            })
            .collect()
    }

    /// Only a read that may answer soon holds the sync back. Any other
    /// failure would come again: the sync goes without the key, as it did
    /// before the hold, and reports its own outcome.
    #[tokio::test]
    async fn only_a_transient_capability_read_failure_holds_the_sync_back() {
        let status = |status| CloudError::Status {
            status,
            message: None,
            code: None,
        };
        for error in [CloudError::Unreachable, status(503)] {
            let (_temp, core, cloud, _) = core_with_failing_reads(error.clone());
            core.sync_desktop_identities().await;
            assert!(cloud.writes().is_empty(), "{error:?} holds the sync back");
        }
        for error in [status(403), status(401)] {
            let (_temp, core, cloud, _) = core_with_failing_reads(error.clone());
            crate::account::cloud_binding::note_ready_for_test(&core);
            core.sync_desktop_identities().await;
            let writes = cloud.writes();
            assert_eq!(writes.len(), 1, "{error:?} does not hold the sync back");
            assert_eq!(writes[0].0, "PUT");
            assert!(writes[0]
                .2
                .as_ref()
                .unwrap()
                .get("attestation_key")
                .is_none());
            assert_eq!(crate::account::cloud_binding::report(&core), Some("ready"));
        }
    }

    /// Failed reads hold syncs back for at most `HOLD_LIMIT` from the first
    /// of them; then the sync goes without the key, the read is still
    /// retried, and once it succeeds the next sync carries the key.
    #[tokio::test]
    async fn a_held_sync_goes_without_the_key_once_the_hold_limit_has_passed() {
        let (_temp, core, cloud, reads_fail) = core_with_failing_reads(CloudError::Unreachable);
        core.sync_desktop_identities().await;
        expire_capability_retry(&core, false);
        core.sync_desktop_identities().await;
        assert_eq!(cloud.calls.lock().unwrap().len(), 2, "two failed reads");
        assert!(cloud.writes().is_empty(), "held within the limit");

        expire_capability_retry(&core, true);
        core.sync_desktop_identities().await;
        let writes = cloud.writes();
        assert_eq!(writes.len(), 1, "the limit has passed");
        assert!(writes[0]
            .2
            .as_ref()
            .unwrap()
            .get("attestation_key")
            .is_none());

        // The read is still retried at its backoff, and still not holding.
        expire_capability_retry(&core, false);
        core.sync_desktop_identities().await;
        let methods: Vec<String> = (cloud.calls.lock().unwrap().iter())
            .map(|(method, _, _)| method.clone())
            .collect();
        assert_eq!(methods, ["GET", "GET", "GET", "PUT", "GET"]);

        reads_fail.store(false, Ordering::SeqCst);
        expire_capability_retry(&core, false);
        core.sync_desktop_identities().await;
        let key = core.account.as_ref().unwrap();
        let key = key.attestation_key.get(&core.config.app_data_dir).unwrap();
        let writes = cloud.writes();
        assert_eq!(writes.len(), 2, "the key changes the body");
        assert_eq!(
            writes[1].2.as_ref().unwrap()["attestation_key"],
            key.registration()
        );
    }

    #[tokio::test]
    async fn the_first_held_capability_read_failure_is_reported_once() {
        let (_temp, core, cloud, _) = core_with_failing_reads(CloudError::Unreachable);
        let mut events = core.hub.subscribe();

        core.sync_desktop_identities().await;
        assert_eq!(
            activity_lines(&mut events),
            [(
                "warning".to_string(),
                format!("Desktop identity sync failed: {}", CloudError::Unreachable)
            )]
        );

        expire_capability_retry(&core, false);
        core.sync_desktop_identities().await;
        assert_eq!(cloud.calls.lock().unwrap().len(), 2, "the read was retried");
        assert!(
            activity_lines(&mut events).is_empty(),
            "a retry is not reported"
        );
    }

    /// The report is for the first failure that holds syncs back, which
    /// need not be the account generation's first failed read.
    #[tokio::test]
    async fn a_held_failure_after_one_that_did_not_hold_is_still_reported() {
        let (_temp, core, cloud, _) = core_with_failing_reads(CloudError::Unreachable);
        let error = Arc::new(Mutex::new(CloudError::Status {
            status: 403,
            message: None,
            code: None,
        }));
        let weak = Arc::downgrade(&cloud);
        let next = error.clone();
        *cloud.on_request.lock().unwrap() = Some(Box::new(move || {
            let cloud = weak.upgrade().unwrap();
            let get = cloud.calls.lock().unwrap().last().unwrap().0 == "GET";
            *cloud.failure.lock().unwrap() = get.then(|| next.lock().unwrap().clone());
        }));
        let mut events = core.hub.subscribe();

        core.sync_desktop_identities().await;
        assert_eq!(cloud.writes().len(), 1, "a 403 does not hold the sync back");
        assert!(activity_lines(&mut events).is_empty(), "nothing was held");

        *error.lock().unwrap() = CloudError::Unreachable;
        expire_capability_retry(&core, false);
        core.sync_desktop_identities().await;
        assert_eq!(cloud.writes().len(), 1, "the failed read now holds");
        assert_eq!(
            activity_lines(&mut events),
            [(
                "warning".to_string(),
                format!("Desktop identity sync failed: {}", CloudError::Unreachable)
            )]
        );
    }

    /// A read that failed after the sign-in changed says nothing about the
    /// current sign-in: it marks no failed sync and reports nothing.
    #[tokio::test]
    async fn a_sign_in_change_during_a_failed_capability_read_marks_no_failed_sync() {
        for change_account in [false, true] {
            let (_temp, core, cloud, _) = core_with_failing_reads(CloudError::Unreachable);
            crate::account::cloud_binding::note_ready_for_test(&core);
            let weak = Arc::downgrade(&cloud);
            *cloud.on_request.lock().unwrap() = Some(Box::new(move || {
                let cloud = weak.upgrade().unwrap();
                if change_account {
                    *cloud.site.lock().unwrap() = Some("https://other.example".into());
                } else {
                    cloud
                        .identity_sync_generation
                        .fetch_add(1, Ordering::SeqCst);
                }
                *cloud.failure.lock().unwrap() = Some(CloudError::Unreachable);
            }));
            let mut events = core.hub.subscribe();

            core.sync_desktop_identities().await;

            assert_eq!(cloud.calls.lock().unwrap().len(), 1, "only the read");
            assert_eq!(crate::account::cloud_binding::report(&core), Some("ready"));
            assert!(activity_lines(&mut events).is_empty());
        }
    }

    /// The backoff belongs to one account generation: another account's
    /// failure starts it over, with the hold counted from its own first
    /// failure.
    #[tokio::test]
    async fn a_failed_read_for_another_account_starts_the_backoff_over() {
        let (_temp, core, cloud, _) = core_with_failing_reads(CloudError::Unreachable);
        core.sync_desktop_identities().await;
        expire_capability_retry(&core, false);
        core.sync_desktop_identities().await;
        let (delay, hold_ends) = {
            let failed = core.state.capability_read_failed.lock().unwrap();
            let read = failed.as_ref().unwrap();
            (read.delay, read.hold_ends)
        };
        assert_eq!(delay, Duration::from_secs(60));

        // Same generation, another account.
        *cloud.site.lock().unwrap() = Some("https://other.example".into());
        core.sync_desktop_identities().await;

        assert_eq!(cloud.calls.lock().unwrap().len(), 3, "read at once");
        let failed = core.state.capability_read_failed.lock().unwrap();
        let read = failed.as_ref().unwrap();
        assert_eq!(read.delay, Duration::from_secs(30));
        assert!(read.hold_ends > hold_ends, "a fresh first failure");
        assert!(cloud.writes().is_empty());
    }

    #[tokio::test]
    async fn capability_discovery_continues_when_all_agents_are_missing() {
        let (_temp, core, cloud) = core();
        core.store
            .update(|store| {
                account_cloud(store);
                let mut gone = registration("gone", "agent-1", KEY);
                gone.missing_since = Some("2026-10-01T12:00:00Z".into());
                assert!(store.add(gone, Secret::new("secret")));
            })
            .unwrap();
        core.refresh_mcp_links().await;
        assert_eq!(cloud.calls.lock().unwrap().len(), 1);
        // Known now, and still no agent to link: later passes read nothing.
        core.refresh_mcp_links().await;
        core.refresh_mcp_links().await;
        assert_eq!(cloud.calls.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn capability_discovery_discards_a_response_after_sign_in_changes() {
        let (_temp, core, cloud) = core();
        core.store.update(account_cloud).unwrap();
        *cloud.response.lock().unwrap() = Some(json!({
            "identities": [],
            "capabilities": {"claude_session_attestation": 1}
        }));
        let weak = Arc::downgrade(&cloud);
        *cloud.on_request.lock().unwrap() = Some(Box::new(move || {
            weak.upgrade()
                .unwrap()
                .identity_sync_generation
                .fetch_add(1, Ordering::SeqCst);
        }));

        core.refresh_mcp_links().await;

        assert!(!core.claude_attestation_verified());
        let account = cloud.account().unwrap();
        assert!(!core.state.claude_attestation_supported(&account, 0));
    }

    #[tokio::test]
    async fn a_cached_link_stops_counting_once_the_account_is_cleared() {
        let (_temp, core, cloud) = core();
        core.store
            .update(|store| {
                account_cloud(store);
                assert!(store.add(
                    registered_at("2026-10-15T15:00:00Z", "linked", "agent-1"),
                    Secret::new("secret"),
                ));
            })
            .unwrap();
        *cloud.response.lock().unwrap() = Some(json!({"identities": [
            {"agent_id": "agent-1", "linked_mcp": "agent-relay-sessions", "linked_at": "2026-10-15T15:05:00Z"},
        ]}));
        core.refresh_mcp_links().await;
        assert_eq!(access(&core, "linked"), McpAccess::Declared);

        // A response for another account (in flight across a switch) is dropped.
        core.apply_mcp_links(
            "another-account-workspace",
            &BTreeSet::new(),
            &json!({"identities": [{"agent_id": "agent-1", "linked_mcp": null, "linked_at": null}]}),
        );
        assert_eq!(access(&core, "linked"), McpAccess::Declared);

        // Sign-out queues Cloud's clear of every identity: the link stops
        // counting at once, and no late response can restore it.
        core.store
            .update(|store| {
                store.cloud_session = Some(CloudSession {
                    access_token: Secret::new("access"),
                    access_token_expires_at: None,
                    refresh_token: None,
                    refresh_token_expires_at: None,
                    site_url: "http://127.0.0.1:1".into(),
                });
                assert!(store.queue_desktop_identity_clear(false));
            })
            .unwrap();
        assert_eq!(access(&core, "linked"), McpAccess::Unknown);
        core.refresh_mcp_links().await;
        assert_eq!(core.mcp_linked_at("agent-1"), None);

        // The clear completes (the current sign-in finishes it); the cached
        // link was dropped with it, so it does not come back.
        *cloud.response.lock().unwrap() = Some(json!({"synced": 0}));
        core.sync_desktop_identities().await;
        assert!(core
            .store
            .read(|store| store.desktop_identity_clears_pending.is_none()));
        assert_eq!(access(&core, "linked"), McpAccess::Unknown);
    }

    #[tokio::test]
    async fn an_old_clear_still_failing_does_not_hide_links_reported_since() {
        let (_temp, core, cloud) = core();
        core.store
            .update(|store| {
                account_cloud(store);
                assert!(store.add(
                    registered_at("2026-10-15T15:00:00Z", "linked", "agent-1"),
                    Secret::new("secret"),
                ));
                // An earlier account's clear whose credential keeps failing.
                let source = store.desktop_sync_source_id.clone().unwrap();
                store.desktop_identity_clears_pending = Some(vec![DesktopIdentityClear::new(
                    "00000000-0000-4000-8000-000000000099".into(),
                    source,
                    CloudSession {
                        access_token: Secret::new("old-access"),
                        access_token_expires_at: Some("2099-01-01T00:00:00Z".into()),
                        refresh_token: None,
                        refresh_token_expires_at: None,
                        site_url: "http://127.0.0.1:1".into(),
                    },
                    false,
                )]);
            })
            .unwrap();
        *cloud.response.lock().unwrap() = Some(json!({"identities": [
            {"agent_id": "agent-1", "linked_mcp": "agent-relay-sessions", "linked_at": "2026-10-15T15:05:00Z"},
        ]}));

        core.refresh_mcp_links().await;
        assert_eq!(access(&core, "linked"), McpAccess::Declared);
        core.sync_desktop_identities().await;
        assert_eq!(
            core.store
                .read(|store| store.desktop_identity_clears_pending.as_ref().map(Vec::len)),
            Some(1),
            "the old clear is still queued"
        );
        assert_eq!(access(&core, "linked"), McpAccess::Declared);
    }

    #[tokio::test]
    async fn a_link_read_holds_off_clears_until_it_lands() {
        let (_temp, core, cloud) = core();
        core.store
            .update(|store| {
                account_cloud(store);
                assert!(store.add(
                    registered_at("2026-10-15T15:00:00Z", "linked", "agent-1"),
                    Secret::new("secret"),
                ));
            })
            .unwrap();
        *cloud.response.lock().unwrap() = Some(json!({"identities": [
            {"agent_id": "agent-1", "linked_mcp": "agent-relay-sessions", "linked_at": "2026-10-15T15:05:00Z"},
        ]}));
        let held = Arc::new(AtomicBool::new(false));
        let (seen, state) = (held.clone(), core.state.clone());
        *cloud.on_request.lock().unwrap() = Some(Box::new(move || {
            // A clear cannot complete now: completing one needs this lock.
            seen.store(state.lock.try_lock().is_err(), Ordering::SeqCst);
        }));

        core.refresh_mcp_links().await;

        assert!(held.load(Ordering::SeqCst), "the read ran without the lock");
        assert_eq!(access(&core, "linked"), McpAccess::Declared);
    }
}
