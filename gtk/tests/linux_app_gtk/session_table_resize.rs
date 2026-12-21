//! Real table allocation across live window resizes, using only the fake core.
use super::*;
use agent_relay_app::models::{SessionColumn, SessionColumnLayout, SESSION_COLUMNS_KEY};

// Every platform must exercise the real 1008-pixel table at 1280 client pixels.
// Windows CI provisions a supported display mode before this harness starts.
pub(super) const WIDE_WINDOW_WIDTH: i32 = 1280;

/// USER32 setup verifies physical work area and DPI; also check the actual
/// GDK application's coordinate space before running Windows CI fixtures.
pub(super) fn ci_display_ready() -> bool {
    if !cfg!(windows) || std::env::var("GITHUB_ACTIONS").as_deref() != Ok("true") {
        return true;
    }
    let Some(display) = gtk::gdk::Display::default() else {
        return false;
    };
    let monitors = display.monitors();
    for index in 0..monitors.n_items() {
        if let Some(monitor) = monitors.item(index).and_downcast::<gtk::gdk::Monitor>() {
            eprintln!(
                "Windows CI GDK monitor {index}: application_pixels={:?}, scale_factor={}",
                monitor.geometry(),
                monitor.scale_factor()
            );
        }
    }
    let ready = monitors
        .item(0)
        .and_downcast::<gtk::gdk::Monitor>()
        .is_some_and(|monitor| {
            // geometry() already uses application pixels; do not divide by scale again.
            monitor.geometry().width() >= 1440 && monitor.geometry().height() >= 900
        });
    if !ready {
        eprintln!("Windows GUI CI requires logical monitor space for1280x800 plus native frame; display setup failed");
    }
    ready
}

#[track_caller]
pub(super) fn set_window_size(case: &Case, width: i32, height: i32) {
    let window = case.app.window();
    window.unmaximize();
    window.set_default_size(width, height);
    if cfg!(windows) {
        // GDK's Win32 backend applies a changed default size when mapping,
        // rather than resizing an already shown window. Keep the same window
        // and table controls; Linux and macOS exercise the live resize path.
        window.set_visible(false);
        window.present();
    }
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        dispatch_one();
        if (window.width() - width).abs() <= 8 {
            case.settle();
            return;
        }
    }
    let table = case.app.shell().map(|shell| {
        let root = &shell.agent_chats.root;
        let horizontal = root
            .first_child()
            .and_downcast::<gtk::ScrolledWindow>()
            .map(|outer| (outer.hadjustment().upper(), outer.hadjustment().page_size()));
        (root.width(), root.height(), horizontal)
    });
    panic!(
        "resize timeout at {}: requested={width}x{height}, allocated={}x{}, mapped={}, active={}, table(width,height,scroll)={table:?}",
        std::panic::Location::caller(), window.width(), window.height(), window.is_mapped(), window.is_active()
    );
}

fn table_fits_live_resize_without_changing_display(runtime: &tokio::runtime::Runtime) {
    let case = Case::seeded(
        runtime,
        |_| {},
        Arc::new(FakeService::default()),
        |prefs| {
            let mut layout = SessionColumnLayout::default();
            // A saved custom width must survive both compact and flexible layouts.
            layout.set_width(SessionColumn::Session, 340);
            prefs.set(SESSION_COLUMNS_KEY, layout.value()).unwrap();
        },
    );
    case.sign_in();
    case.pump(|case| !case.chats().is_empty());
    let display_before = case.app.session_view_configuration();
    let stored_before = Preferences::load(case.prefs_path.clone())
        .get(SESSION_COLUMNS_KEY)
        .cloned();
    assert!(
        stored_before.is_some(),
        "Exercise persisted Display choices"
    );
    let shell = case.app.shell().unwrap();
    let outer = shell
        .agent_chats
        .root
        .first_child()
        .and_downcast::<gtk::Overlay>()
        .and_then(|overlay| overlay.child())
        .and_downcast::<gtk::ScrolledWindow>()
        .expect("The actual outer table scroller");
    let window = case.app.window();
    let mut retained_row = None;
    for (width, machine_visible) in [
        (980, false),
        (WIDE_WINDOW_WIDTH, true),
        (1100, true),
        (980, false),
    ] {
        // Keep the same window and table controls: recreating either would miss
        // the resize callback and compact-to-wide restoration regression.
        set_window_size(&case, width, 800);
        assert!(window.is_mapped());
        assert!(shell.agent_chats.root.width() > 0);
        let horizontal = outer.hadjustment();
        println!(
            "resize {width}: window={}, table={}, upper={}, page_size={}",
            window.width(),
            shell.agent_chats.root.width(),
            horizontal.upper(),
            horizontal.page_size()
        );
        assert!(
            horizontal.page_size() > 0.0,
            "Measure an allocated viewport"
        );
        assert!(
            horizontal.upper() <= horizontal.page_size() + 2.0,
            "Table overflows at {width}: upper={}, page_size={}",
            horizontal.upper(),
            horizontal.page_size()
        );
        let mut headers = Vec::new();
        walk(shell.agent_chats.root.upcast_ref(), &mut |widget| {
            if widget.has_css_class("session-table-header") {
                headers.push(widget.clone());
            }
        });
        assert_eq!(headers.len(), 1, "Inspect the real table header");
        let mut allocated_machine = false;
        walk(&headers[0], &mut |widget| {
            if let Some(label) = widget.downcast_ref::<gtk::Label>() {
                if label.text() == "Machine" {
                    allocated_machine |= label.is_mapped() && label.width() > 0;
                }
            }
        });
        assert_eq!(
            allocated_machine, machine_visible,
            "Machine header at {width}"
        );
        let session_button =
            super::pages::named::<gtk::Button>(&shell.agent_chats.root, "agent-chat codex:one")
                .pop()
                .unwrap();
        if width == WIDE_WINDOW_WIDTH {
            retained_row = Some(session_button.clone());
        }
        if width == 1100 {
            assert_eq!(
                Some(session_button),
                retained_row,
                "A width-only change must retain the real row controls"
            );
        }
        assert_eq!(
            case.app.session_view_configuration(),
            display_before,
            "Resize must not change Display configuration at {width}"
        );
        assert_eq!(
            Preferences::load(case.prefs_path.clone()).get(SESSION_COLUMNS_KEY),
            stored_before.as_ref(),
            "Resize must not persist the temporary projection at {width}"
        );
    }
    assert!(case.called("settings.set").is_empty());
}

