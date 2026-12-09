//! One run of a provider's command line: started in a process group of its
//! own (a job object on Windows), its prompt written to standard input, its
//! output read line by line, and stopped whole on a timeout or a stop.

use super::*;

/// How a run ended.
pub(crate) struct Finished {
    pub(crate) success: bool,
    /// The start of its standard error.
    pub(crate) stderr: String,
}

/// Why a run did not end by itself.
#[derive(Debug)]
pub(crate) enum Stop {
    Spawn(std::io::Error),
    TimedOut,
    Cancelled,
}

impl std::fmt::Display for Stop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Stop::Spawn(error) => write!(f, "it could not start: {error}"),
            Stop::TimedOut => f.write_str("it took too long."),
            Stop::Cancelled => f.write_str("it was stopped."),
        }
    }
}

impl std::error::Error for Stop {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Stop::Spawn(error) => Some(error),
            _ => None,
        }
    }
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
pub(crate) async fn run(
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
