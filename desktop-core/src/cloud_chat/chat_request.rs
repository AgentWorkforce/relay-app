//! Skip chat's request, with the briefing about this computer, for
//! `chat.send`. The Skip panel does not use it: it asks the person's own
//! Claude Code or Codex (`crate::skip_panel::local`).

use super::*;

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
