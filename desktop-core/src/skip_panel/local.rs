//! Skip on the person's own Claude Code or Codex, run here headlessly.
//!
//! A provider is usable when its command line is installed and reports,
//! without asking anything, that it is signed in: `claude auth status
//! --json` says `loggedIn`, or `codex login status` succeeds. The core reads
//! no credential itself. Claude Code is asked first, Codex next, unless
//! `AGENT_RELAY_SKIP_PROVIDER` names one of them.
//!
//! A question is one headless run: `claude -p` with `stream-json` output,
//! or `codex exec --json`, its prompt (the page and the conversation) on
//! standard input and its arguments as a vector, never through a shell. The
//! run answers only: Claude Code with no tools, no MCP servers, no hooks
//! and plan permissions; Codex in its read-only sandbox with no shell, MCP
//! servers, web search, apps, plugins or hooks. It runs in an empty folder
//! of its own, with the core's environment less Agent Relay's variables and
//! credentials, in a process group of its own (a job object on Windows)
//! that a stop or a timeout ends whole. Nothing is ever sent to Agent Relay
//! Cloud, and there is no fallback: with neither provider usable, Skip is
//! unavailable.

use crate::contract::cloud_transcript::{CloudAnswer, CloudSessionContext, Fact};
use crate::contract::skip_panel::SkipPanelState;
use agent_relay_node::platform::exe;
use agent_relay_node::platform::process::{own_group_tokio, Group};
use agent_relay_node::relay::claude::ClaudeConfig;
use agent_relay_node::relay::codex::CodexConfig;
use agent_relay_node::relay::protocol::{ErrorKind, RpcError};
use agent_relay_node::relay::workspace::without_workspace_key_env;
use serde_json::Value;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

/// What `skip_panel.state` names as the backend.
pub const BACKEND: &str = "local_provider";
/// `claude` or `codex`: the provider asked first.
pub const PREFERENCE_KEY: &str = "AGENT_RELAY_SKIP_PROVIDER";
/// `<app data>/skip-assistant`: the empty folder runs start in.
pub const WORK_DIR: &str = "skip-assistant";
/// How long a sign-in check may take.
pub const CHECK_TIMEOUT: Duration = Duration::from_secs(15);
/// How long one answer may take.
pub const ANSWER_TIMEOUT: Duration = Duration::from_secs(180);
/// How long a provider check is reused.
pub const FRESH: Duration = Duration::from_secs(60);
/// Output beyond this budget stops the run instead of returning a truncated answer.
pub const OUTPUT_BYTES: u64 = 16 * 1024 * 1024;
/// The most of a run's standard error kept, for its error.
const STDERR_BYTES: usize = 16 * 1024;
/// The most of a provider's own error shown.
const ERROR_CHARS: usize = 500;
/// How often a run checks whether it was stopped.
const STOP_POLL: Duration = Duration::from_millis(50);

/// Features whose effective disabled state must be reported by Codex itself.
const CODEX_DISABLED_FEATURES: &[&str] = &[
    "shell_tool",
    "unified_exec",
    "apps",
    "plugins",
    "hooks",
    "memories",
];

fn codex_feature_overrides() -> impl Iterator<Item = String> {
    CODEX_DISABLED_FEATURES
        .iter()
        .map(|feature| format!("features.{feature}=false"))
}

/// What Skip is told before the conversation.
pub const BRIEF: &str = "You are Skip, the assistant in the Agent Relay desktop app, answering on this person's own computer. You have no tools: don't try to run commands, read or change files, or look anything up. Answer only from the page and the conversation below, in the format the latest message asks for.";

/// Something Skip did while answering.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Progress {
    /// Skip is running this tool.
    Tool(String),
    /// The next part of the answer's text.
    Text(String),
}

/// Told of each [`Progress`] as it arrives.
pub type OnProgress = Arc<dyn Fn(Progress) + Send + Sync>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Provider {
    Claude,
    Codex,
}

