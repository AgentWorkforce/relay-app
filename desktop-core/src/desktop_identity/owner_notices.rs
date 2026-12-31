//! Durable, per-account delivery receipts for Cloud owner refusals. A sync
//! records a notice before publishing a hub event; the UI reads pending
//! notices after subscribing and acknowledges only after OS submission.

use super::outcome::{self, RefusedAgent};
use crate::contract::owner_refusals::{OwnerRefusalNotice, OwnerRefusals};
use agent_relay_node::relay::cloud_session::CloudAccount;
use agent_relay_node::relay::store::random_uuid;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Mutex;

const FILE: &str = "owner-refusal-notices.json";
pub(super) const TITLE: &str = "Agent Relay could not verify a chat owner";
const LINK: &str = "https://agentrelay.com/support";

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
struct AccountKey {
    site_url: String,
    workspace_id: String,
    user_id: Option<String>,
}

impl From<&CloudAccount> for AccountKey {
    fn from(account: &CloudAccount) -> Self {
        Self {
            site_url: account.site_url.clone(),
            workspace_id: account.workspace_id.clone(),
            user_id: account.user_id.clone(),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct Entry {
    account: AccountKey,
    agent_id: String,
    name: String,
    receipt: String,
    pending: bool,
}

#[derive(Default, Deserialize, Serialize)]
struct Saved {
    entries: Vec<Entry>,
}

#[derive(Default)]
pub(super) struct Ledger(Mutex<()>);

fn load(dir: &Path) -> Result<Saved, String> {
    match std::fs::read(dir.join(FILE)) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map_err(|error| format!("owner-refusal notice state is invalid: {error}")),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Saved::default()),
        Err(error) => Err(format!(
            "owner-refusal notice state could not be read: {error}"
        )),
    }
}

fn save(dir: &Path, saved: &Saved) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(saved).map_err(|error| error.to_string())?;
    agent_relay_node::platform::fs::create_private_dir_all(dir)
        .map_err(|error| error.to_string())?;
    agent_relay_node::platform::fs::write_atomic(&dir.join(FILE), &bytes)
        .map_err(|error| error.to_string())
}

impl Ledger {
    /// A refusal remains recorded through transient `unverified` responses.
    /// Only a count-checked accepted receipt releases it for a future warning.
    pub(super) fn record(
        &self,
        dir: &Path,
        account: &CloudAccount,
        refused: &[RefusedAgent],
        accepted: &BTreeSet<String>,
    ) -> Result<Vec<RefusedAgent>, String> {
        let _lock = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut saved = load(dir)?;
        let key = AccountKey::from(account);
        let before = saved.entries.len();
        saved
            .entries
            .retain(|entry| entry.account != key || !accepted.contains(&entry.agent_id));
        let mut changed = saved.entries.len() != before;
        let mut fresh = Vec::new();
        for agent in refused {
            if saved
                .entries
                .iter()
                .any(|entry| entry.account == key && entry.agent_id == agent.id)
            {
                continue;
            }
            saved.entries.push(Entry {
                account: key.clone(),
                agent_id: agent.id.clone(),
                name: agent.name.clone(),
                receipt: random_uuid(),
                pending: true,
            });
            fresh.push(agent.clone());
            changed = true;
        }
        if changed {
            save(dir, &saved)?;
        }
        Ok(fresh)
    }

    pub(super) fn pending(
        &self,
        dir: &Path,
        account: &CloudAccount,
    ) -> Result<OwnerRefusals, String> {
        let _lock = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let key = AccountKey::from(account);
        let notices = load(dir)?
            .entries
            .into_iter()
            .filter(|entry| entry.account == key && entry.pending)
            .filter_map(|entry| {
                outcome::owner_refusal(&[RefusedAgent {
                    id: entry.agent_id,
                    name: entry.name,
                }])
                .map(|body| OwnerRefusalNotice {
                    id: entry.receipt,
                    title: TITLE.into(),
                    body,
                    link: LINK.into(),
                })
            })
            .collect();
        Ok(OwnerRefusals { notices })
    }

    pub(super) fn acknowledge(
        &self,
        dir: &Path,
        account: &CloudAccount,
        receipt: &str,
    ) -> Result<(), String> {
        let _lock = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut saved = load(dir)?;
        let key = AccountKey::from(account);
        let Some(entry) = saved
            .entries
            .iter_mut()
            .find(|entry| entry.account == key && entry.receipt == receipt && entry.pending)
        else {
            return Ok(());
        };
        entry.pending = false;
        save(dir, &saved)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account(user: &str) -> CloudAccount {
        CloudAccount {
            site_url: "https://example.test".into(),
            workspace_id: "workspace".into(),
            user_id: Some(user.into()),
        }
    }

    fn refusal() -> Vec<RefusedAgent> {
        vec![RefusedAgent {
            id: "agent-1".into(),
            name: "first".into(),
        }]
    }

    #[test]
    fn pending_survives_late_ui_and_restart_until_acknowledged() {
        let dir = tempfile::tempdir().unwrap();
        let first = Ledger::default();
        let a = account("A");
        assert_eq!(
            first
                .record(dir.path(), &a, &refusal(), &BTreeSet::new())
                .unwrap()
                .len(),
            1
        );
        let restarted = Ledger::default();
        let pending = restarted.pending(dir.path(), &a).unwrap();
        assert_eq!(pending.notices.len(), 1);
        restarted
            .acknowledge(dir.path(), &a, &pending.notices[0].id)
            .unwrap();
        assert!(Ledger::default()
            .pending(dir.path(), &a)
            .unwrap()
            .notices
            .is_empty());
        assert!(Ledger::default()
            .record(dir.path(), &a, &refusal(), &BTreeSet::new())
            .unwrap()
            .is_empty());
    }

    #[test]
    fn transient_absence_and_account_switch_do_not_repeat_a_warning() {
        let dir = tempfile::tempdir().unwrap();
        let ledger = Ledger::default();
        let a = account("A");
        let b = account("B");
        assert_eq!(
            ledger
                .record(dir.path(), &a, &refusal(), &BTreeSet::new())
                .unwrap()
                .len(),
            1
        );
        assert!(ledger
            .record(dir.path(), &a, &[], &BTreeSet::new())
            .unwrap()
            .is_empty());
        assert_eq!(
            ledger
                .record(dir.path(), &b, &refusal(), &BTreeSet::new())
                .unwrap()
                .len(),
            1
        );
        assert!(ledger
            .record(dir.path(), &a, &refusal(), &BTreeSet::new())
            .unwrap()
            .is_empty());
        assert_eq!(ledger.pending(dir.path(), &a).unwrap().notices.len(), 1);
        assert_eq!(ledger.pending(dir.path(), &b).unwrap().notices.len(), 1);
        let accepted = BTreeSet::from(["agent-1".into()]);
        ledger.record(dir.path(), &a, &[], &accepted).unwrap();
        assert!(ledger.pending(dir.path(), &a).unwrap().notices.is_empty());
        assert_eq!(
            ledger
                .record(dir.path(), &a, &refusal(), &BTreeSet::new())
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn poisoned_lock_does_not_erase_pending_notices() {
        let dir = tempfile::tempdir().unwrap();
        let ledger = Ledger::default();
        let _ = std::panic::catch_unwind(|| {
            let _guard = ledger.0.lock().unwrap();
            panic!("poison the lock");
        });
        let a = account("A");
        ledger
            .record(dir.path(), &a, &refusal(), &BTreeSet::new())
            .unwrap();
        assert_eq!(ledger.pending(dir.path(), &a).unwrap().notices.len(), 1);
    }
}
