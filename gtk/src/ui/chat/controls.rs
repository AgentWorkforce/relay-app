//! The details panel beside a conversation. For a session on this
//! computer it holds the session's own controls (`transcript.rs`): its
//! title, opening it in its own app, taking over or ending a spawned agent,
//! receiving messages, its agent name and its upload. For an agent
//! elsewhere it offers its uploaded session on the web.

use super::super::app::App;
use super::super::widgets::{self, vbox};
use crate::models::{chat_web_url, ChatAgent, CHAT_VIEW_WEB, CHAT_VIEW_WEB_HELP};
use crate::models::{
    resized_details_width, restored_details_width, SESSION_DETAILS_DEFAULT, SESSION_DETAILS_MAX,
    SESSION_DETAILS_MIN, SESSION_DETAILS_OPEN_KEY, SESSION_DETAILS_WIDTH_KEY,
};
use gtk::prelude::*;
use gtk4 as gtk;
use std::{cell::Cell, rc::Rc};

pub struct Controls {
    /// The panel, shown or hidden by the header's Details button.
    pub root: gtk::Box,
    /// An agent elsewhere's session on the web.
    pub view_web: gtk::Button,
    pub pane: gtk::Overlay,
    handle: gtk::Box,
    width: Rc<Cell<i32>>,
    compact: Rc<Cell<bool>>,
    wide_open: Rc<Cell<bool>>,
}

impl Controls {
    pub fn build() -> Controls {
        let root = vbox(24, &["chat-details"]);
        root.set_hexpand(false);
        let view_web = gtk::Button::with_label(CHAT_VIEW_WEB);
        view_web.add_css_class("session-action");
        view_web.set_tooltip_text(Some(CHAT_VIEW_WEB_HELP));
        view_web.set_visible(false);
        widgets::action_cursor(&view_web);
        widgets::name(&view_web, CHAT_VIEW_WEB);
        root.append(&view_web);
        let scroll = widgets::scrolled(&root);
        scroll.set_hscrollbar_policy(gtk::PolicyType::Never);
        let pane = gtk::Overlay::new();
        pane.set_child(Some(&scroll));
        pane.set_halign(gtk::Align::Start);
        pane.set_vexpand(true);
        let handle = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .accessible_role(gtk::AccessibleRole::Separator)
            .build();
        handle.add_css_class("session-details-resizer");
        super::super::zoom::size(&handle, 7, -1);
        handle.set_halign(gtk::Align::End);
        handle.set_focusable(true);
        handle.set_cursor_from_name(Some("col-resize"));
        widgets::name(&handle, "Resize session details");
        details_accessibility(&handle, SESSION_DETAILS_DEFAULT);
        handle.set_tooltip_text(Some("Drag or use Left/Right Arrow to resize; Shift makes larger steps. Double-click to reset."));
        pane.add_overlay(&handle);
        Controls {
            root,
            view_web,
            pane,
            handle,
            width: Rc::new(Cell::new(SESSION_DETAILS_DEFAULT)),
            compact: Rc::new(Cell::new(false)),
            wide_open: Rc::new(Cell::new(true)),
        }
    }
}

impl App {
    pub(super) fn connect_chat_controls(&self, page: &super::ChatPage) {
        let controls = &page.controls;
        let web = self.on(App::view_chat_agent_on_web);
        controls.view_web.connect_clicked(move |_| web());
        self.connect_details_preferences(page);
        self.connect_details_layout(page);
        self.connect_details_resize(controls);
    }

    fn connect_details_preferences(&self, page: &super::ChatPage) {
        let controls = &page.controls;
        let width = restored_details_width(
            self.prefs()
                .get(SESSION_DETAILS_WIDTH_KEY)
                .and_then(serde_json::Value::as_i64),
        );
        let open = self
            .prefs()
            .get(SESSION_DETAILS_OPEN_KEY)
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(true);
        controls.width.set(width);
        controls.wide_open.set(open);
        page.details.set_active(open);
        let (compact, wide_open, weak) = (
            controls.compact.clone(),
            controls.wide_open.clone(),
            self.downgrade(),
        );
        page.details.connect_toggled(move |toggle| {
            if !compact.get() {
                wide_open.set(toggle.is_active());
                if let Some(app) = weak.upgrade() {
                    let _ = app
                        .inner
                        .prefs
                        .borrow_mut()
                        .set(SESSION_DETAILS_OPEN_KEY, toggle.is_active().into());
                }
            }
        });
    }

