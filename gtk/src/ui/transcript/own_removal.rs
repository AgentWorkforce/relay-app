//! A held, workspace-gated request to remove this member's uploaded copy.

use super::*;
use crate::ui::desktop::Confirmation;
use crate::ui::state::State;

const FAILURE: &str = "Could not remove your uploaded Cloud copy. Please try again later.";

#[derive(Clone, PartialEq, Eq)]
struct OwnRemovalIdentity {
    site: String,
    person: String,
    workspace: String,
    revision: u64,
}

fn own_removal_identity(state: &State) -> Option<OwnRemovalIdentity> {
    let account = state.account();
    let site = account.site_url?;
    let person = account.person?.id?;
    let workspace = account.workspace_id?;
    if !state.connected() || site.is_empty() || person.is_empty() || workspace.is_empty() {
        return None;
    }
    Some(OwnRemovalIdentity {
        site,
        person,
        workspace,
        revision: state.request_identity_revision,
    })
}

impl App {
    pub(crate) fn reset_own_removal_for_account_change(&self) {
        let Some(shell) = self.shell() else { return };
        let page = &shell.pages.sessions.transcript;
        page.own_removal_pending.set(false);
        page.own_removal_status.set_text("");
        self.render_transcript_controls();
    }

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
        let Some(identity) = self.with_state(own_removal_identity) else { return };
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
            if page.generation.get() != generation
                || app.with_state(own_removal_identity) != Some(identity.clone())
            {
                return;
            }
            if !confirmed || !app.with_state(|state| state.own_removal_capability) {
                page.own_removal_pending.set(false);
                app.render_transcript_controls();
                return;
            }
            app.view_call::<UploaderSessionsOwnRemoval>(
                OwnRemovalParams {
                    expected_site_url: identity.site.clone(),
                    expected_account_id: identity.person.clone(),
                    expected_workspace_id: identity.workspace.clone(),
                    source: upload.source,
                    session_id: upload.session_id,
                },
                move |app, result| {
                    let Some(shell) = app.shell() else { return };
                    let page = &shell.pages.sessions.transcript;
                    if page.generation.get() != generation
                        || app.with_state(own_removal_identity) != Some(identity)
                    {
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
