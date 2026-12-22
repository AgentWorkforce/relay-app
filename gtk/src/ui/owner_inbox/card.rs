//! The Inbox's request card (desktop design Part B §1.4): who asked and what,
//! its tags, the agent's note, what it wants to do, your answer and the
//! details. The Mac's `OwnerInboxDetail.swift`.

use super::super::app::App;
use super::super::widgets::{self, hbox, text, vbox, LabelStyle};
use super::OwnerInboxPage;
use crate::models::{
    owner_inbox_actions, owner_inbox_clock, owner_inbox_expires, owner_inbox_expires_clock,
    owner_inbox_raw, owner_inbox_requested_at, owner_inbox_requester, owner_inbox_title,
    owner_inbox_urgent, OwnerInboxDone, OwnerInboxOutcomeWord, OWNER_INBOX_APPROVAL,
    OWNER_INBOX_ASKED, OWNER_INBOX_COUNTS_AS_DENY, OWNER_INBOX_COVERS, OWNER_INBOX_DETAILS,
    OWNER_INBOX_HIDE, OWNER_INBOX_ONE_USE, OWNER_INBOX_QUESTION, OWNER_INBOX_RAW_REQUEST,
    OWNER_INBOX_REQUEST, OWNER_INBOX_SEE_IN_SESSION, OWNER_INBOX_SHOW, OWNER_INBOX_WANTS_TO,
    OWNER_INBOX_YOUR_ANSWER,
};
use agent_relay_desktop_core::contract::owner_inbox::{OwnerInboxItem, OwnerInboxKind};
use chrono::{DateTime, Utc};
use gtk::prelude::*;
use gtk4 as gtk;

impl App {
    /// Who asked, what, the agent's note, what it wants to do, the details.
    pub(super) fn owner_inbox_card(
        &self,
        page: &OwnerInboxPage,
        item: &OwnerInboxItem,
        done: Option<&OwnerInboxDone>,
        now: DateTime<Utc>,
    ) -> gtk::Box {
        let _ = now;
        let card = vbox(24, &["owner-inbox-card"]);
        widgets::pad(&card, 32, Some(40), Some(16));
        let who = text(owner_inbox_requester(item), &["owner-inbox-who"]).ellipsized();
        card.append(&who);
        let title = item.question.clone().unwrap_or_else(|| owner_inbox_title(item));
        card.append(&text(&title, &["owner-inbox-title"]).wrapped().copyable());
        card.append(&card_tags(item, done));
        if let Some(summary) = self.owner_inbox_summary(item, done) {
            card.append(&summary);
        }
        if let Some(table) = wants_to(item) {
            card.append(&table);
        }
        if let Some(answer) = done.and_then(|done| done.answer.as_deref()) {
            let yours = vbox(4, &[]);
            yours.append(&text(OWNER_INBOX_YOUR_ANSWER, &["owner-inbox-strong-caption", "owner-inbox-faint"]));
            yours.append(&text(&format!("\u{201C}{answer}\u{201D}"), &[]).wrapped().copyable());
            card.append(&yours);
        }
        card.append(&self.owner_inbox_details(page, item));
        card
    }

    /// The agent's note and the link to its session.
    fn owner_inbox_summary(&self, item: &OwnerInboxItem, done: Option<&OwnerInboxDone>) -> Option<gtk::Box> {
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

    /// The Details toggle and, when open, when it was asked, what it covers,
    /// its id and the raw request.
    fn owner_inbox_details(&self, page: &OwnerInboxPage, item: &OwnerInboxItem) -> gtk::Box {
        let details = vbox(8, &[]);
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
        if !page.details.get() {
            return details;
        }
        let raw = page.raw.get();
        details.append(&self.owner_inbox_facts(item, raw));
        if raw {
            let json = text(&owner_inbox_raw(item), &["monospace", "owner-inbox-raw"])
                .wrapped()
                .copyable();
            details.append(&json);
        }
        details
    }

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
}

/// The kind, then the outcome once decided or the expiry while waiting.
fn card_tags(item: &OwnerInboxItem, done: Option<&OwnerInboxDone>) -> gtk::Box {
    let tags = hbox(8, &[]);
    tags.append(&kind_tag(item));
    if let Some(done) = done {
        tags.append(&outcome_tag(done.outcome, Some(&owner_inbox_clock(done.at, &chrono::Local))));
        return tags;
    }
    if item.kind != OwnerInboxKind::Approval {
        return tags;
    }
    if let Some(clock) = owner_inbox_expires_clock(item, &chrono::Local) {
        let urgent = owner_inbox_urgent(item);
        let expires = hbox(4, &[if urgent { "owner-inbox-urgent" } else { "owner-inbox-faint" }]);
        if urgent {
            expires.append(&widgets::icon("dialog-warning-symbolic", 12));
        }
        expires.append(&text(&owner_inbox_expires(&clock), &["owner-inbox-strong-caption"]));
        tags.append(&expires);
        tags.append(&text(OWNER_INBOX_COUNTS_AS_DENY, &["caption", "owner-inbox-faint"]));
    }
    tags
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

pub(super) fn kind_tag(item: &OwnerInboxItem) -> gtk::Label {
    let (label, class) = match item.kind {
        OwnerInboxKind::Approval => (OWNER_INBOX_APPROVAL, "approval"),
        OwnerInboxKind::Question => (OWNER_INBOX_QUESTION, "question"),
    };
    let tag = text(label, &["owner-inbox-tag", class]);
    tag.set_halign(gtk::Align::Start);
    tag
}

pub(super) fn outcome_tag(outcome: OwnerInboxOutcomeWord, at: Option<&str>) -> gtk::Label {
    let class = if outcome == OwnerInboxOutcomeWord::Denied { "denied" } else { "approved" };
    let words = match at {
        Some(at) => format!("{} {at}", outcome.label()),
        None => outcome.label().to_string(),
    };
    let tag = text(&words, &["owner-inbox-tag", class]);
    tag.set_halign(gtk::Align::Start);
    tag
}

fn fact_row(label: &str, width: i32, value: gtk::Widget) -> gtk::Box {
    let row = hbox(16, &[]);
    widgets::pad(&row, 10, Some(14), None);
    let name = text(label, &["secondary"]);
    name.set_valign(gtk::Align::Start);
    super::super::zoom::size(&name, width, -1);
    row.append(&name);
    value.set_hexpand(true);
    row.append(&value);
    row
}
