//! General (startup and updates) and Sharing & privacy (uploads, how long
//! session history is kept, reports). The Mac's `SettingsPaneView.general`,
//! `sharing` and `HistoryRetentionRow` match it.

use super::{toggle_row, SettingRow};
use crate::models::{
    history_retention_choices, history_retention_warning, HISTORY_RETENTION_DETAIL,
    HISTORY_RETENTION_SECTION, HISTORY_RETENTION_TITLE, REPORTS_DETAIL, REPORTS_MORE,
    REPORTS_SECTION, REPORTS_TITLE,
};
use crate::ui::app::App;
use crate::ui::state::{Page, Pane, State};
use crate::ui::widgets::{
    self, hbox, notice, settings_divider, settings_row, settings_section, Tone,
};
use agent_relay_desktop_core::contract::account::SharingMode;
use agent_relay_node::relay::contract::agents::SettingsChange;
use gtk::prelude::*;
use gtk4 as gtk;
use std::hash::{DefaultHasher, Hash, Hasher};

pub(super) const CLAUDE_SESSION_PROMPT_NAME: &str = "claude-session-prompt";

impl App {
    pub(super) fn starting_agents_pane(&self, column: &gtk::Box) {
        if let Some(section) = self.spawn_section() { column.append(&section); return; }
        let (section, group) = settings_section("Starting agents", None);
        group.append(&settings_row("Starting agents is unavailable", "This background service does not report support for starting agents here.", "system-run-symbolic", None, &[]).0);
        column.append(&section);
    }

    pub(super) fn general_pane(&self, column: &gtk::Box) {
        self.appearance_section(column);
        let (section, group) = settings_section("Startup", None);
        let login_item = self.with_state(|state| state.login_item_shown());
        let weak = self.downgrade();
        group.append(&toggle_row(
            "Open at login",
            "Starts Agent Relay and its background service when you log in.",
            "system-shutdown-symbolic",
            login_item.unwrap_or(false),
            login_item.is_some(),
            move |enabled| {
                if let Some(app) = weak.upgrade() {
                    app.change_autostart(enabled);
                }
            },
        ));
        settings_divider(&group, 54);
        let weak = self.downgrade();
        group.append(&toggle_row(
            "Keep agents connected after you quit",
            "Off: quitting takes your agents off the relay and pauses uploads until you open the app again.",
            "system-run-symbolic",
            self.prefs().keeps_agents_connected_after_quit(),
            true,
            move |enabled| {
                if let Some(app) = weak.upgrade() {
                    app.change_keep_connected(enabled);
                }
            },
        ));
        if self.with_state(|state| {
            state.service_state.is_none_or(|service| {
                !service.installed || state.login_item.is_some_and(|gui| gui != service.enabled)
            }) || state.service_error.is_some()
        }) {
            settings_divider(&group, 54);
            group.append(&self.background_service_row());
        }
        column.append(&section);
        self.about_pane(column);
    }

    pub(super) fn sharing_privacy_pane(&self, column: &gtk::Box) {
        self.tagged_uploads(column);
    }

    /// Sharing & privacy as the design lays it out: Upload sessions, On
    /// this computer, Reports, then More.
    fn sharing_privacy_body(&self, column: &gtk::Box) {
        let (analytics, analytics_pending) = self.with_state(|state| {
            (
                state
                    .settings
                    .as_ref()
                    .and_then(|settings| settings.analytics_enabled)
                    .unwrap_or(true),
                state.setting_pending("analytics_enabled"),
            )
        });
        self.upload_sessions_section(column);
        if let Some(row) = self.history_retention_row() {
            let (section, group) = settings_section(HISTORY_RETENTION_SECTION, None);
            group.append(&row);
            column.append(&section);
        }
        let (section, group) = settings_section(REPORTS_SECTION, None);
        let weak = self.downgrade();
        let reports = crate::ui::settings_organization::organization_toggle_row(
            REPORTS_TITLE,
            REPORTS_DETAIL,
            "utilities-system-monitor-symbolic",
            analytics,
            analytics_pending,
            self.organization("analytics_enabled"),
            move |enabled| {
                if let Some(app) = weak.upgrade().filter(|app| !app.inner.updating.get()) {
                    app.set_setting(
                        SettingsChange {
                            analytics_enabled: Some(enabled),
                            ..SettingsChange::default()
                        },
                        SettingRow::Pane,
                    );
                }
            },
        );
        reports.set_tooltip_text(Some(REPORTS_MORE));
        group.append(&reports);
        column.append(&section);
        self.settings_more(column, Pane::Sharing, |more| self.sharing_more(more));
    }

