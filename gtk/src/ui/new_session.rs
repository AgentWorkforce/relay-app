//! The title bar's "+ New session" and its dialog (desktop design Part A
//! §2 and §6.2), as on the Mac: the agent opens in a new terminal window in
//! the project's folder, with the prompt as its first message.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::prelude::*;
use gtk4 as gtk;
use gtk4::glib;

use super::state::Page;
use super::widgets::{self, hbox, text, vbox, LabelStyle};
use super::app::App;
use crate::models::{
    new_session_started, NewSessionStart, NewSessionTool, NEW_SESSION_BUTTON,
    NEW_SESSION_CHOOSE_FOLDER, NEW_SESSION_CLOSE, NEW_SESSION_HINT, NEW_SESSION_NO_PROJECT,
    NEW_SESSION_PLACEHOLDER, NEW_SESSION_START, NEW_SESSION_THIS_MACHINE, NEW_SESSION_TITLE,
};

/// The header's button and the notice it leaves after a start.
pub struct NewSessionHeader {
    pub button: gtk::Button,
    pub notice: gtk::Label,
    pub window: RefCell<Option<gtk::Window>>,
}

impl NewSessionHeader {
    pub fn build(app: &App) -> NewSessionHeader {
        let button = widgets::labeled_button(NEW_SESSION_BUTTON, "list-add-symbolic", &["flat", "new-session-button"], {
            let open = app.on(App::open_new_session);
            move || open()
        });
        button.set_widget_name("new-session");
        button.set_valign(gtk::Align::Center);
        button.set_tooltip_text(Some(NEW_SESSION_BUTTON));
        let notice = text("", &["caption", "new-session-notice"]);
        notice.set_valign(gtk::Align::Center);
        notice.set_visible(false);
        NewSessionHeader {
            button,
            notice,
            window: RefCell::default(),
        }
    }
}

/// The machine the agent starts on.
fn machine() -> String {
    let name = glib::host_name().to_string();
    if name.is_empty() {
        NEW_SESSION_THIS_MACHINE.into()
    } else {
        name
    }
}

/// A compact menu button: its label and a popover of choices.
fn compact_menu(label: &str) -> (gtk::MenuButton, gtk::Label, gtk::Box) {
    let button = gtk::MenuButton::new();
    button.add_css_class("new-session-select");
    let shown = text(label, &[]).ellipsized();
    shown.set_max_width_chars(18);
    let content = hbox(4, &[]);
    content.append(&shown);
    content.append(&widgets::icon("pan-down-symbolic", 10));
    button.set_child(Some(&content));
    let choices = vbox(0, &[]);
    let popover = gtk::Popover::new();
    popover.set_child(Some(&choices));
    button.set_popover(Some(&popover));
    (button, shown, choices)
}

fn choice(menu: &gtk::MenuButton, label: &str, on: impl Fn() + 'static) -> gtk::Button {
    let menu = menu.downgrade();
    let button = widgets::button(label, &["flat", "new-session-choice"], move || {
        on();
        if let Some(menu) = menu.upgrade() {
            menu.popdown();
        }
    });
    button.set_halign(gtk::Align::Fill);
    if let Some(label) = button.child().and_downcast::<gtk::Label>() {
        label.set_xalign(0.0);
    }
    button
}

impl App {
    /// Shows "+ New session" in the title bar on every page but the
    /// Orchestrator, where you ask in the chat instead.
    pub fn render_new_session_button(&self) {
        let Some(shell) = self.shell() else {
            return;
        };
        shell
            .new_session
            .button
            .set_visible(self.page() != Page::Home);
    }

