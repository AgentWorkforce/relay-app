//! The signed-in Desktop's pairing with one local T3 Code environment.

mod oauth;
#[cfg(test)]
mod tests;

use crate::account::Account;
use crate::contract::{method, t3::*};
use crate::relay_node_token::{Keychain, OsKeychain};
use agent_relay_node::relay::contract::{answer, NoParams};
use agent_relay_node::relay::daemon::Core;
use agent_relay_node::relay::harness::t3::{self, T3CodeAccess, T3Credential};
use agent_relay_node::relay::protocol::{ErrorKind, RpcError};
use agent_relay_node::relay::state::Listing;
use agent_relay_node::relay::store::random_uuid;
use agent_relay_node::relay::workspace::Secret;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};
use std::time::{SystemTime, UNIX_EPOCH};

const SERVICE: &str = "Agent Relay T3 Code";
const REVOKE_WARNING: &str =
    "The pairing was removed from this computer. T3 Code did not confirm revocation.";

#[derive(Default)]
struct Access(Mutex<Weak<Pairing>>);

impl T3CodeAccess for Access {
    fn credential(&self) -> Option<T3Credential> {
        let pairing = self.0.lock().unwrap().upgrade()?;
        let profile = pairing.profile()?;
        let credential = pairing.current(&profile).ok()??.credential(now())?;
        (pairing.profile().as_ref() == Some(&profile)).then_some(credential)
    }
}

static ACCESS: std::sync::LazyLock<Arc<Access>> =
    std::sync::LazyLock::new(|| Arc::new(Access::default()));

/// Call before the node builds its harness contexts. The daemon attaches
/// its Desktop account afterward, before it begins serving.
pub fn install() {
    t3::install(ACCESS.clone());
}

pub(crate) fn attach(account: &Arc<Account>, app_data: &Path) -> Arc<Pairing> {
    let pairing = Arc::new(Pairing {
        account: Arc::downgrade(account),
        app_data: app_data.to_path_buf(),
        keychain: Arc::new(OsKeychain::new(SERVICE)),
        cached: Mutex::default(),
        pending: Mutex::default(),
        changes: Arc::new(tokio::sync::Mutex::new(())),
    });
    *ACCESS.0.lock().unwrap() = Arc::downgrade(&pairing);
    pairing
}

pub(crate) struct Pairing {
    account: Weak<Account>,
    app_data: PathBuf,
    keychain: Arc<dyn Keychain>,
    cached: Mutex<Option<(String, Option<Saved>)>>,
    pending: Mutex<Option<Pending>>,
    // Serialize administrative RPCs. The harness can continue using the
    // current credential while a replacement authorization is in progress.
    changes: Arc<tokio::sync::Mutex<()>>,
}

#[derive(PartialEq, Eq)]
struct Profile {
    key: String,
    epoch: u64,
}

impl Profile {
    fn new(app_data: &Path, site: &str, workspace: &str, person: &str, epoch: u64) -> Self {
        let mut digest = Sha256::new();
        for part in [
            app_data.as_os_str().as_encoded_bytes(),
            site.as_bytes(),
            workspace.as_bytes(),
            person.as_bytes(),
        ] {
            digest.update((part.len() as u64).to_be_bytes());
            digest.update(part);
        }
        Self {
            key: format!("{:x}", digest.finalize()),
            epoch,
        }
    }
}

struct Pending {
    profile: Profile,
    authorization: oauth::Authorization,
}

// The entire record is overwritten atomically in the OS credential store.
// A profile has one pairing, and Full access follows that specific server
// and environment. No field of this record is exposed to the bridge.
#[derive(Clone, Deserialize, Serialize)]
struct Saved {
    mcp_url: String,
    environment_id: String,
    client_id: String,
    token: Secret,
    expires_at: u64,
    sign_in: String,
    enabled: bool,
    full_access: bool,
}

impl Saved {
    fn authorize(resource: String, authorized: oauth::Authorized, previous: Option<&Self>) -> Self {
        let full_access = previous.is_some_and(|old| {
            old.enabled
                && old.full_access
                && old.environment_id == authorized.environment_id
                && old.mcp_url == resource
        });
        Self {
            mcp_url: resource,
            environment_id: authorized.environment_id,
            client_id: authorized.client_id,
            token: Secret::new(authorized.token),
            expires_at: authorized.expires_at,
            sign_in: random_uuid(),
            enabled: true,
            full_access,
        }
    }

