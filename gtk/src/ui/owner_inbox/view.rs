//! Draws the Inbox (desktop design Part B §1): search and the filter over
//! the list, the selected request beside it with its decision bar, and the
//! Undo bar while a decision waits. J/K or the arrows move, A approves, D
//! denies, Return starts an answer and Ctrl+Z takes a decision back. The
//! Mac's `OwnerInboxView.swift` and `OwnerInboxDetail.swift`.

use super::super::app::App;
use super::super::widgets::{self, clear, hbox, text, vbox, LabelStyle};
use super::OwnerInboxPage;
use crate::models::{
    owner_inbox_actions, owner_inbox_ago, owner_inbox_answer_style, owner_inbox_source_line, owner_inbox_clock, owner_inbox_expired,
    owner_inbox_expires, owner_inbox_expires_clock, owner_inbox_minutes_left,
    owner_inbox_minutes_until, owner_inbox_no_matches, owner_inbox_raw, owner_inbox_requested_at,
    owner_inbox_requester, owner_inbox_title, owner_inbox_urgent, OwnerInboxData, OwnerInboxDone,
    OwnerInboxAnswerStyle, OwnerInboxFilter, OwnerInboxHeld, OwnerInboxOutcomeWord, OwnerInboxTab,
    OWNER_INBOX_NO, OWNER_INBOX_OTHER_PLACEHOLDER, OWNER_INBOX_SUBMIT, OWNER_INBOX_YES,
    OWNER_INBOX_APPROVAL, OWNER_INBOX_APPROVE, OWNER_INBOX_ASKED,
    OWNER_INBOX_COUNTS_AS_DENY, OWNER_INBOX_COVERS, OWNER_INBOX_DENY, OWNER_INBOX_DETAILS,
    OWNER_INBOX_EXPIRED, OWNER_INBOX_FILTER, OWNER_INBOX_HIDE, OWNER_INBOX_NOTHING_DECIDED,
    OWNER_INBOX_NOTHING_WAITING, OWNER_INBOX_NOTHING_WAITING_DETAIL, OWNER_INBOX_ONE_USE,
    OWNER_INBOX_QUESTION, OWNER_INBOX_RAW_REQUEST, OWNER_INBOX_REQUEST, OWNER_INBOX_SEARCH,
    OWNER_INBOX_SEE_IN_SESSION, OWNER_INBOX_SEND_SHORT, OWNER_INBOX_SHOW, OWNER_INBOX_TRUNCATED,
    OWNER_INBOX_TYPE_ANSWER, OWNER_INBOX_UNDO, OWNER_INBOX_UNDO_WINDOW, OWNER_INBOX_URGENT,
    OWNER_INBOX_WANTS_TO, OWNER_INBOX_YOUR_ANSWER,
};
use agent_relay_desktop_core::contract::owner_inbox::{
    OwnerInboxChoice, OwnerInboxDecision, OwnerInboxItem, OwnerInboxKind,
};
use chrono::{DateTime, Utc};
use gtk::prelude::*;
use gtk4 as gtk;
use std::cell::{Cell, RefCell};

