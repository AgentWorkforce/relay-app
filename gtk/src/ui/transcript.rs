//! The session a conversation in Chat is with: its controls in Chat's
//! details panel (its title, opening it in its own app, taking over or
//! ending a spawned agent, receiving messages, its agent name and its
//! upload), and the drawing of transcript entries Chat's thread uses.
use super::{
    app::App,
    session_links,
    widgets::{self, clear, hbox, text, vbox, LabelStyle},
};
use crate::models::{
    merge_local_sessions, session_header_identity, source_name, transcript_entry_context,
    AgentName, LocalSessionRow, SessionUploadState,
};
use agent_relay_node::relay::contract::{agents::RenameParams, method, transcript::LocalTranscriptEntry};
use gtk::prelude::*;
use gtk4 as gtk;
use std::cell::{Cell, RefCell};

mod entry;
use entry::copy_button;
pub(super) use entry::entry_view;

/// Selectable Markdown in a box of its own, as the reader draws replies.
pub(super) fn markdown_box(markdown: &str) -> gtk::Box {
    let body = vbox(8, &[]);
    let mut table_cells = MARKDOWN_TABLE_CELLS;
    markdown::append_markdown(&body, markdown, &mut table_cells);
    body
}

/// The most table cells one [`markdown_box`] draws as a table.
const MARKDOWN_TABLE_CELLS: usize = 400;
mod markdown;
use markdown::append_markdown;
mod receive_feedback;
use receive_feedback::sidebar_note;
mod controls;
mod rename;
mod title;
use title::render_identity;

/// The selected session's controls. Chat shows `sidebar` in its details
/// panel while the agent shown is a session on this computer.
pub struct TranscriptPage {
    pub sidebar: gtk::Box,
    pub open: gtk::Button,
    pub view_web: gtk::Button,
    /// Reads the conversation shown from the start again.
    pub refresh: gtk::Button,
    pub more: gtk::MenuButton,
    pub hide_details: gtk::Button,
    /// Opens the session's Ask the Orchestrator field, as on the Mac.
    pub ask_toggle: gtk::ToggleButton,
    properties: gtk::Box,
    name_edit: RefCell<Option<crate::models::SessionAgentNameEdit>>,
    pub copy_name: gtk::Button,
    pub(super) opening_error: gtk::Label,
    /// Taking over and ending a spawned agent.
    pub join: super::spawn_join::SpawnJoin,
    pub save: gtk::Switch,
    pub receive: gtk::Switch,
    pub agent_name: gtk::Entry,
    pub rename: gtk::Button,
    status: gtk::Box,
    receive_status: gtk::Label,
    receive_progress: gtk::Spinner,
    control_error: gtk::Label,
    rename_status: gtk::Label,
    naming: gtk::Box,
    repository_notes: gtk::Box,
    drawing: Cell<bool>,
    renaming: Cell<bool>,
    current_name: RefCell<Option<AgentName>>,
    title: gtk::Label,
    /// The session's title, editable, and under it the provider, agent
    /// name and presence badge.
    pub title_group: gtk::Box,
    pub(super) title_cell: RefCell<Option<super::session_titles::SessionTitleCell>>,
    pub subtitle: gtk::Label,
    identity: gtk::Box,
    pub presence_badge: gtk::Label,
    pub(super) selected: RefCell<Option<LocalSessionRow>>,
    /// Bumped whenever another session is selected: an answer for the one
    /// before is not shown.
    pub(super) generation: Cell<u64>,
}