    fn credential(&self, now: u64) -> Option<T3Credential> {
        (self.enabled && self.expires_at > now).then(|| T3Credential {
            mcp_url: self.mcp_url.clone(),
            token: self.token.clone(),
            sign_in: self.sign_in.clone(),
            full_access: self.full_access,
        })
    }

    fn revoke(&self) -> Result<(), String> {
        oauth::revoke(&self.mcp_url, &self.client_id, self.token.expose())
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn off() -> T3PairingStatus {
    T3PairingStatus {
        state: "off".into(),
        server_url: None,
        full_access: false,
        pending: false,
        warning: None,
    }
}

fn refused(error: String) -> RpcError {
    RpcError::new(ErrorKind::Refused, error)
}

fn keychain_error() -> RpcError {
    RpcError::new(
        ErrorKind::StoreFailed,
        "The T3 Code pairing could not be accessed in this computer's credential store.",
    )
}

impl Pairing {
    fn profile(&self) -> Option<Profile> {
        let (target, epoch) = self.account.upgrade()?.t3_profile()?;
        Some(Profile::new(
            &self.app_data,
            &target.site_url,
            target.workspace_id.as_deref().filter(|id| !id.is_empty())?,
            target.account_id.as_deref().filter(|id| !id.is_empty())?,
            epoch,
        ))
    }

    fn require_profile(&self) -> Result<Profile, RpcError> {
        self.profile().ok_or_else(|| {
            RpcError::new(
                ErrorKind::NotSignedIn,
                "Sign in to Agent Relay to connect T3 Code.",
            )
        })
    }

    fn current(&self, profile: &Profile) -> Result<Option<Saved>, RpcError> {
        let mut cached = self.cached.lock().unwrap();
        if let Some((key, saved)) = cached.as_ref() {
            if key == &profile.key {
                return Ok(saved.clone());
            }
        }
        let saved = self
            .keychain
            .read(&profile.key)
            .map_err(|_| keychain_error())?;
        let saved = saved
            .map(|entry| serde_json::from_str::<Saved>(entry.expose()))
            .transpose()
            .map_err(|_| keychain_error())?;
        *cached = Some((profile.key.clone(), saved.clone()));
        Ok(saved)
    }

    fn save(&self, profile: &Profile, saved: Option<Saved>) -> Result<(), RpcError> {
        let mut cached = self.cached.lock().unwrap();
        if let Some(record) = saved.as_ref() {
            let encoded = serde_json::to_string(record).map_err(|_| keychain_error())?;
            self.keychain.write(&profile.key, &Secret::new(encoded))
        } else {
            self.keychain.delete(&profile.key)
        }
        .map_err(|_| keychain_error())?;
        *cached = Some((profile.key.clone(), saved));
        Ok(())
    }

    fn status(&self) -> Result<T3PairingStatus, RpcError> {
        let Some(profile) = self.profile() else {
            return Ok(off());
        };
        let mut status = off();
        status.pending = self
            .pending
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|pending| pending.profile == profile);
        if let Some(saved) = self.current(&profile)? {
            status.state = if !saved.enabled {
                "off"
            } else if saved.expires_at <= now() {
                "reconnect"
            } else {
                "connected"
            }
            .into();
            status.full_access = status.state == "connected" && saved.full_access;
            status.server_url = saved.mcp_url.strip_suffix("/mcp").map(str::to_owned);
        }
        Ok(status)
    }

    fn begin(&self, request: T3ConnectParams) -> Result<T3ConnectResult, RpcError> {
        let profile = self.require_profile()?;
        // Don't start a browser approval until this profile can read its
        // existing pairing. Writing the replacement can still fail.
        self.current(&profile)?;
        self.pending.lock().unwrap().take();
        let authorization = oauth::start(&request.server_url).map_err(refused)?;
        if self.profile().as_ref() != Some(&profile) {
            return Err(RpcError::new(
                ErrorKind::Conflict,
                "The Agent Relay profile changed during pairing.",
            ));
        }
        let result = T3ConnectResult {
            authorization_url: authorization.authorization_url().to_owned(),
        };
        *self.pending.lock().unwrap() = Some(Pending {
            profile,
            authorization,
        });
        Ok(result)
    }

    fn complete(&self) -> Result<T3PairingStatus, RpcError> {
        let pending = self.pending.lock().unwrap().take();
        let Some(mut pending) = pending else {
            return self.status();
        };
        let profile = self.require_profile()?;
        if pending.profile != profile {
            return Err(RpcError::new(
                ErrorKind::Conflict,
                "The Agent Relay profile changed during pairing.",
            ));
        }
        let Some(authorized) = pending.authorization.complete().map_err(refused)? else {
            *self.pending.lock().unwrap() = Some(pending);
            return self.status();
        };
        let resource = pending.authorization.resource();
        if self.profile().as_ref() != Some(&profile) {
            let _ = oauth::revoke(resource, &authorized.client_id, &authorized.token);
            return Err(RpcError::new(
                ErrorKind::Conflict,
                "The Agent Relay profile changed during pairing.",
            ));
        }
        let previous = match self.current(&profile) {
            Ok(previous) => previous,
            Err(error) => {
                let _ = oauth::revoke(resource, &authorized.client_id, &authorized.token);
                return Err(error);
            }
        };
        let saved = Saved::authorize(resource.to_owned(), authorized, previous.as_ref());
        if let Err(error) = self.save(&profile, Some(saved.clone())) {
            let _ = saved.revoke();
            return Err(error);
        }
        let mut status = self.status()?;
        if previous
            .filter(|old| old.token != saved.token)
            .is_some_and(|old| old.revoke().is_err())
        {
            status.warning =
                Some("T3 Code did not confirm revocation of the previous sign-in.".into());
        }
        Ok(status)
    }

    fn cancel(&self) -> Result<T3PairingStatus, RpcError> {
        self.pending.lock().unwrap().take();
        self.status()
    }

    fn disconnect(&self) -> Result<T3PairingStatus, RpcError> {
        let profile = self.require_profile()?;
        self.pending.lock().unwrap().take();
        let record = self.current(&profile)?;
        self.save(&profile, None)?;
        let mut status = off();
        if record.is_some_and(|record| record.revoke().is_err()) {
            status.warning = Some(REVOKE_WARNING.into());
        }
        Ok(status)
    }

    fn full_access(&self, request: T3FullAccessParams) -> Result<T3PairingStatus, RpcError> {
        let profile = self.require_profile()?;
        let Some(mut record) = self.current(&profile)? else {
            return Err(refused(
                "Connect T3 Code before changing Full access.".into(),
            ));
        };
        if request.enabled && record.credential(now()).is_none() {
            return Err(refused(
                "Reconnect T3 Code before allowing Full access.".into(),
            ));
        }
        record.full_access = request.enabled;
        self.save(&profile, Some(record))?;
        self.status()
    }
}

async fn operation<T: Send + 'static>(
    pairing: Option<Arc<Pairing>>,
    run: impl FnOnce(&Pairing) -> Result<T, RpcError> + Send + 'static,
) -> Result<T, RpcError> {
    let pairing = pairing
        .ok_or_else(|| refused("T3 Code pairing is available in Agent Relay Desktop.".into()))?;
    let serial = pairing.changes.clone().lock_owned().await;
    tokio::task::spawn_blocking(move || {
        let _serial = serial;
        run(&pairing)
    })
    .await
    .map_err(|_| RpcError::new(ErrorKind::Internal, "T3 Code pairing was interrupted."))?
}

