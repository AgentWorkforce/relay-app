//! How the Inbox's detail answers a question with ready answers: Yes and
//! No, a button per choice, or tick boxes and Submit, each with the agent's
//! label and description; a question that allows another answer adds the
//! field. The Mac's `answerControls` in `OwnerInboxDetail.swift`.

use super::super::OwnerInboxPage;
use crate::models::{
    owner_inbox_answer_style, owner_inbox_choice_note, OwnerInboxAnswerStyle, OWNER_INBOX_NO,
    OWNER_INBOX_OTHER_PLACEHOLDER, OWNER_INBOX_SUBMIT, OWNER_INBOX_TICK_OTHER_PLACEHOLDER,
    OWNER_INBOX_TYPE_ANSWER, OWNER_INBOX_YES,
};
use crate::ui::app::App;
use crate::ui::widgets::{self, hbox, text, vbox, LabelStyle};
use agent_relay_desktop_core::contract::owner_inbox::{OwnerInboxChoice, OwnerInboxItem};
use gtk::prelude::*;
use gtk4 as gtk;

impl App {
    /// A question's answer controls, appended to the decision bar.
    pub(super) fn owner_inbox_answer(&self, bar: &gtk::Box, page: &OwnerInboxPage, item: &OwnerInboxItem, busy: bool) {
        let id = item.request_id.as_str();
        let mut other = OWNER_INBOX_OTHER_PLACEHOLDER;
        match owner_inbox_answer_style(item) {
            OwnerInboxAnswerStyle::Text => {
                bar.append(&self.owner_inbox_answer_row(page, item, busy, OWNER_INBOX_TYPE_ANSWER));
                return;
            }
            OwnerInboxAnswerStyle::YesNo { yes, no } => {
                let row = hbox(8, &[]);
                row.set_homogeneous(true);
                for (word, choice, class) in [(OWNER_INBOX_NO, no, "owner-inbox-choice"), (OWNER_INBOX_YES, yes, "primary")] {
                    let button = self.owner_inbox_choice_button(id, choice, word, busy);
                    button.add_css_class(class);
                    button.add_css_class("owner-inbox-decide");
                    row.append(&button);
                }
                bar.append(&row);
            }
            OwnerInboxAnswerStyle::Pick => {
                let column = vbox(6, &[]);
                for choice in &item.choices {
                    let button = self.owner_inbox_choice_button(id, choice, &choice.label, busy);
                    button.add_css_class("owner-inbox-choice");
                    column.append(&button);
                }
                bar.append(&column);
            }
            OwnerInboxAnswerStyle::Tick => {
                bar.append(&self.owner_inbox_ticks(page, id, item, busy));
                other = OWNER_INBOX_TICK_OTHER_PLACEHOLDER;
            }
        }
        if item.allow_other {
            // A text view has no placeholder, so the hint shows above it.
            bar.append(&text(other, &["caption", "secondary"]).wrapped());
            bar.append(&self.owner_inbox_answer_row(page, item, busy, other));
        }
    }

    /// A tick box per choice, with its description under it, and Submit.
    fn owner_inbox_ticks(&self, page: &OwnerInboxPage, id: &str, item: &OwnerInboxItem, busy: bool) -> gtk::Box {
        let picked = self.with_state(|state| state.owner_inbox.picked_on(id).to_vec());
        let column = vbox(6, &[]);
        for choice in &item.choices {
            let tick = gtk::CheckButton::with_label(&choice.label);
            tick.set_active(picked.contains(&choice.id));
            tick.set_sensitive(!busy);
            widgets::action_cursor(&tick);
            let (request_id, choice_id) = (id.to_string(), choice.id.clone());
            let toggle = self.on(move |app| app.toggle_owner_inbox_choice(&request_id, &choice_id));
            tick.connect_toggled(move |_| toggle());
            column.append(&tick);
            if let Some(note) = owner_inbox_choice_note(choice, &choice.label) {
                let under = text(&note, &["caption", "secondary"]).wrapped();
                under.set_xalign(0.0);
                crate::ui::zoom::margins(&under, 0, 0, 0, 28);
                column.append(&under);
            }
        }
        let submit = gtk::Button::with_label(OWNER_INBOX_SUBMIT);
        submit.add_css_class("primary");
        submit.add_css_class("owner-inbox-decide");
        widgets::action_cursor(&submit);
        {
            // `update_owner_inbox_controls` turns it on once a tick can go.
            let mut controls = page.controls.borrow_mut();
            controls.request_id = id.to_string();
            controls.submit = Some(submit.clone());
        }
        let ticked = id.to_string();
        let send = self.on(move |app| app.submit_owner_inbox_choices(&ticked));
        submit.connect_clicked(move |_| send());
        column.append(&submit);
        column
    }

    /// A choice as a button that answers with it in one tap. Yes and No
    /// keep the agent's own label and description under them.
    fn owner_inbox_choice_button(&self, id: &str, choice: &OwnerInboxChoice, title: &str, busy: bool) -> gtk::Button {
        let button = gtk::Button::new();
        button.set_child(Some(&choice_label(choice, title)));
        button.set_sensitive(!busy);
        widgets::action_cursor(&button);
        let name = if title == choice.label { title.to_string() } else { format!("{title}, {}", choice.label) };
        widgets::name(&button, &name);
        button.set_widget_name(title);
        if let Some(shell) = self.shell() {
            let mut controls = shell.owner_inbox.controls.borrow_mut();
            controls.request_id = id.to_string();
            controls.choices.push(button.clone());
        }
        let id = id.to_string();
        let choice_id = choice.id.clone();
        let answer = self.on(move |app| app.answer_owner_inbox_choice(&id, &choice_id));
        button.connect_clicked(move |_| answer());
        button
    }
}

/// A choice's title, with the agent's label (under Yes or No) and its
/// description under it.
fn choice_label(choice: &OwnerInboxChoice, title: &str) -> gtk::Box {
    let column = vbox(2, &[]);
    let heading = text(title, &[]).wrapped();
    heading.set_xalign(0.0);
    column.append(&heading);
    if let Some(note) = owner_inbox_choice_note(choice, title) {
        let under = text(&note, &["caption", "secondary"]).wrapped();
        under.set_xalign(0.0);
        column.append(&under);
    }
    column
}
