//! Skip's chat at the head of Home: a heading before anything is asked,
//! Skip's summary of Home, the questions and answers, and a composer with
//! suggestions under it. Skip summarizes what Home shows, the person's
//! current work, machines and live agents, and answers questions about it
//! (desktop-core's `skip_panel.*`). The Mac's `HomeConversation`
//! (`HomePage.swift`) and `SkipPanelModel` are the reference.
//!
//! `ask` follows Home and asks Skip, `actions` runs what Skip opens, and
//! `render` draws the conversation and its switch in Settings › Messages.

mod actions;
mod ask;
mod render;

use super::app::App;
use super::widgets::{self, hbox, text, vbox, LabelStyle};
use crate::models::{
    skip_visible_text, HOME_DICTATE, HOME_DICTATION_UNAVAILABLE, HOME_HEADING,
    HOME_PLACEHOLDER_NO_DICTATION, HOME_SEND, HOME_SCOPE, HOME_TURN_ON, SKIP_CALL, SKIP_TITLE,
    SKIP_YOU,
};
use agent_relay_desktop_core::contract::skip_panel::SkipTurn;
use gtk::{glib, prelude::*};
use gtk4 as gtk;
use std::cell::RefCell;

/// How often the conversation looks at what Home shows.
const TICK: std::time::Duration = std::time::Duration::from_secs(5);
/// Ticks between reads of whether Skip is on: 30 s.
const STATE_TICKS: u32 = 6;
const MARK_ICON: &str = "starred-symbolic";

/// Home's conversation with Skip.
pub struct SkipPanel {
    pub root: gtk::Box,
    /// The mark and "Ask about your agents", before anything is asked.
    heading: gtk::Box,
    /// The summary, the questions and answers, and whether Skip is busy.
    pub content: gtk::Box,
    pub entry: gtk::Entry,
    pub send: gtk::Button,
    /// Calling Skip: insensitive here, with the core's reason as its tooltip.
    pub call: gtk::Button,
    /// What Skip answers from, while it is on.
    scope: gtk::Label,
    /// That Skip is off, and Turn on Skip.
    off: gtk::Box,
    off_text: gtk::Label,
    turn_on: gtk::Button,
    suggestions: gtk::Box,
    /// What the content was last drawn from, so a redraw with nothing new
    /// keeps it (and the person's selection).
    drawn: RefCell<String>,
    /// The summary asked for once Home rests.
    timer: RefCell<Option<glib::SourceId>>,
}

impl SkipPanel {
    pub fn build(app: &App) -> SkipPanel {
        let root = vbox(16, &["home-conversation"]);

        let heading = hbox(10, &[]);
        heading.set_halign(gtk::Align::Center);
        super::zoom::margins(&heading, 24, 0, 0, 0);
        heading.append(&mark(30));
        let title = text(HOME_HEADING, &["home-heading"]);
        title.set_valign(gtk::Align::Center);
        heading.append(&title);
        root.append(&heading);

        let content = vbox(14, &[]);
        root.append(&content);

        let composer = vbox(8, &[]);
        let card = vbox(10, &["home-composer"]);
        widgets::pad(&card, 14, None, None);
        let entry = gtk::Entry::new();
        entry.add_css_class("flat");
        entry.set_hexpand(true);
        // Linux and Windows have no dictation the app can start, so the
        // placeholder does not offer it.
        entry.set_placeholder_text(Some(HOME_PLACEHOLDER_NO_DICTATION));
        widgets::name(&entry, HOME_PLACEHOLDER_NO_DICTATION);
        let ask = app.on(|app| app.ask_skip(None));
        entry.connect_activate(move |_| ask());
        card.append(&entry);
        let buttons = hbox(8, &[]);
        buttons.set_halign(gtk::Align::End);
        let dictate = widgets::icon_button("audio-input-microphone-symbolic", HOME_DICTATE, &["flat"], || {});
        // Shown, as on the Mac, but unavailable: said so rather than hidden.
        dictate.set_sensitive(false);
        dictate.set_tooltip_text(Some(HOME_DICTATION_UNAVAILABLE));
        widgets::name(&dictate, &format!("{HOME_DICTATE}: {HOME_DICTATION_UNAVAILABLE}"));
        buttons.append(&dictate);
        // The Mac calls Skip from here; this app has no voice connection, so
        // the button is shown unavailable with the core's reason (drawn in
        // `render`).
        let call = widgets::icon_button("call-start-symbolic", SKIP_CALL, &["flat"], || {});
        call.set_sensitive(false);
        buttons.append(&call);
        let send = widgets::icon_button("go-up-symbolic", HOME_SEND, &["suggested-action"], {
            let ask = app.on(|app| app.ask_skip(None));
            move || ask()
        });
        send.set_sensitive(false);
        let sensitivity = app.on(App::render_skip_composer);
        entry.connect_changed(move |_| sensitivity());
        buttons.append(&send);
        card.append(&buttons);
        composer.append(&card);
        let scope = text(HOME_SCOPE, &["caption", "secondary"]).wrapped();
        composer.append(&scope);
        let off = hbox(10, &[]);
        let off_text = text("", &["caption", "secondary"]).wrapped();
        off_text.set_hexpand(true);
        off.append(&off_text);
        let turn_on = widgets::button(HOME_TURN_ON, &["suggested-action"], {
            let turn_on = app.on(|app| app.change_skip_panel(true));
            move || turn_on()
        });
        turn_on.set_valign(gtk::Align::Center);
        off.append(&turn_on);
        off.set_visible(false);
        composer.append(&off);
        root.append(&composer);

        let suggestions = vbox(6, &[]);
        root.append(&suggestions);
        app.start_skip_poll(&root);

        SkipPanel {
            root,
            heading,
            content,
            entry,
            send,
            call,
            scope,
            off,
            off_text,
            turn_on,
            suggestions,
            drawn: RefCell::default(),
            timer: RefCell::default(),
        }
    }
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

/// A small heading over a list.
fn heading(value: &str) -> gtk::Label {
    text(value, &["skip-small", "secondary"])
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
