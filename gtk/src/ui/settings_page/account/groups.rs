//! Settings › Account › Groups (`directory_groups.*`): the workspace's
//! directory groups with their member counts. Admins create, rename and
//! retire groups and change their members; everyone else sees them
//! read-only. Laid out and worded as `DirectoryGroupsSection` in the Mac's
//! `DirectoryGroupsSection.swift`. The opened group is drawn in `editor`,
//! and the core calls and their answers live in `calls`.

mod calls;
mod editor;

use super::*;
use crate::models::*;
use crate::ui::state::DirectoryGroupsUi;
use agent_relay_desktop_core::contract::directory_groups::{
    DirectoryGroup, DirectoryGroupsAnswer, DirectoryGroupsOutcome,
};
use calls::Change;
use gtk::glib;

impl App {
    pub(super) fn directory_groups_section(&self, column: &gtk::Box) {
        let (section, group) =
            settings_section(DIRECTORY_GROUPS_TITLE, Some(DIRECTORY_GROUPS_DESCRIPTION));
        widgets::name(&section, "directory-groups");
        let core_connected = self.with_state(|state| state.core_connected);
        self.reload_directory_groups_if_stale(core_connected);
        let ui = self.with_state(|state| state.directory_groups.clone());
        let body = vbox(12, &[]);
        widgets::pad(&body, 20, None, None);
        body.append(&directory_groups_policy());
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
            body.append(&self.directory_group_create_row(&ui, busy));
        }
        self.directory_groups_list(&body, &ui, editable, busy);
        group.append(&body);
        column.append(&section);
    }

    /// Another person or workspace, or never read: read afresh after this
    /// render.
    fn reload_directory_groups_if_stale(&self, core_connected: bool) {
        let identity = self.with_state(|state| state.request_identity_revision);
        let stale = self.with_state(|state| {
            state.directory_groups.identity != Some(identity) && !state.directory_groups.loading
        });
        if !stale || !core_connected {
            return;
        }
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

    /// **New group name** with **Create group**, enabled for a valid name;
    /// Enter creates.
    fn directory_group_create_row(&self, ui: &DirectoryGroupsUi, busy: bool) -> gtk::Box {
        let row = hbox(8, &[]);
        let entry = editor::name_entry(
            &ui.new_name,
            Some(DIRECTORY_GROUPS_NEW_NAME),
            DIRECTORY_GROUPS_NEW_NAME,
        );
        let weak = self.downgrade();
        let typed = entry.clone();
        let create = button(DIRECTORY_GROUPS_CREATE, &[], move || {
            let name = directory_group_valid_name(&typed.text());
            if let (Some(app), Some(name)) = (weak.upgrade(), name) {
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
            if let Some(button) = activate.upgrade().filter(|button| button.is_sensitive()) {
                button.emit_clicked();
            }
        });
        entry.set_sensitive(!busy);
        row.append(&entry);
        row.append(&create);
        row
    }

    /// The groups, *No directory groups yet.*, *Loading groups…*, or Retry.
    fn directory_groups_list(
        &self,
        body: &gtk::Box,
        ui: &DirectoryGroupsUi,
        editable: bool,
        busy: bool,
    ) {
        let Some(groups) = &ui.groups else {
            body.append(&self.directory_groups_placeholder(ui, busy));
            return;
        };
        let listed = ui
            .answer
            .as_ref()
            .is_some_and(|answer| answer.outcome == DirectoryGroupsOutcome::Ok);
        if groups.is_empty() && listed {
            body.append(&text(DIRECTORY_GROUPS_EMPTY, &["settings-row-detail"]));
        }
        for group in groups {
            body.append(&self.directory_group_row(group, ui, editable, busy));
        }
    }

    fn directory_groups_placeholder(&self, ui: &DirectoryGroupsUi, busy: bool) -> gtk::Widget {
        if ui.answer.is_none() {
            return text(DIRECTORY_GROUPS_LOADING, &["settings-row-detail"]).upcast();
        }
        let retry = button(
            DIRECTORY_GROUPS_RETRY,
            &[],
            self.on(App::load_directory_groups),
        );
        retry.set_sensitive(!busy && !ui.loading);
        retry.set_halign(gtk::Align::Start);
        retry.upcast()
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
        let arrow = if open {
            "pan-down-symbolic"
        } else {
            "pan-end-symbolic"
        };
        head.append(&widgets::icon(arrow, 12));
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
            editor.set_margin_start(20);
            row.append(&editor);
        }
        row
    }
}

/// The policy, always shown: tags never grant access.
fn directory_groups_policy() -> gtk::Box {
    let policy = vbox(4, &[]);
    widgets::name(&policy, "directory-groups-policy");
    for line in DIRECTORY_GROUPS_POLICY {
        let row = hbox(6, &[]);
        row.append(&widgets::icon("dialog-information-symbolic", 12));
        row.append(&text(line, &["settings-row-detail"]).wrapped());
        policy.append(&row);
    }
    policy
}
