//! One opened group in Settings › Account › Groups: rename, its members
//! with Remove, Add member, and Retire group with its confirmation.

use super::calls::Change;
use super::*;
use agent_relay_desktop_core::contract::directory_groups::DirectoryGroupMember;

impl App {
    pub(super) fn directory_group_editor(
        &self,
        group: &DirectoryGroup,
        ui: &DirectoryGroupsUi,
        editable: bool,
        busy: bool,
    ) -> gtk::Box {
        let editor = vbox(10, &[]);
        if editable {
            editor.append(&self.directory_group_rename_row(group, ui, busy));
        }
        if let Some(message) = &ui.members_message {
            editor.append(&text(message, &["warn"]).wrapped());
        }
        self.directory_group_members(&editor, group, ui, editable, busy);
        if editable {
            editor.append(&self.directory_group_retire_row(group, ui.confirming_retire, busy));
        }
        editor
    }

    /// **Group name** with **Rename**, enabled for a valid, changed name.
    fn directory_group_rename_row(
        &self,
        group: &DirectoryGroup,
        ui: &DirectoryGroupsUi,
        busy: bool,
    ) -> gtk::Box {
        let row = hbox(8, &[]);
        let entry = name_entry(&ui.rename, None, DIRECTORY_GROUPS_GROUP_NAME);
        let weak = self.downgrade();
        let (typed, group_id) = (entry.clone(), group.group_id.clone());
        let rename = button(DIRECTORY_GROUPS_RENAME, &[], move || {
            let name = directory_group_valid_name(&typed.text());
            if let (Some(app), Some(name)) = (weak.upgrade(), name) {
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
        row
    }

    /// The members, the add-member picker, or why they are not shown.
    fn directory_group_members(
        &self,
        editor: &gtk::Box,
        group: &DirectoryGroup,
        ui: &DirectoryGroupsUi,
        editable: bool,
        busy: bool,
    ) {
        let Some(members) = &ui.members else {
            if let Some(placeholder) = self.directory_group_members_placeholder(group, ui, busy) {
                editor.append(&placeholder);
            }
            return;
        };
        if members.is_empty() {
            editor.append(&text(DIRECTORY_GROUPS_NO_MEMBERS, &["settings-row-detail"]));
        }
        for member in members {
            editor.append(&self.directory_group_member_line(group, member, editable, busy));
        }
        if editable && !ui.candidates.is_empty() {
            editor.append(&self.directory_group_add_row(group, ui, busy));
        }
    }

    /// While members are unknown: nothing when only admins may read them,
    /// *Loading members…*, or Retry after a failure.
    fn directory_group_members_placeholder(
        &self,
        group: &DirectoryGroup,
        ui: &DirectoryGroupsUi,
        busy: bool,
    ) -> Option<gtk::Widget> {
        if ui.members_hidden {
            return None;
        }
        if ui.members_message.is_none() {
            let loading = text(DIRECTORY_GROUPS_MEMBERS_LOADING, &["settings-row-detail"]);
            return Some(loading.upcast());
        }
        let weak = self.downgrade();
        let group_id = group.group_id.clone();
        let retry = button(DIRECTORY_GROUPS_RETRY, &[], move || {
            if let Some(app) = weak.upgrade() {
                app.load_directory_group_members(&group_id);
            }
        });
        retry.set_sensitive(!busy);
        retry.set_halign(gtk::Align::Start);
        Some(retry.upcast())
    }

    fn directory_group_member_line(
        &self,
        group: &DirectoryGroup,
        member: &DirectoryGroupMember,
        editable: bool,
        busy: bool,
    ) -> gtk::Box {
        let line = hbox(8, &[]);
        let name = text(&member.name, &[]);
        name.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        name.set_hexpand(true);
        name.set_tooltip_text(Some(&member.user_id));
        line.append(&name);
        if !editable {
            return line;
        }
        let weak = self.downgrade();
        let (group_id, user_id) = (group.group_id.clone(), member.user_id.clone());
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
        line
    }

    /// **Choose a member** with **Add member**: workspace members not in
    /// the group.
    fn directory_group_add_row(
        &self,
        group: &DirectoryGroup,
        ui: &DirectoryGroupsUi,
        busy: bool,
    ) -> gtk::Box {
        let line = hbox(8, &[]);
        let candidates = ui.candidates.clone();
        let mut names = vec![DIRECTORY_GROUPS_CHOOSE_MEMBER];
        names.extend(candidates.iter().map(|person| person.name.as_str()));
        let picker = gtk::DropDown::from_strings(&names);
        widgets::name(&picker, DIRECTORY_GROUPS_CHOOSE_MEMBER);
        let chosen = chosen_index(&candidates, ui.choice.as_deref());
        picker.set_selected(chosen);
        picker.set_hexpand(true);
        let weak = self.downgrade();
        let (group_id, offered) = (group.group_id.clone(), candidates.clone());
        let add = button(DIRECTORY_GROUPS_ADD_MEMBER, &[], move || {
            let Some(app) = weak.upgrade() else { return };
            let choice = app.with_state(|state| state.directory_groups.choice.clone());
            let offered_choice = choice.filter(|id| offered.iter().any(|p| &p.user_id == id));
            if let Some(user_id) = offered_choice {
                app.change_directory_group_member(&group_id, &user_id, true);
            }
        });
        add.set_sensitive(!busy && chosen > 0);
        let weak = self.downgrade();
        let button_ref = add.downgrade();
        picker.connect_selected_notify(move |picker| {
            let choice = chosen_member(&candidates, picker.selected());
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
        line
    }

    /// **Retire group…**, or its question with **Retire group** and
    /// **Cancel**.
    fn directory_group_retire_row(
        &self,
        group: &DirectoryGroup,
        confirming: bool,
        busy: bool,
    ) -> gtk::Widget {
        if !confirming {
            let ask = self.retire_confirming_button(
                DIRECTORY_GROUPS_RETIRE,
                &["destructive-action"],
                true,
            );
            ask.set_sensitive(!busy);
            ask.set_halign(gtk::Align::Start);
            return ask.upcast();
        }
        let confirm = vbox(6, &[]);
        confirm.append(&text(&directory_group_retire_question(group), &[]).wrapped());
        let actions = hbox(8, &[]);
        let weak = self.downgrade();
        let group_id = group.group_id.clone();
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
        actions.append(&self.retire_confirming_button(DIRECTORY_GROUPS_CANCEL, &[], false));
        confirm.append(&actions);
        confirm.upcast()
    }

    /// A button that asks (`true`) or stops asking (`false`) to retire.
    fn retire_confirming_button(
        &self,
        label: &str,
        classes: &[&str],
        confirming: bool,
    ) -> gtk::Button {
        let weak = self.downgrade();
        button(label, classes, move || {
            if let Some(app) = weak.upgrade() {
                app.update_state(|state| state.directory_groups.confirming_retire = confirming);
                app.render_settings();
            }
        })
    }
}

/// A group-name entry, at most one character over the limit so an over-long
/// name stays visible and disables its button.
pub(super) fn name_entry(value: &str, placeholder: Option<&str>, name: &str) -> gtk::Entry {
    let entry = gtk::Entry::new();
    entry.set_placeholder_text(placeholder);
    entry.set_max_length(DIRECTORY_GROUP_NAME_LIMIT as i32 + 1);
    entry.set_text(value);
    entry.set_hexpand(true);
    widgets::name(&entry, name);
    entry
}

/// The picker row for `choice`: 0 is *Choose a member*.
fn chosen_index(candidates: &[DirectoryGroupMember], choice: Option<&str>) -> u32 {
    choice
        .and_then(|choice| candidates.iter().position(|p| p.user_id == choice))
        .map_or(0, |index| index as u32 + 1)
}

/// The member at picker row `selected`, or `None` for *Choose a member*.
fn chosen_member(candidates: &[DirectoryGroupMember], selected: u32) -> Option<String> {
    (selected as usize)
        .checked_sub(1)
        .and_then(|index| candidates.get(index))
        .map(|person| person.user_id.clone())
}
