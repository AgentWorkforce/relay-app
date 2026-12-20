//! Claude Code › Sharing: the Claude Code config folders whose sessions this
//! computer finds and uploads, and the cloud-sessions opt-in.

use super::app::App;
use super::settings_page::SettingRow;
use super::state::{Page, Pane};
use super::widgets::{
    self, button, hbox, notice, settings_divider, settings_row, settings_section, text, vbox,
    LabelStyle, Tone,
};
use crate::models::{
    claude_account_sign_in_opened, claude_cloud_health_detail, claude_cloud_health_label,
    claude_code_sign_in_offered, claude_folder_detail, claude_folder_display_path,
    claude_folder_removable, claude_folders_adding, claude_folders_removing, person_home,
    CLAUDE_ACCOUNT_ADD, CLAUDE_ACCOUNT_ADD_HELP, CLAUDE_CLOUD_SESSIONS_DETAIL,
    CLAUDE_CLOUD_SESSIONS_TITLE, CLAUDE_CODE_SIGN_IN, CLAUDE_CODE_SIGN_IN_HELP, CLAUDE_FOLDERS_ADD,
    CLAUDE_FOLDERS_ADD_HELP, CLAUDE_FOLDERS_DETAIL, CLAUDE_FOLDERS_NOT_SHARED,
    CLAUDE_FOLDERS_REMOVE, CLAUDE_FOLDERS_SHARE_HELP, CLAUDE_FOLDERS_TITLE,
};
use agent_relay_desktop_core::contract::account::ClaudeCloudHealth;
use agent_relay_node::relay::contract::agents::{
    ClaudeConfigDir, ClaudeConfigDirChange, SettingsChange,
};
use agent_relay_node::relay::contract::NoParams;
use gtk::{gio, prelude::*};
use gtk4 as gtk;

const CLAUDE_SHARING_TITLE: &str = "Sharing";
const FOLDERS_KEY: &str = "provider.claude.folders";

/// The widget name of the Claude cloud-session health line, which an
/// uploader update compares before drawing Claude's page again.
const CLAUDE_CLOUD_HEALTH_NAME: &str = "claude-cloud-health";
/// The widget name of "Sign in to Claude Code", whose coming or going an
/// uploader update also redraws for.
const CLAUDE_CODE_SIGN_IN_NAME: &str = "claude-code-sign-in";

/// What Claude's page shows under cloud sessions: the health line, and
/// whether "Sign in to Claude Code" is offered.
type ClaudeCloudShown = (String, bool);

/// The health line under Claude Code cloud sessions: its state, then why and
/// when it last worked.
fn claude_cloud_health_line(health: Option<&ClaudeCloudHealth>) -> String {
    format!(
        "{} · {}",
        claude_cloud_health_label(health),
        claude_cloud_health_detail(health, &chrono::Local)
    )
}

/// How many watched folders are shared, in a few words, as on the Mac.
fn claude_folders_summary(folders: &[ClaudeConfigDir]) -> String {
    let shared = folders.iter().filter(|folder| folder.shared).count();
    match (folders.len(), shared) {
        (0, _) => "No folders found".into(),
        (_, 0) => CLAUDE_FOLDERS_NOT_SHARED.into(),
        (1, 1) => "Shared".into(),
        (all, shared) if all == shared => format!("All {all} shared"),
        (all, shared) => format!("{shared} of {all} shared"),
    }
}

impl App {
    /// The health line Claude's page should show now, and whether it offers
    /// Claude Code's sign-in; `None` while cloud sessions are off or the
    /// folders are not reported yet, when no line is drawn.
    fn claude_cloud_health_wanted(&self) -> Option<ClaudeCloudShown> {
        self.with_state(|state| {
            let settings = state.settings.as_ref()?;
            settings.claude_config_dirs.as_ref()?;
            settings.claude_cloud_sessions.filter(|on| *on)?;
            let health = state
                .status
                .as_ref()
                .and_then(|status| status.claude_cloud.clone());
            Some((
                claude_cloud_health_line(health.as_ref()),
                claude_code_sign_in_offered(health.as_ref()),
            ))
        })
    }

