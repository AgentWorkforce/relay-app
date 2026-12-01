//! Cancellation only targets the child this invocation still owns/unreaped.
use super::*;
use std::{
    process::{Command, Output, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

pub(super) struct Signals {
    flag: Arc<AtomicBool>,
    #[cfg(unix)]
    ids: Vec<signal_hook::SigId>,
}
impl Signals {
    pub fn new() -> Result<Self> {
        let flag = Arc::new(AtomicBool::new(false));
        #[cfg(unix)]
        {
            let mut ids = Vec::new();
            for signal in [signal_hook::consts::SIGINT, signal_hook::consts::SIGTERM] {
                match signal_hook::flag::register(signal, flag.clone()) {
                    Ok(id) => ids.push(id),
                    Err(_) => {
                        for id in ids {
                            signal_hook::low_level::unregister(id);
                        }
                        return Err(Refusal::IsolationRequired);
                    }
                }
            }
            Ok(Self { flag, ids })
        }
        #[cfg(not(unix))]
        {
            let _ = flag;
            Err(Refusal::UnsupportedPlatform)
        }
    }
    pub fn cancelled(&self) -> bool {
        self.flag.load(Ordering::Relaxed)
    }
}
impl Drop for Signals {
    fn drop(&mut self) {
        #[cfg(unix)]
        for id in self.ids.drain(..) {
            signal_hook::low_level::unregister(id);
        }
    }
}

pub(super) fn wait(command: Command) -> Result<Output> {
    let signals = Signals::new()?;
    wait_with(command, &|| signals.cancelled())
}

struct WaitOptions {
    cancel_grace: Duration,
    // Deterministic observation boundary for tests, absent from shipped code.
    #[cfg(test)]
    after_observed_exit: Option<Box<dyn FnOnce()>>,
}
impl WaitOptions {
    fn standard() -> Self {
        Self {
            cancel_grace: Duration::from_secs(2),
            #[cfg(test)]
            after_observed_exit: None,
        }
    }
}

fn wait_with(command: Command, cancelled: &dyn Fn() -> bool) -> Result<Output> {
    wait_with_options(command, cancelled, WaitOptions::standard())
}

fn wait_with_options(
    mut command: Command,
    cancelled: &dyn Fn() -> bool,
    options: WaitOptions,
) -> Result<Output> {
    command.stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = command.spawn().map_err(|_| Refusal::IsolationRequired)?;
    let Some(stdout) = child.stdout.take() else {
        let _ = child.wait();
        return Err(Refusal::IsolationRequired);
    };
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        stdout
            .take(16 * 1024 + 1)
            .read_to_end(&mut bytes)
            .map(|_| bytes)
    });
    let mut forwarded_at = None;
    let mut escalated = false;
    let mut transport_error = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {}
            Err(_) => {
                // Never abandon a still-owned child on a polling error. Waiting
                // remains cooperative and cannot preempt a stalled VFS call.
                transport_error = true;
                break child.wait().map_err(|_| Refusal::IsolationRequired)?;
            }
        }
        if forwarded_at.is_none() && cancelled() {
            // Sole owner just observed this child unreaped. Its PID cannot be
            // recycled before this loop reaps it; no external PID is accepted.
            #[cfg(unix)]
            {
                use nix::{
                    sys::signal::{kill, Signal},
                    unistd::Pid,
                };
                let result = i32::try_from(child.id())
                    .map_err(|_| nix::errno::Errno::EINVAL)
                    .and_then(|pid| kill(Pid::from_raw(pid), Signal::SIGTERM));
                // A child may exit after try_wait without having been reaped;
                // ESRCH is harmless. Other errors still require waiting/reaping.
                transport_error |= result.is_err_and(|e| e != nix::errno::Errno::ESRCH);
            }
            forwarded_at = Some(Instant::now());
        }
        if !escalated
            && forwarded_at.is_some_and(|at: Instant| at.elapsed() >= options.cancel_grace)
        {
            // This iteration observed try_wait=None: the direct child is still
            // ours/unreaped, even if it exits before kill. No supplied PID and
            // no numeric signal after a reap. Snapshot children start no other
            // process; the caller's existing group is never signalled here.
            transport_error |= child.kill().is_err();
            escalated = true;
        }
        // Escalation is bounded, but kernel/VFS wait/reaping is not preemptible.

        std::thread::sleep(Duration::from_millis(20));
    };
    #[cfg(test)]
    if let Some(after_exit) = options.after_observed_exit {
        after_exit();
    }
    let stdout = reader
        .join()
        .map_err(|_| Refusal::ReceiptFailed)?
        .map_err(|_| Refusal::ReceiptFailed)?;
    // Do not re-read the flag after observing/reaping the exit: a later parent
    // signal cannot retroactively cancel an already completed child. A request
    // actually forwarded while it was pending remains cancellation.
    if forwarded_at.is_some() {
        return Err(Refusal::Cancelled);
    }
    if transport_error {
        return Err(Refusal::IsolationRequired);
    }
    if stdout.len() > 16 * 1024 {
        return Err(Refusal::ReceiptFailed);
    }
    Ok(Output {
        status,
        stdout,
        stderr: Vec::new(),
    })
}

#[cfg(all(test, unix))]
mod tests;