fn row(case: &Case, key: &str) -> gtk::Widget {
    let shell = case.app.shell().unwrap();
    let button =
        super::pages::named::<gtk::Button>(&shell.agent_chats.root, &format!("agent-chat {key}"))
            .pop()
            .unwrap();
    let mut widget = button.upcast::<gtk::Widget>();
    while !widget.has_css_class("session-table-row") {
        widget = widget.parent().unwrap();
    }
    widget
}

fn upload_cell(case: &Case, key: &str, title: &str) -> gtk::Box {
    let mut found = Vec::new();
    walk(&row(case, key), &mut |widget| {
        if widget
            .tooltip_text()
            .is_some_and(|text| text.starts_with(title))
        {
            if let Some(cell) = widget.downcast_ref::<gtk::Box>() {
                found.push(cell.clone());
            }
        }
    });
    assert_eq!(found.len(), 1, "Find the actual upload cell for {key}");
    found.pop().unwrap()
}

fn glyph_alpha(cell: &gtk::Box) -> Vec<u8> {
    let mut texture = None;
    walk(cell.upcast_ref(), &mut |widget| {
        if let Some(picture) = widget.downcast_ref::<gtk::Picture>() {
            texture = picture.paintable().and_downcast::<gtk::gdk::Texture>();
        }
    });
    let texture = texture.expect("A bundled glyph is actually rendered");
    let mut rgba = vec![0; texture.width() as usize * texture.height() as usize * 4];
    texture.download(&mut rgba, texture.width() as usize * 4);
    rgba.chunks_exact(4).map(|pixel| pixel[3]).collect()
}

