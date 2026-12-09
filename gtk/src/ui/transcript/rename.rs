//! Renaming the open session's agent from its header: the new name shows
//! at once and goes back if the core refuses.
use super::*;
use crate::models::RenameOutcome;

impl App {
    pub(super) fn connect_transcript_name(&self, page: &TranscriptPage) {
        let rename = self.on(App::rename_transcript_agent);
        page.rename.connect_clicked(move |_| rename());
        let rename = self.on(App::rename_transcript_agent);
        page.agent_name.connect_activate(move |_| rename());
        let focus = gtk::EventControllerFocus::new();
        let begin = self.on(App::begin_transcript_name_edit);
        focus.connect_enter(move |_| begin());
        let rename = self.on(App::rename_transcript_agent);
        focus.connect_leave(move |_| rename());
        page.agent_name.add_controller(focus);
        let keys = gtk::EventControllerKey::new();
        let cancel = self.on(App::cancel_transcript_name_edit);
        keys.connect_key_pressed(move |_, key, _, _| {
            if key != gtk::gdk::Key::Escape {
                return gtk::glib::Propagation::Proceed;
            }
            cancel();
            gtk::glib::Propagation::Stop
        });
        page.agent_name.add_controller(keys);
    }

    fn begin_transcript_name_edit(&self) {
        let Some(shell) = self.shell() else {
            return;
        };
        let page = &shell.pages.sessions.transcript;
        let Some(row) = page.selected.borrow().clone() else {
            return;
        };
        let Some(name) = page.current_name.borrow().clone() else {
            return;
        };
        *page.name_edit.borrow_mut() = Some(crate::models::SessionAgentNameEdit {
            session_key: row.key(),
            agent_name: name.name.clone(),
            original: name.shown().to_string(),
        });
    }

    fn cancel_transcript_name_edit(&self) {
        let Some(shell) = self.shell() else {
            return;
        };
        let page = &shell.pages.sessions.transcript;
        page.name_edit.borrow_mut().take();
        super::super::agent_names::show_in_field(
            &page.agent_name,
            page.current_name.borrow().as_ref(),
        );
        shell.pages.chat.details.grab_focus();
    }

    pub(super) fn rename_transcript_agent(&self) {
        let Some(shell) = self.shell() else {
            return;
        };
        let page = &shell.pages.sessions.transcript;
        if page.renaming.get() || !page.rename.is_sensitive() {
            return;
        }
        let Some(name) = page.current_name.borrow().clone() else {
            return;
        };
        let Some(row) = page.selected.borrow().clone() else {
            return;
        };
        let Some(edit) = page.name_edit.borrow_mut().take() else {
            return;
        };
        let Some(requested) = edit.requested_name(
            &row.key(),
            &name.name,
            &page.agent_name.text(),
            page.renaming.get() || !page.agent_name.is_sensitive(),
        ) else {
            return;
        };
        let generation = page.generation.get();
        page.renaming.set(true);
        page.rename_status.set_text("");
        page.rename_status.set_visible(false);
        // The new name shows at once, and goes back if the core refuses.
        let previous = self.show_rename(&name.name, &requested);
        self.render_transcript_controls();
        let reverted_to = requested.clone();
        self.view_call::<method::AgentsRename>(
            RenameParams {
                name: name.name.clone(),
                new_name: requested,
            },
            move |app, result| {
                // The old name comes back wherever it shows, whether or not
                // this transcript is still open.
                if result.is_err() {
                    app.revert_rename(&name.name, &reverted_to, previous);
                }
                let Some(shell) = app.shell() else {
                    return;
                };
                let page = &shell.pages.sessions.transcript;
                if page.generation.get() != generation {
                    return;
                }
                page.renaming.set(false);
                page.rename_status.set_visible(true);
                match result {
                    Ok(renamed) => {
                        page.rename_status.set_text(&renamed.outcome(&name.name));
                        app.refresh_agents();
                        app.refresh_local();
                    }
                    Err(error) => page.rename_status.set_text(&error.message),
                }
                app.render_transcript_controls();
            },
        );
    }
}
