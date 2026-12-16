//! Where a conversation's entries come from: a session's transcript on
//! this computer (or a headless spawned agent's own output), and for an
//! agent elsewhere your direct messages with it, as on macOS.

use super::super::app::App;
use crate::models::{ChatAgent, ChatPlace, SpawnHandover};
use agent_relay_node::relay::contract::directory::HistoryParams;
use agent_relay_node::relay::contract::method;
use agent_relay_node::relay::contract::transcript::{
    LocalTranscriptCursor, LocalTranscriptEntry, LocalTranscriptPage, LocalTranscriptParams,
};
use agent_relay_node::relay::messaging::DirectMessage;

/// The id prefix of a direct message's entry, telling it from a
/// transcript's.
pub(super) const DIRECT: &str = "dm:";

/// A direct message as a conversation entry: yours as the person's turn,
/// the agent's as its reply.
fn direct_entry(message: &DirectMessage) -> LocalTranscriptEntry {
    LocalTranscriptEntry {
        id: format!("{DIRECT}{}", message.id),
        role: if message.mine { "user" } else { "assistant" }.into(),
        kind: "text".into(),
        text: message.text.clone(),
        image_path: None,
        timestamp_ms: message
            .created_at
            .as_deref()
            .and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok())
            .map_or(0, |at| at.timestamp_millis()),
        truncated: false,
    }
}

/// Where a read of `agent`'s conversation comes from: a headless spawned
/// agent's own output, the session's transcript, or, for an agent
/// elsewhere, your direct messages with it.
pub(super) fn read_page(
    app: &App,
    agent: &ChatAgent,
    cursor: Option<LocalTranscriptCursor>,
    following: bool,
    done: impl FnOnce(&App, Result<LocalTranscriptPage, crate::bridge::CoreError>) + 'static,
) {
    let (row, session) = match &agent.place {
        ChatPlace::Local { row, session } => (row, Some(session)),
        ChatPlace::History(row) => (row, None),
        ChatPlace::Elsewhere(_) => {
            // Your direct messages with it, not its session's transcript:
            // that is on another computer.
            read_direct(app, agent.address().unwrap_or_else(|| agent.name()), done);
            return;
        }
    };
    let params = LocalTranscriptParams {
        source: row.source().into(),
        session_id: row.session_id(),
        cursor,
        following,
    };
    app.transcript_page(SpawnHandover::transcript_agent(session), params, done);
}

/// Your direct messages with an agent elsewhere, as its conversation.
fn read_direct(
    app: &App,
    endpoint: String,
    done: impl FnOnce(&App, Result<LocalTranscriptPage, crate::bridge::CoreError>) + 'static,
) {
    let generation = app.with_chat(|page| page.thread.generation.get());
    app.view_call::<method::MessagesHistory>(
        HistoryParams {
            endpoint,
            before: None,
            expect: None,
        },
        move |app, result| {
            done(
                app,
                result.map(|history| LocalTranscriptPage {
                    entries: app
                        .with_chat(|page| {
                            if Some(page.thread.generation.get()) != generation {
                                return Vec::new();
                            }
                            page.thread
                                .replies
                                .borrow_mut()
                                .update(history.messages)
                                .iter()
                                .map(direct_entry)
                                .collect()
                        })
                        .unwrap_or_default(),
                    next_cursor: None,
                    follow_cursor: None,
                }),
            )
        },
    );
}

/// The source a conversation's entries are drawn for: the session's, or
/// for an agent elsewhere its name, which its replies are marked with.
pub(super) fn entry_source(agent: &ChatAgent) -> String {
    match &agent.place {
        ChatPlace::Local { row, .. } | ChatPlace::History(row) => row.source().to_string(),
        ChatPlace::Elsewhere(remote) => remote.name.clone(),
    }
}
