//! Scoped display metadata across collector/Core processes. Never native authority.
//! The weak registry bridges PluginBuilder's fn-pointer construction order; it
//! owns no runtime or payload. Account and Catalogs own the actual cache.
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};
static NEXT: AtomicU64 = AtomicU64::new(1);
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Instant, SystemTime, UNIX_EPOCH};
const TTL_MS: i64 = 300_000;
const MAX_BYTES: u64 = 65_536;
const POLL: &str = "claude-chat-display-poll.json";
const PREFIX: &str = "claude-chat-display-";
const REQUEST_SUFFIX: &str = ".request.json";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Scope {
    pub consumer: String,
    pub site: String,
    pub person: String,
    pub workspace: String,
    pub directory: PathBuf,
    pub epoch: u64,
    pub incarnation: String,
}
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Snapshot {
    pub scope: Scope,
    pub poll: String,
    pub collector: String,
    pub credential_generation: String,
    pub organization: String,
    pub validated_ms: i64,
    pub sessions: BTreeSet<String>,
}
#[derive(Default)]
struct State {
    scope: Option<Scope>,
    accepted: Option<(Snapshot, Instant)>,
}
#[derive(Default)]
pub(crate) struct Cache {
    enabled: bool,
    consumer: String,
    state: Mutex<State>,
    busy: std::sync::atomic::AtomicBool,
    core: Mutex<Option<Weak<agent_relay_node::relay::daemon::Core>>>,
}
type Key = (PathBuf, PathBuf, PathBuf);
static CACHES: OnceLock<Mutex<HashMap<Key, Weak<Cache>>>> = OnceLock::new();
pub(crate) fn for_config(config: &agent_relay_node::relay::daemon::Config) -> Arc<Cache> {
    let key = (
        config.paths.socket.clone(),
        config.app_data_dir.clone(),
        config.home.clone(),
    );
    let mut caches = CACHES
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    caches.retain(|_, cache| cache.strong_count() > 0);
    if let Some(cache) = caches.get(&key).and_then(Weak::upgrade) {
        return cache;
    }
    let cache = Arc::new(Cache {
        consumer: hash(&serde_json::to_vec(&key).unwrap_or_default()),
        enabled: crate::account::client_profile(config).is_none(),
        ..Cache::default()
    });
    caches.insert(key, Arc::downgrade(&cache));
    cache
}
pub(crate) fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn read<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() as u64 <= MAX_BYTES)
        .then(|| serde_json::from_slice(&bytes).ok())
        .flatten()
}
fn runtime(directory: &Path) -> Option<String> {
    // Bounded runtime record, compared before/after publication and readback.
    let value: serde_json::Value = read(&directory.join("runtime.json"))?;
    Some(hash(&serde_json::to_vec(&value).ok()?))
}
fn generation(home: &Path) -> Option<String> {
    use crate::history::probe::remote_sources::claude_cloud;
    let keychain = claude_cloud::system_keychain();
    let mut bytes = match claude_cloud::choose(home, keychain.source(), now()) {
        claude_cloud::Login::File => {
            use std::io::Read;
            let mut bytes = Vec::new();
            std::fs::File::open(claude_cloud::credentials_path(home))
                .ok()?
                .take(MAX_BYTES + 1)
                .read_to_end(&mut bytes)
                .ok()?;
            bytes
        }
        claude_cloud::Login::Keychain => keychain.read(claude_cloud::Ask::Pass).ok()?,
        _ => return None,
    };
    let result = (bytes.len() as u64 <= MAX_BYTES).then(|| hash(&bytes));
    bytes.fill(0);
    result
}
fn expected_directory(home: &Path, scope: &Scope) -> Option<PathBuf> {
    let site = crate::history::cloud::site_origin(&scope.site).ok()?;
    let key = hash(&serde_json::to_vec(&(site, &scope.person, &scope.workspace)).ok()?);
    Some(home.join(".agentworkforce/probe").join(key))
}

