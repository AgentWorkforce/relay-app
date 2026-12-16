//! An explicit availability path until GTK has the macOS Tasks view.
use super::App;
use crate::ui::{widgets, zoom};
use gtk::prelude::*;
use gtk4 as gtk;

#[cfg(windows)]
const TITLE: &str = "Tasks unavailable on Windows";
#[cfg(not(windows))]
const TITLE: &str = "Tasks unavailable on Linux";
const DETAIL: &str = "The Tasks view is not available in this app yet. Use Agent Relay Desktop on macOS to view, create, edit and complete workspace tasks, or spawn an agent for a task.";

pub(super) fn button(app: &App) -> gtk::Button {
    let unavailable = app.on(|app| {
        app.inner.desktop.inform(app.window(), TITLE, DETAIL);
    });
    let button = widgets::button("Tasks", &["flat"], unavailable);
    button.set_tooltip_text(Some(TITLE));
    button.set_valign(gtk::Align::Center);
    zoom::size(&button, -1, 44);
    button
}