/// Builds the page once: the search, the filter, the columns and the keys.
pub(super) fn build(app: &App) -> OwnerInboxPage {
    let root = vbox(0, &["owner-inbox-page"]);
    root.set_focusable(true);
    let overlay = gtk::Overlay::new();
    overlay.set_hexpand(true);
    overlay.set_vexpand(true);
    root.append(&overlay);
    let columns = hbox(0, &[]);
    overlay.set_child(Some(&columns));

    let left = vbox(0, &["owner-inbox-list"]);
    super::super::zoom::size(&left, 360, -1);
    left.set_hexpand(false);
    let bar = hbox(8, &[]);
    widgets::pad(&bar, 8, Some(10), None);
    let search = gtk::SearchEntry::new();
    search.set_placeholder_text(Some(OWNER_INBOX_SEARCH));
    search.set_hexpand(true);
    search.add_css_class("owner-inbox-search");
    widgets::name(&search, OWNER_INBOX_SEARCH);
    let weak = app.downgrade();
    search.connect_search_changed(move |entry| {
        if let Some(app) = weak.upgrade() {
            app.set_owner_inbox_search(&entry.text());
        }
    });
    let weak = app.downgrade();
    search.connect_stop_search(move |entry| {
        entry.set_text("");
        if let Some(app) = weak.upgrade() {
            if let Some(shell) = app.shell() {
                shell.owner_inbox.root.grab_focus();
            }
        }
    });
    bar.append(&search);
    let filter = gtk::MenuButton::new();
    filter.add_css_class("flat");
    filter.set_widget_name("owner-inbox-filter");
    let filter_label = hbox(6, &[]);
    filter.set_child(Some(&filter_label));
    let pop = gtk::Popover::new();
    let filter_menu = vbox(0, &["session-filter-options"]);
    widgets::pad(&filter_menu, 4, Some(4), None);
    super::super::zoom::size(&filter_menu, 200, -1);
    pop.set_child(Some(&filter_menu));
    filter.set_popover(Some(&pop));
    bar.append(&filter);
    left.append(&bar);
    let status = vbox(4, &[]);
    left.append(&status);
    let list = vbox(0, &[]);
    list.set_vexpand(true);
    left.append(&list);
    columns.append(&left);
    columns.append(&gtk::Separator::new(gtk::Orientation::Vertical));
    let detail = vbox(0, &["owner-inbox-detail"]);
    detail.set_hexpand(true);
    detail.set_vexpand(true);
    columns.append(&detail);

    let undo = vbox(0, &[]);
    undo.set_halign(gtk::Align::Center);
    undo.set_valign(gtk::Align::End);
    widgets::pad(&undo, 0, Some(24), Some(24));
    overlay.add_overlay(&undo);

    let answer = gtk::TextBuffer::new(None);
    // Typing pins the selected request, so a new arrival above it does not
    // take the draft away.
    let weak = app.downgrade();
    answer.connect_changed(move |buffer| {
        let Some(app) = weak.upgrade() else {
            return;
        };
        if buffer.char_count() == 0 {
            return;
        }
        app.update_state(|state| {
            let data = &mut state.owner_inbox;
            if data.open.is_none() {
                data.open = data.selected();
            }
        });
    });

    let keys = gtk::EventControllerKey::new();
    let weak = app.downgrade();
    keys.connect_key_pressed(move |_, key, _, modifiers| {
        weak.upgrade()
            .map(|app| app.owner_inbox_key(key, modifiers))
            .unwrap_or(gtk::glib::Propagation::Proceed)
    });
    root.add_controller(keys);

    OwnerInboxPage {
        root,
        search,
        filter,
        filter_label,
        filter_menu,
        status,
        list,
        detail,
        undo,
        drawn: RefCell::default(),
        answer,
        answer_for: RefCell::default(),
        details: Cell::new(false),
        raw: Cell::new(false),
        undo_window: Cell::new(OWNER_INBOX_UNDO_WINDOW),
        session_origin: RefCell::default(),
    }
}

