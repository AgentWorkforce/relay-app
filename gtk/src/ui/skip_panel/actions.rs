//! What Skip's app actions and Home's current work open in the app:
//! navigation only.

use crate::models::{merge_local_sessions, LocalSessionRow};
use crate::ui::app::App;
use crate::ui::state::{Page, Pane};
use agent_relay_desktop_core::contract::skip_panel::{SkipAppAction, SkipAppActionKind};
use gtk::prelude::*;
use gtk4 as gtk;

impl App {
    /// Does one of Skip's checked actions. False when there is nothing to
    /// open.
    pub fn perform_skip_action(&self, action: &SkipAppAction) -> bool {
        match action.kind {
            SkipAppActionKind::OpenSessions => self.go(Page::Sessions),
            SkipAppActionKind::OpenSession => {
                return self.open_skip_session(action.session_id.as_deref())
            }
            SkipAppActionKind::SearchSessions => {
                let Some(query) = action.query.as_deref() else {
                    return false;
                };
                self.go(Page::Sessions);
                self.set_session_search(query);
            }
            SkipAppActionKind::OpenSettings => {
                let Some(pane) = action.pane.as_deref().and_then(pane_named) else {
                    return false;
                };
                self.go(Page::Settings(pane));
            }
            SkipAppActionKind::SessionDetails => {
                return self.show_skip_session_details(action.show)
            }
            // Skip lives on Home now: there is no panel to lay out.
            SkipAppActionKind::Panel => return false,
        }
        true
    }

    /// Opens the conversation or session Skip named by `id`: the row's
    /// key, its session id, or `source:session_id`.
    /// Opens the session a Skip citation names, unless it was hidden since;
    /// one not listed here yet is searched for on Sessions. The Mac's
    /// `AppModel.openSkipCitation` does the same.
    pub(in crate::ui) fn open_skip_citation(&self, key: &str) {
        if self.session_hidden(key) {
            return;
        }
        if self.open_skip_session(Some(key)) {
            return;
        }
        if let Some((source, id)) = key.split_once(':') {
            let roster = self.with_state(|state| state.roster.clone());
            for machine in self.workspace_machines().into_iter().filter(|machine| machine.id != crate::models::WorkspaceMachine::THIS_COMPUTER) {
                if let Some(agent) = machine.agents(&roster).into_iter().find(|agent| {
                    agent.provider.as_deref() == Some(source) && agent.session_id.as_deref() == Some(id)
                }) {
                    self.show_machine(&machine);
                    self.open_remote_session(agent);
                    return;
                }
            }
        }
        let session_id = key.split_once(':').map_or(key, |(_, id)| id);
        self.go(Page::Sessions);
        self.set_session_search(session_id);
    }

    pub(in crate::ui) fn open_skip_session(&self, id: Option<&str>) -> bool {
        let Some(id) = id else {
            return false;
        };
        if self.chat_agent(id).is_some() {
            self.show_chat_page(Some(id));
        } else if let Some(row) = self.skip_session_row(id) {
            self.open_session_conversation(&row);
        } else {
            return false;
        }
        true
    }

    /// Shows or hides the open conversation's details, on the Chat page.
    fn show_skip_session_details(&self, show: Option<bool>) -> bool {
        let (Some(show), Some(shell)) = (show, self.shell()) else {
            return false;
        };
        let chat = &shell.pages.chat;
        if self.page() != Page::Chat || chat.selected.borrow().is_none() {
            return false;
        }
        chat.details.set_active(show);
        true
    }

    /// The session Skip named by its id: the row's key, its session id, or
    /// `source:session_id`.
    fn skip_session_row(&self, id: &str) -> Option<LocalSessionRow> {
        self.local_session_rows()
            .into_iter()
            .find(|row| names(row, id))
    }

    /// Every session row on this computer: the sessions listed, the ones
    /// the session query found, and their uploads.
    pub(in crate::ui) fn local_session_rows(&self) -> Vec<LocalSessionRow> {
        self.with_state(|state| {
            let mut local = state.local_sessions.clone();
            for found in state.session_query.local_sessions.iter().flatten() {
                if !local.iter().any(|s| s.target.key() == found.target.key()) {
                    local.push(found.clone());
                }
            }
            merge_local_sessions(&state.sessions, &local)
        })
    }
}

/// Whether Skip's `id` names `row`.
fn names(row: &LocalSessionRow, id: &str) -> bool {
    let session_id = row
        .upload
        .as_ref()
        .map(|upload| upload.session_id.clone())
        .or_else(|| row.relay.as_ref().map(|relay| relay.target.id.clone()))
        .unwrap_or_default();
    row.key() == id
        || (!session_id.is_empty()
            && (session_id == id || format!("{}:{session_id}", row.source()) == id))
}

/// A Settings pane by the name the core and the Mac use.
fn pane_named(name: &str) -> Option<Pane> {
    Some(match name {
        "general" => Pane::General,
        "tools" => Pane::Tools,
        "opening" => Pane::Opening,
        "relay" => Pane::Relay,
        "starting" => Pane::Starting,
        "sharing" => Pane::Sharing,
        "account" => Pane::Account,
        // Updates had its own pane until it moved into General.
        "about" => Pane::General,
        "diagnostics" => Pane::Diagnostics,
        _ => return None,
    })
}

#[cfg(test)]
fn pane_name(pane: Pane) -> &'static str {
    match pane {
        Pane::General => "general",
        Pane::Tools => "tools",
        Pane::Opening => "opening",
        Pane::Relay => "relay",
        Pane::Starting => "starting",
        Pane::Sharing => "sharing",
        Pane::Account => "account",
        Pane::Diagnostics => "diagnostics",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pane_has_the_name_the_core_checks() {
        for pane in [
            Pane::General,
            Pane::Tools,
            Pane::Opening,
            Pane::Relay,
            Pane::Sharing,
            Pane::Account,
            Pane::Diagnostics,
        ] {
            assert_eq!(pane_named(pane_name(pane)), Some(pane));
        }
        assert_eq!(pane_named("secrets"), None);
        assert_eq!(pane_named("about"), Some(Pane::General));
        assert_eq!(pane_named("relay").map(Pane::title), Some("Messages"));
    }
}