    pub fn open_new_session(&self) {
        let Some(shell) = self.shell() else {
            return;
        };
        if let Some(window) = shell.new_session.window.borrow().as_ref() {
            window.present();
            return;
        }
        let window = gtk::Window::builder()
            .title(NEW_SESSION_TITLE)
            .modal(true)
            .transient_for(self.window())
            .destroy_with_parent(true)
            .default_width(520)
            .resizable(false)
            .build();
        window.add_css_class("new-session-dialog");
        let root = vbox(0, &[]);
        window.set_child(Some(&root));

        let head = hbox(8, &["new-session-head"]);
        let title = text(NEW_SESSION_TITLE, &["new-session-title"]);
        title.set_hexpand(true);
        title.set_xalign(0.0);
        head.append(&title);
        let closing = window.downgrade();
        head.append(&widgets::icon_button("window-close-symbolic", NEW_SESSION_CLOSE, &["flat"], move || {
            if let Some(window) = closing.upgrade() {
                window.close();
            }
        }));
        root.append(&head);
        root.append(&gtk::Separator::new(gtk::Orientation::Horizontal));

        let prompt = gtk::TextView::new();
        prompt.set_widget_name("new-session-prompt");
        prompt.add_css_class("new-session-prompt");
        prompt.set_wrap_mode(gtk::WrapMode::WordChar);
        prompt.set_size_request(-1, 140);
        widgets::name(&prompt, NEW_SESSION_PLACEHOLDER);
        let placeholder = text(NEW_SESSION_PLACEHOLDER, &["new-session-placeholder"]);
        placeholder.set_halign(gtk::Align::Start);
        placeholder.set_valign(gtk::Align::Start);
        placeholder.set_can_target(false);
        let field = gtk::Overlay::new();
        field.set_child(Some(&prompt));
        field.add_overlay(&placeholder);
        root.append(&field);
        let error = text("", &["new-session-error", "danger"]).wrapped();
        error.set_xalign(0.0);
        error.set_visible(false);
        root.append(&error);

        let tool = Rc::new(Cell::new(NewSessionTool::Claude));
        let folders: Vec<(String, Option<i64>)> = self.with_state(|state| {
            state
                .sessions
                .iter()
                .filter_map(|session| Some((session.cwd.clone()?, session.last_activity_ms)))
                .collect()
        });
        let projects = NewSessionStart::projects(&folders, 12);
        let directory = Rc::new(RefCell::new(projects.first().cloned()));

        let foot = hbox(10, &["new-session-foot"]);
        let machine = machine();
        let (machine_menu, _, machine_choices) = compact_menu(&machine);
        machine_menu.set_tooltip_text(Some("Agents start in a new terminal window on this computer"));
        machine_choices.append(&text(&machine, &["new-session-choice-label"]));
        foot.append(&machine_menu);

        let start = gtk::Button::new();
        start.set_widget_name("new-session-start");
        start.add_css_class("new-session-send");
        start.set_child(Some(&widgets::icon("go-up-symbolic", 16)));
        start.set_tooltip_text(Some(NEW_SESSION_START));
        widgets::name(&start, NEW_SESSION_START);
        let refresh: Rc<dyn Fn()> = {
            let (prompt, start, placeholder, tool, directory) =
                (prompt.clone(), start.clone(), placeholder.clone(), tool.clone(), directory.clone());
            Rc::new(move || {
                let buffer = prompt.buffer();
                let body = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false);
                placeholder.set_visible(body.is_empty());
                let ready = directory
                    .borrow()
                    .as_deref()
                    .and_then(|folder| NewSessionStart::new(tool.get(), folder, &body))
                    .is_some();
                start.set_sensitive(ready);
            })
        };

        let (tool_menu, tool_label, tool_choices) = compact_menu(tool.get().label());
        tool_menu.set_widget_name("new-session-tool");
        for option in NewSessionTool::ALL {
            let (tool, tool_label, refresh) = (tool.clone(), tool_label.clone(), refresh.clone());
            tool_choices.append(&choice(&tool_menu, option.label(), move || {
                tool.set(option);
                tool_label.set_text(option.label());
                refresh();
            }));
        }
        foot.append(&tool_menu);

        let project_label_text = directory
            .borrow()
            .as_deref()
            .map(NewSessionStart::project_name)
            .unwrap_or_else(|| NEW_SESSION_NO_PROJECT.into());
        let (project_menu, project_label, project_choices) = compact_menu(&project_label_text);
        project_menu.set_widget_name("new-session-project");
        project_menu.set_tooltip_text(directory.borrow().as_deref());
        let set_project: Rc<dyn Fn(String)> = {
            let (directory, project_label, project_menu, refresh) =
                (directory.clone(), project_label.clone(), project_menu.clone(), refresh.clone());
            Rc::new(move |folder: String| {
                project_label.set_text(&NewSessionStart::project_name(&folder));
                project_menu.set_tooltip_text(Some(&folder));
                *directory.borrow_mut() = Some(folder);
                refresh();
            })
        };
        for folder in &projects {
            let (set_project, folder) = (set_project.clone(), folder.clone());
            let row = choice(&project_menu, &NewSessionStart::project_name(&folder), {
                let folder = folder.clone();
                move || set_project(folder.clone())
            });
            row.set_tooltip_text(Some(&folder));
            project_choices.append(&row);
        }
        if !projects.is_empty() {
            project_choices.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        }
        let weak = self.downgrade();
        let chooser_project = set_project.clone();
        project_choices.append(&choice(&project_menu, NEW_SESSION_CHOOSE_FOLDER, move || {
            if let Some(app) = weak.upgrade() {
                app.choose_new_session_folder(chooser_project.clone());
            }
        }));
        foot.append(&project_menu);