    /// How long this computer keeps local session history, with the note
    /// that history not yet uploaded is kept longer (the Mac's
    /// `HistoryRetentionRow`). Absent in cores without the setting.
    fn history_retention_row(&self) -> Option<gtk::Box> {
        let (days, pending, held) = self.with_state(|state| {
            (
                state
                    .settings
                    .as_ref()
                    .and_then(|settings| settings.history_retention_days),
                state.setting_pending("history_retention_days"),
                uploads_held(state),
            )
        });
        let days = days?;
        let choices = history_retention_choices();
        let labels: Vec<&str> = choices.iter().map(|(_, label)| label.as_str()).collect();
        let choice = gtk::DropDown::from_strings(&labels);
        if let Some(index) = choices.iter().position(|(value, _)| *value == days) {
            choice.set_selected(index as u32);
        }
        choice.set_valign(gtk::Align::Start);
        widgets::name(&choice, HISTORY_RETENTION_TITLE);
        if held {
            choice.add_css_class(HELD_CLASS);
        }
        choice.set_widget_name("history-retention");
        let weak = self.downgrade();
        choice.connect_selected_notify(move |choice| {
            let Some(app) = weak.upgrade().filter(|app| !app.inner.updating.get()) else {
                return;
            };
            let Some((next, _)) = choices.get(choice.selected() as usize) else {
                return;
            };
            if *next != days {
                app.set_setting(
                    SettingsChange {
                        history_retention_days: Some(*next),
                        ..SettingsChange::default()
                    },
                    SettingRow::Pane,
                );
            }
        });
        let accessory = hbox(8, &[]);
        accessory.set_valign(gtk::Align::Start);
        if pending {
            let spinner = gtk::Spinner::new();
            spinner.set_valign(gtk::Align::Center);
            widgets::name(&spinner, "Saving…");
            spinner.start();
            accessory.append(&spinner);
        }
        accessory.append(&choice);
        let extra: Vec<gtk::Widget> = history_retention_warning(days, held)
            .map(|note| notice(&note, Tone::Neutral))
            .into_iter()
            .collect();
        Some(
            settings_row(
                HISTORY_RETENTION_TITLE,
                HISTORY_RETENTION_DETAIL,
                "document-open-recent-symbolic",
                Some(accessory.upcast_ref()),
                &extra,
            )
            .0,
        )
    }

    /// Settings after the uploader changed. Sharing is drawn again. General
    /// holds other controls too, so it is drawn again only when what its
    /// upload rows show changed: a poll that changes nothing keeps focus and
    /// open menus. Claude's provider page is drawn again only when its
    /// cloud-session health line no longer matches.
    pub(in crate::ui) fn render_uploader_settings(&self, pane: Pane) {
        match pane {
            Pane::Sharing if self.general_uploads_changed() => self.render_settings(),
            Pane::Sharing => self.refresh_history_retention(),
            Pane::Tools if self.claude_session_prompt_visibility_changed() => {
                self.render_settings()
            }
            Pane::Tools => self.refresh_claude_cloud_health(),
            _ => {}
        }
    }

