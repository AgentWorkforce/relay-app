//! The application: lifecycle, core events, sign-in, links, the tray and
//! dialogs, laid out like the Mac app (`docs/workspace-layout.md`).
//!
//! Everything it shows comes from the core: the `status` snapshot and
//! events, and the results of contract methods. Every action is a contract
//! method. The app itself only draws, opens links and notifications, copies
//! to the clipboard, and manages its own systemd user service and updates.

use super::desktop::{Answer, Confirmation, Desktop};

mod actions;
mod connection;
mod content;
mod invalidated;
mod lifecycle;
mod links;
mod status;
mod welcome;
use super::shell::Shell;
use super::state::{Page, Pane, PendingConnect, State, View, ViewKey};
use super::theme::{Styling, Theme};
use super::tray::Tray;
use super::widgets::{self, hbox, text, vbox, LabelStyle};
use crate::bridge::{Bridge, BridgeEvent, BridgeOptions, CoreError};
use crate::models::{
    development_badge, diagnostics_report, sign_in_detail, sign_in_heading,
    STARTUP_TIMEOUT_MESSAGE, STARTUP_TITLE,
};
use crate::prefs::Preferences;
use crate::service::UserService;
use agent_relay_desktop_core::install::InstallKind;
use agent_relay_desktop_core::contract::account::SignInProvider;
use agent_relay_node::relay::contract::account::SignInLink;
use agent_relay_node::relay::contract::connection::CoreNotification;
use agent_relay_node::relay::contract::{method, Method, NoParams};
use agent_relay_node::relay::state::{SignInState, Status};
use agent_relay_desktop_core::telemetry::{
    TelemetryFailure, TelemetryOperation, TelemetryOutcome, TelemetrySurface,
};
pub(super) use connection::web_link;
use gtk::{gio, glib, prelude::*};
use gtk4 as gtk;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;

/// The application id: the D-Bus name, the desktop entry and the
/// notifications' sender.
pub const APP_ID: &str = "com.agentrelay.desktop";
pub(super) const POLL_INTERVAL: Duration = Duration::from_secs(5);
const FIRST_UPDATE_CHECK: Duration = Duration::from_secs(20);
const UPDATE_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);

/// Something the app does, run by name: a read run again, an action.
pub type Action = fn(&App);

/// What the app is built from.
pub struct Options {
    pub bridge: BridgeOptions,
    /// Where the bridge, the tray and blocking work run.
    pub runtime: tokio::runtime::Handle,
    pub prefs: Preferences,
    pub service: Arc<dyn UserService>,
    pub desktop: Rc<dyn Desktop>,
    pub tray: Box<dyn Tray>,
    pub install_kind: InstallKind,
    /// The window the app draws in; it is never destroyed, only hidden.
    pub window: gtk::Window,
}

pub(super) struct Inner {
    pub(super) state: RefCell<State>,
    pub(super) bridge: Bridge,
    pub(super) runtime: tokio::runtime::Handle,
    pub(super) prefs: RefCell<Preferences>,
    pub(super) service: Arc<dyn UserService>,
    pub(super) desktop: Rc<dyn Desktop>,
    pub(super) tray: Box<dyn Tray>,
    pub(super) styling: Styling,
    pub(super) window: gtk::Window,
    /// The signed-in shell, while the connected view shows.
    pub(super) shell: RefCell<Option<Rc<Shell>>>,
    /// The sign-in progress screen's heading, detail, code and browser
    /// button.
    signing: RefCell<Option<(gtk::Label, gtk::Label, gtk::Label, gtk::Button)>>,
    /// Restoration owned by the current sign-in scroller until layout settles.
    sign_in_scroll: RefCell<Option<welcome::SignInScroll>>,
    /// Reads in flight by name, each with the ticket of the call that owns
    /// the entry, and the read to run again once each ends.
    in_flight: RefCell<HashMap<&'static str, u64>>,
    owner_refusal_polling: Cell<bool>,
    owner_refusal_again: Cell<bool>,
    owner_refusal_submitted: RefCell<HashSet<String>>,
    next_ticket: Cell<u64>,
    rerun: RefCell<HashMap<&'static str, Action>>,
    pub(super) claude_delivery_changes: Cell<usize>,
    pub(super) coordination_display_calls: Cell<usize>,
    /// Settings are being drawn: switches set while drawing change nothing.
    pub(super) updating: Cell<bool>,
    timers_started: Cell<bool>,
    pub(super) sign_in_provider: Cell<SignInProvider>,
    pub(super) search_telemetry: RefCell<HashMap<TelemetrySurface, glib::SourceId>>,
}

