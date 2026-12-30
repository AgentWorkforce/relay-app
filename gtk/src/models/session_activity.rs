//! A session's Status as the core's reading of it says, looked up without
//! scanning the readings for every table sort comparison.
use super::LocalSessionRow;
use agent_relay_desktop_core::session_activity::status::{self, SessionReading};
use agent_relay_node::relay::contract::agents::ArchivedAgent;
use agent_relay_node::relay::store::Target;
use std::collections::{HashMap, HashSet};

pub struct SessionActivityIndex<'a> {
    archived_targets: HashSet<Target>,
    archived_uploads: HashSet<String>,
    /// What `sessions.activity` reported, by row key. `None` until it has
    /// answered: then nothing is known, and nothing is judged here instead.
    readings: Option<&'a HashMap<String, SessionReading>>,
}

impl<'a> SessionActivityIndex<'a> {
    pub fn new(
        archived: &[ArchivedAgent],
        readings: Option<&'a HashMap<String, SessionReading>>,
    ) -> Self {
        Self {
            archived_targets: archived.iter().map(|agent| agent.target.clone()).collect(),
            archived_uploads: archived
                .iter()
                .filter_map(|agent| agent.target.upload_key())
                .collect(),
            readings,
        }
    }

    pub fn with_archive_snapshot(
        mut self,
        keys: Option<&std::collections::BTreeSet<String>>,
    ) -> Self {
        if let Some(keys) = keys {
            self.archived_targets.clear();
            self.archived_uploads = keys.iter().cloned().collect();
        }
        self
    }

    fn reading(&self, session: &LocalSessionRow) -> Option<&SessionReading> {
        self.readings?.get(&session.key())
    }

    /// Whether the thread is archived: in Agent Relay, or in its harness.
    fn archived(&self, session: &LocalSessionRow) -> bool {
        self.archived_uploads.contains(&session.key())
            || session
                .relay
                .as_ref()
                .is_some_and(|local| self.archived_targets.contains(&local.target))
            || self.reading(session).and_then(|reading| reading.archived) == Some(true)
    }

    /// The Status column's words: the same as macOS.
    pub fn activity(&self, session: &LocalSessionRow) -> String {
        status::status_label(
            self.reading(session),
            self.archived(session),
            self.readings.is_some(),
        )
    }

    /// Whether `is:active` matches, by the reading; `None` until the
    /// readings have arrived, when the session list is judged.
    pub fn is_active(&self, session: &LocalSessionRow) -> Option<bool> {
        self.readings?;
        Some(!self.archived(session) && status::is_active(self.reading(session)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_relay_desktop_core::session_activity::SessionActivityState::*;
    use agent_relay_node::relay::contract::agents::LocalSession;
    use serde_json::json;

    fn local() -> LocalSession {
        serde_json::from_value(json!({"target": {"kind": "codex", "id": "a"},
            "title": "Local", "live": true, "registration": {
                "name": "worker", "address": "worker@relay", "added_by_session": false},
            "suggested_name": "worker"}))
        .unwrap()
    }

    #[test]
    fn status_is_the_cores_reading_and_the_archive() {
        let mut row = LocalSessionRow {
            upload: None,
            relay: Some(local()),
        };
        let key = row.key();
        let readings = |reading: Option<SessionReading>| -> HashMap<String, SessionReading> {
            reading.map(|reading| (key.clone(), reading)).into_iter().collect()
        };
        // Until the core has answered, nothing is claimed: the session list
        // calls this one running, and that is not shown.
        let unread = SessionActivityIndex::new(&[], None);
        assert_eq!(unread.activity(&row), status::UNREAD);
        assert_eq!(unread.is_active(&row), None);

        let tool = readings(Some(SessionReading {
            state: Tool,
            detail: Some("Bash".into()),
            archived: None,
        }));
        let index = SessionActivityIndex::new(&[], Some(&tool));
        assert_eq!(index.activity(&row), "Running Bash");
        assert_eq!(index.is_active(&row), Some(true));
        let idle = readings(Some(SessionReading::of(Idle)));
        let index = SessionActivityIndex::new(&[], Some(&idle));
        assert_eq!(index.activity(&row), "Idle");
        assert_eq!(index.is_active(&row), Some(false));
        // The core reports every session that has not ended.
        let none = readings(None);
        let index = SessionActivityIndex::new(&[], Some(&none));
        assert_eq!(index.activity(&row), "Finished");
        assert_eq!(index.is_active(&row), Some(false));

        // Archived in Agent Relay, whatever the session does.
        let archived = vec![ArchivedAgent {
            name: "worker".into(),
            address: "worker@relay".into(),
            target: local().target,
            title: "Local".into(),
            archived_at: "2026-10-14T00:00:00Z".into(),
        }];
        let index = SessionActivityIndex::new(&archived, Some(&tool));
        assert_eq!(index.activity(&row), "Archived");
        assert_eq!(index.is_active(&row), Some(false));
        assert_eq!(
            SessionActivityIndex::new(&archived, Some(&tool))
                .with_archive_snapshot(Some(&Default::default()))
                .activity(&row),
            "Running Bash",
            "A retained page's explicit empty archive snapshot overrides newer recent-agent state"
        );
        // Archived in its harness.
        let mut in_harness = SessionReading::of(Idle);
        in_harness.archived = Some(true);
        let in_harness = readings(Some(in_harness));
        assert_eq!(SessionActivityIndex::new(&[], Some(&in_harness)).activity(&row), "Archived");

        // A row session history has and the core lists no running session
        // for takes the reading under its own key.
        row.upload = Some(
            serde_json::from_value(json!({"source": "codex", "session_id": "a",
            "title": "Upload", "included": false, "is_agent": false, "status": "not_shared"}))
            .unwrap(),
        );
        row.relay = None;
        let waiting: HashMap<String, SessionReading> =
            [(row.key(), SessionReading::of(WaitingForYou))].into_iter().collect();
        assert_eq!(SessionActivityIndex::new(&[], Some(&waiting)).activity(&row), "Waiting for you");
        assert_eq!(SessionActivityIndex::new(&archived, Some(&none)).activity(&row), "Archived");
    }
}
