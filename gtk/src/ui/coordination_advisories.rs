//! Whether sessions are shown teammates' overlapping work as their turn
//! ends. desktop-core keeps it (`coordination_advisories.*`), off by
//! default. The Mac's row of the same name matches it.

use super::app::App;
use super::settings_page::{pending_toggle_row, switch_accessory, toggle_switch};
use super::state::State;
use super::widgets::{settings_divider, settings_row, text, LabelStyle};
use crate::models::{
    COORDINATION_ADVISORIES_DETAIL, COORDINATION_ADVISORIES_TITLE,
    COORDINATION_NOTIFICATIONS_DETAIL, COORDINATION_NOTIFICATIONS_TITLE,
};
use agent_relay_desktop_core::contract::coordination::{
    CoordinationAdvisoriesParams, CoordinationAdvisoriesState,
    CoordinationNotificationsDisplayParams, NotificationPermission,
};
use agent_relay_desktop_core::contract::method;
use agent_relay_node::relay::contract::NoParams;
use gtk::prelude::*;
use gtk4 as gtk;

/// Poll ticks between reports of what the OS lets this app show: 30 s of
/// the app's 5 s poll.
const NOTIFICATION_DISPLAY_TICKS: u32 = 6;
pub(super) const COORDINATION_STATUS_READ: &str = "coordination_advisories";

impl State {
    /// A pre-login read can belong to a snapshot that already knows the person.
    fn coordination_scope(&self) -> (u64, bool) {
        (self.request_identity_revision, self.connected())
    }

    fn coordination_toggle_pending(&self) -> bool {
        self.coordination_advisories_wanted.is_pending()
            || self.coordination_notifications_wanted.is_pending()
    }

    fn apply_coordination_state(&mut self, state: CoordinationAdvisoriesState) -> bool {
        let changed = self.coordination_advisories != Some(state.enabled)
            || self.coordination_notifications != Some(state.notifications_enabled)
            || self.coordination_notification_status.as_deref()
                != Some(state.notification_status.as_str());
        self.coordination_advisories = Some(state.enabled);
        self.coordination_notifications = Some(state.notifications_enabled);
        self.coordination_notification_status = Some(state.notification_status);
        changed
    }
}

impl App {
    /// Reads the setting; a core built without an account never answers,
    /// and the row stays hidden.
    pub(super) fn load_coordination_advisories(&self) {
        let scope = self.with_state(State::coordination_scope);
        self.once::<method::CoordinationAdvisoriesStatus>(
            COORDINATION_STATUS_READ,
            NoParams {},
            App::load_coordination_advisories,
            move |app, result| {
                if app.with_state(State::coordination_scope) != scope {
                    return;
                }
                if let Ok(state) = result {
                    app.refresh_coordination_state(state);
                    app.report_notification_display();
                }
            },
        );
    }

    /// Tells the core what the OS lets this app show, so it requests an
    /// urgent system notification only while an app can show it. Sent on
    /// connect and on the poll timer, well inside the core's 150 s window.
    /// The answer is for the account view that sent the report, as on the
    /// Mac: one that arrives after a sign-out or a reconnect is dropped, so
    /// it never replaces the next account's status line.
    pub(super) fn report_notification_display(&self) {
        if !self.with_state(|s| s.connected() && s.coordination_advisories.is_some()) {
            return;
        }
        let scope = self.with_state(State::coordination_scope);
        self.view_call::<method::CoordinationNotificationsDisplay>(
            CoordinationNotificationsDisplayParams {
                permission: notification_permission(),
            },
            move |app, result| {
                if app.with_state(State::coordination_scope) != scope {
                    return;
                }
                if let Ok(state) = result {
                    app.refresh_coordination_state(state);
                }
            },
        );
    }

    /// The poll's share: every 30 s ([`NOTIFICATION_DISPLAY_TICKS`] ticks),
    /// visible or not, since the core requests an urgent system
    /// notification only while an app reported in the last 150 s.
    pub(super) fn notification_display_tick(&self, ticks: u32) {
        if ticks % NOTIFICATION_DISPLAY_TICKS == 0 {
            self.report_notification_display();
        }
    }

    /// Reads cannot replace the confirmed settings while a save is pending.
    fn refresh_coordination_state(&self, state: CoordinationAdvisoriesState) {
        let changed = self.update_state(|s| {
            !s.coordination_toggle_pending() && s.apply_coordination_state(state)
        });
        if changed {
            self.settings_changed();
        }
    }

