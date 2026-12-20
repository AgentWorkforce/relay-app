//! The person's sessions from their other computers, and continuing one here.
use super::{
    app::App,
    widgets::{self, button, hbox, text, vbox},
};
use crate::models::{
    elsewhere_detail, elsewhere_name, elsewhere_outcome, elsewhere_plan, ELSEWHERE_ACTION,
    ELSEWHERE_EMPTY, ELSEWHERE_EXPLANATION, ELSEWHERE_FILES_NOTE, ELSEWHERE_FOLDER_PROMPT,
    ELSEWHERE_TITLE, PENDING_RESUME_MESSAGE,
};
use agent_relay_desktop_core::contract::method;
use agent_relay_desktop_core::contract::session_continue::{
    SessionContinueParams, SessionContinued,
};
use agent_relay_desktop_core::contract::session_elsewhere::{
    SessionElsewhere, SessionsElsewhereParams,
};
use agent_relay_node::relay::contract::Method;
use gtk4::{self as gtk, gio, glib, prelude::*};
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

/// The header's button; hidden while the core does not offer the list.
pub(super) fn open_button(app: &App) -> gtk::Button {
    let open = widgets::icon_button(
        "computer-symbolic",
        ELSEWHERE_TITLE,
        &["flat", "header-icon"],
        app.on(|app| app.show_elsewhere_sessions()),
    );
    open.set_widget_name("elsewhere-sessions");
    update_button(app, &open);
    open
}

pub(super) fn update_button(app: &App, open: &gtk::Button) {
    open.set_visible(app.bridge().offers(method::SessionsElsewhere::NAME));
}

/// One open window. Its widgets hold it only weakly or through the window,
/// so closing the window ends it.
struct Elsewhere {
    window: gtk::Window,
    rows: gtk::Box,
    status: gtk::Label,
    more: gtk::Button,
    cursor: RefCell<Option<String>>,
    seen: RefCell<HashSet<String>>,
    loading: Cell<bool>,
    /// A session is being copied: the other rows wait.
    working: Rc<Cell<bool>>,
}

impl App {
    fn show_elsewhere_sessions(&self) {
        let window = gtk::Window::builder()
            .transient_for(self.window())
            .modal(true)
            .destroy_with_parent(true)
            .title(ELSEWHERE_TITLE)
            .default_width(560)
            .default_height(520)
            .build();
        let content = vbox(12, &[]);
        widgets::pad(&content, 20, Some(20), None);
        for (words, classes) in [
            (ELSEWHERE_EXPLANATION, &[][..]),
            (ELSEWHERE_FILES_NOTE, &["caption"][..]),
        ] {
            content.append(&wrapped(words, classes));
        }
        let rows = vbox(0, &[]);
        let scroller = gtk::ScrolledWindow::new();
        scroller.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        scroller.set_vexpand(true);
        scroller.set_child(Some(&rows));
        content.append(&scroller);
        let status = wrapped("", &["caption"]);
        content.append(&status);
        let more = gtk::Button::new();
        widgets::action_cursor(&more);
        more.set_halign(gtk::Align::Start);
        let closing = window.downgrade();
        let done = button("Done", &["cloud-control"], move || {
            if let Some(window) = closing.upgrade() {
                window.close();
            }
        });
        let actions = hbox(8, &[]);
        actions.append(&more);
        actions.append(&widgets::spacer());
        actions.append(&done);
        content.append(&actions);
        window.set_child(Some(&content));

        window.set_widget_name("elsewhere-sessions-window");
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(|controller, key, _, _| {
            if key != gtk::gdk::Key::Escape {
                return glib::Propagation::Proceed;
            }
            if let Some(window) = controller.widget().and_downcast::<gtk::Window>() {
                window.close();
            }
            glib::Propagation::Stop
        });
        window.add_controller(keys);

        let list = Rc::new(Elsewhere {
            window: window.clone(),
            rows,
            status,
            more: more.clone(),
            cursor: RefCell::default(),
            seen: RefCell::default(),
            loading: Cell::new(false),
            working: Rc::default(),
        });
        let weak = self.downgrade();
        let again = Rc::downgrade(&list);
        more.connect_clicked(move |_| {
            if let (Some(app), Some(list)) = (weak.upgrade(), again.upgrade()) {
                app.load_elsewhere(&list);
            }
        });
        self.load_elsewhere(&list);
        // The window keeps its list until it closes.
        let held = RefCell::new(Some(list));
        window.connect_close_request(move |_| {
            held.borrow_mut().take();
            glib::Propagation::Proceed
        });
        window.present();
    }

    fn load_elsewhere(&self, list: &Rc<Elsewhere>) {
        if list.loading.replace(true) {
            return;
        }
        list.more.set_visible(false);
        list.status.set_text("Loading…");
        let params = SessionsElsewhereParams {
            cursor: list.cursor.borrow().clone(),
        };
        let weak = Rc::downgrade(list);
        self.call::<method::SessionsElsewhere>(params, move |app, result| {
            let Some(list) = weak.upgrade() else { return };
            list.loading.set(false);
            match result {
                Ok(page) => {
                    for session in page.sessions {
                        if list.seen.borrow_mut().insert(session.session_id.clone()) {
                            list.rows.append(&app.elsewhere_session_row(&list, session));
                        }
                    }
                    let older = page.next_cursor.is_some();
                    *list.cursor.borrow_mut() = page.next_cursor;
                    list.more.set_label("Show older sessions");
                    list.more.set_visible(older);
                    let nothing = !older && list.seen.borrow().is_empty();
                    list.status
                        .set_text(if nothing { ELSEWHERE_EMPTY } else { "" });
                }
                Err(error) => {
                    list.status.set_text(&error.to_string());
                    list.more.set_label("Try again");
                    list.more.set_visible(true);
                }
            }
        });
    }

