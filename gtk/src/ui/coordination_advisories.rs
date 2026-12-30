//! Whether sessions are shown teammates' overlapping work as their turn
//! ends. desktop-core keeps it (`coordination_advisories.*`), off by
//! default. The Mac's row of the same name matches it.

use super::app::App;
use super::settings_page::{switch_accessory, toggle_switch};
use super::state::State;
use super::widgets::{notice, settings_divider, settings_row, text, LabelStyle, Tone};
use crate::models::{
    PendingValue, COORDINATION_ADVISORIES_DETAIL, COORDINATION_ADVISORIES_TITLE,
    COORDINATION_NOTIFICATIONS_DETAIL, COORDINATION_NOTIFICATIONS_TITLE,
};
use agent_relay_desktop_core::contract::coordination::{
    CoordinationAdvisoriesParams, CoordinationAdvisoriesState,
    CoordinationNotificationsDisplayParams, NotificationPermission,
};
use agent_relay_desktop_core::contract::method;
use agent_relay_node::relay::contract::Method;
use agent_relay_node::relay::contract::NoParams;
use gtk::prelude::*;
use gtk4 as gtk;

/// Poll ticks between reports of what the OS lets this app show: 30 s of
/// the app's 5 s poll.
const NOTIFICATION_DISPLAY_TICKS: u32 = 6;
pub(super) const COORDINATION_STATUS_READ: &str = "coordination_advisories";

#[derive(Clone, Copy, PartialEq, Eq)]
struct CoordinationScope {
    generation: u64,
    identity: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct CoordinationSample {
    scope: CoordinationScope,
    write_revision: u64,
}

impl State {
    fn coordination_scope(&self) -> Option<CoordinationScope> {
        (self.coordination_ready && self.connected()).then_some(CoordinationScope {
            generation: self.generation,
            identity: self.request_identity_revision,
        })
    }

