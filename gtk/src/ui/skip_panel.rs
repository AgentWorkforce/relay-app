//! The Skip panel at the window's end: a rail while collapsed, a column
//! beside the page while expanded, or the whole window. Skip summarizes
//! the page shown on its own, points out what needs the person, answers
//! questions about it, and can open sessions, searches and Settings
//! (desktop-core's `skip_panel.*`, feature-gated, off by default). The
//! Mac's `SkipPanelView` and `SkipPanelModel` are the reference.
//!
//! `ask` follows the page and asks Skip, `actions` runs what Skip opens,
//! and `render` draws the panel and its switch in Settings › Messages.

mod actions;
mod ask;
mod render;

use super::app::App;
use super::widgets::{self, hbox, text, vbox, LabelStyle};
use crate::models::{
    skip_visible_text, SkipPanelLayout, SKIP_ABILITIES, SKIP_ABILITIES_TITLE, SKIP_ABOUT,
    SKIP_ABOUT_BODY, SKIP_ABOUT_TITLE, SKIP_COLLAPSE, SKIP_EXAMPLES, SKIP_EXAMPLES_TITLE,
    SKIP_CALL, SKIP_EXPAND, SKIP_FULL_WINDOW, SKIP_ON_THIS_PAGE, SKIP_PLACEHOLDER, SKIP_REFRESH, SKIP_SEND,
    SKIP_TITLE, SKIP_YOU,
};
use agent_relay_desktop_core::contract::skip_panel::SkipTurn;
use gtk::{glib, prelude::*};
use gtk4 as gtk;
use std::cell::{Cell, RefCell};

/// Where the panel's layout is kept between launches.
const LAYOUT_KEY: &str = "skip_panel_layout";
/// The expanded column's and the rail's widths at 100 percent.
const COLUMN_WIDTH: i32 = 380;
const RAIL_WIDTH: i32 = 44;
/// The reading column's width while the panel fills the window.
const READABLE_WIDTH: i32 = 760;
/// How often the panel looks at the page shown.
const TICK: std::time::Duration = std::time::Duration::from_secs(5);
/// Ticks between reads of whether the panel is on: 30 s.
const STATE_TICKS: u32 = 6;
const MARK_ICON: &str = "starred-symbolic";

/// The panel's widgets.
pub struct SkipPanel {
    pub root: gtk::Box,
    edge: gtk::Separator,
    rail: gtk::Box,
    pub column: gtk::Box,
    subtitle: gtk::Label,
    spinner: gtk::Spinner,
    pub refresh: gtk::Button,
    /// Calling Skip: insensitive here, with the core's reason as its tooltip.
    pub call: gtk::Button,
    full: gtk::Button,
    pub content: gtk::Box,
    scroll: gtk::ScrolledWindow,
    composer: gtk::Box,
    pub entry: gtk::Entry,
    pub send: gtk::Button,
    /// What the content was last drawn from, so a redraw with nothing new
    /// keeps it (and the person's scroll and selection).
    drawn: RefCell<String>,
    /// How many turns were drawn: one more scrolls to the newest.
    drawn_turns: Cell<usize>,
    /// The summary asked for once the page rests.
    timer: RefCell<Option<glib::SourceId>>,
}

