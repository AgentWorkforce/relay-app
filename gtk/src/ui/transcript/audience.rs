//! The session details panel's "Who can read" section for an uploaded
//! session, above its group chips: who reads it, and for its owner the
//! changes the server allows (`sessions.audience`,
//! `sessions.audience.change`). Also the audience badge in the session's
//! header. The Mac's `SessionAudienceView.swift` and
//! `SessionAudienceModel.swift` are the reference.
use super::*;
use crate::models::{
    audience_remove_help, audience_section, shows_access_groups, AudienceSection, AUDIENCE_EMAIL,
    AUDIENCE_LOADING, AUDIENCE_MAKE_PRIVATE, AUDIENCE_MAKE_PRIVATE_HELP, AUDIENCE_PEOPLE,
    AUDIENCE_PEOPLE_LOCKED, AUDIENCE_REMOVE, AUDIENCE_RETRY, AUDIENCE_SAVING,
    AUDIENCE_SHARE_PERSON, AUDIENCE_SHARE_PERSON_HELP, AUDIENCE_SHARE_WORKSPACE,
    AUDIENCE_SHARE_WORKSPACE_HELP, AUDIENCE_TITLE,
};
use agent_relay_desktop_core::contract::method as desktop_method;
use agent_relay_desktop_core::contract::session_access_groups::{
    SessionAudience, SessionAudienceAction, SessionAudienceAnswer, SessionAudienceChange,
    SessionAudienceParams,
};

/// One change the section asks for.
#[derive(Clone, Debug, Default)]
struct Change {
    email: Option<String>,
    user_id: Option<String>,
}

pub struct Audience {
    pub root: gtk::Box,
    /// The header's audience label: "Private", "Shared with Design".
    pub badge: gtk::Label,
    body: gtk::Box,
    /// Kept across redraws so typing survives an answer.
    pub email: gtk::Entry,
    /// The account view and session shown.
    shown_for: RefCell<Option<(u64, String)>>,
    answer: RefCell<Option<SessionAudienceAnswer>>,
    section: RefCell<AudienceSection>,
    /// Bumped for each session: an answer for the one before is dropped.
    ticket: Cell<u64>,
}

impl Audience {
    /// The section, at the end of `parent`, and the badge, at the end of
    /// the header's `identity` line.
    pub(super) fn build(parent: &gtk::Box, identity: &gtk::Box) -> Self {
        let badge = text("", &["presence-badge"]);
        badge.set_valign(gtk::Align::Center);
        badge.set_visible(false);
        identity.append(&badge);
        let root = vbox(6, &[]);
        root.set_visible(false);
        root.append(&text(AUDIENCE_TITLE, &["row-title"]));
        let body = vbox(6, &[]);
        root.append(&body);
        let email = gtk::Entry::new();
        email.set_placeholder_text(Some(AUDIENCE_EMAIL));
        email.set_hexpand(true);
        email.set_width_chars(10);
        widgets::name(&email, AUDIENCE_EMAIL);
        parent.append(&root);
        Self {
            root,
            badge,
            body,
            email,
            shown_for: RefCell::default(),
            answer: RefCell::default(),
            section: RefCell::default(),
            ticket: Cell::new(0),
        }
    }

    /// What the section shows now.
    pub fn section(&self) -> AudienceSection {
        self.section.borrow().clone()
    }
}

impl App {
    /// The sharing box's sections: the audience, the group chips and the
    /// local tags, each read when its session changed.
    pub(super) fn sync_sharing(&self) {
        self.sync_access_groups();
        self.sync_session_audience();
        self.sync_tags();
    }

    fn session_audience(&self, with: impl FnOnce(&Audience)) {
        if let Some(shell) = self.shell() {
            with(&shell.pages.sessions.transcript.audience);
        }
    }

    /// Reads the selected session's audience when the session, its upload
    /// or the account shown changed since it was last read.
    fn sync_session_audience(&self) {
        let Some(shell) = self.shell() else {
            return;
        };
        let page = &shell.pages.sessions.transcript;
        let view = self.with_state(|state| state.generation);
        let offered = self.bridge().offers(desktop_method::SessionsAudience::NAME);
        let wanted = page.selected.borrow().as_ref().and_then(|row| {
            let upload = row.upload.as_ref()?;
            (offered && shows_access_groups(Some(upload)))
                .then(|| (view, upload.session_id.clone()))
        });
        self.draw_audience_badge();
        let audience = &page.audience;
        // The same session again keeps what is shown and being typed.
        if *audience.shown_for.borrow() == wanted {
            return;
        }
        audience.ticket.set(audience.ticket.get() + 1);
        audience.answer.borrow_mut().take();
        audience.email.set_text("");
        let read = wanted.is_some();
        *audience.section.borrow_mut() = if read {
            AudienceSection::Loading
        } else {
            AudienceSection::Hidden
        };
        *audience.shown_for.borrow_mut() = wanted;
        self.render_session_audience();
        if read {
            self.read_session_audience();
        }
    }

