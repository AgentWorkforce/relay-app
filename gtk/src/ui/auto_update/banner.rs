//! Where an automatic install shows itself: the notification (Later and
//! Update now where the desktop shows buttons; clicking it opens Software
//! updates in Settings), the banner under the header for when notifications
//! are off, and Software updates' Later button.
use super::{schedule, App};
use crate::ui::state::{Page, Pane};
use crate::ui::state::UpdateState;
use crate::ui::widgets::{self, button, hbox, text};
use agent_relay_node::relay::contract::connection::CoreNotification;
use gtk::prelude::*;
use gtk4 as gtk;

/// The link the notification carries: the app opens Software updates in
/// Settings for it instead of a browser.
pub const SETTINGS_LINK: &str = "agent-relay-desktop-internal:settings/software-updates";
/// The banner's widget name.
const BANNER: &str = "automatic-update";
const TITLE: &str = "Agent Relay update";

impl App {
    /// Sends `body`, with Later when an install is `scheduled`, and Update
    /// now.
    pub(super) fn notify_update(&self, body: &str, scheduled: bool) {
        #[cfg(not(windows))]
        if let Some(application) = gtk::gio::Application::default() {
            let shown = gtk::gio::Notification::new(TITLE);
            shown.set_body(Some(body));
            shown.set_default_action("app.update-settings");
            if scheduled {
                shown.add_button("Later", "app.update-later");
            }
            shown.add_button("Update now", "app.update-now");
            application.send_notification(Some(BANNER), &shown);
            return;
        }
        // Windows toasts carry the link only: clicking opens Settings, where
        // Later and Update are, as the banner does.
        let _ = scheduled;
        self.inner.desktop.notify(&CoreNotification {
            title: TITLE.into(),
            body: body.to_owned(),
            link: Some(SETTINGS_LINK.into()),
        });
    }

    /// Software updates in Settings, from the notification.
    pub(in crate::ui) fn show_update_settings(&self) {
        self.show_window();
        self.go(Page::Settings(Pane::About));
    }

    /// Shows the banner while an automatic install is scheduled or a
    /// downloaded update waits for Update now, and refreshes the bar.
    pub(super) fn render_update_notices(&self) {
        self.render_status_bar();
    }

    /// The banner under the header: the scheduled install's or the
    /// prepared update's message, with Later (scheduled only) and Update
    /// now.
    pub(in crate::ui) fn render_update_banner(&self, root: &gtk::Box) {
        let mut child = root.first_child();
        while let Some(widget) = child {
            child = widget.next_sibling();
            if widget.widget_name() == BANNER {
                root.remove(&widget);
            }
        }
        let (available, version, message) = self.with_state(|state| {
            (
                state.update_state == UpdateState::Available,
                state.update_release.as_ref().map(|release| release.version.clone()),
                state.update_message.clone(),
            )
        });
        let (scheduled, ready) = schedule(|schedule| {
            let scheduled = schedule.current.is_some();
            let ready = version.is_some() && schedule.offered == version;
            (scheduled, ready)
        });
        let (true, Some(message)) = (available && (scheduled || ready), message) else {
            return;
        };
        let banner = hbox(12, &["banner-neutral"]);
        widgets::pad(&banner, 10, Some(24), None);
        banner.set_widget_name(BANNER);
        let words = text(&message, &["caption"]);
        words.set_wrap(true);
        words.set_hexpand(true);
        banner.append(&words);
        if scheduled {
            banner.append(&button("Later", &[], self.on(App::automatic_update_later)));
        }
        banner.append(&button("Update now", &["primary"], self.on(App::update_action)));
        // Under the header and its separator.
        let separator = root.first_child().and_then(|header| header.next_sibling());
        root.insert_child_after(&banner, separator.as_ref());
    }

    /// Software updates' buttons: Later while an automatic install is
    /// scheduled, then `action`.
    pub(in crate::ui) fn append_update_actions(&self, accessory: &gtk::Box, action: &gtk::Button) {
        let available = self.with_state(|state| state.update_state == UpdateState::Available);
        if available && schedule(|schedule| schedule.current.is_some()) {
            accessory.append(&button("Later", &[], self.on(App::automatic_update_later)));
        }
        accessory.append(action);
    }
}
