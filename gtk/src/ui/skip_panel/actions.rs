//! What Skip opens in the app: navigation only.

use crate::models::{
    merge_local_sessions, skip_action_done, skip_action_label, skip_settings_page, LocalSessionRow,
    SkipPageSnapshot, SkipPanelLayout,
};
use crate::ui::app::App;
use crate::ui::state::{Page, Pane};
use agent_relay_desktop_core::contract::skip_panel::{SkipAppAction, SkipAppActionKind};
use gtk::prelude::*;
use gtk4 as gtk;

impl App {
    /// Runs one of Skip's actions, from a button or an answer, and notes it
    /// on the page `key` (the page shown when none).
    pub(super) fn run_skip_action(&self, action: &SkipAppAction, key: Option<&str>) {
        let key = key
            .map(str::to_string)
            .or_else(|| self.with_state(|state| state.skip.page.as_ref().map(|page| page.key.clone())));
        let done = self
            .perform_skip_action(action)
            .then(|| skip_action_done(&skip_action_label(action, pane_title)));
        if let Some(key) = key {
            self.update_state(|state| state.skip.note_action(&key, action, done));
        }
        // Where Skip went is the page it reads now.
        self.skip_page_changed();
    }

    /// Does one of Skip's checked actions. False when there is nothing to
    /// open.
    pub fn perform_skip_action(&self, action: &SkipAppAction) -> bool {
        match action.kind {
            SkipAppActionKind::OpenSessions => self.go(Page::Sessions),
            SkipAppActionKind::OpenSession => return self.open_skip_session(action.session_id.as_deref()),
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
            SkipAppActionKind::SessionDetails => return self.show_skip_session_details(action.show),
            SkipAppActionKind::Panel => {
                let Some(layout) = action.layout.as_deref().and_then(SkipPanelLayout::from_name)
                else {
                    return false;
                };
                self.set_skip_layout(layout);
            }
        }
        true
    }

    /// Opens the conversation or session Skip named by `id`.
    fn open_skip_session(&self, id: Option<&str>) -> bool {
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
        self.with_state(|state| {
            let mut local = state.local_sessions.clone();
            for found in state.session_query.local_sessions.iter().flatten() {
                if !local.iter().any(|s| s.target.key() == found.target.key()) {
                    local.push(found.clone());
                }
            }
            merge_local_sessions(&state.sessions, &local)
                .into_iter()
                .find(|row| names(row, id))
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
        || (!session_id.is_empty() && (session_id == id || format!("{}:{session_id}", row.source()) == id))
}

/// A Settings pane as Skip is told about it.
pub(super) fn settings_page(pane: Pane) -> SkipPageSnapshot {
    skip_settings_page(pane_name(pane), pane.title(), pane.subtitle())
}

/// A Settings pane by the name the core and the Mac use.
fn pane_named(name: &str) -> Option<Pane> {
    Some(match name {
        "general" => Pane::General,
        "tools" => Pane::Tools,
        "opening" => Pane::Opening,
        "relay" => Pane::Relay,
        "sharing" => Pane::Sharing,
        "account" => Pane::Account,
        "about" => Pane::About,
        "diagnostics" => Pane::Diagnostics,
        _ => return None,
    })
}

fn pane_name(pane: Pane) -> &'static str {
    match pane {
        Pane::General => "general",
        Pane::Tools => "tools",
        Pane::Opening => "opening",
        Pane::Relay => "relay",
        Pane::Sharing => "sharing",
        Pane::Account => "account",
        Pane::About => "about",
        Pane::Diagnostics => "diagnostics",
    }
}

pub(super) fn pane_title(name: &str) -> Option<&'static str> {
    pane_named(name).map(Pane::title)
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
            Pane::About,
            Pane::Diagnostics,
        ] {
            assert_eq!(pane_named(pane_name(pane)), Some(pane));
        }
        assert_eq!(pane_named("secrets"), None);
        assert_eq!(pane_title("relay"), Some("Messages"));
    }
}