/// The app. Cheap to clone; every clone is the same app. Lives on the GTK
/// main thread.
#[derive(Clone)]
pub struct App {
    pub(super) inner: Rc<Inner>,
}

/// An [`App`] a callback holds without keeping it alive.
#[derive(Clone)]
pub struct WeakApp(Weak<Inner>);

impl WeakApp {
    pub fn upgrade(&self) -> Option<App> {
        self.0.upgrade().map(|inner| App { inner })
    }
}

impl App {
    /// Builds the app and starts following the core.
    pub fn new(options: Options) -> App {
        let (bridge, events) = Bridge::start(options.bridge, &options.runtime);
        let styling = Styling::start(options.prefs.appearance(), options.prefs.ui_zoom());
        let app = App {
            inner: Rc::new(Inner {
                state: RefCell::new(State::new(options.install_kind)),
                bridge,
                runtime: options.runtime,
                prefs: RefCell::new(options.prefs),
                service: options.service,
                desktop: options.desktop,
                tray: options.tray,
                styling,
                window: options.window,
                shell: RefCell::new(None),
                signing: RefCell::new(None),
                sign_in_scroll: RefCell::new(None),
                in_flight: RefCell::default(),
                owner_refusal_polling: Cell::new(false),
                owner_refusal_again: Cell::new(false),
                owner_refusal_submitted: RefCell::default(),
                next_ticket: Cell::new(0),
                rerun: RefCell::default(),
                sign_in_provider: Cell::new(SignInProvider::Google),
                claude_delivery_changes: Cell::new(0),
                coordination_display_calls: Cell::new(0),
                updating: Cell::new(false),
                timers_started: Cell::new(false),
                search_telemetry: RefCell::default(),
            }),
        };
        let weak = app.downgrade();
        app.inner.styling.on_change(move |theme| {
            if let Some(app) = weak.upgrade() {
                app.theme_changed(theme);
            }
        });
        app.theme_changed(app.inner.styling.theme());
        app.inner.window.set_title(Some(&crate::build_profile::window_title()));
        app.prepare_window();
        app.inner.window.set_hide_on_close(true);
        app.follow(events);
        app.render();
        app.refresh_service();
        app
    }

    pub fn downgrade(&self) -> WeakApp {
        WeakApp(Rc::downgrade(&self.inner))
    }

    /// A callback that runs `action` on the app while it lives.
    pub(super) fn on(&self, action: impl Fn(&App) + 'static) -> impl Fn() + 'static {
        let weak = self.downgrade();
        move || {
            if let Some(app) = weak.upgrade() {
                action(&app);
            }
        }
    }

    // What tests and the shell read.

    pub fn window(&self) -> &gtk::Window {
        &self.inner.window
    }

    pub fn bridge(&self) -> &Bridge {
        &self.inner.bridge
    }

    /// Reads the window's state.
    pub fn with_state<T>(&self, read: impl FnOnce(&State) -> T) -> T {
        read(&self.inner.state.borrow())
    }

    pub fn view(&self) -> Option<View> {
        self.with_state(|state| state.view)
    }

    pub fn page(&self) -> Page {
        self.with_state(|state| state.page)
    }

    /// The signed-in shell, while it shows.
    pub fn shell(&self) -> Option<Rc<Shell>> {
        self.inner.shell.borrow().clone()
    }

    pub fn styling(&self) -> &Styling {
        &self.inner.styling
    }

    pub fn prefs(&self) -> std::cell::Ref<'_, Preferences> {
        self.inner.prefs.borrow()
    }