pub(crate) async fn call(
    pairing: Option<Arc<Pairing>>,
    core: &Arc<Core>,
    name: &str,
    raw: Value,
) -> Option<Result<Value, RpcError>> {
    Some(match name {
        method::T3Status::NAME => {
            answer::<method::T3Status, _>(raw, |_: NoParams| async {
                match pairing {
                    Some(pairing) => operation(Some(pairing), Pairing::status).await,
                    None => Ok(off()),
                }
            })
            .await
        }
        method::T3Connect::NAME => {
            answer::<method::T3Connect, _>(raw, |request| {
                operation(pairing, |pairing| pairing.begin(request))
            })
            .await
        }
        method::T3Complete::NAME => {
            answer::<method::T3Complete, _>(raw, |_| async {
                let status = operation(pairing, Pairing::complete).await?;
                if !status.pending {
                    core.hub.invalidated(Listing::Sessions);
                }
                Ok(status)
            })
            .await
        }
        method::T3Cancel::NAME => {
            answer::<method::T3Cancel, _>(raw, |_| operation(pairing, Pairing::cancel)).await
        }
        method::T3Disconnect::NAME => {
            answer::<method::T3Disconnect, _>(raw, |_| async {
                let status = operation(pairing, Pairing::disconnect).await?;
                core.hub.invalidated(Listing::Sessions);
                Ok(status)
            })
            .await
        }
        method::T3FullAccess::NAME => {
            answer::<method::T3FullAccess, _>(raw, |request| {
                operation(pairing, |pairing| pairing.full_access(request))
            })
            .await
        }
        _ => return None,
    })
}
