//! Draws Needs your input: the filter, the list, and the item open in place.

use super::super::app::App;
use super::super::widgets::{self, clear, hbox, text, vbox, LabelStyle, Tone};
use crate::models::{
    owner_inbox_action_text, owner_inbox_expired, owner_inbox_requested_at, owner_inbox_requester,
    OwnerInboxData, OwnerInboxFilter, OWNER_INBOX_ACTIONS, OWNER_INBOX_ANSWER_PLACEHOLDER,
    OWNER_INBOX_APPROVAL, OWNER_INBOX_BLOCKING, OWNER_INBOX_EMPTY, OWNER_INBOX_EMPTY_FILTERED,
    OWNER_INBOX_EXPIRED, OWNER_INBOX_OPEN_SESSION, OWNER_INBOX_QUESTION, OWNER_INBOX_SEND,
    OWNER_INBOX_SENDING, OWNER_INBOX_SINGLE_USE, OWNER_INBOX_TRUNCATED, OWNER_INBOX_URGENT,
};
use agent_relay_desktop_core::contract::owner_inbox::{
    OwnerInboxDecision, OwnerInboxItem, OwnerInboxKind, OwnerInboxSeverity,
};
use chrono::{DateTime, Utc};
use gtk::prelude::*;
use gtk4 as gtk;

impl App {
    /// Draws the page from the inbox as last read.
    pub(in crate::ui) fn render_owner_inbox(&self) {
        let Some(shell) = self.shell() else {
            return;
        };
        let page = &shell.owner_inbox;
        let data = self.with_state(|state| state.owner_inbox.clone());
        let now = Utc::now();
        if page
            .review
            .borrow()
            .as_ref()
            .is_some_and(|review| !self.owner_review_matches(review))
        {
            page.review.replace(None);
        }
        let expired: Vec<bool> = data
            .shown()
            .iter()
            .map(|item| owner_inbox_expired(item, now))
            .collect();
        let (site, workspace) = self.site_and_workspace();
        let signature = format!(
            "{data:?}|{expired:?}|{:?}|{}",
            page.review.borrow(),
            site.heading(&workspace)
        );
        if *page.drawn.borrow() == signature {
            return;
        }
        *page.drawn.borrow_mut() = signature;
        if *page.answer_for.borrow() != data.open {
            page.set_answer_text("");
            page.answer_for.replace(data.open.clone());
        }
        clear(&page.root);
        page.root.append(&self.owner_inbox_filters(data.filter));
        page.root
            .append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        let list = vbox(0, &[]);
        widgets::pad(&list, 12, Some(24), Some(24));
        if let Some(notice) = &data.notice {
            list.append(&widgets::notice(notice, Tone::Warn));
        }
        if let Some(note) = data.status_note() {
            list.append(&text(note, &["secondary"]).wrapped());
        }
        let count = data.earlier_count();
        if count > 0 {
            let label = if data.show_earlier {
                "Hide earlier questions".to_string()
            } else {
                format!("Show earlier questions ({count})")
            };
            let toggle = gtk::Button::with_label(&label);
            toggle.set_halign(gtk::Align::Start);
            toggle.add_css_class("flat");
            widgets::action_cursor(&toggle);
            let change = self.on(|app| {
                app.update_state(|state| {
                    state.owner_inbox.show_earlier = !state.owner_inbox.show_earlier;
                });
                app.render_owner_inbox();
            });
            toggle.connect_clicked(move |_| change());
            list.append(&toggle);
        }
        self.owner_inbox_items(&list, &data, now);
        if data.truncated {
            list.append(&text(OWNER_INBOX_TRUNCATED, &["caption", "secondary"]).wrapped());
        }
        page.root.append(&widgets::scrolled(&list));
    }

    fn owner_inbox_filters(&self, chosen: OwnerInboxFilter) -> gtk::Box {
        let bar = hbox(4, &[]);
        widgets::pad(&bar, 10, Some(24), Some(10));
        for filter in OwnerInboxFilter::ALL {
            let button = gtk::Button::with_label(filter.label());
            button.add_css_class("sidebar-row");
            if filter == chosen {
                button.add_css_class("selected");
            }
            widgets::action_cursor(&button);
            let choose = self.on(move |app| app.set_owner_inbox_filter(filter));
            button.connect_clicked(move |_| choose());
            bar.append(&button);
        }
        let heading = self.site_badge_heading();
        heading.set_hexpand(true);
        heading.set_halign(gtk::Align::End);
        bar.append(&heading);
        bar
    }

