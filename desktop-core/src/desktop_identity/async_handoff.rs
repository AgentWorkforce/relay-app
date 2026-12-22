//! Cloud's async handoff (`claude_attestation_async_handoff`). This app
//! login declares to Cloud that it hands Claude proofs off in the
//! background (`POST …/attestations {"async_handoff": true}`). After that,
//! Cloud waits briefly for a proof that arrives after its call, so the hook
//! need not wait for the handoff, and a slow Cloud no longer turns into a
//! denied tool call. Cloud keeps a declaration for 2 hours. It is renewed
//! every half hour, and the background handoff runs only while one is
//! recent. While Cloud may still wait on this login's calls, every call
//! the core refuses before answering the hook gets a marker, so Cloud stops
//! waiting for it. A call answered `pending` gets none, even when its proof
//! then cannot be made (the owner's decision, 2026-11-28).
//!
//! Declarations live only in memory, so markers are sent conservatively:
//! from each declaration sent, even one whose answer was lost, and, before
//! this run has sent its first, whenever Cloud offers the async handoff,
//! since an earlier run of the core may have declared for the same login.

use super::{DesktopIdentitySync, Identities};
use agent_relay_node::relay::cloud_session::{segment, CloudAccount};
use serde_json::json;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

/// How often a declaration is renewed.
const RENEW: Duration = Duration::from_secs(30 * 60);
/// Proofs go out in the background only while the last declaration is this
/// recent: well inside the 2 hours Cloud keeps it.
const BACKGROUND_FOR: Duration = Duration::from_secs(90 * 60);
/// Cloud may wait on this login's calls for up to 2 hours after a
/// declaration. Markers keep going a little longer than that, to allow for
/// clock differences.
const MARKERS_FOR: Duration = Duration::from_secs(135 * 60);

pub(super) struct Declared {
    account: CloudAccount,
    generation: u64,
    at: Instant,
    /// The wall clock at the declaration. On macOS an `Instant` stands still
    /// while the system sleeps, so after a long suspend only this shows the
    /// declaration's real age.
    wall: SystemTime,
    /// How much older a test made this declaration. An `Instant` cannot be
    /// moved back past the clock's origin (on Windows, the boot, so a fresh
    /// host would panic), so tests add to its age instead.
    #[cfg(test)]
    aged: Duration,
}

impl Declared {
    /// The older of the monotonic and the wall-clock age. A wall clock set
    /// back counts as no time, leaving the monotonic age.
    fn age(&self) -> Duration {
        let age = self.at.elapsed();
        #[cfg(test)]
        let age = age.saturating_add(self.aged);
        age.max(self.wall.elapsed().unwrap_or_default())
    }
}

fn recent(
    slot: &Mutex<Option<Declared>>,
    account: &CloudAccount,
    generation: u64,
    within: Duration,
) -> bool {
    slot.lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .is_some_and(|declared| {
            declared.account == *account
                && declared.generation == generation
                && declared.age() < within
        })
}

fn record(slot: &Mutex<Option<Declared>>, account: CloudAccount, generation: u64) {
    *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(Declared {
        account,
        generation,
        at: Instant::now(),
        wall: SystemTime::now(),
        #[cfg(test)]
        aged: Duration::ZERO,
    });
}

impl DesktopIdentitySync {
    fn declared_within(&self, account: &CloudAccount, generation: u64, within: Duration) -> bool {
        recent(&self.async_declared, account, generation, within)
    }

    fn attempted_within(&self, account: &CloudAccount, generation: u64, within: Duration) -> bool {
        recent(&self.async_attempted, account, generation, within)
    }

    /// This run has sent a declaration for this account generation.
    fn attempted(&self, account: &CloudAccount, generation: u64) -> bool {
        self.async_attempted
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_some_and(|declared| {
                declared.account == *account && declared.generation == generation
            })
    }

    fn record_declared(&self, account: CloudAccount, generation: u64) {
        record(&self.async_declared, account, generation);
    }

