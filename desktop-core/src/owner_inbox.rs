//! The owner inbox: questions and approval requests that the signed-in
//! person's own agents are waiting on, from the signed-in site's delegation
//! routes (hosted Cloud and self-hosted Control answer alike):
//!
//! ```text
//! GET  /workspaces/{ws}/delegates/inbox?limit=200          -> {items, truncated}
//! POST /workspaces/{ws}/delegates/inbox/questions/{huq_…}  {"answer"}
//! POST /workspaces/{ws}/delegates/approval-requests/{apq_…} {"decision":"approve"|"deny"}
//! ```
//!
//! Every call goes through [`CloudAccess::request`]: `<site>/cloud/api/v1`
//! with the Desktop sign-in session's own bearer, renewed once if the site
//! refuses it (a session it still refuses is forgotten by the account). No
//! other credential is made or kept.
//!
//! A background poller ([`watch`]) lists the inbox of the person signed in,
//! in the active workspace, every [`POLL_EVERY`], backing off on 429, 503
//! and network failures and pausing for [`ROUTE_OFF_BACKOFF`] on 404, 501
//! and a gate-only site. A sign-in the site refuses (401 or 403, for a
//! listing or an action) is not used again: listing waits for a new sign-in.
//! The poller never renews the session: while it is not fresh, listing waits
//! for supervision to renew it; one that cannot be renewed any more is taken
//! as a refused sign-in.
//! Signing out, another person, another site or another workspace clears
//! the items, the count and the pending notifications the moment it is seen,
//! by the poller or by any call of the apps; signing in again as the same
//! person in the same workspace keeps them.
//!
//! A blocking or urgent item raises one system notification of its own,
//! through the core's notify event, with fixed text ([`TITLE`], [`BODY`]):
//! never the agent's name, the question, the actions or the note. Normal
//! items only count. Which
//! items were notified is kept on disk ([`journal`]) so a retry or a restart
//! does not notify again; an item no longer pending is forgotten and listed
//! as withdrawn. Nothing an item says is logged or saved; failures are
//! logged, only when [`DEBUG_VARIABLE`] is set, without bodies.

use crate::contract::coordination::NotificationPermission;
use crate::contract::owner_inbox::{OwnerInboxItem, OwnerInboxSeverity, OwnerInboxState};
use crate::coordination_advisories::Principal;
use agent_relay_node::relay::cloud_session::{segment, CloudAccess, CloudError};
use agent_relay_node::relay::daemon::Core;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

/// Set to log this module's failures (statuses only) to the core's
/// diagnostics.
pub const DEBUG_VARIABLE: &str = "RELAY_DESKTOP_OWNER_INBOX_DEBUG";
/// How often the inbox is listed.
pub const POLL_EVERY: Duration = Duration::from_secs(30);
/// The least time between two listings, however often they are asked for.
pub const MIN_INTERVAL: Duration = Duration::from_secs(2);
/// A failed listing (429, 503, the network) waits this long, doubling to
/// [`BACKOFF_MAX`].
pub const BACKOFF: Duration = Duration::from_secs(60);
pub const BACKOFF_MAX: Duration = Duration::from_secs(15 * 60);
/// The wait after the site refuses the sign-in (401 or 403) or has no inbox
/// for it (404, 501 or gate-only).
pub const ROUTE_OFF_BACKOFF: Duration = Duration::from_secs(10 * 60);
/// A withdrawn id is reported this long.
pub const WITHDRAWN_FOR: Duration = Duration::from_secs(10 * 60);
const MAX_WITHDRAWN: usize = 64;

fn debug(args: std::fmt::Arguments<'_>) {
    if std::env::var_os(DEBUG_VARIABLE).is_some() {
        agent_relay_node::relay::diagnostics::write(format_args!("owner inbox: {args}"));
    }
}

mod actions;
mod alerts;
pub mod client;
pub mod journal;
mod methods;

pub use actions::{CHOICES_UNREADABLE, EXPIRED};
pub use alerts::{link, Delivery, Local, NotRequested, BODY, LINK, TITLE};
pub(crate) use client::InboxAccess;
pub(crate) use methods::call;

