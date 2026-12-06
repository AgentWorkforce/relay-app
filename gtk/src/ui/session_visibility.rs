//! Local visibility preferences and the sharing shutdown required by hiding.
use super::app::App;
use crate::models::{
    additional_hidden_key_for_sessions, current_hidden_keys, relay_sessions_for,
    retired_hidden_keys, same_hidden_session, saved_hidden_keys,
};
use agent_relay_desktop_core::contract::account::SessionKeysParams;
use agent_relay_node::relay::contract::Method;
use gtk4::glib;
use std::{collections::BTreeSet, time::Duration};

mod pending;

const HIDDEN: &str = "hiddenSessions.v1";
const SHOW: &str = "showHiddenSessions.v1";
impl App {
    pub fn hidden_sessions(&self) -> BTreeSet<String> {
        current_hidden_keys(&self.saved_hidden_sessions())
    }
    fn saved_hidden_sessions(&self) -> Vec<String> {
        self.prefs()
            .get(HIDDEN)
            .and_then(|value| serde_json::from_value::<Vec<String>>(value.clone()).ok())
            .unwrap_or_default()
    }
    /// Every write of the hidden list goes here, so a retired hide still
    /// waiting for its exclusion keeps its old key.
    fn save_hidden_sessions(&self, hidden: &BTreeSet<String>) -> std::io::Result<()> {
        let saved = saved_hidden_keys(hidden, &self.saved_hidden_sessions());
        self.inner
            .prefs
            .borrow_mut()
            .set(HIDDEN, serde_json::json!(saved))
    }
    pub(super) fn migrate_hidden_sessions(
        &self,
        sessions: &[agent_relay_node::relay::contract::agents::LocalSession],
    ) {
        let mut stored = self.hidden_sessions();
        let additions: Vec<_> = stored
            .iter()
            .filter_map(|key| additional_hidden_key_for_sessions(key, sessions))
            .filter(|key| !stored.contains(key))
            .collect();
        if additions.is_empty() {
            return;
        }
        stored.extend(additions);
        let _ = self.save_hidden_sessions(&stored);
    }
    pub fn session_hidden(&self, key: &str) -> bool {
        self.hidden_sessions().contains(key)
    }
    pub fn show_hidden_sessions(&self) -> bool {
        self.prefs()
            .get(SHOW)
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
    }
    pub fn set_show_hidden_sessions(&self, show: bool) {
        let _ = self.inner.prefs.borrow_mut().set(SHOW, show.into());
        if !show {
            let hidden = self.hidden_sessions();
            self.update_state(|state| state.session_selection.retain(|key| !hidden.contains(key)));
        }
        self.session_query_changed();
        self.refresh_uploader(true);
        self.update_tray();
        self.render_sessions();
    }
    pub(super) fn reconcile_hidden_sessions(&self) {
        let hidden = self.hidden_sessions();
        let keys = self.with_state(|state| {
            hidden
                .iter()
                .filter(|key| {
                    !state.hiding_sessions.contains(*key)
                        && !state.session_query.hidden_retry_waiting.contains(*key)
                        && !state.session_query.hidden_excluded.contains(*key)
                        && (!state.session_query.hidden_confirmed.contains(*key)
                            || state
                                .sessions
                                .iter()
                                .any(|s| crate::models::session_key(s) == **key && s.included)
                            || relay_sessions_for(&state.local_sessions, key)
                                .any(|s| s.registration.is_some()))
                })
                .cloned()
                .collect::<Vec<_>>()
        });
        if !keys.is_empty() {
            self.set_sessions_hidden(keys, true);
        }
    }
    pub fn set_sessions_hidden(&self, keys: Vec<String>, hidden: bool) {
        let keys: BTreeSet<_> = keys
            .into_iter()
            .filter(|key| !self.with_state(|s| s.hiding_sessions.contains(key)))
            .collect();
        let mut stored = self.hidden_sessions();
        let previous = stored.clone();
        if hidden {
            for key in &keys {
                stored.insert(key.clone());
            }
        } else {
            stored.retain(|stored| !keys.iter().any(|key| same_hidden_session(stored, key)));
        }
        if stored != previous && self.save_hidden_sessions(&stored).is_err() {
            return;
        }
        if stored != previous {
            self.update_state(|s| s.session_query.hidden_retry_attempt = 0);
            // While hidden sessions show, the query leaves none out, so the
            // same pages stand and only the first is read again.
            if self.show_hidden_sessions() {
                self.session_first_page_changed();
            } else {
                self.session_query_changed();
            }
            self.refresh_uploader(true);
        }
        self.update_tray();
        if !hidden {
            self.update_state(|s| {
                s.session_query
                    .hidden_confirmed
                    .retain(|stored| !keys.iter().any(|key| same_hidden_session(stored, key)));
                s.session_query
                    .hidden_retry_waiting
                    .retain(|stored| !keys.iter().any(|key| same_hidden_session(stored, key)));
            });
            self.render_sessions();
            return;
        }
        let generation = self.with_state(|state| state.generation);
        for key in keys {
            self.update_state(|state| {
                state.hiding_sessions.insert(key.clone());
                state.session_query.hidden_confirmed.remove(&key);
                state.session_query.hidden_retry_waiting.remove(&key);
                state.session_selection.remove(&key);
            });
            let sessions: Vec<_> = self.with_state(|state| {
                relay_sessions_for(&state.local_sessions, &key)
                    .cloned()
                    .collect()
            });
            for session in &sessions {
                self.toggle_relay(session, false);
            }
            self.stop_hidden_session(key, sessions, generation);
        }
        self.render_sessions();
    }
    fn defer_hiding_session(&self, key: &str, row_error: bool) {
        self.update_state(|s| {
            s.hiding_sessions.remove(key);
            if row_error {
                s.upload_errors
                    .insert(key.into(), "Waiting to stop uploads…".into());
            }
        });
        self.retry_hidden_sessions();
        self.render_sessions();
    }
    fn retry_hidden_sessions(&self) {
        if !self.with_state(|s| {
            s.core_connected
                && s.account_state() == agent_relay_node::relay::state::SignInState::SignedIn
        }) {
            return;
        }
        let request = self.update_state(|s| {
            if s.session_query.hidden_retry_scheduled {
                return None;
            }
            s.session_query.hidden_retry_scheduled = true;
            let delay = 1u64 << s.session_query.hidden_retry_attempt.min(5);
            s.session_query.hidden_retry_attempt =
                (s.session_query.hidden_retry_attempt + 1).min(5);
            Some((s.generation, delay))
        });
        let Some((generation, delay)) = request else {
            return;
        };
        let weak = self.downgrade();
        glib::timeout_add_local_once(Duration::from_secs(delay), move || {
            let Some(app) = weak.upgrade() else {
                return;
            };
            if app.with_state(|s| s.generation) != generation {
                return;
            }
            app.update_state(|s| {
                s.session_query.hidden_retry_scheduled = false;
                s.session_query.hidden_retry_waiting.clear();
            });
            if app.with_state(|s| s.core_connected) {
                app.reconcile_hidden_sessions();
                app.read_relay_for_excluded_hides();
            }
        });
    }
    /// Reads `sessions.list` for the retired hides that wait for it, again
    /// after each backoff until an answer is kept.
    fn read_relay_for_excluded_hides(&self) {
        if self.with_state(|s| !s.session_query.hidden_excluded.is_empty()) {
            self.refresh_local();
            self.retry_hidden_sessions();
        }
    }
    /// A retired hide whose exclusion failed, or any hide whose chat is known
    /// to be on the relay after its exclusion, stays hidden as saved and
    /// unconfirmed, with no error on a row nobody sees. It is tried again
    /// when the backoff timer fires or at the next connection.
    fn keep_unsettled_hide(&self, key: &str) {
        self.update_state(|s| {
            s.hiding_sessions.remove(key);
            s.session_query.hidden_retry_waiting.insert(key.into());
        });
        self.retry_hidden_sessions();
        self.render_sessions();
    }
    fn registrations_known(&self) -> bool {
        self.with_state(|s| s.session_query.registrations_read)
            || !self
                .bridge()
                .offers(agent_relay_node::relay::contract::method::SessionsList::NAME)
    }
    /// Finishes the retired hides whose exclusion succeeded before this
    /// connection's first `sessions.list` answer: a chat that answer shows on
    /// the relay is hidden again, any other hide is dropped.
    pub(super) fn finish_excluded_hides(&self) {
        let excluded =
            self.update_state(|s| std::mem::take(&mut s.session_query.hidden_excluded));
        for key in excluded {
            if !self.session_hidden(&key) {
                continue;
            }
            if self.session_on_relay(&key) {
                self.set_sessions_hidden(vec![key], true);
            } else {
                self.finish_hiding_session(&key, None);
            }
        }
    }
    fn session_on_relay(&self, key: &str) -> bool {
        self.with_state(|s| {
            relay_sessions_for(&s.local_sessions, key).any(|s| s.registration.is_some())
        })
    }
    fn finish_hiding_session(&self, key: &str, error: Option<String>) {
        // A retired hide is dropped once its exclusion succeeds, and only
        // then: the chat shows again, its sharing stays off and no exclusion
        // follows.
        let retired = retired_hidden_keys(&self.saved_hidden_sessions()).contains(key);
        // A registration learned while the exclusion was in flight: the
        // backoff takes the chat off the relay before the hide counts.
        if (retired && error.is_some()) || (error.is_none() && self.session_on_relay(key)) {
            self.keep_unsettled_hide(key);
            return;
        }
        // Before this connection's first `sessions.list` answer the chat may
        // be on the relay unseen, so a retired hide waits for it.
        if retired && !self.registrations_known() {
            self.update_state(|s| {
                s.hiding_sessions.remove(key);
                s.session_query.hidden_excluded.insert(key.into());
            });
            self.read_relay_for_excluded_hides();
            self.render_sessions();
            return;
        }
        let rolled_back = error.is_some() || retired;
        if rolled_back {
            let mut hidden = self.hidden_sessions();
            hidden.retain(|stored| !same_hidden_session(stored, key));
            let _ = self.save_hidden_sessions(&hidden);
        }
        self.update_state(|state| {
            state.hiding_sessions.remove(key);
            if let Some(error) = error {
                state
                    .upload_errors
                    .insert(key.into(), format!("Could not hide session: {error}"));
            } else {
                state.session_query.hidden_confirmed.insert(key.into());
                state.session_query.hidden_retry_attempt = 0;
                state.upload_selection_revision += 1;
                state.upload_errors.remove(key);
                if let Some(session) = state
                    .sessions
                    .iter_mut()
                    .find(|s| crate::models::session_key(s) == key)
                {
                    session.included = false;
                    session.status =
                        agent_relay_desktop_core::contract::account::UploadShareStatus::NotShared;
                }
            }
        });
        if rolled_back {
            self.session_query_changed();
            self.refresh_uploader(true);
        }
        self.update_tray();
        self.render_sessions();
    }
}
