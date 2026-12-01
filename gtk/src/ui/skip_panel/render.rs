//! Drawing the panel, and its switch in Settings › Messages.

use super::actions::pane_title;
use super::{busy, heading, intro, suggestion, turn_row, SkipPanel, COLUMN_WIDTH, MARK_ICON, READABLE_WIDTH};
use crate::models::{
    skip_action_label, skip_visible_text, SkipPageSnapshot, SkipPageThread, SkipPanelLayout,
    SKIP_ACTIONS_TITLE, SKIP_CALL, SKIP_ENVIRONMENT_OFF, SKIP_ENVIRONMENT_ON, SKIP_EXIT_FULL_WINDOW,
    SKIP_FULL_WINDOW, SKIP_NO_PAGE, SKIP_ON_THIS_PAGE, SKIP_READING, SKIP_SETTING_DETAIL,
    SKIP_SETTING_TITLE, SKIP_SUGGESTIONS_TITLE, SKIP_THINKING,
};
use crate::ui::app::App;
use crate::ui::settings_page::{switch_accessory, toggle_switch};
use crate::ui::widgets::{self, clear, hbox, settings_divider, settings_row, text, vbox, LabelStyle};
use agent_relay_desktop_core::contract::method;
use agent_relay_desktop_core::contract::skip_panel::SkipEnabledParams;
use gtk::{glib, prelude::*};
use gtk4 as gtk;

impl App {
    /// Draws the panel from what was last read, for whoever is signed in
    /// now.
    pub(in crate::ui) fn render_skip_panel(&self) {
        let Some(shell) = self.shell() else {
            return;
        };
        self.follow_skip_identity();
        let layout = self.skip_layout();
        let enabled = self.skip_enabled();
        shell.skip.root.set_visible(enabled);
        shell.root.set_visible(!(enabled && layout == SkipPanelLayout::FullWindow));
        if !enabled {
            return;
        }
        place(&shell.skip, layout);
        if layout == SkipPanelLayout::Collapsed {
            return;
        }
        let (page, thread) = self.with_state(|state| (state.skip.page.clone(), state.skip.thread().cloned()));
        self.render_skip_header(&shell.skip, page.as_ref(), thread.as_ref());
        let signature = format!("{layout:?}|{:?}|{thread:?}", page.as_ref().map(|page| &page.key));
        if *shell.skip.drawn.borrow() == signature {
            return;
        }
        *shell.skip.drawn.borrow_mut() = signature;
        let turns = thread.as_ref().map_or(0, |thread| thread.turns.len());
        let scroll_down = shell.skip.drawn_turns.replace(turns) != turns;
        clear(&shell.skip.content);
        match (page, thread) {
            (None, _) => no_page(&shell.skip.content),
            (Some(_), thread) => self.render_skip_thread(&shell.skip.content, thread.as_ref()),
        }
        if scroll_down {
            let scroll = shell.skip.scroll.clone();
            glib::idle_add_local_once(move || {
                let adjustment = scroll.vadjustment();
                adjustment.set_value(adjustment.upper());
            });
        }
    }

    /// The page's name, whether Skip is busy, and what can be asked.
    fn render_skip_header(&self, panel: &SkipPanel, page: Option<&SkipPageSnapshot>, thread: Option<&SkipPageThread>) {
        let asking = thread.is_some_and(|thread| thread.asking);
        panel
            .subtitle
            .set_text(page.map_or(SKIP_ON_THIS_PAGE, |page| page.title.as_str()));
        panel.spinner.set_visible(asking);
        if asking {
            panel.spinner.start();
        } else {
            panel.spinner.stop();
        }
        panel.refresh.set_sensitive(page.is_some() && !asking);
        // This app has no voice connection: the button says why, from the core.
        let reason = self.with_state(|state| state.skip.voice.as_ref().and_then(|v| v.reason.clone()));
        let words = reason.as_deref().unwrap_or(SKIP_CALL);
        panel.call.set_tooltip_text(Some(words));
        widgets::name(&panel.call, words);
        panel.entry.set_sensitive(page.is_some());
        self.render_skip_composer();
    }