    fn owner_inbox_items(&self, list: &gtk::Box, data: &OwnerInboxData, now: DateTime<Utc>) {
        let shown = data.shown();
        if shown.is_empty() {
            if data.status_note().is_none() {
                let empty = if data.filter == OwnerInboxFilter::All {
                    OWNER_INBOX_EMPTY
                } else {
                    OWNER_INBOX_EMPTY_FILTERED
                };
                list.append(&text(empty, &["secondary"]).wrapped());
                let (site, workspace) = self.site_and_workspace();
                let hint = text(
                    &site.owner_inbox_empty_hint(&workspace),
                    &["caption", "secondary"],
                )
                .wrapped();
                hint.set_margin_top(4);
                list.append(&hint);
            }
            return;
        }
        for item in shown {
            let open = data.open.as_deref() == Some(item.request_id.as_str());
            list.append(&self.owner_inbox_row(item, open));
            if open {
                let sending = data.sending.as_deref() == Some(item.request_id.as_str());
                list.append(&self.owner_inbox_detail(
                    item,
                    owner_inbox_expired(item, now),
                    sending,
                ));
            }
            list.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        }
    }

    /// An item's row: who asked, what kind, and how pressing.
    fn owner_inbox_row(&self, item: &OwnerInboxItem, open: bool) -> gtk::Button {
        let button = gtk::Button::new();
        button.add_css_class("sidebar-row");
        if open {
            button.add_css_class("selected");
        }
        widgets::action_cursor(&button);
        let content = vbox(2, &[]);
        widgets::pad(&content, 8, Some(6), Some(8));
        let heading = hbox(8, &[]);
        heading.append(&text(owner_inbox_requester(item), &["row-title"]).ellipsized());
        heading.append(&text(&kind_words(item), &["caption", "secondary"]));
        if let Some(at) = owner_inbox_requested_at(item, &chrono::Local) {
            let timestamp = text(&at, &["caption", "secondary"]);
            timestamp.set_hexpand(true);
            timestamp.set_xalign(1.0);
            heading.append(&timestamp);
        }
        content.append(&heading);
        content.append(&text(&summary(item), &["secondary"]).ellipsized());
        button.set_child(Some(&content));
        let id = item.request_id.clone();
        let toggle = self.on(move |app| app.toggle_owner_inbox_item(&id));
        button.connect_clicked(move |_| toggle());
        if item.kind == OwnerInboxKind::Approval {
            let drag = gtk::GestureDrag::new();
            let id = item.request_id.clone();
            let weak = self.downgrade();
            drag.connect_drag_end(move |_, x, y| {
                if x.abs() >= 80.0 && x.abs() > y.abs() * 1.5 {
                    if let Some(app) = weak.upgrade() {
                        app.stage_owner_inbox_decision(
                            &id,
                            if x > 0.0 {
                                OwnerInboxDecision::Approve
                            } else {
                                OwnerInboxDecision::Deny
                            },
                        );
                    }
                }
            });
            button.add_controller(drag);
        }
        button
    }

