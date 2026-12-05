//! Questions whose answer the app reads as Skip writes it, so a call starts
//! speaking with the first sentence: `ask_stream` asks and names the
//! question, `ask_read` waits for more of its answer, and `ask_cancel` stops
//! it. Kept in memory only, at most [`OPEN`] at once; a question nobody read
//! for [`IDLE`] is stopped, and one is forgotten once its whole answer (or
//! why there is none) was read. A stopped question can no longer be read,
//! but keeps its place among the [`OPEN`] until its request to Cloud has
//! stopped too, so stopping and asking again never has more requests open.

use super::*;
use crate::cloud_chat::stream::Progress;
use crate::cloud_chat::ChatReply;
use agent_relay_node::relay::contract::Done;
use agent_relay_node::relay::store::random_uuid;
use std::collections::HashMap;
use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::watch;

/// Questions open at once.
pub const OPEN: usize = 4;
/// A question nobody read for this long is stopped.
pub const IDLE: Duration = Duration::from_secs(60);
/// How long one read waits for more of the answer.
pub const READ_WAIT: Duration = Duration::from_secs(10);

#[derive(Clone, Default)]
struct Snapshot {
    seq: u32,
    text: String,
    tool: Option<String>,
    end: Option<Result<SkipAnswer, RpcError>>,
}

struct Question {
    state: watch::Sender<Snapshot>,
    cancel: Arc<AtomicBool>,
    read: Mutex<Instant>,
}

impl Question {
    fn touch(&self) {
        *self.read.lock().unwrap_or_else(|p| p.into_inner()) = Instant::now();
    }

    fn idle(&self, now: Instant) -> bool {
        now.duration_since(*self.read.lock().unwrap_or_else(|p| p.into_inner())) >= IDLE
    }

    fn stopped(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    fn ended(&self) -> bool {
        self.state.borrow().end.is_some()
    }

    /// Stops it. Whether it can be forgotten now: its request has stopped.
    fn stop(&self) -> bool {
        self.cancel.store(true, Ordering::SeqCst);
        self.ended()
    }
}

static QUESTIONS: LazyLock<Mutex<HashMap<String, Arc<Question>>>> =
    LazyLock::new(Default::default);

fn questions() -> std::sync::MutexGuard<'static, HashMap<String, Arc<Question>>> {
    QUESTIONS.lock().unwrap_or_else(|p| p.into_inner())
}

/// Stops every question nobody read for [`IDLE`], and forgets those whose
/// request has stopped.
fn sweep() {
    sweep_at(Instant::now());
}

/// [`sweep`] as of `now`.
fn sweep_at(now: Instant) {
    questions().retain(|_, question| {
        if question.stopped() {
            return !question.ended();
        }
        !(question.idle(now) && question.stop())
    });
}

fn gone() -> RpcError {
    RpcError::new(
        ErrorKind::NotFound,
        "That answer from Skip is no longer here. Ask again.",
    )
}

impl SkipPanel {
    /// Asks Skip `params` and names the question for `ask_read`.
    pub(crate) fn ask_stream(
        &self,
        core: &Arc<Core>,
        params: &SkipAskParams,
    ) -> Result<SkipAskStream, RpcError> {
        let turns = self.turns_for(params)?;
        let core = core.clone();
        let spoken = params.spoken;
        open(move |cancel, progress| async move {
            crate::cloud_chat::ask_streaming(&core, turns, spoken, cancel, progress).await
        })
    }
}

/// Starts `ask`, told of its progress, as a named question.
pub(crate) fn open<F, A>(ask: F) -> Result<SkipAskStream, RpcError>
where
    F: FnOnce(Arc<AtomicBool>, Arc<dyn Fn(Progress) + Send + Sync>) -> A,
    A: Future<Output = Result<ChatReply, RpcError>> + Send + 'static,
{
    sweep();
    let question = Arc::new(Question {
        state: watch::channel(Snapshot::default()).0,
        cancel: Arc::new(AtomicBool::new(false)),
        read: Mutex::new(Instant::now()),
    });
    let id = random_uuid();
    {
        let mut open = questions();
        if open.len() >= OPEN {
            return Err(RpcError::new(
                ErrorKind::Busy,
                "Skip is still answering other questions. Try again in a moment.",
            ));
        }
        open.insert(id.clone(), question.clone());
    }
    let told = question.clone();
    let progress: Arc<dyn Fn(Progress) + Send + Sync> = Arc::new(move |progress| {
        told.state.send_modify(|state| {
            state.seq += 1;
            match progress {
                Progress::Tool(tool) => state.tool = Some(tool),
                Progress::Text(text) => state.text.push_str(&text),
            }
        })
    });
    let asked = ask(question.cancel.clone(), progress);
    let named = id.clone();
    tokio::spawn(async move {
        let end = asked.await.map(|reply| answer_of(&reply.message));
        question.state.send_modify(|state| state.end = Some(end));
        // Stopped while it was asked: its place is free now its request is.
        if question.stopped() {
            questions().remove(&named);
        }
    });
    Ok(SkipAskStream { id })
}

/// The answer so far, once there is more of it than `params.seen` or the
/// answer is whole, or after [`READ_WAIT`] as it is.
pub(crate) async fn read(params: &SkipAskReadParams) -> Result<SkipAskProgress, RpcError> {
    sweep();
    let question = questions()
        .get(&params.id)
        .filter(|question| !question.stopped())
        .cloned()
        .ok_or_else(gone)?;
    question.touch();
    let seen = params.seen;
    let mut changes = question.state.subscribe();
    let _ = tokio::time::timeout(
        READ_WAIT,
        changes.wait_for(|state| state.seq > seen || state.end.is_some()),
    )
    .await;
    question.touch();
    let state = question.state.borrow().clone();
    let answer = match state.end {
        Some(end) => {
            questions().remove(&params.id);
            Some(end?)
        }
        None => None,
    };
    Ok(SkipAskProgress {
        seq: state.seq,
        text: state.text,
        tool: state.tool,
        answer,
    })
}

/// Stops the question, if it is still open. It is forgotten once its
/// request to Cloud has stopped.
pub(crate) fn cancel(params: &SkipAskCancelParams) -> Done {
    let mut open = questions();
    if open.get(&params.id).is_some_and(|question| question.stop()) {
        open.remove(&params.id);
    }
    Done {}
}

#[cfg(test)]
pub(crate) fn open_count() -> usize {
    questions().len()
}

#[cfg(test)]
mod tests;
