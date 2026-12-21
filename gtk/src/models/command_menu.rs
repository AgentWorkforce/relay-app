//! The Ctrl+K command menu (desktop design Part A §2.7), as the Mac's
//! CommandMenu: Go to, the sessions that match, and asking the
//! Orchestrator when nothing does.

pub const COMMAND_MENU_PLACEHOLDER: &str = "Jump to a session…";
pub const COMMAND_MENU_GO_TO: &str = "Go to";
pub const COMMAND_MENU_SESSIONS: &str = "Sessions";
pub const COMMAND_MENU_ORCHESTRATOR: &str = "Orchestrator";
pub const COMMAND_MENU_INBOX: &str = "Inbox";
pub const COMMAND_MENU_FOOTER: &str = "↑↓ to choose, ↵ to open";
pub const COMMAND_MENU_OPEN: &str = "Ctrl K to open";

pub fn command_menu_ask(query: &str) -> String {
    format!("Ask the Orchestrator about “{query}”")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandMenuSession {
    pub id: String,
    pub title: String,
    /// `@agent`, or empty.
    pub hint: String,
    pub source: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandMenuItem {
    Orchestrator,
    Inbox,
    Sessions,
    Session(CommandMenuSession),
    Ask(String),
}

impl CommandMenuItem {
    pub fn label(&self) -> String {
        match self {
            CommandMenuItem::Orchestrator => COMMAND_MENU_ORCHESTRATOR.into(),
            CommandMenuItem::Inbox => COMMAND_MENU_INBOX.into(),
            CommandMenuItem::Sessions => COMMAND_MENU_SESSIONS.into(),
            CommandMenuItem::Session(session) => session.title.clone(),
            CommandMenuItem::Ask(query) => command_menu_ask(query),
        }
    }

    pub fn hint(&self) -> &str {
        match self {
            CommandMenuItem::Session(session) => &session.hint,
            _ => "",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandMenuGroup {
    pub title: &'static str,
    pub items: Vec<CommandMenuItem>,
}

/// The menu for `query`: Go to, then the sessions whose title or agent
/// contains it, at most `limit`. With nothing matched, asking the
/// Orchestrator, when it is on.
pub fn command_menu_groups(
    query: &str,
    sessions: &[CommandMenuSession],
    orchestrator: bool,
    limit: usize,
) -> Vec<CommandMenuGroup> {
    let words = query.trim();
    let needle = words.to_lowercase();
    let matches = |text: &str| needle.is_empty() || text.to_lowercase().contains(&needle);
    let mut go_to = Vec::new();
    if orchestrator {
        go_to.push(CommandMenuItem::Orchestrator);
    }
    go_to.extend([CommandMenuItem::Inbox, CommandMenuItem::Sessions]);
    go_to.retain(|item| matches(&item.label()));
    let found: Vec<_> = sessions
        .iter()
        .filter(|session| matches(&session.title) || (!session.hint.is_empty() && matches(&session.hint)))
        .take(limit)
        .cloned()
        .map(CommandMenuItem::Session)
        .collect();
    let mut groups = Vec::new();
    if !go_to.is_empty() {
        groups.push(CommandMenuGroup { title: COMMAND_MENU_GO_TO, items: go_to });
    }
    if !found.is_empty() {
        groups.push(CommandMenuGroup { title: COMMAND_MENU_SESSIONS, items: found });
    }
    if groups.is_empty() && !words.is_empty() && orchestrator {
        groups.push(CommandMenuGroup {
            title: COMMAND_MENU_ORCHESTRATOR,
            items: vec![CommandMenuItem::Ask(words.to_string())],
        });
    }
    groups
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sessions() -> Vec<CommandMenuSession> {
        vec![
            CommandMenuSession { id: "a".into(), title: "Fix login".into(), hint: "@api-work".into(), source: "codex".into() },
            CommandMenuSession { id: "b".into(), title: "Docs".into(), hint: String::new(), source: "claude".into() },
        ]
    }

    #[test]
    fn an_empty_query_lists_go_to_and_sessions() {
        let groups = command_menu_groups("", &sessions(), true, 8);
        assert_eq!(groups.iter().map(|g| g.title).collect::<Vec<_>>(), ["Go to", "Sessions"]);
        assert_eq!(groups[0].items, [CommandMenuItem::Orchestrator, CommandMenuItem::Inbox, CommandMenuItem::Sessions]);
        assert_eq!(command_menu_groups("", &[], false, 8)[0].items, [CommandMenuItem::Inbox, CommandMenuItem::Sessions]);
    }

    #[test]
    fn a_query_matches_titles_and_agents_or_asks() {
        let labels = |query: &str, on: bool| {
            command_menu_groups(query, &sessions(), on, 8)
                .into_iter()
                .flat_map(|g| g.items)
                .map(|item| item.label())
                .collect::<Vec<_>>()
        };
        assert_eq!(labels("API", true), ["Fix login"]);
        assert_eq!(labels("inb", true), ["Inbox"]);
        assert_eq!(labels(" why is CI red ", true), ["Ask the Orchestrator about “why is CI red”"]);
        assert!(labels("why is CI red", false).is_empty());
    }
}