    /// The item open in place.
    fn owner_inbox_detail(&self, item: &OwnerInboxItem, expired: bool, sending: bool) -> gtk::Box {
        let detail = vbox(8, &["owner-inbox-detail"]);
        widgets::pad(&detail, 8, Some(6), Some(12));
        if let Some(question) = &item.question {
            detail.append(&text(question, &[]).wrapped().copyable());
        }
        if !item.actions.is_empty() {
            detail.append(&text(OWNER_INBOX_ACTIONS, &["caption", "secondary"]));
            for action in &item.actions {
                detail.append(
                    &text(&super::review::action_details(action), &["monospace"]).wrapped(),
                );
            }
        }
        if let Some(note) = &item.note {
            detail.append(&text(note, &["secondary"]).wrapped());
        }
        if item.single_use == Some(true) {
            detail.append(&text(OWNER_INBOX_SINGLE_USE, &["caption", "secondary"]));
        }
        if expired {
            detail.append(&text(OWNER_INBOX_EXPIRED, &["caption", "warning"]));
        } else if item.kind == OwnerInboxKind::Question {
            detail.append(&self.owner_inbox_answer_box(&item.request_id, sending));
        } else {
            if let Some(review) = self
                .shell()
                .and_then(|shell| shell.owner_inbox.review.borrow().clone())
                .filter(|review| review.item.request_id == item.request_id)
            {
                detail.append(&self.owner_inbox_review(&review, sending));
            } else {
                detail.append(&self.owner_inbox_decision(&item.request_id, sending));
            }
        }
        if let Some(requester) = item.requester_name.clone() {
            let link = gtk::Button::with_label(OWNER_INBOX_OPEN_SESSION);
            link.add_css_class("flat");
            link.add_css_class("link");
            link.set_halign(gtk::Align::Start);
            widgets::action_cursor(&link);
            let open = self.on(move |app| app.open_owner_inbox_session(&requester));
            link.connect_clicked(move |_| open());
            detail.append(&link);
        }
        detail
    }

    fn owner_inbox_answer_box(&self, id: &str, sending: bool) -> gtk::Box {
        let compose = hbox(10, &[]);
        let typed = self
            .shell()
            .map(|shell| gtk::TextView::with_buffer(&shell.owner_inbox.answer))
            .unwrap_or_default();
        typed.set_wrap_mode(gtk::WrapMode::WordChar);
        super::super::zoom::size(&typed, -1, 64);
        typed.set_hexpand(true);
        typed.add_css_class("compose");
        typed.set_sensitive(!sending);
        widgets::name(&typed, OWNER_INBOX_ANSWER_PLACEHOLDER);
        compose.append(&typed);
        let send = gtk::Button::with_label(if sending {
            OWNER_INBOX_SENDING
        } else {
            OWNER_INBOX_SEND
        });
        widgets::action_cursor(&send);
        send.add_css_class("primary");
        send.set_valign(gtk::Align::End);
        send.set_sensitive(!sending);
        let id = id.to_string();
        let answer = self.on(move |app| app.send_owner_inbox_answer(&id));
        send.connect_clicked(move |_| answer());
        compose.append(&send);
        compose
    }

    fn owner_inbox_decision(&self, id: &str, sending: bool) -> gtk::Box {
        let buttons = hbox(8, &[]);
        let choices = [
            ("Review approval", OwnerInboxDecision::Approve, "primary"),
            ("Review denial", OwnerInboxDecision::Deny, "flat"),
        ];
        for (label, decision, class) in choices {
            let button = gtk::Button::with_label(label);
            button.add_css_class(class);
            widgets::action_cursor(&button);
            button.set_sensitive(!sending);
            let id = id.to_string();
            let decide = self.on(move |app| app.stage_owner_inbox_decision(&id, decision));
            button.connect_clicked(move |_| decide());
            buttons.append(&button);
        }
        if sending {
            buttons.append(&text(OWNER_INBOX_SENDING, &["caption", "secondary"]));
        }
        buttons
    }
}

/// "Question", "Approval", led by how pressing it is.
fn kind_words(item: &OwnerInboxItem) -> String {
    let kind = match item.kind {
        OwnerInboxKind::Question => OWNER_INBOX_QUESTION,
        OwnerInboxKind::Approval => OWNER_INBOX_APPROVAL,
    };
    match item.severity {
        OwnerInboxSeverity::Blocking => format!("{OWNER_INBOX_BLOCKING} · {kind}"),
        OwnerInboxSeverity::Urgent => format!("{OWNER_INBOX_URGENT} · {kind}"),
        OwnerInboxSeverity::Normal => kind.to_string(),
    }
}

/// The row's one line: the question, or the first action asked for.
fn summary(item: &OwnerInboxItem) -> String {
    let first = item
        .question
        .clone()
        .or_else(|| item.actions.first().map(owner_inbox_action_text));
    first
        .or_else(|| item.note.clone())
        .unwrap_or_default()
        .lines()
        .next()
        .unwrap_or_default()
        .to_string()
}
