//! Words and rules of the list of sessions from other computers, word for
//! word the Mac's `RelayDesktopCore/SessionsElsewhere.swift`.

use super::relative_ms;
use agent_relay_desktop_core::contract::session_continue::SessionContinued;
use agent_relay_desktop_core::contract::session_elsewhere::SessionElsewhere;
use agent_relay_desktop_core::session_locations::{SessionOpenAction, SessionOpenPlan};

pub const ELSEWHERE_TITLE: &str = "Continue from another computer";
pub const ELSEWHERE_EXPLANATION: &str = "Your uploaded Claude Code and Codex sessions that are not on this computer. Continuing one makes a copy here and leaves the original as it is.";
pub const ELSEWHERE_FILES_NOTE: &str = "Only the conversation is copied. Get your code onto this computer first, for example by pushing it there and pulling it here.";
pub const ELSEWHERE_EMPTY: &str = "No uploaded sessions from other computers.";
pub const ELSEWHERE_ACTION: &str = "Continue here…";
pub const ELSEWHERE_FOLDER_PROMPT: &str = "Choose the project's folder on this computer";

pub fn elsewhere_name(session: &SessionElsewhere) -> &str {
    session.title.as_deref().unwrap_or("Untitled session")
}

/// The project's own name and when the session was last active.
pub fn elsewhere_detail(session: &SessionElsewhere, now_ms: i64) -> String {
    let project = session
        .project
        .as_deref()
        .and_then(|project| project.rsplit(['/', '\\']).find(|part| !part.is_empty()))
        .map(str::to_string);
    let active = session
        .last_active_ms
        .map(|at| relative_ms(Some(at), now_ms));
    [project, active]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ")
}

/// The copy is this computer's own and nothing else runs it, so it opens in
/// the default terminal.
pub fn elsewhere_plan(copy: &SessionContinued) -> SessionOpenPlan {
    SessionOpenPlan {
        action: SessionOpenAction::Resume,
        location: None,
        choices: vec![],
        url: None,
        command: Some(copy.command.clone()),
        reason: None,
        can_resume_default: false,
    }
}

/// What was copied, why it did not open if it did not, and how to open it by
/// hand: no terminal reports that the tool really started.
pub fn elsewhere_outcome(copy: &SessionContinued, failure: Option<&str>) -> String {
    let mut parts = vec![match copy.omitted {
        0 => "Copied to this computer.".to_string(),
        count => format!(
            "Copied to this computer. It starts at a later point: {count} earlier {} left out.",
            if count == 1 { "item was" } else { "items were" }
        ),
    }];
    parts.extend(failure.map(str::to_string));
    let mut command = vec![copy.command.executable.as_str()];
    command.extend(copy.command.args.iter().map(String::as_str));
    parts.push(format!(
        "{}, run {} in {}.",
        if failure.is_some() {
            "To open it"
        } else {
            "If it did not open"
        },
        command.join(" "),
        copy.command.cwd
    ));
    parts.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_relay_desktop_core::session_locations::SessionResumeCommand;

    fn copy(omitted: u32) -> SessionContinued {
        SessionContinued {
            session_id: "new".into(),
            command: SessionResumeCommand {
                executable: "claude".into(),
                args: vec!["--resume".into(), "new".into()],
                cwd: "/work/web".into(),
                environment: None,
            },
            restored: 5,
            omitted,
            unfinished_calls: 0,
        }
    }

    #[test]
    fn a_row_names_the_session_its_project_and_its_age() {
        let mut session = SessionElsewhere {
            session_id: "s".into(),
            source: "claude".into(),
            title: None,
            project: Some("github.com/acme/web/".into()),
            last_active_ms: Some(1_000_000),
        };
        assert_eq!(elsewhere_name(&session), "Untitled session");
        assert_eq!(
            elsewhere_detail(&session, 1_000_000 + 2 * 3_600_000),
            "web · 2 hours ago"
        );
        session.project = None;
        session.last_active_ms = None;
        assert_eq!(elsewhere_detail(&session, 0), "");
    }

    #[test]
    fn the_outcome_says_what_is_missing_and_how_to_open_it_by_hand() {
        assert_eq!(
            elsewhere_outcome(&copy(0), None),
            "Copied to this computer. If it did not open, run claude --resume new in /work/web."
        );
        assert_eq!(
            elsewhere_outcome(&copy(1), Some("No terminal.")),
            "Copied to this computer. It starts at a later point: 1 earlier item was left out. No terminal. To open it, run claude --resume new in /work/web."
        );
        assert_eq!(elsewhere_plan(&copy(0)).action, SessionOpenAction::Resume);
    }
}
