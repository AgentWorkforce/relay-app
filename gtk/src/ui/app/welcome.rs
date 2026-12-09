//! The signed-out welcome: the Mac's split screen, a dark brand panel and a
//! quiet light panel whose column scrolls, and the sign-in screen drawn in
//! it. A redraw of the sign-in screen keeps the column where the person
//! scrolled it, and shows an error said at its foot.

use super::*;

/// The scrolling sign-in column, found again when the screen is redrawn.
const SCROLLER: &str = "signin-scroller";
/// A person resizing the column must not postpone restoration indefinitely.
const RESIZE_FRAME_LIMIT: u8 = 8;

/// A replacement has no useful adjustment value until it has been laid out.
/// Preserve its intended offset if another redraw arrives before then.
pub(super) struct SignInScroll {
    scroller: glib::WeakRef<gtk::ScrolledWindow>,
    user_offset: f64,
}

impl App {
    /// The split welcome around `panel`: the brand panel and the light
    /// sign-in panel, whose column scrolls when it is taller than the window.
    pub(super) fn welcome(&self, panel: &gtk::Box) -> gtk::Box {
        let root = hbox(0, &["welcome"]);
        let splash = vbox(0, &["signin-splash"]);
        crate::ui::zoom::size(&splash, 540, -1);
        splash.set_hexpand(true);
        splash.append(&widgets::login_ribbons());
        root.append(&splash);
        let surface = vbox(0, &["signin-panel"]);
        surface.set_hexpand(true);
        let form = vbox(0, &[]);
        form.set_valign(gtk::Align::Center);
        form.set_halign(gtk::Align::Center);
        form.set_vexpand(true);
        form.append(&widgets::signin_lockup());
        if let Some(site) = self.site_brand() {
            crate::ui::zoom::margins(&site, 12, 0, 0, 0);
            form.append(&site);
        }
        crate::ui::zoom::margins(panel, 32, 0, 0, 0);
        crate::ui::zoom::size(panel, 360, -1);
        form.append(panel);
        widgets::pad(&form, 40, None, None);
        // The column scrolls when it is taller than the window, as the
        // Mac's sign-in column does: the sharing disclosure above the
        // sign-in buttons never pushes them out of reach.
        let scroller = gtk::ScrolledWindow::new();
        scroller.add_css_class(SCROLLER);
        scroller.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        scroller.set_propagate_natural_height(false);
        scroller.set_vexpand(true);
        scroller.set_child(Some(&form));
        surface.append(&scroller);
        // A core for another site than production says so, and which: the
        // core's site once it reported one, else this build's own
        // (AppModel.developmentBadge on macOS decides the same way).
        let site = self.with_state(|state| state.account().site_url);
        if let Some(site) = development_badge(site.as_deref()) {
            let dev = text("Development", &["secondary"]).centered();
            dev.set_tooltip_text(Some(site));
            crate::ui::zoom::margins(&dev, 0, 0, 20, 0);
            surface.append(&dev);
        }
        root.append(&surface);
        root
    }

    /// The sign-in screen drawn from what is known, asking nothing.
    pub(in crate::ui) fn draw_sign_in(&self) {
        let (account, error, starting) = self.with_state(|state| {
            let account = state.account();
            let error = state.sign_in_error.clone().or(account.error.clone());
            (account, error, state.starting_sign_in)
        });
        let panel = vbox(28, &[]);
        panel.append(&self.sign_in_choices(starting));
        let works = vbox(0, &["signin-works-with"]);
        crate::ui::zoom::margins(&works, 12, 0, 0, 0);
        let divider = gtk::Separator::new(gtk::Orientation::Horizontal);
        divider.add_css_class("signin-divider");
        works.append(&divider);
        let caption = text(
            "Works with all your agents",
            &["secondary", "signin-works-caption"],
        );
        crate::ui::zoom::margins(&caption, 24, 0, 14, 0);
        works.append(&caption);
        let agents = widgets::login_agent_strip();
        agents.set_opacity(0.72);
        works.append(&agents);
        panel.append(&works);
        self.append_account_action(&panel, account.action, starting);
        let shows_error = error.is_some();
        if let Some(error) = error {
            panel.append(&text(&error, &["error"]).wrapped());
        }
        // Starting a sign-in or a site's login configuration arriving draws
        // the screen again: the column stays where the person scrolled it,
        // and scrolls to its foot to show an error said there.
        let user_offset = self
            .pending_sign_in_offset()
            .or_else(|| self.sign_in_offset())
            .unwrap_or(0.0);
        let welcome = self.welcome(&panel);
        let target = if shows_error {
            f64::INFINITY
        } else {
            user_offset
        };
        if let Some(scroller) = sign_in_scroller(&welcome) {
            self.scroll_sign_in_once_laid_out(&scroller, target, user_offset);
        }
        self.replace(&welcome);
    }

