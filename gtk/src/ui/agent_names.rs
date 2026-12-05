//! Agent names in the window: the name in a rename field with its alias
//! explained on hover.

use crate::models::AgentName;
use gtk::prelude::*;
use gtk4 as gtk;

/// Shows `name` in a rename field, with what renaming does on hover.
pub fn show_in_field(entry: &gtk::Entry, name: Option<&AgentName>) {
    entry.set_text(name.map_or("", AgentName::shown));
    entry.set_tooltip_text(name.map(AgentName::note).as_deref());
}
