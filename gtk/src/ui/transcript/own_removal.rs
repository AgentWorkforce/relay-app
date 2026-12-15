//! A held, workspace-gated request to remove this member's uploaded copy.

use super::*;
use crate::ui::desktop::Confirmation;

const FAILURE: &str = "Could not remove your uploaded Cloud copy. Please try again later.";

impl App {
    pub(super) fn request_own_removal(&self) {
        let Some(shell) = self.shell() else { return };
        let page = &shell.pages.sessions.transcript;
        if page.own_removal_pending.get()
            || !self.bridge().offers(UploaderSessionsOwnRemoval::NAME)
            || !self.with_state(|state| state.own_removal_capability)
        {
            return;
        }
        let Some(upload) = page
            .selected
            .borrow()
            .as_ref()
            .and_then(|row| row.upload.clone())
        else {
            return;
        };
        if !self.with_state(|state| {
            SessionUploadState::of(&upload, state.status.as_ref()) == SessionUploadState::Uploaded
        }) {
            return;
        }
        let generation = page.generation.get();
        page.own_removal_pending.set(true);
        page.own_removal_status.set_text("");
        page.own_removal.set_sensitive(false);
        let answer = self.confirm(Confirmation::new(
            "Remove your uploaded Cloud copy?",
            "This requests removal of only your uploaded copy from Cloud. Your local history and Upload session setting stay as they are.",
            "Remove my uploaded Cloud copy",
        ).destructive());
        let weak = self.downgrade();
        gtk::glib::spawn_future_local(async move {
            let confirmed = answer.await;
            let Some(app) = weak.upgrade() else { return };
            let Some(shell) = app.shell() else { return };
            let page = &shell.pages.sessions.transcript;
            if page.generation.get() != generation {
                return;
            }
            if !confirmed || !app.with_state(|state| state.own_removal_capability) {
                page.own_removal_pending.set(false);
                app.render_transcript_controls();
                return;
            }
            app.view_call::<UploaderSessionsOwnRemoval>(
                OwnRemovalParams {
                    source: upload.source,
                    session_id: upload.session_id,
                },
                move |app, result| {
                    let Some(shell) = app.shell() else { return };
                    let page = &shell.pages.sessions.transcript;
                    if page.generation.get() != generation {
                        return;
                    }
                    page.own_removal_pending.set(false);
                    if result.is_ok_and(|answer| answer.updated) {
                        page.own_removal_status
                            .set_text("Your uploaded Cloud copy was removed.");
                        app.render_transcript_controls();
                    } else {
                        app.show_error(FAILURE);
                        app.render_transcript_controls();
                    }
                },
            );
        });
    }
}
