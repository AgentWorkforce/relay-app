//! Compact request rows with the existing redacted evidence on expansion.
use super::*;
use agent_relay_node::relay::request_log::RequestEntry;

impl App {
    pub(super) fn request_log_view(&self, column: &gtk::Box) {
        let problems = self.status_problems();
        if !problems.is_empty() {
            column.append(&text("Current problems", &["heading", "warn"]));
            let details = problems.join("\n\n");
            column.append(&text(&details, &[]).wrapped().copyable());
            column.append(&self.diagnostics_copy_button(details));
        }
        let heading = hbox(10, &[]);
        // Wraps rather than widening the page at a large zoom.
        let title =
            text(crate::models::DIAGNOSTICS_REQUESTS, &["settings-section-title"]).wrapped();
        title.set_hexpand(true);
        title.set_xalign(0.0);
        heading.append(&title);
        heading.append(&text(crate::models::DIAGNOSTICS_FAILURES_ONLY, &["secondary", "caption"]));
        let filter = gtk::Switch::new();
        widgets::action_cursor(&filter);
        widgets::name(&filter, crate::models::DIAGNOSTICS_FAILURES_ONLY);
        filter.set_valign(gtk::Align::Center);
        filter.set_active(self.with_state(|state| state.request_failures_only));
        let app = self.clone();
        filter.connect_active_notify(move |button| {
            app.update_state(|state| state.request_failures_only = button.is_active());
            app.render_settings();
        });
        heading.append(&filter);
        column.append(&heading);
        let (mut entries, selected, failures_only, error) = self.with_state(|state| {
            (
                state.request_entries.clone(),
                state.selected_request.clone(),
                state.request_failures_only,
                state.request_log_error.clone(),
            )
        });
        if let Some(error) = error {
            column.append(&text(&error, &["warn"]).wrapped());
        }
        if let Some(entry) = &selected {
            if !entries.iter().any(|item| item.id == entry.id) {
                entries.insert(0, entry.clone());
            }
        }
        entries.retain(|entry| !failures_only || entry.failed);
        if entries.is_empty() {
            column.append(&text(
                if failures_only {
                    "No failed requests."
                } else {
                    "No requests recorded yet."
                },
                &["secondary"],
            ));
        }
        let requests = vbox(0, &["settings-group"]);
        for entry in entries {
            let focused = selected.as_ref().is_some_and(|item| item.id == entry.id);
            requests.append(&self.request_log_row(entry, focused));
        }
        column.append(&requests);
    }

    fn request_log_row(&self, entry: RequestEntry, focused: bool) -> gtk::Expander {
        let status = request_status(&entry);
        let time = request_time(&entry);
        let title = format!(
            "{} · {} {}\n{} · {}{}",
            entry.service_name(),
            entry.method,
            entry.endpoint,
            time,
            status,
            entry
                .duration_ms
                .map(|ms| format!(" · {ms} ms"))
                .unwrap_or_default()
        );
        let row = gtk::Expander::new(None);
        row.set_widget_name(&entry.id);
        let label = request_heading(&entry, &time);
        row.add_css_class("request-compact");
        row.set_hexpand(true);
        row.set_label_widget(Some(&label));
        row.set_expanded(
            focused || self.with_state(|state| state.settings_details_open.contains(&entry.id)),
        );
        if focused {
            row.add_css_class("banner-warn");
        }
        let detail = vbox(8, &[]);
        let report = format!(
            "{title}\nRequest\n{}\nResponse\n{}",
            entry.request, entry.response
        );
        detail.append(&text(&report, &["monospace"]).wrapped().copyable());
        let copy = button(
            "Copy request details",
            &[],
            self.on(move |_| widgets::copy_to_clipboard(&report)),
        );
        detail.append(&copy);
        row.set_child(Some(&detail));
        let app = self.clone();
        row.connect_expanded_notify(move |row| {
            app.update_state(|state| {
                if row.is_expanded() {
                    state.settings_details_open.insert(entry.id.clone());
                } else {
                    state.settings_details_open.remove(&entry.id);
                    if state
                        .selected_request
                        .as_ref()
                        .is_some_and(|item| item.id == entry.id)
                    {
                        state.selected_request = None;
                    }
                }
            });
        });
        row
    }