impl Provider {
    /// The id the contract names.
    pub fn id(self) -> &'static str {
        match self {
            Provider::Claude => "claude",
            Provider::Codex => "codex",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Provider::Claude => "Claude Code",
            Provider::Codex => "Codex",
        }
    }

    fn sign_in(self) -> &'static str {
        match self {
            Provider::Claude => "claude auth login",
            Provider::Codex => "codex login",
        }
    }

    /// The non-interactive sign-in check.
    pub fn check_args(self) -> Vec<String> {
        let args: &[&str] = match self {
            Provider::Claude => &["auth", "status", "--json"],
            Provider::Codex => &["login", "status"],
        };
        args.iter().map(|arg| arg.to_string()).collect()
    }

    /// Its help, which lists the options it takes.
    pub fn help_args(self) -> Vec<String> {
        let args: &[&str] = match self {
            Provider::Claude => &["--help"],
            Provider::Codex => &["exec", "--help"],
        };
        args.iter().map(|arg| arg.to_string()).collect()
    }

    /// One answer-only headless run, its prompt read from standard input.
    pub fn ask_args(self, work_dir: &Path) -> Vec<String> {
        let args: Vec<&str> = match self {
            Provider::Claude => vec![
                "-p",
                "--output-format",
                "stream-json",
                "--verbose",
                "--include-partial-messages",
                "--tools",
                "",
                "--permission-mode",
                "plan",
                "--strict-mcp-config",
                "--no-session-persistence",
                "--disable-slash-commands",
                "--settings",
                r#"{"disableAllHooks":true}"#,
            ],
            Provider::Codex => {
                let mut args: Vec<String> = [
                    "exec",
                    "--json",
                    "--sandbox",
                    "read-only",
                    "--skip-git-repo-check",
                    "--ephemeral",
                    "--color",
                    "never",
                ]
                .into_iter()
                .map(str::to_string)
                .collect();
                for config in [
                    r#"approval_policy="never""#.to_string(),
                    r#"web_search="disabled""#.to_string(),
                    "mcp_servers={}".to_string(),
                ]
                .into_iter()
                .chain(codex_feature_overrides())
                {
                    args.extend(["-c".to_string(), config]);
                }
                args.extend(["--cd".to_string(), work_dir.to_string_lossy().into_owned()]);
                args.push("-".into());
                return args;
            }
        };
        args.into_iter().map(str::to_string).collect()
    }
}

/// What one provider's check found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderStatus {
    pub provider: Provider,
    pub executable: Option<PathBuf>,
    pub usable: bool,
    /// Why it is not usable, in words for the person.
    pub reason: Option<String>,
}

/// Both providers, in the order they are asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Availability {
    pub providers: Vec<ProviderStatus>,
}

impl Availability {
    /// The provider Skip asks: the first usable one.
    pub fn chosen(&self) -> Option<&ProviderStatus> {
        self.providers.iter().find(|status| status.usable)
    }

    /// The panel's state for `setting` (the saved setting or the
    /// environment's) and `by_environment`.
    pub fn state(&self, setting: bool, by_environment: bool) -> SkipPanelState {
        let chosen = self.chosen();
        SkipPanelState {
            enabled: setting && chosen.is_some(),
            enabled_by_environment: by_environment,
            available: chosen.is_some(),
            backend: Some(BACKEND.to_string()),
            provider: chosen.map(|status| status.provider.id().to_string()),
        }
    }

    /// Why Skip cannot answer, when it cannot.
    pub fn unavailable(&self) -> Option<RpcError> {
        if self.chosen().is_some() {
            return None;
        }
        let reasons: Vec<&str> = self
            .providers
            .iter()
            .filter_map(|status| status.reason.as_deref())
            .collect();
        Some(RpcError::new(
            ErrorKind::Refused,
            format!(
                "Skip answers with your own Claude Code or Codex, and neither is ready on this computer. {}",
                reasons.join(" ")
            )
            .trim_end()
            .to_string(),
        ))
    }
}

