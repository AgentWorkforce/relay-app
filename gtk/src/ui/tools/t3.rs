//! Native provider setup for the local T3 Code server.
use super::*;
use crate::ui::widgets::{self, button, hbox, text, LabelStyle};
use agent_relay_desktop_core::contract::{
    method,
    t3::{T3ConnectParams, T3DisconnectParams, T3FullAccessParams, T3PairingStatus},
    tool_integrations::ToolIntegration,
};
use agent_relay_node::relay::contract::Method;
use gtk4::{self as gtk, glib, prelude::*};
use std::{
    net::{Ipv4Addr, Ipv6Addr},
    time::{Duration, Instant},
};
use url::{Host, Url};

const SERVER_URL: &str = "http://127.0.0.1:3773";
type Attempt = (u64, u64);

fn current_attempt(state: &crate::ui::state::State) -> Attempt {
    (state.request_identity_revision, state.tools.t3.attempt)
}

#[derive(Clone, Default)]
pub(in crate::ui) struct T3Ui {
    status: Option<T3PairingStatus>,
    server: Option<String>,
    loading: bool,
    busy: bool,
    authorizing: bool,
    attempt: u64,
    error: Option<String>,
    checked: Option<Instant>,
}

const STATUS_UNAVAILABLE: &str = "Couldn’t check the T3 Code connection.";

impl T3Ui {
    fn state(&self) -> &str {
        self.status
            .as_ref()
            .map_or("off", |status| status.state.as_str())
    }

    fn label(&self) -> &'static str {
        match self.state() {
            "connected" => "Connected",
            "reconnect" => "Reconnect",
            _ => "Off",
        }
    }

    pub(in crate::ui) fn provider(&self) -> ToolIntegration {
        ToolIntegration {
            id: "t3".into(),
            name: "T3 Code".into(),
            detected: false,
            onboarding_available: None,
            supported: true,
            selected: false,
            state: self.state().into(),
            status_label: self.label().into(),
            detail: String::new(),
            can_install: false,
            can_repair: false,
            can_uninstall: false,
        }
    }
}

fn authorization_url(value: &str) -> Option<Url> {
    let url = Url::parse(value).ok()?;
    (url.scheme() == "http"
        && matches!(
            url.host(),
            Some(Host::Ipv4(Ipv4Addr::LOCALHOST) | Host::Ipv6(Ipv6Addr::LOCALHOST))
        )
        && url.path() == "/oauth/mcp/authorize"
        && url.username().is_empty()
        && url.password().is_none()
        && url.fragment().is_none())
    .then_some(url)
}

impl App {
    pub(in crate::ui) fn t3_offered(&self) -> bool {
        self.bridge().offers(method::T3Status::NAME)
    }

    pub(super) fn t3_settings(&self, column: &gtk::Box) {
        self.load_t3();
        let ui = self.with_state(|state| state.tools.t3.clone());
        let connected = ui.state() == "connected";
        let heading = hbox(10, &[]);
        heading.append(&widgets::agent_badge("t3", 28));
        heading.append(&text("T3 Code", &["settings-profile-name"]));
        heading.append(&text(ui.label(), &["secondary"]));
        column.append(&heading);
        column.append(&text(
            "Pair the T3 Code server on this computer. Your session sharing settings control which threads join Relay.",
            &["settings-row-detail"],
        ).wrapped());

        let server = gtk::Entry::new();
        server.set_widget_name("t3-server-url");
        widgets::name(&server, "Local T3 server URL");
        let saved_url = ui
            .status
            .as_ref()
            .and_then(|status| status.server_url.as_deref());
        server.set_text(ui.server.as_deref().or(saved_url).unwrap_or(SERVER_URL));
        server.set_sensitive(!ui.busy);
        if !connected {
            let weak = self.downgrade();
            server.connect_changed(move |entry| {
                if let Some(app) = weak.upgrade() {
                    app.update_state(|state| state.tools.t3.server = Some(entry.text().into()));
                }
            });
            column.append(&server);
        }
        let actions = hbox(10, &[]);
        if ui.authorizing {
            column.append(&text(
                "Approve access in your browser. If T3 Code asks for a pairing code, enter it there.",
                &["settings-row-detail"],
            ).wrapped());
            actions.append(&button("Cancel", &[], self.on(App::cancel_t3)));
        } else {
            if connected {
                if let Some(url) = saved_url {
                    column.append(&text(url, &["settings-row-detail"]));
                }
            }
            let connect = button(
                if ui.state() == "off" {
                    "Connect"
                } else {
                    "Reconnect"
                },
                if connected { &[] } else { &["primary"] },
                self.on(move |app| app.connect_t3(server.text().trim().into())),
            );
            connect.set_sensitive(!ui.busy);
            connect.set_widget_name("t3-connect");
            actions.append(&connect);
            if let Some(sign_in) = ui.status.as_ref().and_then(|status| status.sign_in.clone()) {
                let disconnect = button(
                    "Disconnect",
                    &[],
                    self.on(move |app| {
                        app.change_t3::<method::T3Disconnect>(
                            T3DisconnectParams {
                                sign_in: sign_in.clone(),
                            },
                            true,
                        )
                    }),
                );
                disconnect.set_widget_name("t3-disconnect");
                disconnect.set_sensitive(!ui.busy);
                actions.append(&disconnect);
            }
        }
        if ui.busy {
            let spinner = gtk::Spinner::new();
            spinner.start();
            actions.append(&spinner);
        }
        column.append(&actions);
        if connected {
            self.t3_full_access_row(column, &ui);
        }
        if let Some(error) = ui
            .error
            .as_deref()
            .or_else(|| ui.status.as_ref()?.warning.as_deref())
        {
            column.append(&text(error, &["warn"]).wrapped());
        }
    }

