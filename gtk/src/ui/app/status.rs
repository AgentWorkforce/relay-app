//! Apply core snapshots before the window renders them.

use super::*;

impl State {
    pub(super) fn apply_status_snapshot(&mut self, snapshot: Status) -> (bool, bool, bool, bool) {
        let previous_account = self.prepare_account_update(&snapshot.account);
        let previous_identity_revision = self.request_identity_revision;
        let before = self.snapshot.as_ref().map(|snapshot| snapshot.account.state);
        self.snapshot = Some(snapshot);
        self.core_connected = true;
        let landed = self.sign_in_landed(before);
        let first = !std::mem::replace(&mut self.launch_recorded, true);
        let retire_account_view = self.note_account_identity_change(&previous_account, before);
        let own_removal_account_changed = self.request_identity_revision != previous_identity_revision;
        if own_removal_account_changed {
            self.own_removal_capability = false;
            if self.refreshing_uploader {
                self.uploader_stale = true;
            }
        }
        self.update_sign_in_from_status();
        (landed, first, retire_account_view, own_removal_account_changed)
    }

    fn update_sign_in_from_status(&mut self) {
        let account = self.account();
        match account.state {
            SignInState::Denied | SignInState::Expired | SignInState::Error => {
                self.sign_in_error = account.error.clone();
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
            // The snapshot shows where the attempt stands; its state guards from here.
            self.starting_sign_in = false;
        }
        if self.signing_out && self.sign_out_answered && !self.account_present() {
            self.signing_out = false;
        }
    }
}

impl App {
    /// A snapshot newer than any before.
    pub fn on_status(&self, snapshot: Status) {
        let (landed, first, retire_account_view, own_removal_account_changed) =
            self.update_state(|state| state.apply_status_snapshot(snapshot));
        if own_removal_account_changed {
            self.reset_own_removal_for_account_change();
        }
        self.retire_connected_account_view_if_needed(retire_account_view);
        if first {
            self.record(
                TelemetryOperation::AppLaunch,
                TelemetryOutcome::Started,
                None,
            );
            self.load_settings();
        }
        self.sync_tools_account();
        self.render();
        if self.with_state(|state| state.connected()) {
            if landed {
                self.go(Page::Sessions);
            }
            self.render_chrome();
            if matches!(self.page(), Page::Settings(_)) && !self.inner.updating.get() {
                self.render_settings();
            }
        }
        self.replay_links();
    }

}
