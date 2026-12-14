//! The "shared with <group>" chips under an uploaded session's Upload
//! session switch, each with a button that removes the group from the
//! session. A session Cloud does not know, or a server without the
//! session's access list, shows none.
use super::*;
use crate::models::{
    access_group_chip, access_group_remove_label, access_groups_after, shows_access_groups,
    ACCESS_GROUP_REMOVE_FAILED,
};
use agent_relay_desktop_core::contract::method as desktop_method;
use agent_relay_desktop_core::contract::session_access_groups::{
    SessionAccessGroupRemoveParams, SessionAccessGroupsParams,
};

pub(super) struct AccessGroups {
    root: gtk::Box,
    chips: gtk::Box,
    message: gtk::Label,
    /// The account view and session the chips are for.
    shown_for: RefCell<Option<(u64, String)>>,
    groups: RefCell<Vec<String>>,
    removing: Cell<bool>,
    /// Bumped whenever the chips are for another session: an answer for
    /// the one before is dropped.
    ticket: Cell<u64>,
}

impl AccessGroups {
    pub(super) fn build(parent: &gtk::Box) -> Self {
        let root = vbox(6, &[]);
        root.set_visible(false);
        let chips = vbox(4, &[]);
        root.append(&chips);
        let message = sidebar_note("");
        message.set_visible(false);
        root.append(&message);
        parent.append(&root);
        Self {
            root,
            chips,
            message,
            shown_for: RefCell::default(),
            groups: RefCell::default(),
            removing: Cell::new(false),
            ticket: Cell::new(0),
        }
    }
}

impl App {
    /// Reads the selected session's groups when the session, its upload or
    /// the account shown changed since they were last read.
    pub(super) fn sync_access_groups(&self) {
        let Some(shell) = self.shell() else {
            return;
        };
        let page = &shell.pages.sessions.transcript;
        let view = self.with_state(|state| state.generation);
        let wanted = page.selected.borrow().as_ref().and_then(|row| {
            shows_access_groups(row.upload.as_ref())
                .then(|| {
                    row.upload
                        .as_ref()
                        .map(|upload| (view, upload.session_id.clone()))
                })
                .flatten()
        });
        let access = &page.access_groups;
        if *access.shown_for.borrow() == wanted {
            return;
        }
        access.ticket.set(access.ticket.get() + 1);
        access.removing.set(false);
        access.groups.borrow_mut().clear();
        access.message.set_visible(false);
        *access.shown_for.borrow_mut() = wanted.clone();
        self.draw_access_groups();
        let Some((_, session_id)) = wanted else {
            return;
        };
        let ticket = access.ticket.get();
        self.call::<desktop_method::SessionAccessGroupsList>(
            SessionAccessGroupsParams { session_id },
            move |app, result| {
                let Some(shell) = app.shell() else {
                    return;
                };
                let access = &shell.pages.sessions.transcript.access_groups;
                if access.ticket.get() != ticket {
                    return;
                }
                // Anything but a list reads as no chips, silently; groups
                // still being updated keep the chips shown, with the note.
                let (groups, message) = match result {
                    Ok(answer) => (access_groups_after(&answer, false), answer.message),
                    Err(_) => (Some(Vec::new()), None),
                };
                if let Some(groups) = groups {
                    *access.groups.borrow_mut() = groups;
                }
                let message = message.unwrap_or_default();
                access.message.set_text(&message);
                access.message.set_visible(!message.is_empty());
                app.draw_access_groups();
            },
        );
    }

    /// Removes `group_id` from the selected session. A failure keeps the
    /// chips shown and says why under them.
    fn remove_access_group(&self, group_id: String) {
        let Some(shell) = self.shell() else {
            return;
        };
        let access = &shell.pages.sessions.transcript.access_groups;
        let Some((_, session_id)) = access.shown_for.borrow().clone() else {
            return;
        };
        if access.removing.replace(true) {
            return;
        }
        access.message.set_visible(false);
        self.draw_access_groups();
        let ticket = access.ticket.get();
        self.call::<desktop_method::SessionAccessGroupsRemove>(
            SessionAccessGroupRemoveParams {
                session_id,
                group_id,
            },
            move |app, result| {
                let Some(shell) = app.shell() else {
                    return;
                };
                let access = &shell.pages.sessions.transcript.access_groups;
                if access.ticket.get() != ticket {
                    return;
                }
                access.removing.set(false);
                let (groups, message) = match result {
                    Ok(answer) => (access_groups_after(&answer, true), answer.message),
                    Err(_) => (None, Some(ACCESS_GROUP_REMOVE_FAILED.to_owned())),
                };
                if let Some(groups) = groups {
                    *access.groups.borrow_mut() = groups;
                }
                let message = message.unwrap_or_default();
                access.message.set_text(&message);
                access.message.set_visible(!message.is_empty());
                app.draw_access_groups();
            },
        );
    }

    fn draw_access_groups(&self) {
        let Some(shell) = self.shell() else {
            return;
        };
        let access = &shell.pages.sessions.transcript.access_groups;
        clear(&access.chips);
        let removing = access.removing.get();
        for group_id in access.groups.borrow().iter() {
            access
                .chips
                .append(&self.access_group_chip(group_id, removing));
        }
        access
            .root
            .set_visible(!access.groups.borrow().is_empty() || access.message.get_visible());
    }

    fn access_group_chip(&self, group_id: &str, removing: bool) -> gtk::Box {
        let title = access_group_chip(group_id);
        let chip = hbox(6, &["session-filter-chip"]);
        chip.set_halign(gtk::Align::Start);
        let label = text(&title, &[]);
        label.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        label.set_hexpand(true);
        label.set_tooltip_text(Some(&title));
        chip.append(&label);
        let remove_label = access_group_remove_label(group_id);
        let weak = self.downgrade();
        let id = group_id.to_owned();
        let remove = widgets::button("", &["session-filter-remove"], move || {
            if let Some(app) = weak.upgrade() {
                app.remove_access_group(id.clone());
            }
        });
        remove.set_child(Some(&widgets::icon("window-close-symbolic", 10)));
        widgets::name(&remove, &remove_label);
        remove.set_tooltip_text(Some(&remove_label));
        remove.set_sensitive(!removing);
        chip.append(&remove);
        chip
    }
}
