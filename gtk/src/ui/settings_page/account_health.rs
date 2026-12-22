//! Account's sign-in health row, in its Workspace section.

use super::*;
use crate::models::{ACCOUNT_CHECKING, ACCOUNT_CHECK_NOW, ACCOUNT_HEALTH_NOTE};

impl App {
    /// The sign-in's health: its state, what is wrong when something is,
    /// Check now, and Sign in again when needed. The Mac's `AccountHealthRow`.
    pub(super) fn account_health_row(&self) -> gtk::Box {
        let (account, checking, error, core_connected) = self.with_state(|state| {
            (
                state.account(),
                state.checking_account_health,
                state.account_health_error.clone(),
                state.core_connected,
            )
        });
        let (label, detail, healthy) = crate::ui::state::account_health(&account);
        let row = hbox(14, &["settings-row"]);
        widgets::pad(&row, 12, Some(16), None);
        let words = vbox(2, &[]);
        words.set_hexpand(true);
        words.set_valign(gtk::Align::Center);
        let status = hbox(6, &[]);
        let dot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        widgets::add_classes(
            &dot,
            &[
                "dot",
                if healthy && error.is_none() && !checking {
                    "dot-green"
                } else {
                    "dot-orange"
                },
            ],
        );
        dot.set_valign(gtk::Align::Center);
        status.append(&dot);
        status.append(&text(
            if checking {
                "Checking sign-in"
            } else if error.is_some() {
                "Health check failed"
            } else {
                label
            },
            &["settings-row-title"],
        ));
        words.append(&status);
        words.append(
            &text(
                if checking {
                    "Checking your account and workspace access."
                } else if let Some(error) = error.as_deref() {
                    error
                } else if healthy {
                    ACCOUNT_HEALTH_NOTE
                } else {
                    &detail
                },
                &["settings-row-detail"],
            )
            .wrapped(),
        );
        if let Some(error) = self.with_state(|state| state.sign_in_error.clone()) {
            words.append(&text(&error, &["warn"]).wrapped());
        }
        row.append(&words);
        let actions = hbox(8, &[]);
        actions.set_valign(gtk::Align::Center);
        if account.auth_health.as_deref() == Some("sign_in_required") {
            let renew = button("Sign in again", &["primary"], self.on(App::renew_sign_in));
            renew.set_sensitive(!self.with_state(|state| state.renew_requested));
            actions.append(&renew);
        }
        let check = button(
            if checking {
                ACCOUNT_CHECKING
            } else {
                ACCOUNT_CHECK_NOW
            },
            &[],
            self.on(App::check_account_health),
        );
        check.set_sensitive(core_connected && !checking);
        actions.append(&check);
        row.append(&actions);
        row
    }

    pub fn check_account_health(&self) {
        let start = self.update_state(|state| {
            if !state.core_connected || state.checking_account_health {
                return false;
            }
            state.checking_account_health = true;
            state.account_health_error = None;
            true
        });
        if !start {
            return;
        }
        self.relay_changed();
        self.render_settings();
        let identity = self.with_state(|state| state.request_identity_revision);
        self.call::<agent_relay_desktop_core::contract::method::AccountStatus>(NoParams {}, move |app, result| {
            app.update_state(|state| {
                state.checking_account_health = false;
                if state.request_identity_revision != identity {
                    return;
                }
                match result {
                    Ok(report) => {
                        if let Some(snapshot) = state.snapshot.as_mut() {
                            snapshot.account = report.account;
                        }
                    }
                    Err(error) => state.account_health_error = Some(error.message),
                }
            });
            app.relay_changed();
            app.render_settings();
        });
    }
}
