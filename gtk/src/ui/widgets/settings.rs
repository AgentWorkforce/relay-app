//! Shared Settings section, row and divider geometry.
use super::*;

pub fn settings_section(title: &str, description: Option<&str>) -> (gtk::Box, gtk::Box) {
    let outer = vbox(10, &[]);
    // An untitled section is a card alone, as the design draws it.
    if !title.is_empty() || description.is_some() {
        let heading = vbox(3, &[]);
        if !title.is_empty() {
            heading.append(&text(title, &["settings-section-title"]));
        }
        if let Some(description) = description {
            heading.append(&text(description, &["settings-section-description"]).wrapped());
        }
        outer.append(&heading);
    }
    let group = vbox(0, &["settings-group"]);
    outer.append(&group);
    (outer, group)
}

pub fn settings_divider(group: &gtk::Box, _inset: i32) {
    let line = gtk::Separator::new(gtk::Orientation::Horizontal);
    zoom::margins(&line, 0, 0, 0, 0);
    group.append(&line);
}

pub fn settings_icon(icon_name: &str) -> gtk::Widget {
    let holder = gtk::CenterBox::new();
    add_classes(&holder, &["settings-icon"]);
    holder.set_center_widget(Some(&icon(icon_name, 16)));
    zoom::size(&holder, 24, 28);
    holder.set_visible(false);
    holder.upcast()
}

/// Icon, title and detail, then `accessory` at the end, or under the text
/// when the row is too narrow for both (see [`Reflow`]). Returns the row and
/// its text column, for notices added later.
pub fn settings_row(
    title: &str,
    detail: &str,
    icon_name: &str,
    accessory: Option<&gtk::Widget>,
    extra: &[gtk::Widget],
) -> (gtk::Box, gtk::Box) {
    let row = hbox(16, &[]);
    row.add_css_class("settings-row");
    pad(&row, 12, Some(16), None);
    row.append(&settings_icon(icon_name));
    let words = vbox(2, &[]);
    words.set_hexpand(true);
    words.append(&text(title, &["settings-row-title"]).wrapped());
    if !detail.is_empty() {
        words.append(&text(detail, &["settings-row-detail"]).wrapped());
    }
    for widget in extra {
        words.append(widget);
    }
    row.append(&Reflow::settings_row(&words, accessory));
    (row, words)
}
