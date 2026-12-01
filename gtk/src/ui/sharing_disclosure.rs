//! What a person is told before choosing what to share: above the sign-in
//! buttons and above Settings' upload policy rows. The Mac's
//! `SharingDisclosureView`.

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
