//! Keeping the GUI and service startup registrations together: migrating the
//! old independent registrations once, and repairing the service's
//! registration once per run while Open at login is on.
use super::app::App;
use crate::service::{startup_repair, StartupRepair};

const UNIFIED_STARTUP: &str = "unifiedStartup.v1";

impl App {
    /// Runs once both the GUI startup setting and the service state are
    /// read.
    ///
    /// On upgrade, preserve either existing opt-in: older headless services
    /// deliberately removed the GUI entry. Never disable an enabled service
    /// while repairing those old registrations.
    ///
    /// Then, while Open at login is on, a service that is off, missing or
    /// registered for another copy of the app (moved, or left behind by an
    /// update) is repaired through the same path as choosing Open at login.
    /// At most once per run, whatever the outcome: a failure stays visible
    /// as the notice with its Open at login button and the error, and the
    /// next app start tries again. With Open at login off nothing is
    /// touched. Repairing never stops the running core.
    pub(super) fn reconcile_startup(&self) {
        if self.inner.updating.get() {
            return;
        }
        let read = self.with_state(|state| {
            if state.login_item_wanted.is_pending() {
                return None;
            }
            Some((state.login_item?, state.service_state?))
        });
        let Some((gui, service)) = read else {
            return;
        };
        if self.prefs().get(UNIFIED_STARTUP).and_then(|v| v.as_bool()) != Some(true) {
            // Attempt migration once. A failed attempt stays visible as a
            // mismatch with a repair action, instead of retrying on every read.
            self.startup_choice_made();
            if service.installed && gui != service.enabled {
                self.change_autostart(true);
                return;
            }
        }
        if self.inner.startup_applied.get() {
            return;
        }
        if startup_repair(Some(gui), &service) == StartupRepair::Repair {
            self.change_autostart(true);
        }
    }

    pub(super) fn startup_choice_made(&self) {
        let _ = self
            .inner
            .prefs
            .borrow_mut()
            .set(UNIFIED_STARTUP, true.into());
    }
}
