//! Which site and workspace the window shows: the sidebar header's and
//! Needs your input's "Production · Acme". Any site but production stands
//! out. [`SiteBadge`] decides; the Mac's `SiteBadgeHeading` is the
//! reference, word for word.

use super::app::App;
use super::widgets::{self, hbox, text, LabelStyle};
use crate::models::{site_badge, SiteBadge};
use gtk::prelude::*;
use gtk4 as gtk;

impl App {
    /// The site the account is on, from the core's word (else this build's
    /// own), and the workspace shown.
    pub(in crate::ui) fn site_and_workspace(&self) -> (SiteBadge, String) {
        self.with_state(|state| {
            (
                site_badge(state.account().site_url.as_deref()),
                state.workspace_name(),
            )
        })
    }

    /// The badge with the workspace beside it.
    pub(in crate::ui) fn site_badge_heading(&self) -> gtk::Box {
        let (site, workspace) = self.site_and_workspace();
        let row = hbox(6, &[]);
        let tone = if site.is_production() {
            "secondary"
        } else {
            "warn"
        };
        let badge = text(&site.label(), &["caption", "site-badge", tone]);
        badge.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        row.append(&badge);
        row.append(&text(&workspace, &["caption", "secondary"]).ellipsized());
        let heading = site.heading(&workspace);
        row.set_tooltip_text(Some(&heading));
        widgets::name(&row, &heading);
        row
    }
}
