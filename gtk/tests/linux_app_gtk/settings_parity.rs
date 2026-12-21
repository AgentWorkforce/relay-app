use super::*;
use chrono::TimeZone;

pub(super) fn diagnostics_has_one_heading_and_single_line_request_columns(
    runtime: &tokio::runtime::Runtime,
) {
    let case = Case::new(runtime);
    case.sign_in();
    case.app.show_window();
    let entry = |id: &str, hour, minute, second| {
        let started = chrono::Local
            .with_ymd_and_hms(2026, 12, 9, hour, minute, second)
            .single()
            .expect("fixture local time")
            .timestamp_millis();
        json!({"id": id, "started_at_ms": started, "service": "Cloud", "method": "GET",
            "endpoint": "https://example.invalid/a/very/long/workspace/path", "request": "{}", "response": "{}",
            "status": 503, "duration_ms": 650, "failed": true})
    };
    case.core.answer(
        "diagnostics.requests",
        json!({"entries": [
            entry("thin-digits", 11, 11, 11), entry("wide-digits", 8, 8, 8)
        ]}),
    );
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
            headings, 3,
            "One sidebar destination, the title bar's crumb and one content heading"
        );
        let mut rows = Vec::new();
        walk(&shell.settings.column.clone().upcast(), &mut |widget| {
            if widget.has_css_class("request-compact-row") {
                rows.push(widget.clone().downcast::<gtk::Box>().unwrap());
            }
        });
        assert_eq!(rows.len(), 2);
        let mut columns = Vec::new();
        for (row, clock) in rows.iter().zip(["11:11:11", "08:08:08"]) {
            let fields = labels(row);
            assert!(fields[0].starts_with("GET "));
            assert_eq!(&fields[1..], &[clock, "503", "650 ms"]);
            let mut previous_right = 0.0;
            let mut bounds = Vec::new();
            walk(&row.clone().upcast(), &mut |widget| {
                if let Some(label) = widget.downcast_ref::<gtk::Label>() {
                    let area = label.compute_bounds(row).unwrap();
                    assert!(
                        area.x() >= previous_right,
                        "request columns must not overlap"
                    );
                    previous_right = area.x() + area.width();
                    if !label.has_css_class("request-endpoint") {
                        let (text_width, text_height) = label.layout().pixel_size();
                        assert!(
                            text_width <= label.width(),
                            "metadata must fit its allocated width"
                        );
                        assert!(
                            text_height <= label.height(),
                            "metadata must fit its allocated height"
                        );
                        bounds.push((area.x(), area.width()));
                    }
                }
            });
            columns.push(bounds);
        }
        assert_eq!(
            columns[0], columns[1],
            "different clock digits must not move any metadata column"
        );
    }
}
