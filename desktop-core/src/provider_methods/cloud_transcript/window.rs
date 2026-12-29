//! The newest part of an uploaded session: a page of `/events` with live
//! frames merged into it.

use super::{entry, CloudTranscriptPage};
use agent_relay_node::relay::protocol::{ErrorKind, RpcError};
use serde_json::Value;
use std::collections::HashMap;

/// What identifies one event, on `/events` and on the live stream alike.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(super) struct Key {
    source: String,
    machine_id: String,
    kind: String,
    event_id: String,
}

impl Key {
    pub(super) fn of(value: &Value) -> Option<Key> {
        let field = |name: &str| value[name].as_str().map(str::to_string);
        Some(Key {
            source: field("source")?,
            machine_id: field("machineId")?,
            kind: field("kind")?,
            event_id: field("eventId")?,
        })
    }
}

/// Where an event stands in the session: by time, then by key, so equal
/// times keep one order.
type Place = (i64, Key);

fn place(event: &Value, key: &Key) -> Place {
    let at = event["ts"]
        .as_str()
        .and_then(|ts| chrono::DateTime::parse_from_rfc3339(ts).ok())
        .map_or(0, |ts| ts.timestamp_millis());
    (at, key.clone())
}

#[derive(Default)]
pub(super) struct Window {
    events: HashMap<Key, Value>,
    next_cursor: Option<String>,
    /// The oldest event of the page while older pages follow it. Anything
    /// before it belongs to those pages: shown here, it would hide the gap.
    floor: Option<Place>,
}

impl Window {
    pub(super) fn load(response: &Value) -> Result<Window, RpcError> {
        let listed = response["events"].as_array().ok_or_else(|| {
            RpcError::new(
                ErrorKind::Internal,
                "Cloud returned invalid session events.",
            )
        })?;
        let next_cursor = response["nextCursor"]
            .as_str()
            .filter(|cursor| !cursor.is_empty())
            .map(str::to_string);
        let events: HashMap<Key, Value> = listed
            .iter()
            .filter_map(|event| Some((Key::of(event)?, event.clone())))
            .collect();
        let floor = next_cursor
            .as_ref()
            .and_then(|_| events.iter().map(|(key, event)| place(event, key)).min());
        Ok(Window {
            events,
            next_cursor,
            floor,
        })
    }

    /// Merges one `events` frame: new and revised events, then removals.
    pub(super) fn apply(&mut self, events: Vec<Value>, removed: &[Key]) {
        for event in events {
            let Some(key) = Key::of(&event) else {
                continue;
            };
            let before_page = self
                .floor
                .as_ref()
                .is_some_and(|floor| place(&event, &key) < *floor);
            if before_page {
                self.events.remove(&key);
            } else {
                self.events.insert(key, event);
            }
        }
        for key in removed {
            self.events.remove(key);
        }
    }

    pub(super) fn len(&self) -> usize {
        self.events.len()
    }

    /// The stored source Cloud reported, when its events agree on one.
    pub(super) fn source(&self) -> Option<String> {
        let mut sources = self.events.keys().map(|key| &key.source);
        let first = sources.next()?;
        sources.all(|source| source == first).then(|| first.clone())
    }

    /// As `sessions.cloud_transcript` gives a page: newest first.
    pub(super) fn page(&self) -> CloudTranscriptPage {
        let mut events: Vec<(Place, &Value)> = self
            .events
            .iter()
            .map(|(key, event)| (place(event, key), event))
            .collect();
        events.sort_by(|a, b| b.0.cmp(&a.0));
        CloudTranscriptPage {
            entries: events
                .iter()
                .filter_map(|(_, event)| entry(event))
                .collect(),
            next_cursor: self.next_cursor.clone(),
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use serde_json::json;

    /// An assistant's line `id` at second `at`.
    pub(in super::super) fn line(id: &str, at: u32, text: &str) -> Value {
        json!({"machineId": "m", "source": "claude", "kind": "message", "eventId": id,
               "type": "assistant", "actorRole": "assistant", "content": text,
               "ts": format!("2026-12-29T10:00:{at:02}Z")})
    }

    fn texts(window: &Window) -> Vec<String> {
        window.page().entries.into_iter().map(|e| e.text).collect()
    }

    #[test]
    fn frames_add_revise_and_remove_by_the_whole_key() {
        let page = json!({"events": [line("b", 2, "two"), line("a", 1, "one")]});
        let mut window = Window::load(&page).unwrap();
        let mut other_machine = line("a", 3, "elsewhere");
        other_machine["machineId"] = json!("m2");
        window.apply(
            vec![
                line("a", 1, "one, revised"),
                line("c", 4, "three"),
                other_machine,
            ],
            &[Key::of(&line("b", 2, "")).unwrap()],
        );
        assert_eq!(texts(&window), ["three", "elsewhere", "one, revised"]);
        // The same frame again, as after a resume, changes nothing.
        window.apply(vec![line("c", 4, "three")], &[]);
        assert_eq!(texts(&window), ["three", "elsewhere", "one, revised"]);
        assert_eq!(window.source().as_deref(), Some("claude"));
    }

    #[test]
    fn events_older_than_the_page_are_left_to_the_older_pages() {
        let events = json!([line("c", 9, "new"), line("b", 5, "old")]);
        let page = json!({"events": events, "nextCursor": "n"});
        let mut window = Window::load(&page).unwrap();
        window.apply(vec![line("a", 1, "older"), line("d", 7, "between")], &[]);
        assert_eq!(texts(&window), ["new", "between", "old"]);
        assert_eq!(window.page().next_cursor.as_deref(), Some("n"));
        // The whole session is held: an older event belongs here.
        let mut whole = Window::load(&json!({"events": events})).unwrap();
        whole.apply(vec![line("a", 1, "older")], &[]);
        assert_eq!(texts(&whole), ["new", "old", "older"]);
    }

    #[test]
    fn sources_that_differ_name_none() {
        let mut codex = line("b", 2, "two");
        codex["source"] = json!("codex");
        let window = Window::load(&json!({"events": [line("a", 1, "one"), codex]})).unwrap();
        assert_eq!(window.source(), None);
        assert_eq!(Window::default().source(), None);
        assert!(Window::load(&json!({})).is_err());
    }
}