    /// Draws Claude's provider page again after an uploader update only when
    /// the Claude cloud-session health line, or whether it offers Claude
    /// Code's sign-in, no longer matches, so an update that changes nothing
    /// there leaves the page, and any field being edited in it, as it is.
    pub(in crate::ui) fn refresh_claude_cloud_health(&self) {
        let claude = self.page() == Page::Settings(Pane::Tools)
            && self.with_state(|state| {
                !state.tools.provider_overview
                    && state.tools.provider_id.as_deref() == Some("claude")
            });
        if !claude {
            return;
        }
        let Some(shell) = self.shell() else {
            return;
        };
        let mut line = None;
        let mut sign_in = false;
        widgets::walk(shell.settings.column.upcast_ref(), &mut |widget| {
            if widget.widget_name() == CLAUDE_CLOUD_HEALTH_NAME {
                line = widget.tooltip_text().map(|line| line.to_string());
            } else if widget.widget_name() == CLAUDE_CODE_SIGN_IN_NAME {
                sign_in = true;
            }
        });
        let shown = line.map(|line| (line, sign_in));
        if shown != self.claude_cloud_health_wanted() {
            self.render_settings();
        }
    }

    /// Every Claude Code config folder whose sessions this computer finds
    /// and uploads, and why; folders added here can be removed here. `None`
    /// until the core reports them.
    pub(super) fn claude_folders_section(&self) -> Option<gtk::Box> {
        let (folders, cloud, health, error, account) = self.with_state(|state| {
            let settings = state.settings.as_ref();
            (
                settings.and_then(|settings| settings.claude_config_dirs.clone()),
                settings.and_then(|settings| settings.claude_cloud_sessions),
                state
                    .status
                    .as_ref()
                    .and_then(|status| status.claude_cloud.clone()),
                state.claude_folders_error.clone(),
                (
                    state.claude_account_note.clone(),
                    state.claude_account_error.clone(),
                ),
            )
        });
        let folders = folders?;
        let (section, group) = settings_section(CLAUDE_SHARING_TITLE, None);
        group.append(&self.claude_folders_disclosure(&folders));
        if let Some(cloud) = cloud {
            settings_divider(&group, 62);
            group.append(&self.claude_cloud_row(cloud, health.as_ref()));
        }
        super::settings_account_lines::append_account_lines(
            &group,
            account.0.as_deref(),
            account.1.as_deref(),
        );
        if let Some(error) = error {
            settings_divider(&group, 62);
            let footer = hbox(8, &[]);
            widgets::pad(&footer, 12, Some(16), None);
            footer.append(&notice(&error, Tone::Error));
            group.append(&footer);
        }
        Some(section)
    }

    /// The watched folders behind one summary row. The upload explanation
    /// opens with the switches; the open state survives status refreshes.
    fn claude_folders_disclosure(&self, folders: &[ClaudeConfigDir]) -> gtk::Expander {
        // The arrow sits in the icon column, so the title lines up with the
        // other rows' titles; the folders open indented beneath it.
        let heading = hbox(12, &[]);
        super::zoom::margins(&heading, 12, 16, 12, 22);
        // Both wrap, as other rows' titles do, so the heading never sets
        // the page's width at a large zoom.
        let title = text(CLAUDE_FOLDERS_TITLE, &["settings-row-title"]).wrapped();
        title.set_hexpand(true);
        heading.append(&title);
        let summary = text(&claude_folders_summary(folders), &["settings-row-detail"]).wrapped();
        summary.set_xalign(1.0);
        summary.set_justify(gtk::Justification::Right);
        heading.append(&summary);
        widgets::action_cursor(&heading);
        let disclosure = gtk::Expander::builder().label_widget(&heading).build();
        disclosure.set_widget_name("claude-folders");
        disclosure.set_margin_start(16);
        disclosure.set_expanded(
            self.with_state(|state| state.settings_details_open.contains(FOLDERS_KEY)),
        );
        let weak = self.downgrade();
        disclosure.connect_expanded_notify(move |disclosure| {
            if let Some(app) = weak.upgrade() {
                app.update_state(|state| {
                    if disclosure.is_expanded() {
                        state.settings_details_open.insert(FOLDERS_KEY.into());
                    } else {
                        state.settings_details_open.remove(FOLDERS_KEY);
                    }
                });
            }
        });
        let rows = vbox(0, &[]);
        let detail = text(CLAUDE_FOLDERS_DETAIL, &["settings-row-detail"]).wrapped();
        super::zoom::margins(&detail, 0, 16, 8, 54);
        rows.append(&detail);
        self.claude_folder_rows(&rows, folders);
        disclosure.set_child(Some(&rows));
        disclosure
    }

