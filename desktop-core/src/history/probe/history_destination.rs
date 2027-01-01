//! Which RelayHistory an install delivers to: the saved origin it trusts, and
//! how a sign-in moves it to the History Cloud names for the workspace.

use crate::history::delivery::DeliveryJobConfig;
use crate::history::probe::{collector, user_error, Config};
use crate::history::{cloud, destination};
use anyhow::Result;

/// What a sign-in does with the saved installation, given the RelayHistory
/// destination Cloud just named for this workspace.
pub(super) enum SavedDestination {
    /// Nothing saved: a fresh install.
    Fresh,
    /// The saved installation delivers to that destination already.
    Same(Config),
    /// The saved installation delivers to another History for the same
    /// workspace, so this sign-in moves it.
    Moved(Config),
}

/// Cloud names the workspace's History on every sign-in, and this sign-in has
/// just authenticated with Cloud, so it may adopt a changed origin: the
/// workspace registered its own History, or went back to the default.
/// The collector moves one by itself only when Cloud names another origin for
/// the same organization, workspace and person (`collector::renewal`).
/// Another organization or workspace is still refused.
pub(super) fn saved_destination(
    existing: Option<Config>,
    account: &str,
    history_url: &str,
) -> Result<SavedDestination> {
    Ok(match existing {
        None => SavedDestination::Fresh,
        Some(config) if config.delivery_account != account => {
            return Err(user_error(
                "Saved history belongs to a different destination. It was not replaced.",
            ))
        }
        Some(config) if config.history_url == history_url => SavedDestination::Same(config),
        Some(config) => SavedDestination::Moved(config),
    })
}

/// The origin to record as Cloud-named: set only when Cloud named a stage
/// outside the defaults, the workspace's own RelayHistory.
pub(super) fn cloud_named_origin(history_url: &str, site: &str) -> Option<String> {
    cloud::history_origin(history_url, site)
        .is_err()
        .then(|| history_url.to_string())
}

/// The delivery job of an install for `account`.
pub(super) fn job_config(account: &str, include_existing: bool) -> DeliveryJobConfig {
    DeliveryJobConfig {
        destination_id: "relayhistory".into(),
        instance_id: "teams-probe".into(),
        account_id: account.to_string(),
        mapping_version: destination::MAPPING_VERSION.into(),
        selection: collector::selection(include_existing),
        limits: Default::default(),
    }
}

/// A fresh install's delivery generation for `account`, adopting one an
/// interrupted setup committed before its `config.json` was written. The
/// exclusion table is brought in line with the sharing choice first.
pub(super) fn start_generation(
    conn: &rusqlite::Connection,
    account: &str,
    sharing_mode: crate::contract::account::SharingMode,
    include_existing: bool,
) -> Result<String> {
    let job_config = job_config(account, include_existing);
    // A generation outlives an interrupted setup: create_job commits
    // before config.json is written. Adopt that job instead of recording
    // a second baseline behind a generation nothing can reach.
    let adopted = crate::history::delivery::list_jobs(conn)?.into_iter().find(|job| {
        job.state != "cancelled"
            && job.config.destination_id == job_config.destination_id
            && job.config.instance_id == job_config.instance_id
            && job.config.account_id == job_config.account_id
    });
    Ok(match adopted {
        Some(job) => {
            if job.config.selection != job_config.selection {
                return Err(user_error("A delivery generation with a different sharing choice already exists. Cancel it explicitly before reconnecting."));
            }
            // Every field of a generation is immutable, not only the
            // identity: an older mapping version or different limits
            // would be rejected at dispatch, so refuse them up front.
            if job.config != job_config {
                return Err(user_error("A delivery generation with a different mapping version or limits already exists. Cancel it explicitly before reconnecting."));
            }
            job.job_id
        }
        None => {
            if sharing_mode == crate::contract::account::SharingMode::Selected {
                // Deny by default: only what the person selects uploads.
                crate::history::delivery::create_session_job(conn, &job_config, collector::now())?.job_id
            } else {
                // No generation to inherit a baseline from, so the exclusion
                // table has to be brought in line with this choice first.
                collector::record_baseline(conn, include_existing)?;
                crate::history::delivery::create_job(conn, &job_config, collector::now())?.job_id
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::probe::{read_config_file, save_json, CONFIG_VERSION};
    use std::fs;

    /// A saved configuration keeps a workspace's own RelayHistory origin only
    /// when setup recorded it from Cloud's answer; the same origin written in
    /// by hand is refused, and the default stage needs no record.
    #[test]
    fn a_saved_custom_history_origin_must_have_come_from_cloud() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.json");
        let config_at =
            |site: &str, history_url: &str, cloud_history_origin: Option<&str>| Config {
                version: CONFIG_VERSION,
                site_url: site.into(),
                account_id: "user_1".into(),
                account_email: None,
                account_name: None,
                account_avatar_url: None,
                org_id: "org_1".into(),
                workspace_id: "ws_1".into(),
                workspace_name: None,
                history_url: history_url.into(),
                cloud_history_origin: cloud_history_origin.map(String::from),
                delivery_account: destination::account_id("org_1", Some("ws_1")),
                job_id: "job".into(),
                include_existing: false,
                sharing_mode: None,
                acknowledge_uninspected_schedules: false,
                sharing_unchosen: false,
            };
        let config = |history_url: &str, cloud_history_origin: Option<&str>| {
            config_at("https://agentrelay.com", history_url, cloud_history_origin)
        };
        let read = |config: &Config| {
            save_json(&path, config).unwrap();
            read_config_file(&path)
        };
        let custom = "https://history.hookdeck.example";
        assert!(read(&config("https://history.agentrelay.com", None)).is_ok());
        assert!(read(&config(custom, Some(custom))).is_ok());
        assert!(read(&config(custom, None)).is_err());
        assert!(read(&config(custom, Some("https://other.hookdeck.example"))).is_err());
        // The record does not widen the rule itself.
        for unsafe_origin in ["http://history.hookdeck.example", "https://10.0.0.5"] {
            assert!(read(&config(unsafe_origin, Some(unsafe_origin))).is_err());
        }
        // An install of the default stage writes no record.
        save_json(&path, &config("https://history.agentrelay.com", None)).unwrap();
        assert!(!fs::read_to_string(&path)
            .unwrap()
            .contains("cloud_history_origin"));
        // Beside a self-hosted site too (a build made for it, so its site is
        // not read back here): only the RelayHistory its Cloud named is
        // trusted, never another origin written in by hand.
        let self_hosted = |history_url: &str, cloud_history_origin: Option<&str>| {
            crate::history::delivery_status::trusted_history_url(&config_at(
                "https://relay.example",
                history_url,
                cloud_history_origin,
            ))
        };
        let named = "https://history.relay.example";
        assert_eq!(self_hosted(named, Some(named)).unwrap(), named);
        assert!(self_hosted(named, None).is_err());
        assert!(self_hosted("https://attacker.example", Some(named)).is_err());
        assert!(self_hosted("https://attacker.example", None).is_err());
    }
}
