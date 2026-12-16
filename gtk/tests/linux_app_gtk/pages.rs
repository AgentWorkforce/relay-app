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
        .push(local_session("cursor-cli", id, "test, 1,2", true, Value::Null));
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
    assert_eq!(
        page.row_keys().iter().filter(|k| k.ends_with(id)).count(),
        1
    );
    let open: gtk::Button = named(&page.list, &format!("open-session {key}")).remove(0);
    open.emit_clicked();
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
    case.pump(|case| case.app.with_state(|state| {
        state.sessions.iter().any(|session| session.session_id == id && session.included)
            && state.busy_uploads.is_empty()
    }));
    assert!(page.transcript.save.is_active());
}

fn sessions_show_uploads_and_mutate_through_the_core(runtime: &tokio::runtime::Runtime) {
    let case = Case::new(runtime);
    case.sign_in();
    case.app.go(Page::Sessions);
    let shell = case.app.shell().unwrap();
    let page = &shell.pages.sessions;
    let badge = buttons(&shell.root, "Live Agents on Relay: 1")
        .into_iter()
        .next()
        .expect("live agents badge");
    for start_page in [Page::Sessions, Page::Settings(Pane::Account)] {
        case.app
            .set_session_search("title:NoSuchSession is:off-relay");
        case.app.go(start_page);
        badge.emit_clicked();
        case.settle();
        assert_eq!(case.app.with_state(|state| state.page), Page::Sessions);
        assert_eq!(
            case.app.with_state(|state| state.session_search.clone()),
            "is:active is:on-relay"
        );
        let shown = labels(&page.list);
        assert!(shown.contains(&"Web".into()));
        assert!(
            !shown.contains(&"Old".into()),
            "Offline registrations are not live agents"
        );
        assert!(!shown.contains(&"API work".into()));
        assert!(!shown.contains(&"Fix login".into()));
    }
    case.app.set_session_search("");
    case.settle();
    let keys = page.row_keys();
    assert_eq!(keys.len(), 5);
    assert!(keys.contains(&"codex:one".into()));
    assert!(keys.contains(&"claude:two".into()));
    assert!(keys.contains(&"codex:thread-1".into()));
    let relay: gtk::Button = named(&page.root, "receive-messages codex:thread-1").remove(0);
    assert!(relay.is_sensitive());
    assert_eq!(
        case.called("uploader.sessions.list")[0],
        json!({"limit": 500})
    );
    assert!(!page.progress.is_visible());
    let shown = labels(&page.list);
    for label in ["Fix login", "Docs"] {
        assert!(shown.contains(&label.to_string()), "{label} in {shown:?}");
    }
    let uploaded = page.row("codex:one").expect("uploaded session row");
    assert!(shown.contains(&"Uploaded".into()));
    assert!(!shown.contains(&"Not uploading".into()));
    let icon = descendants(uploaded.upcast_ref())
        .into_iter()
        .find(|widget| widget.has_css_class("session-status-icon"))
        .expect("compact status icon");
    assert_eq!(icon.width_request(), 28);
    assert!(named::<gtk::Switch>(&page.root, "upload-switch codex:one").is_empty());
    let select = named::<gtk::CheckButton>(&page.root, "select-session codex:one").remove(0);
    assert!(!select.is_active());
    assert!(named::<gtk::Button>(&page.root, "sort-session-Upload status").is_empty());
    assert_eq!(icon.tooltip_text().as_deref(), Some("Uploaded"));
    assert_eq!(icon.first_child().unwrap().opacity(), 0.8);
    let local = page.row("claude:two").unwrap();
    assert!(descendants(local.upcast_ref()).iter().any(|widget| widget
        .tooltip_text()
        .is_some_and(|text| text == "Local only")));
    // A redraw with nothing changed keeps the rows, and so the scroll
    // position and an open menu.
    let first = page.list.row_at_index(0);
    case.app.render_page();
    assert_eq!(page.list.row_at_index(0), first);
    // Selecting both offers each change for the rows it applies to.
    named::<gtk::CheckButton>(&page.root, "select-session codex:one")[0].set_active(true);
    named::<gtk::CheckButton>(&page.root, "select-session claude:two")[0].set_active(true);
    assert_eq!(page.list.selected_rows().len(), 2);
    let bar = labels(&page.selection_bar);
    for label in ["2 selected", "Messaging", "Upload", "Hide"] {
        assert!(bar.contains(&label.to_string()), "{label} in {bar:?}");
    }
    assert!(!bar.contains(&"Clear".to_string()));
    assert!(!bar.contains(&"Enable Messages".to_string()));
    let upload = named::<gtk::Switch>(&page.selection_bar, "bulk-upload").remove(0);
    assert!(
        !upload.is_active(),
        "Mixed upload states must display as off"
    );
    let mut all_uploaded = sessions();
    all_uploaded["sessions"][1]["included"] = json!(true);
    case.answer("uploader.sessions.list", all_uploaded);
    upload.emit_by_name::<bool>("state-set", &[&true]);
    case.pump(|case| !case.called("uploader.sessions.include").is_empty());
    assert_eq!(
        case.called("uploader.sessions.include")[0],
        json!({"session_keys": ["claude:two"]})
    );
    case.pump(|case| {
        case.app
            .with_state(|state| !state.busy && state.requesting.is_empty())
    });
    let upload = named::<gtk::Switch>(&page.selection_bar, "bulk-upload").remove(0);
    assert_eq!(
        case.app.with_state(|state| state.session_selection.len()),
        2,
        "Uploading must preserve the selection for the next toggle"
    );
    assert!(upload.is_active(), "Both selected rows now upload");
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
    upload.emit_by_name::<bool>("state-set", &[&false]);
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
    assert!(!named::<gtk::Switch>(&page.selection_bar, "bulk-upload")[0].is_active());
    assert_eq!(
        case.app.with_state(|state| state.session_selection.len()),
        2,
        "Deleting cloud copies preserves selection for the next toggle"
    );
    // When the organization withdraws deletion, a switch that could only
    // delete is removed, not disabled, and the bar says why; the menu no
    // longer offers to delete either.
    let mut withdrawn = uploader();
    withdrawn["enforced_settings"] = json!({"user_retroactive_delete": "false"});
    case.answer(
        "uploader.status",
        check::<agent_relay_desktop_core::contract::method::UploaderStatus>(withdrawn),
    );
    let mut all_uploaded = sessions();
    all_uploaded["sessions"][1]["included"] = json!(true);
    case.answer("uploader.sessions.list", all_uploaded);
    case.app.refresh_uploader(true);
    case.pump(|case| {
        case.app.with_state(|state| !state.can_delete_from_cloud())
            && labels(&page.selection_bar).contains(&"Managed by your organization.".to_string())
    });
    assert!(named::<gtk::Switch>(&page.selection_bar, "bulk-upload").is_empty());
    assert!(!labels(&page.selection_bar).contains(&"Upload".to_string()));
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
    let menu: gtk::MenuButton = named(&shell.header_search, "session-filters").remove(0);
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
    let filters: gtk::MenuButton =
        named(&case.app.shell().unwrap().header_search, "session-filters").remove(0);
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
    assert!(labels(&popover).contains(&"Harnesses".into()));
    assert!(labels(&popover).contains(&"Status".into()));
    assert!(labels(&popover).contains(&"Projects".into()));
    let before_keys = page.row_keys();
    let before_first_row = page.list.first_child();
    case.app.set_session_search("is:active harness:codex");
    assert_eq!(page.search.text(), "is:active harness:codex");
    assert_eq!(
        named::<gtk::Button>(
            &case.app.shell().unwrap().header_search,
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
        page.row_keys(),
        before_keys,
        "Editing must not synchronously filter the table"
    );
    assert_eq!(
        page.list.first_child(),
        before_first_row,
        "Keep the existing table during the editing turn"
    );
    case.app.set_session_search("harness:claude");
    case.app.set_session_search("harness:codex");
    assert_eq!(page.search.text(), "harness:codex");
    case.pump(|_| {
        !page.row_keys().is_empty() && page.row_keys().iter().all(|key| key.starts_with("codex:"))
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
    let current: gtk::MenuButton =
        named(&case.app.shell().unwrap().header_search, "session-filters").remove(0);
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
    assert_eq!(page.row_keys(), ["codex:thread-1"]);
    assert_eq!(page.count.text(), "2 sessions on this machine");
    let shell = case.app.shell().unwrap();
    assert_eq!(
        page.count.parent(),
        Some(shell.session_summary.clone().upcast())
    );
    assert!(
        page.error.parent().is_none(),
        "Errors are shown through status details"
    );
    case.app
        .update_state(|state| state.session_error = Some("History upgrade needs attention".into()));
    case.app.render_status_bar();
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
        &case.app.shell().unwrap().header_search,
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
    assert!(page.row_keys().contains(&"codex:thread-1".to_string()));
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
        &case.app.shell().unwrap().header_search,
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
            &case.app.shell().unwrap().header_search,
            "session-filter-chip-2"
        )
        .len()
            == 1,
        "Exclusions are removable chips too"
    );
    case.settle();
    let bar: gtk::Box = named(
        &case.app.shell().unwrap().header_search,
        "session-search-bar",
    )
    .remove(0);
    assert!(
        bar.width() > page.controls.width() * 7 / 10,
        "Search fills the space beside Group by"
    );
    assert!(
        bar.allocated_height() >= 44,
        "Search has generous vertical padding: content={}, allocated={}",
        bar.height(),
        bar.allocated_height()
    );
    let clicks = (0..bar.observe_controllers().n_items())
        .filter_map(|index| bar.observe_controllers().item(index))
        .find_map(|controller| controller.downcast::<gtk::GestureClick>().ok())
        .unwrap();
    let remove: gtk::Button = named(
        &case.app.shell().unwrap().header_search,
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
    named::<gtk::MenuButton>(&page.controls, "session-columns")[0].popup();
    let grouping: gtk::DropDown = named(&page.controls, "session-grouping").remove(0);
    grouping.set_selected(1);
    case.settle();
    assert_eq!(grouping.selected(), 1);
    case.app.set_session_search("title:NoSuchSession");
    case.settle();
    assert!(labels(&page.empty).contains(&"No sessions match these filters.".into()));
    buttons(&page.empty, "Clear search and filters")[0].emit_clicked();
    assert!(page.search.text().is_empty());
    case.settle();
    assert_eq!(page.row_keys().len(), 5);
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

fn sessions_message_orb_tracks_confirmed_availability(runtime: &tokio::runtime::Runtime) {
    let case = Case::new(runtime);
    case.sign_in();
    let shell = case.app.shell().unwrap();
    let page = &shell.pages.sessions;
    let control = || named::<gtk::Button>(&page.root, "receive-messages codex:thread-1").remove(0);
    let color = |class: &str| control().has_css_class(class);
    assert!(labels(&page.root).contains(&"Messages".into()));
    assert!(labels(&page.root).contains(&"Upload".into()));
    assert!(color("offline"));
    assert!(labels(&control()).contains(&"Off".into()));
    let release = Arc::new(Notify::new());
    case.answer(
        "agents.register",
        held_answer(
            Arc::new(Notify::new()),
            release.clone(),
            json!({"name":"api-work", "address":"api-work@desk", "already_registered":false}),
        ),
    );
    control().emit_clicked();
    assert!(color("connecting"));
    assert!(labels(&control()).contains(&"Connecting…".into()));
    assert!(control().is_sensitive(), "Connecting can be cancelled");
    case.pump(|case| case.called("agents.register").len() == 1);
    let mut registered = local();
    registered["sessions"][0]["registration"] = json!({"name":"api-work", "address":"api-work@desk", "added_by_session":false, "push":null});
    case.answer("sessions.list", registered.clone());
    release.notify_one();
    case.pump(|case| case.app.with_state(|state| state.busy_targets.is_empty()));
    assert!(
        color("connecting"),
        "A registration alone does not mean ready to receive"
    );
    registered["sessions"][0]["registration"]["push"] = json!({"state":"live"});
    case.answer("sessions.list", registered.clone());
    case.app.refresh_local();
    case.pump(|_| color("online"));
    assert!(labels(&control()).contains(&"Relay connected".into()));
    // The agent name leads the row's second line; a rename shows its alias.
    let agent_name = || named::<gtk::Label>(&page.root, "agent-name codex:thread-1").remove(0);
    assert_eq!(agent_name().text(), "@api-work");
    registered["sessions"][0]["registration"]["alias"] = json!("reviewer");
    case.answer("sessions.list", registered);
    case.app.refresh_local();
    case.pump(|_| agent_name().text() == "@reviewer");
    assert_eq!(
        agent_name().tooltip_text().as_deref(),
        Some("Renamed from @api-work. Only @reviewer is shown and replies come from it; messages still sent to @api-work arrive here.")
    );
    let release = Arc::new(Notify::new());
    case.answer(
        "agents.unregister",
        held_answer(
            Arc::new(Notify::new()),
            release.clone(),
            json!({"removed":true}),
        ),
    );
    control().emit_clicked();
    assert!(
        color("offline"),
        "Going offline is reflected before the core answers"
    );
    assert!(labels(&control()).contains(&"Turning off…".into()));
    case.pump(|case| case.called("agents.unregister").len() == 1);
    case.answer("sessions.list", local());
    release.notify_one();
    case.pump(|case| case.app.with_state(|state| state.busy_targets.is_empty()));
    assert!(color("offline"));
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
    let shell = case.app.shell().unwrap();
    let page = &shell.pages.sessions;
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
    assert!(labels(&page.row("codex:one").unwrap()).contains(&"Uploaded".into()));
    assert!(labels(&page.list).contains(&"Upload service unavailable".into()));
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

fn sessions_upload_icon_animates_only_while_uploading(runtime: &tokio::runtime::Runtime) {
    let case = Case::new(runtime);
    case.sign_in();
    let shell = case.app.shell().unwrap();
    let page = &shell.pages.sessions;
    let mut listed = sessions();
    listed["sessions"][0]["included"] = json!(true);
    listed["sessions"][0]["status"] = json!("uploading");
    case.answer("uploader.sessions.list", listed.clone());
    case.app.refresh_uploader(true);
    case.pump(|_| !named::<gtk::Widget>(&page.root, "session-upload-activity").is_empty());
    let activity = named::<gtk::Widget>(&page.root, "session-upload-activity").remove(0);
    assert_eq!(
        activity.parent().unwrap().tooltip_text().as_deref(),
        Some("Uploading…")
    );
    // Refreshing an unchanged row must keep its animation, rather than restart it.
    case.app.render_sessions();
    assert_eq!(
        named::<gtk::Widget>(&page.root, "session-upload-activity")[0],
        activity
    );
    listed["sessions"][0]["status"] = json!("uploaded");
    case.answer("uploader.sessions.list", listed);
    case.app.refresh_uploader(true);
    case.pump(|_| named::<gtk::Widget>(&page.root, "session-upload-activity").is_empty());
    let row = page.row("codex:one").unwrap();
    assert!(descendants(row.upcast_ref())
        .iter()
        .any(|widget| widget.tooltip_text().as_deref() == Some("Uploaded")));
}

fn sessions_action_cursors_follow_sensitivity(runtime: &tokio::runtime::Runtime) {
    let case = Case::new(runtime);
    case.sign_in();
    let shell = case.app.shell().unwrap();
    let page = &shell.pages.sessions;
    let open: gtk::Button = named(&page.root, "open-session codex:one").remove(0);
    let header: gtk::Button = named(&page.root, "sort-session-Session").remove(0);
    let filters: gtk::MenuButton =
        named(&case.app.shell().unwrap().header_search, "session-filters").remove(0);
    let upload: gtk::CheckButton = named(&page.root, "select-session codex:one").remove(0);
    let unavailable: gtk::Button = named(&page.root, "receive-messages codex:one").remove(0);
    let row = page.row("codex:one").unwrap();
    let cursor = |widget: &gtk::Widget| {
        widget
            .cursor()
            .and_then(|cursor| cursor.name())
            .map(|name| name.to_string())
    };
    for control in [
        open.upcast_ref(),
        header.upcast_ref(),
        filters.upcast_ref(),
        upload.upcast_ref(),
        row.upcast_ref(),
    ] {
        assert_eq!(
            cursor(control).as_deref(),
            Some("pointer"),
            "{}",
            control.widget_name()
        );
    }
    assert!(!unavailable.is_sensitive());
    assert_eq!(cursor(unavailable.upcast_ref()).as_deref(), Some("default"));
    upload.set_sensitive(false);
    assert_eq!(cursor(upload.upcast_ref()).as_deref(), Some("default"));
    upload.set_sensitive(true);
    assert_eq!(cursor(upload.upcast_ref()).as_deref(), Some("pointer"));
    // Disabling the whole page also removes the action affordance from children.
    page.root.set_sensitive(false);
    assert_eq!(cursor(open.upcast_ref()).as_deref(), Some("default"));
    assert_eq!(cursor(header.upcast_ref()).as_deref(), Some("default"));
    page.root.set_sensitive(true);
    assert_eq!(cursor(open.upcast_ref()).as_deref(), Some("pointer"));
    assert_eq!(cursor(header.upcast_ref()).as_deref(), Some("pointer"));
    assert_eq!(cursor(unavailable.upcast_ref()).as_deref(), Some("default"));
}

fn sessions_sort_by_headers_and_preserve_order_on_refresh(runtime: &tokio::runtime::Runtime) {
    let case = Case::new(runtime);
    case.sign_in();
    let shell = case.app.shell().unwrap();
    let page = &shell.pages.sessions;
    let title: gtk::Button = named(&page.root, "sort-session-Session").remove(0);
    title.emit_clicked();
    assert_eq!(
        page.row_keys(),
        [
            "codex:thread-1",
            "claude:two",
            "codex:one",
            "codex:gone",
            "claude:c-2"
        ]
    );
    assert!(labels(&title).contains(&"↑".into()));
    title.emit_clicked();
    let descending = vec![
        "claude:c-2",
        "codex:gone",
        "codex:one",
        "claude:two",
        "codex:thread-1",
    ];
    assert_eq!(page.row_keys(), descending);
    assert!(labels(&title).contains(&"↓".into()));
    case.app.render_sessions();
    assert_eq!(page.row_keys(), descending);
    case.app.set_session_search("harness:codex");
    case.settle();
    assert_eq!(
        page.row_keys(),
        ["codex:gone", "codex:one", "codex:thread-1"]
    );
    case.app.set_session_search("");
    case.settle();
    case.app.set_session_grouping(1);
    assert_eq!(
        page.row_keys(),
        [
            "claude:c-2",
            "claude:two",
            "codex:gone",
            "codex:one",
            "codex:thread-1"
        ]
    );
    case.app.set_session_grouping(0);
    let mut listed = sessions();
    listed["sessions"].as_array_mut().unwrap().push(upload_row(
        "codex",
        "new",
        "Zebra",
        "/w/new",
        false,
        "not_shared",
    ));
    case.answer("uploader.sessions.list", listed);
    case.app.refresh_uploader(true);
    case.pump(|_| {
        page.row_keys()
            .first()
            .is_some_and(|key| key == "codex:new")
    });
    let status: gtk::Button = named(&page.root, "sort-session-Upload").remove(0);
    status.emit_clicked();
    assert!(labels(&status).contains(&"↓".into()));
    assert!(!labels(&title).contains(&"↓".into()));
    assert!(status.tooltip_text().unwrap().contains("ascending"));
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
        assert_eq!(bulk.title, "Delete cloud copies?");
        assert_eq!(bulk.detail, "This removes the selected cloud copies and stops future uploads. Your local history stays on this machine. The selected sessions also leave Agent Relay, including sessions you put on the relay yourself.");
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

fn sessions_show_harness_model_and_reasoning(runtime: &tokio::runtime::Runtime) {
    let case = Case::new(runtime);
    case.sign_in();
    let mut listed = sessions();
    listed["sessions"][0]["models"] = json!(["gpt-6"]);
    listed["sessions"][0]["reasoning_effort"] = json!("high");
    listed["sessions"][0]["first_activity_ms"] = json!(1_700_000_000_000i64);
    listed["sessions"][1]["first_activity_ms"] = json!(1_700_086_400_000i64);
    case.answer("uploader.sessions.list", listed.clone());
    case.app.refresh_uploader(true);
    case.pump(|case| {
        labels(&case.app.shell().unwrap().pages.sessions.list)
            .contains(&"gpt-6 · Codex · high reasoning · /w/api".into())
    });
    let shell = case.app.shell().unwrap();
    use agent_relay_app::models::SessionColumn;
    let mut layout = case.app.session_columns();
    for column in [
        SessionColumn::Model,
        SessionColumn::Reasoning,
        SessionColumn::Created,
        SessionColumn::Harness,
    ] {
        layout.set_visible(column, true);
    }
    case.app.set_session_columns(layout);
    let list = &shell.pages.sessions.list;
    assert!(
        labels(&named::<gtk::Button>(list, "session-cell model codex:one")[0])
            .contains(&"gpt-6".into())
    );
    assert!(
        labels(&named::<gtk::Button>(list, "session-cell reasoning codex:one")[0])
            .contains(&"high".into())
    );
    let created = named::<gtk::Button>(list, "session-cell created codex:one").remove(0);
    assert!(labels(&created).iter().any(|label| label.ends_with("ago")));
    assert!(descendants(created.upcast_ref())
        .iter()
        .any(|widget| widget.tooltip_text().as_deref() == Some("Nov 14, 2023, 10:13:20 PM UTC")));
    for column in SessionColumn::ALL {
        let header = named::<gtk::Button>(
            &shell.pages.sessions.root,
            &format!("sort-session-{}", column.title()),
        )
        .remove(0);
        assert!(header.tooltip_text().unwrap().contains("click to sort"));
    }
    let header = named::<gtk::Button>(&shell.pages.sessions.root, "sort-session-Created").remove(0);
    header.emit_clicked();
    assert_eq!(
        &shell.pages.sessions.row_keys()[..2],
        &["claude:two", "codex:one"]
    );
    header.emit_clicked();
    assert_eq!(
        &shell.pages.sessions.row_keys()[..2],
        &["codex:one", "claude:two"]
    );
    assert!(labels(&shell.pages.sessions.list).contains(&"Claude".into()));
    case.app.set_session_grouping(1);
    assert!(labels(&shell.pages.sessions.list)
        .contains(&"gpt-6 · Codex · high reasoning · /w/api".into()));
    listed["sessions"][0]["models"] = json!(["gpt-6-mini"]);
    listed["sessions"][0]["reasoning_effort"] = json!("low");
    case.answer("uploader.sessions.list", listed);
    case.app.refresh_uploader(true);
    case.pump(|case| {
        labels(&case.app.shell().unwrap().pages.sessions.list)
            .contains(&"gpt-6-mini · Codex · low reasoning · /w/api".into())
    });
}

fn sessions_paginate_on_scroll_without_controls(runtime: &tokio::runtime::Runtime) {
    let case = Case::new(runtime);
    case.sign_in();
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
    case.answer(
        "uploader.sessions.list",
        json!({"sharing_mode": "selected", "sessions": &rows[..500]}),
    );
    case.app.refresh_uploader(true);
    case.app.window().present();
    case.pump(|case| {
        case.app
            .with_state(|s| s.sessions.len() == 500 && !s.refreshing_uploader)
    });
    case.settle();
    let shell = case.app.shell().unwrap();
    let page = &shell.pages.sessions;
    assert!(buttons(&page.root, "Load more").is_empty());
    let refresh: Vec<gtk::Button> = descendants(case.app.window().upcast_ref())
        .into_iter()
        .filter_map(|w| w.downcast::<gtk::Button>().ok())
        .filter(|b| b.tooltip_text().as_deref() == Some("Refresh sessions"))
        .collect();
    assert!(refresh.is_empty());
    assert_eq!(case.app.with_state(|s| s.session_query.limit), 500);
    // The sign-in preview count remains populated; it must not prevent
    // pagination once the authoritative session list has arrived.
    assert!(case.app.with_state(|s| s.preview_count) > 0);
    case.answer(
        "uploader.sessions.list",
        json!({"sharing_mode": "selected", "sessions": rows}),
    );
    let scroller = page
        .list
        .ancestor(gtk::ScrolledWindow::static_type())
        .unwrap()
        .downcast::<gtk::ScrolledWindow>()
        .unwrap();
    let adjustment = scroller.vadjustment();
    // The session response arrives before GTK allocates the rebuilt table.
    // Wait for its last row and viewport, so scrolling exercises real layout.
    case.pump(|_| {
        scroller.is_mapped()
            && adjustment.page_size() > 0.0
            && page
                .list
                .row_at_index(499)
                .is_some_and(|row| row.height() > 0)
    });
    assert!(adjustment.upper() > adjustment.page_size(),
        "Allocated pagination table must overflow: upper={}, page_size={}, list_height={}, scroller_height={}",
        adjustment.upper(), adjustment.page_size(), page.list.height(), scroller.height());
    assert_eq!(
        case.app.with_state(|s| s.session_query.limit),
        500,
        "The first laid-out viewport must not load older history before scrolling"
    );
    adjustment.set_value(adjustment.upper() - adjustment.page_size());
    case.settle();
    case.pump(|case| {
        case.app
            .with_state(|s| s.sessions.len() == 503 && !s.refreshing_uploader)
    });
    assert_eq!(case.app.with_state(|s| s.session_query.limit), 1000);
    adjustment.set_value(adjustment.upper() - adjustment.page_size());
    case.settle();
    assert_eq!(case.app.with_state(|s| s.session_query.limit), 1000);

    // Keep an unrelated status response from painting the synthetic prefix;
    // the session reply still replaces it through the real paging transport.
    case.answer(
        "uploader.status",
        Answer::with(|_| async { std::future::pending().await }),
    );
    // Boundary decisions depend on the authoritative loaded row count.
    let capped_rows = || {
        let template = case.app.with_state(|s| s.sessions[0].clone());
        (0..10_000)
            .map(|index| {
                let mut row = template.clone();
                row.session_id = format!("rw_history_{index:05}");
                row.title = format!("History session {index}");
                row
            })
            .collect()
    };
    let prefix = capped_rows();
    case.app.update_state(|state| {
        state.sessions = prefix;
        state.session_query.limit = 9750;
    });
    adjustment.set_value(adjustment.upper() - adjustment.page_size());
    adjustment.emit_by_name::<()>("value-changed", &[]);
    assert_eq!(
        case.app.with_state(|s| s.session_query.limit),
        10_000,
        "The final legacy page must clamp to the core's cap"
    );
    case.pump(|case| {
        case.called("uploader.sessions.list")
            .iter()
            .any(|params| params["limit"] == 10_000)
            && case.app.with_state(|state| !state.refreshing_sessions)
    });
    let prefix = capped_rows();
    case.app.update_state(|state| state.sessions = prefix);
    let requests = case.called("uploader.sessions.list").len();
    adjustment.set_value(adjustment.upper() - adjustment.page_size());
    for _ in 0..3 {
        adjustment.emit_by_name::<()>("value-changed", &[]);
    }
    assert_eq!(case.app.with_state(|s| s.session_query.limit), 10_000);
    assert!(case.app.with_state(|s| !s.refreshing_sessions));
    assert_eq!(
        case.called("uploader.sessions.list").len(),
        requests,
        "Repeated bottom-of-list signals at the cap must not queue another request"
    );
}

fn group_checkboxes_select_only_their_group(runtime: &tokio::runtime::Runtime) {
    let case = Case::new(runtime);
    case.sign_in();
    let shell = case.app.shell().unwrap();
    let page = &shell.pages.sessions;
    let group: gtk::DropDown = named(&page.controls, "session-grouping").remove(0);
    group.set_selected(1);
    let codex = || named::<gtk::CheckButton>(&page.list, "select-session-group Codex").remove(0);
    assert!(!codex().is_active());
    codex().set_active(true);
    let selected = || case.app.with_state(|state| state.session_selection.clone());
    assert_eq!(
        selected(),
        ["codex:one", "codex:thread-1", "codex:gone"]
            .into_iter()
            .map(String::from)
            .collect()
    );
    named::<gtk::CheckButton>(&page.list, "select-session claude:two")[0].set_active(true);
    named::<gtk::CheckButton>(&page.list, "select-session codex:one")[0].set_active(false);
    assert!(
        !codex().is_active(),
        "Individual row changes update the group checkbox"
    );
    codex().set_active(true);
    assert_eq!(selected().len(), 4);
    codex().set_active(false);
    assert_eq!(selected(), ["claude:two".to_string()].into_iter().collect());
    named::<gtk::Button>(&page.list, "session-group Codex")[0].emit_clicked();
    assert!(page.row("codex:one").is_none());
    codex().set_active(true);
    assert_eq!(
        selected().len(),
        4,
        "Collapsed groups still select all their rows"
    );
    named::<gtk::Button>(&page.list, "session-group Codex")[0].emit_clicked();
    assert!(page.row("codex:one").unwrap().is_selected());
    assert!(codex().is_active());
    case.app.clear_session_selection();
    assert!(!codex().is_active());
    case.app.set_session_search("API work");
    case.settle();
    codex().set_active(true);
    assert_eq!(
        selected(),
        ["codex:thread-1".to_string()].into_iter().collect(),
        "Group selection respects the current filter"
    );
}

fn bulk_messaging_mixed_selection_turns_all_on_then_off(runtime: &tokio::runtime::Runtime) {
    let case = Case::new(runtime);
    case.sign_in();
    let shell = case.app.shell().unwrap();
    let page = &shell.pages.sessions;
    for key in ["codex:thread-1", "claude:c-2"] {
        named::<gtk::CheckButton>(&page.root, &format!("select-session {key}"))[0].set_active(true);
    }
    let messaging = named::<gtk::Switch>(&page.selection_bar, "bulk-messaging").remove(0);
    assert!(
        !messaging.is_active(),
        "Mixed messaging states display as off"
    );
    let mut registered = local();
    registered["sessions"][0]["registration"] = json!({"name":"api-work", "address":"api-work@desk", "added_by_session":false, "push":null});
    case.answer("sessions.list", registered);
    messaging.emit_by_name::<bool>("state-set", &[&true]);
    case.pump(|case| {
        !case.called("agents.register").is_empty()
            && case.app.with_state(|s| s.busy_targets.is_empty())
    });
    let messaging = named::<gtk::Switch>(&page.selection_bar, "bulk-messaging").remove(0);
    assert!(
        messaging.is_active(),
        "All selected sessions now have messaging enabled"
    );
    let mut unregistered = local();
    unregistered["sessions"][1]["registration"] = Value::Null;
    case.answer("sessions.list", unregistered);
    messaging.emit_by_name::<bool>("state-set", &[&false]);
    case.pump(|case| {
        case.called("agents.unregister").len() == 2
            && case.app.with_state(|s| s.busy_targets.is_empty())
    });
    assert!(!named::<gtk::Switch>(&page.selection_bar, "bulk-messaging")[0].is_active());
}

fn local_sessions_group_search_and_toggle_relay(runtime: &tokio::runtime::Runtime) {
    let case = Case::new(runtime);
    case.sign_in();
    case.app.show_window();
    let shell = case.app.shell().unwrap();
    let page = &shell.pages.sessions;
    named::<gtk::MenuButton>(&page.controls, "session-columns")[0].popup();
    let group: gtk::DropDown = named(&page.controls, "session-grouping").remove(0);
    group.set_selected(1);
    assert_eq!(page.row_keys().len(), 5);
    let shown = labels(&page.list);
    assert!(shown.contains(&"Claude".into()));
    assert!(shown.contains(&"Codex".into()));
    case.app.set_session_search("title: \"API work\"");
    case.settle();
    let filters: gtk::MenuButton =
        named(&case.app.shell().unwrap().header_search, "session-filters").remove(0);
    filters.popup();
    buttons(&filters.popover().unwrap(), "Active")[0].emit_clicked();
    case.settle();
    assert_eq!(page.row_keys(), ["codex:thread-1"]);
    assert_eq!(
        page.search.text().trim_end(),
        "title:\"API work\" is:active"
    );
    let filters: gtk::MenuButton =
        named(&case.app.shell().unwrap().header_search, "session-filters").remove(0);
    filters.popup();
    buttons(&filters.popover().unwrap(), "Uploaded")[0].emit_clicked();
    case.settle();
    assert!(page.row_keys().is_empty());
    assert_eq!(
        page.search.text().trim_end(),
        "title:\"API work\" is:active upload:uploaded"
    );
    named::<gtk::Button>(
        &case.app.shell().unwrap().header_search,
        "session-search-clear",
    )[0]
    .emit_clicked();
    case.settle();
    assert_eq!(page.row_keys().len(), 5);
    case.app
        .set_session_search("is:active harness:codex title: \"API work\"");
    case.settle();
    assert_eq!(page.row_keys(), ["codex:thread-1"]);
    case.app
        .set_session_search("is:inactive title: \"API work\"");
    case.settle();
    assert!(
        page.row_keys().is_empty(),
        "query={:?}, rows={:?}",
        case.app.with_state(|s| s.session_search.clone()),
        page.row_keys()
    );
    case.app.set_session_search("API work");
    case.settle();
    assert_eq!(page.row_keys(), ["codex:thread-1"]);
    assert!(named::<gtk::Switch>(&page.root, "upload-switch codex:thread-1").is_empty());
    let relay: gtk::Button = named(&page.root, "receive-messages codex:thread-1").remove(0);
    let mut registered = local();
    registered["sessions"][0]["registration"] = json!({"name": "api-work", "address": "api-work@desk", "added_by_session": false, "push": null});
    case.answer("sessions.list", registered);
    assert!(
        !relay.gets_focus_on_click(),
        "Connecting must not focus/select the list row"
    );
    let row = page.row("codex:thread-1").unwrap();
    let controllers = page.list.observe_controllers();
    let click = (0..controllers.n_items())
        .filter_map(|i| controllers.item(i))
        .filter_map(|item| item.downcast::<gtk::GestureClick>().ok())
        .find(|click| click.name().as_deref() == Some("session-message-click"))
        .unwrap();
    let bounds = relay.compute_bounds(&page.list).unwrap();
    let x = f64::from(bounds.x() + bounds.width() / 2.0);
    let y = f64::from(bounds.y() + bounds.height() / 2.0);
    click.emit_by_name::<()>("pressed", &[&1i32, &x, &y]);
    click.emit_by_name::<()>("stopped", &[]);
    click.emit_by_name::<()>("released", &[&1i32, &x, &y]);
    assert!(
        case.called("agents.register").is_empty(),
        "Canceled clicks do not connect"
    );
    click.emit_by_name::<()>("pressed", &[&1i32, &x, &y]);
    case.app.update_state(|state| {
        let session = state
            .local_sessions
            .iter_mut()
            .find(|session| session.target.key() == "codex:thread-1")
            .unwrap();
        session.title.push_str(" (refreshed)");
    });
    case.app.render_sessions();
    // The release hit-tests the replacement, which needs its allocation.
    case.pump(|_| {
        page.list
            .pick(x, y, gtk::PickFlags::INSENSITIVE)
            .and_then(|picked| picked.ancestor(gtk::Button::static_type()))
            .is_some_and(|button| button.has_css_class("message-control"))
    });
    let replacement = page.row("codex:thread-1").unwrap();
    assert_ne!(row, replacement, "A refresh replaces the pressed row");
    click.emit_by_name::<()>("released", &[&1i32, &x, &y]);
    assert!(
        replacement.parent().is_some(),
        "Keep the event target until its mouse release finishes"
    );
    assert!(case
        .app
        .with_state(|state| state.session_selection.is_empty()));
    assert!(!page.selection_bar.is_visible());
    case.pump(|case| !case.called("agents.register").is_empty());
    assert_eq!(case.called("agents.register").len(), 1);
    assert_eq!(
        case.called("agents.register")[0]["target"],
        json!({"kind": "codex", "id": "thread-1"})
    );
    case.pump(|case| case.app.with_state(|state| state.busy_targets.is_empty()));
    let relay: gtk::Button = named(&page.root, "receive-messages codex:thread-1").remove(0);
    assert!(relay.has_css_class("connecting"));
    assert!(page.list.selected_rows().is_empty());
    assert!(!page.selection_bar.is_visible());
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
    let open: gtk::Button = named(&page.list, "open-session claude:c-2").remove(0);
    open.emit_clicked();
    // The session's controls are in Chat's details panel, shown at once.
    let chat = &shell.pages.chat.root;
    assert!(page.transcript.sidebar.is_visible());
    assert!(page.transcript.sidebar.is_ancestor(chat));
    case.app.window().set_default_size(980, 650);
    case.app.show_window();
    case.settle();
    let rename_bounds = page.transcript.rename.compute_bounds(chat).unwrap();
    let name_bounds = page.transcript.agent_name.compute_bounds(chat).unwrap();
    assert!(rename_bounds.height() > 0.0);
    assert!(
        rename_bounds.y() + rename_bounds.height() < chat.height() as f32,
        "Rename must be visible without scrolling at minimum height"
    );
    assert!(
        (rename_bounds.y() - name_bounds.y()).abs() < 4.0,
        "Name and Rename share one row"
    );
    assert_eq!(
        page.transcript.rename.label().as_deref(),
        Some("Rename agent")
    );
    assert!(!labels(&page.transcript.sidebar).contains(
        &"The name other agents see on Agent Relay. Your session title stays the same.".into()
    ));
    assert!(labels(&page.transcript.sidebar).contains(&"Messaging".into()));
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
    page.transcript.agent_name.set_text("@Webby");
    // Background state rendering must not discard an in-progress edit.
    case.app.render_sessions();
    assert_eq!(page.transcript.agent_name.text(), "@Webby");
    let received_name = std::rc::Rc::new(std::cell::RefCell::new(None));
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
    let receive_bounds = page.transcript.receive.compute_bounds(chat).unwrap();
    assert!(
        receive_bounds.y() < name_bounds.y(),
        "Receive messages precedes Agent name"
    );
    page.transcript.rename.emit_clicked();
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
    let open: gtk::Button = named(&page.list, "open-session codex:thread-1").remove(0);
    open.emit_clicked();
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
    let open: gtk::Button = named(&page.list, "open-session claude:two").remove(0);
    open.emit_clicked();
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
    named::<gtk::Button>(&page.list, "open-session codex:thread-1")[0].emit_clicked();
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
fn chat_lists_the_skip_lead_and_draws_its_task_card(runtime: &tokio::runtime::Runtime) {
    let case = Case::new(runtime);
    let mut agents = roster();
    // The cloud Skip lead is someone else's agent: listed all the same.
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
    let task = r#"SKIP_APP_TASK {"version":1,"taskId":"T12","title":"Ship unified chat","state":"in_progress","owner":"khaliq","nextAction":"Review the GTK slice","observedAt":"2026-11-27T10:00:00Z","agents":[{"name":"gtk-dev","machine":"example.test","model":"opus","harness":"claude","lifecycle":"offline"}],"agentsOmitted":1}"#;
    case.answer(
        "messages.history",
        json!({"identity": "ada", "messages": [
            {"id": "s1", "sender": "skip", "sender_id": null, "sender_address": "skip@cloud",
             "text": format!("T12 is on track.\n\n{task}"), "created_at": "2026-11-27T10:00:00Z",
             "thread_id": null, "mine": false},
        ]}),
    );
    case.sign_in();
    let shell = case.app.shell().unwrap();
    case.app.show_chat_page(None);
    let page = &shell.pages.chat;
    // Listed without a search, at the head of the agents elsewhere.
    case.pump(|_| labels(&page.root).contains(&"skip".into()));
    let listed = labels(&page.root);
    let at = |name: &str| listed.iter().position(|label| label == name).unwrap();
    assert!(at("Agents elsewhere") < at("skip") && at("skip") < at("remote"));
    case.app.show_chat_page(Some("elsewhere:skip@cloud"));
    let messages = &page.thread.messages;
    case.pump(|_| labels(messages).contains(&"Ship unified chat".into()));
    let shown = labels(messages);
    assert!(shown.contains(&"T12 is on track.".into()), "{shown:?}");
    assert!(shown.contains(&"Review the GTK slice".into()), "{shown:?}");
    assert!(shown.contains(&"AGENTS · 2".into()), "{shown:?}");
    assert!(
        shown
            .iter()
            .any(|label| label == "example.test · opus · claude · Age unknown"),
        "{shown:?}"
    );
    assert!(
        !shown.iter().any(|label| label.contains("SKIP_APP_TASK")),
        "the task line is not shown: {shown:?}"
    );
}

/// A screenshot posted over Agent Relay reaches a local agent as a line
/// naming the file the core saved, and so does one another agent sends it.
/// Chat draws each picture under its message, not the line, and the
/// window's pixels show both.
fn chat_draws_an_image_posted_over_relay(runtime: &tokio::runtime::Runtime) {
    let data = tempfile::tempdir().unwrap();
    // Put back the caller's data folder even when an assertion fails.
    struct Restore(Option<std::ffi::OsString>);
    impl Drop for Restore {
        fn drop(&mut self) {
            match self.0.take() {
                Some(value) => std::env::set_var("XDG_DATA_HOME", value),
                None => std::env::remove_var("XDG_DATA_HOME"),
            }
        }
    }
    let _restore = Restore(std::env::var_os("XDG_DATA_HOME"));
    std::env::set_var("XDG_DATA_HOME", data.path());
    let saved = data
        .path()
        .join(agent_relay_node::relay::app_store::APP_ID)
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
    let open: gtk::Button = named(&shell.pages.sessions.list, "open-session codex:one").remove(0);
    open.emit_clicked();
    let messages = &shell.pages.chat.thread.messages;
    case.pump(|_| labels(messages).contains(&"Here is mine".into()));
    assert!(labels(messages).contains(&"See this".into()));
    assert!(
        !labels(messages)
            .iter()
            .any(|label| label.contains("saved to")),
        "the saved-file line is not shown"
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
                g < 40 && if red { r > 215 && b < 40 } else { b > 215 && r < 40 }
            })
            .count();
        assert!(
            pixels >= side * side / 2,
            "the {which} picture draws its image ({pixels} pixels)"
        );
    }
}

fn groups_collapse_and_local_conversations_open(runtime: &tokio::runtime::Runtime) {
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
    let columns = named::<gtk::MenuButton>(&page.controls, "session-columns").remove(0);
    columns.popup();
    let group: gtk::DropDown = named(&page.controls, "session-grouping").remove(0);
    group.set_selected(1);
    let before = page.row_keys();
    let collapse: gtk::Button = named(&page.list, "session-group Codex").remove(0);
    collapse.emit_clicked();
    assert!(page.row_keys().iter().all(|key| !key.starts_with("codex:")));
    let collapsed = page.row_keys();
    assert_eq!(collapsed.len(), 2);
    case.app.set_session_search("API work");
    case.pump(|_| page.row_keys().is_empty());
    assert_eq!(page.count.text(), "2 sessions on this machine");
    assert!(page.row_keys().is_empty());
    assert!(!labels(&page.root).contains(&"Active agents".into()));
    case.app.set_session_search("");
    case.pump(|_| page.row_keys() == collapsed);
    assert_eq!(page.count.text(), "2 sessions on this machine");
    assert_eq!(
        page.row_keys(),
        collapsed,
        "Search preserves collapsed groups"
    );
    let expand: gtk::Button = named(&page.list, "session-group Codex").remove(0);
    expand.emit_clicked();
    assert_eq!(page.row_keys(), before);
    // The menu closes before a row is opened, as a click outside it does.
    columns.popdown();
    let open: gtk::Button = named(&page.list, "open-session codex:one").remove(0);
    open.emit_clicked();
    // A row opens Chat on its agent: the conversation, and the session's
    // controls in the details panel beside it.
    assert_eq!(case.app.page(), Page::Chat);
    let messages = &shell.pages.chat.thread.messages;
    case.pump(|_| labels(messages).contains(&"Last message".into()));
    assert!(labels(&page.transcript.sidebar).contains(&"Upload session".into()));
    assert!(labels(&page.transcript.sidebar).contains(&"Agent name".into()));
    assert!(labels(&page.transcript.title_group).contains(&"Fix login".into()));
    assert!(page.transcript.title_group.is_ancestor(&page.transcript.sidebar));
    for action in [
        &page.transcript.open,
        &page.transcript.copy_name,
        &page.transcript.refresh,
    ] {
        assert!(action.is_ancestor(&page.transcript.sidebar));
    }
    assert!(!page.table.is_mapped());
    assert!(page.transcript.open.get_visible());
    case.app.window().set_default_size(980, 650);
    case.app.show_window();
    case.settle();
    assert!(page.transcript.open.width() > 0);
    let action_row = page.transcript.open.parent().unwrap();
    let open_bounds = page.transcript.open.compute_bounds(&action_row).unwrap();
    // Widget width excludes CSS padding and borders; bounds include the entire button.
    assert_eq!(
        open_bounds.width(),
        action_row.width() as f32,
        "Open action fills its row"
    );
    let refresh_bounds = page.transcript.refresh.compute_bounds(&action_row).unwrap();
    assert_eq!(
        refresh_bounds.width(),
        open_bounds.width(),
        "Refresh and Open fill the same width"
    );
    assert_eq!(
        refresh_bounds.height(),
        open_bounds.height(),
        "Action buttons have matching padding"
    );
    assert!(
        refresh_bounds.height() >= 38.0,
        "Give action buttons comfortable vertical padding"
    );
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
    shell.sessions_button.emit_clicked();
    assert_eq!(case.app.page(), Page::Sessions);
    assert!(page.table.get_visible());
    assert!(shell.header_search.first_child().unwrap().get_visible());
    assert!(shell.header_grouping.get_visible());
    assert_eq!(page.row_keys(), before);
    assert!(case.desktop.opened.borrow().is_empty());
    let active: gtk::Button = named(&page.list, "open-session codex:thread-1").remove(0);
    active.emit_clicked();
    let thread_one = |case: &Case| {
        case.called("sessions.transcript")
            .iter()
            .any(|read| read["session_id"] == "thread-1")
    };
    case.pump(thread_one);
    assert!(labels(&page.row("codex:thread-1").unwrap()).contains(&"Indexing".into()));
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
    assert!(page.table.get_visible());
    assert!(!shell.topbar.get_visible());
    assert_eq!(page.row_keys(), before);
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
    case.pump(|_| page.transcript.refresh.is_mapped() && page.transcript.refresh.is_sensitive());
    let reads = case.called("sessions.transcript").len();
    page.transcript.refresh.emit_clicked();
    assert!(!page.transcript.refresh.is_sensitive(), "Refresh starts a genuine transcript read");
    case.pump(|case| case.called("sessions.transcript").len() > reads);
    let refreshed = &case.called("sessions.transcript")[reads];
    assert_eq!(refreshed["source"], "claude");
    assert_eq!(refreshed["session_id"], "two");
    assert!(refreshed.get("cursor").is_none_or(Value::is_null));
    assert_eq!(refreshed["following"], false);
    case.pump(|_| page.transcript.refresh.is_sensitive()
        && labels(messages).contains(&"Last message".into()));
    case.settle();
    assert_session_open_action(&page.transcript.open, "claudecode", "Resume in Terminal");
    let actions = page.transcript.open.parent().unwrap();
    let open = page.transcript.open.compute_bounds(&actions).unwrap();
    let refresh = page.transcript.refresh.compute_bounds(&actions).unwrap();
    assert_eq!(open.width(), actions.width() as f32, "Refreshed Claude action still fills its sidebar row");
    assert_eq!(open.width(), refresh.width(), "Open and Refresh have the same full width after a real plan reply");
    assert_eq!(open.height(), refresh.height(), "Open and Refresh retain matching outer height after refresh");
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
    let page = &shell.pages.sessions;
    named::<gtk::Button>(&page.list, "open-session codex:one")[0].emit_clicked();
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

fn a_right_click_outside_the_selection_acts_on_that_row(runtime: &tokio::runtime::Runtime) {
    let case = Case::new(runtime);
    case.sign_in();
    case.app.go(Page::Sessions);
    let shell = case.app.shell().unwrap();
    let page = &shell.pages.sessions;
    page.list.select_row(page.row("codex:one").as_ref());
    // The search hides the selected row; it stays selected.
    case.app.set_session_search("Docs");
    case.settle();
    case.settle();
    assert_eq!(page.row_keys(), ["claude:two"]);
    let items = case
        .app
        .session_menu_items(&page.row("claude:two").unwrap());
    let shown: Vec<&str> = items.iter().map(|(label, _)| label.as_str()).collect();
    assert_eq!(shown, ["Hide session", "Upload session"]);
    assert_eq!(
        case.app
            .with_state(|state| state.session_selection.iter().cloned().collect::<Vec<_>>()),
        ["codex:one"]
    );
}

fn an_uploaded_session_opens_in_cloud(runtime: &tokio::runtime::Runtime) {
    let case = Case::new(runtime);
    case.sign_in();
    let session = case.app.with_state(|state| state.sessions[0].clone());
    case.app.open_cloud(&session);
    // The workspace the install uploads to, not the account's current one.
    assert_eq!(
        *case.desktop.opened.borrow(),
        ["https://agentrelay.com/cloud/dashboard/sessions/one?source=codex&workspace=w-upload"]
    );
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

fn session_columns_customize_and_restore(runtime: &tokio::runtime::Runtime) {
    use agent_relay_app::models::{SessionColumn, SessionColumnLayout, SESSION_COLUMNS_KEY};
    let case = Case::new(runtime);
    case.sign_in();
    case.app.show_window();
    case.settle();
    let shell = case.app.shell().unwrap();
    let page = &shell.pages.sessions;
    let menu: gtk::MenuButton = named(&page.controls, "session-columns").remove(0);
    assert!(
        labels(&menu.child().unwrap()).is_empty(),
        "Table display uses an icon-only trigger"
    );
    assert_eq!(menu.tooltip_text().as_deref(), Some("Table display"));
    menu.popup();
    let popover = menu.popover().unwrap();
    assert!(!labels(&popover).contains(&"Table display".into()));
    let grouping = named::<gtk::DropDown>(&popover, "session-grouping").remove(0);
    case.settle();
    assert!(
        grouping.allocated_width() >= 330,
        "Grouping fills the panel width"
    );
    let dropdown_started = Instant::now();
    assert!(grouping.activate());
    let dropdown_layout_started = Instant::now();
    let dropdown_menu = descendants(grouping.upcast_ref())
        .into_iter()
        .find_map(|widget| widget.downcast::<gtk::Popover>().ok())
        .unwrap();
    // X11 maps the nested popover before allocating its native surface.
    // Wait for allocation, then independently assert that it covers the
    // control; an undersized positive allocation must still fail below.
    let deadline = dropdown_layout_started + Duration::from_secs(10);
    while (!dropdown_menu.is_mapped() || dropdown_menu.allocated_width() == 0)
        && Instant::now() < deadline
    {
        dispatch_one();
    }
    assert!(dropdown_menu.is_visible());
    assert!(
        !dropdown_menu.has_arrow(),
        "Native dropdown has no nested popover arrow"
    );
    assert!(
        dropdown_menu.allocated_width() >= grouping.allocated_width(),
        concat!(
            "Dropdown must cover its grouping control; activate_elapsed={:?}, layout_elapsed={:?}; ",
            "dropdown(width,height,visible,mapped)={:?}; grouping(width,height,visible,mapped)={:?}; ",
            "parent_popover(width,height,visible,mapped)={:?}; window(mapped,active)={:?}"
        ),
        dropdown_started.elapsed(),
        dropdown_layout_started.elapsed(),
        (
            dropdown_menu.allocated_width(),
            dropdown_menu.allocated_height(),
            dropdown_menu.is_visible(),
            dropdown_menu.is_mapped(),
        ),
        (
            grouping.allocated_width(),
            grouping.allocated_height(),
            grouping.is_visible(),
            grouping.is_mapped(),
        ),
        (
            popover.allocated_width(),
            popover.allocated_height(),
            popover.is_visible(),
            popover.is_mapped(),
        ),
        (case.app.window().is_mapped(), case.app.window().is_active()),
    );
    dropdown_menu.popdown();
    grouping.set_selected(1);
    assert!(labels(&grouping).contains(&"Harness".into()));
    assert!(labels(&page.list).contains(&"Codex".into()));
    grouping.set_selected(0);
    assert!(labels(&grouping).contains(&"None".into()));
    named::<gtk::CheckButton>(&popover, "show-column project")[0].set_active(false);
    assert!(!case
        .app
        .session_columns()
        .visible()
        .contains(&SessionColumn::Project));
    assert!(named::<gtk::Widget>(&page.list, "session-cell project codex:one").is_empty());
    case.settle();
    let target = named::<gtk::Box>(&popover, "column-setting session").remove(0);
    assert_eq!(
        target.allocated_height(),
        40,
        "Column rows including borders have a consistent height"
    );
    let controllers = target.observe_controllers();
    let drop = (0..controllers.n_items())
        .find_map(|i| {
            controllers
                .item(i)
                .and_then(|item| item.downcast::<gtk::DropTarget>().ok())
        })
        .unwrap();
    drop.emit_by_name::<gtk::gdk::DragAction>("motion", &[&0.0f64, &0.0f64]);
    assert!(target.has_css_class("column-drop-before"));
    drop.emit_by_name::<gtk::gdk::DragAction>("motion", &[&0.0f64, &100.0f64]);
    assert!(target.has_css_class("column-drop-after"));
    assert!(!target.has_css_class("column-drop-before"));
    drop.emit_by_name::<()>("leave", &[]);
    assert!(!target.has_css_class("column-drop-after"));
    assert!(drop.emit_by_name::<bool>(
        "drop",
        &[
            &glib::BoxedValue("session-column:updated".to_value()),
            &0.0f64,
            &0.0f64
        ]
    ));
    assert!(!target.has_css_class("column-drop-before"));
    assert!(!target.has_css_class("column-drop-after"));
    // Lower-half drops insert after the target, not at its old index.
    assert!(drop.emit_by_name::<bool>(
        "drop",
        &[
            &glib::BoxedValue("session-column:updated".to_value()),
            &0.0f64,
            &100.0f64,
        ]
    ));
    assert_eq!(
        &case.app.session_columns().order[..2],
        &[SessionColumn::Session, SessionColumn::Updated]
    );
    assert!(drop.emit_by_name::<bool>(
        "drop",
        &[
            &glib::BoxedValue("session-column:updated".to_value()),
            &0.0f64,
            &0.0f64,
        ]
    ));
    named::<gtk::Button>(&popover, "move-column-down updated")[0].emit_clicked();
    named::<gtk::Button>(&popover, "move-column-up updated")[0].emit_clicked();
    let expected = vec![
        SessionColumn::Updated,
        SessionColumn::Session,
        SessionColumn::Status,
        SessionColumn::Relay,
        SessionColumn::Upload,
    ];
    assert_eq!(case.app.session_columns().visible(), expected);
    let row = page.row("codex:one").unwrap();
    let content = row.child().unwrap();
    let cells: Vec<String> =
        std::iter::successors(content.first_child(), |child| child.next_sibling())
            .map(|child| child.widget_name().to_string())
            .filter(|name| name.starts_with("session-cell ") || name.starts_with("open-session "))
            .collect();
    assert_eq!(cells[0], "session-cell updated codex:one");
    assert_eq!(cells[1], "open-session codex:one");
    assert!(!named::<gtk::Button>(&page.table, "sort-session-Project")[0].is_visible());
    let reloaded = Preferences::load(case.app.prefs().path().to_owned());
    assert_eq!(
        SessionColumnLayout::from_value(reloaded.get(SESSION_COLUMNS_KEY)).visible(),
        expected
    );
    named::<gtk::CheckButton>(&popover, "show-column session")[0].set_active(false);
    let row = page.row("codex:one").unwrap();
    let open = named::<gtk::Button>(&row, "session-cell updated codex:one").remove(0);
    // A visible metadata cell still opens the conversation with Session hidden.
    case.answer(
        "sessions.transcript",
        json!({"entries": [], "next_cursor": null}),
    );
    open.emit_clicked();
    case.pump(|case| !case.called("sessions.transcript").is_empty());
    case.app.window().set_default_size(1600, 900);
    named::<gtk::Button>(&popover, "reset-session-columns")[0].emit_clicked();
    assert_eq!(
        case.app.window().default_width(),
        agent_relay_app::models::DEFAULT_WINDOW_WIDTH
    );
    assert_eq!(
        case.app.window().default_height(),
        agent_relay_app::models::DEFAULT_WINDOW_HEIGHT
    );
    assert_eq!(case.app.session_columns(), SessionColumnLayout::default());
    assert!(named::<gtk::Switch>(&page.list, "upload-switch codex:one").is_empty());
    assert!(case.called("uploader.sessions.include").is_empty());
    assert!(case.called("uploader.sessions.delete").is_empty());
}

fn session_row_surface_opens_and_checkbox_lane_selects(runtime: &tokio::runtime::Runtime) {
    use agent_relay_app::models::SessionColumn;
    for hide_title in [false, true] {
        let case = Case::new(runtime);
        case.answer(
            "sessions.transcript",
            json!({"entries": [], "next_cursor": null}),
        );
        case.sign_in();
        case.app.show_window();
        if hide_title {
            let mut layout = case.app.session_columns();
            layout.set_visible(SessionColumn::Session, false);
            case.app.set_session_columns(layout);
        }
        case.settle();
        let shell = case.app.shell().unwrap();
        let page = &shell.pages.sessions;
        let row = page.row("codex:one").unwrap();
        let check = named::<gtk::CheckButton>(&row, "select-session codex:one").remove(0);
        let controllers = row.observe_controllers();
        let click = (0..controllers.n_items())
            .filter_map(|i| controllers.item(i))
            .filter_map(|item| item.downcast::<gtk::GestureClick>().ok())
            .find(|click| click.name().as_deref() == Some("session-row-open"))
            .unwrap();
        let y = f64::from(row.height()) / 2.0;
        let press = |x: f64| {
            click.emit_by_name::<()>("pressed", &[&1i32, &x, &y]);
            click.emit_by_name::<()>("released", &[&1i32, &x, &y]);
        };
        press(2.0); // Padding beside the checkbox selects, never opens.
        assert!(check.is_active());
        assert!(case.called("sessions.transcript").is_empty());
        assert_eq!(page.list.selected_rows().len(), 1);
        check.set_active(false); // The native checkbox retains its own behavior.
        assert_eq!(page.list.selected_rows().len(), 0);
        let control = named::<gtk::Button>(&row, "receive-messages codex:one").remove(0);
        let bounds = control.compute_bounds(&row).unwrap();
        press(f64::from(bounds.x() + bounds.width() / 2.0));
        assert!(
            case.called("sessions.transcript").is_empty(),
            "Even disabled controls are excluded from the open target"
        );
        let bounds = check.compute_bounds(&row).unwrap();
        let gap = f64::from(bounds.x() + bounds.width()) + 12.0;
        // A canceled press (e.g. scrolling) must not open a transcript.
        click.emit_by_name::<()>("pressed", &[&1i32, &gap, &y]);
        click.emit_by_name::<()>("stopped", &[]);
        click.emit_by_name::<()>("released", &[&1i32, &gap, &y]);
        assert!(case.called("sessions.transcript").is_empty());
        press(gap); // The rest of the gap opens, even with the title column hidden.
        case.pump(|case| !case.called("sessions.transcript").is_empty());
        assert!(case
            .app
            .with_state(|state| state.session_selection.is_empty()));
    }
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

/// A signed-in window opens on the full-width Sessions table, as in
/// v2026.11.23: its six default columns, Table display beside the search,
/// and no side panel, Home or Your machines.
fn a_signed_in_window_opens_on_the_sessions_table(runtime: &tokio::runtime::Runtime) {
    let case = Case::new(runtime);
    case.sign_in();
    case.app.show_window();
    case.settle();
    assert_eq!(case.app.page(), Page::Sessions);
    let shell = case.app.shell().unwrap();
    assert!(shell.pages.sessions.table.get_visible());
    assert!(shell.header_grouping.get_visible());
    let menu: gtk::MenuButton = named(&shell.pages.sessions.controls, "session-columns").remove(0);
    assert_eq!(menu.tooltip_text().as_deref(), Some("Table display"));
    let shown = case.window_labels();
    for column in ["Session", "Status", "Project", "Updated", "Messages", "Upload"] {
        assert!(shown.contains(&column.into()), "{column} heads a column: {shown:?}");
    }
    for gone in ["Home", "Your machines", "Topics"] {
        assert!(!shown.contains(&gone.into()), "{gone} is not shown: {shown:?}");
    }
}

fn own_removal_needs_explicit_workspace_capability(runtime: &tokio::runtime::Runtime) {
    use agent_relay_app::models::LocalSessionRow;
    let case = Case::new(runtime);
    case.answer("uploader.sessions.own_removal", json!({"updated": false}));
    case.sign_in();
    let row = LocalSessionRow {
        upload: Some(
            serde_json::from_value(upload_row(
                "codex",
                "one",
                "Fix login",
                "/w/api",
                true,
                "uploaded",
            ))
            .unwrap(),
        ),
        relay: None,
    };
    open_in_chat(&case, &row);
    let shell = case.app.shell().unwrap();
    let page = &shell.pages.sessions.transcript;
    let remove = buttons(&page.sidebar, "Remove my uploaded Cloud copy").remove(0);
    assert!(!remove.is_visible());
    assert!(case.called("uploader.sessions.own_removal").is_empty());

    let mut enabled = uploader();
    enabled["workspace_capabilities"] = json!({"own_upload_removal": true});
    case.answer(
        "uploader.status",
        check::<agent_relay_desktop_core::contract::method::UploaderStatus>(enabled),
    );
    case.app.refresh_uploader(false);
    case.pump(|case| case.app.with_state(|state| state.own_removal_capability));
    assert!(
        remove.is_visible(),
        "capability was true but the transcript control did not render"
    );
    assert!(widgets::<gtk::Switch>(&page.sidebar)
        .iter()
        .any(|switch| switch.is_visible()));

    let mut unknown_after_true = uploader();
    unknown_after_true["workspace_capabilities"] = json!({"own_upload_removal": "future"});
    case.answer("uploader.status", unknown_after_true);
    case.app.refresh_uploader(false);
    case.pump(|_| !remove.is_visible());
    let mut enabled_again = uploader();
    enabled_again["workspace_capabilities"] = json!({"own_upload_removal": true});
    case.answer("uploader.status", check::<agent_relay_desktop_core::contract::method::UploaderStatus>(enabled_again));
    case.app.refresh_uploader(false);
    case.pump(|_| remove.is_visible());

    case.desktop.answer.set(false);
    remove.emit_clicked();
    case.pump(|case| !case.desktop.asked.borrow().is_empty());
    assert_eq!(
        case.desktop.asked.borrow()[0].title,
        "Remove your uploaded Cloud copy?"
    );
    case.settle();
    assert!(case.called("uploader.sessions.own_removal").is_empty());

    case.desktop.answer.set(true);
    case.answer("uploader.sessions.own_removal", json!({"updated": false}));
    remove.emit_clicked();
    case.pump(|case| !case.called("uploader.sessions.own_removal").is_empty());
    let account = case.app.with_state(|state| state.account());
    assert_eq!(
        case.called("uploader.sessions.own_removal"),
        vec![json!({
            "expected_site_url": account.site_url.unwrap(),
            "expected_account_id": account.person.unwrap().id.unwrap(),
            "expected_workspace_id": account.workspace_id.unwrap(),
            "source": "codex", "session_id": "one"
        })]
    );
    case.pump(|_| {
        labels(&page.sidebar).contains(
            &"Could not remove your uploaded Cloud copy. Please try again later.".to_string(),
        )
    });
    assert!(case.app.with_state(|state| state.page_error.is_none()));
    assert!(case.called("uploader.sessions.delete").is_empty());
    assert!(case.called("uploader.sessions.exclude").is_empty());
    assert!(case.app.with_state(|state| state
        .sessions
        .iter()
        .any(|session| session.session_id == "one" && session.included)));

    case.answer("uploader.sessions.own_removal", json!({"updated": true}));
    remove.emit_clicked();
    case.pump(|case| case.called("uploader.sessions.own_removal").len() == 2);
    case.pump(|_| {
        labels(&page.sidebar).contains(&"Your uploaded Cloud copy was removed.".to_string())
    });
    assert!(!labels(&page.sidebar).contains(
        &"Could not remove your uploaded Cloud copy. Please try again later.".to_string()
    ));
    assert_eq!(case.called("uploader.sessions.delete").len(), 0);
    assert!(case.app.with_state(|state| state
        .sessions
        .iter()
        .any(|session| session.session_id == "one" && session.included)));

    let mut withdrawn = uploader();
    withdrawn["workspace_capabilities"] = json!({"own_upload_removal": true});
    withdrawn["enforced_settings"] = json!({"user_retroactive_delete": "false"});
    case.answer(
        "uploader.status",
        check::<agent_relay_desktop_core::contract::method::UploaderStatus>(withdrawn),
    );
    case.app.refresh_uploader(false);
    case.pump(|_| !remove.is_visible());

    let mut hidden = uploader();
    hidden["workspace_capabilities"] = json!({"own_upload_removal": false});
    case.answer(
        "uploader.status",
        check::<agent_relay_desktop_core::contract::method::UploaderStatus>(hidden),
    );
    case.app.refresh_uploader(false);
    case.pump(|_| !remove.is_visible());
    let mut unknown = uploader();
    unknown["workspace_capabilities"] = json!({"own_upload_removal": "future"});
    case.answer("uploader.status", unknown);
    case.app.refresh_uploader(false);
    case.settle();
    assert!(!remove.is_visible());
}

fn own_removal_disconnect_reports_failure(runtime: &tokio::runtime::Runtime) {
    use agent_relay_app::models::LocalSessionRow;
    let case = Case::new(runtime);
    let release = Arc::new(Notify::new());
    let started = Arc::new(std::sync::atomic::AtomicBool::new(false));
    case.answer(
        "uploader.sessions.own_removal",
        Answer::with({
            let release = release.clone();
            let started = started.clone();
            move |_| {
                let release = release.clone();
                let started = started.clone();
                async move {
                    started.store(true, Ordering::SeqCst);
                    release.notified().await;
                    Ok(json!({"updated": true}))
                }
            }
        }),
    );
    case.sign_in();
    let row = LocalSessionRow {
        upload: Some(
            serde_json::from_value(upload_row(
                "codex",
                "one",
                "Fix login",
                "/w/api",
                true,
                "uploaded",
            ))
            .unwrap(),
        ),
        relay: None,
    };
    open_in_chat(&case, &row);
    let mut enabled = uploader();
    enabled["workspace_capabilities"] = json!({"own_upload_removal": true});
    case.answer(
        "uploader.status",
        check::<agent_relay_desktop_core::contract::method::UploaderStatus>(enabled),
    );
    case.app.refresh_uploader(false);
    case.pump(|case| case.app.with_state(|state| state.own_removal_capability));
    let shell = case.app.shell().unwrap();
    let page = &shell.pages.sessions.transcript;
    let remove = buttons(&page.sidebar, "Remove my uploaded Cloud copy").remove(0);
    assert!(remove.is_visible());
    case.desktop.answer.set(true);
    assert!(
        remove.is_visible() && remove.is_sensitive(),
        "visible={} sensitive={} policy={} capability={}",
        remove.is_visible(),
        remove.is_sensitive(),
        case.app.with_state(|state| state.can_delete_from_cloud()),
        case.app.with_state(|state| state.own_removal_capability)
    );
    remove.emit_clicked();
    case.pump(|case| !case.desktop.asked.borrow().is_empty());
    case.pump(|_| started.load(Ordering::SeqCst));
    let other = LocalSessionRow {
        upload: Some(
            serde_json::from_value(upload_row(
                "codex", "two", "Other", "/w/api", true, "uploaded",
            ))
            .unwrap(),
        ),
        relay: None,
    };
    open_in_chat(&case, &other);
    open_in_chat(&case, &row);
    assert!(
        !remove.is_sensitive(),
        "reselecting an upload cannot start a second request"
    );
    case.app.on_connection(false, None);
    assert!(labels(&page.sidebar).contains(
        &"Could not remove your uploaded Cloud copy. Please try again later.".to_string()
    ));
    release.notify_one();
    case.settle();
    assert!(
        labels(&page.sidebar).contains(
            &"Could not remove your uploaded Cloud copy. Please try again later.".to_string()
        ),
        "labels={:?}",
        labels(&page.sidebar)
    );
    assert!(remove.is_sensitive());
}

fn own_removal_confirmation_does_not_cross_account(runtime: &tokio::runtime::Runtime) {
    use agent_relay_app::models::LocalSessionRow;
    for change_workspace in [false, true] {
        let case = Case::new(runtime);
        case.answer("uploader.sessions.own_removal", json!({"updated": true}));
        case.sign_in();
        let row = LocalSessionRow {
            upload: Some(serde_json::from_value(upload_row("codex", "one", "Fix login", "/w/api", true, "uploaded")).unwrap()),
            relay: None,
        };
        open_in_chat(&case, &row);
        let mut enabled = uploader();
        enabled["workspace_capabilities"] = json!({"own_upload_removal": true});
        case.answer("uploader.status", check::<agent_relay_desktop_core::contract::method::UploaderStatus>(enabled));
        case.app.refresh_uploader(false);
        case.pump(|case| case.app.with_state(|state| state.own_removal_capability));
        let shell = case.app.shell().unwrap();
        let remove = buttons(&shell.pages.sessions.transcript.sidebar, "Remove my uploaded Cloud copy").remove(0);
        case.desktop.answer.set(true);
        remove.emit_clicked();
        let mut another = workspace_snapshot();
        if change_workspace {
            another["account"]["workspace_id"] = json!("another-workspace");
        } else {
            another["account"]["person"]["id"] = json!("another-person");
        }
        case.app.on_status(serde_json::from_value(another).unwrap());
        assert!(!case.app.with_state(|state| state.own_removal_capability));
        assert!(!remove.is_visible());
        case.settle();
        assert!(case.called("uploader.sessions.own_removal").is_empty());
        if change_workspace {
            assert_eq!(case.app.with_state(|state| state.account().workspace_id), Some("another-workspace".into()));
        } else {
            assert_eq!(case.app.with_state(|state| state.account().person.and_then(|person| person.id)), Some("another-person".into()));
        }
    }
}

fn own_removal_reply_from_old_account_stays_unconfirmed(runtime: &tokio::runtime::Runtime) {
    use agent_relay_app::models::LocalSessionRow;
    let case = Case::new(runtime);
    let arrived = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    case.answer("uploader.sessions.own_removal", held_answer(arrived.clone(), release.clone(), json!({"updated": true})));
    case.sign_in();
    let row = LocalSessionRow {
        upload: Some(serde_json::from_value(upload_row("codex", "one", "Fix login", "/w/api", true, "uploaded")).unwrap()),
        relay: None,
    };
    open_in_chat(&case, &row);
    let mut enabled = uploader();
    enabled["workspace_capabilities"] = json!({"own_upload_removal": true});
    case.answer("uploader.status", check::<agent_relay_desktop_core::contract::method::UploaderStatus>(enabled));
    case.app.refresh_uploader(false);
    case.pump(|case| case.app.with_state(|state| state.own_removal_capability));
    let shell = case.app.shell().unwrap();
    let remove = buttons(&shell.pages.sessions.transcript.sidebar, "Remove my uploaded Cloud copy").remove(0);
    case.desktop.answer.set(true);
    remove.emit_clicked();
    case.pump(|case| case.called("uploader.sessions.own_removal").len() == 1);
    runtime.block_on(arrived.notified());
    let sent = &case.called("uploader.sessions.own_removal")[0];
    assert_eq!(sent["expected_account_id"], "user_1");
    let mut another = workspace_snapshot();
    another["account"]["person"]["id"] = json!("another-person");
    case.app.on_status(serde_json::from_value(another).unwrap());
    assert!(!remove.is_visible());
    release.notify_one();
    case.settle();
    assert!(!labels(&shell.pages.sessions.transcript.sidebar).contains(&"Your uploaded Cloud copy was removed.".to_string()));
    assert_eq!(case.called("uploader.sessions.own_removal").len(), 1);
}

pub const TESTS: &[(&str, Test)] = &[
    ("own_removal_reply_from_old_account_stays_unconfirmed", own_removal_reply_from_old_account_stays_unconfirmed),
    ("own_removal_confirmation_does_not_cross_account", own_removal_confirmation_does_not_cross_account),
    ("own_removal_disconnect_reports_failure", own_removal_disconnect_reports_failure),
    ("own_removal_needs_explicit_workspace_capability", own_removal_needs_explicit_workspace_capability),
    (
        "a_signed_in_window_opens_on_the_sessions_table",
        a_signed_in_window_opens_on_the_sessions_table,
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
    (
        "confirmed_cloud_delete_still_runs_after_hide_excludes_upload",
        confirmed_cloud_delete_still_runs_after_hide_excludes_upload,
    ),
    (
        "session_row_surface_opens_and_checkbox_lane_selects",
        session_row_surface_opens_and_checkbox_lane_selects,
    ),
    (
        "session_columns_customize_and_restore",
        session_columns_customize_and_restore,
    ),
    (
        "session_columns_resize_from_header_only",
        session_columns_resize_from_header_only,
    ),
    (
        "session_title_fills_available_width",
        session_title_fills_available_width,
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
        "sessions_message_orb_tracks_confirmed_availability",
        sessions_message_orb_tracks_confirmed_availability,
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
        "sessions_upload_icon_animates_only_while_uploading",
        sessions_upload_icon_animates_only_while_uploading,
    ),
    (
        "sessions_action_cursors_follow_sensitivity",
        sessions_action_cursors_follow_sensitivity,
    ),
    (
        "sessions_header_hover_previews_next_sort",
        sessions_header_hover_previews_next_sort,
    ),
    (
        "sessions_sort_by_headers_and_preserve_order_on_refresh",
        sessions_sort_by_headers_and_preserve_order_on_refresh,
    ),
    (
        "sessions_cloud_delete_requires_confirmation",
        sessions_cloud_delete_requires_confirmation,
    ),
    (
        "sessions_show_harness_model_and_reasoning",
        sessions_show_harness_model_and_reasoning,
    ),
    (
        "sessions_paginate_on_scroll_without_controls",
        sessions_paginate_on_scroll_without_controls,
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
        "groups_collapse_and_local_conversations_open",
        groups_collapse_and_local_conversations_open,
    ),
    (
        "chat_draws_an_image_posted_over_relay",
        chat_draws_an_image_posted_over_relay,
    ),
    (
        "chat_lists_the_skip_lead_and_draws_its_task_card",
        chat_lists_the_skip_lead_and_draws_its_task_card,
    ),
    (
        "conversations_follow_latest_and_leave_scrollback_in_place",
        conversations_follow_latest_and_leave_scrollback_in_place,
    ),
    (
        "group_checkboxes_select_only_their_group",
        group_checkboxes_select_only_their_group,
    ),
    (
        "bulk_messaging_mixed_selection_turns_all_on_then_off",
        bulk_messaging_mixed_selection_turns_all_on_then_off,
    ),
    (
        "local_sessions_group_search_and_toggle_relay",
        local_sessions_group_search_and_toggle_relay,
    ),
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
    (
        "a_right_click_outside_the_selection_acts_on_that_row",
        a_right_click_outside_the_selection_acts_on_that_row,
    ),
    (
        "an_uploaded_session_opens_in_cloud",
        an_uploaded_session_opens_in_cloud,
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

fn session_columns_resize_from_header_only(runtime: &tokio::runtime::Runtime) {
    use agent_relay_app::models::{SessionColumn, SessionColumnLayout, SESSION_COLUMNS_KEY};
    let case = Case::new(runtime);
    case.sign_in();
    let mut layout = case.app.session_columns();
    for column in [
        SessionColumn::Harness,
        SessionColumn::Model,
        SessionColumn::Reasoning,
    ] {
        layout.set_visible(column, true);
    }
    case.app.set_session_columns(layout);
    case.app.show_window();
    case.settle();
    let shell = case.app.shell().unwrap();
    let page = &shell.pages.sessions;
    let header = named::<gtk::Overlay>(&page.table, "session-header project")[0].clone();
    let handle = named::<gtk::Box>(&page.table, "resize-column project")[0].clone();
    assert!(named::<gtk::Box>(&page.list, "resize-column project").is_empty());
    assert_eq!(
        handle.cursor().unwrap().name().as_deref(),
        Some("col-resize")
    );
    let reference_bounds = handle.compute_bounds(&page.table).unwrap();
    for column in case.app.session_columns().visible() {
        let divider = &named::<gtk::Box>(&page.table, &format!("resize-column {}", column.id()))[0];
        let bounds = divider.compute_bounds(&page.table).unwrap();
        assert_eq!(
            bounds.y(),
            reference_bounds.y(),
            "{} divider must align vertically",
            column.title()
        );
        assert_eq!(
            bounds.height(),
            reference_bounds.height(),
            "{} divider must have equal height",
            column.title()
        );
    }
    let controllers = header.observe_controllers();
    let drag = (0..controllers.n_items())
        .filter_map(|i| controllers.item(i))
        .find_map(|item| item.downcast::<gtk::GestureDrag>().ok())
        .unwrap();
    let original = header.width();
    let rows = page.row_keys();
    drag.emit_by_name::<()>("drag-begin", &[&f64::from(header.width() - 5), &0.0f64]);
    drag.emit_by_name::<()>("drag-update", &[&85.0f64, &0.0f64]);
    case.settle();
    assert_eq!(header.width_request(), original + 85);
    let cell = named::<gtk::Overlay>(&page.list, "session-cell project codex:one")[0].clone();
    assert_eq!(cell.width_request(), original + 85);
    assert_eq!(
        cell.width(),
        header.width(),
        "Header and body allocations align"
    );
    assert!(
        !case.app.session_columns().has_widths(),
        "Preview must not write preferences"
    );
    let root = handle.root().unwrap();
    assert_eq!(
        root.focus().as_ref(),
        Some(handle.upcast_ref::<gtk::Widget>()),
        "A pointer resize focuses the grip so Escape can cancel it"
    );
    drag.emit_by_name::<()>("drag-end", &[&85.0f64, &0.0f64]);
    case.settle();
    assert_ne!(
        root.focus().as_ref(),
        Some(handle.upcast_ref::<gtk::Widget>()),
        "A finished pointer resize releases the grip's focus"
    );
    assert_eq!(
        case.app.session_columns().width(SessionColumn::Project),
        original + 85
    );
    assert_eq!(page.row_keys(), rows, "Resizing must not sort");
    assert!(case.called("sessions.transcript").is_empty());
    let reloaded = Preferences::load(case.app.prefs().path().to_owned());
    assert_eq!(
        SessionColumnLayout::from_value(reloaded.get(SESSION_COLUMNS_KEY)),
        case.app.session_columns()
    );
    drag.emit_by_name::<()>("drag-begin", &[&f64::from(header.width() - 5), &0.0f64]);
    drag.emit_by_name::<()>("drag-update", &[&-9000.0f64, &0.0f64]);
    assert_eq!(header.width_request(), 80);
    drag.emit_by_name::<()>("cancel", &[&None::<gtk::gdk::EventSequence>]);
    assert_eq!(header.width_request(), original + 85);
    assert_ne!(
        root.focus().as_ref(),
        Some(handle.upcast_ref::<gtk::Widget>()),
        "A cancelled pointer resize releases the grip's focus"
    );
    let key = handle
        .observe_controllers()
        .into_iter()
        .filter_map(Result::ok)
        .find_map(|item| item.downcast::<gtk::EventControllerKey>().ok())
        .unwrap();
    let press = |name: gtk::gdk::Key| {
        key.emit_by_name::<bool>(
            "key-pressed",
            &[&name, &0u32, &gtk::gdk::ModifierType::empty()],
        );
    };
    drag.emit_by_name::<()>("drag-begin", &[&f64::from(header.width() - 5), &0.0f64]);
    drag.emit_by_name::<()>("drag-update", &[&40.0f64, &0.0f64]);
    press(gtk::gdk::Key::Escape);
    assert_eq!(header.width_request(), original + 85);
    assert_ne!(
        root.focus().as_ref(),
        Some(handle.upcast_ref::<gtk::Widget>()),
        "Escape during a pointer resize releases the grip's focus"
    );
    drag.emit_by_name::<()>("drag-end", &[&40.0f64, &0.0f64]);
    assert_eq!(
        case.app.session_columns().width(SessionColumn::Project),
        original + 85,
        "A drag cancelled by Escape does not persist on release"
    );
    handle.grab_focus();
    press(gtk::gdk::Key::Right);
    press(gtk::gdk::Key::Escape);
    assert_eq!(
        root.focus().as_ref(),
        Some(handle.upcast_ref::<gtk::Widget>()),
        "Keyboard focus on the grip stays put"
    );
    let click = (0..controllers.n_items())
        .filter_map(|i| controllers.item(i))
        .find_map(|item| item.downcast::<gtk::GestureClick>().ok())
        .unwrap();
    click.emit_by_name::<()>(
        "pressed",
        &[&2i32, &f64::from(header.width() - 5), &10.0f64],
    );
    assert_eq!(
        case.app.session_columns().width(SessionColumn::Project),
        SessionColumn::Project.width()
    );
}

fn sessions_header_hover_previews_next_sort(runtime: &tokio::runtime::Runtime) {
    let case = Case::new(runtime);
    case.sign_in();
    let mut layout = case.app.session_columns();
    for column in [
        agent_relay_app::models::SessionColumn::Harness,
        agent_relay_app::models::SessionColumn::Model,
        agent_relay_app::models::SessionColumn::Reasoning,
    ] {
        layout.set_visible(column, true);
    }
    case.app.set_session_columns(layout);
    let shell = case.app.shell().unwrap();
    let page = &shell.pages.sessions;
    let title = named::<gtk::Button>(&page.table, "sort-session-Session")[0].clone();
    let updated = named::<gtk::Button>(&page.table, "sort-session-Updated")[0].clone();
    for name in ["Harness", "Model", "Reasoning"] {
        let button = named::<gtk::Button>(&page.table, &format!("sort-session-{name}"))[0].clone();
        assert!(button.is_sensitive());
        button.set_state_flags(gtk::StateFlags::PRELIGHT, false);
        assert!(labels(&button).contains(&"↑".into()));
        button.emit_clicked();
        assert!(labels(&button).contains(&"↓".into()));
        button.unset_state_flags(gtk::StateFlags::PRELIGHT);
        assert!(labels(&button).contains(&"↑".into()));
    }
    updated.emit_clicked();
    let original = page.row_keys();
    assert!(!labels(&title)
        .iter()
        .any(|label| label == "↑" || label == "↓"));
    assert!(labels(&updated).contains(&"↓".into()));
    updated.set_state_flags(gtk::StateFlags::PRELIGHT, false);
    assert!(labels(&updated).contains(&"↑".into()));
    assert_eq!(
        page.row_keys(),
        original,
        "Hovering only previews, never sorts"
    );
    updated.unset_state_flags(gtk::StateFlags::PRELIGHT);
    assert!(labels(&updated).contains(&"↓".into()));
    title.set_state_flags(gtk::StateFlags::PRELIGHT, false);
    assert!(labels(&title).contains(&"↑".into()));
    title.emit_clicked();
    assert!(
        labels(&title).contains(&"↓".into()),
        "After clicking ascending, preview descending while still hovered"
    );
    title.unset_state_flags(gtk::StateFlags::PRELIGHT);
    assert!(labels(&title).contains(&"↑".into()));
    title.set_state_flags(gtk::StateFlags::PRELIGHT, false);
    title.emit_clicked();
    assert!(labels(&title).contains(&"↑".into()));
    title.unset_state_flags(gtk::StateFlags::PRELIGHT);
    assert!(labels(&title).contains(&"↓".into()));
}

fn session_title_fills_available_width(runtime: &tokio::runtime::Runtime) {
    use agent_relay_app::models::SessionColumn;
    let case = Case::new(runtime);
    case.sign_in();
    case.app.show_window();
    let mut layout = case.app.session_columns();
    for column in layout.visible() {
        if !matches!(column, SessionColumn::Session | SessionColumn::Project) {
            layout.set_visible(column, false);
        }
    }
    layout.set_width(SessionColumn::Session, 240);
    layout.set_width(SessionColumn::Project, 100);
    case.app.set_session_columns(layout.clone());
    let shell = case.app.shell().unwrap();
    let page = &shell.pages.sessions;
    for last in [SessionColumn::Project, SessionColumn::Session] {
        if last == SessionColumn::Session {
            layout.move_to(SessionColumn::Project, SessionColumn::Session);
        }
        case.app.set_session_columns(layout.clone());
        // Rebuilding columns replaces the cells, while the header survives.
        // Observe native allocation within the same 300 ms budget as settle(),
        // without waiting for any expected width or for the widths to agree.
        let deadline = Instant::now() + Duration::from_millis(300);
        let current = || {
            let header = named::<gtk::Overlay>(&page.table, "session-header session")
                .first()?
                .clone();
            let project = named::<gtk::Overlay>(&page.table, "session-header project")
                .first()?
                .clone();
            let cell = named::<gtk::Overlay>(&page.list, "session-cell session codex:one")
                .first()
                .cloned()
                .or_else(|| {
                    named::<gtk::Overlay>(&page.list, "open-session codex:one")
                        .first()
                        .cloned()
                })?;
            let row = cell.ancestor(gtk::ListBoxRow::static_type())?;
            Some((header, project, cell, row))
        };
        let ready = |(header, project, cell, row): &(
            gtk::Overlay,
            gtk::Overlay,
            gtk::Overlay,
            gtk::Widget,
        )| {
            row.parent().as_ref() == Some(page.list.upcast_ref::<gtk::Widget>())
                && [
                    header.upcast_ref::<gtk::Widget>(),
                    project.upcast_ref(),
                    cell.upcast_ref(),
                    row,
                ]
                .iter()
                .all(|widget| widget.is_mapped() && widget.width() > 0 && widget.height() > 0)
        };
        let mut observed = None;
        let allocated = loop {
            if Instant::now() >= deadline {
                break false;
            }
            dispatch_one();
            observed = current();
            if observed.as_ref().is_some_and(&ready) {
                break true;
            }
        };
        let describe = |name: &str, widget: &gtk::Widget| {
            format!(
                "{name}: requested={}x{} allocated={}x{} mapped={} visible={} rooted={}",
                widget.width_request(),
                widget.height_request(),
                widget.width(),
                widget.height(),
                widget.is_mapped(),
                widget.is_visible(),
                widget.root().is_some()
            )
        };
        let describe_scroller = || {
            page.list
                .ancestor(gtk::ScrolledWindow::static_type())
                .map(|scroller| describe("scroller", &scroller))
                .unwrap_or_else(|| "scroller: missing from current list ancestry".into())
        };
        let diagnostic = observed
            .as_ref()
            .map(|(header, project, cell, row)| {
                format!(
                    "last={last:?}; {}; {}; {}; {}; {}; {}; row_keys={:?}",
                    describe("header", header.upcast_ref()),
                    describe("project", project.upcast_ref()),
                    describe("cell", cell.upcast_ref()),
                    describe("row", row),
                    describe("list", page.list.upcast_ref()),
                    describe_scroller(),
                    page.row_keys()
                )
            })
            .unwrap_or_else(|| {
                format!(
                    "last={last:?}; current header/project/cell/row missing; {}; {}; row_keys={:?}",
                    describe("list", page.list.upcast_ref()),
                    describe_scroller(),
                    page.row_keys()
                )
            });
        assert!(
            allocated,
            "No mapped positive current-row allocation within 300 ms: {diagnostic}"
        );
        let (header, project, cell, _) = observed.unwrap();
        assert_eq!(
            project.width(),
            layout.width(SessionColumn::Project),
            "{diagnostic}"
        );
        assert!(
            header.width() > layout.width(SessionColumn::Session),
            "Session takes spare space regardless of order: {diagnostic}"
        );
        assert_eq!(cell.width(), header.width(), "{diagnostic}");
    }
    layout.set_visible(SessionColumn::Project, false);
    case.app.set_session_columns(layout.clone());
    case.settle();
    let header = named::<gtk::Overlay>(&page.table, "session-header session")[0].clone();
    assert!(header.width() > 240);
    layout.set_visible(SessionColumn::Project, true);
    layout.set_width(SessionColumn::Session, 1200);
    layout.set_width(SessionColumn::Project, 1200);
    case.app.set_session_columns(layout);
    case.settle();
    assert_eq!(
        header.width(),
        1200,
        "Overflow preserves requested widths and scrolls"
    );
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
    let row = page.list.row_at_index(0).unwrap();
    let mut menu = case.app.session_menu_items(&row);
    let (_, action) = menu.remove(
        menu.iter()
            .position(|(label, _)| label == "Hide session")
            .unwrap(),
    );
    action.unwrap()();
    case.pump(|case| {
        case.app
            .with_state(|state| state.hiding_sessions.is_empty())
            && !included.load(Ordering::SeqCst)
    });
    assert!(page.row_keys().is_empty());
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
    let columns = named::<gtk::MenuButton>(&page.controls, "session-columns").remove(0);
    columns.popup();
    let show =
        named::<gtk::CheckButton>(&columns.popover().unwrap(), "show-hidden-sessions").remove(0);
    assert!(!show.is_active());
    show.set_active(true);
    case.settle();
    assert_eq!(page.row_keys(), ["codex:one"]);
    assert!(page
        .list
        .row_at_index(0)
        .unwrap()
        .has_css_class("session-hidden"));
    let receive = named::<gtk::Button>(&page.list, "receive-messages codex:one").remove(0);
    assert!(!receive.is_sensitive());
    let session = case.app.with_state(|state| state.local_sessions[0].clone());
    case.app.toggle_relay(&session, true);
    case.app.change_uploads(vec!["codex:one".into()], true);
    case.settle();
    assert!(case.called("agents.register").is_empty());
    assert!(case.called("uploader.sessions.include").is_empty());
    columns.popdown();
    named::<gtk::Button>(&page.list, "open-session codex:one")[0].emit_clicked();
    case.settle();
    assert!(!page.transcript.save.is_sensitive());
    assert!(!page.transcript.receive.is_sensitive());
    case.app
        .set_sessions_hidden(vec!["codex:one".into()], false);
    case.settle();
    assert!(!page
        .list
        .row_at_index(0)
        .unwrap()
        .has_css_class("session-hidden"));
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
    let shell = case.app.shell().unwrap();
    assert!(shell
        .pages
        .sessions
        .row_keys()
        .contains(&"codex:one".into()));
    assert!(labels(&shell.pages.sessions.list)
        .iter()
        .any(|label| label.contains("Cannot stop uploads")));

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
    use agent_relay_app::models::{SavedSessionViews, SessionColumn, SAVED_SESSION_VIEWS_KEY};
    let case = Case::new(runtime);
    case.sign_in();
    case.app.show_window();
    case.settle();
    case.app.set_session_search("updated:>=2026-10-08");
    case.app.set_session_grouping(1);
    let mut layout = case.app.session_columns();
    layout.set_width(SessionColumn::Session, 640);
    layout.set_visible(SessionColumn::Project, false);
    case.app.set_session_columns(layout);
    let expected = case.app.session_view_configuration();
    let shell = case.app.shell().unwrap();
    let menus = named::<gtk::MenuButton>(&shell.header_search, "saved-session-views");
    assert_eq!(menus.len(), 1, "One bookmark opens saved views");
    let menu = menus[0].clone();
    let bar: gtk::Box = named(&shell.header_search, "session-search-bar").remove(0);
    assert!(
        !menu.is_ancestor(&bar),
        "Saved views sits outside the search box"
    );
    assert!(named::<gtk::MenuButton>(&shell.header_search, "save-session-view").is_empty());
    assert!(!menu.has_css_class("bookmarked"));
    menu.popup();
    case.settle();
    let pop = menu.popover().unwrap();
    let save_current = buttons(&pop, "Save current view").remove(0);
    assert!(
        save_current.has_css_class("primary"),
        "Save current view uses the Agent Relay brand button"
    );
    save_current.emit_clicked();
    case.settle();
    let entry: gtk::Entry = named(&pop, "saved-view-name").remove(0);
    let confirm: gtk::Button = named(&pop, "confirm-save-session-view").remove(0);
    assert!(!confirm.is_sensitive());
    entry.set_text("Last week");
    named::<gtk::CheckButton>(&pop, "saved-view-default")[0].set_active(true);
    assert!(confirm.is_sensitive());
    // Enter in the name field is the same action as the Save button.
    entry.emit_activate();
    case.settle();
    assert!(!pop.is_visible());
    assert!(
        menu.has_css_class("bookmarked"),
        "Saving the current configuration fills the bookmark"
    );
    case.app.set_session_grouping(2);
    assert!(!menu.has_css_class("bookmarked"));
    case.app.set_session_grouping(1);
    assert!(
        menu.has_css_class("bookmarked"),
        "Returning to a saved configuration fills it again"
    );
    let persisted = Preferences::load(case.prefs_path.clone());
    let views = SavedSessionViews::from_value(persisted.get(SAVED_SESSION_VIEWS_KEY));
    let view = views.default_view().unwrap();
    assert_eq!(view.name, "Last week");
    assert_eq!(view.configuration, expected);
    let id = view.id;
    case.app.set_session_search("project:other");
    case.app.set_session_grouping(2);
    assert!(!menu.has_css_class("bookmarked"));
    menu.popup();
    case.settle();
    let pop = menu.popover().unwrap();
    named::<gtk::Button>(&pop, &format!("open-saved-view-{id}"))[0].emit_clicked();
    case.settle();
    assert_eq!(case.app.session_view_configuration(), expected);
    assert!(menu.has_css_class("bookmarked"));
    menu.popup();
    case.settle();
    let delete: gtk::Button = named(&pop, &format!("delete-saved-view-{id}")).remove(0);
    assert!(delete.is_focusable());
    assert!(delete.grab_focus());
    assert!(
        delete.is_focus(),
        "Delete receives keyboard focus even when another app has the active window"
    );
    delete.emit_clicked();
    case.settle();
    assert!(case.app.saved_session_views().views.is_empty());
    assert!(
        !menu.has_css_class("bookmarked"),
        "Deleting the matching view clears the bookmark"
    );
    assert_eq!(case.app.saved_session_views().default_id, None);
    assert!(labels(&pop).contains(&"Save a search and table layout to use it again.".to_owned()));
    let persisted = Preferences::load(case.prefs_path.clone());
    assert!(
        SavedSessionViews::from_value(persisted.get(SAVED_SESSION_VIEWS_KEY))
            .views
            .is_empty()
    );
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
    let title_shell = case.app.shell().unwrap();
    named::<gtk::Button>(&title_shell.pages.sessions.list, "open-session codex:one")[0]
        .emit_clicked();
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
        shell.pages.sessions.row_keys(),
        vec!["codex:one"],
        "Search sees the optimistic title"
    );
    assert_eq!(
        case.app
            .filtered_sessions()
            .iter()
            .map(|s| s.session_id.as_str())
            .collect::<Vec<_>>(),
        ["one"],
        "Filtered upload actions must use the same optimistic title as the table"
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
    let title_shell = case.app.shell().unwrap();
    named::<gtk::Button>(&title_shell.pages.sessions.list, "open-session codex:one")[0]
        .emit_clicked();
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
    let title_shell = case.app.shell().unwrap();
    named::<gtk::Button>(&title_shell.pages.sessions.list, "open-session codex:one")[0]
        .emit_clicked();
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
    let title_shell = case.app.shell().unwrap();
    named::<gtk::Button>(&title_shell.pages.sessions.list, "open-session codex:one")[0]
        .emit_clicked();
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
    assert!(named::<gtk::Button>(&page.list, "rename-session codex:one").is_empty());
    assert!(named::<gtk::Entry>(&page.list, "session-title-entry codex:one").is_empty());
    assert!(case.called("sessions.title.capability").is_empty());
    assert!(case.called("sessions.overview.get").is_empty());
    named::<gtk::Button>(&page.list, "open-session codex:one")[0].emit_clicked();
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
    named::<gtk::Button>(&page.list, "open-session codex:one")[0].emit_clicked();
    case.settle();
    let cancel = named::<gtk::Button>(heading, "cancel-session-title codex:one").remove(0);
    cancel.emit_clicked();
    for (name, appearance) in [("light", Appearance::Light), ("dark", Appearance::Dark)] {
        case.app.set_appearance(appearance);
        case.settle();
        render_title_header(&case, &format!("{name}-resting"));
        named::<gtk::Button>(heading, "rename-session codex:one")[0].emit_clicked();
        case.settle();
        assert_eq!(shell.header.height(), 64);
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
        vec![SharingMode::Selected.title().to_string()]
    );
    case.app.change_sharing(SharingMode::All);
    case.pump(|case| !case.called("uploader.sharing.set").is_empty());
    // Selected and spinning at once; every row stays clickable.
    assert_eq!(selected(&case), vec![SharingMode::All.title().to_string()]);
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
        vec![SharingMode::Selected.title().to_string()]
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
    assert!(labels.contains(&"Upload policy".to_string()));
    assert!(labels.contains(&SharingMode::All.title().to_string()));
    assert!(labels.contains(&SharingMode::All.explanation().to_string()));
    // The disclosure names the organization's policy, not the person's.
    assert!(labels.contains(&agent_relay_app::models::sharing_disclosure_copy::TITLE.to_string()));
    assert!(
        labels.contains(&agent_relay_app::models::settings_disclosure_policy(
            Some(SharingMode::All),
            SharingMode::All
        ))
    );
    // The other modes are not offered: the rows are removed, not locked.
    assert!(!labels.contains(&SharingMode::Selected.title().to_string()));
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
    // The disclosure comes before the rows and names the person's policy.
    let labels = case.settings_labels();
    let disclosure = labels
        .iter()
        .position(|label| label == agent_relay_app::models::sharing_disclosure_copy::TITLE)
        .expect("the sharing disclosure");
    let first_row = labels
        .iter()
        .position(|label| label == SharingMode::Selected.title())
        .expect("the first upload policy row");
    assert!(disclosure < first_row, "the disclosure follows the rows");
    for (title, detail) in agent_relay_app::models::sharing_disclosure_copy::points(
        &agent_relay_app::models::settings_disclosure_policy(None, SharingMode::Selected),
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
