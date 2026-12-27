//! Sessions and Messages against the fake core.

use super::*;
use agent_relay_app::models::SharingModeText;
use agent_relay_node::relay::people::MessageState;

/// The widgets under `root` named `name`.
pub(super) fn named<W: IsA<gtk::Widget>>(root: &impl IsA<gtk::Widget>, name: &str) -> Vec<W> {
    let mut found = Vec::new();
    walk(root.upcast_ref(), &mut |widget| {
        if widget.widget_name() == name {
            if let Some(widget) = widget.downcast_ref::<W>() {
                found.push(widget.clone());
            }
        }
    });
    found
}

/// The widgets of type `W` under `root`.
fn widgets<W: IsA<gtk::Widget>>(root: &impl IsA<gtk::Widget>) -> Vec<W> {
    let mut found = Vec::new();
    walk(root.upcast_ref(), &mut |widget| {
        if let Some(widget) = widget.downcast_ref::<W>() {
            found.push(widget.clone());
        }
    });
    found
}

/// Holds a method's answers until `release` is notified; `held` is
/// notified as each call arrives.
fn held_answer(held: Arc<Notify>, release: Arc<Notify>, value: Value) -> Answer {
    Answer::with(move |_| {
        let (held, release, value) = (held.clone(), release.clone(), value.clone());
        async move {
            held.notify_one();
            release.notified().await;
            Ok(value)
        }
    })
}

impl Case {
    /// Opens a conversation and waits for its recipient.
    fn open_conversation(&self, endpoint: &str) -> Rc<agent_relay_app::ui::messages::Chat> {
        self.app.open_chat(endpoint);
        self.pump(|case| {
            case.app
                .chat(endpoint)
                .is_some_and(|chat| chat.state.borrow().recipient.is_some())
        });
        self.app.chat(endpoint).unwrap()
    }

    /// `roster.get` calls for `endpoint`.
    fn lookups(&self, endpoint: &str) -> usize {
        let (key, value) = match endpoint.strip_prefix('@') {
            Some(name) => ("to", name),
            None if endpoint.contains('@') => ("address", endpoint),
            None => ("to", endpoint),
        };
        self.called("roster.get")
            .iter()
            .filter(|params| params[key] == json!(value))
            .count()
    }

    /// Runs the main loop for `seconds`.
    fn wait(&self, seconds: u64) {
        let end = Instant::now() + Duration::from_secs(seconds);
        while Instant::now() < end {
            self.settle();
        }
    }
}

fn delivery(chat: &agent_relay_app::ui::messages::Chat) -> String {
    chat.delivery.text().to_string()
}

// My sessions.

fn cursor_messaging_and_history_share_the_upload_control(runtime: &tokio::runtime::Runtime) {
    let case = Case::new(runtime);
    case.sign_in();
    case.app.show_window();
    let id = "e142445f-f5d7-4b0a-a4d7-02ab80d4833f";
    let key = format!("cursor:{id}");
    let history = upload_row("cursor", id, "test, 1,2", "/w/cursor", false, "not_shared");
    // The core lists the Cursor session, so Chat keeps it after a refresh.
    let mut listed = local();
    listed["sessions"]
        .as_array_mut()
        .unwrap()
        .push(local_session(
            "cursor-cli",
            id,
            "test, 1,2",
            true,
            Value::Null,
        ));
    case.answer("sessions.list", listed);
    case.app.update_state(|state| {
        state
            .sessions
            .push(serde_json::from_value(history.clone()).unwrap());
        state.local_sessions.push(
            serde_json::from_value(local_session(
                "cursor-cli",
                id,
                "test, 1,2",
                true,
                Value::Null,
            ))
            .unwrap(),
        );
    });
    case.app.render_page();
    let shell = case.app.shell().unwrap();
    let page = &shell.pages.sessions;
    assert_eq!(case.chats().iter().filter(|k| k.ends_with(id)).count(), 1);
    case.open_chat(&key);
    case.pump(|case| !case.called("sessions.transcript").is_empty());
    case.settle();
    assert!(!labels(&page.transcript.sidebar).contains(&"Indexing".into()));
    assert!(page.transcript.save.is_visible());
    assert!(page.transcript.save.is_sensitive());
    assert!(!page.transcript.save.is_active());
    assert!(case.called("uploader.sessions.include").is_empty());
    let mut selected = history;
    selected["included"] = json!(true);
    selected["status"] = json!("shared");
    let mut listed = sessions();
    listed["sessions"].as_array_mut().unwrap().push(selected);
    case.answer("uploader.sessions.list", listed);
    page.transcript
        .save
        .emit_by_name::<bool>("state-set", &[&true]);
    case.pump(|case| !case.called("uploader.sessions.include").is_empty());
    assert_eq!(
        case.called("uploader.sessions.include")[0],
        json!({"session_keys": [key]})
    );
    case.pump(|case| {
        case.app.with_state(|state| {
            state
                .sessions
                .iter()
                .any(|session| session.session_id == id && session.included)
                && state.busy_uploads.is_empty()
        })
    });
    assert!(page.transcript.save.is_active());
}

/// New message (spec Part B §4): pick an agent on the relay, then write;
/// Send closes the dialog and says who it went to.
fn new_message_picks_then_sends(runtime: &tokio::runtime::Runtime) {
    let case = Case::new(runtime);
    case.sign_in();
    case.app.refresh_roster();
    case.pump(|case| case.app.with_state(|state| !state.roster.is_empty()));
    case.app.show_message_composer("");
    case.settle();
    let shell = case.app.shell().unwrap();
    let window = shell.message_dialog.borrow().clone().expect("the dialog is open");
    let shown = labels(&window);
    assert!(shown.contains(&"On the relay".to_string()), "{shown:?}");
    assert!(shown.contains(&"@builder".to_string()), "{shown:?}");
    let search = named::<gtk::Entry>(&window, "message-pick-search").remove(0);
    search.set_text("zzz");
    case.settle();
    assert!(labels(&window).contains(&"No agent on the relay matches “zzz”.".to_string()));
    search.set_text("@remote");
    case.settle();
    assert!(labels(&window).contains(&"1 on the relay".to_string()));
    search.emit_activate();
    case.settle();
    assert!(!WidgetExt::is_visible(&search), "the pick replaces the search");
    assert!(labels(&window).contains(&"What should @remote do or know?".to_string()));
    let send = named::<gtk::Button>(&window, "message-pick-send").remove(0);
    assert!(!send.is_sensitive());
    named::<gtk::TextView>(&window, "message-pick-message")[0]
        .buffer()
        .set_text("Run the tests");
    assert!(send.is_sensitive());
    send.emit_clicked();
    case.pump(|case| !case.called("messages.send").is_empty());
    let sent = case.called("messages.send")[0].clone();
    assert_eq!(sent["address"], "remote@laptop");
    assert_eq!(sent["text"], "Run the tests");
    case.pump(|case| case.app.shell().unwrap().message_dialog.borrow().is_none());
    assert_eq!(shell.new_session.notice.text(), "Sent to @remote");
}

/// The Ctrl+K command menu (spec Part A §2.7): Go to, the sessions that
/// match, and asking the Orchestrator when nothing does.
fn command_menu_jumps_and_asks(runtime: &tokio::runtime::Runtime) {
    let case = Case::with(runtime, super::skip_panel::local);
    super::skip_panel::open(&case);
    case.app.go(Page::Sessions);
    case.settle();
    let shell = case.app.shell().unwrap();
    named::<gtk::Button>(&shell.root, "command-menu-open")[0].emit_clicked();
    case.settle();
    let menu = shell.command_menu.borrow().clone().expect("the menu is open");
    let shown = labels(&menu);
    for expected in ["Go to", "Orchestrator", "Inbox", "Sessions"] {
        assert!(shown.contains(&expected.to_string()), "{expected} in {shown:?}");
    }
    let entry = named::<gtk::Entry>(&menu, "command-menu-entry").remove(0);
    entry.set_text("inbox");
    case.settle();
    assert!(!labels(&menu).contains(&"Orchestrator".to_string()));
    entry.emit_activate();
    case.settle();
    assert_eq!(case.app.page(), Page::OwnerInbox);
    assert!(shell.command_menu.borrow().is_none(), "choosing closes the menu");

    case.app.open_command_menu();
    let menu = shell.command_menu.borrow().clone().unwrap();
    let entry = named::<gtk::Entry>(&menu, "command-menu-entry").remove(0);
    entry.set_text("why is CI red");
    case.settle();
    let ask = "Ask the Orchestrator about “why is CI red”";
    assert!(labels(&menu).contains(&ask.to_string()));
    entry.emit_activate();
    case.settle();
    assert_eq!(case.app.page(), Page::Home);
    case.pump(|case| case.app.shell().unwrap().skip.entry.text().is_empty());

    // In Settings it finds settings (spec Part A §5.2).
    case.app.go(Page::Settings(Pane::General));
    case.settle();
    case.app.open_command_menu();
    let menu = shell.command_menu.borrow().clone().unwrap();
    let entry = named::<gtk::Entry>(&menu, "command-menu-entry").remove(0);
    assert_eq!(entry.placeholder_text().unwrap(), "Find a setting…");
    entry.set_text("beta");
    case.settle();
    let shown = labels(&menu);
    assert!(shown.contains(&"Include beta releases".to_string()), "{shown:?}");
    // Updates is in General now.
    assert!(shown.contains(&"General".to_string()));
    entry.emit_activate();
    case.settle();
    assert_eq!(case.app.page(), Page::Settings(Pane::General));
}

/// No "+ New session" in the title bar on any page (Khaliq excluded the
/// prototype's top-right button); the dialog still starts the agent on the
/// prompt in a terminal, in the most recent session's folder.
fn new_session_starts_an_agent_in_a_terminal(runtime: &tokio::runtime::Runtime) {
    use agent_relay_app::models::NEW_SESSION_START;
    let case = Case::with(runtime, super::skip_panel::local);
    super::skip_panel::open(&case);
    assert_eq!(case.app.page(), Page::Home);
    let shell = case.app.shell().unwrap();
    let button = &shell.new_session.button;
    assert!(!button.is_visible(), "the Orchestrator has no New session button");
    assert_eq!(shell.header_rule.opacity(), 0.0, "the Orchestrator's title bar has no hairline");
    case.app.go(Page::Sessions);
    case.settle();
    assert!(!button.is_visible(), "no New session button in the title bar");
    // Two tones: the sidebar's part follows the sidebar (spec Part A §2.2).
    assert_eq!(shell.header_rule.opacity(), 1.0);
    assert!(!shell.header_side.has_css_class("sidebar-hidden"));
    let toggle = shell
        .header_side
        .first_child()
        .and_then(|navigation| navigation.first_child())
        .and_downcast::<gtk::Button>()
        .expect("the sidebar toggle");
    toggle.emit_clicked();
    assert!(shell.header_side.has_css_class("sidebar-hidden"));
    toggle.emit_clicked();
    assert!(!shell.header_side.has_css_class("sidebar-hidden"));
    case.settle();
    case.app.open_new_session();
    case.settle();
    let window = shell.new_session.window.borrow().clone().expect("the dialog is open");
    let start = named::<gtk::Button>(&window, "new-session-start").remove(0);
    assert_eq!(start.tooltip_text().unwrap(), NEW_SESSION_START);
    assert!(!start.is_sensitive(), "Start waits for a prompt");
    let prompt = named::<gtk::TextView>(&window, "new-session-prompt").remove(0);
    prompt.buffer().set_text("-v Fix the login's test");
    assert!(start.is_sensitive());
    start.emit_clicked();
    case.settle();
    let opened = case.desktop.opened.borrow().last().cloned().unwrap();
    assert!(opened.starts_with("cd -- '/w/"), "{opened}");
    assert!(opened.ends_with("&& claude ' -v Fix the login'\"'\"'s test'"), "{opened}");
    assert!(shell.new_session.window.borrow().is_none(), "Start closes the dialog");
    assert!(shell.new_session.notice.is_visible());
    assert!(shell.new_session.notice.text().starts_with("Started Claude Code on "));
}

/// The bulk bar floats over the table while rows are selected (spec Part A
/// §3.8): its count, Select all, the Upload switch and the close button.
fn sessions_bulk_bar_floats_over_the_table(runtime: &tokio::runtime::Runtime) {
    let case = Case::new(runtime);
    case.sign_in();
    case.app.go(Page::Sessions);
    case.app.set_session_search("");
    case.settle();
    let shell = case.app.shell().unwrap();
    let chats = &shell.agent_chats;
    let total = case.chats().len();
    assert!(total > 2);
    assert!(!labels(&chats.root).contains(&"2 selected".into()));
    case.app.update_state(|state| {
        state.session_selection = ["codex:one", "claude:two"].map(String::from).into();
    });
    case.app.render_page();
    case.settle();
    assert!(labels(&chats.root).contains(&"2 selected".into()));
    let select_all = format!("Select all {total}");
    buttons(&chats.root, &select_all)[0].emit_clicked();
    case.settle();
    assert_eq!(case.app.with_state(|state| state.session_selection.len()), total);
    assert!(labels(&chats.root).contains(&format!("{total} selected")));
    assert!(buttons(&chats.root, &select_all).is_empty(), "Select all hides once everything is selected");
    case.app.update_state(|state| {
        state.session_selection = ["claude:two"].map(String::from).into();
    });
    case.app.render_page();
    case.settle();
    let upload = named::<gtk::Switch>(&chats.root, "sessions-bulk-upload").remove(0);
    assert!(!upload.is_active());
    upload.set_active(true);
    case.pump(|case| !case.called("uploader.sessions.include").is_empty());
    assert_eq!(
        case.called("uploader.sessions.include")[0],
        json!({"session_keys": ["claude:two"]})
    );
    named::<gtk::Button>(&chats.root, "sessions-bulk-close")[0].emit_clicked();
    case.settle();
    assert!(case.app.with_state(|state| state.session_selection.is_empty()));
    assert!(named::<gtk::Switch>(&chats.root, "sessions-bulk-upload").is_empty());
}