impl TranscriptPage {
    pub fn build() -> Self {
        let title = text("", &["row-title"]).ellipsized();
        let subtitle = text("", &["caption"]).ellipsized();
        let presence_badge = text("", &["presence-badge"]);
        presence_badge.set_valign(gtk::Align::Center);
        presence_badge.set_visible(false);
        let identity = hbox(8, &[]);
        identity.append(&subtitle);
        identity.append(&presence_badge);
        // The title sits alone in the 40-point title bar's breadcrumbs, as
        // on the Mac; this line would stack under it and overflow the bar.
        identity.set_visible(false);
        let title_group = vbox(3, &[]);
        title_group.append(&title);
        title_group.append(&identity);

        let open = gtk::Button::with_label("Open in Terminal");
        widgets::action_cursor(&open);
        open.set_visible(false);
        open.set_hexpand(true);
        open.set_halign(gtk::Align::Fill);
        open.add_css_class("session-action");
        let view_web = gtk::Button::with_label("View on web");
        widgets::action_cursor(&view_web);
        view_web.set_visible(false);
        view_web.set_halign(gtk::Align::Fill);
        view_web.set_hexpand(true);
        view_web.add_css_class("session-action");
        view_web.set_tooltip_text(Some("Open this session in Cloud in your browser"));
        widgets::name(&view_web, "View on web");
        let refresh = gtk::Button::with_label("Refresh transcript");
        refresh.set_halign(gtk::Align::Fill);
        refresh.set_hexpand(true);
        refresh.add_css_class("session-action");
        widgets::action_cursor(&refresh);
        refresh.set_tooltip_text(Some("Refresh transcript"));
        widgets::name(&refresh, "Refresh transcript");
        let opening_error = text("", &["caption"]).wrapped();
        opening_error.set_visible(false);

        let join = super::spawn_join::SpawnJoin::build();
        let sidebar = vbox(24, &[]);
        sidebar.set_visible(false);
        let shortcuts = vbox(8, &[]);
        let primary = hbox(8, &["session-details-primary"]);
        super::zoom::margins(&primary, 0, 40, 0, 0);
        primary.append(&open);
        join.actions.remove(&join.take_over);
        primary.append(&join.take_over);
        let ask_toggle = gtk::ToggleButton::new();
        ask_toggle.set_child(Some(&widgets::glyph("point.3.connected.trianglepath.dotted", 16, "secondary")));
        ask_toggle.add_css_class("flat");
        ask_toggle.add_css_class("session-ask-toggle");
        ask_toggle.set_tooltip_text(Some("Ask the Orchestrator about this session"));
        widgets::name(&ask_toggle, "Ask the Orchestrator about this session");
        widgets::action_cursor(&ask_toggle);
        ask_toggle.set_visible(false);
        primary.append(&ask_toggle);
        let more = gtk::MenuButton::new();
        more.set_icon_name("view-more-symbolic");
        more.add_css_class("session-details-menu");
        widgets::name(&more, "More actions");
        let popover = gtk::Popover::new();
        let menu = vbox(2, &[]);
        let copy_name = gtk::Button::with_label("Copy agent name");
        copy_name.set_visible(false);
        join.actions.remove(&join.end);
        for action in [&view_web, &refresh, &copy_name, &join.end] {
            action.remove_css_class("session-action");
            action.add_css_class("flat");
            action.set_halign(gtk::Align::Fill);
            menu.append(action);
            let pop = popover.downgrade();
            action.connect_clicked(move |_| { if let Some(pop) = pop.upgrade() { pop.popdown(); } });
        }
        popover.set_child(Some(&menu));
        more.set_popover(Some(&popover));
        primary.append(&more);
        let hide_details = widgets::icon_button("sidebar-show-symbolic", "Hide details", &["flat", "session-details-fold"], || {});
        hide_details.set_halign(gtk::Align::End);
        hide_details.set_valign(gtk::Align::Start);
        shortcuts.append(&primary);
        shortcuts.append(&join.actions);
        shortcuts.append(&opening_error);
        sidebar.append(&shortcuts);
        let properties = vbox(0, &[]);
        sidebar.append(&properties);

        let sharing = vbox(0, &[]);
        sharing.append(&text("Sharing", &["session-details-section"]));
        let receiving = vbox(4, &[]);
        let messages = detail_line("Messages");
        let values = hbox(8, &[]);
        values.set_hexpand(true);
        let (receive_status, receive_progress) = receive_feedback::build(&receiving);
        if let Some(parent) = receive_status.parent().and_downcast::<gtk::Box>() { parent.remove(&receive_status); }
        receive_status.set_hexpand(true);
        values.append(&receive_status);
        let naming = hbox(2, &["session-details-name"]);
        naming.set_hexpand(true);
        naming.set_visible(false);
        naming.append(&text("@", &["tertiary"]));
        let agent_name = gtk::Entry::new();
        agent_name.set_placeholder_text(Some("Agent name"));
        agent_name.set_width_chars(1);
        agent_name.set_hexpand(true);
        widgets::name(&agent_name, "Agent name");
        naming.append(&agent_name);
        naming.append(&widgets::icon("document-edit-symbolic", 12));
        values.append(&naming);
        let receive = gtk::Switch::new();
        receive.set_valign(gtk::Align::Center);
        widgets::name(&receive, "Receive messages");
        widgets::action_cursor(&receive);
        values.append(&receive);
        messages.append(&values);
        receiving.prepend(&messages);
        let control_error = sidebar_note("");
        control_error.set_visible(false);
        receiving.append(&control_error);
        let rename_status = sidebar_note("");
        rename_status.set_selectable(true);
        rename_status.set_visible(false);
        receiving.append(&rename_status);
        sharing.append(&receiving);
        let repository_notes = vbox(4, &[]);
        sharing.append(&repository_notes);
        // Retained as the existing operation's availability guard; commit is
        // now inline on Return/blur rather than a separate visible button.
        let rename = gtk::Button::with_label("Rename agent");
        let uploading = detail_line("Upload");
        let status = vbox(4, &[]);
        status.set_hexpand(true);
        uploading.append(&status);
        let save = gtk::Switch::new();
        save.set_valign(gtk::Align::Center);
        widgets::name(&save, "Upload session");
        widgets::action_cursor(&save);
        uploading.append(&save);
        sharing.append(&uploading);
        sidebar.append(&sharing);
        Self {
            sidebar,
            open,
            view_web,
            refresh,
            more,
            hide_details,
            ask_toggle,
            properties,
            name_edit: RefCell::default(),
            copy_name,
            opening_error,
            join,
            save,
            receive,
            agent_name,
            rename,
            status,
            receive_status,
            receive_progress,
            control_error,
            rename_status,
            naming,
            repository_notes,
            drawing: Cell::new(false),
            renaming: Cell::new(false),
            current_name: RefCell::default(),
            title,
            title_group,
            title_cell: RefCell::default(),
            subtitle,
            identity,
            presence_badge,
            selected: RefCell::default(),
            generation: Cell::new(0),
        }
    }
}

