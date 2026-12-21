//! The request at the top of a session (spec Part B §2), as
//! SessionRequestCard.swift: the same request as in the Inbox, so a
//! decision here goes through the Inbox's Undo window and counts in both.
//! A question is answered in the Inbox.
use super::*;
use crate::models::{
    owner_inbox_title, owner_inbox_urgent, session_request_more, ChatAgent,
    OwnerInboxOutcomeWord, OWNER_INBOX_APPROVE, OWNER_INBOX_DENY, OWNER_INBOX_UNDO,
    SESSION_REQUEST_ANSWER_IN_INBOX, SESSION_REQUEST_BACK, SESSION_REQUEST_DETAILS,
    SESSION_REQUEST_URGENT, SESSION_REQUEST_WAITING_ANSWER, SESSION_REQUEST_WAITING_APPROVAL,
};
use agent_relay_desktop_core::contract::owner_inbox::{OwnerInboxDecision, OwnerInboxKind};

impl App {
    /// Redraws the request card of the session shown, after the Inbox
    /// changed.
    pub(in crate::ui) fn render_session_request(&self) {
        let Some(shell) = self.shell() else {
            return;
        };
        let page = &shell.pages.chat;
        let selected = page.selected.borrow().clone();
        let agent = selected
            .and_then(|key| self.chat_agents().into_iter().find(|agent| agent.key() == key));
        self.render_session_request_for(page, agent.as_ref());
    }

    pub(super) fn render_session_request_for(&self, page: &ChatPage, agent: Option<&ChatAgent>) {
        let origin = self
            .shell()
            .and_then(|shell| shell.owner_inbox.session_origin.borrow().clone());
        let data = self.with_state(|state| state.owner_inbox.clone());
        let now = chrono::Utc::now();
        let names = agent.map(ChatAgent::relay_names).unwrap_or_default();
        let held = names
            .iter()
            .find_map(|name| data.held_decision(Some(name)))
            .cloned();
        let banner = names
            .iter()
            .find_map(|name| data.banner(Some(name), origin.as_deref(), now));
        let signature = format!("{held:?}|{banner:?}");
        if *page.request_drawn.borrow() == signature {
            return;
        }
        *page.request_drawn.borrow_mut() = signature;
        clear(&page.request);
        let card = if let Some(held) = held {
            Some(self.session_request_decided(held.outcome, &owner_inbox_title(&held.item)))
        } else {
            banner.map(|banner| self.session_request_waiting(&banner))
        };
        page.request.set_visible(card.is_some());
        if let Some(card) = card {
            let column = widgets::Column::new(760, &card);
            column.set_fill(true);
            super::super::zoom::margins(&column, 24, 32, 0, 32);
            page.request.append(&column);
        }
    }

    fn session_request_waiting(&self, banner: &crate::models::OwnerInboxBanner) -> gtk::Widget {
        let item = &banner.item;
        let approval = item.kind == OwnerInboxKind::Approval;
        let card = vbox(6, &["session-request"]);
        if banner.from_inbox {
            let id = item.request_id.clone();
            let back = gtk::Button::new();
            let content = hbox(6, &[]);
            content.append(&widgets::icon("go-previous-symbolic", 14));
            content.append(&text(SESSION_REQUEST_BACK, &[]));
            back.set_child(Some(&content));
            back.set_halign(gtk::Align::Start);
            back.set_margin_bottom(6);
            widgets::action_cursor(&back);
            let open = self.on(move |app| app.back_to_owner_inbox(&id));
            back.connect_clicked(move |_| open());
            card.append(&back);
        }
        let head = hbox(8, &["session-request-head"]);
        head.append(&request_dot("dot-amber"));
        head.append(&text(
            if approval {
                SESSION_REQUEST_WAITING_APPROVAL
            } else {
                SESSION_REQUEST_WAITING_ANSWER
            },
            &[],
        ));
        if owner_inbox_urgent(item) {
            head.append(&text(&format!("⚠ {SESSION_REQUEST_URGENT}"), &["session-request-urgent"]));
        }
        head.append(&widgets::spacer());
        if banner.more > 0 {
            head.append(&text(&session_request_more(banner.more), &["session-request-more"]));
        }
        card.append(&head);
        card.append(
            &text(&owner_inbox_title(item), &["session-request-title"])
                .wrapped()
                .copyable(),
        );
        let actions = hbox(8, &[]);
        actions.set_halign(gtk::Align::End);
        actions.set_margin_top(6);
        if !banner.from_inbox {
            let id = item.request_id.clone();
            actions.append(&widgets::button(
                if approval {
                    SESSION_REQUEST_DETAILS
                } else {
                    SESSION_REQUEST_ANSWER_IN_INBOX
                },
                &["flat", "owner-inbox-link"],
                self.on(move |app| app.back_to_owner_inbox(&id)),
            ));
        }
        if approval {
            for (symbol, label, decision, class) in [
                ("window-close-symbolic", OWNER_INBOX_DENY, OwnerInboxDecision::Deny, "owner-inbox-deny"),
                ("object-select-symbolic", OWNER_INBOX_APPROVE, OwnerInboxDecision::Approve, "primary"),
            ] {
                let button = gtk::Button::new();
                button.add_css_class(class);
                widgets::action_cursor(&button);
                let content = hbox(6, &[]);
                content.append(&widgets::icon(symbol, 14));
                content.append(&text(label, &[]));
                button.set_child(Some(&content));
                widgets::name(&button, label);
                let id = item.request_id.clone();
                let decide = self.on(move |app| app.hold_owner_inbox_decision(&id, decision));
                button.connect_clicked(move |_| decide());
                actions.append(&button);
            }
        }
        card.append(&actions);
        card.upcast()
    }

    /// For the Undo window: the outcome, the title and Undo, untinted.
    fn session_request_decided(&self, outcome: OwnerInboxOutcomeWord, title: &str) -> gtk::Widget {
        let row = hbox(8, &["session-request-decided"]);
        row.append(&request_dot(if outcome == OwnerInboxOutcomeWord::Denied {
            "dot-red"
        } else {
            "dot-green"
        }));
        row.append(&text(outcome.label(), &["session-request-outcome"]));
        let title = text(title, &["secondary"]).ellipsized();
        title.set_hexpand(true);
        title.set_xalign(0.0);
        row.append(&title);
        row.append(&widgets::button(
            OWNER_INBOX_UNDO,
            &["flat", "owner-inbox-link"],
            self.on(|app| app.undo_owner_inbox()),
        ));
        row.upcast()
    }
}

/// An 8-point dot.
fn request_dot(color: &str) -> gtk::Box {
    let dot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    dot.add_css_class("dot");
    dot.add_css_class("session-request-dot");
    dot.add_css_class(color);
    dot.set_valign(gtk::Align::Center);
    dot
}