    fn claude_folder_rows(&self, group: &gtk::Box, folders: &[ClaudeConfigDir]) {
        let home = person_home();
        for folder in folders {
            settings_divider(group, 62);
            let accessory = hbox(8, &[]);
            if claude_folder_removable(folder) {
                let without = claude_folders_removing(&folder.path, folders);
                accessory.append(&button(
                    CLAUDE_FOLDERS_REMOVE,
                    &[],
                    self.on(move |app| app.set_claude_folders(without.clone())),
                ));
            }
            let switch = gtk::Switch::new();
            switch.set_active(folder.shared);
            switch.set_valign(gtk::Align::Center);
            switch.set_tooltip_text(Some(CLAUDE_FOLDERS_SHARE_HELP));
            widgets::name(&switch, CLAUDE_FOLDERS_SHARE_HELP);
            let weak = self.downgrade();
            let path = folder.path.clone();
            switch.connect_active_notify(move |switch| {
                if let Some(app) = weak.upgrade().filter(|app| !app.inner.updating.get()) {
                    app.share_claude_folder(&path, switch.is_active());
                }
            });
            accessory.append(&switch);
            let (row, _) = settings_row(
                &claude_folder_display_path(&folder.path, &home),
                &claude_folder_detail(folder),
                "folder-symbolic",
                Some(accessory.upcast_ref()),
                &[],
            );
            row.set_tooltip_text(Some(&folder.path));
            group.append(&row);
        }
        settings_divider(group, 62);
        let folders = folders.to_vec();
        let account = button(
            CLAUDE_ACCOUNT_ADD,
            &[],
            self.on(|app| app.add_claude_account()),
        );
        account.set_tooltip_text(Some(CLAUDE_ACCOUNT_ADD_HELP));
        let add = button(
            CLAUDE_FOLDERS_ADD,
            &[],
            self.on(move |app| app.choose_claude_folder(folders.clone())),
        );
        add.set_tooltip_text(Some(CLAUDE_FOLDERS_ADD_HELP));
        let buttons = hbox(8, &[]);
        buttons.append(&account);
        buttons.append(&add);
        buttons.set_halign(gtk::Align::End);
        widgets::pad(&buttons, 10, Some(16), None);
        group.append(&buttons);
    }

