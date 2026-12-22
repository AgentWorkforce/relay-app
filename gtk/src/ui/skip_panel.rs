//! Local-provider assistant on Home. Only a verified Claude or Codex
//! backend can expose it; questions never use Relay DMs or hosted chat.

mod actions;
mod context;
mod direct;
mod input;
mod render;

use super::app::App;
use super::widgets::{self, hbox, text, vbox, LabelStyle};
use crate::models::{
    HOME_DICTATE, HOME_HEADING, HOME_HEADING_LEAD, HOME_HEADING_WORDS,
    HOME_PLACEHOLDER_NO_DICTATION, HOME_SCOPE, HOME_SEND, SKIP_CALL, SKIP_TITLE, SKIP_YOU,
};
use gtk::prelude::*;
use gtk4 as gtk;
use std::cell::RefCell;

/// How often the panel looks at whether Skip is on and Home is shown.
const TICK: std::time::Duration = std::time::Duration::from_secs(5);
/// Ticks between reads of whether Skip is on: 30 s.
const STATE_TICKS: u32 = 6;
const MARK_ICON: &str = "starred-symbolic";
const DICTATION_UNAVAILABLE: &str = "On-device speech recognition is not implemented in this app on Linux or Windows. Recognized words cannot enter the draft here.";
const CONVERSATION_UNAVAILABLE: &str = "On-device speech recognition and synthesis are not implemented in this app on Linux or Windows. Local text assistance remains available.";

/// Home's conversation with Skip.
pub struct SkipPanel {
    pub root: gtk::Box,
    /// The mark and "Ask about your agents", before anything is asked.
    pub(super) heading: gtk::Box,
    /// The conversation, and how it is going.
    pub content: gtk::Box,
    pub entry: input::Input,
    pub scopes: RefCell<Vec<crate::models::OrchestratorScope>>,
    pub captured_context: RefCell<std::collections::HashMap<String, String>>,
    pub captured_session_keys: RefCell<std::collections::HashMap<String, Vec<String>>>,
    pub context_chips: gtk::Box,
    pub send: gtk::Button,
    pub dictate: gtk::Button,
    /// Calling Skip: insensitive here, with the core's reason as its tooltip.
    pub call: gtk::Button,
    /// What Skip answers from, while it is on.
    scope: gtk::Label,
    pub suggestions: gtk::Box,
    /// Whether Suggestions has rows to show; the + menu covers them while
    /// open before anything is asked.
    pub(super) suggestions_wanted: std::cell::Cell<bool>,
    /// The composer card and the words under it.
    pub composer: gtk::Box,
    /// The + menu, and the + (an × while it is open).
    pub tray: gtk::Box,
    pub plus: gtk::Button,
    /// What the content was last drawn from, so a redraw with nothing new
    /// keeps it (and the person's selection).
    drawn: RefCell<String>,
}

impl SkipPanel {
    pub fn build(app: &App) -> SkipPanel {
        let root = vbox(16, &["home-conversation"]);

        let heading = rotating_heading();
        root.append(&heading);

        let content = vbox(14, &[]);
        content.set_visible(false);
        root.append(&content);

        let suggestions = vbox(6, &[]);
        suggestions.set_visible(false);
        root.append(&suggestions);

        let composer = vbox(8, &[]);
        let card = vbox(10, &["home-composer"]);
        super::zoom::size(&card, -1, 110);
        let context_chips = hbox(6, &[]);
        context_chips.set_visible(false);
        card.append(&context_chips);
        let entry = input::Input::new();
        // Linux and Windows have no dictation the app can start, so the
        // placeholder does not offer it.
        entry.set_placeholder_text(Some(HOME_PLACEHOLDER_NO_DICTATION));
        widgets::name(&entry.view, HOME_PLACEHOLDER_NO_DICTATION);
        let send = app.on(App::send_skip_message);
        entry.connect_activate(move || send());
        entry.focus_within(&card);
        card.append(&entry.root);
        let buttons = hbox(8, &[]);
        buttons.set_hexpand(true);
        let (plus, tray) = context::build(app, &entry);
        buttons.append(&plus);
        let spacer = hbox(0, &[]);
        spacer.set_hexpand(true);
        buttons.append(&spacer);
        let dictate = widgets::icon_button(
            "audio-input-microphone-symbolic",
            HOME_DICTATE,
            &["flat", "skip-dictation"],
            || {},
        );
        // Shown, as on the Mac, but unavailable: said so rather than hidden.
        dictate.set_sensitive(false);
        dictate.set_tooltip_text(Some(DICTATION_UNAVAILABLE));
        widgets::name(&dictate, HOME_DICTATE);
        buttons.append(&dictate);
        // Even an explicit local_turns capability cannot enable this until
        // this app has a native on-device STT/TTS driver on Linux/Windows.
        let call = widgets::icon_button(
            "call-start-symbolic",
            SKIP_CALL,
            &["flat", "skip-conversation"],
            || {},
        );
        let waveform = gtk::DrawingArea::new();
        waveform.set_content_width(18);
        waveform.set_content_height(18);
        waveform.set_draw_func(|_, cr, width, height| {
            cr.set_source_rgb(1.0, 1.0, 1.0);
            cr.set_line_width(1.8);
            cr.set_line_cap(gtk::cairo::LineCap::Round);
            for (index, length) in [6.0, 12.0, 16.0, 10.0, 6.0].iter().enumerate() {
                let x = width as f64 / 2.0 + (index as f64 - 2.0) * 3.1;
                cr.move_to(x, (height as f64 - length) / 2.0);
                cr.line_to(x, (height as f64 + length) / 2.0);
            }
            let _ = cr.stroke();
        });
        call.set_child(Some(&waveform));
        call.set_sensitive(false);
        buttons.append(&call);
        let send = widgets::icon_button("go-up-symbolic", HOME_SEND, &["suggested-action"], {
            let send = app.on(App::send_skip_message);
            move || send()
        });
        send.set_sensitive(false);
        let sensitivity = app.on(App::render_skip_composer);
        entry.connect_changed(move |_| sensitivity());
        buttons.append(&send);
        card.append(&buttons);
        composer.append(&card);
        let scope = text(HOME_SCOPE, &["caption", "secondary"]).wrapped();
        composer.append(&scope);
        root.append(&composer);
        root.append(&tray);

        app.start_skip_poll(&root);

        SkipPanel {
            root,
            heading,
            content,
            entry,
            scopes: RefCell::default(),
            captured_context: RefCell::default(),
            captured_session_keys: RefCell::default(),
            context_chips,
            send,
            dictate,
            call,
            scope,
            suggestions,
            suggestions_wanted: std::cell::Cell::new(false),
            composer,
            tray,
            plus,
            drawn: RefCell::default(),
        }
    }
}

