//! The Skip panel at the window's end: a rail while collapsed, a column
//! beside the page while expanded, or the whole window. Skip summarizes
//! the page shown on its own, points out what needs the person, answers
//! questions about it, and can open sessions, searches and Settings
//! (desktop-core's `skip_panel.*`, feature-gated, off by default). The
//! Mac's `SkipPanelView` and `SkipPanelModel` are the reference.

use super::app::App;
use super::settings_page::{switch_accessory, toggle_switch};
use super::state::{Page, Pane};
use super::widgets::{self, clear, hbox, settings_divider, settings_row, text, vbox, LabelStyle};
use crate::models::{
    merge_local_sessions, skip_action_done, skip_action_label, skip_agent_page,
    skip_needs_summary, skip_plain_page, skip_sessions_page, skip_session_page,
    skip_settings_page, skip_visible_text, LocalSessionRow, SkipPageSnapshot, SkipPageThread,
    SkipPanelLayout, CHAT_SUBTITLE, CHAT_TITLE, SKIP_ABILITIES, SKIP_ABILITIES_TITLE, SKIP_ABOUT,
    SKIP_ABOUT_BODY, SKIP_ABOUT_TITLE, SKIP_ACTIONS_TITLE, SKIP_COLLAPSE, SKIP_ENVIRONMENT_OFF,
    SKIP_ENVIRONMENT_ON, SKIP_EXAMPLES, SKIP_EXAMPLES_TITLE, SKIP_EXIT_FULL_WINDOW, SKIP_EXPAND,
    SKIP_FULL_WINDOW, SKIP_NOT_FOUND, SKIP_NO_PAGE, SKIP_ON_THIS_PAGE, SKIP_PLACEHOLDER,
    SKIP_READING, SKIP_REFRESH, SKIP_SEND, SKIP_SETTING_DETAIL, SKIP_SETTING_TITLE,
    SKIP_SETTLE_MS, SKIP_SUGGESTIONS_TITLE, SKIP_THINKING, SKIP_TITLE, SKIP_TRANSCRIPT_LINES,
    SKIP_YOU,
};
use agent_relay_desktop_core::contract::method;
use agent_relay_desktop_core::contract::skip_panel::{
    SkipAppAction, SkipAppActionKind, SkipAskParams, SkipEnabledParams, SkipPage, SkipTurn,
};
use agent_relay_node::relay::contract::NoParams;
use gtk::{glib, prelude::*};
use gtk4 as gtk;
use std::cell::{Cell, RefCell};
use std::time::Duration;

/// Where the panel's layout is kept between launches.
const LAYOUT_KEY: &str = "skip_panel_layout";
/// The expanded column's and the rail's widths at 100 percent.
const COLUMN_WIDTH: i32 = 380;
const RAIL_WIDTH: i32 = 44;
/// The reading column's width while the panel fills the window.
const READABLE_WIDTH: i32 = 760;
/// Poll ticks between reads of whether the panel is on: 30 s of 5 s.
const STATE_TICKS: u32 = 6;
const MARK_ICON: &str = "starred-symbolic";

/// The panel's widgets.
pub struct SkipPanel {
    pub root: gtk::Box,
    edge: gtk::Separator,
    rail: gtk::Box,
    pub column: gtk::Box,
    subtitle: gtk::Label,
    spinner: gtk::Spinner,
    pub refresh: gtk::Button,
    full: gtk::Button,
    pub content: gtk::Box,
    scroll: gtk::ScrolledWindow,
    composer: gtk::Box,
    pub entry: gtk::Entry,
    pub send: gtk::Button,
    /// What the content was last drawn from, so a redraw with nothing new
    /// keeps it (and the person's scroll and selection).
    drawn: RefCell<String>,
    /// How many turns were drawn: one more scrolls to the newest.
    drawn_turns: Cell<usize>,
    /// The summary asked for once the page rests.
    timer: RefCell<Option<glib::SourceId>>,
}

