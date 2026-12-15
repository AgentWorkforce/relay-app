//! Local-provider questions. No Relay DM or hosted assistant fallback.
use super::{STATE_TICKS, TICK};
use crate::models::{skip_direct_restored, SkipAsked, SkipPageSnapshot};
use crate::ui::app::App;
use crate::ui::state::Page;
use agent_relay_desktop_core::contract::method;
use agent_relay_desktop_core::contract::skip_panel::{SkipAnswer, SkipAskParams, SkipPage};
use agent_relay_node::relay::contract::NoParams;
use gtk::{glib, prelude::*};
use gtk4 as gtk;

#[derive(Clone)]
struct Request {
    owner: String,
    generation: u64,
    serial: u64,
    asked: SkipAsked,
}

impl App {
    pub(super) fn start_skip_poll(&self, root: &gtk::Box) {
        let (app, root) = (self.downgrade(), root.downgrade());
        let ticks = std::cell::Cell::new(0u32);
        glib::timeout_add_local(TICK, move || {
            let (Some(app), Some(_)) = (app.upgrade(), root.upgrade()) else {
                return glib::ControlFlow::Break;
            };
            ticks.set(ticks.get().wrapping_add(1));
            if app.with_state(|state| state.connected()) && ticks.get() % STATE_TICKS == 0 {
                app.load_skip_panel();
            }
            glib::ControlFlow::Continue
        });
    }

    pub(in crate::ui) fn read_skip_when_active(&self) {}

    fn skip_identity(&self) -> String {
        self.projects_identity()
    }

    pub(super) fn follow_skip_identity(&self) -> String {
        let identity = self.skip_identity();
        if self.with_state(|state| state.skip.identity != identity) {
            self.cancel_local_assistant(false);
            self.update_state(|state| {
                state.skip.follow(&identity);
            });
            if let Some(shell) = self.shell() {
                shell.skip.entry.set_text("");
                shell.skip.scopes.borrow_mut().clear();
                shell.skip.captured_context.borrow_mut().clear();
                shell.skip.captured_session_keys.borrow_mut().clear();
            }
        }
        identity
    }

    pub fn skip_enabled(&self) -> bool {
        self.with_state(|state| state.connected() && state.skip.enabled())
    }

    pub(in crate::ui) fn load_skip_panel(&self) {
        let owner = self.follow_skip_identity();
        let generation = self.with_state(|state| state.generation);
        self.once::<method::SkipPanelState>(
            "skip_panel",
            NoParams {},
            App::load_skip_panel,
            move |app, result| {
                if app.skip_identity() != owner
                    || app.with_state(|state| state.generation) != generation
                {
                    return;
                }
                // A failed status read does not retire an independent owned answer.
                let Ok(loaded) = result else {
                    return;
                };
                let was_enabled = app.skip_enabled();
                app.update_state(|state| state.skip.state = Some(loaded));
                if was_enabled && !app.skip_enabled() {
                    app.cancel_local_assistant(true);
                }
                app.settings_changed();
                app.render_sidebar();
                app.render_agent_chats();
                app.render_chat();
                app.render_skip_panel();
                if !app.skip_enabled() && app.page() == Page::Home {
                    app.go(Page::Sessions);
                }
            },
        );
    }

    pub(in crate::ui) fn skip_home_shown(&self) {
        self.follow_skip_identity();
        self.render_skip_panel();
    }

    /// Kept as the invalidation hook: there is no remote conversation to read.
    pub(in crate::ui) fn read_skip_direct(&self) {
        self.render_skip_panel();
    }

    fn local_assistant_page(&self) -> SkipPageSnapshot {
        let rows = super::context::visible_sessions(self);
        let page =
            crate::models::skip_sessions_page(&rows, "", chrono::Utc::now().timestamp_millis());
        SkipPageSnapshot::new("local-assistant".into(), "Skip".into(), page.text)
    }

