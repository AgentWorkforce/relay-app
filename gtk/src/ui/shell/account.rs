//! The header's account button and its menu: who is signed in, the
//! workspace's connection, and Switch workspace, Update, Settings and Log out.

use super::Shell;
use crate::ui::app::{Action, App};
use crate::ui::state::{Page, Pane};
use crate::ui::widgets::{self, avatar, hbox, text, vbox, Dot, LabelStyle};
use gtk::prelude::*;
use gtk4 as gtk;

impl App {
    fn person(&self) -> (String, Option<String>, Option<String>) {
        self.with_state(|state| {
            let person = state.account().person.unwrap_or_default();
            let email = person.email.filter(|email| !email.is_empty());
            let name = person
                .name
                .filter(|name| !name.is_empty())
                .or(email.clone())
                .unwrap_or_else(|| "Signed in".into());
            (name, email, person.avatar_url)
        })
    }

    pub(super) fn render_account_button(&self, shell: &Shell) {
        let (name, email, avatar_url) = self.person();
        let user = avatar(&name, avatar_url.as_deref(), 20);
        user.set_widget_name("header-person-avatar");
        user.set_halign(gtk::Align::Center);
        user.set_valign(gtk::Align::Center);
        let row = hbox(8, &[]);
        row.set_widget_name("account-footer-content");
        row.append(&user);
        let label = text(&name, &[]).ellipsized();
        label.set_hexpand(true);
        row.append(&label);
        row.append(&widgets::icon("pan-down-symbolic", 10));
        shell.account_button.set_child(Some(&row));
        let email = email.unwrap_or_else(|| "Signed in".into());
        shell
            .account_button
            .set_tooltip_text(Some(&format!("Signed in as {email}")));
        widgets::name(
            &shell.account_button,
            &format!("Account: signed in as {email}"),
        );
    }

    pub(super) fn show_account_menu(&self) {
        let Some(shell) = self.shell() else {
            return;
        };
        let (name, email, avatar_url) = self.person();
        let has_name = self.with_state(|state| {
            state
                .account()
                .person
                .and_then(|person| person.name)
                .is_some_and(|name| !name.is_empty())
        });
        let popover = gtk::Popover::new();
        popover.set_parent(&shell.account_button);
        popover.set_position(gtk::PositionType::Bottom);
        let content = vbox(6, &[]);
        widgets::pad(&content, 14, None, None);
        crate::ui::zoom::size(&content, 270, -1);
        let who = hbox(10, &[]);
        who.append(&avatar(&name, avatar_url.as_deref(), 34));
        let words = vbox(2, &[]);
        if has_name {
            words.append(&text(&name, &["settings-row-title"]));
        }
        // Plain secondary text, as on the Mac: still selectable with the
        // mouse to copy, but never focused, so opening the menu does not
        // select it.
        let email_label = text(email.as_deref().unwrap_or("Signed in"), &["caption"]).copyable();
        email_label.set_widget_name("account-email");
        email_label.set_focusable(false);
        email_label.set_focus_on_click(false);
        words.append(&email_label);
        who.append(&words);
        content.append(&who);
        let (connection, workspace) =
            self.with_state(|state| (state.connection(), state.workspace_name()));
        let line = hbox(6, &[]);
        line.append(&Dot::colored(6, connection.color).widget);
        let words = text(
            &if connection.healthy {
                format!("Signed in · {workspace}")
            } else {
                connection.help
            },
            &["caption"],
        )
        .wrapped();
        words.set_hexpand(true);
        line.append(&words);
        content.append(&line);
        content.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        if self.with_state(|state| state.account().workspace_count.unwrap_or(0) > 1) {
            let weak = popover.downgrade();
            let run = self.on(App::confirm_workspace_sign_out);
            content.append(&widgets::labeled_button(
                "Switch workspace…",
                "view-grid-symbolic",
                &["flat"],
                move || {
                    if let Some(popover) = weak.upgrade() {
                        popover.popdown();
                    }
                    run();
                },
            ));
            content.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        }
        if self.with_state(|state| state.update_available()) {
            let weak = popover.downgrade();
            let open = self.on(|app| app.go(Page::Settings(Pane::General)));
            content.append(&widgets::labeled_button(
                "Update available",
                "software-update-available-symbolic",
                &["flat"],
                move || {
                    if let Some(popover) = weak.upgrade() {
                        popover.popdown();
                    }
                    open();
                },
            ));
        }
        let actions: [(&str, &str, &str, Action); 2] = [
            ("Settings…", "emblem-system-symbolic", "", |app| {
                app.go(Page::Settings(Pane::General))
            }),
            (
                "Log out…",
                "system-log-out-symbolic",
                "destructive",
                App::confirm_logout,
            ),
        ];
        let mut settings_item = None;
        for (title, icon_name, class, run) in actions {
            let run = self.on(run);
            let weak = popover.downgrade();
            let item = widgets::labeled_button(title, icon_name, &["flat", class], move || {
                if let Some(popover) = weak.upgrade() {
                    popover.popdown();
                }
                run();
            });
            if let Some(child) = item.child() {
                child.set_halign(gtk::Align::Start);
            }
            content.append(&item);
            settings_item.get_or_insert_with(|| item.clone());
        }
        popover.set_child(Some(&content));
        widgets::unparent_when_closed(&popover);
        popover.popup();
        // The first command takes the focus, never the email above it.
        if let Some(item) = settings_item {
            item.grab_focus();
        }
    }
}