    fn pending_sign_in_offset(&self) -> Option<f64> {
        let shown = self.window().child()?;
        let scroller = sign_in_scroller(&shown)?;
        let pending = self.inner.sign_in_scroll.borrow();
        let pending = pending.as_ref()?;
        (pending.scroller.upgrade().as_ref() == Some(&scroller)).then_some(pending.user_offset)
    }

    fn owns_sign_in_scroll(&self, scroller: &gtk::ScrolledWindow) -> bool {
        self.inner
            .sign_in_scroll
            .borrow()
            .as_ref()
            .and_then(|pending| pending.scroller.upgrade())
            .as_ref()
            == Some(scroller)
    }

    /// Frame callbacks run before layout. Prefer consecutive settled bounds,
    /// but restore after eight positive-allocation frames even while resizing.
    /// Another redraw inherits the person's offset, not an error's bottom target.
    /// A genuinely shorter column still clamps to its end.
    fn scroll_sign_in_once_laid_out(
        &self,
        scroller: &gtk::ScrolledWindow,
        target: f64,
        user_offset: f64,
    ) {
        if target <= 0.0 {
            self.inner.sign_in_scroll.borrow_mut().take();
            return;
        }
        self.inner.sign_in_scroll.replace(Some(SignInScroll {
            scroller: scroller.downgrade(),
            user_offset,
        }));
        let weak = self.downgrade();
        let previous = Cell::new(None);
        let allocated_frames = Cell::new(0_u8);
        scroller.add_tick_callback(move |scroller, _| {
            let Some(app) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            if !app.owns_sign_in_scroll(scroller) {
                return glib::ControlFlow::Break;
            }
            let adjustment = scroller.vadjustment();
            let bounds = (
                scroller.width(),
                scroller.height(),
                adjustment.upper(),
                adjustment.page_size(),
            );
            if bounds.0 <= 0 || bounds.1 <= 0 || bounds.3 <= 0.0 {
                previous.set(None);
                return glib::ControlFlow::Continue;
            }
            let frames = allocated_frames.get().saturating_add(1);
            allocated_frames.set(frames);
            if previous.replace(Some(bounds)) != Some(bounds) && frames < RESIZE_FRAME_LIMIT {
                return glib::ControlFlow::Continue;
            }
            let end = (bounds.2 - bounds.3).max(0.0);
            adjustment.set_value(target.min(end));
            // An obsolete scroller never clears its replacement's pending work.
            if app.owns_sign_in_scroll(scroller) {
                app.inner.sign_in_scroll.borrow_mut().take();
            }
            glib::ControlFlow::Break
        });
    }

    /// How far the sign-in column shown now is scrolled, if one is shown.
    pub fn sign_in_offset(&self) -> Option<f64> {
        let shown = self.window().child()?;
        if !shown.has_css_class("welcome") {
            return None;
        }
        sign_in_scroller(&shown).map(|scroller| scroller.vadjustment().value())
    }
}

/// The welcome's scrolling column: its light panel's scroller.
fn sign_in_scroller(welcome: &impl IsA<gtk::Widget>) -> Option<gtk::ScrolledWindow> {
    let surface = welcome.as_ref().last_child()?;
    let mut child = surface.first_child();
    while let Some(widget) = child {
        if widget.has_css_class(SCROLLER) {
            return widget.downcast().ok();
        }
        child = widget.next_sibling();
    }
    None
}
