//! Settling sign-in state and redrawing the connected view after a snapshot.

use super::{App, Page, SignInState, State};
use agent_relay_desktop_core::telemetry::{TelemetryOperation, TelemetryOutcome};
use agent_relay_node::relay::state::Status;

impl App {
    /// A snapshot newer than any before.
    pub fn on_status(&self, snapshot: Status) {
        let StatusUpdate {
            landed,
            first,
            retire_account_view,
            refresh_coordination,
        } = self.update_state(|state| accept_status(state, snapshot));
        self.reconcile_connected_account_view(retire_account_view, refresh_coordination);
        if refresh_coordination {
            self.poll_owner_refusals();
        }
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
        self.render_connected_status(landed);
        self.replay_links();
    }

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

struct StatusUpdate {
    landed: bool,
    first: bool,
    retire_account_view: bool,
    refresh_coordination: bool,
}

fn accept_status(state: &mut State, snapshot: Status) -> StatusUpdate {
    let previous_account = state.prepare_account_update(&snapshot.account);
    let before = state
        .snapshot
        .as_ref()
        .map(|snapshot| snapshot.account.state);
    state.snapshot = Some(snapshot);
    state.core_connected = true;
    let landed = state.sign_in_landed(before);
    let first = !std::mem::replace(&mut state.launch_recorded, true);
    let identity = state.request_identity_revision;
    let retire_account_view = state.note_account_identity_change(&previous_account, before);
    let ready = state.account_connected();
    let was_ready = std::mem::replace(&mut state.coordination_ready, ready);
    let refresh_coordination = state.request_identity_revision != identity || (ready && !was_ready);
    state.settle_account_status();
    StatusUpdate {
        landed,
        first,
        retire_account_view,
        refresh_coordination,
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
