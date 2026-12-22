//! The Sessions table and default task threads. Local query pagination
//! remains bounded; explicit presentation pages show 10, 25, 50 or 100 rows.
mod pager;
mod table;
use super::app::App;
use super::widgets::{self, clear, hbox, text, vbox, LabelStyle};
use crate::models::{topic_age, LocalSessionRow, TopicsSource};
use gtk::prelude::*;
use gtk4 as gtk;
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;
const DRAWN_STEP: usize = 300;
type LayoutPending = Rc<RefCell<Option<(gtk::gdk::FrameClock, gtk::glib::SignalHandlerId)>>>;
fn stop_waiting(pending: &LayoutPending) {
    if let Some((clock, handler)) = pending.borrow_mut().take() {
        clock.disconnect(handler);
    }
}
pub struct AgentChatsPanel {
    pub root: gtk::Box,
    pager: pager::Pager,
    list: gtk::Box,
    toolbar: gtk::Box,
    pub search_controls: gtk::Box,
    /// Between Filter and Display: opens the Orchestrator question in
    /// `toolbar`.
    ask_toggle: gtk::ToggleButton,
    /// The Filter button's count of entries on.
    pub filter_count: gtk::Label,
    table_header: gtk::Box,
    /// The bulk bar's slot, floating over the table (spec Part A §3.8).
    bulk: gtk::Box,
    bulk_drawn: RefCell<String>,
    flexible_cells: RefCell<Vec<gtk::Widget>>,
    pub scroller: gtk::ScrolledWindow,
    drawn_limit: Cell<usize>,
    available: Cell<usize>,
    layout_pending: LayoutPending,
    drawn: RefCell<String>,
    keys: RefCell<Vec<String>>,
    collapsed: RefCell<HashSet<String>>,
}
impl Drop for AgentChatsPanel {
    fn drop(&mut self) {
        stop_waiting(&self.layout_pending);
    }
}
impl AgentChatsPanel {
    pub fn build() -> Self {
        let root = hbox(0, &[]);
        let side = vbox(0, &["sessions-table"]);
        side.set_hexpand(true);
        side.set_vexpand(true);
        let search_controls = hbox(8, &["session-table-search"]);
        side.append(&search_controls);
        let toolbar = hbox(10, &[]);
        widgets::pad(&toolbar, 12, Some(24), None);
        side.append(&toolbar);
        let table_header = hbox(12, &["session-table-header"]);
        side.append(&table_header);
        let list = vbox(0, &[]);
        let scroller = widgets::scrolled(&list);
        side.append(&scroller);
        let pager = pager::Pager::new();
        side.append(&pager.root);
        let narrow = gtk::ScrolledWindow::new();
        narrow.set_policy(gtk::PolicyType::Automatic, gtk::PolicyType::Automatic);
        narrow.set_vexpand(true);
        narrow.set_hexpand(true);
        narrow.set_child(Some(&side));
        let overlay = gtk::Overlay::new();
        overlay.set_hexpand(true);
        overlay.set_vexpand(true);
        overlay.set_child(Some(&narrow));
        let bulk = hbox(0, &[]);
        bulk.set_halign(gtk::Align::Center);
        bulk.set_valign(gtk::Align::End);
        bulk.set_margin_bottom(64);
        bulk.set_visible(false);
        overlay.add_overlay(&bulk);
        root.append(&overlay);
        Self {
            root,
            pager,
            list,
            toolbar,
            search_controls,
            ask_toggle: gtk::ToggleButton::new(),
            filter_count: text("", &["badge"]),
            table_header,
            bulk,
            bulk_drawn: RefCell::default(),
            flexible_cells: RefCell::default(),
            scroller,
            drawn_limit: Cell::new(DRAWN_STEP),
            available: Cell::new(0),
            layout_pending: Rc::default(),
            drawn: RefCell::default(),
            keys: RefCell::default(),
            collapsed: RefCell::default(),
        }
    }
    pub fn row_keys(&self) -> Vec<String> {
        self.keys.borrow().clone()
    }
    pub fn shows_chats(&self) -> bool {
        true
    }
    pub fn reads_older_history(&self) -> bool {
        true
    }
    pub fn draw_more(&self) -> bool {
        let more = self.available.get() > self.drawn_limit.get();
        if more {
            self.drawn_limit.set(self.drawn_limit.get() + DRAWN_STEP);
        }
        more
    }
    pub fn laid_out(&self) -> bool {
        self.layout_pending.borrow().is_none()
    }
    pub fn draw_from_the_start(&self) {
        self.drawn_limit.set(DRAWN_STEP);
        self.pager.reset();
    }
}
impl App {
    pub(super) fn connect_agent_chats(&self, panel: &AgentChatsPanel) {
        table::connect(self, panel);
        self.watch_work_groups(&panel.root);
    }
    pub(in crate::ui) fn agent_chats_topics(&self) -> bool {
        self.shell()
            .map(|shell| shell.pages.sessions.grouping.get() == 5)
            .unwrap_or(true)
    }
    pub(in crate::ui) fn render_agent_chats(&self) {
        if let Some(shell) = self.shell() {
            table::render(self, &shell.agent_chats);
        }
    }
    fn await_agent_chats_layout(&self, panel: &AgentChatsPanel) {
        if panel.layout_pending.borrow().is_some() {
            return;
        }
        let Some(clock) = panel.scroller.frame_clock() else {
            return;
        };
        let weak = self.downgrade();
        let pending = panel.layout_pending.clone();
        let handler = clock.connect_after_paint(move |_| {
            stop_waiting(&pending);
            if let Some(app) = weak.upgrade() {
                app.load_more_sessions_if_needed();
            }
        });
        panel.layout_pending.replace(Some((clock, handler)));
    }
}
