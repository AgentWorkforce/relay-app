//! "More" at the bottom of a Settings page: a plain row with a chevron,
//! collapsed until clicked, with what the design leaves out of the page
//! below it. The Mac's `SettingsMoreDisclosure` draws the same.

use super::*;
use crate::models::SETTINGS_MORE;

/// Starts the `settings_details_open` key that remembers a page's More is
/// open; leaving the page forgets it.
pub const MORE_KEY_PREFIX: &str = "more:";

/// The name of the More row's button, for tests and accessibility.
pub const MORE_NAME: &str = "settings-more";

impl App {
    /// Appends More to `column`, with `build` filling what it reveals. The
    /// content is built either way and shown only while More is open.
    pub(super) fn settings_more(&self, column: &gtk::Box, pane: Pane, build: impl FnOnce(&gtk::Box)) {
        let key = format!("{MORE_KEY_PREFIX}{}", pane.title());
        let open = self.with_state(|state| state.settings_details_open.contains(&key));
        let outer = vbox(24, &[]);
        let toggle = gtk::Button::new();
        toggle.set_widget_name(MORE_NAME);
        widgets::add_classes(&toggle, &["flat", "settings-more"]);
        widgets::action_cursor(&toggle);
        toggle.set_halign(gtk::Align::Fill);
        let label = hbox(6, &[]);
        label.append(&text(SETTINGS_MORE, &["settings-section-title"]));
        let chevron = icon(if open { "pan-down-symbolic" } else { "pan-end-symbolic" }, 12);
        chevron.add_css_class("secondary");
        label.append(&chevron);
        label.append(&widgets::spacer());
        toggle.set_child(Some(&label));
        toggle.update_state(&[gtk::accessible::State::Expanded(Some(open))]);
        let content = vbox(24, &[]);
        build(&content);
        content.set_visible(open);
        let weak = self.downgrade();
        let shown = content.downgrade();
        toggle.connect_clicked(move |toggle| {
            let (Some(app), Some(content)) = (weak.upgrade(), shown.upgrade()) else {
                return;
            };
            let open = !content.is_visible();
            content.set_visible(open);
            chevron.set_icon_name(Some(if open { "pan-down-symbolic" } else { "pan-end-symbolic" }));
            toggle.update_state(&[gtk::accessible::State::Expanded(Some(open))]);
            app.update_state(|state| {
                if open {
                    state.settings_details_open.insert(key.clone());
                } else {
                    state.settings_details_open.remove(&key);
                }
            });
        });
        outer.append(&toggle);
        outer.append(&content);
        column.append(&outer);
    }
}
