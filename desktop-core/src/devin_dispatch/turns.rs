//! Foreground work for one owned ACP child, independent of socket authority.
//! The dispatcher admits Relay work only while idle; user prompts retain their
//! order while a turn is active. Cancellation fences old replies before another
//! turn can start. No permission choice or delivery receipt is inferred here.

use std::collections::{BTreeMap, VecDeque};

const MAX_PROMPTS: usize = 256;
const MAX_WAITING: usize = 16;
// Serialized ACP params include JSON escaping of up to 512 KiB rendered text.
const MAX_TEXT: usize = 4 * 1024 * 1024;
const MAX_RETAINED: usize = 8 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    Human,
    Relay(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prompt {
    pub serial: u64,
    pub origin: Origin,
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Foreground {
    Idle,
    Running,
    RequiresAction,
    Cancelling,
    Closed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Admission {
    Start(Prompt),
    Queued(u64),
    Existing(u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    Busy,
    Closed,
    Full,
    Invalid,
    KeyReused,
    Stale,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Completion {
    pub finished: Prompt,
    pub next: Option<Prompt>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cancellation {
    pub active: Option<u64>,
    pub queued: Vec<Prompt>,
    pub decisions: Vec<String>,
}

#[derive(Default)]
pub struct Turns {
    serial: u64,
    active: Option<Prompt>,
    waiting: VecDeque<Prompt>,
    // Retain idempotency keys throughout the live session. Never silently
    // evict a key to make room: an old retry must not become another turn.
    keys: BTreeMap<String, Prompt>,
    decisions: BTreeMap<String, u64>,
    cancelling: bool,
    closed: bool,
    retained_bytes: usize,
    active_bytes: usize,
}

impl Turns {
    pub fn foreground(&self) -> Foreground {
        if self.closed {
            Foreground::Closed
        } else if self.cancelling {
            Foreground::Cancelling
        } else if self.active.is_none() {
            Foreground::Idle
        } else if !self.decisions.is_empty() {
            Foreground::RequiresAction
        } else {
            Foreground::Running
        }
    }

    pub fn active(&self) -> Option<&Prompt> {
        self.active.as_ref()
    }

    /// `key` is scoped to this invocation's native session. ACP key spelling
    /// is validated here even when a caller previously validated JSON.
    pub fn admit(
        &mut self,
        origin: Origin,
        text: String,
        key: Option<&str>,
    ) -> Result<Admission, Refusal> {
        if self.closed {
            return Err(Refusal::Closed);
        }
        if text.trim().is_empty()
            || text.len() > MAX_TEXT
            || key.is_some_and(|k| k.is_empty() || k.chars().count() > 255)
        {
            return Err(Refusal::Invalid);
        }
        if let Some(old) = key.and_then(|k| self.keys.get(k)) {
            return if old.text == text && old.origin == origin {
                Ok(Admission::Existing(old.serial))
            } else {
                Err(Refusal::KeyReused)
            };
        }
        // A Relay delivery stays with Core until the native session is ready;
        // it must not occupy a hidden queue behind a human/permission turn.
        if matches!(origin, Origin::Relay(_))
            && (self.active.is_some() || self.cancelling || !self.waiting.is_empty())
        {
            return Err(Refusal::Busy);
        }
        if self.waiting.len() >= MAX_WAITING
            || self.active_bytes.saturating_add(text.len()) > MAX_RETAINED
            || key.is_some_and(|_| {
                self.keys.len() >= MAX_PROMPTS
                    || self.retained_bytes.saturating_add(text.len()) > MAX_RETAINED
            })
        {
            return Err(Refusal::Full);
        }
        self.serial = self.serial.checked_add(1).ok_or(Refusal::Full)?;
        self.active_bytes += text.len();
        let prompt = Prompt {
            serial: self.serial,
            origin,
            text,
        };
        if let Some(key) = key {
            self.retained_bytes += prompt.text.len();
            self.keys.insert(key.into(), prompt.clone());
        }
        if self.active.is_none() && !self.cancelling {
            self.active = Some(prompt.clone());
            Ok(Admission::Start(prompt))
        } else {
            let serial = prompt.serial;
            self.waiting.push_back(prompt);
            Ok(Admission::Queued(serial))
        }
    }

    /// A permission request belongs to the currently correlated prompt. Its
    /// response is forwarded to the child unchanged by the protocol adapter.
    pub fn decision(&mut self, serial: u64, request: &str) -> Result<(), Refusal> {
        if self.cancelling || request.is_empty() || self.decisions.contains_key(request) {
            return Err(Refusal::Stale);
        }
        if self.active.as_ref().map(|p| p.serial) != Some(serial) {
            return Err(Refusal::Stale);
        }
        if self.decisions.len() >= MAX_WAITING {
            return Err(Refusal::Full);
        }
        self.decisions.insert(request.into(), serial);
        Ok(())
    }

    pub fn answer(&mut self, request: &str) -> Result<u64, Refusal> {
        let serial = self.decisions.remove(request).ok_or(Refusal::Stale)?;
        if self.cancelling || self.active.as_ref().map(|p| p.serial) != Some(serial) {
            return Err(Refusal::Stale);
        }
        Ok(serial)
    }

    /// Called only for a matching response on our owned child's connection.
    /// Unrelated/late responses cannot release a cancellation fence or wake
    /// the next queued prompt.
    pub fn finish(&mut self, serial: u64) -> Result<Completion, Refusal> {
        if self.active.as_ref().map(|p| p.serial) != Some(serial) {
            return Err(Refusal::Stale);
        }
        let finished = self.active.take().ok_or(Refusal::Stale)?;
        self.active_bytes = self.active_bytes.saturating_sub(finished.text.len());
        self.decisions.clear();
        self.cancelling = false;
        let next = if self.closed {
            None
        } else {
            self.waiting.pop_front()
        };
        self.active = next.clone();
        Ok(Completion { finished, next })
    }

    /// Stop cancels the current foreground and all work accepted before Stop.
    /// The adapter reports queued cancellations and dismisses decision UIs;
    /// accepted prompts are never silently replayed. A human prompt sent
    /// AFTER Stop can queue, but waits for the old child's correlated stop.
    pub fn cancel(&mut self) -> Cancellation {
        let active = self.active.as_ref().map(|p| p.serial);
        self.cancelling = active.is_some();
        let queued: Vec<_> = self.waiting.drain(..).collect();
        for prompt in &queued {
            self.active_bytes = self.active_bytes.saturating_sub(prompt.text.len());
        }
        Cancellation {
            active,
            queued,
            decisions: std::mem::take(&mut self.decisions).into_keys().collect(),
        }
    }

    pub fn close(&mut self) -> Cancellation {
        self.closed = true;
        self.cancel()
    }

    /// EOF never turns an unknown submitted Relay prompt into a retry. The
    /// caller persists that outcome in Core's exclusive claim journal.
    pub fn disconnected(&mut self) -> Cancellation {
        self.close()
    }
}

#[cfg(test)]
#[path = "turns_tests.rs"]
mod tests;