fn sessions_show_uploads_and_mutate_through_the_core(runtime: &tokio::runtime::Runtime) {
    let case = Case::new(runtime);
    case.sign_in();
    case.app.go(Page::Sessions);
    let shell = case.app.shell().unwrap();
    let chats = &shell.agent_chats;
    case.app.set_session_search("is:active is:on-relay");
    case.settle();
    let shown = labels(&chats.root);
    assert!(shown.contains(&"Web".into()));
    assert!(
        !shown.contains(&"Old".into()),
        "Offline registrations are not live agents"
    );
    assert!(!shown.contains(&"API work".into()));
    assert!(!shown.contains(&"Fix login".into()));
    case.app.set_session_search("");
    case.settle();
    let keys = case.chats();
    assert_eq!(keys.len(), 5);
    assert!(keys.contains(&"codex:one".into()));
    assert!(keys.contains(&"claude:two".into()));
    assert!(keys.contains(&"codex:thread-1".into()));
    assert_eq!(
        case.called("uploader.sessions.list")[0],
        json!({"limit": 500})
    );
    let shown = labels(&chats.root);
    for label in ["Fix login", "Docs"] {
        assert!(shown.contains(&label.to_string()), "{label} in {shown:?}");
    }
    // A redraw with nothing changed keeps the rows, and so the scroll
    // position.
    let first = || named::<gtk::Button>(&chats.root, "agent-chat codex:one").remove(0);
    // The table redraws each minute for its Updated times: stay clear of a
    // minute's turn, and draw this minute's rows before comparing. The wait
    // itself crosses into a new minute, so the rows drawn before it are old.
    case.settle();
    while chrono::Utc::now().timestamp() % 60 >= 55 {
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    case.app.render_page();
    let before = first();
    case.app.render_page();
    assert_eq!(first(), before);
    // Uploading and deleting cloud copies go through the core.
    let mut all_uploaded = sessions();
    all_uploaded["sessions"][1]["included"] = json!(true);
    case.answer("uploader.sessions.list", all_uploaded);
    case.app
        .request_upload_change(vec!["claude:two".to_string()], true);
    case.pump(|case| !case.called("uploader.sessions.include").is_empty());
    assert_eq!(
        case.called("uploader.sessions.include")[0],
        json!({"session_keys": ["claude:two"]})
    );
    case.pump(|case| {
        case.app
            .with_state(|state| !state.busy && state.requesting.is_empty())
    });
    case.desktop.answer.set(true);
    case.answer(
        "uploader.sessions.delete",
        check::<agent_relay_desktop_core::contract::method::UploaderSessionsDelete>(
            json!({"updated": 1}),
        ),
    );
    let mut all_local = sessions();
    all_local["sessions"][0]["included"] = json!(false);
    case.answer("uploader.sessions.list", all_local);
    case.app.request_upload_change(
        vec!["claude:two".to_string(), "codex:one".to_string()],
        false,
    );
    case.pump(|case| case.called("uploader.sessions.delete").len() == 2);
    let mut deleted: Vec<String> = case
        .called("uploader.sessions.delete")
        .iter()
        .flat_map(|call| {
            serde_json::from_value::<Vec<String>>(call["session_keys"].clone()).unwrap()
        })
        .collect();
    deleted.sort();
    assert_eq!(deleted, vec!["claude:two", "codex:one"]);
    case.pump(|case| case.app.with_state(|state| state.busy_uploads.is_empty()));
    assert!(
        case.app.with_state(|state| state.upload_errors.is_empty()),
        "Cloud deletion must succeed, not merely finish: {:?}",
        case.app.with_state(|state| state.upload_errors.clone())
    );
    // When the organization withdraws deletion, nothing deletes.
    let mut withdrawn = uploader();
    withdrawn["enforced_settings"] = json!({"user_retroactive_delete": "false"});
    case.answer(
        "uploader.status",
        check::<agent_relay_desktop_core::contract::method::UploaderStatus>(withdrawn),
    );
    case.app.refresh_uploader(true);
    case.pump(|case| case.app.with_state(|state| !state.can_delete_from_cloud()));
    let deletes = case.called("uploader.sessions.delete").len();
    case.app
        .request_upload_change(vec!["codex:one".to_string()], false);
    case.settle();
    assert_eq!(case.called("uploader.sessions.delete").len(), deletes);
}

fn search_animation_closes_and_reopens_without_stale_dismissal(runtime: &tokio::runtime::Runtime) {
    let case = Case::new(runtime);
    case.sign_in();
    case.app.show_window();
    let shell = case.app.shell().unwrap();
    let menu: gtk::MenuButton =
        named(&shell.agent_chats.search_controls, "session-filters").remove(0);
    let popover = menu.popover().unwrap();
    case.pump(|_| menu.is_mapped() && menu.width() > 0);
    case.app.focus_search();
    case.settle();
    assert!(popover.is_visible());
    assert!(!popover.has_css_class("search-collapsed"));
    named::<gtk::Button>(&popover, "session-search-close")[0].emit_clicked();
    assert!(popover.has_css_class("search-collapsed"));
    // The same shortcut path reverses a pending close, without needing native focus.
    case.app.focus_search();
    case.settle();
    assert!(
        popover.is_visible(),
        "A stale closing timer must not dismiss reopened search"
    );
    assert!(!popover.has_css_class("search-collapsed"));
    named::<gtk::Button>(&popover, "session-search-close")[0].emit_clicked();
    case.pump(|_| !popover.is_visible());
}

fn session_filter_popover_matches_macos_interactions(runtime: &tokio::runtime::Runtime) {
    let case = Case::new(runtime);
    case.sign_in();
    let shell = case.app.shell().unwrap();
    let page = &shell.pages.sessions;
    let filters: gtk::MenuButton = named(
        &case.app.shell().unwrap().agent_chats.search_controls,
        "session-filters",
    )
    .remove(0);
    let popover = filters.popover().unwrap();
    assert!(popover.is_autohide(), "Outside clicks dismiss search");
    assert!(
        !popover.has_arrow(),
        "Search expands over its bar without a callout arrow"
    );
    case.app.show_window();
    // Keys are delivered directly to the controller. Assert focus within this
    // window, not global desktop activation (which another app can own).
    // https://docs.gtk.org/gtk4/method.Widget.is_focus.html
    case.pump(|_| filters.is_mapped() && filters.width() > 0);
    case.app.focus_search();
    case.pump(|_| popover.is_visible());
    assert!(labels(&popover).contains(&"Agent tool".into()));
    assert!(labels(&popover).contains(&"Status".into()));
    assert!(labels(&popover).contains(&"Projects".into()));
    let before_keys = case.chats();
    case.app.set_session_search("is:active harness:codex");
    assert_eq!(page.search.text(), "is:active harness:codex");
    assert_eq!(
        named::<gtk::Button>(
            &case.app.shell().unwrap().agent_chats.search_controls,
            "session-filter-chip-1"
        )
        .len(),
        1,
        "Chips update synchronously before result work"
    );
    let codex = buttons(&popover, "Codex")[0]
        .child()
        .unwrap()
        .last_child()
        .unwrap();
    assert_eq!(codex.opacity(), 1.0, "Selection checks update immediately");
    assert_eq!(
        case.chats(),
        before_keys,
        "Editing must not synchronously filter the chats"
    );
    case.app.set_session_search("harness:claude");
    case.app.set_session_search("harness:codex");
    assert_eq!(page.search.text(), "harness:codex");
    case.pump(|_| {
        !case.chats().is_empty() && case.chats().iter().all(|key| key.starts_with("codex:"))
    });
    case.app.set_session_search("");
    case.settle();
    let keyboard = (0..popover.observe_controllers().n_items())
        .filter_map(|index| popover.observe_controllers().item(index))
        .filter_map(|controller| controller.downcast::<gtk::EventControllerKey>().ok())
        .find(|controller| controller.name().as_deref() == Some("session-search-navigation"))
        .unwrap();
    keyboard.emit_by_name::<bool>(
        "key-pressed",
        &[
            &gtk::gdk::Key::Down,
            &0u32,
            &gtk::gdk::ModifierType::empty(),
        ],
    );
    let hovered = buttons(&popover, "Claude")[0].clone();
    assert!(hovered.is_focus());
    keyboard.emit_by_name::<bool>(
        "key-pressed",
        &[
            &gtk::gdk::Key::Right,
            &0u32,
            &gtk::gdk::ModifierType::empty(),
        ],
    );
    assert_eq!(page.search.text(), "harness:claude ");
    assert!(
        hovered.is_focus(),
        "Right Arrow retains the same highlighted option"
    );
    keyboard.emit_by_name::<bool>(
        "key-pressed",
        &[
            &gtk::gdk::Key::Right,
            &0u32,
            &gtk::gdk::ModifierType::empty(),
        ],
    );
    assert_eq!(
        page.search.text(),
        "harness:claude ",
        "Repeated Right Arrow does not deselect"
    );

    keyboard.emit_by_name::<bool>(
        "key-pressed",
        &[
            &gtk::gdk::Key::Left,
            &0u32,
            &gtk::gdk::ModifierType::empty(),
        ],
    );
    assert!(page.search.text().is_empty());
    assert!(
        hovered.is_focus(),
        "Left Arrow removes the filter without moving highlight"
    );
    keyboard.emit_by_name::<bool>(
        "key-pressed",
        &[
            &gtk::gdk::Key::Left,
            &0u32,
            &gtk::gdk::ModifierType::empty(),
        ],
    );
    assert!(
        page.search.text().is_empty(),
        "Repeated Left Arrow does not add the option back"
    );
    case.app.set_session_search("harness:codex is:active");
    buttons(&popover, "Inactive")[0].emit_clicked();
    assert_eq!(page.search.text(), "harness:codex is:inactive ");
    let active_check = buttons(&popover, "Active")[0]
        .child()
        .unwrap()
        .last_child()
        .unwrap();
    let inactive_check = buttons(&popover, "Inactive")[0]
        .child()
        .unwrap()
        .last_child()
        .unwrap();
    assert_eq!(active_check.opacity(), 0.0);
    assert_eq!(inactive_check.opacity(), 1.0);
    buttons(&popover, "Active")[0].emit_clicked();
    assert_eq!(page.search.text(), "harness:codex is:active ");
    assert_eq!(active_check.opacity(), 1.0);
    assert_eq!(inactive_check.opacity(), 0.0);
    case.app.set_session_search("");
    case.app.set_session_search("ap");
    keyboard.emit_by_name::<bool>(
        "key-pressed",
        &[
            &gtk::gdk::Key::Down,
            &0u32,
            &gtk::gdk::ModifierType::empty(),
        ],
    );
    assert!(buttons(&popover, "api")[0].is_focus());
    let highlighted_project = buttons(&popover, "api")[0].clone();
    keyboard.emit_by_name::<bool>(
        "key-pressed",
        &[
            &gtk::gdk::Key::Right,
            &0u32,
            &gtk::gdk::ModifierType::empty(),
        ],
    );
    assert_eq!(
        page.search.text(),
        "project:api ",
        "Right Arrow replaces the partial text with the highlighted filter"
    );
    assert!(
        popover.is_visible(),
        "Right Arrow keeps search open for more filters"
    );
    assert!(
        highlighted_project.is_focus(),
        "Completion keeps the same item highlighted"
    );
    for _ in 0..30 {
        for (key, expected) in [
            (gtk::gdk::Key::Left, ""),
            (gtk::gdk::Key::Right, "project:api "),
        ] {
            keyboard.emit_by_name::<bool>(
                "key-pressed",
                &[&key, &0u32, &gtk::gdk::ModifierType::empty()],
            );
            assert_eq!(page.search.text(), expected);
            assert!(
                highlighted_project.is_focus(),
                "Rapid arrows retain the target"
            );
        }
    }
    keyboard.emit_by_name::<bool>(
        "key-pressed",
        &[
            &gtk::gdk::Key::Left,
            &0u32,
            &gtk::gdk::ModifierType::empty(),
        ],
    );
    assert!(page.search.text().is_empty());
    assert!(popover.is_visible());
    case.app.set_session_search("ap");
    keyboard.emit_by_name::<bool>(
        "key-pressed",
        &[
            &gtk::gdk::Key::Down,
            &0u32,
            &gtk::gdk::ModifierType::empty(),
        ],
    );
    keyboard.emit_by_name::<bool>(
        "key-pressed",
        &[
            &gtk::gdk::Key::Return,
            &0u32,
            &gtk::gdk::ModifierType::empty(),
        ],
    );
    assert_eq!(
        page.search.text(),
        "project:api ",
        "Enter commits the highlighted project, not the typed fragment"
    );
    case.pump(|_| !popover.is_visible());
    filters.popup();
    case.app.set_session_search("plain words");
    page.search.grab_focus();
    page.search.emit_activate();
    assert_eq!(
        page.search.text(),
        "plain words",
        "Enter without suggestion navigation preserves free text"
    );
    case.pump(|_| !popover.is_visible());
    filters.popup();
    case.app.set_session_search("");
    case.app.set_session_search("har");
    case.settle();
    buttons(&popover, "Codex")[0].emit_clicked();
    assert_eq!(page.search.text(), "harness:codex ");
    case.app.set_session_search("");
    case.settle();
    buttons(&popover, "Active")[0].emit_clicked();
    case.settle();
    assert!(
        popover.is_visible(),
        "Like macOS, selecting a filter keeps the same popover open"
    );
    let current: gtk::MenuButton = named(
        &case.app.shell().unwrap().agent_chats.search_controls,
        "session-filters",
    )
    .remove(0);
    assert_eq!(
        current, filters,
        "Updating results must preserve the focused control"
    );
    case.app.render_sessions();
    assert!(
        popover.is_visible(),
        "Background refresh must not dismiss the menu"
    );
    buttons(&popover, "Codex")[0].emit_clicked();
    assert_eq!(page.search.text().trim_end(), "is:active harness:codex");
    case.settle();
    assert_eq!(case.chats(), ["codex:thread-1"]);
    let shell = case.app.shell().unwrap();
    case.app
        .update_state(|state| state.session_error = Some("History upgrade needs attention".into()));
    case.app.render_status_notices();
    case.app.go(Page::Settings(Pane::Diagnostics));
    assert_eq!(case.app.page(), Page::Settings(Pane::Diagnostics));
    assert!(labels(&shell.settings.column)
        .iter()
        .any(|text| text.contains("History upgrade needs attention")));
    assert_eq!(buttons(&shell.settings.column, "Copy details").len(), 1);
    case.app.update_state(|state| state.session_error = None);
    case.app.go(Page::Sessions);
    if cfg!(windows) {
        // Hiding the header's surface closes an open popover on Win32 (GTK
        // keeps it open on Linux), so leaving Sessions closed the panel.
        case.pump(|_| !popover.is_visible());
        filters.popup();
        case.settle();
    }

    let clear: gtk::Button = named(
        &case.app.shell().unwrap().agent_chats.search_controls,
        "session-search-clear",
    )
    .remove(0);
    assert!(clear.is_visible());
    assert_eq!(clear.tooltip_text().as_deref(), Some("clear search"));
    clear.emit_clicked();
    assert!(page.search.text().is_empty());
    assert!(!clear.is_visible());
    assert!(
        popover.is_visible(),
        "Clearing must not activate or dismiss the search trigger"
    );
    case.app.set_session_search("is:active harness:codex");
    case.settle();
    buttons(&popover, "Claude")[0].emit_clicked();
    assert_eq!(
        page.search.text(),
        "is:active harness:codex harness:claude "
    );
    assert!(case.chats().contains(&"codex:thread-1".to_string()));
    buttons(&popover, "Codex")[0].emit_clicked();
    assert_eq!(page.search.text(), "is:active harness:claude ");
    buttons(&popover, "Claude")[0].emit_clicked();
    assert_eq!(page.search.text(), "is:active ");
    case.app.set_session_search("is:active harness:codex");
    case.settle();
    buttons(&popover, "Last 7 days")[0].emit_clicked();
    assert!(page.search.text().contains("updated:>="));
    assert!(popover.is_visible());
    buttons(&popover, "Any date")[0].emit_clicked();
    assert_eq!(page.search.text().trim_end(), "is:active harness:codex");
    named::<gtk::Button>(&popover, "session-search-close")[0].emit_clicked();
    assert!(
        popover.has_css_class("search-collapsed"),
        "Closing collapses the panel toward its search bar"
    );
    // Animation callbacks can run later than the fixed settling interval on busy CI runners.
    case.pump(|_| !popover.is_visible());
    case.app
        .set_session_search("fix harness:codex harness:claude -is:inactive project:\"my project\"");
    case.settle();
    let chip: gtk::Button = named(
        &case.app.shell().unwrap().agent_chats.search_controls,
        "session-filter-chip-1",
    )
    .remove(0);
    chip.emit_clicked();
    assert_eq!(
        page.search.text(),
        "fix harness:claude -is:inactive project:\"my project\""
    );
    assert!(
        !popover.is_visible(),
        "Removing a chip must not open the search panel"
    );
    assert!(
        named::<gtk::Button>(
            &case.app.shell().unwrap().agent_chats.search_controls,
            "session-filter-chip-2"
        )
        .len()
            == 1,
        "Exclusions are removable chips too"
    );
    case.settle();
    let bar: gtk::Box = named(
        &case.app.shell().unwrap().agent_chats.search_controls,
        "session-search-bar",
    )
    .remove(0);
    assert!(
        bar.allocated_height() == 32,
        "Search matches the prototype height: content={}, allocated={}",
        bar.height(),
        bar.allocated_height()
    );
    let clicks = (0..bar.observe_controllers().n_items())
        .filter_map(|index| bar.observe_controllers().item(index))
        .find_map(|controller| controller.downcast::<gtk::GestureClick>().ok())
        .unwrap();
    let remove: gtk::Button = named(
        &case.app.shell().unwrap().agent_chats.search_controls,
        "session-filter-chip-1",
    )
    .remove(0);
    let chip_label = remove.parent().unwrap().first_child().unwrap();
    let label_point = chip_label
        .compute_point(&bar, &gtk::graphene::Point::new(2.0, 2.0))
        .unwrap();
    let before = page.search.text().to_string();
    clicks.emit_by_name::<()>(
        "released",
        &[&1i32, &(label_point.x() as f64), &(label_point.y() as f64)],
    );
    assert!(popover.is_visible(), "Clicking a chip label opens search");
    assert_eq!(
        page.search.text(),
        before,
        "Chip labels must not remove filters"
    );
    popover.popdown();
    case.pump(|_| !popover.is_visible());
    let remove_point = remove
        .compute_point(&bar, &gtk::graphene::Point::new(2.0, 2.0))
        .unwrap();
    clicks.emit_by_name::<()>(
        "released",
        &[
            &1i32,
            &(remove_point.x() as f64),
            &(remove_point.y() as f64),
        ],
    );
    assert!(
        !popover.is_visible(),
        "The remove target does not open search"
    );
    clicks.emit_by_name::<()>("released", &[&1i32, &3.0f64, &(-3.0f64)]);
    assert!(
        popover.is_visible(),
        "Clicking the bar padding opens search"
    );
    popover.popdown();
    clicks.emit_by_name::<()>("released", &[&1i32, &3.0f64, &(-3.0f64)]);
    case.settle();
    assert!(
        popover.is_visible(),
        "Reopening cancels an in-flight collapse"
    );
    assert!(!popover.has_css_class("search-collapsed"));
    popover.popdown();
    case.app.set_session_search("");
    case.settle();
    case.app.set_session_search("title:NoSuchSession");
    case.settle();
    assert!(case.chats().is_empty());
    case.app.set_session_search("");
    case.settle();
    assert_eq!(case.chats().len(), 5);
}

fn diagnostics_copy_details_keeps_feedback_across_redraw(runtime: &tokio::runtime::Runtime) {
    let case = Case::new(runtime);
    case.sign_in();
    case.app
        .update_state(|state| state.session_error = Some("History upgrade needs attention".into()));
    case.app.go(Page::Settings(Pane::Diagnostics));
    let shell = case.app.shell().unwrap();
    let copy = buttons(&shell.settings.column, "Copy details")
        .into_iter()
        .next()
        .expect("Current problems copy button");
    copy.emit_clicked();
    assert_eq!(copy.label().as_deref(), Some("Copied"));
    let copied = std::rc::Rc::new(std::cell::RefCell::new(None));
    let received = copied.clone();
    copy.clipboard()
        .read_text_async(None::<&gtk::gio::Cancellable>, move |result| {
            *received.borrow_mut() = Some(result.unwrap().unwrap().to_string());
        });
    case.pump(|_| copied.borrow().is_some());
    assert_eq!(
        copied.borrow().as_deref(),
        Some("History upgrade needs attention")
    );
    case.app.render_settings();
    assert_eq!(
        buttons(&shell.settings.column, "Copied").len(),
        1,
        "request-log redraws keep the copy confirmation"
    );
    case.pump(|_| buttons(&shell.settings.column, "Copy details").len() == 1);
}

fn sessions_upload_requests_are_independent_and_latest_click_wins(
    runtime: &tokio::runtime::Runtime,
) {
    let case = Case::new(runtime);
    case.sign_in();
    case.desktop.answer.set(true);
    let shell = case.app.shell().unwrap();
    let _page = &shell.pages.sessions;
    let release = Arc::new(Notify::new());
    case.answer(
        "uploader.sessions.delete",
        held_answer(
            Arc::new(Notify::new()),
            release.clone(),
            json!({"updated": 1}),
        ),
    );

    case.app
        .request_upload_change(vec!["codex:one".into()], false);
    case.pump(|case| case.called("uploader.sessions.delete").len() == 1);
    assert!(!case.app.with_state(|state| state.busy));
    case.app
        .request_upload_change(vec!["claude:two".into()], true);
    case.pump(|case| case.called("uploader.sessions.include").len() == 1);
    case.app
        .request_upload_change(vec!["codex:one".into()], true);
    assert_eq!(case.called("uploader.sessions.include").len(), 1);
    let mut listed = sessions();
    listed["sessions"][1]["included"] = json!(true);
    listed["sessions"][1]["status"] = json!("shared");
    case.answer("uploader.sessions.list", listed);
    release.notify_one();
    case.pump(|case| {
        case.called("uploader.sessions.include").len() == 2
            && case.app.with_state(|state| state.busy_uploads.is_empty())
    });
    assert_eq!(
        case.called("uploader.sessions.include")[1],
        json!({"session_keys": ["codex:one"]})
    );
    assert!(case
        .app
        .with_state(|state| state.requesting.is_empty() && state.stopping.is_empty()));
}

fn sessions_failed_upload_rolls_back_only_its_row(runtime: &tokio::runtime::Runtime) {
    let case = Case::new(runtime);
    case.sign_in();
    case.answer(
        "uploader.sessions.include",
        fail(ErrorKind::CloudFailed, "Upload service unavailable"),
    );
    case.app.change_uploads(vec!["claude:two".into()], true);
    case.pump(|case| {
        case.app
            .with_state(|state| state.upload_errors.contains_key("claude:two"))
    });
    assert!(!case
        .app
        .with_state(|state| state.requesting.contains("claude:two")));
    assert!(case.app.with_state(|state| state
        .sessions
        .iter()
        .any(|row| row.session_id == "one" && row.included)));
    assert_eq!(
        case.app
            .with_state(|state| state.upload_errors.get("claude:two").cloned())
            .as_deref(),
        Some("Upload service unavailable")
    );
}

fn sessions_reenable_after_uncertain_delete_reaches_core(runtime: &tokio::runtime::Runtime) {
    let case = Case::new(runtime);
    case.sign_in();
    case.desktop.answer.set(true);
    let shell = case.app.shell().unwrap();
    let _page = &shell.pages.sessions;
    let release = Arc::new(Notify::new());
    let ready = release.clone();
    case.answer(
        "uploader.sessions.delete",
        Answer::with(move |_| {
            let release = ready.clone();
            async move {
                release.notified().await;
                Err(RpcError::new(ErrorKind::CloudFailed, "Deletion reply lost"))
            }
        }),
    );
    case.app
        .request_upload_change(vec!["codex:one".into()], false);
    case.pump(|case| case.called("uploader.sessions.delete").len() == 1);
    case.app
        .request_upload_change(vec!["codex:one".into()], true);
    release.notify_one();
    case.pump(|case| case.called("uploader.sessions.include").len() == 1);
    case.pump(|case| case.app.with_state(|state| state.busy_uploads.is_empty()));
    assert!(case.app.with_state(|state| state.upload_errors.is_empty()));
}

fn confirmed_cloud_delete_still_runs_after_hide_excludes_upload(runtime: &tokio::runtime::Runtime) {
    let case = Case::new(runtime);
    case.sign_in();
    case.app.set_sessions_hidden(vec!["codex:one".into()], true);
    case.pump(|case| {
        case.app
            .with_state(|state| state.hiding_sessions.is_empty())
    });
    assert_eq!(case.called("uploader.sessions.exclude").len(), 1);
    assert!(!case.app.with_state(|state| state
        .sessions
        .iter()
        .find(|row| agent_relay_app::models::session_key(row) == "codex:one")
        .unwrap()
        .included));
    assert!(
        case.called("uploader.sessions.delete").is_empty(),
        "Hide only excludes uploads"
    );
    case.desktop.answer.set(true);
    case.app
        .request_upload_change(vec!["codex:one".into()], false);
    case.settle();
    assert_eq!(
        case.called("uploader.sessions.delete").len(),
        1,
        "Confirmed deletion must remove the Cloud copy after Hide excluded uploads"
    );
}

fn sessions_cloud_delete_requires_confirmation(runtime: &tokio::runtime::Runtime) {
    let case = Case::new(runtime);
    case.sign_in();
    let shell = case.app.shell().unwrap();
    let _page = &shell.pages.sessions;
    case.desktop.answer.set(false);
    case.app
        .request_upload_change(vec!["codex:one".into()], false);
    case.settle();
    assert!(case.called("uploader.sessions.delete").is_empty());
    assert_eq!(
        case.desktop.asked.borrow().last().unwrap().title,
        "Delete cloud copy?"
    );
    assert!(case.desktop.asked.borrow().last().unwrap().destructive);
    case.app
        .request_upload_change(vec!["codex:one".into(), "claude:two".into()], false);
    case.settle();
    {
        let confirmations = case.desktop.asked.borrow();
        let bulk = confirmations.last().unwrap();
        assert_eq!(bulk.title, "Delete the Cloud copies?");
        assert_eq!(bulk.detail, "Turning uploads off deletes these 2 sessions from Cloud. They stay on this machine and leave the relay.");
        assert!(bulk.destructive);
    }
    assert!(case.called("uploader.sessions.delete").is_empty());
    // Click again with explicit consent, using the actual control.
    case.app
        .request_upload_change(vec!["codex:one".into()], true);
    case.desktop.answer.set(true);
    case.app
        .request_upload_change(vec!["codex:one".into()], false);
    case.pump(|case| !case.called("uploader.sessions.delete").is_empty());
    assert!(case.called("uploader.sessions.exclude").is_empty());
}

fn explicit_pager_loads_legacy_history_only_after_cached_rows(runtime: &tokio::runtime::Runtime) {
    let rows: Vec<Value> = (0..503)
        .map(|i| {
            upload_row(
                "codex",
                &format!("history-{i}"),
                &format!("Session {i}"),
                "/w/api",
                false,
                "not_shared",
            )
        })
        .collect();
    let case = Case::new(runtime);
    case.sign_in();
    case.answer(
        "uploader.sessions.list",
        Answer::with(move |params| {
            let limit = params["limit"].as_u64().unwrap_or(500) as usize;
            let listed =
                json!({"sharing_mode":"selected","sessions": &rows[..limit.min(rows.len())]});
            async move { Ok(listed) }
        }),
    );
    case.app.refresh_uploader(true);
    case.app.window().present();
    case.pump(|case| {
        case.app.with_state(|state| {
            state.sessions.len() == 500 && !state.refreshing_sessions && !state.stale_sessions
        })
    });
    let shell = case.app.shell().unwrap();
    let sizes: Vec<gtk::DropDown> = widgets(&shell.agent_chats.root)
        .into_iter()
        .filter(|choice: &gtk::DropDown| {
            choice
                .model()
                .and_downcast::<gtk::StringList>()
                .is_some_and(|model| model.string(0).as_deref() == Some("10"))
        })
        .collect();
    sizes[0].set_selected(3);
    let next = || {
        widgets::<gtk::Button>(&shell.agent_chats.root)
            .into_iter()
            .find(|button| button.tooltip_text().as_deref() == Some("Next page"))
            .unwrap()
    };
    let adjustment = shell.agent_chats.scroller.vadjustment();
    adjustment.set_value(adjustment.upper() - adjustment.page_size());
    for _ in 0..3 {
        adjustment.emit_by_name::<()>("value-changed", &[]);
    }
    case.settle();
    assert_eq!(case.app.with_state(|state| state.session_query.limit), 500);
    assert!(case.app.with_state(|state| state.preview_count) > 0);
    let cached_pages = case.app.session_rows().len().div_ceil(100);
    for _ in 1..cached_pages {
        next().emit_clicked();
    }
    assert_eq!(
        case.app.with_state(|state| state.session_query.limit),
        500,
        "Presentation navigation uses cached rows first"
    );
    assert!(case
        .called("uploader.sessions.list")
        .iter()
        .all(|params| params["limit"].as_u64().unwrap_or(500) == 500));
    next().emit_clicked();
    case.pump(|case| {
        case.app
            .with_state(|state| state.sessions.len() == 503 && !state.refreshing_sessions)
    });
    assert_eq!(case.app.with_state(|state| state.session_query.limit), 1000);
    assert!(
        !next().is_sensitive(),
        "No older prefix remains after the shorter final legacy response"
    );
    let reads = case.called("uploader.sessions.list").len();
    for _ in 0..3 {
        adjustment.emit_by_name::<()>("value-changed", &[]);
    }
    case.settle();
    assert_eq!(
        case.called("uploader.sessions.list").len(),
        reads,
        "Scroll never queues another legacy request"
    );
    assert_eq!(case.app.with_state(|state| state.session_query.limit), 1000);
}

fn chat_list_follows_the_search(runtime: &tokio::runtime::Runtime) {
    let case = Case::new(runtime);
    case.sign_in();
    case.app.show_window();
    let shell = case.app.shell().unwrap();
    let page = &shell.pages.sessions;
    // Sessions lists the chats the core and Cloud know, in the order read.
    assert_eq!(case.chats().len(), 5);
    assert_eq!(
        case.chats(),
        case.app
            .session_rows()
            .iter()
            .map(|row| row.key())
            .collect::<Vec<_>>()
    );
    let shown = labels(&shell.agent_chats.root);
    assert!(shown.contains(&"API work".into()));
    assert!(shown.contains(&"Rows per page".into()));
    case.app.set_session_search("title: \"API work\"");
    case.settle();
    let filters: gtk::MenuButton = named(
        &case.app.shell().unwrap().agent_chats.search_controls,
        "session-filters",
    )
    .remove(0);
    filters.popup();
    buttons(&filters.popover().unwrap(), "Active")[0].emit_clicked();
    case.settle();
    assert_eq!(case.chats(), ["codex:thread-1"]);
    assert_eq!(
        page.search.text().trim_end(),
        "title:\"API work\" is:active"
    );
    let filters: gtk::MenuButton = named(
        &case.app.shell().unwrap().agent_chats.search_controls,
        "session-filters",
    )
    .remove(0);
    filters.popup();
    buttons(&filters.popover().unwrap(), "Uploaded")[0].emit_clicked();
    case.settle();
    assert!(case.chats().is_empty());
    assert_eq!(
        page.search.text().trim_end(),
        "title:\"API work\" is:active upload:uploaded"
    );
    named::<gtk::Button>(
        &case.app.shell().unwrap().agent_chats.search_controls,
        "session-search-clear",
    )[0]
    .emit_clicked();
    case.settle();
    assert_eq!(case.chats().len(), 5);
    case.app
        .set_session_search("is:active harness:codex title: \"API work\"");
    case.settle();
    assert_eq!(case.chats(), ["codex:thread-1"]);
    case.app
        .set_session_search("is:inactive title: \"API work\"");
    case.settle();
    assert!(
        case.chats().is_empty(),
        "query={:?}, rows={:?}",
        case.app.with_state(|s| s.session_search.clone()),
        case.chats()
    );
    case.app.set_session_search("API work");
    case.settle();
    assert_eq!(case.chats(), ["codex:thread-1"]);
}

fn transcript_sidebar_controls_use_the_selected_session(runtime: &tokio::runtime::Runtime) {
    let case = Case::new(runtime);
    case.answer(
        "sessions.transcript",
        json!({"entries": [], "next_cursor": null}),
    );
    case.sign_in();
    let shell = case.app.shell().unwrap();
    let page = &shell.pages.sessions;
    case.open_chat("claude:c-2");
    // The session's controls are in Chat's details panel, shown at once.
    let chat = &shell.pages.chat.root;
    assert!(page.transcript.sidebar.is_visible());
    assert!(page.transcript.sidebar.is_ancestor(chat));
    case.app.window().set_default_size(980, 650);
    case.app.show_window();
    case.settle();
    page.transcript.agent_name.grab_focus();
    case.settle();
    let name_bounds = page.transcript.agent_name.compute_bounds(chat).unwrap();
    assert!(name_bounds.height() > 0.0);
    assert!(name_bounds.y() + name_bounds.height() < chat.height() as f32,
        "The inline name is visible without scrolling at minimum height");
    assert!(!labels(&page.transcript.sidebar).contains(
        &"The name other agents see on Agent Relay. Your session title stays the same.".into()
    ));
    assert!(labels(&page.transcript.sidebar).contains(&"Sharing".into()));
    assert!(gtk::prelude::WidgetExt::is_visible(
        &page.transcript.agent_name
    ));
    let naming_section = page
        .transcript
        .agent_name
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    assert!(
        page.transcript.receive.is_ancestor(&naming_section),
        "Name and receive controls share Messaging"
    );
    assert_eq!(page.transcript.agent_name.text(), "web");
    let received_name = std::rc::Rc::new(std::cell::RefCell::new(None));
    page.transcript.more.popup();
    case.settle();
    page.transcript.copy_name.emit_clicked();
    let received = received_name.clone();
    page.transcript
        .copy_name
        .clipboard()
        .read_text_async(None::<&gtk::gio::Cancellable>, move |result| {
            *received.borrow_mut() = Some(result.unwrap().unwrap().to_string())
        });
    case.pump(|_| received_name.borrow().is_some());
    assert_eq!(received_name.borrow().as_deref(), Some("web"));
    page.transcript.agent_name.grab_focus();
    case.settle();
    page.transcript.agent_name.set_text("@Webby");
    // Background state rendering must not discard an in-progress edit.
    case.app.render_sessions();
    assert_eq!(page.transcript.agent_name.text(), "@Webby");
    let receive_bounds = page.transcript.receive.compute_bounds(chat).unwrap();
    assert!((receive_bounds.y() + receive_bounds.height() / 2.0 - name_bounds.y() - name_bounds.height() / 2.0).abs() < 4.0,
        "The inline name and Receive messages switch share one property row");
    page.transcript.agent_name.emit_activate();
    case.pump(|case| !case.called("agents.rename").is_empty());
    assert_eq!(
        case.called("agents.rename")[0],
        json!({"name":"web", "new_name":"webby"})
    );
    case.pump(|_| {
        labels(&page.transcript.sidebar)
            .contains(&"Now @webby. Messages already sent to @web still arrive.".into())
    });
    assert!(
        labels(&page.transcript.title_group).contains(&"Web".into()),
        "Renaming the agent preserves the session title"
    );
    assert!(case.called("uploader.sessions.include").is_empty());
    case.open_chat("codex:thread-1");
    assert!(!page.transcript.receive.is_active());
    assert!(!gtk::prelude::WidgetExt::is_visible(
        &page.transcript.agent_name
    ));
    assert!(!page.transcript.copy_name.is_visible());
    page.transcript.receive.set_active(true);
    case.pump(|case| !case.called("agents.register").is_empty());
    assert_eq!(
        case.called("agents.register")[0]["target"],
        json!({"kind":"codex", "id":"thread-1"})
    );
    case.open_chat("claude:two");
    assert!(!page.transcript.save.is_active());
    page.transcript.save.set_active(true);
    case.pump(|case| !case.called("uploader.sessions.include").is_empty());
    assert_eq!(
        case.called("uploader.sessions.include").last().unwrap()["session_keys"],
        json!(["claude:two"])
    );
}

fn receive_messages_pending_and_failure(runtime: &tokio::runtime::Runtime) {
    let case = Case::new(runtime);
    case.sign_in();
    let shell = case.app.shell().unwrap();
    let page = &shell.pages.sessions;
    case.open_chat("codex:thread-1");
    let receive = &page.transcript.receive;
    assert!(receive.is_sensitive());
    assert_eq!(receive.cursor().unwrap().name().as_deref(), Some("pointer"));
    let gate = Arc::new(Notify::new());
    let release = gate.clone();
    case.core.answer(
        "agents.register",
        Answer::with(move |_| {
            let gate = gate.clone();
            async move {
                gate.notified().await;
                Err(RpcError::new(
                    ErrorKind::Internal,
                    "Registration unavailable",
                ))
            }
        }),
    );
    receive.set_active(true);
    assert!(
        receive.is_active(),
        "The switch changes before the core answers"
    );
    assert!(
        receive.state(),
        "The switch's displayed state is optimistic"
    );
    assert_eq!(
        receive.cursor().unwrap().name().as_deref(),
        Some("progress")
    );
    assert!(labels(&page.transcript.sidebar).contains(&"Connecting…".into()));
    case.app.render_sessions();
    assert!(
        receive.is_active(),
        "A refresh preserves the requested state"
    );
    case.pump(|case| !case.called("agents.register").is_empty());
    release.notify_one();
    case.pump(|case| case.app.with_state(|s| s.busy_targets.is_empty()));
    assert!(!receive.is_active());
    assert!(labels(&page.transcript.sidebar).contains(&"Registration unavailable".into()));
    assert_eq!(receive.cursor().unwrap().name().as_deref(), Some("pointer"));
    assert_eq!(
        case.desktop.informed.borrow().last().unwrap(),
        &(
            "Could not change Receive messages".into(),
            "Registration unavailable".into()
        )
    );

    // Retry succeeds even when the follow-up status read fails: keep the
    // acknowledged registration so turning off can still release its name.
    case.answer(
        "agents.register",
        json!({"name":"api-work", "address":"api-work@desk", "already_registered":false}),
    );
    case.core.answer(
        "sessions.list",
        Answer::fail(ErrorKind::Internal, "Cannot refresh sessions"),
    );
    receive.set_active(true);
    case.pump(|case| case.app.with_state(|s| s.busy_targets.is_empty()));
    assert!(receive.is_active());
    assert_eq!(
        case.desktop.informed.borrow().last().unwrap().1,
        "Cannot refresh sessions"
    );
    receive.set_active(false);
    case.pump(|case| !case.called("agents.unregister").is_empty());
    assert_eq!(case.called("agents.unregister")[0]["name"], "api-work");
    case.pump(|case| case.app.with_state(|s| s.busy_targets.is_empty()));
    case.answer("sessions.list", local());
    receive.set_active(true);
    case.pump(|case| case.app.with_state(|s| s.busy_targets.is_empty()));
    assert!(!receive.is_active());
    assert_eq!(
        case.desktop.informed.borrow().last().unwrap().1,
        "Receive messages did not change. Refresh the session and try again."
    );
}

fn receive_messages_retires_reads_before_acknowledgement(runtime: &tokio::runtime::Runtime) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let case = Case::new(runtime);
    case.sign_in();
    case.settle();
    let reads = Arc::new(AtomicUsize::new(0));
    let gate = Arc::new(Notify::new());
    let (calls, release) = (reads.clone(), gate.clone());
    case.core.answer(
        "sessions.list",
        Answer::with(move |_| {
            let first = calls.fetch_add(1, Ordering::SeqCst) == 0;
            let release = release.clone();
            async move {
                if first {
                    release.notified().await;
                    return Ok(local());
                }
                Err(RpcError::new(
                    ErrorKind::Internal,
                    "Cannot refresh sessions",
                ))
            }
        }),
    );
    case.app.refresh_local();
    case.pump(|_| reads.load(Ordering::SeqCst) == 1);
    case.answer(
        "agents.register",
        json!({"name":"acknowledged", "address":"acknowledged@desk", "already_registered":false}),
    );
    let session = case.app.with_state(|state| {
        state
            .local_sessions
            .iter()
            .find(|session| session.target.key() == "codex:thread-1")
            .unwrap()
            .clone()
    });
    case.app.toggle_relay(&session, true);
    case.pump(|case| case.app.with_state(|state| state.busy_targets.is_empty()));
    gate.notify_one();
    case.pump(|case| !case.app.in_flight().contains("local"));
    let current = case.app.with_state(|state| {
        state
            .local_sessions
            .iter()
            .find(|session| session.target.key() == "codex:thread-1")
            .unwrap()
            .clone()
    });
    assert_eq!(
        current
            .registration
            .as_ref()
            .map(|registration| registration.name.as_str()),
        Some("acknowledged")
    );
    case.app.toggle_relay(&current, false);
    case.pump(|case| !case.called("agents.unregister").is_empty());
    assert_eq!(case.called("agents.unregister")[0]["name"], "acknowledged");
    case.pump(|case| case.app.with_state(|state| state.busy_targets.is_empty()));
}

