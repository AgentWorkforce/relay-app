//! Requesting a system notification for each blocking and urgent item,
//! once.
//!
//! The notification goes through the core's notify event, which the apps
//! show as their platform's notification (macOS, Linux, and Windows through
//! the GTK app's `windows::notify`), lock screen included. It says only
//! [`TITLE`] and [`BODY`], the same for every item: no agent's name, no
//! question, action or note. It is requested only while an app reported in
//! the last [`DISPLAY_REPORT_LIVE`] that it can show one; otherwise the item
//! waits, counted, and is notified once an app can. Its link is
//! [`LINK`] and the item's id, which only says which item to open: the apps
//! open their inbox on it when the notification is clicked.

use super::*;

/// Every notification's title.
pub const TITLE: &str = "Needs your input";
/// Every notification's body.
pub const BODY: &str = "An agent is waiting for you in Agent Relay.";
/// Every notification's link is this and the item's id. It is the apps'
/// own: never a web link, so no browser opens it.
pub const LINK: &str = "agent-relay-owner-inbox:";
/// An app's report that it can show notifications counts for this long.
pub const DISPLAY_REPORT_LIVE: Duration = Duration::from_secs(150);
/// Bound a newly discovered backlog; later polls deliver the remaining items.
pub(super) const MAX_PER_POLL: usize = 3;

pub(super) const READY: &str = "ready";
pub(super) const NO_APP: &str = "no_app";
pub(super) const DENIED: &str = "denied";
pub(super) const UNSUPPORTED: &str = "unsupported";
pub(super) const STORE_FAILED: &str = "store_failed";
pub(super) const FAILED: &str = "failed";

/// A notification could not be requested.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotRequested;

/// Where a notification is requested.
pub trait Delivery: Send + Sync {
    /// Whether this platform shows the core's notifications at all.
    fn notifications_available(&self) -> bool;
    /// Requests one that opens `request_id` when clicked; `Err` when it
    /// could not be.
    fn notify(&self, title: &str, body: &str, request_id: &str) -> Result<(), NotRequested>;
}

/// The core's notify event, to every connected app.
pub struct Local(pub Arc<Core>);

impl Delivery for Local {
    fn notifications_available(&self) -> bool {
        platform_notifies()
    }

    fn notify(&self, title: &str, body: &str, request_id: &str) -> Result<(), NotRequested> {
        self.0.hub.notify(title, body, Some(&link(request_id)));
        Ok(())
    }
}

/// The link that opens `request_id` in the apps' inbox.
pub fn link(request_id: &str) -> String {
    format!("{LINK}{request_id}")
}

/// The platforms whose apps show the core's notifications.
fn platform_notifies() -> bool {
    cfg!(any(target_os = "macos", target_os = "linux", windows))
}

/// Whether `item` raises a notification.
pub fn alerts(severity: OwnerInboxSeverity) -> bool {
    matches!(
        severity,
        OwnerInboxSeverity::Blocking | OwnerInboxSeverity::Urgent
    )
}

impl Inbox {
    /// Whether an app can show a notification now, or why not.
    fn display_at(&self, delivery: &dyn Delivery, now: Instant) -> Result<(), &'static str> {
        if !delivery.notifications_available() {
            return Err(UNSUPPORTED);
        }
        let report = *self.display.lock().unwrap_or_else(|p| p.into_inner());
        match report {
            Some((_, at)) if now.saturating_duration_since(at) > DISPLAY_REPORT_LIVE => Err(NO_APP),
            Some((NotificationPermission::Denied, _)) => Err(DENIED),
            Some(_) => Ok(()),
            None => Err(NO_APP),
        }
    }

    /// Requests a notification for each of `principal`'s blocking and
    /// urgent items not notified before, recording each first.
    pub(super) fn alert(&self, principal: &Principal, delivery: &dyn Delivery, now: Instant) {
        let display = self.display_at(delivery, now);
        let mut journal = self.journal();
        let mut state = self.state();
        if !self.signed_in_now(&mut state, principal, now) {
            return;
        }
        if let Err(why) = display {
            state.notification_status = why;
            return;
        }
        let scope = journal::Scope::of(principal);
        let owed: Vec<String> = state
            .items
            .iter()
            .filter(|item| alerts(item.severity))
            .filter(|item| !state.alerted.contains(&item.request_id))
            .filter(|item| !journal.contains(&scope, &item.request_id))
            .map(|item| item.request_id.clone())
            .take(MAX_PER_POLL)
            .collect();
        state.notification_status = READY;
        let epoch = state.epoch;
        // One durable reservation for the bounded batch, without holding the
        // state lock during file I/O. Recheck the live person and action epoch
        // before delivering anything reserved here.
        drop(state);
        if owed.is_empty() {
            return;
        }
        if journal.record(&scope, &owed, journal::unix_now()).is_err() {
            let mut state = self.state();
            if self.current_listing(&mut state, principal, epoch, now) {
                state.notification_status = STORE_FAILED;
            }
            return;
        }
        let mut state = self.state();
        if !self.current_listing(&mut state, principal, epoch, now) {
            drop(state);
            journal.unrecord(&scope, &owed);
            return;
        }
        for (index, id) in owed.iter().enumerate() {
            if delivery.notify(TITLE, BODY, id).is_err() {
                state.notification_status = FAILED;
                drop(state);
                // Failed and unattempted deliveries remain owed next poll.
                journal.unrecord(&scope, &owed[index..]);
                debug(format_args!("a notification could not be requested"));
                return;
            }
            state.alerted.insert(id.clone());
            state.revision += 1;
        }
    }
}