    fn t3_full_access_row(&self, column: &gtk::Box, ui: &T3Ui) {
        let Some(status) = ui.status.as_ref() else {
            return;
        };
        let Some(sign_in) = status.sign_in.clone() else {
            return;
        };
        let (section, group) = widgets::settings_section("Spawned agents", None);
        let weak = self.downgrade();
        group.append(&crate::ui::settings_page::toggle_row(
            "Full access",
            "Allow threads launched by Relay to run in T3 Code’s Full access mode.",
            "changes-allow-symbolic",
            status.full_access,
            !ui.busy,
            move |enabled| {
                if let Some(app) = weak.upgrade() {
                    app.change_t3::<method::T3FullAccess>(
                        T3FullAccessParams {
                            enabled,
                            sign_in: sign_in.clone(),
                        },
                        false,
                    );
                }
            },
        ));
        column.append(&section);
    }

    fn redraw_t3(&self) {
        if self.page() == Page::Settings(Pane::Tools) {
            self.render_sidebar();
            if self.with_state(|state| state.tools.provider_id.as_deref() == Some("t3")) {
                self.render_settings();
            }
        }
    }

    pub(super) fn load_t3(&self) {
        if !self.t3_offered() {
            return;
        }
        let attempt = self.update_state(|state| {
            let ui = &mut state.tools.t3;
            if ui.loading
                || ui.busy
                || ui
                    .checked
                    .is_some_and(|at| at.elapsed() < Duration::from_secs(15))
            {
                return None;
            }
            ui.loading = true;
            ui.checked = Some(Instant::now());
            Some(current_attempt(state))
        });
        if let Some(attempt) = attempt {
            self.view_call::<method::T3Status>(NoParams {}, move |app, result| {
                if app.with_state(current_attempt) != attempt {
                    return;
                }
                let changed = app.update_state(|state| {
                    let ui = &mut state.tools.t3;
                    ui.loading = false;
                    match result {
                        Ok(mut status) => {
                            // The server's revocation warning belongs to the
                            // last action, not the passive status response.
                            status.warning = ui.status.as_ref().and_then(|old| old.warning.clone());
                            let error_recovered = ui.error.as_deref() == Some(STATUS_UNAVAILABLE);
                            if error_recovered {
                                ui.error = None;
                            }
                            let changed = ui.status.as_ref() != Some(&status) || error_recovered;
                            ui.status = Some(status);
                            changed
                        }
                        Err(_) if ui.error.is_none() => {
                            ui.error = Some(STATUS_UNAVAILABLE.into());
                            true
                        }
                        Err(_) => false,
                    }
                });
                if changed {
                    app.redraw_t3();
                }
            });
        }
    }

    fn begin_t3(&self) -> Option<Attempt> {
        self.update_state(|state| {
            let ui = &mut state.tools.t3;
            if ui.busy {
                return None;
            }
            ui.busy = true;
            ui.loading = false;
            ui.error = None;
            ui.attempt += 1;
            Some(current_attempt(state))
        })
    }

