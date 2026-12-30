//! The uploaded session of an agent on another computer, as its Chat
//! conversation: the newest part of it as Cloud holds it, merged by time
//! with your direct messages with the agent. macOS's `ChatTimeline.swift`
//! does the same.

use super::{chat_relay_incoming, chat_relay_outgoing, chat_user_text, relay_message_id};
use agent_relay_node::relay::contract::transcript::LocalTranscriptEntry;
use std::collections::HashSet;

/// The id prefix of a direct message's entry, telling it from a
/// transcript's.
pub const CHAT_DIRECT: &str = "dm:";

/// Where an uploaded session has an image: it is not drawn, since what the
/// session has is a path on that computer.
pub const CHAT_IMAGE_ELSEWHERE: &str = "[Image on the other computer]";

/// The most entries kept of one session: a page, and what was shown before
/// it moved on.
const KEPT: usize = 2_000;

/// How far apart a direct message and the transcript's copy of it can be:
/// the agent may read it minutes after it was sent.
const SAME_MESSAGE_MS: i64 = 600_000;

/// The part of an uploaded session read so far, oldest first.
#[derive(Debug, Default)]
pub struct ChatUploaded {
    entries: Vec<LocalTranscriptEntry>,
    /// Whether the session has events before the ones here.
    pub earlier: bool,
}

impl ChatUploaded {
    /// Takes the session's newest `page`, newest first; `earlier` when more
    /// comes before it. What was read before stays above it only when the
    /// two meet, so a gap is never drawn as if nothing were missing.
    pub fn replace(&mut self, page: Vec<LocalTranscriptEntry>, earlier: bool) {
        let mut page = without_tool_echoes(page);
        page.reverse();
        for entry in &mut page {
            without_images(entry);
        }
        let meets = page
            .first()
            .and_then(|oldest| self.entries.iter().position(|held| held.id == oldest.id));
        match meets {
            Some(at) if earlier => self.entries.truncate(at),
            _ => self.entries.clear(),
        }
        self.entries.append(&mut page);
        let over = self.entries.len().saturating_sub(KEPT);
        self.entries.drain(..over);
        self.earlier = earlier;
    }

    /// Forgets the session, as when Cloud no longer lets you read it.
    pub fn clear(&mut self) {
        *self = ChatUploaded::default();
    }

    /// The session merged by time with `direct`, your direct messages as
    /// entries, oldest first. A message the session also shows appears once,
    /// where the agent got or sent it.
    pub fn with_direct(&self, direct: &[LocalTranscriptEntry]) -> Vec<LocalTranscriptEntry> {
        let shown_there = self.copies_of(direct);
        let mut merged = Vec::with_capacity(self.entries.len() + direct.len());
        let mut entries = self.entries.iter().peekable();
        let mut at = 0;
        for message in direct {
            // One with no time belongs after the message before it.
            at = at.max(message.timestamp_ms);
            if shown_there.contains(message.id.as_str()) {
                continue;
            }
            while let Some(entry) = entries.next_if(|entry| entry.timestamp_ms <= at) {
                merged.push(entry.clone());
            }
            merged.push(message.clone());
        }
        merged.extend(entries.cloned());
        merged
    }

    /// The ids of the messages in `direct` that the session shows too, each
    /// matched with a copy of its own.
    fn copies_of<'a>(&self, direct: &'a [LocalTranscriptEntry]) -> HashSet<&'a str> {
        let mut copies: Vec<Option<Copy>> = self
            .entries
            .iter()
            .map(|entry| Some(copy_of(entry)?))
            .collect();
        let mut found = HashSet::new();
        for message in direct {
            let id = message.id.strip_prefix(CHAT_DIRECT).unwrap_or(&message.id);
            let mine = message.role == "user";
            let copy = copies.iter_mut().find(|copy| {
                copy.as_ref().is_some_and(|copy| {
                    copy.mine == mine
                        && match &copy.message_id {
                            // The relay's id tells it from the same words
                            // sent again. The words count too: that computer
                            // wrote the copy, and files add lines to it.
                            Some(copied) => {
                                copied == id && copy.body.starts_with(message.text.trim())
                            }
                            None => {
                                copy.body == message.text.trim()
                                    && (copy.at - message.timestamp_ms).abs() <= SAME_MESSAGE_MS
                            }
                        }
                })
            });
            if let Some(copy) = copy {
                copy.take();
                found.insert(message.id.as_str());
            }
        }
        found
    }
}