    pub fn send_skip_message(&self) {
        if !self.skip_enabled() {
            return;
        }
        let Some(shell) = self.shell() else {
            return;
        };
        let owner = self.follow_skip_identity();
        let typed = shell.skip.entry.text().trim().to_string();
        if typed.is_empty() {
            return;
        }
        if let Some(target) = crate::models::session_open_target(&typed) {
            let scopes = shell.skip.scopes.borrow().clone();
            if scopes.is_empty() || (scopes.len() == 1 && scopes[0].kind == "Sessions") {
                if self.with_state(|s| s.skip.thread().is_some_and(|t| t.asking)) {
                    return;
                }
                let allowed = scopes.first().map(|scope| {
                    shell
                        .skip
                        .captured_session_keys
                        .borrow()
                        .get(&scope.reference)
                        .cloned()
                        .unwrap_or_default()
                });
                let visible: Vec<_> = self
                    .local_session_rows()
                    .into_iter()
                    .filter(|row| {
                        !self.session_hidden(&row.key())
                            && allowed
                                .as_ref()
                                .is_none_or(|keys| keys.contains(&row.key()))
                    })
                    .collect();
                let matches = self.with_state(|state| {
                    crate::models::matching_sessions(&target, &visible, &state.roster)
                });
                let page = self.local_assistant_page();
                self.update_state(|state| {
                    state
                        .skip
                        .threads
                        .entry(page.key.clone())
                        .or_default()
                        .error = match matches.len() {
                        0 => Some("No matching session here. Check the name or session ID.".into()),
                        1 => None,
                        _ => Some("More than one session matches. Use the full session ID.".into()),
                    };
                    state.skip.page = Some(page);
                });
                if let [row] = matches.as_slice() {
                    shell.skip.entry.set_text("");
                    shell.skip.scopes.borrow_mut().clear();
                    self.show_chat_page(Some(&crate::models::chat_key(row)));
                }
                self.render_skip_panel();
                return;
            }
        }
        let scopes = shell
            .skip
            .scopes
            .borrow()
            .iter()
            .filter(|scope| {
                !shell
                    .skip
                    .captured_session_keys
                    .borrow()
                    .get(&scope.reference)
                    .is_some_and(|keys| keys.iter().any(|key| self.session_hidden(key)))
            })
            .map(|scope| {
                if scope.kind == "Task" {
                    let (current, detail) = super::context::task_evidence(self, scope);
                    shell
                        .skip
                        .captured_context
                        .borrow_mut()
                        .insert(current.reference.clone(), detail);
                    current
                } else {
                    scope.clone()
                }
            })
            .collect::<Vec<_>>();
        let text = crate::models::orchestrator_message(&typed, &scopes);
        let mut page = self.local_assistant_page();
        if !scopes.is_empty() {
            page.text = scopes
                .iter()
                .map(|scope| {
                    format!(
                        "{}: {}\nReference: {}\n{}",
                        scope.kind,
                        scope.title,
                        scope.reference,
                        shell
                            .skip
                            .captured_context
                            .borrow()
                            .get(&scope.reference)
                            .map(String::as_str)
                            .unwrap_or(
                                "Only the reference is available; no transcript has been read."
                            )
                    )
                })
                .collect::<Vec<_>>()
                .join("\n\n");
        }
        let started = self.update_state(|state| {
            state.skip.page = Some(page);
            let asked = state.skip.begin_question(&text)?;
            state.skip.request_serial = state.skip.request_serial.wrapping_add(1);
            state.skip.pending_draft = Some((typed, scopes));
            state.skip.partial.clear();
            Some(Request {
                owner,
                generation: state.generation,
                serial: state.skip.request_serial,
                asked,
            })
        });
        let Some(request) = started else {
            return;
        };
        shell.skip.entry.set_text("");
        shell.skip.scopes.borrow_mut().clear();
        self.render_skip_panel();
        let params = SkipAskParams {
            page: SkipPage {
                title: request.asked.page.title.clone(),
                text: request.asked.page.text.clone(),
            },
            question: Some(typed_question(&text)),
            turns: request.asked.turns.clone(),
            spoken: false,
        };
        self.ask_owned_local_answer(request, params);
    }

    fn ask_owned_local_answer(&self, request: Request, params: SkipAskParams) {
        let cancellation = crate::bridge::LocalAssistantCancellation::default();
        self.update_state(|state| state.skip.request_cancel = Some(cancellation.clone()));
        let bridge = self.bridge().clone();
        let (progress, mut updates) = tokio::sync::watch::channel(String::new());
        let mut task = self.inner.runtime.spawn(async move {
            bridge
                .local_assistant_answer(params, cancellation, move |text| {
                    progress.send_replace(text);
                })
                .await
        });
        let app = self.downgrade();
        glib::spawn_future_local(async move {
            let mut watching = true;
            loop {
                tokio::select! {
                    result = &mut task => {
                        if let Some(app) = app.upgrade() {
                            let result = result.unwrap_or_else(|_| Err(crate::bridge::CoreError::interrupted()));
                            app.local_answered(&request, result.map_err(|error| error.message));
                        }
                        return;
                    }
                    changed = updates.changed(), if watching => {
                        if changed.is_err() { watching = false; continue; }
                        if let Some(app) = app.upgrade().filter(|app| app.local_request_current(&request)) {
                            app.update_state(|state| state.skip.partial = updates.borrow().clone());
                            app.render_skip_panel();
                        }
                    }
                }
            }
        });
    }

    fn local_request_current(&self, request: &Request) -> bool {
        self.skip_enabled()
            && self.skip_identity() == request.owner
            && self.with_state(|state| {
                state.generation == request.generation
                    && state.skip.request_serial == request.serial
            })
    }

    fn local_answered(&self, request: &Request, result: Result<SkipAnswer, String>) {
        if !self.local_request_current(request) {
            return;
        }
        let failed = result.is_err();
        let actions = self.update_state(|state| {
            state.skip.request_cancel = None;
            state.skip.partial.clear();
            state
                .skip
                .question_answered(&request.owner, &request.asked, result)
        });
        if failed {
            self.restore_local_draft();
        } else {
            self.update_state(|state| state.skip.pending_draft = None);
        }
        for action in actions {
            self.perform_skip_action(&action);
        }
        self.render_skip_panel();
        if failed {
            self.load_skip_panel();
        }
    }

    pub(in crate::ui) fn cancel_local_assistant(&self, restore: bool) {
        let cancellation = self.update_state(|state| {
            state.skip.request_serial = state.skip.request_serial.wrapping_add(1);
            state.skip.partial.clear();
            for thread in state
                .skip
                .threads
                .values_mut()
                .filter(|thread| thread.asking)
            {
                thread.asking = false;
                if thread.turns.last().is_some_and(|turn| turn.role == "user") {
                    thread.turns.pop();
                }
            }
            state.skip.request_cancel.take()
        });
        if let Some(cancellation) = cancellation {
            cancellation.cancel();
        }
        if restore {
            self.restore_local_draft();
        }
    }

    fn restore_local_draft(&self) {
        let pending = self.update_state(|state| state.skip.pending_draft.take());
        if let (Some((typed, scopes)), Some(shell)) = (pending, self.shell()) {
            shell
                .skip
                .entry
                .set_text(&skip_direct_restored(&typed, &shell.skip.entry.text()));
            let mut current = shell.skip.scopes.borrow_mut();
            for scope in scopes {
                if !current.contains(&scope) {
                    current.push(scope);
                }
            }
        }
    }
}

fn typed_question(message: &str) -> String {
    crate::models::orchestrator_parse(message).0.to_string()
}
