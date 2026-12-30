//! The top-level screen selected from the latest core state.

use super::*;
use crate::models::SpawnHandover;

/// The spawn node name field's edit, kept across Settings redraws.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SpawnNodeNameEdit {
    /// Unsaved text.
    pub draft: Option<String>,
    /// A save is on its way: one at a time, as on macOS.
    pub saving: bool,
    /// Why the text typed was not saved.
    pub error: Option<String>,
}

/// The spawn-cap field's edit, kept across Settings redraws.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SpawnCapEdit {
    /// Unsaved text.
    pub draft: Option<String>,
    /// A save is on its way: one at a time, as on macOS.
    pub saving: bool,
    /// The field had keyboard focus; a redraw gives it back.
    pub focused: bool,
}

impl Section {
    pub const ALL: [Section; 2] = [Section::Mine, Section::Settings];

    pub fn title(self) -> &'static str {
        match self {
            Section::Mine => "Sessions",
            Section::Settings => "Settings",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Section::Mine => "view-list-symbolic",
            Section::Settings => "emblem-system-symbolic",
        }
    }

    pub fn help(self) -> &'static str {
        match self {
            Section::Mine => "Sessions",
            Section::Settings => "Settings",
        }
    }

    /// The page the section opens on.
    pub fn home(self) -> Page {
        match self {
            Section::Mine => Page::Sessions,
            Section::Settings => Page::Settings(Pane::General),
        }
    }
}

impl State {
    /// Whether the session's switch can be flipped.
    pub fn can_toggle(&self, session: &LocalSession, presence: Presence) -> bool {
        !SpawnHandover::can_end(Some(session))
            && (presence.is_on()
                || presence.is_changing()
                || (session.live && self.has_workspace()))
    }

