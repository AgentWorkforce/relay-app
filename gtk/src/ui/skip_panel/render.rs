//! Drawing Home's conversation with Skip, and Skip's switch in Settings ›
//! Messages.

use super::{busy, turn_row};
use crate::models::{SkipPageThread, HOME_OPEN_INBOX, HOME_SUGGESTIONS_TITLE};
use crate::ui::app::App;
use crate::ui::widgets::{self, clear, hbox, text, LabelStyle};
use gtk::{glib, prelude::*};
use gtk4 as gtk;

mod setting;

impl App {
    /// Draws Home's conversation from what was last read, for whoever is
    /// signed in now.
    pub(in crate::ui) fn render_skip_panel(&self) {
        let Some(shell) = self.shell() else {
            return;
        };
        let owner = self.follow_skip_identity();
        let panel = &shell.skip;
        let enabled = self.skip_enabled();
        panel.root.set_visible(enabled);
        panel.entry.set_sensitive(enabled);
        panel.scope.set_visible(enabled);
        let provider = self.with_state(|state| {
            state
                .skip
                .state
                .as_ref()
                .and_then(|state| state.provider.clone())
        });
        let name = if provider.as_deref() == Some("claude") {
            "Claude"
        } else {
            "Codex"
        };
        panel
            .scope
            .set_text(&format!("Using {name} on this computer"));
        panel
            .call
            .set_tooltip_text(Some(super::CONVERSATION_UNAVAILABLE));
        widgets::name(&panel.call, "Start local conversation");
        self.render_skip_composer();
        let (thread, partial) =
            self.with_state(|state| (state.skip.thread().cloned(), state.skip.partial.clone()));
        let links = self.skip_answer_links(thread.as_ref());
        let waiting = self.skip_waiting_rows();
        let signature = format!("{owner}|{enabled}|{thread:?}|{partial}|{links:?}|{waiting:?}");
        if *panel.drawn.borrow() == signature {
            self.place_skip_tray();
            return;
        }
        *panel.drawn.borrow_mut() = signature;
        clear(&panel.content);
        clear(&panel.suggestions);
        panel.suggestions.set_visible(false);
        panel.content.set_visible(
            enabled
                && thread.as_ref().is_some_and(|thread| {
                    !thread.turns.is_empty() || thread.asking || thread.error.is_some()
                }),
        );
        if !enabled {
            panel.suggestions_wanted.set(false);
            return;
        }
        let turns = thread
            .as_ref()
            .map(|thread| thread.turns.as_slice())
            .unwrap_or_default();
        panel.heading.set_visible(turns.is_empty());
        let asking = thread.as_ref().is_some_and(|t| t.asking);
        panel.suggestions_wanted.set(!asking);
        if !asking {
            self.append_skip_sessions(panel, &owner, links);
            self.append_skip_inbox(panel, &owner, waiting);
            let follow_ups = thread
                .as_ref()
                .map(|t| t.suggestions.as_slice())
                .unwrap_or_default();
            self.append_skip_questions(panel, &owner, turns.is_empty(), follow_ups);
        }
        self.place_skip_tray();
        if let Some(thread) = &thread {
            self.append_skip_turns(panel, thread);
            append_skip_progress(panel, thread, &partial, name);
        }
    }

    /// The sessions the last answer names by id, at most four.
    fn skip_answer_links(&self, thread: Option<&SkipPageThread>) -> Vec<(String, String)> {
        let answer = thread
            .and_then(|t| t.turns.last())
            .filter(|turn| turn.role == "assistant");
        let mut links = Vec::new();
        if let Some(turn) = answer.filter(|turn| turn.content.contains("[id: ")) {
            links = super::context::visible_sessions(self)
                .into_iter()
                .filter(|row| turn.content.contains(&format!("[id: {}]", row.key())))
                .take(4)
                .map(|row| (row.key(), row.title().to_string()))
                .collect();
        }
        links
    }

