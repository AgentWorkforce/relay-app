//! Questions answered in place, such as in a session, and carried into
//! the Orchestrator's conversation when the person follows up there.
use super::typed_question;
use crate::ui::app::App;
use agent_relay_desktop_core::contract::skip_panel::{SkipAnswer, SkipAskParams, SkipPage, SkipTurn};
use gtk::glib;
use gtk4 as gtk;

/// A question answered where it was asked, such as a session.
pub(in crate::ui) struct InlineAsk {
    pub owner: String,
    pub generation: u64,
}

impl App {
    /// Answers `question` about `context` without leaving the page: nothing
    /// joins the Orchestrator's conversation and no action runs until the
    /// person picks it. `progress` is told the answer so far; `done` gets the
    /// answer, or why there is none, only while the same person and
    /// connection are current.
    pub(in crate::ui) fn answer_inline(
        &self,
        question: &str,
        title: &str,
        context: &str,
        cancellation: crate::bridge::LocalAssistantCancellation,
        progress: impl Fn(&App, String) + 'static,
        done: impl FnOnce(&App, Result<SkipAnswer, String>) + 'static,
    ) -> Option<InlineAsk> {
        if !self.skip_enabled() {
            return None;
        }
        let ask = InlineAsk {
            owner: self.follow_skip_identity(),
            generation: self.with_state(|state| state.generation),
        };
        let params = SkipAskParams {
            page: SkipPage {
                title: title.to_string(),
                text: context.to_string(),
            },
            question: Some(typed_question(question)),
            turns: Vec::new(),
            spoken: false,
        };
        let bridge = self.bridge().clone();
        let (sender, mut updates) = tokio::sync::watch::channel(String::new());
        let mut task = self.inner.runtime.spawn(async move {
            bridge
                .local_assistant_answer(params, cancellation, move |text| {
                    sender.send_replace(text);
                })
                .await
        });
        let app = self.downgrade();
        let (owner, generation) = (ask.owner.clone(), ask.generation);
        let current = move |app: &App| {
            app.skip_enabled()
                && app.skip_identity() == owner
                && app.with_state(|state| state.generation == generation)
        };
        glib::spawn_future_local(async move {
            let mut watching = true;
            loop {
                tokio::select! {
                    result = &mut task => {
                        if let Some(app) = app.upgrade() {
                            let result = result.unwrap_or_else(|_| Err(crate::bridge::CoreError::interrupted()));
                            if current(&app) {
                                done(&app, result.map_err(|error| error.message));
                            } else if result.is_ok() {
                                done(&app, Err(INLINE_CHANGED.into()));
                            }
                        }
                        return;
                    }
                    changed = updates.changed(), if watching => {
                        if changed.is_err() { watching = false; continue; }
                        if let Some(app) = app.upgrade().filter(|app| current(app)) {
                            let text = updates.borrow().clone();
                            progress(&app, text);
                        }
                    }
                }
            }
        });
        Some(ask)
    }

    /// Carries an answer given in place into the Orchestrator's own
    /// conversation, question first, so it can be followed up there.
    pub(in crate::ui) fn carry_inline(
        &self,
        question: &str,
        scope: crate::models::OrchestratorScope,
        answer: &str,
        owner: &str,
    ) -> bool {
        if !self.skip_enabled() || self.skip_identity() != owner {
            return false;
        }
        let page = self.local_assistant_page();
        self.update_state(|state| {
            let thread = state
                .skip
                .threads
                .entry(page.key.clone())
                .or_insert_with(|| crate::models::SkipPageThread::new(&page.text));
            thread.turns.push(SkipTurn {
                role: "user".into(),
                content: crate::models::orchestrator_message(question, &[scope]),
            });
            thread.turns.push(SkipTurn {
                role: "assistant".into(),
                content: answer.to_string(),
            });
            thread.suggestions.clear();
            thread.error = None;
            // The Orchestrator shows this conversation, as after a question
            // typed there.
            state.skip.page = Some(page);
        });
        true
    }
}

/// Why an answer asked in place was dropped.
pub(in crate::ui) const INLINE_CHANGED: &str =
    "The connection or account changed before the Orchestrator answered. Ask again.";
