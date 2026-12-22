//! Typed GTK 4.0 accessibility updates, also supported by GTK 4.6.
use gtk4::{self as gtk, glib, prelude::*};

extern "C" {
    /// GTK 4.0 API; gtk4-rs binds it only for GTK 4.10 and later.
    fn gtk_accessible_update_property_value(
        accessible: *mut gtk::ffi::GtkWidget,
        n_properties: std::ffi::c_int,
        properties: *mut gtk::ffi::GtkAccessibleProperty,
        values: *const glib::gobject_ffi::GValue,
    );
    /// GTK 4.0 API; gtk4-rs binds it only for GTK 4.10 and later.
    fn gtk_accessible_update_state_value(
        accessible: *mut gtk::ffi::GtkWidget,
        n_states: std::ffi::c_int,
        states: *mut gtk::ffi::GtkAccessibleState,
        values: *const glib::gobject_ffi::GValue,
    );
}

/// Whether the menu or list `widget` controls is open, for assistive
/// technology.
pub fn expanded(widget: &impl IsA<gtk::Widget>, value: bool) {
    // Expanded may also be undefined, so GTK reads it as an int.
    accessible_state(
        widget,
        gtk::ffi::GTK_ACCESSIBLE_STATE_EXPANDED,
        (value as i32).to_value(),
    );
}

/// Hides `widget` and its children from assistive technology, when a parent
/// names what they show.
pub fn hidden(widget: &impl IsA<gtk::Widget>, value: bool) {
    accessible_state(
        widget,
        gtk::ffi::GTK_ACCESSIBLE_STATE_HIDDEN,
        value.to_value(),
    );
}

fn accessible_state(
    widget: &impl IsA<gtk::Widget>,
    state: gtk::ffi::GtkAccessibleState,
    value: glib::Value,
) {
    use glib::translate::ToGlibPtr;
    let mut states = [state];
    // SAFETY: every widget is a GtkAccessible. Hidden takes a boolean and
    // expanded an int (it may be undefined); the owned value and one-element state
    // array live through this GTK call.
    unsafe {
        gtk_accessible_update_state_value(
            widget.as_ref().to_glib_none().0,
            1,
            states.as_mut_ptr(),
            value.to_glib_none().0,
        );
    }
}

/// Names `widget` for assistive technology.
pub fn name(widget: &impl IsA<gtk::Widget>, value: &str) {
    accessible_property(
        widget,
        gtk::ffi::GTK_ACCESSIBLE_PROPERTY_LABEL,
        value.to_value(),
    );
}

/// A separator's accessible range, through GTK's supported 4.0 API.
pub fn separator_range(widget: &impl IsA<gtk::Widget>, minimum: f64, maximum: f64, current: f64) {
    for (property, value) in [
        (
            gtk::ffi::GTK_ACCESSIBLE_PROPERTY_ORIENTATION,
            gtk::ffi::GTK_ORIENTATION_VERTICAL.to_value(),
        ),
        (
            gtk::ffi::GTK_ACCESSIBLE_PROPERTY_VALUE_MIN,
            minimum.to_value(),
        ),
        (
            gtk::ffi::GTK_ACCESSIBLE_PROPERTY_VALUE_MAX,
            maximum.to_value(),
        ),
        (
            gtk::ffi::GTK_ACCESSIBLE_PROPERTY_VALUE_NOW,
            current.to_value(),
        ),
    ] {
        accessible_property(widget, property, value);
    }
}

fn accessible_property(
    widget: &impl IsA<gtk::Widget>,
    property: gtk::ffi::GtkAccessibleProperty,
    value: glib::Value,
) {
    use glib::translate::ToGlibPtr;
    let mut properties = [property];
    // SAFETY: every widget is a GtkAccessible. Private callers supply one
    // documented property with its string/int/double GValue. GTK expects
    // orientation as an int: gtk4-rs's Property::Orientation likewise uses
    // `orientation.into_glib().to_value()`, not an enum-typed GValue.
    // The owned
    // value and one-element property array live through this GTK call.
    unsafe {
        gtk_accessible_update_property_value(
            widget.as_ref().to_glib_none().0,
            1,
            properties.as_mut_ptr(),
            value.to_glib_none().0,
        );
    }
}
