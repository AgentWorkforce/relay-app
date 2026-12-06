//! A row of the left panel: icon or leading widget, title, an optional
//! tag, an availability dot and a count.

use super::{action_cursor, add_classes, grouped, hbox, icon, name, text, Color, Dot, LabelStyle};
use gtk::prelude::*;
use gtk4 as gtk;

/// What a sidebar row shows beside its title.
#[derive(Default)]
pub struct RowExtras {
    pub icon: Option<&'static str>,
    pub leading: Option<gtk::Widget>,
    pub selected: bool,
    pub count: Option<usize>,
    pub live: bool,
    pub badge: Option<&'static str>,
    /// A word after the title, such as Default or This computer.
    pub tag: Option<String>,
}

pub fn sidebar_row(title: &str, extras: RowExtras, on: impl Fn() + 'static) -> gtk::Button {
    let row = gtk::Button::new();
    action_cursor(&row);
    add_classes(
        &row,
        &["sidebar-row", if extras.selected { "selected" } else { "" }],
    );
    let content = hbox(9, &[]);
    if let Some(leading) = &extras.leading {
        content.append(leading);
    } else if let Some(icon_name) = extras.icon {
        content.append(&icon(icon_name, 16));
    }
    let title_label = text(title, &["row-title"]).ellipsized();
    title_label.set_hexpand(true);
    content.append(&title_label);
    if let Some(tag) = &extras.tag {
        content.append(&text(tag, &["caption", "secondary"]));
    }
    if let Some(badge) = extras.badge {
        let indicator = Dot::colored(6, Color::Accent).widget;
        indicator.set_tooltip_text(Some(&format!("{badge} available")));
        name(&indicator, &format!("{badge} available"));
        content.append(&indicator);
    }
    if let Some(count) = extras.count {
        let counted = hbox(4, &[]);
        if extras.live {
            counted.append(&Dot::colored(5, Color::Green).widget);
        }
        counted.append(&text(&grouped(count), &["count"]));
        content.append(&counted);
    }
    row.set_child(Some(&content));
    row.connect_clicked(move |_| on());
    name(&row, title);
    row
}