    fn connect_t3(&self, server_url: String) {
        let Some(attempt) = self.begin_t3() else {
            return;
        };
        self.update_state(|state| state.tools.t3.server = Some(server_url.clone()));
        self.redraw_t3();
        self.view_call::<method::T3Connect>(T3ConnectParams { server_url }, move |app, result| {
            if app.with_state(current_attempt) != attempt {
                return;
            }
            let result = match result {
                Ok(result) => result,
                Err(error) => {
                    app.end_t3(attempt, Err(error.message), false);
                    return;
                }
            };
            app.update_state(|state| state.tools.t3.authorizing = true);
            if !authorization_url(&result.authorization_url)
                .is_some_and(|url| app.inner.desktop.open_uri(url.as_str()))
            {
                app.cancel_t3_with_error(Some(
                    "Couldn’t open T3 Code authorization in the browser.".into(),
                ));
                return;
            }
            app.redraw_t3();
            app.poll_t3(attempt);
        });
    }

    fn poll_t3(&self, attempt: Attempt) {
        let weak = self.downgrade();
        let generation = self.with_state(|state| state.generation);
        glib::timeout_add_local_once(Duration::from_secs(1), move || {
            let Some(app) = weak.upgrade() else { return };
            if app.with_state(|state| {
                state.generation != generation || current_attempt(state) != attempt
            }) {
                return;
            }
            app.view_call::<method::T3Complete>(NoParams {}, move |app, result| {
                if app.with_state(current_attempt) != attempt {
                    return;
                }
                match result {
                    Ok(status) if status.pending => app.poll_t3(attempt),
                    result => {
                        app.end_t3(attempt, result.map_err(|err| err.message), true);
                    }
                }
            });
        });
    }

    fn cancel_t3(&self) {
        self.cancel_t3_with_error(None);
    }

    fn cancel_t3_with_error(&self, message: Option<String>) {
        let attempt = self.update_state(|state| {
            let ui = &mut state.tools.t3;
            ui.attempt += 1;
            ui.authorizing = false;
            current_attempt(state)
        });
        self.redraw_t3();
        self.view_call::<method::T3Cancel>(NoParams {}, move |app, result| {
            if app.end_t3(attempt, result.map_err(|err| err.message), true) && message.is_some() {
                app.update_state(|state| state.tools.t3.error = message);
                app.redraw_t3();
            }
        });
    }

    fn change_t3<M>(&self, params: M::Params, refresh: bool)
    where
        M: Method<Result = T3PairingStatus> + 'static,
        M::Params: Send + 'static,
    {
        let Some(attempt) = self.begin_t3() else {
            return;
        };
        self.redraw_t3();
        self.view_call::<M>(params, move |app, result| {
            app.end_t3(attempt, result.map_err(|err| err.message), refresh);
        });
    }

    fn end_t3(
        &self,
        attempt: Attempt,
        result: Result<T3PairingStatus, String>,
        refresh: bool,
    ) -> bool {
        let applied = self.update_state(|state| {
            if current_attempt(state) != attempt {
                return false;
            }
            let ui = &mut state.tools.t3;
            ui.busy = false;
            ui.authorizing = false;
            ui.checked = Some(Instant::now());
            match result {
                Ok(status) => {
                    ui.server.clone_from(&status.server_url);
                    ui.status = Some(status);
                }
                Err(error) => ui.error = Some(error),
            }
            true
        });
        if applied {
            self.redraw_t3();
            if refresh {
                self.refresh_local();
                self.refresh_agents();
                self.refresh_roster();
            }
        }
        applied
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairing_starts_off_and_uses_only_loopback_authorization() {
        assert_eq!(T3Ui::default().provider().status_label, "Off");
        assert!(authorization_url("http://127.0.0.1:3773/oauth/mcp/authorize?state=abc").is_some());
        assert!(authorization_url("http://[::1]:3773/oauth/mcp/authorize?state=abc").is_some());
        assert!(authorization_url("http://127.0.0.1:3773/other").is_none());
        assert!(authorization_url("http://127.0.0.1:3773/oauth/mcp/authorize#fragment").is_none());
        assert!(authorization_url("http://127.0.0.1@example.com/oauth/mcp/authorize").is_none());
    }
}