/// The cloud Skip lead is listed first under Agents elsewhere, even though
/// it is someone else's agent, and a reply of its that ends with a task's
/// details draws them as a card.
fn chat_does_not_offer_workspace_skip_as_a_local_assistant(runtime: &tokio::runtime::Runtime) {
    let case = Case::new(runtime);
    let mut agents = roster();
    agents["agents"].as_array_mut().unwrap().push(roster_agent(
        "skip",
        "skip@cloud",
        "cloud",
        "live",
        Value::Null,
        "h-skip",
        false,
    ));
    case.answer("roster.list", agents);
    case.sign_in();
    let shell = case.app.shell().unwrap();
    case.app.show_chat_page(None);
    case.settle();
    assert!(
        !labels(&shell.pages.chat.root).contains(&"skip".into()),
        "the workspace's Skip is not offered as every user's assistant"
    );
    assert!(!case
        .called("messages.history")
        .iter()
        .any(|params| params["endpoint"] == "skip" || params["endpoint"] == "skip@cloud"));
}

/// A screenshot posted over Agent Relay reaches a local agent as a line
/// naming the file the core saved, and so does one another agent sends it.
/// Chat draws each picture under its message, not the line, and the
/// window's pixels show both.
fn chat_draws_an_image_posted_over_relay(runtime: &tokio::runtime::Runtime) {
    let data = tempfile::tempdir().unwrap();
    // Put back the caller's data folder even when an assertion fails.
    const DATA_ENV: &str = if cfg!(target_os = "macos") {
        "HOME"
    } else {
        "XDG_DATA_HOME"
    };
    struct Restore(Option<std::ffi::OsString>);
    impl Drop for Restore {
        fn drop(&mut self) {
            match self.0.take() {
                Some(value) => std::env::set_var(DATA_ENV, value),
                None => std::env::remove_var(DATA_ENV),
            }
        }
    }
    let _restore = Restore(std::env::var_os(DATA_ENV));
    std::env::set_var(DATA_ENV, data.path());
    let saved = agent_relay_node::relay::app_store::default_data_dir(
        &|key| std::env::var(key).ok(),
        data.path(),
    )
    .join("attachments/file_1");
    std::fs::create_dir_all(&saved).unwrap();
    // Solid squares in colours nothing else in the window uses: red for the
    // screenshot the person posted, blue for the one an agent sent.
    let side = 48usize;
    let square = |name: &str, bgra: [u8; 4]| {
        let path = saved.join(name);
        let pixels = gtk::glib::Bytes::from_owned(bgra.repeat(side * side));
        gtk::gdk::MemoryTexture::new(
            side as i32,
            side as i32,
            gtk::gdk::MemoryFormat::B8g8r8a8,
            &pixels,
            side * 4,
        )
        .save_to_png(&path)
        .unwrap();
        path
    };
    let shot = square("shot.png", [0, 0, 255, 255]);
    let sent = square("sent.png", [255, 0, 0, 255]);
    let posted = format!(
        "See this\n\nAttachments:\n- shot.png (image/png, 1 KB) saved to {}",
        shot.display()
    );
    let incoming = format!(
        "[via Agent Relay — from @helm-leader (helm-leader@mini) to @codex · message 250563339907735552 · ref 1a]\n\nHere is mine\n\nAttachments:\n- sent.png (image/png, 1 KB) saved to {}\n[end of Agent Relay message · ref 1a]",
        sent.display()
    );
    let case = Case::new(runtime);
    let page = json!({"entries": [
        {"id": "posted", "role": "user", "kind": "text", "text": posted, "timestamp_ms": 1, "truncated": false},
        {"id": "answer", "role": "assistant", "kind": "text", "text": "Got it", "timestamp_ms": 2, "truncated": false},
        {"id": "read", "role": "assistant", "kind": "tool_use", "text": "Read inbox", "timestamp_ms": 3, "truncated": false},
        {"id": "inbox", "role": "tool_result", "kind": "tool_result", "text": incoming, "timestamp_ms": 3, "truncated": false}
    ], "next_cursor": null});
    case.answer(
        "sessions.transcript",
        Answer::with(move |_| {
            let page = page.clone();
            async move { Ok(page) }
        }),
    );
    case.sign_in();
    let shell = case.app.shell().unwrap();
    case.open_chat("codex:one");
    let messages = &shell.pages.chat.thread.messages;
    case.pump(|_| labels(messages).contains(&"Here is mine".into()));
    assert!(labels(messages).contains(&"See this".into()));
    assert!(
        !labels(messages)
            .iter()
            .any(|label| label.contains("saved to")),
        "the saved-file line is not shown: {:?}",
        labels(messages)
    );
    let pictures: Vec<gtk::Picture> = widgets::<gtk::Picture>(messages)
        .into_iter()
        .filter(|picture| picture.has_css_class("chat-inline-image"))
        .collect();
    let drawn: Vec<_> = pictures
        .iter()
        .filter_map(|picture| picture.file().and_then(|file| file.path()))
        .collect();
    assert_eq!(drawn, vec![shot.clone(), sent.clone()]);

    case.app.window().set_default_size(980, 1400);
    case.app.show_window();
    case.settle();
    let window = case.app.window();
    if let Ok(dir) = std::env::var("CHAT_RENDER_DIR") {
        let snapshot = gtk::Snapshot::new();
        gtk::WidgetPaintable::new(Some(window)).snapshot(
            &snapshot,
            window.width() as f64,
            window.height() as f64,
        );
        std::fs::create_dir_all(&dir).unwrap();
        window
            .renderer()
            .unwrap()
            .render_texture(&snapshot.to_node().unwrap(), None)
            .save_to_png(std::path::Path::new(&dir).join("chat-posted-image.png"))
            .unwrap();
    }
    // Each picture draws its image. It is rendered on its own: the thread
    // opens at the latest reply, so the first picture may be scrolled out
    // of the window's view.
    for (picture, red, which) in [
        (&pictures[0], true, "posted"),
        (&pictures[1], false, "received"),
    ] {
        case.pump(|_| picture.is_mapped() && picture.width() > 0 && picture.height() > 0);
        let (width, height) = (picture.width(), picture.height());
        let snapshot = gtk::Snapshot::new();
        gtk::WidgetPaintable::new(Some(picture)).snapshot(&snapshot, width as f64, height as f64);
        let bounds = gtk::graphene::Rect::new(0.0, 0.0, width as f32, height as f32);
        let texture = window.renderer().unwrap().render_texture(
            &snapshot.to_node().expect("the picture draws"),
            Some(&bounds),
        );
        let (width, height) = (texture.width() as usize, texture.height() as usize);
        let mut drawn = vec![0u8; width * height * 4];
        texture.download(&mut drawn, width * 4);
        let pixels = drawn
            .chunks_exact(4)
            .filter(|p| {
                let (b, g, r) = (p[0], p[1], p[2]);
                g < 40
                    && if red {
                        r > 215 && b < 40
                    } else {
                        b > 215 && r < 40
                    }
            })
            .count();
        assert!(
            pixels >= side * side / 2,
            "the {which} picture draws its image ({pixels} pixels)"
        );
    }
}

