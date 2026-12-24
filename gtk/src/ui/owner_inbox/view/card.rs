//! The Inbox's detail column: the selected request's card and its decision
//! bar. The Mac's `OwnerInboxDetail.swift`.

use super::super::OwnerInboxPage;
use super::{kind_tag, outcome_tag, quiet};
use crate::models::{
    owner_inbox_actions, owner_inbox_clock, owner_inbox_expired, owner_inbox_expires,
    owner_inbox_expires_clock, owner_inbox_raw, owner_inbox_requested_at, owner_inbox_requester,
    owner_inbox_source_line,
    owner_inbox_title, owner_inbox_urgent, OwnerInboxData, OwnerInboxDone, OwnerInboxTab,
    OWNER_INBOX_APPROVE, OWNER_INBOX_ASKED, OWNER_INBOX_COUNTS_AS_DENY, OWNER_INBOX_COVERS,
    OWNER_INBOX_DENY, OWNER_INBOX_DETAILS, OWNER_INBOX_EXPIRED, OWNER_INBOX_HIDE,
    OWNER_INBOX_NOTHING_WAITING_DETAIL, OWNER_INBOX_ONE_USE, OWNER_INBOX_RAW_REQUEST,
    OWNER_INBOX_REQUEST, OWNER_INBOX_SEE_IN_SESSION, OWNER_INBOX_SEND_SHORT, OWNER_INBOX_SHOW,
    OWNER_INBOX_WANTS_TO, OWNER_INBOX_YOUR_ANSWER,
};
use crate::ui::app::App;
use crate::ui::widgets::{self, hbox, text, vbox, LabelStyle};
use agent_relay_desktop_core::contract::owner_inbox::{
    OwnerInboxDecision, OwnerInboxItem, OwnerInboxKind,
};
use chrono::{DateTime, Utc};
use gtk::prelude::*;
use gtk4 as gtk;

impl App {
    /// The selected request and its decision bar, or the quiet line.
    pub(super) fn owner_inbox_detail(&self, page: &OwnerInboxPage, data: &OwnerInboxData, selected: Option<&str>, now: DateTime<Utc>) {
        match data.tab {
            OwnerInboxTab::Waiting => {
                let Some(item) = selected.and_then(|id| data.item(id)) else {
                    if data.search.trim().is_empty() && data.status_note().is_none() && data.held().is_none() {
                        page.detail.append(&quiet(OWNER_INBOX_NOTHING_WAITING_DETAIL));
                    }
                    return;
                };
                // Deny and Approve, or the answer field, right under the
                // request's details.
                let card = self.owner_inbox_card(page, item, None, now);
                card.append(&self.owner_inbox_decision_bar(page, data, item, now));
                let scroller = widgets::scrolled(&card);
                scroller.set_vexpand(true);
                page.detail.append(&scroller);
            }
            OwnerInboxTab::Done => {
                let Some(done) = selected.and_then(|id| data.decided().into_iter().find(|d| d.item.request_id == id)) else {
                    return;
                };
                let card = self.owner_inbox_card(page, &done.item, Some(done), now);
                let scroller = widgets::scrolled(&card);
                scroller.set_vexpand(true);
                page.detail.append(&scroller);
            }
        }
    }

    /// Who asked, what, the agent's note, what it wants to do, the details.
    fn owner_inbox_card(&self, page: &OwnerInboxPage, item: &OwnerInboxItem, done: Option<&OwnerInboxDone>, now: DateTime<Utc>) -> gtk::Box {
        let _ = now;
        let card = vbox(24, &["owner-inbox-card"]);
        widgets::pad(&card, 32, Some(40), Some(16));
        card.append(&self.owner_inbox_card_head(item));
        let title = item.question.clone().unwrap_or_else(|| owner_inbox_title(item));
        card.append(&text(&title, &["owner-inbox-title"]).wrapped().copyable());
        card.append(&card_tags(item, done));
        if let Some(summary) = self.owner_inbox_card_summary(item, done) {
            card.append(&summary);
        }
        if let Some(table) = wants_to(item) {
            card.append(&table);
        }
        if let Some(yours) = your_answer(done) {
            card.append(&yours);
        }
        card.append(&self.owner_inbox_card_details(page, item));
        card
    }

    /// The card's head: who asked, under the session's title when known.
    fn owner_inbox_card_head(&self, item: &OwnerInboxItem) -> gtk::Box {
        // The session it came from over the agent's name, when it runs here.
        let session = item.requester_name.as_deref().and_then(|name| self.owner_inbox_session_title(name));
        let head = vbox(2, &[]);
        if let Some(session) = session {
            head.append(&text(&session, &["owner-inbox-who"]).ellipsized());
            head.append(&text(owner_inbox_requester(item), &["caption", "secondary"]).ellipsized());
        } else {
            head.append(&text(owner_inbox_requester(item), &["owner-inbox-who"]).ellipsized());
        }
        // Where it was asked: "Agent reports: Codex · session 019b2f4e… · Bash · relay-app".
        if let Some(source) = owner_inbox_source_line(item) {
            head.append(&text(&source, &["caption", "tertiary"]).wrapped());
        }
        head
    }

