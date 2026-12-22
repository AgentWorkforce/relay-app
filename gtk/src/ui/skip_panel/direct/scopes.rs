//! The scopes chosen for a question: their context as the page text, and
//! the session index's evidence for them.
use super::super::context;
use crate::models::OrchestratorScope;
use crate::ui::app::App;
use crate::ui::shell::Shell;
use agent_relay_desktop_core::contract::method;

impl App {
    /// The chosen scopes, less any naming a session hidden since; a period
    /// or task has its context read again.
    pub(super) fn chosen_skip_scopes(&self, shell: &Shell) -> Vec<OrchestratorScope> {
        shell
            .skip
            .scopes
            .borrow()
            .iter()
            .filter(|scope| {
                !shell
                    .skip
                    .captured_session_keys
                    .borrow()
                    .get(&scope.reference)
                    .is_some_and(|keys| keys.iter().any(|key| self.session_hidden(key)))
            })
            .map(|scope| self.refreshed_skip_scope(shell, scope))
            .collect::<Vec<_>>()
    }

    /// One chosen scope, its period or task context captured again.
    fn refreshed_skip_scope(&self, shell: &Shell, scope: &OrchestratorScope) -> OrchestratorScope {
        if scope.kind == "Time" {
            // A period names no session: its text is read again so
            // a session hidden since is left out.
            let visible = context::visible_sessions(self);
            shell.skip.captured_context.borrow_mut().insert(
                scope.reference.clone(),
                crate::models::orchestrator_metadata(
                    &visible,
                    Some(&scope.title),
                    chrono::Utc::now(),
                ),
            );
            scope.clone()
        } else if scope.kind == "Task" {
            let (current, detail) = context::task_evidence(self, scope);
            shell
                .skip
                .captured_context
                .borrow_mut()
                .insert(current.reference.clone(), detail);
            current
        } else {
            scope.clone()
        }
    }

    /// Home's request for the session index's evidence, when the core
    /// offers it: the chosen period and sessions, what is hidden, and the
    /// tasks the app shows.
    pub(super) fn skip_evidence_params(
        &self,
        scopes: &[crate::models::OrchestratorScope],
    ) -> Option<agent_relay_desktop_core::contract::skip_panel::SkipEvidenceParams> {
        if !self.bridge().offers(method::SkipPanelEvidence::NAME) {
            return None;
        }
        let shell = self.shell()?;
        let captured: std::collections::HashMap<_, std::collections::BTreeSet<String>> = shell
            .skip
            .captured_session_keys
            .borrow()
            .iter()
            .map(|(reference, keys)| (reference.clone(), keys.iter().cloned().collect()))
            .collect();
        let hidden: std::collections::HashSet<String> =
            self.hidden_sessions().into_iter().collect();
        let titles: Vec<(String, String)> = context::visible_sessions(self)
            .iter()
            .map(|row| (row.key(), row.title().to_string()))
            .collect();
        let topics = match self.topics_source() {
            crate::models::TopicsSource::WorkGroups(groups) => groups,
            _ => Vec::new(),
        };
        let references = self.with_state(|state| {
            state
                .skip
                .thread()
                .map(|t| t.references.clone())
                .unwrap_or_default()
        });
        Some(crate::models::skip_evidence_params(
            scopes,
            &captured,
            &hidden,
            &titles,
            &topics,
            &references,
            chrono::Local::now(),
        ))
    }
}

/// The page text for chosen scopes: each one's kind, title, reference and
/// captured context.
pub(super) fn scoped_page_text(shell: &Shell, scopes: &[OrchestratorScope]) -> String {
    scopes
        .iter()
        .map(|scope| {
            format!(
                "{}: {}\nReference: {}\n{}",
                scope.kind,
                scope.title,
                scope.reference,
                shell
                    .skip
                    .captured_context
                    .borrow()
                    .get(&scope.reference)
                    .map(String::as_str)
                    .unwrap_or(
                        "Only the reference is available; no transcript has been read."
                    )
            )
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}