impl SkipPanel {
    pub fn build(app: &App) -> SkipPanel {
        let root = hbox(0, &["sidebar", "skip-panel"]);
        root.set_hexpand(false);
        root.set_visible(false);
        let edge = gtk::Separator::new(gtk::Orientation::Vertical);
        root.append(&edge);

        let rail = vbox(8, &[]);
        super::zoom::size(&rail, RAIL_WIDTH, -1);
        super::zoom::margins(&rail, 44, 0, 0, 0);
        let open = gtk::Button::new();
        open.add_css_class("flat");
        open.add_css_class("skip-mark-button");
        open.set_child(Some(&mark(26)));
        open.set_halign(gtk::Align::Center);
        open.set_tooltip_text(Some(SKIP_EXPAND));
        widgets::name(&open, SKIP_EXPAND);
        widgets::action_cursor(&open);
        let expand = app.on(|app| app.set_skip_layout(SkipPanelLayout::Expanded));
        open.connect_clicked(move |_| expand());
        rail.append(&open);
        root.append(&rail);

        let column = vbox(0, &[]);
        column.set_vexpand(true);
        let header = hbox(10, &[]);
        super::zoom::size(&header, -1, 52);
        super::zoom::margins(&header, 0, 10, 0, 14);
        header.append(&mark(28));
        let words = vbox(1, &[]);
        words.set_valign(gtk::Align::Center);
        words.set_hexpand(true);
        words.append(&text(SKIP_TITLE, &["skip-title"]));
        let subtitle = text(SKIP_ON_THIS_PAGE, &["skip-subtitle", "secondary"]);
        subtitle.set_ellipsize(gtk::pango::EllipsizeMode::End);
        words.append(&subtitle);
        header.append(&words);
        let spinner = gtk::Spinner::new();
        spinner.set_visible(false);
        header.append(&spinner);
        let refresh = header_button(
            "view-refresh-symbolic",
            SKIP_REFRESH,
            app.on(|app| app.summarize_skip_page()),
        );
        header.append(&refresh);
        let about = gtk::MenuButton::new();
        about.set_icon_name("help-about-symbolic");
        about.add_css_class("flat");
        about.set_valign(gtk::Align::Center);
        about.set_tooltip_text(Some(SKIP_ABOUT));
        widgets::name(&about, SKIP_ABOUT);
        widgets::action_cursor(&about);
        let popover = gtk::Popover::new();
        let intro_scroll = widgets::scrolled(&{
            let holder = intro(None);
            widgets::pad(&holder, 24, None, None);
            holder
        });
        super::zoom::size(&intro_scroll, 400, 520);
        popover.set_child(Some(&intro_scroll));
        about.set_popover(Some(&popover));
        header.append(&about);
        let full = header_button(
            "view-fullscreen-symbolic",
            SKIP_FULL_WINDOW,
            app.on(|app| {
                app.set_skip_layout(match app.skip_layout() {
                    SkipPanelLayout::FullWindow => SkipPanelLayout::Expanded,
                    _ => SkipPanelLayout::FullWindow,
                })
            }),
        );
        header.append(&full);
        header.append(&header_button(
            "sidebar-show-right-symbolic",
            SKIP_COLLAPSE,
            app.on(|app| app.set_skip_layout(SkipPanelLayout::Collapsed)),
        ));
        column.append(&header);
        column.append(&gtk::Separator::new(gtk::Orientation::Horizontal));

        let content = vbox(14, &[]);
        widgets::pad(&content, 14, Some(16), None);
        let scroll = widgets::scrolled(&content);
        scroll.set_vexpand(true);
        column.append(&scroll);
        column.append(&gtk::Separator::new(gtk::Orientation::Horizontal));

        let composer = hbox(8, &[]);
        widgets::pad(&composer, 12, None, None);
        let entry = gtk::Entry::new();
        entry.set_hexpand(true);
        entry.set_placeholder_text(Some(SKIP_PLACEHOLDER));
        widgets::name(&entry, SKIP_PLACEHOLDER);
        let ask = app.on(|app| app.ask_skip(None));
        entry.connect_activate(move |_| ask());
        composer.append(&entry);
        let send = widgets::icon_button("go-up-symbolic", SKIP_SEND, &["suggested-action"], {
            let ask = app.on(|app| app.ask_skip(None));
            move || ask()
        });
        send.set_valign(gtk::Align::End);
        send.set_sensitive(false);
        let sensitivity = app.on(App::render_skip_composer);
        entry.connect_changed(move |_| sensitivity());
        composer.append(&send);
        column.append(&composer);
        root.append(&column);

        SkipPanel {
            root,
            edge,
            rail,
            column,
            subtitle,
            spinner,
            refresh,
            full,
            content,
            scroll,
            composer,
            entry,
            send,
            drawn: RefCell::default(),
            drawn_turns: Cell::new(0),
            timer: RefCell::default(),
        }
    }
}

