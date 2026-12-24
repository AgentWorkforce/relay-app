//! Draws the Inbox (desktop design Part B §1): search and the filter over
//! the list, the selected request beside it with its decision bar, and the
//! Undo bar while a decision waits. J/K or the arrows move, A approves, D
//! denies, Return starts an answer and Ctrl+Z takes a decision back. The
//! Mac's `OwnerInboxView.swift` and `OwnerInboxDetail.swift`.

use super::super::app::App;
use super::super::widgets::{self, clear, hbox, text, vbox, LabelStyle};
use super::OwnerInboxPage;
use crate::models::{
    owner_inbox_ago, OWNER_INBOX_LIST_EXPIRED, owner_inbox_clock, owner_inbox_expired,
    owner_inbox_minutes_left, owner_inbox_minutes_until, owner_inbox_no_matches,
    owner_inbox_requester, owner_inbox_takes_words, owner_inbox_title, owner_inbox_urgent, OwnerInboxData,
    OwnerInboxFilter, OwnerInboxHeld, OwnerInboxOutcomeWord, OwnerInboxTab,
    OWNER_INBOX_APPROVAL, OWNER_INBOX_FILTER, OWNER_INBOX_NOTHING_DECIDED,
    OWNER_INBOX_NOTHING_WAITING, OWNER_INBOX_QUESTION, OWNER_INBOX_SEARCH, OWNER_INBOX_TRUNCATED,
    OWNER_INBOX_UNDO, OWNER_INBOX_UNDO_WINDOW, OWNER_INBOX_URGENT,
};
use agent_relay_desktop_core::contract::owner_inbox::{
    OwnerInboxDecision, OwnerInboxItem, OwnerInboxKind,
};
use chrono::{DateTime, Utc};
use gtk::prelude::*;
use gtk4 as gtk;
use std::cell::{Cell, RefCell};

mod card;
mod choices;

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
        if buffer.char_count() > 0 {
            app.update_state(|state| {
                let data = &mut state.owner_inbox;
                if data.open().is_none() {
                    data.set_open(data.selected());
                }
            });
        }
        app.update_owner_inbox_controls();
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
        controls: RefCell::default(),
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
                if !selected.is_some_and(|item| owner_inbox_takes_words(&item)) {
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
            "{:?}|{expired:?}|{}|{}|{}",
            data.drawn_from(),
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
        page.controls.take();
        self.owner_inbox_detail(page, &data, selected.as_deref(), now);
        self.update_owner_inbox_controls();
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
        let who = text(&owner_inbox_requester(item), &["caption", "secondary"]).ellipsized();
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
    let approval = item.kind == OwnerInboxKind::Approval;
    let words = if approval && owner_inbox_expired(item, now) {
        OWNER_INBOX_LIST_EXPIRED.to_string()
    } else {
        approval
            .then(|| owner_inbox_minutes_until(item, now))
            .flatten()
            .map(owner_inbox_minutes_left)
            .unwrap_or_else(|| owner_inbox_ago(item, now))
    };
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