    /// The agent's note and the link to its session, when it has either.
    fn owner_inbox_card_summary(&self, item: &OwnerInboxItem, done: Option<&OwnerInboxDone>) -> Option<gtk::Box> {
        if item.note.is_none() && item.requester_name.is_none() {
            return None;
        }
        let summary = vbox(8, &[]);
        if let Some(note) = &item.note {
            let quote = text(&format!("\u{201C}{note}\u{201D}"), &["owner-inbox-quote"])
                .wrapped()
                .copyable();
            summary.append(&quote);
        }
        if let Some(requester) = item.requester_name.clone() {
            let from = done.is_none().then(|| item.request_id.clone());
            let link = widgets::button(
                &format!("{OWNER_INBOX_SEE_IN_SESSION} \u{2197}"),
                &["flat", "owner-inbox-link"],
                self.on(move |app| app.open_owner_inbox_session(&requester, from.as_deref())),
            );
            link.set_halign(gtk::Align::Start);
            summary.append(&link);
        }
        Some(summary)
    }

    /// Details, and the facts under it when open.
    fn owner_inbox_card_details(&self, page: &OwnerInboxPage, item: &OwnerInboxItem) -> gtk::Box {
        let details = vbox(8, &[]);
        let open = page.details.get();
        let toggle = widgets::button(
            OWNER_INBOX_DETAILS,
            &["flat", "owner-inbox-link"],
            self.on(|app| {
                if let Some(shell) = app.shell() {
                    let page = &shell.owner_inbox;
                    page.details.set(!page.details.get());
                }
                app.render_owner_inbox();
            }),
        );
        toggle.set_halign(gtk::Align::Start);
        details.append(&toggle);
        if open {
            let raw = page.raw.get();
            details.append(&self.owner_inbox_facts(item, raw));
            if raw {
                let json = text(&owner_inbox_raw(item), &["monospace", "owner-inbox-raw"])
                    .wrapped()
                    .copyable();
                details.append(&json);
            }
        }
        details
    }

    /// Asked, Covers, Request and Raw request's Show or Hide.
    fn owner_inbox_facts(&self, item: &OwnerInboxItem, raw: bool) -> gtk::Box {
        let facts = vbox(0, &["owner-inbox-facts"]);
        if let Some(asked) = owner_inbox_requested_at(item, &chrono::Local) {
            facts.append(&fact_row(OWNER_INBOX_ASKED, 88, text(&asked, &[]).upcast()));
            facts.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        }
        if item.single_use == Some(true) {
            facts.append(&fact_row(OWNER_INBOX_COVERS, 88, text(OWNER_INBOX_ONE_USE, &[]).upcast()));
            facts.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        }
        facts.append(&fact_row(
            OWNER_INBOX_REQUEST,
            88,
            text(&item.request_id, &["monospace"]).copyable().upcast(),
        ));
        facts.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        let show = widgets::button(
            if raw { OWNER_INBOX_HIDE } else { OWNER_INBOX_SHOW },
            &["flat", "owner-inbox-link"],
            self.on(|app| {
                if let Some(shell) = app.shell() {
                    let page = &shell.owner_inbox;
                    page.raw.set(!page.raw.get());
                }
                app.render_owner_inbox();
            }),
        );
        show.set_halign(gtk::Align::Start);
        facts.append(&fact_row(OWNER_INBOX_RAW_REQUEST, 88, show.upcast()));
        facts
    }

    /// Deny and Approve, or the answer field (Part B §1.6).
    fn owner_inbox_decision_bar(&self, page: &OwnerInboxPage, data: &OwnerInboxData, item: &OwnerInboxItem, now: DateTime<Utc>) -> gtk::Box {
        let bar = vbox(8, &["owner-inbox-decision"]);
        if let Some(notice) = &data.notice {
            bar.append(&text(notice, &["caption", "warning"]).wrapped());
        }
        let busy = data.sending.as_deref() == Some(item.request_id.as_str());
        if owner_inbox_expired(item, now) {
            let expired = text(OWNER_INBOX_EXPIRED, &["secondary", "owner-inbox-quiet-status"]);
            expired.set_xalign(0.5);
            bar.append(&expired);
        } else if item.kind == OwnerInboxKind::Approval {
            bar.append(&self.owner_inbox_decide_row(item, busy));
        } else {
            self.owner_inbox_answer(&bar, page, item, busy);
        }
        bar
    }

    /// Deny and Approve, side by side.
    fn owner_inbox_decide_row(&self, item: &OwnerInboxItem, busy: bool) -> gtk::Box {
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
        row
    }