impl App {
    pub(super) fn connect_transcript(&self, page: &TranscriptPage) {
        self.connect_transcript_sharing(page);
        self.connect_transcript_name(page);
        let hide = self.on(|app| { app.with_chat(|page| page.details.set_active(false)); });
        page.hide_details.connect_clicked(move |_| hide());
        let web = self.on(App::view_transcript_on_web);
        page.view_web.connect_clicked(move |_| web());
        let refresh = self.on(App::refresh_chat_page);
        page.refresh.connect_clicked(move |button| {
            button.set_sensitive(false);
            refresh();
        });
        self.connect_spawn_join(page);
        let weak = self.downgrade();
        page.copy_name.connect_clicked(move |button| {
            let Some(app) = weak.upgrade() else {
                return;
            };
            let Some(shell) = app.shell() else {
                return;
            };
            let name = shell.pages.sessions.transcript.current_name.borrow().clone();
            if let Some(name) = name {
                button.clipboard().set_text(name.shown());
            }
        });
    }

    /// A read of the conversation shown ended: it can be refreshed again.
    pub(in crate::ui) fn chat_read_ended(&self) {
        if let Some(shell) = self.shell() {
            shell.pages.sessions.transcript.refresh.set_sensitive(true);
        }
    }

    /// Shows `row`'s controls, or none for an agent with no session here.
    /// The same session again keeps what is being typed and done.
    pub(in crate::ui) fn select_session_controls(&self, row: Option<&LocalSessionRow>) {
        let Some(shell) = self.shell() else {
            return;
        };
        let page = &shell.pages.sessions.transcript;
        let Some(row) = row else {
            page.sidebar.set_visible(false);
            page.selected.borrow_mut().take();
            return;
        };
        page.sidebar.set_visible(true);
        let same = page
            .selected
            .borrow()
            .as_ref()
            .is_some_and(|selected| selected.key() == row.key());
        if same {
            self.render_transcript_controls();
            self.refresh_session_title_cells();
            return;
        }
        page.generation.set(page.generation.get() + 1);
        page.join.open_plan.borrow_mut().take();
        page.renaming.set(false);
        page.name_edit.borrow_mut().take();
        page.current_name.borrow_mut().take();
        page.rename_status.set_text("");
        page.rename_status.set_visible(false);
        self.install_transcript_title(page, row);
        page.opening_error.set_visible(false);
        *page.selected.borrow_mut() = Some(row.clone());
        self.render_transcript_controls();
        self.refresh_session_title_cells();
        self.load_session_title_capability(row);
        self.load_session_title_overview(row);
    }

