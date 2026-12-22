//! Whether a provider can answer: installed, and signed in as its own
//! command line reports without asking anything. A check is reused for
//! [`FRESH`].

use super::*;

/// Shared only by clones of this configured Local: two different homes or
/// environments must not reuse another provider's credential check.
#[derive(Debug, Default)]
pub(super) struct Checks {
    claude: Check,
    codex: Check,
}

#[derive(Debug, Default)]
struct Check {
    running: tokio::sync::Mutex<()>,
    state: Mutex<Checked>,
}

#[derive(Debug, Default)]
struct Checked {
    generation: u64,
    status: Option<(Instant, Option<PathBuf>, ProviderStatus)>,
}

impl Checks {
    fn provider(&self, provider: Provider) -> &Check {
        match provider {
            Provider::Claude => &self.claude,
            Provider::Codex => &self.codex,
        }
    }
}

impl Check {
    fn state(&self) -> std::sync::MutexGuard<'_, Checked> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }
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
        let check = self.checks.provider(provider);
        // A single caller probes this configured provider at a time. Waiters
        // recheck freshness after the first probe, including a failed probe.
        let _running = check.running.lock().await;
        let generation = {
            let checked = check.state();
            if let Some((at, path, status)) = &checked.status {
                if path == &executable && at.elapsed() < FRESH {
                    return status.clone();
                }
            }
            checked.generation
        };
        let status = self.check(provider, executable.clone()).await;
        let mut checked = check.state();
        // An answer may invalidate a probe while it was running. Its result
        // can finish that caller, but must not restore the forgotten cache.
        if checked.generation == generation {
            checked.status = Some((Instant::now(), executable, status.clone()));
        }
        status
    }

    /// Forgets this configured provider's check after a failed answer.
    pub fn forget(&self, provider: Provider) {
        let mut checked = self.checks.provider(provider).state();
        checked.generation = checked.generation.wrapping_add(1);
        checked.status = None;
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
            .filter(|arg| (arg.starts_with("--") || arg == "-c") && !lists(&help, arg))
            .collect();
        if missing.is_empty() {
            if provider == Provider::Codex {
                self.codex_features(path).await?;
            }
            return Ok(());
        }
        Err(format!(
            "{name} on this computer is too old for the Orchestrator (it has no {}): update it.",
            missing.join(", ")
        ))
    }

    /// `-c` accepts unknown feature keys on older Codex versions. Ask the
    /// non-model feature listing with our overrides and verify they took effect.
    async fn codex_features(&self, path: &Path) -> Result<(), String> {
        let mut args = Vec::new();
        for config in codex_feature_overrides() {
            args.extend(["-c".to_string(), config]);
        }
        args.extend(["features".to_string(), "list".to_string()]);
        let output = match self.output(path, &args).await {
            Some((true, output)) => output,
            _ => {
                return Err("Codex's answer-only features could not be verified: update it.".into())
            }
        };
        let missing: Vec<_> = CODEX_DISABLED_FEATURES
            .iter()
            .filter(|feature| {
                !output.lines().any(|line| {
                    let words: Vec<_> = line.split_whitespace().collect();
                    words.first().copied() == Some(**feature)
                        && words.len() >= 3
                        && words.last() == Some(&"false")
                })
            })
            .copied()
            .collect();
        if missing.is_empty() {
            Ok(())
        } else {
            Err(format!(
                "Codex cannot verify disabled {} for the Orchestrator: update it.",
                missing.join(", ")
            ))
        }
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
