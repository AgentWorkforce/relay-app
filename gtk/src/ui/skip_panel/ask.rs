//! A stable build's Home conversation: following what Home shows and
//! asking Skip about it (desktop-core's `skip_panel.ask`), as before Home's
//! direct messages with Skip, a beta feature (`docs/beta-features.md`).
//! When that graduates, this file goes.

use crate::beta_features;
use crate::models::{home_page, skip_needs_summary, SkipAsked, SkipPageSnapshot, SKIP_SETTLE_MS};
use crate::ui::app::App;
use crate::ui::state::Page;
use agent_relay_desktop_core::contract::method;
use agent_relay_desktop_core::contract::skip_panel::{SkipAskParams, SkipPage};
use gtk::{glib, prelude::*};
use gtk4 as gtk;
use std::time::Duration;

impl App {
    // The page shown.

    /// Home, as Skip is told about it. Only Home talks to Skip.
    fn skip_page_now(&self) -> Option<SkipPageSnapshot> {
        if self.page() != Page::Home {
            return None;
        }
        let machines = self.workspace_machines();
        Some(self.with_state(|state| {
            let live = state
                .local_sessions
                .iter()
                .filter(|session| session.live && session.registration.is_some())
                .count();
            home_page(&state.workspace.topics(), &machines, live)
        }))
    }

    /// Notes the page shown, and draws the panel; a new page is summarized
    /// once it rests. A beta build reads its direct messages instead.
    pub(in crate::ui) fn skip_page_changed(&self) {
        if beta_features::enabled() {
            return;
        }
        self.follow_skip_identity();
        let page = self.skip_enabled().then(|| self.skip_page_now()).flatten();
        let changed = page.is_some_and(|page| {
            self.update_state(|state| {
                let changed = state.skip.page.as_ref() != Some(&page);
                state.skip.page = Some(page);
                changed
            })
        });
        self.render_skip_panel();
        // A failed first summary is tried again on its backoff, so the
        // check runs on every tick while one is waiting.
        let retrying = self.with_state(|state| {
            state.skip.thread().is_some_and(|thread| {
                thread.summary.is_none() && thread.error.is_some() && !thread.asking
            })
        });
        let pending = self
            .shell()
            .is_some_and(|shell| shell.skip.timer.borrow().is_some());
        if changed || (retrying && !pending) {
            self.schedule_skip_summary();
        }
    }

    /// Asks for the page's summary once it has rested, when the panel is
    /// open and Skip has not summarized this page, or summarized it a while
    /// ago and it has changed since.
    pub(super) fn schedule_skip_summary(&self) {
        let Some(shell) = self.shell() else {
            return;
        };
        if let Some(timer) = shell.skip.timer.borrow_mut().take() {
            timer.remove();
        }
        let wanted = self.page() == Page::Home
            && self.with_state(|state| {
                let skip = &state.skip;
                skip.enabled()
                    && skip.page.as_ref().is_some_and(|page| {
                        skip_needs_summary(skip.thread(), page, chrono::Utc::now().timestamp_millis())
                    })
            });
        if !wanted {
            return;
        }
        let weak = self.downgrade();
        let timer = glib::timeout_add_local_once(Duration::from_millis(SKIP_SETTLE_MS), move || {
            if let Some(app) = weak.upgrade() {
                if let Some(shell) = app.shell() {
                    shell.skip.timer.borrow_mut().take();
                }
                app.summarize_skip_page();
            }
        });
        *shell.skip.timer.borrow_mut() = Some(timer);
    }

    // Asking.

    /// Asks Skip for this page's summary now. A new summary keeps the
    /// page's questions and answers.
    pub fn summarize_skip_page(&self) {
        let identity = self.follow_skip_identity();
        let Some(asked) = self.update_state(|state| state.skip.begin_summary()) else {
            return;
        };
        self.render_skip_panel();
        self.call::<method::SkipPanelAsk>(ask_params(&asked, None), move |app, result| {
            // An answer for someone signed in before lands nowhere.
            app.follow_skip_identity();
            let now = chrono::Utc::now().timestamp_millis();
            let answer = result.map_err(|error| error.message);
            app.update_state(|state| state.skip.summary_answered(&identity, &asked, answer, now));
            app.render_skip_panel();
        });
    }

    /// Asks the draft, or `question`, about this page; the answer's actions
    /// run once it comes, since the person asked.
    pub fn ask_skip(&self, question: Option<String>) {
        let Some(shell) = self.shell() else {
            return;
        };
        let typed = question.is_none();
        let text = question.unwrap_or_else(|| shell.skip.entry.text().to_string());
        let text = text.trim().to_string();
        if text.is_empty() {
            return;
        }
        let identity = self.follow_skip_identity();
        let Some(asked) = self.update_state(|state| state.skip.begin_question(&text)) else {
            return;
        };
        if typed {
            shell.skip.entry.set_text("");
        }
        self.render_skip_panel();
        self.call::<method::SkipPanelAsk>(ask_params(&asked, Some(&text)), move |app, result| {
            let now = app.follow_skip_identity();
            let failed = result.is_err();
            let answer = result.map_err(|error| error.message);
            let actions = app.update_state(|state| state.skip.question_answered(&identity, &asked, answer));
            // Only for whoever asked it: never into someone else's composer.
            if failed && typed && now == identity {
                app.restore_skip_draft(&text);
            }
            app.render_skip_panel();
            for action in actions {
                app.run_skip_action(&action, Some(&asked.page.key));
            }
        });
    }

    /// Puts a question that failed back in an empty composer, for the
    /// site, person and workspace that asked it.
    fn restore_skip_draft(&self, text: &str) {
        if let Some(shell) = self.shell() {
            if shell.skip.entry.text().is_empty() {
                shell.skip.entry.set_text(text);
            }
        }
    }
}

fn ask_params(asked: &SkipAsked, question: Option<&str>) -> SkipAskParams {
    SkipAskParams {
        page: SkipPage {
            title: asked.page.title.clone(),
            text: asked.page.text.clone(),
        },
        turns: asked.turns.clone(),
        question: question.map(str::to_string),
        spoken: false,
    }
}
