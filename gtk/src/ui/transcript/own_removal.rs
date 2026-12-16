//! A held, workspace-gated request to remove this member's uploaded copy.

use super::*;
use crate::ui::desktop::Confirmation;
use crate::ui::state::State;

pub(super) const FAILURE: &str =
    "Could not remove your uploaded Cloud copy. Please try again later.";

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
    if site.is_empty() || person.is_empty() || workspace.is_empty() {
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
    pub(super) fn render_own_removal(
        &self,
        page: &TranscriptPage,
        state: &State,
        row: &LocalSessionRow,
        stopping: bool,
    ) {
        let removal_visible = state.own_removal_capability
            && state.can_delete_from_cloud()
            && !stopping
            && row.upload.as_ref().is_some_and(|upload| {
                SessionUploadState::of(upload, state.status.as_ref())
                    == SessionUploadState::Uploaded
            })
            && self.bridge().offers(UploaderSessionsOwnRemoval::NAME);
        let removal_key = row
            .upload
            .as_ref()
            .map(|upload| (upload.source.clone(), upload.session_id.clone()));
        let removal_status = removal_key
            .as_ref()
            .and_then(|key| page.own_removal_results.borrow().get(key).copied())
            .unwrap_or("");
        page.own_removal_status.set_text(removal_status);
        if removal_status == own_removal::FAILURE {
            page.own_removal_status.add_css_class("error");
        } else {
            page.own_removal_status.remove_css_class("error");
        }
        page.own_removal.set_visible(removal_visible);
        page.own_removal_status
            .set_visible(removal_visible && !page.own_removal_status.text().is_empty());
        page.own_removal.set_sensitive(
            removal_visible
                && removal_status != "Your uploaded Cloud copy was removed."
                && !removal_key
                    .as_ref()
                    .is_some_and(|key| page.own_removal_pending.borrow().contains(key)),
        );
    }

    pub(crate) fn reset_own_removal_for_account_change(&self) {
        let Some(shell) = self.shell() else { return };
        let page = &shell.pages.sessions.transcript;
        page.own_removal_pending.borrow_mut().clear();
        page.own_removal_results.borrow_mut().clear();
        self.render_transcript_controls();
    }

    pub(crate) fn fail_own_removal_on_disconnect(&self) {
        let Some(shell) = self.shell() else { return };
        let page = &shell.pages.sessions.transcript;
        let pending: Vec<_> = page.own_removal_pending.borrow_mut().drain().collect();
        for key in pending {
            page.own_removal_results.borrow_mut().insert(key, FAILURE);
        }
        self.render_transcript_controls();
    }

    pub(super) fn request_own_removal(&self) {
        let Some(shell) = self.shell() else { return };
        let page = &shell.pages.sessions.transcript;
        if !self.with_state(|state| {
            state.core_connected && state.connected() && state.can_delete_from_cloud()
        }) || !self.bridge().offers(UploaderSessionsOwnRemoval::NAME)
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
        let Some(identity) = self.with_state(own_removal_identity) else {
            return;
        };
        let key = (upload.source.clone(), upload.session_id.clone());
        if page.own_removal_results.borrow().get(&key).copied()
            == Some("Your uploaded Cloud copy was removed.")
        {
            return;
        }
        if !page.own_removal_pending.borrow_mut().insert(key.clone()) {
            return;
        }
        page.own_removal_results.borrow_mut().remove(&key);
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
            if app.with_state(own_removal_identity) != Some(identity.clone()) {
                return;
            }
            if !page.own_removal_pending.borrow().contains(&key) {
                return;
            }
            if !confirmed {
                page.own_removal_pending.borrow_mut().remove(&key);
                app.render_transcript_controls();
                return;
            }
            if !app.with_state(|state| {
                state.core_connected
                    && state.connected()
                    && state.own_removal_capability
                    && state.can_delete_from_cloud()
            }) {
                page.own_removal_pending.borrow_mut().remove(&key);
                page.own_removal_results.borrow_mut().insert(key, FAILURE);
                app.render_transcript_controls();
                return;
            }
            let request_generation = app.with_state(|state| state.generation);
            app.call::<UploaderSessionsOwnRemoval>(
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
                    if app.with_state(own_removal_identity) != Some(identity)
                        || app.with_state(|state| state.generation) != request_generation
                    {
                        return;
                    }
                    page.own_removal_pending.borrow_mut().remove(&key);
                    if app.with_state(|state| state.core_connected && state.connected())
                        && result.is_ok_and(|answer| answer.updated)
                    {
                        page.own_removal_results
                            .borrow_mut()
                            .insert(key, "Your uploaded Cloud copy was removed.");
                    } else {
                        page.own_removal_results.borrow_mut().insert(key, FAILURE);
                    }
                    app.render_transcript_controls();
                },
            );
        });
    }
}