impl App {
    /// Inbox keys (Part B §1.8); text fields keep their own.
    fn owner_inbox_key(&self, key: gtk::gdk::Key, modifiers: gtk::gdk::ModifierType) -> gtk::glib::Propagation {
        use gtk::gdk::{Key, ModifierType};
        use gtk::glib::Propagation;
        let in_text = self
            .shell()
            .and_then(|shell| shell.owner_inbox.root.root())
            .and_then(|window| window.focus())
            .is_some_and(|focus| {
                focus.is::<gtk::Text>() || focus.is::<gtk::TextView>() || focus.is::<gtk::Entry>()
            });
        if in_text {
            return Propagation::Proceed;
        }
        let control = modifiers.contains(ModifierType::CONTROL_MASK);
        if control && matches!(key, Key::z | Key::Z) {
            if self.with_state(|state| state.owner_inbox.held().is_some()) {
                self.undo_owner_inbox();
                return Propagation::Stop;
            }
            return Propagation::Proceed;
        }
        if modifiers.intersects(ModifierType::CONTROL_MASK | ModifierType::ALT_MASK | ModifierType::SUPER_MASK) {
            return Propagation::Proceed;
        }
        let selected = self.with_state(|state| {
            let data = &state.owner_inbox;
            (data.tab == OwnerInboxTab::Waiting)
                .then(|| data.selected().and_then(|id| data.item(&id).cloned()))
                .flatten()
        });
        match key {
            Key::Down | Key::j => self.step_owner_inbox(1),
            Key::Up | Key::k => self.step_owner_inbox(-1),
            Key::a | Key::d => {
                let Some(item) = selected.filter(|item| item.kind == OwnerInboxKind::Approval) else {
                    return Propagation::Proceed;
                };
                let decision = if key == Key::a {
                    OwnerInboxDecision::Approve
                } else {
                    OwnerInboxDecision::Deny
                };
                self.hold_owner_inbox_decision(&item.request_id, decision);
            }
            Key::Return | Key::KP_Enter => {
                if !selected.is_some_and(|item| item.kind == OwnerInboxKind::Question) {
                    return Propagation::Proceed;
                }
                if let Some(view) = self.shell().and_then(|shell| answer_view(&shell.owner_inbox.detail)) {
                    view.grab_focus();
                }
            }
            _ => return Propagation::Proceed,
        }
        Propagation::Stop
    }

    /// Draws the page from the inbox as last read.
    pub(in crate::ui) fn render_owner_inbox(&self) {
        let Some(shell) = self.shell() else {
            return;
        };
        self.render_session_request();
        let page = &shell.owner_inbox;
        let data = self.with_state(|state| state.owner_inbox.clone());
        let now = Utc::now();
        let expired: Vec<bool> = data
            .shown()
            .iter()
            .map(|item| owner_inbox_expired(item, now))
            .collect();
        let signature = format!(
            "{data:?}|{expired:?}|{}|{}|{}",
            page.details.get(),
            page.raw.get(),
            now.timestamp() / 60
        );
        if *page.drawn.borrow() == signature {
            return;
        }
        let selected = data.selected();
        let reselected = !page.drawn.borrow().is_empty()
            && *page.answer_for.borrow() != selected
            && page.answer_for.borrow().is_some();
        *page.drawn.borrow_mut() = signature;
        if *page.answer_for.borrow() != selected {
            page.set_answer_text("");
            page.answer_for.replace(selected.clone());
        }
        if reselected {
            page.details.set(false);
            page.raw.set(false);
        }
        if page.search.text() != data.search {
            page.search.set_text(&data.search);
        }
        self.owner_inbox_filter(page, &data);
        clear(&page.status);
        if let Some(note) = data.status_note() {
            let note = text(note, &["caption", "secondary"]).wrapped();
            widgets::pad(&note, 0, Some(20), Some(8));
            page.status.append(&note);
        }
        clear(&page.list);
        page.list.append(&self.owner_inbox_rows(&data, now));
        clear(&page.detail);
        self.owner_inbox_detail(page, &data, selected.as_deref(), now);
        clear(&page.undo);
        if let Some(held) = data.held() {
            page.undo.append(&self.owner_inbox_undo_bar(held));
        }
        if page.root.is_mapped() && page.root.root().and_then(|window| window.focus()).is_none() {
            page.root.grab_focus();
        }
    }

