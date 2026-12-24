//! The same person-selected inbox/chat pairing as the macOS Claude inbox sheet.
use super::app::App;
use super::widgets::{button, hbox, text, vbox, LabelStyle};
use agent_relay_desktop_core::contract::claude_chat::{
    ClaudeInboxBindParams, ClaudeInboxOptions, ClaudeInboxUnlinkParams,
};
use agent_relay_desktop_core::contract::method::{
    ClaudeInboxBind, ClaudeInboxOptionsRead, ClaudeInboxUnlink,
};
use agent_relay_node::relay::contract::NoParams;
use gtk::prelude::*;
use gtk4 as gtk;

impl App {
    pub(in crate::ui) fn open_claude_inboxes(&self) {
        let dialog = gtk::Dialog::builder()
            .transient_for(&self.inner.window)
            .modal(true)
            .title("Claude Chat inboxes")
            .default_width(560)
            .build();
        dialog.add_button("Done", gtk::ResponseType::Close);
        dialog.connect_response(|dialog, _| dialog.close());
        let content = vbox(16, &[]);
        super::zoom::margins(&content, 24, 24, 24, 24);
        content.append(&text("Loading inboxes…", &[]));
        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vscrollbar_policy(gtk::PolicyType::Automatic)
            .propagate_natural_height(true)
            .max_content_height(420)
            .child(&content)
            .build();
        dialog.content_area().append(&scroll);
        let generation = self.with_state(|state| state.generation);
        dialog.present();
        self.call::<ClaudeInboxOptionsRead>(NoParams {}, move |app, result| {
            if !dialog.is_visible() {
                return;
            }
            while let Some(child) = content.first_child() {
                content.remove(&child);
            }
            if app.with_state(|state| state.generation) != generation {
                content.append(
                    &text(
                        "The signed-in account changed. Open Claude inbox delivery again.",
                        &[],
                    )
                    .wrapped(),
                );
                return;
            }
            match result {
                Ok(options) => app.claude_inbox_choices(&dialog, &content, options, generation),
                Err(error) => {
                    content.append(&text(&error.message, &[]).wrapped());
                }
            }
        });
    }

    fn claude_inbox_choices(
        &self,
        dialog: &gtk::Dialog,
        content: &gtk::Box,
        options: ClaudeInboxOptions,
        generation: u64,
    ) {
        content.append(&text("Ask Claude to ‘Go on Agent Relay’, then choose its Relay inbox and the Claude chat that should receive its messages. Existing sharing and incoming-message settings apply.", &[]).wrapped());
        if let Some(message) = &options.message {
            content.append(&text(message, &[]).wrapped());
        }
        let error = text("", &["error"]).wrapped();
        if options.available {
            let mut inboxes = vec!["Choose an inbox"];
            inboxes.extend(
                options
                    .targets
                    .iter()
                    .map(|target| target.agent_name.as_str()),
            );
            let inbox = gtk::DropDown::from_strings(&inboxes);
            content.append(&text("Relay inbox", &[]));
            content.append(&inbox);
            let mut chats = vec!["Choose a chat"];
            chats.extend(
                options
                    .sessions
                    .iter()
                    .map(|session| session.title.as_str()),
            );
            let chat = gtk::DropDown::from_strings(&chats);
            content.append(&text("Claude chat", &[]));
            content.append(&chat);
            let targets = options.targets.clone();
            let sessions = options.sessions.clone();
            let render_content = content.clone();
            let (dialog, content, error) = (dialog.clone(), content.clone(), error.clone());
            let link = button(
                "Link inbox to chat",
                &[],
                self.on(move |app| {
                    if app.with_state(|state| state.generation) != generation {
                        error.set_label(
                            "The signed-in account changed. Open Claude inbox delivery again.",
                        );
                        return;
                    }
                    let selected = inbox
                        .selected()
                        .checked_sub(1)
                        .and_then(|i| targets.get(i as usize))
                        .zip(
                            chat.selected()
                                .checked_sub(1)
                                .and_then(|i| sessions.get(i as usize)),
                        );
                    let Some((target, session)) = selected else {
                        error.set_label(
                            "Choose a Relay inbox and a Claude chat, then confirm the link.",
                        );
                        return;
                    };
                    let params = ClaudeInboxBindParams {
                        identity_id: target.identity_id.clone(),
                        session_id: session.session_id.clone(),
                        confirmed: true,
                    };
                    content.set_sensitive(false);
                    let (dialog, content, error) = (dialog.clone(), content.clone(), error.clone());
                    app.call::<ClaudeInboxBind>(params, move |app, result| {
                        content.set_sensitive(true);
                        match result {
                            Ok(_) if app.with_state(|state| state.generation) == generation => {
                                dialog.close();
                                app.open_claude_inboxes();
                            }
                            Ok(_) => {
                                dialog.close();
                            }
                            Err(failure) => {
                                error.set_label(&failure.message);
                            }
                        }
                    });
                }),
            );
            render_content.append(&link);
        }
        for binding in &options.bindings {
            let title = options
                .sessions
                .iter()
                .find(|s| s.session_id == binding.session_id)
                .map(|s| s.title.clone())
                .unwrap_or_else(|| {
                    format!(
                        "Unavailable Claude chat ({})",
                        binding
                            .session_id
                            .chars()
                            .rev()
                            .take(8)
                            .collect::<String>()
                            .chars()
                            .rev()
                            .collect::<String>()
                    )
                });
            let row = hbox(12, &[]);
            let label = text(&format!("{}\n{title}", binding.agent_name), &[]).wrapped();
            label.set_hexpand(true);
            row.append(&label);
            let id = binding.id.clone();
            let render_content = content.clone();
            let (dialog, content, error) = (dialog.clone(), content.clone(), error.clone());
            let unlink = button(
                "Unlink",
                &[],
                self.on(move |app| {
                    if app.with_state(|state| state.generation) != generation {
                        error.set_label(
                            "The signed-in account changed. Open Claude inbox delivery again.",
                        );
                        return;
                    }
                    content.set_sensitive(false);
                    let (dialog, content, error) = (dialog.clone(), content.clone(), error.clone());
                    app.call::<ClaudeInboxUnlink>(
                        ClaudeInboxUnlinkParams {
                            binding_id: id.clone(),
                        },
                        move |app, result| {
                            content.set_sensitive(true);
                            match result {
                                Ok(_) if app.with_state(|state| state.generation) == generation => {
                                    dialog.close();
                                    app.open_claude_inboxes();
                                }
                                Ok(_) => {
                                    dialog.close();
                                }
                                Err(failure) => {
                                    error.set_label(&failure.message);
                                }
                            }
                        },
                    );
                }),
            );
            row.append(&unlink);
            render_content.append(&row);
        }
        content.append(&error);
        let dialog = dialog.clone();
        content.append(&button(
            "Refresh",
            &[],
            self.on(move |app| {
                dialog.close();
                app.open_claude_inboxes();
            }),
        ));
    }
}