fn roots(home: &Path) -> String {
    hash(
        &serde_json::to_vec(&crate::claude_desktop::conversation_cache_dirs(home))
            .unwrap_or_default(),
    )
}
fn context(home: &Path) -> Option<String> {
    Some(hash(
        format!("{}:{}", generation(home)?, roots(home)).as_bytes(),
    ))
}
impl Cache {
    pub(crate) fn attach(&self, core: &Arc<agent_relay_node::relay::daemon::Core>) {
        self.clear();
        *self.core.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::downgrade(core));
    }
    pub(crate) fn clear(&self) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.scope = None;
        state.accepted = None;
    }
    pub(crate) fn scoped(&self, mut wanted: Scope) -> Scope {
        wanted.consumer = self.consumer.clone();
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(old) = &state.scope {
            wanted.incarnation = old.incarnation.clone();
            if old == &wanted {
                return wanted;
            }
        }
        wanted.incarnation = format!(
            "{}-{}-{}",
            std::process::id(),
            now(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        state.scope = Some(wanted.clone());
        state.accepted = None;
        wanted
    }
    fn accept(
        &self,
        scope: &Scope,
        candidate: Option<Snapshot>,
        collector: Option<&str>,
        credential: Option<&str>,
        at: i64,
    ) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.scope.as_ref() != Some(scope) {
            return;
        }
        let candidate = candidate
            .filter(|value| {
                value.scope == *scope
                    && collector == Some(value.collector.as_str())
                    && credential == Some(value.credential_generation.as_str())
                    && !value.organization.is_empty()
                    && value.sessions.len() <= 100
                    && value
                        .sessions
                        .iter()
                        .all(|id| agent_relay_node::relay::store::is_claude_session_id(id))
                    && value.validated_ms <= at
                    && at.saturating_sub(value.validated_ms) < TTL_MS
            })
            .map(|value| {
                let until = Instant::now()
                    + std::time::Duration::from_millis(
                        (TTL_MS - at.saturating_sub(value.validated_ms)) as u64,
                    );
                let until = state
                    .accepted
                    .as_ref()
                    .filter(|(old, _)| old == &value)
                    .map(|(_, old)| (*old).min(until))
                    .unwrap_or(until);
                (value, until)
            });
        state.accepted = candidate;
    }
    pub(crate) fn view(&self) -> Option<(PathBuf, BTreeSet<String>)> {
        if !self.enabled {
            return None;
        }
        let state = self.state.lock().ok()?;
        let (value, accepted) = state.accepted.as_ref()?;
        let core = self.core.lock().ok()?.as_ref()?.upgrade()?;
        let account = core.plugins.cloud.account()?;
        if account.site_url != value.scope.site
            || account.workspace_id != value.scope.workspace
            || account.user_id.as_deref() != Some(value.scope.person.as_str())
            || core.plugins.cloud.identity_sync_generation() != value.scope.epoch
            || !core.plugins.cloud.may_sync_identities()
        {
            return None;
        }
        if state.scope.as_ref() != Some(&value.scope)
            || now().saturating_sub(value.validated_ms) >= TTL_MS
            || Instant::now() >= *accepted
        {
            return None;
        }
        Some((value.scope.directory.clone(), value.sessions.clone()))
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    scope: Scope,
    expires_ms: i64,
}
fn read_request(path: &Path) -> Option<Request> {
    let request: Request = read(path)?;
    (request.expires_ms > now() && request.expires_ms <= now() + 90_000).then_some(request)
}
fn request_scope(path: &Path) -> Option<Scope> {
    read_request(path).map(|request| request.scope)
}
fn write_request(scope: &Scope) -> anyhow::Result<()> {
    super::probe::save_json(
        &request_path(scope),
        &Request {
            scope: scope.clone(),
            expires_ms: now() + 90_000,
        },
    )
}
fn request_path(scope: &Scope) -> PathBuf {
    scope
        .directory
        .join(format!("{PREFIX}{}{REQUEST_SUFFIX}", scope.consumer))
}
fn result_path(scope: &Scope) -> PathBuf {
    scope
        .directory
        .join(format!("{PREFIX}{}.result.json", scope.consumer))
}

/// Ticket binds one network pass to its bounded consumers in this install only.
/// Poll generation prevents a slow older poll overwriting a newer result.
pub(crate) struct Ticket {
    scopes: Vec<Scope>,
    directory: PathBuf,
    collector: String,
    credential: String,
    poll: String,
    validated_ms: i64,
}
impl Ticket {
    pub(crate) fn validated(&mut self, at: i64) {
        self.validated_ms = at;
    }
}
fn publication_lock(directory: &Path) -> Option<std::fs::File> {
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .open(directory.join("claude-chat-display-publication.lock"))
        .ok()?;
    fs2::FileExt::try_lock_exclusive(&file).ok()?;
    Some(file)
}
pub(crate) fn begin(directory: &Path, home: &Path) -> Option<Ticket> {
    let config = super::delivery_status::read_config(directory).ok()?;
    let mut paths: Vec<_> = std::fs::read_dir(directory)
        .ok()?
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .file_name()
                .to_str()
                .is_some_and(|name| name.starts_with(PREFIX) && name.ends_with(REQUEST_SUFFIX))
        })
        .map(|entry| entry.path())
        .take(1025)
        .collect();
    if paths.len() > 1024 {
        return None;
    }
    paths.sort();
    let scopes = paths
        .into_iter()
        .filter_map(|path| {
            let scope = request_scope(&path)?;
            (request_path(&scope) == path).then_some(scope)
        })
        .filter(|scope| {
            !scope.incarnation.is_empty()
                && scope.incarnation.len() <= 256
                && scope.consumer.len() == 64
                && scope.consumer.bytes().all(|b| b.is_ascii_hexdigit())
                && request_path(scope).parent() == Some(directory)
                && expected_directory(home, scope).as_deref() == Some(directory)
                && scope.directory == directory
                && config.site_url == scope.site
                && config.account_id == scope.person
                && config.workspace_id == scope.workspace
        })
        .take(33)
        .collect::<Vec<_>>();
    if scopes.is_empty() || scopes.len() > 32 {
        return None;
    }
    let collector = runtime(directory)?;
    let credential = context(home)?;
    let poll = format!(
        "{}-{}-{}",
        std::process::id(),
        now(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    );
    let _publication = publication_lock(directory)?;
    super::probe::save_json(&directory.join(POLL), &poll).ok()?;
    Some(Ticket {
        scopes,
        directory: directory.into(),
        collector,
        credential,
        poll,
        validated_ms: now(),
    })
}
pub(crate) fn finish(
    ticket: Option<Ticket>,
    home: &Path,
    chats: Option<&[history_provider_sources::remote::ValidatedClaudeChat]>,
) -> anyhow::Result<()> {
    let Some(ticket) = ticket else { return Ok(()) };
    let Some(_publication) = publication_lock(&ticket.directory) else {
        return Ok(());
    };
    if read::<String>(&ticket.directory.join(POLL)).as_ref() != Some(&ticket.poll)
        || runtime(&ticket.directory).as_ref() != Some(&ticket.collector)
        || context(home).as_ref() != Some(&ticket.credential)
    {
        return Ok(());
    }
    let config = super::delivery_status::read_config(&ticket.directory)?;
    let organization = chats
        .and_then(|items| items.first())
        .map(|chat| chat.organization_id().to_owned())
        .unwrap_or_default();
    let sessions: BTreeSet<String> = chats
        .unwrap_or_default()
        .iter()
        .map(|chat| chat.session_id().to_owned())
        .collect();
    for scope in ticket.scopes {
        if request_scope(&request_path(&scope)).as_ref() != Some(&scope)
            || config.site_url != scope.site
            || config.account_id != scope.person
            || config.workspace_id != scope.workspace
        {
            continue;
        }
        let path = result_path(&scope);
        let value = Snapshot {
            scope,
            poll: ticket.poll.clone(),
            collector: ticket.collector.clone(),
            credential_generation: ticket.credential.clone(),
            organization: organization.clone(),
            validated_ms: ticket.validated_ms,
            sessions: sessions.clone(),
        };
        super::probe::save_json(&path, &value)?;
    }
    Ok(())
}