fn header_button(icon_name: &str, tooltip: &str, on: impl Fn() + 'static) -> gtk::Button {
    let button = widgets::icon_button(icon_name, tooltip, &["flat"], on);
    button.set_valign(gtk::Align::Center);
    button
}

/// Skip's mark: a star in the accent color on a soft circle.
fn mark(size: i32) -> gtk::Widget {
    let holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
    holder.add_css_class("skip-mark");
    super::zoom::size(&holder, size, size);
    holder.set_valign(gtk::Align::Center);
    holder.set_halign(gtk::Align::Center);
    let image = widgets::icon(MARK_ICON, size / 2);
    image.set_vexpand(true);
    image.set_valign(gtk::Align::Center);
    holder.append(&image);
    holder.upcast()
}

/// An uppercase heading over a list in the panel.
fn heading(value: &str) -> gtk::Label {
    text(&value.to_uppercase(), &["skip-heading", "secondary"])
}

/// What Skip is and what it can do; with `app`, questions to ask about the
/// page with one click.
fn intro(app: Option<&App>) -> gtk::Box {
    let root = vbox(22, &[]);
    let top = vbox(12, &[]);
    let title = hbox(12, &[]);
    title.append(&mark(36));
    let name = text(SKIP_ABOUT_TITLE, &["skip-about-title"]).wrapped();
    name.set_valign(gtk::Align::Center);
    title.append(&name);
    top.append(&title);
    top.append(&text(SKIP_ABOUT_BODY, &["skip-body", "secondary"]).wrapped());
    root.append(&top);
    let abilities = vbox(16, &[]);
    abilities.append(&heading(SKIP_ABILITIES_TITLE));
    for (icon_name, title, detail) in SKIP_ABILITIES {
        let row = hbox(12, &[]);
        let glyph = widgets::icon(icon_name, 14);
        glyph.add_css_class("accent");
        glyph.set_valign(gtk::Align::Start);
        super::zoom::size(&glyph, 20, -1);
        row.append(&glyph);
        let words = vbox(4, &[]);
        words.set_hexpand(true);
        words.append(&text(title, &["skip-ability"]).wrapped());
        words.append(&text(detail, &["skip-small", "secondary"]).wrapped());
        row.append(&words);
        abilities.append(&row);
    }
    root.append(&abilities);
    if let Some(app) = app {
        let examples = vbox(8, &[]);
        examples.append(&heading(SKIP_EXAMPLES_TITLE));
        for example in SKIP_EXAMPLES {
            examples.append(&suggestion(app, example));
        }
        root.append(&examples);
    }
    root
}

/// A question to ask with one click.
fn suggestion(app: &App, question: &str) -> gtk::Button {
    let label = text(question, &["skip-small"]).wrapped();
    let button = gtk::Button::new();
    button.set_child(Some(&label));
    button.add_css_class("skip-suggestion");
    widgets::action_cursor(&button);
    widgets::name(&button, question);
    let question = question.to_string();
    let ask = app.on(move |app| app.ask_skip(Some(question.clone())));
    button.connect_clicked(move |_| ask());
    button
}

/// Skip's Markdown, or the person's question in a bubble.
fn turn_row(turn: &SkipTurn) -> gtk::Box {
    let mine = turn.role == "user";
    let row = vbox(4, &[]);
    let who = text(if mine { SKIP_YOU } else { SKIP_TITLE }, &["skip-small", "secondary"]);
    who.set_halign(if mine { gtk::Align::End } else { gtk::Align::Start });
    row.append(&who);
    let bubble = vbox(6, &[if mine { "skip-bubble-mine" } else { "skip-bubble" }]);
    if mine {
        bubble.append(&text(&turn.content, &["skip-body"]).wrapped().copyable());
    } else {
        bubble.append(&super::transcript::markdown_box(&skip_visible_text(&turn.content)));
    }
    row.append(&bubble);
    if mine {
        row.set_halign(gtk::Align::End);
        super::zoom::margins(&row, 0, 0, 0, 28);
    } else {
        super::zoom::margins(&row, 0, 28, 0, 0);
    }
    row
}