    fn elsewhere_session_row(&self, list: &Rc<Elsewhere>, session: SessionElsewhere) -> gtk::Box {
        let row = hbox(12, &[]);
        widgets::pad(&row, 8, Some(0), None);
        row.append(&widgets::agent_badge(&session.source, 24));
        let words = vbox(2, &[]);
        words.set_hexpand(true);
        let name = elsewhere_name(&session).to_string();
        let title = text(&name, &[]);
        title.set_ellipsize(gtk::pango::EllipsizeMode::End);
        words.append(&title);
        let now_ms = chrono::Utc::now().timestamp_millis();
        let detail = text(&elsewhere_detail(&session, now_ms), &["caption"]);
        detail.set_ellipsize(gtk::pango::EllipsizeMode::End);
        words.append(&detail);
        let note = wrapped("", &["caption"]);
        note.set_selectable(true);
        note.set_widget_name("elsewhere-note");
        note.set_visible(false);
        words.append(&note);
        row.append(&words);
        let weak = self.downgrade();
        let list = Rc::downgrade(list);
        let action = gtk::Button::with_label(ELSEWHERE_ACTION);
        widgets::action_cursor(&action);
        action.set_valign(gtk::Align::Center);
        action.set_widget_name("elsewhere-continue");
        widgets::name(&action, &format!("{ELSEWHERE_ACTION} {name}"));
        action.connect_clicked(move |action| {
            if let (Some(app), Some(list)) = (weak.upgrade(), list.upgrade()) {
                app.choose_elsewhere_folder(&list, &session, action, &note);
            }
        });
        row.append(&action);
        row
    }

    fn choose_elsewhere_folder(
        &self,
        list: &Rc<Elsewhere>,
        session: &SessionElsewhere,
        action: &gtk::Button,
        note: &gtk::Label,
    ) {
        if list.working.get() {
            return;
        }
        let chooser = gtk::FileChooserNative::new(
            Some(ELSEWHERE_FOLDER_PROMPT),
            Some(&list.window),
            gtk::FileChooserAction::SelectFolder,
            Some("Continue"),
            Some("Cancel"),
        );
        let _ = chooser.set_current_folder(Some(&gio::File::for_path(glib::home_dir())));
        // The chooser must outlive this call; its answer releases it.
        let held = Rc::new(RefCell::new(Some(chooser.clone())));
        let weak = self.downgrade();
        let list = Rc::downgrade(list);
        let (session, action, note) = (session.clone(), action.clone(), note.clone());
        chooser.connect_response(move |chooser, response| {
            let folder = (response == gtk::ResponseType::Accept)
                .then(|| chooser.file().and_then(|file| file.path()))
                .flatten();
            if let (Some(folder), Some(app), Some(list)) = (folder, weak.upgrade(), list.upgrade())
            {
                let params = SessionContinueParams {
                    session_id: session.session_id.clone(),
                    source: session.source.clone(),
                    directory: folder.to_string_lossy().into_owned(),
                };
                app.continue_session_here(params, &list.working, &action, &note);
            }
            held.borrow_mut().take();
        });
        chooser.show();
    }

    /// Copies the session into the chosen folder and opens the copy. `note`
    /// says how it went; `working` holds the other rows until it is copied.
    pub fn continue_session_here(
        &self,
        params: SessionContinueParams,
        working: &Rc<Cell<bool>>,
        action: &gtk::Button,
        note: &gtk::Label,
    ) {
        if working.replace(true) {
            return;
        }
        action.set_sensitive(false);
        note.set_text("Copying…");
        note.set_visible(true);
        let source = params.source.clone();
        let (working, action, note) = (working.clone(), action.clone(), note.clone());
        self.call::<method::SessionsContinueHere>(params, move |app, result| {
            working.set(false);
            match result {
                Ok(copy) => {
                    action.set_visible(false);
                    app.open_elsewhere_copy(&source, copy, note);
                }
                Err(error) => {
                    action.set_sensitive(true);
                    note.set_text(&error.to_string());
                }
            }
        });
    }

    fn open_elsewhere_copy(&self, source: &str, copy: SessionContinued, note: gtk::Label) {
        let plan = elsewhere_plan(&copy);
        let Some(shell) = self.shell() else { return };
        // The same record the transcript's Resume keeps, so a second launch
        // of this copy waits for the first.
        let reserved = shell
            .pages
            .sessions
            .transcript
            .join
            .pending_resumes
            .borrow_mut()
            .begin(&format!("{source}:{}", copy.session_id), &plan);
        if !matches!(reserved, Ok(true)) {
            let failure = reserved
                .err()
                .unwrap_or_else(|| PENDING_RESUME_MESSAGE.into());
            note.set_text(&elsewhere_outcome(&copy, Some(&failure)));
            return;
        }
        let opened = self.inner.desktop.open_session(plan);
        glib::spawn_future_local(async move {
            let failure = opened.await.err();
            note.set_text(&elsewhere_outcome(&copy, failure.as_deref()));
        });
    }
}

fn wrapped(words: &str, classes: &[&str]) -> gtk::Label {
    let label = text(words, classes);
    label.set_wrap(true);
    label.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    label
}
