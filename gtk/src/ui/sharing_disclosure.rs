//! What a person is told before choosing what to share: above the sign-in
//! buttons and above Settings' upload policy rows. The Mac's
//! `SharingDisclosureView` and `SignInSharingDisclosure`.

use crate::models::sharing_disclosure_copy as copy;
use crate::ui::widgets::{text, vbox, LabelStyle};
use gtk::prelude::*;
use gtk4 as gtk;

/// The heading and the points, with `policy` as the upload policy's detail.
pub(crate) fn disclosure(policy: &str) -> gtk::Box {
    let column = vbox(8, &["sharing-disclosure"]);
    column.set_hexpand(true);
    let heading = text(copy::TITLE, &["settings-row-title"]).wrapped();
    heading.set_xalign(0.0);
    column.append(&heading);
    for (title, detail) in copy::points(policy) {
        let point = vbox(2, &[]);
        let title = text(title, &["settings-row-title", "sharing-disclosure-point"]).wrapped();
        title.set_xalign(0.0);
        point.append(&title);
        let detail = text(&detail, &["settings-row-detail"]).wrapped();
        detail.set_xalign(0.0);
        point.append(&detail);
        column.append(&point);
    }
    column
}

/// The disclosure in sign-in: in full, or on a build without Skip (a site
/// build, `skip::available`) [`sign_in_disclosure_where`]'s short line
/// over a closed Details.
pub(crate) fn sign_in_disclosure(policy: &str) -> gtk::Box {
    sign_in_disclosure_where(policy, !agent_relay_desktop_core::skip::available())
}

/// [`sign_in_disclosure`] for a site build or not: a site build's says
/// only that nothing uploads until chosen, with the heading and every
/// point behind a closed Details.
pub fn sign_in_disclosure_where(policy: &str, site_build: bool) -> gtk::Box {
    if !site_build {
        return disclosure(policy);
    }
    let column = vbox(8, &["sharing-disclosure"]);
    column.set_hexpand(true);
    let note = text(copy::SIGN_IN_POLICY_NOTE, &["settings-row-detail"]).wrapped();
    note.set_xalign(0.0);
    column.append(&note);
    let details = gtk::Expander::new(Some(copy::DETAILS));
    details.set_expanded(false);
    let full = disclosure(policy);
    crate::ui::zoom::margins(&full, 8, 0, 0, 0);
    details.set_child(Some(&full));
    column.append(&details);
    column
}