/// What the last listing found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Status {
    SignedOut,
    Loading,
    Ready,
    Offline,
    SignInAgain,
    Unavailable,
}

impl Status {
    fn as_str(self) -> &'static str {
        match self {
            Status::SignedOut => "signed_out",
            Status::Loading => "loading",
            Status::Ready => "ready",
            Status::Offline => "offline",
            Status::SignInAgain => "sign_in_again",
            Status::Unavailable => "unavailable",
        }
    }
}

/// What the sign-in's session allows now ([`Inbox::listing_when`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Freshness {
    /// Fresh enough to list with.
    Fresh,
    /// Not fresh, and supervision may still renew it: listing waits.
    Renewing,
    /// It cannot be renewed (it may not be refreshed, or Cloud refused it):
    /// the person must sign in again.
    SignInAgain,
}

struct State {
    /// Whose items these are.
    principal: Option<Principal>,
    status: Status,
    items: Vec<OwnerInboxItem>,
    truncated: bool,
    revision: u64,
    /// Ids whose notification was requested, still listed.
    alerted: HashSet<String>,
    withdrawn: VecDeque<(String, Instant)>,
    notification_status: &'static str,
    /// No listing before this.
    retry_at: Option<Instant>,
    failures: u32,
    last_listed: Option<Instant>,
    /// A listing was asked for and has not run yet (held by
    /// [`MIN_INTERVAL`]).
    forced: bool,
    /// The site refused this sign-in: nothing is listed with it again.
    refused: bool,
    /// Changes whenever an action settles an item or is refused, so a
    /// listing that started before cannot bring the item back.
    epoch: u64,
}

impl State {
    fn new() -> Self {
        State {
            principal: None,
            status: Status::SignedOut,
            items: Vec::new(),
            truncated: false,
            revision: 0,
            alerted: HashSet::new(),
            withdrawn: VecDeque::new(),
            notification_status: alerts::NO_APP,
            retry_at: None,
            failures: 0,
            last_listed: None,
            forced: false,
            refused: false,
            epoch: 0,
        }
    }

    /// Makes the state `current`'s: anything another person, site or
    /// workspace had is dropped at once, its notifications withdrawn. A new
    /// sign-in of the same person in the same workspace keeps the items and
    /// their notifications, and may list again.
    fn belong_to(&mut self, current: Option<&Principal>, now: Instant) {
        if self.principal.as_ref() == current {
            return;
        }
        // An unknown person is nobody's scope: never the one before.
        let same_scope = matches!(
            (self.principal.as_ref(), current),
            (Some(was), Some(next)) if was.user_id.is_some()
                && next.user_id.is_some()
                && journal::Scope::of(was) == journal::Scope::of(next)
        );
        if same_scope {
            if self.status == Status::SignInAgain {
                self.status = Status::Loading;
            }
        } else {
            self.clear(now);
            self.status = if current.is_some() {
                Status::Loading
            } else {
                Status::SignedOut
            };
        }
        self.principal = current.cloned();
        self.epoch += 1;
        self.refused = false;
        self.forced = false;
        self.retry_at = None;
        self.failures = 0;
        self.last_listed = None;
    }

    /// The sign-in cannot be used any more: like a refused one, nothing
    /// listed is kept and nothing more is listed until another sign-in.
    fn sign_in_again(&mut self, now: Instant) {
        self.clear(now);
        self.refused = true;
        self.forced = false;
        self.status = Status::SignInAgain;
    }

    /// Drops every item and withdraws every requested notification.
    fn clear(&mut self, now: Instant) {
        let alerted: Vec<String> = self.alerted.drain().collect();
        self.withdraw(alerted, now);
        if !self.items.is_empty() || self.truncated {
            self.items.clear();
            self.truncated = false;
            self.revision += 1;
        }
    }

    fn withdraw(&mut self, ids: Vec<String>, now: Instant) {
        if ids.is_empty() {
            return;
        }
        for id in ids {
            self.alerted.remove(&id);
            self.withdrawn.retain(|(seen, _)| *seen != id);
            self.withdrawn.push_back((id, now));
        }
        while self.withdrawn.len() > MAX_WITHDRAWN {
            self.withdrawn.pop_front();
        }
        self.revision += 1;
    }

