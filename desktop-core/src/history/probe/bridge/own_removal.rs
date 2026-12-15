//! The preview request's install-scoped retry gate. A 503 can ask for up to
//! five minutes; no later manual command sends during that interval.
use super::{emit, read_config, user_error};
use crate::history::{cloud, destination};
use anyhow::{ensure, Result};
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    fs,
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use super::session_commands::OwnRemoval;

const REFUSED: &str = "Could not remove your Cloud copy. Try again later.";
const RETRY_FILE: &str = "own-removal-retry.json";

#[derive(Deserialize, Serialize)]
struct RetryState {
    until_ms: u64,
}

fn now_ms() -> Result<u64> {
    Ok(u64::try_from(
        SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis(),
    )?)
}

fn retry_allowed(path: &Path, now: u64) -> Result<bool> {
    match fs::read(path) {
        Ok(bytes) => {
            let until = serde_json::from_slice::<RetryState>(&bytes)
                .ok()
                .map(|state| state.until_ms);
            Ok(until.is_none_or(|until| until <= now || until > now.saturating_add(300_000)))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(true),
        Err(error) => Err(error.into()),
    }
}

fn remember_retry(path: &Path, now: u64, delay: Duration) -> Result<()> {
    let until_ms = now
        .checked_add(u64::try_from(delay.as_millis())?)
        .ok_or_else(|| anyhow::anyhow!(REFUSED))?;
    super::save_json(path, &RetryState { until_ms })
}

pub(super) fn run(options: OwnRemoval) -> Result<()> {
    if !cfg!(feature = "own-upload-removal-preview") {
        return Err(user_error("Removing your Cloud copy is not available yet."));
    }
    run_inner(options).map_err(|_| user_error(REFUSED))?;
    emit(json!({"updated": true}));
    Ok(())
}

fn run_inner(options: OwnRemoval) -> Result<()> {
    let directory = options.target.directory()?;
    with_gate(&directory, || execute(&directory, &options))
}

/// Reserve a conservative five-minute gate before sending. If saving a
/// shorter server delay fails, the earlier gate stays durable and fails closed.
fn with_gate(directory: &Path, action: impl FnOnce() -> Result<()>) -> Result<()> {
    let _setup = super::control_lock(directory)?;
    let lock = fs::OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .open(directory.join("own-removal.lock"))?;
    lock.try_lock_exclusive()?;
    let retry_path = directory.join(RETRY_FILE);
    ensure!(retry_allowed(&retry_path, now_ms()?)?, REFUSED);
    remember_retry(&retry_path, now_ms()?, Duration::from_secs(300))?;
    let result = action();
    let delay = result
        .as_ref()
        .err()
        .and_then(|error| error.downcast_ref::<destination::RetryAfter>())
        .map(|after| after.0)
        .unwrap_or_default();
    remember_retry(&retry_path, now_ms()?, delay)?;
    result
}

fn execute(directory: &Path, options: &OwnRemoval) -> Result<()> {
    let config = read_config(directory)?;
    ensure!(
        config.site_url == options.target.site_url
            && config.account_id == options.target.account
            && config.workspace_id == options.target.workspace,
        REFUSED
    );
    ensure!(
        config.cloud_history_origin.as_deref() == Some(config.history_url.as_str()),
        REFUSED
    );
    let api_url = cloud::cloud_api_url(Some(&format!("{}/cloud", config.site_url)))?;
    let bearer = cloud::renewal_bearer(&api_url).ok_or_else(|| anyhow::anyhow!(REFUSED))?;
    let who = cloud::whoami(&api_url, &bearer)?;
    ensure!(who.user_id == config.account_id, REFUSED);
    ensure!(
        cloud::workspace_session::own_removal_enabled(&api_url, &bearer)?,
        REFUSED
    );
    let session = cloud::workspace_session(
        &api_url,
        &bearer,
        &config.workspace_id,
        "sync",
        "Own upload removal",
    )?;
    ensure!(
        session.base_url == config.history_url
            && session.org_id.as_deref() == Some(config.org_id.as_str())
            && session.workspace_id.as_deref() == Some(config.workspace_id.as_str()),
        REFUSED
    );
    destination::remove_own_upload(
        &session,
        &config.delivery_account,
        &config.workspace_id,
        &options.source,
        &options.session_id,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gate_persists_service_backoff_and_refuses_a_second_send() {
        let directory = tempfile::tempdir().unwrap();
        let first = with_gate(directory.path(), || {
            Err(anyhow::Error::new(destination::RetryAfter(
                Duration::from_secs(2),
            )))
        });
        assert!(first
            .unwrap_err()
            .downcast_ref::<destination::RetryAfter>()
            .is_some());
        let mut sent = false;
        let second = with_gate(directory.path(), || {
            sent = true;
            Ok(())
        });
        assert!(second.is_err());
        assert!(!sent);
    }

    #[test]
    fn gate_refuses_while_setup_holds_the_install_lock() {
        let directory = tempfile::tempdir().unwrap();
        let _setup = super::super::control_lock(directory.path()).unwrap();
        let mut sent = false;
        let result = with_gate(directory.path(), || {
            sent = true;
            Ok(())
        });
        assert!(result.is_err());
        assert!(!sent);
    }

    #[test]
    fn missing_install_config_refuses_before_any_network_request() {
        let directory = tempfile::tempdir().unwrap();
        let options = OwnRemoval {
            target: super::super::super::Target {
                site_url: "https://example.test".into(),
                account: "member".into(),
                workspace: "workspace".into(),
            },
            source: "codex".into(),
            session_id: "session".into(),
        };
        assert!(execute(directory.path(), &options).is_err());
    }

    #[test]
    fn bounded_retry_state_blocks_manual_attempts_until_due() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join(RETRY_FILE);
        assert!(retry_allowed(&path, 1_000).unwrap());
        remember_retry(&path, 1_000, Duration::from_secs(2)).unwrap();
        assert!(!retry_allowed(&path, 2_999).unwrap());
        assert!(retry_allowed(&path, 3_000).unwrap());
        // An unreadable gate must never be interpreted as permission to send.
        fs::write(&path, b"broken").unwrap();
        assert!(retry_allowed(&path, 3_001).unwrap());
        fs::write(&path, br#"{"until_ms":999999}"#).unwrap();
        assert!(retry_allowed(&path, 3_001).unwrap());
    }
}
