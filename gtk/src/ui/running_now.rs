//! "Running now" beside the Orchestrator (spec Part B §3.3): what waits on
//! you, then one row per work stream. RunningNowPanel.swift on the Mac.
use super::app::App;
use super::widgets::{self, clear, hbox, text, vbox, LabelStyle};
use crate::models::{
    running_now_width, ordered, running_now_badge, running_now_open, running_now_waiting, RunningStream,
    RUNNING_NOW_EMPTY, RUNNING_NOW_HIDE, RUNNING_NOW_TASKS, RUNNING_NOW_TITLE,
};
use gtk::prelude::*;
use gtk4 as gtk;
use std::cell::RefCell;

/// Whether the panel is open, kept across launches.
pub const RUNNING_NOW_OPEN_KEY: &str = "runningNowOpen.v1";
/// The width the panel was dragged to, kept across launches.
pub const RUNNING_NOW_WIDTH_KEY: &str = "runningNowWidth.v1";

pub struct RunningNow {
    /// The Orchestrator page with the panel at its right.
    pub frame: gtk::Overlay,
    pub panel: gtk::Box,
    body: gtk::Box,
    pub reopen: gtk::Button,
    badge: gtk::Label,
    drawn: RefCell<String>,
}

impl RunningNow {
    pub fn build(app: &App, page: &impl IsA<gtk::Widget>) -> RunningNow {
        let row = hbox(0, &[]);
        page.set_hexpand(true);
        row.append(page);
        let panel = vbox(0, &["running-now"]);
        super::zoom::size(&panel, app.running_now_width() as i32, -1);
        let head = hbox(8, &["running-now-head"]);
        head.append(&text(RUNNING_NOW_TITLE, &["running-now-title"]));
        head.append(&widgets::spacer());
        let hide = widgets::icon_button(
            "sidebar-show-right-symbolic",
            RUNNING_NOW_HIDE,
            &["flat", "running-now-fold"],
            app.on(|app| app.set_running_now_open(false)),
        );
        head.append(&hide);
        panel.append(&head);
        let body = vbox(12, &["running-now-body"]);
        panel.append(&widgets::scrolled(&body));
        // Dragging the panel's left edge sets its width.
        let handle = gtk::Box::new(gtk::Orientation::Vertical, 0);
        handle.set_widget_name("running-now-resize");
        handle.add_css_class("running-now-resize");
        handle.set_cursor_from_name(Some("col-resize"));
        let drag = gtk::GestureDrag::new();
        let start = std::rc::Rc::new(std::cell::Cell::new(0.0));
        let (weak, began, resized) = (app.downgrade(), start.clone(), panel.clone());
        drag.connect_drag_begin(move |_, _, _| {
            if let Some(app) = weak.upgrade() {
                began.set(app.running_now_width());
            }
        });
        let weak = app.downgrade();
        drag.connect_drag_update(move |_, dx, _| {
            if let Some(app) = weak.upgrade() {
                let width = running_now_width(start.get() - dx);
                app.set_running_now_width(width);
                super::zoom::size(&resized, width as i32, -1);
            }
        });
        handle.add_controller(drag);
        row.append(&handle);
        row.append(&panel);
        let frame = gtk::Overlay::new();
        frame.set_child(Some(&row));
        let reopen = gtk::Button::new();
        reopen.add_css_class("flat");
        reopen.add_css_class("running-now-reopen");
        widgets::action_cursor(&reopen);
        let mark = gtk::Overlay::new();
        mark.set_child(Some(&widgets::icon("sidebar-show-right-symbolic", 16)));
        let badge = text("", &["running-now-badge"]);
        badge.set_halign(gtk::Align::End);
        badge.set_valign(gtk::Align::Start);
        mark.add_overlay(&badge);
        reopen.set_child(Some(&mark));
        reopen.set_halign(gtk::Align::End);
        reopen.set_valign(gtk::Align::Start);
        reopen.set_margin_top(6);
        reopen.set_margin_end(10);
        reopen.set_tooltip_text(Some(RUNNING_NOW_TITLE));
        let open = app.on(|app| app.set_running_now_open(true));
        reopen.connect_clicked(move |_| open());
        frame.add_overlay(&reopen);
        RunningNow {
            frame,
            panel,
            body,
            reopen,
            badge,
            drawn: RefCell::default(),
        }
    }
}

impl App {
    pub(in crate::ui) fn running_now_open(&self) -> bool {
        self.prefs()
            .get(RUNNING_NOW_OPEN_KEY)
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(true)
    }

