//! The explicitly uploaded Chat copy. No provider login or upload policy is changed.
use super::LocalSessionRow;
use crate::contract::{account::UploadShareStatus, cloud_transcript::CloudTranscriptPage};
use agent_relay_node::relay::{contract::transcript::LocalTranscriptEntry, store::SessionKind};
use std::collections::{HashMap, HashSet};

pub const UPLOADED_CHAT_ACTION: &str = "Read uploaded copy";
pub const UPLOADED_CHAT_LOCAL_ACTION: &str = "Read local transcript";
pub const UPLOADED_CHAT_TITLE: &str = "Uploaded copy from Agent Relay";
pub const UPLOADED_CHAT_DETAIL: &str =
    "Newer changes appear after upload. This is the shared copy, not a fresh read from Claude.";
pub const UPLOADED_CHAT_EMPTY: &str =
    "No uploaded transcript is available yet. Refresh after this chat finishes uploading.";
pub const UPLOADED_CHAT_SCOPE_CHANGED: &str =
    "Your account or workspace changed. Reopen this session to read its uploaded copy.";

pub fn uploaded_chat_id(row: &LocalSessionRow) -> Option<&str> {
    let upload = row.upload.as_ref()?;
    if upload.source != "claude"
        || !upload.included
        || upload.status != UploadShareStatus::Uploaded
        || upload.originator.as_deref() != Some("claude-desktop")
    {
        return None;
    }
    let body = upload.session_id.strip_prefix("cse_")?;
    if !(16..=128).contains(&body.len()) || !body.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return None;
    }
    if let Some(relay) = &row.relay {
        if relay.target.kind != SessionKind::ClaudeCloud
            || relay.target.id != upload.session_id
            || relay
                .registration
                .as_ref()
                .is_some_and(|registration| registration.spawn.is_some())
        {
            return None;
        }
    }
    Some(&upload.session_id)
}

#[derive(Default)]
pub struct UploadedChatPages {
    pub entries: Vec<LocalTranscriptEntry>,
    pub cursor: Option<String>,
    pub complete: bool,
    cursors: HashSet<String>,
    pages: usize,
}
impl UploadedChatPages {
    pub fn append(&mut self, page: CloudTranscriptPage) -> Result<(), &'static str> {
        if self.pages >= 200 {
            return Err(
                "The uploaded transcript reached its page limit. The displayed copy is incomplete.",
            );
        }
        if self.entries.len() + page.entries.len() > 10_000
            || self
                .entries
                .iter()
                .chain(&page.entries)
                .map(|e| e.text.len())
                .sum::<usize>()
                > 16 * 1024 * 1024
        {
            return Err(
                "The uploaded transcript reached its size limit. The displayed copy is incomplete.",
            );
        }
        if page
            .next_cursor
            .as_ref()
            .is_some_and(|cursor| !self.cursors.insert(cursor.clone()))
        {
            return Err(
                "The uploaded transcript stopped advancing. The displayed copy is incomplete.",
            );
        }
        let mut known: HashMap<_, _> = self
            .entries
            .iter()
            .map(|entry| (entry.id.clone(), entry.clone()))
            .collect();
        let mut older = Vec::new();
        for entry in page.entries.into_iter().rev() {
            if let Some(previous) = known.get(&entry.id) {
                if previous != &entry {
                    return Err("The uploaded transcript changed while it was being read. Refresh this session.");
                }
            } else {
                known.insert(entry.id.clone(), entry.clone());
                older.push(entry);
            }
        }
        older.append(&mut self.entries);
        self.entries = older;
        self.cursor = page.next_cursor;
        self.complete = self.cursor.is_none();
        self.pages += 1;
        Ok(())
    }
}
#[cfg(test)]
mod tests;