    /// Up to three Inbox requests still open, with who asked and when.
    fn skip_waiting_rows(&self) -> Vec<(String, String)> {
        self.with_state(|state| {
            let now = chrono::Utc::now();
            state
                .owner_inbox
                .shown()
                .into_iter()
                .filter(|item| !crate::models::owner_inbox_expired(item, now))
                .take(3)
                .map(|item| {
                    let name = crate::models::owner_inbox_requester(item);
                    let label = crate::models::owner_inbox_requested_at(item, &chrono::Local)
                        .map_or_else(|| name.to_string(), |at| format!("{name} · {at}"));
                    (item.request_id.clone(), label)
                })
                .collect::<Vec<_>>()
        })
    }

    /// The conversation's turns, the last answer's time worked over it and
    /// its citations linked.
    fn append_skip_turns(&self, panel: &super::SkipPanel, thread: &SkipPageThread) {
        let turns = thread.turns.as_slice();
        let references = thread.references.clone();
        let worked = thread.worked_for_ms;
        for (index, turn) in turns.iter().enumerate() {
            if index + 1 == turns.len() && turn.role == "assistant" {
                if let Some(ms) = worked {
                    panel.content.append(&text(
                        &crate::models::orchestrator_worked_for(ms),
                        &["skip-small", "secondary"],
                    ));
                }
            }
            if turn.role == "assistant" && !references.is_empty() {
                let linked = agent_relay_desktop_core::contract::skip_panel::SkipTurn {
                    role: turn.role.clone(),
                    content: crate::models::skip_citations_linked(&turn.content, &references),
                };
                let row = turn_row(&linked);
                self.follow_skip_citations(row.upcast_ref());
                panel.content.append(&row);
            } else {
                panel.content.append(&turn_row(turn));
            }
        }
    }

    /// Skip's citation links in `widget` open their session in the app.
    fn follow_skip_citations(&self, widget: &gtk::Widget) {
        if let Some(label) = widget.downcast_ref::<gtk::Label>() {
            let app = self.downgrade();
            label.connect_activate_link(move |_, uri| {
                let Some(key) = crate::models::skip_citation_key(uri) else {
                    return glib::Propagation::Proceed;
                };
                if let Some(app) = app.upgrade() {
                    app.open_skip_citation(&key);
                }
                glib::Propagation::Stop
            });
        }
        let mut child = widget.first_child();
        while let Some(current) = child {
            self.follow_skip_citations(&current);
            child = current.next_sibling();
        }
    }

    fn append_skip_sessions(
        &self,
        panel: &super::SkipPanel,
        owner: &str,
        links: Vec<(String, String)>,
    ) {
        for (key, title) in links {
            let app = self.clone();
            let identity = owner.to_owned();
            panel
                .suggestions
                .append(&suggestion_row("go-jump-symbolic", &title, move || {
                    if identity != app.projects_identity() {
                        return;
                    }
                    if let Some(row) = super::context::visible_sessions(&app)
                        .into_iter()
                        .find(|r| r.key() == key)
                    {
                        app.show_chat_page(Some(&crate::models::chat_key(&row)));
                    }
                }));
        }
    }

    fn append_skip_inbox(
        &self,
        panel: &super::SkipPanel,
        owner: &str,
        waiting: Vec<(String, String)>,
    ) {
        if !waiting.is_empty() {
            panel.suggestions.append(&list_title("Waiting for you"));
        }
        for (id, label) in waiting {
            let app = self.clone();
            let identity = owner.to_owned();
            panel.suggestions.append(&suggestion_row(
                "avatar-default-symbolic",
                &label,
                move || {
                    if app.projects_identity() != identity {
                        return;
                    }
                    if app.update_state(|state| {
                        let inbox = &mut state.owner_inbox;
                        inbox.item(&id).is_some_and(|item| {
                            !crate::models::owner_inbox_expired(item, chrono::Utc::now())
                        }) && inbox.open_item(&id)
                    }) {
                        app.go(crate::ui::state::Page::OwnerInbox);
                    }
                }));
        }
    }