/// The mark and "Ask about your agents", the last word rotating through
/// what Skip can be asked about every 2.6 s: it slides up out of view as the
/// next slides up into it, and the width follows the word so "Ask about
/// your" stays put. With animations off (GTK's Reduce Motion) the word
/// changes in place. Assistive technology reads the fixed heading. The
/// Mac's `HomeRotatingHeading`.
fn rotating_heading() -> gtk::Box {
    const EVERY: std::time::Duration = std::time::Duration::from_millis(2600);
    let heading = hbox(10, &["home-heading-row"]);
    heading.set_halign(gtk::Align::Center);
    super::zoom::margins(&heading, 24, 0, 0, 0);
    heading.append(&mark(28));
    let words = hbox(0, &[]);
    words.set_valign(gtk::Align::Center);
    let lead = text(&format!("{HOME_HEADING_LEAD} "), &["home-heading"]);
    words.append(&lead);
    let stack = gtk::Stack::new();
    stack.add_css_class("home-heading-rotate");
    stack.set_hhomogeneous(false);
    stack.set_interpolate_size(true);
    stack.set_transition_type(gtk::StackTransitionType::SlideUp);
    stack.set_transition_duration(500);
    for word in HOME_HEADING_WORDS {
        let label = text(word, &["home-heading", "home-heading-word"]);
        label.set_xalign(0.0);
        stack.add_named(&label, Some(word));
    }
    stack.set_visible_child_name(HOME_HEADING_WORDS[0]);
    words.append(&stack);
    heading.append(&words);
    widgets::name(&heading, HOME_HEADING);
    widgets::hidden(&words, true);
    let weak = stack.downgrade();
    let index = std::cell::Cell::new(0);
    gtk::glib::timeout_add_local(EVERY, move || {
        let Some(stack) = weak.upgrade() else {
            return gtk::glib::ControlFlow::Break;
        };
        let animate = stack.settings().is_gtk_enable_animations();
        stack.set_transition_type(if animate {
            gtk::StackTransitionType::SlideUp
        } else {
            gtk::StackTransitionType::None
        });
        stack.set_interpolate_size(animate);
        index.set((index.get() + 1) % HOME_HEADING_WORDS.len());
        stack.set_visible_child_name(HOME_HEADING_WORDS[index.get()]);
        gtk::glib::ControlFlow::Continue
    });
    heading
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

/// Skip's Markdown, or the person's message in a bubble, with what became
/// of a message the relay does not list yet.
fn turn_row(turn: &agent_relay_desktop_core::contract::skip_panel::SkipTurn) -> gtk::Box {
    let mine = turn.role == "user";
    let row = vbox(4, &[]);
    row.append(&text(
        if mine { SKIP_YOU } else { SKIP_TITLE },
        &["skip-small", "secondary"],
    ));
    let bubble = vbox(
        6,
        &[if mine {
            "skip-bubble-mine"
        } else {
            "skip-bubble"
        }],
    );
    if mine {
        bubble.append(
            &text(
                &crate::models::orchestrator_visible(&turn.content),
                &["skip-body"],
            )
            .wrapped()
            .copyable(),
        );
    } else {
        bubble.append(&super::transcript::markdown_box(&turn.content));
    }
    row.append(&bubble);
    row.set_halign(if mine {
        gtk::Align::End
    } else {
        gtk::Align::Start
    });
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