/// The person's own providers, as this core finds and runs them.
#[derive(Clone, Debug)]
pub struct Local {
    env: BTreeMap<String, String>,
    home: PathBuf,
    work_dir: PathBuf,
    checks: Arc<check::Checks>,
}

impl Local {
    pub fn new(env: BTreeMap<String, String>, home: &Path, app_data_dir: &Path) -> Local {
        Local {
            env,
            home: home.to_path_buf(),
            work_dir: app_data_dir.join(WORK_DIR),
            checks: Arc::default(),
        }
    }

    fn lookup(&self, key: &str) -> Option<String> {
        self.env.get(key).cloned()
    }

    /// Where `provider`'s command line is, found as the rest of the core
    /// finds it (`RELAY_DESKTOP_CLAUDE`/`RELAY_DESKTOP_CODEX` first).
    pub fn executable(&self, provider: Provider) -> Option<PathBuf> {
        let lookup = |key: &str| self.lookup(key);
        match provider {
            Provider::Claude => ClaudeConfig::from_env(&lookup, &self.home).executable,
            Provider::Codex => CodexConfig::from_env(&lookup, &self.home).executable,
        }
    }

    /// The providers in the order they are asked.
    pub fn order(&self) -> [Provider; 2] {
        match self
            .lookup(PREFERENCE_KEY)
            .map(|v| v.trim().to_ascii_lowercase())
        {
            Some(value) if value == "codex" => [Provider::Codex, Provider::Claude],
            _ => [Provider::Claude, Provider::Codex],
        }
    }

    /// The core's environment for a run: without Agent Relay's own
    /// variables, and without the workspace keys and Cloud tokens no child
    /// of the core inherits.
    pub fn child_env(&self) -> BTreeMap<String, String> {
        let mut env = without_workspace_key_env(self.env.clone());
        env.retain(|name, _| {
            let upper = name.to_ascii_uppercase();
            !(upper.starts_with("AGENT_RELAY")
                || upper.starts_with("RELAY")
                || upper.starts_with("CLOUD_API_")
                || upper == "CLOUD_TOKEN")
        });
        env
    }

    /// `executable` with `args`, run as a command and not through a shell:
    /// an npm command shim on Windows (`claude.cmd`) runs the program it
    /// names directly. `input`: standard input is piped for the prompt.
    fn command(
        &self,
        executable: &Path,
        args: &[String],
        input: bool,
    ) -> std::io::Result<tokio::process::Command> {
        std::fs::create_dir_all(&self.work_dir)?;
        let path = self
            .lookup("PATH")
            .or_else(|| {
                if cfg!(windows) {
                    self.lookup("Path")
                } else {
                    None
                }
            })
            .map(OsString::from);
        let (program, before) = exe::shim_target(executable, path.as_deref())
            .unwrap_or_else(|| (executable.to_path_buf(), Vec::new()));
        // Command on Windows may dispatch a batch file through cmd.exe.
        // Only a recognized shim resolved to a native target is answer-only;
        // an unknown or recursively batch-backed shim must not reach it.
        #[cfg(windows)]
        if program
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| {
                extension.eq_ignore_ascii_case("cmd") || extension.eq_ignore_ascii_case("bat")
            })
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "This Windows command shim could not be resolved to a native executable.",
            ));
        }
        let mut command = tokio::process::Command::new(program);
        command
            .args(before)
            .args(args)
            .current_dir(&self.work_dir)
            .env_clear()
            .envs(self.child_env())
            .stdin(if input { Stdio::piped() } else { Stdio::null() })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        own_group_tokio(&mut command);
        Ok(command)
    }

    /// Skip's reply to `turns` from `status`'s provider: `progress` is
    /// told of each part as it is written. Setting `cancel` stops the run
    /// and everything it started.
    pub async fn ask(
        &self,
        status: &ProviderStatus,
        turns: &[(String, String)],
        cancel: &AtomicBool,
        progress: &(dyn Fn(Progress) + Sync),
    ) -> Result<String, RpcError> {
        let provider = status.provider;
        let name = provider.name();
        let failed = |why: String| {
            RpcError::new(
                ErrorKind::Internal,
                format!("{name} couldn't answer: {why}"),
            )
        };
        let executable = status
            .executable
            .as_deref()
            .ok_or_else(|| failed("it isn't installed.".into()))?;
        let command = self
            .command(executable, &provider.ask_args(&self.work_dir), true)
            .map_err(|error| failed(error.to_string()))?;
        let mut reader = Reader::new(provider);
        let ran = run(
            command,
            Some(prompt(turns)),
            ANSWER_TIMEOUT,
            cancel,
            |line| reader.line(line, progress),
        )
        .await;
        let result = match ran {
            Ok(finished) => reader.finish(&finished).map_err(failed),
            Err(Stop::Cancelled) => {
                return Err(RpcError::new(
                    ErrorKind::Conflict,
                    "The question was stopped.",
                ))
            }
            Err(stop) => Err(failed(stop.to_string())),
        };
        if result.is_err() {
            self.forget(provider);
        }
        result
    }
}

