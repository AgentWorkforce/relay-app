//! Skip chat's request, with the briefing about this computer, for
//! `chat.send` and for the Skip panel's page questions (`ask_once`, and
//! `ask_streaming` for a call, read as Skip writes it).

use super::*;
use stream::{OnProgress, StreamError};
use std::sync::atomic::AtomicBool;

pub(crate) mod stream;

impl Chat {
    /// Posts `messages` to Skip chat with the sessions here, their
    /// registrations and the saved project view.
    pub(super) async fn post(&self, messages: &[ChatTurn]) -> Result<Value, CloudError> {
        let body = self.body(messages).await;
        self.core
            .plugins
            .cloud
            .request("POST", self.path("chat"), Some(body))
            .await
    }

    /// `POST skip/chat`'s body for `messages`, with what Skip is told about
    /// this computer.
    pub(super) async fn body(&self, messages: &[ChatTurn]) -> Value {
        let sessions = self.sessions().await;
        let agents = self
            .core
            .store
            .read(|store| agent_context(&sessions, &store.registrations, store.cloud.as_ref()));
        let projects = load::<SavedProjects>(&self.projects)
            .map(|saved| project_context(&saved.report, &agents))
            .unwrap_or_default();
        chat_body(&self.timezone(), messages, &agents, &projects)
    }
}

/// One question to Skip with `turns` (`(role, content)`, oldest first) as
/// the whole conversation, with the same briefing about this computer that
/// `chat.send` gives. Nothing is saved, and the saved conversation is
/// neither read nor changed: the Skip panel's page questions use it.
pub(crate) async fn ask_once(
    core: &Arc<Core>,
    turns: Vec<(String, String)>,
) -> Result<ChatReply, RpcError> {
    let chat = chat(core)?;
    detached(async move {
        let messages: Vec<ChatTurn> = turns
            .into_iter()
            .map(|(role, content)| ChatTurn::new(&role, content))
            .collect();
        let answer = chat.post(&messages).await.map_err(cloud_error)?;
        serde_json::from_value(answer).map_err(|_| unreadable())
    })
    .await
}

/// [`ask_once`], with the answer read as Skip writes it: `progress` is told
/// of each tool Skip runs and each part of the answer, until the whole
/// answer returns. Setting `cancel` stops reading it. `spoken`: asked on a
/// call, which Cloud answers without looking anything up first, or with a
/// short line said before it does (`X-Skip-Spoken`).
pub(crate) async fn ask_streaming(
    core: &Arc<Core>,
    turns: Vec<(String, String)>,
    spoken: bool,
    cancel: Arc<AtomicBool>,
    progress: OnProgress,
) -> Result<ChatReply, RpcError> {
    let chat = chat(core)?;
    detached(async move {
        let messages: Vec<ChatTurn> = turns
            .into_iter()
            .map(|(role, content)| ChatTurn::new(&role, content))
            .collect();
        let answer = chat
            .post_streaming(&messages, spoken, cancel, progress)
            .await
            .map_err(|error| match error {
                StreamError::Cloud(error) => cloud_error(error),
                StreamError::Cancelled => {
                    RpcError::new(ErrorKind::Conflict, "The question was stopped.")
                }
            })?;
        serde_json::from_value(answer).map_err(|_| unreadable())
    })
    .await
}
