//! Native multiline input. Return edits text; Cmd/Ctrl+Return submits once.
use crate::ui::spawn_join::ChatInput;
use gtk::{gdk, glib, prelude::*};
use gtk4 as gtk;
use std::cell::RefCell;
use std::rc::Rc;

type Submit = Rc<RefCell<Option<Rc<dyn Fn()>>>>;

#[derive(Clone)]
pub struct Input {
    pub root: gtk::Overlay,
    pub view: gtk::TextView,
    inner: Rc<ChatInput>,
    submit: Submit,
}

impl Input {
    pub(super) fn new() -> Self {
        let inner = Rc::new(ChatInput::build());
        inner.grow(36, 144);
        inner.view.add_css_class("home-message-input");
        inner.set_placeholder_class("home-message-placeholder");
        let submit: Submit = Rc::default();
        let keys = gtk::EventControllerKey::new();
        keys.set_name(Some("skip-input-submit"));
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let action = submit.clone();
        keys.connect_key_pressed(move |keys, key, _, modifiers| {
            if !submit_key(key, modifiers) {
                return glib::Propagation::Proceed;
            }
            if let (Some(event), Some(view)) = (
                keys.current_event(),
                keys.widget().and_downcast::<gtk::TextView>(),
            ) {
                if view.im_context_filter_keypress(&event) {
                    return glib::Propagation::Stop;
                }
            }
            let callback = action.borrow().clone();
            if let Some(callback) = callback {
                callback();
            }
            glib::Propagation::Stop
        });
        inner.view.add_controller(keys);
        Self {
            root: inner.root.clone(),
            view: inner.view.clone(),
            inner,
            submit,
        }
    }

    pub fn text(&self) -> glib::GString {
        self.inner.text()
    }
    pub fn set_text(&self, text: &str) {
        self.inner.set_text(text);
        let buffer = self.view.buffer();
        buffer.place_cursor(&buffer.end_iter());
    }
    pub fn set_placeholder_text(&self, text: Option<&str>) {
        self.inner.set_placeholder_text(text);
    }
    pub fn set_sensitive(&self, sensitive: bool) {
        self.root.set_sensitive(sensitive);
    }
    pub fn grab_focus(&self) -> bool {
        self.view.grab_focus()
    }
    pub fn connect_activate(&self, callback: impl Fn() + 'static) {
        *self.submit.borrow_mut() = Some(Rc::new(callback));
    }
    pub fn emit_activate(&self) {
        let callback = self.submit.borrow().clone();
        if let Some(callback) = callback {
            callback();
        }
    }
    pub fn connect_changed(&self, callback: impl Fn(&Input) + 'static) {
        let (inner, submit) = (Rc::downgrade(&self.inner), Rc::downgrade(&self.submit));
        self.view.buffer().connect_changed(move |_| {
            if let (Some(inner), Some(submit)) = (inner.upgrade(), submit.upgrade()) {
                callback(&Input {
                    root: inner.root.clone(),
                    view: inner.view.clone(),
                    inner,
                    submit,
                });
            }
        });
    }
    pub(super) fn focus_within(&self, card: &gtk::Box) {
        self.inner.focus_within(card);
    }
}

fn submit_key(key: gdk::Key, modifiers: gdk::ModifierType) -> bool {
    matches!(
        key,
        gdk::Key::Return | gdk::Key::KP_Enter | gdk::Key::ISO_Enter
    ) && modifiers.intersects(gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::META_MASK)
        && !modifiers.contains(gdk::ModifierType::SHIFT_MASK)
}
