//! Workspace navigation; history never crosses an account or workspace.
use super::*;
use std::cell::Cell;
#[derive(Clone, PartialEq)]
struct Destination {
    page: Page,
    chat: Option<String>,
    machine: Option<String>,
}
pub(super) struct Navigation {
    pub root: gtk::Box,
    back: gtk::Button,
    forward: gtk::Button,
    history: RefCell<Vec<Destination>>,
    index: Cell<usize>,
    identity: RefCell<String>,
}
impl Navigation {
    pub fn build(app: &App) -> Self {
        let root = hbox(8, &[]);
        super::super::zoom::size(&root, 196, -1);
        let toggle = widgets::icon_button("sidebar-show-symbolic", "Hide sidebar", &["flat"], {
            let app = app.clone();
            move || {
                if let Some(shell) = app.shell() {
                    shell.sidebar.set_visible(!shell.sidebar.is_visible());
                }
                app.render_header_tones();
            }
        });
        root.append(&toggle);
        let back = widgets::icon_button("go-previous-symbolic", "Back", &["flat"], {
            let app = app.clone();
            move || app.navigate_workspace(-1)
        });
        root.append(&back);
        let forward = widgets::icon_button("go-next-symbolic", "Forward", &["flat"], {
            let app = app.clone();
            move || app.navigate_workspace(1)
        });
        root.append(&forward);
        let spacer = hbox(0, &[]);
        spacer.set_hexpand(true);
        root.append(&spacer);
        let search = widgets::icon_button("edit-find-symbolic", "Search", &["flat"], {
            let app = app.clone();
            move || app.open_command_menu()
        });
        search.set_tooltip_text(Some("Search Ctrl+K"));
        search.set_widget_name("command-menu-open");
        root.append(&search);
        Self {
            root,
            back,
            forward,
            history: RefCell::default(),
            index: Cell::new(0),
            identity: RefCell::default(),
        }
    }
    pub fn record(&self, app: &App) {
        let identity = app.projects_identity();
        if *self.identity.borrow() != identity {
            *self.identity.borrow_mut() = identity;
            self.history.borrow_mut().clear();
            self.index.set(0);
        }
        let destination = Destination {
            page: app.page(),
            chat: app
                .with_chat(|page| page.selected.borrow().clone())
                .flatten(),
            machine: app.with_state(|state| state.workspace.machine.clone()),
        };
        let mut history = self.history.borrow_mut();
        if history.get(self.index.get()) != Some(&destination) {
            history.truncate(self.index.get() + 1);
            history.push(destination);
            self.index.set(history.len() - 1);
        }
        self.back.set_sensitive(self.index.get() > 0);
        self.forward
            .set_sensitive(self.index.get() + 1 < history.len());
    }
}
impl App {
    pub(in crate::ui) fn navigate_workspace(&self, direction: i32) {
        let Some(shell) = self.shell() else {
            return;
        };
        let index = shell.navigation.index.get() as i32 + direction;
        if index < 0 {
            return;
        }
        let Some(destination) = shell
            .navigation
            .history
            .borrow()
            .get(index as usize)
            .cloned()
        else {
            return;
        };
        shell.navigation.index.set(index as usize);
        self.update_state(|state| state.workspace.machine = destination.machine);
        if destination.page == Page::Chat {
            self.show_chat_page(destination.chat.as_deref());
        } else {
            self.go(destination.page);
        }
    }
}