    pub(super) fn restore_settings_scroll(
        &self,
        column: &gtk::Box,
        adjustment: gtk::Adjustment,
        position: f64,
    ) {
        let target = self.update_state(|state| {
            let jump = std::mem::take(&mut state.request_scroll);
            if !jump {
                return None;
            }
            state
                .selected_request
                .as_ref()
                .map(|entry| entry.id.clone())
        });
        let Some(target) = target else {
            glib::idle_add_local_once(move || adjustment.set_value(position));
            return;
        };
        let frames = std::cell::Cell::new(0);
        column.add_tick_callback(move |column, _| {
            frames.set(frames.get() + 1);
            let mut found = None;
            widgets::walk(column.upcast_ref(), &mut |widget| {
                if widget.widget_name().as_str() == target && widget.height() > 0 {
                    found = widget.compute_bounds(column);
                }
            });
            if let Some(bounds) = found {
                adjustment.set_value(bounds.y() as f64);
                return glib::ControlFlow::Break;
            }
            if frames.get() > 10 {
                glib::ControlFlow::Break
            } else {
                glib::ControlFlow::Continue
            }
        });
    }

    fn diagnostics_copy_button(&self, details: String) -> gtk::Button {
        let copied = self.with_state(|state| {
            state
                .diagnostics_copied_at
                .is_some_and(|at| at.elapsed() < Duration::from_secs(2))
        });
        let copy = gtk::Button::with_label(if copied { "Copied" } else { "Copy details" });
        widgets::action_cursor(&copy);
        let weak = self.downgrade();
        copy.connect_clicked(move |copy| {
            copy.clipboard().set_text(&details);
            let Some(app) = weak.upgrade() else {
                return;
            };
            let copied_at = std::time::Instant::now();
            app.update_state(|state| state.diagnostics_copied_at = Some(copied_at));
            copy.set_label("Copied");
            let weak = weak.clone();
            glib::timeout_add_local_once(Duration::from_secs(2), move || {
                let Some(app) = weak.upgrade() else {
                    return;
                };
                let expired = app.update_state(|state| {
                    if state.diagnostics_copied_at == Some(copied_at) {
                        state.diagnostics_copied_at = None;
                        true
                    } else {
                        false
                    }
                });
                if expired && app.page() == Page::Settings(Pane::Diagnostics) {
                    app.render_settings();
                }
            });
        });
        copy
    }
}

fn request_status(entry: &RequestEntry) -> String {
    entry
        .status
        .map(|status| format!("HTTP {status}"))
        .unwrap_or_else(|| {
            if entry.duration_ms.is_none() {
                "Pending"
            } else if entry.failed {
                "Failed"
            } else {
                "Completed"
            }
            .into()
        })
}

fn request_time(entry: &RequestEntry) -> String {
    chrono::DateTime::from_timestamp_millis(entry.started_at_ms as i64)
        .map(|time| {
            time.with_timezone(&chrono::Local)
                .format("%H:%M:%S")
                .to_string()
        })
        .unwrap_or_default()
}

fn request_heading(entry: &RequestEntry, time: &str) -> gtk::Box {
    let label = hbox(12, &["request-compact-row"]);
    let dot = widgets::Dot::colored(
        6,
        if entry.failed {
            widgets::Color::Orange
        } else if entry.duration_ms.is_none() {
            widgets::Color::Grey
        } else {
            widgets::Color::Green
        },
    )
    .widget;
    if entry.failed {
        dot.add_css_class("request-failed-dot");
    }
    label.append(&dot);
    let endpoint = text(
        &format!("{} {}", entry.method, entry.endpoint),
        &["request-endpoint", "monospace"],
    )
    .ellipsized();
    endpoint.set_hexpand(true);
    label.append(&endpoint);
    let timestamp = text(time, &["secondary"]);
    timestamp.set_width_chars(8);
    label.append(&timestamp);
    let status = text(
        &entry
            .status
            .map(|code| code.to_string())
            .unwrap_or_else(|| {
                if entry.duration_ms.is_none() {
                    "Pending"
                } else if entry.failed {
                    "Failed"
                } else {
                    "Completed"
                }
                .into()
            }),
        if entry.failed {
            &["warn"]
        } else {
            &["secondary"]
        },
    );
    super::super::zoom::size(&status, 52, -1);
    label.append(&status);
    let duration = text(
        &entry
            .duration_ms
            .map(|ms| format!("{ms} ms"))
            .unwrap_or_else(|| "—".into()),
        &["secondary"],
    );
    super::super::zoom::size(&duration, 64, -1);
    duration.set_xalign(1.0);
    label.append(&duration);
    label
}