    pub(in crate::ui) fn running_now_width(&self) -> f64 {
        running_now_width(
            self.prefs()
                .get(RUNNING_NOW_WIDTH_KEY)
                .and_then(serde_json::Value::as_f64)
                .unwrap_or(crate::models::RUNNING_NOW_WIDTH),
        )
    }

    fn set_running_now_width(&self, width: f64) {
        let _ = self
            .inner
            .prefs
            .borrow_mut()
            .set(RUNNING_NOW_WIDTH_KEY, width.into());
    }

    pub(in crate::ui) fn set_running_now_open(&self, open: bool) {
        let _ = self
            .inner
            .prefs
            .borrow_mut()
            .set(RUNNING_NOW_OPEN_KEY, open.into());
        self.render_running_now();
    }

    pub(in crate::ui) fn render_running_now(&self) {
        let Some(shell) = self.shell() else {
            return;
        };
        let running = &shell.running_now;
        let open = self.running_now_open();
        // Like the Mac's panel: open with no projects read, it reads them
        // once. A failed read waits for Refresh instead of retrying here.
        let unread = self.with_state(|state| {
            let workspace = &state.workspace;
            workspace.projects.is_none()
                && workspace.projects_error.is_none()
                && !workspace.projects_loading
        });
        if open && unread && self.shell().is_some() {
            self.refresh_projects(false);
            return;
        }
        let topics = self.with_state(|state| state.workspace.topics());
        let streams = RunningStream::list(&topics);
        let (waiting, first) = self.with_state(|state| {
            let data = &state.owner_inbox;
            (
                data.count(),
                ordered(data.items()).first().map(|item| item.request_id.clone()),
            )
        });
        running.panel.set_visible(open);
        running.reopen.set_visible(!open);
        running.badge.set_text(&running_now_badge(streams.len()));
        running.badge.set_visible(!streams.is_empty());
        widgets::name(&running.reopen, &running_now_open(streams.len()));
        let signature = format!("{open}|{streams:?}|{waiting}|{first:?}");
        if *running.drawn.borrow() == signature {
            return;
        }
        *running.drawn.borrow_mut() = signature;
        clear(&running.body);
        if waiting > 0 {
            let line = gtk::Button::new();
            line.add_css_class("running-now-waiting");
            widgets::action_cursor(&line);
            let content = hbox(8, &[]);
            content.append(&status_icon(true));
            content.append(&text(&running_now_waiting(waiting), &[]));
            content.append(&widgets::spacer());
            content.append(&widgets::icon("go-next-symbolic", 12));
            line.set_child(Some(&content));
            if let Some(first) = first {
                let open = self.on(move |app| app.back_to_owner_inbox(&first));
                line.connect_clicked(move |_| open());
            }
            running.body.append(&line);
        }
        if streams.is_empty() {
            running
                .body
                .append(&text(RUNNING_NOW_EMPTY, &["secondary", "running-now-empty"]).wrapped());
            return;
        }
        let list = vbox(2, &[]);
        list.append(&text(RUNNING_NOW_TASKS, &["running-now-label"]));
        for stream in &streams {
            list.append(&self.running_stream_row(stream));
        }
        running.body.append(&list);
    }

    fn running_stream_row(&self, stream: &RunningStream) -> gtk::Button {
        let button = gtk::Button::new();
        button.add_css_class("flat");
        button.add_css_class("running-now-row");
        widgets::action_cursor(&button);
        let content = hbox(10, &[]);
        content.append(&status_icon(stream.waiting > 0));
        let lines = vbox(0, &[]);
        lines.set_hexpand(true);
        lines.append(&text(&stream.name, &["running-now-name"]).ellipsized());
        lines.append(&text(&stream.now, &["running-now-now"]).ellipsized());
        content.append(&lines);
        content.append(&text(&stream.agents.to_string(), &["running-now-count"]));
        button.set_child(Some(&content));
        button.set_tooltip_text(Some(&stream.help()));
        widgets::name(&button, &stream.name);
        match stream.latest.clone() {
            Some(latest) => {
                let open = self.on(move |app| {
                    app.open_skip_session(Some(&latest.key));
                });
                button.connect_clicked(move |_| open());
            }
            None => button.set_sensitive(false),
        }
        button
    }
}

/// Waiting: an amber dot marked "!". Running: a green ring. Each reads
/// without colour.
fn status_icon(waiting: bool) -> gtk::Label {
    let icon = text(if waiting { "!" } else { "" }, &["running-now-status"]);
    icon.add_css_class(if waiting { "waiting" } else { "running" });
    icon.set_valign(gtk::Align::Center);
    icon
}