    /// Keep the Claude prompt in sync with uploader policy while leaving
    /// unchanged polls free to preserve focus and open disclosures.
    fn claude_session_prompt_visibility_changed(&self) -> bool {
        let wanted = self.with_state(|state| {
            if state.tools.provider_overview || state.tools.provider_id.as_deref() != Some("claude")
            {
                return None;
            }
            Some(
                state.sharing_mode() == Some(SharingMode::Selected)
                    && state
                        .settings
                        .as_ref()
                        .is_some_and(|settings| settings.claude_session_hook.is_some()),
            )
        });
        let (Some(wanted), Some(shell)) = (wanted, self.shell()) else {
            return false;
        };
        let shown = named(
            shell.settings.column.upcast_ref(),
            CLAUDE_SESSION_PROMPT_NAME,
        )
        .is_some();
        shown != wanted
    }

    /// Sharing & privacy, with the last widget tagged by a digest of
    /// everything it shows.
    fn tagged_uploads(&self, column: &gtk::Box) {
        let before = column.last_child();
        self.sharing_privacy_body(column);
        let mut next = before.map_or_else(|| column.first_child(), |widget| widget.next_sibling());
        let mut digest = DefaultHasher::new();
        let mut last = None;
        while let Some(widget) = next {
            shown(&widget, &mut digest);
            next = widget.next_sibling();
            last = Some(widget);
        }
        if let Some(last) = last {
            last.set_widget_name(UPLOADS_NAME);
            last.add_css_class(&format!("uploads-{:x}", digest.finish()));
        }
    }

    fn general_uploads_changed(&self) -> bool {
        let Some(shell) = self.shell() else {
            return false;
        };
        let Some(drawn) = named(shell.settings.column.upcast_ref(), UPLOADS_NAME) else {
            return true;
        };
        let fresh = gtk::Box::new(gtk::Orientation::Vertical, 0);
        self.tagged_uploads(&fresh);
        let tag = fresh.last_child().and_then(|last| {
            last.css_classes()
                .into_iter()
                .find(|class| class.starts_with("uploads-"))
        });
        !tag.is_some_and(|tag| drawn.has_css_class(&tag))
    }

    /// Draws General again when uploads start or stop being held while it
    /// shows, so the session history warning follows a pause, a resume or a
    /// lost connection. Nothing is drawn while the row is already current.
    pub(in crate::ui) fn refresh_history_retention(&self) {
        if self.page() != Page::Settings(Pane::Sharing) {
            return;
        }
        let Some(shell) = self.shell() else {
            return;
        };
        let Some(choice) = named(shell.settings.column.upcast_ref(), "history-retention") else {
            return;
        };
        if choice.has_css_class(HELD_CLASS) != self.with_state(uploads_held) {
            self.render_settings();
        }
    }
}

/// Marks a session history menu drawn while uploads were held.
const HELD_CLASS: &str = "uploads-held";

/// Names General's last upload row, which carries the digest of what the
/// upload rows show.
const UPLOADS_NAME: &str = "general-uploads";

/// Feeds what a widget tree shows into `digest`: each widget's type and
/// classes, label text, disclosure state and progress.
fn shown(widget: &gtk::Widget, digest: &mut DefaultHasher) {
    widget.type_().name().hash(digest);
    for class in widget.css_classes() {
        class.as_str().hash(digest);
    }
    if let Some(label) = widget.downcast_ref::<gtk::Label>() {
        label.label().as_str().hash(digest);
    }
    if let Some(expander) = widget.downcast_ref::<gtk::Expander>() {
        expander.is_expanded().hash(digest);
    }
    if let Some(bar) = widget.downcast_ref::<gtk::ProgressBar>() {
        bar.fraction().to_bits().hash(digest);
    }
    let mut child = widget.first_child();
    while let Some(next) = child {
        shown(&next, digest);
        child = next.next_sibling();
    }
}

/// Signed out or uploads paused: any limit can remove what has not uploaded.
fn uploads_held(state: &State) -> bool {
    !state.connected() || state.is_paused()
}

/// The first widget under `root` (or `root`) with this name.
fn named(root: &gtk::Widget, name: &str) -> Option<gtk::Widget> {
    if root.widget_name() == name {
        return Some(root.clone());
    }
    let mut child = root.first_child();
    while let Some(widget) = child {
        if let Some(found) = named(&widget, name) {
            return Some(found);
        }
        child = widget.next_sibling();
    }
    None
}