fn optional_columns_fit_1008_and_keep_saved_display(runtime: &tokio::runtime::Runtime) {
    let case = Case::seeded(
        runtime,
        |_| {},
        Arc::new(FakeService::default()),
        |prefs| {
            let mut layout = SessionColumnLayout::default();
            layout.set_visible(SessionColumn::Model, true);
            layout.set_visible(SessionColumn::Directory, true);
            prefs.set(SESSION_COLUMNS_KEY, layout.value()).unwrap();
        },
    );
    case.sign_in();
    let saved = Preferences::load(case.prefs_path.clone())
        .get(SESSION_COLUMNS_KEY)
        .cloned();
    set_window_size(&case, WIDE_WINDOW_WIDTH, 800);
    case.pump(|case| case.app.window().width() == WIDE_WINDOW_WIDTH && !case.chats().is_empty());
    case.settle();
    let shell = case.app.shell().unwrap();
    assert_eq!(
        shell.agent_chats.root.width(),
        1008,
        "Every platform must allocate the actual full-width table"
    );
    let outer = shell
        .agent_chats
        .root
        .first_child()
        .and_downcast::<gtk::Overlay>()
        .and_then(|overlay| overlay.child())
        .and_downcast::<gtk::ScrolledWindow>()
        .unwrap();
    let adjustment = outer.hadjustment();
    assert!(
        adjustment.upper() <= adjustment.page_size() + 2.0,
        "Optional columns overflow: upper={}, page={}",
        adjustment.upper(),
        adjustment.page_size()
    );
    let session =
        super::pages::named::<gtk::Button>(&shell.agent_chats.root, "agent-chat codex:one")
            .pop()
            .unwrap();
    assert!(
        session.parent().unwrap().width() >= 120,
        "The allocated Session cell respects its minimum"
    );
    let mut header = None;
    walk(shell.agent_chats.root.upcast_ref(), &mut |widget| {
        if widget.has_css_class("session-table-header") {
            header = Some(widget.clone());
        }
    });
    let header_labels = labels(&header.unwrap());
    assert!(!header_labels.iter().any(|label| label == "Model"));
    let mut display = None;
    walk(
        shell.agent_chats.search_controls.upcast_ref(),
        &mut |widget| {
            if let Some(button) = widget.downcast_ref::<gtk::MenuButton>() {
                if button.label().as_deref() == Some("Display") {
                    display = Some(button.clone());
                }
            }
        },
    );
    let display = display.unwrap();
    display.popup();
    let popover = display.popover().unwrap();
    let mut hidden_note = None;
    let mut hidden_choices = Vec::new();
    walk(popover.upcast_ref(), &mut |widget| {
        if let Some(label) = widget.downcast_ref::<gtk::Label>() {
            if label.text() == "Some columns are hidden until the window is wider." {
                hidden_note = Some(label.clone());
            }
        }
        if let Some(choice) = widget.downcast_ref::<gtk::ToggleButton>() {
            if choice.is_active()
                && choice.label().is_some_and(|title| {
                    !header_labels.iter().any(|header| header == title.as_str())
                })
            {
                hidden_choices.push(choice.clone());
            }
        }
    });
    let hidden_note = hidden_note.unwrap();
    assert!(hidden_note.is_visible());
    assert!(
        hidden_choices
            .iter()
            .any(|choice| choice.label().as_deref() == Some("Model")),
        "Display retains the selected-but-temporarily-hidden Model column"
    );
    // More than one selected optional column can
    // be hidden. Clear ALL hidden selections, then restore EACH of them;
    // the note describes any hidden selection, not specifically Model.
    for choice in &hidden_choices {
        choice.set_active(false);
    }
    assert!(
        !hidden_note.is_visible(),
        "No hidden selected columns means no misleading note"
    );
    for choice in &hidden_choices {
        choice.set_active(true);
    }
    assert!(
        hidden_note.is_visible(),
        "Explain why a selected column remains hidden at this width"
    );
    assert_eq!(
        Preferences::load(case.prefs_path.clone()).get(SESSION_COLUMNS_KEY),
        saved.as_ref()
    );
    display.popdown();
}

fn compact_uploads_expose_full_state_and_distinct_glyphs(runtime: &tokio::runtime::Runtime) {
    let case = Case::new(runtime);
    case.sign_in();
    set_window_size(&case, 980, 800);
    case.pump(|case| {
        case.app.window().width() == 980 && case.chats().contains(&"codex:one".into())
    });
    case.settle();
    case.app.update_state(|state| {
        let upload = state
            .sessions
            .iter_mut()
            .find(|upload| upload.session_id == "one")
            .unwrap();
        upload.status = agent_relay_desktop_core::contract::account::UploadShareStatus::Waiting;
        upload.upload_hold_until_ms = Some(chrono::Utc::now().timestamp_millis() + 600_000);
    });
    case.app.render_sessions();
    case.settle();
    let waiting = upload_cell(&case, "codex:one", "Uploads in ");
    let full = waiting
        .tooltip_text()
        .unwrap()
        .split('\n')
        .next()
        .unwrap()
        .to_string();
    super::cobrand::assert_read_out_as(&waiting, &format!("Upload for Fix login: {full}"));
    assert!(
        !full.starts_with("In "),
        "Accessible wording keeps the full upload state"
    );
    let indexing = upload_cell(&case, "codex:thread-1", "Indexing");
    assert_ne!(
        glyph_alpha(&waiting),
        glyph_alpha(&indexing),
        "Waiting and Indexing differ by shape, not just color"
    );
    case.app.update_state(|state| {
        state.stopping.insert("codex:one".into());
    });
    case.app.render_sessions();
    let deleting = upload_cell(&case, "codex:one", "Deleting…");
    super::cobrand::assert_read_out_as(&deleting, "Upload for Fix login: Deleting…");
    assert_eq!(
        deleting.tooltip_text().as_deref(),
        Some("Deleting…\nDeleting the cloud copy and stopping future uploads")
    );
    assert!(
        labels(&deleting).is_empty(),
        "The compact icon keeps its complete accessible status"
    );
}

pub const TESTS: &[(&str, Test)] = &[
    (
        "optional_columns_fit_1008_and_keep_saved_display",
        optional_columns_fit_1008_and_keep_saved_display,
    ),
    (
        "compact_uploads_expose_full_state_and_distinct_glyphs",
        compact_uploads_expose_full_state_and_distinct_glyphs,
    ),
    (
        "table_fits_live_resize_without_changing_display",
        table_fits_live_resize_without_changing_display,
    ),
];
