//! Table cells mirror the Mac's SessionTableAppearance.swift.
use super::*;

pub(super) fn badge(source: &str) -> gtk::Widget {
    let root = gtk::Overlay::new();
    root.set_halign(gtk::Align::Start);
    root.set_valign(gtk::Align::Center);
    crate::ui::zoom::size(&root, 24, 24);
    let avatar = hbox(0, &["session-table-avatar"]);
    crate::ui::zoom::size(&avatar, 18, 18);
    avatar.set_halign(gtk::Align::Start);
    avatar.set_valign(gtk::Align::Start);
    root.set_child(Some(&avatar));
    let source = if matches!(source, "claudecode" | "claude-code") {
        "claude"
    } else {
        source
    };
    let badge = widgets::agent_tile(source, 14, 14);
    badge.add_css_class("session-table-badge");
    badge.set_halign(gtk::Align::End);
    badge.set_valign(gtk::Align::End);
    root.add_overlay(&badge);
    root.upcast()
}

pub(super) fn status(value: &str) -> gtk::Widget {
    use crate::ui::widgets::{Color, Dot};
    let active = value == "Active";
    let root = hbox(6, &["session-table-status"]);
    root.add_css_class(if active {
        "active"
    } else if value == "Idle" {
        "idle"
    } else {
        "ended"
    });
    let dot = Dot::new(7);
    dot.set(
        Some(if active || value == "Idle" {
            Color::Green
        } else {
            Color::Grey
        }),
        value != "Archived",
    );
    root.append(&dot.widget);
    root.append(&text(
        value,
        if active { &["text"] } else { &["secondary"] },
    ));
    root.upcast()
}

pub(super) fn upload(app: &App, row: &LocalSessionRow, icon_only: bool) -> gtk::Widget {
    let root = hbox(6, &[]);
    let Some(upload) = &row.upload else {
        if icon_only {
            root.append(&widgets::glyph("clock", 14, "secondary"));
        } else {
            root.append(&text("Indexing", &["secondary"]));
        }
        root.set_tooltip_text(Some("Indexing"));
        widgets::name(&root, &format!("Upload for {}: Indexing", row.title()));
        return root.upcast();
    };
    let (state, stopping) = app.with_state(|s| {
        (
            SessionUploadState::of(upload, s.status.as_ref()),
            s.stopping.contains(&row.key()),
        )
    });
    let (symbol, color) = if stopping {
        ("stop.circle", "secondary")
    } else {
        match state {
            SessionUploadState::Uploaded => ("checkmark.circle", "green"),
            SessionUploadState::Local => ("externaldrive", "secondary"),
            SessionUploadState::Waiting => ("hourglass", "orange"),
            _ => (state.symbol(), "accent"),
        }
    };
    if state == SessionUploadState::Uploading && !stopping {
        root.append(&widgets::upload_activity_icon(14));
    } else {
        root.append(&widgets::glyph(symbol, 14, color));
    }
    let full_label = if stopping {
        "Deleting…".into()
    } else {
        crate::models::upload_label(state, upload, chrono::Utc::now().timestamp_millis())
    };
    let detail = if stopping {
        "Deleting the cloud copy and stopping future uploads"
    } else {
        state.detail()
    };
    let label = full_label
        .replace("Uploads in", "In")
        .replace("Uploading…", "Uploading");
    if !icon_only {
        root.append(&text(&label, &["secondary"]).ellipsized());
    }
    widgets::name(&root, &format!("Upload for {}: {full_label}", row.title()));
    root.set_tooltip_text(Some(&format!("{full_label}\n{detail}")));
    root.upcast()
}

pub(super) fn session(app: &App, row: &LocalSessionRow, holder: &gtk::Box, depth: usize) {
    let open = gtk::Button::new();
    open.add_css_class("flat");
    open.set_hexpand(true);
    open.set_widget_name(&format!("agent-chat {}", row.key()));
    widgets::name(&open, &row.title());
    let line = hbox(8, &[]);
    crate::ui::zoom::margins(&line, 0, 0, 0, depth.min(6) as i32 * 14);
    line.append(&badge(&row.icon_source()));
    let words = vbox(4, &[]);
    words.set_valign(gtk::Align::Center);
    words.set_hexpand(true);
    words.append(&text(&row.title(), &["row-title"]).ellipsized());
    let provider = row
        .relay
        .as_ref()
        .and_then(|s| s.registration.as_ref())
        .map(|r| format!("@{}", r.name))
        .unwrap_or_else(|| crate::models::source_name(&row.source()));
    let project = row.project();
    words.append(
        &text(
            &if project.is_empty() {
                provider
            } else {
                format!("{provider} · {project}")
            },
            &["caption", "secondary"],
        )
        .ellipsized(),
    );
    if app.session_hidden(&row.key()) {
        words.append(&text("Hidden", &["caption", "secondary"]));
    }
    if let Some(label) = super::labels::label(app, row) {
        let audience = text(&label, &["caption", "secondary"]).ellipsized();
        widgets::name(&audience, &format!("Who can read {}: {label}", row.title()));
        audience.set_tooltip_text(Some(&label));
        words.append(&audience);
    }
    line.append(&words);
    open.set_child(Some(&line));
    let (app, row) = (app.clone(), row.clone());
    open.connect_clicked(move |_| app.open_session_conversation(&row));
    holder.append(&open);
}
