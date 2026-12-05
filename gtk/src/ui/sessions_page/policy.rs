//! The organization's upload policy for one session: keeping a session
//! waiting in the upload window back.

use super::*;

impl App {
    /// Keeps a session waiting in the organization's upload window from
    /// uploading. Local only, through the exclusion store; the core refuses
    /// once the window has ended. As the Mac's `keepBack`.
    pub(in crate::ui) fn keep_back_session(&self, key: String) {
        self.update_state(|state| {
            state.upload_errors.remove(&key);
        });
        let params = SessionKeysParams {
            session_keys: vec![key.clone()],
        };
        self.view_call::<agent_relay_desktop_core::contract::method::UploaderSessionsExclude>(
            params,
            move |app, result| {
                app.update_state(|state| match result {
                    Ok(_) => {
                        state.upload_selection_revision += 1;
                        if let Some(row) = state.sessions.iter_mut().find(|s| session_key(s) == key) {
                            row.included = false;
                            row.status = agent_relay_desktop_core::contract::account::UploadShareStatus::NotShared;
                            row.upload_hold_until_ms = None;
                        }
                    }
                    Err(error) => {
                        state.upload_errors.insert(key.clone(), error.message);
                    }
                });
            },
        );
    }
}