/// A spinner beside `label`.
fn busy(label: &str) -> gtk::Box {
    let row = hbox(6, &[]);
    let spinner = gtk::Spinner::new();
    spinner.start();
    row.append(&spinner);
    row.append(&text(label, &["skip-small", "secondary"]));
    row
}

impl App {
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
    /// answers, and nothing shows.
    pub(super) fn load_skip_panel(&self) {
        self.once::<method::SkipPanelState>("skip_panel", NoParams {}, App::load_skip_panel, |app, result| {
            let Ok(loaded) = result else {
                return;
            };
            let identity = app.skip_identity();
            let turned_on = app.update_state(|state| {
                state.skip.follow(&identity);
                let turned_on = loaded.enabled && !state.skip.enabled();
                state.skip.state = Some(loaded);
                turned_on
            });
            app.settings_changed();
            app.skip_page_changed();
            app.render_skip_panel();
            if turned_on {
                app.schedule_skip_summary();
            }
        });
    }

    /// The poll's share: whether the panel is on every 30 s, and the page
    /// shown on every tick, so new transcript lines reach Skip's view.
    pub(super) fn skip_panel_tick(&self, ticks: u32) {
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
                let rows = shell.pages.sessions.shown_rows();
                let search = self.with_state(|state| state.session_search.clone());
                skip_sessions_page(&rows, &search, chrono::Utc::now().timestamp_millis())
            }
            Page::Chat => {
                let key = shell.pages.chat.selected.borrow().clone();
                match key.and_then(|key| self.chat_agent(&key)) {
                    Some(agent) => {
                        let entries = shell.pages.chat.thread.latest_entries(SKIP_TRANSCRIPT_LINES * 2);
                        match agent.row() {
                            Some(row) => skip_session_page(row, &entries),
                            None => skip_agent_page(&agent.key(), &agent.name(), &agent.meta(), &entries),
                        }
                    }
                    None => skip_plain_page("chat", CHAT_TITLE, CHAT_SUBTITLE),
                }
            }
            Page::Messages => {
                skip_plain_page("messages", Page::Messages.title(), Page::Messages.subtitle())
            }
            Page::Settings(pane) => skip_settings_page(pane_name(pane), pane.title(), pane.subtitle()),
        })
    }

    /// Notes the page shown; a new one is summarized once it rests.
    pub(in crate::ui) fn skip_page_changed(&self) {
        if !self.skip_enabled() {
            return;
        }
        let Some(page) = self.skip_page_now() else {
            return;
        };
        let changed = self.update_state(|state| {
            if state.skip.page.as_ref() == Some(&page) {
                return false;
            }
            state.skip.page = Some(page);
            true
        });
        if changed {
            self.render_skip_panel();
            self.schedule_skip_summary();
        }
    }

    /// Asks for the page's summary once it has rested, when the panel is
    /// open and Skip has not summarized this page, or summarized it a while
    /// ago and it has changed since.
    fn schedule_skip_summary(&self) {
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

    /// Asks Skip for this page's summary now.
    pub fn summarize_skip_page(&self) {
        let identity = self.skip_identity();
        let asked = self.update_state(|state| {
            let skip = &mut state.skip;
            let page = skip.page.clone()?;
            if !skip.enabled() || skip.identity != identity {
                return None;
            }
            let thread = skip
                .threads
                .entry(page.key.clone())
                .or_insert_with(|| SkipPageThread::new(&page.text));
            if thread.asking {
                return None;
            }
            thread.text = page.text.clone();
            thread.asking = true;
            thread.error = None;
            Some(page)
        });
        let Some(page) = asked else {
            return;
        };
        self.render_skip_panel();
        let params = SkipAskParams {
            page: SkipPage {
                title: page.title.clone(),
                text: page.text.clone(),
            },
            turns: Vec::new(),
            question: None,
        };
        self.call::<method::SkipPanelAsk>(params, move |app, result| {
            app.update_state(|state| {
                if state.skip.identity != identity {
                    return;
                }
                match result {
                    // A new summary starts the page's conversation over; it
                    // only offers to go somewhere: nothing moves unasked.
                    Ok(answer) => {
                        state.skip.threads.insert(
                            page.key.clone(),
                            SkipPageThread {
                                text: page.text.clone(),
                                summary: Some(answer.message),
                                summarized_at_ms: Some(chrono::Utc::now().timestamp_millis()),
                                suggestions: answer.suggestions,
                                actions: answer.actions,
                                ..SkipPageThread::default()
                            },
                        );
                    }
                    Err(error) => {
                        if let Some(thread) = state.skip.threads.get_mut(&page.key) {
                            thread.asking = false;
                            thread.error = Some(error.message);
                        }
                    }
                }
            });
            app.render_skip_panel();
        });
    }

    /// Asks the draft, or `question`, about this page.
    pub fn ask_skip(&self, question: Option<String>) {
        let Some(shell) = self.shell() else {
            return;
        };
        let typed = question.is_none();
        let text = question
            .unwrap_or_else(|| shell.skip.entry.text().to_string())
            .trim()
            .to_string();
        if text.is_empty() {
            return;
        }
        let identity = self.skip_identity();
        let asked = self.update_state(|state| {
            let skip = &mut state.skip;
            let page = skip.page.clone()?;
            if !skip.enabled() || skip.asking() || skip.identity != identity {
                return None;
            }
            let thread = skip
                .threads
                .entry(page.key.clone())
                .or_insert_with(|| SkipPageThread::new(&page.text));
            let mut earlier: Vec<SkipTurn> = thread
                .summary
                .iter()
                .map(|summary| SkipTurn {
                    role: "assistant".into(),
                    content: summary.clone(),
                })
                .collect();
            earlier.extend(thread.turns.iter().cloned());
            thread.turns.push(SkipTurn {
                role: "user".into(),
                content: text.clone(),
            });
            thread.suggestions.clear();
            thread.asking = true;
            thread.error = None;
            Some((page, earlier))
        });
        let Some((page, earlier)) = asked else {
            return;
        };
        if typed {
            shell.skip.entry.set_text("");
        }
        self.render_skip_panel();
        let params = SkipAskParams {
            page: SkipPage {
                title: page.title.clone(),
                text: page.text.clone(),
            },
            turns: earlier,
            question: Some(text.clone()),
        };
        self.call::<method::SkipPanelAsk>(params, move |app, result| {
            let actions = app.update_state(|state| {
                if state.skip.identity != identity {
                    return Vec::new();
                }
                let Some(thread) = state.skip.threads.get_mut(&page.key) else {
                    return Vec::new();
                };
                thread.asking = false;
                match result {
                    Ok(answer) => {
                        thread.turns.push(SkipTurn {
                            role: "assistant".into(),
                            content: answer.message,
                        });
                        thread.suggestions = answer.suggestions;
                        thread.actions.clear();
                        answer.actions
                    }
                    Err(error) => {
                        thread.turns.pop();
                        thread.error = Some(error.message);
                        Vec::new()
                    }
                }
            });
            let failed = app.with_state(|state| {
                state.skip.threads.get(&page.key).is_some_and(|thread| thread.error.is_some())
            });
            if failed && typed {
                if let Some(shell) = app.shell() {
                    if shell.skip.entry.text().is_empty() {
                        shell.skip.entry.set_text(&text);
                    }
                }
            }
            app.render_skip_panel();
            // The person asked: Skip's actions run now, in order, and each
            // is noted on the page it was asked from.
            for action in actions {
                app.run_skip_action(&action, Some(&page.key));
            }
        });
    }

    /// Runs one of Skip's actions, from a button or an answer, and notes it
    /// on the page `key` (the page shown when none).
    fn run_skip_action(&self, action: &SkipAppAction, key: Option<&str>) {
        let key = key
            .map(str::to_string)
            .or_else(|| self.with_state(|state| state.skip.page.as_ref().map(|page| page.key.clone())));
        let ran = self.perform_skip_action(action);
        if let Some(key) = key {
            let label = skip_action_label(action, pane_title);
            self.update_state(|state| {
                if let Some(thread) = state.skip.threads.get_mut(&key) {
                    thread.done.push(if ran {
                        skip_action_done(&label)
                    } else {
                        SKIP_NOT_FOUND.to_string()
                    });
                    if ran {
                        thread.actions.retain(|offered| offered != action);
                    }
                }
            });
        }
        self.render_skip_panel();
    }

    /// Does one of Skip's checked actions: navigation only. False when
    /// there is nothing to open.
    pub fn perform_skip_action(&self, action: &SkipAppAction) -> bool {
        match action.kind {
            SkipAppActionKind::OpenSessions => self.go(Page::Sessions),
            SkipAppActionKind::OpenSession => {
                let Some(id) = action.session_id.as_deref() else {
                    return false;
                };
                if self.chat_agent(id).is_some() {
                    self.show_chat_page(Some(id));
                } else if let Some(row) = self.skip_session_row(id) {
                    self.open_session_conversation(&row);
                } else {
                    return false;
                }
            }
            SkipAppActionKind::SearchSessions => {
                let Some(query) = action.query.as_deref() else {
                    return false;
                };
                self.go(Page::Sessions);
                self.set_session_search(query);
            }
            SkipAppActionKind::OpenSettings => {
                let Some(pane) = action.pane.as_deref().and_then(pane_named) else {
                    return false;
                };
                self.go(Page::Settings(pane));
            }
            SkipAppActionKind::SessionDetails => {
                let (Some(show), Some(shell)) = (action.show, self.shell()) else {
                    return false;
                };
                let chat = &shell.pages.chat;
                if self.page() != Page::Chat || chat.selected.borrow().is_none() {
                    return false;
                }
                chat.details.set_active(show);
            }
            SkipAppActionKind::Panel => {
                let Some(layout) = action.layout.as_deref().and_then(SkipPanelLayout::from_name)
                else {
                    return false;
                };
                self.set_skip_layout(layout);
            }
        }
        true
    }

    /// The session Skip named by its id: the row's key, its session id, or
    /// `source:session_id`.
    fn skip_session_row(&self, id: &str) -> Option<LocalSessionRow> {
        self.with_state(|state| {
            let mut local = state.local_sessions.clone();
            for found in state.session_query.local_sessions.iter().flatten() {
                if !local.iter().any(|s| s.target.key() == found.target.key()) {
                    local.push(found.clone());
                }
            }
            merge_local_sessions(&state.sessions, &local)
                .into_iter()
                .find(|row| {
                    let session_id = row
                        .upload
                        .as_ref()
                        .map(|upload| upload.session_id.clone())
                        .or_else(|| row.relay.as_ref().map(|relay| relay.target.id.clone()))
                        .unwrap_or_default();
                    row.key() == id
                        || (!session_id.is_empty()
                            && (session_id == id || format!("{}:{session_id}", row.source()) == id))
                })
        })
    }

    // Drawing.

    /// Draws the panel from what was last read.
    pub(in crate::ui) fn render_skip_panel(&self) {
        let Some(shell) = self.shell() else {
            return;
        };
        let panel = &shell.skip;
        let layout = self.skip_layout();
        let enabled = self.skip_enabled();
        panel.root.set_visible(enabled);
        shell.root.set_visible(!(enabled && layout == SkipPanelLayout::FullWindow));
        if !enabled {
            return;
        }
        let collapsed = layout == SkipPanelLayout::Collapsed;
        let full = layout == SkipPanelLayout::FullWindow;
        panel.rail.set_visible(collapsed);
        panel.column.set_visible(!collapsed);
        panel.edge.set_visible(!full);
        panel.root.set_hexpand(full);
        panel.column.set_hexpand(full);
        super::zoom::size(&panel.column, if full { -1 } else { COLUMN_WIDTH }, -1);
        super::zoom::size(&panel.content, if full { READABLE_WIDTH } else { -1 }, -1);
        panel.content.set_halign(if full { gtk::Align::Center } else { gtk::Align::Fill });
        super::zoom::size(&panel.composer, if full { READABLE_WIDTH + 24 } else { -1 }, -1);
        panel.composer.set_halign(if full { gtk::Align::Center } else { gtk::Align::Fill });
        let (tooltip, icon_name) = if full {
            (SKIP_EXIT_FULL_WINDOW, "view-restore-symbolic")
        } else {
            (SKIP_FULL_WINDOW, "view-fullscreen-symbolic")
        };
        panel.full.set_child(Some(&widgets::icon(icon_name, 14)));
        panel.full.set_tooltip_text(Some(tooltip));
        widgets::name(&panel.full, tooltip);
        if collapsed {
            return;
        }
        let (page, thread) = self.with_state(|state| (state.skip.page.clone(), state.skip.thread().cloned()));
        let asking = thread.as_ref().is_some_and(|thread| thread.asking);
        panel
            .subtitle
            .set_text(page.as_ref().map_or(SKIP_ON_THIS_PAGE, |page| page.title.as_str()));
        panel.spinner.set_visible(asking);
        if asking {
            panel.spinner.start();
        } else {
            panel.spinner.stop();
        }
        panel.refresh.set_sensitive(page.is_some() && !asking);
        panel.entry.set_sensitive(page.is_some());
        self.render_skip_composer();
        let signature = format!("{full}|{:?}|{thread:?}", page.as_ref().map(|page| &page.key));
        if *panel.drawn.borrow() == signature {
            return;
        }
        *panel.drawn.borrow_mut() = signature;
        let turns = thread.as_ref().map_or(0, |thread| thread.turns.len());
        let scroll_down = panel.drawn_turns.replace(turns) != turns;
        clear(&panel.content);
        if page.is_none() {
            let empty = text(SKIP_NO_PAGE, &["skip-body", "secondary"]).wrapped().centered();
            panel.content.append(&empty);
            let line = gtk::Separator::new(gtk::Orientation::Horizontal);
            super::zoom::margins(&line, 12, 0, 12, 0);
            panel.content.append(&line);
            panel.content.append(&intro(None));
            return;
        }
        panel.content.append(&self.skip_summary_card(thread.as_ref()));
        let Some(thread) = thread else {
            return;
        };
        if !thread.actions.is_empty() && !thread.asking {
            let list = vbox(6, &[]);
            list.append(&heading(SKIP_ACTIONS_TITLE));
            for action in &thread.actions {
                let label = skip_action_label(action, pane_title);
                let button = widgets::labeled_button(&label, "go-jump-symbolic", &["flat", "skip-link"], {
                    let action = action.clone();
                    let run = self.on(move |app| app.run_skip_action(&action, None));
                    move || run()
                });
                button.set_halign(gtk::Align::Start);
                list.append(&button);
            }
            panel.content.append(&list);
        }
        for turn in &thread.turns {
            panel.content.append(&turn_row(turn));
        }
        for line in &thread.done {
            let row = hbox(6, &[]);
            row.append(&widgets::icon("go-next-symbolic", 12));
            row.append(&text(line, &["skip-small", "secondary"]).wrapped());
            panel.content.append(&row);
        }
        if thread.asking && thread.summary.is_some() {
            panel.content.append(&busy(SKIP_THINKING));
        }
        if let Some(error) = &thread.error {
            panel.content.append(&text(error, &["skip-small", "warn"]).wrapped().copyable());
        }
        let suggestions = thread.shown_suggestions();
        if !thread.asking && !suggestions.is_empty() {
            let list = vbox(6, &[]);
            list.append(&heading(SKIP_SUGGESTIONS_TITLE));
            for question in &suggestions {
                list.append(&suggestion(self, question));
            }
            panel.content.append(&list);
        }
        if scroll_down {
            let scroll = panel.scroll.clone();
            glib::idle_add_local_once(move || {
                let adjustment = scroll.vadjustment();
                adjustment.set_value(adjustment.upper());
            });
        }
    }

    fn skip_summary_card(&self, thread: Option<&SkipPageThread>) -> gtk::Box {
        let card = vbox(8, &["skip-card"]);
        let title = hbox(6, &[]);
        let glyph = widgets::icon("edit-find-symbolic", 12);
        glyph.add_css_class("accent");
        title.append(&glyph);
        title.append(&heading(SKIP_ON_THIS_PAGE));
        card.append(&title);
        match thread.and_then(|thread| thread.summary.as_deref()) {
            Some(summary) => card.append(&super::transcript::markdown_box(&skip_visible_text(summary))),
            None if thread.is_none_or(|thread| thread.error.is_none()) => card.append(&busy(SKIP_READING)),
            None => {}
        }
        card
    }

    /// Ask is offered for a typed question while Skip is not answering.
    fn render_skip_composer(&self) {
        let Some(shell) = self.shell() else {
            return;
        };
        let can = self.with_state(|state| state.skip.page.is_some() && !state.skip.asking())
            && !shell.skip.entry.text().trim().is_empty();
        shell.skip.send.set_sensitive(can);
    }

    // Settings › Messages.

    /// The switch that turns the panel on, once the core reports it.
    pub(super) fn append_skip_panel_row(&self, group: &gtk::Box) {
        let Some((enabled, by_environment, pending, error)) = self.with_state(|state| {
            let skip = &state.skip;
            let loaded = skip.state.as_ref()?;
            Some((loaded.enabled, loaded.enabled_by_environment, skip.setting_pending, skip.error.clone()))
        }) else {
            return;
        };
        let notice: Vec<gtk::Widget> = if by_environment {
            let words = if enabled { SKIP_ENVIRONMENT_ON } else { SKIP_ENVIRONMENT_OFF };
            vec![text(words, &["secondary", "caption"]).wrapped().upcast()]
        } else {
            error
                .map(|error| widgets::notice(&error, widgets::Tone::Error))
                .into_iter()
                .collect()
        };
        let weak = self.downgrade();
        let switch = toggle_switch(SKIP_SETTING_TITLE, enabled, !pending && !by_environment, move |enabled| {
            if let Some(app) = weak.upgrade().filter(|app| !app.inner.updating.get()) {
                app.change_skip_panel(enabled);
            }
        });
        settings_divider(group, 62);
        group.append(
            &settings_row(
                SKIP_SETTING_TITLE,
                SKIP_SETTING_DETAIL,
                MARK_ICON,
                Some(&switch_accessory(&switch, pending)),
                &notice,
            )
            .0,
        );
    }

    fn change_skip_panel(&self, enabled: bool) {
        let started = self.update_state(|state| {
            if state.skip.setting_pending {
                return false;
            }
            state.skip.setting_pending = true;
            state.skip.error = None;
            true
        });
        if !started {
            return;
        }
        glib::idle_add_local_once(self.on(|app| app.settings_changed()));
        self.call::<method::SkipPanelSetEnabled>(SkipEnabledParams { enabled }, move |app, result| {
            app.update_state(|state| {
                state.skip.setting_pending = false;
                match result {
                    Ok(saved) => state.skip.state = Some(saved),
                    Err(error) => state.skip.error = Some(error.message),
                }
            });
            app.settings_changed();
            app.skip_page_changed();
            app.render_skip_panel();
            if enabled {
                app.schedule_skip_summary();
            }
        });
    }
}