/// A message to or from the agent, as its own session recorded it.
struct Copy {
    /// Sent to the agent, rather than by it.
    mine: bool,
    message_id: Option<String>,
    body: String,
    at: i64,
}

fn copy_of(entry: &LocalTranscriptEntry) -> Option<Copy> {
    // A shortened copy does not stand in for the message.
    if entry.truncated {
        return None;
    }
    let (mine, message_id, body) = if entry.role == "user" && entry.kind == "text" {
        let (_, body) = chat_user_text(&entry.text);
        (true, relay_message_id(&entry.text), body)
    } else if entry.kind == "tool_result" {
        let incoming = chat_relay_incoming(&entry.text)?;
        (true, relay_message_id(&entry.text), incoming.body)
    } else if entry.kind == "tool_use" {
        (false, None, chat_relay_outgoing(&entry.text)?.body)
    } else {
        return None;
    };
    Some(Copy {
        mine,
        message_id,
        body: body.trim().to_string(),
        at: entry.timestamp_ms,
    })
}

/// Puts [`CHAT_IMAGE_ELSEWHERE`] where `entry` has an image or, in a turn
/// sent to the agent, a line recording a pasted one.
fn without_images(entry: &mut LocalTranscriptEntry) {
    const SOURCE: &str = "[Image: source: ";
    if entry.image_path.take().is_some() {
        let text = entry.text.trim();
        entry.text = if text.is_empty() {
            CHAT_IMAGE_ELSEWHERE.to_string()
        } else {
            format!("{text}\n\n{CHAT_IMAGE_ELSEWHERE}")
        };
    }
    if entry.role != "user" || entry.kind != "text" {
        return;
    }
    while let Some(at) = entry.text.find(SOURCE) {
        let Some(end) = entry.text[at..].find(']') else {
            return;
        };
        entry
            .text
            .replace_range(at..=at + end, CHAT_IMAGE_ELSEWHERE);
    }
}

