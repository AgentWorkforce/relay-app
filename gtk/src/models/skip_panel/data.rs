//! What the panel keeps while the app runs: whether it is on, the page shown
//! and each page's conversation, and how an ask and its answer change them.
//! The Mac's `SkipPanelModel` keeps the same. Nothing is saved.

use super::{SkipPageSnapshot, SkipPageThread};
use agent_relay_desktop_core::contract::skip_panel::{
    SkipAnswer, SkipAppAction, SkipPanelState, SkipTurn, SkipVoiceState,
};
use std::collections::HashMap;

#[derive(Clone, Debug, Default)]
pub struct SkipPanelData {
    /// `None` until `skip_panel.state` answers; a core without the panel
    /// never answers, and nothing shows.
    pub state: Option<SkipPanelState>,
    pub setting_pending: bool,
    /// The core's sentence for the last failed setting change.
    pub error: Option<String>,
    pub page: Option<SkipPageSnapshot>,
    pub threads: HashMap<String, SkipPageThread>,
    /// Whose pages these are; a change forgets every conversation.
    pub identity: String,
    /// Whether this app can call Skip, as the core reports it.
    pub voice: Option<SkipVoiceState>,
    pub request_serial: u64,
    pub request_cancel: Option<crate::bridge::LocalAssistantCancellation>,
    pub pending_draft: Option<(String, Vec<crate::models::OrchestratorScope>)>,
    pub partial: String,
}

/// An ask on its way: the page it is about, and the earlier turns sent.
#[derive(Clone)]
pub struct SkipAsked {
    pub page: SkipPageSnapshot,
    pub turns: Vec<SkipTurn>,
}

impl SkipPanelData {
    pub fn available(&self) -> bool {
        self.state.as_ref().is_some_and(|state| {
            state.available
                && state.backend.as_deref() == Some("local_provider")
                && matches!(state.provider.as_deref(), Some("claude" | "codex"))
        })
    }

    pub fn enabled(&self) -> bool {
        self.available() && self.state.as_ref().is_some_and(|state| state.enabled)
    }

    pub fn thread(&self) -> Option<&SkipPageThread> {
        self.threads.get(&self.page.as_ref()?.key)
    }

    pub fn asking(&self) -> bool {
        self.thread().is_some_and(|thread| thread.asking)
    }

    /// Starts over for another person, workspace or site; true when it did.
    /// An answer asked for before is then dropped (`identity` differs).
    pub fn follow(&mut self, identity: &str) -> bool {
        if self.identity == identity {
            return false;
        }
        self.identity = identity.to_string();
        self.request_serial = self.request_serial.wrapping_add(1);
        if let Some(cancel) = self.request_cancel.take() {
            cancel.cancel();
        }
        self.pending_draft = None;
        self.partial.clear();
        self.state = None;
        self.threads.clear();
        self.error = None;
        true
    }

    /// The page's thread, marked as asking, when Skip can be asked now.
    fn start(&mut self) -> Option<(SkipPageSnapshot, &mut SkipPageThread)> {
        let page = self.page.clone().filter(|_| self.enabled())?;
        let thread = self
            .threads
            .entry(page.key.clone())
            .or_insert_with(|| SkipPageThread::new(&page.text));
        if thread.asking {
            return None;
        }
        thread.asking = true;
        thread.error = None;
        Some((page, thread))
    }

    /// Starts the page's summary.
    pub fn begin_summary(&mut self) -> Option<SkipAsked> {
        let (page, thread) = self.start()?;
        thread.text = page.text.clone();
        thread.basis = page.basis.clone();
        Some(SkipAsked {
            page,
            turns: Vec::new(),
        })
    }

    /// The summary for `key` came back, for `identity`. A new summary keeps
    /// the page's questions and answers below it, and only offers to go
    /// somewhere: nothing moves unasked.
    pub fn summary_answered(
        &mut self,
        identity: &str,
        asked: &SkipAsked,
        answer: Result<SkipAnswer, String>,
        now_ms: i64,
    ) {
        if self.identity != identity {
            return;
        }
        let Some(thread) = self.threads.get_mut(&asked.page.key) else {
            return;
        };
        thread.asking = false;
        match answer {
            Ok(answer) => {
                thread.text = asked.page.text.clone();
                thread.basis = asked.page.basis.clone();
                thread.summary = Some(answer.message);
                thread.summarized_at_ms = Some(now_ms);
                thread.suggestions = answer.suggestions;
                thread.actions = answer.actions;
                thread.failures = 0;
                thread.failed_at_ms = None;
            }
            Err(error) => {
                thread.basis = asked.page.basis.clone();
                thread.error = Some(error);
                if thread.summary.is_none() {
                    thread.failures = thread.failures.saturating_add(1);
                    thread.failed_at_ms = Some(now_ms);
                }
            }
        }
    }

    /// Starts `question` about the page: the summary and earlier turns go
    /// with it.
    pub fn begin_question(&mut self, question: &str) -> Option<SkipAsked> {
        let (page, thread) = self.start()?;
        let mut turns: Vec<SkipTurn> = thread
            .summary
            .iter()
            .map(|summary| turn("assistant", summary))
            .collect();
        turns.extend(thread.turns.iter().cloned());
        thread.turns.push(turn("user", question));
        thread.suggestions.clear();
        Some(SkipAsked { page, turns })
    }

    /// The answer to the question asked about `asked`'s page, for
    /// `identity`: the actions to run now. A failure takes the question back.
    pub fn question_answered(
        &mut self,
        identity: &str,
        asked: &SkipAsked,
        answer: Result<SkipAnswer, String>,
    ) -> Vec<SkipAppAction> {
        if self.identity != identity {
            return Vec::new();
        }
        let Some(thread) = self.threads.get_mut(&asked.page.key) else {
            return Vec::new();
        };
        thread.asking = false;
        match answer {
            Ok(answer) => {
                thread.turns.push(turn("assistant", &answer.message));
                thread.suggestions = answer.suggestions;
                thread.actions.clear();
                answer.actions
            }
            Err(error) => {
                thread.turns.pop();
                thread.error = Some(error);
                Vec::new()
            }
        }
    }

    /// Notes under the page `key` what became of `action`: `done` when it
    /// ran, else that Skip found nothing.
    pub fn note_action(&mut self, key: &str, action: &SkipAppAction, done: Option<String>) {
        let Some(thread) = self.threads.get_mut(key) else {
            return;
        };
        if done.is_some() {
            thread.actions.retain(|offered| offered != action);
        }
        thread
            .done
            .push(done.unwrap_or_else(|| super::SKIP_NOT_FOUND.to_string()));
    }
}

fn turn(role: &str, content: &str) -> SkipTurn {
    SkipTurn {
        role: role.into(),
        content: content.into(),
    }
}