    /// Reads the shown session's audience again: after a group chip
    /// changed, or for Try again.
    pub(super) fn reload_session_audience(&self) {
        let mut shown = false;
        self.session_audience(|audience| {
            shown = audience.shown_for.borrow().is_some();
            let drawn = audience
                .answer
                .borrow()
                .as_ref()
                .is_some_and(|answer| answer.audience.is_some());
            if shown && !drawn {
                *audience.section.borrow_mut() = AudienceSection::Loading;
            }
        });
        if shown {
            self.render_session_audience();
            self.read_session_audience();
        }
    }

    fn shown_session(&self) -> Option<(String, u64)> {
        let mut shown = None;
        self.session_audience(|audience| {
            shown = audience
                .shown_for
                .borrow()
                .as_ref()
                .map(|(_, session)| (session.clone(), audience.ticket.get()));
        });
        shown
    }

    fn read_session_audience(&self) {
        let Some((session_id, ticket)) = self.shown_session() else {
            return;
        };
        let params = SessionAudienceParams {
            session_id: session_id.clone(),
        };
        self.view_call::<desktop_method::SessionsAudience>(params, move |app, result| {
            app.session_audience_answered(ticket, &session_id, None, result);
        });
    }

    /// Makes one change against the audience shown.
    fn change_session_audience(&self, action: SessionAudienceAction, change: Change) {
        let mut start = false;
        self.session_audience(|audience| {
            let idle = matches!(
                audience.section(),
                AudienceSection::Shown { busy: false, .. }
            );
            if let (true, Some(answer)) = (idle, audience.answer.borrow().as_ref()) {
                *audience.section.borrow_mut() = audience_section(answer, true);
                start = true;
            }
        });
        let Some((session_id, ticket)) = self.shown_session().filter(|_| start) else {
            return;
        };
        self.render_session_audience();
        let params = SessionAudienceChange {
            session_id: session_id.clone(),
            action,
            email: change.email,
            user_id: change.user_id,
        };
        self.view_call::<desktop_method::SessionsAudienceChange>(params, move |app, result| {
            app.session_audience_answered(ticket, &session_id, Some(action), result);
        });
    }

    fn session_audience_answered(
        &self,
        ticket: u64,
        session_id: &str,
        action: Option<SessionAudienceAction>,
        result: Result<SessionAudienceAnswer, crate::bridge::CoreError>,
    ) {
        let answer = result.unwrap_or_else(|_| SessionAudienceAnswer {
            ok: false,
            code: Some("unavailable".into()),
            message: Some("Agent Relay couldn't be reached. Try again.".into()),
            audience: None,
        });
        let mut current = false;
        self.session_audience(|audience| {
            if audience.ticket.get() != ticket {
                return;
            }
            current = true;
            let previous = audience
                .answer
                .borrow()
                .as_ref()
                .and_then(|answer| answer.audience.clone());
            // A change that failed and could not be read again leaves the
            // audience shown, with why.
            let kept = SessionAudienceAnswer {
                audience: answer.audience.clone().or(previous),
                ..answer.clone()
            };
            if answer.ok && action == Some(SessionAudienceAction::AddPerson) {
                audience.email.set_text("");
            }
            *audience.section.borrow_mut() = audience_section(&kept, false);
            *audience.answer.borrow_mut() = Some(kept);
        });
        if !current {
            return;
        }
        self.render_session_audience();
        let label = match (&answer.audience, answer.code.as_deref()) {
            (Some(audience), _) => Some(Some(audience.label.clone())),
            (None, Some("not_owner" | "not_found" | "not_configured")) => Some(None),
            _ => None,
        };
        if let Some(label) = label {
            self.update_state(|state| {
                let view = state.generation;
                state.audience_labels.set(view, session_id, label);
            });
            self.draw_audience_badge();
            self.render_agent_chats();
        }
        // A change may have added or removed groups: the chips read again.
        if action.is_some() && answer.audience.is_some() {
            self.reload_access_groups();
        }
    }

    /// The header's audience badge: the selected uploaded session's label.
    pub(super) fn draw_audience_badge(&self) {
        let Some(shell) = self.shell() else {
            return;
        };
        let page = &shell.pages.sessions.transcript;
        let session = page.selected.borrow().as_ref().and_then(|row| {
            row.upload
                .as_ref()
                .filter(|upload| shows_access_groups(Some(upload)))
                .map(|upload| upload.session_id.clone())
        });
        let label = session.and_then(|session| {
            self.with_state(|state| state.audience_labels.label(&session).map(str::to_owned))
        });
        let badge = &page.audience.badge;
        badge.set_text(label.as_deref().unwrap_or_default());
        badge.set_tooltip_text(label.as_deref());
        badge.set_visible(label.is_some());
    }

