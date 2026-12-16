//! Skip chat's request, with the briefing about this computer, for
//! `chat.send`. Only the explicit workspace conversation uses this path.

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
        let mut agents = self
            .core
            .store
            .read(|store| agent_context(&sessions, &store.registrations, store.cloud.as_ref()));
        // Never send names or project paths from unregistered sessions or other
        // workspaces. The server can find shared history through its own reader.
        agents.retain(|a| {
            a.status != "not addressable"
                && a.id.encode_utf16().count() <= 512
                && !a.name.trim().is_empty()
                && a.name.encode_utf16().count() <= 512
                && a.project
                    .as_ref()
                    .is_none_or(|v| v.encode_utf16().count() <= 2048)
        });
        let mut seen = HashSet::new();
        agents.retain(|a| seen.insert(a.id.clone()));
        // Prefer named targets in busy workspaces before applying the roster cap.
        let question = messages
            .last()
            .map(|t| t.content.to_lowercase())
            .unwrap_or_default();
        agents.sort_by_key(|a| !question.contains(&a.name.to_lowercase()));
        let projects = load::<SavedProjects>(&self.projects)
            .map(|saved| project_context(&saved.report, &agents))
            .unwrap_or_default();
        let mut body = chat_body(&self.timezone(), messages, &agents, &projects);
        // Control admits 128 KiB, including JSON escaping. Keep the newest
        // question and requested recipients ahead of older context.
        while serde_json::to_vec(&body).is_ok_and(|b| b.len() > 120_000) {
            if !trim_context(&mut body) {
                break;
            }
        }
        body
    }
}

/// Drop one optional piece of context, keeping the current question intact.
fn trim_context(body: &mut Value) -> bool {
    let Some(fields) = body.as_object_mut() else {
        return false;
    };
    if fields.remove("projects").is_some() {
        return true;
    }
    if let Some(turns) = fields.get_mut("messages").and_then(Value::as_array_mut) {
        if turns.len() > 1 {
            turns.drain(..(turns.len() - 1).min(2));
            return true;
        }
    }
    fields
        .get_mut("agents")
        .and_then(Value::as_array_mut)
        .and_then(Vec::pop)
        .is_some()
}
