//! Requesting a system notification for blocking and urgent items, once.
//!
//! The notification goes through the core's notify event, which the apps
//! show as their platform's notification (macOS, Linux, and Windows through
//! the GTK app's `windows::notify`). It says only [`TITLE`] and the
//! requesting agent's name. It is requested only while an app reported in
//! the last [`DISPLAY_REPORT_LIVE`] that it can show one; otherwise the item
//! waits, counted, and is notified once an app can.

use super::*;

/// Every notification's title.
pub const TITLE: &str = "Needs your input";
/// An app's report that it can show notifications counts for this long.
pub const DISPLAY_REPORT_LIVE: Duration = Duration::from_secs(150);
/// The longest agent name a notification carries, in characters.
const MAX_NAME: usize = 64;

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
    /// Requests one; `Err` when it could not be.
    fn notify(&self, title: &str, body: &str) -> Result<(), NotRequested>;
}

/// The core's notify event, to every connected app.
pub struct Local(pub Arc<Core>);

impl Delivery for Local {
    fn notifications_available(&self) -> bool {
        platform_notifies()
    }

    fn notify(&self, title: &str, body: &str) -> Result<(), NotRequested> {
        // No link: the apps open themselves on a notification without one;
        // opening the item itself is the apps' part.
        self.0.hub.notify(title, body, None);
        Ok(())
    }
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

/// The notification's body: the one agent's name, or how many items.
pub(super) fn body(owed: &[&OwnerInboxItem]) -> String {
    match owed {
        [one] => one
            .requester_name
            .as_deref()
            .map(|name| client::bounded(name, MAX_NAME))
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| "An agent".to_string()),
        many => format!("{} requests from your agents", many.len()),
    }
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

    /// Requests one notification for `principal`'s blocking and urgent
    /// items not notified before, recording them first.
    pub(super) fn alert(&self, principal: &Principal, delivery: &dyn Delivery, now: Instant) {
        let display = self.display_at(delivery, now);
        let mut journal = self.journal();
        let mut state = self.state();
        if state.principal.as_ref() != Some(principal) {
            return;
        }
        if let Err(why) = display {
            state.notification_status = why;
            return;
        }
        let scope = journal::Scope::of(principal);
        let owed: Vec<&OwnerInboxItem> = state
            .items
            .iter()
            .filter(|item| alerts(item.severity))
            .filter(|item| !state.alerted.contains(&item.request_id))
            .filter(|item| !journal.contains(&scope, &item.request_id))
            .collect();
        if owed.is_empty() {
            state.notification_status = READY;
            return;
        }
        let ids: Vec<String> = owed.iter().map(|item| item.request_id.clone()).collect();
        let body = body(&owed);
        if journal.record(&scope, &ids, journal::unix_now()).is_err() {
            // Not notified, so nothing is lost: the items stay listed and
            // the next listing tries again.
            state.notification_status = STORE_FAILED;
            return;
        }
        if delivery.notify(TITLE, &body).is_err() {
            journal.unrecord(&scope, &ids);
            debug(format_args!("a notification could not be requested"));
            state.notification_status = FAILED;
            return;
        }
        state.alerted.extend(ids);
        state.notification_status = READY;
        state.revision += 1;
    }
}
