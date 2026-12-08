//! Home's conversation with Skip: the person's direct messages with
//! `skip`, read while Home shows, marked read once seen, and sent to as the
//! person. Everything is pinned to the signed-in person, workspace and
//! site, in the app (`SkipDirectData::owner`: an answer for someone signed
//! in before lands nowhere) and in the core (`expect`: a read, send or mark
//! made just before an account switch is refused with `conflict` rather
//! than done as the next account). The Mac's `SkipPanelModel.sendDirect` and
//! `RelayModel.showHomeConversation` do the same.
//!
//! The direct messages are a beta feature (`docs/beta-features.md`): in a
//! stable build the shared lifecycle here hands Home to `ask.rs` and reads
//! nothing.

use super::{DIRECT_TICKS, STATE_TICKS, TICK};
use crate::beta_features;
use crate::bridge::{CoreError, Failure};
use crate::models::{
    skip_direct_marks_read, skip_direct_never_sent, skip_direct_restored, SkipSendOutcome,
    SKIP_DIRECT_ENDPOINT,
};
use crate::ui::app::App;
use crate::ui::state::Page;
use agent_relay_desktop_core::contract::method as desktop;
use agent_relay_desktop_core::contract::skip_panel::SkipVoiceState;
use agent_relay_node::relay::contract::directory::{HistoryParams, MessagingOwner, SendParams};
use agent_relay_node::relay::contract::method;
use agent_relay_node::relay::contract::NoParams;
use gtk::{glib, prelude::*};
use gtk4 as gtk;

impl App {
    /// Starts the panel's poll, which stops with the panel's `root`.
    pub(super) fn start_skip_poll(&self, root: &gtk::Box) {
        let (app, root) = (self.downgrade(), root.downgrade());
        let ticks = std::cell::Cell::new(0u32);
        glib::timeout_add_local(TICK, move || {
            let (Some(app), Some(_)) = (app.upgrade(), root.upgrade()) else {
                return glib::ControlFlow::Break;
            };
            ticks.set(ticks.get().wrapping_add(1));
            app.skip_panel_tick(ticks.get());
            glib::ControlFlow::Continue
        });
    }

    /// Reads the conversation, and so marks it read, when the window comes
    /// to the front on Home.
    pub(in crate::ui) fn read_skip_when_active(&self) {
        let read = self.on(App::read_skip_direct);
        self.window().connect_is_active_notify(move |window| {
            if window.is_active() {
                read();
            }
        });
    }

    // Whose conversation it is.

    /// Whose conversation this is: another person, workspace or site
    /// starts it over.
    fn skip_identity(&self) -> String {
        self.with_state(|state| {
            let account = state.account();
            format!(
                "{}|{}|{}",
                account.site_url.unwrap_or_default(),
                account
                    .person
                    .and_then(|person| person.id.or(person.email))
                    .unwrap_or_default(),
                account.workspace_id.unwrap_or_default()
            )
        })
    }

    /// Forgets the last person's conversation once someone else is signed
    /// in, and reads theirs (a stable build summarizes Home for them); the
    /// identity now.
    pub(super) fn follow_skip_identity(&self) -> String {
        let identity = self.skip_identity();
        let (page, changed) = self.update_state(|state| {
            (state.skip.follow(&identity), state.skip_direct.follow(&identity))
        });
        // The last person's unsent words never stay for the next one.
        if changed {
            if let Some(shell) = self.shell() {
                shell.skip.entry.set_text("");
            }
        }
        if !beta_features::enabled() {
            if page {
                self.schedule_skip_summary();
            }
            return identity;
        }
        if changed {
            glib::idle_add_local_once(self.on(App::read_skip_direct));
        }
        identity
    }

    /// The account the core must read and send as, from the account shown:
    /// `None` until the site, the person's Cloud id and the workspace are
    /// all known, and then nothing is read or sent.
    fn skip_owner(&self) -> Option<MessagingOwner> {
        self.with_state(|state| {
            let account = state.account();
            Some(MessagingOwner {
                site_url: account.site_url?,
                workspace_id: account.workspace_id?,
                user_id: account.person?.id?,
            })
        })
    }

    pub fn skip_enabled(&self) -> bool {
        self.with_state(|state| state.skip.enabled())
    }

