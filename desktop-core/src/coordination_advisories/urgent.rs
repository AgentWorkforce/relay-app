//! Priority-one delivery. The server owns ranking and the evaluation gate.
//! Durable reservations fence uncertain handoffs and dedupe human requests
//! across restarts. A notification request is not a display/read receipt.
//! Only an advisory instance ([`CONTRACT_V3`]) is urgent, and everything
//! here is keyed by its instance key, so a promoted or re-created advisory
//! is a new note, eligible afresh.

use super::*;
use agent_relay_node::relay::inject::InjectOutcome;
use std::ops::ControlFlow;
use std::time::{SystemTime, UNIX_EPOCH};

const FILE: &str = "coordination-urgent-receipts.json";
const MAX_BYTES: u64 = 4 * 1024 * 1024;
const MAX_RECORDS: usize = 4096;
const RETENTION: u64 = 8 * 24 * 60 * 60;
const HOUR: u64 = 60 * 60;
const HUMAN_HOURLY_CAP: usize = 3;
const HOURLY_CAP_STATUS: &str = "System notification hourly limit reached.";
/// A note whose injection asked to be retried waits this long (seconds).
const URGENT_RETRY_AFTER: u64 = 5 * 60;
/// An app's report that it can show a system notification counts this long;
/// the apps report at least once a minute while connected.
pub(super) const DISPLAY_REPORT_LIVE: Duration = Duration::from_secs(150);

pub(super) const IDLE_STATUS: &str = "Waiting for validated priority-one advisories.";
pub(super) const LEGACY_STATUS: &str = "Your workspace does not provide urgent alerts yet.";
pub(super) const PLATFORM_STATUS: &str = "System notifications unavailable on this platform.";
pub(super) const NO_USER_STATUS: &str =
    "System notifications need a signed-in person; this account has no user identity.";
pub(super) const DENIED_STATUS: &str =
    "System notifications are not allowed for Agent Relay in your system settings.";
const READ_ACCESS_STATUS: &str = "Read access unavailable";
/// A receipt could not be written (either path's save).
const SAVE_FAILED_STATUS: &str = "Urgent delivery unavailable: receipt storage could not be saved.";
/// The receipts would not fit the file's size limit.
const STORAGE_FULL_STATUS: &str = "Urgent delivery unavailable: receipt storage is full.";
/// The receipts are over their count limit, or the journal is blocked.
const STORAGE_BLOCKED_STATUS: &str =
    "Urgent delivery unavailable: receipt storage is blocked or full.";

/// Whether `status` is a failure of the agent path: a receipt that could
/// not be saved, or a v2 ack that found no match. It is shown over the
/// standing conditions (platform, person, OS permission), which say only
/// why no system notification is requested.
fn agent_path_failure(status: &str) -> bool {
    [
        SAVE_FAILED_STATUS,
        STORAGE_FULL_STATUS,
        STORAGE_BLOCKED_STATUS,
        super::poller::NO_MATCH_STATUS,
    ]
    .contains(&status)
}

/// Sets a standing condition's status, unless the pass already set a
/// failure of the agent path, which it never replaces.
fn set_standing(journal: &mut Journal, status: &'static str) {
    if !agent_path_failure(journal.status) {
        journal.status = status;
    }
}