/// A Settings pane by the name the core and the Mac use.
fn pane_named(name: &str) -> Option<Pane> {
    Some(match name {
        "general" => Pane::General,
        "tools" => Pane::Tools,
        "opening" => Pane::Opening,
        "relay" => Pane::Relay,
        "sharing" => Pane::Sharing,
        "account" => Pane::Account,
        "about" => Pane::About,
        "diagnostics" => Pane::Diagnostics,
        _ => return None,
    })
}

fn pane_name(pane: Pane) -> &'static str {
    match pane {
        Pane::General => "general",
        Pane::Tools => "tools",
        Pane::Opening => "opening",
        Pane::Relay => "relay",
        Pane::Sharing => "sharing",
        Pane::Account => "account",
        Pane::About => "about",
        Pane::Diagnostics => "diagnostics",
    }
}

fn pane_title(name: &str) -> Option<&'static str> {
    pane_named(name).map(Pane::title)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pane_has_the_name_the_core_checks() {
        for pane in [
            Pane::General,
            Pane::Tools,
            Pane::Opening,
            Pane::Relay,
            Pane::Sharing,
            Pane::Account,
            Pane::About,
            Pane::Diagnostics,
        ] {
            assert_eq!(pane_named(pane_name(pane)), Some(pane));
        }
        assert_eq!(pane_named("secrets"), None);
        assert_eq!(pane_title("relay"), Some("Messages"));
    }
}
