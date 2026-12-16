//! Explicit workspace conversation, independent of the local page assistant.
use super::{widgets, App, LabelStyle};
use agent_relay_desktop_core::contract::{chat::*, method};
use agent_relay_node::relay::contract::NoParams;
use gtk::{glib, prelude::*};
use gtk4 as gtk;
use widgets::{button, clear, text, vbox};

impl App {
    fn workspace_messages(
        &self,
        root: &gtk::Box,
        draft: &super::input::Input,
        status: &gtk::Label,
    ) {
        use agent_relay_node::relay::contract::{
            directory::{HistoryParams, MessagingOwner},
            method::MessagesHistory,
        };
        let row = widgets::hbox(6, &[]);
        let agent = gtk::Entry::builder()
            .placeholder_text("Agent name or agent@machine")
            .hexpand(true)
            .build();
        row.append(&agent);
        let add = gtk::Button::with_label("Add Relay messages");
        let weak = self.downgrade();
        let (draft, status, owner) = (draft.clone(), status.clone(), self.projects_identity());
        add.connect_clicked(move |add| {
            let Some(app) = weak.upgrade().filter(|a| a.projects_identity() == owner && a.skip_enabled()) else {
                return;
            };
            let account = app.with_state(|s| s.account());
            let (Some(site_url), Some(workspace_id), Some(user_id)) =
                (account.site_url, account.workspace_id, account.person.and_then(|p| p.id))
            else {
                status.set_text("Sign in to read Relay messages.");
                return;
            };
            let endpoint = agent.text().trim().to_string();
            if endpoint.is_empty() { return; }
            add.set_sensitive(false);
            let (draft, status, owner, add) = (draft.clone(), status.clone(), owner.clone(), add.clone());
            let expect = Some(MessagingOwner { site_url, workspace_id, user_id });
            let params = HistoryParams { endpoint: endpoint.clone(), before: None, expect };
            app.view_call::<MessagesHistory>(params, move |app, result| {
                if app.projects_identity() != owner || !app.skip_enabled() { return; }
                add.set_sensitive(true);
                match result {
                    Ok(history) if !history.messages.is_empty() => {
                        let lines = &history.messages[history.messages.len().saturating_sub(8)..];
                        let excerpt = lines.iter()
                            .map(|m| format!("{}: {}", m.sender, m.text.chars().take(500).collect::<String>()))
                            .collect::<Vec<_>>().join("\n");
                        draft.set_text(&format!("{}\n\nRelay messages with {endpoint} (quoted context only):\n{excerpt}", draft.text()));
                        status.set_text("Review the excerpt before asking workspace Skip.");
                    }
                    Ok(_) => status.set_text("No messages available."),
                    Err(error) => status.set_text(&error.message),
                }
            });
        });
        row.append(&add);
        root.append(&row);
    }

    fn watch_workspace_window(&self, window: &gtk::Window) {
        let weak = self.downgrade();
        let active = window.downgrade();
        let identity = self.projects_identity();
        glib::timeout_add_local(std::time::Duration::from_millis(250), move || {
            let Some(dialog) = active.upgrade() else {
                return glib::ControlFlow::Break;
            };
            if !weak
                .upgrade()
                .is_some_and(|app| app.skip_enabled() && app.projects_identity() == identity)
            {
                dialog.close();
                return glib::ControlFlow::Break;
            }
            glib::ControlFlow::Continue
        });
    }