mod receiver;
#[cfg(test)]
mod tests;

/// Failure publication never needs a provider credential. It only invalidates
/// this install's bounded existing display receipts, and grants no authority.
pub(crate) fn invalidate(directory: &Path) {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    for entry in entries
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .file_name()
                .to_str()
                .is_some_and(|name| name.starts_with(PREFIX) && name.ends_with(".result.json"))
        })
        .take(32)
    {
        if let Some(mut snapshot) = read::<Snapshot>(&entry.path()) {
            if snapshot.scope.directory != directory || result_path(&snapshot.scope) != entry.path()
            {
                continue;
            }
            snapshot.organization.clear();
            snapshot.sessions.clear();
            let _ = super::probe::save_json(&entry.path(), &snapshot);
        }
    }
}

/// Earlier display refresh uses the same inventory worker and does not alter
/// another connector's 300s marker. Failed polls retain the existing backoff.
pub(crate) fn refresh_due(directory: &Path, at: i64) -> bool {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return false;
    };
    entries
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .file_name()
                .to_str()
                .is_some_and(|name| name.starts_with(PREFIX) && name.ends_with(REQUEST_SUFFIX))
        })
        .take(1024)
        .any(|entry| {
            let Some(scope) = request_scope(&entry.path()) else {
                return false;
            };
            if scope.directory != directory || request_path(&scope) != entry.path() {
                return false;
            }
            let previous = read::<Snapshot>(&result_path(&scope));
            projection_due(previous.as_ref(), &scope, at)
        })
}
fn projection_due(previous: Option<&Snapshot>, scope: &Scope, at: i64) -> bool {
    previous.is_none_or(|value| {
        value.scope != *scope
            || at.saturating_sub(value.validated_ms)
                >= if value.organization.is_empty() {
                    TTL_MS
                } else {
                    240_000
                }
    })
}