    /// The opt-in for claude.ai cloud sessions, with its consent detail and,
    /// while on, how syncing is going.
    fn claude_cloud_row(&self, cloud: bool, health: Option<&ClaudeCloudHealth>) -> gtk::Box {
        let switch = gtk::Switch::new();
        switch.set_active(cloud);
        switch.set_valign(gtk::Align::Center);
        widgets::name(&switch, CLAUDE_CLOUD_SESSIONS_TITLE);
        let weak = self.downgrade();
        switch.connect_active_notify(move |switch| {
            if let Some(app) = weak.upgrade().filter(|app| !app.inner.updating.get()) {
                app.set_claude_cloud_sessions(switch.is_active());
            }
        });
        let health_label = claude_cloud_health_label(health);
        let mut extra: Vec<gtk::Widget> = Vec::new();
        if cloud {
            let line = claude_cloud_health_line(health);
            let shown = notice(
                &line,
                if health_label == "Working" {
                    Tone::Ok
                } else if health_label == "Checking" {
                    Tone::Neutral
                } else {
                    Tone::Warn
                },
            );
            shown.set_widget_name(CLAUDE_CLOUD_HEALTH_NAME);
            shown.set_tooltip_text(Some(&line));
            extra.push(shown.upcast());
            if claude_code_sign_in_offered(health) {
                let sign_in = button(
                    CLAUDE_CODE_SIGN_IN,
                    &[],
                    self.on(|app| app.sign_in_to_claude_code()),
                );
                sign_in.set_widget_name(CLAUDE_CODE_SIGN_IN_NAME);
                sign_in.set_tooltip_text(Some(CLAUDE_CODE_SIGN_IN_HELP));
                sign_in.set_halign(gtk::Align::Start);
                extra.push(sign_in.upcast());
            }
        }
        settings_row(
            CLAUDE_CLOUD_SESSIONS_TITLE,
            CLAUDE_CLOUD_SESSIONS_DETAIL,
            "weather-overcast-symbolic",
            Some(switch.upcast_ref()),
            &extra,
        )
        .0
    }

    /// Asks for a folder and adds it to the watched Claude Code folders.
    fn choose_claude_folder(&self, folders: Vec<ClaudeConfigDir>) {
        let chooser = gtk::FileChooserNative::new(
            Some(CLAUDE_FOLDERS_ADD.trim_end_matches('…')),
            Some(self.window()),
            gtk::FileChooserAction::SelectFolder,
            Some("Add"),
            Some("Cancel"),
        );
        if let Some(home) = agent_relay_node::platform::home_dir() {
            let _ = chooser.set_current_folder(Some(&gio::File::for_path(home)));
        }
        // The chooser must outlive this call; its answer releases it.
        let held = std::rc::Rc::new(std::cell::RefCell::new(Some(chooser.clone())));
        let weak = self.downgrade();
        chooser.connect_response(move |chooser, response| {
            let path = (response == gtk::ResponseType::Accept)
                .then(|| chooser.file().and_then(|file| file.path()))
                .flatten();
            if let (Some(path), Some(app)) = (path, weak.upgrade()) {
                app.set_claude_folders(claude_folders_adding(&path.to_string_lossy(), &folders));
            }
            held.borrow_mut().take();
        });
        chooser.show();
    }

    /// Shares a watched Claude Code folder's sessions, or stops sharing them.
    pub fn share_claude_folder(&self, path: &str, shared: bool) {
        self.set_setting(
            SettingsChange {
                claude_config_dir: Some(ClaudeConfigDirChange {
                    path: path.to_string(),
                    shared: Some(shared),
                }),
                ..SettingsChange::default()
            },
            SettingRow::ClaudeFolders,
        );
    }

    /// Opens Claude Code's own sign-in (`claude_cloud.sign_in`) in a terminal
    /// window; a refusal shows under the section, as the core worded it.
    pub fn sign_in_to_claude_code(&self) {
        self.call::<agent_relay_desktop_core::contract::method::ClaudeCloudSignIn>(
            NoParams {},
            |app, result| {
                let error = result.err().map(|error| error.message);
                app.update_state(|state| state.claude_folders_error = error);
                app.render_settings();
            },
        );
    }

    /// Adds another Claude account (`claude_account.add`): opens Claude
    /// Code's sign-in for a new `.claude-<n>` folder. A refusal shows under
    /// the section as the core worded it, selectable; Linux's "run this" as
    /// a note.
    pub fn add_claude_account(&self) {
        self.call::<agent_relay_desktop_core::contract::method::ClaudeAccountAdd>(
            NoParams {},
            |app, result| {
                let home = person_home();
                let result = result
                    .map(|added| {
                        claude_account_sign_in_opened(&added.path, &home, &added.not_shared)
                    })
                    .map_err(|error| error.message);
                let (note, error) = super::settings_account_lines::account_outcome(result);
                app.update_state(|state| {
                    state.claude_account_note = note;
                    state.claude_account_error = error;
                });
                app.render_settings();
            },
        );
    }

