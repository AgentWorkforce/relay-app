//! Presentation pages are independent of the core's bounded query pages.
use super::*;

pub(super) struct Pager {
    pub root: gtk::Box,
    size: Cell<usize>,
    page: Cell<usize>,
    total: Cell<usize>,
    identity: RefCell<String>,
}

impl Pager {
    pub fn new() -> Self {
        Self {
            root: hbox(8, &["session-table-pager"]),
            size: Cell::new(10),
            page: Cell::new(0),
            total: Cell::new(0),
            identity: RefCell::default(),
        }
    }
    pub fn total(&self) -> usize {
        self.total.get()
    }
    pub fn reset(&self) {
        self.page.set(0);
    }
    fn index(&self) -> usize {
        self.page
            .get()
            .min(self.total.get().saturating_sub(1) / self.size.get())
    }
    pub fn range(&self, app: &App, total: usize) -> std::ops::Range<usize> {
        let identity = format!(
            "{}|{:?}",
            app.projects_identity(),
            app.session_view_configuration()
        );
        if *self.identity.borrow() != identity {
            *self.identity.borrow_mut() = identity;
            self.page.set(0);
        }
        let size = app
            .prefs()
            .get("sessions.rowsPerPage")
            .and_then(|v| v.as_u64())
            .unwrap_or(10) as usize;
        self.size.set(if [10, 25, 50, 100].contains(&size) {
            size
        } else {
            10
        });
        self.total.set(total);
        let first = self.index() * self.size.get();
        first..(first + self.size.get()).min(total)
    }
    pub fn render(&self, app: &App) {
        clear(&self.root);
        self.root.append(&text("Rows per page", &["secondary"]));
        let size = gtk::DropDown::from_strings(&["10", "25", "50", "100"]);
        widgets::name(&size, "Rows per page");
        size.set_selected(
            [10, 25, 50, 100]
                .iter()
                .position(|v| *v == self.size.get())
                .unwrap_or(0) as u32,
        );
        let weak = app.downgrade();
        size.connect_selected_notify(move |choice| {
            if let Some(app) = weak.upgrade() {
                let size = [10, 25, 50, 100][choice.selected().min(3) as usize];
                let _ = app
                    .inner
                    .prefs
                    .borrow_mut()
                    .set("sessions.rowsPerPage", serde_json::json!(size));
                if let Some(shell) = app.shell() {
                    shell.agent_chats.pager.reset();
                }
                app.render_agent_chats();
            }
        });
        self.root.append(&size);
        let spacer = hbox(0, &[]);
        spacer.set_hexpand(true);
        self.root.append(&spacer);
        let first = if self.total.get() == 0 {
            0
        } else {
            self.index() * self.size.get() + 1
        };
        let last = ((self.index() + 1) * self.size.get()).min(self.total.get());
        let more = app.can_read_older_session_page();
        self.root.append(&text(
            &format!(
                "{first}–{last} of {}{}",
                self.total.get(),
                if more { "+" } else { "" }
            ),
            &[],
        ));
        let back = widgets::icon_button(
            "go-previous-symbolic",
            "Previous page",
            &["flat"],
            app.on(|app| {
                if let Some(shell) = app.shell() {
                    let pager = &shell.agent_chats.pager;
                    pager.page.set(pager.index().saturating_sub(1));
                }
                app.render_agent_chats();
            }),
        );
        back.set_sensitive(self.index() > 0);
        self.root.append(&back);
        let next = widgets::icon_button(
            "go-next-symbolic",
            "Next page",
            &["flat"],
            app.on(|app| {
                if let Some(shell) = app.shell() {
                    let pager = &shell.agent_chats.pager;
                    pager.page.set(pager.index() + 1);
                    if pager.page.get() * pager.size.get() >= pager.total.get() {
                        app.read_older_session_page();
                    }
                }
                app.render_agent_chats();
            }),
        );
        next.set_sensitive((self.index() + 1) * self.size.get() < self.total.get() || more);
        self.root.append(&next);
    }
}