/// Whether this build's platform can request a system notification at all.
pub(super) fn platform_notifies() -> bool {
    cfg!(any(target_os = "macos", target_os = "linux", windows))
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
enum Attempt {
    /// Persisted before the provider call. After a crash, it is uncertain.
    Reserved,
    Accepted,
    Delivered,
    Uncertain,
    Retry,
    Refused,
    /// Held past its time and handed to the turn-end hand-out instead, once,
    /// labelled as possibly a repeat; never injected. Settled.
    Released,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct AgentReceipt {
    scope: receipts::Scope,
    target: Target,
    id: String,
    at: u64,
    attempt: Attempt,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct HumanBatch {
    scope: receipts::Scope,
    ids: Vec<String>,
    at: u64,
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Saved {
    version: u8,
    agents: Vec<AgentReceipt>,
    humans: Vec<HumanBatch>,
    /// The sign-in that reached the cap in this process. Receipts persist
    /// across sign-ins, but the last pass's status belongs to one sign-in.
    #[serde(skip)]
    hourly_cap_principal: Option<Principal>,
}

#[derive(Clone)]
pub(super) struct Journal {
    saved: Saved,
    pub(super) status: &'static str,
    /// Why unusable receipt storage blocks urgent delivery, naming the file
    /// and the repair; `None` when it is usable.
    fault: Option<String>,
    /// When each held note was last observed (epoch seconds); memory only.
    observed: HashMap<(receipts::Scope, Target, String), u64>,
    /// While blocked: the sessions the last urgent pass found no local notice
    /// reaches, whose urgent notes the turn end need not keep back.
    unreached: HashSet<Target>,
}

impl Journal {
    fn status_for(&self, principal: Option<&Principal>) -> &'static str {
        if self.status == HOURLY_CAP_STATUS
            && (principal.is_none() || self.saved.hourly_cap_principal.as_ref() != principal)
        {
            return "idle";
        }
        self.status
    }

    fn set_hourly_cap_status(&mut self, principal: Principal) {
        self.status = HOURLY_CAP_STATUS;
        self.saved.hourly_cap_principal = Some(principal);
    }
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

/// In-process side effects, swapped for fakes in tests. Notifications only
/// confirm that a request was emitted, never that an OS displayed it.
pub(super) trait Delivery: Send + Sync {
    fn inject<'a>(
        &'a self,
        target: &'a Target,
        id: &'a str,
        text: &'a str,
    ) -> BoxFuture<'a, InjectOutcome>;
    fn notifications_available(&self) -> bool;
    fn notify(&self, title: &str, body: &str);
    /// Whether a local notice can reach `target` at all (it is registered).
    fn reaches(&self, _target: &Target) -> bool {
        true
    }
    /// Reads the provider's own record of a note already handed over. It takes no text, so it cannot submit.
    fn observe<'a>(&'a self, _target: &'a Target, _id: &'a str) -> BoxFuture<'a, Observation> {
        Box::pin(async { Observation::Unsupported })
    }
}

pub(super) struct Local(pub Arc<Core>);

impl Delivery for Local {
    fn inject<'a>(
        &'a self,
        target: &'a Target,
        id: &'a str,
        text: &'a str,
    ) -> BoxFuture<'a, InjectOutcome> {
        Box::pin(async move {
            match registration(&self.0, target) {
                Some(registration) => self.0.inject_local_notice(&registration, id, text).await,
                None => InjectOutcome::Refused(
                    "This session is not registered for local agent notices.".into(),
                ),
            }
        })
    }
    fn notifications_available(&self) -> bool {
        platform_notifies()
    }
    fn notify(&self, title: &str, body: &str) {
        self.0.hub.notify(title, body, None);
    }
    fn reaches(&self, target: &Target) -> bool {
        registration(&self.0, target).is_some()
    }
    /// The core's read-only look at a note it was handed: no text, no
    /// submission. No live registration: nothing is observed (fenced).
    fn observe<'a>(&'a self, target: &'a Target, id: &'a str) -> BoxFuture<'a, Observation> {
        Box::pin(async move {
            let Some(registration) = registration(&self.0, target) else {
                return Observation::Fenced;
            };
            observation_of(self.0.observe_local_notice(&registration, id).await)
        })
    }
}

/// The core's answer as this side's observation. Only the core's
/// `Delivered` settles a note; every other answer leaves it held.
pub(super) fn observation_of(
    seen: agent_relay_node::relay::local_notices::NoticeObservation,
) -> Observation {
    use agent_relay_node::relay::local_notices::NoticeObservation;
    match seen {
        NoticeObservation::Delivered => Observation::Delivered,
        NoticeObservation::Pending(_) => Observation::Pending,
        NoticeObservation::InDoubt(_) => Observation::InDoubt,
        NoticeObservation::Unsupported => Observation::Unsupported,
        NoticeObservation::Fenced(_) => Observation::Fenced,
    }
}

/// The live, unarchived registration a local notice for `target` goes to.
pub(super) fn registration(
    core: &Core,
    target: &Target,
) -> Option<agent_relay_node::relay::store::Registration> {
    core.store.read(|store| {
        store
            .registrations
            .iter()
            .find(|r| &r.target == target && r.missing_since.is_none() && r.archived_at.is_none())
            .cloned()
    })
}

