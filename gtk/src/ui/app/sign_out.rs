//! Signing out: switching workspace or logging out, each confirmed first,
//! then the core's `account.sign_out`. The disconnect screen stays until the
//! snapshot no longer shows the account.

use super::*;

impl App {
    pub fn confirm_workspace_sign_out(&self) {
        if self.with_state(|state| state.busy || state.signing_out) {
            return;
        }
        let name = self.with_state(|state| state.workspace_name());
        let answer = self.confirm(Confirmation::new(
            "Sign out to switch workspace?",
            &format!("Uploads stop and stay tied to {name}. Sign back in to that workspace to resume without uploading existing history again."),
            "Sign out",
        ).destructive());
        let weak = self.downgrade();
        glib::spawn_future_local(async move {
            if answer.await {
                if let Some(app) = weak.upgrade() {
                    app.sign_out();
                }
            }
        });
    }

    pub fn confirm_logout(&self) {
        if self.with_state(|state| state.busy || state.signing_out) {
            return;
        }
        let answer = self.confirm(
            Confirmation::new(
                "Log out of Agent Relay?",
                "Uploads stop and you will need to sign in again to reconnect.",
                "Log out",
            )
            .destructive(),
        );
        let weak = self.downgrade();
        glib::spawn_future_local(async move {
            if answer.await {
                if let Some(app) = weak.upgrade() {
                    app.sign_out();
                }
            }
        });
    }

    fn sign_out(&self) {
        self.update_state(|state| {
            state.signing_out = true;
            state.sign_out_answered = false;
        });
        self.render();
        self.call::<agent_relay_desktop_core::contract::method::AccountSignOut>(NoParams {}, |app, result| {
            app.update_state(|state| {
                state.sign_out_answered = true;
                state.sign_in_error = result.as_ref().err().map(|error| {
                    format!(
                        "Could not finish disconnecting. Uploads may still be running. Sign in again to retry cleanup. {}",
                        error.message
                    )
                });
                // Signed out, the disconnect screen stays until the snapshot
                // no longer shows the account, which arrives on the event
                // stream and may trail this answer.
                if result.is_err() || !state.account_present() {
                    state.signing_out = false;
                }
            });
            app.render();
        });
    }
}