    /// The answer field and Send; `placeholder` is its tooltip.
    pub(super) fn owner_inbox_answer_row(&self, page: &OwnerInboxPage, item: &OwnerInboxItem, busy: bool, placeholder: &str) -> gtk::Box {
        let row = hbox(8, &[]);
        let typed = gtk::TextView::with_buffer(&page.answer);
        typed.set_wrap_mode(gtk::WrapMode::WordChar);
        typed.set_hexpand(true);
        typed.add_css_class("compose");
        typed.add_css_class("owner-inbox-answer");
        crate::ui::zoom::size(&typed, -1, 36);
        typed.set_sensitive(!busy);
        widgets::name(&typed, OWNER_INBOX_YOUR_ANSWER);
        typed.set_tooltip_text(Some(placeholder));
        let send = gtk::Button::new();
        let content = hbox(6, &[]);
        content.append(&text(OWNER_INBOX_SEND_SHORT, &[]));
        content.append(&text("Ctrl+\u{21A9}", &["owner-inbox-key"]));
        send.set_child(Some(&content));
        send.add_css_class("primary");
        send.set_valign(gtk::Align::End);
        widgets::action_cursor(&send);
        {
            // `update_owner_inbox_controls` turns it on once the words can go.
            let mut controls = page.controls.borrow_mut();
            controls.request_id = item.request_id.clone();
            controls.send = Some(send.clone());
        }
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
        if !item.allow_other || item.multi_select || item.choices.is_empty() {
            return row;
        }
        let hint = text(
            "Send your typed answer, or clear it to select a choice.",
            &["caption", "secondary"],
        )
        .wrapped();
        hint.set_visible(false);
        page.controls.borrow_mut().choice_draft_hint = Some(hint.clone());
        let column = vbox(4, &[]);
        column.append(&row);
        column.append(&hint);
        column
    }
}

/// The kind, then the outcome or when an approval runs out.
fn card_tags(item: &OwnerInboxItem, done: Option<&OwnerInboxDone>) -> gtk::Box {
    let tags = hbox(8, &[]);
    tags.append(&kind_tag(item));
    if let Some(done) = done {
        tags.append(&outcome_tag(done.outcome, Some(&owner_inbox_clock(done.at, &chrono::Local))));
    } else if item.kind == OwnerInboxKind::Approval {
        expiry_tags(&tags, item);
    }
    tags
}

/// "Expires HH:MM" and what running out means, for an approval with an expiry.
fn expiry_tags(tags: &gtk::Box, item: &OwnerInboxItem) {
    let Some(clock) = owner_inbox_expires_clock(item, &chrono::Local) else {
        return;
    };
    let urgent = owner_inbox_urgent(item);
    let expires = hbox(4, &[if urgent { "owner-inbox-urgent" } else { "owner-inbox-faint" }]);
    if urgent {
        expires.append(&widgets::icon("dialog-warning-symbolic", 12));
    }
    expires.append(&text(&owner_inbox_expires(&clock), &["owner-inbox-strong-caption"]));
    tags.append(&expires);
    tags.append(&text(OWNER_INBOX_COUNTS_AS_DENY, &["caption", "owner-inbox-faint"]));
}

/// "Wants to": an approval's actions, one row each.
fn wants_to(item: &OwnerInboxItem) -> Option<gtk::Box> {
    let actions = owner_inbox_actions(item);
    if item.kind != OwnerInboxKind::Approval || actions.is_empty() {
        return None;
    }
    let table = vbox(0, &["owner-inbox-facts"]);
    widgets::name(&table, OWNER_INBOX_WANTS_TO);
    for (index, action) in actions.iter().enumerate() {
        if index > 0 {
            table.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        }
        let value = vbox(2, &[]);
        value.append(&text(&action.target, &[]).wrapped().copyable());
        if let Some(note) = &action.note {
            value.append(&text(note, &["caption", "owner-inbox-faint"]).wrapped());
        }
        table.append(&fact_row(&action.verb, 56, value.upcast()));
    }
    Some(table)
}

/// The answer sent, for an answered question in Done.
fn your_answer(done: Option<&OwnerInboxDone>) -> Option<gtk::Box> {
    let answer = done.and_then(|done| done.answer.as_deref())?;
    let yours = vbox(4, &[]);
    yours.append(&text(OWNER_INBOX_YOUR_ANSWER, &["owner-inbox-strong-caption", "owner-inbox-faint"]));
    yours.append(&text(&format!("\u{201C}{answer}\u{201D}"), &[]).wrapped().copyable());
    Some(yours)
}

fn fact_row(label: &str, width: i32, value: gtk::Widget) -> gtk::Box {
    let row = hbox(16, &[]);
    widgets::pad(&row, 10, Some(14), None);
    let name = text(label, &["secondary"]);
    name.set_valign(gtk::Align::Start);
    crate::ui::zoom::size(&name, width, -1);
    row.append(&name);
    value.set_hexpand(true);
    row.append(&value);
    row
}
