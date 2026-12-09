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

use crate::contract::skip_panel::SkipPanelState;
use agent_relay_node::platform::exe;
use agent_relay_node::platform::process::{own_group_tokio, Group};
use agent_relay_node::relay::claude::ClaudeConfig;
use agent_relay_node::relay::codex::CodexConfig;
use agent_relay_node::relay::protocol::{ErrorKind, RpcError};
use agent_relay_node::relay::workspace::without_workspace_key_env;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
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
/// The most a run may write to standard output; the rest is not read.
pub const OUTPUT_BYTES: u64 = 16 * 1024 * 1024;
/// The most of a run's standard error kept, for its error.
const STDERR_BYTES: usize = 16 * 1024;
/// The most of a provider's own error shown.
const ERROR_CHARS: usize = 500;
/// How often a run checks whether it was stopped.
const STOP_POLL: Duration = Duration::from_millis(50);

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
                let mut args = vec![
                    "exec",
                    "--json",
                    "--sandbox",
                    "read-only",
                    "--skip-git-repo-check",
                    "--ephemeral",
                    "--color",
                    "never",
                ];
                // Overrides an older Codex without a feature ignores.
                for config in [
                    r#"approval_policy="never""#,
                    r#"web_search="disabled""#,
                    "mcp_servers={}",
                    "features.shell_tool=false",
                    "features.unified_exec=false",
                    "features.apps=false",
                    "features.plugins=false",
                    "features.hooks=false",
                    "features.memories=false",
                ] {
                    args.extend(["-c", config]);
                }
                let mut args: Vec<String> = args.into_iter().map(str::to_string).collect();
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

/// Checks reused for [`FRESH`], by the executables they checked.
type Checked = HashMap<(Provider, Option<PathBuf>), (Instant, ProviderStatus)>;
static CHECKED: LazyLock<Mutex<Checked>> = LazyLock::new(Default::default);

fn checked() -> std::sync::MutexGuard<'static, Checked> {
    CHECKED.lock().unwrap_or_else(|p| p.into_inner())
}

/// The person's own providers, as this core finds and runs them.
#[derive(Clone, Debug)]
pub struct Local {
    env: BTreeMap<String, String>,
    home: PathBuf,
    work_dir: PathBuf,
}

