//! Visible context chips with qualified references sent as ordinary text.
use serde::{Deserialize, Serialize};
const PREFIX: &str = "[Agent Relay context]\n";
const SUFFIX: &str = "\n[/Agent Relay context]\n\n";
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrchestratorScope {
    pub kind: String,
    pub title: String,
    pub reference: String,
}
pub fn orchestrator_message(text: &str, scopes: &[OrchestratorScope]) -> String {
    if scopes.is_empty() {
        return text.into();
    }
    format!(
        "{PREFIX}{}{SUFFIX}{text}",
        serde_json::to_string(scopes).unwrap_or_default()
    )
}
pub fn orchestrator_parse(message: &str) -> (&str, Vec<OrchestratorScope>) {
    if let Some(body) = message.strip_prefix(PREFIX) {
        if let Some((json, text)) = body.split_once(SUFFIX) {
            if json.len() <= 65_536 {
                if let Ok(scopes) = serde_json::from_str::<Vec<OrchestratorScope>>(json) {
                    if scopes.len() <= 50 {
                        return (text, scopes);
                    }
                }
            }
        }
    }
    (message, Vec::new())
}
pub fn orchestrator_visible(message: &str) -> String {
    let (text, scopes) = orchestrator_parse(message);
    if scopes.is_empty() {
        return message.into();
    }
    format!(
        "{}\n\n{text}",
        scopes
            .iter()
            .map(|scope| format!("{} · {}", scope.kind, scope.title))
            .collect::<Vec<_>>()
            .join("\n")
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scoped_draft_roundtrips_and_preserves_opaque_reference() {
        let scopes = vec![OrchestratorScope {
            kind: "Session".into(),
            title: "Review \"export\" 🌍".into(),
            reference: "codex:abc:def".into(),
        }];
        let wire = orchestrator_message("What changed?", &scopes);
        assert_eq!(orchestrator_parse(&wire), ("What changed?", scopes));
        assert_eq!(
            orchestrator_visible(&wire),
            "Session · Review \"export\" 🌍\n\nWhat changed?"
        );
        assert_eq!(
            orchestrator_parse("[Agent Relay context]\nbad\n[/Agent Relay context]\n\nkeep").0,
            "[Agent Relay context]\nbad\n[/Agent Relay context]\n\nkeep"
        );
    }
}
