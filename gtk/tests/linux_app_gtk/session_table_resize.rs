//! Real table allocation across live window resizes, using only the fake core.
use super::*;
use agent_relay_app::models::{SessionColumn, SessionColumnLayout, SESSION_COLUMNS_KEY};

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
        .and_downcast::<gtk::ScrolledWindow>()
        .expect("The actual outer table scroller");
    let window = case.app.window();
    window.unmaximize();
    for (width, machine_visible) in [(980, false), (1280, true), (1100, true), (980, false)] {
        // Keep the same mapped window and table: recreating either would miss
        // the resize callback and compact-to-wide restoration regression.
        window.set_default_size(width, 800);
        case.pump(|_| (window.width() - width).abs() <= 8);
        case.settle();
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

pub const TESTS: &[(&str, Test)] = &[(
    "table_fits_live_resize_without_changing_display",
    table_fits_live_resize_without_changing_display,
)];
