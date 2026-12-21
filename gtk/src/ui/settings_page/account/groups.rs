//! Settings › Account › Groups (`directory_groups.*`): the workspace's
//! directory groups with their member counts. Admins create, rename and
//! retire groups and change their members; everyone else sees them
//! read-only. Laid out and worded as `DirectoryGroupsSection` in the Mac's
//! `DirectoryGroupsSection.swift`.

use super::*;
use crate::models::*;
use crate::ui::state::DirectoryGroupsUi;
use agent_relay_desktop_core::contract::directory_groups::{
    DirectoryGroup, DirectoryGroupCreateParams, DirectoryGroupMemberParams,
    DirectoryGroupMembersAnswer, DirectoryGroupParams, DirectoryGroupRenameParams,
    DirectoryGroupsAnswer, DirectoryGroupsOutcome,
};
use agent_relay_desktop_core::contract::method as desktop_method;
use agent_relay_node::relay::contract::NoParams;
use gtk::glib;

/// One change to the groups.
enum Change {
    Create(String),
    Rename(String, String),
    Retire(String),
}

impl App {
    pub(super) fn directory_groups_section(&self, column: &gtk::Box) {
        let (section, group) =
            settings_section(DIRECTORY_GROUPS_TITLE, Some(DIRECTORY_GROUPS_DESCRIPTION));
        widgets::name(&section, "directory-groups");
        let (identity, core_connected) =
            self.with_state(|state| (state.request_identity_revision, state.core_connected));
        let stale = self.with_state(|state| {
            state.directory_groups.identity != Some(identity) && !state.directory_groups.loading
        });
        if stale && core_connected {
            // Another person or workspace, or never read: read afresh after
            // this render.
            self.update_state(|state| {
                state.directory_groups = DirectoryGroupsUi {
                    identity: Some(identity),
                    ..Default::default()
                }
            });
            let weak = self.downgrade();
            glib::idle_add_local_once(move || {
                if let Some(app) = weak.upgrade() {
                    app.load_directory_groups();
                }
            });
        }
        let ui = self.with_state(|state| state.directory_groups.clone());
        let body = vbox(12, &[]);
        widgets::pad(&body, 20, None, None);
        let policy = vbox(4, &[]);
        widgets::name(&policy, "directory-groups-policy");
        for line in DIRECTORY_GROUPS_POLICY {
            let row = hbox(6, &[]);
            row.append(&widgets::icon("dialog-information-symbolic", 12));
            row.append(&text(line, &["settings-row-detail"]).wrapped());
            policy.append(&row);
        }
        body.append(&policy);
        let editable = directory_groups_editable(ui.answer.as_ref());
        if ui.answer.is_some() && !editable {
            let note = text(DIRECTORY_GROUPS_READ_ONLY, &["settings-row-title"]).wrapped();
            widgets::name(&note, "directory-groups-read-only");
            body.append(&note);
        }
        if let Some(message) = &ui.message {
            body.append(&text(message, &["warn"]).wrapped());
        }
        let busy = ui.busy || !core_connected;
        if editable {
            let row = hbox(8, &[]);
            let entry = gtk::Entry::new();
            entry.set_placeholder_text(Some(DIRECTORY_GROUPS_NEW_NAME));
            entry.set_max_length(DIRECTORY_GROUP_NAME_LIMIT as i32 + 1);
            entry.set_text(&ui.new_name);
            entry.set_hexpand(true);
            widgets::name(&entry, DIRECTORY_GROUPS_NEW_NAME);
            let weak = self.downgrade();
            let typed = entry.clone();
            let create = button(DIRECTORY_GROUPS_CREATE, &[], move || {
                if let (Some(app), Some(name)) =
                    (weak.upgrade(), directory_group_valid_name(&typed.text()))
                {
                    app.change_directory_groups(Change::Create(name));
                }
            });
            create.set_sensitive(!busy && directory_group_valid_name(&ui.new_name).is_some());
            let weak = self.downgrade();
            let button_ref = create.downgrade();
            entry.connect_changed(move |entry| {
                let value = entry.text().to_string();
                if let Some(button) = button_ref.upgrade() {
                    button.set_sensitive(directory_group_valid_name(&value).is_some());
                }
                if let Some(app) = weak.upgrade() {
                    app.update_state(|state| state.directory_groups.new_name = value);
                }
            });
            let activate = create.downgrade();
            entry.connect_activate(move |_| {
                if let Some(button) = activate.upgrade() {
                    if button.is_sensitive() {
                        button.emit_clicked();
                    }
                }
            });
            entry.set_sensitive(!busy);
            row.append(&entry);
            row.append(&create);
            body.append(&row);
        }
        match &ui.groups {
            Some(groups) => {
                if groups.is_empty()
                    && ui
                        .answer
                        .as_ref()
                        .is_some_and(|a| a.outcome == DirectoryGroupsOutcome::Ok)
                {
                    body.append(&text(DIRECTORY_GROUPS_EMPTY, &["settings-row-detail"]));
                }
                for group in groups {
                    body.append(&self.directory_group_row(group, &ui, editable, busy));
                }
            }
            None if ui.answer.is_none() => {
                body.append(&text(DIRECTORY_GROUPS_LOADING, &["settings-row-detail"]));
            }
            None => {
                let retry = button(
                    DIRECTORY_GROUPS_RETRY,
                    &[],
                    self.on(App::load_directory_groups),
                );
                retry.set_sensitive(!busy && !ui.loading);
                retry.set_halign(gtk::Align::Start);
                body.append(&retry);
            }
        }
        group.append(&body);
        column.append(&section);
    }