    /// Removes one item that is no longer pending.
    fn settle(&mut self, request_id: &str, now: Instant) {
        let before = self.items.len();
        self.items.retain(|item| item.request_id != request_id);
        if self.items.len() != before {
            self.revision += 1;
        }
        if self.alerted.contains(request_id) {
            self.withdraw(vec![request_id.to_string()], now);
        }
    }

    fn report(&self, now: Instant) -> OwnerInboxState {
        let items = self
            .items
            .iter()
            .map(|item| OwnerInboxItem {
                alerted: self.alerted.contains(&item.request_id),
                ..item.clone()
            })
            .collect::<Vec<_>>();
        OwnerInboxState {
            signed_in: self.principal.is_some(),
            count: u32::try_from(items.len()).unwrap_or(u32::MAX),
            items,
            truncated: self.truncated,
            revision: self.revision,
            status: self.status.as_str().to_string(),
            notification_status: self.notification_status.to_string(),
            withdrawn: self
                .withdrawn
                .iter()
                .filter(|(_, at)| now.duration_since(*at) <= WITHDRAWN_FOR)
                .map(|(id, _)| id.clone())
                .collect(),
        }
    }
}

/// The owner inbox of this build's account.
pub struct Inbox {
    cloud: Weak<dyn InboxAccess>,
    state: Mutex<State>,
    journal: Mutex<journal::Journal>,
    /// What an app last reported it can show, and when.
    display: Mutex<Option<(NotificationPermission, Instant)>>,
    /// Asks the poller to list again now.
    wake: tokio::sync::Notify,
    /// Whether the sign-in's session is fresh enough to list with now, is
    /// being renewed, or cannot be renewed. The poller never renews the
    /// session itself: renewal stays with supervision, which backs off while
    /// Cloud refuses it.
    fresh: Box<dyn Fn() -> Freshness + Send + Sync>,
}

impl Inbox {
    #[cfg(test)]
    pub(crate) fn new(app_data_dir: &Path, cloud: Weak<dyn InboxAccess>) -> Arc<Self> {
        Self::listing_when(app_data_dir, cloud, Box::new(|| Freshness::Fresh))
    }