impl SkipPanel {
    pub fn build(app: &App) -> SkipPanel {
        let root = hbox(0, &["sidebar", "skip-panel"]);
        root.set_hexpand(false);
        root.set_visible(false);
        let edge = gtk::Separator::new(gtk::Orientation::Vertical);
        root.append(&edge);

        let rail = vbox(8, &[]);
        super::zoom::size(&rail, RAIL_WIDTH, -1);
        super::zoom::margins(&rail, 44, 0, 0, 0);
        let open = gtk::Button::new();
        open.add_css_class("flat");
        open.add_css_class("skip-mark-button");
        open.set_child(Some(&mark(26)));
        open.set_halign(gtk::Align::Center);
        open.set_tooltip_text(Some(SKIP_EXPAND));
        widgets::name(&open, SKIP_EXPAND);
        widgets::action_cursor(&open);
        let expand = app.on(|app| app.set_skip_layout(SkipPanelLayout::Expanded));
        open.connect_clicked(move |_| expand());
        rail.append(&open);
        root.append(&rail);

        let column = vbox(0, &[]);
        column.set_vexpand(true);
        let header = hbox(10, &[]);
        super::zoom::size(&header, -1, 52);
        super::zoom::margins(&header, 0, 10, 0, 14);
        header.append(&mark(28));
        let words = vbox(1, &[]);
        words.set_valign(gtk::Align::Center);
        words.set_hexpand(true);
        words.append(&text(SKIP_TITLE, &["skip-title"]));
        let subtitle = text(SKIP_ON_THIS_PAGE, &["skip-subtitle", "secondary"]);
        subtitle.set_ellipsize(gtk::pango::EllipsizeMode::End);
        words.append(&subtitle);
        header.append(&words);
        let spinner = gtk::Spinner::new();
        spinner.set_visible(false);
        header.append(&spinner);
        let call = header_button("call-start-symbolic", SKIP_CALL, || {});
        call.set_sensitive(false);
        header.append(&call);
        let refresh = header_button(
            "view-refresh-symbolic",
            SKIP_REFRESH,
            app.on(|app| app.summarize_skip_page()),
        );
        header.append(&refresh);
        let about = gtk::MenuButton::new();
        about.set_icon_name("help-about-symbolic");
        about.add_css_class("flat");
        about.set_valign(gtk::Align::Center);
        about.set_tooltip_text(Some(SKIP_ABOUT));
        widgets::name(&about, SKIP_ABOUT);
        widgets::action_cursor(&about);
        let popover = gtk::Popover::new();
        let intro_scroll = widgets::scrolled(&{
            let holder = intro(None);
            widgets::pad(&holder, 24, None, None);
            holder
        });
        super::zoom::size(&intro_scroll, 400, 520);
        popover.set_child(Some(&intro_scroll));
        about.set_popover(Some(&popover));
        header.append(&about);
        let full = header_button(
            "view-fullscreen-symbolic",
            SKIP_FULL_WINDOW,
            app.on(|app| {
                app.set_skip_layout(match app.skip_layout() {
                    SkipPanelLayout::FullWindow => SkipPanelLayout::Expanded,
                    _ => SkipPanelLayout::FullWindow,
                })
            }),
        );
        header.append(&full);
        header.append(&header_button(
            "sidebar-show-right-symbolic",
            SKIP_COLLAPSE,
            app.on(|app| app.set_skip_layout(SkipPanelLayout::Collapsed)),
        ));
        column.append(&header);
        column.append(&gtk::Separator::new(gtk::Orientation::Horizontal));

        let content = vbox(14, &[]);
        widgets::pad(&content, 14, Some(16), None);
        let scroll = widgets::scrolled(&content);
        scroll.set_vexpand(true);
        column.append(&scroll);
        column.append(&gtk::Separator::new(gtk::Orientation::Horizontal));

        let composer = hbox(8, &[]);
        widgets::pad(&composer, 12, None, None);
        let entry = gtk::Entry::new();
        entry.set_hexpand(true);
        entry.set_placeholder_text(Some(SKIP_PLACEHOLDER));
        widgets::name(&entry, SKIP_PLACEHOLDER);
        let ask = app.on(|app| app.ask_skip(None));
        entry.connect_activate(move |_| ask());
        composer.append(&entry);
        let send = widgets::icon_button("go-up-symbolic", SKIP_SEND, &["suggested-action"], {
            let ask = app.on(|app| app.ask_skip(None));
            move || ask()
        });
        send.set_valign(gtk::Align::End);
        send.set_sensitive(false);
        let sensitivity = app.on(App::render_skip_composer);
        entry.connect_changed(move |_| sensitivity());
        composer.append(&send);
        column.append(&composer);
        root.append(&column);
        app.start_skip_poll(&root);

        SkipPanel {
            root,
            edge,
            rail,
            column,
            subtitle,
            spinner,
            refresh,
            call,
            full,
            content,
            scroll,
            composer,
            entry,
            send,
            drawn: RefCell::default(),
            drawn_turns: Cell::new(0),
            timer: RefCell::default(),
        }
    }
}

fn header_button(icon_name: &str, tooltip: &str, on: impl Fn() + 'static) -> gtk::Button {
    let button = widgets::icon_button(icon_name, tooltip, &["flat"], on);
    button.set_valign(gtk::Align::Center);
    button
}