    fn directory_group_row(
        &self,
        group: &DirectoryGroup,
        ui: &DirectoryGroupsUi,
        editable: bool,
        busy: bool,
    ) -> gtk::Box {
        let open = ui.selected.as_deref() == Some(group.group_id.as_str());
        let row = vbox(8, &[]);
        let head = hbox(8, &[]);
        head.append(&widgets::icon(
            if open {
                "pan-down-symbolic"
            } else {
                "pan-end-symbolic"
            },
            12,
        ));
        let title = text(&directory_group_label(group), &[]);
        title.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        title.set_hexpand(true);
        head.append(&title);
        head.append(&text(
            &directory_group_count(group),
            &["settings-row-detail"],
        ));
        let toggle = gtk::Button::new();
        toggle.set_child(Some(&head));
        toggle.add_css_class("flat");
        widgets::action_cursor(&toggle);
        widgets::name(&toggle, &directory_group_label(group));
        toggle.set_tooltip_text(Some(&group.group_id));
        let weak = self.downgrade();
        let id = group.group_id.clone();
        toggle.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                app.select_directory_group(&id);
            }
        });
        row.append(&toggle);
        if open {
            let editor = self.directory_group_editor(group, ui, editable, busy);
            widgets::pad(&editor, 0, None, None);
            editor.set_margin_start(20);
            row.append(&editor);
        }
        row
    }

    fn directory_group_editor(
        &self,
        group: &DirectoryGroup,
        ui: &DirectoryGroupsUi,
        editable: bool,
        busy: bool,
    ) -> gtk::Box {
        let editor = vbox(10, &[]);
        let id = group.group_id.clone();
        if editable {
            let row = hbox(8, &[]);
            let entry = gtk::Entry::new();
            entry.set_text(&ui.rename);
            entry.set_max_length(DIRECTORY_GROUP_NAME_LIMIT as i32 + 1);
            entry.set_hexpand(true);
            widgets::name(&entry, DIRECTORY_GROUPS_GROUP_NAME);
            let weak = self.downgrade();
            let (typed, group_id) = (entry.clone(), id.clone());
            let rename = button(DIRECTORY_GROUPS_RENAME, &[], move || {
                if let (Some(app), Some(name)) =
                    (weak.upgrade(), directory_group_valid_name(&typed.text()))
                {
                    app.change_directory_groups(Change::Rename(group_id.clone(), name));
                }
            });
            rename.set_sensitive(!busy && directory_group_can_rename(&ui.rename, group));
            let weak = self.downgrade();
            let button_ref = rename.downgrade();
            let current = group.clone();
            entry.connect_changed(move |entry| {
                let value = entry.text().to_string();
                if let Some(button) = button_ref.upgrade() {
                    button.set_sensitive(directory_group_can_rename(&value, &current));
                }
                if let Some(app) = weak.upgrade() {
                    app.update_state(|state| state.directory_groups.rename = value);
                }
            });
            entry.set_sensitive(!busy);
            row.append(&entry);
            row.append(&rename);
            editor.append(&row);
        }
        if let Some(message) = &ui.members_message {
            editor.append(&text(message, &["warn"]).wrapped());
        }
        match &ui.members {
            Some(members) => {
                if members.is_empty() {
                    editor.append(&text(DIRECTORY_GROUPS_NO_MEMBERS, &["settings-row-detail"]));
                }
                for member in members {
                    let line = hbox(8, &[]);
                    let name = text(&member.name, &[]);
                    name.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
                    name.set_hexpand(true);
                    name.set_tooltip_text(Some(&member.user_id));
                    line.append(&name);
                    if editable {
                        let weak = self.downgrade();
                        let (group_id, user_id) = (id.clone(), member.user_id.clone());
                        let remove = button(DIRECTORY_GROUPS_REMOVE, &[], move || {
                            if let Some(app) = weak.upgrade() {
                                app.change_directory_group_member(&group_id, &user_id, false);
                            }
                        });
                        let label = directory_group_remove_label(member);
                        widgets::name(&remove, &label);
                        remove.set_tooltip_text(Some(&label));
                        remove.set_sensitive(!busy);
                        line.append(&remove);
                    }
                    editor.append(&line);
                }
                if editable && !ui.candidates.is_empty() {
                    let line = hbox(8, &[]);
                    let mut names = vec![DIRECTORY_GROUPS_CHOOSE_MEMBER];
                    names.extend(ui.candidates.iter().map(|person| person.name.as_str()));
                    let picker = gtk::DropDown::from_strings(&names);
                    widgets::name(&picker, DIRECTORY_GROUPS_CHOOSE_MEMBER);
                    let chosen = ui
                        .choice
                        .as_ref()
                        .and_then(|choice| ui.candidates.iter().position(|p| &p.user_id == choice))
                        .map_or(0, |index| index as u32 + 1);
                    picker.set_selected(chosen);
                    picker.set_hexpand(true);
                    let weak = self.downgrade();
                    let (group_id, candidates) = (id.clone(), ui.candidates.clone());
                    let add = button(DIRECTORY_GROUPS_ADD_MEMBER, &[], move || {
                        let Some(app) = weak.upgrade() else { return };
                        let choice = app.with_state(|state| state.directory_groups.choice.clone());
                        if let Some(user_id) =
                            choice.filter(|id| candidates.iter().any(|p| &p.user_id == id))
                        {
                            app.change_directory_group_member(&group_id, &user_id, true);
                        }
                    });
                    add.set_sensitive(!busy && chosen > 0);
                    let weak = self.downgrade();
                    let (button_ref, candidates) = (add.downgrade(), ui.candidates.clone());
                    picker.connect_selected_notify(move |picker| {
                        let index = picker.selected() as usize;
                        let choice = index
                            .checked_sub(1)
                            .and_then(|index| candidates.get(index))
                            .map(|person| person.user_id.clone());
                        if let Some(button) = button_ref.upgrade() {
                            button.set_sensitive(choice.is_some());
                        }
                        if let Some(app) = weak.upgrade() {
                            app.update_state(|state| state.directory_groups.choice = choice);
                        }
                    });
                    picker.set_sensitive(!busy);
                    line.append(&picker);
                    line.append(&add);
                    editor.append(&line);
                }
            }
            None if ui.members_hidden => {}
            None if ui.members_message.is_none() => {
                editor.append(&text(
                    DIRECTORY_GROUPS_MEMBERS_LOADING,
                    &["settings-row-detail"],
                ));
            }
            None => {
                let weak = self.downgrade();
                let group_id = id.clone();
                let retry = button(DIRECTORY_GROUPS_RETRY, &[], move || {
                    if let Some(app) = weak.upgrade() {
                        app.load_directory_group_members(&group_id);
                    }
                });
                retry.set_sensitive(!busy);
                retry.set_halign(gtk::Align::Start);
                editor.append(&retry);
            }
        }
        if editable {
            if ui.confirming_retire {
                let confirm = vbox(6, &[]);
                confirm.append(&text(&directory_group_retire_question(group), &[]).wrapped());
                let actions = hbox(8, &[]);
                let weak = self.downgrade();
                let group_id = id.clone();
                let retire = button(
                    DIRECTORY_GROUPS_CONFIRM_RETIRE,
                    &["destructive-action"],
                    move || {
                        if let Some(app) = weak.upgrade() {
                            app.change_directory_groups(Change::Retire(group_id.clone()));
                        }
                    },
                );
                retire.set_sensitive(!busy);
                actions.append(&retire);
                let weak = self.downgrade();
                actions.append(&button(DIRECTORY_GROUPS_CANCEL, &[], move || {
                    if let Some(app) = weak.upgrade() {
                        app.update_state(|state| state.directory_groups.confirming_retire = false);
                        app.render_settings();
                    }
                }));
                confirm.append(&actions);
                editor.append(&confirm);
            } else {
                let weak = self.downgrade();
                let ask = button(
                    DIRECTORY_GROUPS_RETIRE,
                    &["destructive-action"],
                    move || {
                        if let Some(app) = weak.upgrade() {
                            app.update_state(|state| {
                                state.directory_groups.confirming_retire = true
                            });
                            app.render_settings();
                        }
                    },
                );
                ask.set_sensitive(!busy);
                ask.set_halign(gtk::Align::Start);
                editor.append(&ask);
            }
        }
        editor
    }

    pub fn load_directory_groups(&self) {
        let start = self.update_state(|state| {
            let ui = &mut state.directory_groups;
            if !state.core_connected || ui.loading {
                return false;
            }
            ui.loading = true;
            true
        });
        if !start {
            return;
        }
        let identity = self.with_state(|state| state.request_identity_revision);
        self.call::<desktop_method::DirectoryGroupsList>(NoParams {}, move |app, result| {
            app.update_state(|state| {
                state.directory_groups.loading = false;
                if state.request_identity_revision == identity {
                    show_groups(&mut state.directory_groups, result.ok());
                }
            });
            app.render_settings();
        });
        self.render_settings();
    }

    fn change_directory_groups(&self, change: Change) {
        let start = self.update_state(|state| {
            let ui = &mut state.directory_groups;
            if !state.core_connected || ui.busy {
                return false;
            }
            ui.busy = true;
            ui.message = None;
            ui.confirming_retire = false;
            true
        });
        if !start {
            return;
        }
        let identity = self.with_state(|state| state.request_identity_revision);
        let created = matches!(change, Change::Create(_));
        let done =
            move |app: &App, result: Result<DirectoryGroupsAnswer, crate::bridge::CoreError>| {
                app.update_state(|state| {
                    let ui = &mut state.directory_groups;
                    ui.busy = false;
                    if state.request_identity_revision != identity {
                        return;
                    }
                    let answer = result.ok();
                    if created
                        && answer
                            .as_ref()
                            .is_some_and(|a| a.outcome == DirectoryGroupsOutcome::Ok)
                    {
                        ui.new_name.clear();
                    }
                    show_groups(ui, answer);
                });
                let selected = app.with_state(|state| state.directory_groups.selected.clone());
                if let Some(selected) = selected {
                    app.load_directory_group_members(&selected);
                }
                app.render_settings();
            };
        match change {
            Change::Create(display_name) => self.call::<desktop_method::DirectoryGroupsCreate>(
                DirectoryGroupCreateParams { display_name },
                done,
            ),
            Change::Rename(group_id, display_name) => self
                .call::<desktop_method::DirectoryGroupsRename>(
                    DirectoryGroupRenameParams {
                        group_id,
                        display_name,
                    },
                    done,
                ),
            Change::Retire(group_id) => self.call::<desktop_method::DirectoryGroupsRetire>(
                DirectoryGroupParams { group_id },
                done,
            ),
        }
        self.render_settings();
    }

    /// Opens `group_id`, or closes it when it is open.
    fn select_directory_group(&self, group_id: &str) {
        let opened = self.update_state(|state| {
            let ui = &mut state.directory_groups;
            ui.members = None;
            ui.members_hidden = false;
            ui.candidates.clear();
            ui.choice = None;
            ui.members_message = None;
            ui.confirming_retire = false;
            if ui.selected.as_deref() == Some(group_id) {
                ui.selected = None;
                return false;
            }
            ui.selected = Some(group_id.to_owned());
            ui.rename = ui
                .groups
                .iter()
                .flatten()
                .find(|group| group.group_id == group_id)
                .and_then(|group| group.display_name.clone())
                .unwrap_or_default();
            true
        });
        if opened {
            self.load_directory_group_members(group_id);
        }
        self.render_settings();
    }

    fn load_directory_group_members(&self, group_id: &str) {
        let identity = self.with_state(|state| state.request_identity_revision);
        let id = group_id.to_owned();
        self.call::<desktop_method::DirectoryGroupsMembers>(
            DirectoryGroupParams {
                group_id: group_id.to_owned(),
            },
            move |app, result| {
                app.update_state(|state| {
                    if state.request_identity_revision == identity {
                        show_members(&mut state.directory_groups, &id, result.ok());
                    }
                });
                app.render_settings();
            },
        );
    }

    fn change_directory_group_member(&self, group_id: &str, user_id: &str, adding: bool) {
        let start = self.update_state(|state| {
            let ui = &mut state.directory_groups;
            if !state.core_connected || ui.busy {
                return false;
            }
            ui.busy = true;
            ui.members_message = None;
            true
        });
        if !start {
            return;
        }
        let identity = self.with_state(|state| state.request_identity_revision);
        let id = group_id.to_owned();
        let done = move |app: &App, result: Result<DirectoryGroupMembersAnswer, crate::bridge::CoreError>| {
            app.update_state(|state| {
                state.directory_groups.busy = false;
                if state.request_identity_revision == identity {
                    show_members(&mut state.directory_groups, &id, result.ok());
                }
            });
            app.render_settings();
        };
        let params = DirectoryGroupMemberParams {
            group_id: group_id.to_owned(),
            user_id: user_id.to_owned(),
        };
        if adding {
            self.call::<desktop_method::DirectoryGroupsMembersAdd>(params, done);
        } else {
            self.call::<desktop_method::DirectoryGroupsMembersRemove>(params, done);
        }
        self.render_settings();
    }
}

