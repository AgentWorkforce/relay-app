//! Skip's chat at the head of Home: the signed-in person's direct messages
//! with Skip on Agent Relay (`messages.history`, `messages.send`), the same
//! conversation Skip and their other devices show. A heading before there
//! is any, the conversation, and a composer with starting questions under
//! it. The Mac's `HomeConversation` (`HomePage.swift`) and `SkipPanelModel`
//! are the reference.
//!
//! `direct` reads, sends and marks the conversation read, and `render`
//! draws it and Skip's switch in Settings › Messages. `actions` opens what
//! Home's current work names.
//!
//! The direct messages and the call button are beta features
//! (`docs/beta-features.md`). A stable build's Home asks Skip about what it
//! shows instead (`ask`, desktop-core's `skip_panel.ask`), with no call
//! button, as before them.

mod actions;
mod ask;
mod direct;
mod render;

use super::app::App;
use super::widgets::{self, hbox, text, vbox, LabelStyle};
use crate::models::{
    skip_visible_text, SkipDirectLine, SkipDirectState, HOME_DICTATE, HOME_DICTATION_UNAVAILABLE,
    HOME_DISMISS, HOME_HEADING, HOME_PLACEHOLDER_NO_DICTATION, HOME_PLACEHOLDER_NO_DICTATION_STABLE,
    HOME_SEND, HOME_SCOPE, HOME_SCOPE_STABLE, HOME_SEND_AGAIN, HOME_SENDING, HOME_TURN_ON,
    HOME_UNCONFIRMED, SKIP_CALL, SKIP_TITLE, SKIP_YOU,
};
use crate::beta_features;
use agent_relay_desktop_core::contract::skip_panel::SkipTurn;
use gtk::{glib, prelude::*};
use gtk4 as gtk;
use std::cell::RefCell;

/// How often the panel looks at whether Skip is on and Home is shown.
const TICK: std::time::Duration = std::time::Duration::from_secs(5);
/// Ticks between reads of whether Skip is on: 30 s.
const STATE_TICKS: u32 = 6;
/// Ticks between reads of the conversation while Home shows: 10 s, as the
/// Chat page and the Mac follow a conversation.
const DIRECT_TICKS: u32 = 2;
const MARK_ICON: &str = "starred-symbolic";

/// Home's conversation with Skip.
pub struct SkipPanel {
    pub root: gtk::Box,
    /// The mark and "Ask about your agents", before anything is asked.
    heading: gtk::Box,
    /// The conversation, and how it is going.
    pub content: gtk::Box,
    pub entry: gtk::Entry,
    pub send: gtk::Button,
    /// Calling Skip: insensitive here, with the core's reason as its
    /// tooltip. Beta builds only.
    pub call: Option<gtk::Button>,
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
    /// A stable build's summary, asked for once Home rests (`ask`).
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
        let placeholder = if beta_features::enabled() {
            HOME_PLACEHOLDER_NO_DICTATION
        } else {
            HOME_PLACEHOLDER_NO_DICTATION_STABLE
        };
        entry.set_placeholder_text(Some(placeholder));
        widgets::name(&entry, placeholder);
        let send = app.on(App::submit_skip);
        entry.connect_activate(move |_| send());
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
        // a beta build shows the button unavailable with the core's reason
        // (drawn in `render`). A stable build has no calls.
        let call = beta_features::enabled().then(|| {
            let call = widgets::icon_button("call-start-symbolic", SKIP_CALL, &["flat"], || {});
            call.set_sensitive(false);
            buttons.append(&call);
            call
        });
        let send = widgets::icon_button("go-up-symbolic", HOME_SEND, &["suggested-action"], {
            let send = app.on(App::submit_skip);
            move || send()
        });
        send.set_sensitive(false);
        let sensitivity = app.on(App::render_skip_composer);
        entry.connect_changed(move |_| sensitivity());
        buttons.append(&send);
        card.append(&buttons);
        composer.append(&card);
        let scope = if beta_features::enabled() { HOME_SCOPE } else { HOME_SCOPE_STABLE };
        let scope = text(scope, &["caption", "secondary"]).wrapped();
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

impl App {
    /// Send or Enter: a beta build sends the message to Skip, a stable
    /// build asks Skip about Home.
    fn submit_skip(&self) {
        if beta_features::enabled() {
            self.send_skip_message();
        } else {
            self.ask_skip(None);
        }
    }
}

/// A question to start with. In a beta build it goes into the composer, and
/// nothing is sent until the person presses Send; a stable build asks it.
fn suggestion(app: &App, question: &str) -> gtk::Button {
    let label = text(question, &["skip-small"]).wrapped();
    let button = gtk::Button::new();
    button.set_child(Some(&label));
    button.add_css_class("skip-suggestion");
    widgets::action_cursor(&button);
    widgets::name(&button, question);
    let question = question.to_string();
    let compose = app.on(move |app| {
        if beta_features::enabled() {
            app.compose_skip_message(&question);
        } else {
            app.ask_skip(Some(question.clone()));
        }
    });
    button.connect_clicked(move |_| compose());
    button
}

/// Skip's Markdown, or the person's message in a bubble.
fn message_row(mine: bool, body: &str) -> gtk::Box {
    let row = vbox(4, &[]);
    let who = text(if mine { SKIP_YOU } else { SKIP_TITLE }, &["skip-small", "secondary"]);
    who.set_halign(if mine { gtk::Align::End } else { gtk::Align::Start });
    row.append(&who);
    let bubble = vbox(6, &[if mine { "skip-bubble-mine" } else { "skip-bubble" }]);
    if mine {
        bubble.append(&text(body, &["skip-body"]).wrapped().copyable());
    } else {
        bubble.append(&super::transcript::markdown_box(&skip_visible_text(body)));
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

/// A message in the direct messages, with what became of one the relay
/// does not list yet.
fn line_row(app: &App, line: &SkipDirectLine) -> gtk::Box {
    let row = message_row(line.mine, &line.text);
    match (line.state, line.token) {
        (SkipDirectState::Sending, _) => {
            let sending = busy(HOME_SENDING);
            sending.set_halign(gtk::Align::End);
            row.append(&sending);
        }
        (SkipDirectState::Unconfirmed, Some(token)) => {
            let note = text(HOME_UNCONFIRMED, &["skip-small", "warn"]).wrapped();
            note.set_halign(gtk::Align::End);
            note.set_justify(gtk::Justification::Right);
            row.append(&note);
            let choices = hbox(8, &[]);
            choices.set_halign(gtk::Align::End);
            choices.append(&widgets::button(HOME_DISMISS, &["flat"], {
                let dismiss = app.on(move |app| app.dismiss_skip_message(token));
                move || dismiss()
            }));
            choices.append(&widgets::button(HOME_SEND_AGAIN, &["flat"], {
                let again = app.on(move |app| app.retract_skip_message(token));
                move || again()
            }));
            row.append(&choices);
        }
        _ => {}
    }
    row
}

/// A stable build's question or Skip's answer about Home.
fn turn_row(turn: &SkipTurn) -> gtk::Box {
    message_row(turn.role == "user", &turn.content)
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
