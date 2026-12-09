//! Actual detail controls against the synthetic core; no provider is launched.
use super::*;
use agent_relay_app::models::{
    LocalSessionRow, SESSION_DETAILS_OPEN_KEY, SESSION_DETAILS_WIDTH_KEY,
};

fn session(case: &Case, id: &str) -> LocalSessionRow {
    LocalSessionRow {
        upload: None,
        relay: case.app.with_state(|state| {
            state
                .local_sessions
                .iter()
                .find(|session| session.target.key().ends_with(id))
                .cloned()
        }),
    }
}

fn controller<
    T: IsA<gtk::EventController> + gtk::glib::object::IsA<gtk::glib::Object> + Clone + 'static,
>(
    widget: &impl IsA<gtk::Widget>,
) -> T {
    let controllers = widget.as_ref().observe_controllers();
    (0..controllers.n_items())
        .filter_map(|index| controllers.item(index))
        .filter_map(|item| item.downcast::<T>().ok())
        .last()
        .expect("the real control has its handler")
}

pub fn width_and_fold_survive_actions(runtime: &tokio::runtime::Runtime) {
    let case = Case::seeded(
        runtime,
        |_| {},
        Arc::new(FakeService::default()),
        |prefs| {
            prefs.set(SESSION_DETAILS_WIDTH_KEY, json!(415)).unwrap();
            prefs.set(SESSION_DETAILS_OPEN_KEY, json!(true)).unwrap();
        },
    );
    case.sign_in();
    case.app.window().set_default_size(1400, 900);
    open_in_chat(&case, &session(&case, "c-2"));
    let shell = case.app.shell().unwrap();
    let controls = &shell.pages.chat.controls;
    let mut handle = None;
    walk(controls.pane.upcast_ref(), &mut |widget| {
        if widget.has_css_class("session-details-resizer") {
            handle = Some(widget.clone());
        }
    });
    let handle = handle.unwrap();
    let keys: gtk::EventControllerKey = controller(&handle);
    let read_width = || {
        Preferences::load(case.prefs_path.clone())
            .get(SESSION_DETAILS_WIDTH_KEY)
            .and_then(Value::as_i64)
    };
    keys.emit_by_name::<bool>(
        "key-pressed",
        &[
            &gtk::gdk::Key::Left,
            &0u32,
            &gtk::gdk::ModifierType::SHIFT_MASK,
        ],
    );
    assert_eq!(read_width(), Some(367));
    keys.emit_by_name::<bool>(
        "key-pressed",
        &[
            &gtk::gdk::Key::Right,
            &0u32,
            &gtk::gdk::ModifierType::empty(),
        ],
    );
    assert_eq!(read_width(), Some(383));
    let drag: gtk::GestureDrag = controller(&handle);
    drag.emit_by_name::<()>("drag-begin", &[&0.0f64, &0.0f64]);
    drag.emit_by_name::<()>("drag-update", &[&100_000.0f64, &0.0f64]);
    assert_eq!(read_width(), Some(480));
    drag.emit_by_name::<()>("drag-update", &[&(-100_000.0f64), &0.0f64]);
    assert_eq!(read_width(), Some(260));
    let click: gtk::GestureClick = controller(&handle);
    click.emit_by_name::<()>("pressed", &[&2i32, &0.0f64, &0.0f64]);
    assert_eq!(read_width(), Some(320));
    shell.pages.chat.details.set_active(false);
    open_in_chat(&case, &session(&case, "thread-1"));
    assert!(
        !shell.pages.chat.details.is_active(),
        "Session selection preserves the person's fold choice"
    );
    assert_eq!(
        Preferences::load(case.prefs_path.clone()).get(SESSION_DETAILS_OPEN_KEY),
        Some(&json!(false))
    );
    assert!(case.called("agents.rename").is_empty());
    assert!(case.called("uploader.sessions.include").is_empty());
}

pub fn inline_rename_drops_stale_blur(runtime: &tokio::runtime::Runtime) {
    let case = Case::new(runtime);
    case.sign_in();
    open_in_chat(&case, &session(&case, "c-2"));
    let shell = case.app.shell().unwrap();
    let page = &shell.pages.sessions.transcript;
    let focus: gtk::EventControllerFocus = controller(&page.agent_name);
    focus.emit_by_name::<()>("enter", &[]);
    page.agent_name.set_text("must-not-rename-next-session");
    open_in_chat(&case, &session(&case, "thread-1"));
    focus.emit_by_name::<()>("leave", &[]);
    case.settle();
    assert!(case.called("agents.rename").is_empty());
    open_in_chat(&case, &session(&case, "c-2"));
    focus.emit_by_name::<()>("enter", &[]);
    page.agent_name.set_text("cancelled-edit");
    let keys: gtk::EventControllerKey = controller(&page.agent_name);
    keys.emit_by_name::<bool>(
        "key-pressed",
        &[
            &gtk::gdk::Key::Escape,
            &0u32,
            &gtk::gdk::ModifierType::empty(),
        ],
    );
    focus.emit_by_name::<()>("leave", &[]);
    assert_eq!(page.agent_name.text(), "web");
    assert!(case.called("agents.rename").is_empty());
    focus.emit_by_name::<()>("enter", &[]);
    page.agent_name.set_text(" @WEBBY ");
    page.agent_name.emit_activate();
    case.pump(|case| !case.called("agents.rename").is_empty());
    assert_eq!(
        case.called("agents.rename")[0],
        json!({"name": "web", "new_name": "webby"})
    );
    focus.emit_by_name::<()>("leave", &[]);
    assert_eq!(
        case.called("agents.rename").len(),
        1,
        "Return followed by blur commits once"
    );
}
