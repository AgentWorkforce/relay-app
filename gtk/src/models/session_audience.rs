//! The session details panel's "Who can read" section, the words it uses
//! and what it shows for one `sessions.audience` answer; and the short
//! audience labels the sessions table and the session header show. The Mac's
//! `RelayDesktopCore/SessionAudiencePresentation.swift` is the reference;
//! the words match it word for word. The core decides who reads the session
//! and what the owner may change; this only lays that out.

use agent_relay_desktop_core::contract::session_access_groups::{
    SessionAudience, SessionAudienceAnswer, SessionAudienceLabels,
};
use std::collections::{BTreeMap, BTreeSet};

pub const AUDIENCE_TITLE: &str = "Who can read";
pub const AUDIENCE_LOADING: &str = "Checking who can read this session…";
pub const AUDIENCE_MAKE_PRIVATE: &str = "Make private";
pub const AUDIENCE_MAKE_PRIVATE_HELP: &str =
    "Only you and your agents can read it. Teams and people it's shared with lose access.";
pub const AUDIENCE_SHARE_WORKSPACE: &str = "Share with the workspace";
pub const AUDIENCE_SHARE_WORKSPACE_HELP: &str =
    "Everyone in this workspace can read it, except guests.";
pub const AUDIENCE_PEOPLE: &str = "People";
pub const AUDIENCE_REMOVE: &str = "Remove";
pub const AUDIENCE_EMAIL: &str = "Email";
pub const AUDIENCE_SHARE_PERSON: &str = "Share";
pub const AUDIENCE_SHARE_PERSON_HELP: &str = "Share with someone in this workspace by their email.";
pub const AUDIENCE_RETRY: &str = "Try again";
pub const AUDIENCE_SAVING: &str = "Saving…";
pub const AUDIENCE_PEOPLE_LOCKED: &str =
    "A former member still has access to this session. Ask an administrator to clear it before changing people.";

/// "Stop sharing with Finn".
pub fn audience_remove_help(name: &str) -> String {
    format!("Stop sharing with {name}")
}

/// What the section shows for the selected session.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum AudienceSection {
    /// Not an uploaded session, or the server doesn't manage access.
    #[default]
    Hidden,
    Loading,
    /// A line and nothing to change: someone else's session.
    ReadOnly(String),
    /// The read failed for a reason a retry may fix.
    Failed(String),
    /// The session's audience, with an optional note from the last change.
    Shown {
        audience: SessionAudience,
        note: Option<String>,
        busy: bool,
    },
}

/// The section for an answer that has arrived; `busy` while a change is
/// being made.
pub fn audience_section(reply: &SessionAudienceAnswer, busy: bool) -> AudienceSection {
    let message = reply.message.clone().unwrap_or_default();
    match (&reply.audience, reply.code.as_deref()) {
        (Some(audience), _) => AudienceSection::Shown {
            audience: audience.clone(),
            note: (!reply.ok).then_some(message),
            busy,
        },
        (None, Some("not_configured" | "not_found")) => AudienceSection::Hidden,
        (None, Some("not_owner")) => AudienceSection::ReadOnly(message),
        (None, _) => AudienceSection::Failed(message),
    }
}

/// The most sessions one `sessions.audience.labels` call asks for.
pub const AUDIENCE_LABELS_MAX: usize = 50;

/// The audience labels known for one account view, and which sessions were
/// asked for. Each session is asked for once a view; one an outage left
/// unlabeled is asked for again the next time it is shown.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AudienceLabels {
    generation: u64,
    labels: BTreeMap<String, Option<String>>,
    asked: BTreeSet<String>,
}

impl AudienceLabels {
    fn view(&mut self, generation: u64) {
        if self.generation != generation {
            *self = AudienceLabels {
                generation,
                ..AudienceLabels::default()
            };
        }
    }