    fn render_session_audience(&self) {
        let Some(shell) = self.shell() else {
            return;
        };
        let audience = &shell.pages.sessions.transcript.audience;
        let section = audience.section();
        clear(&audience.body);
        audience
            .root
            .set_visible(section != AudienceSection::Hidden);
        match section {
            AudienceSection::Hidden => {}
            AudienceSection::Loading => audience.body.append(&caption(AUDIENCE_LOADING)),
            AudienceSection::ReadOnly(message) => audience.body.append(&caption(&message)),
            AudienceSection::Failed(message) => {
                audience.body.append(&warning(&message));
                let retry = action_button(AUDIENCE_RETRY, None, false);
                let reload = self.on(App::reload_session_audience);
                retry.connect_clicked(move |_| reload());
                audience.body.append(&retry);
            }
            AudienceSection::Shown {
                audience: shown,
                note,
                busy,
            } => {
                self.render_audience(audience, &shown, busy);
                if let Some(note) = note {
                    audience.body.append(&warning(&note));
                }
            }
        }
    }

    fn render_audience(&self, audience: &Audience, shown: &SessionAudience, busy: bool) {
        let body = &audience.body;
        let summary = caption(&shown.summary);
        summary.set_selectable(true);
        body.append(&summary);
        if !shown.people.is_empty() {
            body.append(&caption(AUDIENCE_PEOPLE));
        }
        for person in &shown.people {
            let change = Change {
                user_id: Some(person.user_id.clone()),
                ..Change::default()
            };
            let locked = busy || !shown.can_edit_people;
            body.append(&self.removable(&person.label, locked, change));
        }
        self.render_people_entry(audience, shown, busy);
        if shown.can_share_workspace {
            body.append(&self.audience_action(
                AUDIENCE_SHARE_WORKSPACE,
                AUDIENCE_SHARE_WORKSPACE_HELP,
                busy,
                SessionAudienceAction::ShareWorkspace,
            ));
        }
        if shown.can_make_private {
            body.append(&self.audience_action(
                AUDIENCE_MAKE_PRIVATE,
                AUDIENCE_MAKE_PRIVATE_HELP,
                busy,
                SessionAudienceAction::MakePrivate,
            ));
        }
    }

    /// A person and their Remove button.
    fn removable(&self, name: &str, busy: bool, change: Change) -> gtk::Box {
        let line = hbox(6, &[]);
        let label = text(name, &[]).ellipsized();
        label.set_hexpand(true);
        label.set_selectable(true);
        line.append(&label);
        let help = audience_remove_help(name);
        let remove = action_button(AUDIENCE_REMOVE, Some(&help), busy);
        remove.add_css_class("flat");
        widgets::name(&remove, &help);
        let weak = self.downgrade();
        remove.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                app.change_session_audience(SessionAudienceAction::RemovePerson, change.clone());
            }
        });
        line.append(&remove);
        line
    }

    fn render_people_entry(&self, audience: &Audience, shown: &SessionAudience, busy: bool) {
        if !shown.can_edit_people {
            audience.body.append(&caption(AUDIENCE_PEOPLE_LOCKED));
            return;
        }
        let line = hbox(6, &[]);
        line.set_tooltip_text(Some(AUDIENCE_SHARE_PERSON_HELP));
        if let Some(parent) = audience
            .email
            .parent()
            .and_then(|parent| parent.downcast::<gtk::Box>().ok())
        {
            parent.remove(&audience.email);
        }
        audience.email.set_sensitive(!busy);
        line.append(&audience.email);
        let label = if busy {
            AUDIENCE_SAVING
        } else {
            AUDIENCE_SHARE_PERSON
        };
        let share = action_button(label, None, busy);
        widgets::name(&share, AUDIENCE_SHARE_PERSON);
        let send = self.on(App::share_session_with_person);
        share.connect_clicked(move |_| send());
        line.append(&share);
        audience.body.append(&line);
    }

    fn share_session_with_person(&self) {
        let mut typed = String::new();
        self.session_audience(|audience| typed = audience.email.text().trim().to_owned());
        if !typed.is_empty() {
            let change = Change {
                email: Some(typed),
                ..Change::default()
            };
            self.change_session_audience(SessionAudienceAction::AddPerson, change);
        }
    }

    fn audience_action(
        &self,
        label: &str,
        help: &str,
        busy: bool,
        action: SessionAudienceAction,
    ) -> gtk::Button {
        let button = action_button(label, Some(help), busy);
        let weak = self.downgrade();
        button.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                app.change_session_audience(action, Change::default());
            }
        });
        button
    }
}

fn caption(value: &str) -> gtk::Label {
    let label = text(value, &["caption"]).wrapped();
    label.set_max_width_chars(28);
    label
}

fn warning(value: &str) -> gtk::Label {
    let label = caption(value);
    label.add_css_class("warn");
    label.set_selectable(true);
    label
}

fn action_button(label: &str, help: Option<&str>, busy: bool) -> gtk::Button {
    let button = gtk::Button::with_label(label);
    button.set_halign(gtk::Align::Start);
    button.set_sensitive(!busy);
    button.set_tooltip_text(help);
    widgets::action_cursor(&button);
    widgets::name(&button, label);
    button
}