    /// An inbox that lists only while `fresh` says the session is fresh, and
    /// asks for sign-in again once it says the session cannot be renewed.
    pub(crate) fn listing_when(
        app_data_dir: &Path,
        cloud: Weak<dyn InboxAccess>,
        fresh: Box<dyn Fn() -> Freshness + Send + Sync>,
    ) -> Arc<Self> {
        Arc::new(Inbox {
            cloud,
            state: Mutex::new(State::new()),
            journal: Mutex::new(journal::Journal::load(app_data_dir)),
            display: Mutex::new(None),
            wake: tokio::sync::Notify::new(),
            fresh,
        })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn journal(&self) -> MutexGuard<'_, journal::Journal> {
        self.journal.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Who is signed in now, with the account to call as.
    fn current(&self) -> Option<(Arc<dyn InboxAccess>, Principal)> {
        let cloud = self.cloud.upgrade()?;
        let principal = Principal::of(cloud.as_ref())?;
        Some((cloud, principal))
    }

    /// The inbox as the apps show it, of whoever is signed in now.
    pub fn status(&self) -> OwnerInboxState {
        self.status_at(Instant::now())
    }

    pub(crate) fn status_at(&self, now: Instant) -> OwnerInboxState {
        let current = self.current().map(|(_, principal)| principal);
        let mut state = self.state();
        state.belong_to(current.as_ref(), now);
        state.report(now)
    }

    /// Lists the inbox if it is due (or `forced`), and requests the
    /// notifications that are owed. Answers how long to wait for the next.
    pub async fn tick(&self, delivery: &dyn Delivery, now: Instant, forced: bool) -> Duration {
        let Some((cloud, principal)) = self.current() else {
            self.state().belong_to(None, now);
            return POLL_EVERY;
        };
        match (self.fresh)() {
            Freshness::Fresh => {}
            Freshness::Renewing => {
                // Waits for supervision to renew the session; a listing asked
                // for stays asked for.
                let mut state = self.state();
                state.belong_to(Some(&principal), now);
                state.forced |= forced;
                return MIN_INTERVAL;
            }
            Freshness::SignInAgain => {
                // As a refused sign-in: only another sign-in lists again.
                let mut state = self.state();
                state.belong_to(Some(&principal), now);
                if !state.refused {
                    debug(format_args!("the session cannot be renewed"));
                    state.sign_in_again(now);
                }
                return POLL_EVERY;
            }
        }
        let epoch = match self.due(&principal, now, forced) {
            Ok(epoch) => epoch,
            Err(wait) => return wait,
        };
        let answer = cloud
            .request("GET", client::list_path(&principal.workspace_id), None)
            .await;
        // The sign-in may have changed while the request ran: what it
        // answered then belongs to nobody now.
        if self.current().map(|(_, p)| p).as_ref() != Some(&principal) {
            return MIN_INTERVAL;
        }
        let wait = match answer.as_ref().map(client::listing) {
            Ok(Some(listing)) => {
                if self.listed(&principal, epoch, listing, now) {
                    POLL_EVERY
                } else {
                    MIN_INTERVAL
                }
            }
            Ok(None) => self.failed(&principal, epoch, &CloudError::Unreachable, now),
            Err(error) => self.failed(&principal, epoch, error, now),
        };
        self.alert(&principal, delivery, now);
        wait
    }

    /// `Ok` with the action epoch when a listing is due now; else how long
    /// until one is. A listing asked for (`forced`) stays asked for until it
    /// runs, however long [`MIN_INTERVAL`] holds it.
    fn due(&self, principal: &Principal, now: Instant, forced: bool) -> Result<u64, Duration> {
        let mut state = self.state();
        state.belong_to(Some(principal), now);
        if state.refused {
            // Only another sign-in lists again; `belong_to` sees it.
            return Err(POLL_EVERY);
        }
        state.forced |= forced;
        if let Some(last) = state.last_listed {
            let since = now.duration_since(last);
            if since < MIN_INTERVAL {
                return Err(MIN_INTERVAL - since);
            }
            if !state.forced && since < POLL_EVERY {
                return Err(POLL_EVERY - since);
            }
        }
        if let Some(retry_at) = state.retry_at.filter(|at| *at > now) {
            return Err(retry_at - now);
        }
        state.forced = false;
        Ok(state.epoch)
    }

    /// Whether `principal` is the person signed in now, checked against the
    /// live sign-in under the state lock: the state is made the live
    /// sign-in's first, so a switch is seen even if no call saw it yet.
    fn signed_in_now(&self, state: &mut State, principal: &Principal, now: Instant) -> bool {
        let live = self.current().map(|(_, p)| p);
        state.belong_to(live.as_ref(), now);
        state.principal.as_ref() == Some(principal)
    }

    /// Whether `listing`, asked for at `epoch`, is still `principal`'s to
    /// show: not after another sign-in, a refusal, or an action that
    /// settled an item since it was asked for.
    fn current_listing(
        &self,
        state: &mut State,
        principal: &Principal,
        epoch: u64,
        now: Instant,
    ) -> bool {
        self.signed_in_now(state, principal, now) && state.epoch == epoch && !state.refused
    }

    /// Takes a listing; `false` when it was stale and dropped.
    fn listed(
        &self,
        principal: &Principal,
        epoch: u64,
        listing: client::Listing,
        now: Instant,
    ) -> bool {
        let scope = journal::Scope::of(principal);
        let pending: HashSet<&str> = listing
            .items
            .iter()
            .map(|item| item.request_id.as_str())
            .collect();
        let mut journal = self.journal();
        let mut state = self.state();
        if !self.current_listing(&mut state, principal, epoch, now) {
            return false;
        }
        // Only a complete listing says an item is gone.
        let gone = if listing.truncated {
            Vec::new()
        } else {
            journal.forget_except(&scope, &pending)
        };
        let mut withdrawn: Vec<String> = state
            .alerted
            .iter()
            .filter(|id| !listing.truncated && !pending.contains(id.as_str()))
            .cloned()
            .collect();
        withdrawn.extend(gone);
        state.withdraw(withdrawn, now);
        for item in &listing.items {
            if journal.contains(&scope, &item.request_id) {
                state.alerted.insert(item.request_id.clone());
            }
        }
        drop(journal);
        if state.items != listing.items || state.truncated != listing.truncated {
            state.items = listing.items;
            state.truncated = listing.truncated;
            state.revision += 1;
        }
        state.status = Status::Ready;
        state.failures = 0;
        state.retry_at = None;
        state.last_listed = Some(now);
        true
    }

    fn failed(
        &self,
        principal: &Principal,
        epoch: u64,
        error: &CloudError,
        now: Instant,
    ) -> Duration {
        let mut state = self.state();
        if !self.current_listing(&mut state, principal, epoch, now) {
            return MIN_INTERVAL;
        }
        state.last_listed = Some(now);
        let (status, wait) = match error {
            CloudError::SignedOut => (Status::SignedOut, POLL_EVERY),
            CloudError::Rejected
            | CloudError::Status {
                status: 401 | 403, ..
            } => (Status::SignInAgain, ROUTE_OFF_BACKOFF),
            CloudError::GateOnly { .. } => (Status::Unavailable, ROUTE_OFF_BACKOFF),
            CloudError::Status {
                status: 404 | 501, ..
            } => (Status::Unavailable, ROUTE_OFF_BACKOFF),
            CloudError::Status { .. } | CloudError::Unreachable | CloudError::AccessBlocked(_) => {
                state.failures = state.failures.saturating_add(1);
                let doubled = BACKOFF.saturating_mul(1 << state.failures.min(5).saturating_sub(1));
                (Status::Offline, doubled.min(BACKOFF_MAX))
            }
        };
        debug(format_args!("listing failed: {}", kind_of(error)));
        // Refused or switched off: what was listed may not be this
        // person's to see any more.
        if status != Status::Offline {
            state.clear(now);
        }
        // Refused: nothing more is listed with this sign-in.
        state.refused = status == Status::SignInAgain;
        state.status = status;
        state.retry_at = Some(now + wait);
        wait
    }

    /// What an app reported it can show; the existing
    /// `coordination_advisories.notifications.display` report is passed on.
    pub fn report_display(&self, permission: NotificationPermission) {
        self.report_display_at(permission, Instant::now());
    }

    pub(crate) fn report_display_at(&self, permission: NotificationPermission, at: Instant) {
        *self.display.lock().unwrap_or_else(|p| p.into_inner()) = Some((permission, at));
        self.wake.notify_one();
    }
}

/// A failure's kind, for the debug log: never a body or a message.
fn kind_of(error: &CloudError) -> String {
    match error {
        CloudError::SignedOut => "signed out".into(),
        CloudError::Rejected => "401".into(),
        CloudError::GateOnly { .. } => "gate-only".into(),
        CloudError::Status { status, .. } => status.to_string(),
        CloudError::Unreachable => "unreachable".into(),
        CloudError::AccessBlocked(_) => "access blocked".into(),
    }
}

/// Lists the inbox until the daemon stops: every [`POLL_EVERY`], sooner
/// when an app acts or reports, later while backing off.
pub(crate) async fn watch(core: Arc<Core>, inbox: Arc<Inbox>) {
    let delivery = Local(core);
    let mut forced = true;
    loop {
        let wait = inbox.tick(&delivery, Instant::now(), forced).await;
        forced = tokio::select! {
            () = tokio::time::sleep(wait) => false,
            () = inbox.wake.notified() => true,
        };
    }
}

/// This build's owner inbox, over the account's own sign-in, listing only
/// while `fresh` says its session is fresh.
pub(crate) fn for_account(
    config: &agent_relay_node::relay::daemon::Config,
    cloud: Weak<dyn InboxAccess>,
    fresh: Box<dyn Fn() -> Freshness + Send + Sync>,
) -> Arc<Inbox> {
    Inbox::listing_when(&config.app_data_dir, cloud, fresh)
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod choice_tests;
