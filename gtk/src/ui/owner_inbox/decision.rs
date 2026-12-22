//! The Inbox's decision bar (desktop design Part B §1.6): Deny and Approve,
//! or the answer field, and the Undo bar while a decision waits.

use super::super::app::App;
use super::super::widgets::{self, hbox, text, vbox, LabelStyle};
use super::OwnerInboxPage;
use crate::models::{
    owner_inbox_expired, owner_inbox_title, OwnerInboxData, OwnerInboxHeld, OwnerInboxOutcomeWord,
    OWNER_INBOX_APPROVE, OWNER_INBOX_DENY, OWNER_INBOX_EXPIRED, OWNER_INBOX_SEND_SHORT,
    OWNER_INBOX_TYPE_ANSWER, OWNER_INBOX_UNDO, OWNER_INBOX_YOUR_ANSWER,
};
use agent_relay_desktop_core::contract::owner_inbox::{
    OwnerInboxDecision, OwnerInboxItem, OwnerInboxKind,
};
use chrono::{DateTime, Utc};
use gtk::prelude::*;
use gtk4 as gtk;

impl App {
    /// Deny and Approve, or the answer field (Part B §1.6).
    pub(super) fn owner_inbox_decision_bar(&self, page: &OwnerInboxPage, data: &OwnerInboxData, item: &OwnerInboxItem, now: DateTime<Utc>) -> gtk::Box {
        let bar = vbox(8, &["owner-inbox-decision"]);
        widgets::pad(&bar, 8, Some(40), Some(24));
        if let Some(notice) = &data.notice {
            bar.append(&text(notice, &["caption", "warning"]).wrapped());
        }
        let busy = data.sending.as_deref() == Some(item.request_id.as_str());
        if owner_inbox_expired(item, now) {
            let expired = text(OWNER_INBOX_EXPIRED, &["secondary", "owner-inbox-quiet-status"]);
            expired.set_xalign(0.5);
            bar.append(&expired);
        } else if item.kind == OwnerInboxKind::Approval {
            let row = hbox(8, &[]);
            row.set_homogeneous(true);
            for (symbol, label, key, decision, class) in [
                ("window-close-symbolic", OWNER_INBOX_DENY, "D", OwnerInboxDecision::Deny, "owner-inbox-deny"),
                ("object-select-symbolic", OWNER_INBOX_APPROVE, "A", OwnerInboxDecision::Approve, "primary"),
            ] {
                let button = gtk::Button::new();
                button.add_css_class(class);
                button.add_css_class("owner-inbox-decide");
                widgets::action_cursor(&button);
                let content = hbox(6, &[]);
                content.set_halign(gtk::Align::Center);
                content.append(&widgets::icon(symbol, 14));
                content.append(&text(label, &[]));
                content.append(&text(key, &["owner-inbox-key"]));
                button.set_child(Some(&content));
                button.set_sensitive(!busy);
                let id = item.request_id.clone();
                let decide = self.on(move |app| app.hold_owner_inbox_decision(&id, decision));
                button.connect_clicked(move |_| decide());
                row.append(&button);
            }
            bar.append(&row);
        } else {
            let row = hbox(8, &[]);
            let typed = gtk::TextView::with_buffer(&page.answer);
            typed.set_wrap_mode(gtk::WrapMode::WordChar);
            typed.set_hexpand(true);
            typed.add_css_class("compose");
            typed.add_css_class("owner-inbox-answer");
            super::super::zoom::size(&typed, -1, 36);
            typed.set_sensitive(!busy);
            widgets::name(&typed, OWNER_INBOX_YOUR_ANSWER);
            typed.set_tooltip_text(Some(OWNER_INBOX_TYPE_ANSWER));
            let send = gtk::Button::new();
            let content = hbox(6, &[]);
            content.append(&text(OWNER_INBOX_SEND_SHORT, &[]));
            content.append(&text("Ctrl+\u{21A9}", &["owner-inbox-key"]));
            send.set_child(Some(&content));
            send.add_css_class("primary");
            send.set_valign(gtk::Align::End);
            widgets::action_cursor(&send);
            send.set_sensitive(!busy);
            let id = item.request_id.clone();
            let answer = self.on(move |app| app.hold_owner_inbox_answer(&id));
            let send_answer = std::rc::Rc::new(answer);
            let click = send_answer.clone();
            send.connect_clicked(move |_| click());
            // Ctrl+Enter sends; Escape leaves the field.
            let keys = gtk::EventControllerKey::new();
            let weak = self.downgrade();
            keys.connect_key_pressed(move |_, key, _, modifiers| {
                use gtk::gdk::{Key, ModifierType};
                if matches!(key, Key::Return | Key::KP_Enter) && modifiers.contains(ModifierType::CONTROL_MASK) {
                    send_answer();
                    return gtk::glib::Propagation::Stop;
                }
                if key == Key::Escape {
                    if let Some(shell) = weak.upgrade().and_then(|app| app.shell()) {
                        shell.owner_inbox.root.grab_focus();
                    }
                    return gtk::glib::Propagation::Stop;
                }
                gtk::glib::Propagation::Proceed
            });
            typed.add_controller(keys);
            row.append(&typed);
            row.append(&send);
            bar.append(&row);
        }
        bar
    }

    /// The Undo bar (Part B §1.7): the outcome, the title and Undo.
    pub(super) fn owner_inbox_undo_bar(&self, held: &OwnerInboxHeld) -> gtk::Box {
        let bar = hbox(8, &["owner-inbox-undo"]);
        widgets::pad(&bar, 6, Some(6), None);
        bar.set_margin_start(14);
        let dot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        dot.add_css_class("dot");
        dot.add_css_class(if held.outcome == OwnerInboxOutcomeWord::Denied { "dot-red" } else { "dot-green" });
        dot.set_valign(gtk::Align::Center);
        bar.append(&dot);
        bar.append(&text(held.outcome.label(), &["owner-inbox-strong"]));
        let title = text(&owner_inbox_title(&held.item), &["owner-inbox-undo-title"]).ellipsized();
        title.set_hexpand(true);
        bar.append(&title);
        let undo = gtk::Button::new();
        undo.add_css_class("owner-inbox-undo-button");
        let content = hbox(6, &[]);
        content.append(&text(OWNER_INBOX_UNDO, &[]));
        content.append(&text("Ctrl+Z", &["owner-inbox-keybox"]));
        undo.set_child(Some(&content));
        widgets::action_cursor(&undo);
        let take_back = self.on(|app| app.undo_owner_inbox());
        undo.connect_clicked(move |_| take_back());
        bar.append(&undo);
        widgets::name(&bar, held.outcome.label());
        bar
    }
}
