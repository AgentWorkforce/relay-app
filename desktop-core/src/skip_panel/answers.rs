//! Questions whose answer the app reads as Skip writes it, so a call starts
//! speaking with the first sentence: `ask_stream` asks and names the
//! question, `ask_read` waits for more of its answer, and `ask_cancel` stops
//! it, ending the provider's run and everything it started. A question
//! belongs to the bridge connection that asked it (the app's): another
//! connection can neither read nor stop it, and it stops when its
//! connection closes, as it does when the app quits or the person's account
//! changes (each account has a core of its own). Kept in memory
//! only, at most [`OPEN`] at once; a question nobody read for [`IDLE`] is
//! stopped, and one is forgotten once its whole answer (or why there is
//! none) was read. A stopped question can no longer be read, but keeps its
//! place among the [`OPEN`] until its run has ended too, so stopping and
//! asking again never has more runs open.

use super::*;
use super::local::Progress;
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

/// Who asked a question: the core (by its account, one per core) and its
/// bridge connection, none for the core's own calls. Connection ids are
/// unique within one core only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Owner {
    pub(crate) core: usize,
    pub(crate) connection: Option<u64>,
}

struct Question {
    owner: Owner,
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

    /// Stops it. Whether it can be forgotten now: its run has ended.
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
/// run has ended.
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
        "That answer from the Orchestrator is no longer here. Ask again.",
    )
}

impl SkipPanel {
    /// Asks Skip `params` for `owner`'s connection and names the question
    /// for `ask_read`.
    pub(crate) async fn ask_stream(
        &self,
        owner: Owner,
        params: &SkipAskParams,
    ) -> Result<SkipAskStream, RpcError> {
        let turns = self.turns_for(params)?;
        let status = self.provider().await?;
        let local = self.local.clone();
        open(owner, move |cancel, progress| async move {
            local.ask(&status, &turns, &cancel, &*progress).await
        })
    }
}

/// Starts `ask`, told of its progress, as a question named for `owner`.
pub(crate) fn open<F, A>(owner: Owner, ask: F) -> Result<SkipAskStream, RpcError>
where
    F: FnOnce(Arc<AtomicBool>, Arc<dyn Fn(Progress) + Send + Sync>) -> A,
    A: Future<Output = Result<String, RpcError>> + Send + 'static,
{
    sweep();
    let question = Arc::new(Question {
        owner,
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
                "The Orchestrator is still answering other questions. Try again in a moment.",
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
        let end = asked.await.map(|reply| answer_of(&reply));
        question.state.send_modify(|state| state.end = Some(end));
        // Stopped while it was asked: its place is free now its run is.
        if question.stopped() {
            questions().remove(&named);
        }
    });
    Ok(SkipAskStream { id })
}

/// The answer so far, once there is more of it than `params.seen` or the
/// answer is whole, or after [`READ_WAIT`] as it is.
pub(crate) async fn read(
    owner: Owner,
    params: &SkipAskReadParams,
) -> Result<SkipAskProgress, RpcError> {
    sweep();
    let question = questions()
        .get(&params.id)
        .filter(|question| question.owner == owner && !question.stopped())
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

/// Stops the question, if it is still open. It is forgotten once its run
/// has ended.
pub(crate) fn cancel(owner: Owner, params: &SkipAskCancelParams) -> Done {
    let mut open = questions();
    if open
        .get(&params.id)
        .is_some_and(|question| question.owner == owner && question.stop())
    {
        open.remove(&params.id);
    }
    Done {}
}

/// A bridge connection closed: every question it asked is stopped, and
/// forgotten once its run has ended.
pub(crate) fn connection_closed(closed: Owner) {
    if closed.connection.is_none() {
        return;
    }
    questions().retain(|_, question| question.owner != closed || !question.stop());
}

#[cfg(test)]
pub(crate) fn open_count() -> usize {
    questions().len()
}

#[cfg(test)]
pub(crate) mod tests;
