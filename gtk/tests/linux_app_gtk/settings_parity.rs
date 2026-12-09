use super::*;

pub(super) fn diagnostics_has_one_heading_and_single_line_request_columns(
    runtime: &tokio::runtime::Runtime,
) {
    let case = Case::new(runtime);
    case.sign_in();
    case.app.show_window();
    case.core.answer("diagnostics.requests", json!({"entries": [{
        "id": "parity-row", "started_at_ms": 0, "service": "Cloud", "method": "GET",
        "endpoint": "https://example.invalid/a/very/long/workspace/path", "request": "{}", "response": "{}",
        "status": 503, "duration_ms": 650, "failed": true
    }]}));
    case.app.go(Page::Settings(Pane::Diagnostics));
    case.app.refresh_request_log();
    case.pump(|case| {
        case.app
            .with_state(|state| !state.request_entries.is_empty())
    });
    let shell = case.app.shell().unwrap();
    for width in [980, 1200] {
        case.app.window().set_default_size(width, 780);
        case.settle();
        assert!(
            !shell.topbar.is_visible(),
            "Settings owns its content heading"
        );
        let mut headings = 0;
        walk(case.app.window().upcast_ref(), &mut |widget| {
            if let Some(label) = widget.downcast_ref::<gtk::Label>() {
                if label.is_mapped() && label.label() == "Diagnostics" {
                    headings += 1;
                }
            }
        });
        assert_eq!(
            headings, 2,
            "One sidebar destination and one content heading"
        );
        let mut row = None;
        walk(&shell.settings.column.clone().upcast(), &mut |widget| {
            if widget.has_css_class("request-compact-row") {
                row = widget.clone().downcast::<gtk::Box>().ok();
            }
        });
        let row = row.expect("rendered request row");
        let fields = labels(&row);
        assert!(fields[0].starts_with("GET "));
        assert_eq!(fields[1].len(), 8);
        assert_eq!(fields[1].matches(':').count(), 2);
        assert_eq!(&fields[2..], &["503", "650 ms"]);
        let mut previous_right = 0.0;
        walk(&row.clone().upcast(), &mut |widget| {
            if let Some(label) = widget.downcast_ref::<gtk::Label>() {
                assert_eq!(label.layout().line_count(), 1);
                let bounds = label.compute_bounds(&row).unwrap();
                assert!(bounds.x() >= previous_right);
                previous_right = bounds.x() + bounds.width();
            }
        });
    }
}
