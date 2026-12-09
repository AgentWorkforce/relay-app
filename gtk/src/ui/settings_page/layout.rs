//! Settings scrolling column layout.

use super::*;

/// The settings pane's scrolling column.
pub struct SettingsPage {
    pub scroller: gtk::ScrolledWindow,
    pub column: gtk::Box,
    pub(super) holder: widgets::Column,
}

impl SettingsPage {
    pub fn build() -> SettingsPage {
        let (column, holder) = widgets::column(688);
        holder.set_fill(true);
        holder.set_halign(gtk::Align::Center);
        holder.set_hexpand(true);
        super::super::zoom::spacing(&column, 24);
        widgets::pad(&column, 24, None, None);
        column.add_css_class("settings-content");
        SettingsPage {
            scroller: widgets::scrolled(&holder),
            holder,
            column,
        }
    }
}