    /// The sessions among `shown` to ask for now, marked as asked.
    pub fn wanted<'a>(
        &mut self,
        generation: u64,
        shown: impl IntoIterator<Item = &'a str>,
    ) -> Vec<String> {
        self.view(generation);
        let mut wanted = Vec::new();
        for id in shown {
            if wanted.len() == AUDIENCE_LABELS_MAX {
                break;
            }
            if self.asked.insert(id.to_owned()) {
                wanted.push(id.to_owned());
            }
        }
        wanted
    }

    /// Keeps `answer`'s labels for `asked`; a session it left out may be
    /// asked for again.
    pub fn answered(&mut self, generation: u64, asked: &[String], answer: &SessionAudienceLabels) {
        if self.generation != generation {
            return;
        }
        for id in asked {
            match answer.labels.iter().find(|label| &label.session_id == id) {
                Some(label) => {
                    self.labels.insert(id.clone(), label.label.clone());
                }
                None => {
                    self.asked.remove(id);
                }
            }
        }
    }

    /// The label from a fresh read of one session's audience.
    pub fn set(&mut self, generation: u64, session_id: &str, label: Option<String>) {
        self.view(generation);
        self.asked.insert(session_id.to_owned());
        self.labels.insert(session_id.to_owned(), label);
    }

    pub fn label(&self, session_id: &str) -> Option<&str> {
        self.labels.get(session_id)?.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failed(code: &str) -> SessionAudienceAnswer {
        SessionAudienceAnswer {
            ok: false,
            code: Some(code.into()),
            message: Some(format!("{code} words")),
            audience: None,
        }
    }

    #[test]
    fn a_server_without_session_access_hides_the_section() {
        assert_eq!(
            audience_section(&failed("not_configured"), false),
            AudienceSection::Hidden
        );
        assert_eq!(
            audience_section(&failed("not_found"), false),
            AudienceSection::Hidden
        );
    }

    #[test]
    fn someone_elses_session_is_read_only_and_other_failures_can_be_retried() {
        assert_eq!(
            audience_section(&failed("not_owner"), false),
            AudienceSection::ReadOnly("not_owner words".into())
        );
        assert_eq!(
            audience_section(&failed("unavailable"), false),
            AudienceSection::Failed("unavailable words".into())
        );
    }

    #[test]
    fn a_failed_change_keeps_the_audience_and_says_why() {
        let audience = SessionAudience {
            summary: "Shared with Design.".into(),
            ..SessionAudience::default()
        };
        let mut reply = failed("changed");
        reply.audience = Some(audience.clone());
        assert_eq!(
            audience_section(&reply, true),
            AudienceSection::Shown {
                audience: audience.clone(),
                note: Some("changed words".into()),
                busy: true
            }
        );
        reply.ok = true;
        assert_eq!(
            audience_section(&reply, false),
            AudienceSection::Shown {
                audience,
                note: None,
                busy: false
            }
        );
    }

    #[test]
    fn remove_buttons_name_what_they_stop_sharing_with() {
        assert_eq!(audience_remove_help("Finn"), "Stop sharing with Finn");
    }

    fn labeled(pairs: &[(&str, Option<&str>)]) -> SessionAudienceLabels {
        SessionAudienceLabels {
            labels: pairs
                .iter()
                .map(|(id, label)| {
                    agent_relay_desktop_core::contract::session_access_groups::SessionAudienceLabel {
                        session_id: (*id).into(),
                        label: label.map(Into::into),
                    }
                })
                .collect(),
        }
    }

    #[test]
    fn labels_are_asked_for_once_and_kept() {
        let mut labels = AudienceLabels::default();
        assert_eq!(labels.wanted(1, ["a", "b", "a"]), vec!["a", "b"]);
        assert!(labels.wanted(1, ["a", "b"]).is_empty());
        labels.answered(
            1,
            &["a".into(), "b".into()],
            &labeled(&[("a", Some("Private"))]),
        );
        assert_eq!(labels.label("a"), Some("Private"));
        // `b` hit an outage: it is asked for again when shown again.
        assert_eq!(labels.label("b"), None);
        assert_eq!(labels.wanted(1, ["a", "b"]), vec!["b"]);
    }

    #[test]
    fn a_session_with_no_label_shows_none_and_is_not_asked_again() {
        let mut labels = AudienceLabels::default();
        labels.wanted(1, ["theirs"]);
        labels.answered(1, &["theirs".into()], &labeled(&[("theirs", None)]));
        assert_eq!(labels.label("theirs"), None);
        assert!(labels.wanted(1, ["theirs"]).is_empty());
    }

    #[test]
    fn a_change_in_the_picker_replaces_the_label() {
        let mut labels = AudienceLabels::default();
        labels.wanted(1, ["a"]);
        labels.answered(1, &["a".into()], &labeled(&[("a", Some("Private"))]));
        labels.set(1, "a", Some("Shared with Design".into()));
        assert_eq!(labels.label("a"), Some("Shared with Design"));
    }

    #[test]
    fn another_account_view_starts_again_and_late_answers_are_dropped() {
        let mut labels = AudienceLabels::default();
        labels.wanted(1, ["a"]);
        assert_eq!(labels.wanted(2, ["a"]), vec!["a"]);
        labels.answered(1, &["a".into()], &labeled(&[("a", Some("Private"))]));
        assert_eq!(labels.label("a"), None);
    }

    #[test]
    fn at_most_fifty_are_asked_for_at_once() {
        let ids: Vec<String> = (0..70).map(|n| n.to_string()).collect();
        let mut labels = AudienceLabels::default();
        assert_eq!(
            labels.wanted(1, ids.iter().map(String::as_str)).len(),
            AUDIENCE_LABELS_MAX
        );
        assert_eq!(labels.wanted(1, ids.iter().map(String::as_str)).len(), 20);
    }
}