/// What a run is given to read: Skip's brief, then the conversation.
pub fn prompt(turns: &[(String, String)]) -> String {
    let mut prompt = format!(
        "{BRIEF}\n\nThe conversation so far, oldest first. Write Skip's reply to the person's last message, and nothing else.\n"
    );
    for (role, content) in turns {
        let who = if role == "assistant" {
            "Skip"
        } else {
            "Person"
        };
        prompt.push_str(&format!("\n=== {who} ===\n{content}\n"));
    }
    prompt.push_str("\n=== Skip ===\n");
    prompt
}

/// What Skip is told of a Cloud session whose details it is not given.
pub const CLOUD_WITHHELD: &str = "Its transcript, id, title, owner, project, repository, branch and machine are not included. Don't guess them, and don't call the session empty, missing or hidden.";

/// `turns` with what Skip may know of a Cloud session before the page:
/// how Cloud answered and which facts about it are known, and nothing of
/// the session itself. An error stays a refusal or unavailability.
pub fn with_cloud(
    turns: &[(String, String)],
    cloud: &CloudSessionContext,
) -> Vec<(String, String)> {
    let answer = match cloud.answer {
        CloudAnswer::Events => "withheld (Agent Relay Cloud returned events)",
        CloudAnswer::Empty => "none returned (Agent Relay Cloud returned no events)",
        CloudAnswer::Refused => "refused (Agent Relay Cloud refused this desktop)",
        CloudAnswer::Unavailable => "unavailable (Agent Relay Cloud gave no usable answer)",
    };
    let fact = |known: bool| if known { "known" } else { "unknown" };
    let note = format!(
        "Cloud session context: {answer}. Upload generation: {}. Publication: {}. {CLOUD_WITHHELD}",
        fact(cloud.generation != Fact::Unknown),
        fact(cloud.visibility != Fact::Unknown),
    );
    let mut turns = turns.to_vec();
    match turns.first_mut() {
        Some((role, content)) if role == "user" => *content = format!("{note}\n\n{content}"),
        _ => turns.insert(0, ("user".into(), note)),
    }
    turns
}

/// A provider's error, without the JSON it may be wrapped in, cut short.
fn plain(message: &str) -> String {
    let inner = serde_json::from_str::<Value>(message.trim())
        .ok()
        .and_then(|value| {
            value["error"]["message"]
                .as_str()
                .or_else(|| value["message"].as_str())
                .map(str::to_string)
        });
    let text = inner.unwrap_or_else(|| message.trim().to_string());
    let mut cut: String = text.chars().take(ERROR_CHARS).collect();
    if cut.len() < text.len() {
        cut.push('…');
    }
    cut
}

mod check;
mod process;
mod stream;

pub(crate) use process::{run, Finished, Stop};
pub(crate) use stream::Reader;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod fake_cloud_tests;
#[cfg(test)]
mod regression_tests;
#[cfg(all(test, windows))]
mod windows_tests;