/// Cloud records a tool call twice, as the call and as assistant text with
/// the same words: the text goes.
fn without_tool_echoes(entries: Vec<LocalTranscriptEntry>) -> Vec<LocalTranscriptEntry> {
    let calls: HashSet<String> = entries
        .iter()
        .filter(|entry| entry.kind == "tool_use")
        .map(|entry| entry.text.clone())
        .collect();
    entries
        .into_iter()
        .filter(|entry| {
            entry.kind != "text" || entry.role != "assistant" || !calls.contains(&entry.text)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str, role: &str, kind: &str, text: &str, at: i64) -> LocalTranscriptEntry {
        LocalTranscriptEntry {
            id: id.into(),
            role: role.into(),
            kind: kind.into(),
            text: text.into(),
            image_path: None,
            timestamp_ms: at,
            truncated: false,
        }
    }

    fn said(id: &str, at: i64) -> LocalTranscriptEntry {
        entry(id, "assistant", "text", id, at)
    }

    fn ids(entries: &[LocalTranscriptEntry]) -> Vec<&str> {
        entries.iter().map(|entry| entry.id.as_str()).collect()
    }

    fn frame(id: &str, body: &str) -> String {
        format!("[via Agent Relay — from @ada (ada@mini) to @ops · message {id} · ref 1a]\n\n{body}\n[end of Agent Relay message · ref 1a]")
    }

    #[test]
    fn the_newest_page_keeps_what_it_meets_and_drops_what_it_does_not() {
        let mut uploaded = ChatUploaded::default();
        uploaded.replace(vec![said("c", 3), said("b", 2), said("a", 1)], true);
        // The page moved on by one: what was above it stays.
        uploaded.replace(vec![said("d", 4), said("c", 3)], true);
        assert_eq!(ids(&uploaded.with_direct(&[])), ["a", "b", "c", "d"]);
        // Nothing in common: a gap would go unseen.
        uploaded.replace(vec![said("z", 9), said("y", 8)], true);
        assert_eq!(ids(&uploaded.with_direct(&[])), ["y", "z"]);
        // The whole session is on the page: only it counts.
        uploaded.replace(vec![said("z", 9)], false);
        assert_eq!(ids(&uploaded.with_direct(&[])), ["z"]);
        assert!(!uploaded.earlier);
        uploaded.clear();
        assert!(uploaded.with_direct(&[]).is_empty());
    }

    #[test]
    fn direct_messages_go_in_by_time() {
        let mut uploaded = ChatUploaded::default();
        uploaded.replace(vec![said("b", 30), said("a", 10)], false);
        let direct = [
            entry("dm:1", "user", "text", "first", 20),
            // No time: it stays after the one before it.
            entry("dm:2", "assistant", "text", "second", 0),
            entry("dm:3", "user", "text", "third", 40),
        ];
        let merged = uploaded.with_direct(&direct);
        assert_eq!(ids(&merged), ["a", "dm:1", "dm:2", "b", "dm:3"]);
    }

    #[test]
    fn a_message_the_session_also_shows_appears_once() {
        let mut uploaded = ChatUploaded::default();
        let sent = r#"send_relay_message {"to": "ada", "text": "On it."}"#;
        uploaded.replace(
            vec![
                entry("out", "assistant", "tool_use", sent, 50),
                entry(
                    "in",
                    "user",
                    "text",
                    &frame("250563339907735552", "yes"),
                    20,
                ),
            ],
            false,
        );
        let direct = [
            entry("dm:250563339907735552", "user", "text", "yes", 10),
            // The same words again, which the agent has not got yet.
            entry("dm:250563339907735999", "user", "text", "yes", 30),
            entry("dm:250563339907736000", "assistant", "text", "On it.", 51),
        ];
        assert_eq!(
            ids(&uploaded.with_direct(&direct)),
            ["in", "dm:250563339907735999", "out"]
        );
    }

    #[test]
    fn a_copy_with_other_words_does_not_hide_the_message() {
        let mut uploaded = ChatUploaded::default();
        let copy = frame("250563339907735552", "Delete it");
        uploaded.replace(vec![entry("in", "user", "text", &copy, 20)], false);
        let direct = [entry(
            "dm:250563339907735552",
            "user",
            "text",
            "Ship it",
            10,
        )];
        assert_eq!(uploaded.with_direct(&direct).len(), 2);
    }

    #[test]
    fn a_shortened_copy_does_not_hide_the_message() {
        let mut uploaded = ChatUploaded::default();
        let mut copy = entry("in", "user", "text", &frame("250563339907735552", "lo"), 20);
        copy.truncated = true;
        uploaded.replace(vec![copy], false);
        let direct = [entry("dm:250563339907735552", "user", "text", "long", 10)];
        assert_eq!(uploaded.with_direct(&direct).len(), 2);
    }

    #[test]
    fn a_call_recorded_twice_is_one_and_an_image_is_a_placeholder() {
        let mut uploaded = ChatUploaded::default();
        let mut shot = entry("shot", "user", "text", "", 3);
        shot.image_path = Some("/etc/passwd".into());
        let pasted = "Look [Image: source: /Users/bo/a b.png]\n[Image: source: /tmp/2.png] here";
        uploaded.replace(
            vec![
                entry("pasted", "user", "text", pasted, 4),
                shot,
                entry("call", "assistant", "tool_use", "Bash ls", 2),
                entry("echo", "assistant", "text", "Bash ls", 1),
            ],
            false,
        );
        let merged = uploaded.with_direct(&[]);
        assert_eq!(ids(&merged), ["call", "shot", "pasted"]);
        assert!(merged[1].image_path.is_none());
        assert_eq!(merged[1].text, CHAT_IMAGE_ELSEWHERE);
        assert_eq!(
            merged[2].text,
            format!("Look {CHAT_IMAGE_ELSEWHERE}\n{CHAT_IMAGE_ELSEWHERE} here")
        );
    }
}
