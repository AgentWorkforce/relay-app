//! The "shared with <group>" chips under an uploaded session's Upload
//! session switch, each with a button that removes the group from the
//! session. A session Cloud does not know, or a server without the
//! session's access list, shows none.
use super::*;
use crate::models::{
    access_group_chip, access_group_name, access_group_picker_label, access_group_remove_label,
    access_group_directory_failure, access_groups_after, available_access_groups,
    shows_access_groups, ACCESS_GROUP_ADD_FAILED, ACCESS_GROUP_REMOVE_FAILED, ACCESS_GROUP_RETRY,
};
use agent_relay_desktop_core::contract::method as desktop_method;
use agent_relay_desktop_core::contract::session_access_groups::{
    SessionAccessGroup, SessionAccessGroupAddParams, SessionAccessGroupRemoveParams,
    SessionAccessGroupsAnswer, SessionAccessGroupsOutcome, SessionAccessGroupsParams,
};

pub(super) struct AccessGroups {
    root: gtk::Box,
    chips: gtk::Box,
    message: gtk::Label,
    /// The account view and session the chips are for.
    shown_for: RefCell<Option<(u64, String)>>,
    groups: RefCell<Vec<SessionAccessGroup>>,
    directory: RefCell<Option<Vec<SessionAccessGroup>>>,
    add: gtk::MenuButton,
    choices: gtk::Box,
    /// Why the picker's directory could not be read for an outage, with
    /// Retry; hidden otherwise.
    directory_failure: gtk::Box,
    directory_failure_text: gtk::Label,
    directory_retry: gtk::Button,
    /// Whether Retry has been wired to the app (once, on first use).
    retry_wired: Cell<bool>,
    changing: Cell<bool>,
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
        let add = gtk::MenuButton::new();
        add.set_label("Add group");
        widgets::name(&add, "Add group");
        widgets::action_cursor(&add);
        add.set_halign(gtk::Align::Start);
        add.set_visible(false);
        let choices = vbox(4, &[]);
        let scroll = gtk::ScrolledWindow::builder()
            .max_content_height(260)
            .propagate_natural_height(true)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&choices)
            .build();
        let popover = gtk::Popover::new();
        popover.set_child(Some(&scroll));
        add.set_popover(Some(&popover));
        root.append(&add);
        let directory_failure = hbox(6, &[]);
        let directory_failure_text = sidebar_note("");
        directory_failure.append(&directory_failure_text);
        let retry = gtk::Button::with_label(ACCESS_GROUP_RETRY);
        widgets::action_cursor(&retry);
        widgets::name(&retry, ACCESS_GROUP_RETRY);
        directory_failure.append(&retry);
        directory_failure.set_visible(false);
        root.append(&directory_failure);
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
            directory: RefCell::default(),
            add,
            choices,
            directory_failure,
            directory_failure_text,
            directory_retry: retry,
            retry_wired: Cell::new(false),
            changing: Cell::new(false),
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
        if !access.retry_wired.replace(true) {
            let weak = self.downgrade();
            access.directory_retry.connect_clicked(move |_| {
                let Some(app) = weak.upgrade() else { return };
                let Some(shell) = app.shell() else { return };
                let access = &shell.pages.sessions.transcript.access_groups;
                let Some((_, session_id)) = access.shown_for.borrow().clone() else {
                    return;
                };
                access.directory_failure.set_visible(false);
                app.load_access_group_directory(session_id, access.ticket.get());
            });
        }
        if *access.shown_for.borrow() == wanted {
            return;
        }
        access.ticket.set(access.ticket.get() + 1);
        access.changing.set(false);
        access.groups.borrow_mut().clear();
        *access.directory.borrow_mut() = None;
        access.directory_failure.set_visible(false);
        access.add.popdown();
        access.message.set_visible(false);
        *access.shown_for.borrow_mut() = wanted.clone();
        self.draw_access_groups();
        let Some((_, session_id)) = wanted else {
            return;
        };
        let ticket = access.ticket.get();
        let directory_session = session_id.clone();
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

                let allowed = result
                    .as_ref()
                    .is_ok_and(|answer| answer.outcome == SessionAccessGroupsOutcome::Ok);
                let (groups, message) = match result {
                    Ok(answer) => (access_groups_after(&answer, false), answer.message),
                    Err(_) => (
                        Some(Vec::new()),
                        Some("Couldn't load shared groups. Try again.".into()),
                    ),
                };
                if let Some(groups) = groups {
                    *access.groups.borrow_mut() = groups;
                }
                let message = message.unwrap_or_default();
                access.message.set_text(&message);
                access.message.set_visible(!message.is_empty());
                app.draw_access_groups();
                if allowed {
                    app.load_access_group_directory(directory_session, ticket);
                }
            },
        );
    }

    /// Reads the shown session's groups again: a change to who may read it
    /// may have added or removed some.
    pub(super) fn reload_access_groups(&self) {
        if let Some(shell) = self.shell() {
            shell.pages.sessions.transcript.access_groups.shown_for.replace(None);
        }
        self.sync_access_groups();
    }

    fn load_access_group_directory(&self, session_id: String, ticket: u64) {
        self.call::<desktop_method::SessionAccessGroupsDirectory>(
            SessionAccessGroupsParams { session_id },
            move |app, result| {
                let Some(shell) = app.shell() else {
                    return;
                };
                let access = &shell.pages.sessions.transcript.access_groups;
                if access.ticket.get() != ticket {
                    return;
                }
                let answer = result.ok();
                let failure = access_group_directory_failure(answer.as_ref());
                access.directory_failure_text.set_text(failure.as_deref().unwrap_or_default());
                access.directory_failure.set_visible(failure.is_some());
                if let Some(answer) = answer {
                    if answer.outcome == SessionAccessGroupsOutcome::Ok {
                        *access.directory.borrow_mut() = Some(answer.groups);
                    }
                }
                app.draw_access_groups();
            },
        );
    }

    /// Changes one group grant. A failure keeps the current chips and
    /// shows why under them.
    fn change_access_group(&self, group_id: String, adding: bool) {
        let Some(shell) = self.shell() else {
            return;
        };
        let access = &shell.pages.sessions.transcript.access_groups;
        let Some((_, session_id)) = access.shown_for.borrow().clone() else {
            return;
        };
        if access.changing.replace(true) {
            return;
        }
        access.message.set_visible(false);
        self.draw_access_groups();
        let ticket = access.ticket.get();
        let finished =
            move |app: &App,
                  result: Result<SessionAccessGroupsAnswer, crate::bridge::CoreError>| {
                let Some(shell) = app.shell() else {
                    return;
                };
                let access = &shell.pages.sessions.transcript.access_groups;
                if access.ticket.get() != ticket {
                    return;
                }
                access.changing.set(false);
                let (groups, message) = match result {
                    Ok(answer) => (access_groups_after(&answer, true), answer.message),
                    Err(_) => (
                        None,
                        Some(
                            if adding {
                                ACCESS_GROUP_ADD_FAILED
                            } else {
                                ACCESS_GROUP_REMOVE_FAILED
                            }
                            .to_owned(),
                        ),
                    ),
                };
                if let Some(groups) = groups {
                    *access.groups.borrow_mut() = groups;
                }
                let message = message.unwrap_or_default();
                access.message.set_text(&message);
                access.message.set_visible(!message.is_empty());
                app.draw_access_groups();
                // The audience section and labels name the groups too.
                app.reload_session_audience();
            };
        if adding {
            self.call::<desktop_method::SessionAccessGroupsAdd>(
                SessionAccessGroupAddParams {
                    session_id,
                    group_id,
                },
                finished,
            );
        } else {
            self.call::<desktop_method::SessionAccessGroupsRemove>(
                SessionAccessGroupRemoveParams {
                    session_id,
                    group_id,
                },
                finished,
            );
        }
    }

    fn draw_access_groups(&self) {
        let Some(shell) = self.shell() else {
            return;
        };
        let access = &shell.pages.sessions.transcript.access_groups;
        clear(&access.chips);
        let changing = access.changing.get();
        let directory = access.directory.borrow();
        for group in access.groups.borrow().iter() {
            access.chips.append(&self.access_group_chip(
                group,
                directory.as_deref().unwrap_or_default(),
                changing,
            ));
        }
        access.add.set_visible(directory.is_some());
        access.add.set_sensitive(!changing);
        clear(&access.choices);
        if let Some(directory) = directory.as_ref() {
            let available = available_access_groups(directory, &access.groups.borrow());
            if available.is_empty() {
                access.choices.append(&text("No groups available", &[]));
            }
            for group in &available {
                let weak = self.downgrade();
                let menu = access.add.downgrade();
                let id = group.group_id.clone();
                let button = widgets::button(
                    &access_group_picker_label(group, &available),
                    &[],
                    move || {
                        if let Some(menu) = menu.upgrade() {
                            menu.popdown();
                        }
                        if let Some(app) = weak.upgrade() {
                            app.change_access_group(id.clone(), true);
                        }
                    },
                );
                if let Some(label) = button
                    .child()
                    .and_then(|child| child.downcast::<gtk::Label>().ok())
                {
                    label.set_ellipsize(gtk::pango::EllipsizeMode::End);
                    label.set_max_width_chars(32);
                    label.set_xalign(0.0);
                }
                button.set_tooltip_text(Some(&format!(
                    "{} ({})",
                    access_group_name(group, &[]),
                    group.group_id
                )));
                button.set_sensitive(!changing);
                access.choices.append(&button);
            }
        }
        access.root.set_visible(
            !access.groups.borrow().is_empty()
                || directory.is_some()
                || access.message.get_visible()
                || access.directory_failure.get_visible(),
        );
    }

    fn access_group_chip(
        &self,
        group: &SessionAccessGroup,
        directory: &[SessionAccessGroup],
        changing: bool,
    ) -> gtk::Box {
        let label = crate::models::access_group_display(group, directory);
        let name = label.as_str();
        let title = access_group_chip(name);
        let chip = hbox(6, &["session-filter-chip"]);
        chip.set_halign(gtk::Align::Start);
        let label = text(&title, &[]);
        label.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        label.set_hexpand(true);
        label.set_tooltip_text(Some(&title));
        chip.append(&label);
        let remove_label = access_group_remove_label(name);
        let weak = self.downgrade();
        let id = group.group_id.clone();
        let remove = widgets::button("", &["session-filter-remove"], move || {
            if let Some(app) = weak.upgrade() {
                app.change_access_group(id.clone(), false);
            }
        });
        remove.set_child(Some(&widgets::icon("window-close-symbolic", 10)));
        widgets::name(&remove, &remove_label);
        remove.set_tooltip_text(Some(&remove_label));
        remove.set_sensitive(!changing);
        chip.append(&remove);
        chip
    }
}