    fn connect_details_layout(&self, page: &super::ChatPage) {
        let controls = &page.controls;
        let (width, compact, wide_open) = (
            controls.width.clone(),
            controls.compact.clone(),
            controls.wide_open.clone(),
        );
        let (pane, handle, conversation, toggle) = (
            controls.pane.clone(),
            controls.handle.clone(),
            page.conversation.clone(),
            page.details.clone(),
        );
        let last = Cell::new((0, false, -1, false, 0));
        page.details_body.add_tick_callback(move |body, _| {
            if body.width() <= 0 {
                return gtk::glib::ControlFlow::Continue;
            }
            let current_zoom = super::super::zoom::current();
            let zoom = current_zoom.factor();
            let narrow = f64::from(body.width()) / zoom <= 700.0;
            if compact.replace(narrow) != narrow {
                toggle.set_active(if narrow { false } else { wide_open.get() });
            }
            let layout = (
                body.width(),
                narrow,
                width.get(),
                toggle.is_active(),
                current_zoom.percent(),
            );
            if layout != last.get() {
                let panel_width = if narrow {
                    body.width()
                } else {
                    super::super::zoom::px(width.get())
                };
                pane.set_size_request(panel_width, -1);
                pane.set_visible(toggle.is_active());
                compact_panel_style(&pane, narrow);
                handle.set_visible(!narrow);
                conversation.set_margin_start(if toggle.is_active() && !narrow {
                    panel_width
                } else {
                    0
                });
                details_accessibility(&handle, width.get());
                last.set(layout);
            }
            gtk::glib::ControlFlow::Continue
        });
    }

    fn connect_details_resize(&self, controls: &Controls) {
        let update: Rc<dyn Fn(i32)> = {
            let width = controls.width.clone();
            let weak = self.downgrade();
            Rc::new(move |requested| {
                let value = resized_details_width(requested);
                width.set(value);
                if let Some(app) = weak.upgrade() {
                    let _ = app
                        .inner
                        .prefs
                        .borrow_mut()
                        .set(SESSION_DETAILS_WIDTH_KEY, value.into());
                }
            })
        };
        let drag = gtk::GestureDrag::new();
        let start = Rc::new(Cell::new(controls.width.get()));
        let current = controls.width.clone();
        let start_width = start.clone();
        drag.connect_drag_begin(move |_, _, _| start_width.set(current.get()));
        let resize = update.clone();
        drag.connect_drag_update(move |_, offset, _| {
            resize(
                start.get().saturating_add(
                    (offset / super::super::zoom::current().factor()).round() as i32,
                ),
            );
        });
        controls.handle.add_controller(drag);
        let click = gtk::GestureClick::new();
        let reset = update.clone();
        click.connect_pressed(move |_, count, _, _| {
            if count == 2 {
                reset(SESSION_DETAILS_DEFAULT);
            }
        });
        controls.handle.add_controller(click);
        let keys = gtk::EventControllerKey::new();
        let current = controls.width.clone();
        keys.connect_key_pressed(move |_, key, _, modifiers| {
            let direction = if key == gtk::gdk::Key::Right {
                1
            } else if key == gtk::gdk::Key::Left {
                -1
            } else {
                return gtk::glib::Propagation::Proceed;
            };
            update(crate::models::keyboard_details_width(
                current.get(),
                direction > 0,
                modifiers.contains(gtk::gdk::ModifierType::SHIFT_MASK),
            ));
            gtk::glib::Propagation::Stop
        });
        controls.handle.add_controller(keys);
    }

    /// Shows `agent`'s controls: its session's own on this computer, else
    /// its uploaded session on the web when it has one.
    pub(super) fn render_chat_controls(&self, controls: &Controls, agent: Option<&ChatAgent>) {
        let row = agent.and_then(ChatAgent::row);
        self.select_session_controls(row);
        let web = agent
            .filter(|_| row.is_none())
            .and_then(|agent| self.chat_web_url(agent));
        controls.view_web.set_visible(web.is_some());
    }

    /// Where the agent shown is on the web: its uploaded session in Cloud.
    pub(super) fn chat_web_url(&self, agent: &ChatAgent) -> Option<String> {
        let (site, workspace) = self.with_state(|state| {
            let workspace = state
                .status
                .as_ref()
                .and_then(|status| status.upload_workspace.clone());
            (state.account().site_url.unwrap_or_default(), workspace)
        });
        chat_web_url(agent, &site, workspace.as_deref())
    }

    fn view_chat_agent_on_web(&self) {
        if let Some(url) = self
            .shown_chat_agent()
            .and_then(|agent| self.chat_web_url(&agent))
        {
            self.inner.desktop.open_uri(&url);
        }
    }

    pub(super) fn shown_chat_agent(&self) -> Option<ChatAgent> {
        let key = self
            .with_chat(|page| page.selected.borrow().clone())
            .flatten()?;
        self.chat_agent(&key)
    }
}

fn details_accessibility(handle: &gtk::Box, width: i32) {
    widgets::separator_range(
        handle,
        SESSION_DETAILS_MIN.into(),
        SESSION_DETAILS_MAX.into(),
        width.into(),
    );
}

/// Compact mode changes the panel insets and its overlaid fold position.
fn compact_panel_style(pane: &gtk::Overlay, compact: bool) {
    if compact {
        pane.add_css_class("session-details-compact");
    } else {
        pane.remove_css_class("session-details-compact");
    }
}