    pub fn set_claude_cloud_sessions(&self, on: bool) {
        self.set_setting(
            SettingsChange {
                claude_cloud_sessions: Some(on),
                ..SettingsChange::default()
            },
            SettingRow::ClaudeFolders,
        );
    }

    fn set_claude_folders(&self, added: Vec<String>) {
        self.set_setting(
            SettingsChange {
                claude_config_dirs: Some(added),
                ..SettingsChange::default()
            },
            SettingRow::ClaudeFolders,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folders(shared: &[bool]) -> Vec<ClaudeConfigDir> {
        shared
            .iter()
            .enumerate()
            .map(|(index, &shared)| ClaudeConfigDir {
                path: format!("/f{index}"),
                origin: "default".into(),
                shared,
            })
            .collect()
    }

    #[test]
    fn adding_a_claude_account_is_worded_as_on_the_mac() {
        assert_eq!(CLAUDE_ACCOUNT_ADD, "Add Claude Account…");
        assert_eq!(
            CLAUDE_ACCOUNT_ADD_HELP,
            "Sign in to another Claude account. Agent Relay makes a Claude Code folder for it, shares your settings and skills with it, and puts its sessions on the relay"
        );
        assert_eq!(
            claude_account_sign_in_opened("/home/m/.claude-2", "/home/m", &[]),
            "Finish signing in to Claude Code in the window that opened. Agent Relay uses ~/.claude-2 for this account once you have signed in."
        );
        assert_eq!(
            claude_account_sign_in_opened("/home/m/.claude-2", "/home/m", &["skills".into()]),
            "Finish signing in to Claude Code in the window that opened. Agent Relay uses ~/.claude-2 for this account once you have signed in. Agent Relay could not share your skills with it, so this account starts without it."
        );
        assert_eq!(
            claude_account_sign_in_opened(
                "/home/m/.claude-2",
                "/home/m",
                &["skills".into(), "commands".into(), "agents".into()]
            ),
            "Finish signing in to Claude Code in the window that opened. Agent Relay uses ~/.claude-2 for this account once you have signed in. Agent Relay could not share your skills, commands and agents with it, so this account starts without them."
        );
    }

    #[test]
    fn a_windows_profile_path_is_shortened() {
        assert_eq!(
            claude_folder_display_path(r"C:\Users\m\.claude-2", r"C:\Users\m"),
            r"~\.claude-2"
        );
        assert_eq!(
            claude_folder_display_path(r"C:\Users\mo\.claude", r"C:\Users\m"),
            r"C:\Users\mo\.claude"
        );
    }

    /// Settings shortens paths under the home the core resolves: on
    /// Windows the profile, whatever an MSYS2 shell set `HOME` to.
    #[cfg(windows)]
    #[test]
    fn windows_paths_shorten_under_the_profile() {
        let profile = agent_relay_node::platform::home_dir()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        assert_eq!(person_home(), profile);
        if let Some(set) = std::env::var("USERPROFILE")
            .ok()
            .filter(|set| !set.is_empty())
        {
            assert_eq!(profile, set);
        }
        assert_eq!(
            claude_folder_display_path(&format!(r"{profile}\.claude-2"), &person_home()),
            r"~\.claude-2"
        );
    }

    #[test]
    fn folder_disclosure_summarizes_sharing_as_on_the_mac() {
        assert_eq!(claude_folders_summary(&folders(&[])), "No folders found");
        assert_eq!(claude_folders_summary(&folders(&[true])), "Shared");
        assert_eq!(
            claude_folders_summary(&folders(&[true, true])),
            "All 2 shared"
        );
        assert_eq!(
            claude_folders_summary(&folders(&[true, false, true])),
            "2 of 3 shared"
        );
        assert_eq!(claude_folders_summary(&folders(&[false])), "Not shared");
    }
}