impl Local {
    pub fn new(env: BTreeMap<String, String>, home: &Path, app_data_dir: &Path) -> Local {
        Local {
            env,
            home: home.to_path_buf(),
            work_dir: app_data_dir.join(WORK_DIR),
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

    /// Each provider's check, reused while [`FRESH`].
    pub async fn availability(&self) -> Availability {
        let [first, second] = self.order();
        let (first, second) = tokio::join!(self.status(first), self.status(second));
        Availability {
            providers: vec![first, second],
        }
    }

    async fn status(&self, provider: Provider) -> ProviderStatus {
        let executable = self.executable(provider);
        let key = (provider, executable.clone());
        if let Some((at, status)) = checked().get(&key) {
            if at.elapsed() < FRESH {
                return status.clone();
            }
        }
        let status = self.check(provider, executable).await;
        checked().insert(key, (Instant::now(), status.clone()));
        status
    }

    /// Forgets `provider`'s check, so the next one runs it again: after a
    /// failed answer, the sign-in may have lapsed.
    pub fn forget(&self, provider: Provider) {
        checked().retain(|(checked, _), _| *checked != provider);
    }

    async fn check(&self, provider: Provider, executable: Option<PathBuf>) -> ProviderStatus {
        let name = provider.name();
        let unusable = |executable: Option<PathBuf>, reason: String| ProviderStatus {
            provider,
            executable,
            usable: false,
            reason: Some(reason),
        };
        let Some(path) = executable else {
            return unusable(None, format!("{name} isn't installed on this computer."));
        };
        let command = match self.command(&path, &provider.check_args(), false) {
            Ok(command) => command,
            Err(_) => {
                return unusable(
                    Some(path),
                    format!("{name}'s sign-in could not be checked here."),
                )
            }
        };
        let mut output = String::new();
        let never = AtomicBool::new(false);
        let ran = run(command, None, CHECK_TIMEOUT, &never, |line| {
            output.push_str(line);
            output.push('\n');
        })
        .await;
        let signed_in = match ran {
            Ok(finished) if finished.success => match provider {
                Provider::Claude => serde_json::from_str::<Value>(&output)
                    .is_ok_and(|status| status["loggedIn"] == Value::Bool(true)),
                Provider::Codex => true,
            },
            Ok(_) => false,
            Err(_) => {
                return unusable(
                    Some(path),
                    format!("{name} didn't say whether it is signed in."),
                )
            }
        };
        if !signed_in {
            return unusable(
                Some(path),
                format!(
                    "{name} isn't signed in: run `{}` in a terminal.",
                    provider.sign_in()
                ),
            );
        }
        ProviderStatus {
            provider,
            executable: Some(path),
            usable: true,
            reason: None,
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
        cancel: Arc<AtomicBool>,
        progress: OnProgress,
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
        let told = progress.clone();
        let ran = run(
            command,
            Some(prompt(turns)),
            ANSWER_TIMEOUT,
            &cancel,
            |line| reader.line(line, &*told),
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
            Err(Stop::TimedOut) => Err(failed("it took too long.".into())),
            Err(Stop::Spawn(error)) => Err(failed(error.to_string())),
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

/// A run's output, read line by line as the provider writes it.
pub struct Reader {
    provider: Provider,
    /// Claude: the answer's text so far; whether any came as it was written.
    text: String,
    streamed: bool,
    /// Claude's `result`: its text, or its error.
    result: Option<Result<String, String>>,
    /// Codex: each agent message's text so far, in order.
    messages: Vec<(String, String)>,
    /// Codex: the last whole agent message.
    last: Option<String>,
    /// Codex: why its turn failed, and its latest error.
    failed: Option<String>,
    error: Option<String>,
}

impl Reader {
    pub fn new(provider: Provider) -> Reader {
        Reader {
            provider,
            text: String::new(),
            streamed: false,
            result: None,
            messages: Vec::new(),
            last: None,
            failed: None,
            error: None,
        }
    }

    pub fn line(&mut self, line: &str, progress: &dyn Fn(Progress)) {
        let Ok(event) = serde_json::from_str::<Value>(line.trim()) else {
            return;
        };
        match self.provider {
            Provider::Claude => self.claude(&event, progress),
            Provider::Codex => self.codex(&event, progress),
        }
    }

    fn claude(&mut self, event: &Value, progress: &dyn Fn(Progress)) {
        match event["type"].as_str() {
            Some("stream_event") if event["parent_tool_use_id"].is_null() => {
                let inner = &event["event"];
                match inner["type"].as_str() {
                    Some("content_block_delta") if inner["delta"]["type"] == "text_delta" => {
                        if let Some(text) =
                            inner["delta"]["text"].as_str().filter(|t| !t.is_empty())
                        {
                            self.streamed = true;
                            self.text.push_str(text);
                            progress(Progress::Text(text.to_string()));
                        }
                    }
                    Some("content_block_start") if inner["content_block"]["type"] == "tool_use" => {
                        if let Some(tool) = inner["content_block"]["name"].as_str() {
                            progress(Progress::Tool(tool.to_string()));
                        }
                    }
                    _ => {}
                }
            }
            // A Claude Code that does not write the answer as it goes.
            Some("assistant") if !self.streamed && event["parent_tool_use_id"].is_null() => {
                for block in event["message"]["content"].as_array().into_iter().flatten() {
                    if let Some(text) = block["text"].as_str().filter(|_| block["type"] == "text") {
                        self.text.push_str(text);
                        progress(Progress::Text(text.to_string()));
                    }
                }
            }
            Some("result") => {
                let text = event["result"].as_str().unwrap_or_default().to_string();
                let failed = event["is_error"] == Value::Bool(true)
                    || event["subtype"].as_str().is_some_and(|s| s != "success");
                self.result = Some(if failed {
                    let errors: Vec<&str> = event["errors"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .collect();
                    let why = if !text.trim().is_empty() {
                        text
                    } else if !errors.is_empty() {
                        errors.join(" ")
                    } else {
                        event["subtype"].as_str().unwrap_or("error").to_string()
                    };
                    Err(plain(&why))
                } else {
                    Ok(text)
                });
            }
            _ => {}
        }
    }

    fn codex(&mut self, event: &Value, progress: &dyn Fn(Progress)) {
        let kind = event["type"].as_str().unwrap_or_default();
        match kind {
            "item.started" | "item.updated" | "item.completed" => {
                let item = &event["item"];
                match item["type"].as_str().unwrap_or_default() {
                    "agent_message" => {
                        let id = item["id"].as_str().unwrap_or_default().to_string();
                        let text = item["text"].as_str().unwrap_or_default();
                        let at = match self.messages.iter().position(|(known, _)| *known == id) {
                            Some(at) => at,
                            None => {
                                if self.messages.iter().any(|(_, said)| !said.is_empty())
                                    && !text.is_empty()
                                {
                                    progress(Progress::Text("\n\n".into()));
                                }
                                self.messages.push((id, String::new()));
                                self.messages.len() - 1
                            }
                        };
                        let said = &mut self.messages[at].1;
                        if let Some(more) =
                            text.strip_prefix(said.as_str()).filter(|m| !m.is_empty())
                        {
                            progress(Progress::Text(more.to_string()));
                            *said = text.to_string();
                        }
                        if kind == "item.completed" {
                            self.last = Some(text.to_string());
                        }
                    }
                    "command_execution" if kind == "item.started" => {
                        let command = item["command"].as_str().unwrap_or("a command");
                        progress(Progress::Tool(command.chars().take(80).collect()));
                    }
                    "mcp_tool_call" if kind == "item.started" => {
                        let tool = item["tool"].as_str().unwrap_or("a tool");
                        progress(Progress::Tool(tool.to_string()));
                    }
                    "web_search" if kind == "item.started" => {
                        progress(Progress::Tool("web search".into()));
                    }
                    _ => {}
                }
            }
            "turn.failed" => {
                let message = event["error"]["message"]
                    .as_str()
                    .unwrap_or("its turn failed");
                self.failed = Some(plain(message));
            }
            "error" => {
                if let Some(message) = event["message"].as_str() {
                    self.error = Some(plain(message));
                }
            }
            _ => {}
        }
    }

    /// The whole answer once the run has ended, or why there is none.
    pub fn finish(&mut self, finished: &Finished) -> Result<String, String> {
        let stderr = || {
            let text = plain(&finished.stderr);
            if text.is_empty() {
                "it stopped without answering.".to_string()
            } else {
                text
            }
        };
        match self.provider {
            Provider::Claude => match self.result.take() {
                Some(Ok(text)) if !text.trim().is_empty() => Ok(text),
                Some(Ok(_)) if !self.text.trim().is_empty() => Ok(std::mem::take(&mut self.text)),
                Some(Ok(_)) => Err("its answer was empty.".to_string()),
                Some(Err(why)) => Err(why),
                None => Err(stderr()),
            },
            Provider::Codex => match (self.failed.take(), self.last.take()) {
                (Some(why), _) => Err(why),
                (None, Some(text)) if !text.trim().is_empty() => Ok(text),
                _ => Err(self.error.take().unwrap_or_else(stderr)),
            },
        }
    }
}

/// How a run ended.
pub struct Finished {
    pub success: bool,
    /// The start of its standard error.
    pub stderr: String,
}

/// Why a run did not end by itself.
#[derive(Debug)]
pub enum Stop {
    Spawn(std::io::Error),
    TimedOut,
    Cancelled,
}

/// Starts `command`. An executable still open for writing somewhere (a
/// command line being updated, or one just written while another process
/// forked) is tried again a few times before the start fails.
async fn spawn(command: &mut tokio::process::Command) -> std::io::Result<tokio::process::Child> {
    let mut tries = 0;
    loop {
        match command.spawn() {
            Err(error) if busy(&error) && tries < 10 => {
                tries += 1;
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            started => return started,
        }
    }
}

#[cfg(unix)]
fn busy(error: &std::io::Error) -> bool {
    error.raw_os_error() == Some(libc::ETXTBSY)
}

/// Windows refuses a file open for writing with a sharing violation instead.
#[cfg(windows)]
fn busy(error: &std::io::Error) -> bool {
    const ERROR_SHARING_VIOLATION: i32 = 32;
    error.raw_os_error() == Some(ERROR_SHARING_VIOLATION)
}

/// Runs `command`, writing `input` to its standard input, and tells
/// `on_line` each line it writes. A run past `timeout`, or once `cancel` is
/// set, is stopped with everything it started.
pub async fn run(
    mut command: tokio::process::Command,
    input: Option<String>,
    timeout: Duration,
    cancel: &AtomicBool,
    mut on_line: impl FnMut(&str),
) -> Result<Finished, Stop> {
    let deadline = tokio::time::Instant::now() + timeout;
    let mut child = spawn(&mut command).await.map_err(Stop::Spawn)?;
    let group = Group::of_tokio(&child);
    let stop = |child: &mut tokio::process::Child| {
        if let Some(group) = &group {
            group.kill();
        }
        let _ = child.start_kill();
    };
    if let Some(mut stdin) = child.stdin.take() {
        let text = input.unwrap_or_default();
        tokio::spawn(async move {
            let _ = stdin.write_all(text.as_bytes()).await;
            let _ = stdin.shutdown().await;
        });
    }
    let stderr = child.stderr.take().map(|stderr| {
        tokio::spawn(async move {
            let mut kept = Vec::new();
            let _ = stderr
                .take(STDERR_BYTES as u64)
                .read_to_end(&mut kept)
                .await;
            String::from_utf8_lossy(&kept).into_owned()
        })
    });
    let mut poll = tokio::time::interval(STOP_POLL);
    if let Some(stdout) = child.stdout.take() {
        let mut reader = BufReader::new(stdout.take(OUTPUT_BYTES));
        let mut line = Vec::new();
        loop {
            tokio::select! {
                // `read_until` keeps what it read when another branch wins,
                // so the line is only taken once it is whole.
                read = reader.read_until(b'\n', &mut line) => {
                    let ended = !matches!(read, Ok(count) if count > 0);
                    if !line.is_empty() && (ended || line.ends_with(b"\n")) {
                        on_line(&String::from_utf8_lossy(&line));
                        line.clear();
                    }
                    if ended {
                        break;
                    }
                }
                _ = tokio::time::sleep_until(deadline) => {
                    stop(&mut child);
                    return Err(Stop::TimedOut);
                }
                _ = poll.tick() => {
                    if cancel.load(Ordering::SeqCst) {
                        stop(&mut child);
                        return Err(Stop::Cancelled);
                    }
                }
            }
        }
    }
    let status = loop {
        tokio::select! {
            status = child.wait() => break status,
            _ = tokio::time::sleep_until(deadline) => {
                stop(&mut child);
                return Err(Stop::TimedOut);
            }
            _ = poll.tick() => {
                if cancel.load(Ordering::SeqCst) {
                    stop(&mut child);
                    return Err(Stop::Cancelled);
                }
            }
        }
    };
    let stderr = match stderr {
        Some(task) => tokio::time::timeout(Duration::from_secs(1), task)
            .await
            .ok()
            .and_then(Result::ok)
            .unwrap_or_default(),
        None => String::new(),
    };
    Ok(Finished {
        success: status.is_ok_and(|status| status.success()),
        stderr,
    })
}

#[cfg(test)]
mod tests;