    fn append_skip_questions(
        &self,
        panel: &super::SkipPanel,
        owner: &str,
        empty: bool,
        follow_ups: &[String],
    ) {
        // The heading is for the start page; follow-ups need none.
        if empty {
            panel
                .suggestions
                .append(&list_title(HOME_SUGGESTIONS_TITLE));
        }
        for question in crate::models::home_questions(empty, follow_ups) {
            let app = self.clone();
            let identity = owner.to_owned();
            let machines = question.other_machines;
            let prompt = question.prompt.clone();
            let button = suggestion_row(question.icon, &question.label, move || {
                let Some(shell) = app.shell() else {
                    return;
                };
                if identity != app.projects_identity()
                    || !app.skip_enabled()
                    || !shell.skip.entry.text().is_empty()
                {
                    return;
                }
                if machines {
                    let rows = app
                        .workspace_machines()
                        .into_iter()
                        .filter(|m| m.id != crate::models::WorkspaceMachine::THIS_COMPUTER)
                        .take(60)
                        .map(|m| format!("{}: {} agents on Relay", m.name, m.count))
                        .collect::<Vec<_>>();
                    let detail = if rows.is_empty() {
                        "No other machines listed.".to_string()
                    } else {
                        rows.join("\n")
                    };
                    let scope = crate::models::OrchestratorScope {
                        kind: "Machines".into(),
                        title: "Other machines".into(),
                        reference: "workspace:other-machines".into(),
                    };
                    shell
                        .skip
                        .captured_context
                        .borrow_mut()
                        .insert(scope.reference.clone(), detail);
                    let mut scopes = shell.skip.scopes.borrow_mut();
                    if !scopes.contains(&scope) {
                        scopes.push(scope);
                    }
                }
                if shell.skip.tray.is_visible() {
                    super::context::close(&app, &shell.skip.tray, &shell.skip.plus);
                }
                shell.skip.entry.set_text(&prompt);
                app.send_skip_message();
            });
            button.add_css_class("skip-question");
            button.set_sensitive(panel.entry.text().is_empty());
            panel.suggestions.append(&button);
        }
        let app = self.clone();
        panel.suggestions.append(&suggestion_row(
            "dialog-question-symbolic",
            HOME_OPEN_INBOX,
            move || app.go(crate::ui::state::Page::OwnerInbox),
        ));
    }

    /// Before anything is asked: the heading, the composer, then the +
    /// menu or Suggestions under it, as in the design. Once a conversation
    /// starts, Suggestions and the menu sit over the composer, which stays
    /// last.
    pub(super) fn place_skip_tray(&self) {
        let Some(shell) = self.shell() else {
            return;
        };
        let panel = &shell.skip;
        let empty = self.with_state(|state| {
            state
                .skip
                .thread()
                .is_none_or(|thread| thread.turns.is_empty())
        });
        let open = panel.tray.is_visible();
        if empty {
            panel
                .root
                .reorder_child_after(&panel.composer, Some(&panel.content));
            panel
                .root
                .reorder_child_after(&panel.tray, Some(&panel.composer));
            panel
                .root
                .reorder_child_after(&panel.suggestions, Some(&panel.tray));
        } else {
            panel
                .root
                .reorder_child_after(&panel.suggestions, Some(&panel.content));
            panel
                .root
                .reorder_child_after(&panel.tray, Some(&panel.suggestions));
            panel
                .root
                .reorder_child_after(&panel.composer, Some(&panel.tray));
        }
        panel
            .suggestions
            .set_visible(panel.suggestions_wanted.get() && !(empty && open));
    }