    /// The reads in flight, by name.
    pub fn in_flight(&self) -> HashSet<&'static str> {
        let mut reads: HashSet<_> = self.inner.in_flight.borrow().keys().copied().collect();
        if self.inner.coordination_display_calls.get() != 0 {
            reads.insert("coordination_display");
        }
        reads
    }

    // Lifecycle.

    // The command line of this instance or a later launch: `ui::launch`.

    pub fn activate(&self) {
        if !self.with_state(|state| state.background_requested) {
            self.show_window();
        }
        if !self.inner.timers_started.replace(true) {
            self.start_timers();
        }
    }

    fn start_timers(&self) {
        let weak = self.downgrade();
        glib::timeout_add_local(POLL_INTERVAL, move || match weak.upgrade() {
            Some(app) => {
                app.poll();
                glib::ControlFlow::Continue
            }
            None => glib::ControlFlow::Break,
        });
        // Both follow the preference when they fire, so turning it on or
        // off takes effect without a restart.
        glib::timeout_add_local_once(FIRST_UPDATE_CHECK, self.on(|app| app.check_updates(false)));
        let weak = self.downgrade();
        glib::timeout_add_local(UPDATE_INTERVAL, move || match weak.upgrade() {
            Some(app) => {
                app.check_updates(false);
                glib::ControlFlow::Continue
            }
            None => glib::ControlFlow::Break,
        });
    }

    pub fn show_window(&self) {
        self.prepare_window_reveal();
        self.inner.window.present();
    }

    pub(super) fn theme_changed(&self, theme: Theme) {
        let palette = match theme {
            Theme::Light => &super::theme::LIGHT,
            Theme::Dark => &super::theme::DARK,
        };
        widgets::set_palette(palette);
        // Marks are drawn in the theme's colors when built: rebuild what
        // shows them.
        if self.with_state(|state| state.connected()) {
            self.render_page();
            if let Some(shell) = self.shell() {
                shell
                    .sessions_button
                    .set_child(Some(&widgets::header_brand()));
            }
        }
    }

    // Calls.

    /// Calls `M` on the core; `done` runs on the main thread with the
    /// answer.
    pub(super) fn call<M>(
        &self,
        params: M::Params,
        done: impl FnOnce(&App, Result<M::Result, CoreError>) + 'static,
    ) where
        M: Method + 'static,
        M::Params: Send + 'static,
        M::Result: Send + 'static,
    {
        let bridge = self.inner.bridge.clone();
        let answer = self
            .inner
            .runtime
            .spawn(async move { bridge.call::<M>(params).await });
        let weak = self.downgrade();
        glib::spawn_future_local(async move {
            let result = answer
                .await
                .unwrap_or_else(|_| Err(CoreError::unavailable()));
            if let Some(app) = weak.upgrade() {
                done(&app, result);
            }
        });
    }

    /// Calls `M` for the account view shown now. An answer that arrives
    /// after that view is gone is dropped, so nothing it would start (a
    /// refresh, an error) lands in the next account's view.
    pub(super) fn view_call<M>(
        &self,
        params: M::Params,
        done: impl FnOnce(&App, Result<M::Result, CoreError>) + 'static,
    ) where
        M: Method + 'static,
        M::Params: Send + 'static,
        M::Result: Send + 'static,
    {
        let generation = self.with_state(|state| state.generation);
        self.call::<M>(params, move |app, result| {
            if app.with_state(|state| state.generation) == generation {
                done(app, result);
            }
        });
    }

    /// Calls `M` as the read named `name`; asked again while it is in
    /// flight, `again` runs once that answer arrives, since the core may
    /// have changed the listing after the first read began.
    pub(super) fn once<M>(
        &self,
        name: &'static str,
        params: M::Params,
        again: Action,
        done: impl FnOnce(&App, Result<M::Result, CoreError>) + 'static,
    ) where
        M: Method + 'static,
        M::Params: Send + 'static,
        M::Result: Send + 'static,
    {
        if !self.inner.bridge.offers(M::NAME) {
            return;
        }
        if self.inner.in_flight.borrow().contains_key(name) {
            self.inner.rerun.borrow_mut().insert(name, again);
            return;
        }
        // The read ends and any re-read asked for runs whatever the view
        // did meanwhile; only the answer's use belongs to the view that
        // asked. A view change mid-read used to leave the name in flight
        // for good, so no later read of it ever started. The entry belongs
        // to this call by ticket: a read that outlives a newer one of its
        // name never ends the newer one, or takes its re-read.
        let ticket = self.inner.next_ticket.get() + 1;
        self.inner.next_ticket.set(ticket);
        self.inner.in_flight.borrow_mut().insert(name, ticket);
        let generation = self.with_state(|state| state.generation);
        self.call::<M>(params, move |app, result| {
            let owns = app.inner.in_flight.borrow().get(name) == Some(&ticket);
            if owns {
                app.inner.in_flight.borrow_mut().remove(name);
            }
            if app.with_state(|state| state.generation) == generation {
                done(app, result);
            }
            if owns {
                let follow_up = app.inner.rerun.borrow_mut().remove(name);
                if let Some(follow_up) = follow_up {
                    follow_up(app);
                }
            }
        });
    }

    /// Runs blocking `work` off the main thread; `done` gets its answer on
    /// it.
    pub(super) fn blocking<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> T + Send + 'static,
        done: impl FnOnce(&App, T) + 'static,
    ) {
        let weak = self.downgrade();
        glib::spawn_future_local(async move {
            let Ok(value) = gio::spawn_blocking(work).await else {
                return;
            };
            if let Some(app) = weak.upgrade() {
                done(&app, value);
            }
        });
    }

    pub(super) fn confirm(&self, confirmation: Confirmation) -> Answer {
        self.inner.desktop.confirm(&self.inner.window, confirmation)
    }

    // The core.

    fn follow(&self, mut events: mpsc::Receiver<BridgeEvent>) {
        let weak = self.downgrade();
        glib::spawn_future_local(async move {
            while let Some(event) = events.recv().await {
                let Some(app) = weak.upgrade() else {
                    return;
                };
                app.on_event(event);
            }
        });
    }

    fn on_event(&self, event: BridgeEvent) {
        match event {
            BridgeEvent::Connected => {
                self.on_connection(true, None);
                self.poll_owner_refusals();
            }
            BridgeEvent::Disconnected { error } => self.on_connection(false, error),
            BridgeEvent::Status(snapshot) => self.on_status(*snapshot),
            // The core logs each delivery; the window shows no delivery log.
            BridgeEvent::Activity(_) => {}
            BridgeEvent::Invalidated(invalidation) => self.invalidated(invalidation.what),
            BridgeEvent::Notify(notification) => {
                if notification.title == "Agent Relay could not verify a chat owner" {
                    if self.inner.bridge.offers(
                        agent_relay_desktop_core::contract::method::OwnerRefusalsPending::NAME,
                    ) {
                        self.poll_owner_refusals();
                    } else {
                        self.notify(&notification);
                    }
                } else {
                    self.notify(&notification);
                }
            }
            BridgeEvent::SignIn(report) => self.sign_in_link(report.link),
        }
    }

    /// A snapshot newer than any before.
    pub fn on_status(&self, snapshot: Status) {
        let StatusUpdate {
            landed,
            first,
            retire_account_view,
            refresh_coordination,
        } = self.update_state(|state| accept_status(state, snapshot));
        self.reconcile_connected_account_view(retire_account_view, refresh_coordination);
        if refresh_coordination {
            self.poll_owner_refusals();
        }
        if first {
            self.record(
                TelemetryOperation::AppLaunch,
                TelemetryOutcome::Started,
                None,
            );
            self.load_settings();
        }
        self.sync_tools_account();
        self.render();
        self.render_connected_status(landed);
        self.replay_links();
    }

    pub fn notify(&self, notification: &CoreNotification) {
        self.inner.desktop.notify(notification);
    }

    fn owner_refusal_context(&self) -> Option<(u64, u64, Option<String>, Option<String>, Option<String>)> {
        self.with_state(|state| {
            let account = state.account();
            state.core_connected.then_some((
                state.generation,
                state.request_identity_revision,
                account.site_url,
                account.workspace_id,
                account.person.and_then(|person| person.id),
            ))
        })
    }

    fn poll_owner_refusals(&self) {
        use agent_relay_desktop_core::contract::method::{
            OwnerRefusalsAcknowledge, OwnerRefusalsPending,
        };
        if !self.inner.bridge.offers(OwnerRefusalsPending::NAME) {
            return;
        }
        let Some(context) = self.owner_refusal_context() else { return };
        if self.inner.owner_refusal_polling.replace(true) {
            self.inner.owner_refusal_again.set(true);
            return;
        }
        self.call::<OwnerRefusalsPending>(NoParams {}, move |app, result| {
            let app = app.clone();
            glib::spawn_future_local(async move {
                if let Ok(result) = result {
                    for notice in result.notices {
                        if app.owner_refusal_context() != Some(context.clone()) { break; }
                        let id = notice.id;
                        let submitted = if app.inner.owner_refusal_submitted.borrow().contains(&id) {
                            true
                        } else {
                            let submitted = app.inner.desktop.notify_owner_refusal(
                                CoreNotification {
                                    title: notice.title,
                                    body: notice.body,
                                    link: Some(notice.link),
                                },
                                id.clone(),
                            ).await;
                            if submitted {
                                app.inner.owner_refusal_submitted.borrow_mut().insert(id.clone());
                            }
                            submitted
                        };
                        if !submitted || app.owner_refusal_context() != Some(context.clone()) {
                            break;
                        }
                        let bridge = app.inner.bridge.clone();
                        let receipt = id.clone();
                        let acknowledged = app.inner.runtime.spawn(async move {
                            bridge.call::<OwnerRefusalsAcknowledge>(
                                agent_relay_desktop_core::contract::owner_refusals::OwnerRefusalAcknowledgeParams { id: receipt },
                            ).await
                        }).await.is_ok_and(|result| result.is_ok());
                        if acknowledged {
                            app.inner.owner_refusal_submitted.borrow_mut().remove(&id);
                        }
                    }
                }
                app.inner.owner_refusal_polling.set(false);
                if app.inner.owner_refusal_again.replace(false) {
                    app.poll_owner_refusals();
                }
            });
        });
    }

    /// A link from a notification: the app's own links are parsed by the
    /// core; web links open in the browser.
    pub fn open_url(&self, url: &str) {
        if self.open_chat_link(url) {
            return;
        }
        if crate::launch::is_app_link(url) {
            self.open_link(url);
        } else if web_link(url) {
            self.inner.desktop.open_uri(url);
        }
    }

    // Which screen.

    /// Shows the screen the state calls for.
    pub fn render(&self) {
        if self.render_tools_onboarding() {
            return;
        }
        let (view, key) = self.with_state(State::view_for);
        let (previous, previous_key) =
            self.with_state(|state| (state.view, state.view_key.clone()));
        // Any other screen, the disconnect screen included, replaces the
        // account's view: what it showed and the calls it made are dropped.
        // A sign-out that fails comes back to a freshly read view.
        if previous == Some(View::Connected) && view != View::Connected {
            self.forget_account_view();
        }
        if Some(view) != previous || key != previous_key {
            let entering = Some(view) != previous;
            self.update_state(|state| {
                state.view = Some(view);
                state.view_key = key.clone();
            });
            match (view, key) {
                (View::Loading, ViewKey::Loading { error }) => self.show_loading(error.as_deref()),
                (View::Loading, _) => self.show_loading(None),
                (View::SigningOut, _) => {
                    self.show_progress(
                        "Disconnecting this computer…",
                        "Uploads are stopping safely.",
                        false,
                    );
                }
                (View::SigningIn, _) => self.show_signing_in(),
                (View::ChoosingWorkspace, _) => self.show_workspace_picker(),
                (View::SignIn, _) if entering => {
                    self.show_sign_in();
                    self.refresh_preview();
                }
                (View::SignIn, _) => self.draw_sign_in(),
                (View::Connected, _) => {
                    if entering {
                        self.reset_coordination_view();
                        self.show_connected();
                        self.refresh_all();
                    }
                }
            }
        }
        if view == View::SigningIn {
            self.update_signing_in();
        }
        self.update_tray();
    }

    fn show_progress(&self, heading: &str, detail: &str, cancel: bool) {
        let panel = vbox(24, &[]);
        panel.append(&widgets::loading_bars());
        let heading_label = text(heading, &["signin-title"]).wrapped().centered();
        let detail_label = text(detail, &["secondary", "signin-subtitle"])
            .wrapped()
            .centered();
        let code_label = text("", &["settings-row-title"]).centered().copyable();
        panel.append(&heading_label);
        panel.append(&detail_label);
        panel.append(&code_label);
        let open_browser = widgets::button(
            "Open browser",
            &["primary"],
            self.on(App::open_approval_again),
        );
        if cancel {
            let actions = hbox(10, &[]);
            actions.set_homogeneous(true);
            actions.append(&widgets::button(
                "Cancel",
                &[],
                self.on(App::cancel_sign_in),
            ));
            actions.append(&open_browser);
            panel.append(&actions);
        }
        self.replace(&self.welcome(&panel));
        *self.inner.signing.borrow_mut() =
            cancel.then_some((heading_label, detail_label, code_label, open_browser));
    }

    fn show_loading(&self, error: Option<&str>) {
        let panel = vbox(24, &[]);
        match error {
            Some(error) => {
                panel.append(&text("Let’s get you connected.", &["signin-title"]).wrapped());
                panel.append(&text(error, &["secondary", "signin-subtitle"]).wrapped());
                panel.append(&widgets::labeled_button(
                    "Try again",
                    "view-refresh-symbolic",
                    &["primary"],
                    self.on(App::retry_core),
                ));
                let copy = widgets::button(
                    "Copy diagnostics",
                    &["link"],
                    self.on(|app| {
                        widgets::copy_to_clipboard(&diagnostics_report(&app.diagnostics()))
                    }),
                );
                copy.set_halign(gtk::Align::Start);
                panel.append(&copy);
            }
            None => {
                let heading = hbox(12, &[]);
                let reconnecting = self.with_state(|state| state.launch_recorded);
                heading.append(&text(
                    if reconnecting {
                        "Reconnecting"
                    } else {
                        STARTUP_TITLE
                    },
                    &["signin-title"],
                ));
                let bars = widgets::loading_bars_scaled(0.5);
                bars.set_hexpand(true);
                bars.set_halign(gtk::Align::End);
                bars.set_valign(gtk::Align::Center);
                heading.append(&bars);
                panel.append(&heading);
                super::startup_detail::add(&panel, reconnecting);
                let weak_panel = panel.downgrade();
                glib::timeout_add_local_once(
                    self.with_state(|state| state.startup_timeout),
                    self.on(move |app| {
                        // A replaced panel is a different attempt. Its timer must
                        // not overwrite a later retry, error, or ready screen.
                        if weak_panel
                            .upgrade()
                            .is_some_and(|panel| panel.root().is_some())
                            && app.with_state(|state| {
                                state.snapshot.is_none() && state.core_error.is_none()
                            })
                        {
                            app.update_state(|state| {
                                state.core_error = Some(STARTUP_TIMEOUT_MESSAGE.into())
                            });
                            app.render();
                        }
                    }),
                );
            }
        }
        self.replace(&self.welcome(&panel));
    }

    fn retry_core(&self) {
        self.update_state(|state| state.core_error = None);
        self.show_loading(None);
        let service = self.inner.service.clone();
        self.blocking(move || service.start(), |app, _| app.inner.bridge.restart());
    }

    fn refresh_preview(&self) {
        if !self
            .inner
            .bridge
            .offers(agent_relay_desktop_core::contract::method::UploaderSessionsPreview::NAME)
        {
            return;
        }
        // Re-read local history, as macOS does: with no cached catalog yet
        // (a first sign-in) the cache alone lists nothing.
        let params = agent_relay_desktop_core::contract::account::PreviewParams {
            limit: None,
            refresh: true,
        };
        self.call::<agent_relay_desktop_core::contract::method::UploaderSessionsPreview>(params, |app, result| {
            let count = result.map(|preview| preview.sessions.len()).unwrap_or(0);
            app.update_state(|state| state.preview_count = count);
        });
    }

    /// Opens the browser account chooser, sharing only the sessions chosen in
    /// My sessions, as the Mac does.
    pub fn sign_in(&self, acknowledge_uninspected_schedules: bool, workspace: Option<String>) {
        self.start_sign_in(acknowledge_uninspected_schedules, workspace, None);
    }

    /// A `sign_in` event (or `account.sign_in`'s answer): the link waiting
    /// for approval, opened once.
    pub(super) fn sign_in_link(&self, link: SignInLink) {
        let url = link
            .verification_url_complete
            .clone()
            .or(link.verification_url.clone())
            .filter(|url| web_link(url));
        let open = self.update_state(|state| {
            if link.verification_url.is_some() {
                state.sign_in_link = Some(link);
            }
            url.filter(|url| state.opened_links.insert(url.clone()))
        });
        if let Some(url) = open {
            self.open_approval_url(&url);
        }
        self.update_signing_in();
    }

    pub fn open_approval_again(&self) {
        let url = self.with_state(|state| {
            state.sign_in_link.as_ref().and_then(|link| {
                link.verification_url_complete
                    .clone()
                    .or(link.verification_url.clone())
            })
        });
        if let Some(url) = url.filter(|url| web_link(url)) {
            self.open_approval_url(&url);
        }
    }

    fn show_workspace_picker(&self) {
        let account = self.with_state(|state| state.account());
        let panel = vbox(28, &[]);
        panel.append(&text("Choose your workspace", &["signin-title"]).wrapped());
        if let Some(email) = account.person.and_then(|person| person.email) {
            panel.append(&text(&format!("Signed in as {email}"), &["secondary"]).wrapped());
        }
        for workspace in account.workspace_choices.unwrap_or_default() {
            let label = match workspace.organization_name {
                Some(org) => format!("{} — {org}", workspace.name),
                None => workspace.name,
            };
            panel.append(&widgets::button(
                &label,
                &["workspace-choice"],
                self.on(move |app| {
                    app.call::<agent_relay_desktop_core::contract::method::AccountSelectWorkspace>(
                        agent_relay_desktop_core::contract::account::ConnectWorkspaceParams {
                            workspace_id: workspace.id.clone(),
                        },
                        |app, result| {
                            if let Err(error) = result {
                                app.show_error(&error.message);
                            }
                        },
                    );
                }),
            ));
        }
        panel.append(&widgets::button(
            "Cancel",
            &["flat"],
            self.on(App::cancel_sign_in),
        ));
        self.replace(&self.welcome(&panel));
    }

    fn show_signing_in(&self) {
        self.show_progress(
            "Continue in your browser",
            "Your browser will open to Agent Relay.",
            true,
        );
    }

    /// The sign-in progress screen's heading, detail and code.
    pub fn signing_labels(&self) -> Option<(String, String, String)> {
        self.inner
            .signing
            .borrow()
            .as_ref()
            .map(|(heading, detail, code, _)| {
                (
                    heading.text().into(),
                    detail.text().into(),
                    code.text().into(),
                )
            })
    }

    fn update_signing_in(&self) {
        if self.view() != Some(View::SigningIn) {
            return;
        }
        let Some((heading, detail, code, open_browser)) = self.inner.signing.borrow().clone()
        else {
            return;
        };
        let (account, link) = self.with_state(|state| {
            (
                state.account(),
                state.sign_in_link.clone().unwrap_or_default(),
            )
        });
        let waiting = account.state == SignInState::PendingApproval;
        heading.set_text(if waiting {
            "Continue in your browser"
        } else {
            sign_in_heading(&account)
        });
        detail.set_text(&sign_in_detail(&account, &link));
        code.set_text(
            &link
                .user_code
                .as_deref()
                .map(|code| format!("Code: {code}"))
                .unwrap_or_default(),
        );
        open_browser.set_visible(waiting);
        open_browser.set_sensitive(link.verification_url.is_some());
    }

    pub fn cancel_sign_in(&self) {
        self.update_state(|state| {
            // An `account.sign_in` answer still on its way belongs to the
            // cancelled attempt.
            state.sign_in_requests += 1;
            state.starting_sign_in = false;
            state.pending_connect = None;
            state.sign_in_error = None;
            state.sign_in_link = None;
        });
        self.call::<agent_relay_desktop_core::contract::method::AccountSignInCancel>(NoParams {}, |_, _| {});
    }

    // Signed in.

    fn show_connected(&self) {
        let shell = Shell::build(self);
        self.replace(&shell.frame);
        *self.inner.shell.borrow_mut() = Some(shell);
        self.render_chrome();
        self.render_page();
    }

    /// One tick of the poll timer (every 5 s); public so the GTK suite can
    /// drive it without waiting on the timer.
    pub fn poll(&self) {
        let ticks = self.update_state(|state| {
            state.poll_ticks = super::uploader_safety_net::next_tick(state.poll_ticks);
            state.poll_ticks
        });
        if !self.with_state(|state| state.connected()) {
            return;
        }
        let visible = self.inner.window.is_visible();
        let page = self.page();
        self.uploader_safety_net(ticks, visible);
        // Diagnostics shows the request log: read it every 5 s there, and
        // every 30 s otherwise so a failed request or a plan limit still
        // shows on any page.
        if (visible && page == Page::Settings(Pane::Diagnostics)) || ticks % 6 == 0 {
            self.refresh_request_log();
        }
        self.roster_tick(ticks, visible, page);
        self.agents_tick(ticks, visible, page);
        if visible && ticks % 6 == 0 {
            self.refresh_settings_delivery(page);
        }
        self.notification_display_tick(ticks);
        if ticks % 6 == 0 {
            self.poll_owner_refusals();
        }
    }

    // Account.

    pub fn confirm_workspace_sign_out(&self) {
        if self.with_state(|state| state.busy || state.signing_out) {
            return;
        }
        let name = self.with_state(|state| state.workspace_name());
        let answer = self.confirm(Confirmation::new(
            "Sign out to switch workspace?",
            &format!("Uploads stop and stay tied to {name}. Sign back in to that workspace to resume without uploading existing history again."),
            "Sign out",
        ).destructive());
        let weak = self.downgrade();
        glib::spawn_future_local(async move {
            if answer.await {
                if let Some(app) = weak.upgrade() {
                    app.sign_out();
                }
            }
        });
    }

    pub fn confirm_logout(&self) {
        if self.with_state(|state| state.busy || state.signing_out) {
            return;
        }
        let answer = self.confirm(
            Confirmation::new(
                "Log out of Agent Relay?",
                "Uploads stop and you will need to sign in again to reconnect.",
                "Log out",
            )
            .destructive(),
        );
        let weak = self.downgrade();
        glib::spawn_future_local(async move {
            if answer.await {
                if let Some(app) = weak.upgrade() {
                    app.sign_out();
                }
            }
        });
    }

    fn sign_out(&self) {
        self.update_state(|state| {
            state.signing_out = true;
            state.sign_out_answered = false;
        });
        self.render();
        self.call::<agent_relay_desktop_core::contract::method::AccountSignOut>(NoParams {}, |app, result| {
            app.update_state(|state| {
                state.sign_out_answered = true;
                state.sign_in_error = result.as_ref().err().map(|error| {
                    format!(
                        "Could not finish disconnecting. Uploads may still be running. Sign in again to retry cleanup. {}",
                        error.message
                    )
                });
                // Signed out, the disconnect screen stays until the snapshot
                // no longer shows the account, which arrives on the event
                // stream and may trail this answer.
                if result.is_err() || !state.account_present() {
                    state.signing_out = false;
                }
            });
            app.render();
        });
    }

    // Dialogs.

    /// Says what went wrong: above the page in the signed-in window,
    /// else in a dialog over a shown window.
    pub fn show_error(&self, message: &str) {
        let visible = self.inner.window.is_visible();
        if visible && self.with_state(|state| state.connected()) && self.shell().is_some() {
            self.update_state(|state| state.page_error = Some(message.to_string()));
            if let Some(shell) = self.shell() {
                shell.page_error.set_tooltip_text(Some(message));
                shell.page_error.set_visible(true);
            }
        } else if visible {
            self.inner
                .desktop
                .inform(&self.inner.window, "Agent Relay hit a problem", message);
        }
    }
}

struct StatusUpdate {
    landed: bool,
    first: bool,
    retire_account_view: bool,
    refresh_coordination: bool,
}

fn accept_status(state: &mut State, snapshot: Status) -> StatusUpdate {
    let previous_account = state.prepare_account_update(&snapshot.account);
    let before = state
        .snapshot
        .as_ref()
        .map(|snapshot| snapshot.account.state);
    state.snapshot = Some(snapshot);
    state.core_connected = true;
    let landed = state.sign_in_landed(before);
    let first = !std::mem::replace(&mut state.launch_recorded, true);
    let identity = state.request_identity_revision;
    let retire_account_view = state.note_account_identity_change(&previous_account, before);
    let ready = state.account_connected();
    let was_ready = std::mem::replace(&mut state.coordination_ready, ready);
    let refresh_coordination = state.request_identity_revision != identity || (ready && !was_ready);
    state.settle_account_status();
    StatusUpdate {
        landed,
        first,
        retire_account_view,
        refresh_coordination,
    }
}
