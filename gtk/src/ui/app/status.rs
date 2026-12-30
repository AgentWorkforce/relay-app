//! Settling sign-in state and redrawing the connected view after a snapshot.

use super::{App, Page, SignInState, State};

impl App {
    pub(super) fn render_connected_status(&self, landed: bool) {
        if !self.with_state(State::connected) {
            return;
        }
        if landed {
            self.go(Page::Sessions);
        }
        self.render_chrome();
        if matches!(self.page(), Page::Settings(_)) && !self.inner.updating.get() {
            self.render_settings();
        }
    }
}

impl State {
    pub(super) fn settle_account_status(&mut self) {
        let account = self.account();
        match account.state {
            SignInState::Denied | SignInState::Expired | SignInState::Error => {
                self.sign_in_error = account.error;
            }
            SignInState::SignedOut => {}
            _ => self.sign_in_error = None,
        }
        if account.state != SignInState::PendingApproval && !self.connecting_workspace() {
            self.sign_in_link = None;
        }
        if self.connect_requested && self.has_workspace() {
            self.connect_requested = false;
        }
        if self.starting_sign_in
            && (Some(account.state) != self.sign_in_from || self.sign_in_answered)
        {
            // The snapshot shows where the attempt stands; its state
            // guards from here.
            self.starting_sign_in = false;
        }
        if self.signing_out && self.sign_out_answered && !self.account_present() {
            self.signing_out = false;
        }
    }
}