    /// Reads whether the panel is on; a core built without it never
    /// answers, and nothing shows.
    pub(in crate::ui) fn load_skip_panel(&self) {
        self.once::<desktop::SkipPanelState>(
            "skip_panel",
            NoParams {},
            App::load_skip_panel,
            |app, result| {
                let Ok(loaded) = result else {
                    return;
                };
                app.follow_skip_identity();
                let turned_on = app.update_state(|state| {
                    let turned_on = loaded.enabled && !state.skip.enabled();
                    state.skip.state = Some(loaded);
                    turned_on
                });
                app.settings_changed();
                app.skip_switched(turned_on);
            },
        );
        if !beta_features::enabled() {
            return;
        }
        // Whether this app can call Skip: the call button says why not.
        let voice = |app: &App, result: Result<SkipVoiceState, _>| {
            if let Ok(voice) = result {
                app.update_state(|state| state.skip.voice = Some(voice));
                app.render_skip_panel();
            }
        };
        self.once::<desktop::SkipPanelVoiceState>(
            "skip_voice",
            NoParams {},
            App::load_skip_panel,
            voice,
        );
    }

    /// Skip's switch was read or changed: the panel is drawn, and once
    /// turned on the conversation read (a stable build's Home summarized).
    pub(super) fn skip_switched(&self, turned_on: bool) {
        if !beta_features::enabled() {
            self.skip_page_changed();
            if turned_on {
                self.schedule_skip_summary();
            }
            return;
        }
        self.render_skip_panel();
        if turned_on {
            self.read_skip_direct();
        }
    }

    /// The panel's poll (`TICK`): whether it is on every 30 s, and the
    /// conversation every 10 s while Home shows. A stable build looks at
    /// Home on every tick, so what changes there reaches Skip.
    fn skip_panel_tick(&self, ticks: u32) {
        if !self.with_state(|state| state.connected()) {
            return;
        }
        if ticks % STATE_TICKS == 0 {
            self.load_skip_panel();
        }
        if !beta_features::enabled() {
            self.skip_page_changed();
        } else if ticks % DIRECT_TICKS == 0 && self.window().is_visible() {
            self.read_skip_direct();
        }
    }

    /// The page shown changed: on Home the conversation is read (and so
    /// marked read), and the panel drawn for whoever is signed in now. A
    /// stable build notes the page instead.
    pub(in crate::ui) fn skip_home_shown(&self) {
        if !beta_features::enabled() {
            self.skip_page_changed();
            return;
        }
        self.follow_skip_identity();
        self.render_skip_panel();
        self.read_skip_direct();
    }

    // Reading.

    /// Reads the conversation while Home shows it and Skip is on, in a beta
    /// build. A read asked for while one runs runs once more when it ends,
    /// since a reply may have come in meanwhile.
    pub(in crate::ui) fn read_skip_direct(&self) {
        if !beta_features::enabled() || self.page() != Page::Home || !self.skip_enabled() {
            return;
        }
        let owner = self.follow_skip_identity();
        let Some(expect) = self.skip_owner() else {
            return;
        };
        let start = self.update_state(|state| {
            let direct = &mut state.skip_direct;
            if direct.loading {
                direct.pending = true;
                return false;
            }
            direct.loading = true;
            direct.pending = false;
            true
        });
        if !start {
            return;
        }
        // Not `view_call`: the answer must always end `loading`, and the
        // owner check drops one for someone signed in before.
        self.call::<method::MessagesHistory>(
            HistoryParams {
                endpoint: SKIP_DIRECT_ENDPOINT.into(),
                before: None,
                expect: Some(expect),
            },
            move |app, result| {
                let again = app.update_state(|state| {
                    let direct = &mut state.skip_direct;
                    if direct.owner != owner {
                        return false;
                    }
                    direct.loading = false;
                    direct.read(
                        &owner,
                        result
                            .map(|history| history.messages)
                            .map_err(|error| error.message),
                    );
                    std::mem::take(&mut direct.pending)
                });
                app.mark_skip_direct_read();
                app.render_skip_panel();
                if again {
                    app.read_skip_direct();
                }
            },
        );
    }

    /// Marks Skip's newest reply read on every device when the person can
    /// see it: Home shown, in the window in front. Reading the history does
    /// not mark it read, so the phone keeps showing what was not seen here.
    fn mark_skip_direct_read(&self) {
        if !skip_direct_marks_read(
            self.window().is_active(),
            self.page() == Page::Home,
            self.bridge().offers(method::MessagesMarkRead::NAME),
        ) {
            return;
        }
        let Some(expect) = self.skip_owner() else {
            return;
        };
        let Some((owner, params)) = self.update_state(|state| {
            let direct = &mut state.skip_direct;
            let params = direct.mark_read(expect)?;
            Some((direct.owner.clone(), params))
        }) else {
            return;
        };
        let newest = params.message_id.clone();
        self.call::<method::MessagesMarkRead>(params, move |app, result| {
            // Not marked: the next read tries again.
            if result.is_err() {
                app.update_state(|state| {
                    let direct = &mut state.skip_direct;
                    if direct.owner == owner && direct.marked_read.as_ref() == Some(&newest) {
                        direct.marked_read = None;
                    }
                });
            }
        });
    }