    /// The filter button and its menu (Part B §1.3).
    fn owner_inbox_filter(&self, page: &OwnerInboxPage, data: &OwnerInboxData) {
        clear(&page.filter_label);
        page.filter_label.append(&widgets::icon("view-list-symbolic", 14));
        if data.filter != OwnerInboxFilter::All {
            page.filter_label.append(&dot(data.filter));
        }
        page.filter_label.append(&text(data.tab.label(), &[]));
        page.filter_label.append(&text(
            &data.tab_count(data.tab, data.filter).to_string(),
            &["owner-inbox-faint", "numeric"],
        ));
        page.filter_label.append(&widgets::icon("pan-down-symbolic", 12));
        widgets::name(
            &page.filter,
            &format!("{OWNER_INBOX_FILTER}: {}, {}", data.tab.label(), data.filter.label()),
        );
        clear(&page.filter_menu);
        for tab in OwnerInboxTab::ALL {
            let count = data.tab_count(tab, data.filter);
            let choose = self.on(move |app| app.set_owner_inbox_tab(tab));
            page.filter_menu
                .append(&menu_row(tab.label(), count, data.tab == tab, None, choose));
        }
        page.filter_menu
            .append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        for kind in OwnerInboxFilter::ALL {
            let count = data.tab_count(data.tab, kind);
            let choose = self.on(move |app| app.set_owner_inbox_filter(kind));
            page.filter_menu
                .append(&menu_row(kind.label(), count, data.filter == kind, Some(dot(kind)), choose));
        }
    }

    /// The rows (Part B §1.4), or the quiet line when there are none.
    fn owner_inbox_rows(&self, data: &OwnerInboxData, now: DateTime<Utc>) -> gtk::Widget {
        let selected = data.selected();
        let rows = vbox(0, &[]);
        let empty = match data.tab {
            OwnerInboxTab::Waiting => {
                let shown = data.shown();
                for item in &shown {
                    let tag = kind_tag(item);
                    rows.append(&self.owner_inbox_row(
                        item,
                        selected.as_deref() == Some(item.request_id.as_str()),
                        when(item, now),
                        tag,
                    ));
                }
                if data.truncated {
                    let more = text(OWNER_INBOX_TRUNCATED, &["caption", "secondary"]).wrapped();
                    widgets::pad(&more, 12, None, None);
                    rows.append(&more);
                }
                shown.is_empty().then(|| {
                    if !data.search.trim().is_empty() {
                        owner_inbox_no_matches(&data.search)
                    } else if data.status_note().is_none() {
                        OWNER_INBOX_NOTHING_WAITING.to_string()
                    } else {
                        String::new()
                    }
                })
            }
            OwnerInboxTab::Done => {
                let decided = data.decided();
                for done in &decided {
                    let at = text(&owner_inbox_clock(done.at, &chrono::Local), &["owner-inbox-faint"]);
                    rows.append(&self.owner_inbox_row(
                        &done.item,
                        selected.as_deref() == Some(done.item.request_id.as_str()),
                        at.upcast(),
                        outcome_tag(done.outcome, None),
                    ));
                }
                decided.is_empty().then(|| {
                    if data.search.trim().is_empty() {
                        OWNER_INBOX_NOTHING_DECIDED.to_string()
                    } else {
                        owner_inbox_no_matches(&data.search)
                    }
                })
            }
        };
        if let Some(line) = empty {
            return quiet(&line).upcast();
        }
        widgets::scrolled(&rows).upcast()
    }

    /// One row: who and when, the title, and the kind or outcome.
    fn owner_inbox_row(&self, item: &OwnerInboxItem, selected: bool, when: gtk::Widget, tag: gtk::Label) -> gtk::Button {
        let button = gtk::Button::new();
        button.add_css_class("owner-inbox-row");
        if selected {
            button.add_css_class("selected");
        }
        widgets::action_cursor(&button);
        let content = vbox(8, &[]);
        widgets::pad(&content, 10, Some(20), None);
        let head = hbox(6, &[]);
        let who = text(owner_inbox_requester(item), &["caption", "secondary"]).ellipsized();
        who.set_hexpand(true);
        head.append(&who);
        head.append(&when);
        content.append(&head);
        let title = owner_inbox_title(item);
        let heading = text(&title, &["owner-inbox-row-title"]).ellipsized();
        heading.set_tooltip_text(Some(&title));
        content.append(&heading);
        tag.set_halign(gtk::Align::Start);
        content.append(&tag);
        button.set_child(Some(&content));
        let id = item.request_id.clone();
        let select = self.on(move |app| {
            app.select_owner_inbox_item(&id);
            if let Some(shell) = app.shell() {
                shell.owner_inbox.root.grab_focus();
            }
        });
        button.connect_clicked(move |_| select());
        button
    }