    pub(super) fn append_coordination_advisories_row(&self, group: &gtk::Box) {
        let Some((enabled, pending)) = self.with_state(|state| {
            let confirmed = state.coordination_advisories?;
            Some((
                state.coordination_advisories_wanted.shown(confirmed),
                state.coordination_advisories_wanted.is_pending(),
            ))
        }) else {
            return;
        };
        let weak = self.downgrade();
        settings_divider(group, 62);
        group.append(&pending_toggle_row(
            COORDINATION_ADVISORIES_TITLE,
            COORDINATION_ADVISORIES_DETAIL,
            "system-users-symbolic",
            enabled,
            !pending && !self.with_state(|s| s.coordination_notifications_wanted.is_pending()),
            pending,
            move |enabled| {
                if let Some(app) = weak.upgrade().filter(|app| !app.inner.updating.get()) {
                    app.change_coordination_advisories(enabled);
                }
            },
        ));
        self.append_coordination_notifications_row(group);
    }

    fn append_coordination_notifications_row(&self, group: &gtk::Box) {
        let Some((enabled, pending, available, status)) = self.with_state(|s| {
            Some((
                s.coordination_notifications_wanted
                    .shown(s.coordination_notifications?),
                s.coordination_notifications_wanted.is_pending(),
                s.coordination_advisories == Some(true)
                    && !s.coordination_advisories_wanted.is_pending(),
                s.coordination_notification_status.clone(),
            ))
        }) else {
            return;
        };
        // The status is its own line under the detail, as on the Mac.
        let extra: Vec<gtk::Widget> = status
            .filter(|s| !s.is_empty())
            .map(|s| text(&s, &["secondary", "caption"]).wrapped().upcast())
            .into_iter()
            .collect();
        let weak = self.downgrade();
        let switch = toggle_switch(
            COORDINATION_NOTIFICATIONS_TITLE,
            enabled,
            available && !pending,
            move |enabled| {
                if let Some(app) = weak.upgrade().filter(|app| !app.inner.updating.get()) {
                    app.change_coordination_notifications(enabled);
                }
            },
        );
        settings_divider(group, 62);
        group.append(
            &settings_row(
                COORDINATION_NOTIFICATIONS_TITLE,
                COORDINATION_NOTIFICATIONS_DETAIL,
                "notifications-symbolic",
                Some(&switch_accessory(&switch, pending)),
                &extra,
            )
            .0,
        );
    }

    fn change_coordination_notifications(&self, enabled: bool) {
        let (scope, token) = self.update_state(|s| {
            s.settings_error = None;
            (
                s.coordination_scope(),
                s.coordination_notifications_wanted.begin(enabled),
            )
        });
        self.render_settings();
        self.view_call::<method::CoordinationNotificationsSet>(
            CoordinationAdvisoriesParams { enabled },
            move |app, result| {
                let latest = app.update_state(|s| {
                    if s.coordination_scope() != scope
                        || !s.coordination_notifications_wanted.finish(token)
                    {
                        return false;
                    }
                    match result {
                        Ok(saved) => {
                            s.apply_coordination_state(saved);
                        }
                        Err(error) => {
                            s.settings_error = Some(format!(
                                "Agent Relay could not change urgent system notifications: {}",
                                error.message
                            ));
                        }
                    }
                    true
                });
                if latest {
                    app.settings_changed();
                }
            },
        );
    }

    /// The choice shows at once; the last click wins, and only its failure
    /// reverts and shows in the pane's banner.
    fn change_coordination_advisories(&self, enabled: bool) {
        let (scope, token) = self.update_state(|state| {
            state.settings_error = None;
            (
                state.coordination_scope(),
                state.coordination_advisories_wanted.begin(enabled),
            )
        });
        self.render_settings();
        self.view_call::<method::CoordinationAdvisoriesSet>(
            CoordinationAdvisoriesParams { enabled },
            move |app, result| {
                let latest = app.update_state(|state| {
                    if state.coordination_scope() != scope
                        || !state.coordination_advisories_wanted.finish(token)
                    {
                        return false;
                    }
                    match result {
                        Ok(saved) => {
                            state.apply_coordination_state(saved);
                        }
                        Err(error) => {
                            state.settings_error = Some(format!(
                                "Agent Relay could not change the turn-end notes setting: {}",
                                error.message
                            ));
                        }
                    }
                    true
                });
                if latest {
                    app.settings_changed();
                }
            },
        );
    }
}

/// What the OS lets this app show. Linux: the desktop decides and there is
/// nothing to read, so `unknown`.
#[cfg(not(windows))]
fn notification_permission() -> NotificationPermission {
    NotificationPermission::Unknown
}

/// Windows: the toast notifier in use (tauri-winrt-notification) exposes
/// no read of the toast setting, and reading it otherwise needs a new
/// dependency, so `unknown`.
#[cfg(windows)]
fn notification_permission() -> NotificationPermission {
    NotificationPermission::Unknown
}