    fn record_attempted(&self, account: CloudAccount, generation: u64) {
        record(&self.async_attempted, account, generation);
    }

    /// Makes the declarations recorded, taken and sent, `by` older.
    #[cfg(test)]
    fn age_declaration(&self, by: Duration) {
        for slot in [&self.async_declared, &self.async_attempted] {
            if let Some(declared) = slot.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
                declared.aged = declared.aged.saturating_add(by);
            }
        }
    }

    /// As a suspend of `by`: the wall clock moves on, the `Instant` does not.
    #[cfg(test)]
    fn suspend_declaration(&self, by: Duration) {
        for slot in [&self.async_declared, &self.async_attempted] {
            if let Some(declared) = slot.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
                declared.wall = declared
                    .wall
                    .checked_sub(by)
                    .unwrap_or(SystemTime::UNIX_EPOCH);
            }
        }
    }
}

/// Cloud's handoff route for the account workspace.
pub(crate) fn handoff_path(account: &CloudAccount) -> String {
    format!(
        "/workspaces/{}/{}",
        segment(&account.workspace_id),
        crate::claude_attestation::HANDOFF_PATH
    )
}

impl Identities {
    /// Proofs for this account generation go to Cloud in the background:
    /// Cloud advertises the async handoff and took this login's declaration
    /// recently.
    pub fn claude_async_handoff(&self) -> bool {
        let cloud = &self.plugins.cloud;
        cloud.account().is_some_and(|account| {
            let generation = cloud.identity_sync_generation();
            self.state
                .claude_async_handoff_supported(&account, generation)
                && self
                    .state
                    .declared_within(&account, generation, BACKGROUND_FOR)
        })
    }

    /// Cloud may wait on this login's calls, so a call the core refuses
    /// before answering the hook needs a marker: a declaration was taken or
    /// sent within the last 135 minutes, or this run has sent none yet while
    /// Cloud offers the async handoff, so an earlier run's may still hold.
    pub fn claude_markers_expected(&self) -> bool {
        let cloud = &self.plugins.cloud;
        cloud.account().is_some_and(|account| {
            let generation = cloud.identity_sync_generation();
            self.state
                .declared_within(&account, generation, MARKERS_FOR)
                || self
                    .state
                    .attempted_within(&account, generation, MARKERS_FOR)
                || (!self.state.attempted(&account, generation)
                    && self
                        .state
                        .claude_async_handoff_supported(&account, generation))
        })
    }

    /// Makes the last declaration `by` older.
    #[cfg(test)]
    pub(crate) fn age_async_declaration(&self, by: Duration) {
        self.state.age_declaration(by);
    }

    /// As if the system slept `by` since the last declaration.
    #[cfg(test)]
    pub(crate) fn suspend_after_async_declaration(&self, by: Duration) {
        self.state.suspend_declaration(by);
    }

    /// Declares, or renews, this login's async handoff when Cloud
    /// advertises it. Runs on each maintenance pass and sends nothing
    /// while the last declaration is recent.
    pub async fn maintain_async_handoff(&self) {
        let cloud = &self.plugins.cloud;
        let Some(account) = cloud.account() else {
            return;
        };
        let generation = cloud.identity_sync_generation();
        if !self
            .state
            .claude_async_handoff_supported(&account, generation)
            || self.state.declared_within(&account, generation, RENEW)
        {
            return;
        }
        // Recorded before it is sent: Cloud may take a declaration whose
        // answer never arrives, and then waits on this login's calls.
        self.state.record_attempted(account.clone(), generation);
        let declared = cloud
            .request(
                "POST",
                handoff_path(&account),
                Some(json!({ "async_handoff": true })),
            )
            .await;
        if let Err(error) = declared {
            agent_relay_node::relay::diagnostics::write(format_args!(
                "Claude async handoff declaration {}",
                crate::attestation_route::handoff_failure(&error)
            ));
            return;
        }
        if cloud.account().as_ref() == Some(&account)
            && cloud.identity_sync_generation() == generation
        {
            self.state.record_declared(account, generation);
        }
    }
}