fn local_conversations_open_in_chat(runtime: &tokio::runtime::Runtime) {
    use base64::Engine;
    let image = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(image.path(), base64::engine::general_purpose::STANDARD.decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=").unwrap()).unwrap();
    let case = Case::new(runtime);
    let table = format!(
        "|{}|\n|{}|\n{}",
        vec!["h"; 32].join("|"),
        vec!["---"; 32].join("|"),
        vec!["|"; 16].join("\n")
    );
    // More 32×17 tables than Chat's 4000-cell budget holds.
    let many_tables = vec![table.clone(); 8].join("\n\n");
    let first_page = json!({"entries": [
        {"id":"budget", "role":"assistant", "kind":"text", "text":many_tables, "timestamp_ms":0, "truncated":false},
        {"id": "context", "role": "user", "kind": "context", "text": "Injected system context", "timestamp_ms": 0, "truncated": false},
        {"id": "thinking", "role": "assistant", "kind": "thinking", "text": "Internal reasoning", "timestamp_ms": 0, "truncated": false},
        {"id": "a", "role": "user", "kind": "text", "text": "Read this locally", "timestamp_ms": 1, "truncated": false},
        {"id": "a", "role": "user", "kind": "text", "text": "Read this locally", "timestamp_ms": 1, "truncated": false},
        {"id": "b", "role": "assistant", "kind": "text", "text": "## Answer\n**Ready**\n```rust\nlet x = 1;\n```\n\n| Relayfile | Messaging |\n| --- | --- |\n| Shared files | Interruptions |", "timestamp_ms": 2, "truncated": false},
        {"id": "call", "role": "assistant", "kind": "tool_use", "text": "Run tests", "timestamp_ms": 3, "truncated": false},
        {"id": "c", "role": "tool_result", "kind": "tool_result", "text": "All tests passed", "timestamp_ms": 3, "truncated": false},
        {"id": "image", "role": "user", "kind": "text", "text": "", "image_path": image.path(), "timestamp_ms": 3, "truncated": false}
    ], "next_cursor": {"id": 3, "ts_ms": 3}});
    case.answer("sessions.transcript", Answer::with(move |params| {
        let page = if params["cursor"].is_object() {
            json!({"entries": [{"id":"d", "role":"assistant", "kind":"text", "text":"Last message", "timestamp_ms":4, "truncated":false}, {"id":"later-table", "role":"assistant", "kind":"text", "text":table, "timestamp_ms":5, "truncated":false}], "next_cursor":null})
        } else { first_page.clone() };
        async move { Ok(page) }
    }));
    case.sign_in();
    let shell = case.app.shell().unwrap();
    let page = &shell.pages.sessions;
    let before = case.chats();
    case.app.set_session_search("API work");
    case.pump(|case| case.chats() == ["codex:thread-1"]);
    assert!(!labels(&shell.agent_chats.root).contains(&"Active agents".into()));
    case.app.set_session_search("");
    case.pump(|case| case.chats() == before);
    case.open_chat("codex:one");
    // A row opens Chat on its agent: the conversation, and the session's
    // controls in the details panel beside it.
    assert_eq!(case.app.page(), Page::Chat);
    let messages = &shell.pages.chat.thread.messages;
    case.pump(|_| labels(messages).contains(&"Last message".into()));
    assert!(labels(&page.transcript.sidebar).contains(&"Upload".into()));
    assert!(labels(&page.transcript.sidebar).contains(&"Sharing".into()));
    assert!(labels(&page.transcript.title_group).contains(&"Fix login".into()));
    // Sessions › the session's editable title, in the title bar.
    assert!(page
        .transcript
        .title_group
        .is_ancestor(&shell.breadcrumb_session));
    assert!(shell.breadcrumb_session.is_visible());
    assert_eq!(shell.breadcrumb_parent.label().unwrap(), "Sessions");
    assert!(!shell.pages.chat.header_badge.is_visible());
    page.transcript.more.popup();
    case.settle();
    for action in [
        &page.transcript.open,
        &page.transcript.copy_name,
        &page.transcript.refresh,
    ] {
        assert!(action.is_ancestor(&page.transcript.sidebar));
    }
    assert!(!shell.agent_chats.root.is_mapped());
    assert!(page.transcript.open.get_visible());
    case.app.window().set_default_size(980, 650);
    case.app.show_window();
    // A slow renderer may take several turns to lay the details out.
    case.pump(|_| page.transcript.open.width() > 0);
    let action_row = page.transcript.open.parent().unwrap();
    let open_bounds = page.transcript.open.compute_bounds(&action_row).unwrap();
    let more_bounds = page.transcript.more.compute_bounds(&action_row).unwrap();
    assert!(open_bounds.width() > more_bounds.width(), "The provider action expands beside the compact overflow");
    assert!((more_bounds.x() - open_bounds.x() - open_bounds.width() - 8.0).abs() < 3.0,
        "Primary and More actions have the prototype's eight-point gap");
    assert!((more_bounds.width() - 32.0).abs() < 3.0,
        "More actions must be 32px: actual bounds={more_bounds:?}, child={:?}",
        page.transcript.more.first_child().map(|child| (child.css_name(), child.width(), child.height())));
    assert!((open_bounds.height() - 32.0).abs() < 3.0);
    let fold_bounds = page.transcript.hide_details.compute_bounds(&action_row).unwrap();
    assert!((fold_bounds.width() - 28.0).abs() < 3.0);
    assert!((fold_bounds.height() - 28.0).abs() < 3.0);
    let panel = &shell.pages.chat.controls.pane;
    let fold_panel = page.transcript.hide_details.compute_bounds(panel).unwrap();
    assert!((panel.width() as f32 - fold_panel.x() - fold_panel.width() - 16.0).abs() < 3.0);
    assert!((fold_panel.y() - 24.0).abs() < 3.0);
    let menu = page.transcript.more.popover().unwrap();
    assert!(page.transcript.refresh.is_ancestor(&menu));
    assert!(page.transcript.refresh.is_sensitive(), "Refresh remains available in the real overflow");
    assert_eq!(
        page.transcript.open.tooltip_text().as_deref(),
        Some("Open session")
    );
    assert_session_open_action(&page.transcript.open, "codex", "Open session");
    assert!(labels(messages).contains(&"Read this locally".into()));
    let context: gtk::Expander = named(messages, "transcript-system-prompt").remove(0);
    assert!(
        !context.is_expanded(),
        "System context is closed by default"
    );
    assert!(!context.child().unwrap().is_mapped());
    context.set_expanded(true);
    assert!(labels(&context).contains(&"Injected system context".into()));
    context.set_expanded(false);
    assert!(!labels(messages).contains(&"Internal reasoning".into()));
    assert!(labels(messages).contains(&"Ready".into()));
    assert!(labels(messages).contains(&"let x = 1;".into()));
    assert!(labels(messages).contains(&"Shared files".into()));
    assert!(labels(messages).contains(&"Interruptions".into()));
    let grids = widgets::<gtk::Grid>(messages);
    assert_eq!(
        grids.len(),
        8,
        "One ordinary table and seven bounded grids from the multi-table message"
    );
    let cell_count: usize = grids
        .iter()
        .map(|grid| widgets::<gtk::Label>(grid).len())
        .sum();
    assert_eq!(
        cell_count,
        4 + 7 * 544,
        "The rendered conversation must share its budget across tables, entries and pages"
    );
    assert_eq!(
        labels(messages)
            .iter()
            .filter(|label| label.starts_with("|h|h|"))
            .count(),
        2,
        "Over-budget tables from both pages stay readable as text"
    );
    // Chat shows an attached image open, in the conversation.
    let attachment: gtk::Expander = named(messages, "transcript-attached-image").remove(0);
    assert!(attachment.is_expanded());
    let picture = attachment
        .child()
        .unwrap()
        .downcast::<gtk::Picture>()
        .unwrap();
    assert!(picture.paintable().is_some());
    let group = widgets::<gtk::Expander>(messages)
        .into_iter()
        .find(|item| item.label().as_deref() == Some("Activity"))
        .unwrap();
    assert!(!group.is_expanded());
    group.set_expanded(true);
    assert!(labels(&group).contains(&"All tests passed".into()));
    assert_eq!(case.called("sessions.transcript")[0]["session_id"], "one");
    assert!(case.called("uploader.sessions.include").is_empty());
    // The second page is read from where the first ended.
    assert!(case
        .called("sessions.transcript")
        .iter()
        .any(|read| read["session_id"] == "one" && read["cursor"] == json!({"id":3,"ts_ms":3})));
    // The navigation control returns to Sessions.
    shell.sessions_button.emit_clicked();
    assert_eq!(case.app.page(), Page::Sessions);
    case.app.go(Page::Sessions);
    assert_eq!(shell.page_stack.visible_child_name().unwrap(), "sessions");
    assert!(shell.agent_chats.search_controls.get_visible());
    assert_eq!(case.chats(), before);
    assert!(case.desktop.opened.borrow().is_empty());
    case.open_chat("codex:thread-1");
    let thread_one = |case: &Case| {
        case.called("sessions.transcript")
            .iter()
            .any(|read| read["session_id"] == "thread-1")
    };
    case.pump(thread_one);
    assert!(labels(&page.transcript.sidebar).contains(&"Indexing".into()));
    assert!(!labels(&page.transcript.sidebar).contains(&"Upload unavailable".into()));
    assert!(
        !page.transcript.save.is_sensitive(),
        "Upload selection waits for the catalog"
    );
    assert!(!shell.topbar.get_visible());
    case.pump(|_| labels(messages).contains(&"Last message".into()));
    assert_eq!(
        widgets::<gtk::Grid>(messages).len(),
        8,
        "Selecting a new conversation resets the table budget"
    );
    shell.sessions_button.emit_clicked();
    assert!(!shell.topbar.get_visible());
    assert_eq!(case.chats(), before);
    let claude = serde_json::from_value(upload_row(
        "claude",
        "two",
        "Docs",
        "/w/web",
        false,
        "not_shared",
    ))
    .unwrap();
    case.app
        .open_session_conversation(&agent_relay_app::models::LocalSessionRow {
            upload: Some(claude),
            relay: None,
        });
    // A history-only Claude session is Claude Code, not the Claude app.
    assert_session_open_action(&page.transcript.open, "claudecode", "Open session");
    assert!(!page.transcript.copy_name.get_visible());
    page.transcript.open.emit_clicked();
    case.pump(|_| !case.desktop.opened.borrow().is_empty());
    assert!(!case.called("sessions.open_plan").is_empty());
    // The genuine core-plan reply calls render_spawn_join again. That used to
    // replace the composed child with plain text, silently losing its badge.
    assert_session_open_action(&page.transcript.open, "claudecode", "Resume in Terminal");
    // Opening the provider is independent of the conversation's read.
    // Use Refresh only once that genuine read has completed.
    page.transcript.more.popup();
    case.pump(|_| page.transcript.refresh.is_mapped() && page.transcript.refresh.is_sensitive());
    let reads = case.called("sessions.transcript").len();
    page.transcript.refresh.emit_clicked();
    assert!(
        !page.transcript.refresh.is_sensitive(),
        "Refresh starts a genuine transcript read"
    );
    case.pump(|case| case.called("sessions.transcript").len() > reads);
    let refreshed = &case.called("sessions.transcript")[reads];
    assert_eq!(refreshed["source"], "claude");
    assert_eq!(refreshed["session_id"], "two");
    assert!(refreshed.get("cursor").is_none_or(Value::is_null));
    assert_eq!(refreshed["following"], false);
    case.pump(|_| {
        page.transcript.refresh.is_sensitive() && labels(messages).contains(&"Last message".into())
    });
    case.settle();
    assert_session_open_action(&page.transcript.open, "claudecode", "Resume in Terminal");
    let actions = page.transcript.open.parent().unwrap();
    let open = page.transcript.open.compute_bounds(&actions).unwrap();
    let more = page.transcript.more.compute_bounds(&actions).unwrap();
    assert!(open.width() > more.width(), "The provider action remains expanded beside More after a real plan reply");
    assert!((more.x() - open.x() - open.width() - 8.0).abs() < 3.0);
    assert!((open.height() - 32.0).abs() < 3.0);
    assert_eq!(
        *case.desktop.opened.borrow(),
        vec!["cd -- '/w/web' && claude --resume 'two'"]
    );
    assert!(case.called("uploader.sessions.include").is_empty());
    assert!(case.called("agents.register").is_empty());
}

fn conversations_follow_latest_and_leave_scrollback_in_place(runtime: &tokio::runtime::Runtime) {
    let case = Case::new(runtime);
    let entries: Vec<_> = (0..45).map(|index| json!({
        "id":format!("message-{index}"),"role":"assistant","kind":"text",
        "text":format!("Reply {index}: this is part of a longer conversation."),"timestamp_ms":index,"truncated":false
    })).collect();
    case.answer(
        "sessions.transcript",
        json!({"entries":entries,"next_cursor":null}),
    );
    case.sign_in();
    let shell = case.app.shell().unwrap();
    case.open_chat("codex:one");
    case.app.window().set_default_size(980, 650);
    case.app.show_window();
    let thread = &shell.pages.chat.thread;
    case.pump(|_| {
        labels(&thread.messages)
            .contains(&"Reply 44: this is part of a longer conversation.".into())
    });
    let adjustment = thread.scroll.vadjustment();
    // Loading labels does not mean GTK has allocated the next frame. Wait for
    // the fixture's scroll range before exercising following and scrollback.
    case.pump(|_| adjustment.upper() - adjustment.page_size() > 1000.0);
    case.pump(|_| (adjustment.upper() - adjustment.page_size() - adjustment.value()).abs() < 5.0);
    let jump: gtk::Button = named(&thread.view, "chat-jump").remove(0);
    assert!(!jump.get_visible());
    adjustment.set_value(200.0);
    assert!(jump.get_visible());
    // Hiding and showing the details panel leaves scrollback in place.
    let details: gtk::ToggleButton = named(&shell.pages.chat.root, "chat-details").remove(0);
    details.set_active(false);
    details.set_active(true);
    case.settle();
    assert!(
        (adjustment.value() - 200.0).abs() < 5.0,
        "Opening details leaves scrollback in place"
    );
    jump.emit_clicked();
    case.settle();
    assert!(!jump.get_visible());
    assert!((adjustment.upper() - adjustment.page_size() - adjustment.value()).abs() < 5.0);
}

fn a_full_journal_is_compacted_from_its_stage(runtime: &tokio::runtime::Runtime) {
    let mut full = uploader();
    full["journal_full"] = json!(true);
    let case = Case::with(runtime, |core| {
        core.answer(
            "uploader.status",
            check::<agent_relay_desktop_core::contract::method::UploaderStatus>(full),
        );
    });
    case.sign_in();
    case.app.go(Page::Sessions);
    case.app.go(Page::Settings(Pane::Sharing));
    let progress = case.app.shell().unwrap().settings.column.clone();
    walk(progress.upcast_ref(), &mut |widget| {
        if let Some(details) = widget.downcast_ref::<gtk::Expander>() {
            details.set_expanded(true);
        }
    });
    assert!(!buttons(&progress, "Compact now").is_empty());
    buttons(&progress, "Compact now")[0].emit_clicked();
    case.pump(|case| !case.called("uploader.compact").is_empty());
}

fn stopped_uploads_are_retried_from_their_stage(runtime: &tokio::runtime::Runtime) {
    let mut stopped = uploader();
    stopped["stage"] = json!("needs_attention");
    stopped["stage_message"] = json!("An upload could not be prepared safely.");
    stopped["delivery"]["stopped"] = json!(true);
    stopped["delivery"]["failure_code"] = json!("invalid_payload");
    let case = Case::with(runtime, |core| {
        core.answer(
            "uploader.status",
            check::<agent_relay_desktop_core::contract::method::UploaderStatus>(stopped),
        );
    });
    case.sign_in();
    case.app.go(Page::Sessions);
    case.app.go(Page::Settings(Pane::Sharing));
    let progress = case.app.shell().unwrap().settings.column.clone();
    walk(progress.upcast_ref(), &mut |widget| {
        if let Some(details) = widget.downcast_ref::<gtk::Expander>() {
            details.set_expanded(true);
        }
    });
    assert!(!buttons(&progress, "Retry uploads").is_empty());
    buttons(&progress, "Retry uploads")[0].emit_clicked();
    case.pump(|case| !case.called("uploader.retry").is_empty());
}

// Messages.

fn messages_read_and_send_through_the_core(runtime: &tokio::runtime::Runtime) {
    let case = Case::new(runtime);
    case.sign_in();
    case.app.show_message_composer("web@desk");
    assert_eq!(case.app.page(), Page::Messages);
    let chat = case.app.chat("web@desk").unwrap();
    case.pump(|_| chat.state.borrow().shown == ["m1"]);
    assert_eq!(
        case.called("messages.history")[0]["endpoint"],
        json!("web@desk")
    );
    assert!(chat.status.text().contains("@ada"));
    assert!(labels(&chat.messages).contains(&"hello".to_string()));
    chat.text.buffer().set_text("hi back");
    case.app.send_chat("web@desk");
    case.pump(|case| !case.called("messages.send").is_empty());
    // An exact address reaches only that agent on that machine.
    let send = &case.called("messages.send")[0];
    assert_eq!(
        (&send["address"], &send["to"], &send["text"]),
        (&json!("web@desk"), &Value::Null, &json!("hi back"))
    );
    let before = case.called("messages.history").len();
    case.emit("invalidated", json!({"what": "messages"}));
    case.pump(|case| case.called("messages.history").len() > before);
}

fn a_conversation_warns_before_queueing_for_an_agent_not_running(
    runtime: &tokio::runtime::Runtime,
) {
    let case = Case::with(runtime, |core| {
        core.answer("roster.get", recipient(Some("offline"), None, true));
    });
    case.sign_in();
    let chat = case.open_conversation("web@desk");
    assert_eq!(case.called("roster.get")[0]["address"], json!("web@desk"));
    assert_eq!(
        delivery(&chat),
        "@web is not running right now. Queue anyway?"
    );
    assert_eq!(chat.send.label().unwrap(), "Queue Anyway");
    assert_eq!(
        chat.reply.text(),
        "Not running — no reply until it runs again."
    );
    // Another workspace's roster says nothing.
    case.answer("roster.get", recipient(None, None, false));
    case.emit("invalidated", json!({"what": "roster"}));
    case.pump(|_| {
        chat.state
            .borrow()
            .recipient
            .as_ref()
            .is_some_and(|recipient| !recipient.known)
    });
    assert_eq!(
        delivery(&chat),
        "An exact address reaches only that agent on that machine."
    );
    assert_eq!(chat.send.label().unwrap(), "Send");
    assert!(!chat.reply.is_visible());
}

fn a_name_and_its_at_name_are_one_conversation(runtime: &tokio::runtime::Runtime) {
    let case = Case::new(runtime);
    case.sign_in();
    case.app.open_chat(" nobody ");
    case.app.open_chat("@nobody");
    assert_eq!(case.app.open_chats(), ["@nobody"]);
    assert_eq!(case.app.shown_chat().as_deref(), Some("@nobody"));
}

fn a_name_no_agent_has_is_said_before_and_after_a_send(runtime: &tokio::runtime::Runtime) {
    let case = Case::with(runtime, |core| {
        core.answer("roster.get", recipient(None, None, true));
        core.answer(
            "messages.send",
            fail(ErrorKind::NotFound, "No agent named nobody."),
        );
    });
    case.sign_in();
    let chat = case.open_conversation("@nobody");
    assert_eq!(case.called("roster.get")[0]["to"], json!("nobody"));
    assert_eq!(delivery(&chat), "No agent has this name or address.");
    chat.text.buffer().set_text("hello?");
    case.app.send_chat("@nobody");
    case.pump(|_| chat.state.borrow().error.is_some());
    assert_eq!(delivery(&chat), "No such agent");
}

fn a_send_shows_what_relaycast_holds_and_follows_it(runtime: &tokio::runtime::Runtime) {
    let case = Case::new(runtime);
    case.sign_in();
    let chat = case.open_conversation("web@desk");
    chat.text.buffer().set_text("ship it");
    case.app.send_chat("web@desk");
    case.pump(|_| chat.state.borrow().last_send.is_some());
    assert_eq!(delivery(&chat), "Queued — not yet handed to the agent");
    // Read again two seconds after the send, with the message's id.
    case.answer(
        "roster.get",
        recipient(Some("live"), Some("delivered"), true),
    );
    case.pump(|_| delivery(&chat) == "Delivered");
    let last = case.called("roster.get").last().cloned().unwrap();
    assert_eq!(
        (&last["address"], &last["message_id"]),
        (&json!("web@desk"), &json!("m2"))
    );
    // A read that cannot tell keeps the last reported state.
    case.answer("roster.get", recipient(Some("live"), None, true));
    let reads = case.called("roster.get").len();
    case.emit("invalidated", json!({"what": "roster"}));
    case.pump(|case| case.called("roster.get").len() > reads);
    case.settle();
    assert_eq!(delivery(&chat), "Delivered");
    case.answer(
        "roster.get",
        recipient(Some("live"), Some("picked_up"), true),
    );
    case.emit("invalidated", json!({"what": "sessions"}));
    case.pump(|_| delivery(&chat) == "No longer queued — delivery unconfirmed");
    // Writing the next message drops the note.
    chat.text.buffer().set_text("n");
    assert_eq!(
        delivery(&chat),
        "An exact address reaches only that agent on that machine."
    );
    // Closed, the conversation is no longer followed.
    case.app.close_chat("web@desk");
    let reads = case.called("roster.get").len();
    case.emit("invalidated", json!({"what": "roster"}));
    case.settle();
    assert_eq!(case.called("roster.get").len(), reads);
    assert!(case.app.open_chats().is_empty());
}

fn only_the_shown_conversation_and_unsettled_sends_are_followed(runtime: &tokio::runtime::Runtime) {
    let case = Case::new(runtime);
    case.sign_in();
    let chat = case.open_conversation("web@desk");
    chat.text.buffer().set_text("ship it");
    case.app.send_chat("web@desk");
    case.pump(|_| chat.state.borrow().last_send.is_some());
    case.answer(
        "roster.get",
        recipient(Some("live"), Some("picked_up"), true),
    );
    case.pump(|_| delivery(&chat) == "No longer queued — delivery unconfirmed");
    // A third conversation is shown; the first's send is settled and the
    // second has none.
    case.open_conversation("@quiet");
    case.open_conversation("bos@cloud");
    case.settle();
    let before: Vec<usize> = ["web@desk", "@quiet", "bos@cloud"]
        .iter()
        .map(|endpoint| case.lookups(endpoint))
        .collect();
    let (held, release) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    case.answer(
        "roster.get",
        held_answer(
            held.clone(),
            release.clone(),
            recipient(Some("live"), None, true),
        ),
    );
    // Keep the first read in flight while the next invalidations arrive.
    // Otherwise a fast response can let each event start a separate read.
    case.emit("invalidated", json!({"what": "sessions"}));
    case.pump(|case| case.lookups("bos@cloud") >= before[2] + 1);
    runtime.block_on(async {
        tokio::time::timeout(Duration::from_secs(10), held.notified())
            .await
            .unwrap()
    });
    for what in ["roster", "messages"] {
        case.emit("invalidated", json!({"what": what}));
    }
    case.settle();
    assert_eq!(case.lookups("web@desk"), before[0]);
    assert_eq!(case.lookups("@quiet"), before[1]);
    assert_eq!(case.lookups("bos@cloud"), before[2] + 1);
    case.answer("roster.get", recipient(Some("live"), None, true));
    release.notify_one();
    // One read runs at a time: the two invalidations mid-read make one more
    // read, not two.
    case.pump(|case| case.lookups("bos@cloud") >= before[2] + 2);
    case.settle();
    assert_eq!(case.lookups("bos@cloud"), before[2] + 2);
    // Shown again, a conversation is read again.
    case.app.select_chat("@quiet");
    case.pump(|case| case.lookups("@quiet") > before[1]);
}

fn a_lookup_asked_for_mid_read_reads_once_more(runtime: &tokio::runtime::Runtime) {
    let case = Case::new(runtime);
    case.sign_in();
    case.open_conversation("web@desk");
    case.settle();
    let (held, release) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    case.answer(
        "roster.get",
        held_answer(
            held.clone(),
            release.clone(),
            recipient(Some("idle"), None, true),
        ),
    );
    let before = case.called("roster.get").len();
    case.app.look_up_recipient("web@desk");
    runtime.block_on(async {
        tokio::time::timeout(Duration::from_secs(10), held.notified())
            .await
            .unwrap()
    });
    for _ in 0..4 {
        case.app.look_up_recipient("web@desk");
    }
    case.settle();
    assert_eq!(case.called("roster.get").len(), before + 1);
    case.answer("roster.get", recipient(Some("idle"), None, true));
    release.notify_one();
    case.pump(|case| case.called("roster.get").len() == before + 2);
    case.settle();
    assert_eq!(case.called("roster.get").len(), before + 2);
}

fn a_failed_read_holds_reads_back_until_its_wait_ends(runtime: &tokio::runtime::Runtime) {
    let case = Case::new(runtime);
    case.sign_in();
    let chat = case.open_conversation("web@desk");
    case.pump(|_| chat.state.borrow().shown == ["m1"]);
    let reads = |case: &Case| {
        case.called("messages.history")
            .iter()
            .filter(|params| params["endpoint"] == json!("web@desk"))
            .count()
    };
    let history = json!({"identity": "ada", "messages": [
        {"id": "m1", "sender": "web", "sender_id": null, "sender_address": "web@desk",
         "text": "hello", "created_at": "2026-09-30T10:00:00Z", "thread_id": null,
         "mine": false},
    ]});
    case.answer(
        "messages.history",
        fail(
            ErrorKind::RelaycastUnreachable,
            "Agent Relay could not complete the request.",
        ),
    );
    let before = reads(&case);
    // Start the history failure without also scheduling a recipient lookup.
    case.app.refresh_page();
    case.pump(|_| chat.status.text().starts_with("Could not read"));
    let status = chat.status.text().to_string();
    assert!(
        status.starts_with(
            "Could not read the conversation: Agent Relay could not complete the request. \
             Trying again in 1"
        ) && status.ends_with(" s."),
        "{status}"
    );
    // While the wait runs, the core's invalidations read neither the
    // conversation nor its recipient.
    let (failed, lookups) = (reads(&case), case.lookups("web@desk"));
    assert_eq!(failed, before + 1);
    for what in ["messages", "sessions", "roster", "messages"] {
        case.emit("invalidated", json!({"what": what}));
    }
    case.wait(2);
    assert_eq!(reads(&case), failed);
    assert_eq!(case.lookups("web@desk"), lookups);
    // Asked for, it is read at once; a read that succeeds ends the wait.
    case.answer("messages.history", history.clone());
    case.app.refresh_page();
    case.pump(|_| chat.status.text().contains("@ada"));
    assert_eq!(reads(&case), failed + 1);
    case.emit("invalidated", json!({"what": "messages"}));
    case.pump(|case| reads(case) > failed + 1);
    // Turning to a conversation that waits reads it at once.
    case.answer(
        "messages.history",
        fail(ErrorKind::RelaycastUnreachable, "Relaycast is busy"),
    );
    case.emit("invalidated", json!({"what": "messages"}));
    case.pump(|_| chat.status.text().starts_with("Could not read"));
    case.answer("messages.history", history);
    case.open_conversation("@other");
    let waited = reads(&case);
    case.emit("invalidated", json!({"what": "messages"}));
    case.wait(1);
    assert_eq!(reads(&case), waited);
    case.app.select_chat("web@desk");
    case.pump(|case| reads(case) > waited);
    case.pump(|_| chat.status.text().contains("@ada"));
}

fn a_failed_read_is_read_once_when_its_wait_ends(runtime: &tokio::runtime::Runtime) {
    let case = Case::new(runtime);
    case.sign_in();
    let chat = case.open_conversation("web@desk");
    case.pump(|_| chat.state.borrow().shown == ["m1"]);
    let reads = |case: &Case| {
        case.called("messages.history")
            .iter()
            .filter(|params| params["endpoint"] == json!("web@desk"))
            .count()
    };
    // Waits of 0.5 s, then 1 s, each with up to a quarter more at random.
    chat.state.borrow_mut().backoff_unit = Some(Duration::from_millis(500));
    case.answer(
        "messages.history",
        fail(ErrorKind::RelaycastUnreachable, "Relaycast is busy"),
    );
    let before = reads(&case);
    case.emit("invalidated", json!({"what": "messages"}));
    case.pump(|_| chat.status.text().starts_with("Could not read"));
    let failed = Instant::now();
    assert_eq!(reads(&case), before + 1);
    // The wait ends with one read, which fails again.
    case.pump(|case| reads(case) > before + 1);
    let first = failed.elapsed();
    let failed = Instant::now();
    assert!(
        first >= Duration::from_millis(450) && first < Duration::from_millis(1000),
        "{first:?}"
    );
    case.settle();
    assert_eq!(reads(&case), before + 2);
    // The second failure waits longer, and ends with one read too.
    case.answer(
        "messages.history",
        json!({"identity": "ada", "messages": [
            {"id": "m1", "sender": "web", "sender_id": null, "sender_address": "web@desk",
             "text": "hello", "created_at": "2026-09-30T10:00:00Z", "thread_id": null,
             "mine": false},
        ]}),
    );
    case.pump(|case| reads(case) > before + 2);
    let second = failed.elapsed();
    assert!(
        second >= Duration::from_millis(950) && second > first,
        "{first:?} then {second:?}"
    );
    case.pump(|_| chat.status.text().contains("@ada"));
    case.wait(1);
    assert_eq!(reads(&case), before + 3);
}

fn a_failed_recipient_lookup_holds_reads_back(runtime: &tokio::runtime::Runtime) {
    let case = Case::new(runtime);
    case.sign_in();
    let chat = case.open_conversation("web@desk");
    case.pump(|_| chat.state.borrow().shown == ["m1"]);
    let reads = |case: &Case| {
        case.called("messages.history")
            .iter()
            .filter(|params| params["endpoint"] == json!("web@desk"))
            .count()
    };
    case.answer(
        "roster.get",
        fail(
            ErrorKind::RelaycastUnreachable,
            "Agent Relay could not complete the request.",
        ),
    );
    case.emit("invalidated", json!({"what": "roster"}));
    case.pump(|_| chat.status.text().starts_with("Could not look up"));
    let status = chat.status.text().to_string();
    assert!(
        status.starts_with(
            "Could not look up the recipient: Agent Relay could not complete the request. \
             Trying again in 1"
        ) && status.ends_with(" s."),
        "{status}"
    );
    // While the wait runs, the core's invalidations read neither the
    // conversation nor its recipient.
    let (history, lookups) = (reads(&case), case.lookups("web@desk"));
    for what in ["messages", "sessions", "roster"] {
        case.emit("invalidated", json!({"what": what}));
    }
    case.wait(1);
    assert_eq!(reads(&case), history);
    assert_eq!(case.lookups("web@desk"), lookups);
    // A history read that succeeds says nothing about the recipient: the
    // wait and its line stay.
    case.app.refresh_page();
    case.pump(|case| reads(case) > history);
    case.settle();
    assert!(chat.status.text().starts_with("Could not look up"));
    let history = reads(&case);
    case.emit("invalidated", json!({"what": "messages"}));
    case.settle();
    assert_eq!(reads(&case), history);
    // Turning to the conversation looks the recipient up at once, and a
    // look-up that succeeds ends the wait.
    case.answer("roster.get", recipient(Some("live"), None, true));
    case.open_conversation("@other");
    case.app.select_chat("web@desk");
    case.pump(|case| case.lookups("web@desk") > lookups);
    case.pump(|_| chat.status.text().contains("@ada"));
    let history = reads(&case);
    case.emit("invalidated", json!({"what": "messages"}));
    case.pump(|case| reads(case) > history);
}

fn a_closed_conversation_starts_no_lookup_again(runtime: &tokio::runtime::Runtime) {
    let case = Case::new(runtime);
    case.sign_in();
    let chat = case.open_conversation("web@desk");
    case.open_conversation("@other");
    case.app.select_chat("web@desk");
    chat.text.buffer().set_text("ship it");
    case.app.send_chat("web@desk");
    case.pump(|_| chat.state.borrow().last_send.is_some());
    // A held read with another asked for behind it, and the send's 2 s
    // follow-up still scheduled.
    let (held, release) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    case.answer(
        "roster.get",
        held_answer(
            held.clone(),
            release.clone(),
            recipient(Some("live"), Some("delivered"), true),
        ),
    );
    let before = case.called("roster.get").len();
    case.app.look_up_recipient("web@desk");
    // A read already in flight does not call the core; it marks a retry,
    // and that retry is a GTK idle. Blocking this thread waits out the
    // idle, so on a slow runner the held read never arrives. Pumping lets
    // the idle run and counts the call when it arrives, still held.
    case.pump(|case| case.called("roster.get").len() > before);
    let _ = runtime;
    case.app.look_up_recipient("web@desk");
    case.app.close_chat("web@desk");
    case.answer(
        "roster.get",
        recipient(Some("live"), Some("delivered"), true),
    );
    let reads = case.lookups("web@desk");
    release.notify_one();
    case.wait(3);
    case.emit("invalidated", json!({"what": "sessions"}));
    case.settle();
    assert_eq!(case.lookups("web@desk"), reads);
}

fn a_queued_message_to_a_stopped_agent_says_so(runtime: &tokio::runtime::Runtime) {
    let case = Case::with(runtime, |core| {
        core.answer("roster.get", recipient(Some("offline"), None, true));
        core.answer(
            "messages.send",
            sent(recipient(Some("offline"), Some("queued"), true), "m3"),
        );
    });
    case.sign_in();
    let chat = case.open_conversation("web@desk");
    chat.text.buffer().set_text("when you're back");
    case.app.send_chat("web@desk");
    case.pump(|_| chat.state.borrow().last_send.is_some());
    assert_eq!(delivery(&chat), "Queued — agent not running");
    assert_eq!(chat.send.label().unwrap(), "Queue Anyway");
    assert_eq!(
        chat.state.borrow().last_send.as_ref().unwrap().state,
        Some(MessageState::Queued)
    );
}

// Leaving the account.

fn old_account_send_answer_is_dropped(
    runtime: &tokio::runtime::Runtime,
    not_found: bool,
    first_person: bool,
) {
    let case = Case::new(runtime);
    case.sign_in();
    if first_person {
        let mut unknown = workspace_snapshot();
        unknown["account"]["person"] = Value::Null;
        case.set_state(unknown);
        case.pump(|case| {
            case.app
                .with_state(|state| state.account().person.is_none())
        });
    }
    let (held, release) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    case.answer(
        "messages.send",
        Answer::with({
            let (held, release) = (held.clone(), release.clone());
            move |_| {
                let (held, release) = (held.clone(), release.clone());
                async move {
                    held.notify_one();
                    release.notified().await;
                    if not_found {
                        Err(RpcError::new(
                            ErrorKind::NotFound,
                            "No agent is at that address.",
                        ))
                    } else {
                        Ok(sent(
                            recipient(Some("live"), Some("queued"), true),
                            "old-message",
                        ))
                    }
                }
            }
        }),
    );
    let old = case.open_conversation("web@desk");
    old.text.buffer().set_text("old account");
    case.app.send_chat("web@desk");
    runtime.block_on(async {
        tokio::time::timeout(Duration::from_secs(10), held.notified())
            .await
            .unwrap()
    });

    // The account changes while retaining the Connected view and the exact
    // same recipient address. A person first appearing is a change too.
    let previous_identity = case.app.with_state(|state| state.request_identity_revision);
    let mut next = workspace_snapshot();
    if !first_person {
        next["account"]["person"]["id"] = json!("person-new");
        next["account"]["workspace_id"] = json!("workspace-new");
        next["workspace"]["workspace_id"] = json!("workspace-new");
    }
    case.set_state(next);
    case.pump(|case| {
        case.app.view() == Some(View::Connected)
            && case.app.with_state(|state| state.request_identity_revision) != previous_identity
            && case.app.chat("web@desk").is_none()
    });
    let new = case.open_conversation("web@desk");
    assert!(!Rc::ptr_eq(&old, &new));
    assert!(new.state.borrow().last_send.is_none());
    assert!(new.state.borrow().echoes.is_empty());
    assert!(new
        .state
        .borrow()
        .recipient
        .as_ref()
        .is_some_and(|recipient| recipient.agent.is_some()));
    let lookups = case.lookups("web@desk");

    release.notify_one();
    case.wait(3);
    assert!(new.state.borrow().last_send.is_none());
    assert!(new.state.borrow().error.is_none());
    assert!(new.state.borrow().echoes.is_empty());
    assert!(new
        .state
        .borrow()
        .recipient
        .as_ref()
        .is_some_and(|recipient| recipient.agent.is_some()));
    assert_eq!(
        case.lookups("web@desk"),
        lookups,
        "the old send starts no new-account follow-up"
    );
}

fn old_account_send_success_does_not_restore_a_receipt(runtime: &tokio::runtime::Runtime) {
    old_account_send_answer_is_dropped(runtime, false, false);
}

fn old_account_not_found_does_not_replace_a_recipient(runtime: &tokio::runtime::Runtime) {
    old_account_send_answer_is_dropped(runtime, true, false);
}

fn first_person_identity_retires_an_old_send(runtime: &tokio::runtime::Runtime) {
    old_account_send_answer_is_dropped(runtime, false, true);
}

fn same_account_status_keeps_an_in_flight_send(runtime: &tokio::runtime::Runtime) {
    let case = Case::new(runtime);
    case.sign_in();
    let (held, release) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    case.answer(
        "messages.send",
        held_answer(
            held.clone(),
            release.clone(),
            sent(
                recipient(Some("live"), Some("queued"), true),
                "same-account-message",
            ),
        ),
    );
    let chat = case.open_conversation("web@desk");
    chat.text.buffer().set_text("same account");
    case.app.send_chat("web@desk");
    runtime.block_on(async {
        tokio::time::timeout(Duration::from_secs(10), held.notified())
            .await
            .unwrap()
    });

    let (revision, identity) = case.app.with_state(|state| {
        (
            state.snapshot.as_ref().unwrap().revision,
            state.request_identity_revision,
        )
    });
    case.set_state(workspace_snapshot());
    case.pump(|case| {
        case.app
            .with_state(|state| state.snapshot.as_ref().unwrap().revision > revision)
    });
    assert_eq!(
        case.app.with_state(|state| state.request_identity_revision),
        identity
    );
    assert!(Rc::ptr_eq(&case.app.chat("web@desk").unwrap(), &chat));
    release.notify_one();
    case.pump(|_| chat.state.borrow().last_send.is_some());
    assert_eq!(delivery(&chat), "Queued — not yet handed to the agent");
}

fn first_workspace_id_does_not_retire_a_connected_chat(runtime: &tokio::runtime::Runtime) {
    let case = Case::new(runtime);
    case.sign_in();
    let mut pending = workspace_snapshot();
    pending["account"]["workspace_id"] = Value::Null;
    case.set_state(pending);
    case.pump(|case| {
        case.app
            .with_state(|state| state.account().workspace_id.is_none())
    });
    let chat = case.open_conversation("web@desk");
    let revision = case
        .app
        .with_state(|state| state.snapshot.as_ref().unwrap().revision);

    case.set_state(workspace_snapshot());
    case.pump(|case| {
        case.app
            .with_state(|state| state.snapshot.as_ref().unwrap().revision > revision)
    });
    assert!(Rc::ptr_eq(&case.app.chat("web@desk").unwrap(), &chat));
}

fn a_mutation_answered_on_the_disconnect_screen_is_dropped(runtime: &tokio::runtime::Runtime) {
    let case = Case::new(runtime);
    case.sign_in();
    let (held, release) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    case.answer(
        "agents.register",
        held_answer(
            held.clone(),
            release.clone(),
            json!({"name": "api-work", "address": "api-work@desk", "already_registered": false}),
        ),
    );
    let api = case.app.with_state(|state| state.local_sessions[0].clone());
    case.app.toggle_relay(&api, true);
    runtime.block_on(async {
        tokio::time::timeout(Duration::from_secs(10), held.notified())
            .await
            .unwrap()
    });
    case.app.confirm_logout();
    case.pump(|case| case.app.with_state(|state| state.sign_out_answered));
    assert_eq!(case.app.view(), Some(View::SigningOut));
    let lists = case.called("sessions.list").len();
    release.notify_one();
    case.settle();
    case.settle();
    // Answered while the disconnect screen shows: nothing redraws or reads.
    assert_eq!(case.called("sessions.list").len(), lists);
    assert_eq!(case.app.view(), Some(View::SigningOut));
}

fn pi_setup_error_is_visible_in_relay_settings_and_clears_after_recovery(
    runtime: &tokio::runtime::Runtime,
) {
    let case = Case::new(runtime);
    case.sign_in();
    let mut snapshot = workspace_snapshot();
    let error = "Pi extension could not be installed: a different extension uses agent-relay.js.";
    snapshot["agents"]["integration_error"] = json!(error);
    case.set_state(snapshot);
    case.pump(|case| {
        case.app
            .with_state(|s| s.relay_problem().as_deref() == Some(error))
    });
    case.app.go(Page::Settings(Pane::Relay));
    case.pump(|case| case.settings_labels().contains(&error.to_owned()));
    case.set_state(workspace_snapshot());
    case.pump(|case| !case.settings_labels().contains(&error.to_owned()));
}

pub const TESTS: &[(&str, Test)] = &[
    (
        "a_remote_session_never_shows_for_another_workspace",
        a_remote_session_never_shows_for_another_workspace,
    ),
    (
        "claude_delivery_refusal_survives_a_failed_reconciliation_read",
        claude_delivery_refusal_survives_a_failed_reconciliation_read,
    ),
    (
        "claude_delivery_refusal_survives_reconciliation_until_explicit_refresh",
        claude_delivery_refusal_survives_reconciliation_until_explicit_refresh,
    ),
    (
        "a_settings_switch_holds_its_position_until_the_core_refuses",
        a_settings_switch_holds_its_position_until_the_core_refuses,
    ),
    (
        "the_sharing_policy_asked_for_is_selected_at_once",
        the_sharing_policy_asked_for_is_selected_at_once,
    ),
    (
        "an_upload_policy_the_organization_sets_replaces_the_rows",
        an_upload_policy_the_organization_sets_replaces_the_rows,
    ),
    (
        "uploads_waiting_for_the_organization_policy_lock_the_rows",
        uploads_waiting_for_the_organization_policy_lock_the_rows,
    ),
    (
        "sessions_title_edits_use_saved_brief_and_rollback",
        sessions_title_edits_use_saved_brief_and_rollback,
    ),
    (
        "sessions_title_unsupported_never_writes",
        sessions_title_unsupported_never_writes,
    ),
    (
        "sessions_title_reconnect_retires_pending_work",
        sessions_title_reconnect_retires_pending_work,
    ),
    (
        "sessions_title_transcript_reopens_with_current_native_title",
        sessions_title_transcript_reopens_with_current_native_title,
    ),
    (
        "sessions_title_blur_debounce_and_noop",
        sessions_title_blur_debounce_and_noop,
    ),
    (
        "pi_setup_error_is_visible_in_relay_settings_and_clears_after_recovery",
        pi_setup_error_is_visible_in_relay_settings_and_clears_after_recovery,
    ),
    (
        "saved_views_save_restore_and_delete",
        saved_views_save_restore_and_delete,
    ),
    (
        "saved_views_default_on_first_open",
        saved_views_default_on_first_open,
    ),
    ("filter_menu_toggles_its_tags", filter_menu_toggles_its_tags),
    (
        "confirmed_cloud_delete_still_runs_after_hide_excludes_upload",
        confirmed_cloud_delete_still_runs_after_hide_excludes_upload,
    ),
    (
        "hidden_sessions_stop_sharing_and_can_be_shown_without_reenabling",
        hidden_sessions_stop_sharing_and_can_be_shown_without_reenabling,
    ),
    (
        "hidden_session_failure_returns_row_with_error",
        hidden_session_failure_returns_row_with_error,
    ),
    (
        "sessions_upload_requests_are_independent_and_latest_click_wins",
        sessions_upload_requests_are_independent_and_latest_click_wins,
    ),
    (
        "sessions_failed_upload_rolls_back_only_its_row",
        sessions_failed_upload_rolls_back_only_its_row,
    ),
    (
        "sessions_reenable_after_uncertain_delete_reaches_core",
        sessions_reenable_after_uncertain_delete_reaches_core,
    ),
    (
        "sessions_cloud_delete_requires_confirmation",
        sessions_cloud_delete_requires_confirmation,
    ),
    (
        "explicit_pager_loads_legacy_history_only_after_cached_rows",
        explicit_pager_loads_legacy_history_only_after_cached_rows,
    ),
    (
        "search_animation_closes_and_reopens_without_stale_dismissal",
        search_animation_closes_and_reopens_without_stale_dismissal,
    ),
    (
        "session_filter_popover_matches_macos_interactions",
        session_filter_popover_matches_macos_interactions,
    ),
    (
        "diagnostics_copy_details_keeps_feedback_across_redraw",
        diagnostics_copy_details_keeps_feedback_across_redraw,
    ),
    (
        "transcript_sidebar_controls_use_the_selected_session",
        transcript_sidebar_controls_use_the_selected_session,
    ),
    (
        "local_conversations_open_in_chat",
        local_conversations_open_in_chat,
    ),
    (
        "chat_draws_an_image_posted_over_relay",
        chat_draws_an_image_posted_over_relay,
    ),
    (
        "chat_does_not_offer_workspace_skip_as_a_local_assistant",
        chat_does_not_offer_workspace_skip_as_a_local_assistant,
    ),
    (
        "conversations_follow_latest_and_leave_scrollback_in_place",
        conversations_follow_latest_and_leave_scrollback_in_place,
    ),
    ("chat_list_follows_the_search", chat_list_follows_the_search),
    (
        "receive_messages_pending_and_failure",
        receive_messages_pending_and_failure,
    ),
    (
        "receive_messages_retires_reads_before_acknowledgement",
        receive_messages_retires_reads_before_acknowledgement,
    ),
    (
        "cursor_messaging_and_history_share_the_upload_control",
        cursor_messaging_and_history_share_the_upload_control,
    ),
    (
        "sessions_show_uploads_and_mutate_through_the_core",
        sessions_show_uploads_and_mutate_through_the_core,
    ),
    ("new_message_picks_then_sends", new_message_picks_then_sends),
    ("command_menu_jumps_and_asks", command_menu_jumps_and_asks),
    ("new_session_starts_an_agent_in_a_terminal", new_session_starts_an_agent_in_a_terminal),
    (
        "sessions_bulk_bar_floats_over_the_table",
        sessions_bulk_bar_floats_over_the_table,
    ),
    (
        "a_full_journal_is_compacted_from_its_stage",
        a_full_journal_is_compacted_from_its_stage,
    ),
    (
        "stopped_uploads_are_retried_from_their_stage",
        stopped_uploads_are_retried_from_their_stage,
    ),
    (
        "messages_read_and_send_through_the_core",
        messages_read_and_send_through_the_core,
    ),
    (
        "a_conversation_warns_before_queueing_for_an_agent_not_running",
        a_conversation_warns_before_queueing_for_an_agent_not_running,
    ),
    (
        "a_name_and_its_at_name_are_one_conversation",
        a_name_and_its_at_name_are_one_conversation,
    ),
    (
        "a_name_no_agent_has_is_said_before_and_after_a_send",
        a_name_no_agent_has_is_said_before_and_after_a_send,
    ),
    (
        "a_send_shows_what_relaycast_holds_and_follows_it",
        a_send_shows_what_relaycast_holds_and_follows_it,
    ),
    (
        "only_the_shown_conversation_and_unsettled_sends_are_followed",
        only_the_shown_conversation_and_unsettled_sends_are_followed,
    ),
    (
        "a_lookup_asked_for_mid_read_reads_once_more",
        a_lookup_asked_for_mid_read_reads_once_more,
    ),
    (
        "a_closed_conversation_starts_no_lookup_again",
        a_closed_conversation_starts_no_lookup_again,
    ),
    (
        "a_failed_read_holds_reads_back_until_its_wait_ends",
        a_failed_read_holds_reads_back_until_its_wait_ends,
    ),
    (
        "a_failed_read_is_read_once_when_its_wait_ends",
        a_failed_read_is_read_once_when_its_wait_ends,
    ),
    (
        "a_failed_recipient_lookup_holds_reads_back",
        a_failed_recipient_lookup_holds_reads_back,
    ),
    (
        "a_queued_message_to_a_stopped_agent_says_so",
        a_queued_message_to_a_stopped_agent_says_so,
    ),
    (
        "old_account_send_success_does_not_restore_a_receipt",
        old_account_send_success_does_not_restore_a_receipt,
    ),
    (
        "old_account_not_found_does_not_replace_a_recipient",
        old_account_not_found_does_not_replace_a_recipient,
    ),
    (
        "first_person_identity_retires_an_old_send",
        first_person_identity_retires_an_old_send,
    ),
    (
        "same_account_status_keeps_an_in_flight_send",
        same_account_status_keeps_an_in_flight_send,
    ),
    (
        "first_workspace_id_does_not_retire_a_connected_chat",
        first_workspace_id_does_not_retire_a_connected_chat,
    ),
    (
        "a_mutation_answered_on_the_disconnect_screen_is_dropped",
        a_mutation_answered_on_the_disconnect_screen_is_dropped,
    ),
];

/// `widget` and everything under it, depth first.
fn descendants(widget: &gtk::Widget) -> Vec<gtk::Widget> {
    let mut found = vec![widget.clone()];
    let mut child = widget.first_child();
    while let Some(current) = child {
        found.extend(descendants(&current));
        child = current.next_sibling();
    }
    found
}

fn hidden_sessions_stop_sharing_and_can_be_shown_without_reenabling(
    runtime: &tokio::runtime::Runtime,
) {
    use std::sync::atomic::{AtomicBool, Ordering};
    let case = Case::new(runtime);
    let registered = Arc::new(AtomicBool::new(true));
    let included = Arc::new(AtomicBool::new(true));
    let current = registered.clone();
    case.core.answer("sessions.list", Answer::with(move |_| {
        let registration = if current.load(Ordering::SeqCst) { json!({"name":"hidden-test", "address":"hidden-test@desk", "added_by_session":false}) } else { Value::Null };
        async move { Ok(json!({"sessions":[local_session("codex", "one", "Fix login", true, registration)]})) }
    }));
    let current = registered.clone();
    case.core.answer(
        "agents.unregister",
        Answer::with(move |_| {
            current.store(false, Ordering::SeqCst);
            async { Ok(json!({})) }
        }),
    );
    let current = included.clone();
    case.core.answer("uploader.sessions.list", Answer::with(move |_| {
        let on = current.load(Ordering::SeqCst);
        async move { Ok(json!({"sharing_mode":"selected", "sessions":[upload_row("codex", "one", "Fix login", "/w/api", on, if on { "uploaded" } else { "not_shared" })]})) }
    }));
    let current = included.clone();
    let registration = registered.clone();
    case.core.answer(
        "uploader.sessions.exclude",
        Answer::with(move |params| {
            assert!(
                !registration.load(Ordering::SeqCst),
                "Relay must stop before uploads"
            );
            assert_eq!(params["session_keys"], json!(["codex:one"]));
            current.store(false, Ordering::SeqCst);
            async { Ok(json!({"updated":1})) }
        }),
    );
    case.set_state(workspace_snapshot());
    case.pump(|case| {
        case.app
            .with_state(|s| s.connected() && s.sessions.len() == 1 && s.local_sessions.len() == 1)
    });
    case.app.show_window();
    case.settle();
    let shell = case.app.shell().unwrap();
    let page = &shell.pages.sessions;
    case.app.go(Page::Sessions);
    case.settle();
    assert_eq!(case.chats(), ["codex:one"]);
    case.app.set_sessions_hidden(vec!["codex:one".into()], true);
    case.pump(|case| {
        case.app
            .with_state(|state| state.hiding_sessions.is_empty())
            && !included.load(Ordering::SeqCst)
    });
    assert!(case.chats().is_empty());
    assert!(case.app.session_hidden("codex:one"));
    assert_eq!(case.called("agents.unregister").len(), 1);
    assert_eq!(case.called("uploader.sessions.exclude").len(), 1);
    assert!(case.called("uploader.sessions.delete").is_empty());
    case.app.refresh_local();
    case.settle();
    assert_eq!(
        case.called("uploader.sessions.exclude").len(),
        1,
        "An unchanged confirmed deny must not repeat"
    );
    registered.store(true, Ordering::SeqCst);
    case.app.refresh_local();
    case.pump(|case| {
        !registered.load(Ordering::SeqCst)
            && case.called("uploader.sessions.exclude").len() == 2
            && case.app.with_state(|s| s.hiding_sessions.is_empty())
    });
    let persisted = Preferences::load(case.app.prefs().path().to_owned());
    assert_eq!(
        persisted.get("hiddenSessions.v1"),
        Some(&json!(["codex:one"]))
    );
    assert!(!case.app.show_hidden_sessions());
    case.app.set_show_hidden_sessions(true);
    case.settle();
    assert_eq!(case.chats(), ["codex:one"]);
    let session = case.app.with_state(|state| state.local_sessions[0].clone());
    case.app.toggle_relay(&session, true);
    case.app.change_uploads(vec!["codex:one".into()], true);
    case.settle();
    assert!(case.called("agents.register").is_empty());
    assert!(case.called("uploader.sessions.include").is_empty());
    case.open_chat("codex:one");
    case.settle();
    assert!(!page.transcript.save.is_sensitive());
    assert!(!page.transcript.receive.is_sensitive());
    // The controller refuses Unhide while a hide is still stopping uploads.
    // Wait for that operation rather than assuming a fixed settle completed it.
    case.pump(|case| !case.app.with_state(|state| state.hiding_sessions.contains("codex:one")));
    case.app
        .set_sessions_hidden(vec!["codex:one".into()], false);
    case.settle();
    assert!(!case.app.session_hidden("codex:one"));
    assert!(
        case.called("agents.register").is_empty(),
        "Unhiding does not rejoin relay"
    );
    assert!(
        case.called("uploader.sessions.include").is_empty(),
        "Unhiding does not restart uploads"
    );
}

fn hidden_session_failure_returns_row_with_error(runtime: &tokio::runtime::Runtime) {
    let case = Case::new(runtime);
    case.sign_in();
    case.core.answer(
        "uploader.sessions.exclude",
        Answer::fail(
            agent_relay_node::relay::protocol::ErrorKind::Internal,
            "Cannot stop uploads",
        ),
    );
    case.app.set_sessions_hidden(vec!["codex:one".into()], true);
    case.pump(|case| {
        case.app
            .with_state(|state| state.hiding_sessions.is_empty())
    });
    assert!(!case.app.session_hidden("codex:one"));
    assert!(case.chats().contains(&"codex:one".into()));
    assert!(case.app.with_state(|state| state
        .upload_errors
        .get("codex:one")
        .is_some_and(|error| error.contains("Cannot stop uploads"))));

    let target = "claude-cloud:session_019a7SvoqfvBg4Z6zbjanBat";
    let history = "claude:cse_019a7SvoqfvBg4Z6zbjanBat";
    case.app.set_sessions_hidden(vec![target.into()], true);
    case.pump(|case| {
        case.app
            .with_state(|state| state.hiding_sessions.is_empty())
    });
    case.app.set_sessions_hidden(vec![history.into()], true);
    case.pump(|case| {
        case.app
            .with_state(|state| state.hiding_sessions.is_empty())
    });
    assert!(!case.app.session_hidden(target));
    assert!(!case.app.session_hidden(history));
    assert!(case.called("uploader.sessions.delete").is_empty());
}

fn saved_views_save_restore_and_delete(runtime: &tokio::runtime::Runtime) {
    use agent_relay_app::models::{SavedSessionViews, SAVED_SESSION_VIEWS_KEY};
    let case = Case::new(runtime);
    case.sign_in();
    case.app.show_window();
    case.settle();
    let shell = case.app.shell().unwrap();
    let menu: gtk::MenuButton =
        named(&shell.agent_chats.search_controls, "saved-session-views").remove(0);
    assert!(
        !menu.parent().unwrap().is_visible(),
        "Default thread view has no Save view controls"
    );
    case.app.set_session_search("updated:>=2026-10-08");
    case.settle();
    let expected = case.app.session_view_configuration();
    assert!(menu.parent().unwrap().is_visible());
    menu.popup();
    case.settle();
    let pop = menu.popover().unwrap();
    let entry: gtk::Entry = named(&pop, "saved-view-name").remove(0);
    let confirm: gtk::Button = named(&pop, "confirm-save-session-view").remove(0);
    assert!(!confirm.is_sensitive());
    entry.set_text("Last week");
    named::<gtk::CheckButton>(&pop, "saved-view-default")[0].set_active(true);
    assert!(confirm.is_sensitive());
    entry.emit_activate();
    case.settle();
    assert!(!pop.is_visible());
    assert!(
        !menu.parent().unwrap().is_visible(),
        "A matching saved view hides Save view"
    );
    let persisted = Preferences::load(case.prefs_path.clone());
    let views = SavedSessionViews::from_value(persisted.get(SAVED_SESSION_VIEWS_KEY));
    let view = views.default_view().unwrap();
    assert_eq!(view.name, "Last week");
    assert_eq!(view.configuration, expected);
    let id = view.id;
    case.app.set_session_search("project:other");
    case.settle();
    assert!(menu.parent().unwrap().is_visible());
    named::<gtk::Button>(&shell.sidebar, &format!("open-saved-view-{id}"))[0].emit_clicked();
    case.settle();
    assert_eq!(case.app.session_view_configuration(), expected);
    assert!(!menu.parent().unwrap().is_visible());
    case.app.set_session_search("project:other");
    case.settle();
    buttons(&shell.agent_chats.search_controls, "Reset")[0].emit_clicked();
    case.settle();
    assert_eq!(
        case.app.session_view_configuration(),
        expected,
        "Reset restores the default saved view"
    );
    let mut views = case.app.saved_session_views();
    views.delete(id);
    case.app.store_saved_session_views(&views).unwrap();
    case.settle();
    assert!(named::<gtk::Button>(&shell.sidebar, &format!("open-saved-view-{id}")).is_empty());
    assert_eq!(case.app.saved_session_views().default_id, None);
    // Only the first run's views remain.
    let persisted = Preferences::load(case.prefs_path.clone());
    let names: Vec<String> = SavedSessionViews::from_value(persisted.get(SAVED_SESSION_VIEWS_KEY))
        .views
        .into_iter()
        .map(|view| view.name)
        .collect();
    assert_eq!(names, ["On the relay", "Not uploaded"]);
}

/// As the Mac's `testFilterMenuTogglesItsTagsAndCountsThem`.
fn filter_menu_toggles_its_tags(runtime: &tokio::runtime::Runtime) {
    let case = Case::new(runtime);
    case.sign_in();
    case.app.show_window();
    case.settle();
    let shell = case.app.shell().unwrap();
    let menu: gtk::MenuButton =
        named(&shell.agent_chats.search_controls, "session-filter-menu").remove(0);
    assert!(!shell.agent_chats.filter_count.is_visible());
    menu.popup();
    case.settle();
    let pop = menu.popover().unwrap();
    assert_eq!(
        ["Active", "On the relay", "Local only"]
            .iter()
            .map(|title| buttons(&pop, title).len())
            .collect::<Vec<_>>(),
        [1, 1, 1]
    );
    for title in ["Active", "On the relay", "Local only"] {
        buttons(&pop, title)[0].emit_clicked();
        case.settle();
    }
    assert_eq!(
        case.app.with_state(|state| state.session_search.clone()),
        "is:active is:on-relay upload:local "
    );
    assert!(shell.agent_chats.filter_count.is_visible());
    assert_eq!(shell.agent_chats.filter_count.label(), "3");
    buttons(&pop, "On the relay")[0].emit_clicked();
    case.settle();
    assert_eq!(shell.agent_chats.filter_count.label(), "2");
    case.app.set_session_search("");
    case.settle();
    assert!(!shell.agent_chats.filter_count.is_visible());
}

fn saved_views_default_on_first_open(runtime: &tokio::runtime::Runtime) {
    use agent_relay_app::models::{LocalSessionSortColumn, SavedSessionViews, SessionColumn};
    let case = Case::new(runtime);
    let mut config = case.app.session_view_configuration();
    config.search = "project:cloud updated:>=2026-10-08".into();
    config.grouping = 1;
    config.sort.column = LocalSessionSortColumn::Session;
    config.sort.ascending = true;
    let mut layout = config.layout();
    layout.set_width(SessionColumn::Session, 640);
    config.columns = layout.value();
    config.show_hidden = true;
    let mut views = SavedSessionViews::default();
    views.save("Default", config.clone(), true).unwrap();
    case.app.store_saved_session_views(&views).unwrap();
    case.sign_in();
    assert_eq!(case.app.session_view_configuration(), config);
}

// Exercise the window capture controller with coordinates on a non-focusable
// transcript background. Unlike grab_focus(), this preserves the entry focus.
fn click_outside_title(case: &Case) {
    let window = case.app.window();
    let shell = case.app.shell().unwrap();
    let body = &shell.pages.chat.thread.view;
    let point = body
        .compute_point(
            window,
            &gtk::graphene::Point::new((body.width() - 20) as f32, (body.height() - 20) as f32),
        )
        .unwrap();
    let picked = window
        .pick(point.x() as f64, point.y() as f64, gtk::PickFlags::DEFAULT)
        .unwrap();
    assert!(!picked.is_ancestor(&shell.pages.sessions.transcript.title_group));
    let controllers = window.observe_controllers();
    let clicks: Vec<_> = (0..controllers.n_items())
        .filter_map(|i| controllers.item(i))
        .filter_map(|object| object.downcast::<gtk::GestureClick>().ok())
        .filter(|click| click.name().as_deref() == Some("session-title-click-away"))
        .collect();
    assert_eq!(
        clicks.len(),
        1,
        "Only the mapped session owns a click-away observer"
    );
    clicks[0].emit_by_name::<()>(
        "pressed",
        &[&1i32, &(point.x() as f64), &(point.y() as f64)],
    );
}

fn render_title_header(case: &Case, name: &str) {
    if let Ok(dir) = std::env::var("TITLE_RENDER_DIR") {
        std::fs::create_dir_all(&dir).unwrap();
        let paintable = gtk::WidgetPaintable::new(Some(case.app.window()));
        let snapshot = gtk::Snapshot::new();
        paintable.snapshot(
            &snapshot,
            case.app.window().width() as f64,
            case.app.window().height() as f64,
        );
        let node = snapshot.to_node().unwrap();
        case.app
            .window()
            .renderer()
            .unwrap()
            .render_texture(&node, None)
            .save_to_png(std::path::Path::new(&dir).join(format!("title-gtk-{name}.png")))
            .unwrap();
    }
}

fn sessions_title_edits_use_saved_brief_and_rollback(runtime: &tokio::runtime::Runtime) {
    let case = Case::new(runtime);
    case.core.answer(
        "sessions.title.capability",
        json!({"supported": true, "reason": null}),
    );
    case.core.answer("sessions.overview.get", Answer::with(|params| async move {
        Ok(json!({"sessionId": params["session_id"], "requests": [], "analyses": [{
            "id": "brief", "sessionId": params["session_id"], "sourceProvider": "codex", "status": "completed",
            "result": {"brief": {"title": "Generated title", "description": "Session summary"}}, "error": null
        }]}))
    }));
    let held = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    case.core.answer(
        "sessions.title.set",
        held_answer(held, release.clone(), json!({"title": "Generated title"})),
    );
    case.sign_in();
    case.app.show_window();
    case.answer(
        "sessions.transcript",
        json!({"entries": [], "next_cursor": null}),
    );
    case.open_chat("codex:one");
    case.app.show_window();
    case.pump(|case| {
        case.app.with_state(|state| {
            state
                .session_titles
                .get("codex:one")
                .is_some_and(|edit| edit.supported == Some(true))
        })
    });
    case.settle();
    let shell = case.app.shell().unwrap();
    let root = &shell.pages.sessions.transcript.title_group;
    named::<gtk::Button>(root, "rename-session codex:one")
        .remove(0)
        .emit_clicked();
    case.pump(|case| {
        case.called("sessions.title.capability")
            .iter()
            .any(|params| params["session_id"] == "one")
            && case.app.with_state(|state| {
                state
                    .title_overviews
                    .get("codex:one")
                    .is_some_and(|brief| brief.title == "Generated title")
            })
    });
    case.settle();
    let entry = named::<gtk::Entry>(root, "session-title-entry codex:one").remove(0);
    assert_eq!(entry.text(), "Fix login");
    named::<gtk::Button>(root, "generated-session-title codex:one")
        .remove(0)
        .emit_clicked();
    assert_eq!(entry.text(), "Generated title");
    assert!(
        case.called("sessions.title.set").is_empty(),
        "Loading a suggestion does not save it"
    );
    assert!(
        case.called("sessions.overview.request").is_empty(),
        "Preloading never generates a new summary"
    );
    entry.emit_activate();
    case.pump(|case| case.called("sessions.title.set").len() == 1);
    assert!(
        labels(root).contains(&"Generated title".to_owned()),
        "Title changes before the core responds"
    );
    assert_eq!(
        case.called("sessions.title.set")[0],
        json!({"source": "codex", "session_id": "one", "title": "Generated title"})
    );
    case.app.set_session_search("Generated title");
    case.settle();
    assert_eq!(
        case.app
            .session_rows()
            .iter()
            .map(|row| row.key())
            .collect::<Vec<_>>(),
        ["codex:one"],
        "Search sees the optimistic title"
    );
    case.app.set_session_search("");
    case.settle();
    case.app.refresh_local();
    case.app.refresh_uploader(true);
    case.settle();
    assert!(
        labels(root).contains(&"Generated title".to_owned()),
        "Stale refresh cannot undo optimistic title"
    );
    release.notify_one();
    case.pump(|case| {
        case.app
            .with_state(|state| !state.session_titles["codex:one"].pending)
    });
    case.settle();
    case.core.answer(
        "sessions.title.set",
        Answer::with(|_| async { Err(RpcError::invalid_params("Rename failed")) }),
    );
    named::<gtk::Button>(root, "rename-session codex:one")
        .remove(0)
        .emit_clicked();
    let entry = named::<gtk::Entry>(root, "session-title-entry codex:one").remove(0);
    entry.set_text("Rejected title");
    entry.emit_activate();
    case.pump(|case| {
        case.app.with_state(|state| {
            state.session_titles["codex:one"].error.as_deref() == Some("Rename failed")
        })
    });
    let entry = named::<gtk::Entry>(root, "session-title-entry codex:one").remove(0);
    assert_eq!(
        entry.text(),
        "Rejected title",
        "Failed edits remain available to retry"
    );
    case.settle();
    click_outside_title(&case);
    case.settle();
    assert_eq!(
        case.called("sessions.title.set").len(),
        2,
        "Click-away never retries a rejected draft"
    );
    case.app.update_state(|state| {
        state.title_overviews.get_mut("codex:one").unwrap().title = "Corrected suggestion".into();
    });
    case.answer(
        "sessions.title.set",
        Answer::with(|params| async move { Ok(json!({"title": params["title"]})) }),
    );
    named::<gtk::Button>(root, "generated-session-title codex:one")[0].emit_clicked();
    assert_eq!(entry.text(), "Corrected suggestion");
    assert!(case
        .app
        .with_state(|state| state.session_titles["codex:one"].error.is_none()));
    click_outside_title(&case);
    case.pump(|case| case.called("sessions.title.set").len() == 3);
    case.settle();
    assert!(!entry.is_mapped());
    assert_eq!(
        case.app.page(),
        Page::Chat,
        "Editor clicks must stay in the conversation"
    );
}

fn sessions_title_unsupported_never_writes(runtime: &tokio::runtime::Runtime) {
    let case = Case::new(runtime);
    case.core.answer(
        "sessions.title.capability",
        json!({"supported": false, "reason": "This harness does not support renaming sessions."}),
    );
    case.sign_in();
    case.app.show_window();
    case.answer(
        "sessions.transcript",
        json!({"entries": [], "next_cursor": null}),
    );
    case.open_chat("codex:one");
    case.settle();
    let shell = case.app.shell().unwrap();
    let root = &shell.pages.sessions.transcript.title_group;
    named::<gtk::Button>(root, "rename-session codex:one")
        .remove(0)
        .emit_clicked();
    case.pump(|case| {
        case.app.with_state(|state| {
            state
                .session_titles
                .get("codex:one")
                .is_some_and(|edit| edit.supported == Some(false))
        })
    });
    let pencil = named::<gtk::Button>(root, "rename-session codex:one").remove(0);
    assert!(!pencil.is_sensitive());
    assert_eq!(
        pencil.tooltip_text().as_deref(),
        Some("This harness does not support renaming sessions.")
    );
    assert!(case
        .app
        .with_state(|state| state.session_titles["codex:one"].draft.is_none()));
    case.settle();
    assert!(case.called("sessions.title.set").is_empty());
}

fn sessions_title_reconnect_retires_pending_work(runtime: &tokio::runtime::Runtime) {
    let case = Case::new(runtime);
    case.answer(
        "sessions.title.capability",
        json!({"supported": true, "reason": null}),
    );
    let old_overviews = Arc::new(Notify::new());
    let release = old_overviews.clone();
    case.answer(
        "sessions.overview.get",
        Answer::with(move |params| {
            let release = release.clone();
            async move {
                release.notified().await;
                Ok(json!({"sessionId": params["session_id"], "requests": [], "analyses": []}))
            }
        }),
    );
    let save_release = Arc::new(Notify::new());
    case.answer(
        "sessions.title.set",
        held_answer(
            Arc::new(Notify::new()),
            save_release.clone(),
            json!({"title": "Uncertain rename"}),
        ),
    );
    case.sign_in();
    case.app.show_window();
    case.answer(
        "sessions.transcript",
        json!({"entries": [], "next_cursor": null}),
    );
    case.open_chat("codex:one");
    case.app.show_window();
    case.pump(|case| {
        case.app.with_state(|state| {
            state
                .session_titles
                .get("codex:one")
                .is_some_and(|edit| edit.supported == Some(true))
        })
    });
    case.settle();
    let shell = case.app.shell().unwrap();
    let root = &shell.pages.sessions.transcript.title_group;
    named::<gtk::Button>(root, "rename-session codex:one")[0].emit_clicked();
    let entry = named::<gtk::Entry>(root, "session-title-entry codex:one").remove(0);
    entry.set_text("Uncertain rename");
    entry.emit_activate();
    case.pump(|case| {
        !case.called("sessions.title.set").is_empty()
            && !case.called("sessions.overview.get").is_empty()
    });
    case.app.on_connection(false, Some("Restarting".into()));
    case.app.with_state(|state| {
        let edit = &state.session_titles["codex:one"];
        assert!(!edit.pending && !edit.checking);
        assert_eq!(edit.draft.as_deref(), Some("Uncertain rename"));
        assert!(edit.error.is_some());
        assert_eq!(edit.supported, None);
        assert!(state.loading_title_overviews.is_empty());
        assert!(state.title_overviews.is_empty());
        assert!(state.title_overview_reads.is_empty());
    });
    save_release.notify_one();
    old_overviews.notify_waiters();
    case.settle();
    assert!(
        case.app
            .with_state(|state| state.session_titles["codex:one"].optimistic.is_none()),
        "the old view's response must be dropped"
    );
    let reads = case.called("sessions.overview.get").len();
    let capabilities = case.called("sessions.title.capability").len();
    case.answer(
        "sessions.overview.get",
        Answer::with(|params| async move {
            Ok(json!({"sessionId": params["session_id"], "requests": [], "analyses": []}))
        }),
    );
    case.answer("sessions.title.set", json!({"title": "Retried rename"}));
    case.app.on_connection(true, None);
    case.pump(|case| {
        case.called("sessions.overview.get").len() > reads
            && case.called("sessions.title.capability").len() > capabilities
            && case.app.with_state(|state| {
                state
                    .session_titles
                    .get("codex:one")
                    .is_some_and(|edit| edit.supported == Some(true))
            })
    });
    let entry = named::<gtk::Entry>(root, "session-title-entry codex:one").remove(0);
    assert_eq!(entry.text(), "Uncertain rename");
    entry.set_text("Retried rename");
    entry.emit_activate();
    case.pump(|case| {
        case.called("sessions.title.set").len() == 2
            && case
                .app
                .with_state(|state| !state.session_titles["codex:one"].pending)
    });
}

fn sessions_title_transcript_reopens_with_current_native_title(runtime: &tokio::runtime::Runtime) {
    let case = Case::new(runtime);
    case.answer(
        "sessions.title.capability",
        json!({"supported": true, "reason": null}),
    );
    case.answer("sessions.title.set", json!({"title": "Accepted title"}));
    case.answer(
        "sessions.transcript",
        json!({"entries": [], "next_cursor": null}),
    );
    case.sign_in();
    case.app.show_window();
    case.answer(
        "sessions.transcript",
        json!({"entries": [], "next_cursor": null}),
    );
    case.open_chat("codex:one");
    case.app.show_window();
    case.pump(|case| {
        case.app.with_state(|state| {
            state
                .session_titles
                .get("codex:one")
                .is_some_and(|edit| edit.supported == Some(true))
        })
    });
    case.settle();
    let shell = case.app.shell().unwrap();
    let page = &shell.pages.sessions;
    case.settle();
    let heading = &page.transcript.title_group;
    named::<gtk::Button>(heading, "rename-session codex:one")[0].emit_clicked();
    let entry = named::<gtk::Entry>(heading, "session-title-entry codex:one").remove(0);
    assert_eq!(entry.text(), "Fix login");
    entry.set_text("Accepted title");
    let mut catalog = sessions();
    catalog["sessions"][0]["title"] = json!("Accepted title");
    case.answer("uploader.sessions.list", catalog.clone());
    entry.emit_activate();
    case.pump(|case| {
        case.app.with_state(|state| {
            state
                .sessions
                .iter()
                .any(|row| row.session_id == "one" && row.title == "Accepted title")
                && state.session_titles["codex:one"].optimistic.is_none()
                && !state.session_titles["codex:one"].pending
        })
    });
    named::<gtk::Button>(heading, "rename-session codex:one")[0].emit_clicked();
    assert_eq!(
        entry.text(),
        "Accepted title",
        "the retained transcript cell must not restore its original captured title"
    );
    named::<gtk::Button>(heading, "cancel-session-title codex:one")[0].emit_clicked();
    catalog["sessions"][0]["title"] = json!("Renamed in native app");
    case.answer("uploader.sessions.list", catalog);
    case.app.refresh_uploader(true);
    case.pump(|_| labels(heading).contains(&"Renamed in native app".to_owned()));
    named::<gtk::Button>(heading, "rename-session codex:one")[0].emit_clicked();
    assert_eq!(entry.text(), "Renamed in native app");
}

fn sessions_title_blur_debounce_and_noop(runtime: &tokio::runtime::Runtime) {
    let case = Case::new(runtime);
    case.answer(
        "sessions.title.capability",
        json!({"supported": true, "reason": null}),
    );
    case.answer(
        "sessions.transcript",
        json!({"entries": [], "next_cursor": null}),
    );
    case.answer(
        "sessions.title.set",
        Answer::with(|params| async move { Ok(json!({"title": params["title"]})) }),
    );
    case.answer("sessions.overview.get", Answer::with(|params| async move {
        Ok(json!({"sessionId": params["session_id"], "requests": [], "analyses": [{"id": "brief", "sessionId": params["session_id"], "sourceProvider": "codex", "status": "completed", "result": {"brief": {"title": "Fix login", "description": "Session summary"}}, "error": null}]}))
    }));
    case.sign_in();
    case.app.show_window();
    case.settle();
    let shell = case.app.shell().unwrap();
    let page = &shell.pages.sessions;
    assert!(case.called("sessions.title.capability").is_empty());
    assert!(case.called("sessions.overview.get").is_empty());
    case.open_chat("codex:one");
    case.pump(|case| {
        case.app.with_state(|state| {
            state
                .session_titles
                .get("codex:one")
                .is_some_and(|edit| edit.supported == Some(true))
                && state
                    .title_overviews
                    .get("codex:one")
                    .is_some_and(|overview| overview.title == "Fix login")
        })
    });
    let heading = &page.transcript.title_group;
    let rename = named::<gtk::Button>(heading, "rename-session codex:one").remove(0);
    let entry = named::<gtk::Entry>(heading, "session-title-entry codex:one").remove(0);
    let done = named::<gtk::Button>(heading, "save-session-title codex:one").remove(0);
    let cancel = named::<gtk::Button>(heading, "cancel-session-title codex:one").remove(0);
    let auto = named::<gtk::Button>(heading, "generated-session-title codex:one").remove(0);
    case.pump(|_| rename.is_mapped() && rename.width() > 0);
    let title = widgets::<gtk::Label>(heading)
        .into_iter()
        .find(|label| label.has_css_class("session-header-title"))
        .unwrap();
    let title_bounds = title.compute_bounds(heading).unwrap();
    let rename_bounds = rename.compute_bounds(heading).unwrap();
    let (ink, _) = title.layout().pixel_extents();
    let (layout_x, _) = title.layout_offsets();
    let title_end = title_bounds.x() + (layout_x + ink.x() + ink.width()) as f32;
    assert!(
        rename_bounds.x() - title_end < 32.0,
        "Rename stays beside the visible title, not at the far edge of the header"
    );
    assert!(labels(&rename).contains(&"Rename title".into()));
    for draft in ["Fix login", "   "] {
        rename.emit_clicked();
        entry.set_text(draft);
        done.emit_clicked();
        assert!(
            rename.is_focus(),
            "Explicit no-op save restores Rename focus"
        );
    }
    rename.emit_clicked();
    auto.emit_clicked();
    done.emit_clicked();
    assert!(case.called("sessions.title.set").is_empty());
    rename.emit_clicked();
    case.settle();
    let reads = case.called("sessions.overview.get").len();
    let capabilities = case.called("sessions.title.capability").len();
    entry.set_text("Typing");
    entry.set_text("Typing a new title");
    page.transcript.refresh.grab_focus();
    let until = Instant::now() + Duration::from_millis(50);
    while Instant::now() < until {
        dispatch_one();
    }
    entry.grab_focus();
    case.settle();
    assert!(
        case.called("sessions.title.set").is_empty(),
        "Focus return cancels delayed save"
    );
    done.grab_focus();
    case.settle();
    assert!(
        case.called("sessions.title.set").is_empty(),
        "Toolbar focus stays inside the editor"
    );
    auto.emit_clicked();
    assert_eq!(entry.text(), "Fix login");
    assert_eq!(case.called("sessions.overview.get").len(), reads);
    assert_eq!(case.called("sessions.title.capability").len(), capabilities);
    cancel.emit_clicked();
    case.settle();
    assert!(rename.is_focus(), "Cancel restores Rename focus");
    assert!(case.called("sessions.title.set").is_empty());
    rename.emit_clicked();
    case.settle();
    entry.set_text("Escape discards this draft");
    let editor = descendants(heading.upcast_ref())
        .into_iter()
        .find(|widget| widget.has_css_class("session-title-cell"))
        .unwrap();
    let controllers = editor.observe_controllers();
    let keyboard = (0..controllers.n_items())
        .filter_map(|i| controllers.item(i))
        .find_map(|controller| controller.downcast::<gtk::EventControllerKey>().ok())
        .unwrap();
    assert!(keyboard.emit_by_name::<bool>(
        "key-pressed",
        &[
            &gtk::gdk::Key::Escape,
            &0u32,
            &gtk::gdk::ModifierType::empty()
        ]
    ));
    case.settle();
    assert!(rename.is_focus(), "Escape restores Rename focus");
    assert!(case.called("sessions.title.set").is_empty());
    rename.emit_clicked();
    entry.set_text("Committed by leaving");
    entry.grab_focus();
    case.settle();
    page.transcript.refresh.grab_focus();
    case.pump(|case| case.called("sessions.title.set").len() == 1);
    case.settle();
    assert!(
        page.transcript.refresh.is_focus(),
        "Blur save preserves outside focus"
    );
    rename.emit_clicked();
    entry.set_text("Must not save on navigation");
    entry.grab_focus();
    case.settle();
    case.app.shell().unwrap().sessions_button.emit_clicked();
    case.settle();
    assert_eq!(case.called("sessions.title.set").len(), 1);
    case.open_chat("codex:one");
    case.settle();
    let cancel = named::<gtk::Button>(heading, "cancel-session-title codex:one").remove(0);
    cancel.emit_clicked();
    for (name, appearance) in [("light", Appearance::Light), ("dark", Appearance::Dark)] {
        case.app.set_appearance(appearance);
        case.settle();
        render_title_header(&case, &format!("{name}-resting"));
        named::<gtk::Button>(heading, "rename-session codex:one")[0].emit_clicked();
        case.settle();
        assert_eq!(shell.header.height(), 40);
        let field = named::<gtk::Entry>(heading, "session-title-entry codex:one").remove(0);
        assert!(field.has_css_class("session-title-entry"));
        render_title_header(&case, name);
        cancel.emit_clicked();
    }
}

// Optimistic Settings controls: the change shows at once, with a spinner
// beside it, and falls back when the core refuses.

/// The switch on the row titled `title`, with whether its spinner shows.
pub(super) fn settings_switch(case: &Case, title: &str) -> (gtk::Switch, bool) {
    let mut found = Vec::new();
    walk(
        case.app.shell().unwrap().settings.column.upcast_ref(),
        &mut |widget| {
            if let Some(switch) = widget.downcast_ref::<gtk::Switch>() {
                let holder = switch.parent().expect("a switch sits in its holder");
                let row = holder.parent().expect("the holder sits on its row");
                if labels(&row).contains(&title.to_string()) {
                    let mut spinning = false;
                    walk(&holder, &mut |widget| {
                        if widget.downcast_ref::<gtk::Spinner>().is_some() {
                            spinning = true;
                        }
                    });
                    found.push((switch.clone(), spinning));
                }
            }
        },
    );
    assert_eq!(found.len(), 1, "one switch titled {title}");
    found.remove(0)
}

fn a_settings_switch_holds_its_position_until_the_core_refuses(runtime: &tokio::runtime::Runtime) {
    const TITLE: &str = "Let sessions put themselves on the relay";
    let release = Arc::new(Notify::new());
    let gate = release.clone();
    let case = Case::with(runtime, |core| {
        core.answer(
            "settings.set",
            Answer::with(move |_| {
                let gate = gate.clone();
                async move {
                    gate.notified().await;
                    Err(RpcError::new(
                        ErrorKind::Refused,
                        "settings.json cannot be written",
                    ))
                }
            }),
        );
    });
    case.sign_in();
    case.app.go(Page::Settings(Pane::Relay));
    let (switch, spinning) = settings_switch(&case, TITLE);
    assert!(switch.is_active(), "on in the fixture");
    assert!(!spinning);
    switch.set_active(false);
    case.pump(|case| !case.called("settings.set").is_empty());
    assert_eq!(
        case.called("settings.set")[0],
        json!({"allow_self_registration": false})
    );
    // The row is drawn again off, spinning, from the pending change.
    case.pump(|case| matches!(settings_switch(case, TITLE), (switch, true) if !switch.is_active()));
    assert!(case.app.with_state(|state| {
        state.setting_pending("allow_self_registration")
            && state
                .settings
                .as_ref()
                .is_some_and(|s| !s.allow_self_registration)
            && state
                .confirmed_settings
                .as_ref()
                .is_some_and(|s| s.allow_self_registration)
    }));
    release.notify_one();
    // Refused: the switch falls back and the pane says why.
    case.pump(|case| {
        case.settings_labels()
            .contains(&"settings.json cannot be written".to_string())
    });
    let (switch, spinning) = settings_switch(&case, TITLE);
    assert!(switch.is_active());
    assert!(!spinning);
    assert!(case.app.with_state(|state| {
        state.pending_settings.is_empty()
            && state
                .settings
                .as_ref()
                .is_some_and(|s| s.allow_self_registration)
    }));
}

fn the_sharing_policy_asked_for_is_selected_at_once(runtime: &tokio::runtime::Runtime) {
    let release = Arc::new(Notify::new());
    let gate = release.clone();
    let case = Case::with(runtime, |core| {
        core.answer(
            "uploader.sharing.set",
            Answer::with(move |_| {
                let gate = gate.clone();
                async move {
                    gate.notified().await;
                    Err(RpcError::new(
                        ErrorKind::Internal,
                        "The uploader is restarting.",
                    ))
                }
            }),
        );
    });
    case.sign_in();
    case.app.go(Page::Settings(Pane::Sharing));
    let selected = |case: &Case| {
        let mut rows = Vec::new();
        walk(
            case.app.shell().unwrap().settings.column.upcast_ref(),
            &mut |widget| {
                if widget.has_css_class("policy-row") && widget.has_css_class("selected") {
                    rows.push(labels(widget)[0].clone());
                }
            },
        );
        rows
    };
    let spinners = |case: &Case| {
        let mut count = 0;
        walk(
            case.app.shell().unwrap().settings.column.upcast_ref(),
            &mut |widget| {
                if widget.has_css_class("policy-row") {
                    walk(widget, &mut |inner| {
                        if inner.downcast_ref::<gtk::Spinner>().is_some() {
                            count += 1;
                        }
                    });
                }
            },
        );
        count
    };
    assert_eq!(
        selected(&case),
        vec![agent_relay_app::models::sharing_row_title(SharingMode::Selected).to_string()]
    );
    case.app.change_sharing(SharingMode::All);
    case.pump(|case| !case.called("uploader.sharing.set").is_empty());
    // Selected and spinning at once; every row stays clickable.
    assert_eq!(selected(&case), vec![agent_relay_app::models::sharing_row_title(SharingMode::All).to_string()]);
    assert_eq!(spinners(&case), 1);
    assert!(case
        .app
        .with_state(|state| state.sharing_mode() == Some(SharingMode::All)));
    let mut sensitive = true;
    walk(
        case.app.shell().unwrap().settings.column.upcast_ref(),
        &mut |widget| {
            if widget.has_css_class("policy-row") && !widget.is_sensitive() {
                sensitive = false;
            }
        },
    );
    assert!(sensitive);
    release.notify_one();
    // Refused: the confirmed policy comes back, with why.
    case.pump(|case| {
        case.settings_labels()
            .contains(&"The uploader is restarting.".to_string())
    });
    assert_eq!(
        selected(&case),
        vec![agent_relay_app::models::sharing_row_title(SharingMode::Selected).to_string()]
    );
    assert_eq!(spinners(&case), 0);
    assert!(case
        .app
        .with_state(|state| !state.sharing_mode_wanted.is_pending()));
}

fn an_upload_policy_the_organization_sets_replaces_the_rows(runtime: &tokio::runtime::Runtime) {
    const MANAGED: &str = "Managed by your organization.";
    let mut enforced = uploader();
    enforced["sharing_mode"] = json!("all");
    enforced["enforced_settings"] = json!({"sharing_mode": "all"});
    let case = Case::with(runtime, |core| {
        core.answer(
            "uploader.status",
            check::<agent_relay_desktop_core::contract::method::UploaderStatus>(enforced),
        );
    });
    case.sign_in();
    case.app.go(Page::Settings(Pane::Sharing));
    case.pump(|case| case.settings_labels().contains(&MANAGED.to_string()));
    let labels = case.settings_labels();
    assert!(labels.contains(&"Upload sessions".to_string()));
    assert!(labels.contains(&agent_relay_app::models::sharing_row_title(SharingMode::All).to_string()));
    assert!(labels.contains(&agent_relay_app::models::sharing_row_note(SharingMode::All).to_string()));
    // The disclosure names the organization's policy, not the person's.
    assert!(labels.contains(&agent_relay_app::models::sharing_disclosure_copy::TITLE.to_string()));
    assert!(
        labels.contains(&agent_relay_app::models::settings_disclosure_policy(
            Some(SharingMode::All),
            SharingMode::All,
            false
        ))
    );
    // The other modes are not offered: the rows are removed, not locked.
    assert!(!labels.contains(&agent_relay_app::models::sharing_row_title(SharingMode::Selected).to_string()));
    let (mut rows, mut enforced_rows) = (0, 0);
    walk(
        case.app.shell().unwrap().settings.column.upcast_ref(),
        &mut |widget| {
            rows += usize::from(widget.has_css_class("policy-row"));
            enforced_rows += usize::from(widget.has_css_class("enforced-policy-row"));
        },
    );
    assert_eq!((rows, enforced_rows), (0, 1));
}

fn uploads_waiting_for_the_organization_policy_lock_the_rows(runtime: &tokio::runtime::Runtime) {
    const WITHHELD: &str = "Uploads wait until your organization's upload policy can be checked.";
    const MANAGED: &str = "Managed by your organization.";
    let mut withheld = uploader();
    withheld["uploads_withheld"] = json!(true);
    let case = Case::with(runtime, |core| {
        core.answer(
            "uploader.status",
            check::<agent_relay_desktop_core::contract::method::UploaderStatus>(withheld),
        );
    });
    case.sign_in();
    case.app.go(Page::Settings(Pane::Sharing));
    case.pump(|case| case.settings_labels().contains(&WITHHELD.to_string()));
    assert!(!case.settings_labels().contains(&MANAGED.to_string()));
    let mut rows = Vec::new();
    walk(
        case.app.shell().unwrap().settings.column.upcast_ref(),
        &mut |widget| {
            if widget.has_css_class("policy-row") {
                rows.push(widget.is_sensitive());
            }
        },
    );
    assert_eq!(rows.len(), 3);
    assert!(rows.iter().all(|sensitive| !sensitive));
    // The disclosure is under More, after the rows, and names the person's
    // policy.
    let labels = case.settings_labels();
    let disclosure = labels
        .iter()
        .position(|label| label == agent_relay_app::models::sharing_disclosure_copy::TITLE)
        .expect("the sharing disclosure");
    let first_row = labels
        .iter()
        .position(|label| label == agent_relay_app::models::sharing_row_title(SharingMode::Selected))
        .expect("the first upload policy row");
    assert!(first_row < disclosure, "More, with the disclosure, follows the rows");
    for (title, detail) in agent_relay_app::models::sharing_disclosure_copy::points(
        &agent_relay_app::models::settings_disclosure_policy(None, SharingMode::Selected, false),
    ) {
        assert!(labels.contains(&title.to_string()), "{title} is missing");
        assert!(labels.contains(&detail), "{title}'s detail is missing");
    }
}

fn claude_delivery_refusal_survives_reconciliation_until_explicit_refresh(
    runtime: &tokio::runtime::Runtime,
) {
    const ERROR: &str = "Could not save message approvals.";
    let case = Case::with(runtime, |core| tools::answers(core, true));
    case.sign_in();
    tools::open_claude(&case);
    case.pump(|case| case.app.with_state(|state| state.claude_delivery.is_some()));
    case.settle();
    let disclosure = widgets::<gtk::Expander>(&case.app.shell().unwrap().settings.column)
        .into_iter()
        .find(|expander| expander.label().as_deref() == Some("Claude Code message approvals"))
        .expect("the approvals disclosure");
    disclosure.set_expanded(true);
    case.app.render_settings();
    let release = Arc::new(Notify::new());
    let held = Arc::new(Notify::new());
    let mut refreshed = claude_delivery();
    refreshed["sessions"][0]["title"] = json!("Reconciled approvals");
    case.answer(
        "claude_delivery.status",
        held_answer(held, release.clone(), refreshed),
    );
    case.answer(
        "claude_delivery.restrict",
        fail(ErrorKind::StoreFailed, ERROR),
    );
    let restriction = widgets::<gtk::CheckButton>(&case.app.shell().unwrap().settings.column)
        .into_iter()
        .find(|check| check.label().as_deref() == Some("Only allowed members may deliver directly"))
        .expect("the approvals restriction");
    assert!(restriction.is_active());
    restriction.set_active(false);
    case.pump(|case| {
        case.app
            .with_state(|state| state.claude_delivery_error.as_deref() == Some(ERROR))
    });
    release.notify_one();
    case.pump(|case| {
        case.app.with_state(|state| {
            state
                .claude_delivery
                .as_ref()
                .is_some_and(|status| status.sessions[0].title == "Reconciled approvals")
        })
    });
    assert_eq!(
        case.app
            .with_state(|state| state.claude_delivery_error.clone())
            .as_deref(),
        Some(ERROR)
    );
    assert!(case.settings_labels().contains(&ERROR.to_string()));
    let mut explicit = claude_delivery();
    explicit["sessions"][0]["title"] = json!("Explicitly refreshed approvals");
    case.answer(
        "claude_delivery.status",
        check::<method::ClaudeDeliveryStatus>(explicit),
    );
    case.app.refresh_claude_delivery();
    case.pump(|case| {
        case.app.with_state(|state| {
            state
                .claude_delivery
                .as_ref()
                .is_some_and(|status| status.sessions[0].title == "Explicitly refreshed approvals")
        })
    });
    assert!(case
        .app
        .with_state(|state| state.claude_delivery_error.is_none()));
}

fn claude_delivery_refusal_survives_a_failed_reconciliation_read(
    runtime: &tokio::runtime::Runtime,
) {
    const ERROR: &str = "Could not save message approvals.";
    let case = Case::with(runtime, |core| tools::answers(core, true));
    case.sign_in();
    tools::open_claude(&case);
    case.pump(|case| case.app.with_state(|state| state.claude_delivery.is_some()));
    case.settle();
    let disclosure = widgets::<gtk::Expander>(&case.app.shell().unwrap().settings.column)
        .into_iter()
        .find(|expander| expander.label().as_deref() == Some("Claude Code message approvals"))
        .expect("the approvals disclosure");
    disclosure.set_expanded(true);
    case.app.render_settings();
    let release_read = Arc::new(Notify::new());
    let gate = release_read.clone();
    case.answer(
        "claude_delivery.status",
        Answer::with(move |_| {
            let gate = gate.clone();
            async move {
                gate.notified().await;
                Err(RpcError::new(
                    ErrorKind::StoreFailed,
                    "Could not read approvals.",
                ))
            }
        }),
    );
    case.answer(
        "claude_delivery.restrict",
        fail(ErrorKind::StoreFailed, ERROR),
    );
    let restriction = widgets::<gtk::CheckButton>(&case.app.shell().unwrap().settings.column)
        .into_iter()
        .find(|check| check.label().as_deref() == Some("Only allowed members may deliver directly"))
        .expect("the approvals restriction");
    let reads_before = case.called("claude_delivery.status").len();
    restriction.set_active(false);
    case.pump(|case| {
        case.app
            .with_state(|state| state.claude_delivery_error.as_deref() == Some(ERROR))
            && case.called("claude_delivery.status").len() > reads_before
    });
    // Queue an explicit refresh behind reconciliation. Its arrival proves the
    // failed read's callback has run, while its held answer cannot clear errors.
    let explicit_release = Arc::new(Notify::new());
    let mut explicit = claude_delivery();
    explicit["sessions"][0]["title"] = json!("Explicit approvals after read failure");
    case.answer(
        "claude_delivery.status",
        held_answer(Arc::new(Notify::new()), explicit_release.clone(), explicit),
    );
    case.app.refresh_claude_delivery();
    release_read.notify_one();
    case.pump(|case| case.called("claude_delivery.status").len() > reads_before + 1);
    assert_eq!(
        case.app
            .with_state(|state| state.claude_delivery_error.clone())
            .as_deref(),
        Some(ERROR)
    );
    assert!(case.settings_labels().contains(&ERROR.to_string()));
    explicit_release.notify_one();
    case.pump(|case| {
        case.app.with_state(|state| {
            state.claude_delivery.as_ref().is_some_and(|status| {
                status.sessions[0].title == "Explicit approvals after read failure"
            })
        })
    });
    assert!(case
        .app
        .with_state(|state| state.claude_delivery_error.is_none()));
}

/// A session opened from Your machines belongs to the person and workspace
/// it was opened for: after switching workspace, the same machine row shows
/// its agents, never the last workspace's transcript. The Mac's
/// `MachinePage` starts over the same way.
fn a_remote_session_never_shows_for_another_workspace(runtime: &tokio::runtime::Runtime) {
    use agent_relay_app::models::{MACHINE_OPEN_SESSION, REMOTE_BACK};
    // The machine page's button that opens `remote`'s session.
    let opens = |root: &gtk::Box| -> Vec<gtk::Button> {
        widgets::<gtk::Button>(root)
            .into_iter()
            .filter(|button| {
                button.tooltip_text().as_deref() == Some(MACHINE_OPEN_SESSION)
                    && labels(button).iter().any(|label| label == "remote")
            })
            .collect()
    };
    let case = Case::new(runtime);
    case.sign_in_home();
    case.pump(|case| case.app.with_state(|state| !state.roster.is_empty()));
    case.app
        .update_state(|state| state.workspace.machine = Some("laptop".into()));
    case.app.go(Page::Machine);
    case.settle();
    let root = case.app.shell().unwrap().machine.root.clone();
    let open = opens(&root);
    assert_eq!(open.len(), 1, "{:?}", labels(&root));
    open[0].emit_clicked();
    case.settle();
    assert_eq!(buttons(&root, REMOTE_BACK).len(), 1, "{:?}", labels(&root));

    let mut other = workspace_snapshot();
    other["workspace"]["workspace_id"] = json!("rw-other");
    other["account"]["workspace_id"] = json!("rw-other");
    case.set_state(other);
    case.pump(|case| {
        case.app
            .with_state(|state| state.account().workspace_id.as_deref() == Some("rw-other"))
    });
    case.app.go(Page::Home);
    case.app
        .update_state(|state| state.workspace.machine = Some("laptop".into()));
    case.app.go(Page::Machine);
    case.settle();
    let root = case.app.shell().unwrap().machine.root.clone();
    assert!(
        buttons(&root, REMOTE_BACK).is_empty(),
        "{:?}",
        labels(&root)
    );
    assert_eq!(opens(&root).len(), 1);
}
