//! Reconcile native listings without replacing a newer title mutation.
use super::*;

impl App {
    /// Keeps a `sessions.list` answer unless a newer read already landed.
    pub(super) fn apply_local(&self, read: u64, sessions: Vec<LocalSession>) -> bool {
        let applied = self.update_state(|state| {
            if read <= state.local_applied {
                return false;
            }
            state.local_applied = read;
            state.local_sessions = sessions;
            state.session_query.registrations_read = true;
            true
        });
        if applied {
            self.with_state(|state| self.migrate_hidden_sessions(&state.local_sessions));
            self.reconcile_hidden_sessions();
            self.finish_excluded_hides();
        }
        applied
    }

    pub(super) fn apply_local_after_title_write(
        &self,
        read: u64,
        title_revision: u64,
        sessions: Vec<LocalSession>,
    ) {
        if self.with_state(|state| state.title_write_revision == title_revision) {
            self.apply_local(read, sessions);
        } else {
            self.refresh_local();
        }
    }
}