    fn coordination_sample(&self) -> Option<CoordinationSample> {
        if self.coordination_advisories_wanted.is_pending()
            || self.coordination_notifications_wanted.is_pending()
        {
            return None;
        }
        Some(CoordinationSample {
            scope: self.coordination_scope()?,
            write_revision: self.coordination_read_revision,
        })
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
    /// Read only after the event connection has identified its account.
    pub(super) fn load_coordination_advisories(&self) {
        let Some(sample) = self.with_state(State::coordination_sample) else {
            return;
        };
        self.once::<method::CoordinationAdvisoriesStatus>(
            COORDINATION_STATUS_READ,
            NoParams {},
            App::load_coordination_advisories,
            move |app, result| {
                if let Ok(state) = result {
                    if app.apply_coordination_sample(sample, state) {
                        app.report_notification_display();
                    }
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
        if !self
            .with_state(|s| s.coordination_scope().is_some() && s.coordination_advisories.is_some())
        {
            return;
        }
        // Heartbeats continue while a save is pending. These reports cannot
        // supply a sample, and an earlier sample cannot cross the save.
        let sample = self.with_state(State::coordination_sample);
        let calls = &self.inner.coordination_display_calls;
        calls.set(calls.get() + 1);
        self.call::<method::CoordinationNotificationsDisplay>(
            CoordinationNotificationsDisplayParams {
                permission: notification_permission(),
            },
            move |app, result| {
                let calls = &app.inner.coordination_display_calls;
                calls.set(calls.get() - 1);
                if let (Some(sample), Ok(state)) = (sample, result) {
                    app.apply_coordination_sample(sample, state);
                }
            },
        );
    }

    /// The poll's share: every 30 s ([`NOTIFICATION_DISPLAY_TICKS`] ticks),
    /// visible or not, since the core requests an urgent system
    /// notification only while an app reported in the last 150 s.
    pub(super) fn notification_display_tick(&self, ticks: u32) {
        if ticks % NOTIFICATION_DISPLAY_TICKS == 0 {
            if self.with_state(|s| s.coordination_advisories.is_some()) {
                self.report_notification_display();
            } else {
                self.load_coordination_advisories();
            }
        }
    }

    fn apply_coordination_sample(
        &self,
        sample: CoordinationSample,
        state: CoordinationAdvisoriesState,
    ) -> bool {
        if self.with_state(State::coordination_sample) != Some(sample) {
            return false;
        }
        if self.update_state(|s| s.apply_coordination_state(state)) {
            self.settings_changed();
        }
        true
    }

    pub(super) fn append_coordination_advisories_row(&self, group: &gtk::Box) {
        let Some((enabled, pending, locked, error)) = self.with_state(|state| {
            let confirmed = state.coordination_advisories?;
            Some((
                state.coordination_advisories_wanted.shown(confirmed),
                state.coordination_advisories_wanted.is_pending(),
                state.coordination_write_in_flight,
                state.coordination_advisories_error.clone(),
            ))
        }) else {
            return;
        };
        let extra: Vec<_> = error
            .iter()
            .map(|error| notice(error, Tone::Error))
            .collect();
        let weak = self.downgrade();
        let switch = toggle_switch(
            COORDINATION_ADVISORIES_TITLE,
            enabled,
            !locked,
            move |enabled| {
                if let Some(app) = weak.upgrade().filter(|app| !app.inner.updating.get()) {
                    app.change_coordination_advisories(enabled);
                }
            },
        );
        settings_divider(group, 62);
        group.append(
            &settings_row(
                COORDINATION_ADVISORIES_TITLE,
                COORDINATION_ADVISORIES_DETAIL,
                "system-users-symbolic",
                Some(&switch_accessory(&switch, pending)),
                &extra,
            )
            .0,
        );
        self.append_coordination_notifications_row(group);
    }

    fn append_coordination_notifications_row(&self, group: &gtk::Box) {
        let Some((enabled, pending, available, status, error)) = self.with_state(|s| {
            Some((
                s.coordination_notifications_wanted
                    .shown(s.coordination_notifications?),
                s.coordination_notifications_wanted.is_pending(),
                s.coordination_advisories == Some(true) && !s.coordination_write_in_flight,
                s.coordination_notification_status.clone(),
                s.coordination_notifications_error.clone(),
            ))
        }) else {
            return;
        };
        // The status is its own line under the detail, as on the Mac.
        let extra = match error {
            Some(error) => vec![notice(&error, Tone::Error)],
            None => status
                .filter(|s| !s.is_empty())
                .map(|s| text(&s, &["secondary", "caption"]).wrapped().upcast())
                .into_iter()
                .collect(),
        };
        let weak = self.downgrade();
        let switch = toggle_switch(
            COORDINATION_NOTIFICATIONS_TITLE,
            enabled,
            available,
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
        if !self.with_state(|s| {
            s.coordination_advisories == Some(true) && s.coordination_notifications.is_some()
        }) {
            return;
        }
        self.change_coordination_setting::<method::CoordinationNotificationsSet>(enabled, |s| {
            (
                &mut s.coordination_notifications_wanted,
                &mut s.coordination_notifications_error,
            )
        });
    }

    fn change_coordination_advisories(&self, enabled: bool) {
        self.change_coordination_setting::<method::CoordinationAdvisoriesSet>(enabled, |s| {
            (
                &mut s.coordination_advisories_wanted,
                &mut s.coordination_advisories_error,
            )
        });
    }

    fn change_coordination_setting<M>(
        &self,
        enabled: bool,
        fields: fn(&mut State) -> (&mut PendingValue<bool>, &mut Option<String>),
    ) where
        M: Method<Params = CoordinationAdvisoriesParams, Result = CoordinationAdvisoriesState>
            + 'static,
    {
        let Some((scope, token)) = self.update_state(|s| {
            let scope = s.coordination_scope()?;
            if s.coordination_write_in_flight || s.coordination_advisories.is_none() {
                return None;
            }
            s.coordination_write_in_flight = true;
            s.coordination_read_revision = s.coordination_read_revision.wrapping_add(1);
            let (wanted, error) = fields(s);
            *error = None;
            Some((scope, wanted.begin(enabled)))
        }) else {
            return;
        };
        self.render_settings();
        // The write lock survives view retirement. Its callback always
        // releases it, even when the reply no longer belongs to the view.
        self.call::<M>(
            CoordinationAdvisoriesParams { enabled },
            move |app, result| {
                app.update_state(|s| {
                    s.coordination_write_in_flight = false;
                    s.coordination_read_revision = s.coordination_read_revision.wrapping_add(1);
                    if s.coordination_scope() != Some(scope) {
                        return;
                    }
                    let (wanted, error) = fields(s);
                    if !wanted.finish(token) {
                        return;
                    }
                    match result {
                        Ok(saved) => {
                            s.apply_coordination_state(saved);
                        }
                        Err(failure) => *error = Some(failure.message),
                    }
                });
                app.settings_changed();
                app.load_coordination_advisories();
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