impl Advisories {
    /// Snapshot under a short cache lock; serialize and write off the
    /// async runtime, without making a stop hook wait for filesystem I/O.
    async fn save_urgent(&self) -> bool {
        let mut snapshot = self
            .urgent
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        let directory = self.app_data_dir.clone();
        let result = tokio::task::spawn_blocking(move || snapshot.save(&directory))
            .await
            .unwrap_or(false);
        if !result {
            self.urgent.lock().unwrap_or_else(|p| p.into_inner()).status = SAVE_FAILED_STATUS;
        }
        result
    }

    fn mark_urgent_shown(
        &self,
        principal: &Principal,
        target: &Target,
        advisory: &Advisory,
        now: Instant,
    ) {
        if self.tokens.principal().as_ref() != Some(principal) {
            return;
        }
        let mut state = self.state();
        if state.principal.as_ref() != Some(principal) {
            return;
        }
        state
            .taken
            .entry(target.clone())
            .or_default()
            .entry(advisory.key.clone())
            .or_insert_with(|| Taken::of(now, advisory))
            .shown = true;
        if let Some(waiting) = state.waiting.get_mut(target) {
            waiting.retain(|a| a.key != advisory.key);
        }
    }

    /// The fault of a blocked journal, else the last pass's status.
    pub fn urgent_status(&self) -> String {
        let principal = self.tokens.principal();
        let journal = self.urgent.lock().unwrap_or_else(|p| p.into_inner());
        journal
            .fault
            .clone()
            .unwrap_or_else(|| journal.status_for(principal.as_ref()).into())
    }

    /// The status line while notes and notifications are on: a blocked
    /// journal's fault, then read access, then a failure of the agent path
    /// ([`agent_path_failure`]); then the standing conditions, at read time
    /// too: the platform, a person to notify, the OS permission; then the
    /// last pass's status, then a legacy-only listing.
    pub(super) fn notification_status(&self) -> String {
        let principal = self.tokens.principal();
        let (status, fault) = {
            let journal = self.urgent.lock().unwrap_or_else(|p| p.into_inner());
            (journal.status_for(principal.as_ref()), journal.fault.clone())
        };
        if let Some(fault) = fault {
            return fault;
        }
        if status.starts_with(READ_ACCESS_STATUS) || agent_path_failure(status) {
            return status.into();
        }
        if !platform_notifies() {
            return PLATFORM_STATUS.into();
        }
        if principal.as_ref().is_some_and(|p| p.user_id.is_none()) {
            return NO_USER_STATUS.into();
        }
        if self.display_permission() == Some(NotificationPermission::Denied) {
            return DENIED_STATUS.into();
        }
        if status != "idle" {
            return status.into();
        }
        let state = self.state();
        if principal.is_some()
            && state.principal == principal
            && state.listing_contract == Some(ListingContract::Legacy)
        {
            return LEGACY_STATUS.into();
        }
        IDLE_STATUS.into()
    }

    /// An app's report of what the OS allows its notifications, now.
    pub fn report_display(&self, permission: NotificationPermission) {
        self.report_display_at(permission, Instant::now());
    }

    pub(super) fn report_display_at(&self, permission: NotificationPermission, at: Instant) {
        *self.display.lock().unwrap_or_else(|p| p.into_inner()) = Some((permission, at));
    }

    /// The last report while it is live; `None` when no app reported in
    /// the last [`DISPLAY_REPORT_LIVE`].
    fn display_permission(&self) -> Option<NotificationPermission> {
        let display = *self.display.lock().unwrap_or_else(|p| p.into_inner());
        display
            .filter(|(_, at)| at.elapsed() <= DISPLAY_REPORT_LIVE)
            .map(|(permission, _)| permission)
    }