/// Shows a groups answer; `None` (the core could not be asked) keeps the
/// groups shown with a short message.
fn show_groups(ui: &mut DirectoryGroupsUi, answer: Option<DirectoryGroupsAnswer>) {
    let Some(answer) = answer else {
        ui.message = Some(DIRECTORY_GROUPS_LOAD_FAILED.into());
        if ui.answer.is_none() {
            ui.answer = Some(DirectoryGroupsAnswer {
                outcome: DirectoryGroupsOutcome::Outage,
                can_manage: false,
                groups: None,
                message: None,
            });
        }
        return;
    };
    if let Some(groups) = &answer.groups {
        ui.groups = Some(groups.clone());
    }
    ui.message = directory_groups_notice(&answer);
    ui.answer = Some(answer);
    let still_listed = ui.selected.as_ref().is_some_and(|selected| {
        ui.groups
            .iter()
            .flatten()
            .any(|group| &group.group_id == selected)
    });
    if !still_listed {
        ui.selected = None;
        ui.members = None;
        ui.members_hidden = false;
        ui.candidates.clear();
        ui.choice = None;
    }
}

/// Shows a members answer for `group_id`, if it is still the one open.
fn show_members(
    ui: &mut DirectoryGroupsUi,
    group_id: &str,
    answer: Option<DirectoryGroupMembersAnswer>,
) {
    if ui.selected.as_deref() != Some(group_id) {
        return;
    }
    let Some(answer) = answer else {
        ui.members_message = Some(DIRECTORY_GROUPS_MEMBERS_FAILED.into());
        return;
    };
    // Not known to be empty: the count shown stays.
    ui.members_hidden = directory_group_members_hidden(&answer);
    if ui.members_hidden {
        ui.members = None;
    }
    if let Some(members) = &answer.members {
        let count = members.len() as u32;
        if let Some(group) = ui
            .groups
            .iter_mut()
            .flatten()
            .find(|group| group.group_id == group_id)
        {
            group.member_count = Some(count);
        }
        ui.members = Some(members.clone());
    }
    ui.candidates = answer.candidates;
    if !ui
        .choice
        .as_ref()
        .is_some_and(|choice| ui.candidates.iter().any(|person| &person.user_id == choice))
    {
        ui.choice = None;
    }
    ui.members_message = if ui.members_hidden {
        Some(
            answer
                .message
                .unwrap_or_else(|| DIRECTORY_GROUPS_MEMBERS_ADMIN_ONLY.into()),
        )
    } else {
        answer.message
    };
    if answer.outcome == DirectoryGroupsOutcome::AdminOnly {
        if let Some(groups) = ui.answer.as_mut() {
            groups.can_manage = false;
            groups.outcome = DirectoryGroupsOutcome::AdminOnly;
        }
    }
}
