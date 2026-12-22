//! The `directory_groups.*` calls behind Settings › Account › Groups, and
//! how each answer is shown.

use super::*;
use agent_relay_desktop_core::contract::directory_groups::{
    DirectoryGroupCreateParams, DirectoryGroupMemberParams, DirectoryGroupMembersAnswer,
    DirectoryGroupParams, DirectoryGroupRenameParams,
};
use agent_relay_desktop_core::contract::method as desktop_method;
use agent_relay_node::relay::contract::NoParams;

/// One change to the groups.
pub(super) enum Change {
    Create(String),
    Rename(String, String),
    Retire(String),
}

impl App {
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

    pub(super) fn change_directory_groups(&self, change: Change) {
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
    pub(super) fn select_directory_group(&self, group_id: &str) {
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

    pub(super) fn load_directory_group_members(&self, group_id: &str) {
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

    pub(super) fn change_directory_group_member(
        &self,
        group_id: &str,
        user_id: &str,
        adding: bool,
    ) {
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
