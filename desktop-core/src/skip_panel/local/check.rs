//! Whether a provider can answer: installed, and signed in as its own
//! command line reports without asking anything. A check is reused for
//! [`FRESH`].

use super::*;

/// Checks reused for [`FRESH`], by the executables they checked.
type Checked = HashMap<(Provider, Option<PathBuf>), (Instant, ProviderStatus)>;
static CHECKED: LazyLock<Mutex<Checked>> = LazyLock::new(Default::default);

fn checked() -> std::sync::MutexGuard<'static, Checked> {
    CHECKED.lock().unwrap_or_else(|p| p.into_inner())
}

impl Local {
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
        let unusable = |executable: Option<PathBuf>, reason: String| ProviderStatus {
            provider,
            executable,
            usable: false,
            reason: Some(reason),
        };
        let Some(path) = executable else {
            let name = provider.name();
            return unusable(None, format!("{name} isn't installed on this computer."));
        };
        if let Err(reason) = self.signed_in(provider, &path).await {
            return unusable(Some(path), reason);
        }
        if let Err(reason) = self.capable(provider, &path).await {
            return unusable(Some(path), reason);
        }
        ProviderStatus {
            provider,
            executable: Some(path),
            usable: true,
            reason: None,
        }
    }

    /// Whether `provider` at `path` says it is signed in, or why not.
    async fn signed_in(&self, provider: Provider, path: &Path) -> Result<(), String> {
        let name = provider.name();
        let Some((success, output)) = self.output(path, &provider.check_args()).await else {
            return Err(format!("{name} didn't say whether it is signed in."));
        };
        let signed_in = success
            && match provider {
                Provider::Claude => serde_json::from_str::<Value>(&output)
                    .is_ok_and(|status| status["loggedIn"] == Value::Bool(true)),
                Provider::Codex => true,
            };
        if signed_in {
            return Ok(());
        }
        Err(format!(
            "{name} isn't signed in: run `{}` in a terminal.",
            provider.sign_in()
        ))
    }

    /// Whether `provider` at `path` takes every option an answer-only run
    /// uses, as its own help lists them (no model is asked), or why not: an
    /// older command line that cannot run without tools is not offered.
    async fn capable(&self, provider: Provider, path: &Path) -> Result<(), String> {
        let name = provider.name();
        let help = match self.output(path, &provider.help_args()).await {
            Some((true, help)) => help,
            _ => return Err(format!("{name}'s options could not be read here.")),
        };
        let missing: Vec<String> = provider
            .ask_args(Path::new("."))
            .into_iter()
            .filter(|arg| arg.starts_with("--") && !lists(&help, arg))
            .collect();
        if missing.is_empty() {
            return Ok(());
        }
        Err(format!(
            "{name} on this computer is too old for Skip (it has no {}): update it.",
            missing.join(", ")
        ))
    }

    /// `path` run with `args`: whether it succeeded, and what it wrote.
    /// `None` when it could not be run or did not finish in time.
    async fn output(&self, path: &Path, args: &[String]) -> Option<(bool, String)> {
        let command = self.command(path, args, false).ok()?;
        let mut output = String::new();
        let never = AtomicBool::new(false);
        let finished = run(command, None, CHECK_TIMEOUT, &never, |line| {
            output.push_str(line);
            output.push('\n');
        })
        .await
        .ok()?;
        Some((finished.success, output))
    }
}

/// Whether `help` lists the option `flag` as a word of its own.
fn lists(help: &str, flag: &str) -> bool {
    help.match_indices(flag).any(|(at, _)| {
        let before = help[..at].chars().next_back();
        let after = help[at + flag.len()..].chars().next();
        let edge =
            |c: Option<char>| !c.is_some_and(|c| c.is_alphanumeric() || c == '-' || c == '_');
        edge(before) && edge(after)
    })
}