    // Sending.

    /// Sends what is typed to Skip as the signed-in person. A refused send
    /// puts the text back; one lost on the way stays, marked as not
    /// confirmed, and is never sent again on its own. Typed or dictated,
    /// it is an ordinary message, never a voice request.
    pub fn send_skip_message(&self) {
        let Some(shell) = self.shell() else {
            return;
        };
        if !self.skip_enabled() {
            return;
        }
        let owner = self.follow_skip_identity();
        let Some(expect) = self.skip_owner() else {
            return;
        };
        let text = shell.skip.entry.text().trim().to_string();
        let Some(token) = self.update_state(|state| state.skip_direct.begin(&text)) else {
            return;
        };
        shell.skip.entry.set_text("");
        self.render_skip_panel();
        let generation = self.with_state(|state| state.generation);
        self.call::<method::MessagesSend>(
            SendParams {
                to: Some(SKIP_DIRECT_ENDPOINT.into()),
                address: None,
                text,
                reply_to: None,
                expect: Some(expect),
            },
            move |app, result| {
                // Taken is taken, reconnect or not; a failure answered from
                // before a reconnect cannot tell whether the message arrived.
                let outcome = match result {
                    Ok(sent) => SkipSendOutcome::Sent(sent.message_id),
                    Err(_) if app.with_state(|state| state.generation) != generation => {
                        SkipSendOutcome::Unknown
                    }
                    Err(error) if never_sent(&error) => {
                        app.update_state(|state| {
                            if state.skip_direct.owner == owner {
                                state.skip_direct.send_error = Some(error.message.clone());
                            }
                        });
                        SkipSendOutcome::Rejected
                    }
                    Err(_) => SkipSendOutcome::Unknown,
                };
                let sent = matches!(outcome, SkipSendOutcome::Sent(_));
                let back =
                    app.update_state(|state| state.skip_direct.answered(token, &owner, outcome));
                // Back in the box, before anything typed since: nothing lost.
                if let (Some(back), Some(shell)) = (back, app.shell()) {
                    let typed = shell.skip.entry.text().to_string();
                    shell
                        .skip
                        .entry
                        .set_text(&skip_direct_restored(&back, &typed));
                }
                app.render_skip_panel();
                if sent {
                    app.read_skip_direct();
                }
            },
        );
    }

    /// The person chose to send a lost message again: its text goes to the
    /// composer, before anything already typed there, to send by hand.
    pub(super) fn retract_skip_message(&self, token: u64) {
        let Some(text) = self.update_state(|state| state.skip_direct.retract(token)) else {
            return;
        };
        self.render_skip_panel();
        let Some(shell) = self.shell() else {
            return;
        };
        let typed = shell.skip.entry.text().to_string();
        shell
            .skip
            .entry
            .set_text(&skip_direct_restored(&text, &typed));
        shell.skip.entry.grab_focus();
        shell.skip.entry.set_position(-1);
    }

    /// The person dismissed a lost message: it may have reached Skip, and
    /// is not sent again.
    pub(super) fn dismiss_skip_message(&self, token: u64) {
        if self
            .update_state(|state| state.skip_direct.retract(token))
            .is_some()
        {
            self.render_skip_panel();
        }
    }

    /// Puts `text` in an empty composer, ready to send.
    pub(super) fn compose_skip_message(&self, text: &str) {
        let Some(shell) = self.shell() else {
            return;
        };
        if shell.skip.entry.text().trim().is_empty() {
            shell.skip.entry.set_text(text);
        }
        shell.skip.entry.grab_focus();
        shell.skip.entry.set_position(-1);
    }
}

/// Whether a failed send certainly never reached the relay.
fn never_sent(error: &CoreError) -> bool {
    match error.failure {
        Failure::Core(kind) => serde_json::to_value(kind)
            .ok()
            .and_then(|value| value.as_str().map(skip_direct_never_sent))
            .unwrap_or(false),
        Failure::Unavailable | Failure::Unreadable => false,
    }
}