    /// Opens the selected session's Cloud page with its current upload state.
    fn view_transcript_on_web(&self) {
        let Some(shell) = self.shell() else {
            return;
        };
        let Some(original) = shell.pages.sessions.transcript.selected.borrow().clone() else {
            return;
        };
        let url = self.with_state(|state| {
            merge_local_sessions(&state.sessions, &state.local_sessions)
                .into_iter()
                .find(|row| row.key() == original.key())
                .unwrap_or(original)
                .upload
                .and_then(|upload| session_links::uploaded_page(state, &upload))
        });
        if let Some(url) = url {
            self.inner.desktop.open_uri(&url);
        }
    }

    pub(super) fn render_transcript_controls(&self) {
        let Some(shell) = self.shell() else {
            return;
        };
        let page = &shell.pages.sessions.transcript;
        let Some(original) = page.selected.borrow().clone() else {
            return;
        };
        self.with_state(|state| {
            let row = merge_local_sessions(&state.sessions, &state.local_sessions)
                .into_iter()
                .find(|row| row.key() == original.key())
                .unwrap_or(original);
            let key = row.key();
            clear(&page.properties);
            page.properties.append(&text("Session", &["session-details-section"]));
            let activity = crate::models::SessionActivityIndex::new(&state.archived_agents, &state.roster);
            detail_property(&page.properties, "Status", activity.activity(&row));
            detail_property(&page.properties, "Agent", &source_name(row.source()));
            detail_property(&page.properties, "Machine", "This computer");
            let folder = row.directory();
            detail_property(&page.properties, "Folder", if folder.is_empty() { "—" } else { &folder });
            spawn_account_property(&page.properties, &state.local_sessions, &key);
            page.drawing.set(true);
            let stopping = state.stopping.contains(&key);
            let requesting = state.requesting.contains(&key);
            let saved = !stopping
                && row
                    .upload
                    .as_ref()
                    .is_some_and(|upload| upload.included || requesting);
            page.view_web.set_visible(
                row.upload
                    .as_ref()
                    .and_then(|upload| session_links::uploaded_page(state, upload))
                    .is_some(),
            );
            // Turning an uploading session off deletes it from Cloud; when
            // the operator withdraws that, the switch is removed.
            let managed = saved && !state.can_delete_from_cloud();
            page.save.set_visible(!managed);
            page.save.set_active(saved);
            page.save.set_state(saved);
            page.save.set_tooltip_text(Some(
                crate::models::sharing_disclosure_copy::session_upload_help(
                    state
                        .status
                        .as_ref()
                        .and_then(|status| status.auto_connect_follows_upload_policy),
                ),
            ));
            page.save.set_sensitive(
                !self.session_hidden(&key)
                    && row.upload.is_some()
                    && !state.sessions_read_only()
                    && !stopping,
            );
            self.render_upload_status(page, state, &row, managed, requesting, stopping);
            let presence = row.relay.as_ref().map(|session| state.presence_of(session));
            let on = presence.is_some_and(|presence| presence.is_on());
            page.receive.set_active(on);
            page.receive.set_state(on);
            page.receive.set_tooltip_text(
                row.relay
                    .as_ref()
                    .map(|session| state.switch_help(session, state.presence_of(session))),
            );
            page.receive.set_sensitive(
                !self.session_hidden(&key)
                    && !page.renaming.get()
                    && row.relay.as_ref().is_some_and(|session| {
                        state.can_toggle(session, state.presence_of(session))
                    }),
            );
            page.receive_status
                .set_text(presence.map(|p| p.message_status()).unwrap_or("Offline"));
            page.receive_status.set_visible(!on);
            receive_feedback::render(page, state, &row);
            let error = state.upload_errors.get(&key).cloned().or_else(|| {
                row.relay
                    .as_ref()
                    .and_then(|s| state.relay_error_of(s))
            });
            let help = if row
                .relay
                .as_ref()
                .is_none_or(|s| !s.live && s.registration.is_none())
            {
                "Start session to receive messages."
            } else if !state.has_workspace() {
                "Connect a workspace to receive messages."
            } else {
                ""
            };
            let control_message = error.as_deref().unwrap_or(help);
            page.control_error.set_text(control_message);
            page.control_error.set_visible(!control_message.is_empty());
            let agent = row
                .relay
                .as_ref()
                .and_then(|session| state.agent_for(session));
            let name = agent.map(AgentName::of);
            let shown_name = name
                .as_ref()
                .filter(|_| on)
                .map(|name| name.shown().to_string());
            if *page.current_name.borrow() != name {
                super::agent_names::show_in_field(&page.agent_name, name.as_ref());
                *page.current_name.borrow_mut() = name.clone();
            }
            let busy = page.renaming.get()
                || agent.is_some_and(|agent| state.busy_targets.contains(&agent.target.key()));
            page.agent_name.set_visible(agent.is_some());
            page.agent_name.set_sensitive(!busy && !self.session_hidden(&key));
            page.copy_name.set_label(&name.as_ref().map(|n| format!("Copy @{}", n.shown())).unwrap_or_else(|| "Copy agent name".into()));
            super::transcript_notes::show_agent(&page.copy_name, &page.repository_notes, agent);
            page.rename.set_visible(agent.is_some());
            page.rename.set_sensitive(!busy);
            page.rename.set_label(if page.renaming.get() {
                "Renaming…"
            } else {
                "Rename agent"
            });
            page.naming
                .set_visible(on && agent.is_some_and(|agent| !agent.name.is_empty()));
            render_identity(page, &row, presence, shown_name.as_deref());
            *page.selected.borrow_mut() = Some(row);
            page.drawing.set(false);
        });
        self.render_spawn_join();
    }
}