    /// Send is offered for a typed message once the conversation has been
    /// read, while no send is on its way.
    pub(super) fn render_skip_composer(&self) {
        let Some(shell) = self.shell() else {
            return;
        };
        clear(&shell.skip.context_chips);
        let scopes = shell.skip.scopes.borrow().clone();
        shell.skip.context_chips.set_visible(!scopes.is_empty());
        for scope in scopes {
            let chip = hbox(6, &[]);
            chip.add_css_class("orchestrator-chip");
            let icon = widgets::icon(super::context::kind_icon(&scope.kind), 12);
            icon.add_css_class("ask-muted");
            chip.append(&icon);
            let label = text(&scope.title, &["ask-chip-label"]).ellipsized();
            // About 240 px at most, as in the design.
            label.set_max_width_chars(36);
            label.set_tooltip_text(Some(&scope.title));
            chip.append(&label);
            let app = self.clone();
            let reference = scope.reference;
            let remove = widgets::icon_button(
                "window-close-symbolic",
                &format!("Remove {} {}", scope.kind.to_lowercase(), scope.title),
                &["flat", "ask-chip-remove"],
                move || {
                    if let Some(shell) = app.shell() {
                        shell
                            .skip
                            .scopes
                            .borrow_mut()
                            .retain(|scope| scope.reference != reference);
                    }
                    app.render_skip_composer();
                },
            );
            remove.set_child(Some(&widgets::icon("window-close-symbolic", 10)));
            chip.append(&remove);
            shell.skip.context_chips.append(&chip);
        }
        let can = self.skip_enabled()
            && !self.with_state(|state| state.skip.asking())
            && !shell.skip.entry.text().trim().is_empty();
        shell.skip.send.set_sensitive(can);
        let mut child = shell.skip.suggestions.first_child();
        while let Some(widget) = child {
            if widget.has_css_class("skip-question") {
                widget.set_sensitive(shell.skip.entry.text().is_empty());
            }
            child = widget.next_sibling();
        }
    }
}

/// While asking: the answer so far, or the thinking row; then any error.
fn append_skip_progress(panel: &super::SkipPanel, thread: &SkipPageThread, partial: &str, name: &str) {
    if thread.asking {
        if partial.is_empty() {
            match thread.asked_at_ms {
                Some(at) => panel.content.append(&thinking_row(at)),
                None => panel.content.append(&busy(&format!("{name} is thinking…"))),
            }
        } else {
            panel
                .content
                .append(&super::super::transcript::markdown_box(partial));
        }
    }
    if let Some(error) = &thread.error {
        panel
            .content
            .append(&text(error, &["skip-small", "warn"]).wrapped().copyable());
    }
}

/// "Thinking 12s", counting up from `at` while the row is shown.
fn thinking_row(at: i64) -> gtk::Box {
    let thinking = |at: i64| {
        format!(
            "{} {}",
            crate::models::ORCHESTRATOR_THINKING,
            crate::models::orchestrator_duration(
                crate::ui::now_ms().saturating_sub(at)
            )
        )
    };
    let row = busy(&thinking(at));
    // The seconds count up while the row is shown; a
    // re-render or an answer drops the row and stops it.
    if let Some(label) = row
        .last_child()
        .and_then(|child| child.downcast::<gtk::Label>().ok())
    {
        let weak = label.downgrade();
        gtk::glib::timeout_add_seconds_local(1, move || {
            let Some(label) = weak.upgrade() else {
                return gtk::glib::ControlFlow::Break;
            };
            if label.root().is_none() {
                return gtk::glib::ControlFlow::Break;
            }
            label.set_label(&thinking(at));
            gtk::glib::ControlFlow::Continue
        });
    }
    row
}

/// "Suggestions" and "Waiting for you": muted words over rows.
fn list_title(words: &str) -> gtk::Label {
    let title = text(words, &["ask-list-title"]);
    title.set_xalign(0.0);
    title
}

/// A Suggestions row: a muted icon, the words, and an arrow that shows on
/// hover or focus. The Mac's `AskRowStyle` with `HomeSuggestionLabel`.
fn suggestion_row(icon: &str, words: &str, on: impl Fn() + 'static) -> gtk::Button {
    let button = gtk::Button::new();
    button.add_css_class("flat");
    button.add_css_class("ask-suggest");
    widgets::action_cursor(&button);
    let content = hbox(10, &[]);
    let image = widgets::icon(icon, 16);
    image.add_css_class("ask-muted");
    content.append(&image);
    let label = text(words, &["ask-suggest-text"]).wrapped();
    label.set_xalign(0.0);
    label.set_hexpand(true);
    content.append(&label);
    let go = widgets::icon("go-next-symbolic", 14);
    go.add_css_class("ask-go");
    content.append(&go);
    button.set_child(Some(&content));
    widgets::name(&button, words);
    button.connect_clicked(move |_| on());
    button
}
