//! Skip chat's request, with the briefing about this computer, for
//! `chat.send` and for the Skip panel's page questions (`ask_once`).

use super::*;

impl Chat {
    /// Posts `messages` to Skip chat with the sessions here, their
    /// registrations and the saved project view.
    pub(super) async fn post(&self, messages: &[ChatTurn]) -> Result<Value, CloudError> {
        let sessions = self.sessions().await;
        let agents = self
            .core
            .store
            .read(|store| agent_context(&sessions, &store.registrations, store.cloud.as_ref()));
        let projects = load::<SavedProjects>(&self.projects)
            .map(|saved| project_context(&saved.report, &agents))
            .unwrap_or_default();
        let body = chat_body(&self.timezone(), messages, &agents, &projects);
        self.core
            .plugins
            .cloud
            .request("POST", self.path("chat"), Some(body))
            .await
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