/// Skip's mark: a star in the accent color on a soft circle.
fn mark(size: i32) -> gtk::Widget {
    let holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
    holder.add_css_class("skip-mark");
    super::zoom::size(&holder, size, size);
    holder.set_valign(gtk::Align::Center);
    holder.set_halign(gtk::Align::Center);
    let image = widgets::icon(MARK_ICON, size / 2);
    image.set_vexpand(true);
    image.set_valign(gtk::Align::Center);
    holder.append(&image);
    holder.upcast()
}

/// An uppercase heading over a list in the panel.
fn heading(value: &str) -> gtk::Label {
    text(&value.to_uppercase(), &["skip-heading", "secondary"])
}

/// What Skip is and what it can do; with `app`, questions to ask about the
/// page with one click.
fn intro(app: Option<&App>) -> gtk::Box {
    let root = vbox(22, &[]);
    let top = vbox(12, &[]);
    let title = hbox(12, &[]);
    title.append(&mark(36));
    let name = text(SKIP_ABOUT_TITLE, &["skip-about-title"]).wrapped();
    name.set_valign(gtk::Align::Center);
    title.append(&name);
    top.append(&title);
    top.append(&text(SKIP_ABOUT_BODY, &["skip-body", "secondary"]).wrapped());
    root.append(&top);
    let abilities = vbox(16, &[]);
    abilities.append(&heading(SKIP_ABILITIES_TITLE));
    for (icon_name, title, detail) in SKIP_ABILITIES {
        let row = hbox(12, &[]);
        let glyph = widgets::icon(icon_name, 14);
        glyph.add_css_class("accent");
        glyph.set_valign(gtk::Align::Start);
        super::zoom::size(&glyph, 20, -1);
        row.append(&glyph);
        let words = vbox(4, &[]);
        words.set_hexpand(true);
        words.append(&text(title, &["skip-ability"]).wrapped());
        words.append(&text(detail, &["skip-small", "secondary"]).wrapped());
        row.append(&words);
        abilities.append(&row);
    }
    root.append(&abilities);
    if let Some(app) = app {
        let examples = vbox(8, &[]);
        examples.append(&heading(SKIP_EXAMPLES_TITLE));
        for example in SKIP_EXAMPLES {
            examples.append(&suggestion(app, example));
        }
        root.append(&examples);
    }
    root
}

/// A question to ask with one click.
fn suggestion(app: &App, question: &str) -> gtk::Button {
    let label = text(question, &["skip-small"]).wrapped();
    let button = gtk::Button::new();
    button.set_child(Some(&label));
    button.add_css_class("skip-suggestion");
    widgets::action_cursor(&button);
    widgets::name(&button, question);
    let question = question.to_string();
    let ask = app.on(move |app| app.ask_skip(Some(question.clone())));
    button.connect_clicked(move |_| ask());
    button
}

/// Skip's Markdown, or the person's question in a bubble.
fn turn_row(turn: &SkipTurn) -> gtk::Box {
    let mine = turn.role == "user";
    let row = vbox(4, &[]);
    let who = text(if mine { SKIP_YOU } else { SKIP_TITLE }, &["skip-small", "secondary"]);
    who.set_halign(if mine { gtk::Align::End } else { gtk::Align::Start });
    row.append(&who);
    let bubble = vbox(6, &[if mine { "skip-bubble-mine" } else { "skip-bubble" }]);
    if mine {
        bubble.append(&text(&turn.content, &["skip-body"]).wrapped().copyable());
    } else {
        bubble.append(&super::transcript::markdown_box(&skip_visible_text(&turn.content)));
    }
    row.append(&bubble);
    if mine {
        row.set_halign(gtk::Align::End);
        super::zoom::margins(&row, 0, 0, 0, 28);
    } else {
        super::zoom::margins(&row, 0, 28, 0, 0);
    }
    row
}

/// A spinner beside `label`.
fn busy(label: &str) -> gtk::Box {
    let row = hbox(6, &[]);
    let spinner = gtk::Spinner::new();
    spinner.start();
    row.append(&spinner);
    row.append(&text(label, &["skip-small", "secondary"]));
    row
}