    pub(super) async fn deliver_urgent(&self, delivery: &dyn Delivery, now: Instant) {
        let _one = self.urgent_run.lock().await;
        if !self.enabled() {
            return;
        }
        let Some(principal) = self.tokens.principal() else {
            return;
        };
        self.retry_blocked_journal().await;
        let Some(candidates) = self.urgent_candidates(&principal) else {
            return;
        };
        let urgent: Vec<(Target, Advisory)> = candidates
            .iter()
            .filter(|(_, a)| a.urgent())
            .cloned()
            .collect();
        self.record_reach(delivery, &candidates);
        let epoch = unix_now();
        // A new pass: last pass's one-off status (sent, hourly cap, a save
        // that failed then, a journal set aside) no longer applies. Read
        // access is the poll's to clear.
        self.reset_urgent_status_if(|status| !status.starts_with(READ_ACCESS_STATUS));
        self.deliver_human(delivery, principal.clone(), &urgent, epoch)
            .await;
        for (target, advisory) in &candidates {
            if !self.urgent_still_current(&principal) {
                return;
            }
            let step = self
                .deliver_urgent_agent(delivery, &principal, target, advisory, epoch, now)
                .await;
            if step.is_break() {
                return;
            }
        }
    }

    /// Clears the last pass's status, so a changed setting or a new pass
    /// never shows a stale one; a blocked journal keeps its reason.
    pub(super) fn reset_urgent_status(&self) {
        self.reset_urgent_status_if(|_| true);
    }

    /// [`Advisories::reset_urgent_status`], only when the current status
    /// matches `stale`.
    pub(super) fn reset_urgent_status_if(&self, stale: impl Fn(&str) -> bool) {
        let mut journal = self.urgent.lock().unwrap_or_else(|p| p.into_inner());
        if !journal.blocked() && stale(journal.status) {
            journal.status = "idle";
            journal.saved.hourly_cap_principal = None;
        }
    }

    /// The switch is still on and the same account is still signed in.
    fn urgent_still_current(&self, principal: &Principal) -> bool {
        self.enabled() && self.tokens.principal().as_ref() == Some(principal)
    }

    /// The rows waiting for this account's sessions that the urgent path
    /// acts on: the urgent ones, and any with an urgent receipt (its own, or
    /// for an instance row the legacy one of its id), which is observed or
    /// settled whatever the row's urgency is now; and legacy priority-one
    /// rows, never injected, whose reach a blocked journal needs
    /// (`record_reach`). `None` when the cache belongs to another account.
    fn urgent_candidates(&self, principal: &Principal) -> Option<Vec<(Target, Advisory)>> {
        let state = self.state();
        if state.principal.as_ref() != Some(principal) {
            return None;
        }
        let journal = self.urgent.lock().unwrap_or_else(|p| p.into_inner());
        Some(
            state
                .waiting
                .iter()
                .flat_map(|(target, rows)| rows.iter().map(move |a| (target, a)))
                .filter(|(target, a)| {
                    a.priority_one() || journal.record_for(principal, target, a).is_some()
                })
                .map(|(target, a)| (target.clone(), a.clone()))
                .collect(),
        )
    }