    /// Why pressing an off switch cannot put `session` on the relay
    /// because Agent Relay does not see it running, with what to do next;
    /// `None` when the switch works or another reason applies. The switch
    /// stays pressable then and shows this inline, so it is never silently
    /// dead (relay#2239).
    pub fn not_running_reason(
        &self,
        session: &LocalSession,
        presence: Presence,
    ) -> Option<&'static str> {
        let blocked = !SpawnHandover::can_end(Some(session))
            && !presence.is_on()
            && !presence.is_changing()
            && !session.live
            && self.has_workspace();
        blocked.then(|| not_running_message(session.target.kind))
    }

    /// The relay error a session's row and detail pane show. The
    /// not-running reason a press saved shows only while the session is
    /// still not seen running (relay#2239).
    pub fn relay_error_of(&self, session: &LocalSession) -> Option<String> {
        let error = self.relay_errors.get(&session.target.key())?;
        let stale = error == not_running_message(session.target.kind)
            && self.not_running_reason(session, self.presence_of(session)).is_none();
        (!stale).then(|| error.clone())
    }

    /// `not_running_reason` for a row's local session, when it has one.
    pub fn relay_not_running(&self, session: Option<&LocalSession>) -> Option<&'static str> {
        session.and_then(|session| self.not_running_reason(session, self.presence_of(session)))
    }

    /// What a session's switch does, or why it can't.
    pub fn switch_help(&self, session: &LocalSession, presence: Presence) -> &'static str {
        if SpawnHandover::can_end(Some(session)) {
            "Use End Agent to stop this spawned agent"
        } else if presence.is_on() {
            "Take off the relay"
        } else if !session.live {
            "Start this session to put it on the relay"
        } else if !self.has_workspace() {
            "Connect a relay workspace first"
        } else if session.upload_key().is_none() {
            "Put on the relay to message it by name"
        } else {
            "Put on the relay to message it by name. This doesn't upload it."
        }
    }

    /// Retire answers from the previous core while retaining the signed-in
    /// shell and its last useful snapshot until the replacement answers.
    pub fn connection_interrupted(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.clear_coordination_settings();
        self.checking_account_health = false;
        self.reading_requests = false;
        self.refreshing_uploader = false;
        self.refreshing_sessions = false;
        self.uploader_stale = false;
        self.stale_sessions = false;
        self.busy = false;
        self.work_description = None;
        self.requesting.clear();
        self.stopping.clear();
        // Answers to these never arrive from the old core: what was asked
        // for falls back to the last confirmed state.
        self.sharing_mode_wanted.clear();
        self.sharing_replay_confirmed = None;
        self.sharing_previewing = false;
        self.paused_wanted.clear();
        self.pending_upload_action = None;
        self.pending_settings.clear();
        self.settings = self.confirmed_settings.clone();
        self.busy_uploads.clear();
        self.interrupt_session_queries();
        self.busy_targets.clear();
        for edit in self.session_titles.values_mut() {
            edit.interrupted();
        }
        self.title_write_revision = self.title_write_revision.wrapping_add(1);
        self.loading_title_overviews.clear();
        self.title_overview_reads.clear();
        self.title_overviews.clear();
    }

    /// The screen to show now, and what it is drawn from.
    pub fn view_for(&self) -> (View, ViewKey) {
        if self.snapshot.is_none() {
            // Keep the signed-in shell and its last answers while the core
            // restarts. The connection indicator carries the live state.
            if self.view == Some(View::Connected) {
                return (View::Connected, ViewKey::None);
            }
            return (
                View::Loading,
                ViewKey::Loading {
                    error: self.core_error.clone(),
                },
            );
        }
        if self.signing_out {
            return (View::SigningOut, ViewKey::None);
        }
        if self.account_connected() {
            return (View::Connected, ViewKey::None);
        }
        let account = self.account();
        if account.phase.as_deref() == Some("selecting_workspace") {
            return (View::ChoosingWorkspace, ViewKey::None);
        }
        if State::signing_in(account.state) {
            return (View::SigningIn, ViewKey::None);
        }
        (
            View::SignIn,
            ViewKey::SignIn {
                state: account.state,
                error: self.sign_in_error.clone().or(account.error),
                action: account.action,
                connecting: self.pending_connect.is_some(),
                starting: self.starting_sign_in,
            },
        )
    }

    /// What was shown for the account that just left. Answers to its
    /// refreshes still in flight are dropped when they arrive.
    pub fn forget_account_view(&mut self) {
        self.connection_interrupted();
        self.status = None;
        self.sessions.clear();
        self.session_query.local_sessions = None;
        self.session_query.archived_keys = None;
        self.session_query.cursor = None;
        self.session_query.known_revision = None;
        self.session_query.facets = None;
        self.session_query.facets_loading = false;
        self.session_query.verification_pending = false;
        self.session_query.hidden_confirmed.clear();
        self.session_query.next_cursor = None;
        self.session_query.revision += 1;
        self.sessions_refreshed = None;
        self.upload_errors.clear();
        self.upload_selection_revision += 1;
        self.session_selection.clear();
        self.hiding_sessions.clear();
        self.upload_action_error = None;
        self.unsent_upload_action = None;
        self.session_error = None;
        self.roster.clear();
        self.relay_load_error = None;
        self.local_sessions.clear();
        self.local_agents.clear();
        self.wanted.clear();
        self.relay_errors.clear();
        self.session_titles.clear();
        self.spawn_cap = Default::default();
        self.spawn_node_name = Default::default();
        self.connect_requested = false;
        self.renew_requested = false;
        self.workspace_connect_error = None;
        // Rebuilding the signed-in shell lands where a fresh launch does.
        self.page = Section::Mine.home();
        self.page_error = None;
    }

    pub(in crate::ui) fn clear_coordination_settings(&mut self) {
        self.coordination_advisories = None;
        self.coordination_advisories_wanted.clear();
        self.coordination_advisories_error = None;
        self.coordination_notifications = None;
        self.coordination_notifications_wanted.clear();
        self.coordination_notifications_error = None;
        self.coordination_notification_status = None;
    }
}

#[path = "session_queries.rs"]
mod session_queries;
pub(super) use session_queries::SessionQueryState;

/// The inline reason a session not seen running cannot receive messages.
pub fn not_running_message(kind: agent_relay_node::relay::store::SessionKind) -> &'static str {
    use agent_relay_node::relay::store::SessionKind;
    match kind {
        SessionKind::Codex => {
            "Agent Relay can't see this Codex chat running. Open it in Codex and try again."
        }
        _ => "Agent Relay can't see this session running. Open it and try again.",
    }
}

/// A session row's Messages switch tooltip: what it does, or why it can't.
pub fn message_switch_help(
    can_relay: bool,
    not_running: Option<&'static str>,
    presence: Presence,
    session: Option<&LocalSession>,
) -> &'static str {
    if can_relay {
        return presence.message_help();
    }
    if let Some(reason) = not_running {
        return reason;
    }
    match session {
        Some(local) if local.live => "Connect a workspace to receive messages.",
        Some(_) => "Start this session to receive messages.",
        None => "Start this session in a supported harness to receive messages.",
    }
}