fn detail_line(title: &str) -> gtk::Box {
    let row = hbox(12, &["session-details-property"]);
    let label = text(title, &["session-details-label"]);
    super::zoom::size(&label, 80, -1);
    row.append(&label);
    row
}

/// The Account row of a spawned session that runs on a named or chosen
/// login (the Mac's `SpawnHandover.account`); nothing otherwise.
fn spawn_account_property(
    parent: &gtk::Box,
    sessions: &[agent_relay_node::relay::contract::agents::LocalSession],
    key: &str,
) {
    let session = crate::models::relay_session_for(sessions, key);
    if let Some(account) = crate::models::spawn_account(session) {
        detail_property(parent, crate::models::SPAWN_ACCOUNT_LABEL, account);
    }
}

fn detail_property(parent: &gtk::Box, title: &str, value: &str) {
    let row = detail_line(title);
    let label = text(value, &[]).ellipsized();
    label.set_hexpand(true);
    label.set_selectable(true);
    label.set_tooltip_text(Some(value));
    row.append(&label);
    parent.append(&row);
}

pub(super) fn is_tool(entry: &LocalTranscriptEntry) -> bool {
    entry.kind == "tool_use" || entry.kind == "tool_result" || entry.role == "tool_result"
}

pub(super) fn tool_group_label(_count: usize) -> String {
    "Activity".into()
}

fn code_view(value: &str) -> gtk::ScrolledWindow {
    let label = text(value, &["mono", "transcript-code"]);
    label.set_selectable(true);
    let scroll = gtk::ScrolledWindow::new();
    scroll.set_policy(gtk::PolicyType::Automatic, gtk::PolicyType::Never);
    scroll.set_child(Some(&label));
    scroll
}

#[cfg(test)]
mod tests {
    #[test]
    fn tool_groups_count_calls_and_recognize_result_roles() {
        assert_eq!(super::tool_group_label(0), "Activity");
        assert_eq!(super::tool_group_label(1), "Activity");
        assert_eq!(super::tool_group_label(3), "Activity");
        for (kind, role, expected) in [
            ("tool_use", "assistant", true),
            ("tool_result", "user", true),
            ("text", "tool_result", true),
            ("text", "user", false),
            ("thinking", "assistant", false),
            ("context", "assistant", false),
        ] {
            let entry = serde_json::from_value(serde_json::json!({
                "id": "a", "kind": kind, "role": role, "text": "", "timestamp_ms": 0, "truncated": false
            })).unwrap();
            assert_eq!(super::is_tool(&entry), expected);
        }
    }
}
