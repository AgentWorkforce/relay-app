//! Following the page shown and asking Skip about it.

use super::{LAYOUT_KEY, STATE_TICKS, TICK};
use crate::models::{
    skip_agent_page, skip_needs_summary, skip_plain_page, skip_sessions_page, skip_session_page,
    SkipAsked, SkipPageSnapshot, SkipPanelLayout, CHAT_SUBTITLE, CHAT_TITLE, SKIP_SETTLE_MS,
    SKIP_TRANSCRIPT_LINES,
};
use crate::ui::app::App;
use crate::ui::state::Page;
use agent_relay_desktop_core::contract::method;
use agent_relay_desktop_core::contract::skip_panel::{SkipAskParams, SkipPage};
use agent_relay_node::relay::contract::NoParams;
use gtk::{glib, prelude::*};
use gtk4 as gtk;
use std::time::Duration;

impl App {
    /// Starts the panel's poll, which stops with the panel's `root`.
    pub(super) fn start_skip_poll(&self, root: &gtk::Box) {
        let (app, root) = (self.downgrade(), root.downgrade());
        let ticks = std::cell::Cell::new(0u32);
        glib::timeout_add_local(TICK, move || {
            let (Some(app), Some(_)) = (app.upgrade(), root.upgrade()) else {
                return glib::ControlFlow::Break;
            };
            ticks.set(ticks.get().wrapping_add(1));
            app.skip_panel_tick(ticks.get());
            glib::ControlFlow::Continue
        });
    }

    // The panel's data.

    /// Whose pages these are: another person, workspace or site starts
    /// every conversation over.
    fn skip_identity(&self) -> String {
        self.with_state(|state| {
            let account = state.account();
            format!(
                "{}|{}|{}",
                account.site_url.unwrap_or_default(),
                account.person.and_then(|person| person.id.or(person.email)).unwrap_or_default(),
                account.workspace_id.unwrap_or_default()
            )
        })
    }

    /// Forgets the last person's pages once someone else is signed in, and
    /// reads the page shown again for them; the identity now.
    pub(super) fn follow_skip_identity(&self) -> String {
        let identity = self.skip_identity();
        if self.update_state(|state| state.skip.follow(&identity)) {
            self.schedule_skip_summary();
        }
        identity
    }

    pub fn skip_layout(&self) -> SkipPanelLayout {
        self.prefs()
            .get(LAYOUT_KEY)
            .and_then(|value| value.as_str())
            .and_then(SkipPanelLayout::from_name)
            .unwrap_or_default()
    }

    pub fn set_skip_layout(&self, layout: SkipPanelLayout) {
        if self.skip_layout() == layout {
            return;
        }
        let saved = self
            .inner
            .prefs
            .borrow_mut()
            .set(LAYOUT_KEY, serde_json::Value::String(layout.as_str().into()));
        if let Err(error) = saved {
            eprintln!("Agent Relay could not save the Skip panel's layout: {error}");
        }
        self.render_skip_panel();
        if layout != SkipPanelLayout::Collapsed {
            self.schedule_skip_summary();
        }
    }

    pub fn skip_enabled(&self) -> bool {
        self.with_state(|state| state.skip.enabled())
    }

    /// Reads whether the panel is on; a core built without it never
    /// answers, and nothing shows. A build that does not offer Skip (a site
    /// build, `skip::available`) does not ask.
    pub(in crate::ui) fn load_skip_panel(&self) {
        if !agent_relay_desktop_core::skip::available() {
            return;
        }
        self.once::<method::SkipPanelState>("skip_panel", NoParams {}, App::load_skip_panel, |app, result| {
            let Ok(loaded) = result else {
                return;
            };
            app.follow_skip_identity();
            let turned_on = app.update_state(|state| {
                let turned_on = loaded.enabled && !state.skip.enabled();
                state.skip.state = Some(loaded);
                turned_on
            });
            app.settings_changed();
            app.skip_page_changed();
            if turned_on {
                app.schedule_skip_summary();
            }
        });
    }

    /// The panel's poll (`TICK`): whether it is on every 30 s, and the page
    /// shown on every tick, so new transcript lines and rows reach Skip.
    fn skip_panel_tick(&self, ticks: u32) {
        if !self.with_state(|state| state.connected()) {
            return;
        }
        if ticks % STATE_TICKS == 0 {
            self.load_skip_panel();
        }
        self.skip_page_changed();
    }

    // The page shown.

    /// The page the window shows, as Skip is told about it.
    fn skip_page_now(&self) -> Option<SkipPageSnapshot> {
        let shell = self.shell()?;
        Some(match self.page() {
            Page::Sessions => {
                let drawn = shell.pages.sessions.drawn.borrow();
                let rows: Vec<_> = drawn.iter().map(|row| row.session.clone()).collect();
                let search = self.with_state(|state| state.session_search.clone());
                skip_sessions_page(&rows, &search, chrono::Utc::now().timestamp_millis())
            }
            Page::Chat => {
                let key = shell.pages.chat.selected.borrow().clone();
                let Some(agent) = key.and_then(|key| self.chat_agent(&key)) else {
                    return Some(skip_plain_page("chat", CHAT_TITLE, CHAT_SUBTITLE));
                };
                let entries = shell.pages.chat.thread.latest_entries(SKIP_TRANSCRIPT_LINES * 2);
                match agent.row() {
                    Some(row) => skip_session_page(row, &entries),
                    None => skip_agent_page(&agent.key(), &agent.name(), &agent.meta(), &entries),
                }
            }
            Page::Messages => {
                skip_plain_page("messages", Page::Messages.title(), Page::Messages.subtitle())
            }
            Page::Settings(pane) => super::actions::settings_page(pane),
        })
    }

    /// Notes the page shown, and draws the panel; a new page is summarized
    /// once it rests.
    pub(in crate::ui) fn skip_page_changed(&self) {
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
        let wanted = self.skip_layout() != SkipPanelLayout::Collapsed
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
            app.follow_skip_identity();
            let failed = result.is_err();
            let answer = result.map_err(|error| error.message);
            let actions = app.update_state(|state| state.skip.question_answered(&identity, &asked, answer));
            if failed && typed {
                app.restore_skip_draft(&text);
            }
            app.render_skip_panel();
            for action in actions {
                app.run_skip_action(&action, Some(&asked.page.key));
            }
        });
    }

    /// Puts a question that failed back in an empty composer.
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
    }
}