    /// The selected request and its decision bar, or the quiet line.
    fn owner_inbox_detail(&self, page: &OwnerInboxPage, data: &OwnerInboxData, selected: Option<&str>, now: DateTime<Utc>) {
        match data.tab {
            OwnerInboxTab::Waiting => {
                let Some(item) = selected.and_then(|id| data.item(id)) else {
                    if data.search.trim().is_empty() && data.status_note().is_none() && data.held().is_none() {
                        page.detail.append(&quiet(OWNER_INBOX_NOTHING_WAITING_DETAIL));
                    }
                    return;
                };
                let card = self.owner_inbox_card(page, item, None, now);
                let scroller = widgets::scrolled(&card);
                scroller.set_vexpand(true);
                page.detail.append(&scroller);
                page.detail.append(&self.owner_inbox_decision_bar(page, data, item, now));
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
        let head = vbox(2, &[]);
        head.append(&text(owner_inbox_requester(item), &["owner-inbox-who"]).ellipsized());
        // Where it was asked: "Codex · session 019b2f4e… · Bash · relay-app".
        if let Some(source) = owner_inbox_source_line(item) {
            head.append(&text(&source, &["caption", "secondary"]).wrapped());
        }
        card.append(&head);
        let title = item.question.clone().unwrap_or_else(|| owner_inbox_title(item));
        card.append(&text(&title, &["owner-inbox-title"]).wrapped().copyable());

        let tags = hbox(8, &[]);
        tags.append(&kind_tag(item));
        if let Some(done) = done {
            tags.append(&outcome_tag(done.outcome, Some(&owner_inbox_clock(done.at, &chrono::Local))));
        } else if item.kind == OwnerInboxKind::Approval {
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
        }
        card.append(&tags);

        if item.note.is_some() || item.requester_name.is_some() {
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
            card.append(&summary);
        }

        let actions = owner_inbox_actions(item);
        if item.kind == OwnerInboxKind::Approval && !actions.is_empty() {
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
            card.append(&table);
        }

        if let Some(answer) = done.and_then(|done| done.answer.as_deref()) {
            let yours = vbox(4, &[]);
            yours.append(&text(OWNER_INBOX_YOUR_ANSWER, &["owner-inbox-strong-caption", "owner-inbox-faint"]));
            yours.append(&text(&format!("\u{201C}{answer}\u{201D}"), &[]).wrapped().copyable());
            card.append(&yours);
        }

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
            let raw = page.raw.get();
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
            details.append(&facts);
            if raw {
                let json = text(&owner_inbox_raw(item), &["monospace", "owner-inbox-raw"])
                    .wrapped()
                    .copyable();
                details.append(&json);
            }
        }
        card.append(&details);
        card
    }

    /// Deny and Approve, or the answer field (Part B §1.6).
    fn owner_inbox_decision_bar(&self, page: &OwnerInboxPage, data: &OwnerInboxData, item: &OwnerInboxItem, now: DateTime<Utc>) -> gtk::Box {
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
            self.owner_inbox_answer(&bar, page, item, busy);
        }
        bar
    }