    async fn deliver_human(
        &self,
        delivery: &dyn Delivery,
        principal: Principal,
        candidates: &[(Target, Advisory)],
        epoch: u64,
    ) {
        // A blocked journal's fault is the only way a person learns what to
        // repair: no later status may replace it.
        if self.urgent.lock().unwrap_or_else(|p| p.into_inner()).blocked() {
            return;
        }
        if !self.notifications_enabled() {
            self.urgent.lock().unwrap_or_else(|p| p.into_inner()).status =
                "Urgent system notifications are off.";
            return;
        }
        if !self.enabled() || self.tokens.principal().as_ref() != Some(&principal) {
            return;
        }
        if !delivery.notifications_available() {
            set_standing(
                &mut self.urgent.lock().unwrap_or_else(|p| p.into_inner()),
                PLATFORM_STATUS,
            );
            return;
        }
        if principal.user_id.is_none() {
            set_standing(
                &mut self.urgent.lock().unwrap_or_else(|p| p.into_inner()),
                NO_USER_STATUS,
            );
            return;
        }
        let scope = receipts::Scope::from(&principal);
        let (cached, shown_as_legacy) = {
            let state = self.state();
            let shown: HashSet<String> = candidates
                .iter()
                .filter(|(t, a)| state.shown_as_legacy(t, a))
                .map(|(_, a)| a.key.clone())
                .collect();
            (state.cached(), shown)
        };
        let human = {
            let mut journal = self.urgent.lock().unwrap_or_else(|p| p.into_inner());
            if journal.blocked() {
                return;
            }
            journal.prune(epoch, &cached);
            // By instance key: a promoted or re-created advisory is new.
            let mut seen: HashSet<String> = journal
                .saved
                .humans
                .iter()
                .filter(|b| b.scope == scope)
                .flat_map(|b| b.ids.clone())
                .collect();
            let rows: Vec<&Advisory> = candidates
                .iter()
                .filter(|(t, a)| {
                    a.notify_eligible
                        && !shown_as_legacy.contains(&a.key)
                        && !journal.known_as_legacy(&principal, t, a, &seen)
                        && seen.insert(a.key.clone())
                })
                .map(|(_, a)| a)
                .take(MAX_ROWS)
                .collect();
            if rows.is_empty() {
                if candidates.iter().any(|(_, a)| !a.notify_eligible) {
                    journal.status="System notifications are withheld until alert quality is validated.";
                }
                return;
            }
            // Requested only when an app can show it: nothing is reserved,
            // and the rows stay unseen for a later pass.
            match self.display_permission() {
                None => {
                    debug(format_args!(
                        "no app reported it can show a system notification; none requested"
                    ));
                    return;
                }
                Some(NotificationPermission::Denied) => {
                    set_standing(&mut journal, DENIED_STATUS);
                    return;
                }
                Some(NotificationPermission::Allowed | NotificationPermission::Unknown) => {}
            }
            if journal
                .saved
                .humans
                .iter()
                .filter(|b| b.scope == scope && epoch.saturating_sub(b.at) < HOUR)
                .count()
                >= HUMAN_HOURLY_CAP
            {
                journal.set_hourly_cap_status(principal);
                return;
            }
            let ids = rows.iter().map(|a| a.key.clone()).collect();
            let body = one_line(
                &agent_relay_node::relay::delivery::policy::frame::body(
                    &rows
                        .iter()
                        .map(|a| a.message.as_str())
                        .collect::<Vec<_>>()
                        .join(" · "),
                ),
                MAX_MESSAGE,
            );
            let title = if rows.len() == 1 {
                "Urgent coordination alert".into()
            } else {
                format!("{} urgent coordination alerts", rows.len())
            };
            let before = journal.saved.clone();
            journal.saved.humans.push(HumanBatch {
                scope,
                ids,
                at: epoch,
            });
            (title, body, before)
        };
        if !self.save_urgent().await {
            self.urgent.lock().unwrap_or_else(|p| p.into_inner()).saved = human.2;
            return;
        }
        if self.enabled()
            && self.notifications_enabled()
            && self.tokens.principal().as_ref() == Some(&principal)
        {
            delivery.notify(&human.0, &human.1);
            self.urgent.lock().unwrap_or_else(|p| p.into_inner()).status =
                "System notification requested; OS display is not confirmed.";
        }
    }
}

mod agent;
mod journal;
mod observe;
mod release;

use observe::Held;
pub(super) use observe::Observation;
#[cfg(test)]
pub(super) use release::ACCEPTED_OWNED_FOR;

#[cfg(test)]
mod tests;

impl State {
    /// The keys this process still has cached (waiting or handed out), for
    /// the account the cache belongs to; an instance row's advisory id too,
    /// so the legacy receipt of its id is kept while it is.
    fn cached(&self) -> HashSet<(receipts::Scope, Target, String)> {
        let Some(principal) = self.principal.as_ref() else {
            return HashSet::new();
        };
        let scope = receipts::Scope::from(principal);
        let waiting = self.waiting.iter().flat_map(|(t, rows)| {
            rows.iter()
                .flat_map(|a| [a.key.clone(), a.id.clone()])
                .map(move |key| (t, key))
        });
        let taken = self.taken.iter().flat_map(|(t, rows)| {
            rows.iter()
                .flat_map(|(key, taken)| {
                    let id = taken.instance.as_ref().map(|i| i.id.clone());
                    std::iter::once(key.clone()).chain(id)
                })
                .map(move |key| (t, key))
        });
        waiting
            .chain(taken)
            .map(|(t, id)| (scope.clone(), t.clone(), id))
            .collect()
    }
}
