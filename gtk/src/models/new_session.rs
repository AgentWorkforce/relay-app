//! The New session dialog (desktop design Part A §6.2), as on the Mac:
//! the agent opens in a new terminal window in the project's folder, with
//! the prompt as its first message.

pub const NEW_SESSION_BUTTON: &str = "New session";
pub const NEW_SESSION_TITLE: &str = "New session";
pub const NEW_SESSION_PLACEHOLDER: &str = "What should the agent work on?";
pub const NEW_SESSION_CLOSE: &str = "Close";
pub const NEW_SESSION_START: &str = "Start";
pub const NEW_SESSION_HINT: &str = "Ctrl+Enter";
pub const NEW_SESSION_CHOOSE_FOLDER: &str = "Choose a folder…";
pub const NEW_SESSION_NO_PROJECT: &str = "Choose a project";
/// The agent runs in a terminal on this computer; starting one on another
/// machine needs a caller the relay knows.
pub const NEW_SESSION_THIS_MACHINE: &str = "This computer";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NewSessionTool {
    Claude,
    Codex,
}

impl NewSessionTool {
    pub const ALL: [NewSessionTool; 2] = [NewSessionTool::Claude, NewSessionTool::Codex];

    pub fn label(self) -> &'static str {
        match self {
            NewSessionTool::Claude => "Claude Code",
            NewSessionTool::Codex => "Codex",
        }
    }

    pub fn executable(self) -> &'static str {
        match self {
            NewSessionTool::Claude => "claude",
            NewSessionTool::Codex => "codex",
        }
    }
}

pub fn new_session_started(tool: NewSessionTool, machine: &str) -> String {
    format!("Started {} on {machine}", tool.label())
}

/// What Start runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewSessionStart {
    pub tool: NewSessionTool,
    pub directory: String,
    pub prompt: String,
}

impl NewSessionStart {
    /// None until there is a prompt and an absolute folder.
    pub fn new(tool: NewSessionTool, directory: &str, prompt: &str) -> Option<NewSessionStart> {
        let text = prompt.trim();
        if text.is_empty()
            || !absolute(directory)
            || directory.contains('\0')
            || text.contains('\0')
        {
            return None;
        }
        // A prompt that starts with "-" would be read as an option.
        let prompt = if text.starts_with('-') {
            format!(" {text}")
        } else {
            text.to_string()
        };
        Some(NewSessionStart {
            tool,
            directory: directory.to_string(),
            prompt,
        })
    }

    /// The shell line for a terminal: it changes to the folder and starts
    /// the agent with the prompt.
    pub fn shell_line(&self) -> String {
        format!(
            "cd -- {} && {} {}",
            super::session_opening::shell_quote(&self.directory),
            self.tool.executable(),
            super::session_opening::shell_quote(&self.prompt)
        )
    }

    /// The folders sessions ran in, most recent first, for the Project
    /// menu: absolute paths only, each once.
    pub fn projects(folders: &[(String, Option<i64>)], limit: usize) -> Vec<String> {
        let mut sorted: Vec<_> = folders
            .iter()
            .filter(|(folder, _)| {
                absolute(folder) && std::path::Path::new(folder).parent().is_some()
            })
            .collect();
        sorted.sort_by(|left, right| right.1.unwrap_or(i64::MIN).cmp(&left.1.unwrap_or(i64::MIN)));
        let mut seen = std::collections::HashSet::new();
        sorted
            .into_iter()
            .filter(|(folder, _)| seen.insert(folder.clone()))
            .map(|(folder, _)| folder.clone())
            .take(limit)
            .collect()
    }

    /// The folder's name as the Project menu shows it.
    pub fn project_name(directory: &str) -> String {
        std::path::Path::new(directory)
            .file_name()
            .and_then(|name| name.to_str())
            .map(str::to_string)
            .unwrap_or_else(|| directory.to_string())
    }
}

/// A folder path, whichever platform the session ran on.
fn absolute(folder: &str) -> bool {
    folder.starts_with('/') || std::path::Path::new(folder).is_absolute()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_needs_a_prompt_and_an_absolute_folder() {
        assert_eq!(NewSessionStart::new(NewSessionTool::Claude, "/repo", "  \n "), None);
        assert_eq!(NewSessionStart::new(NewSessionTool::Claude, "repo", "Fix it"), None);
        let start =
            NewSessionStart::new(NewSessionTool::Codex, "/home/o'neil/repo", " Fix the login's test\n")
                .unwrap();
        assert_eq!(
            start.shell_line(),
            "cd -- '/home/o'\"'\"'neil/repo' && codex 'Fix the login'\"'\"'s test'"
        );
        let flag =
            NewSessionStart::new(NewSessionTool::Claude, "/repo", "--dangerously-skip-permissions")
                .unwrap();
        assert_eq!(flag.prompt, " --dangerously-skip-permissions");
    }

    #[test]
    fn projects_are_recent_folders_once() {
        let folders = [
            ("/a".to_string(), Some(1)),
            ("relative".to_string(), Some(9)),
            ("/b".to_string(), Some(5)),
            ("/a".to_string(), Some(3)),
            ("/".to_string(), Some(9)),
            ("/c".to_string(), None),
        ];
        assert_eq!(NewSessionStart::projects(&folders, 12), ["/b", "/a", "/c"]);
        assert_eq!(NewSessionStart::project_name("/home/me/relay-app"), "relay-app");
        assert_eq!(
            new_session_started(NewSessionTool::Claude, "laptop"),
            "Started Claude Code on laptop"
        );
    }
}