    /// How a question is answered: Yes and No, a button per choice, tick
    /// boxes and Submit, or words; a question that allows another answer
    /// adds the field. The Mac's `answerControls` matches.
    fn owner_inbox_answer(&self, bar: &gtk::Box, page: &OwnerInboxPage, item: &OwnerInboxItem, busy: bool) {
        let id = item.request_id.as_str();
        match owner_inbox_answer_style(item) {
            OwnerInboxAnswerStyle::Text => {
                bar.append(&self.owner_inbox_typed(page, id, busy, OWNER_INBOX_TYPE_ANSWER));
                return;
            }
            OwnerInboxAnswerStyle::YesNo { yes, no } => {
                let row = hbox(8, &[]);
                row.set_homogeneous(true);
                for (word, choice, class) in
                    [(OWNER_INBOX_NO, no, "owner-inbox-choice"), (OWNER_INBOX_YES, yes, "primary")]
                {
                    let button = self.owner_inbox_choice_button(id, &choice, word, busy);
                    button.add_css_class(class);
                    button.add_css_class("owner-inbox-decide");
                    row.append(&button);
                }
                bar.append(&row);
            }
            OwnerInboxAnswerStyle::Pick => {
                let column = vbox(6, &[]);
                for choice in &item.choices {
                    let button = self.owner_inbox_choice_button(id, choice, &choice.label, busy);
                    button.add_css_class("owner-inbox-choice");
                    column.append(&button);
                }
                bar.append(&column);
            }
            OwnerInboxAnswerStyle::Tick => {
                let picked = self.with_state(|state| state.owner_inbox.picked().to_vec());
                let column = vbox(6, &[]);
                for choice in &item.choices {
                    let tick = gtk::CheckButton::with_label(&choice.label);
                    tick.set_active(picked.contains(&choice.id));
                    tick.set_sensitive(!busy);
                    widgets::action_cursor(&tick);
                    let choice_id = choice.id.clone();
                    let toggle = self.on(move |app| app.toggle_owner_inbox_choice(&choice_id));
                    tick.connect_toggled(move |_| toggle());
                    column.append(&tick);
                    if let Some(description) = &choice.description {
                        let under = text(description, &["caption", "secondary"]).wrapped();
                        under.set_xalign(0.0);
                        super::super::zoom::margins(&under, 0, 0, 0, 28);
                        column.append(&under);
                    }
                }
                let submit = gtk::Button::with_label(OWNER_INBOX_SUBMIT);
                submit.add_css_class("primary");
                submit.add_css_class("owner-inbox-decide");
                widgets::action_cursor(&submit);
                submit.set_sensitive(!busy && !picked.is_empty());
                let ticked = id.to_string();
                let send = self.on(move |app| app.submit_owner_inbox_choices(&ticked));
                submit.connect_clicked(move |_| send());
                column.append(&submit);
                bar.append(&column);
            }
        }
        if item.allow_other {
            bar.append(&self.owner_inbox_typed(page, id, busy, OWNER_INBOX_OTHER_PLACEHOLDER));
        }
    }

    /// A choice as a button that answers with it in one tap.
    fn owner_inbox_choice_button(&self, id: &str, choice: &OwnerInboxChoice, title: &str, busy: bool) -> gtk::Button {
        let button = gtk::Button::new();
        button.set_child(Some(&choice_label(choice, title)));
        button.set_sensitive(!busy);
        widgets::action_cursor(&button);
        widgets::name(&button, title);
        button.set_widget_name(title);
        if title != choice.label {
            button.set_tooltip_text(Some(&choice.label));
        }
        let id = id.to_string();
        let choice_id = choice.id.clone();
        let answer = self.on(move |app| app.answer_owner_inbox_choice(&id, &choice_id));
        button.connect_clicked(move |_| answer());
        button
    }

    /// The answer field and Send.
    fn owner_inbox_typed(&self, page: &OwnerInboxPage, id: &str, busy: bool, placeholder: &str) -> gtk::Box {
            let row = hbox(8, &[]);
            let typed = gtk::TextView::with_buffer(&page.answer);
            typed.set_wrap_mode(gtk::WrapMode::WordChar);
            typed.set_hexpand(true);
            typed.add_css_class("compose");
            typed.add_css_class("owner-inbox-answer");
            super::super::zoom::size(&typed, -1, 36);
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
            send.set_sensitive(!busy);
            let id = id.to_string();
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
            row
    }

