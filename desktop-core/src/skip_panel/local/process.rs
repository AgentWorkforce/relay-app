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
    OutputLimit,
}

impl std::fmt::Display for Stop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Stop::Spawn(error) => write!(f, "it could not start: {error}"),
            Stop::TimedOut => f.write_str("it took too long."),
            Stop::Cancelled => f.write_str("it was stopped."),
            Stop::OutputLimit => f.write_str("its output was too large."),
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
    // JoinSet aborts the drain on every early return as well as a late EOF.
    let mut stderr = tokio::task::JoinSet::new();
    if let Some(pipe) = child.stderr.take() {
        stderr.spawn(drain_stderr(pipe));
    }
    let mut poll = tokio::time::interval(STOP_POLL);
    if let Some(stdout) = child.stdout.take() {
        let mut reader = BufReader::new(stdout.take(OUTPUT_BYTES + 1));
        let mut line = Vec::new();
        loop {
            tokio::select! {
                // `read_until` keeps what it read when another branch wins,
                // so the line is only taken once it is whole.
                read = reader.read_until(b'\n', &mut line) => {
                    if reader.get_ref().limit() == 0 {
                        stop(&mut child);
                        return Err(Stop::OutputLimit);
                    }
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
    let stderr = tokio::time::timeout(Duration::from_secs(1), stderr.join_next())
        .await
        .ok()
        .flatten()
        .and_then(Result::ok)
        .unwrap_or_default();
    Ok(Finished {
        success: status.is_ok_and(|status| status.success()),
        stderr,
    })
}

/// Keep a bounded diagnostic prefix while consuming the whole pipe. Stopping
/// reads at the retained limit can stall a provider before it closes stdout.
async fn drain_stderr(mut pipe: impl tokio::io::AsyncRead + Unpin) -> String {
    let mut kept = Vec::new();
    let mut buffer = [0; 8192];
    while let Ok(count) = pipe.read(&mut buffer).await {
        if count == 0 {
            break;
        }
        let retain = count.min(STDERR_BYTES.saturating_sub(kept.len()));
        kept.extend_from_slice(&buffer[..retain]);
    }
    String::from_utf8_lossy(&kept).into_owned()
}