        let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        spacer.set_hexpand(true);
        foot.append(&spacer);
        foot.append(&text(NEW_SESSION_HINT, &["caption", "dim-label"]));
        foot.append(&start);
        root.append(&foot);

        let changed = refresh.clone();
        prompt.buffer().connect_changed(move |_| changed());
        refresh();

        let weak = self.downgrade();
        let (starting_prompt, starting_window, starting_error) =
            (prompt.clone(), window.downgrade(), error.clone());
        start.connect_clicked(move |_| {
            let buffer = starting_prompt.buffer();
            let body = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false);
            let folder = directory.borrow().clone();
            let start = folder.and_then(|folder| NewSessionStart::new(tool.get(), &folder, &body));
            if let (Some(app), Some(start)) = (weak.upgrade(), start) {
                app.start_new_session(&start, &machine, &starting_window, &starting_error);
            }
        });
        window.add_controller(start_keys(&start, &window));

        let weak = self.downgrade();
        window.connect_close_request(move |_| {
            if let Some(shell) = weak.upgrade().and_then(|app| app.shell()) {
                shell.new_session.window.borrow_mut().take();
            }
            glib::Propagation::Proceed
        });
        *shell.new_session.window.borrow_mut() = Some(window.clone());
        window.present();
        prompt.grab_focus();
    }

    /// Opens the agent in a terminal and closes the dialog, or says why not.
    fn start_new_session(
        &self,
        start: &NewSessionStart,
        machine: &str,
        window: &glib::WeakRef<gtk::Window>,
        error: &gtk::Label,
    ) {
        match self.inner.desktop.open_terminal(&start.shell_line()) {
            Ok(()) => {
                self.show_toast(&new_session_started(start.tool, machine));
                if let Some(window) = window.upgrade() {
                    window.close();
                }
            }
            Err(message) => {
                error.set_text(&message);
                error.set_visible(true);
            }
        }
    }

    fn choose_new_session_folder(&self, set_project: Rc<dyn Fn(String)>) {
        let chooser = gtk::FileChooserNative::new(
            Some(NEW_SESSION_CHOOSE_FOLDER.trim_end_matches('…')),
            self.shell()
                .and_then(|shell| shell.new_session.window.borrow().clone())
                .as_ref()
                .or(Some(self.window())),
            gtk::FileChooserAction::SelectFolder,
            Some("Choose"),
            Some("Cancel"),
        );
        // The chooser must outlive this call; its answer releases it.
        let held = Rc::new(RefCell::new(Some(chooser.clone())));
        chooser.connect_response(move |chooser, response| {
            let path = (response == gtk::ResponseType::Accept)
                .then(|| chooser.file().and_then(|file| file.path()))
                .flatten();
            if let Some(path) = path {
                set_project(path.to_string_lossy().into_owned());
            }
            held.borrow_mut().take();
        });
        chooser.show();
    }

    /// A short confirmation, such as "Started <Tool> on <Machine>" or
    /// "Sent to @agent", beside the New session button for a few seconds.
    pub(super) fn show_toast(&self, message: &str) {
        let Some(shell) = self.shell() else {
            return;
        };
        let notice = shell.new_session.notice.clone();
        notice.set_text(message);
        notice.set_visible(true);
        let shown = message.to_string();
        glib::timeout_add_local_once(std::time::Duration::from_secs(3), move || {
            if notice.text() == shown {
                notice.set_visible(false);
            }
        });
    }
}

/// Ctrl+Enter starts; Escape closes.
fn start_keys(start: &gtk::Button, window: &gtk::Window) -> gtk::EventControllerKey {
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let (start, window) = (start.clone(), window.downgrade());
    keys.connect_key_pressed(move |_, key, _, modifiers| {
        let sends = matches!(key, gtk::gdk::Key::Return | gtk::gdk::Key::KP_Enter)
            && modifiers.contains(gtk::gdk::ModifierType::CONTROL_MASK);
        if key == gtk::gdk::Key::Escape {
            if let Some(window) = window.upgrade() {
                window.close();
            }
        } else if sends && start.is_sensitive() {
            start.emit_clicked();
        } else if !sends {
            return glib::Propagation::Proceed;
        }
        glib::Propagation::Stop
    });
    keys
}