    /// The Undo bar (Part B §1.7): the outcome, the title and Undo.
    fn owner_inbox_undo_bar(&self, held: &OwnerInboxHeld) -> gtk::Box {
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

/// A choice's title, with its description under it.
fn choice_label(choice: &OwnerInboxChoice, title: &str) -> gtk::Box {
    let column = vbox(2, &[]);
    let heading = text(title, &[]).wrapped();
    heading.set_xalign(0.0);
    column.append(&heading);
    if let Some(description) = &choice.description {
        let under = text(description, &["caption", "secondary"]).wrapped();
        under.set_xalign(0.0);
        column.append(&under);
    }
    column
}

/// The answer field the detail holds, if it holds one.
fn answer_view(detail: &gtk::Box) -> Option<gtk::TextView> {
    let mut found = None;
    widgets::walk(detail.upcast_ref(), &mut |item| {
        if found.is_none() {
            found = item.downcast_ref::<gtk::TextView>().cloned();
        }
    });
    found
}

/// One quiet line, centred in its column (Part B §1.9).
fn quiet(line: &str) -> gtk::Label {
    let label = text(line, &["secondary"]).wrapped();
    label.set_xalign(0.5);
    label.set_justify(gtk::Justification::Center);
    label.set_halign(gtk::Align::Center);
    label.set_valign(gtk::Align::Center);
    label.set_vexpand(true);
    label.set_hexpand(true);
    widgets::pad(&label, 0, Some(20), None);
    label
}

/// "now", "4m"; an urgent approval counts its minutes down in amber.
fn when(item: &OwnerInboxItem, now: DateTime<Utc>) -> gtk::Widget {
    if !owner_inbox_urgent(item) {
        return text(&owner_inbox_ago(item, now), &["owner-inbox-faint"]).upcast();
    }
    let words = (item.kind == OwnerInboxKind::Approval)
        .then(|| owner_inbox_minutes_until(item, now))
        .flatten()
        .map(owner_inbox_minutes_left)
        .unwrap_or_else(|| owner_inbox_ago(item, now));
    let mark = hbox(4, &["owner-inbox-urgent"]);
    mark.append(&widgets::icon("dialog-warning-symbolic", 12));
    mark.append(&text(&words, &[]));
    widgets::name(&mark, &format!("{OWNER_INBOX_URGENT}, {words}"));
    mark.upcast()
}

fn kind_tag(item: &OwnerInboxItem) -> gtk::Label {
    let (label, class) = match item.kind {
        OwnerInboxKind::Approval => (OWNER_INBOX_APPROVAL, "approval"),
        OwnerInboxKind::Question => (OWNER_INBOX_QUESTION, "question"),
    };
    let tag = text(label, &["owner-inbox-tag", class]);
    tag.set_halign(gtk::Align::Start);
    tag
}

fn outcome_tag(outcome: OwnerInboxOutcomeWord, at: Option<&str>) -> gtk::Label {
    let class = if outcome == OwnerInboxOutcomeWord::Denied { "denied" } else { "approved" };
    let words = match at {
        Some(at) => format!("{} {at}", outcome.label()),
        None => outcome.label().to_string(),
    };
    let tag = text(&words, &["owner-inbox-tag", class]);
    tag.set_halign(gtk::Align::Start);
    tag
}

fn dot(kind: OwnerInboxFilter) -> gtk::Box {
    let dot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    dot.add_css_class("dot");
    dot.add_css_class(match kind {
        OwnerInboxFilter::All => "dot-faint",
        OwnerInboxFilter::Questions => "dot-purple",
        OwnerInboxFilter::Approvals => "dot-blue",
    });
    dot.set_valign(gtk::Align::Center);
    dot
}

fn menu_row(title: &str, count: usize, on: bool, marker: Option<gtk::Box>, choose: impl Fn() + 'static) -> gtk::Button {
    let row = widgets::button("", &["session-filter-option"], choose);
    widgets::name(&row, title);
    let line = hbox(8, &[]);
    super::super::zoom::size(&line, -1, 28);
    let check = widgets::icon("object-select-symbolic", 12);
    check.set_opacity(if on { 1.0 } else { 0.0 });
    line.append(&check);
    if let Some(marker) = marker {
        line.append(&marker);
    }
    let name = text(title, &[]);
    name.set_hexpand(true);
    line.append(&name);
    line.append(&text(&count.to_string(), &["owner-inbox-faint", "numeric"]));
    row.set_child(Some(&line));
    if on {
        row.add_css_class("selected");
    }
    row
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
