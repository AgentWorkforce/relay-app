//! A title being renamed, shown in the session rows until the core settles it.
use super::*;
use crate::ui::state::State;

pub(super) fn with_optimistic_title(state: &State, mut row: LocalSessionRow) -> LocalSessionRow {
    let title = state
        .session_titles
        .get(&row.key())
        .and_then(|edit| edit.optimistic.as_ref());
    if let Some(title) = title {
        if let Some(upload) = row.upload.as_mut() {
            upload.title = title.clone();
        }
        if let Some(local) = row.relay.as_mut() {
            local.title = title.clone();
        }
    }
    row
}

impl App {
    pub(in crate::ui) fn reconcile_native_session_titles(&self) {
        // Only a title the session list now shows settles: nothing else
        // changes the state, so a redraw that reconciles does not redraw.
        let settles = self.with_state(|state| {
            !state.session_titles.is_empty()
                && merge_local_sessions(&state.sessions, &state.local_sessions)
                    .iter()
                    .any(|row| {
                        state.session_titles.get(&row.key()).is_some_and(|edit| {
                            !edit.pending && edit.optimistic.as_deref() == Some(&row.title())
                        })
                    })
        });
        if !settles {
            return;
        }
        // Reconcile against native snapshots before applying display overlays.
        self.update_state(|state| {
            if !state.session_titles.is_empty() {
                for row in merge_local_sessions(&state.sessions, &state.local_sessions) {
                    if let Some(edit) = state.session_titles.get_mut(&row.key()) {
                        edit.observed(&row.title());
                    }
                }
            }
        });
    }
}