    /// The summary, what Skip offers to open, the questions and answers,
    /// what Skip did, and what to ask next.
    fn render_skip_thread(&self, content: &gtk::Box, thread: Option<&SkipPageThread>) {
        content.append(&summary_card(thread));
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
            content.append(&list);
        }
        for turn in &thread.turns {
            content.append(&turn_row(turn));
        }
        for line in &thread.done {
            let row = hbox(6, &[]);
            row.append(&widgets::icon("go-next-symbolic", 12));
            row.append(&text(line, &["skip-small", "secondary"]).wrapped());
            content.append(&row);
        }
        if thread.asking && thread.summary.is_some() {
            content.append(&busy(SKIP_THINKING));
        }
        if let Some(error) = &thread.error {
            content.append(&text(error, &["skip-small", "warn"]).wrapped().copyable());
        }
        let suggestions = thread.shown_suggestions();
        if !thread.asking && !suggestions.is_empty() {
            let list = vbox(6, &[]);
            list.append(&heading(SKIP_SUGGESTIONS_TITLE));
            for question in &suggestions {
                list.append(&suggestion(self, question));
            }
            content.append(&list);
        }
    }

    /// Ask is offered for a typed question while Skip is not answering.
    pub(super) fn render_skip_composer(&self) {
        let Some(shell) = self.shell() else {
            return;
        };
        let can = self.with_state(|state| state.skip.page.is_some() && !state.skip.asking())
            && !shell.skip.entry.text().trim().is_empty();
        shell.skip.send.set_sensitive(can);
    }

    // Settings › Messages.

    /// The switch that turns the panel on, once the core reports it.
    pub(in crate::ui) fn append_skip_panel_row(&self, group: &gtk::Box) {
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
            if enabled {
                app.schedule_skip_summary();
            }
        });
    }
}

/// Sizes the panel for `layout`: a rail, a column, or the whole window.
fn place(panel: &SkipPanel, layout: SkipPanelLayout) {
    let collapsed = layout == SkipPanelLayout::Collapsed;
    let full = layout == SkipPanelLayout::FullWindow;
    panel.rail.set_visible(collapsed);
    panel.column.set_visible(!collapsed);
    panel.edge.set_visible(!full);
    panel.root.set_hexpand(full);
    panel.column.set_hexpand(full);
    crate::ui::zoom::size(&panel.column, if full { -1 } else { COLUMN_WIDTH }, -1);
    crate::ui::zoom::size(&panel.content, if full { READABLE_WIDTH } else { -1 }, -1);
    crate::ui::zoom::size(&panel.composer, if full { READABLE_WIDTH + 24 } else { -1 }, -1);
    let align = if full { gtk::Align::Center } else { gtk::Align::Fill };
    panel.content.set_halign(align);
    panel.composer.set_halign(align);
    let (tooltip, icon_name) = if full {
        (SKIP_EXIT_FULL_WINDOW, "view-restore-symbolic")
    } else {
        (SKIP_FULL_WINDOW, "view-fullscreen-symbolic")
    };
    panel.full.set_child(Some(&widgets::icon(icon_name, 14)));
    panel.full.set_tooltip_text(Some(tooltip));
    widgets::name(&panel.full, tooltip);
}

/// What shows before a page is open: what Skip is.
fn no_page(content: &gtk::Box) {
    content.append(&text(SKIP_NO_PAGE, &["skip-body", "secondary"]).wrapped().centered());
    let line = gtk::Separator::new(gtk::Orientation::Horizontal);
    crate::ui::zoom::margins(&line, 12, 0, 12, 0);
    content.append(&line);
    content.append(&intro(None));
}

/// Skip's summary of the page, or that it is reading it.
fn summary_card(thread: Option<&SkipPageThread>) -> gtk::Box {
    let card = vbox(8, &["skip-card"]);
    let title = hbox(6, &[]);
    let glyph = widgets::icon("edit-find-symbolic", 12);
    glyph.add_css_class("accent");
    title.append(&glyph);
    title.append(&heading(SKIP_ON_THIS_PAGE));
    card.append(&title);
    match thread.and_then(|thread| thread.summary.as_deref()) {
        Some(summary) => card.append(&crate::ui::transcript::markdown_box(&skip_visible_text(summary))),
        None if thread.is_none_or(|thread| thread.error.is_none()) => card.append(&busy(SKIP_READING)),
        None => {}
    }
    card
}