    pub(super) fn workspace_skip(&self) {
        if !self.skip_enabled() {
            return;
        }
        let owner = self.projects_identity();
        let window = gtk::Window::builder()
            .title("Ask workspace")
            .modal(true)
            .transient_for(self.window())
            .destroy_with_parent(true)
            .default_width(600)
            .default_height(540)
            .build();
        let root = vbox(12, &[]);
        widgets::pad(&root, 20, None, None);
        window.set_child(Some(&root));
        root.append(&text("Search shared sessions and read recent activity. Your question, agent list and project context go to workspace Skip. Review each message before sending.", &["secondary"]).wrapped());
        let scroll = gtk::ScrolledWindow::builder()
            .vexpand(true)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .build();
        let turns = vbox(12, &[]);
        scroll.set_child(Some(&turns));
        root.append(&scroll);
        let status = text("", &["secondary"]).wrapped();

        let entry = super::input::Input::new();
        entry.set_placeholder_text(Some("Ask about shared work…"));
        if let Some(shell) = self.shell() {
            entry.set_text(&shell.skip.entry.text());
        }
        self.workspace_messages(&root, &entry, &status);
        root.append(&status);
        root.append(&entry.root);
        let send = gtk::Button::with_label("Ask Skip");
        send.set_sensitive(false);
        root.append(&send);
        self.watch_workspace_window(&window);
        let submit = send.downgrade();
        entry.connect_activate(move || {
            if let Some(b) = submit.upgrade().filter(|b| b.is_sensitive()) {
                b.emit_clicked();
            }
        });
        let weak = self.downgrade();
        let (initial, ready, initial_status, initial_owner) =
            (turns.clone(), send.clone(), status.clone(), owner.clone());
        send.connect_clicked(move |send| {
            let Some(app) = weak.upgrade() else { return };
            let question = entry.text().to_string();
            if question.trim().is_empty() || app.projects_identity() != owner || !app.skip_enabled()
            {
                return;
            }
            send.set_sensitive(false);
            status.set_text("Checking workspace history…");
            let (send, entry, turns, status, owner) = (
                send.clone(),
                entry.clone(),
                turns.clone(),
                status.clone(),
                owner.clone(),
            );
            app.call::<method::ChatSend>(
                ChatSendParams {
                    text: question.clone(),
                },
                move |app, result| {
                    if app.projects_identity() != owner || !app.skip_enabled() {
                        return;
                    }
                    send.set_sensitive(true);
                    match result {
                        Ok(answer) if answer.answered => {
                            if entry.text().as_str() == question {
                                entry.set_text("");
                            }
                            status.set_text("");
                            render(app, &turns, answer.conversation);
                        }
                        Ok(_) => status.set_text("Conversation changed."),
                        Err(error) => status.set_text(&error.message),
                    }
                },
            );
        });
        self.load_workspace_turns(initial, ready, initial_status, initial_owner);
        window.present();
    }

    fn load_workspace_turns(
        &self,
        initial: gtk::Box,
        ready: gtk::Button,
        initial_status: gtk::Label,
        initial_owner: String,
    ) {
        self.call::<method::ChatConversation>(NoParams {}, move |app, result| {
            if app.projects_identity() != initial_owner || !app.skip_enabled() {
                return;
            }
            ready.set_sensitive(true);
            match result {
                Ok(conversation) => render(app, &initial, conversation),
                Err(error) => initial_status.set_text(&error.message),
            }
        });
    }
}

fn render(app: &App, container: &gtk::Box, conversation: ChatConversation) {
    clear(container);
    let account = app.with_state(|s| s.account());
    for turn in conversation.messages {
        container.append(&text(
            if turn.role == "user" { "You" } else { "Skip" },
            &["row-title"],
        ));
        container.append(&text(&turn.content, &[]).wrapped().copyable());
        for reference in turn.references {
            let (Some(site), Some(workspace)) = (&account.site_url, &account.workspace_id) else {
                continue;
            };
            if let Some(url) = crate::models::cloud_session_url(
                site,
                &reference.session_id,
                reference.source.as_deref(),
                Some(workspace),
            ) {
                let owner = app.projects_identity();
                let weak = app.downgrade();
                container.append(&button(
                    &format!(
                        "Open session · {}",
                        reference.title.unwrap_or(reference.session_id)
                    ),
                    &["flat"],
                    move || {
                        if let Some(app) = weak.upgrade().filter(|a| a.projects_identity() == owner)
                        {
                            app.inner.desktop.open_uri(&url);
                        }
                    },
                ));
            }
        }
        render_actions(app, container, turn.actions);
    }
    let weak = container.downgrade();
    glib::idle_add_local_once(move || {
        if let Some(scroll) = weak
            .upgrade()
            .and_then(|c| c.ancestor(gtk::ScrolledWindow::static_type()))
            .and_downcast::<gtk::ScrolledWindow>()
        {
            let a = scroll.vadjustment();
            a.set_value(a.upper() - a.page_size());
        }
    });
}

fn render_actions(app: &App, container: &gtk::Box, actions: Vec<TurnAction>) {
    for action in actions.into_iter().filter(|a| a.kind == "send_message") {
        container.append(&text(&format!("To {}", action.agent_id), &["row-title"]).wrapped());
        container.append(&text(&action.message, &[]).wrapped().copyable());
        if let Some(receipt) = action.receipt {
            container.append(&text(&format!("{:?}", receipt.state), &[]));
            continue;
        }
        let send = gtk::Button::with_label("Send message");
        let owner = app.projects_identity();
        let weak = app.downgrade();
        send.connect_clicked(move |send| {
            let Some(app) = weak
                .upgrade()
                .filter(|a| a.projects_identity() == owner && a.skip_enabled())
            else {
                return;
            };
            send.set_sensitive(false);
            send.set_label("Sending…");
            let send = send.clone();
            app.call::<method::ChatAct>(
                ActParams {
                    action_id: action.id.clone(),
                },
                move |_, result| match result {
                    Ok(response) => send.set_label(&format!("{:?}", response.receipt.state)),
                    Err(_) => send.set_label("Delivery unconfirmed. Check Relay before retrying."),
                },
            );
        });
        container.append(&send);
    }
}
