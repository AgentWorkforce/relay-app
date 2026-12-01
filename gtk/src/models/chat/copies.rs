//! Telling a copy of a message from the message itself. The session's
//! transcript and the core's own record of the same turn arrive under
//! different ids, seconds apart, and Cloud can hold the same line twice.

use std::collections::HashMap;

/// How far apart two lines of the same role and text can be and still be
/// one message recorded twice.
const SAME_TURN_MS: i64 = 10_000;
/// How far the core's own record of a turn (an id with a content hash) can
/// lag the transcript's line: most of a turn.
const RECORD_LAG_MS: i64 = 600_000;

/// One text drawn: when it was written, whether it was the core's record,
/// whether another text was drawn after it, and whether a line of the
/// other kind (transcript line or record) was matched with it.
#[derive(Clone, Copy, Debug)]
struct Drawn {
    at: i64,
    record: bool,
    interrupted: bool,
    paired: bool,
}

/// The texts drawn in a conversation, by role and text: each time it was
/// drawn, oldest first.
#[derive(Debug, Default)]
pub struct ChatCopies {
    drawn: HashMap<String, Vec<Drawn>>,
}

impl ChatCopies {
    /// Whether the `role` text `text` written at `at_ms` (the core's record
    /// when `record`) is a copy of one already drawn. Two lines of the same
    /// kind are one message only with nothing else said between them. The
    /// core's record matches one transcript line of its text, across the
    /// agent's reply, and each line matches one record: the same words said
    /// again are another message, with a record of their own.
    pub fn copied(&mut self, role: &str, text: &str, at_ms: i64, record: bool) -> bool {
        let key = format!("{role}|{}", text.trim());
        let seen = self.drawn.entry(key.clone()).or_default();
        seen.retain(|drawn| (at_ms - drawn.at).abs() <= RECORD_LAG_MS);
        let match_of_other_kind = seen
            .iter_mut()
            .find(|drawn| drawn.record != record && !drawn.paired);
        if let Some(drawn) = match_of_other_kind {
            drawn.paired = true;
            return true;
        }
        let repeat = seen.iter_mut().rev().find(|drawn| drawn.record == record);
        if let Some(drawn) = repeat {
            if !drawn.interrupted && (at_ms - drawn.at).abs() <= SAME_TURN_MS {
                drawn.at = at_ms;
                return true;
            }
        }
        seen.push(Drawn {
            at: at_ms,
            record,
            interrupted: false,
            paired: false,
        });
        for (other, drawn) in &mut self.drawn {
            if *other != key {
                for drawn in drawn {
                    drawn.interrupted = true;
                }
            }
        }
        false
    }

    /// Forgets every text, as when a conversation is drawn afresh.
    pub fn clear(&mut self) {
        self.drawn.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_line_twice_is_one_message() {
        let mut copies = ChatCopies::default();
        assert!(!copies.copied("user", "ping", 0, false));
        assert!(copies.copied("user", "ping ", 81, false));
        // Long after, it is another message.
        assert!(!copies.copied("user", "ping", 60_000, false));
    }

    #[test]
    fn a_reply_between_makes_the_same_words_another_message() {
        let mut copies = ChatCopies::default();
        assert!(!copies.copied("user", "yes", 0, false));
        assert!(!copies.copied("assistant", "Done", 3_000, false));
        assert!(!copies.copied("user", "yes", 6_000, false));
    }

    #[test]
    fn the_cores_record_matches_its_line_across_the_reply() {
        let mut copies = ChatCopies::default();
        assert!(!copies.copied("user", "fix it", 0, false));
        assert!(!copies.copied("assistant", "Fixed.", 90_000, false));
        assert!(copies.copied("user", "fix it", 120_000, true));
    }

    #[test]
    fn the_same_words_again_after_a_record_are_another_message() {
        let mut copies = ChatCopies::default();
        assert!(!copies.copied("user", "yes", 0, false));
        // The core's record of it arrives: one message.
        assert!(copies.copied("user", "yes", 2_000, true));
        assert!(!copies.copied("assistant", "Done", 30_000, false));
        // Said again: shown, and its own record matches it.
        assert!(!copies.copied("user", "yes", 60_000, false));
        assert!(copies.copied("user", "yes", 61_000, true));
    }

    #[test]
    fn records_late_for_two_messages_match_one_each() {
        let mut copies = ChatCopies::default();
        assert!(!copies.copied("user", "yes", 0, false));
        assert!(!copies.copied("assistant", "Done", 30_000, false));
        assert!(!copies.copied("user", "yes", 60_000, false));
        assert!(copies.copied("user", "yes", 65_000, true));
        assert!(copies.copied("user", "yes", 66_000, true));
        // A third record has no line left to match.
        assert!(!copies.copied("user", "yes", 67_000, true));
    }
}
