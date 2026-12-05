//! Questions whose answer the app reads as Skip writes it, so a call starts
//! speaking with the first sentence: `ask_stream` asks and names the
//! question, `ask_read` waits for more of its answer, and `ask_cancel` stops
//! it. Kept in memory only, at most [`OPEN`] at once; a question nobody read
//! for [`IDLE`] is stopped and forgotten, and one is forgotten once its
//! whole answer (or why there is none) was read.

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
}

static QUESTIONS: LazyLock<Mutex<HashMap<String, Arc<Question>>>> =
    LazyLock::new(Default::default);

fn questions() -> std::sync::MutexGuard<'static, HashMap<String, Arc<Question>>> {
    QUESTIONS.lock().unwrap_or_else(|p| p.into_inner())
}

/// Stops and forgets every question nobody read for [`IDLE`].
fn sweep() {
    sweep_at(Instant::now());
}

/// [`sweep`] as of `now`.
fn sweep_at(now: Instant) {
    questions().retain(|_, question| {
        let idle = question.idle(now);
        if idle {
            question.cancel.store(true, Ordering::Relaxed);
        }
        !idle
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
        let page = params.page.text.clone();
        open_with(
            move |cancel, progress| async move {
                crate::cloud_chat::ask_streaming(&core, turns, spoken, cancel, progress).await
            },
            move |reply| shown_only(answer_of(reply), &page),
        )
    }
}

/// Starts `ask`, told of its progress, as a named question.
#[cfg(test)]
pub(crate) fn open<F, A>(ask: F) -> Result<SkipAskStream, RpcError>
where
    F: FnOnce(Arc<AtomicBool>, Arc<dyn Fn(Progress) + Send + Sync>) -> A,
    A: Future<Output = Result<ChatReply, RpcError>> + Send + 'static,
{
    open_with(ask, answer_of)
}

/// [`open`], with the whole answer read from Skip's reply by `finish`.
pub(crate) fn open_with<F, A, R>(ask: F, finish: R) -> Result<SkipAskStream, RpcError>
where
    F: FnOnce(Arc<AtomicBool>, Arc<dyn Fn(Progress) + Send + Sync>) -> A,
    A: Future<Output = Result<ChatReply, RpcError>> + Send + 'static,
    R: FnOnce(&str) -> SkipAnswer + Send + 'static,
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
    tokio::spawn(async move {
        let end = asked.await.map(|reply| finish(&reply.message));
        question.state.send_modify(|state| state.end = Some(end));
    });
    Ok(SkipAskStream { id })
}

/// The answer so far, once there is more of it than `params.seen` or the
/// answer is whole, or after [`READ_WAIT`] as it is.
pub(crate) async fn read(params: &SkipAskReadParams) -> Result<SkipAskProgress, RpcError> {
    sweep();
    let question = questions().get(&params.id).cloned().ok_or_else(gone)?;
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

/// Stops the question, if it is still open.
pub(crate) fn cancel(params: &SkipAskCancelParams) -> Done {
    if let Some(question) = questions().remove(&params.id) {
        question.cancel.store(true, Ordering::Relaxed);
    }
    Done {}
}

#[cfg(test)]
pub(crate) fn open_count() -> usize {
    questions().len()
}

#[cfg(test)]
mod tests;
